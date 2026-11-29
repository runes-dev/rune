use std::path::PathBuf;
use std::process::Command;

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
fn test_venv_active_prints_shell_commands() {
    let directory = project_with_environment("active");
    let output = run(&directory, &["venv", "--active"]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV="));
}

#[test]
fn test_venv_desactive_prints_shell_commands() {
    let directory = project_with_environment("desactive");
    let output = run(&directory, &["venv", "--desactive"]);
    assert!(String::from_utf8_lossy(&output.stdout).contains("unset VIRTUAL_ENV"));
}

#[test]
fn test_the_removed_activate_command_points_to_the_new_flag() {
    let directory = project_with_environment("removed");
    let output = run(&directory, &["activate"]);
    assert!(String::from_utf8_lossy(&output.stderr).contains("rune venv --active"));
}
