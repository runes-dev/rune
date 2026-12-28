use pyo3::exceptions::{PyKeyboardInterrupt, PySystemExit};
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList, PyModule, PyTuple};
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One CPython interpreter loaded inside the rune process.
///
/// The interpreter is initialized once per process from the pinned runtime and is
/// never finalized: the operating system reclaims it at exit.
#[derive(Debug)]
pub struct Bridge {
    python: PathBuf,
}

static INITIALIZED: OnceLock<Result<PathBuf, String>> = OnceLock::new();
static RUN: Mutex<()> = Mutex::new(());

impl Bridge {
    /// Load the runtime at `python` and initialize CPython if this is the first bridge.
    pub fn new(python: impl Into<PathBuf>) -> Result<Self, String> {
        let python = python.into();
        if !python.is_file() {
            return Err(format!("no Python runtime at {}", python.display()));
        }
        match INITIALIZED.get_or_init(|| initialize(&python)) {
            Ok(existing) if *existing == python => Ok(Bridge { python }),
            Ok(existing) => Err(format!(
                "the Python runtime is already initialized from {}",
                existing.display()
            )),
            Err(error) => Err(error.clone()),
        }
    }

    /// The interpreter this bridge runs.
    pub fn python(&self) -> &Path {
        &self.python
    }

    /// Run a Python file as `__main__` and return its exit code.
    pub fn run_source(&self, path: &Path, arguments: &[String]) -> Result<i32, String> {
        let _guard = lock();
        Python::attach(|py| self.run_source_locked(py, path, arguments))
    }

    /// Run an importable module as `__main__` and return its exit code.
    pub fn run_module(&self, module: &str, arguments: &[String]) -> Result<i32, String> {
        let _guard = lock();
        Python::attach(|py| self.run_module_locked(py, module, arguments))
    }

    /// Call `module.function` with a JSON array of positional arguments and
    /// return the result as JSON.
    pub fn call_function(
        &self,
        module: &str,
        function: &str,
        arguments: &str,
    ) -> Result<String, String> {
        let _guard = lock();
        Python::attach(|py| self.call_function_locked(py, module, function, arguments))
    }

