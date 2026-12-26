# 2. Macros, Events & Lifecycle

The `freshgram` SDK uses procedural macros from `freshgram-macros` to eliminate boilerplate while keeping full compile-time type safety.

---

## The `#[freshgram::plugin]` Attribute

Attach `#[freshgram::plugin]` (or `#[plugin]` when imported) to a single `impl MyPlugin` block. Your plugin struct must implement `Default`:

```rust
#[derive(Default)]
pub struct MyPlugin {
    config: Config,
    started_at: i64,
}

#[freshgram::plugin(settings = config)]
impl MyPlugin {
    // handlers go here
}
```

### Attribute Arguments

| Argument | Description |
|---|---|
| `settings = <field>` | Automatically loads `self.<field>` via `SettingsSchema::load(&ctx)` during `fg_init`, saves changes on `settings.change`, and builds the default settings page on `settings.open` (unless you also define `#[on_settings_open]`). |
| `id = "..."` | Optional override for the plugin ID in `freshgram.contributes`. Normally read from `Cargo.toml`. |
| `name = "..."` | Optional override for the plugin name in `freshgram.contributes`. Normally read from `Cargo.toml`. |

### What `#[freshgram::plugin]` Generates

1. **Global singleton instance** inside WASM linear memory (WASM plugins are single-threaded).
2. **ABI exports**: `fg_alloc`, `fg_free`, `fg_init`, and `fg_on_event`.
3. **Panic hook**: captures Rust panic messages and file/line locations and logs them to the host (`ctx.log`) before unwinding/trapping.
4. **Cooperative async ticket router**: when a `call.result` event arrives from the host, the runtime automatically wakes the matching `HostFuture` and polls spawned tasks to completion.
5. **`freshgram.contributes` WASM custom section**: tells `fgpl_tool build` and freshGram exactly which events, commands, context menus, links, hooks, settings pages, and providers your plugin declares.

---

## Handler Signatures

Every `#[on_*]` method is flexible — include only the parameters you actually need:

- **Receiver**: `&self` or `&mut self` (or no receiver at all for stateless handlers).
- **Context**: optional `&Context` parameter (detected by type name `Context`).
- **Event payload**: optional typed event parameter (e.g. `msg: MessageEvent`, `cmd: CommandEvent`) or raw `Value`.
- **Sync or Async**: either `fn` or `async fn`.
- **Return type**: `()` or `freshgram::Result<()>` (hooks and providers have specialized return types — see [Hooks & Providers](hooks-and-providers.md)).

```rust
// All of these are valid:
#[on_app_blur]
fn on_blur(&mut self) { ... }

#[on_app_focus]
fn on_focus(&mut self, ctx: &Context) -> Result<()> { ... }

#[on_message]
fn on_msg(&mut self, ctx: &Context, msg: MessageEvent) -> Result<()> { ... }

#[on_command("fetch", description = "Fetch data asynchronously")]
async fn fetch_cmd(&self, ctx: &Context, cmd: CommandEvent) -> Result<()> { ... }
```

If a handler returns `Err(err)`, the runtime logs the error cleanly via `ctx.log` without crashing the plugin worker.

---

## Async/Await & Background Tasks

Because WASM is single-threaded, `freshgram` includes a lightweight cooperative executor backed by host `call.result` tickets.

### Awaiting inside an `async fn` handler

```rust
#[on_command("weather", description = "Check weather")]
async fn weather(&self, ctx: &Context, cmd: CommandEvent) -> Result<()> {
    let resp = ctx.net().get_async("https://wttr.in/London?format=3").await?;
    ctx.messages().send(cmd.chat, &resp.text())?;
    Ok(())
}
```

### Spawning from a synchronous handler

`Context` implements `Copy`, so you can capture it into `freshgram::spawn` from any synchronous callback (such as a settings or window button click):

```rust
#[on_settings_change]
fn on_settings_change(&mut self, ctx: &Context, ev: SettingEvent) -> Result<()> {
    if ev.id == "export_json" {
        let payload = self.build_json_bytes(ctx);
        let c = *ctx;
        freshgram::spawn(async move {
            match c.files().save("export.json", payload).await {
                Ok(true) => { let _ = c.ui().toast("Export saved"); }
                Ok(false) => {}
                Err(err) => { let _ = c.ui().toast(&format!("Export failed: {err}")); }
            }
        });
    }
    Ok(())
}
```

> **Note:** An `async fn` handler cannot hold `&mut self` across `.await` points (the macro requires `&self` for `async fn` handlers to prevent aliasing across re-entrant event deliveries). Store shared mutable data in `Storage` / `SQLite`, or mutate state synchronously before calling `freshgram::spawn(...)`.

---

## Complete Handler Attribute Reference

### Lifecycle & Timers

