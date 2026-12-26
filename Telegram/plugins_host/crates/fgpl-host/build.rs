use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

fn print_file_name(cc: &str, name: &str) -> Option<PathBuf> {
    let mut parts = cc.split_whitespace();
    let program = parts.next().unwrap_or("cc");
    let out = Command::new(program)
        .args(parts)
        .arg(format!("-print-file-name={name}"))
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = Path::new(String::from_utf8_lossy(&out.stdout).trim()).to_path_buf();
    path.is_file().then_some(path)
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os == "linux" && target_env == "gnu" {
        // Redirect rustc's `-lgcc_s` to static libgcc_eh.a + libgcc.a so the sandboxed
        // host binary has no dynamic libgcc_s.so.1 dependency on any Linux distro.
        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
        if let (Some(eh), Some(gcc), Ok(out_dir)) = (
            print_file_name(&cc, "libgcc_eh.a"),
            print_file_name(&cc, "libgcc.a"),
            env::var("OUT_DIR"),
        ) {
            let dir = PathBuf::from(out_dir);
            let script = format!("INPUT ( {} {} )\n", eh.display(), gcc.display());
            if fs::write(dir.join("libgcc_s.so"), script).is_ok() {
                println!("cargo:rustc-link-search=native={}", dir.display());
                println!("cargo:rustc-link-arg=-Wl,--as-needed");
                println!("cargo:rustc-link-arg=-static-libgcc");
            }
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
