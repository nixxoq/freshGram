use crate::broker::{Broker, BrokerServices, DataProvider, Transport};
use crate::database::Database;
use crate::host_client::{HostClient, HostConfig, LoadRequest, ModuleCache};
use crate::manifest::{
    CompatIssue, HostEnvironment, IncomingInfo, Manifest, MenuWhen, OutgoingInfo,
    PermissionRequest, ReservedName, check_compatibility, claimed_reserved_name, outdated,
};
use crate::package::{Package, SignatureState, open_package};
use crate::permissions::{GrantDecision, make_grants, new_requests};
use crate::storage::{SharedStorage, Storage};
use crate::text_markup::TextEntity;
use fgpl_cbor::{Limits, Value, proto};
use fgpl_sys::process::{replace_file_atomic, write_durable};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default)]
pub struct LogLine {
    pub unix_ms: i64,
    pub text: String,
    pub from_app: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PythonRuntime {
    pub wasm: PathBuf,
    pub library: PathBuf,
    pub sdk: PathBuf,
    pub expected_hash: String,
    pub version: String,
}

pub type DataForCallback = Arc<dyn Fn(&str) -> Option<Arc<dyn DataProvider>> + Send + Sync>;
pub type ManagerUiCallback = Arc<dyn Fn(&str, &str, &str, &Value) -> bool + Send + Sync>;
pub type LogSinkCallback = Arc<dyn Fn(&str, &LogLine) + Send + Sync>;
pub type StoppedCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;
type BrokerUiCallback = Arc<dyn Fn(&str, &Value) -> bool + Send + Sync>;

#[derive(Default)]
pub struct ManagerServices {
    pub data: Option<Arc<dyn DataProvider>>,
    pub data_for: Option<DataForCallback>,
    pub transport: Option<Arc<dyn Transport>>,
    pub ui: Option<ManagerUiCallback>,
    pub log_sink: Option<LogSinkCallback>,
    pub stopped: Option<StoppedCallback>,
}

#[derive(Default)]
pub struct ManagerConfig {
    pub root: PathBuf,
    pub host: HostConfig,
    pub python: PythonRuntime,
    pub cache: ModuleCache,
    pub environment: HostEnvironment,
    pub services: ManagerServices,
    pub log_lines: usize,
    pub private_folders: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct InstallOptions {
    pub allow_downgrade: bool,
    pub accept_unsigned: bool,
    pub accept_new_publisher: bool,
    pub allow_reserved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum InstallError {
    Package = 0,
    Incompatible = 1,
    UnsignedRefused = 2,
    PublisherChanged = 3,
    ReservedName = 4,
    SameVersion = 5,
    DowngradeRefused = 6,
    MissingDependency = 7,
    Conflict = 8,
    Locked = 9,
    Io = 10,
}

#[derive(Clone, Debug)]
pub struct InstallFailure {
    pub error: InstallError,
    pub details: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct InstallReport {
    pub id: String,
    pub version: String,
    pub updated: bool,
    pub signed_package: bool,
    pub publisher: String,
    pub new_requests: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PluginStatus {
    #[default]
    Stopped = 0,
    Running = 1,
    Disabled = 2,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PluginStats {
    pub events: u64,
    pub failures: u64,
    pub dropped: u64,
    pub unloads: u64,
    pub cpu_ms: u64,
    pub memory_bytes: u64,
    pub net_received: u64,
    pub net_sent: u64,
    pub open_sockets: i32,
    pub running: i32,
}

#[derive(Clone, Debug, Default)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub previous_version: String,
    pub enabled: bool,
    pub pending_update: bool,
    pub signed_package: bool,
    pub publisher: String,
    pub disabled_reason: String,
    pub problem: String,
    pub status: PluginStatus,
    pub on_demand: bool,
    pub retry_in_ms: i64,
    pub last_failure: String,
    pub requests: Vec<PermissionRequest>,
    pub issues: Vec<CompatIssue>,
    pub tested_with: String,
    pub outdated: bool,
    pub stats: PluginStats,
}

#[derive(Clone, Debug, Default)]
pub struct ContributedMenu {
    pub surface: String,
    pub id: String,
    pub title: String,
    pub icon: String,
    pub when: MenuWhen,
    pub priority: i32,
}

#[derive(Clone, Debug, Default)]
pub struct ContributedCommand {
    pub name: String,
    pub description: String,
}

#[derive(Clone, Debug, Default)]
pub struct Contribution {
    pub id: String,
    pub name: String,
    pub menus: Vec<ContributedMenu>,
    pub commands: Vec<ContributedCommand>,
    pub settings_page: bool,
    pub translator_name: String,
    pub translator_languages: Vec<String>,
    pub translator_max_chars: i32,
    pub ai_provider_name: String,
    pub ai_provider_max_chars: i32,
    pub transcriber_name: String,
    pub transcriber_max_seconds: i32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DispatchReport {
    pub queued: i32,
    pub skipped: i32,
    pub dropped: i32,
    pub started: i32,
    pub delivered: i32,
    pub failed: i32,
}

#[derive(Clone, Debug, Default)]
pub struct OutgoingResult {
    pub blocked: bool,
    pub dropped: bool,
    pub text: String,
    pub entities: Option<Vec<TextEntity>>,
    pub silent: Option<bool>,
    pub schedule: Option<i64>,
    pub reply_to: Option<i64>,
    pub topic: Option<i64>,
    pub plugin: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct IncomingResult {
    pub hidden: bool,
    pub silenced: bool,
    pub text: Option<String>,
    pub entities: Option<Vec<TextEntity>>,
    pub plugin: String,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum IncomingMode {
    #[default]
    None = 0,
    Swap = 1,
    Hold = 2,
}

#[derive(Clone, Debug, Default)]
pub struct TranslateRequest {
    pub to: String,
    pub items: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub struct TranslateResult {
    pub error: String,
    pub items: Vec<String>,
    pub entities: Vec<Vec<TextEntity>>,
}

#[derive(Clone, Debug, Default)]
pub struct AiRequest {
    pub text: String,
    pub translate_to: String,
    pub tone: String,
    pub prompt: String,
    pub proofread: bool,
    pub emojify: bool,
}

#[derive(Clone, Debug, Default)]
pub struct AiResult {
    pub error: String,
    pub text: String,
    pub entities: Vec<TextEntity>,
}

#[derive(Clone, Debug, Default)]
pub struct TranscribeRequest {
    pub chat: i64,
    pub message: i64,
    pub duration: i64,
    pub video: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TranscribeResult {
    pub error: String,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct StoredGrant {
    pub granted: BTreeSet<String>,
    pub selected_chats: bool,
    pub chats: BTreeMap<String, BTreeSet<i64>>,
    pub folder: String,
}

impl StoredGrant {
    #[must_use]
    pub fn decision_for(&self, account: &str) -> GrantDecision {
        GrantDecision {
            granted: self.granted.clone(),
            chats: if self.selected_chats {
                Some(self.chats.get(account).cloned().unwrap_or_default())
            } else {
                None
            },
            folder: self.folder.clone(),
        }
    }
}

struct PluginRecord {
    id: String,
    name: String,
    enabled: bool,
    current: String,
    previous: String,
    publisher: String,
    signed_package: bool,
    manifest: Arc<Manifest>,
    grants: StoredGrant,
    storage: Option<Arc<SharedStorage>>,
    database: Option<Arc<Database>>,
    logs: Arc<Mutex<VecDeque<LogLine>>>,
    stats: PluginStats,
    last_failure: String,
}

struct RunningInstance {
    client: HostClient,
    broker: Broker,
    pending_async: Arc<Mutex<VecDeque<Value>>>,
}

#[derive(Clone, Debug, Default)]
pub struct ManagerSnapshot {
    pub plugins: Vec<PluginInfo>,
    pub manifests: BTreeMap<String, Arc<Manifest>>,
    pub grants: BTreeMap<String, StoredGrant>,
    pub logs: BTreeMap<String, Vec<LogLine>>,
    pub wanted_events: BTreeSet<String>,
    pub locked: bool,
    pub hidden: bool,
}

impl ManagerSnapshot {
    #[must_use]
    pub fn wants(&self, event: &str) -> bool {
        self.wanted_events.contains(event)
    }

    #[must_use]
    pub fn contributions(&self, language: &str) -> Vec<Contribution> {
        let mut out = Vec::new();
        for info in &self.plugins {
            if !info.enabled {
                continue;
            }
            let Some(m) = self.manifests.get(&info.id) else {
                continue;
            };
            out.push(Contribution {
                id: m.id.clone(),
                name: m.name.get(language),
                menus: m
                    .menus
                    .iter()
                    .map(|item| ContributedMenu {
                        surface: item.surface.clone(),
                        id: item.id.clone(),
                        title: item.title.get(language),
                        icon: item.icon.clone(),
                        when: item.when.clone(),
                        priority: item.priority,
                    })
                    .collect(),
                commands: m
                    .commands
                    .iter()
                    .map(|c| ContributedCommand {
                        name: c.name.clone(),
                        description: c.description.get(language),
                    })
                    .collect(),
                settings_page: m.settings_page,
                translator_name: if m.translator.declared {
                    m.translator.name.clone()
                } else {
                    String::new()
                },
                translator_languages: m.translator.languages.clone(),
                translator_max_chars: m.translator.max_chars,
                ai_provider_name: if m.ai_provider.declared {
                    m.ai_provider.name.clone()
                } else {
                    String::new()
                },
                ai_provider_max_chars: m.ai_provider.max_chars,
                transcriber_name: if m.transcriber.declared {
                    m.transcriber.name.clone()
                } else {
                    String::new()
                },
                transcriber_max_seconds: m.transcriber.max_seconds,
            });
        }
        out
    }

    #[must_use]
    pub fn transforms_outgoing(&self, info: &OutgoingInfo) -> bool {
        if info.secret {
            return false;
        }
        self.plugins.iter().any(|p| {
            p.enabled
                && self.manifests.get(&p.id).is_some_and(|m| {
                    m.outgoing.declared && (info.files.is_empty() || m.outgoing.media)
                })
        })
    }

    #[must_use]
    pub fn transforms_incoming(&self, info: &IncomingInfo) -> IncomingMode {
        if info.secret {
            return IncomingMode::None;
        }
        let mut mode = IncomingMode::None;
        for p in &self.plugins {
            if !p.enabled {
                continue;
            }
            if let Some(m) = self.manifests.get(&p.id)
                && m.incoming.declared
                && (!info.service || m.incoming.service)
            {
                if m.incoming.hold {
                    return IncomingMode::Hold;
                }
                mode = IncomingMode::Swap;
            }
        }
        mode
    }
}

struct TimerEntry {
    due_ms: i64,
    period_ms: i64,
}

type TimerMap = Arc<Mutex<BTreeMap<(String, String, String), TimerEntry>>>;
type MailQueue = Arc<Mutex<VecDeque<(String, String, String, Value)>>>;
type TranslateReplies = Arc<Mutex<BTreeMap<i64, TranslateResult>>>;
type AiReplies = Arc<Mutex<BTreeMap<i64, AiResult>>>;
type TranscribeReplies = Arc<Mutex<BTreeMap<i64, TranscribeResult>>>;

/// Manages installed plugins, permissions, storage, sandboxes, and event dispatch across accounts.
pub struct PluginManager {
    config: ManagerConfig,
    records: BTreeMap<String, PluginRecord>,
    instances: BTreeMap<(String, String), RunningInstance>,
    timers: TimerMap,
    mail: MailQueue,
    translate_replies: TranslateReplies,
    ai_replies: AiReplies,
    transcribe_replies: TranscribeReplies,
    next_provider_ticket: i64,
    locked: bool,
    hidden: bool,
}

impl PluginManager {
    #[must_use]
    pub fn new(config: ManagerConfig) -> Self {
        let mut mgr = Self {
            config,
            records: BTreeMap::new(),
            instances: BTreeMap::new(),
            timers: Arc::new(Mutex::new(BTreeMap::new())),
            mail: Arc::new(Mutex::new(VecDeque::new())),
            translate_replies: Arc::new(Mutex::new(BTreeMap::new())),
            ai_replies: Arc::new(Mutex::new(BTreeMap::new())),
            transcribe_replies: Arc::new(Mutex::new(BTreeMap::new())),
            next_provider_ticket: 1,
            locked: false,
            hidden: false,
        };
        mgr.load_state();
        mgr
    }

    pub fn install(
        &mut self,
        archive: &[u8],
        options: InstallOptions,
    ) -> Result<InstallReport, InstallFailure> {
        let pkg = open_package(archive).map_err(|e| InstallFailure {
            error: InstallError::Package,
            details: e.details,
        })?;
        let issues = check_compatibility(&pkg.manifest, &self.config.environment);
        if !issues.is_empty() {
            return Err(InstallFailure {
                error: InstallError::Incompatible,
                details: issues.into_iter().map(|i| i.detail).collect(),
            });
        }
        if pkg.signature == SignatureState::None && !options.accept_unsigned {
            return Err(InstallFailure {
                error: InstallError::UnsignedRefused,
                details: vec!["unsigned plugin package refused".to_string()],
            });
        }
        if !options.allow_reserved && claimed_reserved_name(&pkg.manifest) != ReservedName::None {
            return Err(InstallFailure {
                error: InstallError::ReservedName,
                details: vec!["plugin claims a reserved official name".to_string()],
            });
        }

        let mut updated = false;
        let mut added_reqs = Vec::new();
        let mut prev_version = String::new();
        let mut prev_grants = StoredGrant::default();

        if let Some(existing) = self.records.get(&pkg.manifest.id) {
            if pkg.manifest.version == existing.manifest.version {
                return Err(InstallFailure {
                    error: InstallError::SameVersion,
                    details: vec!["same version is already installed".to_string()],
                });
            }
            if pkg.manifest.version < existing.manifest.version && !options.allow_downgrade {
                return Err(InstallFailure {
                    error: InstallError::DowngradeRefused,
                    details: vec!["downgrade refused".to_string()],
                });
            }
            if !existing.publisher.is_empty()
                && existing.publisher != pkg.publisher
                && !options.accept_new_publisher
            {
                return Err(InstallFailure {
                    error: InstallError::PublisherChanged,
                    details: vec!["publisher key changed".to_string()],
                });
            }
            updated = true;
            added_reqs = new_requests(&existing.manifest, &pkg.manifest);
            prev_version = existing.current.clone();
            prev_grants = existing.grants.clone();
            self.stop_plugin(&pkg.manifest.id);
        }

        let id = pkg.manifest.id.clone();
        let version = pkg.manifest.version.text();
        let archive_path = self.archive_path(&id, &version);
        if let Some(parent) = archive_path.parent() {
            fs::create_dir_all(parent).map_err(|e| InstallFailure {
                error: InstallError::Io,
                details: vec![e.to_string()],
            })?;
        }
        if !write_durable(&archive_path, archive) {
            return Err(InstallFailure {
                error: InstallError::Io,
                details: vec!["failed to write plugin archive".to_string()],
            });
        }

        let report = InstallReport {
            id: id.clone(),
            version: version.clone(),
            updated,
            signed_package: pkg.signature == SignatureState::Valid,
            publisher: pkg.publisher.clone(),
            new_requests: added_reqs,
        };

        let record = PluginRecord {
            id: id.clone(),
            name: pkg.manifest.name.get("default"),
            enabled: false,
            current: version,
            previous: prev_version,
            publisher: pkg.publisher,
            signed_package: pkg.signature == SignatureState::Valid,
            manifest: Arc::new(pkg.manifest),
            grants: prev_grants,
            storage: None,
            database: None,
            logs: Arc::new(Mutex::new(VecDeque::new())),
            stats: PluginStats::default(),
            last_failure: String::new(),
        };
        self.records.insert(id, record);
        self.save_state();
        Ok(report)
    }

    pub fn uninstall(&mut self, id: &str, remove_data: bool) -> bool {
        self.stop_plugin(id);
        if self.records.remove(id).is_none() {
            return false;
        }
        let _ = fs::remove_dir_all(self.config.root.join("installed").join(id));
        if remove_data {
            let _ = fs::remove_dir_all(self.config.root.join("data").join(id));
        }
        self.save_state();
        true
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if !enabled {
            self.stop_plugin(id);
        }
        let Some(rec) = self.records.get_mut(id) else {
            return false;
        };
        rec.enabled = enabled;
        self.save_state();
        true
    }

    pub fn grant(&mut self, id: &str, account: &str, decision: &GrantDecision) -> bool {
        self.stop_instance(id, account);
        let Some(rec) = self.records.get_mut(id) else {
            return false;
        };
        rec.grants.granted = decision.granted.clone();
        rec.grants.folder = decision.folder.clone();
        if let Some(ref chats) = decision.chats {
            rec.grants.selected_chats = true;
            rec.grants.chats.insert(account.to_string(), chats.clone());
        } else {
            rec.grants.selected_chats = false;
        }
        self.save_state();
        true
    }

    #[must_use]
    pub fn grants(&self, id: &str, account: &str) -> Option<GrantDecision> {
        self.records
            .get(id)
            .map(|rec| rec.grants.decision_for(account))
    }

    pub fn send(&mut self, id: &str, account: &str, event: &Value) -> bool {
        if self.locked {
            return false;
        }
        if self.ensure_running(id, account).is_err() {
            return false;
        }
        self.deliver_to(id, account, event).is_ok()
    }

    pub fn dispatch(&mut self, account: &str, event: &Value) -> DispatchReport {
        let mut report = DispatchReport::default();
        if self.locked {
            return report;
        }
        let targets: Vec<String> = self
            .records
            .values()
            .filter(|r| r.enabled)
            .map(|r| r.id.clone())
            .collect();
        for id in targets {
            if self.ensure_running(&id, account).is_err() {
                report.failed += 1;
                continue;
            }
            match self.deliver_to(&id, account, event) {
                Ok(true) => report.delivered += 1,
                Ok(false) => report.skipped += 1,
                Err(_) => report.failed += 1,
            }
        }
        report
    }

    pub fn transform_outgoing(&mut self, account: &str, info: &OutgoingInfo) -> OutgoingResult {
        let mut result = OutgoingResult {
            text: info.text.clone(),
            entities: Some(info.entities.clone()),
            ..OutgoingResult::default()
        };
        if self.locked || info.secret {
            return result;
        }
        let mut hooks: Vec<(i32, String)> = self
            .records
            .values()
            .filter(|r| {
                r.enabled
                    && r.manifest.outgoing.declared
                    && (info.files.is_empty() || r.manifest.outgoing.media)
            })
            .map(|r| (r.manifest.outgoing.priority, r.id.clone()))
            .collect();
        hooks.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (_, id) in hooks {
            if self.ensure_running(&id, account).is_err() {
                continue;
            }
            let event = proto::map(vec![
                ("type", proto::text("message.outgoing")),
                ("chat", proto::int(info.chat)),
                ("text", proto::text(&result.text)),
                ("topic", proto::int(info.topic)),
                ("reply_to", proto::int(info.reply_to)),
                ("silent", proto::bool_val(info.silent)),
                ("schedule", proto::int(info.scheduled)),
            ]);
            let key = (id.clone(), account.to_string());
            let mut hook_failed = false;
            if let Some(inst) = self.instances.get_mut(&key) {
                inst.broker.begin_outgoing();
                let delivered = inst.client.deliver(&event, &mut inst.broker);
                let edit = inst.broker.finish_hook();
                if delivered.is_ok() {
                    if edit.drop {
                        result.dropped = true;
                        result.plugin = id;
                        result.reason = edit.drop_reason;
                        return result;
                    }
                    if let Some(text) = edit.text {
                        result.text = text;
                        result.plugin = id.clone();
                    }
                    if let Some(ents) = edit.entities {
                        result.entities = Some(ents);
                    }
                    if edit.silent.is_some() {
                        result.silent = edit.silent;
                    }
                    if edit.schedule.is_some() {
                        result.schedule = edit.schedule;
                    }
                    if edit.reply_to.is_some() {
                        result.reply_to = edit.reply_to;
                    }
                    if edit.topic.is_some() {
                        result.topic = edit.topic;
                    }
                } else {
                    hook_failed = true;
                }
            }
            if hook_failed {
                self.stop_instance(&id, account);
            }
        }
        result
    }

    pub fn transform_incoming(&mut self, account: &str, info: &IncomingInfo) -> IncomingResult {
        let mut result = IncomingResult::default();
        if self.locked || info.secret {
            return result;
        }
        let mut hooks: Vec<(i32, String)> = self
            .records
            .values()
            .filter(|r| {
                r.enabled
                    && r.manifest.incoming.declared
                    && (!info.service || r.manifest.incoming.service)
            })
            .map(|r| (r.manifest.incoming.priority, r.id.clone()))
            .collect();
        hooks.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        for (_, id) in hooks {
            if self.ensure_running(&id, account).is_err() {
                continue;
            }
            let event = proto::map(vec![
                ("type", proto::text("message.incoming")),
                ("chat", proto::int(info.chat)),
                (
                    "text",
                    proto::text(result.text.as_deref().unwrap_or(&info.text)),
                ),
                ("service", proto::bool_val(info.service)),
                ("edited", proto::bool_val(info.edited)),
            ]);
            let key = (id.clone(), account.to_string());
            let mut hook_failed = false;
            if let Some(inst) = self.instances.get_mut(&key) {
                inst.broker.begin_incoming();
                let delivered = inst.client.deliver(&event, &mut inst.broker);
                let edit = inst.broker.finish_hook();
                if delivered.is_ok() {
                    if edit.drop {
                        result.hidden = true;
                        result.plugin = id;
                        result.reason = edit.drop_reason;
                        return result;
                    }
                    if edit.silence {
                        result.silenced = true;
                    }
                    if let Some(text) = edit.text {
                        result.text = Some(text);
                        result.plugin = id.clone();
                    }
                    if let Some(ents) = edit.entities {
                        result.entities = Some(ents);
                    }
                } else {
                    hook_failed = true;
                }
            }
            if hook_failed {
                self.stop_instance(&id, account);
            }
        }
        result
    }

    pub fn export_settings(&mut self, id: &str) -> Result<Vec<u8>, String> {
        let rec = self
            .records
            .get_mut(id)
            .ok_or_else(|| "plugin not installed".to_string())?;
        if !rec.manifest.storage_export.declared {
            return Err("plugin has no exportable settings".to_string());
        }
        let store = self.ensure_storage(id)?;
        let mut exported = Vec::new();
        for key in store.keys("", 4096) {
            if self.records[id].manifest.storage_export.includes(&key)
                && let Some(raw) = store.get(&key)
            {
                exported.push((key, Value::Bytes(raw)));
            }
        }
        Ok(fgpl_cbor::encode(&proto::map(vec![
            ("plugin", proto::text(id)),
            (
                "schema",
                proto::int(i64::from(self.records[id].manifest.storage_schema)),
            ),
            ("values", Value::Map(exported)),
        ])))
    }

    pub fn import_settings(&mut self, id: &str, data: &[u8]) -> Result<usize, String> {
        let doc = fgpl_cbor::decode(data, Limits::default()).map_err(|e| e.to_string())?;
        if proto::text_field(&doc, "plugin") != id {
            return Err("settings file belongs to another plugin".to_string());
        }
        let values = doc
            .find("values")
            .and_then(Value::as_map)
            .ok_or_else(|| "settings file has no values".to_string())?;
        self.stop_plugin(id);
        let store = self.ensure_storage(id)?;
        let mut count = 0usize;
        for (k, v) in values {
            if self.records[id].manifest.storage_export.includes(k)
                && let Some(raw) = v.as_bytes()
            {
                store.set(k, raw.to_vec());
                count += 1;
            }
        }
        let _ = store.flush();
        Ok(count)
    }

    pub fn on_lock(&mut self) {
        self.locked = true;
        self.stop_all();
    }

    pub fn on_unlock(&mut self) {
        self.locked = false;
    }

    pub fn on_logout(&mut self, account: &str) {
        let keys: Vec<(String, String)> = self
            .instances
            .keys()
            .filter(|(_, acc)| acc == account)
            .cloned()
            .collect();
        for (id, acc) in keys {
            self.stop_instance(&id, &acc);
        }
    }

    pub fn set_hidden(&mut self, hidden: bool) {
        self.hidden = hidden;
    }

    pub fn clear_log(&mut self, id: &str) {
        if let Some(rec) = self.records.get(id) {
            rec.logs.lock().expect("log mutex poisoned").clear();
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> ManagerSnapshot {
        let mut snap = ManagerSnapshot {
            locked: self.locked,
            hidden: self.hidden,
            ..ManagerSnapshot::default()
        };
        for rec in self.records.values() {
            let running = self
                .instances
                .keys()
                .filter(|(id, _)| id == &rec.id)
                .count() as i32;
            let status = if !rec.enabled {
                PluginStatus::Disabled
            } else if running > 0 {
                PluginStatus::Running
            } else {
                PluginStatus::Stopped
            };
            let mut stats = rec.stats;
            stats.running = running;
            snap.plugins.push(PluginInfo {
                id: rec.id.clone(),
                name: rec.name.clone(),
                version: rec.current.clone(),
                previous_version: rec.previous.clone(),
                enabled: rec.enabled,
                pending_update: false,
                signed_package: rec.signed_package,
                publisher: rec.publisher.clone(),
                disabled_reason: String::new(),
                problem: String::new(),
                status,
                on_demand: !rec.manifest.background,
                retry_in_ms: 0,
                last_failure: rec.last_failure.clone(),
                requests: rec.manifest.permissions.clone(),
                issues: check_compatibility(&rec.manifest, &self.config.environment),
                tested_with: rec
                    .manifest
                    .tested_with
                    .map(|v| v.text())
                    .unwrap_or_default(),
                outdated: outdated(&rec.manifest, &self.config.environment),
                stats,
            });
            snap.manifests
                .insert(rec.id.clone(), Arc::clone(&rec.manifest));
            snap.grants.insert(rec.id.clone(), rec.grants.clone());
            let log_vec: Vec<LogLine> = rec
                .logs
                .lock()
                .expect("log mutex poisoned")
                .iter()
                .cloned()
                .collect();
            snap.logs.insert(rec.id.clone(), log_vec);
            if rec.enabled {
                for ev in &rec.manifest.events {
                    snap.wanted_events.insert(ev.clone());
                }
            }
        }
        snap
    }

    pub fn shutdown(&mut self) {
        self.stop_all();
        for rec in self.records.values() {
            if let Some(ref store) = rec.storage {
                let _ = store.flush();
            }
        }
        self.save_state();
    }

    fn ensure_running(&mut self, id: &str, account: &str) -> Result<(), String> {
        let key = (id.to_string(), account.to_string());
        if self.instances.contains_key(&key) {
            return Ok(());
        }
        let rec = self
            .records
            .get(id)
            .ok_or_else(|| "plugin not found".to_string())?;
        let archive_path = self.archive_path(id, &rec.current);
        let archive = fs::read(&archive_path).map_err(|e| format!("read archive: {e}"))?;
        let pkg = open_package(&archive).map_err(|e| e.details.join("; "))?;
        let load_req = self.build_load_request(&pkg)?;

        let store = self.ensure_storage(id)?;
        let db = self.ensure_database(id).ok();
        let rec = &self.records[id];
        let decision = rec.grants.decision_for(account);
        let mut grants = make_grants(&rec.manifest, &decision);
        grants.account = account.to_string();

        let logs = Arc::clone(&rec.logs);
        let max_lines = self.config.log_lines.max(200);
        let sink = self.config.services.log_sink.clone();
        let plugin_id_for_log = id.to_string();
        let pending_async = Arc::new(Mutex::new(VecDeque::new()));
        let pending_for_cb = Arc::clone(&pending_async);

        let data = self
            .config
            .services
            .data_for
            .as_ref()
            .and_then(|f| f(account))
            .or_else(|| self.config.services.data.clone());
        let ui_cb = self.config.services.ui.clone();
        let pid_ui = id.to_string();
        let acc_ui = account.to_string();

        let timers_set = Arc::clone(&self.timers);
        let pid_t1 = id.to_string();
        let acc_t1 = account.to_string();
        let timers_clr = Arc::clone(&self.timers);
        let pid_t2 = id.to_string();
        let acc_t2 = account.to_string();
        let timers_lst = Arc::clone(&self.timers);
        let pid_t3 = id.to_string();
        let acc_t3 = account.to_string();

        let mail_q = Arc::clone(&self.mail);
        let pid_m = id.to_string();
        let acc_m = account.to_string();
        let peers_list: Vec<String> = self
            .records
            .values()
            .filter(|r| r.enabled && r.id != id)
            .map(|r| r.id.clone())
            .collect();

        let tr_replies = Arc::clone(&self.translate_replies);
        let ai_replies = Arc::clone(&self.ai_replies);
        let tc_replies = Arc::clone(&self.transcribe_replies);

        let services = BrokerServices {
            storage: Some(store),
            database: db,
            data,
            transport: self.config.services.transport.clone(),
            log: Some(Arc::new(move |line: &str| {
                let entry = LogLine {
                    unix_ms: now_ms(),
                    text: line.to_string(),
                    from_app: false,
                };
                {
                    let mut guard = logs.lock().expect("log mutex poisoned");
                    if guard.len() >= max_lines {
                        guard.pop_front();
                    }
                    guard.push_back(entry.clone());
                }
                if let Some(ref s) = sink {
                    s(&plugin_id_for_log, &entry);
                }
            })),
            ui: ui_cb.map(|cb| -> BrokerUiCallback {
                Arc::new(move |kind: &str, payload: &Value| cb(&pid_ui, &acc_ui, kind, payload))
            }),
            set_timer: Some(Arc::new(move |tid: &str, delay_ms: i64, repeat: bool| {
                if tid.is_empty() || tid.len() > 64 {
                    return "invalid timer id".to_string();
                }
                let delay = delay_ms.clamp(50, 86_400_000);
                let mut guard = timers_set.lock().expect("timers mutex poisoned");
                if guard.len() >= 64
                    && !guard.contains_key(&(pid_t1.clone(), acc_t1.clone(), tid.to_string()))
                {
                    return "too many timers".to_string();
                }
                guard.insert(
                    (pid_t1.clone(), acc_t1.clone(), tid.to_string()),
                    TimerEntry {
                        due_ms: now_ms() + delay,
                        period_ms: if repeat { delay } else { 0 },
                    },
                );
                String::new()
            })),
            clear_timer: Some(Arc::new(move |tid: &str| {
                timers_clr
                    .lock()
                    .expect("timers mutex poisoned")
                    .remove(&(pid_t2.clone(), acc_t2.clone(), tid.to_string()))
                    .is_some()
            })),
            list_timers: Some(Arc::new(move || {
                timers_lst
                    .lock()
                    .expect("timers mutex poisoned")
                    .keys()
                    .filter(|(p, a, _)| p == &pid_t3 && a == &acc_t3)
                    .map(|(_, _, t)| t.clone())
                    .collect()
            })),
            send_to_plugin: Some(Arc::new(move |to: &str, payload: Value| {
                if to.is_empty() || to == pid_m {
                    return "invalid target plugin".to_string();
                }
                mail_q.lock().expect("mail mutex poisoned").push_back((
                    pid_m.clone(),
                    to.to_string(),
                    acc_m.clone(),
                    payload,
                ));
                String::new()
            })),
            plugin_peers: Some(Arc::new(move || peers_list.clone())),
            translate_reply: Some(Arc::new(move |ticket, items, entities, error| {
                tr_replies.lock().expect("translate mutex poisoned").insert(
                    ticket,
                    TranslateResult {
                        error,
                        items,
                        entities,
                    },
                );
                String::new()
            })),
            ai_reply: Some(Arc::new(move |ticket, text, entities, error| {
                ai_replies.lock().expect("ai mutex poisoned").insert(
                    ticket,
                    AiResult {
                        error,
                        text,
                        entities,
                    },
                );
                String::new()
            })),
            transcribe_reply: Some(Arc::new(move |ticket, text, error| {
                tc_replies
                    .lock()
                    .expect("transcribe mutex poisoned")
                    .insert(ticket, TranscribeResult { error, text });
                String::new()
            })),
            complete_async: Some(Arc::new(move |ticket: i64, result: Value| {
                pending_for_cb
                    .lock()
                    .expect("pending async mutex poisoned")
                    .push_back(proto::map(vec![
                        ("type", proto::text("call.result")),
                        ("ticket", proto::int(ticket)),
                        ("result", result),
                    ]));
            })),
            ..BrokerServices::default()
        };

        let mut client = HostClient::start(&self.config.host)
            .map_err(|e| format!("start host: {}", e.detail))?;
        client
            .load(&load_req)
            .map_err(|e| format!("load plugin: {}", e.detail))?;

        let mut broker = Broker::new(grants, services);
        let init_payload = proto::map(vec![
            ("api", proto::int(crate::broker::API_VERSION)),
            ("plugin", proto::text(id)),
            ("account", proto::text(account)),
        ]);
        if !pkg.manifest.kind.eq("python") {
            client
                .init(&init_payload, &mut broker)
                .map_err(|e| format!("init plugin: {}", e.detail))?;
        }
        self.instances.insert(
            key,
            RunningInstance {
                client,
                broker,
                pending_async,
            },
        );
        Ok(())
    }

    fn deliver_to(&mut self, id: &str, account: &str, event: &Value) -> Result<bool, String> {
        let key = (id.to_string(), account.to_string());
        let Some(inst) = self.instances.get_mut(&key) else {
            return Err("not running".to_string());
        };
        let Some(filtered) = inst.broker.filter_event(event) else {
            return Ok(false);
        };
        let res = inst.client.deliver(&filtered, &mut inst.broker);
        // Pump any synchronous-completed async call tickets immediately.
        loop {
            let next_res = inst
                .pending_async
                .lock()
                .expect("pending async mutex poisoned")
                .pop_front();
            let Some(ev) = next_res else {
                break;
            };
            let _ = inst.client.deliver(&ev, &mut inst.broker);
        }
        let failed_detail = res.as_ref().err().map(|e| e.detail.clone());
        if let Some(rec) = self.records.get_mut(id) {
            rec.stats.events += 1;
            if let Some(ref detail) = failed_detail {
                rec.stats.failures += 1;
                rec.last_failure.clone_from(detail);
            }
        }
        if let Some(detail) = failed_detail {
            // Reap dead/timed-out host immediately so sockets and child PIDs never leak.
            self.stop_instance(id, account);
            return Err(detail);
        }
        Ok(true)
    }

    pub fn pump(&mut self) -> i32 {
        let mut work = 0i32;
        if self.locked {
            return 0;
        }
        let now = now_ms();
        let due_timers: Vec<(String, String, String)> = {
            let mut guard = self.timers.lock().expect("timers mutex poisoned");
            let mut ready = Vec::new();
            let mut to_remove = Vec::new();
            for (k, entry) in guard.iter_mut() {
                if entry.due_ms <= now {
                    ready.push(k.clone());
                    if entry.period_ms > 0 {
                        entry.due_ms = now + entry.period_ms;
                    } else {
                        to_remove.push(k.clone());
                    }
                }
            }
            for k in to_remove {
                guard.remove(&k);
            }
            ready
        };
        for (pid, acc, tid) in due_timers {
            let ev = proto::map(vec![
                ("type", proto::text("timer")),
                ("id", proto::text(tid)),
            ]);
            if self.deliver_to(&pid, &acc, &ev).is_ok() {
                work += 1;
            }
        }

        let mails: Vec<(String, String, String, Value)> = {
            let mut guard = self.mail.lock().expect("mail mutex poisoned");
            guard.drain(..).collect()
        };
        for (from, to, acc, data) in mails {
            if self.ensure_running(&to, &acc).is_ok() {
                let ev = proto::map(vec![
                    ("type", proto::text("plugin.message")),
                    ("from", proto::text(from)),
                    ("data", data),
                ]);
                if self.deliver_to(&to, &acc, &ev).is_ok() {
                    work += 1;
                }
            }
        }

        let mut dead_keys = Vec::new();
        for ((pid, acc), inst) in &self.instances {
            if !inst.client.alive() {
                dead_keys.push((pid.clone(), acc.clone()));
                continue;
            }
            let usage = fgpl_sys::process::process_usage(inst.client.pid());
            if let Some(rec) = self.records.get_mut(pid) {
                rec.stats.cpu_ms = usage.cpu_ms;
                rec.stats.memory_bytes = usage.rss_bytes;
            }
        }
        for (pid, acc) in dead_keys {
            self.stop_instance(&pid, &acc);
            work += 1;
        }
        for rec in self.records.values() {
            if let Some(ref store) = rec.storage {
                let _ = store.flush();
            }
        }
        work
    }

    pub fn translate(
        &mut self,
        account: &str,
        plugin: &str,
        req: &TranslateRequest,
    ) -> TranslateResult {
        if self.locked || self.ensure_running(plugin, account).is_err() {
            return TranslateResult {
                error: "unavailable".to_string(),
                ..TranslateResult::default()
            };
        }
        let ticket = self.next_provider_ticket;
        self.next_provider_ticket += 1;
        let ev = proto::map(vec![
            ("type", proto::text("translate.request")),
            ("ticket", proto::int(ticket)),
            ("to", proto::text(&req.to)),
            (
                "items",
                Value::Array(req.items.iter().map(proto::text).collect()),
            ),
        ]);
        if self.deliver_to(plugin, account, &ev).is_err() {
            return TranslateResult {
                error: "failed".to_string(),
                ..TranslateResult::default()
            };
        }
        self.translate_replies
            .lock()
            .expect("translate mutex poisoned")
            .remove(&ticket)
            .unwrap_or_else(|| TranslateResult {
                error: "timeout".to_string(),
                ..TranslateResult::default()
            })
    }

    pub fn ai(&mut self, account: &str, plugin: &str, req: &AiRequest) -> AiResult {
        if self.locked || self.ensure_running(plugin, account).is_err() {
            return AiResult {
                error: "unavailable".to_string(),
                ..AiResult::default()
            };
        }
        let ticket = self.next_provider_ticket;
        self.next_provider_ticket += 1;
        let ev = proto::map(vec![
            ("type", proto::text("ai.request")),
            ("ticket", proto::int(ticket)),
            ("text", proto::text(&req.text)),
            ("translate_to", proto::text(&req.translate_to)),
            ("tone", proto::text(&req.tone)),
            ("prompt", proto::text(&req.prompt)),
            ("proofread", proto::bool_val(req.proofread)),
            ("emojify", proto::bool_val(req.emojify)),
        ]);
        if self.deliver_to(plugin, account, &ev).is_err() {
            return AiResult {
                error: "failed".to_string(),
                ..AiResult::default()
            };
        }
        self.ai_replies
            .lock()
            .expect("ai mutex poisoned")
            .remove(&ticket)
            .unwrap_or_else(|| AiResult {
                error: "timeout".to_string(),
                ..AiResult::default()
            })
    }

    pub fn transcribe(
        &mut self,
        account: &str,
        plugin: &str,
        req: &TranscribeRequest,
    ) -> TranscribeResult {
        if self.locked || self.ensure_running(plugin, account).is_err() {
            return TranscribeResult {
                error: "unavailable".to_string(),
                ..TranscribeResult::default()
            };
        }
        let ticket = self.next_provider_ticket;
        self.next_provider_ticket += 1;
        let ev = proto::map(vec![
            ("type", proto::text("transcribe.request")),
            ("ticket", proto::int(ticket)),
            ("chat", proto::int(req.chat)),
            ("message", proto::int(req.message)),
            ("duration", proto::int(req.duration)),
            ("video", proto::bool_val(req.video)),
        ]);
        if self.deliver_to(plugin, account, &ev).is_err() {
            return TranscribeResult {
                error: "failed".to_string(),
                ..TranscribeResult::default()
            };
        }
        self.transcribe_replies
            .lock()
            .expect("transcribe mutex poisoned")
            .remove(&ticket)
            .unwrap_or_else(|| TranscribeResult {
                error: "timeout".to_string(),
                ..TranscribeResult::default()
            })
    }

    fn build_load_request(&self, pkg: &Package) -> Result<LoadRequest, String> {
        let mut req = LoadRequest {
            memory_bytes: (pkg.manifest.memory_mb.max(16) as u64) << 20,
            call_timeout_ms: pkg.manifest.event_timeout_ms.max(50) as u32,
            ..LoadRequest::default()
        };
        if pkg.manifest.kind == "wasm" {
            let wasm = pkg
                .files
                .get(&pkg.manifest.module)
                .ok_or_else(|| "missing wasm module".to_string())?;
            req.wasm = wasm.clone();
        } else {
            let py_wasm = fs::read(&self.config.python.wasm)
                .map_err(|e| format!("cannot read python runtime wasm: {e}"))?;
            req.wasm = py_wasm;
            req.args = vec![
                "python".to_string(),
                "-I".to_string(),
                "-B".to_string(),
                format!("/plugin/{}", pkg.manifest.entry),
            ];
            req.env = vec![
                "PYTHONPATH=/sdk:/lib:/plugin".to_string(),
                "PYTHONUNBUFFERED=1".to_string(),
            ];
            for (path, bytes) in &pkg.files {
                req.files.push((format!("plugin/{path}"), bytes.clone()));
            }
        }
        Ok(req)
    }

    fn ensure_storage(&mut self, id: &str) -> Result<Arc<SharedStorage>, String> {
        let path = self.config.root.join("data").join(id).join("storage.cbor");
        let rec = self
            .records
            .get_mut(id)
            .ok_or_else(|| "plugin not found".to_string())?;
        if let Some(ref existing) = rec.storage {
            return Ok(Arc::clone(existing));
        }
        let store = Arc::new(SharedStorage::open(path));
        rec.storage = Some(Arc::clone(&store));
        Ok(store)
    }

    fn ensure_database(&mut self, id: &str) -> Result<Arc<Database>, String> {
        let path = self.config.root.join("data").join(id).join("plugin.sqlite");
        let rec = self
            .records
            .get_mut(id)
            .ok_or_else(|| "plugin not found".to_string())?;
        if let Some(ref existing) = rec.database {
            return Ok(Arc::clone(existing));
        }
        let quota = (rec.manifest.storage_mb.max(1) as u64) << 20;
        let db = Arc::new(Database::open(&path, quota)?);
        rec.database = Some(Arc::clone(&db));
        Ok(db)
    }

    fn stop_instance(&mut self, id: &str, account: &str) {
        let key = (id.to_string(), account.to_string());
        self.timers
            .lock()
            .expect("timers mutex poisoned")
            .retain(|(p, a, _), _| !(p == id && a == account));
        if let Some(mut inst) = self.instances.remove(&key) {
            inst.client.kill();
            if let Some(ref cb) = self.config.services.stopped {
                cb(id, account);
            }
        }
    }

    fn stop_plugin(&mut self, id: &str) {
        let keys: Vec<(String, String)> = self
            .instances
            .keys()
            .filter(|(pid, _)| pid == id)
            .cloned()
            .collect();
        for (pid, acc) in keys {
            self.stop_instance(&pid, &acc);
        }
    }

    fn stop_all(&mut self) {
        let keys: Vec<(String, String)> = self.instances.keys().cloned().collect();
        for (pid, acc) in keys {
            self.stop_instance(&pid, &acc);
        }
    }

    fn archive_path(&self, id: &str, version: &str) -> PathBuf {
        self.config
            .root
            .join("installed")
            .join(id)
            .join(format!("{version}.fgpl"))
    }

    fn state_path(&self) -> PathBuf {
        self.config.root.join("state.cbor")
    }

    fn load_state(&mut self) {
        let Ok(bytes) = fs::read(self.state_path()) else {
            return;
        };
        let Ok(doc) = fgpl_cbor::decode(&bytes, Limits::default()) else {
            return;
        };
        let Some(list) = doc.find("plugins").and_then(Value::as_array) else {
            return;
        };
        for item in list {
            let id = proto::text_field(item, "id").to_string();
            let current = proto::text_field(item, "current").to_string();
            let archive_path = self.archive_path(&id, &current);
            let Ok(archive) = fs::read(&archive_path) else {
                continue;
            };
            let Ok(pkg) = open_package(&archive) else {
                continue;
            };
            let enabled = item
                .find("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let granted = item
                .find("granted")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_text)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            let folder = proto::text_field(item, "folder").to_string();
            self.records.insert(
                id.clone(),
                PluginRecord {
                    id,
                    name: pkg.manifest.name.get("default"),
                    enabled,
                    current,
                    previous: proto::text_field(item, "previous").to_string(),
                    publisher: pkg.publisher,
                    signed_package: pkg.signature == SignatureState::Valid,
                    manifest: Arc::new(pkg.manifest),
                    grants: StoredGrant {
                        granted,
                        selected_chats: false,
                        chats: BTreeMap::new(),
                        folder,
                    },
                    storage: None,
                    database: None,
                    logs: Arc::new(Mutex::new(VecDeque::new())),
                    stats: PluginStats::default(),
                    last_failure: String::new(),
                },
            );
        }
    }

    fn save_state(&self) {
        if self.config.root.as_os_str().is_empty() {
            return;
        }
        let _ = fs::create_dir_all(&self.config.root);
        let plugins: Vec<Value> = self
            .records
            .values()
            .map(|r| {
                proto::map(vec![
                    ("id", proto::text(&r.id)),
                    ("current", proto::text(&r.current)),
                    ("previous", proto::text(&r.previous)),
                    ("enabled", proto::bool_val(r.enabled)),
                    (
                        "granted",
                        Value::Array(r.grants.granted.iter().cloned().map(Value::Text).collect()),
                    ),
                    ("folder", proto::text(&r.grants.folder)),
                ])
            })
            .collect();
        let encoded = fgpl_cbor::encode(&proto::map(vec![("plugins", Value::Array(plugins))]));
        let path = self.state_path();
        let tmp = path.with_extension("tmp");
        if write_durable(&tmp, &encoded) {
            let _ = replace_file_atomic(&tmp, &path);
        }
    }
}

impl Drop for PluginManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
