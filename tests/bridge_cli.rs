#![cfg(all(feature = "python-bridge", unix))]

use std::ops::Deref;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Workspace(PathBuf);

impl Deref for Workspace {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Workspace {
    fn new(label: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("rune-bridge-cli-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Workspace(directory)
    }

    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.join(name);
        std::fs::write(&path, source).unwrap();
        path
    }
}

fn runtime_root() -> PathBuf {
    let python = PathBuf::from(env!("RUNE_BUILD_PYTHON"));
    python.parent().unwrap().parent().unwrap().to_path_buf()
}

fn rune(workspace: &Workspace) -> PathBuf {
    let executable = workspace.join("bin").join("rune");
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    let temporary = executable.with_extension("tmp");
    std::fs::copy(env!("CARGO_BIN_EXE_rune"), &temporary).unwrap();
    std::fs::rename(&temporary, &executable).unwrap();
    symlink(runtime_root(), workspace.join("runtime")).unwrap();
    executable
}

fn run(workspace: &Workspace, script: &Path) -> Output {
    Command::new(rune(workspace))
        .arg("--fallback")
        .arg(script)
        .env_remove("RUNE_PYTHON")
        .output()
        .unwrap()
}

#[test]
fn test_bridge_prints_from_the_rune_process() {
    let workspace = Workspace::new("prints");
    let script = workspace.write("main.py", "import os\nprint(\"hello\", os.name)\n");
    let output = run(&workspace, &script);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        (
            output.status.code(),
            stdout.as_str(),
            output.stderr.is_empty()
        ),
        (Some(0), "hello posix\n", true)
    );
}

#[test]
fn test_bridge_runs_the_script_in_the_rune_process() {
    let workspace = Workspace::new("pid");
    let script = workspace.write(
        "main.py",
        "import os\nopen(__file__ + \".pid\", \"w\", encoding=\"utf-8\").write(str(os.getppid()))\n",
    );
    let output = run(&workspace, &script);
    let marker = PathBuf::from(format!("{}.pid", script.display()));
    let parent = std::fs::read_to_string(marker).unwrap();
    assert_eq!(
        (output.status.code(), parent.trim()),
        (Some(0), std::process::id().to_string().as_str())
    );
}

#[test]
fn test_bridge_returns_the_system_exit_code() {
    let workspace = Workspace::new("exit");
    let script = workspace.write("main.py", "import sys\nsys.exit(3)\n");
    let output = run(&workspace, &script);
    assert_eq!(output.status.code(), Some(3));
}

#[test]
fn test_bridge_prints_an_uncaught_traceback() {
    let workspace = Workspace::new("traceback");
    let script = workspace.write("main.py", "import sys\nraise ValueError(\"boom\")\n");
    let output = run(&workspace, &script);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert_eq!(
        (output.status.code(), stderr.contains("ValueError: boom")),
        (Some(1), true)
    );
}

#[test]
fn test_bridge_flushes_non_ascii_output() {
    let workspace = Workspace::new("non-ascii");
    let script = workspace.write("main.py", "import os\nprint(\"caf\u{e9}\")\n");
    let output = run(&workspace, &script);
    assert_eq!(output.stdout, "caf\u{e9}\n".as_bytes());
}

#[test]
fn test_bridge_uses_the_embedded_runtime() {
    let workspace = Workspace::new("runtime");
    let script = workspace.write("main.py", "import sys\nprint(sys.executable)\n");
    let output = run(&workspace, &script);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        stdout.trim(),
        workspace
            .join("runtime/bin/python3")
            .display()
            .to_string()
            .as_str()
    );
}

#[test]
fn test_python_override_keeps_the_subprocess() {
    let workspace = Workspace::new("override");
    let stub = workspace.join("python-stub");
    let marker = workspace.join("stub.txt");
    std::fs::write(
        &stub,
        format!(
            "#!/bin/sh\nif [ \"$1\" = \"-c\" ]; then echo 3.12.7; exit 0; fi\necho \"$@\" > {}\n",
            marker.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = workspace.write("main.py", "import os\nprint(\"hello\")\n");
    let output = Command::new(rune(&workspace))
        .arg("--fallback")
        .arg(&script)
        .env("RUNE_PYTHON", &stub)
        .output()
        .unwrap();
    let called = std::fs::read_to_string(marker).unwrap();
    assert_eq!(
        (output.status.code(), called.trim()),
        (Some(0), script.display().to_string().as_str())
    );
}
