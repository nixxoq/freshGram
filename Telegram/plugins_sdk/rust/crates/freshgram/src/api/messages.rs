use crate::api::MediaData;
use crate::cbor::{self, Value};
use crate::error::Result;
use crate::events::{CustomEmoji, Format, IncomingEdit, MessageEvent, OutgoingEdit, TextEntity};
use crate::executor::HostFuture;
use crate::host;
use crate::ids::{ChatId, MessageId, TopicId};
use serde::Deserialize;

/// Identifiers returned by `messages.send`, `messages.send_media`, and `stickers.send`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct Sent {
    /// Server message ID (present when `messages.ids` was granted and resolved).
    #[serde(default)]
    pub id: Option<MessageId>,
    /// Immediate local message ID valid until app restart.
    #[serde(default)]
    pub local_id: MessageId,
}

impl Sent {
    /// Returns the server ID if available, otherwise the local ID.
    #[must_use]
    pub fn message_id(&self) -> MessageId {
        self.id.unwrap_or(self.local_id)
    }
}

/// Media upload mode for `send_media` / `edit_media`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "fixed set of host media upload modes"
)]
pub enum MediaKind {
    /// Let Telegram detect photo/video/document automatically.
    #[default]
    Auto,
    /// Force sending as an uncompressed document file.
    File,
    /// Send OGG/Opus voice message.
    Voice,
}

impl MediaKind {
    fn as_wire(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::File => "file",
            Self::Voice => "voice",
        }
    }
}

/// Optional parameters for sending a text message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct SendOptions {
    /// Reply target message ID.
    pub reply_to: Option<MessageId>,
    /// Forum topic ID.
    pub topic: Option<TopicId>,
    /// Send without notification sound.
    pub silent: bool,
    /// Scheduled Unix timestamp.
    pub schedule: Option<i64>,
    /// Markup formatting mode.
    pub format: Format,
    /// Explicit custom emoji spans.
    pub custom_emoji: Vec<CustomEmoji>,
    /// Explicit formatting entities (mutually exclusive with non-plain `format`).
    pub entities: Vec<TextEntity>,
}

/// Optional parameters for sending media.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct SendMediaOptions {
    /// Caption text.
    pub caption: String,
    /// Upload mode (`Auto`, `File`, `Voice`).
    pub kind: MediaKind,
    /// Caption formatting mode.
    pub format: Format,
    /// Reply target message ID.
    pub reply_to: Option<MessageId>,
    /// Forum topic ID.
    pub topic: Option<TopicId>,
    /// Silent send flag.
    pub silent: bool,
    /// Scheduled Unix timestamp.
    pub schedule: Option<i64>,
    /// Spoiler overlay flag.
    pub spoiler: bool,
    /// Voice/audio duration in seconds.
    pub duration: i64,
    /// Explicit caption entities.
    pub entities: Vec<TextEntity>,
}

/// Optional parameters for replacing message media.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct EditMediaOptions {
    /// Replacement caption text.
    pub caption: String,
    /// Upload mode (`Auto` or `File`).
    pub kind: MediaKind,
    /// Caption formatting mode.
    pub format: Format,
    /// Spoiler flag.
    pub spoiler: bool,
    /// Explicit caption entities.
    pub entities: Vec<TextEntity>,
}

/// Parameters for creating a Telegram poll.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "options struct constructed with Default"
)]
pub struct PollOptions {
    /// Anonymous voting (defaults to `true` via [`PollOptions::anonymous_default`]).
    pub anonymous: bool,
    /// Allow selecting multiple answers.
    pub multiple: bool,
    /// Quiz mode (requires `correct`).
    pub quiz: bool,
    /// Zero-based index of the correct answer for quiz polls.
    pub correct: Option<i64>,
    /// Quiz explanation text.
    pub explanation: String,
    /// Auto-close period in seconds (`5..=600`).
    pub close_period: i64,
    /// Reply target message ID.
    pub reply_to: Option<MessageId>,
    /// Forum topic ID.
    pub topic: Option<TopicId>,
    /// Silent send flag.
    pub silent: bool,
}

impl PollOptions {
    /// Returns standard anonymous poll options.
    #[must_use]
    pub fn anonymous_default() -> Self {
        Self {
            anonymous: true,
            ..Self::default()
        }
    }
}

