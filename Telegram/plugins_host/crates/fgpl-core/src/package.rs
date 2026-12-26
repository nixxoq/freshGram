use crate::manifest::{Manifest, parse_manifest};
use crate::signature::{
    PrivateSeed, base64_encode, canonical_json, ed25519_public_key, ed25519_sign, ed25519_verify,
    fingerprint, json_to_cbor, signed_text,
};
use fgpl_cbor::Value;
use fgpl_cbor::abi::is_allowed_import;
use fgpl_cbor::wasm_scan::scan_wasm;
use fgpl_sys::process::sha256_hex;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SignatureState {
    None = 0,
    Valid = 1,
    Invalid = 2,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub manifest: Manifest,
    pub files: BTreeMap<String, Vec<u8>>,
    pub signature: SignatureState,
    pub publisher: String,
    pub archive_hash: String,
}

#[derive(Clone, Debug)]
pub struct PackageError {
    pub details: Vec<String>,
}

pub struct DirectoryPackage {
    pub document: Value,
    pub files: Vec<(String, Vec<u8>)>,
}

pub fn write_zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = ZipWriter::new(&mut cursor);
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (path, bytes) in files {
            writer
                .start_file(path, opts)
                .map_err(|e| format!("zip start_file {path}: {e}"))?;
            writer
                .write_all(bytes)
                .map_err(|e| format!("zip write {path}: {e}"))?;
        }
        writer.finish().map_err(|e| format!("zip finish: {e}"))?;
    }
    Ok(cursor.into_inner())
}

pub fn write_archive(
    document: &Value,
    mut files: Vec<(String, Vec<u8>)>,
) -> Result<Vec<u8>, String> {
    let manifest_bytes = canonical_json(document).into_bytes();
    files.retain(|(p, _)| p != "manifest.json");
    files.push(("manifest.json".to_string(), manifest_bytes));
    files.sort_by(|a, b| a.0.cmp(&b.0));
    write_zip(&files)
}

pub fn sign_manifest(document: &mut Value, seed: &PrivateSeed) -> Result<(), String> {
    let pk = ed25519_public_key(seed);
    let text = signed_text(document);
    let sig = ed25519_sign(seed, text.as_bytes());
    let map = document
        .as_map_mut()
        .ok_or_else(|| "manifest must be a map".to_string())?;
    map.retain(|(k, _)| k != "signature");
    map.push((
        "signature".to_string(),
        Value::Map(vec![
            ("alg".to_string(), Value::Text("ed25519".to_string())),
            ("publicKey".to_string(), Value::Text(base64_encode(&pk))),
            ("value".to_string(), Value::Text(base64_encode(&sig))),
        ]),
    ));
    Ok(())
}

pub fn read_directory_package(directory: &Path) -> Result<DirectoryPackage, String> {
    let manifest_path = directory.join("manifest.json");
    let raw_manifest = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("cannot read {}: {e}", manifest_path.display()))?;
    let json_val: serde_json::Value =
        serde_json::from_str(&raw_manifest).map_err(|e| format!("invalid manifest.json: {e}"))?;
    let mut doc = json_to_cbor(&json_val);

    let mut files = Vec::new();
    collect_files(directory, directory, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut file_hashes = Vec::new();
    for (rel, bytes) in &files {
        if rel != "manifest.json" {
            file_hashes.push((rel.clone(), Value::Text(sha256_hex(bytes))));
        }
    }
    if let Some(map) = doc.as_map_mut() {
        map.retain(|(k, _)| k != "files");
        map.push(("files".to_string(), Value::Map(file_hashes)));
    }
    Ok(DirectoryPackage {
        document: doc,
        files,
    })
}

fn collect_files(root: &Path, cur: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let entries = fs::read_dir(cur).map_err(|e| format!("cannot read {}: {e}", cur.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "symlinks are not allowed in package: {}",
                path.display()
            ));
        }
        if meta.is_dir() {
            collect_files(root, &path, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let data = fs::read(&path).map_err(|e| format!("cannot read {rel}: {e}"))?;
            out.push((rel, data));
        }
    }
    Ok(())
}

pub fn open_package(archive: &[u8]) -> Result<Package, PackageError> {
    let mut zip = ZipArchive::new(Cursor::new(archive)).map_err(|e| PackageError {
        details: vec![format!("invalid zip archive: {e}")],
    })?;
    let mut files = BTreeMap::new();
    let mut total_bytes = 0usize;
    const MAX_UNPACKED: usize = 64 << 20;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| PackageError {
            details: vec![format!("corrupt zip entry: {e}")],
        })?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        if name.starts_with('/') || name.contains("..") || name.contains('\\') {
            return Err(PackageError {
                details: vec![format!("unsafe archive path `{name}`")],
            });
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(|e| PackageError {
            details: vec![format!("cannot read `{name}`: {e}")],
        })?;
        total_bytes = total_bytes.saturating_add(buf.len());
        if total_bytes > MAX_UNPACKED {
            return Err(PackageError {
                details: vec!["unpacked package exceeds 64 MiB limit".to_string()],
            });
        }
        files.insert(name, buf);
    }

    let manifest_raw = files.remove("manifest.json").ok_or_else(|| PackageError {
        details: vec!["package is missing manifest.json".to_string()],
    })?;
    let manifest_text = String::from_utf8(manifest_raw).map_err(|_| PackageError {
        details: vec!["manifest.json is not valid UTF-8".to_string()],
    })?;
    let json_val: serde_json::Value =
        serde_json::from_str(&manifest_text).map_err(|e| PackageError {
            details: vec![format!("invalid manifest.json: {e}")],
        })?;
    let doc = json_to_cbor(&json_val);
    let manifest = parse_manifest(&doc).map_err(|details| PackageError { details })?;

    let mut details = Vec::new();
    if !manifest.files.is_empty() {
        for (path, expected_hash) in &manifest.files {
            match files.get(path) {
                Some(bytes) if sha256_hex(bytes) == *expected_hash => {}
                Some(_) => details.push(format!("hash mismatch for `{path}`")),
                None => details.push(format!("missing declared file `{path}`")),
            }
        }
    }

    if manifest.kind == "wasm" {
        match files.get(&manifest.module) {
            Some(wasm) => match scan_wasm(wasm) {
                Ok(info) => {
                    for (module, name) in info.imports {
                        if !is_allowed_import(&module, &name) {
                            details.push(format!("forbidden wasm import `{module}.{name}`"));
                        }
                    }
                }
                Err(err) => details.push(format!("invalid wasm module: {err}")),
            },
            None => details.push(format!("missing wasm module `{}`", manifest.module)),
        }
    } else if manifest.kind == "python" && !files.contains_key(&manifest.entry) {
        details.push(format!("missing python entry `{}`", manifest.entry));
    }

    let (signature, publisher) = match manifest.signature {
        None => (SignatureState::None, String::new()),
        Some(sig) => {
            let text = signed_text(&doc);
            if ed25519_verify(&sig.key, text.as_bytes(), &sig.value) {
                (SignatureState::Valid, fingerprint(&sig.key))
            } else {
                details.push("manifest signature verification failed".to_string());
                (SignatureState::Invalid, String::new())
            }
        }
    };

    if !details.is_empty() {
        return Err(PackageError { details });
    }

    Ok(Package {
        manifest,
        files,
        signature,
        publisher,
        archive_hash: sha256_hex(archive),
    })
}
