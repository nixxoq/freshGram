use freshgram::api::{FetchOptions, SendOptions};
use freshgram::events::{
    CommandEvent, DialogEvent, Format, InitInfo, MessageEvent, OutgoingAction, OutgoingEdit,
    OutgoingEvent, SettingEvent, TimerEvent, WindowEvent,
};
use freshgram::ui::{Button, ButtonStyle, Item, Page, WindowMode};
use freshgram::{Context, MessageId, Result, Settings, SettingsSchema, Value, plugin};

#[derive(Clone, Debug, Default, Settings)]
#[settings(title = "Plugin Diagnostics")]
pub struct DiagSettings {
    #[setting(toggle, label = "Enable !diaghook outgoing rewrite", default = true)]
    pub hook_enabled: bool,
}

#[derive(Default)]
pub struct DiagnosticsPlugin {
    settings: DiagSettings,
    events_seen: u64,
    timers_fired: u64,
    last_report: String,
}

#[plugin(settings = settings)]
impl DiagnosticsPlugin {
    #[on_init]
    fn init(&mut self, ctx: &Context, _info: InitInfo) -> Result<()> {
        ctx.sql().run(
            "CREATE TABLE IF NOT EXISTS diag_kv (k TEXT PRIMARY KEY, v TEXT NOT NULL)",
            Vec::new(),
            1,
        )?;
        let _ = ctx.log("diagnostics ready");
        Ok(())
    }

    #[on_message]
    fn on_message(&mut self, _ctx: &Context, _ev: MessageEvent) -> Result<()> {
        self.events_seen += 1;
        Ok(())
    }

    #[on_timer("diag_ping")]
    fn on_timer(&mut self, ctx: &Context, _ev: TimerEvent) -> Result<()> {
        self.timers_fired += 1;
        let _ = ctx
            .ui()
            .toast(&format!("Diagnostics timer fired (#{})", self.timers_fired));
        Ok(())
    }

    #[on_outgoing]
    fn on_outgoing(&mut self, _ctx: &Context, ev: OutgoingEvent) -> Result<OutgoingAction> {
        if !self.settings.hook_enabled {
            return Ok(OutgoingAction::Keep);
        }
        if let Some(rest) = ev.text.strip_prefix("!diaghook ") {
            return Ok(OutgoingAction::Modify(OutgoingEdit {
                text: Some(format!("[diag-hook] {rest}")),
                ..OutgoingEdit::default()
            }));
        }
        Ok(OutgoingAction::Keep)
    }

