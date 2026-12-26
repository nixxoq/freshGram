//! App-side plugin orchestration: manifest, packages, permissions, broker, storage, SQLite,
//! host client, manager, and dev runner. Contains no Wasmtime dependency.

pub mod broker;
pub mod database;
pub mod dev_runner;
pub mod host_client;
pub mod manager;
pub mod manifest;
pub mod net_policy;
pub mod package;
pub mod permissions;
pub mod runtime_bundle;
pub mod semver;
pub mod signature;
pub mod storage;
pub mod text_markup;
pub mod ui_tree;
