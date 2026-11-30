use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

fn temporary_directory(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("rune-venv-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn project_with_environment(label: &str) -> PathBuf {
    let directory = temporary_directory(label);
    std::fs::create_dir_all(directory.join("@rune")).unwrap();
    std::fs::write(directory.join("@rune/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    directory
}

fn run(directory: &PathBuf, arguments: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn run_with_input(directory: &PathBuf, arguments: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(arguments)
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn test_venv_creates_the_named_environment() {
    let directory = temporary_directory("create");
    let output = run(&directory, &["venv"]);
    assert!(
        output.status.success(),
        "rune venv failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(directory.join("@rune/pyvenv.cfg").is_file());
}

#[test]
fn test_venv_asks_to_activate_after_creation() {
    let directory = temporary_directory("prompt");
    let output = run_with_input(&directory, &["venv"], "y\n");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Activate @rune now? [Y/n]"));
}

#[test]
fn test_venv_prints_the_activation_script_on_yes() {
    let directory = temporary_directory("prompt-yes");
    let output = run_with_input(&directory, &["venv"], "oui\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV"));
}

#[test]
fn test_venv_skips_the_script_on_no() {
    let directory = temporary_directory("prompt-no");
    let output = run_with_input(&directory, &["venv"], "n\n");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV"));
}

#[test]
fn test_venv_prints_the_activation_script_on_empty_answer() {
    let directory = temporary_directory("prompt-empty");
    let output = run_with_input(&directory, &["venv"], "\n");
    assert!(String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV"));
}

#[test]
fn test_venv_active_prints_shell_commands() {
    let directory = project_with_environment("active");
    let output = run(&directory, &["venv", "--active"]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV"));
}

#[test]
fn test_venv_desactive_prints_shell_commands() {
    let directory = project_with_environment("desactive");
    let output = run(&directory, &["venv", "--desactive"]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV"));
}

#[test]
fn test_the_removed_activate_command_points_to_the_new_flag() {
    let directory = project_with_environment("removed");
    let output = run(&directory, &["activate"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("rune venv --active"));
}
