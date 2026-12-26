//! `#[cxx::bridge]` FFI boundary exposing Rust `fgpl-core` to C++ Telegram Desktop.

use cxx::UniquePtr;
use fgpl_cbor::{Limits, Value, proto};
use fgpl_core::broker::{
    Account, Chat, DataProvider, FetchError, FetchRequest, FetchResponse, Message, NetTraffic,
    NotifyRule, OutgoingMessage, SendResult, Transport,
};
use fgpl_core::host_client::HostConfig;
use fgpl_core::manager::{
    AiRequest, InstallOptions, ManagerConfig, ManagerServices, PluginManager, PythonRuntime,
    TranscribeRequest, TranslateRequest,
};
use fgpl_core::manifest::{
    HostEnvironment, IncomingInfo, Manifest, OutgoingInfo, claimed_reserved_name, outdated,
};
use fgpl_core::net_policy::{is_private_ip, validate_url};
use fgpl_core::package::{SignatureState, open_package};
use fgpl_core::permissions::{GrantDecision, permission_danger, risk_notes};
use fgpl_core::runtime_bundle;
use fgpl_core::semver::Version;
use fgpl_core::signature::{base64_decode, base64_encode, ed25519_verify, fingerprint};
use fgpl_core::text_markup::TextEntity;
use fgpl_core::ui_tree::{valid_emoji_icon, validate_page};
use fgpl_sys::process::{close_executable, seal_executable};
use fgpl_sys::{folder, sandbox};
use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cxx::bridge(namespace = "fgpl::ffi")]
mod ffi {
    struct FfiSealResult {
        ok: bool,
        handle: isize,
        error: String,
    }

    struct FfiRiskNote {
        risk: u8,
        text: String,
    }

    struct FfiInstalledRuntime {
        ok: bool,
        revision: i32,
        host: i32,
        wasmtime: String,
        python: String,
        host_hash: String,
        python_hash: String,
        directory: String,
        error: String,
    }

    struct FfiRuntimeBundle {
        platform: String,
        post: i32,
        hash: String,
        size: u64,
        host_hash: String,
        python_hash: String,
    }

    struct FfiRuntimeIndex {
        ok: bool,
        revision: i32,
        min_revision: i32,
        host: i32,
        wasmtime: String,
        python: String,
        acceptable: bool,
        bundles: Vec<FfiRuntimeBundle>,
        error: String,
    }

    struct FfiUrlResult {
        ok: bool,
        scheme: String,
        host: String,
        port: u16,
        local: bool,
        error: String,
    }

    struct FfiFolderCheckResult {
        ok: bool,
        canonical: String,
        fail_code: u8,
    }

    struct FfiInstallOutcome {
        ok: bool,
        error_code: u8,
        details: Vec<String>,
        id: String,
        version: String,
        updated: bool,
        signed_package: bool,
        publisher: String,
        new_requests: Vec<String>,
    }

    struct FfiDispatchReport {
        queued: i32,
        skipped: i32,
        dropped: i32,
        started: i32,
        delivered: i32,
        failed: i32,
    }

    struct FfiOutgoingOutcome {
        blocked: bool,
        dropped: bool,
        text: String,
        plugin: String,
        reason: String,
    }

    struct FfiIncomingOutcome {
        hidden: bool,
        silenced: bool,
        has_text: bool,
        text: String,
        plugin: String,
        reason: String,
    }

    struct FfiBytesResult {
        ok: bool,
        error_code: u8,
        bytes: Vec<u8>,
        error: String,
    }

    struct FfiTranslateOutcome {
        error: String,
        items: Vec<String>,
    }

    struct FfiAiRequest {
        text: String,
        translate_to: String,
        tone: String,
        prompt: String,
        proofread: bool,
        emojify: bool,
    }

    struct FfiAiOutcome {
        error: String,
        text: String,
    }

    struct FfiTranscribeOutcome {
        error: String,
        text: String,
    }

    struct FfiManagerInit {
        root: String,
        host_path: String,
        executable_fd: isize,
        address_space_mb: i32,
        reservation_mb: i32,
        app_version: String,
        premium: bool,
        python_wasm: String,
        python_library: String,
        python_sdk: String,
        python_hash: String,
        private_folders: Vec<String>,
    }

    unsafe extern "C++" {
        include!("fgpl_host_callbacks.h");

        type HostCallbacks;

        fn on_data_op(self: &HostCallbacks, account: &str, op: &str, args_cbor: &[u8]) -> Vec<u8>;
        fn on_transport_op(
            self: &HostCallbacks,
            plugin: &str,
            account: &str,
            op: &str,
            args_cbor: &[u8],
        ) -> Vec<u8>;
        fn on_ui_op(
            self: &HostCallbacks,
            plugin: &str,
            account: &str,
            kind: &str,
            payload_cbor: &[u8],
        ) -> bool;
        fn on_stopped(self: &HostCallbacks, plugin: &str, account: &str);
    }

