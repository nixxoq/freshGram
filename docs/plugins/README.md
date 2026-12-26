# freshGram Plugin Developer Documentation

Welcome to the official developer documentation for building **freshGram** plugins with the pure-Rust WebAssembly SDK (`freshgram`).

freshGram plugins are compiled to `wasm32-unknown-unknown` WebAssembly modules and packaged into `.fgpl` archives. You write ordinary, idiomatic Rust using declarative attributes (`#[freshgram::plugin]`, `#[on_command]`, `#[on_message]`, `#[derive(Settings)]`, `#[derive(Storage)]`, `#[derive(Dialog)]`) — **no C++ toolchain, no handwritten FFI shims, and no manual `manifest.json` authoring required**.

---

## Documentation Map

| Guide | What you will learn |
|---|---|
| **[1. Getting Started](getting-started.md)** | Prerequisites, workspace setup, `Cargo.toml` metadata, building your first plugin end-to-end, verifying `.fgpl` packages, installing, updating, and rolling back inside freshGram. |
| **[2. Macros, Events & Lifecycle](macros-and-lifecycle.md)** | `#[freshgram::plugin]`, handler signatures, `async`/`await` & `spawn`, panic handling, all `#[on_*]` attributes, and derive macros (`Settings`, `SettingOption`, `Storage`, `Dialog`). |
| **[3. Native Telegram UI & Windows](ui-and-windows.md)** | Settings pages, modal dialogs, standalone windows & layers, every `Item` builder (`tabs`, `card_titled`, `row`/`column`, `progress`, `select`, `list` with real `peer:<id>` avatars), full icon catalog, and layout best practices. |
| **[4. Storage & Local SQLite](storage-and-sqlite.md)** | Private key-value storage (`storage.private`), typed `#[derive(Storage)]` slots, private SQLite (`storage.sql`), schema migrations, batching, authorizer restrictions, quotas, and retention pruning. |
| **[5. Hooks & Custom Providers](hooks-and-providers.md)** | Intercepting, rewriting, or cancelling outgoing & incoming messages (`#[on_outgoing]`, `#[on_incoming]`), and building custom Translation, AI, and Voice Transcription providers. |
| **[6. Host API Reference](api-reference.md)** | Complete reference for `Context`, error handling (`ErrorKind`), strongly-typed IDs, and all 26 host API namespaces with exact Rust method signatures and return types. |
| **[7. Permissions, Networking & Security](networking-and-security.md)** | Complete permission table (60 permissions with danger levels & risk notes), chat scoping, Service/Secret chat isolation, SSRF protection, TCP/UDP/WebSocket sockets, and the OS sandbox architecture. |
| **[8. CLI (`fgpl_tool`), Testing & Troubleshooting](cli-and-testing.md)** | Every `fgpl_tool` command (`build`, `pack`, `verify`, `run`, `keygen`, `sign-runtime`, `pack-runtime`, `hash`), scripted sandbox testing, Ed25519 package signing, and diagnosing common issues. |

---

## How freshGram Plugins Work

```text
┌──────────────────────────────────────────────────────────────────────┐
│  freshGram Desktop App (C++ / Qt6 + Rust fgpl-core broker)           │
│                                                                      │
│   Telegram UI / MTProto / DataProvider / Network Transport           │
│                            ▲  ▼                                      │
│                  CBOR IPC over OS socketpair                         │
│                            ▲  ▼                                      │
├──────────────────────────────────────────────────────────────────────┤
│  Isolated Worker Process: fgpl_plugin_host (sealed memfd executable) │
│   • Linux:   Landlock + seccomp-bpf + rlimits + PR_SET_DUMPABLE=0    │
│   • Windows: AppContainer + Job Object                               │
│   • macOS:   Seatbelt sandbox profile                                │
│                                                                      │
│   ┌──────────────────────────────────────────────────────────────┐   │
│   │  Wasmtime 30 Sandbox (fuel/epoch budget + memory_mb cap)     │   │
│   │   └── Your Plugin (.wasm built with freshgram Rust SDK)      │   │
│   └──────────────────────────────────────────────────────────────┘   │
└──────────────────────────────────────────────────────────────────────┘
```

Key architectural properties:

1. **Process-level fault isolation**: Every running plugin instance lives inside its own sandboxed `fgpl_plugin_host` process. A WASM trap, panic, infinite loop, or out-of-memory allocation terminates only that worker process — freshGram never crashes and automatically recovers the worker.
2. **Least-privilege broker**: The sandboxed worker has no direct filesystem, network, or Telegram access. Every host call crosses the framed CBOR IPC channel to `fgpl-core`, which validates permissions, chat scope, SSRF rules, storage quotas, and UI tree schemas before executing anything.
3. **Zero-boilerplate metadata**: `#[freshgram::plugin]` embeds a `freshgram.contributes` JSON custom section inside your `.wasm` binary. `fgpl_tool build` scans that section, combines it with `[package.metadata.freshgram]` in `Cargo.toml`, computes SHA-256 hashes, and writes a self-contained `.fgpl` archive.
4. **Native Telegram UI**: Plugins declare structured UI trees (`Page` / `Item`) rendered directly with freshGram's native Qt6 Telegram widgets — matching Light, Dark, and custom user themes automatically.

---

## Reference Examples in This Repository

All five working example crates live under [`Telegram/plugins_sdk/rust/examples/`](../../Telegram/plugins_sdk/rust/examples/):

| Example | Complexity | Demonstrates |
|---|---|---|
| [`counter`](../../Telegram/plugins_sdk/rust/examples/counter/src/lib.rs) | Minimal | Basic `#[freshgram::plugin]`, `#[on_init]`, `#[on_message]`, and `ctx.storage()`. |
| [`hello`](../../Telegram/plugins_sdk/rust/examples/hello/src/lib.rs) | Beginner | `#[derive(Settings)]`, `#[derive(SettingOption)]`, `#[derive(Storage)]`, `#[derive(Dialog)]`, async `/hello` and `/stats` commands, and window button handling. |
| [`translator`](../../Telegram/plugins_sdk/rust/examples/translator/src/lib.rs) | Beginner | `#[on_translate]` async translation provider returning batched translations. |
| [`screen_time`](../../Telegram/plugins_sdk/rust/examples/screen_time/src/lib.rs) | Production | SQLite schema & batch upserts, Active vs Idle/AFK tracking (`#[on_app_activity]`, focus/blur, sleep-jump rejection), native Telegram tabs, KPI cards, `progress` bars, `select` filters, real circular `peer:<id>` avatars, forum topic drill-down, daily/chat limits, and JSON/CSV export via `ctx.files().save()`. |
| [`diagnostics`](../../Telegram/plugins_sdk/rust/examples/diagnostics/src/lib.rs) | QA / Full API | Self-test command exercising 10 subsystems (KV, SQLite + `ATTACH` block, timers, account/chat/history/drafts, send/edit/react/delete lifecycle, SSRF block + HTTPS), outgoing message hook (`!diaghook`), plus crash-isolation torture commands (`/diag trap`, `/diag spin`, `/diag alloc`). |

---

Next: **[1. Getting Started →](getting-started.md)**
