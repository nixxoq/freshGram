use crate::api::{MediaData, Sent};
use crate::cbor::{self, Value};
use crate::error::Result;
use crate::events::{Format, StickerMeta, TextEntity};
use crate::executor::HostFuture;
use crate::host;
use crate::ids::{ChannelId, ChatId, FolderId, MessageId, StickerId, TopicId, UserId};
use crate::ui::{BadgeItem, Page, WindowMode};
use serde::{Deserialize, Serialize};

/// Optional toast presentation settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct ToastOptions {
    /// Optional header line above the toast text (up to 64 bytes).
    pub title: Option<String>,
    /// Optional action button ID (triggers `toast.click`).
    pub action_id: Option<String>,
    /// Label for the action button.
    pub action_label: Option<String>,
    /// Render as an Undo toast.
    pub undo: bool,
    /// Display duration in seconds (`1..=8`).
    pub duration_secs: Option<i64>,
}

/// UI presentation namespace (`ui.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct UiApi;

impl UiApi {
    /// Shows a brief toast message.
    pub fn toast(&self, text: &str) -> Result<()> {
        self.toast_with(text, &ToastOptions::default())
    }

    /// Shows a toast with optional title, action button, undo style, and duration.
    pub fn toast_with(&self, text: &str, options: &ToastOptions) -> Result<()> {
        let mut entries = vec![("text".to_string(), Value::from(text))];
        if let Some(ref title) = options.title {
            entries.push(("title".to_string(), Value::from(title.as_str())));
        }
        if let Some(ref action_id) = options.action_id {
            let mut action = vec![("id".to_string(), Value::from(action_id.as_str()))];
            if let Some(ref label) = options.action_label {
                action.push(("label".to_string(), Value::from(label.as_str())));
            }
            entries.push(("action".to_string(), Value::Map(action)));
        }
        if options.undo {
            entries.push(("style".to_string(), Value::from("undo")));
        }
        if let Some(duration) = options.duration_secs {
            entries.push(("duration".to_string(), Value::Int(duration)));
        }
        host::call_empty("ui.toast", Some(Value::Map(entries)))
    }

    /// Opens this plugin's own settings page.
    pub fn open_settings(&self) -> Result<()> {
        host::call_empty("ui.open_settings", None)
    }

    /// Sets the plugin's settings page layout.
    pub fn settings_page(&self, page: &Page) -> Result<()> {
        host::call_empty(
            "ui.settings.set",
            Some(Value::Map(vec![("page".to_string(), page.to_value())])),
        )
    }

    /// Shows a modal dialog (`ui.dialog`).
    pub fn dialog(&self, page: &Page) -> Result<()> {
        host::call_empty(
            "ui.dialog.show",
            Some(Value::Map(vec![("page".to_string(), page.to_value())])),
        )
    }

    /// Closes the plugin's active modal dialog.
    pub fn close_dialog(&self) -> Result<()> {
        host::call_empty("ui.dialog.close", None)
    }

    /// Opens or updates a named plugin window.
    pub fn window(&self, window_id: &str, page: &Page, mode: WindowMode) -> Result<()> {
        host::call_empty(
            "ui.window.show",
            Some(Value::Map(vec![
                ("id".to_string(), Value::from(window_id)),
                ("mode".to_string(), Value::from(mode.as_wire())),
                ("page".to_string(), page.to_value()),
            ])),
        )
    }

    /// Updates the contents of an open named window.
    pub fn update_window(&self, window_id: &str, page: &Page) -> Result<()> {
        host::call_empty(
            "ui.window.update",
            Some(Value::Map(vec![
                ("id".to_string(), Value::from(window_id)),
                ("page".to_string(), page.to_value()),
            ])),
        )
    }

    /// Closes a named plugin window.
    pub fn close_window(&self, window_id: &str) -> Result<()> {
        host::call_empty(
            "ui.window.close",
            Some(Value::Map(vec![("id".to_string(), Value::from(window_id))])),
        )
    }
}

/// Summary of a Telegram chat (`chats.list`, `chat.info`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ChatInfo {
    /// Chat identifier.
    #[serde(default)]
    pub id: ChatId,
    /// Display title.
    #[serde(default)]
    pub title: String,
    /// Chat type (`user`, `group`, `supergroup`, `channel`).
    #[serde(rename = "type", default)]
    pub kind: String,
    /// Unread message count.
    #[serde(default)]
    pub unread: i64,
    /// True if pinned in the chat list.
    #[serde(default)]
    pub pinned: bool,
    /// True if archived.
    #[serde(default)]
    pub archived: bool,
}

