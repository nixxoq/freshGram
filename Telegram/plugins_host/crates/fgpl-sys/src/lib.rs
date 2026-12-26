//! Isolated OS primitives: sandboxes (Linux/Windows/macOS), IPC framing, sealed executables,
//! child process management, and symlink-safe folder operations.

pub mod folder;
pub mod ipc;
pub mod process;
pub mod sandbox;

#[cfg(target_os = "linux")]
mod sandbox_linux;
#[cfg(target_os = "macos")]
mod sandbox_mac;
#[cfg(windows)]
mod sandbox_win;
