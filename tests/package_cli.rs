use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-package-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    )
    .unwrap();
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

fn passing_uv(directory: &Path) -> PathBuf {
    stub(
        directory,
        "fake-uv",
        "#!/bin/sh\necho UV \"$@\"\necho UV_ENV=\"$UV_PROJECT_ENVIRONMENT\"\n",
        "@echo UV %*\r\n@echo UV_ENV=%UV_PROJECT_ENVIRONMENT%\r\n",
    )
}

fn run(directory: &Path, uv: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(args)
        .env("RUNE_UV", uv)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn test_add_delegates_to_uv() {
    let directory = project("add");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["add", "requests"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV add requests"));
}

#[test]
fn test_add_creates_at_rune_and_installs_without_an_active_virtual_environment() {
    let directory = project("add-creates-at-rune");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["add", "requests"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(directory.join("@rune").join("pyvenv.cfg").is_file());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("UV add requests"), "stdout: {stdout}");
    let env_line = stdout.lines().find(|l| l.starts_with("UV_ENV=")).unwrap();
    let value = env_line.trim_start_matches("UV_ENV=");
    let expected = directory.join("@rune").to_string_lossy().into_owned();
    assert!(
        value == "@rune" || value == expected || value.ends_with("@rune"),
        "UV_ENV={value}"
    );
}

#[test]
fn test_add_global_does_not_create_or_use_at_rune() {
    let directory = project("add-global");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["add", "-g", "requests"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(!directory.join("@rune").exists());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("UV pip install --system requests"),
        "stdout: {stdout}"
    );
    assert!(!stdout.contains("UV add requests"), "stdout: {stdout}");
}

#[test]
fn test_add_dev_translates_to_group_dev() {
    let directory = project("add-dev");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["add", "--dev", "pytest"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV add --group dev pytest"));
}

#[test]
fn test_add_group_forwards_named_group() {
    let directory = project("add-group");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["add", "--group", "build", "cffi"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV add --group build cffi"));
}

#[test]
fn test_remove_delegates_to_uv() {
    let directory = project("remove");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["remove", "requests"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV remove requests"));
}

#[test]
fn test_sync_delegates_to_uv_without_arguments() {
    let directory = project("sync");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["sync"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV sync"));
}

#[test]
fn test_publish_forwards_flags_to_uv() {
    let directory = project("publish");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["publish", "--dry-run"]);
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV publish --dry-run"));
}

#[test]
fn test_package_reports_a_missing_uv() {
    let directory = project("missing");
    let uv = directory.join("no-such-uv");
    let output = run(&directory, &uv, &["add", "requests"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("install uv"));
}

#[test]
fn test_sync_uses_at_rune_project_environment() {
    let directory = project("sync-env");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["sync"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("UV sync"));
    assert!(stdout.contains("UV_ENV="));
    let env_line = stdout.lines().find(|l| l.starts_with("UV_ENV=")).unwrap();
    let value = env_line.trim_start_matches("UV_ENV=");
    assert!(value.ends_with("@rune") || value == "@rune");
}

#[test]
fn test_sync_dev_forwards_flag_to_uv() {
    let directory = project("sync-dev");
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["sync", "--dev"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV sync --dev"));
}

#[test]
fn test_sync_dev_rejected_when_capabilities_net_empty() {
    let directory = project("sync-dev-no-net");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.rune.capabilities]\nnet = []\n",
    )
    .unwrap();
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["sync", "--dev"]);
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(
        err.contains("[tool.rune.capabilities].net"),
        "stderr: {err}"
    );
}

#[test]
fn test_sync_dev_allowed_when_capabilities_net_granted() {
    let directory = project("sync-dev-net-ok");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.rune.capabilities]\nnet = [\"pypi.org\"]\n",
    )
    .unwrap();
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["sync", "--dev"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(String::from_utf8_lossy(&output.stdout).contains("UV sync --dev"));
}

#[test]
fn test_add_dev_rejected_when_capabilities_net_empty() {
    let directory = project("add-dev-no-net");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n\n[tool.rune.capabilities]\nnet = []\n",
    )
    .unwrap();
    let uv = passing_uv(&directory);
    let output = run(&directory, &uv, &["add", "--dev", "pytest"]);
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(
        err.contains("[tool.rune.capabilities].net"),
        "stderr: {err}"
    );
}
