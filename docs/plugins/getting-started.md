# 1. Getting Started

This guide takes you from zero to a working, installed Rust plugin in freshGram.

---

## Prerequisites

1. **Rust toolchain** supporting **Edition 2024** (`rustc` 1.85+ or nightly).
2. **WebAssembly target**:
   ```bash
   rustup target add wasm32-unknown-unknown
   ```
3. **`fgpl_tool` CLI** (built once from the freshGram repository):
   ```bash
   cargo build --release --manifest-path Telegram/plugins_host/Cargo.toml -p fgpl-tool
   ```
   The resulting binary is at:
   - Linux / macOS: `Telegram/plugins_host/target/release/fgpl_tool`
   - Windows: `Telegram\plugins_host\target\release\fgpl_tool.exe`

   For convenience during development, add it to your `PATH` or alias it as `fgpl_tool`.

---

## Project Layout

A freshGram Rust plugin is a normal Cargo `cdylib` crate:

```text
my_plugin/
├── Cargo.toml
└── src/
    └── lib.rs
```

No `manifest.json` file is required when using `fgpl_tool build` — the manifest is generated automatically from `Cargo.toml` metadata plus the `freshgram.contributes` custom section embedded by `#[freshgram::plugin]`.

---

## Configuring `Cargo.toml`

Every plugin crate declares `crate-type = ["cdylib"]`, depends on `freshgram` (and `serde` if you store custom structs), and places its plugin metadata under `[package.metadata.freshgram]`.

```toml
[package]
name = "my_plugin"
version = "1.0.0"
edition = "2024"
description = "Greets a chat and keeps track of how many greetings were sent."
authors = ["Jane Doe"]
publish = false

[lib]
crate-type = ["cdylib"]

[dependencies]
freshgram = { path = "../../crates/freshgram" }
serde = { version = "1", features = ["derive"] }

[package.metadata.freshgram]
id = "com.example.myplugin"
name = "My Plugin"
freshgram = ">=7.0.0 <8.0.0"
api = 9
memory_mb = 64
storage_mb = 10

[package.metadata.freshgram.permissions.required]
"ui.command" = "Adds the /greet slash command."
"messages.send" = "Posts the greeting reply in the current chat."
"storage.private" = "Remembers your settings and greeting counter."
"ui.settings_page" = "Displays the plugin settings screen."

[package.metadata.freshgram.permissions.optional]
"ui.toast" = "Shows a short confirmation banner after sending."
```

### Metadata Fields Explained

| Field | Required | Description |
|---|---|---|
| `id` | Yes | Globally unique reverse-DNS identifier (`a-z`, `0-9`, `.`, `-`, `_`, at least two segments, max 128 chars). **Must not contain `"freshgram"`** unless signed with the official publisher key (`ReservedName`). |
| `name` | Yes | Human-readable display name shown in Settings, install prompts, and window headers. |
| `freshgram` | Yes | Semver range of compatible freshGram versions (e.g. `">=7.0.0 <8.0.0"`). |
| `api` | No | Target plugin host API level (default `9`). |
| `memory_mb` | No | Upper limit on WASM linear memory in MiB (default `64`). |
| `storage_mb` | No | Quota for private KV + SQLite storage in MiB (default `10`). |
| `permissions.required` | No | Map of `"permission.id" = "User-facing reason"`. All required permissions must be granted for the plugin to run. |
| `permissions.optional` | No | Map of `"permission.id" = "User-facing reason"`. Users can leave optional permissions disabled; your code should handle `ErrorKind::Denied` gracefully. |

> **Common mistake:** Do **not** write `[package.metadata.freshgram.permissions]` directly. Permissions must always be nested under `.permissions.required` or `.permissions.optional`. Putting them directly under `.permissions` produces a package with zero declared permissions.

> **Reserved names:** Do not use `"freshgram"` in `id` or `authors` for third-party plugins. The installer rejects unsigned packages that impersonate official plugins.

---

## Writing Your First Plugin (`src/lib.rs`)

Below is a complete, idiomatic plugin with typed settings, persistent storage, a slash command, and toast notifications:

