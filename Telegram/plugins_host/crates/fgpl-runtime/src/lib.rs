//! Wasmtime sandboxed runtime, in-memory VFS, and WASI preview1 shim.

pub mod runtime;
pub mod vfs;
pub mod wasi_host;

pub use runtime::{
    Bridge, CallError, Dispatch, DispatchKind, Dispatcher, LoadError, LoadFailure, Plugin,
    ProcessSpec, Runtime, RuntimeLimits, RuntimeOptions,
};
pub use vfs::{Vfs, VfsBuilder, VfsError, VfsSession};
