use crate::codegen;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = "rune-0.1.0";

pub struct Build {
    pub binary: PathBuf,
    pub from_cache: bool,
}

pub fn user_cache_dir() -> PathBuf {
    if let Ok(base) = std::env::var("XDG_CACHE_HOME") {
        return PathBuf::from(base).join("rune");
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".cache").join("rune")
}

pub fn build(source: &str, cache_dir: &Path, no_cache: bool) -> Result<Build, String> {
    let directory = cache_dir.join(key(source));
    let binary = directory.join("program");
    if !no_cache && binary.is_file() {
        return Ok(Build {
            binary,
            from_cache: true,
        });
    }
    let ir = codegen::emit_ir(&crate::parser::parse(source)?);
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let ir_path = directory.join("program.ll");
    std::fs::write(&ir_path, &ir).map_err(|error| error.to_string())?;
    let status = Command::new("clang")
        .arg("-O2")
        .arg("-Wno-override-module")
        .arg("-o")
        .arg(&binary)
        .arg(&ir_path)
        .status()
        .map_err(|error| format!("cannot run clang: {error}"))?;
    if !status.success() {
        return Err("clang failed to compile the generated IR".to_string());
    }
    Ok(Build {
        binary,
        from_cache: false,
    })
}

fn key(source: &str) -> String {
    let mut hasher = DefaultHasher::new();
    VERSION.hash(&mut hasher);
    source.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_dir(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rune-cache-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn test_key_is_stable_for_the_same_source() {
        assert_eq!(key("print(1)\n"), key("print(1)\n"));
    }

    #[test]
    fn test_key_changes_with_the_source() {
        assert_ne!(key("print(1)\n"), key("print(2)\n"));
    }

    #[test]
    fn test_build_hits_the_cache_on_the_second_call() {
        let dir = temporary_dir("hit");
        let source = "print(7)\n";
        assert!(!build(source, &dir, false).unwrap().from_cache);
        assert!(build(source, &dir, false).unwrap().from_cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_rejects_invalid_source() {
        let dir = temporary_dir("invalid");
        assert!(build("def f(\n", &dir, false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
