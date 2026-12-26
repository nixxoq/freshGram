use fgpl_cbor::Value;
use fgpl_cbor::wasm_scan::scan_wasm;
use fgpl_core::dev_runner::{self, RunOptions};
use fgpl_core::manifest::build_manifest_from_cargo;
use fgpl_core::package::{
    Package, SignatureState, open_package, read_directory_package, sign_manifest, write_archive,
    write_zip,
};
use fgpl_core::permissions::risk_notes;
use fgpl_core::signature::{
    PrivateSeed, base64_decode, base64_encode, canonical_json, ed25519_public_key, ed25519_sign,
    fingerprint, json_to_cbor, signed_text,
};
use fgpl_sys::process::{random_bytes, sha256_hex};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::{env, fs};

fn usage() -> i32 {
    eprintln!(
        "usage:\n\
         \x20 fgpl_tool keygen <name>\n\
         \x20 fgpl_tool build <rust-crate-dir> <output.fgpl> [--key <name>.key] [--emit-manifest <path>]\n\
         \x20 fgpl_tool pack <directory> <output.fgpl> [--key <name>.key]\n\
         \x20 fgpl_tool verify <package.fgpl>\n\
         \x20 fgpl_tool run <directory|package.fgpl> [--script <file>] [--runtime <dir>] [--no-sandbox]\n\
         \x20              [--state <dir>] [--folder <dir>] [--grant a,b] [--deny a,b] [--app X.Y.Z]\n\
         \x20 fgpl_tool sign-runtime <index.json> <name>.key <output.json>\n\
         \x20 fgpl_tool hash <file>\n\
         \x20 fgpl_tool pack-runtime <directory> <output.zip>"
    );
    64
}

fn read_seed(path: &str) -> Option<PrivateSeed> {
    let text = fs::read_to_string(path).ok()?;
    let decoded = base64_decode(text.trim())?;
    if decoded.len() != 32 {
        return None;
    }
    let mut seed = [0u8; 32];
    seed.copy_from_slice(&decoded);
    Some(seed)
}

fn keygen(name: &str) -> i32 {
    let mut seed = [0u8; 32];
    random_bytes(&mut seed);
    let pk = ed25519_public_key(&seed);
    let key_file = format!("{name}.key");
    if fs::write(&key_file, format!("{}\n", base64_encode(&seed))).is_err() {
        eprintln!("cannot write {key_file}");
        return 1;
    }
    println!("private key: {key_file} (keep it secret)");
    println!("public key:  {}", base64_encode(&pk));
    println!("fingerprint: {}", fingerprint(&pk));
    0
}

fn describe(pkg: &Package) -> i32 {
    let m = &pkg.manifest;
    println!("{} {} ({})", m.id, m.version, m.name.get("default"));
    println!("runtime:   {}", m.kind);
    println!("works with freshGram {}", m.app_range.text());
    if pkg.signature == SignatureState::Valid {
        println!("signature: valid, publisher {}", pkg.publisher);
    } else {
        println!("signature: none (unverified publisher)");
    }
    let mut granted = BTreeSet::new();
    for req in &m.permissions {
        println!(
            "permission: {} ({}) - {}",
            req.id,
            if req.required { "required" } else { "optional" },
            req.reason.get("default")
        );
        granted.insert(req.id.clone());
    }
    for note in risk_notes(&granted) {
        println!("risk:      {}", note.text);
    }
    println!("files:     {}", pkg.files.len());
    0
}

fn verify(path: &str) -> i32 {
    let Ok(bytes) = fs::read(path) else {
        eprintln!("cannot read {path}");
        return 1;
    };
    match open_package(&bytes) {
        Ok(pkg) => describe(&pkg),
        Err(err) => {
            eprintln!("the package is not valid:");
            for line in err.details {
                eprintln!("  {line}");
            }
            2
        }
    }
}