    extern "Rust" {
        type RustPluginManager;

        fn ffi_sandbox_supported() -> bool;
        fn ffi_seal_executable(path: &str, hash: &str) -> FfiSealResult;
        fn ffi_close_executable(handle: isize);
        fn ffi_resolve_current(root: &str) -> String;
        fn ffi_base64_encode(data: &[u8]) -> String;
        fn ffi_base64_decode(text: &str) -> Vec<u8>;
        fn ffi_fingerprint(public_key: &[u8]) -> String;
        fn ffi_ed25519_verify(key: &[u8], message: &[u8], signature: &[u8]) -> bool;
        fn ffi_parse_runtime_index(text: &str, key: &[u8]) -> FfiRuntimeIndex;
        fn ffi_save_runtime_policy(root: &str, index_text: &str, key: &[u8]) -> bool;
        fn ffi_install_runtime(
            archive: &[u8],
            index_text: &str,
            key: &[u8],
            platform: &str,
            root: &str,
        ) -> FfiInstalledRuntime;
        fn ffi_read_trusted_runtime(root: &str, key: &[u8], platform: &str) -> FfiInstalledRuntime;
        fn ffi_remove_runtime(root: &str);
        fn ffi_permission_danger(id: &str, scope: &str) -> u8;
        fn ffi_risk_notes(granted: &[String]) -> Vec<FfiRiskNote>;
        fn ffi_validate_ui_page(cbor_bytes: &[u8]) -> String;
        fn ffi_valid_emoji_icon(name: &str) -> bool;
        fn ffi_folder_check_root(candidate: &str) -> FfiFolderCheckResult;
        fn ffi_is_public_address(ip: &str) -> bool;
        fn ffi_parse_url(url: &str, local: bool) -> FfiUrlResult;
        fn ffi_open_package_cbor(archive: &[u8]) -> FfiBytesResult;
        fn ffi_claimed_reserved_name(id: &str, author: &str) -> u8;
        fn ffi_outdated(tested_with: &str, app_version: &str) -> bool;

        fn ffi_new_manager(
            init: &FfiManagerInit,
            callbacks: UniquePtr<HostCallbacks>,
        ) -> Box<RustPluginManager>;

        fn install(
            self: &mut RustPluginManager,
            archive: &[u8],
            allow_downgrade: bool,
            accept_unsigned: bool,
            accept_new_publisher: bool,
            allow_reserved: bool,
        ) -> FfiInstallOutcome;
        fn uninstall(self: &mut RustPluginManager, id: &str, remove_data: bool) -> bool;
        fn set_enabled(self: &mut RustPluginManager, id: &str, enabled: bool) -> bool;
        fn start(self: &mut RustPluginManager, id: &str) -> bool;
        fn grant(
            self: &mut RustPluginManager,
            id: &str,
            account: &str,
            granted: &[String],
            selected_chats: bool,
            chats: &[i64],
            folder_path: &str,
        ) -> bool;
        fn claim_chats(self: &mut RustPluginManager, account: &str);
        fn send_cbor(
            self: &mut RustPluginManager,
            id: &str,
            account: &str,
            event_cbor: &[u8],
        ) -> bool;
        fn dispatch_cbor(
            self: &mut RustPluginManager,
            account: &str,
            event_cbor: &[u8],
        ) -> FfiDispatchReport;
        fn start_enabled(self: &mut RustPluginManager, account: &str) -> FfiDispatchReport;
        fn transform_outgoing(
            self: &mut RustPluginManager,
            account: &str,
            chat: i64,
            secret: bool,
            text: &str,
        ) -> FfiOutgoingOutcome;
        fn transform_incoming(
            self: &mut RustPluginManager,
            account: &str,
            chat: i64,
            secret: bool,
            text: &str,
            service: bool,
            edited: bool,
        ) -> FfiIncomingOutcome;
        fn translate(
            self: &mut RustPluginManager,
            account: &str,
            plugin: &str,
            to: &str,
            items: &[String],
        ) -> FfiTranslateOutcome;
        fn ai(
            self: &mut RustPluginManager,
            account: &str,
            plugin: &str,
            req: &FfiAiRequest,
        ) -> FfiAiOutcome;
        fn transcribe(
            self: &mut RustPluginManager,
            account: &str,
            plugin: &str,
            chat: i64,
            message: i64,
            duration: i64,
            video: bool,
        ) -> FfiTranscribeOutcome;
        fn export_settings(self: &mut RustPluginManager, id: &str) -> FfiBytesResult;
        fn import_settings(self: &mut RustPluginManager, id: &str, data: &[u8]) -> i64;
        fn on_lock(self: &mut RustPluginManager);
        fn on_unlock(self: &mut RustPluginManager);
        fn on_logout(self: &mut RustPluginManager, account: &str);
        fn set_hidden(self: &mut RustPluginManager, hidden: bool);
        fn clear_log(self: &mut RustPluginManager, id: &str);
        fn pump(self: &mut RustPluginManager) -> i32;
        fn wants_event(self: &RustPluginManager, event_type: &str) -> bool;
        fn snapshot_cbor(self: &RustPluginManager) -> Vec<u8>;
        fn shutdown(self: &mut RustPluginManager);
    }
}

struct SendSyncCallbacks(UniquePtr<ffi::HostCallbacks>);

// SAFETY: HostCallbacks wraps a shared_ptr<ManagerServices> whose C++ callbacks
// dispatch onto the main thread (`crl::on_main`) or synchronize internally.
unsafe impl Send for SendSyncCallbacks {}
// SAFETY: All exposed C++ methods take `&self` (`const`) and synchronize internally.
unsafe impl Sync for SendSyncCallbacks {}

impl SendSyncCallbacks {
    fn data_op(&self, account: &str, op: &str, args: &Value) -> Option<Value> {
        let cb = self.0.as_ref()?;
        let encoded = fgpl_cbor::encode(args);
        let raw = cb.on_data_op(account, op, &encoded);
        if raw.is_empty() {
            return None;
        }
        fgpl_cbor::decode(&raw, Limits::default()).ok()
    }

    fn transport_op(&self, plugin: &str, account: &str, op: &str, args: &Value) -> Option<Value> {
        let cb = self.0.as_ref()?;
        let encoded = fgpl_cbor::encode(args);
        let raw = cb.on_transport_op(plugin, account, op, &encoded);
        if raw.is_empty() {
            return None;
        }
        fgpl_cbor::decode(&raw, Limits::default()).ok()
    }

    fn ui_op(&self, plugin: &str, account: &str, kind: &str, payload: &Value) -> bool {
        let Some(cb) = self.0.as_ref() else {
            return false;
        };
        let encoded = fgpl_cbor::encode(payload);
        cb.on_ui_op(plugin, account, kind, &encoded)
    }

    fn stopped(&self, plugin: &str, account: &str) {
        if let Some(cb) = self.0.as_ref() {
            cb.on_stopped(plugin, account);
        }
    }
}

struct CxxDataProvider {
    account: String,
    callbacks: Arc<SendSyncCallbacks>,
}

