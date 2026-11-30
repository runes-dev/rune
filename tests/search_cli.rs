use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-search-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn fixture(directory: &Path, content: &str) -> PathBuf {
    let path = directory.join("pypi.json");
    std::fs::write(&path, content).unwrap();
    path
}

fn run(directory: &Path, query: &str, source: Option<&Path>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rune"));
    command.arg("search").arg(query).current_dir(directory);
    match source {
        Some(path) => {
            command.env("RUNE_SEARCH_JSON", path);
        }
        None => {
            command.env_remove("RUNE_SEARCH_JSON");
        }
    }
    command.output().unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn test_search_reads_a_local_fixture() {
    let directory = project("fixture");
    let source = fixture(
        &directory,
        "{\"info\":{\"name\":\"requests\",\"version\":\"2.32.3\",\"summary\":\"Python HTTP for Humans.\"}}",
    );
    let output = run(&directory, "requests", Some(&source));
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "requests 2.32.3: Python HTTP for Humans."
    );
}

#[test]
fn test_search_reports_a_malformed_fixture() {
    let directory = project("malformed");
    let source = fixture(&directory, "{");
    let output = run(&directory, "requests", Some(&source));
    assert!(!output.status.success());
    assert!(stderr(&output).contains("rune search"));
}

#[test]
fn test_search_reports_a_missing_interpreter() {
    let directory = project("interpreter");
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["search", "requests"])
        .env("RUNE_PYTHON", "rune-missing-interpreter")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
}
