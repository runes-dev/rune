use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

const DEFAULT_REPOSITORY: &str = "https://github.com/runes-dev/rune";
const WINGET_PACKAGE: &str = "Espoir-Loem.rune";

static TEMPORARY_ID: AtomicU64 = AtomicU64::new(0);

pub fn run() -> Result<(), String> {
    let version = target_version()?;
    if parse_version(&version)? == parse_version(env!("CARGO_PKG_VERSION"))? {
        println!("rune {version} is up to date");
        return Ok(());
    }
    let root = install_root()?;
    let asset = asset_name(&version)?;
    let temporary = TemporaryDirectory::create()?;
    let archive = temporary.path().join(&asset);
    let checksum = temporary.path().join(format!("{asset}.sha256"));
    let base = release_base(&repository(), &version);
    download(&format!("{base}/{asset}"), &archive)?;
    download(&format!("{base}/{asset}.sha256"), &checksum)?;
    verify_checksum(&archive, &checksum)?;
    install_version(&root, &version, &archive)?;
    println!("rune {version} installed to {}", root.join("bin").display());
    Ok(())
}

fn target_version() -> Result<String, String> {
    match env::var("RUNE_VERSION") {
        Ok(value) if !value.trim().is_empty() => normalize_version(&value),
        _ => {
            let api = match env::var("RUNE_RELEASE_API") {
                Ok(value) if !value.trim().is_empty() => value,
                _ => release_api(&repository())?,
            };
            parse_latest_tag(&fetch_text(&api)?)
        }
    }
}

fn repository() -> String {
    env::var("RUNE_REPO")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_REPOSITORY.to_string())
}

fn release_base(repository: &str, version: &str) -> String {
    format!(
        "{}/releases/download/v{version}",
        repository.trim_end_matches('/')
    )
}

fn normalize_version(value: &str) -> Result<String, String> {
    let trimmed = value.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let parts: Vec<&str> = trimmed.split('.').collect();
    let valid = parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    if !valid {
        return Err(format!("rune upgrade: invalid version: {value}"));
    }
    Ok(trimmed.to_string())
}

fn parse_version(value: &str) -> Result<(u64, u64, u64), String> {
    let normalized = normalize_version(value)?;
    let numbers: Vec<u64> = normalized
        .split('.')
        .map(|part| part.parse::<u64>())
        .collect::<Result<Vec<u64>, _>>()
        .map_err(|_| format!("rune upgrade: invalid version: {value}"))?;
    Ok((numbers[0], numbers[1], numbers[2]))
}

fn asset_name(version: &str) -> Result<String, String> {
    asset_for(version, env::consts::OS, env::consts::ARCH)
}

fn asset_for(version: &str, operating_system: &str, architecture: &str) -> Result<String, String> {
    let system = match operating_system {
        "linux" => "linux",
        "macos" => "macos",
        "windows" => "windows",
        other => return Err(format!("rune upgrade: unsupported system: {other}")),
    };
    let architecture = match architecture {
        "x86_64" => "x86_64",
        "aarch64" if system != "windows" => "arm64",
        "aarch64" => return Err("rune upgrade: windows arm64 is not published".to_string()),
        other => return Err(format!("rune upgrade: unsupported architecture: {other}")),
    };
    let extension = if system == "windows" { "zip" } else { "tar.gz" };
    Ok(format!(
        "rune-{version}-{system}-{architecture}.{extension}"
    ))
}

fn release_api(repository: &str) -> Result<String, String> {
    let base = repository.trim_end_matches('/').trim_end_matches(".git");
    let path = base.strip_prefix("https://github.com/").ok_or_else(|| {
        "rune upgrade: set RUNE_RELEASE_API when RUNE_REPO is not a GitHub repository".to_string()
    })?;
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() != 2 || parts.iter().any(|part| part.is_empty()) {
        return Err("rune upgrade: RUNE_REPO must name a GitHub owner and repository".to_string());
    }
    Ok(format!(
        "https://api.github.com/repos/{path}/releases/latest"
    ))
}

