use crate::vfs::Vfs;
use crate::wasi_host::{self, WasiState};
use fgpl_cbor::abi::is_allowed_import;
use fgpl_cbor::{Limits, Value, proto};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use wasmtime::{
    AsContextMut, Caller, Config, Engine, Linker, Memory, Module, ResourceLimiter, Store, TypedFunc,
};

const TICK_MS: u64 = 10;
const LOG_LINE_LIMIT: usize = 4096;

pub mod guest_status {
    pub const OK: i32 = 0;
    pub const BAD_ARGUMENTS: i32 = -1;
    pub const BAD_REQUEST: i32 = -2;
    pub const BAD_RESPONSE: i32 = -3;
    pub const NO_MEMORY: i32 = -4;
    pub const TOO_MANY_CALLS: i32 = -5;
}

#[derive(Clone, Debug)]
pub struct RuntimeLimits {
    pub memory_bytes: u64,
    pub call_timeout_ms: u32,
    pub start_timeout_ms: u32,
    pub max_module_bytes: usize,
    pub max_message_bytes: usize,
    pub max_calls_per_dispatch: usize,
    pub max_host_call_ms: u32,
    pub cbor: Limits,
}

impl Default for RuntimeLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 64 << 20,
            call_timeout_ms: 500,
            start_timeout_ms: 10_000,
            max_module_bytes: 32 << 20,
            max_message_bytes: 128 << 20,
            max_calls_per_dispatch: 256,
            max_host_call_ms: 60_000,
            cbor: Limits {
                max_string: 128 << 20,
                max_bytes: 128 << 20,
                ..Limits::default()
            },
        }
    }
}