/// Group or channel member entry (`chats.members`, `chats.admins`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MemberInfo {
    /// User identifier.
    #[serde(default)]
    pub id: UserId,
    /// Display name.
    #[serde(default)]
    pub name: String,
    /// Username without `@`.
    #[serde(default)]
    pub username: String,
    /// Role (`member`, `admin`, `creator`, `banned`, `left`).
    #[serde(default)]
    pub role: String,
    /// True if bot account.
    #[serde(default)]
    pub bot: bool,
}

/// Chats namespace (`chats.*`, `chat.info`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ChatsApi;

impl ChatsApi {
    /// Lists visible chats up to `limit`.
    pub fn list(&self, limit: i64) -> Result<Vec<ChatInfo>> {
        host::call_typed(
            "chats.list",
            Some(Value::Map(vec![("limit".to_string(), Value::Int(limit))])),
        )
    }

    /// Fetches info for one chat.
    pub fn info(&self, chat: ChatId) -> Result<ChatInfo> {
        host::call_typed(
            "chat.info",
            Some(Value::Map(vec![("chat".to_string(), Value::Int(chat.0))])),
        )
    }

    /// Marks `chat` as read.
    pub fn mark_read(&self, chat: ChatId) -> Result<()> {
        host::call_empty(
            "chats.mark_read",
            Some(Value::Map(vec![("chat".to_string(), Value::Int(chat.0))])),
        )
    }

    /// Sends a chat activity indicator (`typing`, `record_voice`, `cancel`, ...).
    pub fn action(&self, chat: ChatId, kind: &str, topic: Option<TopicId>) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("kind".to_string(), Value::from(kind)),
        ];
        if let Some(t) = topic {
            entries.push(("topic".to_string(), Value::Int(t.0)));
        }
        host::call_empty("chats.action", Some(Value::Map(entries)))
    }

    /// Lists members of a group or channel.
    pub fn members(
        &self,
        chat: ChatId,
        limit: i64,
        offset: i64,
        query: Option<&str>,
    ) -> Result<Vec<MemberInfo>> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("limit".to_string(), Value::Int(limit)),
        ];
        if offset > 0 {
            entries.push(("offset".to_string(), Value::Int(offset)));
        }
        if let Some(q) = query {
            entries.push(("query".to_string(), Value::from(q)));
        }
        host::call_typed("chats.members", Some(Value::Map(entries)))
    }

    /// Lists administrators of a group or channel.
    pub fn admins(&self, chat: ChatId, limit: i64, offset: i64) -> Result<Vec<MemberInfo>> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("limit".to_string(), Value::Int(limit)),
        ];
        if offset > 0 {
            entries.push(("offset".to_string(), Value::Int(offset)));
        }
        host::call_typed("chats.admins", Some(Value::Map(entries)))
    }

    /// Bans a user from a group or channel (`chats.moderate`, user-action window).
    pub fn ban(&self, chat: ChatId, user: UserId) -> Result<()> {
        host::call_empty(
            "chats.ban",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("user".to_string(), Value::Int(user.0)),
            ])),
        )
    }

    /// Unbans a user from a group or channel (`chats.moderate`).
    pub fn unban(&self, chat: ChatId, user: UserId) -> Result<()> {
        host::call_empty(
            "chats.unban",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("user".to_string(), Value::Int(user.0)),
            ])),
        )
    }

    /// Mutes a chat for `seconds`, forever, or unmutes when both are zero/false (`chats.manage`).
    pub fn mute(&self, chat: ChatId, seconds: i64, forever: bool) -> Result<()> {
        let mut entries = vec![("chat".to_string(), Value::Int(chat.0))];
        if seconds > 0 {
            entries.push(("seconds".to_string(), Value::Int(seconds)));
        }
        if forever {
            entries.push(("forever".to_string(), Value::Bool(true)));
        }
        host::call_empty("chats.mute", Some(Value::Map(entries)))
    }

    /// Archives or unarchives a chat (`chats.manage`).
    pub fn archive(&self, chat: ChatId, archived: bool) -> Result<()> {
        host::call_empty(
            "chats.archive",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("archived".to_string(), Value::Bool(archived)),
            ])),
        )
    }

    /// Pins or unpins a chat in the chat list (`chats.manage`).
    pub fn pin(&self, chat: ChatId, pinned: bool) -> Result<()> {
        host::call_empty(
            "chats.pin",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("pinned".to_string(), Value::Bool(pinned)),
            ])),
        )
    }
}