fn push_entities(entries: &mut Vec<(String, Value)>, entities: &[TextEntity]) -> Result<()> {
    if !entities.is_empty() {
        entries.push(("entities".to_string(), cbor::to_value(entities)?));
    }
    Ok(())
}

fn push_format(entries: &mut Vec<(String, Value)>, format: Format) {
    if let Some(name) = format.as_wire() {
        entries.push(("format".to_string(), Value::from(name)));
    }
}

/// Messages namespace (`messages.*`).
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct MessagesApi;

impl MessagesApi {
    /// Sends a plain text message synchronously.
    pub fn send(&self, chat: ChatId, text: &str) -> Result<Sent> {
        self.send_with(chat, text, &SendOptions::default())
    }

    /// Sends a text message synchronously with full options.
    pub fn send_with(&self, chat: ChatId, text: &str, options: &SendOptions) -> Result<Sent> {
        let args = build_send_args(chat, text, options)?;
        host::call_typed("messages.send", Some(args))
    }

    /// Sends a text message asynchronously (useful when awaiting server IDs with `messages.ids`).
    pub fn send_async(&self, chat: ChatId, text: &str, options: &SendOptions) -> HostFuture<Sent> {
        match build_send_args(chat, text, options) {
            Ok(args) => HostFuture::start("messages.send", Some(args)),
            Err(err) => HostFuture::failed(err),
        }
    }

    /// Sends a media file synchronously.
    pub fn send_media(
        &self,
        chat: ChatId,
        data: Vec<u8>,
        name: &str,
        options: &SendMediaOptions,
    ) -> Result<Sent> {
        let args = build_send_media_args(chat, data, name, options)?;
        host::call_typed("messages.send_media", Some(args))
    }

    /// Sends a media file asynchronously.
    pub fn send_media_async(
        &self,
        chat: ChatId,
        data: Vec<u8>,
        name: &str,
        options: &SendMediaOptions,
    ) -> HostFuture<Sent> {
        match build_send_media_args(chat, data, name, options) {
            Ok(args) => HostFuture::start("messages.send_media", Some(args)),
            Err(err) => HostFuture::failed(err),
        }
    }

