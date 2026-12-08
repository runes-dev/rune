use std::path::PathBuf;
use std::process::Command;

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/fib.py")
}

fn rx(arguments: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rx"))
        .arg(example())
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn test_rx_runs_a_python_file() {
    assert!(rx(&["--emit-ir"]).status.success());
}

#[test]
fn test_rx_matches_rune_output() {
    let rune = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg(example())
        .arg("--emit-ir")
        .output()
        .unwrap();
    assert_eq!(rx(&["--emit-ir"]).stdout, rune.stdout);
}

fn fake_uvx(directory: &std::path::Path) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join("fake-uvx.bat");
        std::fs::write(&path, "@echo UVX %*\r\n").unwrap();
        path
    } else {
        let path = directory.join("fake-uvx");
        std::fs::write(&path, "#!/bin/sh\necho UVX \"$@\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

#[test]
fn test_rx_uses_pinned_tool_version() {
    let directory = std::env::temp_dir().join(format!("rune-rx-cli-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[tool.rune.tools]\nnexy = \"0.1.0\"\n",
    )
    .unwrap();
    let uvx = fake_uvx(&directory);
    let output = Command::new(env!("CARGO_BIN_EXE_rx"))
        .args(["nexy", "new"])
        .env("RUNE_UVX", &uvx)
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("nexy==0.1.0") || stdout.contains("nexy@0.1.0"));
}

#[test]
fn test_rx_rejects_legacy_rune_toml() {
    let directory = std::env::temp_dir().join(format!("rune-rx-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[tool.rune.tools]\nnexy = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(directory.join("rune.toml"), "name = \"demo\"\n").unwrap();
    let uvx = fake_uvx(&directory);
    let output = Command::new(env!("CARGO_BIN_EXE_rx"))
        .args(["nexy", "new"])
        .env("RUNE_UVX", &uvx)
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.lines().count(), 1);
    assert!(stderr.contains("[tool.rune]"));
}