fn pack(directory: &Path, output: &str, key_path: Option<&str>) -> i32 {
    let mut dir_pkg = match read_directory_package(directory) {
        Ok(p) => p,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    if let Some(kp) = key_path {
        let Some(seed) = read_seed(kp) else {
            eprintln!("cannot use the key {kp}");
            return 1;
        };
        if let Err(err) = sign_manifest(&mut dir_pkg.document, &seed) {
            eprintln!("{err}");
            return 1;
        }
    }
    let archive = match write_archive(&dir_pkg.document, dir_pkg.files) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let checked = match open_package(&archive) {
        Ok(pkg) => pkg,
        Err(err) => {
            eprintln!("the package would not be accepted:");
            for line in err.details {
                eprintln!("  {line}");
            }
            return 2;
        }
    };
    if fs::write(output, &archive).is_err() {
        eprintln!("cannot write {output}");
        return 1;
    }
    println!("wrote {output} ({} bytes)", archive.len());
    describe(&checked)
}

fn build_rust_plugin(
    crate_dir: &Path,
    output: &str,
    key_path: Option<&str>,
    emit_manifest: Option<&str>,
) -> i32 {
    let cargo_toml_path = crate_dir.join("Cargo.toml");
    let Ok(cargo_text) = fs::read_to_string(&cargo_toml_path) else {
        eprintln!("cannot read {}", cargo_toml_path.display());
        return 1;
    };
    let parsed_toml: toml::Value = match toml::from_str(&cargo_text) {
        Ok(v) => v,
        Err(err) => {
            eprintln!("invalid Cargo.toml: {err}");
            return 1;
        }
    };
    let pkg_name = parsed_toml
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
        .unwrap_or("plugin")
        .replace('-', "_");

    let target_dir = crate_dir.join("target");
    let status = Command::new("cargo")
        .args([
            "build",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--manifest-path",
        ])
        .arg(&cargo_toml_path)
        .arg("--target-dir")
        .arg(&target_dir)
        .status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => {
            eprintln!("cargo build failed with {s}");
            return 1;
        }
        Err(err) => {
            eprintln!("failed to invoke cargo: {err}");
            return 1;
        }
    }

    let wasm_file_name = format!("{pkg_name}.wasm");
    let wasm_path = target_dir
        .join("wasm32-unknown-unknown")
        .join("release")
        .join(&wasm_file_name);
    let Ok(wasm_bytes) = fs::read(&wasm_path) else {
        eprintln!("cannot find built wasm at {}", wasm_path.display());
        return 1;
    };

    let scanned = match scan_wasm(&wasm_bytes) {
        Ok(info) => info,
        Err(err) => {
            eprintln!("wasm scan failed: {err}");
            return 1;
        }
    };

    let mut doc = match build_manifest_from_cargo(
        &cargo_text,
        &wasm_file_name,
        scanned.contributes_json.as_deref(),
    ) {
        Ok(d) => d,
        Err(err) => {
            eprintln!("manifest generation failed: {err}");
            return 1;
        }
    };

    if let Some(map) = doc.as_map_mut() {
        map.retain(|(k, _)| k != "files");
        map.push((
            "files".to_string(),
            Value::Map(vec![(
                wasm_file_name.clone(),
                Value::Text(sha256_hex(&wasm_bytes)),
            )]),
        ));
    }

    if let Some(kp) = key_path {
        let Some(seed) = read_seed(kp) else {
            eprintln!("cannot use the key {kp}");
            return 1;
        };
        if let Err(err) = sign_manifest(&mut doc, &seed) {
            eprintln!("{err}");
            return 1;
        }
    }

    if let Some(manifest_out) = emit_manifest
        && fs::write(manifest_out, canonical_json(&doc)).is_err()
    {
        eprintln!("cannot write {manifest_out}");
        return 1;
    }

    let archive = match write_archive(&doc, vec![(wasm_file_name, wasm_bytes)]) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    let checked = match open_package(&archive) {
        Ok(pkg) => pkg,
        Err(err) => {
            eprintln!("built package failed validation:");
            for line in err.details {
                eprintln!("  {line}");
            }
            return 2;
        }
    };
    if fs::write(output, &archive).is_err() {
        eprintln!("cannot write {output}");
        return 1;
    }
    println!("wrote {output} ({} bytes)", archive.len());
    describe(&checked)
}

fn sign_runtime(path: &str, key_path: &str, output: &str) -> i32 {
    let (Ok(raw), Some(seed)) = (fs::read_to_string(path), read_seed(key_path)) else {
        eprintln!("cannot read the index or the key");
        return 1;
    };
    let Ok(json_val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        eprintln!("the index is not a JSON object");
        return 1;
    };
    let mut doc = json_to_cbor(&json_val);
    let Some(map) = doc.as_map_mut() else {
        eprintln!("the index is not a JSON object");
        return 1;
    };
    map.retain(|(k, _)| k != "signature");
    let text = signed_text(&doc);
    let sig = ed25519_sign(&seed, text.as_bytes());
    let pk = ed25519_public_key(&seed);
    if let Some(map) = doc.as_map_mut() {
        map.push((
            "signature".to_string(),
            Value::Map(vec![
                ("alg".to_string(), Value::Text("ed25519".to_string())),
                ("value".to_string(), Value::Text(base64_encode(&sig))),
            ]),
        ));
    }
    if fs::write(output, canonical_json(&doc)).is_err() {
        eprintln!("cannot write {output}");
        return 1;
    }
    println!("wrote {output}, public key {}", base64_encode(&pk));
    0
}

