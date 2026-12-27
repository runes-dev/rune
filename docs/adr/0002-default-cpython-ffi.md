# ADR-0002: Default CPython FFI through the pinned runtime ABI

Status: accepted, 2026-12-24. Tracked by [issue #155](https://github.com/runes-dev/rune/issues/155).

## Context

Python's ecosystem depends on C and Rust extension modules: CPython C API extensions, `ctypes`, `cffi` and PyO3 wheels. rune's native LLVM path lowers a small subset and has no import machinery, so those libraries worked only when rune launched the shipped CPython as a child process, or when a release binary was built with the optional `python-bridge` feature. A developer build (`cargo build`, `cargo run`) had no in-process CPython FFI by default.

The ABI contract must be explicit before any extension strategy can be chosen. PEP 384's stable ABI (`abi3`) is the usual answer for portable extensions, but it does not expose every API the bridge needs.

## Decision

1. The ABI contract is the exact CPython 3.14.10 runtime fetched by `scripts/release/runtime.py`, linked against `libpython3.14.so.1.0` on Linux, `libpython3.14.dylib` on macOS and `python314.dll` on Windows. Extensions must be built for this CPython version, architecture and free-threading setting. PEP 384 stable ABI (PEP 384) and PEP 489 multi-phase init modules built for 3.14 are supported as a subset of that contract.
2. `python-bridge` is a default Cargo feature. The `rune` command links the pinned CPython runtime in-process by default, so `ctypes`, `cffi`, C API extensions and PyO3 wheels work on the CPython compatibility path without a build flag. `cargo build --no-default-features` builds a standalone binary with no linked runtime.
3. `build.rs` resolves `PYO3_PYTHON` when set and otherwise uses the pinned runtime at `target/runtime`, canonicalized to an absolute path. CI fetches the pinned runtime for the default-feature gates and still checks `--no-default-features`.
4. The in-process bridge stays the compatibility floor while rune's own runtime and native extension strategy grow underneath (issue #150). The native ahead of time path is not yet able to load extensions by itself; that gap is tracked by issue #155 and is reported explicitly by `rune build`.

## Evidence

- Measured on 2026-12-24 on Linux x86_64: enabling `pyo3/abi3-py314` fails to compile `src/bridge.rs` with 15 errors because `PyConfig`, `PyConfig_InitPythonConfig`, `PyConfig_SetString`, `PyConfig_Clear`, `Py_InitializeFromConfig`, `PyStatus_Exception`, `PyRun_FileExFlags` and `PyRun_StringFlags` are not in the limited API. Exact ABI linkage is therefore required for the current bridge.
- Measured on 2026-12-24 with `cargo test --features python-bridge` and the pinned runtime: all workspace tests pass.
- Measured on 2026-12-24 with the default feature: `test_default_rune_loads_cpython_ffi_in_process` fails before this change (`in_process False`: `ctypes` and `zlib` ran in a child Python) and passes after (`getpid True`, `zlib b'ffi'`, `in_process True`). `python3 scripts/verify.py` prints `verify: ok`.

## Consequences

- A source checkout needs the pinned runtime or `PYO3_PYTHON` to build with default features; `python3 -m scripts.release.runtime --out-dir target/runtime` fetches it.
- Release artifacts already ship the runtime, so this changes no release layout; it aligns developer builds with release builds.
- Tests that need the standalone, unlinked binary run with `--no-default-features`.
- Replacing the shipped CPython runtime remains a numeric gate (issue #154 pass rate and issue #155 package compatibility), not a premise.

## Alternatives considered

- Stable ABI only (`abi3-py314`): rejected on the measured evidence above, because the bridge initialization and execution entry points are excluded from the limited API. It remains valid for extension modules that use only the stable subset.
- Reimplementing the CPython C API subset in Rust: rejected as the default for arbitrary packages; only a proven full runtime (Nuitka-style linkage or a separate runtime like PyPy) supports the existing ecosystem.
