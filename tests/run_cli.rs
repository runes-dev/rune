use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

mod support;

fn execution_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

struct Project(PathBuf);

impl Deref for Project {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Project {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn project(label: &str) -> Project {
    let directory =
        std::env::temp_dir().join(format!("rune-run-cli-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    Project(directory)
}

#[test]
fn test_run_hands_plain_python_to_cpython() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("plain");
    let source = directory.join("main.py");
    std::fs::write(&source, "import json\nprint(json.dumps({'ok': True}))\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "{\"ok\": true}"
    );
}

fn run_source(label: &str, source: &str) -> std::process::Output {
    let directory = project(label);
    let path = directory.join("main.py");
    std::fs::write(&path, source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap()
}

#[test]
fn test_run_forwards_program_arguments() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("args");
    let source = directory.join("main.py");
    std::fs::write(&source, "import sys\nprint('|'.join(sys.argv[1:]))\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["main.py", "hello", "world", "a b", "flag"])
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "hello|world|a b|flag"
    );
}

#[test]
fn test_run_forwards_known_flags_after_double_dash() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("args-double-dash");
    let source = directory.join("main.py");
    std::fs::write(&source, "import sys\nprint('|'.join(sys.argv[1:]))\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .args(["main.py", "--", "--watch", "hello"])
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "--watch|hello"
    );
}

#[test]
fn test_run_calls_def_main_without_duplicate() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("def-main");
    let source = directory.join("main.py");
    std::fs::write(&source, "def main():\n    print(\"hello from main\")\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "hello from main"
    );
}

#[test]
fn test_run_calls_def_main_when_a_conditional_call_did_not_run() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("def-main-conditional-not-called");
    let source = directory.join("main.py");
    std::fs::write(
        &source,
        "def main():\n    print(\"hello\")\n\nif False:\n    main()\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_calls_def_main_only_once_when_a_conditional_call_ran() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("def-main-conditional-called");
    let source = directory.join("main.py");
    std::fs::write(
        &source,
        "def main():\n    print(\"hello\")\n\ncondition = True\nif condition:\n    main()\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_calls_def_main_only_once_when_already_called() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("def-main-called");
    let source = directory.join("main.py");
    std::fs::write(
        &source,
        "def main():\n    print(\"hello\")\n\nif __name__ == \"__main__\":\n    main()\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_def_main_with_leading_future_import() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-leading-future",
        "from __future__ import annotations\n\ndef main():\n    print(\"hello\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_def_main_preserves_module_docstring() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-docstring",
        "\"\"\"Module docstring.\"\"\"\n\ndef main():\n    print(__doc__ == \"Module docstring.\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "True");
}

#[test]
fn test_run_def_main_without_docstring_sets_docstring_to_none() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-no-docstring",
        "def main():\n    print(__doc__ is None)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "True");
}

#[test]
fn test_run_def_main_with_docstring_and_future_calls_conditional_main_once() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-docstring-future-called",
        "\"\"\"Module docstring.\"\"\"\n\nfrom __future__ import annotations\n\ndef main():\n    print(\"hello\")\n\nif __name__ == \"__main__\":\n    main()\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_def_main_conditional_call_did_not_run_with_docstring_and_future() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-docstring-future-not-called",
        "\"\"\"Module docstring.\"\"\"\n\nfrom __future__ import annotations\n\ndef main():\n    print(\"hello\")\n\nif False:\n    main()\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_def_main_with_multiline_return_annotation() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-multiline-return",
        "def main() -> (\n    None\n):\n    print(\"hello\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello");
}

#[test]
fn test_run_def_main_with_existing_rune_main_called() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-existing-called",
        "_rune_main_called = True\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_existing_rune_main_called_match() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-existing-called-match",
        "match 1:\n    case _rune_main_called:\n        pass\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_existing_rune_main_called_globals() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-existing-called-globals",
        "globals()[\"_rune_main_called\"] = True\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_existing_rune_original_main() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-existing-original",
        "def _rune_original_main():\n    print(\"original helper\")\n\ndef main():\n    print(\"main called\")\n\n_rune_original_main()\nmain()\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(stdout.trim(), "original helper\nmain called");
}

#[test]
fn test_run_def_main_with_existing_rune_original_main_globals() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-existing-original-globals",
        "globals()[\"_rune_original_main\"] = print\n\ndef main():\n    print(\"main called\")\n\nglobals()[\"_rune_original_main\"](\"original helper\")\nmain()\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(printed.trim(), "original helper\nmain called");
}

