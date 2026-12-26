use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-build-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn source(result: u32) -> String {
    format!(
        "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\n\nprint(fib({result}))\n"
    )
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn binary(directory: &Path) -> PathBuf {
    directory
        .join("dist")
        .join(format!("main{}", std::env::consts::EXE_SUFFIX))
}

#[test]
fn test_build_writes_the_binary_to_dist() {
    let directory = project("writes");
    std::fs::write(directory.join("main.py"), source(5)).unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(binary(&directory).is_file());
}

#[test]
fn test_build_binary_prints_the_program_output() {
    let directory = project("runs");
    std::fs::write(directory.join("main.py"), source(5)).unwrap();
    assert!(run(&directory, &["build", "main.py"]).status.success());
    let output = Command::new(binary(&directory)).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "5");
}

#[test]
fn test_build_supports_source_outside_the_compiled_subset_with_cpython() {
    let directory = project("outside");
    std::fs::write(directory.join("main.py"), "print(1);\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory)).output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "1");
}

#[test]
fn test_build_cpython_launcher_forwards_arguments() {
    let directory = project("outside-args");
    std::fs::write(
        directory.join("main.py"),
        "import sys\nprint(sys.argv[1])\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory))
        .arg("hello")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_build_cpython_launcher_preserves_difficult_arguments_and_source_space() {
    let directory = project("launcher-difficult-args");
    let source_directory = directory.join("space dir");
    std::fs::create_dir_all(&source_directory).unwrap();
    let source = source_directory.join("main.py");
    std::fs::write(
        &source,
        "import sys\nprint(sys.argv[1])\nprint(sys.argv[2])\nprint(sys.argv[3])\nprint(sys.argv[4])\nprint(sys.argv[5])\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("build")
        .arg(&source)
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let output = Command::new(binary(&directory))
        .args(["a b", r#"x"y"#, "x\\", "", r#"x\"y"#])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        vec!["a b", r#"x"y"#, "x\\", "", r#"x\"y"#],
        "stdout: {stdout}"
    );
}

#[test]
fn test_build_reports_cpython_ffi_for_the_launcher() {
    let directory = project("ffi-report-launcher");
    std::fs::write(
        directory.join("main.py"),
        "import ctypes\nprint(ctypes.CDLL(None))\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).contains("CPython C API and ctypes"));
}

#[test]
fn test_build_reports_missing_ffi_for_the_native_binary() {
    let directory = project("ffi-report-native");
    std::fs::write(directory.join("main.py"), "print(42)\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stderr(&output).contains("no CPython extension support"));
}

#[test]
fn test_build_reports_detected_hardware_profile() {
    let directory = project("hardware-report");
    std::fs::write(directory.join("main.py"), "print(42)\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(
        stderr(&output).contains("hardware: cpus="),
        "{}",
        stderr(&output)
    );
}

#[test]
fn test_build_cpython_launcher_runs_def_main_once() {
    let directory = project("launcher-def-main");
    std::fs::write(
        directory.join("main.py"),
        "import sys\n\ndef main():\n    print(sys.argv[1])\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory))
        .arg("hello")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_build_cpython_launcher_runs_def_main_with_docstring_and_future() {
    let directory = project("launcher-def-main-docstring-future");
    std::fs::write(
        directory.join("main.py"),
        "\"\"\"Module docstring.\"\"\"\n\nfrom __future__ import annotations\n\ndef main():\n    print(__doc__ == \"Module docstring.\")\n\nif __name__ == \"__main__\":\n    main()\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory)).output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "True");
}

#[test]
fn test_build_cpython_launcher_runs_def_main_with_multiline_return_annotation() {
    let directory = project("launcher-def-main-multiline-return");
    std::fs::write(
        directory.join("main.py"),
        "def main() -> (\n    None\n):\n    print(\"hello\")\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory)).output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_build_cpython_launcher_does_not_call_def_main_twice_when_already_called() {
    let directory = project("launcher-def-main-called");
    std::fs::write(
        directory.join("main.py"),
        "def main():\n    print(\"hello\")\n\nif __name__ == \"__main__\":\n    main()\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory)).output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_build_cpython_launcher_does_not_write_pycache_next_to_imports() {
    let directory = project("launcher-pycache");
    std::fs::write(directory.join("helper.py"), "value = 41\n").unwrap();
    std::fs::write(
        directory.join("main.py"),
        "from helper import value\nprint(value + 1)\n",
    )
    .unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let output = Command::new(binary(&directory))
        .current_dir(&directory)
        .env_remove("PYTHONPYCACHEPREFIX")
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
    assert!(!directory.join("__pycache__").exists());
}

fn lock_with(directory: &Path, name: &str, kind: &str) {
    let text = format!(
        "version = 1\n\n[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nhash = \"sha256:aaa\"\nkind = \"{kind}\"\n"
    );
    std::fs::write(directory.join("rune.lock"), text).unwrap();
}

#[test]
fn test_build_rejects_a_dev_only_import() {
    let directory = project("dev-import");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[dependency-groups]\ndev = [\"pytest>=8\"]\n",
    )
    .unwrap();
    std::fs::write(directory.join("main.py"), "import pytest\nprint(1)\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("R0501"));
    assert!(!binary(&directory).exists());
}

#[test]
fn test_build_rejects_a_dev_only_import_from_the_lock() {
    let directory = project("dev-lock");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    )
    .unwrap();
    lock_with(&directory, "pytest", "dev");
    std::fs::write(directory.join("main.py"), "import pytest\nprint(1)\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("R0501"));
    assert!(!binary(&directory).exists());
}

#[test]
fn test_build_allows_a_runtime_import() {
    let directory = project("runtime-import");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\ndependencies = [\"requests\"]\n",
    )
    .unwrap();
    lock_with(&directory, "requests", "runtime");
    std::fs::write(directory.join("main.py"), "import requests\nprint(1)\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(binary(&directory).exists());
}

#[test]
fn test_build_allows_a_dev_group_package_that_is_runtime_in_the_lock() {
    let directory = project("runtime-precedence");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\ndependencies = [\"pytest\"]\n\n[dependency-groups]\ndev = [\"pytest\"]\n",
    )
    .unwrap();
    lock_with(&directory, "pytest", "runtime");
    std::fs::write(directory.join("main.py"), "import pytest\nprint(1)\n").unwrap();
    let output = run(&directory, &["build", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(binary(&directory).exists());
}