#[derive(Clone, Debug)]
pub struct RuntimeOptions {
    pub stack_bytes: usize,
    pub memory_reservation: u64,
    pub memory_guard: u64,
    pub baseline_compiler: bool,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            stack_bytes: 512 << 10,
            memory_reservation: 0,
            memory_guard: 0,
            baseline_compiler: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LoadError {
    TooLarge = 0,
    InvalidModule = 1,
    ForbiddenImport = 2,
    MissingExport = 3,
    BadExport = 4,
    Instantiate = 5,
    Init = 6,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadFailure {
    pub error: LoadError,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CallError {
    Dead = 0,
    BadMessage = 1,
    Timeout = 2,
    Trap = 3,
    GuestFailed = 4,
}

#[derive(Clone, Debug, Default)]
pub struct ProcessSpec {
    pub args: Vec<String>,
    pub env: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchKind {
    Init,
    Event,
    Stop,
}

#[derive(Clone, Debug)]
pub struct Dispatch {
    pub kind: DispatchKind,
    pub id: i64,
    pub value: Value,
}

pub trait Dispatcher {
    fn next(&mut self) -> Dispatch;
    fn finished(&mut self, id: i64, status: i32);
}

pub trait Bridge {
    fn call(&mut self, request: &Value) -> Value;
    fn log(&mut self, line: &str);
}

struct MemoryLimiter {
    max_bytes: usize,
    current_bytes: usize,
}

impl ResourceLimiter for MemoryLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, wasmtime::Error> {
        if desired > self.max_bytes {
            return Ok(false);
        }
        self.current_bytes = desired;
        Ok(true)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> Result<bool, wasmtime::Error> {
        Ok(desired <= 100_000)
    }
}

pub(crate) struct StoreData {
    bridge: Box<dyn Bridge>,
    dispatcher: Option<Box<dyn Dispatcher>>,
    limits: RuntimeLimits,
    limiter: MemoryLimiter,
    pub(crate) wasi: WasiState,
    frame_buf: Vec<u8>,
    replies: VecDeque<Vec<u8>>,
    current_id: i64,
    log_buf: String,
    calls_left: usize,
    host_ms: u64,
}

impl StoreData {
    pub(crate) fn next_command_input(&mut self) -> Option<Vec<u8>> {
        if let Some(reply) = self.replies.pop_front() {
            return Some(reply);
        }
        let disp = self.dispatcher.as_mut()?;
        let next = disp.next();
        match next.kind {
            DispatchKind::Stop => None,
            DispatchKind::Init | DispatchKind::Event => {
                self.current_id = next.id;
                self.calls_left = self.limits.max_calls_per_dispatch;
                self.host_ms = 0;
                let kind_str = if next.kind == DispatchKind::Init {
                    "init"
                } else {
                    "event"
                };
                let msg = proto::map(vec![("t", proto::text(kind_str)), ("v", next.value)]);
                let body = fgpl_cbor::encode(&msg);
                let mut framed = Vec::with_capacity(4 + body.len());
                framed.extend_from_slice(&(body.len() as u32).to_be_bytes());
                framed.extend_from_slice(&body);
                Some(framed)
            }
        }
    }

    pub(crate) fn handle_stdio_output(&mut self, fd: i32, bytes: &[u8]) {
        if fd == 2 {
            let text = String::from_utf8_lossy(bytes);
            self.log_buf.push_str(&text);
            while let Some(pos) = self.log_buf.find('\n') {
                let line: String = self.log_buf.drain(..=pos).collect();
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if !trimmed.is_empty() {
                    let clipped = &trimmed[..trimmed.len().min(LOG_LINE_LIMIT)];
                    self.bridge.log(clipped);
                }
            }
            if self.log_buf.len() > LOG_LINE_LIMIT {
                let clipped = self.log_buf[..LOG_LINE_LIMIT].to_string();
                self.log_buf.clear();
                self.bridge.log(&clipped);
            }
            return;
        }
        // fd == 1: length-prefixed CBOR protocol used by Python command SDK.
        self.frame_buf.extend_from_slice(bytes);
        while self.frame_buf.len() >= 4 {
            let len = u32::from_be_bytes([
                self.frame_buf[0],
                self.frame_buf[1],
                self.frame_buf[2],
                self.frame_buf[3],
            ]) as usize;
            if len > self.limits.max_message_bytes {
                self.frame_buf.clear();
                return;
            }
            if self.frame_buf.len() < 4 + len {
                break;
            }
            let payload: Vec<u8> = self.frame_buf.drain(..4 + len).skip(4).collect();
            let Ok(frame) = fgpl_cbor::decode(&payload, self.limits.cbor) else {
                continue;
            };
            match proto::type_of(&frame) {
                "done" => {
                    let status = proto::int_field(&frame, "status", 0) as i32;
                    if let Some(disp) = self.dispatcher.as_mut() {
                        disp.finished(self.current_id, status);
                    }
                    self.current_id = -1;
                }
                "call" => {
                    let answer = if self.calls_left == 0 {
                        proto::fail_response("limit", "too many calls in one event")
                    } else {
                        self.calls_left -= 1;
                        let req = frame.find("v").cloned().unwrap_or(Value::Null);
                        let started = Instant::now();
                        let res = self.bridge.call(&req);
                        self.host_ms = self
                            .host_ms
                            .saturating_add(started.elapsed().as_millis() as u64);
                        res
                    };
                    let encoded = fgpl_cbor::encode(&answer);
                    let mut framed = Vec::with_capacity(4 + encoded.len());
                    framed.extend_from_slice(&(encoded.len() as u32).to_be_bytes());
                    framed.extend_from_slice(&encoded);
                    self.replies.push_back(framed);
                }
                _ => {}
            }
        }
    }
}

struct TickerControl {
    stop: bool,
    started: bool,
}

/// Shared Wasmtime engine with an epoch ticker thread synchronized before OS sandboxing.
pub struct Runtime {
    engine: Engine,
    ticker_ctl: Arc<(Mutex<TickerControl>, Condvar)>,
    ticker_thread: Option<JoinHandle<()>>,
}

impl Runtime {
    pub fn new(options: &RuntimeOptions) -> Result<Self, String> {
        let mut cfg = Config::new();
        cfg.epoch_interruption(true);
        cfg.consume_fuel(false);
        cfg.max_wasm_stack(options.stack_bytes);
        cfg.wasm_tail_call(false);
        cfg.wasm_simd(false);
        cfg.wasm_relaxed_simd(false);
        cfg.wasm_multi_memory(false);
        cfg.wasm_memory64(false);
        cfg.wasm_wide_arithmetic(false);
        cfg.wasm_bulk_memory(true);
        cfg.wasm_multi_value(true);
        cfg.debug_info(false);
        cfg.memory_init_cow(false);
        #[cfg(target_os = "macos")]
        cfg.macos_use_mach_ports(false);
        if options.memory_reservation > 0 {
            cfg.memory_reservation(options.memory_reservation);
            cfg.memory_guard_size(options.memory_guard);
            cfg.memory_reservation_for_growth(0);
        }
        let engine = Engine::new(&cfg).map_err(|e| e.to_string())?;
        let ctl = Arc::new((
            Mutex::new(TickerControl {
                stop: false,
                started: false,
            }),
            Condvar::new(),
        ));
        let eng_clone = engine.clone();
        let ctl_clone = Arc::clone(&ctl);
        let handle = thread::spawn(move || {
            let (lock, cvar) = &*ctl_clone;
            let mut guard = lock.lock().expect("ticker mutex poisoned");
            guard.started = true;
            cvar.notify_all();
            while !guard.stop {
                let (next_guard, _) = cvar
                    .wait_timeout(guard, Duration::from_millis(TICK_MS))
                    .expect("ticker condvar poisoned");
                guard = next_guard;
                eng_clone.increment_epoch();
            }
        });
        // Wait until the ticker thread enters its loop (glibc rseq/set_robust_list done before seccomp).
        let (lock, cvar) = &*ctl;
        let mut guard = lock.lock().expect("ticker mutex poisoned");
        while !guard.started {
            guard = cvar.wait(guard).expect("ticker condvar poisoned");
        }
        drop(guard);

        Ok(Self {
            engine,
            ticker_ctl: ctl,
            ticker_thread: Some(handle),
        })
    }

    #[must_use]
    pub fn engine_version() -> &'static str {
        "wasmtime-rs-30"
    }

    pub fn compile(&self, wasm: &[u8], limits: &RuntimeLimits) -> Result<Vec<u8>, LoadFailure> {
        validate_wasm(wasm, limits)?;
        self.engine
            .precompile_module(wasm)
            .map_err(|e| LoadFailure {
                error: LoadError::InvalidModule,
                detail: e.to_string(),
            })
    }

    pub fn load(
        &self,
        wasm: &[u8],
        bridge: Box<dyn Bridge>,
        limits: RuntimeLimits,
        files: Arc<Vfs>,
        process: ProcessSpec,
    ) -> Result<Plugin, LoadFailure> {
        validate_wasm(wasm, &limits)?;
        let module = Module::new(&self.engine, wasm).map_err(|e| LoadFailure {
            error: LoadError::InvalidModule,
            detail: e.to_string(),
        })?;
        self.instantiate(module, bridge, limits, files, process)
    }

    pub fn load_compiled(
        &self,
        compiled: &[u8],
        bridge: Box<dyn Bridge>,
        limits: RuntimeLimits,
        files: Arc<Vfs>,
        process: ProcessSpec,
    ) -> Result<Plugin, LoadFailure> {
        #[expect(
            unsafe_code,
            reason = "compiled module bytes are produced by this exact host engine in compile-only mode"
        )]
        // SAFETY: `compiled` comes from our own `Engine::precompile_module` cache verified by engine version.
        let module =
            unsafe { Module::deserialize(&self.engine, compiled) }.map_err(|e| LoadFailure {
                error: LoadError::InvalidModule,
                detail: e.to_string(),
            })?;
        for import in module.imports() {
            if !is_allowed_import(import.module(), import.name()) {
                return Err(LoadFailure {
                    error: LoadError::ForbiddenImport,
                    detail: format!("forbidden import {}.{}", import.module(), import.name()),
                });
            }
        }
        self.instantiate(module, bridge, limits, files, process)
    }

    fn instantiate(
        &self,
        module: Module,
        bridge: Box<dyn Bridge>,
        limits: RuntimeLimits,
        files: Arc<Vfs>,
        process: ProcessSpec,
    ) -> Result<Plugin, LoadFailure> {
        let mut linker = Linker::<StoreData>::new(&self.engine);
        link_freshgram_call(&mut linker).map_err(|detail| LoadFailure {
            error: LoadError::Instantiate,
            detail,
        })?;
        wasi_host::link_wasi(&mut linker).map_err(|detail| LoadFailure {
            error: LoadError::Instantiate,
            detail,
        })?;

        let limiter = MemoryLimiter {
            max_bytes: limits.memory_bytes as usize,
            current_bytes: 0,
        };
        let wasi = WasiState::new(files, process.args, process.env);
        let data = StoreData {
            bridge,
            dispatcher: None,
            limits: limits.clone(),
            limiter,
            wasi,
            frame_buf: Vec::new(),
            replies: VecDeque::new(),
            current_id: -1,
            log_buf: String::new(),
            calls_left: limits.max_calls_per_dispatch,
            host_ms: 0,
        };
        let mut store = Store::new(&self.engine, data);
        store.limiter(|d| &mut d.limiter);
        store.set_epoch_deadline(u64::from(limits.start_timeout_ms) / TICK_MS + 1);

        let instance = linker
            .instantiate(&mut store, &module)
            .map_err(|e| LoadFailure {
                error: LoadError::Instantiate,
                detail: e.to_string(),
            })?;

        let memory = instance
            .get_memory(&mut store, "memory")
            .ok_or_else(|| LoadFailure {
                error: LoadError::MissingExport,
                detail: "missing exported memory".to_string(),
            })?;

        if let Ok(start) = instance.get_typed_func::<(), ()>(&mut store, "_start") {
            return Ok(Plugin {
                store,
                memory,
                mode: PluginMode::Command { start },
                last_error: String::new(),
                dead: false,
            });
        }

        let alloc = instance
            .get_typed_func::<i32, i32>(&mut store, "fg_alloc")
            .map_err(|_| LoadFailure {
                error: LoadError::MissingExport,
                detail: "missing fg_alloc".to_string(),
            })?;
        let free = instance
            .get_typed_func::<(i32, i32), ()>(&mut store, "fg_free")
            .ok();
        let on_init = instance
            .get_typed_func::<(i32, i32), i32>(&mut store, "fg_init")
            .ok();
        let on_event = instance
            .get_typed_func::<(i32, i32), i32>(&mut store, "fg_on_event")
            .map_err(|_| LoadFailure {
                error: LoadError::MissingExport,
                detail: "missing fg_on_event".to_string(),
            })?;

        Ok(Plugin {
            store,
            memory,
            mode: PluginMode::Reactor(Box::new(ReactorExports {
                alloc,
                free,
                on_init,
                on_event,
            })),
            last_error: String::new(),
            dead: false,
        })
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.ticker_ctl;
            let mut guard = lock.lock().expect("ticker mutex poisoned");
            guard.stop = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.ticker_thread.take() {
            let _ = handle.join();
        }
    }
}

struct ReactorExports {
    alloc: TypedFunc<i32, i32>,
    free: Option<TypedFunc<(i32, i32), ()>>,
    on_init: Option<TypedFunc<(i32, i32), i32>>,
    on_event: TypedFunc<(i32, i32), i32>,
}

enum PluginMode {
    Reactor(Box<ReactorExports>),
    Command { start: TypedFunc<(), ()> },
}

/// Instantiated WebAssembly plugin (either Reactor or Command WASI mode).
pub struct Plugin {
    store: Store<StoreData>,
    memory: Memory,
    mode: PluginMode,
    last_error: String,
    dead: bool,
}

impl Plugin {
    #[must_use]
    pub fn is_command(&self) -> bool {
        matches!(self.mode, PluginMode::Command { .. })
    }

