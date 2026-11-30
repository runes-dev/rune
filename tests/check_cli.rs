use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-check-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn source(directory: &Path, name: &str, content: &str) -> PathBuf {
    let path = directory.join(name);
    std::fs::write(&path, content).unwrap();
    path
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("check")
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn test_check_accepts_an_annotated_file() {
    let directory = project("clean");
    source(
        &directory,
        "main.py",
        "def f(n: int) -> int:\n    return n\n",
    );
    let output = run(&directory, &[]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!stdout(&output).contains("R0101"));
}

#[test]
fn test_check_warns_on_a_missing_return_type() {
    let directory = project("warning");
    source(&directory, "main.py", "def f(n):\n    return n\n");
    let output = run(&directory, &[]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("main.py:1: R0101"));
}

#[test]
fn test_check_warns_on_a_dynamic_import() {
    let directory = project("dynamic");
    source(&directory, "main.py", "def load():\n    import json\n");
    let output = run(&directory, &[]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("main.py:2: R0401"));
}

#[test]
fn test_check_fails_warnings_in_strict_mode() {
    let directory = project("strict");
    source(&directory, "main.py", "def f(n):\n    return n\n");
    let output = run(&directory, &["--strict"]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("R0101"));
}

#[test]
fn test_check_reports_a_syntax_error() {
    let directory = project("syntax");
    source(&directory, "main.py", "def broken(\n");
    let output = run(&directory, &[]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("main.py:1: S0001"));
}

#[test]
fn test_check_never_modifies_a_source_file() {
    let directory = project("readonly");
    let content = "def f(n):\n    return n\n";
    let path = source(&directory, "main.py", content);
    let output = run(&directory, &["--strict"]);
    assert!(!output.status.success());
    assert_eq!(std::fs::read_to_string(path).unwrap(), content);
}

#[test]
fn test_check_accepts_an_explicit_directory() {
    let directory = project("explicit");
    let chosen = directory.join("chosen");
    std::fs::create_dir_all(&chosen).unwrap();
    source(&chosen, "main.py", "def f(n):\n    return n\n");
    let output = run(&directory, &["chosen"]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("R0101"));
}
