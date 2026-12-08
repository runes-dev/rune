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
fn test_check_accepts_def_main_with_docstring_and_future() {
    let directory = project("def-main-docstring-future");
    source(
        &directory,
        "main.py",
        "\"\"\"Module docstring.\"\"\"\n\nfrom __future__ import annotations\n\ndef main() -> None:\n    print(\"hello\")\n",
    );
    let output = run(&directory, &["--strict", "main.py"]);
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        stdout(&output),
        String::from_utf8_lossy(&output.stderr)
    );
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

fn lock_with(directory: &Path, name: &str, kind: &str) {
    let text = format!(
        "version = 1\n\n[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\nhash = \"sha256:aaa\"\nkind = \"{kind}\"\n"
    );
    std::fs::write(directory.join("rune.lock"), text).unwrap();
    let manifest = directory.join("pyproject.toml");
    if !manifest.exists() {
        std::fs::write(manifest, "[project]\nname = \"demo\"\n").unwrap();
    }
}

#[test]
fn test_check_warns_on_a_dev_only_import() {
    let directory = project("dev-import");
    lock_with(&directory, "pytest", "dev");
    source(&directory, "main.py", "import pytest\nprint(1)\n");
    let output = run(&directory, &[]);
    assert!(output.status.success());
    assert!(stdout(&output).contains("main.py:1: R0501"));
    assert!(stdout(&output).contains("pytest"));
}

#[test]
fn test_check_strict_fails_on_a_dev_only_import() {
    let directory = project("dev-import-strict");
    lock_with(&directory, "pytest", "dev");
    source(&directory, "main.py", "import pytest\nprint(1)\n");
    let output = run(&directory, &["--strict"]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("R0501"));
}

#[test]
fn test_check_maps_distribution_names_to_installed_modules() {
    let directory = project("dev-module-mapping");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[dependency-groups]\ndev = [\"python-dateutil\"]\n",
    )
    .unwrap();
    rune::venv::create(&directory).unwrap();
    let python = rune::venv::python_executable(&directory).unwrap();
    let output = Command::new(python)
        .args([
            "-c",
            "import sysconfig; print(sysconfig.get_paths()['purelib'])",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let purelib = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let module = purelib.join("dateutil");
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(module.join("__init__.py"), "").unwrap();
    let dist_info = purelib.join("python_dateutil-1.0.dist-info");
    std::fs::create_dir_all(&dist_info).unwrap();
    std::fs::write(
        dist_info.join("METADATA"),
        "Metadata-Version: 2.1\nName: python-dateutil\nVersion: 1.0\n",
    )
    .unwrap();
    std::fs::write(dist_info.join("RECORD"), "dateutil/__init__.py,,\n").unwrap();
    std::fs::write(dist_info.join("top_level.txt"), "dateutil\n").unwrap();
    source(
        &directory,
        "main.py",
        "from dateutil import parser\nprint(1)\n",
    );
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("check")
        .arg("--strict")
        .arg("main.py")
        .current_dir(&directory)
        .env_remove("RUNE_PYTHON")
        .env_remove("PYTHONHOME")
        .output()
        .unwrap();
    let stdout = stdout(&output);
    assert!(!output.status.success(), "stdout: {stdout}");
    assert!(stdout.contains("R0501"), "stdout: {stdout}");
    assert!(stdout.contains("dateutil"), "stdout: {stdout}");
}

#[test]
fn test_check_accepts_a_runtime_import() {
    let directory = project("runtime-import");
    lock_with(&directory, "requests", "runtime");
    source(&directory, "main.py", "import requests\nprint(1)\n");
    let output = run(&directory, &[]);
    assert!(output.status.success());
    assert!(!stdout(&output).contains("R0501"));
}

#[test]
fn test_check_warns_on_a_dev_only_from_import() {
    let directory = project("dev-from-import");
    lock_with(&directory, "pytest", "dev");
    source(
        &directory,
        "main.py",
        "from pytest import fixture\nprint(1)\n",
    );
    let output = run(&directory, &["--strict"]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("main.py:1: R0501"));
}

#[test]
fn test_check_accepts_a_dev_group_package_that_is_runtime_in_the_lock() {
    let directory = project("runtime-precedence");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\ndependencies = [\"pytest\"]\n\n[dependency-groups]\ndev = [\"pytest\"]\n",
    )
    .unwrap();
    lock_with(&directory, "pytest", "runtime");
    source(&directory, "main.py", "import pytest\nprint(1)\n");
    let output = run(&directory, &["--strict"]);
    assert!(output.status.success());
    assert!(!stdout(&output).contains("R0501"));
}

#[test]
fn test_check_reads_dev_groups_without_a_lock() {
    let directory = project("dev-group");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[dependency-groups]\ndev = [\"pytest>=8\"]\n",
    )
    .unwrap();
    source(&directory, "main.py", "import pytest\nprint(1)\n");
    let output = run(&directory, &["--strict"]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("R0501"));
}

#[test]
fn test_check_ignores_a_build_only_import() {
    let directory = project("build-group");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[dependency-groups]\nbuild = [\"cffi\"]\n",
    )
    .unwrap();
    source(&directory, "main.py", "import cffi\nprint(1)\n");
    let output = run(&directory, &["--strict"]);
    assert!(output.status.success());
    assert!(!stdout(&output).contains("R0501"));
}
