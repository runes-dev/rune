use crate::codegen;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;

const VERSION: &str = "rune-0.2.1";

pub struct Build {
    pub binary: PathBuf,
    pub from_cache: bool,
}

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

fn unix_cache_dir(xdg: Option<String>, home: Option<String>) -> PathBuf {
    if let Some(base) = xdg {
        return PathBuf::from(base).join("rune");
    }
    PathBuf::from(home.unwrap_or_else(|| ".".to_string()))
        .join(".cache")
        .join("rune")
}

fn windows_cache_dir(local: Option<String>, profile: Option<String>) -> PathBuf {
    let base = local.or(profile).unwrap_or_else(|| ".".to_string());
    PathBuf::from(base).join("rune").join("cache")
}

fn program_name() -> &'static str {
    if cfg!(windows) {
        "program.exe"
    } else {
        "program"
    }
}

pub fn build(source: &str, cache_dir: &Path, no_cache: bool) -> Result<Build, String> {
    let directory = cache_dir.join(key(source));
    let binary = directory.join(program_name());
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
    fn test_build_reports_a_native_build_error() {
        let dir = temporary_dir("native-error");
        let Err(error) = build("pint(1)\n", &dir, false) else {
            panic!("expected a native build error");
        };
        assert!(error.starts_with("native build failed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_rejects_invalid_source() {
        let dir = temporary_dir("invalid");
        assert!(build("def f(\n", &dir, false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