    #[on_command(
        "diag",
        description = "Run plugin diagnostics (run|window|trap|spin|alloc)"
    )]
    fn cmd_diag(&mut self, ctx: &Context, ev: CommandEvent) -> Result<()> {
        match ev.args.trim() {
            "trap" => {
                // Intentional trap for crash-isolation verification.
                panic!("intentional diagnostics trap");
            }
            "spin" => {
                // Intentional infinite loop to verify Wasmtime epoch timeout kills only the host.
                let mut x = 0u64;
                loop {
                    x = x.wrapping_add(1);
                    std::hint::black_box(x);
                }
            }
            "alloc" => {
                // Intentional OOM to verify Wasmtime memory limiter catches growth cleanly.
                let mut chunks: Vec<Vec<u8>> = Vec::new();
                loop {
                    let mut v = Vec::new();
                    if v.try_reserve_exact(4 << 20).is_err() {
                        break;
                    }
                    v.resize(4 << 20, 0xaa);
                    chunks.push(v);
                }
                let _ = ctx.ui().toast("OOM guard tripped cleanly (no crash)");
                Ok(())
            }
            "window" => {
                let page = self.build_window_page();
                ctx.ui().window("diag_panel", &page, WindowMode::Window)
            }
            _ => {
                let report = self.run_suite(ctx, ev.chat);
                self.last_report.clone_from(&report);
                let _ = ctx.ui().toast("Diagnostics finished");
                ctx.messages().send_with(
                    ev.chat,
                    &report,
                    &SendOptions {
                        format: Format::Markdown,
                        ..SendOptions::default()
                    },
                )?;
                Ok(())
            }
        }
    }

    #[on_settings_open]
    fn on_settings_open(&mut self, ctx: &Context) -> Result<()> {
        let page = self.build_settings_page();
        ctx.ui().settings_page(&page)
    }

    #[on_settings_change]
    fn on_settings_change(&mut self, ctx: &Context, ev: SettingEvent) -> Result<()> {
        if ev.id == "open_window" {
            let page = self.build_window_page();
            ctx.ui().window("diag_panel", &page, WindowMode::Window)?;
            return Ok(());
        }
        if ev.id == "open_dialog" {
            let dialog = Page::new("Diagnostics Dialog")
                .text("Dialog IPC round-trip works!")
                .button(Button::new("ok", "OK").style(ButtonStyle::Primary));
            ctx.ui().dialog(&dialog)?;
            return Ok(());
        }
        let page = self.build_settings_page();
        ctx.ui().settings_page(&page)
    }

    #[on_dialog]
    fn on_dialog(&mut self, ctx: &Context, _ev: DialogEvent) -> Result<()> {
        ctx.ui().close_dialog()
    }

    #[on_window("diag_panel")]
    fn on_window(&mut self, ctx: &Context, ev: WindowEvent) -> Result<()> {
        if ev.id == "close" {
            ctx.ui().close_window("diag_panel")?;
        }
        Ok(())
    }

    fn run_suite(&mut self, ctx: &Context, chat: freshgram::ChatId) -> String {
        let mut lines = Vec::new();
        let mut passed = 0u32;
        let mut failed = 0u32;

        let mut check = |name: &str, ok: bool, detail: &str| {
            if ok {
                passed += 1;
                lines.push(format!("✅ **{name}**: {detail}"));
            } else {
                failed += 1;
                lines.push(format!("❌ **{name}**: {detail}"));
            }
        };

        // 1. Private KV storage
        let kv_ok = ctx.storage().set("diag_probe", &"ok").is_ok()
            && ctx
                .storage()
                .get::<String>("diag_probe")
                .ok()
                .flatten()
                .as_deref()
                == Some("ok")
            && ctx.storage().delete("diag_probe").is_ok();
        check("storage.private", kv_ok, "set/get/delete round-trip");

        // 2. SQLite + authorizer safety
        let sql_rw = ctx
            .sql()
            .run(
                "INSERT OR REPLACE INTO diag_kv (k, v) VALUES (?, ?)",
                vec![Value::from("k1"), Value::from("v1")],
                1,
            )
            .is_ok()
            && ctx
                .sql()
                .run(
                    "SELECT v FROM diag_kv WHERE k = ?",
                    vec![Value::from("k1")],
                    1,
                )
                .ok()
                .and_then(|r| {
                    r.rows
                        .first()
                        .and_then(|row| row.first())
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .as_deref()
                == Some("v1");
        let sql_blocked = ctx
            .sql()
            .run("ATTACH DATABASE ':memory:' AS x", Vec::new(), 1)
            .is_err();
        check(
            "storage.sql",
            sql_rw && sql_blocked,
            "CRUD ok & ATTACH blocked",
        );

        // 3. Timers
        let timer_ok = ctx.timers().set("diag_ping", 200, false).is_ok()
            && ctx
                .timers()
                .list()
                .is_ok_and(|l| l.iter().any(|t| t == "diag_ping"));
        check("timers", timer_ok, "scheduled diag_ping");

        // 4. App/Chat metadata reads
        let acc = ctx.account().info();
        check(
            "account.info",
            acc.is_ok(),
            &acc.map_or_else(
                |e| e.to_string(),
                |a| format!("id={} {}", a.id.get(), a.name),
            ),
        );
        let chats = ctx.chats().list(10);
        check(
            "chats.list",
            chats.is_ok(),
            &chats.map_or_else(|e| e.to_string(), |c| format!("{} chats", c.len())),
        );
        let info = ctx.chats().info(chat);
        check(
            "chat.info",
            info.is_ok(),
            &info.map_or_else(|e| e.to_string(), |c| format!("{} ({})", c.title, c.kind)),
        );
        let hist = ctx.messages().history(chat, 5, MessageId(0), None, None);
        check(
            "messages.history",
            hist.is_ok(),
            &hist.map_or_else(|e| e.to_string(), |m| format!("{} msgs", m.len())),
        );

        // 5. Draft read/write
        let draft_ok = ctx
            .composer()
            .set_draft(chat, "diag-draft-probe", false, Format::Plain, &[])
            .is_ok()
            && ctx.composer().draft(chat).is_ok()
            && ctx
                .composer()
                .set_draft(chat, "", false, Format::Plain, &[])
                .is_ok();
        check("composer.draft", draft_ok, "set/read/clear");

        // 6. Send -> edit -> react -> delete probe message
        let probe = ctx.messages().send_with(
            chat,
            "diag probe (will edit & delete)",
            &SendOptions::default(),
        );
        match probe {
            Ok(sent) if sent.id.is_some_and(|id| id.get() > 0) => {
                let msg_id = sent.id.unwrap_or(MessageId(0));
                let edited = ctx
                    .messages()
                    .edit(chat, msg_id, "diag probe edited", Format::Plain, &[])
                    .is_ok();
                let reacted = ctx.messages().react(chat, msg_id, "👍").is_ok();
                let deleted = ctx.messages().delete(chat, &[msg_id], true).is_ok();
                check(
                    "messages.lifecycle",
                    edited && reacted && deleted,
                    &format!(
                        "id={} edit={edited} react={reacted} del={deleted}",
                        msg_id.get()
                    ),
                );
            }
            Ok(sent) => {
                check(
                    "messages.lifecycle",
                    true,
                    &format!("sent local_id={:?} (no server_id)", sent.local_id),
                );
            }
            Err(e) => check("messages.lifecycle", false, &e.to_string()),
        }

        // 7. Network SSRF guard + HTTPS fetch
        let ssrf_blocked = ctx
            .net()
            .fetch("http://127.0.0.1:80/", &FetchOptions::default())
            .is_err();
        let https_res = ctx
            .net()
            .fetch("https://example.com/", &FetchOptions::default());
        check(
            "net.fetch",
            ssrf_blocked && https_res.is_ok(),
            &format!(
                "ssrf_blocked={ssrf_blocked}, https={}",
                https_res.map_or_else(|e| e.to_string(), |r| format!("HTTP {}", r.status))
            ),
        );

        format!(
            "**freshGram Rust Plugin Diagnostics**\nPassed: `{passed}` | Failed: `{failed}` | Events seen: `{}`\n\n{}",
            self.events_seen,
            lines.join("\n")
        )
    }

    fn build_settings_page(&self) -> Page {
        self.settings
            .to_page()
            .divider()
            .text(format!(
                "Events seen: {} | Timers fired: {}",
                self.events_seen, self.timers_fired
            ))
            .item(
                Item::button("open_window", "Open Diagnostics Window").style(ButtonStyle::Primary),
            )
            .item(Item::button("open_dialog", "Test Dialog"))
    }

    fn build_window_page(&self) -> Page {
        let summary = if self.last_report.is_empty() {
            "Run /diag in a test chat to populate a full report."
        } else {
            &self.last_report
        };
        Page::new("Plugin Diagnostics")
            .header("Live Status")
            .text(format!(
                "Events seen: {} | Timers fired: {}",
                self.events_seen, self.timers_fired
            ))
            .divider()
            .text(summary)
            .button(Button::new("close", "Close").style(ButtonStyle::Primary))
    }
}
