//! Declarative WebAssembly plugin SDK for freshGram.

pub mod api;
pub mod cbor;
pub mod events;
pub mod ui;

mod context;
mod error;
mod executor;
mod host;
mod host_ffi;
mod ids;
mod rt;

pub use cbor::{DecodeError, Value};
pub use context::Context;
pub use error::{Error, ErrorKind, Result};
pub use executor::{HostFuture, spawn};
pub use freshgram_macros::{Dialog, SettingOption, Settings, Storage, plugin};
pub use host::{call, call_async};
pub use ids::{ChannelId, ChatId, FolderId, MessageId, StickerId, TicketId, TopicId, UserId};
pub use ui::{DialogSchema, SettingOption, SettingsSchema};

#[doc(hidden)]
pub mod __private {
    pub use crate::executor::{poll_ready, resolve_ticket};
    pub use crate::host_ffi::{alloc, free};
    pub use crate::rt::{
        HandlerReturn, apply_incoming_action, apply_outgoing_action, dispatch, finish_ai,
        finish_transcribe, finish_translate, install_panic_hook, matches_pattern,
    };
}
