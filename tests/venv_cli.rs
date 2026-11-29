use std::path::PathBuf;
use std::process::Command;

fn temporary_directory(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("rune-venv-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn test_venv_creates_the_named_environment() {
    let directory = temporary_directory("create");
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("venv")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "rune venv failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(directory.join("@rune/pyvenv.cfg").is_file());
}

#[test]
fn test_activate_prints_shell_commands() {
    let directory = temporary_directory("activate");
    std::fs::create_dir_all(directory.join("@rune")).unwrap();
    std::fs::write(directory.join("@rune/pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("activate")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("VIRTUAL_ENV="));
}