fn parse_latest_tag(body: &str) -> Result<String, String> {
    let key = "\"tag_name\"";
    let start = body
        .find(key)
        .ok_or("rune upgrade: the release response has no tag_name")?;
    let rest = body[start + key.len()..].trim_start();
    let rest = rest
        .strip_prefix(':')
        .ok_or("rune upgrade: the release response has no tag_name")?
        .trim_start();
    let rest = rest
        .strip_prefix('"')
        .ok_or("rune upgrade: the release response has no tag_name")?;
    let end = rest
        .find('"')
        .ok_or("rune upgrade: the release response has no tag_name")?;
    normalize_version(&rest[..end])
}

fn install_root() -> Result<PathBuf, String> {
    if let Some(value) = env::var_os("RUNE_INSTALL_DIR") {
        if !value.is_empty() {
            return Ok(PathBuf::from(value));
        }
    }
    let executable = env::current_exe()
        .map_err(|error| format!("rune upgrade: cannot locate the rune binary: {error}"))?;
    detect_install_root(&executable).ok_or_else(|| unmanaged_message(&executable))
}

fn detect_install_root(executable: &Path) -> Option<PathBuf> {
    unix_install_root(executable).or_else(|| windows_install_root(executable))
}

fn unix_install_root(executable: &Path) -> Option<PathBuf> {
    let parts: Vec<&std::ffi::OsStr> = executable.iter().collect();
    let index = parts.iter().position(|part| *part == "versions")?;
    if parts.len() != index + 4 || parts[index + 2] != "bin" {
        return None;
    }
    let mut root = PathBuf::new();
    root.extend(&parts[..index]);
    Some(root)
}

fn windows_install_root(executable: &Path) -> Option<PathBuf> {
    if executable.file_stem()? != "rune" {
        return None;
    }
    let bin = executable.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    let root = bin.parent()?;
    if !root.join("versions").is_dir() {
        return None;
    }
    Some(root.to_path_buf())
}

fn unmanaged_message(executable: &Path) -> String {
    match package_manager(executable) {
        Some(command) => format!(
            "rune upgrade: this binary is managed by a package manager; run `{command}` instead"
        ),
        None => "rune upgrade: this binary was not installed by the rune installer; rerun the installer to upgrade".to_string(),
    }
}

fn package_manager(executable: &Path) -> Option<String> {
    let text = executable.to_string_lossy().replace('\\', "/");
    if text.contains("/Cellar/") || text.contains("/homebrew/") {
        return Some("brew upgrade rune".to_string());
    }
    if text.contains("/scoop/apps/") {
        return Some("scoop update rune".to_string());
    }
    if text.to_ascii_lowercase().contains("/winget/") {
        return Some(format!("winget upgrade {WINGET_PACKAGE}"));
    }
    if text == "/usr/bin/rune" {
        return Some("sudo apt-get install --only-upgrade rune".to_string());
    }
    None
}

struct TemporaryDirectory(PathBuf);

