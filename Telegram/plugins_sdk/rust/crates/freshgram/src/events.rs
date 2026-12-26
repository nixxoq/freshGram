//! Strongly typed event payloads delivered by the freshGram host.

use crate::cbor::Value;
use crate::ids::{ChatId, MessageId, StickerId, TicketId, TopicId, UserId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Text formatting mode for outgoing or displayed messages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "fixed set of supported text markup modes"
)]
pub enum Format {
    /// Unformatted plain text.
    #[default]
    Plain,
    /// Telegram-flavored Markdown.
    Markdown,
    /// Telegram-flavored HTML.
    Html,
}

impl Format {
    pub(crate) fn as_wire(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Markdown => Some("markdown"),
            Self::Html => Some("html"),
        }
    }
}

/// A UTF-16 formatting entity inside a Telegram message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options/DTO struct constructed with Default"
)]
pub struct TextEntity {
    /// Entity kind (`bold`, `italic`, `code`, `pre`, `text_url`, `custom_emoji`, ...).
    #[serde(rename = "type", default)]
    pub kind: String,
    /// Start offset in UTF-16 code units.
    #[serde(default)]
    pub offset: i64,
    /// Length in UTF-16 code units.
    #[serde(default)]
    pub length: i64,
    /// Optional URL for `text_url` entities.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Optional language for `pre` code blocks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Optional custom emoji identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_emoji_id: Option<i64>,
    /// Optional user identifier for `mention_name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<i64>,
}

/// Custom emoji span (UTF-16 offset and length).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(clippy::exhaustive_structs, reason = "plain coordinate record")]
pub struct CustomEmoji {
    /// Offset in UTF-16 units.
    pub offset: i64,
    /// Length in UTF-16 units.
    pub length: i64,
    /// Custom emoji document ID.
    pub id: i64,
}

/// Initialization payload delivered to `#[on_init]`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct InitInfo {
    /// Host API version.
    #[serde(default)]
    pub api: i64,
    /// Plugin identifier.
    #[serde(default)]
    pub plugin: String,
    /// Active account identifier.
    #[serde(default)]
    pub account: String,
    /// Granted permission identifiers.
    #[serde(default)]
    pub permissions: Vec<String>,
}

/// Sticker metadata attached to a message.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct StickerMeta {
    /// Sticker identifier.
    #[serde(default)]
    pub id: StickerId,
    /// Primary emoji.
    #[serde(default)]
    pub emoji: String,
    /// Sticker set short name.
    #[serde(default)]
    pub set: String,
    /// Whether the sticker is TGS animated.
    #[serde(default)]
    pub animated: bool,
    /// Whether the sticker is WEBM video.
    #[serde(default)]
    pub video: bool,
}

/// Incoming or edited message event (`message.new`, `message.edit`, `message.pinned`, etc.).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct MessageEvent {
    /// Event type name.
    #[serde(rename = "type", default)]
    pub event_type: String,
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Message identifier.
    #[serde(default)]
    pub id: MessageId,
    /// Sender identifier.
    #[serde(default)]
    pub from: UserId,
    /// Unix timestamp in seconds.
    #[serde(default)]
    pub date: i64,
    /// Plain text or caption.
    #[serde(default)]
    pub text: String,
    /// Forum topic identifier (`0` if none).
    #[serde(default)]
    pub topic: TopicId,
    /// Replied-to message identifier (`0` if none).
    #[serde(default)]
    pub reply_to: MessageId,
    /// True if sent by the current account.
    #[serde(default)]
    pub out: bool,
    /// Media kind (`""`, `"photo"`, `"video"`, `"voice"`, ...).
    #[serde(default)]
    pub media: String,
    /// Sender peer kind.
    #[serde(default)]
    pub from_kind: String,
    /// Optional sticker details.
    #[serde(default)]
    pub sticker: Option<StickerMeta>,
    /// True if message consists only of emoji.
    #[serde(default)]
    pub emoji_only: bool,
    /// Formatting entities.
    #[serde(default)]
    pub entities: Vec<TextEntity>,
    /// True when pinned (for `message.pinned`).
    #[serde(default)]
    pub pinned: Option<bool>,
}