    fn run_source_locked(
        &self,
        py: Python<'_>,
        path: &Path,
        arguments: &[String],
    ) -> Result<i32, String> {
        let absolute =
            std::path::absolute(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let filename = absolute.to_string_lossy().into_owned();
        if std::fs::read_to_string(&absolute)
            .is_ok_and(|source| crate::project::python::defines_main(&source))
        {
            return run_source_main_locked(py, &absolute, path, arguments, &filename);
        }
        let c_filename = CString::new(filename.as_bytes())
            .map_err(|_| format!("{}: the path contains a null byte", path.display()))?;
        let file = unsafe { libc::fopen(c_filename.as_ptr(), c"r".as_ptr()) };
        if file.is_null() {
            return Err(format!("{}: cannot open the file", path.display()));
        }
        let module = match prepare_main(py, &absolute, path, arguments) {
            Ok(module) => module,
            Err(error) => {
                unsafe { libc::fclose(file) };
                return Err(py_error(error));
            }
        };
        let globals = module.dict();
        let result = unsafe {
            pyo3::ffi::PyRun_FileExFlags(
                file,
                c_filename.as_ptr(),
                pyo3::ffi::Py_file_input,
                globals.as_ptr(),
                globals.as_ptr(),
                1,
                std::ptr::null_mut(),
            )
        };
        if result.is_null() {
            let error = PyErr::take(py);
            flush(py);
            return match error {
                Some(error) => exit_code(py, error),
                None => Ok(1),
            };
        }
        flush(py);
        unsafe { pyo3::ffi::Py_DECREF(result) };
        Ok(0)
    }

    fn run_module_locked(
        &self,
        py: Python<'_>,
        module: &str,
        arguments: &[String],
    ) -> Result<i32, String> {
        let sys = py.import("sys").map_err(py_error)?;
        set_argv(&sys, module, arguments).map_err(py_error)?;
        let directory = std::env::current_dir().map_err(|error| error.to_string())?;
        set_first_path(&sys, &directory).map_err(py_error)?;
        let options = PyDict::new(py);
        options.set_item("run_name", "__main__").map_err(py_error)?;
        options.set_item("alter_sys", true).map_err(py_error)?;
        let runpy = py.import("runpy").map_err(py_error)?;
        match runpy.call_method("run_module", (module,), Some(&options)) {
            Ok(_) => {
                flush(py);
                Ok(0)
            }
            Err(error) => {
                flush(py);
                exit_code(py, error)
            }
        }
    }

    fn call_function_locked(
        &self,
        py: Python<'_>,
        module: &str,
        function: &str,
        arguments: &str,
    ) -> Result<String, String> {
        let json = py.import("json").map_err(py_error)?;
        let parsed = json.call_method1("loads", (arguments,)).map_err(py_error)?;
        let list = parsed
            .cast::<PyList>()
            .map_err(|_| "the arguments must be a JSON array".to_string())?;
        let tuple = PyTuple::new(py, list.iter()).map_err(py_error)?;
        let target = py
            .import(module)
            .and_then(|module| module.getattr(function))
            .map_err(py_error)?;
        let result = target.call1(tuple).map_err(py_error)?;
        json.call_method1("dumps", (result,))
            .and_then(|text| text.extract::<String>())
            .map_err(py_error)
    }

    #[cfg(test)]
    fn capture_source(
        &self,
        path: &Path,
        arguments: &[String],
    ) -> Result<(i32, String, String), String> {
        self.capture_run(|py| self.run_source_locked(py, path, arguments))
    }

    #[cfg(test)]
    fn capture_module(
        &self,
        module: &str,
        arguments: &[String],
    ) -> Result<(i32, String, String), String> {
        self.capture_run(|py| self.run_module_locked(py, module, arguments))
    }

    #[cfg(test)]
    fn capture_run<F>(&self, action: F) -> Result<(i32, String, String), String>
    where
        F: for<'py> FnOnce(Python<'py>) -> Result<i32, String>,
    {
        let _guard = lock();
        Python::attach(|py| {
            let sys = py.import("sys").map_err(py_error)?;
            let io = py.import("io").map_err(py_error)?;
            let stdout = io.call_method0("StringIO").map_err(py_error)?;
            let stderr = io.call_method0("StringIO").map_err(py_error)?;
            let previous_stdout = sys.getattr("stdout").map_err(py_error)?;
            let previous_stderr = sys.getattr("stderr").map_err(py_error)?;
            sys.setattr("stdout", &stdout).map_err(py_error)?;
            sys.setattr("stderr", &stderr).map_err(py_error)?;
            let result = action(py);
            let _ = sys.setattr("stdout", &previous_stdout);
            let _ = sys.setattr("stderr", &previous_stderr);
            let code = result?;
            let out = read(&stdout)?;
            let err = read(&stderr)?;
            Ok((code, out, err))
        })
    }
}

fn run_source_main_locked(
    py: Python<'_>,
    file: &Path,
    argv0: &Path,
    arguments: &[String],
    filename: &str,
) -> Result<i32, String> {
    let module = match prepare_main(py, file, argv0, arguments) {
        Ok(module) => module,
        Err(error) => return Err(py_error(error)),
    };
    let sys = py.import("sys").map_err(py_error)?;
    let mut runner_arguments = Vec::with_capacity(arguments.len() + 1);
    runner_arguments.push(filename.to_string());
    runner_arguments.extend(arguments.iter().cloned());
    set_argv(&sys, "-c", &runner_arguments).map_err(py_error)?;
    let runner = CString::new(crate::project::python::CPYTHON_RUNNER)
        .map_err(|_| "cannot build CPython main runner".to_string())?;
    let globals = module.dict();
    let result = unsafe {
        pyo3::ffi::PyRun_StringFlags(
            runner.as_ptr(),
            pyo3::ffi::Py_file_input,
            globals.as_ptr(),
            globals.as_ptr(),
            std::ptr::null_mut(),
        )
    };
    if result.is_null() {
        let error = PyErr::take(py);
        flush(py);
        return match error {
            Some(error) => exit_code(py, error),
            None => Ok(1),
        };
    }
    flush(py);
    unsafe { pyo3::ffi::Py_DECREF(result) };
    Ok(0)
}

