use crate::signature::{PublicKey, base64_decode, ed25519_verify, json_to_cbor, signed_text};
use fgpl_cbor::Value;
use fgpl_sys::process::{
    HOST_FILE_NAME, make_executable, resolve_current, set_current, sha256_matches, write_durable,
};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeBundle {
    pub post: i32,
    pub hash: String,
    pub size: u64,
    pub host_hash: String,
    pub python_hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeIndex {
    pub revision: i32,
    pub min_revision: i32,
    pub host: i32,
    pub wasmtime: String,
    pub python: String,
    pub revoked: Vec<i32>,
    pub bundles: BTreeMap<String, RuntimeBundle>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstalledRuntime {
    pub revision: i32,
    pub host: i32,
    pub wasmtime: String,
    pub python: String,
    pub host_hash: String,
    pub python_hash: String,
    pub directory: PathBuf,
}

pub fn parse_runtime_index(text: &str, key: &PublicKey) -> Result<RuntimeIndex, String> {
    let json_val: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("invalid runtime index JSON: {e}"))?;
    let doc = json_to_cbor(&json_val);
    let sig = doc
        .find("signature")
        .ok_or_else(|| "runtime index is missing signature".to_string())?;
    if sig.find("alg").and_then(Value::as_text) != Some("ed25519") {
        return Err("unsupported runtime index signature algorithm".to_string());
    }
    let sig_raw = sig
        .find("value")
        .and_then(Value::as_text)
        .and_then(base64_decode)
        .filter(|b| b.len() == 64)
        .ok_or_else(|| "invalid runtime index signature bytes".to_string())?;
    let mut sig_arr = [0u8; 64];
    sig_arr.copy_from_slice(&sig_raw);
    let signed = signed_text(&doc);
    if !ed25519_verify(key, signed.as_bytes(), &sig_arr) {
        return Err("runtime index signature mismatch".to_string());
    }

    let mut index = RuntimeIndex {
        revision: doc.find("revision").and_then(Value::as_int).unwrap_or(0) as i32,
        min_revision: doc.find("minRevision").and_then(Value::as_int).unwrap_or(0) as i32,
        host: doc.find("host").and_then(Value::as_int).unwrap_or(0) as i32,
        wasmtime: doc
            .find("wasmtime")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string(),
        python: doc
            .find("python")
            .and_then(Value::as_text)
            .unwrap_or("")
            .to_string(),
        revoked: doc
            .find("revoked")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_int)
                    .map(|n| n as i32)
                    .collect()
            })
            .unwrap_or_default(),
        bundles: BTreeMap::new(),
        text: text.to_string(),
    };
    if let Some(bundles) = doc.find("bundles").and_then(Value::as_map) {
        for (platform, entry) in bundles {
            index.bundles.insert(
                platform.clone(),
                RuntimeBundle {
                    post: entry.find("post").and_then(Value::as_int).unwrap_or(0) as i32,
                    hash: entry
                        .find("sha256")
                        .and_then(Value::as_text)
                        .unwrap_or("")
                        .to_string(),
                    size: entry.find("size").and_then(Value::as_int).unwrap_or(0) as u64,
                    host_hash: entry
                        .find("hostSha256")
                        .and_then(Value::as_text)
                        .unwrap_or("")
                        .to_string(),
                    python_hash: entry
                        .find("pythonSha256")
                        .and_then(Value::as_text)
                        .unwrap_or("")
                        .to_string(),
                },
            );
        }
    }
    Ok(index)
}

#[must_use]
pub fn bundle_for<'a>(index: &'a RuntimeIndex, platform: &str) -> Option<&'a RuntimeBundle> {
    index.bundles.get(platform)
}

#[must_use]
pub fn acceptable(index: &RuntimeIndex) -> bool {
    index.revision > 0
        && index.revision >= index.min_revision
        && !index.revoked.contains(&index.revision)
}

pub fn save_runtime_policy(root: &Path, index: &RuntimeIndex) {
    let _ = fs::create_dir_all(root);
    let _ = write_durable(&root.join("index.json"), index.text.as_bytes());
}

