use crate::api::{
    AccountApi, BadgesApi, BotsApi, ChannelsApi, ChatsApi, ClipboardApi, ComposerApi, ContactsApi,
    FilesApi, FoldersApi, FsApi, GhostApi, ImageApi, MediaApi, MessagesApi, NetApi, NotifyApi,
    PluginsApi, SettingsApi, SqlApi, StarsApi, StickersApi, StorageApi, TimersApi, UiApi, UsersApi,
};
use crate::cbor::Value;
use crate::error::Result;
use crate::events::Format;
use crate::host;
use crate::ids::TicketId;

/// Zero-cost capability handle granting access to all freshGram host namespaces.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context {
    _private: (),
}

impl Context {
    /// Creates a host context handle.
    #[must_use]
    pub fn new() -> Self {
        Self { _private: () }
    }

    /// Writes a diagnostic line to the plugin log.
    pub fn log(&self, text: &str) -> Result<()> {
        host::call_empty(
            "log",
            Some(Value::Map(vec![("text".to_string(), Value::from(text))])),
        )
    }

    /// Returns metadata about the running plugin, API version, and granted permissions.
    pub fn info(&self) -> Result<Value> {
        host::call("meta.info", None)
    }

    /// Returns the server's Unix time in seconds.
    pub fn server_time(&self) -> Result<i64> {
        host::call_typed("time.now", None)
    }

    /// Requests the host to stop this plugin after the current event completes.
    pub fn unload(&self) -> Result<()> {
        host::call_empty("plugin.unload", None)
    }

    /// Sends a successful translation provider response.
    pub fn translate_reply(
        &self,
        ticket: TicketId,
        items: &[String],
        format: Format,
    ) -> Result<()> {
        let encoded: Vec<Value> = items.iter().map(|s| Value::from(s.as_str())).collect();
        let mut entries = vec![
            ("ticket".to_string(), Value::Int(ticket.0)),
            ("items".to_string(), Value::Array(encoded)),
        ];
        if let Some(fmt) = format.as_wire() {
            entries.push(("format".to_string(), Value::from(fmt)));
        }
        host::call_empty("translate.reply", Some(Value::Map(entries)))
    }

    /// Sends a translation provider error response.
    pub fn translate_error(&self, ticket: TicketId, error: &str) -> Result<()> {
        host::call_empty(
            "translate.reply",
            Some(Value::Map(vec![
                ("ticket".to_string(), Value::Int(ticket.0)),
                ("error".to_string(), Value::from(error)),
            ])),
        )
    }

    /// Sends a successful AI provider response.
    pub fn ai_reply(&self, ticket: TicketId, text: &str, format: Format) -> Result<()> {
        let mut entries = vec![
            ("ticket".to_string(), Value::Int(ticket.0)),
            ("text".to_string(), Value::from(text)),
        ];
        if let Some(fmt) = format.as_wire() {
            entries.push(("format".to_string(), Value::from(fmt)));
        }
        host::call_empty("ai.reply", Some(Value::Map(entries)))
    }

    /// Sends an AI provider error response.
    pub fn ai_error(&self, ticket: TicketId, error: &str) -> Result<()> {
        host::call_empty(
            "ai.reply",
            Some(Value::Map(vec![
                ("ticket".to_string(), Value::Int(ticket.0)),
                ("error".to_string(), Value::from(error)),
            ])),
        )
    }

    /// Sends a successful transcription provider response.
    pub fn transcribe_reply(&self, ticket: TicketId, text: &str) -> Result<()> {
        host::call_empty(
            "transcribe.reply",
            Some(Value::Map(vec![
                ("ticket".to_string(), Value::Int(ticket.0)),
                ("text".to_string(), Value::from(text)),
            ])),
        )
    }

    /// Sends a transcription provider error response.
    pub fn transcribe_error(&self, ticket: TicketId, error: &str) -> Result<()> {
        host::call_empty(
            "transcribe.reply",
            Some(Value::Map(vec![
                ("ticket".to_string(), Value::Int(ticket.0)),
                ("error".to_string(), Value::from(error)),
            ])),
        )
    }