/// User profile information (`users.info`, `users.resolve`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct UserInfo {
    /// User identifier.
    #[serde(default)]
    pub id: UserId,
    /// Full display name.
    #[serde(default)]
    pub name: String,
    /// Username without `@`.
    #[serde(default)]
    pub username: String,
    /// True if bot.
    #[serde(default)]
    pub bot: bool,
    /// True if Telegram Premium.
    #[serde(default)]
    pub premium: bool,
    /// True if saved contact.
    #[serde(default)]
    pub contact: bool,
    /// True if current user.
    #[serde(default)]
    pub self_user: bool,
    /// Online status string.
    #[serde(default)]
    pub status: String,
    /// Last seen Unix timestamp.
    #[serde(default)]
    pub last_seen: i64,
    /// True if user has a profile photo.
    #[serde(default)]
    pub has_photo: bool,
}

/// Users namespace (`users.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct UsersApi;

impl UsersApi {
    /// Fetches profile info for a user ID.
    pub fn info(&self, user: UserId) -> Result<UserInfo> {
        host::call_typed(
            "users.info",
            Some(Value::Map(vec![("id".to_string(), Value::Int(user.0))])),
        )
    }

    /// Resolves a user by `@username`.
    pub fn resolve(&self, username: &str) -> Result<UserInfo> {
        host::call_typed(
            "users.resolve",
            Some(Value::Map(vec![(
                "username".to_string(),
                Value::from(username),
            )])),
        )
    }

    /// Fetches a user's full-size profile photo or video avatar.
    pub fn photo(&self, user: UserId) -> Result<MediaData> {
        host::call_typed(
            "users.photo",
            Some(Value::Map(vec![("id".to_string(), Value::Int(user.0))])),
        )
    }

    /// Blocks a user (`contacts.manage`).
    pub fn block(&self, user: UserId) -> Result<()> {
        host::call_empty(
            "users.block",
            Some(Value::Map(vec![("id".to_string(), Value::Int(user.0))])),
        )
    }

    /// Unblocks a user (`contacts.manage`).
    pub fn unblock(&self, user: UserId) -> Result<()> {
        host::call_empty(
            "users.unblock",
            Some(Value::Map(vec![("id".to_string(), Value::Int(user.0))])),
        )
    }
}

/// Channel or supergroup metadata (`channels.info`, `channels.resolve`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ChannelInfo {
    /// Channel identifier.
    #[serde(default)]
    pub id: ChannelId,
    /// Channel title.
    #[serde(default)]
    pub title: String,
    /// Public username without `@`.
    #[serde(default)]
    pub username: String,
    /// Peer type.
    #[serde(rename = "type", default)]
    pub kind: String,
    /// Channel description.
    #[serde(default)]
    pub about: String,
    /// Subscriber count (`-1` if unknown).
    #[serde(default)]
    pub members: i64,
    /// Verified badge flag.
    #[serde(default)]
    pub verified: bool,
    /// Scam flag.
    #[serde(default)]
    pub scam: bool,
    /// Fake flag.
    #[serde(default)]
    pub fake: bool,
    /// Has profile photo.
    #[serde(default)]
    pub has_photo: bool,
}

/// Channels namespace (`channels.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ChannelsApi;

impl ChannelsApi {
    /// Fetches info for a channel or supergroup.
    pub fn info(&self, channel: ChannelId) -> Result<ChannelInfo> {
        host::call_typed(
            "channels.info",
            Some(Value::Map(vec![("id".to_string(), Value::Int(channel.0))])),
        )
    }

    /// Resolves a channel by `@username`.
    pub fn resolve(&self, username: &str) -> Result<ChannelInfo> {
        host::call_typed(
            "channels.resolve",
            Some(Value::Map(vec![(
                "username".to_string(),
                Value::from(username),
            )])),
        )
    }

