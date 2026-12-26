use crate::permissions::KNOWN_PERMISSIONS;
use crate::semver::{Version, VersionRange};
use crate::signature::{PublicKey, SignatureBytes, base64_decode, json_to_cbor};
use crate::text_markup::TextEntity;
use fgpl_cbor::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Localized {
    pub text: BTreeMap<String, String>,
}

impl Localized {
    #[must_use]
    pub fn from_default(value: impl Into<String>) -> Self {
        let mut text = BTreeMap::new();
        text.insert("default".to_string(), value.into());
        Self { text }
    }

    #[must_use]
    pub fn get(&self, language: &str) -> String {
        if let Some(exact) = self.text.get(language) {
            return exact.clone();
        }
        if let Some((base, _)) = language.split_once(['-', '_'])
            && let Some(found) = self.text.get(base)
        {
            return found.clone();
        }
        self.text
            .get("default")
            .or_else(|| self.text.get("en"))
            .or_else(|| self.text.values().next())
            .cloned()
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PermissionRequest {
    pub id: String,
    pub reason: Localized,
    pub scope: String,
    pub required: bool,
    pub ports: Vec<(i32, i32)>,
    pub mode: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuWhen {
    pub chat_types: BTreeSet<String>,
    pub out: Option<bool>,
    pub has_media: Option<bool>,
    pub has_text: Option<bool>,
    pub forwarded: Option<bool>,
    pub media: BTreeSet<String>,
}

impl MenuWhen {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.chat_types.is_empty()
            && self.out.is_none()
            && self.has_media.is_none()
            && self.has_text.is_none()
            && self.forwarded.is_none()
            && self.media.is_empty()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuContext {
    pub chat_type: String,
    pub out: bool,
    pub media: String,
    pub has_text: bool,
    pub forwarded: bool,
}

#[must_use]
pub fn matches_menu(when: &MenuWhen, ctx: &MenuContext) -> bool {
    if !when.chat_types.is_empty() && !when.chat_types.contains(&ctx.chat_type) {
        return false;
    }
    if let Some(expected) = when.out
        && ctx.out != expected
    {
        return false;
    }
    if let Some(expected) = when.has_media
        && (!ctx.media.is_empty()) != expected
    {
        return false;
    }
    if let Some(expected) = when.has_text
        && ctx.has_text != expected
    {
        return false;
    }
    if let Some(expected) = when.forwarded
        && ctx.forwarded != expected
    {
        return false;
    }
    when.media.is_empty() || when.media.contains(&ctx.media)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    pub surface: String,
    pub id: String,
    pub title: Localized,
    pub icon: String,
    pub when: MenuWhen,
    pub priority: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub description: Localized,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeepLink {
    pub path: String,
    pub description: Localized,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StorageExport {
    pub declared: bool,
    pub prefixes: Vec<String>,
    pub exclude: Vec<String>,
}

impl StorageExport {
    #[must_use]
    pub fn includes(&self, key: &str) -> bool {
        if !self.declared {
            return false;
        }
        let included =
            self.prefixes.is_empty() || self.prefixes.iter().any(|p| key.starts_with(p.as_str()));
        let excluded = self.exclude.iter().any(|p| key.starts_with(p.as_str()));
        included && !excluded
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranslatorDecl {
    pub declared: bool,
    pub name: String,
    pub languages: Vec<String>,
    pub max_chars: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AiProviderDecl {
    pub declared: bool,
    pub name: String,
    pub max_chars: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranscriberDecl {
    pub declared: bool,
    pub name: String,
    pub max_seconds: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutgoingFilter {
    pub chats: BTreeSet<i64>,
    pub chat_types: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutgoingHook {
    pub declared: bool,
    pub block: bool,
    pub media: bool,
    pub priority: i32,
    pub final_hook: bool,
    pub filter: OutgoingFilter,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IncomingHook {
    pub declared: bool,
    pub block: bool,
    pub hold: bool,
    pub service: bool,
    pub priority: i32,
    pub filter: OutgoingFilter,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutgoingFile {
    pub kind: String,
    pub name: String,
    pub size: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OutgoingInfo {
    pub chat: i64,
    pub secret: bool,
    pub chat_type: String,
    pub topic: i64,
    pub reply_to: i64,
    pub silent: bool,
    pub scheduled: i64,
    pub text: String,
    pub entities: Vec<TextEntity>,
    pub files: Vec<OutgoingFile>,
    pub send: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IncomingInfo {
    pub chat: i64,
    pub secret: bool,
    pub chat_type: String,
    pub edited: bool,
    pub service: bool,
    pub text: String,
    pub entities: Vec<TextEntity>,
    pub message: Vec<(String, Value)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dependency {
    pub id: String,
    pub range: Option<VersionRange>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ManifestSignature {
    pub key: PublicKey,
    pub value: SignatureBytes,
}

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub schema: i32,
    pub id: String,
    pub name: Localized,
    pub version: Version,
    pub description: Localized,
    pub author_name: String,
    pub author_url: String,
    pub author_contact: String,
    pub license: String,
    pub homepage: String,
    pub repository: String,
    pub support: String,
    pub changelog: String,
    pub icon: String,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    pub locales: Vec<String>,
    pub app_range: VersionRange,
    pub tested_with: Option<Version>,
    pub api_min: i32,
    pub api_max: i32,
    pub needs: Vec<String>,
    pub premium_only: bool,
    pub kind: String,
    pub module: String,
    pub entry: String,
    pub python_version: String,
    pub language: String,
    pub memory_mb: i32,
    pub event_timeout_ms: i32,
    pub storage_mb: i32,
    pub activation: BTreeSet<String>,
    pub background: bool,
    pub permissions: Vec<PermissionRequest>,
    pub events: Vec<String>,
    pub menus: Vec<MenuItem>,
    pub icons: BTreeMap<String, String>,
    pub commands: Vec<Command>,
    pub links: Vec<DeepLink>,
    pub settings_page: bool,
    pub outgoing: OutgoingHook,
    pub incoming: IncomingHook,
    pub translator: TranslatorDecl,
    pub ai_provider: AiProviderDecl,
    pub transcriber: TranscriberDecl,
    pub messages_from: Vec<String>,
    pub dependencies: Vec<Dependency>,
    pub conflicts: Vec<Dependency>,
    pub storage_schema: i32,
    pub storage_export: StorageExport,
    pub updates_feed: String,
    pub files: BTreeMap<String, String>,
    pub signature: Option<ManifestSignature>,
}

#[derive(Clone, Debug)]
pub struct HostEnvironment {
    pub app: Version,
    pub api_level: i32,
    pub features: BTreeSet<String>,
    pub premium: bool,
}

impl Default for HostEnvironment {
    fn default() -> Self {
        Self {
            app: Version {
                major: 7,
                minor: 0,
                patch: 0,
            },
            api_level: 9,
            features: host_features(),
            premium: false,
        }
    }
}

#[must_use]
pub fn host_features() -> BTreeSet<String> {
    [
        "wasm",
        "python",
        "sql",
        "ui.window",
        "ui.badges",
        "translate",
        "ai",
        "transcribe",
        "net.ws",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Problem {
    AppTooOld = 0,
    AppTooNew = 1,
    ApiUnsupported = 2,
    MissingFeature = 3,
    PremiumRequired = 4,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompatIssue {
    pub problem: Problem,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ReservedName {
    None = 0,
    Id = 1,
    Author = 2,
}

#[must_use]
pub fn event_permission(event: &str) -> Option<&'static str> {
    match event {
        "message.new" | "message.edit" | "message.pinned" => Some("messages.read"),
        "message.delete" => Some("messages.read_deleted"),
        "message.outgoing" => Some("messages.transform_outgoing"),
        "message.incoming" => Some("messages.transform_incoming"),
        "chat.opened" => Some("chats.active"),
        "chat.typing" | "chat.read" | "chat.member" | "chat.title_changed" => {
            Some("chats.activity")
        }
        "story.new" => Some("stories.read"),
        "call.incoming" | "call.ended" => Some("calls.activity"),
        "user.status" => Some("users.presence"),
        "app.focus" | "app.blur" | "app.activity" => Some("app.activity"),
        "command" => Some("ui.command"),
        "menu.click" => Some("ui.menu"),
        "badge.click" => Some("ui.badges"),
        "link.open" => Some("ui.link"),
        "timer" => Some("timers"),
        "plugin.message" => Some("plugins.message"),
        "translate.request" => Some("translate.provide"),
        "ai.request" => Some("ai.provide"),
        "transcribe.request" => Some("transcribe.provide"),
        _ => None,
    }
}

fn parse_localized(val: &Value) -> Localized {
    if let Some(text) = val.as_text() {
        return Localized::from_default(text);
    }
    let mut map = BTreeMap::new();
    if let Some(entries) = val.as_map() {
        for (k, v) in entries {
            if let Some(s) = v.as_text() {
                map.insert(k.clone(), s.to_string());
            }
        }
    }
    Localized { text: map }
}

fn valid_plugin_id(id: &str) -> bool {
    let parts: Vec<&str> = id.split('.').collect();
    parts.len() >= 2
        && id.len() <= 128
        && parts.iter().all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
}

pub fn parse_manifest(doc: &Value) -> Result<Manifest, Vec<String>> {
    let mut errors = Vec::new();
    let Some(_) = doc.as_map() else {
        return Err(vec!["manifest must be a JSON object".to_string()]);
    };

    let mut m = Manifest {
        schema: doc.find("schema").and_then(Value::as_int).unwrap_or(1) as i32,
        api_min: 1,
        api_max: 1000,
        memory_mb: 64,
        event_timeout_ms: 500,
        storage_mb: 10,
        storage_schema: 1,
        activation: [
            "event",
            "command",
            "menu",
            "settings",
            "message",
            "timer",
            "translate",
            "ai",
            "toast",
            "link",
            "transcribe",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        ..Manifest::default()
    };

    if m.schema != 1 {
        errors.push(format!("unsupported manifest schema {}", m.schema));
    }

    match doc.find("id").and_then(Value::as_text) {
        Some(id) if valid_plugin_id(id) => m.id = id.to_string(),
        _ => errors.push("invalid or missing plugin id".to_string()),
    }

    if let Some(name) = doc.find("name") {
        m.name = parse_localized(name);
    }
    if m.name.get("default").is_empty() {
        errors.push("missing plugin name".to_string());
    }

    match doc
        .find("version")
        .and_then(Value::as_text)
        .and_then(Version::parse)
    {
        Some(ver) => m.version = ver,
        None => errors.push("invalid or missing plugin version".to_string()),
    }

    if let Some(desc) = doc.find("description") {
        m.description = parse_localized(desc);
    }
    if let Some(author) = doc.find("author") {
        if let Some(name) = author.as_text() {
            m.author_name = name.to_string();
        } else {
            m.author_name = author
                .find("name")
                .and_then(Value::as_text)
                .unwrap_or("")
                .to_string();
            m.author_url = author
                .find("url")
                .and_then(Value::as_text)
                .unwrap_or("")
                .to_string();
            m.author_contact = author
                .find("contact")
                .and_then(Value::as_text)
                .unwrap_or("")
                .to_string();
        }
    }
    m.license = doc
        .find("license")
        .and_then(Value::as_text)
        .unwrap_or("")
        .to_string();
    m.homepage = doc
        .find("homepage")
        .and_then(Value::as_text)
        .unwrap_or("")
        .to_string();
    m.repository = doc
        .find("repository")
        .and_then(Value::as_text)
        .unwrap_or("")
        .to_string();
    m.icon = doc
        .find("icon")
        .and_then(Value::as_text)
        .unwrap_or("")
        .to_string();

    if let Some(compat) = doc.find("compat") {
        if let Some(fg) = compat.find("freshgram").and_then(Value::as_text) {
            match VersionRange::parse(fg) {
                Some(r) => m.app_range = r,
                None => errors.push(format!("invalid compat.freshgram range `{fg}`")),
            }
        }
        if let Some(api) = compat.find("api").and_then(Value::as_int) {
            m.api_min = api as i32;
        }
        if let Some(api_min) = compat.find("apiMin").and_then(Value::as_int) {
            m.api_min = api_min as i32;
        }
        if let Some(api_max) = compat.find("apiMax").and_then(Value::as_int) {
            m.api_max = api_max as i32;
        }
        if let Some(tested) = compat
            .find("testedWith")
            .and_then(Value::as_text)
            .and_then(Version::parse)
        {
            m.tested_with = Some(tested);
        }
        if let Some(needs) = compat.find("needs").and_then(Value::as_array) {
            for item in needs {
                if let Some(s) = item.as_text() {
                    m.needs.push(s.to_string());
                }
            }
        }
        m.premium_only = compat
            .find("premiumOnly")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }

    if let Some(rt) = doc.find("runtime") {
        m.kind = rt
            .find("kind")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string();
        m.module = rt
            .find("module")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string();
        m.entry = rt
            .find("entry")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string();
        m.language = rt
            .find("language")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string();
        m.python_version = rt
            .find("python")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string();
        if let Some(mem) = rt.find("memoryMb").and_then(Value::as_int) {
            m.memory_mb = mem.clamp(8, 512) as i32;
        }
        if let Some(timeout) = rt.find("eventTimeoutMs").and_then(Value::as_int) {
            m.event_timeout_ms = timeout.clamp(50, 30_000) as i32;
        }
        if let Some(storage) = rt.find("storageMb").and_then(Value::as_int) {
            m.storage_mb = storage.clamp(1, 256) as i32;
        }
        m.background = rt
            .find("background")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    if m.kind != "wasm" && m.kind != "python" {
        errors.push(format!("unsupported runtime.kind `{}`", m.kind));
    }
    if m.kind == "wasm" && m.module.is_empty() {
        errors.push("runtime.module is required for wasm plugins".to_string());
    }
    if m.kind == "python" && m.entry.is_empty() {
        errors.push("runtime.entry is required for python plugins".to_string());
    }

    if let Some(perms) = doc.find("permissions") {
        for (group, required) in [("required", true), ("optional", false)] {
            if let Some(list) = perms.find(group).and_then(Value::as_array) {
                for item in list {
                    let id = item
                        .find("id")
                        .and_then(Value::as_text)
                        .unwrap_or("")
                        .to_string();
                    if !KNOWN_PERMISSIONS.contains(&id.as_str()) {
                        errors.push(format!("unknown permission `{id}`"));
                        continue;
                    }
                    let reason = item.find("reason").map(parse_localized).unwrap_or_default();
                    let scope = item
                        .find("scope")
                        .and_then(Value::as_text)
                        .unwrap_or("")
                        .to_string();
                    let mode = item
                        .find("mode")
                        .and_then(Value::as_text)
                        .unwrap_or("read")
                        .to_string();
                    m.permissions.push(PermissionRequest {
                        id,
                        reason,
                        scope,
                        required,
                        ports: Vec::new(),
                        mode,
                    });
                }
            }
        }
    }

    if let Some(contrib) = doc.find("contributes") {
        if let Some(ev) = contrib.find("events").and_then(Value::as_array) {
            for item in ev {
                if let Some(s) = item.as_text() {
                    m.events.push(s.to_string());
                }
            }
        }
        if let Some(cmds) = contrib.find("commands").and_then(Value::as_array) {
            for item in cmds {
                let name = item
                    .find("name")
                    .and_then(Value::as_text)
                    .unwrap_or("")
                    .to_string();
                let description = item
                    .find("description")
                    .map(parse_localized)
                    .unwrap_or_default();
                if !name.is_empty() {
                    m.commands.push(Command { name, description });
                }
            }
        }
        if let Some(menus) = contrib.find("menus").and_then(Value::as_array) {
            for item in menus {
                let id = item
                    .find("id")
                    .and_then(Value::as_text)
                    .unwrap_or("")
                    .to_string();
                let surface = item
                    .find("surface")
                    .and_then(Value::as_text)
                    .unwrap_or("message")
                    .to_string();
                let title = item.find("title").map(parse_localized).unwrap_or_default();
                let icon = item
                    .find("icon")
                    .and_then(Value::as_text)
                    .unwrap_or("")
                    .to_string();
                let priority = item.find("priority").and_then(Value::as_int).unwrap_or(0) as i32;
                if !id.is_empty() {
                    m.menus.push(MenuItem {
                        surface,
                        id,
                        title,
                        icon,
                        when: MenuWhen::default(),
                        priority,
                    });
                }
            }
        }
        m.settings_page = contrib
            .find("settingsPage")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(out) = contrib.find("outgoing") {
            m.outgoing.declared = true;
            m.outgoing.priority = out.find("priority").and_then(Value::as_int).unwrap_or(0) as i32;
            m.outgoing.media = out.find("media").and_then(Value::as_bool).unwrap_or(false);
            m.outgoing.final_hook = out.find("final").and_then(Value::as_bool).unwrap_or(false);
            m.outgoing.block = out
                .find("onFailure")
                .and_then(Value::as_text)
                .is_some_and(|v| v == "block");
        }
        if let Some(inc) = contrib.find("incoming") {
            m.incoming.declared = true;
            m.incoming.priority = inc.find("priority").and_then(Value::as_int).unwrap_or(0) as i32;
            m.incoming.service = inc
                .find("service")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            m.incoming.hold = inc
                .find("mode")
                .and_then(Value::as_text)
                .is_some_and(|v| v == "hold");
            m.incoming.block = inc
                .find("onFailure")
                .and_then(Value::as_text)
                .is_some_and(|v| v == "block");
        }
        if let Some(tr) = contrib.find("translator") {
            m.translator.declared = true;
            m.translator.name = tr
                .find("name")
                .and_then(Value::as_text)
                .unwrap_or("")
                .to_string();
            m.translator.max_chars =
                tr.find("maxChars").and_then(Value::as_int).unwrap_or(4096) as i32;
            if let Some(langs) = tr.find("languages").and_then(Value::as_array) {
                for l in langs {
                    if let Some(s) = l.as_text() {
                        m.translator.languages.push(s.to_string());
                    }
                }
            }
        }
        if let Some(ai) = contrib.find("aiProvider") {
            m.ai_provider.declared = true;
            m.ai_provider.name = ai
                .find("name")
                .and_then(Value::as_text)
                .unwrap_or("")
                .to_string();
            m.ai_provider.max_chars =
                ai.find("maxChars").and_then(Value::as_int).unwrap_or(4096) as i32;
        }
        if let Some(tr) = contrib.find("transcriber") {
            m.transcriber.declared = true;
            m.transcriber.name = tr
                .find("name")
                .and_then(Value::as_text)
                .unwrap_or("")
                .to_string();
            m.transcriber.max_seconds =
                tr.find("maxSeconds").and_then(Value::as_int).unwrap_or(300) as i32;
        }
    }

    if let Some(files) = doc.find("files").and_then(Value::as_map) {
        for (path, hash) in files {
            if let Some(h) = hash.as_text() {
                m.files.insert(path.clone(), h.to_string());
            }
        }
    }

    if let Some(sig) = doc.find("signature") {
        let alg = sig.find("alg").and_then(Value::as_text).unwrap_or("");
        let pk_raw = sig
            .find("publicKey")
            .and_then(Value::as_text)
            .and_then(base64_decode);
        let sig_raw = sig
            .find("value")
            .and_then(Value::as_text)
            .and_then(base64_decode);
        match (alg, pk_raw, sig_raw) {
            ("ed25519", Some(pk), Some(sv)) if pk.len() == 32 && sv.len() == 64 => {
                let mut key = [0u8; 32];
                let mut value = [0u8; 64];
                key.copy_from_slice(&pk);
                value.copy_from_slice(&sv);
                m.signature = Some(ManifestSignature { key, value });
            }
            _ => errors.push("malformed manifest signature".to_string()),
        }
    }

    if errors.is_empty() {
        Ok(m)
    } else {
        Err(errors)
    }
}

#[must_use]
pub fn check_compatibility(manifest: &Manifest, env: &HostEnvironment) -> Vec<CompatIssue> {
    let mut issues = Vec::new();
    if !manifest.app_range.matches(env.app) {
        issues.push(CompatIssue {
            problem: Problem::AppTooOld,
            detail: format!(
                "requires freshGram {}, current is {}",
                manifest.app_range.text(),
                env.app
            ),
        });
    }
    if env.api_level < manifest.api_min || env.api_level > manifest.api_max {
        issues.push(CompatIssue {
            problem: Problem::ApiUnsupported,
            detail: format!(
                "requires API {}..={}, host is {}",
                manifest.api_min, manifest.api_max, env.api_level
            ),
        });
    }
    for need in &manifest.needs {
        if !env.features.contains(need) {
            issues.push(CompatIssue {
                problem: Problem::MissingFeature,
                detail: format!("missing host feature `{need}`"),
            });
        }
    }
    if manifest.premium_only && !env.premium {
        issues.push(CompatIssue {
            problem: Problem::PremiumRequired,
            detail: "plugin requires Telegram Premium".to_string(),
        });
    }
    issues
}

#[must_use]
pub fn outdated(manifest: &Manifest, env: &HostEnvironment) -> bool {
    manifest
        .tested_with
        .is_some_and(|tested| tested.major < env.app.major)
}

#[must_use]
pub fn claimed_reserved_name(manifest: &Manifest) -> ReservedName {
    let lower_id = manifest.id.to_ascii_lowercase();
    if lower_id.starts_with("org.freshgram.")
        || lower_id.starts_with("org.telegram.")
        || lower_id.starts_with("com.freshgram.")
    {
        return ReservedName::Id;
    }
    let lower_author = manifest.author_name.to_ascii_lowercase();
    if lower_author == "freshgram" || lower_author == "telegram" {
        return ReservedName::Author;
    }
    ReservedName::None
}

/// Generates a complete manifest JSON document by merging `Cargo.toml`
/// (`[package]` + `[package.metadata.freshgram]`) with the `freshgram.contributes`
/// WASM custom section extracted from the compiled `.wasm` binary.
pub fn build_manifest_from_cargo(
    cargo_toml_text: &str,
    wasm_module_name: &str,
    contributes_section: Option<&str>,
) -> Result<Value, String> {
    let parsed: toml::Value =
        toml::from_str(cargo_toml_text).map_err(|e| format!("invalid Cargo.toml: {e}"))?;
    let pkg = parsed
        .get("package")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| "Cargo.toml missing [package]".to_string())?;
    let meta = pkg
        .get("metadata")
        .and_then(|m| m.get("freshgram"))
        .and_then(toml::Value::as_table);

    let pkg_name = pkg
        .get("name")
        .and_then(toml::Value::as_str)
        .unwrap_or("plugin");
    let pkg_version = pkg
        .get("version")
        .and_then(toml::Value::as_str)
        .unwrap_or("0.1.0");
    let pkg_desc = pkg
        .get("description")
        .and_then(toml::Value::as_str)
        .unwrap_or("");
    let pkg_license = pkg
        .get("license")
        .and_then(toml::Value::as_str)
        .unwrap_or("MIT");
    let pkg_author = pkg
        .get("authors")
        .and_then(toml::Value::as_array)
        .and_then(|a| a.first())
        .and_then(toml::Value::as_str)
        .unwrap_or("Unknown");

    let mut root = serde_json::Map::new();
    root.insert("schema".to_string(), serde_json::json!(1));
    root.insert(
        "id".to_string(),
        serde_json::json!(
            meta.and_then(|m| m.get("id"))
                .and_then(toml::Value::as_str)
                .unwrap_or(&format!("local.{pkg_name}"))
        ),
    );
    root.insert(
        "name".to_string(),
        serde_json::json!(
            meta.and_then(|m| m.get("name"))
                .and_then(toml::Value::as_str)
                .unwrap_or(pkg_name)
        ),
    );
    root.insert("version".to_string(), serde_json::json!(pkg_version));
    root.insert("description".to_string(), serde_json::json!(pkg_desc));
    root.insert(
        "author".to_string(),
        serde_json::json!({ "name": pkg_author }),
    );
    root.insert("license".to_string(), serde_json::json!(pkg_license));

    let fg_range = meta
        .and_then(|m| m.get("freshgram"))
        .and_then(toml::Value::as_str)
        .unwrap_or(">=7.0.0 <8.0.0");
    let api_ver = meta
        .and_then(|m| m.get("api"))
        .and_then(toml::Value::as_integer)
        .unwrap_or(9);
    root.insert(
        "compat".to_string(),
        serde_json::json!({ "freshgram": fg_range, "api": api_ver }),
    );
    root.insert(
        "runtime".to_string(),
        serde_json::json!({
            "kind": "wasm",
            "module": wasm_module_name,
            "language": "rust"
        }),
    );

    if let Some(perms_tbl) = meta
        .and_then(|m| m.get("permissions"))
        .and_then(toml::Value::as_table)
    {
        let mut perms_json = serde_json::Map::new();
        for group in ["required", "optional"] {
            if let Some(tbl) = perms_tbl.get(group).and_then(toml::Value::as_table) {
                let mut list = Vec::new();
                for (perm_id, reason_val) in tbl {
                    let reason = reason_val.as_str().unwrap_or("");
                    list.push(serde_json::json!({ "id": perm_id, "reason": reason }));
                }
                perms_json.insert(group.to_string(), serde_json::Value::Array(list));
            }
        }
        root.insert(
            "permissions".to_string(),
            serde_json::Value::Object(perms_json),
        );
    }

    if let Some(sec) = contributes_section {
        let parsed_sec: serde_json::Value = serde_json::from_str(sec)
            .map_err(|e| format!("invalid freshgram.contributes section: {e}"))?;
        if let Some(overrides) = parsed_sec
            .get("meta")
            .and_then(serde_json::Value::as_object)
        {
            for (k, v) in overrides {
                root.insert(k.clone(), v.clone());
            }
        }
        if let Some(contrib) = parsed_sec.get("contributes") {
            root.insert("contributes".to_string(), contrib.clone());
        }
    }

    Ok(json_to_cbor(&serde_json::Value::Object(root)))
}
