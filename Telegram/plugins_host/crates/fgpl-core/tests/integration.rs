use fgpl_cbor::proto;
use fgpl_core::host_client::{HostClient, HostConfig, LoadRequest};
use fgpl_core::manager::{InstallOptions, ManagerConfig, PluginManager};
use fgpl_core::permissions::GrantDecision;
use fgpl_sys::sandbox;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

fn host_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/fgpl_plugin_host")
}

fn tool_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/fgpl_tool")
}

fn counter_wasm() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../plugins_sdk/rust/target/wasm32-unknown-unknown/release/counter.wasm")
}

#[test]
fn host_refuses_without_ipc_channel() {
    let bin = host_binary();
    if !bin.exists() {
        return;
    }
    let status = Command::new(&bin).status().expect("spawn host");
    assert_eq!(status.code(), Some(64));
}

#[test]
fn sandboxed_host_blocks_spawn_and_clears_env() {
    let bin = host_binary();
    if !bin.exists() || !sandbox::supported() {
        return;
    }

    let spawn_cfg = HostConfig {
        path: bin.to_string_lossy().into_owned(),
        selftest: "spawn".to_string(),
        address_space_mb: 0,
        ..HostConfig::default()
    };
    if let Ok(mut client) = HostClient::start(&spawn_cfg)
        && let Ok(frame) = client.wait_for(300)
    {
        assert_ne!(proto::type_of(&frame), "selftest_survived");
    }

    let env_cfg = HostConfig {
        path: bin.to_string_lossy().into_owned(),
        selftest: "env".to_string(),
        address_space_mb: 0,
        ..HostConfig::default()
    };
    let mut client = HostClient::start(&env_cfg).expect("start host for env selftest");
    let frame = client.wait_for(500).expect("receive selftest_env frame");
    assert_eq!(proto::type_of(&frame), "selftest_env");
    assert_eq!(proto::int_field(&frame, "count", -1), 0);
}

#[test]
fn sandboxed_host_runs_counter_wasm_and_blocks_escapes() {
    let bin = host_binary();
    let wasm_path = counter_wasm();
    if !bin.exists() || !wasm_path.exists() || !sandbox::supported() {
        return;
    }

    // 1. Verify sandbox blocks /etc/passwd open inside the host process.
    let mut open_cfg = HostConfig {
        path: bin.to_string_lossy().into_owned(),
        selftest: "open".to_string(),
        address_space_mb: 0,
        ..HostConfig::default()
    };
    if let Ok(mut client) = HostClient::start(&open_cfg) {
        assert!(client.sandbox().landlock);
        assert!(client.sandbox().seccomp);
        assert!(client.sandbox().rlimits);
        // If selftest survived it would send `selftest_survived`; sandbox kills or refuses open.
        if let Ok(frame) = client.wait_for(200) {
            assert_ne!(proto::type_of(&frame), "selftest_survived");
        }
    }
    open_cfg.selftest.clear();

    // 2. Verify sandboxed host executes counter.wasm end-to-end.
    let mut client = HostClient::start(&open_cfg).expect("start sandboxed fgpl_plugin_host");
    let wasm = std::fs::read(&wasm_path).expect("read counter.wasm");
    let req = LoadRequest {
        wasm,
        ..LoadRequest::default()
    };
    client
        .load(&req)
        .expect("load counter.wasm in sandboxed host");

    struct TestBridge {
        count: i64,
        logs: Vec<String>,
    }
    impl fgpl_core::host_client::HostBridge for TestBridge {
        fn call(&mut self, request: &fgpl_cbor::Value) -> fgpl_cbor::Value {
            let op = proto::text_field(request, "op");
            let args = request.find("a");
            match op {
                "log" => {
                    if let Some(t) = args
                        .and_then(|a| a.find("text"))
                        .and_then(fgpl_cbor::Value::as_text)
                    {
                        self.logs.push(t.to_string());
                    }
                    proto::ok_response(fgpl_cbor::Value::Null)
                }
                "storage.get" => {
                    let key = args
                        .and_then(|a| a.find("key"))
                        .and_then(fgpl_cbor::Value::as_text)
                        .unwrap_or("");
                    if key == "count" && self.count > 0 {
                        proto::ok_response(proto::int(self.count))
                    } else {
                        proto::ok_response(fgpl_cbor::Value::Null)
                    }
                }
                "storage.set" => {
                    if args
                        .and_then(|a| a.find("key"))
                        .and_then(fgpl_cbor::Value::as_text)
                        == Some("count")
                    {
                        self.count = args
                            .and_then(|a| a.find("value"))
                            .and_then(fgpl_cbor::Value::as_int)
                            .unwrap_or(0);
                    }
                    proto::ok_response(fgpl_cbor::Value::Null)
                }
                _ => proto::fail_response("denied", "nope"),
            }
        }
        fn log(&mut self, line: &str) {
            self.logs.push(line.to_string());
        }
    }

    let mut bridge = TestBridge {
        count: 0,
        logs: Vec::new(),
    };
    assert_eq!(
        client
            .init(&proto::map(vec![]), &mut bridge)
            .expect("init counter"),
        0
    );
    for i in 1..=3 {
        let ev = proto::map(vec![
            ("type", proto::text("message.new")),
            ("chat", proto::int(42)),
        ]);
        assert_eq!(client.deliver(&ev, &mut bridge).expect("deliver event"), i);
    }
    assert_eq!(bridge.count, 3);
    assert!(bridge.logs.iter().any(|l| l == "counter ready"));
}