    /// Fetches the channel's profile photo.
    pub fn photo(&self, channel: ChannelId) -> Result<MediaData> {
        host::call_typed(
            "channels.photo",
            Some(Value::Map(vec![("id".to_string(), Value::Int(channel.0))])),
        )
    }
}

/// Single result returned by [`BotsApi::inline_query`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct InlineResult {
    /// Server query identifier to pass to `send_inline_result`.
    #[serde(default)]
    pub query_id: i64,
    /// Result identifier.
    #[serde(default)]
    pub id: String,
    /// Result title.
    #[serde(default)]
    pub title: String,
    /// Result description.
    #[serde(default)]
    pub description: String,
    /// Result text preview.
    #[serde(default)]
    pub text: String,
}

/// Response from pressing an inline keyboard button (`bots.press_button`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ButtonAnswer {
    /// Callback toast or alert text.
    #[serde(default)]
    pub text: String,
    /// True if the bot requested an alert popup.
    #[serde(default)]
    pub alert: bool,
    /// Opened URL if the button was a link or returned a URL.
    #[serde(default)]
    pub url: String,
}

/// Inline bots namespace (`bots.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct BotsApi;

impl BotsApi {
    /// Queries an inline bot asynchronously.
    pub fn inline_query_async(
        &self,
        bot: &str,
        query: &str,
        chat: Option<ChatId>,
    ) -> HostFuture<Vec<InlineResult>> {
        let mut entries = vec![
            ("bot".to_string(), Value::from(bot)),
            ("query".to_string(), Value::from(query)),
        ];
        if let Some(c) = chat {
            entries.push(("chat".to_string(), Value::Int(c.0)));
        }
        HostFuture::start("bots.inline_query", Some(Value::Map(entries)))
    }

    /// Sends a chosen inline query result to `chat`.
    pub fn send_inline_result(
        &self,
        chat: ChatId,
        query_id: i64,
        result_id: &str,
        reply_to: Option<MessageId>,
        topic: Option<TopicId>,
        silent: bool,
    ) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("query_id".to_string(), Value::Int(query_id)),
            ("id".to_string(), Value::from(result_id)),
        ];
        if let Some(r) = reply_to {
            entries.push(("reply_to".to_string(), Value::Int(r.0)));
        }
        if let Some(t) = topic {
            entries.push(("topic".to_string(), Value::Int(t.0)));
        }
        if silent {
            entries.push(("silent".to_string(), Value::Bool(true)));
        }
        host::call_empty("bots.send_inline_result", Some(Value::Map(entries)))
    }

    /// Presses an inline keyboard button at `(row, column)`.
    pub fn press_button(
        &self,
        chat: ChatId,
        message: MessageId,
        row: i64,
        column: i64,
    ) -> Result<ButtonAnswer> {
        host::call_typed(
            "bots.press_button",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("id".to_string(), Value::Int(message.0)),
                ("row".to_string(), Value::Int(row)),
                ("column".to_string(), Value::Int(column)),
            ])),
        )
    }
}

/// Stickers namespace (`stickers.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct StickersApi;

impl StickersApi {
    /// Sends a sticker by ID.
    pub fn send(
        &self,
        chat: ChatId,
        sticker: StickerId,
        reply_to: Option<MessageId>,
        topic: Option<TopicId>,
        silent: bool,
    ) -> Result<Sent> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("id".to_string(), Value::Int(sticker.0)),
        ];
        if let Some(r) = reply_to {
            entries.push(("reply_to".to_string(), Value::Int(r.0)));
        }
        if let Some(t) = topic {
            entries.push(("topic".to_string(), Value::Int(t.0)));
        }
        if silent {
            entries.push(("silent".to_string(), Value::Bool(true)));
        }
        host::call_typed("stickers.send", Some(Value::Map(entries)))
    }

    /// Searches installed stickers matching an emoji.
    pub fn search(&self, emoji: &str, limit: i64) -> Result<Vec<StickerMeta>> {
        host::call_typed(
            "stickers.search",
            Some(Value::Map(vec![
                ("emoji".to_string(), Value::from(emoji)),
                ("limit".to_string(), Value::Int(limit)),
            ])),
        )
    }

    /// Returns recently used stickers.
    pub fn recent(&self, limit: i64) -> Result<Vec<StickerMeta>> {
        host::call_typed(
            "stickers.recent",
            Some(Value::Map(vec![("limit".to_string(), Value::Int(limit))])),
        )
    }
}

