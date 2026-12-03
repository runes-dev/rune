//! Helpers shared by the command line test binaries.
//!
//! With the `python-bridge` feature the rune binary links the pinned
//! interpreter, so a copy outside the build tree needs the shared library that
//! a release archive ships under `runtime`. The other targets have no such
//! dependency: Windows finds `python314.dll` on PATH and a build without the
//! feature links no interpreter at all.

use std::path::Path;

/// Link the pinned runtime library where the rpath of the copied binary looks.
#[cfg(all(feature = "python-bridge", unix))]
pub fn link_runtime(directory: &Path) {
    let python = std::path::PathBuf::from(env!("RUNE_BUILD_PYTHON"));
    let root = python.parent().and_then(Path::parent).unwrap();
    let library = directory.join("runtime").join("lib");
    std::fs::create_dir_all(library.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(root.join("lib"), &library).unwrap();
}

#[cfg(not(all(feature = "python-bridge", unix)))]
pub fn link_runtime(_directory: &Path) {}