```rust
use freshgram::api::SendOptions;
use freshgram::events::{CommandEvent, Format, InitInfo};
use freshgram::{Context, Result, SettingOption, Settings, Storage, plugin};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, SettingOption)]
pub enum Tone {
    #[default]
    #[option(id = "friendly", label = "Friendly")]
    Friendly,
    #[option(id = "formal", label = "Formal")]
    Formal,
}

#[derive(Clone, Debug, Default, Settings)]
#[settings(title = "My Plugin")]
pub struct Config {
    #[setting(header = "Greeting")]
    #[setting(select, label = "Tone")]
    pub tone: Tone,

    #[setting(input, label = "Greeting text", placeholder = "Hello!", default = "Hello!")]
    pub greeting: String,

    #[setting(toggle, label = "Show confirmation toast", default = true)]
    pub notify: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Counters {
    pub sent: u64,
}

#[derive(Storage)]
pub struct Store {
    #[key("counters", default)]
    pub counters: Counters,
}

#[derive(Default)]
pub struct MyPlugin {
    config: Config,
}

#[plugin(settings = config)]
impl MyPlugin {
    #[on_init]
    fn init(&mut self, ctx: &Context, info: InitInfo) -> Result<()> {
        ctx.log(&format!("my_plugin started on API level {}", info.api))
    }

    #[on_command("greet", description = "Send a configured greeting to the current chat")]
    async fn greet(&self, ctx: &Context, cmd: CommandEvent) -> Result<()> {
        let updated = Store::counters(ctx).update(|c| c.sent += 1)?;

        let prefix = match self.config.tone {
            Tone::Friendly => "👋",
            Tone::Formal => "Good day.",
        };
        let target = if cmd.args.trim().is_empty() {
            String::new()
        } else {
            format!(" {}", cmd.args.trim())
        };
        let text = format!(
            "{prefix} **{}**{target} _(greeting #{})_",
            self.config.greeting, updated.sent
        );

        let options = SendOptions {
            format: Format::Markdown,
            ..SendOptions::default()
        };
        ctx.messages().send_async(cmd.chat, &text, &options).await?;

        if self.config.notify {
            // Optional permission: ignore Denied if the user unchecked ui.toast.
            let _ = ctx.ui().toast(&format!("Sent greeting #{}", updated.sent));
        }
        Ok(())
    }
}
```

### Recommended Lint Profile

All SDK examples follow Google's Rust style rules so panics and unwraps cannot slip into WASM plugins. You can add the same `[lints]` block to your `Cargo.toml`:

```toml
[lints.rust]
unstable_features = "deny"

[lints.clippy]
ref_option = "deny"
unwrap_used = "deny"
wildcard_imports = "deny"
needless_for_each = "deny"
undocumented_unsafe_blocks = "deny"
```

---

## Building and Verifying the `.fgpl` Package

Run `fgpl_tool build` pointing to your crate directory and the output `.fgpl` path:

```bash
fgpl_tool build path/to/my_plugin my_plugin.fgpl
```

Under the hood, `fgpl_tool build`:

1. Invokes `cargo build --release --target wasm32-unknown-unknown`.
2. Scans the compiled `.wasm` binary to verify that all imports are on the strict host ABI allowlist and extracts the `freshgram.contributes` custom section.
3. Merges `Cargo.toml` metadata with `freshgram.contributes` into a validated `manifest.json`.
4. Packs the `.wasm` and `manifest.json` into a ZIP-based `.fgpl` archive with per-file SHA-256 digests.
5. Runs full verification automatically and prints the human-readable manifest summary:

```text
wrote my_plugin.fgpl (54210 bytes)
com.example.myplugin 1.0.0 (My Plugin)
runtime:   wasm
works with freshGram >=7.0.0 <8.0.0
signature: none (unverified publisher)
permission: messages.send (required) - Posts the greeting reply in the current chat.
permission: storage.private (required) - Remembers your settings and greeting counter.
permission: ui.command (required) - Adds the /greet slash command.
permission: ui.settings_page (required) - Displays the plugin settings screen.
permission: ui.toast (optional) - Shows a short confirmation banner after sending.
risk:      Can send messages in your name.
files:     1
```

You can inspect any existing package at any time with:

```bash
fgpl_tool verify my_plugin.fgpl
```

---

## Installing, Updating, and Rolling Back in freshGram

1. Open freshGram and navigate to **Settings → freshGram → Plugins**.
2. Enable **Plugins** and install the plugin runtime under **Plugin Components** if prompted.
3. Click **+ Add Plugin** and choose `my_plugin.fgpl`.
   > **Linux tip:** Do not double-click `.fgpl` in your desktop file manager — because `.fgpl` is a ZIP container, your desktop environment will open it in an archive manager (like File Roller). Always install via **+ Add Plugin** inside freshGram.
4. Review the requested permissions and risk summary, optionally restrict the plugin to specific chats, and confirm.
5. Open any chat and type `/greet` (or `/greet Alice`).

### Updating an Installed Plugin

To ship an update without losing user data (`storage.private` and `plugin.sqlite` are preserved across upgrades):

1. Bump `version` in `Cargo.toml` (e.g. `1.0.0` → `1.1.0`).
2. Rebuild with `fgpl_tool build`.
3. Install the new `.fgpl` via **+ Add Plugin**. freshGram detects the upgrade, prompts for any newly added permissions, and keeps the previous version available for 1-click rollback.

---

Next: **[2. Macros, Events & Lifecycle →](macros-and-lifecycle.md)**