/// User badges namespace (`ui.badges`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct BadgesApi;

impl BadgesApi {
    /// Sets up to 4 badges next to `user`'s name (empty slice clears them).
    pub fn set(&self, user: UserId, items: &[BadgeItem]) -> Result<()> {
        let encoded: Vec<Value> = items.iter().map(BadgeItem::to_value).collect();
        host::call_empty(
            "badges.set",
            Some(Value::Map(vec![
                ("user".to_string(), Value::Int(user.0)),
                ("items".to_string(), Value::Array(encoded)),
            ])),
        )
    }

    /// Clears all badges set by this plugin.
    pub fn clear(&self) -> Result<()> {
        host::call_empty("badges.clear", None)
    }
}

/// Notification suppression rule (`notifications.suppress`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options/rule struct constructed with Default"
)]
pub struct NotifyRule {
    /// Optional chat ID match.
    pub chat: Option<ChatId>,
    /// Optional sender user ID match.
    pub sender: Option<UserId>,
    /// Optional case-insensitive substring match.
    pub contains: Option<String>,
}

/// Notifications namespace (`notify.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct NotifyApi;

impl NotifyApi {
    /// Shows a system notification (`notifications`).
    pub fn show(&self, title: &str, text: &str) -> Result<()> {
        let mut entries = vec![("text".to_string(), Value::from(text))];
        if !title.is_empty() {
            entries.push(("title".to_string(), Value::from(title)));
        }
        host::call_empty("notify.show", Some(Value::Map(entries)))
    }

    /// Replaces this plugin's notification suppression rules.
    pub fn set_rules(&self, rules: &[NotifyRule]) -> Result<()> {
        let encoded: Vec<Value> = rules
            .iter()
            .map(|r| {
                let mut entries = Vec::new();
                if let Some(chat) = r.chat {
                    entries.push(("chat".to_string(), Value::Int(chat.0)));
                }
                if let Some(sender) = r.sender {
                    entries.push(("sender".to_string(), Value::Int(sender.0)));
                }
                if let Some(ref contains) = r.contains {
                    entries.push(("contains".to_string(), Value::from(contains.as_str())));
                }
                Value::Map(entries)
            })
            .collect();
        host::call_empty(
            "notify.set_rules",
            Some(Value::Map(vec![(
                "rules".to_string(),
                Value::Array(encoded),
            )])),
        )
    }
}

/// Clipboard namespace (`clipboard`, user-action window only).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ClipboardApi;

impl ClipboardApi {
    /// Writes plain text to the system clipboard.
    pub fn write(&self, text: &str) -> Result<()> {
        host::call_empty(
            "clipboard.write",
            Some(Value::Map(vec![("text".to_string(), Value::from(text))])),
        )
    }

    /// Reads plain text from the system clipboard.
    pub fn read(&self) -> Result<String> {
        host::call_typed("clipboard.read", None)
    }
}

/// File chosen by the user (`files.pick`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct PickedFile {
    /// Selected file name.
    #[serde(default)]
    pub name: String,
    /// Raw file bytes.
    #[serde(default)]
    pub data: Vec<u8>,
}

/// User-selected file dialog namespace (`fs.user_selected`, async-only).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct FilesApi;

impl FilesApi {
    /// Opens a file picker dialog asynchronously (`None` when cancelled).
    pub fn pick(&self, title: &str, filter: &str) -> HostFuture<Option<PickedFile>> {
        let mut entries = Vec::new();
        if !title.is_empty() {
            entries.push(("title".to_string(), Value::from(title)));
        }
        if !filter.is_empty() {
            entries.push(("filter".to_string(), Value::from(filter)));
        }
        HostFuture::start("files.pick", Some(Value::Map(entries)))
    }

    /// Opens a save dialog asynchronously, returning `true` if saved.
    pub fn save(&self, name: &str, data: Vec<u8>) -> HostFuture<bool> {
        HostFuture::start(
            "files.save",
            Some(Value::Map(vec![
                ("name".to_string(), Value::from(name)),
                ("data".to_string(), Value::Bytes(data)),
            ])),
        )
    }
}

