use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FIXTURE_SCRIPT: &str = r#"
import hashlib
import pathlib
import sys
import tarfile
import zipfile

stage = pathlib.Path(sys.argv[1])
archive = pathlib.Path(sys.argv[2])
archive_format = sys.argv[3]
rune_name = sys.argv[4]
rx_name = sys.argv[5]

binary = stage / "rune" / "bin"
binary.mkdir(parents=True)
(binary / rune_name).write_text("new-rune\n", encoding="utf-8")
(binary / rx_name).write_text("new-rx\n", encoding="utf-8")

archive.parent.mkdir(parents=True, exist_ok=True)
if archive_format == "zip":
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_STORED) as contents:
        for path in sorted((stage / "rune").rglob("*")):
            if path.is_file():
                contents.write(path, f"rune/{path.relative_to(stage / 'rune').as_posix()}")
else:
    with tarfile.open(archive, "w:gz") as contents:
        contents.add(stage / "rune", arcname="rune")

digest = hashlib.sha256(archive.read_bytes()).hexdigest()
(archive.with_name(archive.name + ".sha256")).write_text(
    f"{digest}  {archive.name}\n", encoding="utf-8"
)
"#;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-upgrade-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    directory
}

fn asset_name(version: &str) -> String {
    let operating_system = if cfg!(target_os = "linux") {
        "linux"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "windows"
    };
    let architecture = if cfg!(target_arch = "x86_64") {
        "x86_64"
    } else {
        "arm64"
    };
    let extension = if cfg!(windows) { "zip" } else { "tar.gz" };
    format!("rune-{version}-{operating_system}-{architecture}.{extension}")
}

fn rune_name() -> &'static str {
    if cfg!(windows) {
        "rune.exe"
    } else {
        "rune"
    }
}

fn rx_name() -> &'static str {
    if cfg!(windows) {
        "rx.exe"
    } else {
        "rx"
    }
}

fn file_url(path: &Path) -> String {
    let path = path.canonicalize().unwrap();
    let text = path.display().to_string().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    if text.starts_with('/') {
        format!("file://{text}")
    } else {
        format!("file:///{text}")
    }
}

fn write_release(directory: &Path, version: &str) -> PathBuf {
    let asset = asset_name(version);
    let archive = directory
        .join("releases")
        .join("download")
        .join(format!("v{version}"))
        .join(&asset);
    let stage = directory.join("stage");
    let python = rune::test_command::interpreter(std::env::var("RUNE_PYTHON").ok());
    let output = Command::new(python)
        .arg("-c")
        .arg(FIXTURE_SCRIPT)
        .arg(&stage)
        .arg(&archive)
        .arg(if cfg!(windows) { "zip" } else { "tar" })
        .arg(rune_name())
        .arg(rx_name())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    archive
}

fn upgrade() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_rune"));
    command.arg("upgrade");
    command.env_remove("RUNE_VERSION");
    command.env_remove("RUNE_REPO");
    command.env_remove("RUNE_INSTALL_DIR");
    command.env_remove("RUNE_RELEASE_API");
    command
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

fn install(directory: &Path) -> Output {
    upgrade()
        .env("RUNE_VERSION", "9.9.9")
        .env("RUNE_REPO", file_url(directory))
        .env("RUNE_INSTALL_DIR", directory.join("install"))
        .output()
        .unwrap()
}

#[test]
fn test_upgrade_creates_the_version_directory() {
    let directory = project("version-dir");
    write_release(&directory, "9.9.9");
    let output = install(&directory);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let binary = directory
        .join("install")
        .join("versions")
        .join("9.9.9")
        .join("bin")
        .join(rune_name());
    assert!(binary.is_file());
}

#[test]
fn test_upgrade_publishes_the_new_binary() {
    let directory = project("publish-rune");
    write_release(&directory, "9.9.9");
    assert!(install(&directory).status.success());
    let binary = directory.join("install").join("bin").join(rune_name());
    assert!(std::fs::read_to_string(binary)
        .unwrap()
        .contains("new-rune"));
}

#[test]
fn test_upgrade_publishes_the_rx_alias() {
    let directory = project("publish-rx");
    write_release(&directory, "9.9.9");
    assert!(install(&directory).status.success());
    let binary = directory.join("install").join("bin").join(rx_name());
    assert!(std::fs::read_to_string(binary).unwrap().contains("new-rx"));
}

#[test]
fn test_upgrade_reports_the_installed_version() {
    let directory = project("report");
    write_release(&directory, "9.9.9");
    let output = install(&directory);
    assert!(stdout(&output).contains("rune 9.9.9 installed"));
}

#[test]
fn test_upgrade_is_a_no_op_on_the_current_version() {
    let directory = project("current");
    let output = upgrade()
        .env("RUNE_VERSION", env!("CARGO_PKG_VERSION"))
        .env("RUNE_INSTALL_DIR", directory.join("install"))
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(stdout(&output).contains("is up to date"));
}

#[test]
fn test_upgrade_rejects_a_bad_checksum() {
    let directory = project("bad-checksum");
    let archive = write_release(&directory, "9.9.9");
    let name = archive.file_name().unwrap().to_string_lossy().into_owned();
    std::fs::write(
        archive.with_file_name(format!("{name}.sha256")),
        format!("{}  {name}\n", "0".repeat(64)),
    )
    .unwrap();
    let output = install(&directory);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("checksum mismatch"));
}

#[test]
fn test_upgrade_refuses_an_unmanaged_binary() {
    let output = upgrade().env("RUNE_VERSION", "9.9.9").output().unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("not installed by the rune installer"));
}

#[test]
fn test_upgrade_reports_a_download_failure() {
    let directory = project("download-failure");
    let output = upgrade()
        .env("RUNE_VERSION", "9.9.9")
        .env("RUNE_REPO", file_url(&directory))
        .env("RUNE_INSTALL_DIR", directory.join("install"))
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(stderr(&output).contains("download"));
}

#[test]
fn test_upgrade_uses_the_latest_release() {
    let directory = project("latest");
    write_release(&directory, "9.9.9");
    let latest = directory.join("latest.json");
    std::fs::write(&latest, "{\"tag_name\":\"v9.9.9\"}\n").unwrap();
    let output = upgrade()
        .env("RUNE_REPO", file_url(&directory))
        .env("RUNE_RELEASE_API", file_url(&latest))
        .env("RUNE_INSTALL_DIR", directory.join("install"))
        .output()
        .unwrap();
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    assert!(stdout(&output).contains("rune 9.9.9 installed"));
}