| Attribute | Event Type | Permission | Notes |
|---|---|---|---|
| `#[on_init]` | `InitInfo` | — | Runs once at plugin startup. Good place to ensure SQLite schema and register timers. |
| `#[on_timer]` | `TimerEvent` | `timers` | Fires for every timer registered via `ctx.timers().set(...)`. |
| `#[on_timer("tick")]` | `TimerEvent` | `timers` | Fires only for the timer whose `id == "tick"`. |

### Commands, Menus & Deep Links

| Attribute | Event Type | Permission | Notes |
|---|---|---|---|
| `#[on_command("name", description = "...")]` | `CommandEvent` | `ui.command` | Registers `/name` in the chat composer. `cmd.chat`, `cmd.topic`, `cmd.args`, `cmd.reply_to`. |
| `#[on_menu(id = "...", surface = "...", title = "...", icon = "...", priority = 0)]` | `MenuEvent` | `ui.menu` | Registers a context menu entry. Surfaces: `"message"`, `"chat"`, `"user"`, `"composer"`, `"drawer"`, `"tray"`. Optional `when` filters: `chat_types`, `out`, `has_media`, `has_text`, `forwarded`, `media`. |
| `#[on_link("prefix")]` | `LinkOpenEvent` | `ui.link` | Handles `tg://ayuplugin?id=<plugin>&...` or plugin link clicks matching `prefix`. |

### Messages & Chat Activity

| Attribute | Event Type | Permission | Notes |
|---|---|---|---|
| `#[on_message]` | `MessageEvent` | `messages.read` | New incoming or outgoing message (`msg.out` distinguishes direction). |
| `#[on_message_edit]` | `MessageEvent` | `messages.read` | Existing message edited. |
| `#[on_message_delete]` | `MessageDeleteEvent` | `messages.read_deleted` | Message(s) deleted (`chat`, `ids`). |
| `#[on_pinned]` | `MessageEvent` | `messages.read` | Message pinned in a chat. |
| `#[on_chat_opened]` | `ChatOpenedEvent` | `chats.active` | Active chat or forum topic changed (`chat`, `chat_title`, `chat_type`, `topic`, `topic_title`). |
| `#[on_typing]` | `TypingEvent` | `chats.activity` | Typing / recording / uploading action in a chat. |
| `#[on_read]` | `ReadEvent` | `chats.activity` | Read receipt / inbox/outbox read position updated. |
| `#[on_member]` | `MemberEvent` | `chats.activity` | User joined, left, or changed role in a group/channel. |
| `#[on_title_changed]` | `TitleChangedEvent` | `chats.activity` | Chat title changed. |

### App Activity, Presence, Calls, Stories & Media

| Attribute | Event Type | Permission | Notes |
|---|---|---|---|
| `#[on_app_focus]` | — | `app.activity` | freshGram window gained focus. |
| `#[on_app_blur]` | — | `app.activity` | freshGram window lost focus. |
| `#[on_app_activity]` | `AppActivityEvent` | `app.activity` | Throttled (every ~5s) user input inside freshGram (`kind`: `"key"`, `"mouse"`, `"wheel"`). Only installed in Qt when a running plugin declares this event. |
| `#[on_story]` | `StoryEvent` | `stories.read` | New story published. |
| `#[on_call]` | `CallEvent` | `calls.activity` | Incoming or ended call. |
| `#[on_user_status]` | `UserStatusEvent` | `users.presence` | User online/offline/recently status change. |
| `#[on_media_progress]` | `MediaProgressEvent` | `media.download` | Download progress update for a media transfer. |

### UI Events

| Attribute | Event Type | Permission | Notes |
|---|---|---|---|
| `#[on_settings_open]` | — | `ui.settings_page` | User opened your plugin's settings page. Call `ctx.ui().settings_page(&page)`. |
| `#[on_settings_change]` | `SettingEvent` | `ui.settings_page` | Runs when any setting changes (`settings.change`) **or** a custom button is clicked (`settings.click`). |
| `#[on_setting]` / `#[on_setting("id")]` | `SettingEvent` | `ui.settings_page` | Low-level settings event handler (optional filter by item `id`). |
| `#[on_dialog]` / `#[on_dialog("id")]` | `DialogEvent` | `ui.dialog` | Modal dialog click, change, or close (`dialog.click`, `dialog.change`, `dialog.close`). |
| `#[on_window("win_id")]` / `#[on_window("win_id", item = "id")]` | `WindowEvent` | `ui.dialog` | Named window events (`window.click`, `window.change`, `window.close`). |
| `#[on_long_click(target = "...", id = "...")]` | `SettingEvent` / `DialogEvent` / `WindowEvent` | `ui.settings_page` / `ui.dialog` | Right-click on an item that set `.long_click(true)`. |
| `#[on_badge_click]` | `BadgeClickEvent` | `ui.badges` | Click on a custom badge next to a user's name. |
| `#[on_toast]` / `#[on_toast_close]` | `ToastEvent` | `ui.toast` | Interactive toast action button clicked or toast dismissed. |

