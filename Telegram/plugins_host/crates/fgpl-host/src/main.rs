use fgpl_cbor::{Value, proto};
use fgpl_runtime::{
    Bridge, Dispatch, DispatchKind, Dispatcher, Plugin, ProcessSpec, Runtime, RuntimeLimits,
    RuntimeOptions, VfsBuilder,
};
use fgpl_sys::ipc::{self, IoError, MAX_FRAME_BYTES};
use fgpl_sys::process::{Handle, NO_HANDLE};
use fgpl_sys::sandbox;
use std::process;
use std::time::Duration;

#[cfg(windows)]
const PLATFORM_NAME: &str = "windows";
#[cfg(target_os = "macos")]
const PLATFORM_NAME: &str = "macos";
#[cfg(not(any(windows, target_os = "macos")))]
const PLATFORM_NAME: &str = "linux";

#[cfg(windows)]
const SELFTEST_FILE: &str = r"C:\Windows\win.ini";
#[cfg(not(windows))]
const SELFTEST_FILE: &str = "/etc/passwd";

struct SocketBridge {
    fd: Handle,
}

impl Bridge for SocketBridge {
    fn call(&mut self, request: &Value) -> Value {
        let frame = proto::map(vec![("t", proto::text("call")), ("v", request.clone())]);
        if ipc::write_frame(self.fd, &frame, MAX_FRAME_BYTES).is_err() {
            process::exit(3);
        }
        let Ok(reply) = ipc::read_frame(self.fd, ipc::trusted_limits(), MAX_FRAME_BYTES, -1) else {
            process::exit(3);
        };
        match proto::type_of(&reply) {
            "reply" => reply.find("v").cloned().unwrap_or(Value::Null),
            "stop" => process::exit(0),
            _ => proto::map(vec![("error", proto::text("protocol"))]),
        }
    }

    fn log(&mut self, line: &str) {
        let frame = proto::map(vec![("t", proto::text("log")), ("line", proto::text(line))]);
        if ipc::write_frame(self.fd, &frame, MAX_FRAME_BYTES).is_err() {
            process::exit(3);
        }
    }
}

struct HostDispatcher {
    fd: Handle,
    open_id: i64,
}

impl Dispatcher for HostDispatcher {
    fn next(&mut self) -> Dispatch {
        loop {
            let Ok(frame) = ipc::read_frame(self.fd, ipc::trusted_limits(), MAX_FRAME_BYTES, -1)
            else {
                return Dispatch {
                    kind: DispatchKind::Stop,
                    id: -1,
                    value: Value::Null,
                };
            };
            match proto::type_of(&frame) {
                "stop" => {
                    return Dispatch {
                        kind: DispatchKind::Stop,
                        id: -1,
                        value: Value::Null,
                    };
                }
                t @ ("init" | "event") => {
                    self.open_id = proto::int_field(&frame, "id", 0);
                    return Dispatch {
                        kind: if t == "init" {
                            DispatchKind::Init
                        } else {
                            DispatchKind::Event
                        },
                        id: self.open_id,
                        value: frame.find("v").cloned().unwrap_or(Value::Null),
                    };
                }
                other => {
                    reply(
                        self.fd,
                        &proto::map(vec![
                            ("t", proto::text("protocol_error")),
                            ("detail", proto::text(other)),
                        ]),
                    );
                }
            }
        }
    }

    fn finished(&mut self, id: i64, status: i32) {
        reply(
            self.fd,
            &proto::map(vec![
                ("t", proto::text("done")),
                ("id", proto::int(id)),
                ("status", proto::int(i64::from(status))),
            ]),
        );
        if self.open_id == id {
            self.open_id = -1;
        }
    }
}

fn reply(fd: Handle, message: &Value) {
    if ipc::write_frame(fd, message, MAX_FRAME_BYTES).is_err() {
        process::exit(3);
    }
}

fn fatal(fd: Handle, detail: &str) -> ! {
    let _ = ipc::write_frame(
        fd,
        &proto::map(vec![
            ("t", proto::text("fatal")),
            ("detail", proto::text(detail)),
        ]),
        MAX_FRAME_BYTES,
    );
    process::exit(2);
}