#[test]
fn test_run_def_main_with_dynamically_constructed_rune_make_main() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-constructed-make-main",
        "key = \"_rune\" + \"_make_main\"\nglobals()[key] = None\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_dynamically_constructed_rune_main_called() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-constructed-called",
        "key = \"_rune\" + \"_main_called\"\nglobals()[key] = True\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_dynamically_constructed_rune_original_main() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-constructed-original",
        "def main():\n    print(\"main called\")\n\nkey = \"_rune\" + \"_original_main\"\nglobals()[key] = lambda: None\nmain()\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_dynamically_constructed_rune_functools() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-constructed-functools",
        "key = \"_rune\" + \"_functools\"\nglobals()[key] = None\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_main_rebinding_after_called() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-rebinding-after-called",
        "def main():\n    print(\"main called\")\n\nmain()\nmain = print\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_functools_wraps_removed() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-functools-wraps-removed",
        "import functools\nfunctools.wraps = None\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_functools_update_wrapper_removed() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-functools-update-wrapper-removed",
        "import functools\nfunctools.update_wrapper = None\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[test]
fn test_run_def_main_with_runner_private_names_not_exposed() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-runner-private-names",
        "import sys\n\nkeys = [\n    \"_rune\" + \"_wraps\",\n    \"_rune\" + \"_update_wrapper\",\n    \"_rune\" + \"_wrapper_assignments\",\n    \"_rune\" + \"_wrapper_updates\",\n]\nfor key in keys:\n    setattr(sys.modules[__name__], key, None)\n\ndef main():\n    print(\"main called\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "main called"
    );
}

#[cfg(not(feature = "python-bridge"))]
#[test]
fn test_run_def_main_with_main_module_replacement() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-module-replacement",
        "import atexit\nimport sys\n\nreplacement = type(sys.modules[__name__])(\"replacement\")\n\ndef check():\n    print(\"preserved\", sys.modules.get(\"__main__\") is replacement)\n\ndef main():\n    pass\n\natexit.register(check)\nsys.modules[__name__] = replacement\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "preserved True"
    );
}

#[test]
fn test_run_def_main_with_main_module_replacement_when_exception() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-module-replacement-exception",
        "import sys\n\nreplacement = type(sys.modules[__name__])(\"replacement\")\n\ndef main():\n    pass\n\nsys.modules[__name__] = replacement\nraise RuntimeError(\"boom\")\n",
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains("RuntimeError: boom"), "stderr: {stderr}");
    assert!(
        !stderr.contains("During handling of the above exception, another exception occurred"),
        "stderr: {stderr}"
    );
}

#[test]
fn test_run_def_main_with_main_removed() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-main-removed",
        "def main():\n    print(\"main called\")\n\ndel main\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "");
}

#[test]
fn test_run_def_main_with_main_rebinding_before_called() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-rebinding-before-called",
        "def main():\n    print(\"first main\")\n\nmain = lambda: print(\"second main\")\nmain()\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "second main"
    );
}

#[test]
fn test_run_def_main_with_non_callable_decorator_result() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-non-callable",
        "def deco(fn):\n    return 42\n\n@deco\ndef main():\n    print(\"main body\")\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "");
}

#[test]
fn test_run_def_main_does_not_expose_generated_names() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-no-generated-names",
        "def main():\n    print(sorted(name for name in globals() if name.startswith(\"_rune\")))\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "[]");
}

#[test]
fn test_run_def_main_with_setattr_module_attributes() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-setattr-module",
        "import sys\n\ndef main():\n    pass\n\nsetattr(sys.modules[__name__], \"dynamic_value\", 42)\nprint(globals().get(\"dynamic_value\", \"<missing>\"))\nprint(getattr(sys.modules[__name__], \"dynamic_value\", \"<missing>\"))\nprint(dynamic_value)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(printed.trim(), "42\n42\n42");
}

#[test]
fn test_run_def_main_preserves_function_docstring_and_annotations() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-function-metadata",
        "def main() -> None:\n    \"\"\"Internal docstring.\"\"\"\n    print(main.__doc__)\n    print(main.__annotations__)\n    print(main.__name__, main.__qualname__, main.__module__)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(
        printed.trim(),
        "Internal docstring.\n{'return': None}\nmain main __main__"
    );
}

#[test]
fn test_run_def_main_preserves_empty_function_dict() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-function-dict",
        "def main() -> None:\n    print(main.__dict__)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
}

