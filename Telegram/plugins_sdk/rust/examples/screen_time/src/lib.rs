use freshgram::api::{Rows, SendOptions, SqlStatement};
use freshgram::events::{
    AppActivityEvent, ChatOpenedEvent, CommandEvent, DialogEvent, Format, InitInfo, MessageEvent,
    ReadEvent, SettingEvent, TimerEvent, TypingEvent, WindowEvent,
};
use freshgram::ui::{Button, ButtonStyle, Item, ListEntry, Page, Tab, WindowMode};
use freshgram::{Context, Result, SettingOption, Settings, SettingsSchema, Value, plugin};
use std::collections::{BTreeMap, BTreeSet};

const TICK_MS: i64 = 15_000;
const MAX_TICK_JUMP_SECS: i64 = 3_600;
const DASHBOARD_WINDOW_ID: &str = "dashboard";
const HEATMAP_BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SettingOption)]
pub enum Period {
    #[default]
    #[option(id = "today", label = "Today")]
    Today,
    #[option(id = "7d", label = "Last 7 days")]
    Last7Days,
    #[option(id = "30d", label = "Last 30 days")]
    Last30Days,
    #[option(id = "all", label = "All time")]
    AllTime,
}

impl Period {
    fn days(self) -> Option<i64> {
        match self {
            Self::Today => Some(1),
            Self::Last7Days => Some(7),
            Self::Last30Days => Some(30),
            Self::AllTime => None,
        }
    }

    fn as_id(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Last7Days => "7d",
            Self::Last30Days => "30d",
            Self::AllTime => "all",
        }
    }

    fn from_id(s: &str) -> Self {
        match s {
            "7d" => Self::Last7Days,
            "30d" => Self::Last30Days,
            "all" => Self::AllTime,
            _ => Self::Today,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Today => "Today",
            Self::Last7Days => "Last 7 days",
            Self::Last30Days => "Last 30 days",
            Self::AllTime => "All time",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SettingOption)]
pub enum ActivityFilter {
    #[default]
    #[option(id = "active", label = "Active only")]
    ActiveOnly,
    #[option(id = "idle", label = "Idle / AFK only")]
    IdleOnly,
    #[option(id = "all", label = "Active + Idle")]
    All,
}

impl ActivityFilter {
    fn as_id(self) -> &'static str {
        match self {
            Self::ActiveOnly => "active",
            Self::IdleOnly => "idle",
            Self::All => "all",
        }
    }

    fn from_id(s: &str) -> Self {
        match s {
            "idle" => Self::IdleOnly,
            "all" => Self::All,
            _ => Self::ActiveOnly,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::ActiveOnly => "Active",
            Self::IdleOnly => "Idle/AFK",
            Self::All => "All",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SettingOption)]
pub enum ChatTypeFilter {
    #[default]
    #[option(id = "all", label = "All chats")]
    All,
    #[option(id = "private", label = "Private DMs")]
    Private,
    #[option(id = "group", label = "Groups")]
    Group,
    #[option(id = "channel", label = "Channels")]
    Channel,
}

impl ChatTypeFilter {
    fn as_id(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Private => "private",
            Self::Group => "group",
            Self::Channel => "channel",
        }
    }

    fn from_id(s: &str) -> Self {
        match s {
            "private" => Self::Private,
            "group" => Self::Group,
            "channel" => Self::Channel,
            _ => Self::All,
        }
    }
}

#[derive(Clone, Debug, Default, Settings)]
#[settings(title = "Screen Time")]
pub struct Config {
    #[setting(select, label = "Default period")]
    pub period: Period,
    #[setting(select, label = "Activity filter")]
    pub activity_filter: ActivityFilter,
    #[setting(select, label = "Chat type filter")]
    pub chat_type_filter: ChatTypeFilter,
    #[setting(
        slider(min = 30, max = 600, step = 15),
        label = "AFK / idle threshold (sec)",
        default = 120
    )]
    pub afk_seconds: i64,
    #[setting(
        slider(min = 0, max = 480, step = 15),
        label = "Daily active limit (min, 0 = off)",
        default = 0
    )]
    pub daily_limit_minutes: i64,
    #[setting(
        slider(min = 0, max = 240, step = 10),
        label = "Per-chat daily limit (min, 0 = off)",
        default = 0
    )]
    pub per_chat_limit_minutes: i64,
    #[setting(
        slider(min = 7, max = 365, step = 7),
        label = "Keep history (days)",
        default = 90
    )]
    pub retention_days: i64,
}

#[derive(Default)]
pub struct ScreenTimePlugin {
    config: Config,
    focused: bool,
    last_tick_secs: i64,
    last_activity_secs: i64,
    active_chat: i64,
    active_topic: i64,
    active_chat_type: String,
    active_chat_title: String,
    expanded_chats: BTreeSet<i64>,
    show_all_chats: bool,
    dashboard_open: bool,
    notified_daily_day: String,
    notified_chats_today: BTreeSet<(String, i64)>,
}

struct ChatSummary {
    chat_id: i64,
    title: String,
    chat_type: String,
    active_ms: i64,
    idle_ms: i64,
    ignored: bool,
}

struct DashboardData {
    active_ms: i64,
    idle_ms: i64,
    hourly: [i64; 24],
    chats: Vec<ChatSummary>,
    topics: BTreeMap<i64, Vec<(i64, String, i64, i64)>>,
}

#[plugin(settings = config)]
impl ScreenTimePlugin {
    #[on_init]
    fn init(&mut self, ctx: &Context, _info: InitInfo) -> Result<()> {
        self.ensure_schema(ctx)?;
        let now = ctx.server_time().unwrap_or(0);
        self.focused = true;
        self.last_tick_secs = now;
        self.last_activity_secs = now;
        let _ = ctx.timers().set("tick", TICK_MS, true);
        let _ = self.prune_old(ctx, now);
        let _ = ctx.log("screen_time ready");
        Ok(())
    }

