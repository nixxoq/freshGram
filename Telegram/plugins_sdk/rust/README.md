# freshGram Rust Plugin SDK

Pure-Rust, declarative WebAssembly (`wasm32-unknown-unknown`) SDK for building freshGram plugins.

See the full multi-page developer documentation at [docs/plugins/README.md](../../../docs/plugins/README.md).

## Workspace Layout

- [crates/freshgram](crates/freshgram/src/lib.rs) — Runtime, CBOR codec, async ticket executor, native Telegram UI builders, and all 26 host API namespaces.
- [crates/freshgram-macros](crates/freshgram-macros/src/lib.rs) — `#[freshgram::plugin]`, `#[derive(Settings)]`, `#[derive(SettingOption)]`, `#[derive(Storage)]`, `#[derive(Dialog)]`.
- `examples/`:
  - [counter](examples/counter/src/lib.rs) — minimal plugin
  - [hello](examples/hello/src/lib.rs) — settings, storage, dialog, commands
  - [translator](examples/translator/src/lib.rs) — `#[on_translate]` provider
  - [screen_time](examples/screen_time/src/lib.rs) — SQLite Screen Time tracker with native Telegram UI
  - [diagnostics](examples/diagnostics/src/lib.rs) — QA self-test & crash-isolation suite

## Quick Commands

```bash
# Check formatting, lints, and unit tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build a plugin into a .fgpl archive (from repo root)
Telegram/plugins_host/target/debug/fgpl_tool build Telegram/plugins_sdk/rust/examples/screen_time screen_time.fgpl
```
