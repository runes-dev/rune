use rune::lock_command::lock_hash;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

fn project(label: &str) -> PathBuf {
    let directory =
        std::env::temp_dir().join(format!("rune-lock-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\n",
    )
    .unwrap();
    directory
}

fn stub_uv(directory: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join("fake-uv.bat");
        let body = "@echo called> uv-called\r\n@if \"%1\"==\"lock\" echo version = 1> uv.lock\r\n@echo UV %*\r\n";
        std::fs::write(&path, body).unwrap();
        path
    } else {
        let path = directory.join("fake-uv");
        let body = "#!/bin/sh\necho called > uv-called\nif [ \"$1\" = \"lock\" ]; then echo version = 1 > uv.lock; fi\necho UV \"$@\"\n";
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

fn rejecting_uv(directory: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join("rejecting-uv.bat");
        let body = "@echo Detected a cycle in dependency-groups 1>&2\r\n@exit /b 1\r\n";
        std::fs::write(&path, body).unwrap();
        path
    } else {
        let path = directory.join("rejecting-uv");
        let body = "#!/bin/sh\necho \"Detected a cycle in dependency-groups\" >&2\nexit 1\n";
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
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
fn test_lock_writes_the_compiler_version_and_hash() {
    let directory = project("write");
    let uv = stub_uv(&directory);
    let output = run(&directory, &uv, &["lock"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let text = std::fs::read_to_string(directory.join("rune.lock")).unwrap();
    assert!(
        text.contains(&format!("compiler = \"{}\"", env!("CARGO_PKG_VERSION")))
            || text.contains(&format!("compiler = {}", env!("CARGO_PKG_VERSION")))
    );
    let hash = lock_hash(&text).unwrap();
    assert_eq!(hash.len(), 64);
}

#[test]
fn test_lock_records_the_python_runtime() {
    let directory = project("python-runtime");
    let uv = stub_uv(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    let text = std::fs::read_to_string(directory.join("rune.lock")).unwrap();
    assert!(text.contains("python = \""));
}

#[test]
fn test_lock_check_rejects_a_changed_python_runtime() {
    let directory = project("python-runtime-changed");
    let uv = stub_uv(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    let text = std::fs::read_to_string(directory.join("rune.lock")).unwrap();
    let changed: Vec<String> = text
        .lines()
        .map(|line| {
            if line.starts_with("python = ") {
                "python = \"0.0.1\"".to_string()
            } else {
                line.to_string()
            }
        })
        .collect();
    std::fs::write(directory.join("rune.lock"), changed.join("\n") + "\n").unwrap();
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("Python runtime changed"));
}

#[test]
fn test_lock_check_accepts_an_untouched_lock() {
    let directory = project("check");
    let uv = stub_uv(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
}

#[test]
fn test_lock_check_rejects_a_tampered_lock() {
    let directory = project("tampered");
    let uv = stub_uv(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    std::fs::write(directory.join("uv.lock"), "version = 2\n").unwrap();
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("run rune lock"));
}

#[test]
fn test_lock_check_rejects_a_changed_pyproject() {
    let directory = project("pyproject-changed");
    let uv = stub_uv(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"changed\"\n",
    )
    .unwrap();
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
}

#[test]
fn test_lock_rejects_pep735_include_group_cycles() {
    let directory = project("pep735-cycle");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependency-groups]\na = [{ include-group = \"b\" }]\nb = [{ include-group = \"a\" }]\n",
    )
    .unwrap();
    let uv = rejecting_uv(&directory);
    let output = run(&directory, &uv, &["lock"]);
    let stderr = stderr(&output);
    assert!(!output.status.success());
    assert!(stderr.to_ascii_lowercase().contains("cycle"), "{stderr}");
    assert!(!directory.join("rune.lock").exists());
}

#[test]
fn test_lock_check_requires_a_lock_file() {
    let directory = project("nolock");
    let uv = stub_uv(&directory);
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("rune.lock"));
}

#[test]
fn test_lock_check_rejects_a_missing_hash() {
    let directory = project("nohash");
    let uv = stub_uv(&directory);
    std::fs::write(directory.join("rune.lock"), "version = 1\n").unwrap();
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("missing sha256"));
}

#[test]
fn test_lock_check_rejects_an_invalid_hash() {
    let directory = project("badhash");
    let uv = stub_uv(&directory);
    std::fs::write(directory.join("rune.lock"), "sha256 = abc\n").unwrap();
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("invalid sha256"));
}

#[test]
fn test_lock_reports_a_missing_interpreter() {
    let directory = project("nointerpreter");
    let uv = stub_uv(&directory);
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["lock"])
        .env("RUNE_UV", uv)
        .env("RUNE_PYTHON", "rune-missing-interpreter")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
}

#[test]
fn test_sync_verifies_the_lock_before_calling_uv() {
    let directory = project("sync");
    let uv = stub_uv(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    std::fs::write(directory.join("uv.lock"), "version = 2\n").unwrap();
    let _ = std::fs::remove_file(directory.join("uv-called"));
    let output = run(&directory, &uv, &["sync"]);
    assert!(!output.status.success());
    assert!(!directory.join("uv-called").exists());
}

fn stub_uv_sync_dev(directory: &Path) -> PathBuf {
    if cfg!(windows) {
        let path = directory.join("fake-uv-sync-dev.bat");
        let body = "@if \"%1\"==\"lock\" echo version = 1> uv.lock\r\n@if \"%1\"==\"sync\" echo # dev group>> uv.lock\r\n@echo UV %*\r\n";
        std::fs::write(&path, body).unwrap();
        path
    } else {
        let path = directory.join("fake-uv-sync-dev");
        let body = "#!/bin/sh\nif [ \"$1\" = \"lock\" ]; then echo \"version = 1\" > uv.lock; fi\nif [ \"$1\" = \"sync\" ]; then echo \"# dev group\" >> uv.lock; fi\necho UV \"$@\"\n";
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

#[test]
fn test_sync_dev_change_is_detected_by_lock_check() {
    let directory = project("sync-dev-lock");
    let uv = stub_uv_sync_dev(&directory);
    assert!(run(&directory, &uv, &["lock"]).status.success());
    assert!(run(&directory, &uv, &["sync", "--dev"]).status.success());
    let output = run(&directory, &uv, &["lock", "--check"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("uv.lock changed"));
}

fn stub_uv_with_packages(directory: &Path) -> PathBuf {
    let uv_lock = "version = 1\nrequires-python = \">=3.12\"\n\n[[package]]\nname = \"requests\"\nversion = \"2.31.0\"\nsource = { registry = \"https://pypi.org/simple\" }\nsdist = { url = \"https://example.com/requests.tar.gz\", hash = \"sha256:aaa\" }\n";
    if cfg!(windows) {
        let content_path = directory.join("uv-lock-content");
        std::fs::write(&content_path, uv_lock).unwrap();
        let path = directory.join("fake-uv-pkgs.bat");
        let body = "@echo called> uv-called\r\n@if \"%1\"==\"lock\" copy /Y uv-lock-content uv.lock >nul\r\n@echo UV %*\r\n";
        std::fs::write(&path, body).unwrap();
        path
    } else {
        let path = directory.join("fake-uv-pkgs");
        let body = format!(
            "#!/bin/sh\necho called > uv-called\nif [ \"$1\" = \"lock\" ]; then cat > uv.lock << 'UVLOCK'\n{uv_lock}\nUVLOCK\nfi\necho UV \"$@\"\n"
        );
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    }
}

#[test]
fn test_lock_records_resolved_entries_tagged_runtime() {
    let directory = project("entries-runtime");
    let uv = stub_uv_with_packages(&directory);
    let output = run(&directory, &uv, &["lock"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let lock = std::fs::read_to_string(directory.join("rune.lock")).unwrap();
    assert!(lock.contains("requests"));
    assert!(lock.contains("runtime"));
}

#[test]
fn test_lock_records_dev_and_build_group_entries() {
    let directory = project("entries-groups");
    std::fs::write(
        directory.join("pyproject.toml"),
        "[project]\nname = \"demo\"\nversion = \"0.1.0\"\ndependencies = [\"requests>=2\"]\n\n[dependency-groups]\ndev = [\"pytest>=8\"]\nbuild = [\"cffi>=1\"]\n",
    )
    .unwrap();
    let uv_lock = "version = 1\n\n[[package]]\nname = \"requests\"\nversion = \"2.31.0\"\nsdist = { url = \"https://example.com/requests.tar.gz\", hash = \"sha256:aaa\" }\n\n[[package]]\nname = \"pytest\"\nversion = \"8.0.0\"\nsdist = { url = \"https://example.com/pytest.tar.gz\", hash = \"sha256:bbb\" }\n\n[[package]]\nname = \"cffi\"\nversion = \"1.17.0\"\nsdist = { url = \"https://example.com/cffi.tar.gz\", hash = \"sha256:ccc\" }\n";
    let uv = if cfg!(windows) {
        let content_path = directory.join("uv-lock-content-groups");
        std::fs::write(&content_path, uv_lock).unwrap();
        let path = directory.join("fake-uv-groups.bat");
        let body =
            "@if \"%1\"==\"lock\" copy /Y uv-lock-content-groups uv.lock >nul\r\n@echo UV %*\r\n";
        std::fs::write(&path, body).unwrap();
        path
    } else {
        let path = directory.join("fake-uv-groups");
        let body = format!(
            "#!/bin/sh\nif [ \"$1\" = \"lock\" ]; then cat > uv.lock << 'UVLOCK'\n{uv_lock}\nUVLOCK\nfi\necho UV \"$@\"\n"
        );
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        path
    };
    let output = run(&directory, &uv, &["lock"]);
    assert!(output.status.success(), "stderr: {}", stderr(&output));
    let lock = std::fs::read_to_string(directory.join("rune.lock")).unwrap();
    assert!(lock.contains("requests"));
    assert!(lock.contains("pytest"));
    assert!(lock.contains("cffi"));
    assert!(lock.contains("runtime"));
    assert!(lock.contains("dev"));
    assert!(lock.contains("build"));
}