/// Deleted message event (`message.delete`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MessageDeleteEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Deleted message identifiers.
    #[serde(default)]
    pub ids: Vec<MessageId>,
}

/// Slash command invocation (`command`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct CommandEvent {
    /// Command name without leading `/`.
    #[serde(default)]
    pub name: String,
    /// Raw argument text after the command name.
    #[serde(default)]
    pub args: String,
    /// Chat where the command was invoked.
    #[serde(default)]
    pub chat: ChatId,
    /// Forum topic identifier (`0` if none).
    #[serde(default)]
    pub topic: TopicId,
    /// Replied-to message identifier (`0` if none).
    #[serde(default)]
    pub reply_to: MessageId,
}

/// Context menu click (`menu.click`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MenuEvent {
    /// Declared menu item identifier.
    #[serde(default)]
    pub id: String,
    /// Surface name (`message`, `chat`, `profile`, `selection`, ...).
    #[serde(default)]
    pub surface: String,
    /// Target chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Target message identifier (when applicable).
    #[serde(default)]
    pub message: MessageId,
    /// Target user identifier (when applicable).
    #[serde(default)]
    pub user: UserId,
    /// Selected text (when applicable).
    #[serde(default)]
    pub text: String,
}

/// Outgoing message attachment summary in `OutgoingEvent`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct OutgoingFileInfo {
    /// Media kind (`photo`, `video`, `audio`, `file`).
    #[serde(default)]
    pub kind: String,
    /// Original file name.
    #[serde(default)]
    pub name: String,
    /// Size in bytes.
    #[serde(default)]
    pub size: i64,
}

/// Outgoing message hook event (`message.outgoing`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct OutgoingEvent {
    /// Destination chat.
    #[serde(default)]
    pub chat: ChatId,
    /// Message text or media caption.
    #[serde(default)]
    pub text: String,
    /// Formatting entities.
    #[serde(default)]
    pub entities: Vec<TextEntity>,
    /// Forum topic.
    #[serde(default)]
    pub topic: TopicId,
    /// Replied-to message.
    #[serde(default)]
    pub reply_to: MessageId,
    /// Silent send flag.
    #[serde(default)]
    pub silent: bool,
    /// Scheduled Unix timestamp (`0` for immediate).
    #[serde(default)]
    pub schedule: i64,
    /// Attached media files (non-empty for media sends).
    #[serde(default)]
    pub media: Vec<OutgoingFileInfo>,
}

/// Replacement fields applied by `messages.set_outgoing`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct OutgoingEdit {
    /// Replacement message text or caption.
    pub text: Option<String>,
    /// Markup format when `text` is provided.
    pub format: Format,
    /// Explicit formatting entities (mutually exclusive with non-plain `format`).
    pub entities: Option<Vec<TextEntity>>,
    /// Override silent send flag.
    pub silent: Option<bool>,
    /// Override scheduled Unix timestamp (`0` sends immediately).
    pub schedule: Option<i64>,
    /// Override reply-to message ID (`0` clears reply).
    pub reply_to: Option<MessageId>,
    /// Override topic ID.
    pub topic: Option<TopicId>,
}

/// Decision returned by an `#[on_outgoing]` handler.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "closed set of outgoing hook outcomes"
)]
pub enum OutgoingAction {
    /// Send the message unchanged.
    Keep,
    /// Rewrite the message text/options before sending.
    Modify(OutgoingEdit),
    /// Cancel sending the message (non-empty `reason` is shown as a toast).
    Drop {
        /// Optional toast reason displayed to the user.
        reason: String,
    },
}

/// Incoming message hook event (`message.incoming`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct IncomingEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Message identifier.
    #[serde(default)]
    pub id: MessageId,
    /// Sender identifier.
    #[serde(default)]
    pub from: UserId,
    /// Message text.
    #[serde(default)]
    pub text: String,
    /// Formatting entities.
    #[serde(default)]
    pub entities: Vec<TextEntity>,
    /// True for service messages.
    #[serde(default)]
    pub service: bool,
    /// True when triggered by an edit.
    #[serde(default)]
    pub edited: bool,
}