    /// Edits the text of a sent message.
    pub fn edit(
        &self,
        chat: ChatId,
        message: MessageId,
        text: &str,
        format: Format,
        entities: &[TextEntity],
    ) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("id".to_string(), Value::Int(message.0)),
            ("text".to_string(), Value::from(text)),
        ];
        push_entities(&mut entries, entities)?;
        push_format(&mut entries, format);
        host::call_empty("messages.edit", Some(Value::Map(entries)))
    }

    /// Replaces media on a sent message.
    pub fn edit_media(
        &self,
        chat: ChatId,
        message: MessageId,
        data: Vec<u8>,
        name: &str,
        options: &EditMediaOptions,
    ) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("id".to_string(), Value::Int(message.0)),
            ("data".to_string(), Value::Bytes(data)),
            ("name".to_string(), Value::from(name)),
            ("kind".to_string(), Value::from(options.kind.as_wire())),
        ];
        if !options.caption.is_empty() {
            entries.push(("caption".to_string(), Value::from(options.caption.as_str())));
        }
        if options.spoiler {
            entries.push(("spoiler".to_string(), Value::Bool(true)));
        }
        push_entities(&mut entries, &options.entities)?;
        push_format(&mut entries, options.format);
        host::call_empty("messages.edit_media", Some(Value::Map(entries)))
    }

    /// Overrides the local display text of a received message (`None` restores the original).
    pub fn set_display(
        &self,
        chat: ChatId,
        message: MessageId,
        text: Option<&str>,
        format: Format,
        entities: &[TextEntity],
    ) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("id".to_string(), Value::Int(message.0)),
        ];
        if let Some(value) = text {
            entries.push(("text".to_string(), Value::from(value)));
        }
        push_entities(&mut entries, entities)?;
        push_format(&mut entries, format);
        host::call_empty("messages.set_display", Some(Value::Map(entries)))
    }

    /// Deletes one or more messages.
    pub fn delete(&self, chat: ChatId, messages: &[MessageId], everyone: bool) -> Result<()> {
        let ids: Vec<Value> = messages.iter().map(|id| Value::Int(id.0)).collect();
        host::call_empty(
            "messages.delete",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("ids".to_string(), Value::Array(ids)),
                ("everyone".to_string(), Value::Bool(everyone)),
            ])),
        )
    }

    /// Sets a Unicode emoji reaction (or removes your reaction when `emoji` is empty).
    pub fn react(&self, chat: ChatId, message: MessageId, emoji: &str) -> Result<()> {
        host::call_empty(
            "messages.react",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("id".to_string(), Value::Int(message.0)),
                ("emoji".to_string(), Value::from(emoji)),
            ])),
        )
    }

    /// Sets a custom emoji reaction by custom emoji document ID.
    pub fn react_custom(&self, chat: ChatId, message: MessageId, custom_emoji: i64) -> Result<()> {
        host::call_empty(
            "messages.react",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("id".to_string(), Value::Int(message.0)),
                ("custom_emoji".to_string(), Value::Int(custom_emoji)),
            ])),
        )
    }

    /// Lists users who reacted to a message.
    pub fn reactions(
        &self,
        chat: ChatId,
        message: MessageId,
        emoji: Option<&str>,
        custom_emoji: Option<i64>,
        limit: i64,
    ) -> Result<Value> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("id".to_string(), Value::Int(message.0)),
            ("limit".to_string(), Value::Int(limit)),
        ];
        if let Some(custom) = custom_emoji {
            entries.push(("custom_emoji".to_string(), Value::Int(custom)));
        } else if let Some(em) = emoji {
            entries.push(("emoji".to_string(), Value::from(em)));
        }
        host::call("messages.reactions", Some(Value::Map(entries)))
    }

    /// Forwards messages from one chat to another.
    pub fn forward(
        &self,
        from_chat: ChatId,
        messages: &[MessageId],
        to_chat: ChatId,
        silent: bool,
    ) -> Result<()> {
        let ids: Vec<Value> = messages.iter().map(|id| Value::Int(id.0)).collect();
        let mut entries = vec![
            ("from_chat".to_string(), Value::Int(from_chat.0)),
            ("ids".to_string(), Value::Array(ids)),
            ("to_chat".to_string(), Value::Int(to_chat.0)),
        ];
        if silent {
            entries.push(("silent".to_string(), Value::Bool(true)));
        }
        host::call_empty("messages.forward", Some(Value::Map(entries)))
    }

    /// Loads recent message history for `chat`.
    pub fn history(
        &self,
        chat: ChatId,
        limit: i64,
        before: MessageId,
        topic: Option<TopicId>,
        from_user: Option<&str>,
    ) -> Result<Vec<MessageEvent>> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("limit".to_string(), Value::Int(limit)),
            ("before".to_string(), Value::Int(before.0)),
        ];
        if let Some(t) = topic {
            entries.push(("topic".to_string(), Value::Int(t.0)));
        }
        if let Some(from) = from_user {
            entries.push(("from_user".to_string(), Value::from(from)));
        }
        host::call_typed("messages.history", Some(Value::Map(entries)))
    }

    /// Searches a chat on the server.
    pub fn search(&self, chat: ChatId, query: &str, limit: i64) -> Result<Vec<MessageEvent>> {
        host::call_typed(
            "messages.search",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("query".to_string(), Value::from(query)),
                ("limit".to_string(), Value::Int(limit)),
            ])),
        )
    }

    /// Sends a poll to `chat`.
    pub fn send_poll(
        &self,
        chat: ChatId,
        question: &str,
        options: &[&str],
        poll: &PollOptions,
    ) -> Result<()> {
        let opts: Vec<Value> = options.iter().map(|o| Value::from(*o)).collect();
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("question".to_string(), Value::from(question)),
            ("options".to_string(), Value::Array(opts)),
            ("anonymous".to_string(), Value::Bool(poll.anonymous)),
            ("multiple".to_string(), Value::Bool(poll.multiple)),
            ("quiz".to_string(), Value::Bool(poll.quiz)),
        ];
        if let Some(correct) = poll.correct {
            entries.push(("correct".to_string(), Value::Int(correct)));
        }
        if !poll.explanation.is_empty() {
            entries.push((
                "explanation".to_string(),
                Value::from(poll.explanation.as_str()),
            ));
        }
        if poll.close_period > 0 {
            entries.push(("close_period".to_string(), Value::Int(poll.close_period)));
        }
        if let Some(reply_to) = poll.reply_to {
            entries.push(("reply_to".to_string(), Value::Int(reply_to.0)));
        }
        if let Some(topic) = poll.topic {
            entries.push(("topic".to_string(), Value::Int(topic.0)));
        }
        if poll.silent {
            entries.push(("silent".to_string(), Value::Bool(true)));
        }
        host::call_empty("messages.send_poll", Some(Value::Map(entries)))
    }

    /// Fetches a single message by server ID.
    pub fn get(&self, chat: ChatId, message: MessageId) -> Result<MessageEvent> {
        host::call_typed(
            "messages.get",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("id".to_string(), Value::Int(message.0)),
            ])),
        )
    }

    /// Returns the reply chain leading to `message`.
    pub fn reply_chain(
        &self,
        chat: ChatId,
        message: MessageId,
        limit: i64,
    ) -> Result<Vec<MessageEvent>> {
        host::call_typed(
            "messages.reply_chain",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("id".to_string(), Value::Int(message.0)),
                ("limit".to_string(), Value::Int(limit)),
            ])),
        )
    }

    /// Lists pinned messages in `chat`.
    pub fn pinned(&self, chat: ChatId, limit: i64) -> Result<Vec<MessageEvent>> {
        host::call_typed(
            "messages.pinned",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("limit".to_string(), Value::Int(limit)),
            ])),
        )
    }

    /// Lists scheduled messages in `chat`.
    pub fn scheduled(&self, chat: ChatId) -> Result<Vec<MessageEvent>> {
        host::call_typed(
            "messages.scheduled",
            Some(Value::Map(vec![("chat".to_string(), Value::Int(chat.0))])),
        )
    }

    /// Deletes scheduled messages by their IDs.
    pub fn scheduled_delete(&self, chat: ChatId, ids: &[MessageId]) -> Result<()> {
        let encoded: Vec<Value> = ids.iter().map(|id| Value::Int(id.0)).collect();
        host::call_empty(
            "messages.scheduled_delete",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("ids".to_string(), Value::Array(encoded)),
            ])),
        )
    }

    /// Pins a message in `chat`.
    pub fn pin(&self, chat: ChatId, message: MessageId, silent: bool) -> Result<()> {
        let mut entries = vec![
            ("chat".to_string(), Value::Int(chat.0)),
            ("id".to_string(), Value::Int(message.0)),
        ];
        if silent {
            entries.push(("silent".to_string(), Value::Bool(true)));
        }
        host::call_empty("messages.pin", Some(Value::Map(entries)))
    }

    /// Unpins a message in `chat`.
    pub fn unpin(&self, chat: ChatId, message: MessageId) -> Result<()> {
        host::call_empty(
            "messages.unpin",
            Some(Value::Map(vec![
                ("chat".to_string(), Value::Int(chat.0)),
                ("id".to_string(), Value::Int(message.0)),
            ])),
        )
    }

    /// Modifies the outgoing message currently being sent (`message.outgoing` hook only).
    pub fn set_outgoing(&self, edit: &OutgoingEdit) -> Result<()> {
        let mut entries = Vec::new();
        if let Some(ref text) = edit.text {
            entries.push(("text".to_string(), Value::from(text.as_str())));
            push_format(&mut entries, edit.format);
        }
        if let Some(ref entities) = edit.entities {
            entries.push(("entities".to_string(), cbor::to_value(entities)?));
        }
        if let Some(silent) = edit.silent {
            entries.push(("silent".to_string(), Value::Bool(silent)));
        }
        if let Some(schedule) = edit.schedule {
            entries.push(("schedule".to_string(), Value::Int(schedule)));
        }
        if let Some(reply_to) = edit.reply_to {
            entries.push(("reply_to".to_string(), Value::Int(reply_to.0)));
        }
        if let Some(topic) = edit.topic {
            entries.push(("topic".to_string(), Value::Int(topic.0)));
        }
        host::call_empty("messages.set_outgoing", Some(Value::Map(entries)))
    }

    /// Drops the outgoing message currently being sent (`message.outgoing` hook only).
    pub fn drop_outgoing(&self, reason: &str) -> Result<()> {
        let args = if reason.is_empty() {
            None
        } else {
            Some(Value::Map(vec![(
                "reason".to_string(),
                Value::from(reason),
            )]))
        };
        host::call_empty("messages.drop_outgoing", args)
    }

    /// Reads an attached file of an outgoing send (`message.outgoing` hook only).
    pub fn outgoing_file(&self, index: i64, thumbnail: bool) -> Result<MediaData> {
        host::call_typed(
            "messages.outgoing_file",
            Some(Value::Map(vec![
                ("index".to_string(), Value::Int(index)),
                ("thumbnail".to_string(), Value::Bool(thumbnail)),
            ])),
        )
    }

    /// Modifies local display of an incoming message (`message.incoming` hook only).
    pub fn set_incoming(&self, edit: &IncomingEdit) -> Result<()> {
        let mut entries = Vec::new();
        if let Some(ref text) = edit.text {
            entries.push(("text".to_string(), Value::from(text.as_str())));
            push_format(&mut entries, edit.format);
        }
        if let Some(ref entities) = edit.entities {
            entries.push(("entities".to_string(), cbor::to_value(entities)?));
        }
        host::call_empty("messages.set_incoming", Some(Value::Map(entries)))
    }

    /// Hides the incoming message locally (`message.incoming` hook only).
    pub fn hide_incoming(&self, reason: &str) -> Result<()> {
        let args = if reason.is_empty() {
            None
        } else {
            Some(Value::Map(vec![(
                "reason".to_string(),
                Value::from(reason),
            )]))
        };
        host::call_empty("messages.hide_incoming", args)
    }

    /// Suppresses notification and sound for the incoming message (`message.incoming` hook only).
    pub fn silence_incoming(&self) -> Result<()> {
        host::call_empty("messages.silence_incoming", None)
    }
}

