pub mod python;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const VERSION: &str = "rune-0.9.0";

static BUILD_ID: AtomicU64 = AtomicU64::new(0);

pub fn user_cache_dir() -> PathBuf {
    if cfg!(windows) {
        return windows_cache_dir(
            std::env::var("LOCALAPPDATA").ok(),
            std::env::var("USERPROFILE").ok(),
        );
    }
    unix_cache_dir(
        std::env::var("XDG_CACHE_HOME").ok(),
        std::env::var("HOME").ok(),
    )
}

pub fn unix_cache_dir(xdg: Option<String>, home: Option<String>) -> PathBuf {
    if let Some(base) = xdg {
        return PathBuf::from(base).join("rune");
    }
    PathBuf::from(home.unwrap_or_else(|| ".".to_string()))
        .join(".cache")
        .join("rune")
}

pub fn windows_cache_dir(local: Option<String>, profile: Option<String>) -> PathBuf {
    let base = local.or(profile).unwrap_or_else(|| ".".to_string());
    PathBuf::from(base).join("rune").join("cache")
}

pub fn program_name() -> &'static str {
    if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    }
}

pub fn staging_directory(directory: &Path) -> PathBuf {
    let id = BUILD_ID.fetch_add(1, Ordering::Relaxed);
    directory.join(format!("build-{}-{id}", std::process::id()))
}

pub fn compile_into(directory: &Path, ir: &str) -> Result<PathBuf, String> {
    let ir_path = directory.join("program.ll");
    let binary = directory.join(program_name());
    std::fs::write(&ir_path, ir).map_err(|error| error.to_string())?;
    let output = Command::new("clang")
        .arg("-O2")
        .arg("-Wno-override-module")
        .arg("-o")
        .arg(&binary)
        .arg(&ir_path)
        .output()
        .map_err(|error| format!("cannot run clang: {error}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr
            .lines()
            .find(|line| line.contains("error:"))
            .unwrap_or("clang failed to compile the generated IR")
            .trim();
        return Err(format!("native build failed: {detail}"));
    }
    Ok(binary)
}

pub fn publish(staged: &Path, binary: &Path) -> Result<(), String> {
    if std::fs::rename(staged, binary).is_ok() {
        return Ok(());
    }
    if binary.is_file() {
        return Ok(());
    }
    Err(format!(
        "cannot publish the native binary to {}",
        binary.display()
    ))
}

/// Identity of the running compiler binary, so a rebuild never reuses
/// a binary produced by an older code generator.
pub fn compiler_id() -> String {
    let Ok(executable) = std::env::current_exe() else {
        return "unknown".to_string();
    };
    match std::fs::metadata(&executable) {
        Ok(metadata) => {
            let modified = metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_nanos())
                .unwrap_or_default();
            format!("{}:{modified}:{}", executable.display(), metadata.len())
        }
        Err(_) => executable.display().to_string(),
    }
}

pub fn key(source: &str, runtime_version: &str, compiler: &str) -> String {
    let mut hasher = DefaultHasher::new();
    VERSION.hash(&mut hasher);
    runtime_version.hash(&mut hasher);
    compiler.hash(&mut hasher);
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
    fn test_key_changes_with_the_compiler_build() {
        assert_ne!(
            key("print(1)\n", "3.12.7", "compiler-a"),
            key("print(1)\n", "3.12.7", "compiler-b")
        );
    }

    #[test]
    fn test_compiler_id_is_not_empty() {
        assert!(!compiler_id().is_empty());
    }

    #[test]
    fn test_unix_cache_dir_prefers_xdg() {
        let directory = unix_cache_dir(Some("/xdg".to_string()), Some("/home".to_string()));
        assert_eq!(directory, PathBuf::from("/xdg/rune"));
    }

    #[test]
    fn test_unix_cache_dir_uses_home_without_xdg() {
        let directory = unix_cache_dir(None, Some("/home".to_string()));
        assert_eq!(directory, PathBuf::from("/home/.cache/rune"));
    }

    #[test]
    fn test_windows_cache_dir_uses_local_app_data() {
        let directory = windows_cache_dir(Some("C:/AppData".to_string()), None);
        assert_eq!(directory, PathBuf::from("C:/AppData/rune/cache"));
    }

    #[test]
    fn test_windows_cache_dir_falls_back_to_the_profile() {
        let directory = windows_cache_dir(None, Some("C:/Users/me".to_string()));
        assert_eq!(directory, PathBuf::from("C:/Users/me/rune/cache"));
    }

    #[test]
    fn test_program_name_uses_exe_on_windows() {
        let expected = if cfg!(windows) {
            "program.exe"
        } else {
            "program"
        };
        assert_eq!(program_name(), expected);
    }

    #[test]
    fn test_key_is_stable_for_the_same_source() {
        assert_eq!(
            key("print(1)\n", "3.12.7", "compiler-a"),
            key("print(1)\n", "3.12.7", "compiler-a")
        );
    }

    #[test]
    fn test_key_changes_with_the_source() {
        assert_ne!(
            key("print(1)\n", "3.12.7", "compiler-a"),
            key("print(2)\n", "3.12.7", "compiler-a")
        );
    }

    #[test]
    fn test_key_changes_with_the_runtime_version() {
        assert_ne!(
            key("print(1)\n", "3.12.7", "compiler-a"),
            key("print(1)\n", "3.13.0", "compiler-a")
        );
    }
}
