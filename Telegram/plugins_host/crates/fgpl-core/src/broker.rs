use crate::database::Database;
use crate::host_client::HostBridge;
use crate::net_policy::validate_url;
use crate::permissions::Grants;
use crate::storage::{SetResult, Storage};
use crate::text_markup::{TextEntity, parse_html, parse_markdown};
use crate::ui_tree::{valid_window_id, validate_badges, validate_page};
use fgpl_cbor::{Limits, Value, proto};
use fgpl_sys::folder::{self, WriteMode};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub const API_VERSION: i64 = 9;
pub const SERVICE_CHAT: i64 = 777_000;

#[derive(Clone, Debug, Default)]
pub struct Chat {
    pub id: i64,
    pub title: String,
    pub kind: String,
    pub unread: i64,
    pub pinned: bool,
    pub secret: bool,
    pub archived: bool,
}

impl Chat {
    #[must_use]
    pub fn restricted(&self) -> bool {
        self.secret || self.kind == "self"
    }
}

#[derive(Clone, Debug, Default)]
pub struct Message {
    pub id: i64,
    pub chat: i64,
    pub from: i64,
    pub date: i64,
    pub text: String,
    pub topic: i64,
    pub reply_to: i64,
    pub out: bool,
    pub deleted: bool,
    pub media: String,
    pub from_kind: String,
    pub emoji_only: bool,
    pub entities: Vec<TextEntity>,
}