#[test]
fn tool_build_and_manager_install_round_trip() {
    let tool = tool_binary();
    let host = host_binary();
    if !tool.exists() || !host.exists() || !sandbox::supported() {
        return;
    }
    let tmp = std::env::temp_dir().join(format!("fgpl_e2e_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("create tmp dir");

    let hello_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../plugins_sdk/rust/examples/hello");
    let out_pkg = tmp.join("hello.fgpl");
    let out_manifest = tmp.join("manifest.json");

    let status = Command::new(&tool)
        .arg("build")
        .arg(&hello_dir)
        .arg(&out_pkg)
        .arg("--emit-manifest")
        .arg(&out_manifest)
        .status()
        .expect("run fgpl_tool build");
    assert!(status.success(), "fgpl_tool build failed");
    let manifest_text = std::fs::read_to_string(&out_manifest).expect("read emitted manifest");
    assert!(manifest_text.contains("\"com.example.hello\""));
    assert!(manifest_text.contains("\"settingsPage\":true"));

    let verify_status = Command::new(&tool)
        .arg("verify")
        .arg(&out_pkg)
        .status()
        .expect("run fgpl_tool verify");
    assert!(verify_status.success(), "fgpl_tool verify failed");

    let archive = std::fs::read(&out_pkg).expect("read hello.fgpl");
    let mut mgr = PluginManager::new(ManagerConfig {
        root: tmp.join("state"),
        host: HostConfig {
            path: host.to_string_lossy().into_owned(),
            address_space_mb: 0,
            ..HostConfig::default()
        },
        ..ManagerConfig::default()
    });
    let report = mgr
        .install(
            &archive,
            InstallOptions {
                accept_unsigned: true,
                ..InstallOptions::default()
            },
        )
        .expect("install built hello.fgpl");
    assert_eq!(report.id, "com.example.hello");

    let granted: BTreeSet<String> = [
        "messages.read",
        "messages.send",
        "storage.private",
        "ui.command",
        "ui.toast",
        "ui.settings_page",
        "ui.dialog",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    mgr.grant(
        &report.id,
        "acc1",
        &GrantDecision {
            granted,
            chats: None,
            folder: String::new(),
        },
    );
    mgr.set_enabled(&report.id, true);

    let msg_ev = proto::map(vec![
        ("type", proto::text("message.new")),
        ("chat", proto::int(100)),
        ("out", proto::bool_val(false)),
    ]);
    let dispatched = mgr.dispatch("acc1", &msg_ev);
    assert_eq!(dispatched.delivered, 1);

    let snap = mgr.snapshot();
    assert_eq!(snap.plugins.len(), 1);
    assert!(snap.wants("message.new"));
    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}
