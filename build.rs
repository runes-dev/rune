use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_PYTHON_BRIDGE").is_none() {
        return;
    }
    println!("cargo:rerun-if-env-changed=PYO3_PYTHON");
    let python = std::fs::canonicalize(python())
        .unwrap_or_else(|error| panic!("cannot resolve the pinned Python runtime: {error}"));
    let root = runtime_root(&python);
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let library = if target_os == "windows" {
        root.join("libs")
    } else {
        root.join("lib")
    };
    println!("cargo:rustc-link-search=native={}", library.display());
    if target_os == "macos" {
        for path in runtime_paths("@loader_path") {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
        }
    } else if target_os != "windows" {
        for path in runtime_paths("$ORIGIN") {
            println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
        }
    }
    println!("cargo:rustc-env=RUNE_BUILD_PYTHON={}", python.display());
}

/// The runtime library sits next to the release binary, above the Cargo
/// artifact directory on recent Cargo versions, and under `/usr/lib/rune` in
/// the Debian package.
fn runtime_paths(origin: &str) -> [String; 4] {
    [
        format!("{origin}/../runtime/lib"),
        format!("{origin}/../../runtime/lib"),
        format!("{origin}/../../../../../runtime/lib"),
        format!("{origin}/../lib/rune/runtime/lib"),
    ]
}

fn python() -> PathBuf {
    if let Some(value) = std::env::var_os("PYO3_PYTHON") {
        let python = PathBuf::from(value);
        assert!(
            python.is_file(),
            "PYO3_PYTHON does not name a file: {}",
            python.display()
        );
        return python;
    }
    let pinned = if cfg!(windows) {
        PathBuf::from("target/runtime/python.exe")
    } else {
        PathBuf::from("target/runtime/bin/python3")
    };
    assert!(
        pinned.is_file(),
        "the python-bridge feature needs the pinned runtime at {} or PYO3_PYTHON pointing at \
         it; fetch it with `python3 -m scripts.release.runtime --out-dir target/runtime`",
        pinned.display()
    );
    pinned
}

fn runtime_root(python: &Path) -> PathBuf {
    let directory = python.parent().expect("the Python path has no directory");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        directory.to_path_buf()
    } else {
        directory
            .parent()
            .expect("the Python path has no runtime root")
            .to_path_buf()
    }
}
