# RFC-0002: PyO3 bridge for unsupported Python

Status: in progress. Tracked by [issue #98](https://github.com/runes-dev/rune/issues/98).

## Question

How does rune run Python it cannot compile without starting a second process?

## Proposal

Add a `bridge` module that loads the pinned CPython runtime inside the rune process through PyO3 and exposes three entry points:

| Entry point | Input | Output |
| --- | --- | --- |
| `run_source` | path, arguments, capability context | exit code |
| `run_module` | module name, arguments, capability context | exit code |
| `call_function` | module, function, JSON arguments, capability context | JSON result |

The native ahead of time path stays first. The bridge is the compatibility path for nodes the compiler does not lower, dynamic imports and reflection. `run_with_cpython` uses the bridge when the resolved runtime is the embedded one. A host runtime keeps the subprocess path until the host fallback is removed.

JSON is the first value format for `call_function`. A typed value bridge can replace it when a caller needs one.

## Build and discovery

- Add `pyo3` 0.30 as a dependency. It sits behind a `python-bridge` feature; release builds enable it now that all four targets pass and every artifact carries the runtime.
- The build reads `PYO3_PYTHON` and requires the pinned runtime. `scripts/release/runtime.py` fetches that tree, and `scripts/release/build.py` sets `PYO3_PYTHON` from it.
- A `build.rs` emits `cargo:rustc-link-search=native=<runtime>/lib`, because the standalone runtime reports its relocatable prefix as `/install`.
- Unix links with the rpath `$ORIGIN/../runtime/lib`, plus `$ORIGIN/../../runtime/lib` for test binaries under `target/debug/deps` and `$ORIGIN/../lib/rune/runtime/lib` for the Debian package. macOS uses `@loader_path`.
- Windows copies every DLL of the runtime root into `rune/bin` when packaging and when installing. The loader finds `python314.dll` and its C runtime next to `rune.exe`. The standard library path comes from `PyConfig.home`, not from the DLL.
- Release builds fetch the runtime for the target with `runtime.ensure` before `cargo build`. The macOS x86_64 job runs on `macos-15-intel`, because PyO3 cannot use an arm64 interpreter to configure an x86_64 build.

## Initialization

One `Bridge` per process owns the runtime root and initializes CPython once:

```rust
use pyo3::ffi;

let mut config = unsafe { std::mem::zeroed() };
unsafe { ffi::PyConfig_InitPythonConfig(&mut config) };
config.home = wide(runtime_root);
config.program_name = wide(runtime_python);
config.parse_argv = 0;
config.argv = vec![program_name, script, arguments...];
unsafe { ffi::Py_InitializeFromConfig(&config) };
```

`program_name` is `<runtime>/bin/python3` on Unix and `<runtime>/python.exe` on Windows, so `sys.executable` names a Python a script can start. The capability context is resolved before initialization and passed to every entry point. Its enforcement is a later issue; this bridge only carries it.

`rune serve` keeps one initialized interpreter for the life of the process. `Python::attach` takes the GIL per handler call. The bridge never calls `Py_Finalize`; it flushes `sys.stdout` and `sys.stderr` after each call.

## Execution

`run_source` opens the file and calls `PyRun_FileExFlags` with the `__main__` module dictionary, which matches the file semantics of CPython: `__file__`, `__name__`, `sys.argv[0]` and sibling imports. `run_module` uses `runpy.run_module(..., run_name="__main__")`.

Exit status:

- `SystemExit` with no code returns 0, an integer code returns that code, any other value prints it on stderr and returns 1.
- An uncaught exception prints the CPython traceback on stderr and returns 1.
- `KeyboardInterrupt` returns 130.
- Standard output and standard error are not captured, so they stay separate and stream as they do on the host path.

## Tests

- A parity test runs a fixture through the native path, the bridge and host CPython, then compares stdout, stderr and exit status byte for byte.
- Fixtures cover `print`, `sys.argv`, `sys.exit(3)`, `sys.exit("message")`, an uncaught exception, `import json`, `importlib`, `eval`, a metaclass and non ASCII output.
- A `RUNE_PYTHON` stub writes a marker when executed. The bridge test asserts the marker is absent, which proves no `python3` subprocess was spawned.
- A fixture reports `os.getppid()` into a file, so the test proves the script runs in the rune process rather than in a child.
- Four fixtures (plain print, `eval`, `importlib`, a metaclass) run through `rune --cpython` and through the host CPython, and the test compares the exit status, stdout and stderr byte for byte.
- An initialization test asserts `sys.version` is the pinned version and `sys.executable` is the runtime interpreter.
- A build test asserts the release archive contains the Windows DLLs next to `rune.exe`.
- The parity harness runs on Linux x86_64, macOS x86_64, macOS arm64 and Windows x86_64.

## Migration

1. Land the build plumbing and `run_source` behind the feature, with the parity fixture on one target. Done on Linux.
2. Add `run_module` and `call_function`. Done.
3. Route `run_with_cpython` through the bridge on all four targets. Done for the embedded runtime on all four targets, and `rune --cpython <file>` forces that path.
4. Remove the subprocess call from the embedded path; keep it for `RUNE_PYTHON` and the host fallback.
5. Bake the bridge in. `python-bridge` is now a default feature (ADR-0002), every release build enables it and every artifact carries the runtime, including `/usr/lib/rune/runtime` in the Debian package. `build.rs` discovers the pinned runtime under `target/runtime` when `PYO3_PYTHON` is unset, and `--no-default-features` is the build switch for an unlinked standalone binary.

## Open questions

- Should `sys.executable` be the runtime interpreter or a rune shim under `@rune/bin`? The runtime interpreter is the first choice because pip and console scripts expect a Python path.
- Bytecode caches are redirected with `PYTHONPYCACHEPREFIX` to rune's user cache directory unless the caller already sets it. No `__pycache__` directory is written next to source.
- Does `rune serve` need one interpreter per worker, or one interpreter with a GIL and a lock per handler?
- How does the capability context reach C extensions without a native extension import policy first?
- Which PyO3 version supports Python 3.14 on all four targets without a local toolchain? The 0.30 spike initializes the runtime on Linux.
