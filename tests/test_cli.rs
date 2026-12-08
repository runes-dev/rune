use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-test-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn suite(directory: &Path, result: &str) {
    let source = format!(
        "import unittest\n\nclass Example(unittest.TestCase):\n    def test_result(self):\n        self.assertEqual({result})\n"
    );
    let tests = directory.join("tests");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::write(tests.join("__init__.py"), "").unwrap();
    std::fs::write(tests.join("test_example.py"), source).unwrap();
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("test")
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn test_rune_test_runs_a_passing_suite() {
    let directory = project("passing");
    suite(&directory, "1, 1");
    let output = run(&directory, &[]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).contains("OK"));
}

#[test]
fn test_rune_test_fails_a_failing_suite() {
    let directory = project("failing");
    suite(&directory, "1, 2");
    let output = run(&directory, &[]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("FAILED"));
    assert!(stderr(&output).contains("tests failed"));
}

#[test]
fn test_rune_test_does_not_write_pycache_next_to_imports() {
    let directory = project("pycache");
    let tests = directory.join("tests");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::write(tests.join("__init__.py"), "").unwrap();
    std::fs::write(tests.join("helper.py"), "VALUE = 1\n").unwrap();
    std::fs::write(
        tests.join("test_example.py"),
        "import unittest\nfrom tests.helper import VALUE\n\nclass T(unittest.TestCase):\n    def test_value(self):\n        self.assertEqual(VALUE, 1)\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("test")
        .current_dir(&directory)
        .env_remove("PYTHONPYCACHEPREFIX")
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .output()
        .unwrap();
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(!tests.join("__pycache__").exists());
}

#[test]
fn test_rune_test_accepts_a_directory() {
    let directory = project("directory");
    suite(&directory.join("chosen"), "1, 1");
    let output = run(&directory, &["chosen"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
}

#[test]
fn test_rune_test_honours_the_interpreter_override() {
    let directory = project("override");
    suite(&directory, "1, 1");
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("test")
        .env("RUNE_PYTHON", "rune-missing-interpreter")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
}
