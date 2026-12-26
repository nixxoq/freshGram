---
name: freshgram-plugins
description: >-
  Build, test, package, and live-verify freshGram Rust WASM plugins, the pure-Rust
  plugins_host runtime (Rocky 8 glibc 2.28), and Linux Debug freshGram builds.
  Use when creating or debugging freshGram plugins, modifying the Rust SDK or
  fgpl-* host crates, or testing plugins live inside Debug freshGram.
---

# freshGram Rust Plugins Workflow

Detailed human SDK documentation: [docs/plugins/README.md](../../../docs/plugins/README.md).

## 1. Authoring & Packaging a Rust Plugin

1. Put required/optional permissions under `[package.metadata.freshgram.permissions.required]` and `[package.metadata.freshgram.permissions.optional]`. Never put `"freshgram"` in `id` or `authors` for unsigned plugins (`ReservedName`).
2. Prefer native Telegram UI widgets (`Item::tabs`, `Item::card_titled`, `Item::row`/`column`, `Item::progress`, `Item::select`, `Item::list` with `peer:<chat_id>` avatars) over embedded SVGs so typography and theme colors scale cleanly inside `boxWideWidth` panels.
3. Build and inspect `.fgpl`:
   ```bash
   Telegram/plugins_host/target/debug/fgpl_tool build <crate-dir> /tmp/fgpl_packages/<name>.fgpl
   Telegram/plugins_host/target/debug/fgpl_tool verify /tmp/fgpl_packages/<name>.fgpl
   ```

## 2. Verification Gates (Both Workspaces)

```bash
cargo fmt --manifest-path Telegram/plugins_sdk/rust/Cargo.toml --all -- --check
cargo fmt --manifest-path Telegram/plugins_host/Cargo.toml --all -- --check
cargo clippy --offline --manifest-path Telegram/plugins_sdk/rust/Cargo.toml --workspace --all-targets -- -D warnings
cargo clippy --offline --manifest-path Telegram/plugins_host/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --offline --manifest-path Telegram/plugins_sdk/rust/Cargo.toml --workspace
cargo test --offline --manifest-path Telegram/plugins_host/Cargo.toml --workspace -- --test-threads=1
```

## 3. Building Rocky 8 `fgpl_plugin_host` & Signed Local Runtime

Host Rustup toolchains only require `GLIBC_2.17`, so mount `$HOME/.rustup` and `$HOME/.cargo` directly into `freshgram:centos_env` (`CARGO_NET_OFFLINE=true`, separate `CARGO_TARGET_DIR` to avoid host glibc collisions):

```bash
docker run --rm --security-opt seccomp=unconfined -u "$(id -u):$(id -g)" \
  -v "$PWD:/usr/src/tdesktop" -v "$HOME/.rustup:/usr/local/rustup:ro" \
  -v "$HOME/.cargo:/usr/local/cargo" -v "/tmp/fgpl_rocky8_target:/tmp/fgpl_rocky8_target" \
  -e RUSTUP_HOME=/usr/local/rustup -e CARGO_HOME=/usr/local/cargo \
  -e CARGO_NET_OFFLINE=true -e CARGO_TARGET_DIR=/tmp/fgpl_rocky8_target \
  -e PATH="/usr/local/rustup/toolchains/<active>/bin:/opt/rh/gcc-toolset-15/root/usr/bin:/usr/bin:/bin" \
  freshgram:centos_env bash -ec '
    cargo build --release --manifest-path /usr/src/tdesktop/Telegram/plugins_host/Cargo.toml -p fgpl-host
    strip -o /tmp/fgpl_rocky8_target/fgpl_plugin_host.stripped /tmp/fgpl_rocky8_target/release/fgpl_plugin_host
  '
python3 Telegram/plugins_host/runtime/check_host.py /tmp/fgpl_rocky8_target/fgpl_plugin_host.stripped
```

Verify `check_host.py` exits 0 (`Max GLIBC <= 2.28`, zero `libgcc_s.so.1`). Sign a local test runtime (`fgpl_tool keygen` -> `pack-runtime` -> `sign-runtime`) and pass `-DFRESHGRAM_RUNTIME_DIR=... -DFRESHGRAM_RUNTIME_KEY=...` to Debug CMake configure (with `-DCMAKE_CXX_FLAGS_DEBUG=-g1`).

## 4. Live Testing in Debug freshGram

1. Launch in an isolated workdir so user accounts are untouched:
   `./out/Debug/freshGram -workdir /tmp/fgpl_live_workdir -many`
2. Verify sandbox hardening on the spawned child process (`ps --ppid <fg_pid>`):
   - Command line shows sealed memfd (`/proc/self/fd/<N> --ipc-fd=3`)
   - `/proc/<child>/status` reports `Seccomp: 2`, `NoNewPrivs: 1`, and stable `VmRSS` (~20–35 MiB)
   - `/proc/<child>/fd` is unreadable (`PR_SET_DUMPABLE=0`).
