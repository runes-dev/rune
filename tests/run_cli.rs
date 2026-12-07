use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

mod support;

fn execution_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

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
        std::env::temp_dir().join(format!("rune-run-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    Project(directory)
}

#[test]
fn test_run_hands_plain_python_to_cpython() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("plain");
    let source = directory.join("main.py");
    std::fs::write(&source, "import json\nprint(json.dumps({'ok': True}))\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "{\"ok\": true}"
    );
}

fn run_source(label: &str, source: &str) -> std::process::Output {
    let directory = project(label);
    let path = directory.join("main.py");
    std::fs::write(&path, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap()
}

#[test]
fn test_int_literal_overflow_matches_cpython() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("int-literal-overflow");
    let source = directory.join("main.py");
    std::fs::write(&source, "print(9223372036854775808)\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .arg("--no-cache")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "9223372036854775808"
    );
}

#[test]
fn test_int_literal_overflow_matches_cpython_fallback() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("int-literal-overflow-fallback");
    let source = directory.join("main.py");
    std::fs::write(&source, "print(9223372036854775808)\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .arg("--fallback")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "9223372036854775808"
    );
}

#[test]
fn test_run_hides_native_build_diagnostics() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source("pint-noise", "pint(1)\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("use of undefined value"));
}

#[test]
fn test_run_falls_back_to_cpython_after_a_native_build_error() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source("pint-fallback", "pint(1)\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("NameError"));
}

fn isolated_rune(directory: &Path) -> PathBuf {
    let name = if cfg!(windows) { "rune.exe" } else { "rune" };
    let executable = directory.join("bin").join(name);
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    let temporary = executable.with_extension("tmp");
    std::fs::copy(env!("CARGO_BIN_EXE_rune"), &temporary).unwrap();
    std::fs::rename(&temporary, &executable).unwrap();
    support::link_runtime(directory);
    executable
}

#[test]
fn test_run_warns_once_when_it_uses_the_host_python() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("host-warning");
    let source = directory.join("main.py");
    std::fs::write(&source, "import json\nprint(json.dumps({'ok': True}))\n").unwrap();
    let output = Command::new(isolated_rune(&directory))
        .arg("main.py")
        .env_remove("RUNE_PYTHON")
        .current_dir(&directory)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("using the host Python").count(), 1);
}

#[test]
fn test_run_compiles_without_a_python_runtime() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("no-runtime");
    std::fs::write(
        directory.join("main.py"),
        "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\n\nprint(fib(5))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .env("RUNE_PYTHON", directory.join("missing-python"))
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "5");
}

#[test]
fn test_run_reports_a_missing_runtime_on_the_fallback() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("fallback-no-runtime");
    std::fs::write(directory.join("main.py"), "import json\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .env("RUNE_PYTHON", directory.join("missing-python"))
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot start Python"));
}

#[test]
fn test_run_propagates_cpython_exit_code() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("exit");
    let source = directory.join("main.py");
    std::fs::write(&source, "import sys\nsys.exit(7)\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));
}