fn lock() -> MutexGuard<'static, ()> {
    RUN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn py_error(error: PyErr) -> String {
    error.to_string()
}

#[cfg(test)]
fn read(stream: &Bound<'_, PyAny>) -> Result<String, String> {
    stream
        .call_method0("getvalue")
        .and_then(|value| value.extract::<String>())
        .map_err(py_error)
}

fn initialize(python: &Path) -> Result<PathBuf, String> {
    let root = runtime_root(python)?;
    let home = wide(&root)?;
    let program = wide(python)?;
    unsafe {
        let mut config: pyo3::ffi::PyConfig = std::mem::zeroed();
        pyo3::ffi::PyConfig_InitPythonConfig(&mut config);
        let pointer = &mut config as *mut pyo3::ffi::PyConfig;
        for (field, value) in [
            (std::ptr::addr_of_mut!((*pointer).home), &home),
            (std::ptr::addr_of_mut!((*pointer).program_name), &program),
            (std::ptr::addr_of_mut!((*pointer).executable), &program),
            (std::ptr::addr_of_mut!((*pointer).base_executable), &program),
        ] {
            let status = pyo3::ffi::PyConfig_SetString(pointer, field, value.as_ptr());
            if pyo3::ffi::PyStatus_Exception(status) != 0 {
                pyo3::ffi::PyConfig_Clear(&mut config);
                return Err(format!(
                    "Python configuration failed: {}",
                    status_message(&status)
                ));
            }
        }
        if crate::helpers::cache::python::use_default_prefix(
            std::env::var_os(crate::helpers::cache::python::PREFIX_ENV).as_deref(),
        ) {
            let pycache = wide(&crate::helpers::cache::python::directory())?;
            let status = pyo3::ffi::PyConfig_SetString(
                pointer,
                std::ptr::addr_of_mut!((*pointer).pycache_prefix),
                pycache.as_ptr(),
            );
            if pyo3::ffi::PyStatus_Exception(status) != 0 {
                pyo3::ffi::PyConfig_Clear(&mut config);
                return Err(format!(
                    "Python configuration failed: {}",
                    status_message(&status)
                ));
            }
        }
        config.parse_argv = 0;
        config.install_signal_handlers = 0;
        let status = pyo3::ffi::Py_InitializeFromConfig(&config);
        pyo3::ffi::PyConfig_Clear(&mut config);
        if pyo3::ffi::PyStatus_Exception(status) != 0 {
            return Err(format!(
                "Python initialization failed: {}",
                status_message(&status)
            ));
        }
        pyo3::ffi::PyEval_SaveThread();
    }
    Ok(python.to_path_buf())
}

#[cfg(unix)]
fn wide(path: &Path) -> Result<Vec<libc::wchar_t>, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("the Python path is not UTF-8: {}", path.display()))?;
    Ok(text
        .chars()
        .map(|character| character as libc::wchar_t)
        .chain(std::iter::once(0))
        .collect())
}

#[cfg(windows)]
fn wide(path: &Path) -> Result<Vec<libc::wchar_t>, String> {
    use std::os::windows::ffi::OsStrExt;
    Ok(path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect())
}

fn status_message(status: &pyo3::ffi::PyStatus) -> String {
    if status.err_msg.is_null() {
        return format!("exit code {}", status.exitcode);
    }
    unsafe { std::ffi::CStr::from_ptr(status.err_msg) }
        .to_string_lossy()
        .into_owned()
}