impl Message {
    #[must_use]
    pub fn to_cbor(&self) -> Value {
        let mut entries = vec![
            ("id".to_string(), Value::Int(self.id)),
            ("chat".to_string(), Value::Int(self.chat)),
            ("from".to_string(), Value::Int(self.from)),
            ("date".to_string(), Value::Int(self.date)),
            ("text".to_string(), Value::Text(self.text.clone())),
            ("out".to_string(), Value::Bool(self.out)),
        ];
        if self.topic != 0 {
            entries.push(("topic".to_string(), Value::Int(self.topic)));
        }
        if self.reply_to != 0 {
            entries.push(("reply_to".to_string(), Value::Int(self.reply_to)));
        }
        if !self.media.is_empty() {
            entries.push(("media".to_string(), Value::Text(self.media.clone())));
        }
        if !self.from_kind.is_empty() {
            entries.push(("from_kind".to_string(), Value::Text(self.from_kind.clone())));
        }
        if !self.entities.is_empty() {
            entries.push((
                "entities".to_string(),
                Value::Array(self.entities.iter().map(TextEntity::to_cbor).collect()),
            ));
        }
        Value::Map(entries)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub username: String,
    pub premium: bool,
    pub phone: String,
}

#[derive(Clone, Debug, Default)]
pub struct NotifyRule {
    pub chat: i64,
    pub sender: i64,
    pub contains: String,
}

#[derive(Clone, Debug, Default)]
pub struct OutgoingMessage {
    pub chat: i64,
    pub text: String,
    pub reply_to: i64,
    pub topic: i64,
    pub silent: bool,
    pub schedule: i64,
    pub wait_for_server_id: bool,
    pub entities: Vec<TextEntity>,
}

#[derive(Clone, Debug, Default)]
pub struct SendResult {
    pub error: String,
    pub local_id: i64,
    pub server_id: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HookKind {
    #[default]
    None,
    Outgoing,
    Incoming,
}

#[derive(Clone, Debug, Default)]
pub struct OutgoingEdit {
    pub text: Option<String>,
    pub entities: Option<Vec<TextEntity>>,
    pub silent: Option<bool>,
    pub schedule: Option<i64>,
    pub reply_to: Option<i64>,
    pub topic: Option<i64>,
    pub drop: bool,
    pub drop_reason: String,
    pub silence: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FetchRequest {
    pub plugin: String,
    pub account: String,
    pub method: String,
    pub url: String,
    pub host: String,
    pub port: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout_ms: i32,
    pub local: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FetchResponse {
    pub status: i32,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct FetchError {
    pub code: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct NetTraffic {
    pub received: u64,
    pub sent: u64,
    pub open: i32,
}

/// Host application data/action callback boundary implemented by Telegram Desktop or mock runners.
pub trait DataProvider: Send + Sync {
    fn chats(&self, limit: usize) -> Vec<Chat> {
        let _ = limit;
        Vec::new()
    }
    fn chat(&self, id: i64) -> Option<Chat> {
        let _ = id;
        None
    }
    fn history(
        &self,
        chat: i64,
        limit: usize,
        before: i64,
        topic: i64,
        from_user: i64,
    ) -> Vec<Message> {
        let _ = (chat, limit, before, topic, from_user);
        Vec::new()
    }
    fn account(&self) -> Account {
        Account::default()
    }
    fn server_time(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
    fn stars(&self) -> i64 {
        0
    }
    fn send_message(&self, msg: &OutgoingMessage) -> SendResult {
        let _ = msg;
        SendResult {
            error: "unavailable".to_string(),
            local_id: 0,
            server_id: 0,
        }
    }
    fn toast(&self, text: &str) {
        let _ = text;
    }
    fn notify(&self, title: &str, text: &str) -> String {
        let _ = (title, text);
        "unavailable".to_string()
    }
    fn set_notify_rules(&self, plugin: &str, rules: &[NotifyRule]) -> String {
        let _ = (plugin, rules);
        "unavailable".to_string()
    }
    /// Generic fallback for extended operations bridged over CBOR to C++ Telegram Desktop.
    fn custom_op(&self, op: &str, args: &Value) -> Option<Value> {
        let _ = (op, args);
        None
    }
}

/// Network transport callback boundary implemented by Telegram Desktop (Qt/proxy-aware).
pub trait Transport: Send + Sync {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, FetchError> {
        let _ = request;
        Err(FetchError {
            code: "unavailable".to_string(),
            message: "network transport is not configured".to_string(),
        })
    }

    fn traffic(&self, plugin: &str) -> NetTraffic {
        let _ = plugin;
        NetTraffic::default()
    }

    fn custom_socket(&self, op: &str, args: &Value) -> Option<Value> {
        let _ = (op, args);
        None
    }
}

pub type LogCallback = Arc<dyn Fn(&str) + Send + Sync>;
pub type UiCallback = Arc<dyn Fn(&str, &Value) -> bool + Send + Sync>;
pub type TranslateReplyCallback =
    Arc<dyn Fn(i64, Vec<String>, Vec<Vec<TextEntity>>, String) -> String + Send + Sync>;
pub type AiReplyCallback =
    Arc<dyn Fn(i64, String, Vec<TextEntity>, String) -> String + Send + Sync>;
pub type TranscribeReplyCallback = Arc<dyn Fn(i64, String, String) -> String + Send + Sync>;
pub type TimerSetCallback = Arc<dyn Fn(&str, i64, bool) -> String + Send + Sync>;
pub type TimerClearCallback = Arc<dyn Fn(&str) -> bool + Send + Sync>;
pub type TimerListCallback = Arc<dyn Fn() -> Vec<String> + Send + Sync>;
pub type PluginSendCallback = Arc<dyn Fn(&str, Value) -> String + Send + Sync>;
pub type PluginPeersCallback = Arc<dyn Fn() -> Vec<String> + Send + Sync>;
pub type CompleteAsyncCallback = Arc<dyn Fn(i64, Value) + Send + Sync>;

#[derive(Default)]
pub struct BrokerServices {
    pub storage: Option<Arc<dyn Storage>>,
    pub database: Option<Arc<Database>>,
    pub data: Option<Arc<dyn DataProvider>>,
    pub transport: Option<Arc<dyn Transport>>,
    pub log: Option<LogCallback>,
    pub ui: Option<UiCallback>,
    pub unload: Option<Arc<dyn Fn() + Send + Sync>>,
    pub translate_reply: Option<TranslateReplyCallback>,
    pub ai_reply: Option<AiReplyCallback>,
    pub transcribe_reply: Option<TranscribeReplyCallback>,
    pub set_timer: Option<TimerSetCallback>,
    pub clear_timer: Option<TimerClearCallback>,
    pub list_timers: Option<TimerListCallback>,
    pub send_to_plugin: Option<PluginSendCallback>,
    pub plugin_peers: Option<PluginPeersCallback>,
    pub complete_async: Option<CompleteAsyncCallback>,
}

/// Enforces permissions, chat scope, quotas, and rate limits for every plugin host call.
pub struct Broker {
    grants: Grants,
    services: BrokerServices,
    hook: HookKind,
    outgoing_edit: OutgoingEdit,
    next_ticket: Mutex<i64>,
    windows: Mutex<BTreeMap<String, String>>,
}

impl Broker {
    #[must_use]
    pub fn new(grants: Grants, services: BrokerServices) -> Self {
        Self {
            grants,
            services,
            hook: HookKind::None,
            outgoing_edit: OutgoingEdit::default(),
            next_ticket: Mutex::new(1),
            windows: Mutex::new(BTreeMap::new()),
        }
    }

    #[must_use]
    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    pub fn begin_outgoing(&mut self) {
        self.hook = HookKind::Outgoing;
        self.outgoing_edit = OutgoingEdit::default();
    }

    pub fn begin_incoming(&mut self) {
        self.hook = HookKind::Incoming;
        self.outgoing_edit = OutgoingEdit::default();
    }

    pub fn finish_hook(&mut self) -> OutgoingEdit {
        self.hook = HookKind::None;
        std::mem::take(&mut self.outgoing_edit)
    }

    #[must_use]
    pub fn filter_event(&self, event: &Value) -> Option<Value> {
        let ev_type = event.find("type").and_then(Value::as_text).unwrap_or("");
        if let Some(chat) = event.find("chat").and_then(Value::as_int) {
            if chat == SERVICE_CHAT {
                return None;
            }
            if !self.chat_in_scope(chat) {
                return None;
            }
        }
        if let Some(req_perm) = crate::manifest::event_permission(ev_type)
            && !self.has(req_perm)
        {
            return None;
        }
        Some(event.clone())
    }

    fn has(&self, permission: &str) -> bool {
        self.grants.permissions.contains(permission)
    }

    fn chat_in_scope(&self, chat: i64) -> bool {
        if chat == SERVICE_CHAT {
            return false;
        }
        match &self.grants.chats {
            None => true,
            Some(allowed) => allowed.contains(&chat),
        }
    }

    fn dispatch(&mut self, op: &str, args: &Value) -> Value {
        match op {
            "log" => {
                let text = proto::text_field(args, "text");
                if let Some(ref sink) = self.services.log {
                    sink(text);
                }
                proto::ok_response(Value::Null)
            }
            "meta.info" => proto::ok_response(proto::map(vec![
                ("api", proto::int(API_VERSION)),
                ("plugin", proto::text(&self.grants.plugin_id)),
                (
                    "permissions",
                    Value::Array(
                        self.grants
                            .permissions
                            .iter()
                            .cloned()
                            .map(Value::Text)
                            .collect(),
                    ),
                ),
            ])),
            "time.now" => {
                let now = self
                    .services
                    .data
                    .as_ref()
                    .map(|d| d.server_time())
                    .unwrap_or_else(|| {
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0)
                    });
                proto::ok_response(proto::int(now))
            }
            "plugin.unload" => {
                if let Some(ref cb) = self.services.unload {
                    cb();
                }
                proto::ok_response(Value::Null)
            }
            "time.sleep" => {
                let ms = proto::int_field(args, "ms", 0).clamp(0, 60_000);
                std::thread::sleep(std::time::Duration::from_millis(ms as u64));
                proto::ok_response(Value::Null)
            }
            op if op.starts_with("storage.") => self.storage_call(op, args),
            op if op.starts_with("sql.") => self.sql_call(op, args),
            op if op.starts_with("ui.") || op.starts_with("badges.") => self.ui_call(op, args),
            op if op.starts_with("fs.") => self.folder_call(op, args),
            op if op.starts_with("timers.") => self.timer_call(op, args),
            op if op.starts_with("plugins.") => self.plugins_call(op, args),
            "net.fetch" => self.net_fetch(args),
            op if op.starts_with("net.") => {
                if let Some(ref tr) = self.services.transport
                    && let Some(val) = tr.custom_socket(op, args)
                {
                    return val;
                }
                proto::fail_response("unavailable", "network sockets unavailable")
            }
            "translate.reply" => self.translate_reply(args),
            "ai.reply" => self.ai_reply(args),
            "transcribe.reply" => self.transcribe_reply(args),
            "messages.set_outgoing"
            | "messages.drop_outgoing"
            | "messages.set_incoming"
            | "messages.hide_incoming"
            | "messages.silence_incoming" => self.hook_call(op, args),
            _ => self.data_call(op, args),
        }
    }

    fn storage_call(&self, op: &str, args: &Value) -> Value {
        if !self.has("storage.private") {
            return proto::fail_response("denied", "missing storage.private");
        }
        let Some(ref store) = self.services.storage else {
            return proto::fail_response("unavailable", "storage unavailable");
        };
        match op {
            "storage.get" => {
                let key = proto::text_field(args, "key");
                if key.is_empty() || key.len() > 256 {
                    return proto::fail_response("invalid", "invalid storage key");
                }
                match store.get(key) {
                    Some(raw) => match fgpl_cbor::decode(&raw, Limits::default()) {
                        Ok(val) => proto::ok_response(val),
                        Err(_) => proto::ok_response(Value::Null),
                    },
                    None => proto::ok_response(Value::Null),
                }
            }
            "storage.set" => {
                let key = proto::text_field(args, "key");
                if key.is_empty() || key.len() > 256 {
                    return proto::fail_response("invalid", "invalid storage key");
                }
                let val = args.find("value").cloned().unwrap_or(Value::Null);
                let encoded = fgpl_cbor::encode(&val);
                match store.try_set(key, encoded, self.grants.storage_quota_bytes, 4096) {
                    SetResult::Ok => proto::ok_response(Value::Null),
                    SetResult::TooManyKeys => {
                        proto::fail_response("quota", "too many storage keys")
                    }
                    SetResult::OverQuota => proto::fail_response("quota", "storage quota exceeded"),
                }
            }
            "storage.delete" => {
                let key = proto::text_field(args, "key");
                let removed = store.remove(key);
                proto::ok_response(Value::Bool(removed))
            }
            "storage.list" => {
                let prefix = proto::text_field(args, "prefix");
                let limit = proto::int_field(args, "limit", 100).clamp(1, 1000) as usize;
                let keys = store.keys(prefix, limit);
                proto::ok_response(Value::Array(keys.into_iter().map(Value::Text).collect()))
            }
            "storage.usage" => proto::ok_response(proto::map(vec![
                ("used", proto::int(store.used_bytes() as i64)),
                ("quota", proto::int(self.grants.storage_quota_bytes as i64)),
                ("keys", proto::int(store.count() as i64)),
            ])),
            _ => proto::fail_response("invalid", "unknown storage operation"),
        }
    }

    fn sql_call(&self, op: &str, args: &Value) -> Value {
        if !self.has("storage.sql") {
            return proto::fail_response("denied", "missing storage.sql");
        }
        let Some(ref db) = self.services.database else {
            return proto::fail_response("unavailable", "database unavailable");
        };
        match op {
            "sql.run" => {
                let sql = proto::text_field(args, "sql");
                let params = args
                    .find("params")
                    .and_then(Value::as_array)
                    .map(<[Value]>::to_vec)
                    .unwrap_or_default();
                let limit = proto::int_field(args, "limit", 1000).clamp(1, 5000) as usize;
                match db.run(sql, &params, limit) {
                    Ok(res) => proto::ok_response(query_result_to_cbor(res)),
                    Err(e) => proto::fail_response(e.code, &e.message),
                }
            }
            "sql.batch" => {
                let Some(stmts_val) = args.find("statements").and_then(Value::as_array) else {
                    return proto::fail_response("invalid", "missing statements");
                };
                let mut stmts = Vec::with_capacity(stmts_val.len());
                for item in stmts_val {
                    let sql = proto::text_field(item, "sql").to_string();
                    let params = item
                        .find("params")
                        .and_then(Value::as_array)
                        .map(<[Value]>::to_vec)
                        .unwrap_or_default();
                    stmts.push((sql, params));
                }
                match db.batch(&stmts, 1000) {
                    Ok(list) => proto::ok_response(Value::Array(
                        list.into_iter().map(query_result_to_cbor).collect(),
                    )),
                    Err(e) => proto::fail_response(e.code, &e.message),
                }
            }
            "sql.usage" => {
                let (used, quota) = db.usage();
                proto::ok_response(proto::map(vec![
                    ("used", proto::int(used as i64)),
                    ("quota", proto::int(quota as i64)),
                ]))
            }
            _ => proto::fail_response("invalid", "unknown sql operation"),
        }
    }

    fn ui_call(&self, op: &str, args: &Value) -> Value {
        match op {
            "ui.toast" => {
                if !self.has("ui.toast") {
                    return proto::fail_response("denied", "missing ui.toast");
                }
                let text = proto::text_field(args, "text");
                if let Some(ref data) = self.services.data {
                    data.toast(text);
                }
                if let Some(ref ui) = self.services.ui {
                    ui("toast", args);
                }
                proto::ok_response(Value::Null)
            }
            "ui.open_settings" | "ui.settings.set" => {
                if !self.has("ui.settings_page") {
                    return proto::fail_response("denied", "missing ui.settings_page");
                }
                if op == "ui.settings.set" {
                    let Some(page) = args.find("page") else {
                        return proto::fail_response("invalid", "missing page");
                    };
                    if let Err(err) = validate_page(page) {
                        return proto::fail_response("invalid", &err);
                    }
                }
                if let Some(ref ui) = self.services.ui {
                    ui(op, args);
                }
                proto::ok_response(Value::Null)
            }
            "ui.dialog.show" | "ui.dialog.close" | "ui.window.show" | "ui.window.update"
            | "ui.window.close" => {
                if !self.has("ui.dialog") {
                    return proto::fail_response("denied", "missing ui.dialog");
                }
                if op.starts_with("ui.window.") {
                    let win_id = proto::text_field(args, "id");
                    if !valid_window_id(win_id) {
                        return proto::fail_response("invalid", "invalid window id");
                    }
                    if op == "ui.window.show" {
                        let mode = proto::text_field(args, "mode");
                        self.windows
                            .lock()
                            .expect("windows mutex poisoned")
                            .insert(win_id.to_string(), mode.to_string());
                    } else if op == "ui.window.close" {
                        self.windows
                            .lock()
                            .expect("windows mutex poisoned")
                            .remove(win_id);
                    }
                }
                if matches!(op, "ui.dialog.show" | "ui.window.show" | "ui.window.update") {
                    let Some(page) = args.find("page") else {
                        return proto::fail_response("invalid", "missing page");
                    };
                    if let Err(err) = validate_page(page) {
                        return proto::fail_response("invalid", &err);
                    }
                }
                if let Some(ref ui) = self.services.ui {
                    ui(op, args);
                }
                proto::ok_response(Value::Null)
            }
            "badges.set" | "badges.clear" => {
                if !self.has("ui.badges") {
                    return proto::fail_response("denied", "missing ui.badges");
                }
                if op == "badges.set" {
                    let Some(items) = args.find("items") else {
                        return proto::fail_response("invalid", "missing items");
                    };
                    if let Err(err) = validate_badges(items) {
                        return proto::fail_response("invalid", &err);
                    }
                }
                if let Some(ref ui) = self.services.ui {
                    ui(op, args);
                }
                proto::ok_response(Value::Null)
            }
            _ => proto::fail_response("invalid", "unknown ui operation"),
        }
    }

    fn folder_call(&self, op: &str, args: &Value) -> Value {
        if !self.has("fs.folder") || self.grants.folder.is_empty() {
            return proto::fail_response("denied", "missing fs.folder permission or folder");
        }
        let root = Path::new(&self.grants.folder);
        let path = proto::text_field(args, "path");
        match op {
            "fs.list" => {
                let offset = proto::int_field(args, "offset", 0).max(0) as usize;
                let limit = proto::int_field(args, "limit", 200).clamp(1, 500) as usize;
                match folder::list(root, path, offset, limit) {
                    Ok(list) => proto::ok_response(proto::map(vec![
                        (
                            "entries",
                            Value::Array(
                                list.entries
                                    .into_iter()
                                    .map(|e| {
                                        proto::map(vec![
                                            ("name", proto::text(e.name)),
                                            ("dir", proto::bool_val(e.dir)),
                                            ("size", proto::int(e.size)),
                                            ("modified", proto::int(e.modified)),
                                        ])
                                    })
                                    .collect(),
                            ),
                        ),
                        ("more", proto::bool_val(list.more)),
                    ])),
                    Err(e) => proto::fail_response("failed", &format!("{e:?}")),
                }
            }
            "fs.stat" => match folder::stat(root, path) {
                Ok(e) => proto::ok_response(proto::map(vec![
                    ("name", proto::text(e.name)),
                    ("dir", proto::bool_val(e.dir)),
                    ("size", proto::int(e.size)),
                    ("modified", proto::int(e.modified)),
                ])),
                Err(e) => proto::fail_response("not_found", &format!("{e:?}")),
            },
            "fs.read" => {
                let offset = proto::int_field(args, "offset", 0).max(0) as u64;
                let max_len =
                    proto::int_field(args, "length", 16 << 20).clamp(0, 64 << 20) as usize;
                match folder::read(root, path, offset, max_len) {
                    Ok(bytes) => proto::ok_response(Value::Bytes(bytes)),
                    Err(e) => proto::fail_response("failed", &format!("{e:?}")),
                }
            }
            "fs.write" | "fs.mkdir" | "fs.remove" | "fs.rename" => {
                if !self.grants.folder_writable {
                    return proto::fail_response("denied", "folder is read-only");
                }
                let res = match op {
                    "fs.write" => {
                        let data = args
                            .find("data")
                            .and_then(|v| v.as_bytes().or_else(|| v.as_text().map(str::as_bytes)))
                            .unwrap_or(&[]);
                        let mode = match proto::text_field(args, "mode") {
                            "create" => WriteMode::Create,
                            "append" => WriteMode::Append,
                            _ => WriteMode::Replace,
                        };
                        folder::write(root, path, data, mode)
                    }
                    "fs.mkdir" => folder::mkdir(root, path),
                    "fs.remove" => folder::remove(root, path),
                    "fs.rename" => {
                        let from = proto::text_field(args, "from");
                        let to = proto::text_field(args, "to");
                        folder::rename(root, from, to)
                    }
                    _ => unreachable!(),
                };
                match res {
                    Ok(()) => proto::ok_response(Value::Null),
                    Err(e) => proto::fail_response("failed", &format!("{e:?}")),
                }
            }
            _ => proto::fail_response("invalid", "unknown fs operation"),
        }
    }

    fn timer_call(&self, op: &str, args: &Value) -> Value {
        if !self.has("timers") {
            return proto::fail_response("denied", "missing timers permission");
        }
        match op {
            "timers.set" => {
                let id = proto::text_field(args, "id");
                let delay = proto::int_field(args, "delay", 0);
                let repeat = args
                    .find("repeat")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if let Some(ref cb) = self.services.set_timer {
                    let err = cb(id, delay, repeat);
                    if err.is_empty() {
                        proto::ok_response(Value::Null)
                    } else {
                        proto::fail_response("invalid", &err)
                    }
                } else {
                    proto::fail_response("unavailable", "timers unavailable")
                }
            }
            "timers.clear" => {
                let id = proto::text_field(args, "id");
                let cleared = self.services.clear_timer.as_ref().is_some_and(|cb| cb(id));
                proto::ok_response(Value::Bool(cleared))
            }
            "timers.list" => {
                let list = self
                    .services
                    .list_timers
                    .as_ref()
                    .map(|cb| cb())
                    .unwrap_or_default();
                proto::ok_response(Value::Array(list.into_iter().map(Value::Text).collect()))
            }
            _ => proto::fail_response("invalid", "unknown timers operation"),
        }
    }

    fn plugins_call(&self, op: &str, args: &Value) -> Value {
        if !self.has("plugins.message") {
            return proto::fail_response("denied", "missing plugins.message");
        }
        match op {
            "plugins.send" => {
                let to = proto::text_field(args, "to");
                let data = args.find("data").cloned().unwrap_or(Value::Null);
                if let Some(ref cb) = self.services.send_to_plugin {
                    let err = cb(to, data);
                    if err.is_empty() {
                        proto::ok_response(Value::Null)
                    } else {
                        proto::fail_response("denied", &err)
                    }
                } else {
                    proto::fail_response("unavailable", "plugin messaging unavailable")
                }
            }
            "plugins.peers" => {
                let peers = self
                    .services
                    .plugin_peers
                    .as_ref()
                    .map(|cb| cb())
                    .unwrap_or_default();
                proto::ok_response(Value::Array(peers.into_iter().map(Value::Text).collect()))
            }
            _ => proto::fail_response("invalid", "unknown plugins operation"),
        }
    }

    fn net_fetch(&self, args: &Value) -> Value {
        if !self.has("net.fetch") && !self.has("net.local") {
            return proto::fail_response("denied", "missing net.fetch");
        }
        let url = proto::text_field(args, "url");
        let schemes: &[&str] = if self.has("net.local") {
            &["https", "http"]
        } else {
            &["https"]
        };
        let parsed = match validate_url(url, schemes, &self.grants.local_ports) {
            Ok(p) => p,
            Err(err) => return proto::fail_response("denied", &err),
        };
        if parsed.local && !self.has("net.local") {
            return proto::fail_response("denied", "missing net.local");
        }
        if !parsed.local && !self.has("net.fetch") {
            return proto::fail_response("denied", "missing net.fetch");
        }
        let Some(ref transport) = self.services.transport else {
            return proto::fail_response("unavailable", "transport unavailable");
        };
        let method = proto::text_field(args, "method");
        let headers = args
            .find("headers")
            .and_then(Value::as_map)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| v.as_text().map(|t| (k.clone(), t.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let body = args
            .find("body")
            .and_then(|v| v.as_bytes().or_else(|| v.as_text().map(str::as_bytes)))
            .unwrap_or(&[])
            .to_vec();
        let req = FetchRequest {
            plugin: self.grants.plugin_id.clone(),
            account: self.grants.account.clone(),
            method: if method.is_empty() {
                "GET".to_string()
            } else {
                method.to_string()
            },
            url: url.to_string(),
            host: parsed.host,
            port: parsed.port,
            headers,
            body,
            timeout_ms: proto::int_field(args, "timeout", 10_000).clamp(500, 60_000) as i32,
            local: parsed.local,
        };
        match transport.fetch(&req) {
            Ok(resp) => {
                let header_list = Value::Array(
                    resp.headers
                        .iter()
                        .map(|(k, v)| Value::Array(vec![proto::text(k), proto::text(v)]))
                        .collect(),
                );
                proto::ok_response(proto::map(vec![
                    ("status", proto::int(i64::from(resp.status))),
                    ("headers", header_list),
                    ("body", Value::Bytes(resp.body)),
                ]))
            }
            Err(err) => proto::fail_response(&err.code, &err.message),
        }
    }

    fn translate_reply(&self, args: &Value) -> Value {
        if !self.has("translate.provide") {
            return proto::fail_response("denied", "missing translate.provide");
        }
        let ticket = proto::int_field(args, "ticket", 0);
        let error = proto::text_field(args, "error").to_string();
        let format = proto::text_field(args, "format");
        let mut items = Vec::new();
        let mut entities = Vec::new();
        if let Some(arr) = args.find("items").and_then(Value::as_array) {
            for item in arr {
                let raw = item.as_text().unwrap_or("");
                match parse_formatted(raw, format) {
                    Ok((t, e)) => {
                        items.push(t);
                        entities.push(e);
                    }
                    Err(e) => return proto::fail_response("invalid", &e),
                }
            }
        }
        if let Some(ref cb) = self.services.translate_reply {
            let err = cb(ticket, items, entities, error);
            if !err.is_empty() {
                return proto::fail_response(&err, "translate reply rejected");
            }
        }
        proto::ok_response(Value::Null)
    }

    fn ai_reply(&self, args: &Value) -> Value {
        if !self.has("ai.provide") {
            return proto::fail_response("denied", "missing ai.provide");
        }
        let ticket = proto::int_field(args, "ticket", 0);
        let error = proto::text_field(args, "error").to_string();
        let format = proto::text_field(args, "format");
        let raw = proto::text_field(args, "text");
        let (text, entities) = match parse_formatted(raw, format) {
            Ok(pair) => pair,
            Err(e) => return proto::fail_response("invalid", &e),
        };
        if let Some(ref cb) = self.services.ai_reply {
            let err = cb(ticket, text, entities, error);
            if !err.is_empty() {
                return proto::fail_response(&err, "ai reply rejected");
            }
        }
        proto::ok_response(Value::Null)
    }

    fn transcribe_reply(&self, args: &Value) -> Value {
        if !self.has("transcribe.provide") {
            return proto::fail_response("denied", "missing transcribe.provide");
        }
        let ticket = proto::int_field(args, "ticket", 0);
        let text = proto::text_field(args, "text").to_string();
        let error = proto::text_field(args, "error").to_string();
        if let Some(ref cb) = self.services.transcribe_reply {
            let err = cb(ticket, text, error);
            if !err.is_empty() {
                return proto::fail_response(&err, "transcribe reply rejected");
            }
        }
        proto::ok_response(Value::Null)
    }

    fn hook_call(&mut self, op: &str, args: &Value) -> Value {
        match op {
            "messages.set_outgoing" => {
                if self.hook != HookKind::Outgoing || !self.has("messages.transform_outgoing") {
                    return proto::fail_response("denied", "not in outgoing hook");
                }
                if let Some(raw) = args.find("text").and_then(Value::as_text) {
                    let format = proto::text_field(args, "format");
                    match parse_formatted(raw, format) {
                        Ok((text, ents)) => {
                            self.outgoing_edit.text = Some(text);
                            if !ents.is_empty() {
                                self.outgoing_edit.entities = Some(ents);
                            }
                        }
                        Err(e) => return proto::fail_response("invalid", &e),
                    }
                }
                if let Some(s) = args.find("silent").and_then(Value::as_bool) {
                    self.outgoing_edit.silent = Some(s);
                }
                if let Some(s) = args.find("schedule").and_then(Value::as_int) {
                    self.outgoing_edit.schedule = Some(s);
                }
                if let Some(r) = args.find("reply_to").and_then(Value::as_int) {
                    self.outgoing_edit.reply_to = Some(r);
                }
                if let Some(t) = args.find("topic").and_then(Value::as_int) {
                    self.outgoing_edit.topic = Some(t);
                }
                proto::ok_response(Value::Null)
            }
            "messages.drop_outgoing" => {
                if self.hook != HookKind::Outgoing || !self.has("messages.transform_outgoing") {
                    return proto::fail_response("denied", "not in outgoing hook");
                }
                self.outgoing_edit.drop = true;
                self.outgoing_edit.drop_reason = proto::text_field(args, "reason").to_string();
                proto::ok_response(Value::Null)
            }
            "messages.set_incoming" => {
                if self.hook != HookKind::Incoming || !self.has("messages.transform_incoming") {
                    return proto::fail_response("denied", "not in incoming hook");
                }
                if let Some(raw) = args.find("text").and_then(Value::as_text) {
                    let format = proto::text_field(args, "format");
                    match parse_formatted(raw, format) {
                        Ok((text, ents)) => {
                            self.outgoing_edit.text = Some(text);
                            if !ents.is_empty() {
                                self.outgoing_edit.entities = Some(ents);
                            }
                        }
                        Err(e) => return proto::fail_response("invalid", &e),
                    }
                }
                proto::ok_response(Value::Null)
            }
            "messages.hide_incoming" => {
                if self.hook != HookKind::Incoming || !self.has("messages.transform_incoming") {
                    return proto::fail_response("denied", "not in incoming hook");
                }
                self.outgoing_edit.drop = true;
                self.outgoing_edit.drop_reason = proto::text_field(args, "reason").to_string();
                proto::ok_response(Value::Null)
            }
            "messages.silence_incoming" => {
                if self.hook != HookKind::Incoming || !self.has("notifications.suppress") {
                    return proto::fail_response("denied", "missing notifications.suppress");
                }
                self.outgoing_edit.silence = true;
                proto::ok_response(Value::Null)
            }
            _ => proto::fail_response("invalid", "unknown hook op"),
        }
    }

    fn data_call(&self, op: &str, args: &Value) -> Value {
        if let Some(perm) = required_permission_for_op(op)
            && !self.has(perm)
        {
            return proto::fail_response("denied", &format!("missing {perm}"));
        }
        if let Some(chat) = args.find("chat").and_then(Value::as_int)
            && !self.chat_in_scope(chat)
        {
            return proto::fail_response("denied", "chat is outside plugin scope");
        }
        let Some(ref data) = self.services.data else {
            return proto::fail_response("unavailable", "data provider unavailable");
        };
        match op {
            "chats.list" => {
                let limit = proto::int_field(args, "limit", 100).clamp(1, 500) as usize;
                let chats: Vec<Value> = data
                    .chats(limit)
                    .into_iter()
                    .filter(|c| !c.restricted() && self.chat_in_scope(c.id))
                    .map(chat_to_cbor)
                    .collect();
                proto::ok_response(Value::Array(chats))
            }
            "chat.info" => {
                let id = proto::int_field(args, "chat", 0);
                match data.chat(id) {
                    Some(c) if !c.restricted() => proto::ok_response(chat_to_cbor(c)),
                    _ => proto::fail_response("not_found", "chat not found"),
                }
            }
            "messages.history" => {
                let chat = proto::int_field(args, "chat", 0);
                let limit = proto::int_field(args, "limit", 20).clamp(1, 100) as usize;
                let before = proto::int_field(args, "before", 0);
                let topic = proto::int_field(args, "topic", 0);
                let from_user = proto::int_field(args, "from_user", 0);
                let list: Vec<Value> = data
                    .history(chat, limit, before, topic, from_user)
                    .into_iter()
                    .map(|m| m.to_cbor())
                    .collect();
                proto::ok_response(Value::Array(list))
            }
            "messages.send" => {
                let chat = proto::int_field(args, "chat", 0);
                let raw_text = proto::text_field(args, "text");
                let format = proto::text_field(args, "format");
                let (text, mut entities) = match parse_formatted(raw_text, format) {
                    Ok(pair) => pair,
                    Err(e) => return proto::fail_response("invalid", &e),
                };
                if entities.is_empty()
                    && let Some(arr) = args.find("entities").and_then(Value::as_array)
                {
                    entities = arr.iter().filter_map(TextEntity::from_cbor).collect();
                }
                let res = data.send_message(&OutgoingMessage {
                    chat,
                    text,
                    reply_to: proto::int_field(args, "reply_to", 0),
                    topic: proto::int_field(args, "topic", 0),
                    silent: args
                        .find("silent")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    schedule: proto::int_field(args, "schedule", 0),
                    wait_for_server_id: self.has("messages.ids"),
                    entities,
                });
                if !res.error.is_empty() {
                    return proto::fail_response(&res.error, "send failed");
                }
                let mut map = vec![("local_id".to_string(), Value::Int(res.local_id))];
                if res.server_id != 0 {
                    map.push(("id".to_string(), Value::Int(res.server_id)));
                }
                proto::ok_response(Value::Map(map))
            }
            "account.info" => {
                let a = data.account();
                proto::ok_response(proto::map(vec![
                    ("id", proto::int(a.id)),
                    ("name", proto::text(a.name)),
                    ("username", proto::text(a.username)),
                    ("premium", proto::bool_val(a.premium)),
                    ("phone", proto::text(a.phone)),
                ]))
            }
            "stars.balance" => {
                proto::ok_response(proto::map(vec![("balance", proto::int(data.stars()))]))
            }
            "notify.show" => {
                let title = proto::text_field(args, "title");
                let text = proto::text_field(args, "text");
                let err = data.notify(title, text);
                if err.is_empty() {
                    proto::ok_response(Value::Null)
                } else {
                    proto::fail_response(&err, "notify failed")
                }
            }
            "notify.set_rules" => {
                let rules: Vec<NotifyRule> = args
                    .find("rules")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .map(|r| NotifyRule {
                                chat: proto::int_field(r, "chat", 0),
                                sender: proto::int_field(r, "sender", 0),
                                contains: proto::text_field(r, "contains").to_string(),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let err = data.set_notify_rules(&self.grants.plugin_id, &rules);
                if err.is_empty() {
                    proto::ok_response(Value::Null)
                } else {
                    proto::fail_response(&err, "set_rules failed")
                }
            }
            _ => data
                .custom_op(op, args)
                .unwrap_or_else(|| proto::fail_response("unavailable", "operation unavailable")),
        }
    }
}

impl HostBridge for Broker {
    fn call(&mut self, request: &Value) -> Value {
        let op = proto::text_field(request, "op");
        let args = request.find("a").cloned().unwrap_or(Value::Null);
        let is_async = request
            .find("async")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_async {
            let ticket = {
                let mut guard = self.next_ticket.lock().expect("ticket mutex poisoned");
                let id = *guard;
                *guard += 1;
                id
            };
            let result = self.dispatch(op, &args);
            if let Some(ref cb) = self.services.complete_async {
                cb(ticket, result);
            }
            return proto::ok_response(proto::map(vec![("ticket", proto::int(ticket))]));
        }
        self.dispatch(op, &args)
    }

    fn log(&mut self, line: &str) {
        if let Some(ref sink) = self.services.log {
            sink(line);
        }
    }
}

fn required_permission_for_op(op: &str) -> Option<&'static str> {
    match op {
        "chats.list" => Some("chats.list"),
        "chat.info" | "channels.info" | "channels.resolve" | "channels.photo" => Some("chat.info"),
        "chats.mark_read"
        | "chats.action"
        | "messages.send"
        | "messages.send_media"
        | "messages.send_poll"
        | "stickers.send"
        | "stickers.search"
        | "stickers.recent" => Some("messages.send"),
        "chats.members" | "chats.admins" => Some("chat.info"),
        "chats.ban" | "chats.unban" => Some("chats.moderate"),
        "chats.mute" | "chats.archive" | "chats.pin" | "messages.pin" | "messages.unpin" => {
            Some("chats.manage")
        }
        "messages.history"
        | "messages.search"
        | "messages.get"
        | "messages.reply_chain"
        | "messages.pinned"
        | "messages.scheduled" => Some("messages.history"),
        "messages.edit" | "messages.edit_media" => Some("messages.edit"),
        "messages.set_display" => Some("messages.set_display"),
        "messages.delete" | "messages.scheduled_delete" => Some("messages.delete"),
        "messages.react" => Some("messages.send"),
        "messages.reactions" | "messages.forward" => Some("messages.read"),
        "messages.outgoing_file" => Some("media.read_outgoing"),
        "media.get" | "media.list" => Some("media.read"),
        "image.info" | "image.resize" | "image.convert" | "image.crop" => Some("image.process"),
        "users.info" | "users.resolve" | "users.photo" => Some("users.info"),
        "users.block" | "users.unblock" | "contacts.add" => Some("contacts.manage"),
        "contacts.list" => Some("contacts.list"),
        "folders.list" => Some("folders.list"),
        "folders.add_chat" | "folders.remove_chat" => Some("folders.manage"),
        "settings.read" => Some("settings.read"),
        "settings.set" => Some("settings.write"),
        "account.info" => Some("account.info"),
        "stars.balance" => Some("stars.balance"),
        "ghost.get" | "ghost.set" => Some("ghost.control"),
        "composer.draft" | "composer.set_draft" | "composer.insert" => Some("composer.draft"),
        "bots.inline_query" | "bots.send_inline_result" | "bots.press_button" => {
            Some("bots.inline")
        }
        "notify.show" => Some("notifications"),
        "notify.set_rules" => Some("notifications.suppress"),
        "clipboard.read" | "clipboard.write" => Some("clipboard"),
        "files.pick" | "files.save" => Some("fs.user_selected"),
        _ => None,
    }
}

fn parse_formatted(raw: &str, format: &str) -> Result<(String, Vec<TextEntity>), String> {
    match format {
        "markdown" => {
            let p = parse_markdown(raw)?;
            Ok((p.text, p.entities))
        }
        "html" => {
            let p = parse_html(raw)?;
            Ok((p.text, p.entities))
        }
        _ => Ok((raw.to_string(), Vec::new())),
    }
}

fn chat_to_cbor(chat: Chat) -> Value {
    proto::map(vec![
        ("id", proto::int(chat.id)),
        ("title", proto::text(chat.title)),
        ("type", proto::text(chat.kind)),
        ("unread", proto::int(chat.unread)),
        ("pinned", proto::bool_val(chat.pinned)),
        ("archived", proto::bool_val(chat.archived)),
    ])
}

fn query_result_to_cbor(res: crate::database::QueryResult) -> Value {
    proto::map(vec![
        (
            "columns",
            Value::Array(res.columns.into_iter().map(Value::Text).collect()),
        ),
        (
            "rows",
            Value::Array(res.rows.into_iter().map(Value::Array).collect()),
        ),
        ("changes", proto::int(res.changes)),
        ("last_id", proto::int(res.last_id)),
        ("truncated", proto::bool_val(res.truncated)),
    ])
}
