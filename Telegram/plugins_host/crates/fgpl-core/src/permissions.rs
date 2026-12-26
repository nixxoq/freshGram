use crate::manifest::Manifest;
use std::collections::BTreeSet;

pub const KNOWN_PERMISSIONS: &[&str] = &[
    "account.info",
    "ai.provide",
    "app.activity",
    "bots.inline",
    "calls.activity",
    "chat.info",
    "chats.active",
    "chats.activity",
    "chats.list",
    "chats.manage",
    "chats.moderate",
    "clipboard",
    "composer.draft",
    "contacts.list",
    "contacts.manage",
    "folders.list",
    "folders.manage",
    "fs.folder",
    "fs.user_selected",
    "ghost.control",
    "image.process",
    "media.download",
    "media.read",
    "media.read_outgoing",
    "messages.delete",
    "messages.edit",
    "messages.history",
    "messages.ids",
    "messages.read",
    "messages.read_deleted",
    "messages.send",
    "messages.set_display",
    "messages.transform_incoming",
    "messages.transform_outgoing",
    "net.fetch",
    "net.local",
    "net.tcp",
    "net.udp",
    "net.ws",
    "notifications",
    "notifications.suppress",
    "plugins.message",
    "settings.read",
    "settings.write",
    "stars.balance",
    "storage.private",
    "storage.sql",
    "stories.read",
    "timers",
    "transcribe.provide",
    "translate.provide",
    "ui.badges",
    "ui.command",
    "ui.dialog",
    "ui.link",
    "ui.menu",
    "ui.settings_page",
    "ui.toast",
    "users.info",
    "users.presence",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GrantDecision {
    pub granted: BTreeSet<String>,
    pub chats: Option<BTreeSet<i64>>,
    pub folder: String,
}

#[derive(Clone, Debug)]
pub struct Grants {
    pub plugin_id: String,
    pub account: String,
    pub permissions: BTreeSet<String>,
    pub chats: Option<BTreeSet<i64>>,
    pub local_ports: Vec<(i32, i32)>,
    pub folder: String,
    pub folder_writable: bool,
    pub storage_quota_bytes: u64,
    pub calls_per_second: i32,
    pub max_pending: i32,
}

impl Default for Grants {
    fn default() -> Self {
        Self {
            plugin_id: String::new(),
            account: String::new(),
            permissions: BTreeSet::new(),
            chats: None,
            local_ports: Vec::new(),
            folder: String::new(),
            folder_writable: false,
            storage_quota_bytes: 10 << 20,
            calls_per_second: 200,
            max_pending: 32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Risk {
    ExfiltrationPossible = 0,
    AnyServer = 1,
    RawSockets = 2,
    DeletedMessages = 3,
    SendsInYourName = 4,
    ChangesOutgoing = 5,
    ChangesIncoming = 6,
    Moderates = 7,
    LocalNetwork = 8,
    ChangesMessages = 9,
    Background = 10,
    Clipboard = 11,
    Files = 12,
    Folder = 13,
    AiProvider = 14,
    TranscribeProvider = 15,
    FolderExfiltration = 16,
    PluginMessages = 17,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Danger {
    Low = 0,
    Medium = 1,
    High = 2,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RiskNote {
    pub risk: Risk,
    pub text: String,
}

#[must_use]
pub fn permission_danger(id: &str, scope: &str) -> Danger {
    match id {
        "messages.send"
        | "messages.edit"
        | "messages.delete"
        | "messages.transform_outgoing"
        | "messages.transform_incoming"
        | "messages.read_deleted"
        | "chats.moderate"
        | "net.tcp"
        | "net.udp"
        | "net.local"
        | "fs.folder"
        | "clipboard" => Danger::High,
        "net.fetch" | "net.ws" if scope.is_empty() || scope == "*" => Danger::High,
        "messages.read"
        | "messages.history"
        | "media.read"
        | "media.download"
        | "media.read_outgoing"
        | "net.fetch"
        | "net.ws"
        | "fs.user_selected"
        | "chats.manage"
        | "contacts.manage"
        | "folders.manage"
        | "settings.write"
        | "ghost.control"
        | "ai.provide"
        | "transcribe.provide"
        | "plugins.message" => Danger::Medium,
        _ => Danger::Low,
    }
}

#[must_use]
pub fn make_grants(manifest: &Manifest, decision: &GrantDecision) -> Grants {
    let mut grants = Grants {
        plugin_id: manifest.id.clone(),
        chats: decision.chats.clone(),
        folder: decision.folder.clone(),
        storage_quota_bytes: (manifest.storage_mb.max(1) as u64) << 20,
        ..Grants::default()
    };
    for req in &manifest.permissions {
        if decision.granted.contains(&req.id) {
            grants.permissions.insert(req.id.clone());
            if req.id == "net.local" {
                grants.local_ports.extend_from_slice(&req.ports);
            }
            if req.id == "fs.folder" && req.mode == "write" {
                grants.folder_writable = true;
            }
        }
    }
    grants
}

#[must_use]
pub fn risk_notes(granted: &BTreeSet<String>) -> Vec<RiskNote> {
    let mut notes = Vec::new();
    let has = |p: &str| granted.contains(p);
    let has_net = has("net.fetch") || has("net.ws") || has("net.tcp") || has("net.udp");
    let has_data = has("messages.read")
        || has("messages.history")
        || has("media.read")
        || has("contacts.list")
        || has("account.info");
    if has_net && has_data {
        notes.push(RiskNote {
            risk: Risk::ExfiltrationPossible,
            text: "Can read your Telegram data and send it over the network.".to_string(),
        });
    }
    if has("net.tcp") || has("net.udp") {
        notes.push(RiskNote {
            risk: Risk::RawSockets,
            text: "Can open direct TCP or UDP network connections.".to_string(),
        });
    }
    if has("net.local") {
        notes.push(RiskNote {
            risk: Risk::LocalNetwork,
            text: "Can connect to services running on this computer.".to_string(),
        });
    }
    if has("messages.send") {
        notes.push(RiskNote {
            risk: Risk::SendsInYourName,
            text: "Can send messages in your name.".to_string(),
        });
    }
    if has("messages.transform_outgoing") {
        notes.push(RiskNote {
            risk: Risk::ChangesOutgoing,
            text: "Can inspect, edit, or cancel messages you send.".to_string(),
        });
    }
    if has("messages.transform_incoming") {
        notes.push(RiskNote {
            risk: Risk::ChangesIncoming,
            text: "Can rewrite or hide incoming messages.".to_string(),
        });
    }
    if has("messages.edit") || has("messages.delete") {
        notes.push(RiskNote {
            risk: Risk::ChangesMessages,
            text: "Can edit or delete your messages.".to_string(),
        });
    }
    if has("messages.read_deleted") {
        notes.push(RiskNote {
            risk: Risk::DeletedMessages,
            text: "Can see deleted messages.".to_string(),
        });
    }
    if has("chats.moderate") {
        notes.push(RiskNote {
            risk: Risk::Moderates,
            text: "Can ban or unban members in chats you moderate.".to_string(),
        });
    }
    if has("clipboard") {
        notes.push(RiskNote {
            risk: Risk::Clipboard,
            text: "Can read and write your clipboard.".to_string(),
        });
    }
    if has("fs.user_selected") {
        notes.push(RiskNote {
            risk: Risk::Files,
            text: "Can ask you to open or save files on your computer.".to_string(),
        });
    }
    if has("fs.folder") {
        notes.push(RiskNote {
            risk: Risk::Folder,
            text: "Can access a folder you choose on your computer.".to_string(),
        });
        if has_net {
            notes.push(RiskNote {
                risk: Risk::FolderExfiltration,
                text: "Can read files in that folder and send them over the network.".to_string(),
            });
        }
    }
    if has("ai.provide") {
        notes.push(RiskNote {
            risk: Risk::AiProvider,
            text: "Receives message text you send to AI features.".to_string(),
        });
    }
    if has("transcribe.provide") {
        notes.push(RiskNote {
            risk: Risk::TranscribeProvider,
            text: "Receives voice messages you choose to transcribe.".to_string(),
        });
    }
    if has("plugins.message") {
        notes.push(RiskNote {
            risk: Risk::PluginMessages,
            text: "Can exchange messages with other installed plugins.".to_string(),
        });
    }
    notes
}

#[must_use]
pub fn new_requests(previous: &Manifest, next: &Manifest) -> Vec<String> {
    let old: BTreeSet<&str> = previous.permissions.iter().map(|p| p.id.as_str()).collect();
    next.permissions
        .iter()
        .filter(|p| !old.contains(p.id.as_str()))
        .map(|p| p.id.clone())
        .collect()
}