fn runtime_root(python: &Path) -> Result<PathBuf, String> {
    let directory = python
        .parent()
        .ok_or_else(|| format!("the Python path has no directory: {}", python.display()))?;
    #[cfg(windows)]
    {
        Ok(directory.to_path_buf())
    }
    #[cfg(not(windows))]
    {
        directory
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| format!("the Python path has no runtime root: {}", python.display()))
    }
}

fn prepare_main<'py>(
    py: Python<'py>,
    file: &Path,
    argv0: &Path,
    arguments: &[String],
) -> PyResult<Bound<'py, PyModule>> {
    let sys = py.import("sys")?;
    let modules = sys.getattr("modules")?.cast_into::<PyDict>()?;
    let module = PyModule::new(py, "__main__")?;
    let dict = module.dict();
    dict.set_item("__name__", "__main__")?;
    dict.set_item("__file__", file.to_string_lossy().as_ref())?;
    dict.set_item("__cached__", py.None())?;
    dict.set_item(
        "__loader__",
        py.import("importlib.machinery")?
            .getattr("SourceFileLoader")?
            .call1(("__main__", file.to_string_lossy().as_ref()))?,
    )?;
    dict.set_item("__spec__", py.None())?;
    dict.set_item("__package__", py.None())?;
    dict.set_item("__builtins__", py.import("builtins")?)?;
    modules.set_item("__main__", &module)?;
    set_argv(&sys, &argv0.to_string_lossy(), arguments)?;
    set_first_path(&sys, file.parent().unwrap_or_else(|| Path::new("")))?;
    Ok(module)
}

fn set_argv(sys: &Bound<'_, PyModule>, argv0: &str, arguments: &[String]) -> PyResult<()> {
    let mut argv = Vec::with_capacity(arguments.len() + 1);
    argv.push(argv0.to_string());
    argv.extend(arguments.iter().cloned());
    sys.setattr("argv", PyList::new(sys.py(), argv)?)
}

fn set_first_path(sys: &Bound<'_, PyModule>, directory: &Path) -> PyResult<()> {
    let path = sys.getattr("path")?.cast_into::<PyList>()?;
    if path.is_empty() {
        path.append(directory.to_string_lossy().as_ref())?;
    } else {
        path.set_item(0, directory.to_string_lossy().as_ref())?;
    }
    apply_pythonpath(&path)?;
    Ok(())
}

fn apply_pythonpath(path: &Bound<'_, PyList>) -> PyResult<()> {
    let Some(value) = std::env::var_os("PYTHONPATH") else {
        return Ok(());
    };
    if value.is_empty() {
        return Ok(());
    }
    let mut insert_at = 1usize.min(path.len());
    for entry in std::env::split_paths(&value) {
        let text = if entry.as_os_str().is_empty() {
            ".".to_string()
        } else {
            entry.to_string_lossy().into_owned()
        };
        path.insert(insert_at, text)?;
        insert_at += 1;
    }
    Ok(())
}

fn flush(py: Python<'_>) {
    if let Ok(sys) = py.import("sys") {
        for name in ["stdout", "stderr"] {
            if let Ok(stream) = sys.getattr(name) {
                let _ = stream.call_method0("flush");
            }
        }
    }
}

fn exit_code(py: Python<'_>, error: PyErr) -> Result<i32, String> {
    if error.is_instance_of::<PySystemExit>(py) {
        return system_exit(py, &error);
    }
    if error.is_instance_of::<PyKeyboardInterrupt>(py) {
        return Ok(130);
    }
    error.print(py);
    Ok(1)
}

fn system_exit(py: Python<'_>, error: &PyErr) -> Result<i32, String> {
    let code = error.value(py).getattr("code").map_err(py_error)?;
    if code.is_none() {
        return Ok(0);
    }
    if let Ok(value) = code.extract::<i64>() {
        return Ok(value as i32);
    }
    let text = code.str().map_err(py_error)?.to_string_lossy().into_owned();
    write_stderr(py, &format!("{text}\n"))?;
    Ok(1)
}

