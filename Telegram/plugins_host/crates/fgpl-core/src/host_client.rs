use fgpl_cbor::{Value, proto};
use fgpl_sys::ipc::{self, IoError, MAX_FRAME_BYTES};
use fgpl_sys::process::{
    Child, ExitInfo, Handle, NO_HANDLE, SpawnSpec, close_channel, process_usage,
    sandbox_violation_signal, sha256_hex, write_durable,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ClientError {
    SpawnFailed = 0,
    HostDied = 1,
    Timeout = 2,
    Protocol = 3,
    Sandbox = 4,
    LoadFailed = 5,
    CallFailed = 6,
}

#[derive(Clone, Debug, Default)]
pub struct ClientFailure {
    pub error: Option<ClientError>,
    pub detail: String,
    pub signal: i32,
    pub exit_code: i32,
    pub code: i32,
}

impl ClientFailure {
    fn new(error: ClientError, detail: impl Into<String>) -> Self {
        Self {
            error: Some(error),
            detail: detail.into(),
            signal: 0,
            exit_code: 0,
            code: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HostConfig {
    pub path: String,
    pub executable_fd: Handle,
    pub unsandboxed_test_host: bool,
    pub selftest: String,
    pub extra_arguments: Vec<String>,
    pub address_space_mb: i32,
    pub reservation_mb: i32,
    pub max_log_bytes: usize,
    pub max_calls: i32,
    pub cpu_seconds: i32,
    pub send_timeout_ms: i32,
    pub startup_timeout_ms: i32,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            path: String::new(),
            executable_fd: NO_HANDLE,
            unsandboxed_test_host: false,
            selftest: String::new(),
            extra_arguments: Vec::new(),
            address_space_mb: 1024,
            reservation_mb: 16,
            max_log_bytes: 1 << 20,
            max_calls: 512,
            cpu_seconds: 0,
            send_timeout_ms: 5000,
            startup_timeout_ms: 10_000,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SandboxInfo {
    pub filesystem: bool,
    pub processes: bool,
    pub limits: bool,
    pub platform: String,
    pub landlock_abi: i32,
    pub landlock: bool,
    pub seccomp: bool,
    pub rlimits: bool,
    pub engine: String,
}

#[derive(Clone, Debug)]
pub struct LoadRequest {
    pub wasm: Vec<u8>,
    pub compiled: Vec<u8>,
    pub files: Vec<(String, Vec<u8>)>,
    pub memory_bytes: u64,
    pub call_timeout_ms: u32,
    pub start_timeout_ms: u32,
    pub max_host_call_ms: u32,
    pub max_message_bytes: usize,
    pub args: Vec<String>,
    pub env: Vec<String>,
}

impl Default for LoadRequest {
    fn default() -> Self {
        Self {
            wasm: Vec::new(),
            compiled: Vec::new(),
            files: Vec::new(),
            memory_bytes: 64 << 20,
            call_timeout_ms: 500,
            start_timeout_ms: 10_000,
            max_host_call_ms: 60_000,
            max_message_bytes: 128 << 20,
            args: Vec::new(),
            env: Vec::new(),
        }
    }
}

pub trait HostBridge {
    fn call(&mut self, request: &Value) -> Value;
    fn log(&mut self, line: &str);
}

/// Client controlling one sandboxed `fgpl_plugin_host` child process over IPC.
pub struct HostClient {
    fd: Handle,
    child: Child,
    sandbox: SandboxInfo,
    next_id: i64,
    timeout_ms: i32,
    start_ms: i32,
    host_call_ms: i32,
    max_calls: i32,
    max_log_bytes: usize,
    rss_limit: u64,
    idle_at: Instant,
    idle_cpu_ms: u64,
    idle_strikes: i32,
}

impl HostClient {
    pub fn start(config: &HostConfig) -> Result<Self, ClientFailure> {
        let mut args = Vec::new();
        if config.unsandboxed_test_host {
            args.push("--layers=none".to_string());
        }
        if config.address_space_mb > 0 {
            args.push(format!("--address-space-mb={}", config.address_space_mb));
        }
        if config.reservation_mb > 0 {
            args.push(format!("--reservation-mb={}", config.reservation_mb));
        }
        if config.cpu_seconds > 0 {
            args.push(format!("--cpu-seconds={}", config.cpu_seconds));
        }
        if !config.selftest.is_empty() {
            args.push(format!("--selftest={}", config.selftest));
        }
        args.extend(config.extra_arguments.iter().cloned());

        let spec = SpawnSpec {
            path: config.path.clone(),
            executable: config.executable_fd,
            arguments: args,
            address_space_mb: config.address_space_mb,
            cpu_seconds: config.cpu_seconds,
            send_timeout_ms: config.send_timeout_ms,
            sandboxed: !config.unsandboxed_test_host,
        };
        let (child, fd) = Child::spawn(&spec)
            .map_err(|detail| ClientFailure::new(ClientError::SpawnFailed, detail))?;

        let frame = match ipc::read_frame(
            fd,
            ipc::strict_limits(),
            MAX_FRAME_BYTES,
            config.startup_timeout_ms,
        ) {
            Ok(f) => f,
            Err(err) => {
                close_channel(fd);
                child.terminate();
                let info = child.wait();
                return Err(Self::io_failure(err, info, "waiting for hello"));
            }
        };

        let kind = proto::type_of(&frame);
        if kind == "fatal" {
            let detail = proto::text_field(&frame, "detail").to_string();
            close_channel(fd);
            child.terminate();
            let _ = child.wait();
            return Err(ClientFailure::new(ClientError::Sandbox, detail));
        }
        if kind != "hello" {
            close_channel(fd);
            child.terminate();
            let _ = child.wait();
            return Err(ClientFailure::new(
                ClientError::Protocol,
                format!("unexpected startup frame `{kind}`"),
            ));
        }

        let sandbox = SandboxInfo {
            filesystem: frame.find("fs").and_then(Value::as_bool).unwrap_or(false),
            processes: frame.find("proc").and_then(Value::as_bool).unwrap_or(false),
            limits: frame
                .find("limits")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            platform: proto::text_field(&frame, "platform").to_string(),
            landlock_abi: proto::int_field(&frame, "landlock_abi", 0) as i32,
            landlock: frame
                .find("landlock")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            seccomp: frame
                .find("seccomp")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            rlimits: frame
                .find("rlimits")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            engine: proto::text_field(&frame, "engine").to_string(),
        };

        Ok(Self {
            fd,
            child,
            sandbox,
            next_id: 1,
            timeout_ms: 500,
            start_ms: 10_000,
            host_call_ms: 60_000,
            max_calls: config.max_calls,
            max_log_bytes: config.max_log_bytes,
            rss_limit: (config.address_space_mb.max(256) as u64) << 20,
            idle_at: Instant::now(),
            idle_cpu_ms: 0,
            idle_strikes: 0,
        })
    }

    pub fn compile(
        config: &HostConfig,
        wasm: &[u8],
        max_bytes: usize,
        timeout_ms: i32,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<u8>, ClientFailure> {
        let mut cfg = config.clone();
        cfg.extra_arguments.push("--compile-only".to_string());
        let mut client = Self::start(&cfg)?;
        let req = proto::map(vec![
            ("t", proto::text("compile")),
            ("wasm", Value::Bytes(wasm.to_vec())),
        ]);
        if let Err(err) = ipc::write_frame(client.fd, &req, MAX_FRAME_BYTES) {
            return Err(client.fail_io(err, "sending compile"));
        }
        let mut out = Vec::new();
        loop {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                client.kill();
                return Err(ClientFailure::new(ClientError::Timeout, "cancelled"));
            }
            let frame =
                match ipc::read_frame(client.fd, ipc::trusted_limits(), max_bytes, timeout_ms) {
                    Ok(f) => f,
                    Err(err) => return Err(client.fail_io(err, "reading compiled module")),
                };
            match proto::type_of(&frame) {
                "compiled" => {
                    if let Some(chunk) = frame.find("d").and_then(Value::as_bytes) {
                        if out.len().saturating_add(chunk.len()) > max_bytes {
                            return Err(ClientFailure::new(
                                ClientError::LoadFailed,
                                "compiled module exceeds limit",
                            ));
                        }
                        out.extend_from_slice(chunk);
                    }
                }
                "compile_done" => return Ok(out),
                "compile_failed" => {
                    return Err(ClientFailure::new(
                        ClientError::LoadFailed,
                        proto::text_field(&frame, "detail"),
                    ));
                }
                other => {
                    return Err(ClientFailure::new(
                        ClientError::Protocol,
                        format!("unexpected compile reply `{other}`"),
                    ));
                }
            }
        }
    }

    #[must_use]
    pub fn sandbox(&self) -> &SandboxInfo {
        &self.sandbox
    }

    #[must_use]
    pub fn pid(&self) -> i32 {
        self.child.id()
    }

    #[must_use]
    pub fn alive(&self) -> bool {
        self.fd >= 0
    }

    pub fn load(&mut self, request: &LoadRequest) -> Result<(), ClientFailure> {
        self.timeout_ms = request.call_timeout_ms as i32;
        self.start_ms = request.start_timeout_ms as i32;
        self.host_call_ms = request.max_host_call_ms as i32;

        let mut entries = vec![
            ("t".to_string(), proto::text("load")),
            (
                "limits".to_string(),
                proto::map(vec![
                    ("memory", proto::int(request.memory_bytes as i64)),
                    ("timeout", proto::int(i64::from(request.call_timeout_ms))),
                    ("start", proto::int(i64::from(request.start_timeout_ms))),
                    ("hostcall", proto::int(i64::from(request.max_host_call_ms))),
                    ("message", proto::int(request.max_message_bytes as i64)),
                ]),
            ),
        ];
        if !request.compiled.is_empty() {
            entries.push((
                "compiled".to_string(),
                Value::Bytes(request.compiled.clone()),
            ));
        } else {
            entries.push(("wasm".to_string(), Value::Bytes(request.wasm.clone())));
        }
        if !request.args.is_empty() {
            entries.push((
                "args".to_string(),
                Value::Array(request.args.iter().cloned().map(Value::Text).collect()),
            ));
        }
        if !request.env.is_empty() {
            entries.push((
                "env".to_string(),
                Value::Array(request.env.iter().cloned().map(Value::Text).collect()),
            ));
        }
        if !request.files.is_empty() {
            let encoded: Vec<Value> = request
                .files
                .iter()
                .map(|(p, d)| {
                    proto::map(vec![
                        ("p", proto::text(p.as_str())),
                        ("d", Value::Bytes(d.clone())),
                    ])
                })
                .collect();
            entries.push(("files".to_string(), Value::Array(encoded)));
        }

        let msg = Value::Map(entries);
        if let Err(err) = ipc::write_frame(self.fd, &msg, MAX_FRAME_BYTES) {
            return Err(self.fail_io(err, "sending load"));
        }
        let reply = match ipc::read_frame(
            self.fd,
            ipc::strict_limits(),
            MAX_FRAME_BYTES,
            self.start_ms.max(10_000),
        ) {
            Ok(f) => f,
            Err(err) => return Err(self.fail_io(err, "waiting for loaded")),
        };
        match proto::type_of(&reply) {
            "loaded" => Ok(()),
            "load_failed" => {
                let mut f = ClientFailure::new(
                    ClientError::LoadFailed,
                    proto::text_field(&reply, "detail"),
                );
                f.code = proto::int_field(&reply, "code", 0) as i32;
                Err(f)
            }
            other => Err(ClientFailure::new(
                ClientError::Protocol,
                format!("unexpected load reply `{other}`"),
            )),
        }
    }

    pub fn init(
        &mut self,
        info: &Value,
        bridge: &mut dyn HostBridge,
    ) -> Result<i32, ClientFailure> {
        self.run("init", info, bridge)
    }

    pub fn deliver(
        &mut self,
        event: &Value,
        bridge: &mut dyn HostBridge,
    ) -> Result<i32, ClientFailure> {
        self.run("event", event, bridge)
    }

    pub fn wait_for(&mut self, timeout_ms: i32) -> Result<Value, ClientFailure> {
        ipc::read_frame(self.fd, ipc::strict_limits(), MAX_FRAME_BYTES, timeout_ms)
            .map_err(|err| self.fail_io(err, "waiting for frame"))
    }

    pub fn watch_idle(&mut self) -> String {
        if !self.alive() {
            return String::new();
        }
        let usage = process_usage(self.child.id());
        if usage.rss_bytes > self.rss_limit {
            self.kill();
            return "host exceeded idle memory limit".to_string();
        }
        if self.idle_at.elapsed().as_secs() >= 2 {
            let delta_cpu = usage.cpu_ms.saturating_sub(self.idle_cpu_ms);
            self.idle_cpu_ms = usage.cpu_ms;
            self.idle_at = Instant::now();
            if delta_cpu > 500 {
                self.idle_strikes += 1;
                if self.idle_strikes >= 3 {
                    self.kill();
                    return "host consumed CPU while idle".to_string();
                }
            } else {
                self.idle_strikes = 0;
            }
        }
        String::new()
    }

    pub fn kill(&mut self) {
        if self.fd >= 0 {
            let _ = ipc::write_frame(
                self.fd,
                &proto::map(vec![("t", proto::text("stop"))]),
                MAX_FRAME_BYTES,
            );
            close_channel(self.fd);
            self.fd = NO_HANDLE;
        }
        self.child.terminate();
        let _ = self.child.wait();
    }

    fn run(
        &mut self,
        kind: &str,
        value: &Value,
        bridge: &mut dyn HostBridge,
    ) -> Result<i32, ClientFailure> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = proto::map(vec![
            ("t", proto::text(kind)),
            ("id", proto::int(id)),
            ("v", value.clone()),
        ]);
        if let Err(err) = ipc::write_frame(self.fd, &msg, MAX_FRAME_BYTES) {
            return Err(self.fail_io(err, kind));
        }

        let budget_ms = if kind == "init" {
            self.start_ms
        } else {
            self.timeout_ms
        }
        .saturating_add(self.host_call_ms);
        let mut calls = 0i32;
        let mut logged_bytes = 0usize;

        loop {
            let frame =
                match ipc::read_frame(self.fd, ipc::strict_limits(), MAX_FRAME_BYTES, budget_ms) {
                    Ok(f) => f,
                    Err(err) => return Err(self.fail_io(err, kind)),
                };
            match proto::type_of(&frame) {
                "done" => {
                    if proto::int_field(&frame, "id", -1) != id {
                        return Err(ClientFailure::new(
                            ClientError::Protocol,
                            "mismatched done id",
                        ));
                    }
                    return Ok(proto::int_field(&frame, "status", 0) as i32);
                }
                "failed" => {
                    let mut f = ClientFailure::new(
                        ClientError::CallFailed,
                        proto::text_field(&frame, "detail"),
                    );
                    f.code = proto::int_field(&frame, "error", 0) as i32;
                    return Err(f);
                }
                "log" => {
                    let line = proto::text_field(&frame, "line");
                    logged_bytes = logged_bytes.saturating_add(line.len());
                    if logged_bytes <= self.max_log_bytes {
                        bridge.log(line);
                    }
                }
                "call" => {
                    calls += 1;
                    let answer = if calls > self.max_calls {
                        proto::fail_response("limit", "too many host calls")
                    } else {
                        let req = frame.find("v").cloned().unwrap_or(Value::Null);
                        bridge.call(&req)
                    };
                    let reply = proto::map(vec![("t", proto::text("reply")), ("v", answer)]);
                    if let Err(err) = ipc::write_frame(self.fd, &reply, MAX_FRAME_BYTES) {
                        return Err(self.fail_io(err, "sending call reply"));
                    }
                }
                other => {
                    return Err(ClientFailure::new(
                        ClientError::Protocol,
                        format!("unexpected frame `{other}` during {kind}"),
                    ));
                }
            }
        }
    }

    fn fail_io(&mut self, err: IoError, context: &str) -> ClientFailure {
        if self.fd >= 0 {
            close_channel(self.fd);
            self.fd = NO_HANDLE;
        }
        let info = self.child.try_wait().unwrap_or_else(|| {
            self.child.terminate();
            self.child.wait()
        });
        Self::io_failure(err, info, context)
    }

    fn io_failure(err: IoError, info: ExitInfo, context: &str) -> ClientFailure {
        let mut f = match err {
            IoError::Timeout => {
                ClientFailure::new(ClientError::Timeout, format!("timeout {context}"))
            }
            IoError::Closed | IoError::Failed => {
                let kind = if info.signaled
                    && info.signal == sandbox_violation_signal()
                    && info.signal != 0
                {
                    ClientError::Sandbox
                } else {
                    ClientError::HostDied
                };
                ClientFailure::new(kind, format!("host died while {context}"))
            }
            IoError::TooLarge | IoError::Malformed => {
                ClientFailure::new(ClientError::Protocol, format!("bad frame while {context}"))
            }
        };
        f.signal = info.signal;
        f.exit_code = info.code;
        f
    }
}

impl Drop for HostClient {
    fn drop(&mut self) {
        self.kill();
    }
}

/// On-disk AOT compiled module cache keyed by engine version + SHA-256.
#[derive(Clone, Debug, Default)]
pub struct ModuleCache {
    pub directory: PathBuf,
    pub max_bytes: u64,
}

impl ModuleCache {
    #[must_use]
    pub fn key(engine: &str, wasm: &[u8]) -> String {
        let mut data = Vec::with_capacity(engine.len() + 1 + wasm.len());
        data.extend_from_slice(engine.as_bytes());
        data.push(0);
        data.extend_from_slice(wasm);
        sha256_hex(&data)
    }

    #[must_use]
    pub fn load(&self, engine: &str, wasm: &[u8]) -> Option<Vec<u8>> {
        if self.directory.as_os_str().is_empty() {
            return None;
        }
        let path = self
            .directory
            .join(format!("{}.cwasm", Self::key(engine, wasm)));
        fs::read(path).ok()
    }

    pub fn store(&self, engine: &str, wasm: &[u8], compiled: &[u8]) {
        if self.directory.as_os_str().is_empty() || compiled.is_empty() {
            return;
        }
        let _ = fs::create_dir_all(&self.directory);
        let path = self
            .directory
            .join(format!("{}.cwasm", Self::key(engine, wasm)));
        let _ = write_durable(&path, compiled);
    }

    pub fn clear(directory: &Path) {
        let _ = fs::remove_dir_all(directory);
    }
}