pub fn install_runtime(
    archive: &[u8],
    index: &RuntimeIndex,
    bundle: &RuntimeBundle,
    root: &Path,
) -> Result<InstalledRuntime, String> {
    if !acceptable(index) {
        return Err("runtime revision is revoked or below minimum".to_string());
    }
    if !bundle.hash.is_empty() && !sha256_matches(archive, &bundle.hash) {
        return Err("runtime archive hash mismatch".to_string());
    }
    let dir_name = format!("rev-{}", index.revision);
    let target = root.join(&dir_name);
    let _ = fs::remove_dir_all(&target);
    fs::create_dir_all(&target).map_err(|e| format!("mkdir runtime dir: {e}"))?;

    let mut zip = ZipArchive::new(Cursor::new(archive)).map_err(|e| format!("bad zip: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if name.starts_with('/') || name.contains("..") {
            return Err(format!("unsafe path in runtime bundle: {name}"));
        }
        let out_path = target.join(&name);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if !write_durable(&out_path, &bytes) {
            return Err(format!("failed to write {}", out_path.display()));
        }
        if name == HOST_FILE_NAME {
            make_executable(&out_path);
        }
    }

    let installed = InstalledRuntime {
        revision: index.revision,
        host: index.host,
        wasmtime: index.wasmtime.clone(),
        python: index.python.clone(),
        host_hash: bundle.host_hash.clone(),
        python_hash: bundle.python_hash.clone(),
        directory: target.clone(),
    };
    if !verify_installed_runtime(&installed) {
        let _ = fs::remove_dir_all(&target);
        return Err("extracted runtime failed hash verification".to_string());
    }
    let meta = serde_json::json!({
        "revision": installed.revision,
        "host": installed.host,
        "wasmtime": installed.wasmtime,
        "python": installed.python,
        "hostSha256": installed.host_hash,
        "pythonSha256": installed.python_hash,
    });
    let _ = write_durable(&target.join("installed.json"), meta.to_string().as_bytes());
    save_runtime_policy(root, index);
    if !set_current(root, &dir_name) {
        return Err("failed to update current runtime pointer".to_string());
    }
    Ok(installed)
}

#[must_use]
pub fn read_installed_runtime(root: &Path) -> Option<InstalledRuntime> {
    let dir = resolve_current(root);
    if !dir.is_dir() {
        return None;
    }
    let raw = fs::read_to_string(dir.join("installed.json")).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;
    Some(InstalledRuntime {
        revision: val.get("revision")?.as_i64()? as i32,
        host: val
            .get("host")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0) as i32,
        wasmtime: val
            .get("wasmtime")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        python: val
            .get("python")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        host_hash: val
            .get("hostSha256")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        python_hash: val
            .get("pythonSha256")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_string(),
        directory: dir,
    })
}

#[must_use]
pub fn read_trusted_runtime(
    root: &Path,
    key: &PublicKey,
    platform: &str,
) -> Option<InstalledRuntime> {
    let text = fs::read_to_string(root.join("index.json")).ok()?;
    let index = parse_runtime_index(&text, key).ok()?;
    if !acceptable(&index) {
        return None;
    }
    let bundle = bundle_for(&index, platform)?;
    let installed = read_installed_runtime(root)?;
    if installed.revision != index.revision || installed.host_hash != bundle.host_hash {
        return None;
    }
    verify_installed_runtime(&installed).then_some(installed)
}

#[must_use]
pub fn verify_installed_runtime(runtime: &InstalledRuntime) -> bool {
    let host_path = runtime.directory.join(HOST_FILE_NAME);
    let Ok(host_bytes) = fs::read(&host_path) else {
        return false;
    };
    if !runtime.host_hash.is_empty() && !sha256_matches(&host_bytes, &runtime.host_hash) {
        return false;
    }
    if !runtime.python_hash.is_empty() {
        let py_path = runtime.directory.join("python/python.wasm");
        let Ok(py_bytes) = fs::read(&py_path) else {
            return false;
        };
        if !sha256_matches(&py_bytes, &runtime.python_hash) {
            return false;
        }
    }
    true
}

pub fn remove_runtime(root: &Path) {
    let _ = fs::remove_dir_all(root);
}