    #[must_use]
    pub fn dead(&self) -> bool {
        self.dead
    }

    #[must_use]
    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    #[must_use]
    pub fn memory_bytes(&self) -> u64 {
        self.memory.data_size(&self.store) as u64
    }

    pub fn init(&mut self, info: &Value) -> Result<i32, CallError> {
        self.call_reactor(info, true)
    }

    pub fn deliver(&mut self, event: &Value) -> Result<i32, CallError> {
        self.call_reactor(event, false)
    }

    pub fn run_command(&mut self, dispatcher: Box<dyn Dispatcher>) -> Result<i32, CallError> {
        let PluginMode::Command { ref start } = self.mode else {
            return Err(CallError::BadMessage);
        };
        if self.dead {
            return Err(CallError::Dead);
        }
        self.store.data_mut().dispatcher = Some(dispatcher);
        self.store.set_epoch_deadline(u64::MAX / 2);
        let outcome = start.call(&mut self.store, ());
        self.store.data_mut().dispatcher = None;
        match outcome {
            Ok(()) => Ok(0),
            Err(err) => {
                if let Some(code) = self.store.data().wasi.exit_code {
                    return Ok(code);
                }
                self.dead = true;
                self.last_error = err.to_string();
                Err(CallError::Trap)
            }
        }
    }