/// Directory entry inside a granted plugin folder (`fs.list`, `fs.stat`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct FolderEntry {
    /// Entry name.
    #[serde(default)]
    pub name: String,
    /// True if directory.
    #[serde(default)]
    pub dir: bool,
    /// Size in bytes.
    #[serde(default)]
    pub size: i64,
    /// Modification Unix timestamp.
    #[serde(default)]
    pub modified: i64,
}

/// Paginated directory listing returned by [`FsApi::list`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct FolderList {
    /// Returned entries.
    #[serde(default)]
    pub entries: Vec<FolderEntry>,
    /// True if more entries exist past `offset + limit`.
    #[serde(default)]
    pub more: bool,
}

/// Granted folder filesystem namespace (`fs.folder`, async-only).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct FsApi;

impl FsApi {
    /// Lists entries under `path`.
    pub fn list(&self, path: &str, offset: i64, limit: i64) -> HostFuture<FolderList> {
        HostFuture::start(
            "fs.list",
            Some(Value::Map(vec![
                ("path".to_string(), Value::from(path)),
                ("offset".to_string(), Value::Int(offset)),
                ("limit".to_string(), Value::Int(limit)),
            ])),
        )
    }

    /// Reads file or directory metadata.
    pub fn stat(&self, path: &str) -> HostFuture<FolderEntry> {
        HostFuture::start(
            "fs.stat",
            Some(Value::Map(vec![("path".to_string(), Value::from(path))])),
        )
    }

    /// Reads file bytes starting at `offset`, up to `length`.
    pub fn read(&self, path: &str, offset: i64, length: Option<i64>) -> HostFuture<Vec<u8>> {
        let mut entries = vec![
            ("path".to_string(), Value::from(path)),
            ("offset".to_string(), Value::Int(offset)),
        ];
        if let Some(len) = length {
            entries.push(("length".to_string(), Value::Int(len)));
        }
        HostFuture::start("fs.read", Some(Value::Map(entries)))
    }

    /// Writes bytes to `path` with `mode` (`"replace"`, `"create"`, or `"append"`).
    pub fn write(&self, path: &str, data: Vec<u8>, mode: &str) -> HostFuture<()> {
        HostFuture::start(
            "fs.write",
            Some(Value::Map(vec![
                ("path".to_string(), Value::from(path)),
                ("data".to_string(), Value::Bytes(data)),
                ("mode".to_string(), Value::from(mode)),
            ])),
        )
    }

    /// Creates a directory at `path`.
    pub fn mkdir(&self, path: &str) -> HostFuture<()> {
        HostFuture::start(
            "fs.mkdir",
            Some(Value::Map(vec![("path".to_string(), Value::from(path))])),
        )
    }

    /// Removes a file or empty directory.
    pub fn remove(&self, path: &str) -> HostFuture<()> {
        HostFuture::start(
            "fs.remove",
            Some(Value::Map(vec![("path".to_string(), Value::from(path))])),
        )
    }

    /// Renames `source` to `target`.
    pub fn rename(&self, source: &str, target: &str) -> HostFuture<()> {
        HostFuture::start(
            "fs.rename",
            Some(Value::Map(vec![
                ("from".to_string(), Value::from(source)),
                ("to".to_string(), Value::from(target)),
            ])),
        )
    }
}

/// Timers and async sleep namespace (`timers.*`, `time.sleep`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct TimersApi;

impl TimersApi {
    /// Schedules a named timer firing after `delay_ms` milliseconds.
    pub fn set(&self, id: &str, delay_ms: i64, repeat: bool) -> Result<()> {
        let mut entries = vec![
            ("id".to_string(), Value::from(id)),
            ("delay".to_string(), Value::Int(delay_ms)),
        ];
        if repeat {
            entries.push(("repeat".to_string(), Value::Bool(true)));
        }
        host::call_empty("timers.set", Some(Value::Map(entries)))
    }

    /// Cancels a scheduled timer by ID.
    pub fn clear(&self, id: &str) -> Result<bool> {
        host::call_typed(
            "timers.clear",
            Some(Value::Map(vec![("id".to_string(), Value::from(id))])),
        )
    }

    /// Lists active timer IDs.
    pub fn list(&self) -> Result<Vec<String>> {
        host::call_typed("timers.list", None)
    }

