use std::path::PathBuf;
use std::process::Command;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-run-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

#[test]
fn test_run_hands_plain_python_to_cpython() {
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
fn test_run_hides_native_build_diagnostics() {
    let output = run_source("pint-noise", "pint(1)\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("use of undefined value"));
}

#[test]
fn test_run_falls_back_to_cpython_after_a_native_build_error() {
    let output = run_source("pint-fallback", "pint(1)\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("NameError"));
}

#[test]
fn test_run_warns_once_when_it_uses_the_host_python() {
    let directory = project("host-warning");
    let source = directory.join("main.py");
    std::fs::write(&source, "import json\nprint(json.dumps({'ok': True}))\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .env_remove("RUNE_PYTHON")
        .current_dir(&directory)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("using the host Python").count(), 1);
}

#[test]
fn test_run_propagates_cpython_exit_code() {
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