    fn call_reactor(&mut self, payload: &Value, is_init: bool) -> Result<i32, CallError> {
        if self.dead {
            return Err(CallError::Dead);
        }
        let PluginMode::Reactor(ref exports) = self.mode else {
            return Err(CallError::BadMessage);
        };
        let alloc = &exports.alloc;
        let free = &exports.free;
        let entry = if is_init {
            let Some(f) = exports.on_init.as_ref() else {
                return Ok(0);
            };
            f
        } else {
            &exports.on_event
        };
        let encoded = fgpl_cbor::encode(payload);
        if encoded.len() > self.store.data().limits.max_message_bytes {
            return Err(CallError::BadMessage);
        }
        let timeout_ms = if is_init {
            self.store.data().limits.start_timeout_ms
        } else {
            self.store.data().limits.call_timeout_ms
        };
        self.store.data_mut().calls_left = self.store.data().limits.max_calls_per_dispatch;
        self.store.data_mut().host_ms = 0;
        self.store
            .set_epoch_deadline(u64::from(timeout_ms) / TICK_MS + 1);

        let len = i32::try_from(encoded.len()).map_err(|_| CallError::BadMessage)?;
        let ptr = alloc.call(&mut self.store, len).map_err(|e| {
            self.dead = true;
            self.last_error = e.to_string();
            CallError::Trap
        })?;
        if ptr == 0 {
            return Err(CallError::GuestFailed);
        }
        if self
            .memory
            .write(&mut self.store, ptr as usize, &encoded)
            .is_err()
        {
            self.dead = true;
            self.last_error = "guest allocation out of bounds".to_string();
            return Err(CallError::Trap);
        }

        let result = entry.call(&mut self.store, (ptr, len));
        if let Some(free_fn) = free {
            let _ = free_fn.call(&mut self.store, (ptr, len));
        }

        match result {
            Ok(code) => Ok(code),
            Err(err) => {
                self.dead = true;
                self.last_error = err.to_string();
                let is_timeout = err
                    .downcast_ref::<wasmtime::Trap>()
                    .is_some_and(|t| *t == wasmtime::Trap::Interrupt);
                Err(if is_timeout {
                    CallError::Timeout
                } else {
                    CallError::Trap
                })
            }
        }
    }
}

fn validate_wasm(wasm: &[u8], limits: &RuntimeLimits) -> Result<(), LoadFailure> {
    if wasm.len() > limits.max_module_bytes {
        return Err(LoadFailure {
            error: LoadError::TooLarge,
            detail: "module exceeds maximum allowed size".to_string(),
        });
    }
    let scanned = fgpl_cbor::wasm_scan::scan_wasm(wasm).map_err(|detail| LoadFailure {
        error: LoadError::InvalidModule,
        detail,
    })?;
    for (module, name) in scanned.imports {
        if !is_allowed_import(&module, &name) {
            return Err(LoadFailure {
                error: LoadError::ForbiddenImport,
                detail: format!("forbidden import {module}.{name}"),
            });
        }
    }
    Ok(())
}

fn link_freshgram_call(linker: &mut Linker<StoreData>) -> Result<(), String> {
    linker
        .func_wrap(
            "freshgram",
            "call",
            |mut caller: Caller<'_, StoreData>,
             req_ptr: i32,
             req_len: i32,
             resp_ptr_out: i32,
             resp_len_out: i32|
             -> i32 {
                if caller.data().calls_left == 0 {
                    return guest_status::TOO_MANY_CALLS;
                }
                caller.data_mut().calls_left -= 1;

                let Ok(ptr) = usize::try_from(req_ptr) else {
                    return guest_status::BAD_ARGUMENTS;
                };
                let Ok(len) = usize::try_from(req_len) else {
                    return guest_status::BAD_ARGUMENTS;
                };
                if len > caller.data().limits.max_message_bytes {
                    return guest_status::BAD_REQUEST;
                }
                let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return guest_status::BAD_ARGUMENTS;
                };
                let mut req_bytes = vec![0u8; len];
                if memory.read(&caller, ptr, &mut req_bytes).is_err() {
                    return guest_status::BAD_ARGUMENTS;
                }
                let limits = caller.data().limits.cbor;
                let Ok(request) = fgpl_cbor::decode(&req_bytes, limits) else {
                    return guest_status::BAD_REQUEST;
                };

                let started = Instant::now();
                let response = caller.data_mut().bridge.call(&request);
                let elapsed = started.elapsed().as_millis() as u64;
                caller.data_mut().host_ms = caller.data().host_ms.saturating_add(elapsed);

                // Push epoch deadline forward by elapsed host call time so host latency does not starve guest CPU budget.
                let extra_ticks = elapsed / TICK_MS + 1;
                caller.as_context_mut().set_epoch_deadline(extra_ticks + 50);

                let resp_bytes = fgpl_cbor::encode(&response);
                if resp_bytes.len() > caller.data().limits.max_message_bytes {
                    return guest_status::BAD_RESPONSE;
                }
                let Some(alloc_fn) = caller
                    .get_export("fg_alloc")
                    .and_then(|e| e.into_func())
                    .and_then(|f| f.typed::<i32, i32>(&caller).ok())
                else {
                    return guest_status::NO_MEMORY;
                };
                let Ok(resp_len_i32) = i32::try_from(resp_bytes.len()) else {
                    return guest_status::BAD_RESPONSE;
                };
                let Ok(guest_ptr) = alloc_fn.call(&mut caller, resp_len_i32) else {
                    return guest_status::NO_MEMORY;
                };
                if guest_ptr == 0 {
                    return guest_status::NO_MEMORY;
                }
                if memory
                    .write(&mut caller, guest_ptr as usize, &resp_bytes)
                    .is_err()
                {
                    return guest_status::NO_MEMORY;
                }
                if memory
                    .write(
                        &mut caller,
                        resp_ptr_out as usize,
                        &(guest_ptr as u32).to_le_bytes(),
                    )
                    .is_err()
                    || memory
                        .write(
                            &mut caller,
                            resp_len_out as usize,
                            &(resp_bytes.len() as u32).to_le_bytes(),
                        )
                        .is_err()
                {
                    return guest_status::BAD_ARGUMENTS;
                }
                guest_status::OK
            },
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Arc;

    struct CounterBridge {
        storage: HashMap<String, Value>,
        logs: Vec<String>,
        allow_storage: bool,
    }

    impl Bridge for CounterBridge {
        fn call(&mut self, request: &Value) -> Value {
            let op = request.find("op").and_then(Value::as_text).unwrap_or("");
            let args = request.find("a");
            match op {
                "log" => {
                    if let Some(t) = args.and_then(|a| a.find("text")).and_then(Value::as_text) {
                        self.logs.push(t.to_string());
                    }
                    proto::ok_response(Value::Null)
                }
                "storage.get" => {
                    if !self.allow_storage {
                        return proto::fail_response("denied", "no storage.private");
                    }
                    let key = args
                        .and_then(|a| a.find("key"))
                        .and_then(Value::as_text)
                        .unwrap_or("");
                    proto::ok_response(self.storage.get(key).cloned().unwrap_or(Value::Null))
                }
                "storage.set" => {
                    if !self.allow_storage {
                        return proto::fail_response("denied", "no storage.private");
                    }
                    let key = args
                        .and_then(|a| a.find("key"))
                        .and_then(Value::as_text)
                        .unwrap_or("");
                    let val = args
                        .and_then(|a| a.find("value"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    self.storage.insert(key.to_string(), val);
                    proto::ok_response(Value::Null)
                }
                _ => proto::fail_response("invalid", "unknown op"),
            }
        }

        fn log(&mut self, line: &str) {
            self.logs.push(line.to_string());
        }
    }

    #[test]
    fn runs_new_rust_counter_wasm_end_to_end() {
        let wasm_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../plugins_sdk/rust/target/wasm32-unknown-unknown/release/counter.wasm");
        let Ok(wasm) = std::fs::read(&wasm_path) else {
            return;
        };
        let rt = Runtime::new(&RuntimeOptions::default()).unwrap();
        let bridge = Box::new(CounterBridge {
            storage: HashMap::new(),
            logs: Vec::new(),
            allow_storage: true,
        });
        let mut plugin = rt
            .load(
                &wasm,
                bridge,
                RuntimeLimits::default(),
                Arc::new(Vfs::default()),
                ProcessSpec::default(),
            )
            .unwrap();
        assert_eq!(plugin.init(&proto::map(vec![])).unwrap(), 0);
        for i in 1..=5 {
            let ev = proto::map(vec![
                ("type", proto::text("message.new")),
                ("chat", proto::int(7)),
            ]);
            assert_eq!(plugin.deliver(&ev).unwrap(), i);
        }
    }
}
