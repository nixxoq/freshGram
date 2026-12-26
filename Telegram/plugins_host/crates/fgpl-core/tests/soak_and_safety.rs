use fgpl_cbor::{Value, proto};
use fgpl_core::broker::{
    Account, Chat, DataProvider, FetchError, FetchRequest, FetchResponse, Message, OutgoingMessage,
    SendResult, Transport,
};
use fgpl_core::host_client::HostConfig;
use fgpl_core::manager::{InstallOptions, ManagerConfig, ManagerServices, PluginManager};
use fgpl_core::manifest::OutgoingInfo;
use fgpl_core::permissions::GrantDecision;
use fgpl_sys::sandbox;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

fn host_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/fgpl_plugin_host")
}

fn tool_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/fgpl_tool")
}

fn sdk_example(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../plugins_sdk/rust/examples")
        .join(name)
}

fn build_fgpl(example: &str, out_path: &Path) -> Vec<u8> {
    let status = Command::new(tool_binary())
        .arg("build")
        .arg(sdk_example(example))
        .arg(out_path)
        .status()
        .expect("run fgpl_tool build");
    assert!(status.success(), "fgpl_tool build failed for {example}");
    std::fs::read(out_path).expect("read built .fgpl")
}

fn count_open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .map(Iterator::count)
        .unwrap_or(0)
}

fn self_rss_kib() -> u64 {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    0
}

struct MockEnv {
    clock: AtomicI64,
    sent: Mutex<Vec<String>>,
    toasts: Mutex<Vec<String>>,
    windows: Mutex<Vec<(String, Value)>>,
    settings_pages: Mutex<Vec<Value>>,
    draft: Mutex<String>,
    edits: Mutex<u32>,
    reacts: Mutex<u32>,
    deletes: Mutex<u32>,
}

impl MockEnv {
    fn new(start_secs: i64) -> Arc<Self> {
        Arc::new(Self {
            clock: AtomicI64::new(start_secs),
            sent: Mutex::new(Vec::new()),
            toasts: Mutex::new(Vec::new()),
            windows: Mutex::new(Vec::new()),
            settings_pages: Mutex::new(Vec::new()),
            draft: Mutex::new(String::new()),
            edits: Mutex::new(0),
            reacts: Mutex::new(0),
            deletes: Mutex::new(0),
        })
    }

    fn advance(&self, secs: i64) {
        self.clock.fetch_add(secs, Ordering::SeqCst);
    }
}

impl DataProvider for MockEnv {
    fn chats(&self, _limit: usize) -> Vec<Chat> {
        vec![
            Chat {
                id: 101,
                title: "Артем".to_string(),
                kind: "private".to_string(),
                ..Chat::default()
            },
            Chat {
                id: 202,
                title: "ирро".to_string(),
                kind: "group".to_string(),
                ..Chat::default()
            },
        ]
    }

    fn chat(&self, id: i64) -> Option<Chat> {
        self.chats(10).into_iter().find(|c| c.id == id)
    }

    fn history(
        &self,
        chat: i64,
        _limit: usize,
        _before: i64,
        _topic: i64,
        _from_user: i64,
    ) -> Vec<Message> {
        vec![Message {
            id: 500,
            chat,
            from: 101,
            date: self.clock.load(Ordering::SeqCst),
            text: "hi".to_string(),
            ..Message::default()
        }]
    }

    fn account(&self) -> Account {
        Account {
            id: 777,
            name: "QA Account".to_string(),
            username: "qa_tester".to_string(),
            premium: false,
            phone: String::new(),
        }
    }