fn limits_from(message: &Value) -> RuntimeLimits {
    let mut result = RuntimeLimits::default();
    let Some(limits) = message.find("limits") else {
        return result;
    };
    let mem = proto::int_field(limits, "memory", 0);
    if mem > 0 {
        result.memory_bytes = mem as u64;
    }
    let timeout = proto::int_field(limits, "timeout", 0);
    if timeout > 0 {
        result.call_timeout_ms = timeout as u32;
    }
    let start = proto::int_field(limits, "start", 0);
    if start > 0 {
        result.start_timeout_ms = start as u32;
    }
    let hosted = proto::int_field(limits, "hostcall", 0);
    if hosted > 0 {
        result.max_host_call_ms = hosted as u32;
    }
    let msg_bytes = proto::int_field(limits, "message", 0);
    if msg_bytes > 0 {
        result.max_message_bytes = msg_bytes as usize;
    }
    result
}

fn run_compiler(fd: Handle, runtime: &Runtime) -> ! {
    let Ok(frame) = ipc::read_frame(fd, ipc::trusted_limits(), MAX_FRAME_BYTES, -1) else {
        process::exit(3);
    };
    if proto::type_of(&frame) != "compile" {
        process::exit(3);
    }
    let Some(wasm) = frame.find("wasm").and_then(Value::as_bytes) else {
        reply(
            fd,
            &proto::map(vec![
                ("t", proto::text("compile_failed")),
                ("detail", proto::text("no module")),
            ]),
        );
        process::exit(0);
    };
    let compiled = match runtime.compile(wasm, &RuntimeLimits::default()) {
        Ok(bytes) => bytes,
        Err(err) => {
            reply(
                fd,
                &proto::map(vec![
                    ("t", proto::text("compile_failed")),
                    ("detail", proto::text(err.detail)),
                ]),
            );
            process::exit(0);
        }
    };
    const CHUNK: usize = 1 << 20;
    let total = compiled.len();
    let count = total.div_ceil(CHUNK);
    for i in 0..count {
        let from = i * CHUNK;
        let to = (from + CHUNK).min(total);
        reply(
            fd,
            &proto::map(vec![
                ("t", proto::text("compiled")),
                ("i", proto::int(i as i64)),
                ("n", proto::int(count as i64)),
                ("d", Value::Bytes(compiled[from..to].to_vec())),
            ]),
        );
    }
    reply(
        fd,
        &proto::map(vec![
            ("t", proto::text("compile_done")),
            ("total", proto::int(total as i64)),
        ]),
    );
    process::exit(0);
}

fn handle_load(fd: Handle, message: &Value, runtime: &Runtime) -> Option<Plugin> {
    let send_fail = |code: i64, detail: &str| {
        reply(
            fd,
            &proto::map(vec![
                ("t", proto::text("load_failed")),
                ("code", proto::int(code)),
                ("detail", proto::text(detail)),
            ]),
        );
    };
    let compiled_bytes = message.find("compiled").and_then(Value::as_bytes);
    let wasm_bytes = message.find("wasm").and_then(Value::as_bytes);
    let Some(bytes) = compiled_bytes.or(wasm_bytes) else {
        send_fail(-1, "the load message has no module");
        return None;
    };
    let mut proc_spec = ProcessSpec::default();
    for (key, target) in [("args", &mut proc_spec.args), ("env", &mut proc_spec.env)] {
        if let Some(items) = message.find(key).and_then(Value::as_array) {
            for item in items {
                if let Some(s) = item.as_text() {
                    target.push(s.to_string());
                }
            }
        }
    }
    let mut builder = VfsBuilder::new();
    if let Some(files) = message.find("files").and_then(Value::as_array) {
        for entry in files {
            let path = proto::text_field(entry, "p");
            let Some(content) = entry.find("d").and_then(Value::as_bytes) else {
                send_fail(-2, &format!("bad file entry: {path}"));
                return None;
            };
            if builder.add_file(path, content.to_vec()).is_err() {
                send_fail(-2, &format!("bad file entry: {path}"));
                return None;
            }
        }
    }
    let bridge = Box::new(SocketBridge { fd });
    let limits = limits_from(message);
    let vfs = builder.finish();
    let loaded = if compiled_bytes.is_some() {
        runtime.load_compiled(bytes, bridge, limits, vfs, proc_spec)
    } else {
        runtime.load(bytes, bridge, limits, vfs, proc_spec)
    };
    match loaded {
        Ok(plugin) => {
            reply(fd, &proto::map(vec![("t", proto::text("loaded"))]));
            Some(plugin)
        }
        Err(err) => {
            send_fail(i64::from(err.error as u8), &err.detail);
            None
        }
    }
}

