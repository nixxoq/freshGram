# Plugin Host Guardrails

- **SRI + hex hashes**: `runtime_bundle.rs` and `fgpl-sys::process::seal_executable` must validate hashes via `fgpl_sys::process::sha256_matches` (accepts both `sha256-<base64>` from `build_bundle.sh` and raw hex). Never compare `sha256_hex(...)` directly against signed runtime index hashes.
- **Linux seccomp + Wasmtime**: Keep `memory_init_cow(false)` in `fgpl-runtime/src/runtime.rs`; Wasmtime's default CoW calls `memfd_create`, which seccomp kills with `SIGSYS`.
- **Zero `libgcc_s.so.1` & glibc ≤ 2.28**: `fgpl-host/build.rs` redirects `-lgcc_s` via a linker script to static `libgcc_eh.a` + `libgcc.a` and must split multi-word `CC` (e.g. `CC="ccache gcc"`). Always verify release host binaries with `python3 Telegram/plugins_host/runtime/check_host.py`.
- **SQLite symbol ownership**: `fgpl-app-bridge` builds with `--no-default-features` in `app.cmake` so Telegram's `ayu/libs/sqlite/sqlite3.c` provides `sqlite3_*` without duplicate symbols.
- **No unsafe outside `fgpl-sys`**: Keep `fgpl-cbor` `#![forbid(unsafe_code)]` and isolate OS/FFI `unsafe` to `fgpl-sys` and `fgpl-app-bridge`.
