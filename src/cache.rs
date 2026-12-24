use crate::codegen;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const VERSION: &str = "rune-0.9.0";

static BUILD_ID: AtomicU64 = AtomicU64::new(0);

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

pub fn build(
    source: &str,
    cache_dir: &Path,
    no_cache: bool,
    runtime_version: &str,
) -> Result<Build, String> {
    let flags = crate::hardware::Profile::detect().clang_flags();
    let directory = cache_dir.join(key(source, runtime_version, &compiler_id(), &flags));

    let binary = directory.join(program_name());
    if !no_cache && binary.is_file() {
        return Ok(Build {
            binary,
            from_cache: true,
        });
    }
    let items = crate::parser::parse(source)?;
    if crate::ast::needs_interpreter(&items) {
        return Err("rune: this source runs in the interpreter".to_string());
    }
    let ir = codegen::try_emit_ir(&items)
        .ok_or_else(|| "rune: this source runs in the interpreter".to_string())?;
    let staging = staging_directory(&directory);
    std::fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
    let result = compile_into(&staging, &ir, &flags).and_then(|staged| publish(&staged, &binary));
    let _ = std::fs::remove_dir_all(&staging);
    result.map(|()| Build {
        binary,
        from_cache: false,
    })
}

fn staging_directory(directory: &Path) -> PathBuf {
    let id = BUILD_ID.fetch_add(1, Ordering::Relaxed);
    directory.join(format!("build-{}-{id}", std::process::id()))
}

/// Compile `source` into an anonymous memfd, caching only LLVM IR on disk.
#[cfg(target_os = "linux")]
pub fn build_in_memory(
    source: &str,
    cache_dir: &Path,
    no_cache: bool,
    runtime_version: &str,
) -> Result<std::fs::File, String> {
    let flags = crate::hardware::Profile::detect().clang_flags();
    let directory = cache_dir.join(key(source, runtime_version, &compiler_id(), &flags));
    let ir_path = directory.join("program.ll");
    let ir = if !no_cache && ir_path.is_file() {
        std::fs::read_to_string(&ir_path)
            .map_err(|error| format!("cannot read {}: {error}", ir_path.display()))?
    } else {
        let items = crate::parser::parse(source)?;
        if crate::ast::needs_interpreter(&items) {
            return Err("rune: this source runs in the interpreter".to_string());
        }
        let ir = codegen::try_emit_ir(&items)
            .ok_or_else(|| "rune: this source runs in the interpreter".to_string())?;
        if !no_cache {
            std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
            std::fs::write(&ir_path, &ir)
                .map_err(|error| format!("cannot write {}: {error}", ir_path.display()))?;
        }
        ir
    };
    let file = crate::memfd::create()?;
    compile_ir_into(&ir, &crate::memfd::output_path(&file), &flags)?;
    Ok(file)
}

#[cfg(target_os = "linux")]
fn compile_ir_into(ir: &str, output: &str, flags: &[String]) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = Command::new("clang")
        .args(flags)
        .arg("-Wno-override-module")
        .arg("-x")
        .arg("ir")
        .arg("-o")
        .arg(output)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run clang: {error}"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or("cannot pass the LLVM IR to clang".to_string())?;
    let result = stdin
        .write_all(ir.as_bytes())
        .and_then(|()| stdin.flush())
        .and_then(|()| {
            drop(stdin);
            child.wait_with_output()
        })
        .map_err(|error| format!("cannot compile the LLVM IR: {error}"))?;
    if !result.status.success() {
        let stderr = String::from_utf8_lossy(&result.stderr);
        let detail = stderr
            .lines()
            .find(|line| line.contains("error:"))
            .unwrap_or("clang failed to compile the generated IR")
            .trim();
        return Err(format!("native build failed: {detail}"));
    }
    Ok(())
}

fn compile_into(directory: &Path, ir: &str, flags: &[String]) -> Result<PathBuf, String> {
    let ir_path = directory.join("program.ll");
    let binary = directory.join(program_name());
    std::fs::write(&ir_path, ir).map_err(|error| error.to_string())?;
    let output = Command::new("clang")
        .args(flags)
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

fn publish(staged: &Path, binary: &Path) -> Result<(), String> {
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
fn compiler_id() -> String {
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

fn key(source: &str, runtime_version: &str, compiler: &str, flags: &[String]) -> String {
    let mut hasher = DefaultHasher::new();
    VERSION.hash(&mut hasher);
    runtime_version.hash(&mut hasher);
    compiler.hash(&mut hasher);
    flags.join(" ").hash(&mut hasher);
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
            key("print(1)\n", "3.12.7", "compiler-a", &["-O2".to_string()]),
            key("print(1)\n", "3.12.7", "compiler-b", &["-O2".to_string()])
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
            key("print(1)\n", "3.12.7", "compiler-a", &["-O2".to_string()]),
            key("print(1)\n", "3.12.7", "compiler-a", &["-O2".to_string()])
        );
    }

    #[test]
    fn test_key_changes_with_the_source() {
        assert_ne!(
            key("print(1)\n", "3.12.7", "compiler-a", &["-O2".to_string()]),
            key("print(2)\n", "3.12.7", "compiler-a", &["-O2".to_string()])
        );
    }

    #[test]
    fn test_key_changes_with_the_runtime_version() {
        assert_ne!(
            key("print(1)\n", "3.12.7", "compiler-a", &["-O2".to_string()]),
            key("print(1)\n", "3.13.0", "compiler-a", &["-O2".to_string()])
        );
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
    fn test_build_declines_unknown_function_calls() {
        let dir = temporary_dir("unknown-call");
        let Err(error) = build("pint(1)\n", &dir, false, "3.12.7") else {
            panic!("expected a decline");
        };
        assert!(error.contains("runs in the interpreter"), "{error}");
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

    #[test]
    fn test_key_changes_with_the_hardware_tuning() {
        assert_ne!(
            key("print(1)\n", "3.12.7", "compiler-a", &["-O2".to_string()]),
            key(
                "print(1)\n",
                "3.12.7",
                "compiler-a",
                &["-O3".to_string(), "-march=native".to_string()]
            )
        );
    }
}