/// Display override applied by `messages.set_incoming`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct IncomingEdit {
    /// Replacement displayed text.
    pub text: Option<String>,
    /// Markup format for `text`.
    pub format: Format,
    /// Explicit formatting entities.
    pub entities: Option<Vec<TextEntity>>,
}

/// Decision returned by an `#[on_incoming]` handler.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_enums,
    reason = "closed set of incoming hook outcomes"
)]
pub enum IncomingAction {
    /// Display the message unchanged.
    Keep,
    /// Change how the message is displayed locally.
    Modify(IncomingEdit),
    /// Hide the message locally.
    Hide {
        /// Optional internal reason.
        reason: String,
    },
    /// Keep the message visible but suppress its notification and sound.
    Silence,
}

/// Settings page interaction event (`settings.*`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct SettingEvent {
    /// Specific event type (`settings.change`, `settings.click`, ...).
    #[serde(rename = "type", default)]
    pub event_type: String,
    /// Item identifier.
    #[serde(default)]
    pub id: String,
    /// Updated item value (bool, i64, string, etc.).
    #[serde(default)]
    pub value: Value,
}

/// Dialog interaction or close event (`dialog.*`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct DialogEvent {
    /// Event type (`dialog.click`, `dialog.change`, `dialog.close`, `dialog.long_click`).
    #[serde(rename = "type", default)]
    pub event_type: String,
    /// Item or button identifier.
    #[serde(default)]
    pub id: String,
    /// Optional updated value.
    #[serde(default)]
    pub value: Value,
}

/// Window interaction or close event (`window.*`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct WindowEvent {
    /// Event type (`window.click`, `window.change`, `window.close`, `window.long_click`).
    #[serde(rename = "type", default)]
    pub event_type: String,
    /// Window identifier.
    #[serde(default)]
    pub window: String,
    /// Item or button identifier.
    #[serde(default)]
    pub id: String,
    /// Optional updated value.
    #[serde(default)]
    pub value: Value,
}

/// Badge click event (`badge.click`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct BadgeClickEvent {
    /// Badge identifier.
    #[serde(default)]
    pub id: String,
    /// Target user identifier.
    #[serde(default)]
    pub user: UserId,
    /// Surface (`message`, `chat`, `profile`, `chats`).
    #[serde(default)]
    pub surface: String,
    /// Optional chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Optional message identifier.
    #[serde(default)]
    pub message: MessageId,
}

/// Deep link event (`link.open`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct LinkOpenEvent {
    /// Declared path segment.
    #[serde(default)]
    pub path: String,
    /// Query key-value parameters (untrusted input).
    #[serde(default)]
    pub query: BTreeMap<String, String>,
}

/// Inter-plugin message event (`plugin.message`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[non_exhaustive]
pub struct PluginMessageEvent {
    /// Sender plugin identifier.
    #[serde(default)]
    pub from: String,
    /// Payload sent by the peer plugin.
    #[serde(default)]
    pub data: Value,
}

/// Timer fired event (`timer`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct TimerEvent {
    /// Timer identifier passed to `timers.set`.
    #[serde(default)]
    pub id: String,
}

/// Toast action click or close event (`toast.click`, `toast.close`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ToastEvent {
    /// Action identifier.
    #[serde(default)]
    pub id: String,
    /// Close reason (`action` or `timeout`, set on `toast.close`).
    #[serde(default)]
    pub reason: String,
}

/// Translation provider request (`translate.request`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct TranslateRequest {
    /// Ticket to reply to (automatically handled by `#[on_translate]`).
    #[serde(default)]
    pub ticket: TicketId,
    /// Target ISO language code.
    #[serde(default)]
    pub to: String,
    /// Texts to translate (up to 20).
    #[serde(default)]
    pub items: Vec<String>,
}

/// AI provider request (`ai.request`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct AiRequest {
    /// Ticket to reply to (automatically handled by `#[on_ai]`).
    #[serde(default)]
    pub ticket: TicketId,
    /// Input text.
    #[serde(default)]
    pub text: String,
    /// Optional target language code.
    #[serde(default)]
    pub translate_to: Option<String>,
    /// Optional named tone (`formal`, `casual`, ...).
    #[serde(default)]
    pub tone: Option<String>,
    /// Optional free-form instruction.
    #[serde(default)]
    pub prompt: Option<String>,
    /// Proofread request flag.
    #[serde(default)]
    pub proofread: bool,
    /// Emojify request flag.
    #[serde(default)]
    pub emojify: bool,
}