fn handle_call(fd: Handle, message: &Value, plugin: &mut Plugin, is_init: bool) {
    let id = proto::int_field(message, "id", 0);
    let input = message.find("v").cloned().unwrap_or(Value::Null);
    let result = if is_init {
        plugin.init(&input)
    } else {
        plugin.deliver(&input)
    };
    match result {
        Ok(status) => reply(
            fd,
            &proto::map(vec![
                ("t", proto::text("done")),
                ("id", proto::int(id)),
                ("status", proto::int(i64::from(status))),
            ]),
        ),
        Err(err) => reply(
            fd,
            &proto::map(vec![
                ("t", proto::text("failed")),
                ("id", proto::int(id)),
                ("error", proto::int(i64::from(err as u8))),
                ("detail", proto::text(plugin.last_error())),
            ]),
        ),
    }
}

fn run_selftest(fd: Handle, selftest: &str, selftest_file: &str, address_space_mb: u64) {
    match selftest {
        "open" => {
            if std::fs::File::open(selftest_file).is_ok() {
                reply(
                    fd,
                    &proto::map(vec![("t", proto::text("selftest_survived"))]),
                );
            }
        }
        "spawn" => {
            #[cfg(windows)]
            let ok = process::Command::new(r"C:\Windows\System32\cmd.exe")
                .args(["/c", "exit", "0"])
                .status()
                .is_ok();
            #[cfg(not(windows))]
            let ok = process::Command::new("/bin/sh")
                .args(["-c", "exit 0"])
                .status()
                .is_ok();
            if ok {
                reply(
                    fd,
                    &proto::map(vec![("t", proto::text("selftest_survived"))]),
                );
            }
        }
        "alloc" => {
            let target_mb = address_space_mb.max(256) * 2;
            let mut blocks: Vec<Vec<u8>> = Vec::new();
            let mut done = 0u64;
            while done < target_mb {
                let mut block = Vec::new();
                if block.try_reserve_exact(64 << 20).is_err() {
                    return;
                }
                block.resize(64 << 20, 1);
                blocks.push(block);
                std::thread::sleep(Duration::from_millis(50));
                done += 64;
            }
            reply(
                fd,
                &proto::map(vec![("t", proto::text("selftest_survived"))]),
            );
        }
        "spin" => {
            let mut counter = 0u64;
            loop {
                counter = counter.wrapping_add(1);
                std::hint::black_box(counter);
            }
        }
        "env" => {
            let count = std::env::vars_os().count() as i64;
            reply(
                fd,
                &proto::map(vec![
                    ("t", proto::text("selftest_env")),
                    ("count", proto::int(count)),
                ]),
            );
        }
        "hang" => loop {
            std::thread::sleep(Duration::from_secs(1));
        },
        _ => {}
    }
}

