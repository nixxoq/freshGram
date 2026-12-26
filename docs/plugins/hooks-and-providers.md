# 5. Hooks & Custom Providers

Beyond passive event listeners and slash commands, freshGram lets plugins plug directly into Telegram's send/receive pipeline and replace or extend built-in Translation, AI, and Voice Transcription engines.

---

## Message Hooks

### Outgoing Message Hook (`#[on_outgoing]`)

**Required permission**: `messages.transform_outgoing` (High danger).

Runs synchronously right before freshGram sends a message authored by the user. Return an `OutgoingAction` to keep, rewrite, or cancel the message:

```rust
use freshgram::events::{Format, OutgoingAction, OutgoingEdit, OutgoingEvent};
use freshgram::{Context, Result};

#[on_outgoing(priority = 10)]
fn transform_outgoing(&self, _ctx: &Context, ev: OutgoingEvent) -> Result<OutgoingAction> {
    if let Some(rest) = ev.text.strip_prefix("!shout ") {
        return Ok(OutgoingAction::Edit(OutgoingEdit {
            text: Some(rest.to_uppercase()),
            format: Some(Format::Plain),
            ..OutgoingEdit::default()
        }));
    }
    if ev.text.contains("SECRET_TOKEN_") {
        return Ok(OutgoingAction::Drop {
            reason: "Blocked accidental secret leak".to_string(),
        });
    }
    Ok(OutgoingAction::Keep)
}
```

#### `OutgoingEvent` Fields
- `chat: ChatId`, `topic: TopicId`, `reply_to: MessageId`
- `text: String`, `entities: Vec<TextEntity>`
- `silent: bool`, `schedule: i64`
- `files: Vec<OutgoingFileInfo>` (use `ctx.messages().outgoing_file(index, thumbnail)` with `media.read_outgoing` to inspect attached media bytes)

#### `OutgoingAction` Variants
- `OutgoingAction::Keep` — send untouched.
- `OutgoingAction::Edit(OutgoingEdit)` — modify `text`, `format`, `entities`, `reply_to`, `silent`, or `schedule`.
- `OutgoingAction::Drop { reason }` — cancel sending and show `reason` to the user.

### Incoming Message Hook (`#[on_incoming]`)

**Required permission**: `messages.transform_incoming` (High danger).

Runs when a new incoming message arrives, before it is displayed or triggers a desktop notification:

```rust
use freshgram::events::{IncomingAction, IncomingEdit, IncomingEvent};
use freshgram::{Context, Result};

#[on_incoming(priority = 0)]
fn filter_incoming(&self, _ctx: &Context, ev: IncomingEvent) -> Result<IncomingAction> {
    if ev.text.contains("crypto giveaway") {
        return Ok(IncomingAction::Hide {
            reason: "Spam filter".to_string(),
        });
    }
    if ev.text.contains("[bot-log]") {
        return Ok(IncomingAction::Silence);
    }
    if let Some(clean) = ev.text.strip_prefix("FWD: ") {
        return Ok(IncomingAction::Edit(IncomingEdit {
            text: Some(clean.to_string()),
            ..IncomingEdit::default()
        }));
    }
    Ok(IncomingAction::Keep)
}
```

#### `IncomingAction` Variants
- `IncomingAction::Keep` — show and notify normally.
- `IncomingAction::Edit(IncomingEdit)` — rewrite displayed text/entities locally.
- `IncomingAction::Hide { reason }` — hide the message in the UI.
- `IncomingAction::Silence` — display the message normally, but suppress its notification sound/popup.

### Hook Priority & Safety Guarantees
- Hooks run in ascending `priority` order (default `0`).
- Hooks **never** run on Secret Chats or Telegram's Service Chat (`777000`).
- If a hook traps or exceeds its CPU timeout, the host reaps the worker and falls back safely so the user's message pipeline is never stuck.

---

## Custom Providers (Translation, AI, Transcription)

Providers appear directly in freshGram's settings pickers (e.g. **Settings → Language → Translation Provider**, **AI Provider**, **Transcription Provider**). The macro automatically handles request decoding, ticket correlation, `Ok` replies, and `Err` error reporting!

### 1. Translation Provider (`#[on_translate]`)

**Required permission**: `translate.provide`

```rust
use freshgram::events::TranslateRequest;
use freshgram::{Context, Result};

#[derive(Default)]
struct MyTranslator;

#[freshgram::plugin]
impl MyTranslator {
    #[on_translate(
        name = "My Translator",
        languages = ["en", "ru", "de", "es"],
        max_chars = 4096,
        markdown = false
    )]
    async fn translate(&self, ctx: &Context, req: TranslateRequest) -> Result<Vec<String>> {
        // req.items: Vec<String> — batch of texts to translate
        // req.to: String         — target ISO language code (e.g. "en", "ru")
        // req.from: String       — optional source ISO language code (empty = auto)
        let mut results = Vec::with_capacity(req.items.len());
        for text in req.items {
            // Call ctx.net().fetch_async(...) or run local logic here
            results.push(format!("[{}] {text}", req.to));
        }
        Ok(results)
    }
}
```

> Return **the exact same number of strings** as `req.items.len()`, in the same order. If you return `Err(err)`, the macro automatically forwards the error to freshGram via `ctx.translate_error(req.ticket, &err.to_string())`.

### 2. AI Provider (`#[on_ai]`)

**Required permission**: `ai.provide`

```rust
use freshgram::events::AiRequest;
use freshgram::{Context, Result};

#[on_ai(name = "My Local LLM", max_chars = 16000, markdown = true)]
async fn complete(&self, ctx: &Context, req: AiRequest) -> Result<String> {
    // req.prompt: String
    // req.system: String
    // req.messages: Vec<AiMessage> (conversation history)
    let resp = ctx.net().post_async("https://api.example.com/v1/chat", build_body(&req)).await?;
    Ok(extract_reply(&resp.text()))
}
```

Setting `markdown = true` tells the macro to send the response with `Format::Markdown` so freshGram renders bold, code blocks, and lists natively.

### 3. Voice Transcription Provider (`#[on_transcribe]`)

**Required permission**: `transcribe.provide`

```rust
use freshgram::events::TranscribeRequest;
use freshgram::{Context, Result};

#[on_transcribe(name = "Whisper API", max_seconds = 300)]
async fn transcribe(&self, ctx: &Context, req: TranscribeRequest) -> Result<String> {
    // req.audio: Vec<u8>   — encoded audio payload (OGG/Opus)
    // req.mime: String     — MIME type (e.g. "audio/ogg")
    // req.language: String — optional language hint
    // req.duration: i64    — duration in seconds
    let resp = ctx.net().post_async("https://api.example.com/transcribe", req.audio).await?;
    Ok(resp.text())
}
```

---

Previous: **[← 4. Storage & Local SQLite](storage-and-sqlite.md)** · Next: **[6. Host API Reference →](api-reference.md)**