impl TemporaryDirectory {
    fn create() -> Result<Self, String> {
        let id = TEMPORARY_ID.fetch_add(1, Ordering::Relaxed);
        let path = env::temp_dir().join(format!("rune-upgrade-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path)
            .map_err(|error| format!("rune upgrade: cannot create {}: {error}", path.display()))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TemporaryDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(not(windows))]
fn download(url: &str, destination: &Path) -> Result<(), String> {
    let output = Command::new("curl")
        .args(["-fsSL", "--retry", "2", "--retry-delay", "1", "-o"])
        .arg(destination)
        .arg(url)
        .output()
        .map_err(|error| format!("rune upgrade: cannot run curl: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "rune upgrade: download failed: {}",
        first_line(&output.stderr)
    ))
}

#[cfg(windows)]
fn download(url: &str, destination: &Path) -> Result<(), String> {
    let script = "$ProgressPreference='SilentlyContinue'; $uri=[Uri]$env:RUNE_UPGRADE_URL; if ($uri.IsFile) { Copy-Item -LiteralPath $uri.LocalPath -Destination $env:RUNE_UPGRADE_DEST -Force } else { Invoke-WebRequest -UseBasicParsing -Uri $env:RUNE_UPGRADE_URL -OutFile $env:RUNE_UPGRADE_DEST }";
    powershell_output(
        powershell(script)
            .env("RUNE_UPGRADE_URL", url)
            .env("RUNE_UPGRADE_DEST", destination),
    )
    .map_err(|error| {
        let detail = error.strip_prefix("rune upgrade: ").unwrap_or(&error);
        format!("rune upgrade: download failed: {detail}")
    })?;
    if destination.is_file() {
        return Ok(());
    }
    Err(format!("rune upgrade: download failed: {url}"))
}

#[cfg(not(windows))]
fn fetch_text(url: &str) -> Result<String, String> {
    let output = Command::new("curl")
        .args(["-fsSL", url])
        .output()
        .map_err(|error| format!("rune upgrade: cannot run curl: {error}"))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(format!(
        "rune upgrade: download failed: {}",
        first_line(&output.stderr)
    ))
}

#[cfg(windows)]
fn fetch_text(url: &str) -> Result<String, String> {
    let script = "$uri=[Uri]$env:RUNE_UPGRADE_URL; if ($uri.IsFile) { Get-Content -Raw -LiteralPath $uri.LocalPath } else { (Invoke-WebRequest -UseBasicParsing -Uri $env:RUNE_UPGRADE_URL).Content }";
    powershell_output(powershell(script).env("RUNE_UPGRADE_URL", url))
}

#[cfg(windows)]
fn powershell(script: &str) -> Command {
    let mut command = Command::new("powershell");
    // A pwsh caller leaks its module path, which hides Get-FileHash and Expand-Archive.
    command.env_remove("PSModulePath");
    let script = format!("$ErrorActionPreference='Stop'; {script}");
    command.args(["-NoProfile", "-NonInteractive", "-Command", script.as_str()]);
    command
}

#[cfg(windows)]
fn powershell_output(command: &mut Command) -> Result<String, String> {
    let output = command
        .output()
        .map_err(|error| format!("rune upgrade: cannot run powershell: {error}"))?;
    if !output.status.success() {
        return Err(format!("rune upgrade: {}", first_line(&output.stderr)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("command failed")
        .trim()
        .to_string()
}

fn verify_checksum(archive: &Path, checksum: &Path) -> Result<(), String> {
    let text = fs::read_to_string(checksum)
        .map_err(|error| format!("rune upgrade: cannot read {}: {error}", checksum.display()))?;
    let expected = checksum_digest(&text)?;
    let actual = sha256_file(archive)?;
    if expected == actual {
        return Ok(());
    }
    Err(format!(
        "rune upgrade: checksum mismatch for {}: expected {expected}, got {actual}",
        archive.display()
    ))
}

fn checksum_digest(text: &str) -> Result<String, String> {
    let token = text
        .split_whitespace()
        .next()
        .ok_or("rune upgrade: the checksum file is empty")?;
    validate_digest(token)
}

fn validate_digest(value: &str) -> Result<String, String> {
    let digest = value.trim().to_ascii_lowercase();
    if digest.len() == 64
        && digest
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return Ok(digest);
    }
    Err(format!("rune upgrade: invalid SHA256 digest: {value}"))
}

#[cfg(not(windows))]
fn sha256_file(path: &Path) -> Result<String, String> {
    if let Ok(output) = Command::new("sha256sum").arg(path).output() {
        if output.status.success() {
            return digest_from_output(&output.stdout);
        }
    }
    let output = Command::new("shasum")
        .args(["-a", "256"])
        .arg(path)
        .output()
        .map_err(|error| format!("rune upgrade: no SHA256 tool found: {error}"))?;
    if output.status.success() {
        return digest_from_output(&output.stdout);
    }
    Err(format!(
        "rune upgrade: cannot hash {}: {}",
        path.display(),
        first_line(&output.stderr)
    ))
}

#[cfg(not(windows))]
fn digest_from_output(stdout: &[u8]) -> Result<String, String> {
    checksum_digest(&String::from_utf8_lossy(stdout))
}

#[cfg(windows)]
fn sha256_file(path: &Path) -> Result<String, String> {
    let script =
        "(Get-FileHash -Algorithm SHA256 -LiteralPath $env:RUNE_UPGRADE_FILE).Hash.ToLowerInvariant()";
    let output = powershell_output(powershell(script).env("RUNE_UPGRADE_FILE", path))?;
    validate_digest(&output)
}

#[cfg(not(windows))]
fn extract(archive: &Path, destination: &Path) -> Result<(), String> {
    let output = Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(destination)
        .arg("--strip-components=1")
        .output()
        .map_err(|error| format!("rune upgrade: cannot run tar: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "rune upgrade: cannot extract {}: {}",
        archive.display(),
        first_line(&output.stderr)
    ))
}

#[cfg(windows)]
fn extract(archive: &Path, destination: &Path) -> Result<(), String> {
    let script = "Expand-Archive -LiteralPath $env:RUNE_UPGRADE_ARCHIVE -DestinationPath $env:RUNE_UPGRADE_DEST -Force";
    powershell_output(
        powershell(script)
            .env("RUNE_UPGRADE_ARCHIVE", archive)
            .env("RUNE_UPGRADE_DEST", destination),
    )
    .map(|_| ())
}

fn install_version(root: &Path, version: &str, archive: &Path) -> Result<(), String> {
    let versions = root.join("versions");
    fs::create_dir_all(&versions).map_err(|error| {
        format!(
            "rune upgrade: cannot create {}: {error}",
            versions.display()
        )
    })?;
    let id = TEMPORARY_ID.fetch_add(1, Ordering::Relaxed);
    let staging = versions.join(format!(".install-{}-{id}", std::process::id()));
    fs::create_dir_all(&staging)
        .map_err(|error| format!("rune upgrade: cannot create {}: {error}", staging.display()))?;
    let result = stage_and_move(&staging, &versions, version, archive)
        .and_then(|()| publish(&versions.join(version), root));
    let _ = fs::remove_dir_all(&staging);
    result
}

fn stage_and_move(
    staging: &Path,
    versions: &Path,
    version: &str,
    archive: &Path,
) -> Result<(), String> {
    extract(archive, staging)?;
    let staged = staged_tree(staging)?;
    let target = versions.join(version);
    if target.exists() {
        fs::remove_dir_all(&target).map_err(|error| {
            format!("rune upgrade: cannot replace {}: {error}", target.display())
        })?;
    }
    fs::rename(&staged, &target)
        .map_err(|error| format!("rune upgrade: cannot install {}: {error}", target.display()))
}

#[cfg(not(windows))]
fn staged_tree(staging: &Path) -> Result<PathBuf, String> {
    validate_tree(staging)?;
    Ok(staging.to_path_buf())
}

#[cfg(windows)]
fn staged_tree(staging: &Path) -> Result<PathBuf, String> {
    let tree = staging.join("rune");
    validate_tree(&tree)?;
    Ok(tree)
}

fn validate_tree(tree: &Path) -> Result<(), String> {
    let rune = tree.join("bin").join(binary_name("rune"));
    let rx = tree.join("bin").join(binary_name("rx"));
    if rune.is_file() && rx.is_file() {
        return Ok(());
    }
    Err("rune upgrade: the release archive does not contain rune and rx".to_string())
}

fn binary_name(stem: &str) -> String {
    if cfg!(windows) {
        format!("{stem}.exe")
    } else {
        stem.to_string()
    }
}

#[cfg(unix)]
fn publish(version: &Path, root: &Path) -> Result<(), String> {
    let bin = root.join("bin");
    fs::create_dir_all(&bin)
        .map_err(|error| format!("rune upgrade: cannot create {}: {error}", bin.display()))?;
    publish_symlink(&version.join("bin").join("rune"), &bin.join("rune"))?;
    publish_symlink(&version.join("bin").join("rx"), &bin.join("rx"))
}

#[cfg(unix)]
fn publish_symlink(source: &Path, link: &Path) -> Result<(), String> {
    let id = TEMPORARY_ID.fetch_add(1, Ordering::Relaxed);
    let name = link
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let temporary = link.with_file_name(format!(".{name}.upgrade-{id}"));
    let _ = fs::remove_file(&temporary);
    std::os::unix::fs::symlink(source, &temporary)
        .map_err(|error| format!("rune upgrade: cannot link {}: {error}", link.display()))?;
    fs::rename(&temporary, link).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("rune upgrade: cannot publish {}: {error}", link.display())
    })
}

#[cfg(windows)]
fn publish(version: &Path, root: &Path) -> Result<(), String> {
    let bin = root.join("bin");
    fs::create_dir_all(&bin)
        .map_err(|error| format!("rune upgrade: cannot create {}: {error}", bin.display()))?;
    cleanup_old_binaries(&bin);
    copy_libraries(&version.join("bin"), &bin)?;
    replace_binary(&version.join("bin").join("rune.exe"), &bin.join("rune.exe"))?;
    replace_binary(&version.join("bin").join("rx.exe"), &bin.join("rx.exe"))
}

/// The launcher in `bin` loads python314.dll from its own directory, so an
/// upgrade copies the runtime DLLs of the new version next to it.
#[cfg(windows)]
fn copy_libraries(source: &Path, destination: &Path) -> Result<(), String> {
    let entries = fs::read_dir(source)
        .map_err(|error| format!("rune upgrade: cannot read {}: {error}", source.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|value| value.to_str()) != Some("dll") {
            continue;
        }
        let target = destination.join(entry.file_name());
        fs::copy(&path, &target).map_err(|error| {
            format!(
                "rune upgrade: close other rune processes and retry: {}: {error}",
                target.display()
            )
        })?;
    }
    Ok(())
}

#[cfg(windows)]
fn replace_binary(source: &Path, target: &Path) -> Result<(), String> {
    let id = TEMPORARY_ID.fetch_add(1, Ordering::Relaxed);
    let staged = target.with_file_name(format!(".rune-upgrade-{id}.exe"));
    fs::copy(source, &staged)
        .map_err(|error| format!("rune upgrade: cannot stage {}: {error}", target.display()))?;
    if target.exists() {
        let stem = target
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let old = target.with_file_name(format!("{stem}-old-{id}.exe"));
        fs::rename(target, &old).map_err(|error| {
            format!("rune upgrade: close other rune processes and retry: {error}")
        })?;
        if let Err(error) = fs::rename(&staged, target) {
            let _ = fs::rename(&old, target);
            return Err(format!(
                "rune upgrade: cannot publish {}: {error}",
                target.display()
            ));
        }
        let _ = fs::remove_file(&old);
    } else {
        fs::rename(&staged, target).map_err(|error| {
            format!("rune upgrade: cannot publish {}: {error}", target.display())
        })?;
    }
    Ok(())
}

#[cfg(windows)]
fn cleanup_old_binaries(bin: &Path) {
    let Ok(entries) = fs::read_dir(bin) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("rune-old-") || name.starts_with("rx-old-") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temporary(label: &str) -> PathBuf {
        let path =
            env::temp_dir().join(format!("rune-upgrade-unit-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn test_normalize_version_strips_the_tag_prefix() {
        assert_eq!(normalize_version("v1.2.3").unwrap(), "1.2.3");
    }

    #[test]
    fn test_normalize_version_rejects_a_malformed_value() {
        assert!(normalize_version("1.2").is_err());
    }

    #[test]
    fn test_parse_version_orders_the_components() {
        assert!(parse_version("0.2.1").unwrap() < parse_version("0.3.0").unwrap());
    }

    #[test]
    fn test_asset_for_maps_linux_x86_64() {
        assert_eq!(
            asset_for("1.2.3", "linux", "x86_64").unwrap(),
            "rune-1.2.3-linux-x86_64.tar.gz"
        );
    }

    #[test]
    fn test_asset_for_maps_macos_arm64() {
        assert_eq!(
            asset_for("1.2.3", "macos", "aarch64").unwrap(),
            "rune-1.2.3-macos-arm64.tar.gz"
        );
    }

    #[test]
    fn test_asset_for_maps_windows_x86_64() {
        assert_eq!(
            asset_for("1.2.3", "windows", "x86_64").unwrap(),
            "rune-1.2.3-windows-x86_64.zip"
        );
    }

    #[test]
    fn test_asset_for_rejects_windows_arm64() {
        assert!(asset_for("1.2.3", "windows", "aarch64").is_err());
    }

    #[test]
    fn test_release_base_keeps_the_version_path() {
        assert_eq!(
            release_base("https://example.test/rune/", "1.2.3"),
            "https://example.test/rune/releases/download/v1.2.3"
        );
    }

    #[test]
    fn test_release_api_maps_a_github_repository() {
        assert_eq!(
            release_api("https://github.com/runes-dev/rune").unwrap(),
            "https://api.github.com/repos/runes-dev/rune/releases/latest"
        );
    }

    #[test]
    fn test_release_api_rejects_a_non_github_repository() {
        assert!(release_api("https://example.test/rune").is_err());
    }

    #[test]
    fn test_parse_latest_tag_reads_the_tag() {
        let body = "{\n  \"tag_name\": \"v9.9.9\",\n  \"name\": \"rune\"\n}";
        assert_eq!(parse_latest_tag(body).unwrap(), "9.9.9");
    }

    #[test]
    fn test_parse_latest_tag_rejects_a_missing_tag() {
        assert!(parse_latest_tag("{\"name\":\"rune\"}").is_err());
    }

    #[test]
    fn test_checksum_digest_reads_the_first_token() {
        let digest = "a".repeat(64);
        assert_eq!(
            checksum_digest(&format!("{digest}  rune.tar.gz\n")).unwrap(),
            digest
        );
    }

    #[test]
    fn test_validate_digest_rejects_a_short_value() {
        assert!(validate_digest("abc").is_err());
    }

    #[test]
    fn test_unix_install_root_walks_back_from_the_version() {
        let path = Path::new("/home/me/.rune/versions/0.2.1/bin/rune");
        assert_eq!(
            unix_install_root(path).unwrap(),
            PathBuf::from("/home/me/.rune")
        );
    }

    #[test]
    fn test_unix_install_root_ignores_a_source_build() {
        assert!(unix_install_root(Path::new("/tmp/rune/target/debug/rune")).is_none());
    }

    #[test]
    fn test_windows_install_root_reads_the_bin_directory() {
        let root = temporary("windows-root");
        fs::create_dir_all(root.join("versions")).unwrap();
        let executable = root.join("bin").join("rune.exe");
        assert_eq!(windows_install_root(&executable), Some(root.clone()));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_windows_install_root_requires_versions() {
        let root = temporary("windows-no-versions");
        let executable = root.join("bin").join("rune.exe");
        assert!(windows_install_root(&executable).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn test_copy_libraries_puts_the_runtime_next_to_the_launcher() {
        let root = temporary("windows-libraries");
        let source = root.join("versions").join("0.3.0").join("bin");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("python314.dll"), b"library").unwrap();
        fs::create_dir_all(root.join("bin")).unwrap();
        copy_libraries(&source, &root.join("bin")).unwrap();
        assert!(root.join("bin").join("python314.dll").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_package_manager_names_brew() {
        let command = package_manager(Path::new("/opt/homebrew/Cellar/rune/0.2.1/bin/rune"));
        assert_eq!(command.unwrap(), "brew upgrade rune");
    }

    #[test]
    fn test_package_manager_names_scoop() {
        let command = package_manager(Path::new(
            "C:/Users/me/scoop/apps/rune/current/bin/rune.exe",
        ));
        assert_eq!(command.unwrap(), "scoop update rune");
    }

    #[test]
    fn test_package_manager_names_winget() {
        let command = package_manager(Path::new(
            "C:/Users/me/AppData/Local/Microsoft/WinGet/Packages/rune/rune.exe",
        ));
        assert_eq!(command.unwrap(), format!("winget upgrade {WINGET_PACKAGE}"));
    }

    #[test]
    fn test_package_manager_names_apt() {
        let command = package_manager(Path::new("/usr/bin/rune"));
        assert_eq!(command.unwrap(), "sudo apt-get install --only-upgrade rune");
    }
}