    fn server_time(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn send_message(&self, msg: &OutgoingMessage) -> SendResult {
        self.sent.lock().expect("sent lock").push(msg.text.clone());
        SendResult {
            error: String::new(),
            local_id: -10,
            server_id: 9001,
        }
    }

    fn toast(&self, text: &str) {
        self.toasts
            .lock()
            .expect("toasts lock")
            .push(text.to_string());
    }

    fn custom_op(&self, op: &str, args: &Value) -> Option<Value> {
        match op {
            "composer.set_draft" => {
                *self.draft.lock().expect("draft lock") =
                    proto::text_field(args, "text").to_string();
                Some(proto::ok_response(Value::Null))
            }
            "composer.draft" => Some(proto::ok_response(proto::text(
                self.draft.lock().expect("draft lock").clone(),
            ))),
            "messages.edit" => {
                *self.edits.lock().expect("edits lock") += 1;
                Some(proto::ok_response(Value::Null))
            }
            "messages.react" => {
                *self.reacts.lock().expect("reacts lock") += 1;
                Some(proto::ok_response(Value::Null))
            }
            "messages.delete" => {
                *self.deletes.lock().expect("deletes lock") += 1;
                Some(proto::ok_response(Value::Null))
            }
            _ => None,
        }
    }
}

struct MockTransport;
impl Transport for MockTransport {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, FetchError> {
        Ok(FetchResponse {
            status: 200,
            headers: vec![("content-type".to_string(), "text/plain".to_string())],
            body: format!("mock ok for {}", request.host).into_bytes(),
        })
    }
}

#[test]
fn screen_time_tracks_active_vs_idle_blur_and_reports() {
    if !host_binary().exists() || !tool_binary().exists() || !sandbox::supported() {
        return;
    }
    let tmp = std::env::temp_dir().join(format!("fgpl_st_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    let archive = build_fgpl("screen_time", &tmp.join("screen_time.fgpl"));
    let env = MockEnv::new(1_735_000_000);
    let env_ui = Arc::clone(&env);

    let mut mgr = PluginManager::new(ManagerConfig {
        root: tmp.join("state"),
        host: HostConfig {
            path: host_binary().to_string_lossy().into_owned(),
            address_space_mb: 0,
            ..HostConfig::default()
        },
        services: ManagerServices {
            data: Some(Arc::clone(&env) as Arc<dyn DataProvider>),
            ui: Some(Arc::new(move |_pid, _acc, kind, payload| {
                if kind == "ui.window.show" || kind == "ui.window.update" {
                    env_ui
                        .windows
                        .lock()
                        .expect("win lock")
                        .push((kind.to_string(), payload.clone()));
                } else if kind == "ui.settings.set" {
                    env_ui
                        .settings_pages
                        .lock()
                        .expect("settings lock")
                        .push(payload.clone());
                }
                true
            })),
            ..ManagerServices::default()
        },
        ..ManagerConfig::default()
    });

    let rep = mgr
        .install(
            &archive,
            InstallOptions {
                accept_unsigned: true,
                ..InstallOptions::default()
            },
        )
        .expect("install screen_time");
    let granted: BTreeSet<String> = [
        "storage.private",
        "storage.sql",
        "app.activity",
        "chats.active",
        "chats.activity",
        "messages.read",
        "messages.send",
        "timers",
        "ui.command",
        "ui.settings_page",
        "ui.dialog",
        "ui.toast",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    mgr.grant(
        &rep.id,
        "acc1",
        &GrantDecision {
            granted,
            chats: None,
            folder: String::new(),
        },
    );
    mgr.set_enabled(&rep.id, true);

    // 1. Open "Артем" DM and interact actively for 60s, then leave idle for 240s
    // (default AFK threshold is 120s => 60 + 120 = 180s active, 120s idle).
    mgr.dispatch(
        "acc1",
        &proto::map(vec![
            ("type", proto::text("chat.opened")),
            ("chat", proto::int(101)),
            ("chat_title", proto::text("Артем")),
            ("chat_type", proto::text("private")),
        ]),
    );
    env.advance(60);
    mgr.dispatch(
        "acc1",
        &proto::map(vec![
            ("type", proto::text("app.activity")),
            ("kind", proto::text("wheel")),
        ]),
    );
    env.advance(240);
    // Blur window -> flushes 120s active + 120s idle; then stay blurred 600s (ignored).
    mgr.dispatch("acc1", &proto::map(vec![("type", proto::text("app.blur"))]));
    env.advance(600);

    // 2. Focus and open "ирро" group with topic 42 for 90s active.
    mgr.dispatch(
        "acc1",
        &proto::map(vec![("type", proto::text("app.focus"))]),
    );
    mgr.dispatch(
        "acc1",
        &proto::map(vec![
            ("type", proto::text("chat.opened")),
            ("chat", proto::int(202)),
            ("chat_title", proto::text("ирро")),
            ("chat_type", proto::text("group")),
            ("topic", proto::int(42)),
            ("topic_title", proto::text("Обсуждение")),
        ]),
    );
    env.advance(90);

    // 3. Simulate laptop sleep jump (7200s in one tick) -> must be ignored!
    env.advance(7_200);
    mgr.dispatch(
        "acc1",
        &proto::map(vec![("type", proto::text("app.activity"))]),
    );

    // 4. Open settings page, click "open_dashboard" button (regression test for settings.click),
    //    and verify select options use "value" + filter switching + expand work cleanly.
    assert!(mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![("type", proto::text("settings.open"))]),
    ));
    assert!(mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![
            ("type", proto::text("settings.click")),
            ("id", proto::text("open_dashboard")),
        ]),
    ));
    assert_eq!(
        env.windows.lock().expect("win lock").len(),
        1,
        "clicking open_dashboard in settings must open the dashboard window"
    );

