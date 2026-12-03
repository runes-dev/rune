use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var_os("CARGO_FEATURE_PYTHON_BRIDGE").is_none() {
        return;
    }
    println!("cargo:rerun-if-env-changed=PYO3_PYTHON");
    let python = python();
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
    let value = std::env::var_os("PYO3_PYTHON").unwrap_or_else(|| {
        panic!(
            "the python-bridge feature needs PYO3_PYTHON pointing at the pinned runtime, for \
             example `PYO3_PYTHON=$PWD/target/runtime/bin/python3 cargo test --features \
             python-bridge`"
        )
    });
    let python = PathBuf::from(value);
    if !python.is_file() {
        panic!("PYO3_PYTHON does not name a file: {}", python.display());
    }
    python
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
