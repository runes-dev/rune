use std::path::PathBuf;
use std::process::Command;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-init-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn run(directory: &PathBuf, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("init")
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}

#[test]
fn test_init_creates_the_project_files() {
    let directory = project("create");
    let output = run(&directory, &["demo"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let main = std::fs::read_to_string(directory.join("main.py")).unwrap();
    assert!(main.contains("print(fib(10))"));
    let config = std::fs::read_to_string(directory.join("pyproject.toml")).unwrap();
    assert!(config.contains("name = \"demo\""));
    assert!(config.contains("[tool.rune]"));
}

#[test]
fn test_init_uses_the_directory_name() {
    let directory = project("dirname");
    let output = run(&directory, &[]);
    assert!(output.status.success());
    let name = directory.file_name().unwrap().to_string_lossy();
    let config = std::fs::read_to_string(directory.join("pyproject.toml")).unwrap();
    assert!(config.contains(&format!("name = \"{name}\"")));
}

#[test]
fn test_init_refuses_to_overwrite_an_existing_file() {
    let directory = project("overwrite");
    std::fs::write(directory.join("main.py"), "original\n").unwrap();
    let output = run(&directory, &["demo"]);
    assert!(!output.status.success());
    assert_eq!(
        std::fs::read_to_string(directory.join("main.py")).unwrap(),
        "original\n"
    );
    assert!(!directory.join("pyproject.toml").exists());
}

#[test]
fn test_init_updates_existing_pyproject_preserving_unknown_sections() {
    let directory = project("existing-pyproject");
    let original =
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[tool.custom]\nvalue = \"keep\"\n";
    std::fs::write(directory.join("pyproject.toml"), original).unwrap();
    let output = run(&directory, &["demo"]);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let config = std::fs::read_to_string(directory.join("pyproject.toml")).unwrap();
    assert!(config.contains("[tool.custom]\nvalue = \"keep\"\n"));
    assert!(config.contains("[tool.rune]"));
}

#[test]
fn test_init_rejects_legacy_rune_toml() {
    let directory = project("legacy-rune-toml");
    std::fs::write(directory.join("rune.toml"), "name = \"demo\"\n").unwrap();
    let output = run(&directory, &["demo"]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("pyproject.toml"));
    assert!(stderr.contains("[tool.rune]"));
    assert!(!directory.join("main.py").exists());
    assert!(!directory.join("pyproject.toml").exists());
}