fn main() {
    let mut fd: Handle = NO_HANDLE;
    let mut layers = sandbox::LAYERS_ALL;
    let mut selftest = String::new();
    let mut selftest_file = SELFTEST_FILE.to_string();
    let mut compile_only = false;
    let mut address_space_mb = 0u64;
    let mut cpu_seconds = 0u64;
    let mut runtime_options = RuntimeOptions::default();

    for arg in std::env::args().skip(1) {
        if let Some(v) = arg.strip_prefix("--ipc-fd=") {
            fd = v.parse::<Handle>().unwrap_or(NO_HANDLE);
        } else if cfg!(feature = "unsandboxed-test-host") && arg == "--layers=none" {
            layers = 0;
        } else if arg.starts_with("--layers=") {
            process::exit(64);
        } else if let Some(v) = arg.strip_prefix("--address-space-mb=") {
            address_space_mb = v.parse::<u64>().unwrap_or(0);
        } else if let Some(v) = arg.strip_prefix("--reservation-mb=") {
            let mb = v.parse::<u64>().unwrap_or(0);
            runtime_options.memory_reservation = mb << 20;
            runtime_options.memory_guard = 64 << 10;
        } else if let Some(v) = arg.strip_prefix("--cpu-seconds=") {
            cpu_seconds = v.parse::<u64>().unwrap_or(0);
        } else if arg == "--compile-only" {
            compile_only = true;
        } else if arg == "--winch" {
            runtime_options.baseline_compiler = true;
        } else if let Some(v) = arg.strip_prefix("--selftest=") {
            selftest = v.to_string();
        } else if let Some(v) = arg.strip_prefix("--selftest-file=") {
            selftest_file = v.to_string();
        }
    }

    if fd < 3 {
        process::exit(64);
    }

    let sb_opts = sandbox::Options {
        ipc_fd: fd,
        layers,
        address_space_bytes: address_space_mb << 20,
        cpu_seconds,
        ..sandbox::Options::default()
    };

    let restricted = match sandbox::restrict(&sb_opts, sandbox::Report::default()) {
        Ok(report) => report,
        Err(err) => fatal(fd, &err),
    };

    let runtime = match Runtime::new(&runtime_options) {
        Ok(rt) => rt,
        Err(err) => fatal(fd, &err),
    };

    let report = match sandbox::lock(&sb_opts, restricted) {
        Ok(r) => r,
        Err(err) => fatal(fd, &err),
    };

    if layers == sandbox::LAYERS_ALL && !report.complete() {
        fatal(fd, "the sandbox is incomplete");
    }

    reply(
        fd,
        &proto::map(vec![
            ("t", proto::text("hello")),
            ("fs", proto::bool_val(report.filesystem)),
            ("proc", proto::bool_val(report.processes)),
            ("limits", proto::bool_val(report.limits)),
            ("platform", proto::text(PLATFORM_NAME)),
            ("landlock_abi", proto::int(i64::from(report.landlock_abi))),
            ("landlock", proto::bool_val(report.landlock)),
            ("seccomp", proto::bool_val(report.seccomp)),
            ("rlimits", proto::bool_val(report.rlimits)),
            ("engine", proto::text(Runtime::engine_version())),
        ]),
    );

    if !selftest.is_empty() {
        run_selftest(fd, &selftest, &selftest_file, address_space_mb);
    }

    if compile_only {
        run_compiler(fd, &runtime);
    }

    let mut plugin: Option<Plugin> = None;
    loop {
        let frame = match ipc::read_frame(fd, ipc::trusted_limits(), MAX_FRAME_BYTES, -1) {
            Ok(f) => f,
            Err(IoError::Closed) => process::exit(0),
            Err(_) => process::exit(3),
        };
        match proto::type_of(&frame) {
            "stop" => process::exit(0),
            "load" => {
                plugin = handle_load(fd, &frame, &runtime);
                if let Some(ref mut active) = plugin
                    && active.is_command()
                {
                    let res = active.run_command(Box::new(HostDispatcher { fd, open_id: -1 }));
                    if let Err(err) = res {
                        reply(
                            fd,
                            &proto::map(vec![
                                ("t", proto::text("failed")),
                                ("id", proto::int(0)),
                                ("error", proto::int(i64::from(err as u8))),
                                ("detail", proto::text(active.last_error())),
                            ]),
                        );
                    }
                }
            }
            t @ ("init" | "event") => {
                if let Some(ref mut active) = plugin {
                    handle_call(fd, &frame, active, t == "init");
                } else {
                    reply(
                        fd,
                        &proto::map(vec![
                            ("t", proto::text("protocol_error")),
                            ("detail", proto::text(t)),
                        ]),
                    );
                }
            }
            other => {
                reply(
                    fd,
                    &proto::map(vec![
                        ("t", proto::text("protocol_error")),
                        ("detail", proto::text(other)),
                    ]),
                );
            }
        }
    }
}
