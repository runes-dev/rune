use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, OnceLock};

mod support;

struct Project(PathBuf);

impl Deref for Project {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Project {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(label: &str) -> Project {
    let directory =
        std::env::temp_dir().join(format!("rune-python-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    Project(directory)
}

fn execution_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn write_executable(path: &Path, body: &str) {
    let _guard = execution_lock().lock().unwrap();
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::rename(&temporary, path).unwrap();
}

fn stub_python(directory: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join("fake-python.bat");
        write_executable(
            &path,
            "@if \"%1\"==\"-c\" echo 3.12.7\r\n@if \"%1\"==\"--version\" echo Python 3.12.7\r\n@if \"%1\"==\"--fail\" exit /b 7\r\n",
        );
        path
    } else {
        let path = directory.join("fake-python");
        write_executable(
            &path,
            "#!/bin/sh\nif [ \"$1\" = \"-c\" ]; then echo 3.12.7; elif [ \"$1\" = \"--version\" ]; then echo \"Python 3.12.7\"; elif [ \"$1\" = \"--fail\" ]; then exit 7; fi\n",
        );
        path
    }
}

fn run(directory: &Path, arguments: &[&str], rune_python: Option<&Path>) -> Output {
    run_executable(
        Path::new(env!("CARGO_BIN_EXE_rune")),
        directory,
        arguments,
        rune_python,
    )
}

fn run_executable(
    executable: &Path,
    directory: &Path,
    arguments: &[&str],
    rune_python: Option<&Path>,
) -> Output {
    let _guard = execution_lock().lock().unwrap();
    let mut command = Command::new(executable);
    command.args(arguments).current_dir(directory);
    match rune_python {
        Some(path) => command.env("RUNE_PYTHON", path),
        None => command.env_remove("RUNE_PYTHON"),
    };
    command.output().unwrap()
}

fn copy_rune(directory: &Path) -> PathBuf {
    let name = if cfg!(windows) { "rune.exe" } else { "rune" };
    let executable = directory.join("bin").join(name);
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    let _guard = execution_lock().lock().unwrap();
    let temporary = executable.with_extension("tmp");
    std::fs::copy(env!("CARGO_BIN_EXE_rune"), &temporary).unwrap();
    std::fs::rename(&temporary, &executable).unwrap();
    support::link_runtime(directory);
    executable
}

#[cfg(all(feature = "python-bridge", unix))]
fn versioned_rune(directory: &Path) -> PathBuf {
    let version_dir = directory.join("versions").join(env!("CARGO_PKG_VERSION"));
    let executable = version_dir.join("bin").join("rune");
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    let _guard = execution_lock().lock().unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_rune"), &executable).unwrap();
    let python = PathBuf::from(env!("RUNE_BUILD_PYTHON"));
    let runtime = python.parent().and_then(Path::parent).unwrap();
    std::os::unix::fs::symlink(runtime, version_dir.join("runtime")).unwrap();
    let launcher = directory.join("bin").join("rune");
    std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&executable, &launcher).unwrap();
    launcher
}

#[cfg(unix)]
fn embedded_rune(directory: &Path, version: &str) -> PathBuf {
    let executable = copy_rune(directory);
    let python = directory.join("runtime").join("bin").join("python3");
    std::fs::create_dir_all(python.parent().unwrap()).unwrap();
    write_executable(
        &python,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = \"-c\" ]; then echo {version}; elif [ \"$1\" = \"--version\" ]; then echo \"Python {version}\"; fi\n"
        ),
    );
    executable
}

#[test]
fn test_python_prints_the_resolved_interpreter_path() {
    let directory = project("path");
    let python = stub_python(&directory);
    let output = run(&directory, &["python"], Some(&python));
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        python.display().to_string()
    );
}

#[test]
fn test_python_version_runs_the_resolved_runtime() {
    let directory = project("version");
    let python = stub_python(&directory);
    let output = run(&directory, &["python", "--version"], Some(&python));
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Python 3.12.7"
    );
}

#[test]
fn test_python_returns_the_runtime_exit_code() {
    let directory = project("exit");
    let python = stub_python(&directory);
    let output = run(&directory, &["python", "--fail"], Some(&python));
    assert_eq!(output.status.code(), Some(7));
}

#[test]
fn test_python_falls_back_to_the_host_with_one_warning() {
    let directory = project("fallback");
    let executable = copy_rune(&directory);
    let output = run_executable(&executable, &directory, &["python"], None);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("using the host Python").count(), 1);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        rune::runtime::host_python()
    );
}

#[test]
fn test_python_reports_a_missing_override() {
    let directory = project("missing");
    let missing = directory.join("missing-python");
    let output = run(&directory, &["python"], Some(&missing));
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot start Python"));
}

#[cfg(unix)]
#[test]
fn test_python_prints_the_embedded_runtime_without_a_warning() {
    let directory = project("embedded");
    let executable = embedded_rune(&directory, "3.14.10");
    let output = run_executable(&executable, &directory, &["python"], None);
    assert!(output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("using the host Python"),
        "stderr: {stderr}"
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        directory
            .join("runtime")
            .join("bin")
            .join("python3")
            .display()
            .to_string()
    );
}

#[cfg(unix)]
#[test]
fn test_python_version_reports_the_embedded_runtime() {
    let directory = project("embedded-version");
    let executable = embedded_rune(&directory, "3.14.10");
    let output = run_executable(&executable, &directory, &["python", "--version"], None);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Python 3.14.10"
    );
}

#[cfg(unix)]
#[test]
fn test_python_uses_the_versioned_runtime_under_bin() {
    let directory = project("versioned");
    let executable = copy_rune(&directory);
    let python = directory
        .join("versions")
        .join(env!("CARGO_PKG_VERSION"))
        .join("runtime")
        .join("bin")
        .join("python3");
    std::fs::create_dir_all(python.parent().unwrap()).unwrap();
    write_executable(
        &python,
        "#!/bin/sh\nif [ \"$1\" = \"-c\" ]; then echo 3.14.10; elif [ \"$1\" = \"--version\" ]; then echo \"Python 3.14.10\"; fi\n",
    );
    let output = run_executable(&executable, &directory, &["python", "--version"], None);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Python 3.14.10"
    );
}

#[cfg(all(feature = "python-bridge", unix))]
#[test]
fn test_python_runs_from_a_versioned_install_through_the_bin_symlink() {
    let directory = project("versioned-install");
    let launcher = versioned_rune(&directory);
    let output = run_executable(&launcher, &directory, &["python", "--version"], None);
    let runtime = PathBuf::from(env!("RUNE_BUILD_PYTHON"));
    let expected = Command::new(&runtime).arg("--version").output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, expected.stdout);
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("using the host Python"),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn test_python_override_wins_over_the_embedded_runtime() {
    let directory = project("embedded-override");
    let executable = embedded_rune(&directory, "3.14.10");
    let python = stub_python(&directory);
    let output = run_executable(
        &executable,
        &directory,
        &["python", "--version"],
        Some(&python),
    );
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "Python 3.12.7"
    );
}
