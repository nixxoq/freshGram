# 8. CLI (`fgpl_tool`), Testing & Troubleshooting

`fgpl_tool` is the all-in-one developer CLI for building, signing, inspecting, and sandbox-testing freshGram plugins and runtime bundles.

---

## Complete `fgpl_tool` Command Reference

```text
fgpl_tool keygen <name>
fgpl_tool build <rust-crate-dir> <output.fgpl> [--key <name>.key] [--emit-manifest <path>]
fgpl_tool pack <directory> <output.fgpl> [--key <name>.key]
fgpl_tool verify <package.fgpl>
fgpl_tool run <directory|package.fgpl> [--script <file>] [--runtime <dir>] [--no-sandbox]
              [--state <dir>] [--folder <dir>] [--grant a,b] [--deny a,b] [--app X.Y.Z]
fgpl_tool sign-runtime <index.json> <name>.key <output.json>
fgpl_tool hash <file>
fgpl_tool pack-runtime <directory> <output.zip>
```

### `fgpl_tool build`

Compiles a Rust plugin crate for `wasm32-unknown-unknown --release`, inspects `freshgram.contributes`, merges `[package.metadata.freshgram]`, generates `manifest.json`, packs `.fgpl`, and runs verification:

```bash
# Unsigned development build
fgpl_tool build Telegram/plugins_sdk/rust/examples/screen_time screen_time.fgpl

# Signed release build + dump generated manifest.json for inspection
fgpl_tool build path/to/my_plugin my_plugin.fgpl \
  --key publisher.key \
  --emit-manifest /tmp/manifest.json
```

### `fgpl_tool keygen` & Signing

Generate an Ed25519 publisher keypair:

```bash
fgpl_tool keygen publisher
# private key: publisher.key (keep secret — never commit to Git)
# public key:  <base64>
# fingerprint: <16-hex-char publisher fingerprint>
```

Pass `--key publisher.key` to `fgpl_tool build` or `fgpl_tool pack`. freshGram displays the verified publisher fingerprint on install and ensures updates come from the same publisher key.

### `fgpl_tool verify`

Checks archive integrity, SHA-256 file hashes, WASM import allowlist, manifest schema, reserved names, permissions, risk warnings, and Ed25519 signature (if present):

```bash
fgpl_tool verify screen_time.fgpl
```

### `fgpl_tool run`

Runs your plugin inside the real `fgpl_plugin_host` sandbox against a mock Telegram environment and an optional JSON script of events:

```bash
fgpl_tool run my_plugin.fgpl \
  --runtime Telegram/plugins_host/target/debug \
  --grant ui.command,messages.send,storage.private \
  --script tests/events.json
```

Useful flags:
- `--grant a,b,c` — grant specific permissions (default grants all required permissions).
- `--deny a,b` — explicitly deny optional permissions to test degraded behavior.
- `--state <dir>` — persist KV and SQLite state across runs.
- `--folder <dir>` — bind a local test folder for `fs.folder` plugins.
- `--app 7.6.0` — simulate a specific freshGram app version.

---

## Automated Rust Testing

### 1. Fast Unit Tests in Your Plugin Crate

Keep pure domain logic (formatting, date math, parsers, query builders) in normal Rust functions so `cargo test` runs them natively in milliseconds without needing WASM:

```bash
cargo test --manifest-path Telegram/plugins_sdk/rust/Cargo.toml --workspace
cargo clippy --manifest-path Telegram/plugins_sdk/rust/Cargo.toml --workspace --all-targets -- -D warnings
```

### 2. Full Sandboxed Integration & Leak Tests

The repository includes an end-to-end sandbox, leak, and crash-isolation test suite at [`Telegram/plugins_host/crates/fgpl-core/tests/soak_and_safety.rs`](../../Telegram/plugins_host/crates/fgpl-core/tests/soak_and_safety.rs) that builds real `.fgpl` packages, launches `fgpl_plugin_host` under Linux Landlock + seccomp, verifies:

- `screen_time`: active vs idle/AFK splitting, blur pause, sleep-jump rejection, `settings.click("open_dashboard")`, tab/filter/expand UI updates, and `/screentime share`.
- `diagnostics`: all 10 subsystem probes, timer firing, `!diaghook` outgoing rewrite, and crash recovery after `/diag trap`, `/diag spin`, and `/diag alloc`.
- Soak & leak check: 2,000 events + 15 reload cycles checking parent RSS, host RSS, and open file descriptors.

Run it with:

```bash
cargo test --manifest-path Telegram/plugins_host/Cargo.toml --workspace -- --test-threads=1
```

---

## Troubleshooting Common Issues

| Symptom | Cause & Fix |
|---|---|
| **`fgpl_tool verify` shows zero permissions** | Permissions were placed directly under `[package.metadata.freshgram.permissions]` instead of `.permissions.required` and `.permissions.optional`. |
| **Installer rejects with `ReservedName`** | Your plugin `id` or `authors` contains `"freshgram"`. Use your own reverse-DNS ID (e.g. `com.yourname.myplugin`) unless signing with the official key. |
| **Double-clicking `.fgpl` opens File Roller / archive manager on Linux** | `.fgpl` is a ZIP archive. Install it inside freshGram via **Settings → freshGram → Plugins → + Add Plugin**. |
| **`Item::list` shows no chat avatars (`peer:<id>`)** | Add `"chat.info"` or `"chats.list"` to your plugin's permissions (and make sure Streamer Mode is disabled). |
| **Optional feature fails with `ErrorKind::Denied`** | Users can uncheck optional permissions during installation. Ignore or softly handle `ErrorKind::Denied` for optional calls (e.g. `let _ = ctx.ui().toast(...);`). |
| **`ctx.sql().run(...)` returns `Denied`** | SQLite `ATTACH`, `DETACH`, `PRAGMA`, and `LOAD_EXTENSION` are blocked by the host SQLite authorizer. |
| **`net.fetch` returns `Denied` for `127.0.0.1` or `192.168.x.x`** | SSRF protection blocks loopback and private LANs unless `net.local` is explicitly declared and granted. |
| **Plugin stops after a few seconds of heavy work** | Wasmtime epoch/fuel limit or `memory_mb` cap was hit. Check the plugin's log viewer in **Settings → Plugins → \<Your Plugin\> → Logs**, move bulk work to SQLite aggregations, or raise `memory_mb` if genuinely needed. |
| **Upgrading `.fgpl` says already installed** | Bump `version` in `Cargo.toml` (e.g. `1.0.0` → `1.0.1`) before rebuilding. Upgrading preserves all `storage.private` and `plugin.sqlite` data automatically. |

---

Previous: **[← 7. Permissions, Networking & Security](networking-and-security.md)** · Back to **[Documentation Home](README.md)**