#[test]
fn test_run_def_main_with_decorator_without_wraps_has_no_wrapped_attribute() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-decorated-no-wrapped",
        "def decorator(fn):\n    return fn\n\n@decorator\ndef main():\n    print(main.__dict__)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "{}");
}

#[test]
fn test_run_def_main_with_decorator_wraps_chain_matches_cpython() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-decorated-wraps-chain",
        "import functools\n\ndef decorator(fn):\n    @functools.wraps(fn)\n    def wrapped():\n        return fn()\n    return wrapped\n\n@decorator\ndef main():\n    \"\"\"Main doc.\"\"\"\n    return 1\n\nchain = []\ncurrent = main\nwhile hasattr(current, \"__wrapped__\"):\n    current = current.__wrapped__\n    chain.append(current.__name__)\nprint(chain)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "['main']");
}

#[test]
fn test_run_def_main_with_decorator_preserves_metadata() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source(
        "def-main-decorated-metadata",
        "def decorator(fn):\n    def wrapped():\n        print(\"wrapped called\")\n        return fn()\n    return wrapped\n\n@decorator\ndef main() -> None:\n    print(\"original called\")\n    print(main.__name__, main.__doc__, main.__annotations__, main.__qualname__)\n",
    );
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(
        printed.trim(),
        "wrapped called\noriginal called\nwrapped None {} decorator.<locals>.wrapped"
    );
}

#[test]
fn test_run_def_main_preserves_loader_and_module_fields() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("def-main-loader");
    let source = directory.join("main.py");
    std::fs::write(
        &source,
        "import importlib.machinery\n\ndef main():\n    print(isinstance(__loader__, importlib.machinery.SourceFileLoader))\n    print(__name__, __package__, __cached__, __spec__)\n    print(__file__.endswith(\"main.py\"))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines();
    assert_eq!(lines.next(), Some("True"));
    assert_eq!(lines.next(), Some("__main__ None None None"));
    assert_eq!(lines.next(), Some("True"));
}

#[test]
fn test_run_at_rune_ignores_inherited_python_home() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("at-rune-python-home");
    rune::venv::create(&directory).unwrap();
    let source = directory.join("main.py");
    std::fs::write(&source, "import sys\nprint(\"ok\")\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .env_remove("RUNE_PYTHON")
        .env("PYTHONHOME", directory.join("missing-python-home"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "ok");
}

#[test]
fn test_run_does_not_write_pycache_next_to_imports() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("pycache");
    std::fs::write(directory.join("helper.py"), "value = 41\n").unwrap();
    std::fs::write(
        directory.join("main.py"),
        "from helper import value\nprint(value + 1)\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .env_remove("PYTHONPYCACHEPREFIX")
        .env_remove("PYTHONDONTWRITEBYTECODE")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!directory.join("__pycache__").exists());
}

#[test]
fn test_run_hides_native_build_diagnostics() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source("pint-noise", "pint(1)\n");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("use of undefined value"));
}

#[test]
fn test_run_falls_back_to_cpython_after_a_native_build_error() {
    let _guard = execution_lock().lock().unwrap();
    let output = run_source("pint-fallback", "pint(1)\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("NameError"));
}

fn isolated_rune(directory: &Path) -> PathBuf {
    let name = if cfg!(windows) { "rune.exe" } else { "rune" };
    let executable = directory.join("bin").join(name);
    std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
    let temporary = executable.with_extension("tmp");
    std::fs::copy(env!("CARGO_BIN_EXE_rune"), &temporary).unwrap();
    std::fs::rename(&temporary, &executable).unwrap();
    support::link_runtime(directory);
    executable
}

#[test]
fn test_run_warns_once_when_it_uses_the_host_python() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("host-warning");
    let source = directory.join("main.py");
    std::fs::write(&source, "import json\nprint(json.dumps({'ok': True}))\n").unwrap();
    let output = Command::new(isolated_rune(&directory))
        .arg("main.py")
        .env_remove("RUNE_PYTHON")
        .current_dir(&directory)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.matches("using the host Python").count(), 1);
}

#[test]
fn test_run_compiles_without_a_python_runtime() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("no-runtime");
    std::fs::write(
        directory.join("main.py"),
        "def fib(n: int) -> int:\n    if n < 2:\n        return n\n    return fib(n - 1) + fib(n - 2)\n\n\nprint(fib(5))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .env("RUNE_PYTHON", directory.join("missing-python"))
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "5");
}