fn chat_from_cbor(v: &Value) -> Chat {
    Chat {
        id: proto::int_field(v, "id", 0),
        title: proto::text_field(v, "title").to_string(),
        kind: proto::text_field(v, "type").to_string(),
        unread: proto::int_field(v, "unread", 0),
        pinned: v.find("pinned").and_then(Value::as_bool).unwrap_or(false),
        secret: v.find("secret").and_then(Value::as_bool).unwrap_or(false),
        archived: v.find("archived").and_then(Value::as_bool).unwrap_or(false),
    }
}

fn message_from_cbor(v: &Value) -> Message {
    let entities = v
        .find("entities")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(TextEntity::from_cbor).collect())
        .unwrap_or_default();
    Message {
        id: proto::int_field(v, "id", 0),
        chat: proto::int_field(v, "chat", 0),
        from: proto::int_field(v, "from", 0),
        date: proto::int_field(v, "date", 0),
        text: proto::text_field(v, "text").to_string(),
        topic: proto::int_field(v, "topic", 0),
        reply_to: proto::int_field(v, "reply_to", 0),
        out: v.find("out").and_then(Value::as_bool).unwrap_or(false),
        deleted: v.find("deleted").and_then(Value::as_bool).unwrap_or(false),
        media: proto::text_field(v, "media").to_string(),
        from_kind: proto::text_field(v, "from_kind").to_string(),
        emoji_only: v
            .find("emoji_only")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        entities,
    }
}

impl DataProvider for CxxDataProvider {
    fn chats(&self, limit: usize) -> Vec<Chat> {
        let args = proto::map(vec![("limit", proto::int(limit as i64))]);
        self.callbacks
            .data_op(&self.account, "chats.list", &args)
            .and_then(|v| v.find("value").cloned())
            .and_then(|v| v.as_array().map(|a| a.iter().map(chat_from_cbor).collect()))
            .unwrap_or_default()
    }

    fn chat(&self, id: i64) -> Option<Chat> {
        let args = proto::map(vec![("chat", proto::int(id))]);
        let resp = self.callbacks.data_op(&self.account, "chat.info", &args)?;
        if resp.find("ok").and_then(Value::as_bool) != Some(true) {
            return None;
        }
        resp.find("value").map(chat_from_cbor)
    }

    fn history(
        &self,
        chat: i64,
        limit: usize,
        before: i64,
        topic: i64,
        from_user: i64,
    ) -> Vec<Message> {
        let args = proto::map(vec![
            ("chat", proto::int(chat)),
            ("limit", proto::int(limit as i64)),
            ("before", proto::int(before)),
            ("topic", proto::int(topic)),
            ("from_user", proto::int(from_user)),
        ]);
        self.callbacks
            .data_op(&self.account, "messages.history", &args)
            .and_then(|v| v.find("value").cloned())
            .and_then(|v| {
                v.as_array()
                    .map(|a| a.iter().map(message_from_cbor).collect())
            })
            .unwrap_or_default()
    }

    fn account(&self) -> Account {
        let Some(resp) = self
            .callbacks
            .data_op(&self.account, "account.info", &Value::Null)
        else {
            return Account::default();
        };
        let Some(v) = resp.find("value") else {
            return Account::default();
        };
        Account {
            id: proto::int_field(v, "id", 0),
            name: proto::text_field(v, "name").to_string(),
            username: proto::text_field(v, "username").to_string(),
            premium: v.find("premium").and_then(Value::as_bool).unwrap_or(false),
            phone: proto::text_field(v, "phone").to_string(),
        }
    }

    fn server_time(&self) -> i64 {
        self.callbacks
            .data_op(&self.account, "time.now", &Value::Null)
            .and_then(|v| v.find("value").and_then(Value::as_int))
            .unwrap_or_else(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
            })
    }

    fn stars(&self) -> i64 {
        self.callbacks
            .data_op(&self.account, "stars.balance", &Value::Null)
            .and_then(|v| v.find("value").and_then(Value::as_int))
            .unwrap_or(0)
    }

    fn send_message(&self, msg: &OutgoingMessage) -> SendResult {
        let args = proto::map(vec![
            ("chat", proto::int(msg.chat)),
            ("text", proto::text(&msg.text)),
            ("reply_to", proto::int(msg.reply_to)),
            ("topic", proto::int(msg.topic)),
            ("silent", proto::bool_val(msg.silent)),
            ("schedule", proto::int(msg.schedule)),
            (
                "wait_for_server_id",
                proto::bool_val(msg.wait_for_server_id),
            ),
            (
                "entities",
                Value::Array(msg.entities.iter().map(TextEntity::to_cbor).collect()),
            ),
        ]);
        let Some(resp) = self
            .callbacks
            .data_op(&self.account, "messages.send", &args)
        else {
            return SendResult {
                error: "unavailable".to_string(),
                local_id: 0,
                server_id: 0,
            };
        };
        if resp.find("ok").and_then(Value::as_bool) != Some(true) {
            return SendResult {
                error: proto::text_field(&resp, "error").to_string(),
                local_id: 0,
                server_id: 0,
            };
        }
        let val = resp.find("value");
        SendResult {
            error: String::new(),
            local_id: val.map_or(0, |v| proto::int_field(v, "local_id", 0)),
            server_id: val.map_or(0, |v| proto::int_field(v, "id", 0)),
        }
    }

    fn toast(&self, text: &str) {
        let args = proto::map(vec![("text", proto::text(text))]);
        let _ = self.callbacks.data_op(&self.account, "ui.toast", &args);
    }

    fn notify(&self, title: &str, text: &str) -> String {
        let args = proto::map(vec![
            ("title", proto::text(title)),
            ("text", proto::text(text)),
        ]);
        match self.callbacks.data_op(&self.account, "notify.show", &args) {
            Some(resp) if resp.find("ok").and_then(Value::as_bool) == Some(true) => String::new(),
            Some(resp) => proto::text_field(&resp, "error").to_string(),
            None => "unavailable".to_string(),
        }
    }

    fn set_notify_rules(&self, plugin: &str, rules: &[NotifyRule]) -> String {
        let arr: Vec<Value> = rules
            .iter()
            .map(|r| {
                proto::map(vec![
                    ("chat", proto::int(r.chat)),
                    ("sender", proto::int(r.sender)),
                    ("contains", proto::text(&r.contains)),
                ])
            })
            .collect();
        let args = proto::map(vec![
            ("plugin", proto::text(plugin)),
            ("rules", Value::Array(arr)),
        ]);
        match self
            .callbacks
            .data_op(&self.account, "notify.set_rules", &args)
        {
            Some(resp) if resp.find("ok").and_then(Value::as_bool) == Some(true) => String::new(),
            Some(resp) => proto::text_field(&resp, "error").to_string(),
            None => "unavailable".to_string(),
        }
    }

    fn custom_op(&self, op: &str, args: &Value) -> Option<Value> {
        self.callbacks.data_op(&self.account, op, args)
    }
}