    /// Asynchronously sleeps for `ms` milliseconds.
    pub fn sleep(&self, ms: i64) -> HostFuture<()> {
        HostFuture::start(
            "time.sleep",
            Some(Value::Map(vec![("ms".to_string(), Value::Int(ms))])),
        )
    }
}

/// Inter-plugin messaging namespace (`plugins.message`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct PluginsApi;

impl PluginsApi {
    /// Sends a typed payload to another plugin by ID.
    pub fn send<T: Serialize + ?Sized>(&self, to: &str, data: &T) -> Result<()> {
        let encoded = cbor::to_value(data)?;
        host::call_empty(
            "plugins.send",
            Some(Value::Map(vec![
                ("to".to_string(), Value::from(to)),
                ("data".to_string(), encoded),
            ])),
        )
    }

    /// Lists peer plugin IDs this plugin is permitted to message.
    pub fn peers(&self) -> Result<Vec<String>> {
        host::call_typed("plugins.peers", None)
    }
}

/// Saved contact entry (`contacts.list`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ContactInfo {
    /// User identifier.
    #[serde(default)]
    pub id: UserId,
    /// Full name.
    #[serde(default)]
    pub name: String,
    /// Username.
    #[serde(default)]
    pub username: String,
    /// Phone number if visible.
    #[serde(default)]
    pub phone: String,
}

/// Contacts namespace (`contacts.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ContactsApi;

impl ContactsApi {
    /// Lists saved contacts.
    pub fn list(&self, limit: i64) -> Result<Vec<ContactInfo>> {
        host::call_typed(
            "contacts.list",
            Some(Value::Map(vec![("limit".to_string(), Value::Int(limit))])),
        )
    }

    /// Adds a known user to contacts (`contacts.manage`).
    pub fn add(&self, user: UserId, first_name: &str, last_name: &str) -> Result<()> {
        let mut entries = vec![
            ("id".to_string(), Value::Int(user.0)),
            ("first_name".to_string(), Value::from(first_name)),
        ];
        if !last_name.is_empty() {
            entries.push(("last_name".to_string(), Value::from(last_name)));
        }
        host::call_empty("contacts.add", Some(Value::Map(entries)))
    }
}

/// Chat folder summary (`folders.list`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct FolderInfo {
    /// Folder identifier.
    #[serde(default)]
    pub id: FolderId,
    /// Folder title.
    #[serde(default)]
    pub title: String,
    /// Included chat IDs.
    #[serde(default)]
    pub chats: Vec<ChatId>,
}

/// Folders namespace (`folders.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct FoldersApi;

impl FoldersApi {
    /// Lists chat folders.
    pub fn list(&self) -> Result<Vec<FolderInfo>> {
        host::call_typed("folders.list", None)
    }

    /// Adds a chat to a folder (`folders.manage`).
    pub fn add_chat(&self, folder: FolderId, chat: ChatId) -> Result<()> {
        host::call_empty(
            "folders.add_chat",
            Some(Value::Map(vec![
                ("folder".to_string(), Value::Int(folder.0)),
                ("chat".to_string(), Value::Int(chat.0)),
            ])),
        )
    }

    /// Removes a chat from a folder (`folders.manage`).
    pub fn remove_chat(&self, folder: FolderId, chat: ChatId) -> Result<()> {
        host::call_empty(
            "folders.remove_chat",
            Some(Value::Map(vec![
                ("folder".to_string(), Value::Int(folder.0)),
                ("chat".to_string(), Value::Int(chat.0)),
            ])),
        )
    }
}

/// Readable app settings (`settings.read`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct AppSettings {
    /// Active UI language code.
    #[serde(default)]
    pub language: String,
    /// Active theme (`"light"` or `"dark"`).
    #[serde(default)]
    pub theme: String,
    /// Streamer mode flag.
    #[serde(rename = "streamerMode", default)]
    pub streamer_mode: bool,
}

/// Requested changes for [`SettingsApi::set`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct SettingsUpdate {
    /// Theme override (`"light"` or `"dark"`).
    pub theme: Option<String>,
    /// Streamer mode override.
    pub streamer_mode: Option<bool>,
}

/// App settings namespace (`settings.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct SettingsApi;

impl SettingsApi {
    /// Reads current app settings.
    pub fn read(&self) -> Result<AppSettings> {
        host::call_typed("settings.read", None)
    }

