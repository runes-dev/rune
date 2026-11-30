use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-format-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join("main.py"), "x = 1\n").unwrap();
    directory
}

fn stub(directory: &Path, name: &str, unix: &str, windows: &str) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join(format!("{name}.bat"));
        std::fs::write(&path, windows).unwrap();
        path
    } else {
        let path = directory.join(name);
        std::fs::write(&path, unix).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

fn passing_formatter(directory: &Path) -> PathBuf {
    stub(
        directory,
        "fake-ruff",
        "#!/bin/sh\necho STUB \"$@\"\n",
        "@echo STUB %*\n",
    )
}

fn failing_formatter(directory: &Path) -> PathBuf {
    stub(
        directory,
        "failing-ruff",
        "#!/bin/sh\necho STUB \"$@\"\nfor arg in \"$@\"; do if [ \"$arg\" = \"--check\" ]; then exit 1; fi; done\n",
        "@echo STUB %*\r\n@for %%a in (%*) do @if \"%%a\"==\"--check\" exit /b 1\r\n",
    )
}

fn run(directory: &Path, formatter: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(args)
        .env("RUNE_RUFF", formatter)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn test_format_delegates_to_the_formatter() {
    let directory = project("format");
    let formatter = passing_formatter(&directory);
    let output = run(&directory, &formatter, &["format", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("STUB format main.py"));
}

#[test]
fn test_fmt_delegates_to_the_formatter() {
    let directory = project("fmt");
    let formatter = passing_formatter(&directory);
    let output = run(&directory, &formatter, &["fmt", "main.py"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("STUB format main.py"));
}

#[test]
fn test_format_forwards_the_check_flag() {
    let directory = project("check");
    let formatter = failing_formatter(&directory);
    let output = run(&directory, &formatter, &["format", "--check", "main.py"]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("--check"));
}

#[test]
fn test_format_reports_a_missing_formatter() {
    let directory = project("missing");
    let formatter = directory.join("no-such-ruff");
    let output = run(&directory, &formatter, &["format"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("install ruff"));
}