#[test]
fn test_run_reports_a_missing_runtime_on_the_fallback() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("fallback-no-runtime");
    std::fs::write(directory.join("main.py"), "import json\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .env("RUNE_PYTHON", directory.join("missing-python"))
        .current_dir(&directory)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("cannot start Python"));
}

#[test]
fn test_run_propagates_cpython_exit_code() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("exit");
    let source = directory.join("main.py");
    std::fs::write(&source, "import sys\nsys.exit(7)\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(7));
}

#[cfg(feature = "python-bridge")]
#[test]
#[cfg(feature = "python-bridge")]
#[test]
fn test_default_rune_loads_cpython_ffi_in_process() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("default-ffi");
    let source = concat!(
        "import ctypes\n",
        "import os\n",
        "import zlib\n",
        "\n",
        "def main():\n",
        "    print(\"ctypes\", ctypes.sizeof(ctypes.c_int) == 4)\n",
        "    print(\"zlib\", zlib.decompress(zlib.compress(b\"ffi\")))\n",
        "    print(\"in_process\", os.getppid() == ",
    );
    let parent = std::process::id();
    let program = format!("{source}{parent})\n");
    std::fs::write(directory.join("main.py"), program).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .env_remove("RUNE_PYTHON")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "ctypes True\nzlib b'ffi'\nin_process True\n"
    );
}

#[cfg(feature = "python-bridge")]
#[test]
fn test_run_bridge_honors_pythonpath() {
    let _guard = execution_lock().lock().unwrap();
    let directory = project("bridge-pythonpath");
    let extra = directory.join("extra");
    std::fs::create_dir_all(&extra).unwrap();
    std::fs::write(extra.join("rune_pythonpath_probe.py"), "VALUE = 42\n").unwrap();
    std::fs::write(
        directory.join("main.py"),
        "import rune_pythonpath_probe\nprint(rune_pythonpath_probe.VALUE)\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("--cpython")
        .arg("main.py")
        .current_dir(&directory)
        .env("PYTHONPATH", &extra)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
}

#[cfg(target_os = "linux")]
#[test]
fn test_run_executes_native_program_from_memory() {
    use std::thread;
    use std::time::Duration;

    let _guard = execution_lock().lock().unwrap();
    let directory = project("in-memory-exec");
    std::fs::write(
        directory.join("main.py"),
        concat!(
            "def fib(n: int) -> int:\n",
            "    if n < 2:\n",
            "        return n\n",
            "    return fib(n - 1) + fib(n - 2)\n",
            "\n",
            "print(fib(40))\n",
        ),
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut observed = Vec::new();
    while child.try_wait().unwrap().is_none() {
        if let Ok(target) = std::fs::read_link(format!("/proc/{pid}/exe")) {
            observed.push(target.to_string_lossy().into_owned());
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "102334155");
    observed.dedup();
    assert!(
        observed.iter().any(|path| path.starts_with("/memfd:")),
        "expected /proc/{pid}/exe to name a memfd, observed: {observed:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn test_run_caches_ir_and_binary_and_executes_from_memory() {
    // The binary is cached next to the IR so a second run skips clang, but it
    // is still executed from a memfd copy, never from the cache path itself:
    // a compiled program must not sit executable on disk between runs.
    let _guard = execution_lock().lock().unwrap();
    let directory = project("ir-cache");
    let cache = directory.join("cache");
    std::fs::write(directory.join("main.py"), "print(6 * 7)\n").unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .env("XDG_CACHE_HOME", &cache)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(cache.join("rune")).unwrap() {
        for cached in std::fs::read_dir(entry.unwrap().path()).unwrap() {
            files.push(cached.unwrap().path());
        }
    }
    assert!(
        files
            .iter()
            .any(|path| path.file_name().unwrap() == "program.ll"),
        "expected cached IR, found: {files:?}"
    );
    assert!(
        files.iter().any(|path| path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("program")),
        "expected the cached binary beside the IR, found: {files:?}"
    );
    // A second run reuses the cached binary and still prints the result.
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .env("XDG_CACHE_HOME", &cache)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
}

#[test]
fn test_run_elements_in_the_interpreter() {
    let _guard = execution_lock().lock().unwrap();
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tmp")
        .join(format!("rune-run-elements-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("main.py"),
        "def Greeting(label):\n    return <p>{label}</p>\nprint(Greeting(\"hi\"))\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_rune"))
        .arg("main.py")
        .current_dir(&directory)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&directory);
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("<p>hi</p>"));
}
