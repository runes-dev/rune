use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Once;

pub const VERSION_SCRIPT: &str =
    "import sys; print('.'.join(str(part) for part in sys.version_info[:3]))";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Override,
    Project,
    Embedded,
    Host,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub path: PathBuf,
    pub origin: Origin,
    pub version: String,
}

pub fn host_python() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

pub fn embedded_runtime() -> Option<PathBuf> {
    embedded_runtime_at(&std::env::current_exe().ok()?)
}

/// The archive and installer layouts keep the runtime next to the binary. The
/// Debian package installs it under `/usr/lib/rune`, so `/usr/bin/rune` reads
/// `/usr/lib/rune/runtime`.
pub fn embedded_runtime_at(executable: &Path) -> Option<PathBuf> {
    let root = executable.parent()?.parent()?;
    let versioned = root
        .join("versions")
        .join(env!("CARGO_PKG_VERSION"))
        .join("runtime");
    [
        root.join("runtime"),
        versioned,
        root.join("lib").join("rune").join("runtime"),
    ]
    .iter()
    .find_map(|directory| runtime_executable(directory))
}

fn runtime_executable(root: &Path) -> Option<PathBuf> {
    let candidate = if cfg!(windows) {
        root.join("python.exe")
    } else {
        root.join("bin").join("python3")
    };
    candidate.is_file().then_some(candidate)
}

pub fn resolve() -> Result<Runtime, String> {
    resolve_from_project(
        std::env::var("RUNE_PYTHON").ok(),
        project_python(),
        embedded_runtime(),
        Path::new(host_python()),
    )
}

pub fn resolve_from(
    override_value: Option<String>,
    embedded: Option<PathBuf>,
    host: &Path,
) -> Result<Runtime, String> {
    resolve_from_project(override_value, None, embedded, host)
}

pub fn resolve_from_project(
    override_value: Option<String>,
    project: Option<PathBuf>,
    embedded: Option<PathBuf>,
    host: &Path,
) -> Result<Runtime, String> {
    if let Some(value) = override_value.filter(|value| !value.trim().is_empty()) {
        return runtime(PathBuf::from(value), Origin::Override);
    }
    if let Some(path) = project {
        return runtime(path, Origin::Project);
    }
    if let Some(path) = embedded {
        return runtime(path, Origin::Embedded);
    }
    runtime(host.to_path_buf(), Origin::Host)
}

fn project_python() -> Option<PathBuf> {
    let directory = std::env::current_dir().ok()?;
    let root = crate::venv::find_root(&directory)?;
    crate::venv::python_executable(&root)
}

fn runtime(path: PathBuf, origin: Origin) -> Result<Runtime, String> {
    let version = match version_from_tree(&path) {
        Some(version) => version,
        None => version_of_origin(&path, origin)?,
    };
    Ok(Runtime {
        path,
        origin,
        version,
    })
}

fn version_from_tree(path: &Path) -> Option<String> {
    let path = std::fs::canonicalize(path).ok()?;
    let parent = path.parent()?;
    let root = if parent.file_name()? == "bin" {
        parent.parent()?
    } else {
        parent
    };
    let lib = root.join("lib");
    let mut major_minor = None;
    for entry in std::fs::read_dir(&lib).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(patch) = name.strip_prefix("python3.") else {
            continue;
        };
        if !patch.is_empty() && patch.chars().all(|character| character.is_ascii_digit()) {
            major_minor = Some(format!("3.{patch}"));
        }
    }
    let major_minor = major_minor?;
    let directory = lib.join(format!("python{major_minor}"));
    for entry in std::fs::read_dir(&directory).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !(name.starts_with("_sysconfig_vars__") && name.ends_with(".json")) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let marker = "\"py_version\": \"";
        let Some(start) = text.find(marker) else {
            continue;
        };
        let rest = &text[start + marker.len()..];
        let Some(end) = rest.find('"') else {
            continue;
        };
        let version = &rest[..end];
        if version.starts_with(&format!("{major_minor}.")) && valid_version(version) {
            return Some(version.to_string());
        }
    }
    None
}

pub fn version_of(path: &Path) -> Result<String, String> {
    version_of_origin(path, Origin::Override)
}

fn version_of_origin(path: &Path, origin: Origin) -> Result<String, String> {
    let mut command = Command::new(path);
    command.args(["-c", VERSION_SCRIPT]);
    if origin == Origin::Project {
        command.env_remove("PYTHONHOME");
    }
    let output = command
        .output()
        .map_err(|error| format!("rune: cannot start Python at {}: {error}", path.display()))?;
    if !output.status.success() {
        return Err(format!(
            "rune: {} is not a usable Python interpreter",
            path.display()
        ));
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !valid_version(&version) {
        return Err(format!(
            "rune: {} printed no valid Python version",
            path.display()
        ));
    }
    Ok(version)
}

pub fn valid_version(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()))
}

pub fn interpreter() -> Result<PathBuf, String> {
    resolve().map(|runtime| runtime.path)
}

pub fn cache_version() -> String {
    resolve()
        .map(|runtime| runtime.version)
        .unwrap_or_else(|_| "unresolved".to_string())
}

