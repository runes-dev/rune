use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str, scripts: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-task-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("pyproject.toml"),
        format!("[project]\nname = \"demo\"\n\n[tool.rune.scripts]\n{scripts}\n"),
    )
    .unwrap();
    directory
}

fn run(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(args)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout)
        .replace("\r\n", "\n")
        .trim()
        .to_string()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn exit_command(code: u32) -> String {
    if cfg!(windows) {
        format!("exit /b {code}")
    } else {
        format!("exit {code}")
    }
}

fn fake_uv(directory: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join("fake-uv.bat");
        std::fs::write(&path, "@echo UV %*\r\n").unwrap();
        path
    } else {
        let path = directory.join("fake-uv");
        std::fs::write(&path, "#!/bin/sh\necho UV \"$@\"\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

#[test]
fn test_task_runs_the_named_script() {
    let directory = project("named", "hello = \"echo hello\"\n");
    let output = run(&directory, &["task", "hello"]);
    assert_eq!(stdout(&output), "hello");
}

#[test]
fn test_task_runs_from_a_subdirectory() {
    let directory = project("subdir", "marker = \"echo ok > marker.txt\"\n");
    let subdirectory = directory.join("sub");
    std::fs::create_dir_all(&subdirectory).unwrap();
    let output = run(&subdirectory, &["task", "marker"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(directory.join("marker.txt").is_file());
    assert!(!subdirectory.join("marker.txt").exists());
}

#[test]
fn test_task_runs_pre_and_post_hooks() {
    let directory = project(
        "hooks",
        "predeploy = \"echo pre\"\ndeploy = \"echo main\"\npostdeploy = \"echo post\"\n",
    );
    let output = run(&directory, &["task", "deploy"]);
    assert_eq!(stdout(&output), "pre\nmain\npost");
}

#[test]
fn test_task_stops_when_pre_fails() {
    let directory = project(
        "pre-fails",
        &format!(
            "predeploy = \"{}\"\ndeploy = \"echo main\"\n",
            exit_command(1)
        ),
    );
    let output = run(&directory, &["task", "deploy"]);
    assert!(!output.status.success());
    assert!(!stdout(&output).contains("main"));
}

#[test]
fn test_task_stops_when_main_fails() {
    let directory = project(
        "main-fails",
        &format!(
            "deploy = \"{}\"\npostdeploy = \"echo post\"\n",
            exit_command(7)
        ),
    );
    let output = run(&directory, &["task", "deploy"]);
    assert_eq!(output.status.code(), Some(7));
    assert!(!stdout(&output).contains("post"));
}

#[test]
fn test_task_stops_when_post_fails() {
    let directory = project(
        "post-fails",
        &format!(
            "deploy = \"echo main\"\npostdeploy = \"{}\"\n",
            exit_command(9)
        ),
    );
    let output = run(&directory, &["task", "deploy"]);
    assert_eq!(output.status.code(), Some(9));
    assert_eq!(stdout(&output), "main");
}

#[test]
#[cfg(unix)]
fn test_task_does_not_forward_arguments_to_hooks() {
    let directory = project("hook-args", "predeploy = \"echo pre\"\ndeploy = \"echo\"\n");
    let output = run(&directory, &["task", "deploy", "one"]);
    assert_eq!(stdout(&output), "pre\none");
}

#[test]
fn test_task_lists_scripts() {
    let directory = project("list", "hello = \"echo hello\"\ndeploy = \"echo deploy\"\n");
    let output = run(&directory, &["task"]);
    let text = stdout(&output);
    assert!(text.contains("hello"));
    assert!(text.contains("deploy"));
}

#[test]
fn test_task_reports_a_missing_script() {
    let directory = project("missing", "hello = \"echo hello\"\n");
    let output = run(&directory, &["task", "nope"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("no script named nope"));
}

#[test]
fn test_shorthand_runs_a_script() {
    let directory = project("shorthand", "hello = \"echo hello\"\n");
    let output = run(&directory, &["hello"]);
    assert_eq!(stdout(&output), "hello");
}

#[test]
fn test_shorthand_prefers_an_existing_file() {
    let directory = project("file-wins", "main = \"echo script\"\n");
    std::fs::write(directory.join("main"), "print(7)\n").unwrap();
    let output = run(&directory, &["main"]);
    assert_eq!(stdout(&output), "7");
}

#[test]
fn test_native_command_wins_over_a_script() {
    let directory = project("native-wins", "add = \"echo script-add\"\n");
    let uv = fake_uv(&directory);
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["add", "requests"])
        .env("RUNE_UV", uv)
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV add requests"));
}

#[test]
fn test_task_runs_a_script_named_like_a_native_command() {
    let directory = project("task-native-name", "add = \"echo script-add\"\n");
    let output = run(&directory, &["task", "add"]);
    assert_eq!(stdout(&output), "script-add");
}

#[test]
fn test_task_lists_nothing_without_a_manifest() {
    let directory =
        std::env::temp_dir().join(format!("rune-task-nomanifest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let output = run(&directory, &["task"]);
    assert!(output.status.success());
    assert!(stdout(&output).is_empty());
    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
#[cfg(unix)]
fn test_task_forwards_arguments() {
    let directory = project("args", "args = \"echo\"\n");
    let output = run(&directory, &["task", "args", "one", "two"]);
    assert_eq!(stdout(&output), "one two");
}