    /// Updates app settings (`settings.write`).
    pub fn set(&self, update: &SettingsUpdate) -> Result<()> {
        let mut entries = Vec::new();
        if let Some(ref theme) = update.theme {
            entries.push(("theme".to_string(), Value::from(theme.as_str())));
        }
        if let Some(streamer_mode) = update.streamer_mode {
            entries.push(("streamerMode".to_string(), Value::Bool(streamer_mode)));
        }
        host::call_empty("settings.set", Some(Value::Map(entries)))
    }
}

/// Current account profile (`account.info`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct AccountInfo {
    /// Account user identifier.
    #[serde(default)]
    pub id: UserId,
    /// Display name.
    #[serde(default)]
    pub name: String,
    /// Username.
    #[serde(default)]
    pub username: String,
    /// Telegram Premium status.
    #[serde(default)]
    pub premium: bool,
    /// Phone number (if permitted).
    #[serde(default)]
    pub phone: String,
}

/// Account namespace (`account.info`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct AccountApi;

impl AccountApi {
    /// Returns info about the active Telegram account.
    pub fn info(&self) -> Result<AccountInfo> {
        host::call_typed("account.info", None)
    }
}

/// Telegram Stars namespace (`stars.balance`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct StarsApi;

impl StarsApi {
    /// Returns the account's Stars balance.
    pub fn balance(&self) -> Result<i64> {
        let answer = host::call("stars.balance", None)?;
        Ok(answer.get("balance").and_then(Value::as_i64).unwrap_or(0))
    }
}

/// Ghost mode state (`ghost.control`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct GhostState {
    /// Whether ghost mode is active overall.
    #[serde(default)]
    pub active: bool,
    /// Whether read receipts for messages are sent.
    #[serde(default)]
    pub send_read_messages: bool,
    /// Whether read receipts for stories are sent.
    #[serde(default)]
    pub send_read_stories: bool,
    /// Whether online presence is sent.
    #[serde(default)]
    pub send_online: bool,
    /// Whether typing indicators are sent.
    #[serde(default)]
    pub send_typing: bool,
}

/// Ghost mode namespace (`ghost.control`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct GhostApi;

impl GhostApi {
    /// Reads current ghost mode flags.
    pub fn get(&self) -> Result<GhostState> {
        host::call_typed("ghost.get", None)
    }

    /// Enables or disables ghost mode.
    pub fn set(&self, enabled: bool) -> Result<()> {
        host::call_empty(
            "ghost.set",
            Some(Value::Map(vec![(
                "enabled".to_string(),
                Value::Bool(enabled),
            )])),
        )
    }
}

/// Message composer draft namespace (`composer.draft`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct ComposerApi;

impl ComposerApi {
    /// Reads the current plain draft text for `chat`.
    pub fn draft(&self, chat: ChatId) -> Result<String> {
        let val = host::call(
            "composer.draft",
            Some(Value::Map(vec![("chat".to_string(), Value::Int(chat.0))])),
        )?;
        Ok(val
            .as_str()
            .or_else(|| val.get("text").and_then(Value::as_str))
            .unwrap_or("")
            .to_string())
    }

    /// Sets the draft text for `chat`.
    pub fn set_draft(
        &self,
        chat: ChatId,
        text: &str,
        replace: bool,
        format: Format,
        entities: &[TextEntity],
    ) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("text".to_string(), Value::from(text)),
        ];
        if replace {
            entries.push(("replace".to_string(), Value::Bool(true)));
        }
        if let Some(fmt) = format.as_wire() {
            entries.push(("format".to_string(), Value::from(fmt)));
        }
        if !entities.is_empty() {
            entries.push(("entities".to_string(), cbor::to_value(entities)?));
        }
        host::call_empty("composer.set_draft", Some(Value::Map(entries)))
    }

    /// Inserts text at the composer's saved cursor position.
    pub fn insert(
        &self,
        chat: ChatId,
        text: &str,
        format: Format,
        entities: &[TextEntity],
    ) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("text".to_string(), Value::from(text)),
        ];
        if let Some(fmt) = format.as_wire() {
            entries.push(("format".to_string(), Value::from(fmt)));
        }
        if !entities.is_empty() {
            entries.push(("entities".to_string(), cbor::to_value(entities)?));
        }
        host::call_empty("composer.insert", Some(Value::Map(entries)))
    }
}