fn pack_runtime(directory: &Path, output: &str) -> i32 {
    let mut files = Vec::new();
    if let Err(err) = collect_dir(directory, directory, &mut files) {
        eprintln!("{err}");
        return 1;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let archive = match write_zip(&files) {
        Ok(a) => a,
        Err(err) => {
            eprintln!("{err}");
            return 1;
        }
    };
    if fs::write(output, &archive).is_err() {
        eprintln!("cannot write {output}");
        return 1;
    }
    let host_name = if files.iter().any(|(p, _)| p == "fgpl_plugin_host.exe") {
        "fgpl_plugin_host.exe"
    } else {
        "fgpl_plugin_host"
    };
    let hash_of = |name: &str| {
        files
            .iter()
            .find(|(p, _)| p == name)
            .map(|(_, d)| sha256_hex(d))
            .unwrap_or_default()
    };
    println!(
        "wrote {output}: \"sha256\": \"{}\", \"size\": {}, \"hostSha256\": \"{}\", \"pythonSha256\": \"{}\"",
        sha256_hex(&archive),
        archive.len(),
        hash_of(host_name),
        hash_of("python/python.wasm")
    );
    0
}

fn collect_dir(root: &Path, cur: &Path, out: &mut Vec<(String, Vec<u8>)>) -> Result<(), String> {
    let entries = fs::read_dir(cur).map_err(|e| format!("cannot read {}: {e}", cur.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_dir(root, &p, out)?;
        } else if p.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let data = fs::read(&p).map_err(|e| format!("cannot read {rel}: {e}"))?;
            out.push((rel, data));
        }
    }
    Ok(())
}

fn hash_file(path: &str) -> i32 {
    let Ok(bytes) = fs::read(path) else {
        eprintln!("cannot read {path}");
        return 1;
    };
    println!(
        "\"sha256\": \"{}\", \"size\": {}",
        sha256_hex(&bytes),
        bytes.len()
    );
    0
}

fn split_list(text: &str) -> BTreeSet<String> {
    text.split(',')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn run_cmd(args: &[String]) -> i32 {
    let mut opts = RunOptions {
        host_directory: env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from(".")),
        ..RunOptions::default()
    };
    let mut i = 2usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--no-sandbox" {
            opts.no_sandbox = true;
            i += 1;
            continue;
        }
        if !arg.starts_with("--") {
            if !opts.target.as_os_str().is_empty() {
                return usage();
            }
            opts.target = PathBuf::from(arg);
            i += 1;
            continue;
        }
        let Some(val) = args.get(i + 1) else {
            eprintln!("{arg} needs a value");
            return 64;
        };
        match arg {
            "--script" => opts.script = PathBuf::from(val),
            "--runtime" => opts.runtime = PathBuf::from(val),
            "--host" => opts.host = PathBuf::from(val),
            "--state" => opts.state = PathBuf::from(val),
            "--folder" => opts.folder = PathBuf::from(val),
            "--app" => opts.app = val.clone(),
            "--account" => opts.account = val.clone(),
            "--grant" => opts.grant = split_list(val),
            "--deny" => opts.deny = split_list(val),
            _ => {
                eprintln!("unknown option {arg}");
                return 64;
            }
        }
        i += 2;
    }
    if opts.target.as_os_str().is_empty() {
        return usage();
    }
    match dev_runner::run(&opts) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{err}");
            1
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        process::exit(usage());
    }
    let code = match args[1].as_str() {
        "keygen" => keygen(&args[2]),
        "verify" => verify(&args[2]),
        "hash" => hash_file(&args[2]),
        "run" => run_cmd(&args),
        "pack-runtime" if args.len() == 4 => pack_runtime(Path::new(&args[2]), &args[3]),
        "sign-runtime" if args.len() == 5 => sign_runtime(&args[2], &args[3], &args[4]),
        "pack" if args.len() >= 4 => {
            let key = if args.len() == 6 && args[4] == "--key" {
                Some(args[5].as_str())
            } else if args.len() == 4 {
                None
            } else {
                process::exit(usage());
            };
            pack(Path::new(&args[2]), &args[3], key)
        }
        "build" if args.len() >= 4 => {
            let mut key = None;
            let mut emit = None;
            let mut i = 4usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--key" if i + 1 < args.len() => {
                        key = Some(args[i + 1].as_str());
                        i += 2;
                    }
                    "--emit-manifest" if i + 1 < args.len() => {
                        emit = Some(args[i + 1].as_str());
                        i += 2;
                    }
                    _ => process::exit(usage()),
                }
            }
            build_rust_plugin(Path::new(&args[2]), &args[3], key, emit)
        }
        _ => usage(),
    };
    process::exit(code);
}
