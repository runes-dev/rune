use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-python-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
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
    let mut command = Command::new(env!("CARGO_BIN_EXE_rune"));
    command.args(arguments).current_dir(directory);
    match rune_python {
        Some(path) => command.env("RUNE_PYTHON", path),
        None => command.env_remove("RUNE_PYTHON"),
    };
    command.output().unwrap()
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
    let output = run(&directory, &["python"], None);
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
