use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::thread;
use std::time::Duration;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-watch-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn source(result: u32) -> String {
    format!(
        "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\n\nprint(fib({result}))\n"
    )
}

#[test]
fn test_watch_rejects_a_missing_source() {
    let directory = project("missing");
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("--watch")
        .arg(directory.join("main.py"))
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn test_watch_restarts_once_per_change() {
    let directory = project("restart");
    let path = directory.join("main.py");
    std::fs::write(&path, source(5)).unwrap();
    let mut watch = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("--watch")
        .arg(&path)
        .current_dir(&directory)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    thread::sleep(Duration::from_millis(500));
    std::fs::write(&path, source(6)).unwrap();
    thread::sleep(Duration::from_millis(1000));
    let _ = watch.kill();
    let output = watch.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("compile:").count(), 2, "stderr: {stderr}");
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(stdout, "5\n8\n");
}