fn write_stderr(py: Python<'_>, text: &str) -> Result<(), String> {
    py.import("sys")
        .and_then(|sys| sys.getattr("stderr"))
        .and_then(|stderr| stderr.call_method1("write", (text,)))
        .map(|_| ())
        .map_err(py_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::Deref;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let directory = std::env::temp_dir().join(format!(
                "rune-bridge-{label}-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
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

    fn bridge() -> Bridge {
        Bridge::new(env!("RUNE_BUILD_PYTHON")).unwrap()
    }

    fn run(bridge: &Bridge, path: &Path, arguments: &[&str]) -> (i32, String, String) {
        let arguments: Vec<String> = arguments.iter().map(|value| value.to_string()).collect();
        bridge.capture_source(path, &arguments).unwrap()
    }

    #[test]
    fn test_run_source_prints() {
        let workspace = Workspace::new("prints");
        let path = workspace.write("main.py", "print(\"hello\")\n");
        let (code, stdout, stderr) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "hello\n", ""));
    }

    #[test]
    fn test_run_source_exposes_the_arguments() {
        let workspace = Workspace::new("argv");
        let path = workspace.write("main.py", "import sys\nprint(\"|\".join(sys.argv[1:]))\n");
        let (code, stdout, _) = run(&bridge(), &path, &["one", "two"]);
        assert_eq!((code, stdout.as_str()), (0, "one|two\n"));
    }

    #[test]
    fn test_run_source_returns_the_system_exit_code() {
        let workspace = Workspace::new("exit-code");
        let path = workspace.write("main.py", "import sys\nsys.exit(3)\n");
        let (code, stdout, stderr) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (3, "", ""));
    }

    #[test]
    fn test_run_source_returns_zero_for_a_bare_system_exit() {
        let workspace = Workspace::new("exit-none");
        let path = workspace.write("main.py", "import sys\nsys.exit()\n");
        let (code, _, _) = run(&bridge(), &path, &[]);
        assert_eq!(code, 0);
    }

    #[test]
    fn test_run_source_prints_a_system_exit_message() {
        let workspace = Workspace::new("exit-message");
        let path = workspace.write("main.py", "import sys\nsys.exit(\"bye\")\n");
        let (code, _, stderr) = run(&bridge(), &path, &[]);
        assert_eq!((code, stderr.as_str()), (1, "bye\n"));
    }

    #[test]
    fn test_run_source_prints_an_uncaught_traceback() {
        let workspace = Workspace::new("traceback");
        let path = workspace.write("main.py", "raise ValueError(\"boom\")\n");
        let (code, _, stderr) = run(&bridge(), &path, &[]);
        assert_eq!(
            (
                code,
                stderr.contains("Traceback (most recent call last):"),
                stderr.contains("ValueError: boom")
            ),
            (1, true, true)
        );
    }

    #[test]
    fn test_run_source_writes_non_ascii_output() {
        let workspace = Workspace::new("non-ascii");
        let path = workspace.write("main.py", "print(\"caf\u{e9}\")\n");
        let (code, stdout, _) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str()), (0, "caf\u{e9}\n"));
    }

    #[test]
    fn test_run_source_runs_in_the_current_process() {
        let workspace = Workspace::new("pid");
        let path = workspace.write(
            "main.py",
            "import os, sys\nopen(sys.argv[1], \"w\", encoding=\"utf-8\").write(str(os.getpid()))\n",
        );
        let marker = workspace.join("pid.txt");
        let (code, _, _) = run(&bridge(), &path, &[marker.to_str().unwrap()]);
        let observed = std::fs::read_to_string(&marker).unwrap();
        assert_eq!(
            (code, observed.as_str()),
            (0, std::process::id().to_string().as_str())
        );
    }

    #[test]
    fn test_run_source_def_main_preserves_script_replaced_main_module() {
        let workspace = Workspace::new("def-main-module-replacement");
        let path = workspace.write(
            "main.py",
            "import sys\n\nreplacement = type(sys.modules[__name__])(\"replacement\")\n\ndef main():\n    pass\n\nsys.modules[__name__] = replacement\n",
        );
        let bridge = bridge();
        let original_main = Python::attach(|py| {
            let sys = py.import("sys").unwrap();
            let modules = sys
                .getattr("modules")
                .unwrap()
                .cast_into::<PyDict>()
                .unwrap();
            modules
                .get_item("__main__")
                .unwrap()
                .unwrap()
                .clone()
                .unbind()
        });
        bridge.run_source(&path, &[]).unwrap();
        let replacement_name = Python::attach(|py| {
            let sys = py.import("sys").unwrap();
            let modules = sys
                .getattr("modules")
                .unwrap()
                .cast_into::<PyDict>()
                .unwrap();
            let current = modules.get_item("__main__").unwrap().unwrap();
            let name = current
                .getattr("__name__")
                .unwrap()
                .extract::<String>()
                .unwrap();
            modules
                .set_item("__main__", original_main.bind(py))
                .unwrap();
            name
        });
        assert_eq!(replacement_name, "replacement");
    }

    #[test]
    fn test_run_source_def_main_is_called_without_duplicate() {
        let workspace = Workspace::new("def-main");
        let path = workspace.write(
            "main.py",
            "import sys\n\ndef main():\n    print(sys.argv[1])\n",
        );
        let (code, stdout, stderr) = run(&bridge(), &path, &["hello"]);
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "hello\n", ""));
    }

    #[test]
    fn test_run_source_def_main_with_leading_future_import() {
        let workspace = Workspace::new("def-main-leading-future");
        let path = workspace.write(
            "main.py",
            "from __future__ import annotations\n\ndef main():\n    print(\"hello\")\n",
        );
        let (code, stdout, stderr) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "hello\n", ""));
    }

    #[test]
    fn test_run_source_def_main_with_multiline_return_annotation() {
        let workspace = Workspace::new("def-main-multiline-return");
        let path = workspace.write(
            "main.py",
            "def main() -> (\n    None\n):\n    print(\"hello\")\n",
        );
        let (code, stdout, stderr) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "hello\n", ""));
    }

    #[test]
    fn test_run_source_def_main_is_called_only_once_when_already_called() {
        let workspace = Workspace::new("def-main-called");
        let path = workspace.write("main.py", "def main():\n    print(\"hello\")\n\nmain()\n");
        let (code, stdout, _) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str()), (0, "hello\n"));
    }

    #[test]
    fn test_run_source_imports_a_sibling_module() {
        let workspace = Workspace::new("sibling");
        workspace.write("bridge_sibling.py", "VALUE = 42\n");
        let path = workspace.write(
            "main.py",
            "import bridge_sibling\nprint(bridge_sibling.VALUE)\n",
        );
        let (code, stdout, _) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str()), (0, "42\n"));
        assert!(!workspace.join("__pycache__").exists());
    }

    #[test]
    fn test_run_source_imports_the_standard_library() {
        let workspace = Workspace::new("stdlib");
        let path = workspace.write("main.py", "import json\nprint(json.dumps({\"a\": 1}))\n");
        let (code, stdout, _) = run(&bridge(), &path, &[]);
        assert_eq!((code, stdout.as_str()), (0, "{\"a\": 1}\n"));
    }

    #[test]
    fn test_run_source_reports_the_runtime_executable() {
        let workspace = Workspace::new("executable");
        let path = workspace.write("main.py", "import sys\nprint(sys.executable)\n");
        let bridge = bridge();
        let (code, stdout, _) = run(&bridge, &path, &[]);
        assert_eq!(
            (code, stdout.as_str()),
            (0, format!("{}\n", bridge.python().display()).as_str())
        );
    }

    #[test]
    fn test_run_source_reports_the_pinned_runtime() {
        let workspace = Workspace::new("pinned");
        let path = workspace.write(
            "main.py",
            "import sys\nprint(sys.version.split()[0])\nprint(sys.prefix)\n",
        );
        let bridge = bridge();
        let marker = pinned_root(&bridge).join(".runtime-version");
        let pinned = std::fs::read_to_string(marker).unwrap();
        let (code, stdout, _) = run(&bridge, &path, &[]);
        assert_eq!(
            (code, stdout.as_str()),
            (
                0,
                format!("{}\n{}\n", pinned.trim(), pinned_root(&bridge).display()).as_str()
            )
        );
    }

    fn pinned_root(bridge: &Bridge) -> PathBuf {
        #[cfg(windows)]
        {
            bridge.python().parent().unwrap().to_path_buf()
        }
        #[cfg(not(windows))]
        {
            bridge
                .python()
                .parent()
                .unwrap()
                .parent()
                .unwrap()
                .to_path_buf()
        }
    }

    #[test]
    fn test_run_module_prints_the_module_output() {
        let (code, stdout, stderr) = bridge().capture_module("this", &[]).unwrap();
        assert_eq!(
            (
                code,
                stdout.starts_with("The Zen of Python, by Tim Peters\n\n"),
                stderr.as_str()
            ),
            (0, true, "")
        );
    }

    #[test]
    fn test_run_module_returns_zero_for_a_silent_module() {
        let (code, stdout, stderr) = bridge().capture_module("token", &[]).unwrap();
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, "", ""));
    }

    #[test]
    fn test_run_module_reports_a_missing_module() {
        let (code, _, stderr) = bridge()
            .capture_module("bridge_missing_module", &[])
            .unwrap();
        assert_eq!((code, stderr.contains("ImportError")), (1, true));
    }

    #[test]
    fn test_run_source_starts_with_a_fresh_main_module() {
        let workspace = Workspace::new("fresh-main");
        let first = workspace.write("first.py", "leaked = 1\n");
        let second = workspace.write("second.py", "print(\"leaked\" in globals())\n");
        let bridge = bridge();
        run(&bridge, &first, &[]);
        let (code, stdout, _) = run(&bridge, &second, &[]);
        assert_eq!((code, stdout.as_str()), (0, "False\n"));
    }

    #[test]
    fn test_call_function_returns_json() {
        let value = bridge().call_function("math", "sqrt", "[9.0]").unwrap();
        assert_eq!(value, "3.0");
    }

    #[test]
    fn test_call_function_passes_a_structure() {
        let value = bridge()
            .call_function("json", "loads", "[\"[1, 2]\"]")
            .unwrap();
        assert_eq!(value, "[1, 2]");
    }

    #[test]
    fn test_call_function_reports_a_python_error() {
        let error = bridge().call_function("math", "sqrt", "[-1]").unwrap_err();
        assert!(error.contains("ValueError"), "{error}");
    }

    #[test]
    fn test_call_function_reports_a_missing_function() {
        let error = bridge().call_function("math", "missing", "[]").unwrap_err();
        assert!(error.contains("AttributeError"), "{error}");
    }

    #[test]
    fn test_call_function_rejects_arguments_that_are_not_a_list() {
        let error = bridge().call_function("math", "sqrt", "9").unwrap_err();
        assert_eq!(error, "the arguments must be a JSON array");
    }

    #[test]
    fn test_run_source_reports_a_missing_file() {
        let workspace = Workspace::new("missing-file");
        let error = bridge()
            .run_source(&workspace.join("missing.py"), &[])
            .unwrap_err();
        assert!(error.contains("missing.py"), "{error}");
    }

    #[test]
    fn test_bridge_rejects_a_missing_runtime() {
        let workspace = Workspace::new("missing-runtime");
        let error = Bridge::new(workspace.join("python3")).unwrap_err();
        assert!(error.contains("no Python runtime"), "{error}");
    }
}
