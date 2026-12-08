use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-legacy-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn legacy_project(label: &str) -> PathBuf {
    let directory = project(label);
    std::fs::write(directory.join("rune.toml"), "name = \"demo\"\n").unwrap();
    std::fs::write(directory.join("main.py"), "print(1)\n").unwrap();
    directory
}

#[test]
fn test_project_commands_reject_legacy_rune_toml() {
    let commands: &[(&str, &[&str])] = &[
        ("run", &["main.py"]),
        ("run-alias", &["run", "main.py"]),
        ("build", &["build", "main.py"]),
        ("serve", &["serve", "main.py"]),
        ("test", &["test"]),
        ("check", &["check", "main.py"]),
        ("format", &["format", "main.py"]),
        ("task", &["task"]),
        ("lock", &["lock"]),
        ("add", &["add", "requests"]),
        ("venv", &["venv"]),
        ("init", &["init", "demo"]),
    ];
    for (label, args) in commands {
        let directory = legacy_project(label);
        let output = run(&directory, args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{label}: {stderr}");
        assert!(
            output.stdout.is_empty(),
            "{label}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
        assert_eq!(stderr.lines().count(), 1, "{label}: {stderr}");
        assert!(stderr.contains("rune.toml"), "{label}: {stderr}");
        assert!(stderr.contains("[tool.rune]"), "{label}: {stderr}");
        assert!(!directory.join("dist").exists(), "{label}: wrote dist");
        assert!(
            !directory.join("pyproject.toml").exists(),
            "{label}: wrote pyproject.toml"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }
}

#[test]
fn test_python_command_does_not_read_the_project_manifest() {
    let directory = legacy_project("python");
    let output = run(&directory, &["python", "-c", "print(1)"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "1");
    let _ = std::fs::remove_dir_all(&directory);
}
