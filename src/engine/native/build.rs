use crate::helpers::cache::{
    compile_into, compiler_id, key, program_name, publish, staging_directory,
};
use std::path::{Path, PathBuf};

pub struct Build {
    pub binary: PathBuf,
    pub from_cache: bool,
}

pub fn build(
    source: &str,
    cache_dir: &Path,
    no_cache: bool,
    runtime_version: &str,
) -> Result<Build, String> {
    let directory = cache_dir.join(key(source, runtime_version, &compiler_id()));
    let binary = directory.join(program_name());
    if !no_cache && binary.is_file() {
        return Ok(Build {
            binary,
            from_cache: true,
        });
    }
    let items = crate::core::syntax::parser::parse(source)?;
    if crate::core::syntax::ast::needs_interpreter(&items) {
        return Err("rune: this source runs in the interpreter".to_string());
    }
    let ir = crate::engine::native::try_emit_ir(&items)
        .ok_or_else(|| "rune: this source runs in the interpreter".to_string())?;
    let staging = staging_directory(&directory);
    std::fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
    let result = compile_into(&staging, &ir).and_then(|staged| publish(&staged, &binary));
    let _ = std::fs::remove_dir_all(&staging);
    result.map(|()| Build {
        binary,
        from_cache: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rune-build-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn test_build_hits_the_cache_on_the_second_call() {
        let dir = temporary_dir("hit");
        let source = "print(7)\n";
        assert!(!build(source, &dir, false, "3.12.7").unwrap().from_cache);
        assert!(build(source, &dir, false, "3.12.7").unwrap().from_cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_reports_a_native_build_error() {
        let dir = temporary_dir("native-error");
        let Err(error) = build("pint(1)\n", &dir, false, "3.12.7") else {
            panic!("expected a native build error");
        };
        assert!(error.starts_with("native build failed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_survives_concurrent_calls() {
        let dir = temporary_dir("concurrent");
        let source = "print(7)\n";
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let dir = dir.clone();
                std::thread::spawn(move || {
                    build(source, &dir, false, "3.12.7").map(|build| build.binary)
                })
            })
            .collect();
        let binaries: Vec<PathBuf> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap().unwrap())
            .collect();
        assert!(binaries.iter().all(|binary| binary.is_file()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_publish_keeps_a_published_binary() {
        let dir = temporary_dir("publish-existing");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("program"), b"binary").unwrap();
        assert!(publish(&dir.join("missing"), &dir.join("program")).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_publish_reports_a_missing_staged_binary() {
        let dir = temporary_dir("publish-missing");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(publish(&dir.join("missing"), &dir.join("program")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_rejects_invalid_source() {
        let dir = temporary_dir("invalid");
        assert!(build("def f(\n", &dir, false, "3.12.7").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