/// Speech transcription provider request (`transcribe.request`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct TranscribeRequest {
    /// Ticket to reply to (automatically handled by `#[on_transcribe]`).
    #[serde(default)]
    pub ticket: TicketId,
    /// Chat containing the voice/round video message.
    #[serde(default)]
    pub chat: ChatId,
    /// Message identifier.
    #[serde(default)]
    pub message: MessageId,
    /// Duration in seconds (`0` when unknown).
    #[serde(default)]
    pub duration: i64,
    /// True for round video notes.
    #[serde(default)]
    pub video: bool,
}

/// Chat opened event (`chat.opened`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ChatOpenedEvent {
    /// Opened chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Human-readable chat title if provided.
    #[serde(default)]
    pub chat_title: String,
    /// Chat kind (`private`, `group`, `channel`).
    #[serde(default)]
    pub chat_type: String,
    /// Forum topic identifier (`0` if not in a topic).
    #[serde(default)]
    pub topic: TopicId,
    /// Forum topic title if provided.
    #[serde(default)]
    pub topic_title: String,
}

/// Throttled user interaction heartbeat inside the focused Telegram window (`app.activity`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct AppActivityEvent {
    /// Interaction kind (`key`, `mouse`, `wheel`).
    #[serde(default)]
    pub kind: String,
}

/// Typing or upload activity event (`chat.typing`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct TypingEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Active user identifier.
    #[serde(default)]
    pub user: UserId,
    /// Activity kind (`typing`, `record_voice`, ...).
    #[serde(default)]
    pub action: String,
    /// True when the activity stopped.
    #[serde(default)]
    pub cancelled: bool,
}

/// Chat read receipt event (`chat.read`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ReadEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Message identifier read up to.
    #[serde(default)]
    pub read_till: MessageId,
    /// True when the peer read our outgoing messages.
    #[serde(default)]
    pub outbox: bool,
}

/// Group or channel membership change (`chat.member`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MemberEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// User identifier.
    #[serde(default)]
    pub user: UserId,
    /// True when joined, false when left.
    #[serde(default)]
    pub joined: bool,
}

/// Group or channel rename event (`chat.title_changed`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct TitleChangedEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// New title.
    #[serde(default)]
    pub title: String,
    /// Previous title if known.
    #[serde(default)]
    pub old_title: Option<String>,
}

/// New story posted notification (`story.new`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct StoryEvent {
    /// Poster chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Story identifier.
    #[serde(default)]
    pub story_id: i64,
    /// Unix timestamp.
    #[serde(default)]
    pub date: i64,
}

/// Incoming or ended call notification (`call.incoming`, `call.ended`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct CallEvent {
    /// Event type (`call.incoming` or `call.ended`).
    #[serde(rename = "type", default)]
    pub event_type: String,
    /// Peer chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// True when the call was incoming.
    #[serde(default)]
    pub incoming: bool,
    /// End reason (`ended`, `busy`, `failed`, `other_device`).
    #[serde(default)]
    pub reason: Option<String>,
    /// Call duration in seconds.
    #[serde(default)]
    pub duration: Option<i64>,
}

/// Online status change (`user.status`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct UserStatusEvent {
    /// User identifier.
    #[serde(default)]
    pub user: UserId,
    /// Status string (`online`, `offline`, `recently`, ...).
    #[serde(default)]
    pub status: String,
    /// Last seen Unix timestamp (`0` if unavailable).
    #[serde(default)]
    pub last_seen: i64,
}

/// Media download progress notification (`media.progress`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct MediaProgressEvent {
    /// Chat identifier.
    #[serde(default)]
    pub chat: ChatId,
    /// Message identifier.
    #[serde(default)]
    pub message: MessageId,
    /// Loaded byte count.
    #[serde(default)]
    pub loaded: i64,
    /// Total byte count (`0` while unknown).
    #[serde(default)]
    pub total: i64,
}