    // Switch period tab, activity filter, chat_type filter, and expand chat 101.
    for (ev_type, id, val) in [
        ("window.change", "period", Some("7d")),
        ("window.change", "activity", Some("all")),
        ("window.change", "chat_type", Some("private")),
        ("window.click", "expand:101", None),
    ] {
        let mut fields = vec![
            ("type", proto::text(ev_type)),
            ("window", proto::text("dashboard")),
            ("id", proto::text(id)),
        ];
        if let Some(v) = val {
            fields.push(("value", proto::text(v)));
        }
        assert!(mgr.send(&rep.id, "acc1", &proto::map(fields)));
    }
    assert!(
        env.windows.lock().expect("win lock").len() >= 5,
        "expected dashboard window updates after tab/filter/expand interactions"
    );
    // Reset filters back to today/active/all before /screentime share report check.
    for (id, val) in [
        ("period", "today"),
        ("activity", "active"),
        ("chat_type", "all"),
    ] {
        assert!(mgr.send(
            &rep.id,
            "acc1",
            &proto::map(vec![
                ("type", proto::text("window.change")),
                ("window", proto::text("dashboard")),
                ("id", proto::text(id)),
                ("value", proto::text(val)),
            ]),
        ));
    }

    assert!(mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![
            ("type", proto::text("command")),
            ("name", proto::text("screentime")),
            ("args", proto::text("share")),
            ("chat", proto::int(101)),
        ]),
    ));
    let sent = env.sent.lock().expect("sent lock");
    assert_eq!(sent.len(), 1);
    let report = &sent[0];
    assert!(report.contains("Screen Time"), "report was: {report}");
    assert!(report.contains("Артем"), "missing Артем in: {report}");
    assert!(
        report.contains("Active: 3m 0s"),
        "expected 3m 0s active (sleep jump ignored), got: {report}"
    );
    assert!(
        report.contains("Idle/AFK: 2m 0s"),
        "expected 2m 0s idle, got: {report}"
    );

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn diagnostics_full_suite_and_crash_isolation() {
    if !host_binary().exists() || !tool_binary().exists() || !sandbox::supported() {
        return;
    }
    let tmp = std::env::temp_dir().join(format!("fgpl_diag_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    let archive = build_fgpl("diagnostics", &tmp.join("diagnostics.fgpl"));
    let env = MockEnv::new(1_735_000_000);

    let mut mgr = PluginManager::new(ManagerConfig {
        root: tmp.join("state"),
        host: HostConfig {
            path: host_binary().to_string_lossy().into_owned(),
            address_space_mb: 0,
            ..HostConfig::default()
        },
        services: ManagerServices {
            data: Some(Arc::clone(&env) as Arc<dyn DataProvider>),
            transport: Some(Arc::new(MockTransport)),
            ..ManagerServices::default()
        },
        ..ManagerConfig::default()
    });

    let rep = mgr
        .install(
            &archive,
            InstallOptions {
                accept_unsigned: true,
                ..InstallOptions::default()
            },
        )
        .expect("install diagnostics");
    let granted: BTreeSet<String> = [
        "storage.private",
        "storage.sql",
        "account.info",
        "chats.list",
        "chat.info",
        "messages.read",
        "messages.history",
        "messages.send",
        "messages.ids",
        "messages.edit",
        "messages.delete",
        "messages.transform_outgoing",
        "composer.draft",
        "net.fetch",
        "timers",
        "ui.command",
        "ui.settings_page",
        "ui.dialog",
        "ui.toast",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    mgr.grant(
        &rep.id,
        "acc1",
        &GrantDecision {
            granted,
            chats: None,
            folder: String::new(),
        },
    );
    mgr.set_enabled(&rep.id, true);

    // 1. Run full /diag self-test suite.
    assert!(mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![
            ("type", proto::text("command")),
            ("name", proto::text("diag")),
            ("args", proto::text("run")),
            ("chat", proto::int(101)),
        ]),
    ));
    {
        let sent = env.sent.lock().expect("sent lock");
        let report = sent.last().expect("diag report message");
        assert!(
            report.contains("Passed: 10 | Failed: 0"),
            "expected 0 failures in diagnostics report:\n{report}"
        );
        assert_eq!(*env.edits.lock().expect("edits"), 1);
        assert_eq!(*env.reacts.lock().expect("reacts"), 1);
        assert_eq!(*env.deletes.lock().expect("deletes"), 1);
    }

    // 2. Verify timer fires on pump().
    std::thread::sleep(std::time::Duration::from_millis(250));
    assert!(mgr.pump() >= 1);
    assert!(
        env.toasts
            .lock()
            .expect("toasts")
            .iter()
            .any(|t| t.contains("Diagnostics timer fired"))
    );

    // 3. Verify outgoing hook rewrite.
    let hooked = mgr.transform_outgoing(
        "acc1",
        &OutgoingInfo {
            chat: 101,
            text: "!diaghook hello world".to_string(),
            ..OutgoingInfo::default()
        },
    );
    assert_eq!(hooked.text, "[diag-hook] hello world");

    // 4. TORTURE: deliberate WASM trap -> isolated failure, auto-recovers cleanly!
    let trap_ok = mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![
            ("type", proto::text("command")),
            ("name", proto::text("diag")),
            ("args", proto::text("trap")),
            ("chat", proto::int(101)),
        ]),
    );
    assert!(!trap_ok, "intentional trap must fail the event");

    // 5. TORTURE: deliberate infinite loop -> epoch interruption kills only the host!
    let spin_ok = mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![
            ("type", proto::text("command")),
            ("name", proto::text("diag")),
            ("args", proto::text("spin")),
            ("chat", proto::int(101)),
        ]),
    );
    assert!(!spin_ok, "intentional spin must time out and fail");

    // 6. TORTURE: deliberate OOM loop -> WASM limiter catches it without crashing app!
    let alloc_ok = mgr.send(
        &rep.id,
        "acc1",
        &proto::map(vec![
            ("type", proto::text("command")),
            ("name", proto::text("diag")),
            ("args", proto::text("alloc")),
            ("chat", proto::int(101)),
        ]),
    );
    assert!(alloc_ok, "OOM try_reserve_exact should be caught cleanly");

    // 7. Recovery check: plugin still runs cleanly after trap + spin + alloc!
    let hooked_after = mgr.transform_outgoing(
        "acc1",
        &OutgoingInfo {
            chat: 101,
            text: "!diaghook recovered".to_string(),
            ..OutgoingInfo::default()
        },
    );
    assert_eq!(hooked_after.text, "[diag-hook] recovered");

    mgr.shutdown();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn soak_memory_rss_and_fd_leak_check() {
    if !host_binary().exists() || !tool_binary().exists() || !sandbox::supported() {
        return;
    }
    let tmp = std::env::temp_dir().join(format!("fgpl_soak_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir tmp");

    let st_archive = build_fgpl("screen_time", &tmp.join("screen_time.fgpl"));
    let env = MockEnv::new(1_735_000_000);

    let mut mgr = PluginManager::new(ManagerConfig {
        root: tmp.join("state"),
        host: HostConfig {
            path: host_binary().to_string_lossy().into_owned(),
            address_space_mb: 0,
            ..HostConfig::default()
        },
        services: ManagerServices {
            data: Some(Arc::clone(&env) as Arc<dyn DataProvider>),
            ..ManagerServices::default()
        },
        ..ManagerConfig::default()
    });

    let rep = mgr
        .install(
            &st_archive,
            InstallOptions {
                accept_unsigned: true,
                ..InstallOptions::default()
            },
        )
        .expect("install screen_time");
    let granted: BTreeSet<String> = [
        "storage.private",
        "storage.sql",
        "app.activity",
        "chats.active",
        "timers",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    mgr.grant(
        &rep.id,
        "acc1",
        &GrantDecision {
            granted,
            chats: None,
            folder: String::new(),
        },
    );
    mgr.set_enabled(&rep.id, true);

    // Warm up once so baseline FDs & SQLite page cache are allocated.
    mgr.dispatch(
        "acc1",
        &proto::map(vec![
            ("type", proto::text("chat.opened")),
            ("chat", proto::int(101)),
            ("chat_title", proto::text("Артем")),
            ("chat_type", proto::text("private")),
        ]),
    );
    let fds_before = count_open_fds();
    let rss_mid_start = self_rss_kib();

    // Deliver 2,000 events with SQLite writes and check RSS plateau.
    for i in 0..2_000i64 {
        env.advance(5);
        let ev = if i % 20 == 0 {
            proto::map(vec![
                ("type", proto::text("chat.opened")),
                (
                    "chat",
                    proto::int(if (i / 20) % 2 == 0 { 101 } else { 202 }),
                ),
                (
                    "chat_title",
                    proto::text(if (i / 20) % 2 == 0 {
                        "Артем"
                    } else {
                        "ирро"
                    }),
                ),
                (
                    "chat_type",
                    proto::text(if (i / 20) % 2 == 0 {
                        "private"
                    } else {
                        "group"
                    }),
                ),
            ])
        } else {
            proto::map(vec![
                ("type", proto::text("app.activity")),
                ("kind", proto::text("wheel")),
            ])
        };
        let d = mgr.dispatch("acc1", &ev);
        assert_eq!(d.failed, 0, "soak event {i} failed");
    }
    let _ = mgr.pump();
    let snap = mgr.snapshot();
    let host_rss_mb = snap.plugins[0].stats.memory_bytes / (1024 * 1024);
    assert!(
        host_rss_mb < 96,
        "sandboxed host RSS grew too large: {host_rss_mb} MiB"
    );

    // 15 full stop/restart cycles must not leak FDs or unbounded parent memory.
    for cycle in 0..15 {
        mgr.set_enabled(&rep.id, false);
        mgr.set_enabled(&rep.id, true);
        env.advance(10);
        let d = mgr.dispatch(
            "acc1",
            &proto::map(vec![
                ("type", proto::text("app.activity")),
                ("kind", proto::text("key")),
            ]),
        );
        assert_eq!(d.failed, 0, "reload cycle {cycle} failed");
    }

    mgr.shutdown();
    let fds_after = count_open_fds();
    let rss_after = self_rss_kib();
    assert!(
        fds_after <= fds_before + 2,
        "FD leak detected: before={fds_before} after={fds_after}"
    );
    assert!(
        rss_after < rss_mid_start + 32_768,
        "parent RSS grew suspiciously: start={rss_mid_start} KiB after={rss_after} KiB"
    );
    eprintln!(
        "SOAK OK: 2000 events + 15 reload cycles | host_rss={host_rss_mb} MiB | parent_rss={rss_mid_start}->{rss_after} KiB | fds={fds_before}->{fds_after}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
