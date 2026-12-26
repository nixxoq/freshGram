//! Strict RFC 8949 CBOR codec, wire protocol helpers, and WebAssembly section scanner.

pub mod abi;
pub mod proto;
pub mod wasm_scan;

mod value;

pub use value::{DecodeError, Limits, Value, decode, encode, encode_with_depth};