struct CxxTransport {
    callbacks: Arc<SendSyncCallbacks>,
}

impl Transport for CxxTransport {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse, FetchError> {
        let headers: Vec<Value> = request
            .headers
            .iter()
            .map(|(k, v)| Value::Array(vec![proto::text(k), proto::text(v)]))
            .collect();
        let args = proto::map(vec![
            ("method", proto::text(&request.method)),
            ("url", proto::text(&request.url)),
            ("host", proto::text(&request.host)),
            ("port", proto::int(i64::from(request.port))),
            ("headers", Value::Array(headers)),
            ("body", Value::Bytes(request.body.clone())),
            ("timeout", proto::int(i64::from(request.timeout_ms))),
            ("local", proto::bool_val(request.local)),
        ]);
        let resp = self
            .callbacks
            .transport_op(&request.plugin, &request.account, "net.fetch", &args)
            .ok_or_else(|| FetchError {
                code: "unavailable".to_string(),
                message: "transport unavailable".to_string(),
            })?;
        if resp.find("ok").and_then(Value::as_bool) != Some(true) {
            return Err(FetchError {
                code: proto::text_field(&resp, "error").to_string(),
                message: proto::text_field(&resp, "message").to_string(),
            });
        }
        let val = resp.find("value").unwrap_or(&Value::Null);
        let resp_headers = val
            .find("headers")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|pair| {
                        let items = pair.as_array()?;
                        Some((
                            items.first()?.as_text()?.to_string(),
                            items.get(1)?.as_text()?.to_string(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(FetchResponse {
            status: proto::int_field(val, "status", 0) as i32,
            headers: resp_headers,
            body: val
                .find("body")
                .and_then(Value::as_bytes)
                .unwrap_or(&[])
                .to_vec(),
        })
    }

    fn traffic(&self, plugin: &str) -> NetTraffic {
        let Some(resp) = self
            .callbacks
            .transport_op(plugin, "", "net.traffic", &Value::Null)
        else {
            return NetTraffic::default();
        };
        let Some(val) = resp.find("value") else {
            return NetTraffic::default();
        };
        NetTraffic {
            received: proto::int_field(val, "received", 0).max(0) as u64,
            sent: proto::int_field(val, "sent", 0).max(0) as u64,
            open: proto::int_field(val, "open", 0) as i32,
        }
    }

    fn custom_socket(&self, op: &str, args: &Value) -> Option<Value> {
        self.callbacks.transport_op("", "", op, args)
    }
}

pub struct RustPluginManager {
    inner: PluginManager,
}

fn manifest_to_cbor(m: &Manifest) -> Value {
    let perms: Vec<Value> = m
        .permissions
        .iter()
        .map(|p| {
            proto::map(vec![
                ("id", proto::text(&p.id)),
                ("reason", proto::text(p.reason.get("default"))),
                ("scope", proto::text(&p.scope)),
                ("required", proto::bool_val(p.required)),
                ("mode", proto::text(&p.mode)),
            ])
        })
        .collect();
    let menus: Vec<Value> = m
        .menus
        .iter()
        .map(|mi| {
            proto::map(vec![
                ("surface", proto::text(&mi.surface)),
                ("id", proto::text(&mi.id)),
                ("title", proto::text(mi.title.get("default"))),
                ("icon", proto::text(&mi.icon)),
                ("priority", proto::int(i64::from(mi.priority))),
            ])
        })
        .collect();
    let commands: Vec<Value> = m
        .commands
        .iter()
        .map(|c| {
            proto::map(vec![
                ("name", proto::text(&c.name)),
                ("description", proto::text(c.description.get("default"))),
            ])
        })
        .collect();
    let events: Vec<Value> = m.events.iter().map(proto::text).collect();
    let mut fields = vec![
        ("id", proto::text(&m.id)),
        ("name", proto::text(m.name.get("default"))),
        ("version", proto::text(m.version.text())),
        ("description", proto::text(m.description.get("default"))),
        ("authorName", proto::text(&m.author_name)),
        ("authorUrl", proto::text(&m.author_url)),
        ("license", proto::text(&m.license)),
        ("homepage", proto::text(&m.homepage)),
        ("repository", proto::text(&m.repository)),
        ("icon", proto::text(&m.icon)),
        ("kind", proto::text(&m.kind)),
        ("module", proto::text(&m.module)),
        ("memoryMb", proto::int(i64::from(m.memory_mb))),
        ("eventTimeoutMs", proto::int(i64::from(m.event_timeout_ms))),
        ("storageMb", proto::int(i64::from(m.storage_mb))),
        ("settingsPage", proto::bool_val(m.settings_page)),
        ("background", proto::bool_val(m.background)),
        ("permissions", Value::Array(perms)),
        ("menus", Value::Array(menus)),
        ("commands", Value::Array(commands)),
        ("events", Value::Array(events)),
    ];
    if let Some(ref tw) = m.tested_with {
        fields.push(("testedWith", proto::text(tw.text())));
    }
    if m.translator.declared {
        fields.push((
            "translator",
            proto::map(vec![
                ("name", proto::text(&m.translator.name)),
                ("maxChars", proto::int(i64::from(m.translator.max_chars))),
                (
                    "languages",
                    Value::Array(m.translator.languages.iter().map(proto::text).collect()),
                ),
            ]),
        ));
    }
    if m.ai_provider.declared {
        fields.push((
            "aiProvider",
            proto::map(vec![
                ("name", proto::text(&m.ai_provider.name)),
                ("maxChars", proto::int(i64::from(m.ai_provider.max_chars))),
            ]),
        ));
    }
    if m.transcriber.declared {
        fields.push((
            "transcriber",
            proto::map(vec![
                ("name", proto::text(&m.transcriber.name)),
                (
                    "maxSeconds",
                    proto::int(i64::from(m.transcriber.max_seconds)),
                ),
            ]),
        ));
    }
    proto::map(fields)
}

fn ffi_sandbox_supported() -> bool {
    sandbox::supported()
}

fn ffi_seal_executable(path: &str, hash: &str) -> ffi::FfiSealResult {
    match seal_executable(path, hash) {
        Ok(handle) => ffi::FfiSealResult {
            ok: true,
            handle,
            error: String::new(),
        },
        Err(error) => ffi::FfiSealResult {
            ok: false,
            handle: -1,
            error,
        },
    }
}

fn ffi_close_executable(handle: isize) {
    close_executable(handle);
}

fn ffi_resolve_current(root: &str) -> String {
    let root_path = Path::new(root);
    let current = root_path.join("current");
    if let Ok(target) = std::fs::read_link(&current) {
        let resolved = if target.is_absolute() {
            target
        } else {
            root_path.join(target)
        };
        return resolved.to_string_lossy().into_owned();
    }
    if let Ok(text) = std::fs::read_to_string(&current) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return root_path.join(trimmed).to_string_lossy().into_owned();
        }
    }
    String::new()
}

fn ffi_base64_encode(data: &[u8]) -> String {
    base64_encode(data)
}

fn ffi_base64_decode(text: &str) -> Vec<u8> {
    base64_decode(text).unwrap_or_default()
}

fn to_pk(key: &[u8]) -> Option<[u8; 32]> {
    if key.len() != 32 {
        return None;
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(key);
    Some(out)
}

fn ffi_fingerprint(public_key: &[u8]) -> String {
    to_pk(public_key).map_or_else(String::new, |k| fingerprint(&k))
}

fn ffi_ed25519_verify(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Some(pk) = to_pk(key) else {
        return false;
    };
    if signature.len() != 64 {
        return false;
    }
    let mut sig = [0u8; 64];
    sig.copy_from_slice(signature);
    ed25519_verify(&pk, message, &sig)
}

fn ffi_parse_runtime_index(text: &str, key: &[u8]) -> ffi::FfiRuntimeIndex {
    let Some(pk) = to_pk(key) else {
        return ffi::FfiRuntimeIndex {
            ok: false,
            revision: 0,
            min_revision: 0,
            host: 0,
            wasmtime: String::new(),
            python: String::new(),
            acceptable: false,
            bundles: Vec::new(),
            error: "invalid public key length".to_string(),
        };
    };
    match runtime_bundle::parse_runtime_index(text, &pk) {
        Ok(idx) => ffi::FfiRuntimeIndex {
            ok: true,
            revision: idx.revision,
            min_revision: idx.min_revision,
            host: idx.host,
            wasmtime: idx.wasmtime.clone(),
            python: idx.python.clone(),
            acceptable: runtime_bundle::acceptable(&idx),
            bundles: idx
                .bundles
                .into_iter()
                .map(|(platform, b)| ffi::FfiRuntimeBundle {
                    platform,
                    post: b.post,
                    hash: b.hash,
                    size: b.size,
                    host_hash: b.host_hash,
                    python_hash: b.python_hash,
                })
                .collect(),
            error: String::new(),
        },
        Err(error) => ffi::FfiRuntimeIndex {
            ok: false,
            revision: 0,
            min_revision: 0,
            host: 0,
            wasmtime: String::new(),
            python: String::new(),
            acceptable: false,
            bundles: Vec::new(),
            error,
        },
    }
}

fn ffi_save_runtime_policy(root: &str, index_text: &str, key: &[u8]) -> bool {
    let Some(pk) = to_pk(key) else {
        return false;
    };
    let Ok(idx) = runtime_bundle::parse_runtime_index(index_text, &pk) else {
        return false;
    };
    runtime_bundle::save_runtime_policy(Path::new(root), &idx);
    true
}

fn ffi_install_runtime(
    archive: &[u8],
    index_text: &str,
    key: &[u8],
    platform: &str,
    root: &str,
) -> ffi::FfiInstalledRuntime {
    let err_out = |error: String| ffi::FfiInstalledRuntime {
        ok: false,
        revision: 0,
        host: 0,
        wasmtime: String::new(),
        python: String::new(),
        host_hash: String::new(),
        python_hash: String::new(),
        directory: String::new(),
        error,
    };
    let Some(pk) = to_pk(key) else {
        return err_out("invalid public key".to_string());
    };
    let index = match runtime_bundle::parse_runtime_index(index_text, &pk) {
        Ok(i) => i,
        Err(e) => return err_out(e),
    };
    let Some(bundle) = runtime_bundle::bundle_for(&index, platform).cloned() else {
        return err_out(format!("no runtime bundle for `{platform}`"));
    };
    match runtime_bundle::install_runtime(archive, &index, &bundle, Path::new(root)) {
        Ok(rt) => ffi::FfiInstalledRuntime {
            ok: true,
            revision: rt.revision,
            host: rt.host,
            wasmtime: rt.wasmtime,
            python: rt.python,
            host_hash: rt.host_hash,
            python_hash: rt.python_hash,
            directory: rt.directory.to_string_lossy().into_owned(),
            error: String::new(),
        },
        Err(e) => err_out(e),
    }
}

fn ffi_read_trusted_runtime(root: &str, key: &[u8], platform: &str) -> ffi::FfiInstalledRuntime {
    let none = ffi::FfiInstalledRuntime {
        ok: false,
        revision: 0,
        host: 0,
        wasmtime: String::new(),
        python: String::new(),
        host_hash: String::new(),
        python_hash: String::new(),
        directory: String::new(),
        error: String::new(),
    };
    let Some(pk) = to_pk(key) else {
        return none;
    };
    match runtime_bundle::read_trusted_runtime(Path::new(root), &pk, platform) {
        Some(rt) => ffi::FfiInstalledRuntime {
            ok: true,
            revision: rt.revision,
            host: rt.host,
            wasmtime: rt.wasmtime,
            python: rt.python,
            host_hash: rt.host_hash,
            python_hash: rt.python_hash,
            directory: rt.directory.to_string_lossy().into_owned(),
            error: String::new(),
        },
        None => none,
    }
}

fn ffi_remove_runtime(root: &str) {
    runtime_bundle::remove_runtime(Path::new(root));
}

fn ffi_permission_danger(id: &str, scope: &str) -> u8 {
    permission_danger(id, scope) as u8
}

fn ffi_risk_notes(granted: &[String]) -> Vec<ffi::FfiRiskNote> {
    let set: BTreeSet<String> = granted.iter().cloned().collect();
    risk_notes(&set)
        .into_iter()
        .map(|n| ffi::FfiRiskNote {
            risk: n.risk as u8,
            text: n.text,
        })
        .collect()
}

fn ffi_validate_ui_page(cbor_bytes: &[u8]) -> String {
    let val = match fgpl_cbor::decode(cbor_bytes, Limits::default()) {
        Ok(v) => v,
        Err(e) => return e.to_string(),
    };
    match validate_page(&val) {
        Ok(_) => String::new(),
        Err(e) => e,
    }
}

fn ffi_valid_emoji_icon(name: &str) -> bool {
    valid_emoji_icon(name)
}

fn ffi_folder_check_root(candidate: &str) -> ffi::FfiFolderCheckResult {
    let path = Path::new(candidate);
    let Ok(canon) = std::fs::canonicalize(path) else {
        return ffi::FfiFolderCheckResult {
            ok: false,
            canonical: String::new(),
            fail_code: 1,
        };
    };
    if !canon.is_dir() {
        return ffi::FfiFolderCheckResult {
            ok: false,
            canonical: String::new(),
            fail_code: 0,
        };
    }
    if !folder::folder_allowed(&canon, &[]) {
        return ffi::FfiFolderCheckResult {
            ok: false,
            canonical: String::new(),
            fail_code: 2,
        };
    }
    ffi::FfiFolderCheckResult {
        ok: true,
        canonical: canon.to_string_lossy().into_owned(),
        fail_code: 0,
    }
}

fn ffi_is_public_address(ip: &str) -> bool {
    ip.parse::<IpAddr>().is_ok_and(|addr| !is_private_ip(addr))
}

fn ffi_parse_url(url: &str, local: bool) -> ffi::FfiUrlResult {
    let schemes: &[&str] = if local {
        &["http", "https", "ws", "wss"]
    } else {
        &["https", "wss"]
    };
    let ports: &[(i32, i32)] = if local { &[(1, 65535)] } else { &[] };
    match validate_url(url, schemes, ports) {
        Ok(parsed) => ffi::FfiUrlResult {
            ok: true,
            scheme: parsed.scheme,
            host: parsed.host,
            port: parsed.port,
            local: parsed.local,
            error: String::new(),
        },
        Err(error) => ffi::FfiUrlResult {
            ok: false,
            scheme: String::new(),
            host: String::new(),
            port: 0,
            local: false,
            error,
        },
    }
}

fn ffi_open_package_cbor(archive: &[u8]) -> ffi::FfiBytesResult {
    match open_package(archive) {
        Ok(pkg) => {
            let mut icon_bytes = Vec::new();
            if !pkg.manifest.icon.is_empty()
                && let Some(bytes) = pkg.files.get(&pkg.manifest.icon)
            {
                icon_bytes = bytes.clone();
            }
            let payload = proto::map(vec![
                ("manifest", manifest_to_cbor(&pkg.manifest)),
                (
                    "signed",
                    proto::bool_val(pkg.signature == SignatureState::Valid),
                ),
                ("publisher", proto::text(&pkg.publisher)),
                ("iconBytes", Value::Bytes(icon_bytes)),
            ]);
            ffi::FfiBytesResult {
                ok: true,
                error_code: 0,
                bytes: fgpl_cbor::encode(&payload),
                error: String::new(),
            }
        }
        Err(err) => ffi::FfiBytesResult {
            ok: false,
            error_code: 0,
            bytes: Vec::new(),
            error: err.details.join("; "),
        },
    }
}

fn ffi_claimed_reserved_name(id: &str, author: &str) -> u8 {
    let m = Manifest {
        id: id.to_string(),
        author_name: author.to_string(),
        ..Manifest::default()
    };
    claimed_reserved_name(&m) as u8
}

fn ffi_outdated(tested_with: &str, app_version: &str) -> bool {
    let m = Manifest {
        tested_with: Version::parse(tested_with),
        ..Manifest::default()
    };
    let mut env = HostEnvironment::default();
    if let Some(v) = Version::parse(app_version) {
        env.app = v;
    }
    outdated(&m, &env)
}

fn ffi_new_manager(
    init: &ffi::FfiManagerInit,
    callbacks: UniquePtr<ffi::HostCallbacks>,
) -> Box<RustPluginManager> {
    let mut env = HostEnvironment {
        premium: init.premium,
        ..HostEnvironment::default()
    };
    if let Some(ver) = Version::parse(&init.app_version) {
        env.app = ver;
    }
    let shared_cb = Arc::new(SendSyncCallbacks(callbacks));
    let cb_data = Arc::clone(&shared_cb);
    let cb_transport = Arc::clone(&shared_cb);
    let cb_ui = Arc::clone(&shared_cb);
    let cb_stopped = Arc::clone(&shared_cb);

    let services = ManagerServices {
        data: None,
        data_for: Some(Arc::new(move |account: &str| {
            Some(Arc::new(CxxDataProvider {
                account: account.to_string(),
                callbacks: Arc::clone(&cb_data),
            }) as Arc<dyn DataProvider>)
        })),
        transport: Some(Arc::new(CxxTransport {
            callbacks: cb_transport,
        })),
        ui: Some(Arc::new(
            move |plugin: &str, account: &str, kind: &str, payload: &Value| {
                cb_ui.ui_op(plugin, account, kind, payload)
            },
        )),
        log_sink: None,
        stopped: Some(Arc::new(move |plugin: &str, account: &str| {
            cb_stopped.stopped(plugin, account);
        })),
    };

    let cfg = ManagerConfig {
        root: PathBuf::from(&init.root),
        host: HostConfig {
            path: init.host_path.clone(),
            executable_fd: init.executable_fd,
            address_space_mb: init.address_space_mb,
            reservation_mb: init.reservation_mb,
            ..HostConfig::default()
        },
        python: PythonRuntime {
            wasm: PathBuf::from(&init.python_wasm),
            library: PathBuf::from(&init.python_library),
            sdk: PathBuf::from(&init.python_sdk),
            expected_hash: init.python_hash.clone(),
            version: "3.14".to_string(),
        },
        environment: env,
        services,
        private_folders: init.private_folders.iter().map(PathBuf::from).collect(),
        ..ManagerConfig::default()
    };
    Box::new(RustPluginManager {
        inner: PluginManager::new(cfg),
    })
}

impl RustPluginManager {
    fn install(
        &mut self,
        archive: &[u8],
        allow_downgrade: bool,
        accept_unsigned: bool,
        accept_new_publisher: bool,
        allow_reserved: bool,
    ) -> ffi::FfiInstallOutcome {
        let opts = InstallOptions {
            allow_downgrade,
            accept_unsigned,
            accept_new_publisher,
            allow_reserved,
        };
        match self.inner.install(archive, opts) {
            Ok(report) => ffi::FfiInstallOutcome {
                ok: true,
                error_code: 0,
                details: Vec::new(),
                id: report.id,
                version: report.version,
                updated: report.updated,
                signed_package: report.signed_package,
                publisher: report.publisher,
                new_requests: report.new_requests,
            },
            Err(fail) => ffi::FfiInstallOutcome {
                ok: false,
                error_code: fail.error as u8,
                details: fail.details,
                id: String::new(),
                version: String::new(),
                updated: false,
                signed_package: false,
                publisher: String::new(),
                new_requests: Vec::new(),
            },
        }
    }

    fn uninstall(&mut self, id: &str, remove_data: bool) -> bool {
        self.inner.uninstall(id, remove_data)
    }

    fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        self.inner.set_enabled(id, enabled)
    }

    fn start(&mut self, id: &str) -> bool {
        self.inner.set_enabled(id, true)
    }

    fn grant(
        &mut self,
        id: &str,
        account: &str,
        granted: &[String],
        selected_chats: bool,
        chats: &[i64],
        folder_path: &str,
    ) -> bool {
        let decision = GrantDecision {
            granted: granted.iter().cloned().collect(),
            chats: if selected_chats {
                Some(chats.iter().copied().collect())
            } else {
                None
            },
            folder: folder_path.to_string(),
        };
        self.inner.grant(id, account, &decision)
    }

    fn claim_chats(&mut self, _account: &str) {}

    fn send_cbor(&mut self, id: &str, account: &str, event_cbor: &[u8]) -> bool {
        let Ok(ev) = fgpl_cbor::decode(event_cbor, Limits::default()) else {
            return false;
        };
        self.inner.send(id, account, &ev)
    }

    fn dispatch_cbor(&mut self, account: &str, event_cbor: &[u8]) -> ffi::FfiDispatchReport {
        let Ok(ev) = fgpl_cbor::decode(event_cbor, Limits::default()) else {
            return ffi::FfiDispatchReport {
                queued: 0,
                skipped: 0,
                dropped: 0,
                started: 0,
                delivered: 0,
                failed: 1,
            };
        };
        let r = self.inner.dispatch(account, &ev);
        ffi::FfiDispatchReport {
            queued: r.queued,
            skipped: r.skipped,
            dropped: r.dropped,
            started: r.started,
            delivered: r.delivered,
            failed: r.failed,
        }
    }

    fn start_enabled(&mut self, account: &str) -> ffi::FfiDispatchReport {
        let r = self.inner.dispatch(
            account,
            &proto::map(vec![("type", proto::text("app.start"))]),
        );
        ffi::FfiDispatchReport {
            queued: r.queued,
            skipped: r.skipped,
            dropped: r.dropped,
            started: r.started,
            delivered: r.delivered,
            failed: r.failed,
        }
    }

    fn transform_outgoing(
        &mut self,
        account: &str,
        chat: i64,
        secret: bool,
        text: &str,
    ) -> ffi::FfiOutgoingOutcome {
        let info = OutgoingInfo {
            chat,
            secret,
            text: text.to_string(),
            ..OutgoingInfo::default()
        };
        let r = self.inner.transform_outgoing(account, &info);
        ffi::FfiOutgoingOutcome {
            blocked: r.blocked,
            dropped: r.dropped,
            text: r.text,
            plugin: r.plugin,
            reason: r.reason,
        }
    }

    fn transform_incoming(
        &mut self,
        account: &str,
        chat: i64,
        secret: bool,
        text: &str,
        service: bool,
        edited: bool,
    ) -> ffi::FfiIncomingOutcome {
        let info = IncomingInfo {
            chat,
            secret,
            text: text.to_string(),
            service,
            edited,
            ..IncomingInfo::default()
        };
        let r = self.inner.transform_incoming(account, &info);
        ffi::FfiIncomingOutcome {
            hidden: r.hidden,
            silenced: r.silenced,
            has_text: r.text.is_some(),
            text: r.text.unwrap_or_default(),
            plugin: r.plugin,
            reason: r.reason,
        }
    }

    fn translate(
        &mut self,
        account: &str,
        plugin: &str,
        to: &str,
        items: &[String],
    ) -> ffi::FfiTranslateOutcome {
        let r = self.inner.translate(
            account,
            plugin,
            &TranslateRequest {
                to: to.to_string(),
                items: items.to_vec(),
            },
        );
        ffi::FfiTranslateOutcome {
            error: r.error,
            items: r.items,
        }
    }

    fn ai(&mut self, account: &str, plugin: &str, req: &ffi::FfiAiRequest) -> ffi::FfiAiOutcome {
        let r = self.inner.ai(
            account,
            plugin,
            &AiRequest {
                text: req.text.clone(),
                translate_to: req.translate_to.clone(),
                tone: req.tone.clone(),
                prompt: req.prompt.clone(),
                proofread: req.proofread,
                emojify: req.emojify,
            },
        );
        ffi::FfiAiOutcome {
            error: r.error,
            text: r.text,
        }
    }

    fn transcribe(
        &mut self,
        account: &str,
        plugin: &str,
        chat: i64,
        message: i64,
        duration: i64,
        video: bool,
    ) -> ffi::FfiTranscribeOutcome {
        let r = self.inner.transcribe(
            account,
            plugin,
            &TranscribeRequest {
                chat,
                message,
                duration,
                video,
            },
        );
        ffi::FfiTranscribeOutcome {
            error: r.error,
            text: r.text,
        }
    }

    fn export_settings(&mut self, id: &str) -> ffi::FfiBytesResult {
        match self.inner.export_settings(id) {
            Ok(bytes) => ffi::FfiBytesResult {
                ok: true,
                error_code: 0,
                bytes,
                error: String::new(),
            },
            Err(error) => ffi::FfiBytesResult {
                ok: false,
                error_code: 1,
                bytes: Vec::new(),
                error,
            },
        }
    }

    fn import_settings(&mut self, id: &str, data: &[u8]) -> i64 {
        match self.inner.import_settings(id, data) {
            Ok(n) => n as i64,
            Err(_) => -1,
        }
    }

    fn on_lock(&mut self) {
        self.inner.on_lock();
    }

    fn on_unlock(&mut self) {
        self.inner.on_unlock();
    }

    fn on_logout(&mut self, account: &str) {
        self.inner.on_logout(account);
    }

    fn set_hidden(&mut self, hidden: bool) {
        self.inner.set_hidden(hidden);
    }

    fn clear_log(&mut self, id: &str) {
        self.inner.clear_log(id);
    }

    fn pump(&mut self) -> i32 {
        self.inner.pump()
    }

    fn wants_event(&self, event_type: &str) -> bool {
        self.inner.snapshot().wants(event_type)
    }

    fn snapshot_cbor(&self) -> Vec<u8> {
        let snap = self.inner.snapshot();
        let plugins: Vec<Value> = snap
            .plugins
            .iter()
            .map(|p| {
                proto::map(vec![
                    ("id", proto::text(&p.id)),
                    ("name", proto::text(&p.name)),
                    ("version", proto::text(&p.version)),
                    ("enabled", proto::bool_val(p.enabled)),
                    ("signed", proto::bool_val(p.signed_package)),
                    ("publisher", proto::text(&p.publisher)),
                    ("disabledReason", proto::text(&p.disabled_reason)),
                    ("lastFailure", proto::text(&p.last_failure)),
                    ("status", proto::int(i64::from(p.status as u8))),
                    ("events", proto::int(p.stats.events as i64)),
                    ("failures", proto::int(p.stats.failures as i64)),
                    ("cpuMs", proto::int(p.stats.cpu_ms as i64)),
                    ("memoryBytes", proto::int(p.stats.memory_bytes as i64)),
                ])
            })
            .collect();
        let manifests: Vec<(String, Value)> = snap
            .manifests
            .iter()
            .map(|(id, m)| (id.clone(), manifest_to_cbor(m)))
            .collect();
        let grants: Vec<(String, Value)> = snap
            .grants
            .iter()
            .map(|(id, g)| {
                let per_acc: Vec<(String, Value)> = g
                    .chats
                    .iter()
                    .map(|(acc, ids)| {
                        (
                            acc.clone(),
                            Value::Array(ids.iter().map(|&i| Value::Int(i)).collect()),
                        )
                    })
                    .collect();
                (
                    id.clone(),
                    proto::map(vec![
                        (
                            "granted",
                            Value::Array(g.granted.iter().map(proto::text).collect()),
                        ),
                        ("selectedChats", proto::bool_val(g.selected_chats)),
                        ("chats", Value::Map(per_acc)),
                        ("folder", proto::text(&g.folder)),
                    ]),
                )
            })
            .collect();
        let wanted: Vec<Value> = snap.wanted_events.iter().map(proto::text).collect();
        let logs: Vec<(String, Value)> = snap
            .logs
            .iter()
            .map(|(id, lines)| {
                let arr: Vec<Value> = lines
                    .iter()
                    .map(|l| {
                        proto::map(vec![
                            ("unixMs", proto::int(l.unix_ms)),
                            ("text", proto::text(&l.text)),
                            ("fromApp", proto::bool_val(l.from_app)),
                        ])
                    })
                    .collect();
                (id.clone(), Value::Array(arr))
            })
            .collect();
        let doc = proto::map(vec![
            ("loaded", proto::bool_val(true)),
            ("locked", proto::bool_val(snap.locked)),
            ("hidden", proto::bool_val(snap.hidden)),
            ("plugins", Value::Array(plugins)),
            ("manifests", Value::Map(manifests)),
            ("grants", Value::Map(grants)),
            ("wantedEvents", Value::Array(wanted)),
            ("logs", Value::Map(logs)),
        ]);
        fgpl_cbor::encode(&doc)
    }

    fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}