### Inter-Plugin Messaging, Hooks & Providers

| Attribute | Event Type | Permission | Notes |
|---|---|---|---|
| `#[on_plugin_message]` | `PluginMessageEvent` | `plugins.message` | Message delivered from another plugin via `ctx.plugins().send(...)`. |
| `#[on_outgoing]` | `OutgoingEvent` | `messages.transform_outgoing` | Returns `OutgoingAction` (`Keep`, `Edit`, `Drop`). See [Hooks & Providers](hooks-and-providers.md). |
| `#[on_incoming]` | `IncomingEvent` | `messages.transform_incoming` | Returns `IncomingAction` (`Keep`, `Edit`, `Hide`, `Silence`). |
| `#[on_translate(...)]` | `TranslateRequest` | `translate.provide` | Async provider returning `Result<Vec<String>>`. |
| `#[on_ai(...)]` | `AiRequest` | `ai.provide` | Async provider returning `Result<String>`. |
| `#[on_transcribe(...)]` | `TranscribeRequest` | `transcribe.provide` | Async provider returning `Result<String>`. |
| `#[on("custom.event")]` | `Value` | depends on event | Raw catch-all matcher (supports `"prefix.*"`). |

---

## Derive Macros

### `#[derive(Settings)]` and `#[derive(SettingOption)]`

Define your plugin's configuration once as a Rust struct. The macro generates `SettingsSchema::load`, `save`, `to_page`, and `apply_event`:

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SettingOption)]
pub enum Mode {
    #[default]
    #[option(id = "fast", label = "Fast")]
    Fast,
    #[option(id = "accurate", label = "Accurate")]
    Accurate,
}

#[derive(Clone, Debug, Default, Settings)]
#[settings(title = "My Settings")]
pub struct Config {
    #[setting(header = "General")]
    #[setting(toggle, label = "Enable feature", default = true)]
    pub enabled: bool,

    #[setting(select, label = "Processing mode")]
    pub mode: Mode,

    #[setting(slider(min = 10, max = 300, step = 10), label = "Timeout (sec)", default = 60)]
    pub timeout_secs: i64,

    #[setting(input, label = "API Key", placeholder = "sk-...", secret)]
    pub api_key: String,

    #[setting(chat, label = "Log destination chat")]
    pub log_chat: i64,
}
```

#### Mixing Automatic Settings with Custom Settings Pages

If you attach `#[plugin(settings = config)]` **and** also define `#[on_settings_open]`:

1. `self.config` is still automatically loaded from `storage.private` during `fg_init`.
2. When the user opens Settings, your `#[on_settings_open]` runs (auto-rendering is skipped so your custom summary cards and buttons are never overwritten).
3. When the user adjusts any slider/toggle/input/select belonging to `Config`, `SettingsSchema::apply_event` updates and persists `self.config` automatically, and then calls your `#[on_settings_change]`.
4. When the user clicks a custom button you added (e.g. `Item::button("open_dashboard", ...)`), `#[on_settings_change]` is **also** invoked so you can handle both config changes and custom actions in one place.

### `#[derive(Storage)]`

Generates strongly-typed `StorageSlot<'ctx, T>` accessors backed by `storage.private`:

```rust
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Metrics {
    messages_seen: u64,
    last_chat_id: i64,
}

#[derive(Storage)]
struct Store {
    #[key("metrics", default)]
    metrics: Metrics,
}

// Usage anywhere you have `&Context`:
let current = Store::metrics(ctx).get()?;
Store::metrics(ctx).update(|m| m.messages_seen += 1)?;
Store::metrics(ctx).delete()?;
```

### `#[derive(Dialog)]`

For simple dialogs or windows with fixed fields, `#[derive(Dialog)]` generates `DialogSchema` with `.to_page()`, `.show_dialog(ctx)`, and `.show_window(ctx, "window_id")`:

```rust
#[derive(Dialog)]
#[dialog(title = "Message Stats", mode = "layer")]
struct StatsWindow {
    #[ui(header = "Summary")]
    #[ui(text)]
    summary: String,

    #[ui(progress, label = "Goal progress")]
    progress: f64,

    #[ui(button(id = "reset", label = "Reset", style = "danger"))]
    _reset: (),
}
```

For rich dynamic dashboards with tabs, dynamic lists, and expandable sections, build a `Page` directly using `freshgram::ui::Item` — covered in the next guide.

---

Previous: **[← 1. Getting Started](getting-started.md)** · Next: **[3. Native Telegram UI & Windows →](ui-and-windows.md)**