    #[on_app_focus]
    fn on_focus(&mut self, ctx: &Context) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.focused = true;
        self.last_tick_secs = now;
        self.last_activity_secs = now;
        Ok(())
    }

    #[on_app_blur]
    fn on_blur(&mut self, ctx: &Context) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.flush_elapsed(ctx, now);
        self.focused = false;
        self.last_tick_secs = now;
        Ok(())
    }

    #[on_app_activity]
    fn on_activity(&mut self, ctx: &Context, _ev: AppActivityEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.mark_active(ctx, now);
        Ok(())
    }

    #[on_chat_opened]
    fn on_chat_opened(&mut self, ctx: &Context, ev: ChatOpenedEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.flush_elapsed(ctx, now);
        self.focused = true;
        self.last_tick_secs = now;
        self.last_activity_secs = now;
        self.active_chat = ev.chat.get();
        self.active_topic = ev.topic.get();
        self.active_chat_type = if ev.chat_type.is_empty() {
            "other".to_string()
        } else {
            ev.chat_type
        };
        if !ev.chat_title.is_empty() {
            self.active_chat_title = ev.chat_title;
        } else {
            self.active_chat_title = format!("Chat #{}", self.active_chat);
        }
        let _ = self.upsert_meta(
            ctx,
            self.active_chat,
            &self.active_chat_title,
            &self.active_chat_type,
            self.active_topic,
            &ev.topic_title,
            now,
        );
        Ok(())
    }

    #[on_message]
    fn on_message(&mut self, ctx: &Context, ev: MessageEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        if ev.out {
            self.mark_active(ctx, now);
        } else if self.focused && ev.chat.get() == self.active_chat {
            self.flush_elapsed(ctx, now);
        }
        Ok(())
    }

    #[on_typing]
    fn on_typing(&mut self, ctx: &Context, _ev: TypingEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        if self.focused {
            self.flush_elapsed(ctx, now);
        }
        Ok(())
    }

    #[on_read]
    fn on_read(&mut self, ctx: &Context, ev: ReadEvent) -> Result<()> {
        if !ev.outbox {
            let now = ctx.server_time().unwrap_or(self.last_tick_secs);
            self.mark_active(ctx, now);
        }
        Ok(())
    }

    #[on_timer("tick")]
    fn on_tick(&mut self, ctx: &Context, _ev: TimerEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.flush_elapsed(ctx, now);
        self.check_limits(ctx, now);
        if self.dashboard_open {
            let page = self.build_dashboard_page(ctx, now);
            let _ = ctx.ui().update_window(DASHBOARD_WINDOW_ID, &page);
        }
        Ok(())
    }

    #[on_command(
        "screentime",
        description = "Open Screen Time dashboard or share summary"
    )]
    fn cmd_screentime(&mut self, ctx: &Context, ev: CommandEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.mark_active(ctx, now);
        let arg = ev.args.trim();
        if arg.eq_ignore_ascii_case("share") {
            let report = self.format_share_report(ctx, now);
            ctx.messages().send_with(
                ev.chat,
                &report,
                &SendOptions {
                    format: Format::Markdown,
                    ..SendOptions::default()
                },
            )?;
            return Ok(());
        }
        if arg.eq_ignore_ascii_case("ignore") {
            let ignored = self.toggle_ignore(ctx, ev.chat.get())?;
            let notice = if ignored {
                "Chat hidden from Screen Time stats"
            } else {
                "Chat restored to Screen Time stats"
            };
            ctx.ui().toast(notice)?;
            return Ok(());
        }
        if arg.eq_ignore_ascii_case("reset") {
            self.reset_all(ctx)?;
            ctx.ui().toast("Screen Time statistics cleared")?;
            return Ok(());
        }
        let page = self.build_dashboard_page(ctx, now);
        self.dashboard_open = true;
        ctx.ui()
            .window(DASHBOARD_WINDOW_ID, &page, WindowMode::Window)?;
        Ok(())
    }

    #[on_settings_open]
    fn on_settings_open(&mut self, ctx: &Context) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.flush_elapsed(ctx, now);
        let page = self.build_settings_page(ctx, now);
        ctx.ui().settings_page(&page)?;
        Ok(())
    }

    #[on_settings_change]
    fn on_settings_change(&mut self, ctx: &Context, ev: SettingEvent) -> Result<()> {
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        match ev.id.as_str() {
            "open_dashboard" => {
                let page = self.build_dashboard_page(ctx, now);
                self.dashboard_open = true;
                ctx.ui()
                    .window(DASHBOARD_WINDOW_ID, &page, WindowMode::Window)?;
                return Ok(());
            }
            "export_json" => {
                self.export_json(ctx, now)?;
                return Ok(());
            }
            "export_csv" => {
                self.export_csv(ctx, now)?;
                return Ok(());
            }
            "ask_reset" => {
                self.show_reset_dialog(ctx)?;
                return Ok(());
            }
            _ => {}
        }
        let page = self.build_settings_page(ctx, now);
        ctx.ui().settings_page(&page)?;
        Ok(())
    }

    #[on_window("dashboard")]
    fn on_window(&mut self, ctx: &Context, ev: WindowEvent) -> Result<()> {
        if ev.window != DASHBOARD_WINDOW_ID {
            return Ok(());
        }
        if ev.event_type == "window.close" {
            self.dashboard_open = false;
            return Ok(());
        }
        let now = ctx.server_time().unwrap_or(self.last_tick_secs);
        self.flush_elapsed(ctx, now);
        match ev.id.as_str() {
            "period" => {
                if let Some(s) = ev.value.as_str() {
                    self.config.period = Period::from_id(s);
                    let _ = self.config.save(ctx);
                }
            }
            "activity" => {
                if let Some(s) = ev.value.as_str() {
                    self.config.activity_filter = ActivityFilter::from_id(s);
                    let _ = self.config.save(ctx);
                }
            }
            "chat_type" => {
                if let Some(s) = ev.value.as_str() {
                    self.config.chat_type_filter = ChatTypeFilter::from_id(s);
                    let _ = self.config.save(ctx);
                }
            }
            "toggle_all" => {
                self.show_all_chats = !self.show_all_chats;
            }
            "export_json" => {
                self.export_json(ctx, now)?;
            }
            "export_csv" => {
                self.export_csv(ctx, now)?;
            }
            "reset" => {
                self.show_reset_dialog(ctx)?;
            }
            "close" => {
                self.dashboard_open = false;
                ctx.ui().close_window(DASHBOARD_WINDOW_ID)?;
                return Ok(());
            }
            id if id.starts_with("expand:") => {
                if let Ok(cid) = id.trim_start_matches("expand:").parse::<i64>()
                    && !self.expanded_chats.remove(&cid)
                {
                    self.expanded_chats.insert(cid);
                }
            }
            id if id.starts_with("ignore:") => {
                if let Ok(cid) = id.trim_start_matches("ignore:").parse::<i64>() {
                    let ignored = self.toggle_ignore(ctx, cid)?;
                    let msg = if ignored {
                        "Chat added to ignore filter"
                    } else {
                        "Chat removed from ignore filter"
                    };
                    let _ = ctx.ui().toast(msg);
                }
            }
            _ => {}
        }
        let page = self.build_dashboard_page(ctx, now);
        ctx.ui().update_window(DASHBOARD_WINDOW_ID, &page)?;
        Ok(())
    }

    #[on_dialog]
    fn on_dialog(&mut self, ctx: &Context, ev: DialogEvent) -> Result<()> {
        if ev.id == "confirm_reset" {
            self.reset_all(ctx)?;
            ctx.ui().close_dialog()?;
            ctx.ui().toast("Screen Time statistics cleared")?;
            if self.dashboard_open {
                let now = ctx.server_time().unwrap_or(self.last_tick_secs);
                let page = self.build_dashboard_page(ctx, now);
                let _ = ctx.ui().update_window(DASHBOARD_WINDOW_ID, &page);
            }
        } else if ev.id == "cancel_reset" {
            ctx.ui().close_dialog()?;
        }
        Ok(())
    }

    fn ensure_schema(&self, ctx: &Context) -> Result<()> {
        let stmts = [
            SqlStatement {
                sql: "CREATE TABLE IF NOT EXISTS daily_chat_stats (
                    day TEXT NOT NULL,
                    chat_id INTEGER NOT NULL,
                    topic_id INTEGER NOT NULL DEFAULT 0,
                    chat_type TEXT NOT NULL DEFAULT 'other',
                    active_ms INTEGER NOT NULL DEFAULT 0,
                    idle_ms INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (day, chat_id, topic_id)
                )"
                .to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "CREATE TABLE IF NOT EXISTS hourly_stats (
                    day TEXT NOT NULL,
                    hour INTEGER NOT NULL,
                    active_ms INTEGER NOT NULL DEFAULT 0,
                    idle_ms INTEGER NOT NULL DEFAULT 0,
                    PRIMARY KEY (day, hour)
                )"
                .to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "CREATE TABLE IF NOT EXISTS chat_meta (
                    chat_id INTEGER PRIMARY KEY,
                    title TEXT NOT NULL,
                    chat_type TEXT NOT NULL,
                    updated_at INTEGER NOT NULL
                )"
                .to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "CREATE TABLE IF NOT EXISTS topic_meta (
                    chat_id INTEGER NOT NULL,
                    topic_id INTEGER NOT NULL,
                    title TEXT NOT NULL,
                    PRIMARY KEY (chat_id, topic_id)
                )"
                .to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "CREATE TABLE IF NOT EXISTS ignored_chats (
                    chat_id INTEGER PRIMARY KEY
                )"
                .to_string(),
                params: Vec::new(),
            },
        ];
        ctx.sql().batch(&stmts)?;
        Ok(())
    }

    #[expect(clippy::too_many_arguments)]
    fn upsert_meta(
        &self,
        ctx: &Context,
        chat_id: i64,
        title: &str,
        chat_type: &str,
        topic_id: i64,
        topic_title: &str,
        now: i64,
    ) -> Result<()> {
        if chat_id == 0 {
            return Ok(());
        }
        let mut stmts = vec![SqlStatement {
            sql: "INSERT INTO chat_meta (chat_id, title, chat_type, updated_at)
                  VALUES (?, ?, ?, ?)
                  ON CONFLICT(chat_id) DO UPDATE SET
                    title = excluded.title,
                    chat_type = excluded.chat_type,
                    updated_at = excluded.updated_at"
                .to_string(),
            params: vec![
                Value::Int(chat_id),
                Value::from(title),
                Value::from(chat_type),
                Value::Int(now),
            ],
        }];
        if topic_id != 0 && !topic_title.is_empty() {
            stmts.push(SqlStatement {
                sql: "INSERT INTO topic_meta (chat_id, topic_id, title)
                      VALUES (?, ?, ?)
                      ON CONFLICT(chat_id, topic_id) DO UPDATE SET title = excluded.title"
                    .to_string(),
                params: vec![
                    Value::Int(chat_id),
                    Value::Int(topic_id),
                    Value::from(topic_title),
                ],
            });
        }
        ctx.sql().batch(&stmts)?;
        Ok(())
    }

    fn mark_active(&mut self, ctx: &Context, now: i64) {
        self.flush_elapsed(ctx, now);
        self.focused = true;
        self.last_tick_secs = now;
        self.last_activity_secs = now;
    }

    fn flush_elapsed(&mut self, ctx: &Context, now: i64) {
        if !self.focused || self.last_tick_secs <= 0 || now <= self.last_tick_secs {
            self.last_tick_secs = now;
            return;
        }
        let elapsed = now - self.last_tick_secs;
        // Ignore suspend/hibernate clock jumps so sleeping laptops never inflate screen time.
        if elapsed > MAX_TICK_JUMP_SECS {
            self.last_tick_secs = now;
            return;
        }
        let afk_cutoff = self.last_activity_secs + self.config.afk_seconds.max(15);
        let from = self.last_tick_secs;
        self.last_tick_secs = now;

        let active_end = afk_cutoff.clamp(from, now);
        let mut stmts = Vec::new();
        if active_end > from {
            self.push_interval_sql(&mut stmts, from, active_end, true);
        }
        if now > active_end {
            self.push_interval_sql(&mut stmts, active_end, now, false);
        }
        if !stmts.is_empty() {
            let _ = ctx.sql().batch(&stmts);
        }
    }

    fn push_interval_sql(
        &self,
        stmts: &mut Vec<SqlStatement>,
        mut cursor: i64,
        to: i64,
        is_active: bool,
    ) {
        let chat_type = if self.active_chat == 0 || self.active_chat_type.is_empty() {
            "other"
        } else {
            self.active_chat_type.as_str()
        };
        while cursor < to {
            let next_hour = (cursor / 3_600 + 1) * 3_600;
            let end = next_hour.min(to);
            let ms = (end - cursor) * 1_000;
            let day = day_key_from_unix(cursor);
            let hour = (cursor.rem_euclid(86_400)) / 3_600;
            let (active_ms, idle_ms) = if is_active { (ms, 0) } else { (0, ms) };

            stmts.push(SqlStatement {
                sql: "INSERT INTO daily_chat_stats (day, chat_id, topic_id, chat_type, active_ms, idle_ms)
                      VALUES (?, ?, ?, ?, ?, ?)
                      ON CONFLICT(day, chat_id, topic_id) DO UPDATE SET
                        active_ms = active_ms + excluded.active_ms,
                        idle_ms = idle_ms + excluded.idle_ms,
                        chat_type = excluded.chat_type"
                    .to_string(),
                params: vec![
                    Value::from(day.as_str()),
                    Value::Int(self.active_chat),
                    Value::Int(self.active_topic),
                    Value::from(chat_type),
                    Value::Int(active_ms),
                    Value::Int(idle_ms),
                ],
            });
            stmts.push(SqlStatement {
                sql: "INSERT INTO hourly_stats (day, hour, active_ms, idle_ms)
                      VALUES (?, ?, ?, ?)
                      ON CONFLICT(day, hour) DO UPDATE SET
                        active_ms = active_ms + excluded.active_ms,
                        idle_ms = idle_ms + excluded.idle_ms"
                    .to_string(),
                params: vec![
                    Value::from(day.as_str()),
                    Value::Int(hour),
                    Value::Int(active_ms),
                    Value::Int(idle_ms),
                ],
            });
            cursor = end;
        }
    }

    fn prune_old(&self, ctx: &Context, now: i64) -> Result<()> {
        let keep_days = self.config.retention_days.max(7);
        let cutoff = day_key_from_unix(now - keep_days * 86_400);
        ctx.sql().batch(&[
            SqlStatement {
                sql: "DELETE FROM daily_chat_stats WHERE day < ?".to_string(),
                params: vec![Value::from(cutoff.as_str())],
            },
            SqlStatement {
                sql: "DELETE FROM hourly_stats WHERE day < ?".to_string(),
                params: vec![Value::from(cutoff.as_str())],
            },
        ])?;
        Ok(())
    }

    fn check_limits(&mut self, ctx: &Context, now: i64) {
        let today = day_key_from_unix(now);
        if self.config.daily_limit_minutes > 0 && self.notified_daily_day != today {
            let limit_ms = self.config.daily_limit_minutes * 60_000;
            if let Ok(rows) = ctx.sql().run(
                "SELECT COALESCE(SUM(active_ms), 0) FROM daily_chat_stats WHERE day = ?",
                vec![Value::from(today.as_str())],
                1,
            ) {
                let total_active = first_i64(&rows);
                if total_active >= limit_ms {
                    self.notified_daily_day = today.clone();
                    let _ = ctx.ui().toast(&format!(
                        "Daily Screen Time limit reached ({})",
                        format_duration(total_active)
                    ));
                }
            }
        }
        if self.config.per_chat_limit_minutes > 0
            && self.active_chat != 0
            && !self
                .notified_chats_today
                .contains(&(today.clone(), self.active_chat))
        {
            let limit_ms = self.config.per_chat_limit_minutes * 60_000;
            if let Ok(rows) = ctx.sql().run(
                "SELECT COALESCE(SUM(active_ms), 0) FROM daily_chat_stats WHERE day = ? AND chat_id = ?",
                vec![Value::from(today.as_str()), Value::Int(self.active_chat)],
                1,
            ) {
                let chat_active = first_i64(&rows);
                if chat_active >= limit_ms {
                    self.notified_chats_today
                        .insert((today, self.active_chat));
                    let _ = ctx.ui().toast(&format!(
                        "Chat limit reached for {} ({})",
                        self.active_chat_title,
                        format_duration(chat_active)
                    ));
                }
            }
        }
    }

    fn toggle_ignore(&self, ctx: &Context, chat_id: i64) -> Result<bool> {
        let rows = ctx.sql().run(
            "SELECT 1 FROM ignored_chats WHERE chat_id = ?",
            vec![Value::Int(chat_id)],
            1,
        )?;
        if rows.rows.is_empty() {
            ctx.sql().run(
                "INSERT OR IGNORE INTO ignored_chats (chat_id) VALUES (?)",
                vec![Value::Int(chat_id)],
                1,
            )?;
            Ok(true)
        } else {
            ctx.sql().run(
                "DELETE FROM ignored_chats WHERE chat_id = ?",
                vec![Value::Int(chat_id)],
                1,
            )?;
            Ok(false)
        }
    }

    fn reset_all(&mut self, ctx: &Context) -> Result<()> {
        ctx.sql().batch(&[
            SqlStatement {
                sql: "DELETE FROM daily_chat_stats".to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "DELETE FROM hourly_stats".to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "DELETE FROM chat_meta".to_string(),
                params: Vec::new(),
            },
            SqlStatement {
                sql: "DELETE FROM topic_meta".to_string(),
                params: Vec::new(),
            },
        ])?;
        self.notified_daily_day.clear();
        self.notified_chats_today.clear();
        Ok(())
    }

    fn load_dashboard(&self, ctx: &Context, now: i64) -> DashboardData {
        let cutoff = self
            .config
            .period
            .days()
            .map(|d| day_key_from_unix(now - (d - 1) * 86_400));

        let ignored: BTreeSet<i64> = ctx
            .sql()
            .run("SELECT chat_id FROM ignored_chats", Vec::new(), 500)
            .map(|r| {
                r.rows
                    .iter()
                    .filter_map(|row| row.first().and_then(Value::as_i64))
                    .collect()
            })
            .unwrap_or_default();

        let (chat_sql, chat_params) = match &cutoff {
            Some(day) => (
                "SELECT d.chat_id, COALESCE(m.title, ''), d.chat_type, SUM(d.active_ms), SUM(d.idle_ms)
                 FROM daily_chat_stats d
                 LEFT JOIN chat_meta m ON m.chat_id = d.chat_id
                 WHERE d.day >= ?
                 GROUP BY d.chat_id, m.title, d.chat_type",
                vec![Value::from(day.as_str())],
            ),
            None => (
                "SELECT d.chat_id, COALESCE(m.title, ''), d.chat_type, SUM(d.active_ms), SUM(d.idle_ms)
                 FROM daily_chat_stats d
                 LEFT JOIN chat_meta m ON m.chat_id = d.chat_id
                 GROUP BY d.chat_id, m.title, d.chat_type",
                Vec::new(),
            ),
        };

        let mut active_total = 0i64;
        let mut idle_total = 0i64;
        let mut chats = Vec::new();
        if let Ok(rows) = ctx.sql().run(chat_sql, chat_params, 500) {
            for row in rows.rows {
                let cid = row.first().and_then(Value::as_i64).unwrap_or(0);
                let title = row.get(1).and_then(Value::as_str).unwrap_or("").to_string();
                let ctype = row
                    .get(2)
                    .and_then(Value::as_str)
                    .unwrap_or("other")
                    .to_string();
                let act = row.get(3).and_then(Value::as_i64).unwrap_or(0);
                let idl = row.get(4).and_then(Value::as_i64).unwrap_or(0);
                let is_ignored = ignored.contains(&cid);
                let type_ok = match self.config.chat_type_filter {
                    ChatTypeFilter::All => true,
                    ChatTypeFilter::Private => ctype == "private",
                    ChatTypeFilter::Group => ctype == "group",
                    ChatTypeFilter::Channel => ctype == "channel",
                };
                if !type_ok {
                    continue;
                }
                if !is_ignored {
                    active_total += act;
                    idle_total += idl;
                }
                if cid != 0 {
                    chats.push(ChatSummary {
                        chat_id: cid,
                        title: if title.is_empty() {
                            format!("Chat #{cid}")
                        } else {
                            title
                        },
                        chat_type: ctype,
                        active_ms: act,
                        idle_ms: idl,
                        ignored: is_ignored,
                    });
                }
            }
        }
        chats.sort_by(|a, b| {
            self.metric_of(b.active_ms, b.idle_ms)
                .cmp(&self.metric_of(a.active_ms, a.idle_ms))
        });

        let (hour_sql, hour_params) = match &cutoff {
            Some(day) => (
                "SELECT hour, SUM(active_ms), SUM(idle_ms) FROM hourly_stats WHERE day >= ? GROUP BY hour",
                vec![Value::from(day.as_str())],
            ),
            None => (
                "SELECT hour, SUM(active_ms), SUM(idle_ms) FROM hourly_stats GROUP BY hour",
                Vec::new(),
            ),
        };
        let mut hourly = [0i64; 24];
        if let Ok(rows) = ctx.sql().run(hour_sql, hour_params, 24) {
            for row in rows.rows {
                let h = row.first().and_then(Value::as_i64).unwrap_or(-1);
                if let Ok(idx) = usize::try_from(h)
                    && idx < 24
                {
                    let act = row.get(1).and_then(Value::as_i64).unwrap_or(0);
                    let idl = row.get(2).and_then(Value::as_i64).unwrap_or(0);
                    hourly[idx] = self.metric_of(act, idl);
                }
            }
        }

        let mut topics: BTreeMap<i64, Vec<(i64, String, i64, i64)>> = BTreeMap::new();
        let (topic_sql, topic_params) = match &cutoff {
            Some(day) => (
                "SELECT d.chat_id, d.topic_id, COALESCE(t.title, ''), SUM(d.active_ms), SUM(d.idle_ms)
                 FROM daily_chat_stats d
                 LEFT JOIN topic_meta t ON t.chat_id = d.chat_id AND t.topic_id = d.topic_id
                 WHERE d.day >= ? AND d.topic_id != 0
                 GROUP BY d.chat_id, d.topic_id, t.title",
                vec![Value::from(day.as_str())],
            ),
            None => (
                "SELECT d.chat_id, d.topic_id, COALESCE(t.title, ''), SUM(d.active_ms), SUM(d.idle_ms)
                 FROM daily_chat_stats d
                 LEFT JOIN topic_meta t ON t.chat_id = d.chat_id AND t.topic_id = d.topic_id
                 WHERE d.topic_id != 0
                 GROUP BY d.chat_id, d.topic_id, t.title",
                Vec::new(),
            ),
        };
        if let Ok(rows) = ctx.sql().run(topic_sql, topic_params, 500) {
            for row in rows.rows {
                let cid = row.first().and_then(Value::as_i64).unwrap_or(0);
                let tid = row.get(1).and_then(Value::as_i64).unwrap_or(0);
                let title = row.get(2).and_then(Value::as_str).unwrap_or("").to_string();
                let act = row.get(3).and_then(Value::as_i64).unwrap_or(0);
                let idl = row.get(4).and_then(Value::as_i64).unwrap_or(0);
                topics.entry(cid).or_default().push((
                    tid,
                    if title.is_empty() {
                        format!("Topic #{tid}")
                    } else {
                        title
                    },
                    act,
                    idl,
                ));
            }
        }

        DashboardData {
            active_ms: active_total,
            idle_ms: idle_total,
            hourly,
            chats,
            topics,
        }
    }

    fn metric_of(&self, active_ms: i64, idle_ms: i64) -> i64 {
        match self.config.activity_filter {
            ActivityFilter::ActiveOnly => active_ms,
            ActivityFilter::IdleOnly => idle_ms,
            ActivityFilter::All => active_ms + idle_ms,
        }
    }

    fn peak_hour_summary(hourly: &[i64; 24]) -> String {
        let mut best_hour = 0usize;
        let mut best_ms = 0i64;
        for (h, &ms) in hourly.iter().enumerate() {
            if ms > best_ms {
                best_ms = ms;
                best_hour = h;
            }
        }
        if best_ms > 0 {
            format!(
                "Peak hour: {best_hour:02}:00–{:02}:00 UTC · {}",
                (best_hour + 1) % 24,
                format_duration(best_ms)
            )
        } else {
            "No activity recorded for this period yet.".to_string()
        }
    }

    fn time_of_day_items(hourly: &[i64; 24]) -> Vec<Item> {
        let buckets = [
            ("Morning (06–12)", hourly[6..12].iter().sum::<i64>()),
            ("Afternoon (12–18)", hourly[12..18].iter().sum::<i64>()),
            ("Evening (18–24)", hourly[18..24].iter().sum::<i64>()),
            ("Night (00–06)", hourly[0..6].iter().sum::<i64>()),
        ];
        let total: i64 = buckets.iter().map(|(_, v)| *v).sum();
        let denom = total.max(1) as f64;
        buckets
            .into_iter()
            .map(|(label, ms)| {
                Item::progress(
                    format!("{label} · {}", format_duration(ms)),
                    (ms as f64) / denom,
                )
            })
            .collect()
    }

    fn chat_type_breakdown(&self, chats: &[ChatSummary]) -> Vec<Item> {
        let mut priv_ms = 0i64;
        let mut grp_ms = 0i64;
        let mut ch_ms = 0i64;
        for c in chats.iter().filter(|c| !c.ignored) {
            let m = self.metric_of(c.active_ms, c.idle_ms);
            match c.chat_type.as_str() {
                "private" => priv_ms += m,
                "group" => grp_ms += m,
                "channel" => ch_ms += m,
                _ => {}
            }
        }
        let total = priv_ms + grp_ms + ch_ms;
        if total <= 0 {
            return Vec::new();
        }
        let denom = total as f64;
        [
            ("Private DMs", priv_ms),
            ("Groups", grp_ms),
            ("Channels", ch_ms),
        ]
        .into_iter()
        .filter(|(_, ms)| *ms > 0)
        .map(|(label, ms)| {
            Item::progress(
                format!("{label} · {}", format_duration(ms)),
                (ms as f64) / denom,
            )
        })
        .collect()
    }

    fn kpi_row(active_ms: i64, idle_ms: i64, focus_pct: i64) -> Item {
        Item::row(vec![
            Item::column(vec![
                Item::text("ACTIVE").text_style("muted"),
                Item::text(format_duration(active_ms)).text_style("title"),
            ]),
            Item::column(vec![
                Item::text("IDLE / AFK").text_style("muted"),
                Item::text(format_duration(idle_ms)).text_style("title"),
            ]),
            Item::column(vec![
                Item::text("FOCUS").text_style("muted"),
                Item::text(format!("{focus_pct}%")).text_style("title"),
            ]),
        ])
    }

    fn focus_or_goal_progress(&self, active_ms: i64, total_ms: i64) -> Item {
        if self.config.daily_limit_minutes > 0 && self.config.period == Period::Today {
            let limit_ms = self.config.daily_limit_minutes * 60_000;
            let ratio = (active_ms as f64) / (limit_ms.max(1) as f64);
            Item::progress(
                format!(
                    "Daily limit · {} / {}",
                    format_duration(active_ms),
                    format_duration(limit_ms),
                ),
                ratio,
            )
        } else {
            let ratio = if total_ms > 0 {
                (active_ms as f64) / (total_ms as f64)
            } else {
                0.0
            };
            Item::progress(
                format!("Active focus · total {}", format_duration(total_ms)),
                ratio,
            )
        }
    }

    fn build_settings_page(&self, ctx: &Context, now: i64) -> Page {
        let data = self.load_dashboard(ctx, now);
        let total = data.active_ms + data.idle_ms;
        let ratio = if total > 0 {
            (data.active_ms * 100) / total
        } else {
            0
        };
        let mut summary_items = vec![
            Self::kpi_row(data.active_ms, data.idle_ms, ratio),
            self.focus_or_goal_progress(data.active_ms, total),
            Item::text(Self::peak_hour_summary(&data.hourly)).text_style("muted"),
        ];
        if let Some(top) = data.chats.iter().find(|c| !c.ignored) {
            let shown = self.metric_of(top.active_ms, top.idle_ms);
            summary_items.push(
                Item::text(format!(
                    "Most active: {} ({})",
                    top.title,
                    format_duration(shown)
                ))
                .text_style("muted"),
            );
        }
        Page::new("Screen Time")
            .item(Item::card_titled(
                format!("Summary — {}", self.config.period.label()),
                summary_items,
            ))
            .item(
                Item::button("open_dashboard", "Open Interactive Dashboard")
                    .icon("stats")
                    .style(ButtonStyle::Primary),
            )
            .header("Tracking & Limits")
            .item(
                Item::slider(
                    "afk_seconds",
                    "AFK / idle threshold (sec)",
                    self.config.afk_seconds,
                    30,
                    600,
                    15,
                )
                .hint("Time without clicks, scrolling, or typing before counting as Idle/AFK."),
            )
            .item(
                Item::slider(
                    "daily_limit_minutes",
                    "Daily active limit (min, 0 = off)",
                    self.config.daily_limit_minutes,
                    0,
                    480,
                    15,
                )
                .hint("Shows a notification when daily active time exceeds this limit."),
            )
            .item(
                Item::slider(
                    "per_chat_limit_minutes",
                    "Per-chat daily limit (min, 0 = off)",
                    self.config.per_chat_limit_minutes,
                    0,
                    240,
                    10,
                )
                .hint("Shows a notification when active time in a single chat exceeds this limit."),
            )
            .item(
                Item::slider(
                    "retention_days",
                    "Keep history (days)",
                    self.config.retention_days,
                    7,
                    365,
                    7,
                )
                .hint("Older rows are pruned automatically from local SQLite storage."),
            )
            .divider()
            .header("Data & Export")
            .item(Item::button("export_json", "Export JSON").icon("export"))
            .item(Item::button("export_csv", "Export CSV").icon("download"))
            .item(
                Item::button("ask_reset", "Reset Statistics")
                    .icon("delete")
                    .style(ButtonStyle::Danger),
            )
    }

    fn build_dashboard_page(&self, ctx: &Context, now: i64) -> Page {
        let data = self.load_dashboard(ctx, now);
        let total = data.active_ms + data.idle_ms;
        let ratio = if total > 0 {
            (data.active_ms * 100) / total
        } else {
            0
        };

        let period_tabs = Item::tabs(
            "period",
            self.config.period.as_id(),
            vec![
                Tab::new("today", "Today", Vec::new()),
                Tab::new("7d", "7 Days", Vec::new()),
                Tab::new("30d", "30 Days", Vec::new()),
                Tab::new("all", "All Time", Vec::new()),
            ],
        );

        let mut page = Page::new("Screen Time")
            .item(period_tabs)
            .item(Item::card_titled(
                format!(
                    "{} · {}",
                    self.config.period.label(),
                    self.config.activity_filter.label()
                ),
                vec![
                    Self::kpi_row(data.active_ms, data.idle_ms, ratio),
                    self.focus_or_goal_progress(data.active_ms, total),
                    Item::text(Self::peak_hour_summary(&data.hourly)).text_style("muted"),
                ],
            ))
            .item(Item::card_titled(
                "Time of Day (UTC)",
                Self::time_of_day_items(&data.hourly),
            ));

        if self.config.chat_type_filter == ChatTypeFilter::All {
            let breakdown = self.chat_type_breakdown(&data.chats);
            if !breakdown.is_empty() {
                page = page.item(Item::card_titled("By Chat Type", breakdown));
            }
        }

        page = page.item(Item::card_titled(
            "Filters",
            vec![
                Item::select(
                    "activity",
                    "Activity state",
                    self.config.activity_filter.as_id(),
                    &[
                        ("active", "Active only"),
                        ("idle", "Idle / AFK only"),
                        ("all", "Active + Idle"),
                    ],
                )
                .icon("hourglass"),
                Item::select(
                    "chat_type",
                    "Chat type",
                    self.config.chat_type_filter.as_id(),
                    &[
                        ("all", "All chats"),
                        ("private", "Private DMs"),
                        ("group", "Groups"),
                        ("channel", "Channels"),
                    ],
                )
                .icon("chats"),
            ],
        ));

        let visible: Vec<&ChatSummary> = data.chats.iter().filter(|c| !c.ignored).collect();
        let total_metric = self.metric_of(data.active_ms, data.idle_ms).max(1);
        page = page.header(format!("Top Chats ({})", visible.len()));
        if visible.is_empty() {
            page = page.item(
                Item::text("No screen time recorded for this filter yet.").text_style("muted"),
            );
        } else {
            let limit = if self.show_all_chats { 25 } else { 8 };
            let mut entries = Vec::new();
            for chat in visible.iter().take(limit) {
                let shown = self.metric_of(chat.active_ms, chat.idle_ms);
                let pct = ((shown * 100) / total_metric).clamp(0, 100);
                let has_topics = data.topics.contains_key(&chat.chat_id);
                let expanded = self.expanded_chats.contains(&chat.chat_id);
                let title = if expanded {
                    format!("▾ {}", chat.title)
                } else if has_topics {
                    format!("▸ {}", chat.title)
                } else {
                    chat.title.clone()
                };
                entries.push(
                    ListEntry::new(
                        format!("expand:{}", chat.chat_id),
                        title,
                        format!("{} · {pct}%", format_duration(shown)),
                    )
                    .icon(format!("peer:{}", chat.chat_id)),
                );
            }
            page = page.item(Item::list(entries));

            for chat in visible.iter().take(limit) {
                if !self.expanded_chats.contains(&chat.chat_id) {
                    continue;
                }
                let shown = self.metric_of(chat.active_ms, chat.idle_ms);
                let share = (shown as f64) / (total_metric as f64);
                let mut details = vec![Item::progress(
                    format!(
                        "Active {} · Idle {} · {}",
                        format_duration(chat.active_ms),
                        format_duration(chat.idle_ms),
                        chat.chat_type,
                    ),
                    share,
                )];
                if let Some(tlist) = data.topics.get(&chat.chat_id) {
                    for (_, tname, tact, tidl) in tlist.iter().take(6) {
                        let tms = self.metric_of(*tact, *tidl);
                        details.push(
                            Item::text(format!("Topic · {tname}: {}", format_duration(tms)))
                                .text_style("muted"),
                        );
                    }
                }
                details.push(
                    Item::button(
                        format!("ignore:{}", chat.chat_id),
                        format!("Hide «{}» from stats", chat.title),
                    )
                    .icon("hide")
                    .style(ButtonStyle::Danger),
                );
                page = page.item(Item::card_titled(chat.title.clone(), details));
            }

            if visible.len() > 8 {
                let (btn_icon, toggle_label) = if self.show_all_chats {
                    ("collapse", "Show top 8".to_string())
                } else {
                    ("expand", format!("Show all ({})", visible.len()))
                };
                page = page.item(Item::button("toggle_all", toggle_label).icon(btn_icon));
            }
        }

        let ignored: Vec<&ChatSummary> = data.chats.iter().filter(|c| c.ignored).collect();
        if !ignored.is_empty() {
            let restore_entries: Vec<ListEntry> = ignored
                .iter()
                .take(8)
                .map(|c| {
                    ListEntry::new(format!("ignore:{}", c.chat_id), c.title.clone(), "Restore")
                        .icon("show")
                })
                .collect();
            page = page.item(Item::card_titled(
                format!("Hidden Chats ({})", ignored.len()),
                vec![Item::list(restore_entries)],
            ));
        }

        page.button(Button::new("export_json", "Export JSON"))
            .button(Button::new("reset", "Reset").style(ButtonStyle::Danger))
            .button(Button::new("close", "Close").style(ButtonStyle::Primary))
    }

    fn show_reset_dialog(&self, ctx: &Context) -> Result<()> {
        let dialog = Page::new("Reset Screen Time?")
            .text("This permanently deletes all local Screen Time history from SQLite.")
            .button(Button::new("cancel_reset", "Cancel"))
            .button(Button::new("confirm_reset", "Delete all").style(ButtonStyle::Danger));
        ctx.ui().dialog(&dialog)
    }

    fn format_share_report(&self, ctx: &Context, now: i64) -> String {
        let data = self.load_dashboard(ctx, now);
        let total = data.active_ms + data.idle_ms;
        let ratio = if total > 0 {
            (data.active_ms * 100) / total
        } else {
            0
        };
        let mut out = format!(
            "**Screen Time ({})**\nActive: `{}` | Idle/AFK: `{}` | Total: `{}` ({ratio}% active)\nHeatmap: `{}`",
            self.config.period.label(),
            format_duration(data.active_ms),
            format_duration(data.idle_ms),
            format_duration(total),
            format_heatmap(&data.hourly),
        );
        let top: Vec<&ChatSummary> = data.chats.iter().filter(|c| !c.ignored).take(5).collect();
        if !top.is_empty() {
            out.push_str("\n\n**Top chats:**");
            for (i, c) in top.iter().enumerate() {
                let m = self.metric_of(c.active_ms, c.idle_ms);
                out.push_str(&format!(
                    "\n{}. {} — `{}`",
                    i + 1,
                    c.title,
                    format_duration(m)
                ));
            }
        }
        out
    }

    fn export_json(&self, ctx: &Context, now: i64) -> Result<()> {
        let data = self.load_dashboard(ctx, now);
        let mut items = String::from("[");
        for (i, c) in data.chats.iter().enumerate() {
            if i > 0 {
                items.push(',');
            }
            let escaped = c.title.replace('\\', "\\\\").replace('"', "\\\"");
            items.push_str(&format!(
                "{{\"chat_id\":{},\"title\":\"{}\",\"type\":\"{}\",\"active_ms\":{},\"idle_ms\":{},\"ignored\":{}}}",
                c.chat_id, escaped, c.chat_type, c.active_ms, c.idle_ms, c.ignored
            ));
        }
        items.push(']');
        let json = format!(
            "{{\"period\":\"{}\",\"active_ms\":{},\"idle_ms\":{},\"chats\":{}}}",
            self.config.period.as_id(),
            data.active_ms,
            data.idle_ms,
            items,
        );
        let c = *ctx;
        freshgram::spawn(async move {
            if c.files()
                .save("screen-time.json", json.into_bytes())
                .await
                .is_ok()
            {
                let _ = c.ui().toast("Exported screen-time.json");
            }
        });
        Ok(())
    }

    fn export_csv(&self, ctx: &Context, now: i64) -> Result<()> {
        let data = self.load_dashboard(ctx, now);
        let mut csv = String::from("chat_id,title,chat_type,active_ms,idle_ms,ignored\n");
        for c in &data.chats {
            let safe_title = c.title.replace('"', "\"\"");
            csv.push_str(&format!(
                "{},\"{}\",{},{},{},{}\n",
                c.chat_id, safe_title, c.chat_type, c.active_ms, c.idle_ms, c.ignored
            ));
        }
        let c = *ctx;
        freshgram::spawn(async move {
            if c.files()
                .save("screen-time.csv", csv.into_bytes())
                .await
                .is_ok()
            {
                let _ = c.ui().toast("Exported screen-time.csv");
            }
        });
        Ok(())
    }
}

fn first_i64(rows: &Rows) -> i64 {
    rows.rows
        .first()
        .and_then(|r| r.first())
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

fn format_duration(ms: i64) -> String {
    let total_secs = (ms / 1_000).max(0);
    let hours = total_secs / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}h {mins}m")
    } else if mins > 0 {
        format!("{mins}m {secs}s")
    } else {
        format!("{secs}s")
    }
}

fn format_heatmap(hourly: &[i64; 24]) -> String {
    let max = hourly.iter().copied().max().unwrap_or(0);
    let mut out = String::with_capacity(24 * 3);
    for &v in hourly {
        if v <= 0 || max <= 0 {
            out.push('·');
        } else {
            let idx = ((v * 7) / max).clamp(0, 7) as usize;
            out.push(HEATMAP_BLOCKS[idx]);
        }
    }
    out
}

/// Howard Hinnant's civil-from-days algorithm (UTC YYYY-MM-DD without chrono dependency).
fn day_key_from_unix(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}")
}
