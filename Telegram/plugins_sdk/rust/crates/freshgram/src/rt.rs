use crate::cbor::Value;
use crate::context::Context;
use crate::error::Result;
use crate::events::{Format, IncomingAction, OutgoingAction};
use crate::ids::TicketId;
use crate::{host, host_ffi};
use std::sync::Once;

/// Return value conversion for plugin event handlers.
pub trait HandlerReturn {
    /// Converts the handler return value into the host ABI integer status code.
    fn into_status(self) -> i32;
}

impl HandlerReturn for () {
    fn into_status(self) -> i32 {
        0
    }
}

impl HandlerReturn for i32 {
    fn into_status(self) -> i32 {
        self
    }
}

impl HandlerReturn for Result<()> {
    fn into_status(self) -> i32 {
        match self {
            Ok(()) => 0,
            Err(err) => {
                let _ = log_raw(&format!("handler error: {err}"));
                -1
            }
        }
    }
}

impl HandlerReturn for Result<i32> {
    fn into_status(self) -> i32 {
        match self {
            Ok(code) => code,
            Err(err) => {
                let _ = log_raw(&format!("handler error: {err}"));
                -1
            }
        }
    }
}

fn log_raw(text: &str) -> Result<()> {
    host::call_empty(
        "log",
        Some(Value::Map(vec![("text".to_string(), Value::from(text))])),
    )
}

/// Decodes a CBOR payload from guest memory and dispatches it to `handler`.
pub fn dispatch(pointer: u32, size: u32, handler: fn(&Value) -> i32) -> i32 {
    let bytes = host_ffi::copy_guest_bytes(pointer, size);
    match Value::decode(&bytes) {
        Ok(value) => handler(&value),
        Err(_) => -1,
    }
}

/// Installs a one-time panic hook forwarding panic messages to the host log.
pub fn install_panic_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let _ = log_raw(&format!("panic: {info}"));
        }));
    });
}

/// Matches an event name against an exact name, trailing `*`, or leading `*` wildcard.
#[must_use]
pub fn matches_pattern(pattern: &str, name: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        name.starts_with(prefix)
    } else if let Some(suffix) = pattern.strip_prefix('*') {
        name.ends_with(suffix)
    } else {
        pattern == name
    }
}

/// Applies the result of an `#[on_outgoing]` handler via host calls.
#[must_use]
pub fn apply_outgoing_action(ctx: &Context, action: OutgoingAction) -> i32 {
    let res = match action {
        OutgoingAction::Keep => Ok(()),
        OutgoingAction::Drop { reason } => ctx.messages().drop_outgoing(&reason),
        OutgoingAction::Modify(edit) => ctx.messages().set_outgoing(&edit),
    };
    res.into_status()
}

/// Applies the result of an `#[on_incoming]` handler via host calls.
#[must_use]
pub fn apply_incoming_action(ctx: &Context, action: IncomingAction) -> i32 {
    let res = match action {
        IncomingAction::Keep => Ok(()),
        IncomingAction::Hide { reason } => ctx.messages().hide_incoming(&reason),
        IncomingAction::Silence => ctx.messages().silence_incoming(),
        IncomingAction::Modify(edit) => ctx.messages().set_incoming(&edit),
    };
    res.into_status()
}

/// Sends a translation provider response or error back to the host.
pub fn finish_translate(ticket: TicketId, result: Result<Vec<String>>, markdown: bool) {
    let ctx = Context::new();
    let format = if markdown {
        Format::Markdown
    } else {
        Format::Plain
    };
    let _ = match result {
        Ok(items) => ctx.translate_reply(ticket, &items, format),
        Err(err) => ctx.translate_error(ticket, &err.to_string()),
    };
}

/// Sends an AI provider response or error back to the host.
pub fn finish_ai(ticket: TicketId, result: Result<String>, markdown: bool) {
    let ctx = Context::new();
    let format = if markdown {
        Format::Markdown
    } else {
        Format::Plain
    };
    let _ = match result {
        Ok(text) => ctx.ai_reply(ticket, &text, format),
        Err(err) => ctx.ai_error(ticket, &err.to_string()),
    };
}

/// Sends a transcriber response or error back to the host.
pub fn finish_transcribe(ticket: TicketId, result: Result<String>) {
    let ctx = Context::new();
    let _ = match result {
        Ok(text) => ctx.transcribe_reply(ticket, &text),
        Err(err) => ctx.transcribe_error(ticket, &err.to_string()),
    };
}
