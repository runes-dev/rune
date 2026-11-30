use std::io::BufRead;
use std::io::BufReader;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::mpsc;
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

fn lines(output: std::process::ChildStdout) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            if sender.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    receiver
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
        .spawn()
        .unwrap();
    let received = lines(watch.stdout.take().unwrap());
    assert_eq!(received.recv_timeout(Duration::from_secs(15)).unwrap(), "5");
    std::fs::write(&path, source(6)).unwrap();
    assert_eq!(received.recv_timeout(Duration::from_secs(15)).unwrap(), "8");
    assert!(matches!(
        received.recv_timeout(Duration::from_secs(2)),
        Err(mpsc::RecvTimeoutError::Timeout)
    ));
    let _ = watch.kill();
    let _ = watch.wait();
}