fn build_send_args(chat: ChatId, text: &str, options: &SendOptions) -> Result<Value> {
    let mut entries = vec![
        ("chat".to_string(), Value::Int(chat.0)),
        ("text".to_string(), Value::from(text)),
    ];
    if let Some(reply_to) = options.reply_to {
        entries.push(("reply_to".to_string(), Value::Int(reply_to.0)));
    }
    if let Some(topic) = options.topic {
        entries.push(("topic".to_string(), Value::Int(topic.0)));
    }
    if options.silent {
        entries.push(("silent".to_string(), Value::Bool(true)));
    }
    if let Some(schedule) = options.schedule {
        entries.push(("schedule".to_string(), Value::Int(schedule)));
    }
    if !options.custom_emoji.is_empty() {
        entries.push((
            "custom_emoji".to_string(),
            cbor::to_value(&options.custom_emoji)?,
        ));
    }
    push_entities(&mut entries, &options.entities)?;
    push_format(&mut entries, options.format);
    Ok(Value::Map(entries))
}

fn build_send_media_args(
    chat: ChatId,
    data: Vec<u8>,
    name: &str,
    options: &SendMediaOptions,
) -> Result<Value> {
    let mut entries = vec![
        ("chat".to_string(), Value::Int(chat.0)),
        ("data".to_string(), Value::Bytes(data)),
        ("name".to_string(), Value::from(name)),
        ("kind".to_string(), Value::from(options.kind.as_wire())),
    ];
    if !options.caption.is_empty() {
        entries.push(("caption".to_string(), Value::from(options.caption.as_str())));
    }
    if let Some(reply_to) = options.reply_to {
        entries.push(("reply_to".to_string(), Value::Int(reply_to.0)));
    }
    if let Some(topic) = options.topic {
        entries.push(("topic".to_string(), Value::Int(topic.0)));
    }
    if options.silent {
        entries.push(("silent".to_string(), Value::Bool(true)));
    }
    if let Some(schedule) = options.schedule {
        entries.push(("schedule".to_string(), Value::Int(schedule)));
    }
    if options.spoiler {
        entries.push(("spoiler".to_string(), Value::Bool(true)));
    }
    if options.duration > 0 {
        entries.push(("duration".to_string(), Value::Int(options.duration)));
    }
    push_entities(&mut entries, &options.entities)?;
    push_format(&mut entries, options.format);
    Ok(Value::Map(entries))
}
