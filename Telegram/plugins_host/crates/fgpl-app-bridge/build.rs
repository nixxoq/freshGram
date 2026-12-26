use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let mut build = cxx_build::bridge("src/lib.rs");
    build
        .include("../../cpp_bridge/include")
        .flag_if_supported("-std=c++20")
        .flag_if_supported("/std:c++20");
    build.compile("fgpl_app_cxx");

    // Copy generated cxx bridge header/source to FGPL_CXX_OUT_DIR when invoked from CMake.
    if let Ok(dest) = env::var("FGPL_CXX_OUT_DIR") {
        let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
        let cxx_root = out_dir.join("cxxbridge");
        let dest_dir = PathBuf::from(dest);
        let _ = fs::create_dir_all(dest_dir.join("rust"));
        let header = cxx_root.join("include/fgpl-app-bridge/src/lib.rs.h");
        let source = cxx_root.join("sources/fgpl-app-bridge/src/lib.rs.cc");
        let cxx_h = cxx_root.join("include/rust/cxx.h");
        if header.exists() {
            let _ = fs::copy(&header, dest_dir.join("fgpl_bridge.h"));
        }
        if source.exists() {
            let _ = fs::copy(&source, dest_dir.join("fgpl_bridge.cc"));
        }
        if cxx_h.exists() {
            let _ = fs::copy(&cxx_h, dest_dir.join("rust/cxx.h"));
        }
    }

    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=../../cpp_bridge/include/fgpl_host_callbacks.h");
}