pub fn fallback_warning(runtime: &Runtime) -> Option<String> {
    if runtime.origin != Origin::Host {
        return None;
    }
    Some(format!(
        "rune: using the host Python {} at {}; set RUNE_PYTHON to pin a runtime",
        runtime.version,
        runtime.path.display()
    ))
}

pub fn warn_fallback(runtime: &Runtime) {
    let Some(message) = fallback_warning(runtime) else {
        return;
    };
    static WARNING: Once = Once::new();
    WARNING.call_once(|| eprintln!("{message}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary_dir(label: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("rune-runtime-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_executable(path: &Path, body: &str) {
        let temporary = path.with_extension("tmp");
        std::fs::write(&temporary, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::rename(&temporary, path).unwrap();
    }

    fn stub(directory: &Path, name: &str, version: &str) -> PathBuf {
        if cfg!(windows) {
            let path = directory.join(format!("{name}.bat"));
            write_executable(&path, &format!("@echo {version}\r\n"));
            path
        } else {
            let path = directory.join(name);
            write_executable(&path, &format!("#!/bin/sh\necho {version}\n"));
            path
        }
    }

    fn failing_stub(directory: &Path, name: &str) -> PathBuf {
        if cfg!(windows) {
            let path = directory.join(format!("{name}.bat"));
            write_executable(&path, "@exit /b 1\r\n");
            path
        } else {
            let path = directory.join(name);
            write_executable(&path, "#!/bin/sh\nexit 1\n");
            path
        }
    }

    #[test]
    fn test_version_from_tree_reads_the_sysconfig_version() {
        let directory = temporary_dir("tree-version");
        let bin = directory.join("bin");
        let lib = directory.join("lib").join("python3.14");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(bin.join("python3"), "").unwrap();
        std::fs::write(
            lib.join("_sysconfig_vars__test.json"),
            "{\"py_version\": \"3.14.10\", \"py_version_short\": \"3.14\"}",
        )
        .unwrap();
        assert_eq!(
            version_from_tree(&bin.join("python3")),
            Some("3.14.10".to_string())
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_version_from_tree_returns_none_without_the_sysconfig_file() {
        let directory = temporary_dir("tree-no-sysconfig");
        let bin = directory.join("bin");
        let lib = directory.join("lib").join("python3.14");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(bin.join("python3"), "").unwrap();
        assert_eq!(version_from_tree(&bin.join("python3")), None);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_reads_the_tree_version_without_running_python() {
        let directory = temporary_dir("tree-resolve");
        let bin = directory.join("bin");
        let lib = directory.join("lib").join("python3.14");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&lib).unwrap();
        let embedded = bin.join("python3");
        write_executable(&embedded, "#!/bin/sh\nexit 1\n");
        std::fs::write(
            lib.join("_sysconfig_vars__test.json"),
            "{\"py_version\": \"3.14.10\"}",
        )
        .unwrap();
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from(None, Some(embedded), &host).unwrap();
        assert_eq!(runtime.origin, Origin::Embedded);
        assert_eq!(runtime.version, "3.14.10");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_prefers_the_override() {
        let directory = temporary_dir("override");
        let override_path = stub(&directory, "override-python", "3.11.9");
        let embedded = stub(&directory, "embedded-python", "3.12.7");
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from(
            Some(override_path.to_string_lossy().into_owned()),
            Some(embedded),
            &host,
        )
        .unwrap();
        assert_eq!(runtime.origin, Origin::Override);
        assert_eq!(runtime.version, "3.11.9");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_prefers_at_rune_over_embedded() {
        let directory = temporary_dir("at-rune");
        let project = stub(&directory, "at-rune-python", "3.12.8");
        let embedded = stub(&directory, "embedded-python", "3.12.7");
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from_project(None, Some(project), Some(embedded), &host).unwrap();
        assert_eq!(runtime.origin, Origin::Project);
        assert_eq!(runtime.version, "3.12.8");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_prefers_override_over_at_rune() {
        let directory = temporary_dir("at-rune-override");
        let override_path = stub(&directory, "override-python", "3.11.9");
        let project = stub(&directory, "at-rune-python", "3.12.8");
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from_project(
            Some(override_path.to_string_lossy().into_owned()),
            Some(project),
            None,
            &host,
        )
        .unwrap();
        assert_eq!(runtime.origin, Origin::Override);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_uses_the_embedded_runtime_without_an_override() {
        let directory = temporary_dir("embedded");
        let embedded = stub(&directory, "embedded-python", "3.12.7");
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from(None, Some(embedded), &host).unwrap();
        assert_eq!(runtime.origin, Origin::Embedded);
        assert_eq!(runtime.version, "3.12.7");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_falls_back_to_the_host() {
        let directory = temporary_dir("host");
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from(None, None, &host).unwrap();
        assert_eq!(runtime.origin, Origin::Host);
        assert_eq!(runtime.version, "3.13.0");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_ignores_an_empty_override() {
        let directory = temporary_dir("empty-override");
        let embedded = stub(&directory, "embedded-python", "3.12.7");
        let host = stub(&directory, "host-python", "3.13.0");
        let runtime = resolve_from(Some("  ".to_string()), Some(embedded), &host).unwrap();
        assert_eq!(runtime.origin, Origin::Embedded);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_resolve_reports_a_missing_override() {
        let directory = temporary_dir("missing-override");
        let missing = directory.join("missing-python");
        let host = stub(&directory, "host-python", "3.13.0");
        let error =
            resolve_from(Some(missing.to_string_lossy().into_owned()), None, &host).unwrap_err();
        assert!(error.contains("cannot start Python"));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_embedded_runtime_uses_the_sibling_runtime_directory() {
        let directory = temporary_dir("embedded-layout");
        let executable = directory.join("bin").join("rune");
        let runtime = if cfg!(windows) {
            directory.join("runtime").join("python.exe")
        } else {
            directory.join("runtime").join("bin").join("python3")
        };
        std::fs::create_dir_all(runtime.parent().unwrap()).unwrap();
        std::fs::write(&runtime, b"binary").unwrap();
        assert_eq!(embedded_runtime_at(&executable), Some(runtime));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_embedded_runtime_uses_the_versioned_layout_under_bin() {
        let directory = temporary_dir("embedded-versioned-layout");
        let executable = directory.join("bin").join("rune");
        let runtime = directory
            .join("versions")
            .join(env!("CARGO_PKG_VERSION"))
            .join("runtime");
        let python = if cfg!(windows) {
            runtime.join("python.exe")
        } else {
            runtime.join("bin").join("python3")
        };
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, b"binary").unwrap();
        assert_eq!(embedded_runtime_at(&executable), Some(python));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_embedded_runtime_prefers_the_sibling_layout() {
        let directory = temporary_dir("embedded-sibling-first");
        let executable = directory.join("bin").join("rune");
        let sibling = directory.join("runtime");
        let versioned = directory
            .join("versions")
            .join(env!("CARGO_PKG_VERSION"))
            .join("runtime");
        let sibling_python = if cfg!(windows) {
            sibling.join("python.exe")
        } else {
            sibling.join("bin").join("python3")
        };
        let versioned_python = if cfg!(windows) {
            versioned.join("python.exe")
        } else {
            versioned.join("bin").join("python3")
        };
        for python in [&sibling_python, &versioned_python] {
            std::fs::create_dir_all(python.parent().unwrap()).unwrap();
            std::fs::write(python, b"binary").unwrap();
        }
        assert_eq!(embedded_runtime_at(&executable), Some(sibling_python));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_embedded_runtime_uses_the_debian_layout() {
        let directory = temporary_dir("embedded-debian-layout");
        let executable = directory.join("bin").join("rune");
        let runtime = directory.join("lib").join("rune").join("runtime");
        let python = if cfg!(windows) {
            runtime.join("python.exe")
        } else {
            runtime.join("bin").join("python3")
        };
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, b"binary").unwrap();
        assert_eq!(embedded_runtime_at(&executable), Some(python));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_embedded_runtime_is_absent_without_the_file() {
        let directory = temporary_dir("embedded-absent");
        let executable = directory.join("bin").join("rune");
        assert_eq!(embedded_runtime_at(&executable), None);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_version_of_reads_the_runtime_version() {
        let directory = temporary_dir("version");
        let python = stub(&directory, "python", "3.12.7");
        assert_eq!(version_of(&python).unwrap(), "3.12.7");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_version_of_rejects_a_failing_runtime() {
        let directory = temporary_dir("version-failing");
        let python = failing_stub(&directory, "python");
        assert!(version_of(&python).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_version_of_rejects_a_missing_runtime() {
        let directory = temporary_dir("version-missing");
        assert!(version_of(&directory.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn test_valid_version_accepts_a_release_triple() {
        assert!(valid_version("3.12.7"));
    }

    #[test]
    fn test_valid_version_rejects_a_short_value() {
        assert!(!valid_version("3.12"));
    }

    #[test]
    fn test_valid_version_rejects_a_suffix() {
        assert!(!valid_version("3.12.7rc1"));
    }

    #[test]
    fn test_fallback_warning_names_the_host_runtime() {
        let runtime = Runtime {
            path: PathBuf::from("python3"),
            origin: Origin::Host,
            version: "3.13.0".to_string(),
        };
        let message = fallback_warning(&runtime).unwrap();
        assert!(message.contains("using the host Python 3.13.0"));
    }

    #[test]
    fn test_fallback_warning_is_silent_for_the_embedded_runtime() {
        let runtime = Runtime {
            path: PathBuf::from("runtime/bin/python3"),
            origin: Origin::Embedded,
            version: "3.12.7".to_string(),
        };
        assert_eq!(fallback_warning(&runtime), None);
    }

    #[test]
    fn test_fallback_warning_is_silent_for_the_override() {
        let runtime = Runtime {
            path: PathBuf::from("python3"),
            origin: Origin::Override,
            version: "3.12.7".to_string(),
        };
        assert_eq!(fallback_warning(&runtime), None);
    }
}
