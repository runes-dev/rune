#![cfg(all(feature = "python-bridge", unix))]

use std::ops::Deref;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};

/// Linux fails an exec with ETXTBSY while any process holds a writable
/// descriptor to the same inode, including a child forked by another test
/// thread during the copy of this file's binary. Every copy and every spawn
/// takes this lock, so no fork can overlap a copy.
static SPAWN: Mutex<()> = Mutex::new(());

fn spawning() -> MutexGuard<'static, ()> {
    SPAWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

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
        let workspace = Workspace(directory);
        workspace.install();
        workspace
    }

    /// Copy the rune binary and link the runtime where its rpath looks for it.
    fn install(&self) {
        let _guard = spawning();
        let executable = self.rune();
        std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
        let temporary = executable.with_extension("tmp");
        std::fs::copy(env!("CARGO_BIN_EXE_rune"), &temporary).unwrap();
        std::fs::rename(&temporary, &executable).unwrap();
        symlink(runtime_root(), self.join("runtime")).unwrap();
    }

    fn rune(&self) -> PathBuf {
        self.join("bin").join("rune")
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

fn run(workspace: &Workspace, script: &Path) -> Output {
    let _guard = spawning();
    Command::new(workspace.rune())
        .arg("--fallback")
        .arg(script)
        .env_remove("RUNE_PYTHON")
        .output()
        .unwrap()
}

fn cpython(script: &Path) -> Output {
    let _guard = spawning();
    Command::new(rune::test_command::interpreter(None))
        .arg(script)
        .output()
        .unwrap()
}

/// Run a fixture through the bridge and through the host CPython, then compare
/// the exit status, stdout and stderr byte for byte.
fn assert_matches_cpython(workspace: &Workspace, name: &str, source: &str) {
    let script = workspace.write(name, source);
    let bridge = run(workspace, &script);
    let host = cpython(&script);
    assert_eq!(
        (bridge.status.code(), &bridge.stdout, &bridge.stderr),
        (host.status.code(), &host.stdout, &host.stderr),
        "{name} differs from CPython"
    );
}

#[test]
fn test_bridge_matches_cpython_for_a_plain_print() {
    let workspace = Workspace::new("parity-print");
    assert_matches_cpython(&workspace, "print.py", "print(\"Hello\")\n");
}

#[test]
fn test_bridge_matches_cpython_for_eval() {
    let workspace = Workspace::new("parity-eval");
    assert_matches_cpython(
        &workspace,
        "dynamic.py",
        "code = compile(\"value * 2\", \"<string>\", \"eval\")\nprint(eval(code, {\"value\": 21}))\n",
    );
}

#[test]
fn test_bridge_matches_cpython_for_importlib() {
    let workspace = Workspace::new("parity-importlib");
    workspace.write("helper.py", "VALUE = 42\n");
    assert_matches_cpython(
        &workspace,
        "dynamic.py",
        "import importlib\nprint(importlib.import_module(\"helper\").VALUE)\n",
    );
}

#[test]
fn test_bridge_matches_cpython_for_a_metaclass() {
    let workspace = Workspace::new("parity-metaclass");
    assert_matches_cpython(
        &workspace,
        "meta.py",
        concat!(
            "class Mark(type):\n",
            "    def __new__(cls, name, bases, namespace):\n",
            "        namespace[\"marked\"] = True\n",
            "        return super().__new__(cls, name, bases, namespace)\n",
            "\n",
            "class Shaped(metaclass=Mark):\n",
            "    pass\n",
            "\n",
            "print(Shaped.marked)\n",
        ),
    );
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
    let output = {
        let _guard = spawning();
        Command::new(workspace.rune())
            .arg("--fallback")
            .arg(&script)
            .env("RUNE_PYTHON", &stub)
            .output()
            .unwrap()
    };
    let called = std::fs::read_to_string(marker).unwrap();
    assert_eq!(
        (output.status.code(), called.trim()),
        (Some(0), script.display().to_string().as_str())
    );
}