    /// Private key-value storage (`storage.private`).
    #[must_use]
    pub fn storage(&self) -> StorageApi {
        StorageApi
    }

    /// Private SQLite database (`storage.sql`).
    #[must_use]
    pub fn sql(&self) -> SqlApi {
        SqlApi
    }

    /// HTTP fetch, TCP/UDP sockets, and WebSockets (`net.*`).
    #[must_use]
    pub fn net(&self) -> NetApi {
        NetApi
    }

    /// Toasts, settings pages, dialogs, and windows (`ui.*`).
    #[must_use]
    pub fn ui(&self) -> UiApi {
        UiApi
    }

    /// Chat listing, info, moderation, and organization (`chats.*`).
    #[must_use]
    pub fn chats(&self) -> ChatsApi {
        ChatsApi
    }

    /// Reading, sending, editing, reacting, and transforming messages (`messages.*`).
    #[must_use]
    pub fn messages(&self) -> MessagesApi {
        MessagesApi
    }

    /// Current account metadata (`account.info`).
    #[must_use]
    pub fn account(&self) -> AccountApi {
        AccountApi
    }

    /// Telegram Stars balance (`stars.balance`).
    #[must_use]
    pub fn stars(&self) -> StarsApi {
        StarsApi
    }

    /// Message composer drafts (`composer.*`).
    #[must_use]
    pub fn composer(&self) -> ComposerApi {
        ComposerApi
    }

    /// Inter-plugin messaging (`plugins.*`).
    #[must_use]
    pub fn plugins(&self) -> PluginsApi {
        PluginsApi
    }

    /// Contacts listing and management (`contacts.*`).
    #[must_use]
    pub fn contacts(&self) -> ContactsApi {
        ContactsApi
    }

    /// Chat folders listing and management (`folders.*`).
    #[must_use]
    pub fn folders(&self) -> FoldersApi {
        FoldersApi
    }

    /// App settings read/write (`settings.*`).
    #[must_use]
    pub fn settings(&self) -> SettingsApi {
        SettingsApi
    }

    /// Message media fetching and listing (`media.*`).
    #[must_use]
    pub fn media(&self) -> MediaApi {
        MediaApi
    }

    /// User info, username lookup, avatars, and blocking (`users.*`).
    #[must_use]
    pub fn users(&self) -> UsersApi {
        UsersApi
    }

    /// Host-side image decoding, resizing, cropping, and conversion (`image.*`).
    #[must_use]
    pub fn image(&self) -> ImageApi {
        ImageApi
    }

    /// Inline bot queries and inline keyboard clicks (`bots.*`).
    #[must_use]
    pub fn bots(&self) -> BotsApi {
        BotsApi
    }

    /// Ghost mode controls (`ghost.*`).
    #[must_use]
    pub fn ghost(&self) -> GhostApi {
        GhostApi
    }

    /// Channel and supergroup lookup (`channels.*`).
    #[must_use]
    pub fn channels(&self) -> ChannelsApi {
        ChannelsApi
    }

    /// Sticker search, recents, and sending (`stickers.*`).
    #[must_use]
    pub fn stickers(&self) -> StickersApi {
        StickersApi
    }

    /// System notifications and suppression rules (`notify.*`).
    #[must_use]
    pub fn notify(&self) -> NotifyApi {
        NotifyApi
    }

    /// User badges next to peer names (`badges.*`).
    #[must_use]
    pub fn badges(&self) -> BadgesApi {
        BadgesApi
    }

    /// System clipboard read/write (`clipboard`).
    #[must_use]
    pub fn clipboard(&self) -> ClipboardApi {
        ClipboardApi
    }

    /// Persistent timers and async sleep (`timers.*`, `time.sleep`).
    #[must_use]
    pub fn timers(&self) -> TimersApi {
        TimersApi
    }

    /// User-picked file dialogs (`fs.user_selected`, async-only).
    #[must_use]
    pub fn files(&self) -> FilesApi {
        FilesApi
    }

    /// User-granted plugin folder operations (`fs.folder`, async-only).
    #[must_use]
    pub fn fs(&self) -> FsApi {
        FsApi
    }
}
