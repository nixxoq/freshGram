use fgpl_cbor::{Limits, Value};
use fgpl_sys::process::{replace_file_atomic, sync_directory, write_durable};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetResult {
    Ok,
    TooManyKeys,
    OverQuota,
}

pub trait Storage: Send + Sync {
    fn get(&self, key: &str) -> Option<Vec<u8>>;
    fn set(&self, key: &str, value: Vec<u8>);
    fn remove(&self, key: &str) -> bool;
    fn keys(&self, prefix: &str, limit: usize) -> Vec<String>;
    fn used_bytes(&self) -> u64;
    fn count(&self) -> usize;
    fn try_set(&self, key: &str, value: Vec<u8>, quota_bytes: u64, max_keys: usize) -> SetResult;
}

#[derive(Default)]
pub struct MemoryStorage {
    items: Mutex<BTreeMap<String, Vec<u8>>>,
}

impl Storage for MemoryStorage {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.items
            .lock()
            .expect("storage mutex poisoned")
            .get(key)
            .cloned()
    }

    fn set(&self, key: &str, value: Vec<u8>) {
        self.items
            .lock()
            .expect("storage mutex poisoned")
            .insert(key.to_string(), value);
    }

    fn remove(&self, key: &str) -> bool {
        self.items
            .lock()
            .expect("storage mutex poisoned")
            .remove(key)
            .is_some()
    }

    fn keys(&self, prefix: &str, limit: usize) -> Vec<String> {
        self.items
            .lock()
            .expect("storage mutex poisoned")
            .keys()
            .filter(|k| k.starts_with(prefix))
            .take(limit)
            .cloned()
            .collect()
    }

    fn used_bytes(&self) -> u64 {
        self.items
            .lock()
            .expect("storage mutex poisoned")
            .iter()
            .map(|(k, v)| (k.len() + v.len()) as u64)
            .sum()
    }

    fn count(&self) -> usize {
        self.items.lock().expect("storage mutex poisoned").len()
    }

    fn try_set(&self, key: &str, value: Vec<u8>, quota_bytes: u64, max_keys: usize) -> SetResult {
        let mut map = self.items.lock().expect("storage mutex poisoned");
        let existing_size = map
            .get(key)
            .map(|v| (key.len() + v.len()) as u64)
            .unwrap_or(0);
        if !map.contains_key(key) && map.len() >= max_keys {
            return SetResult::TooManyKeys;
        }
        let used: u64 = map.iter().map(|(k, v)| (k.len() + v.len()) as u64).sum();
        let next = used - existing_size + (key.len() + value.len()) as u64;
        if next > quota_bytes {
            return SetResult::OverQuota;
        }
        map.insert(key.to_string(), value);
        SetResult::Ok
    }
}

struct FileState {
    items: BTreeMap<String, Vec<u8>>,
    dirty: bool,
    healthy: bool,
    recovered: bool,
    flushed_at: Instant,
}

/// Durable CBOR file-backed key-value storage with atomic replacement and quota checks.
pub struct SharedStorage {
    path: PathBuf,
    state: Mutex<FileState>,
}

impl SharedStorage {
    #[must_use]
    pub fn open(path: PathBuf) -> Self {
        let mut items = BTreeMap::new();
        let mut healthy = true;
        let mut recovered = false;
        if let Ok(bytes) = fs::read(&path) {
            match fgpl_cbor::decode(&bytes, Limits::default()) {
                Ok(Value::Map(entries)) => {
                    for (k, v) in entries {
                        if let Value::Bytes(raw) = v {
                            items.insert(k, raw);
                        }
                    }
                }
                _ => {
                    healthy = false;
                    recovered = true;
                }
            }
        }
        Self {
            path,
            state: Mutex::new(FileState {
                items,
                dirty: false,
                healthy,
                recovered,
                flushed_at: Instant::now(),
            }),
        }
    }

    pub fn flush(&self) -> bool {
        let mut state = self.state.lock().expect("storage mutex poisoned");
        if !state.dirty {
            return true;
        }
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let entries: Vec<(String, Value)> = state
            .items
            .iter()
            .map(|(k, v)| (k.clone(), Value::Bytes(v.clone())))
            .collect();
        let encoded = fgpl_cbor::encode(&Value::Map(entries));
        let tmp = self.path.with_extension("tmp");
        if !write_durable(&tmp, &encoded) {
            return false;
        }
        if replace_file_atomic(&tmp, &self.path).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        if let Some(parent) = self.path.parent() {
            sync_directory(parent);
        }
        state.dirty = false;
        state.healthy = true;
        state.flushed_at = Instant::now();
        true
    }

    pub fn flush_if_due(&self, interval: Duration) {
        let due = {
            let state = self.state.lock().expect("storage mutex poisoned");
            state.dirty && state.flushed_at.elapsed() >= interval
        };
        if due {
            let _ = self.flush();
        }
    }

    #[must_use]
    pub fn healthy(&self) -> bool {
        self.state.lock().expect("storage mutex poisoned").healthy
    }

    #[must_use]
    pub fn recovered(&self) -> bool {
        self.state.lock().expect("storage mutex poisoned").recovered
    }
}

impl Storage for SharedStorage {
    fn get(&self, key: &str) -> Option<Vec<u8>> {
        self.state
            .lock()
            .expect("storage mutex poisoned")
            .items
            .get(key)
            .cloned()
    }

    fn set(&self, key: &str, value: Vec<u8>) {
        let mut state = self.state.lock().expect("storage mutex poisoned");
        state.items.insert(key.to_string(), value);
        state.dirty = true;
    }

    fn remove(&self, key: &str) -> bool {
        let mut state = self.state.lock().expect("storage mutex poisoned");
        let removed = state.items.remove(key).is_some();
        if removed {
            state.dirty = true;
        }
        removed
    }

    fn keys(&self, prefix: &str, limit: usize) -> Vec<String> {
        self.state
            .lock()
            .expect("storage mutex poisoned")
            .items
            .keys()
            .filter(|k| k.starts_with(prefix))
            .take(limit)
            .cloned()
            .collect()
    }

    fn used_bytes(&self) -> u64 {
        self.state
            .lock()
            .expect("storage mutex poisoned")
            .items
            .iter()
            .map(|(k, v)| (k.len() + v.len()) as u64)
            .sum()
    }

    fn count(&self) -> usize {
        self.state
            .lock()
            .expect("storage mutex poisoned")
            .items
            .len()
    }

    fn try_set(&self, key: &str, value: Vec<u8>, quota_bytes: u64, max_keys: usize) -> SetResult {
        let mut state = self.state.lock().expect("storage mutex poisoned");
        let existing = state
            .items
            .get(key)
            .map(|v| (key.len() + v.len()) as u64)
            .unwrap_or(0);
        if !state.items.contains_key(key) && state.items.len() >= max_keys {
            return SetResult::TooManyKeys;
        }
        let used: u64 = state
            .items
            .iter()
            .map(|(k, v)| (k.len() + v.len()) as u64)
            .sum();
        let next = used - existing + (key.len() + value.len()) as u64;
        if next > quota_bytes {
            return SetResult::OverQuota;
        }
        state.items.insert(key.to_string(), value);
        state.dirty = true;
        SetResult::Ok
    }
}
