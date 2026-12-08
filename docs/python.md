# How do I see which Python runtime rune uses?

`rune python` prints the interpreter path rune resolves, and `rune python <args...>` runs it with the same arguments.

```bash
rune python
rune python --version
rune python -c "import sys; print(sys.executable)"
```

## Resolution order

The command resolves the runtime in this order:

1. `RUNE_PYTHON`, an explicit override for development and CI.
2. A project local `@rune` environment. `@rune/bin/python3` is used on Linux and macOS, or `@rune\Scripts\python.exe` on Windows. `@rune` is found by walking up from the current directory, and `rune add` creates and installs into it.
3. The runtime shipped next to the rune executable, at `<root>/runtime/bin/python3` on Linux and macOS or `<root>/runtime/python.exe` on Windows. The Debian package installs it under `/usr/lib/rune`, so `/usr/bin/rune` reads `/usr/lib/rune/runtime`.
4. The host `python3` on Linux and macOS, or `python` on Windows.

A release archive ships this runtime, so an extracted archive runs without a host Python. When rune starts from `<root>/bin`, it also checks the versioned tree `<root>/versions/<version>/runtime`, which is where the Windows installer keeps the runtime. An install that carries only the executables falls through to the host.

The override wins over the shipped runtime, so a script can test against another interpreter without reinstalling rune. When `rune python` or a file run falls back to the host, it prints one warning on stderr. The shipped runtime and the override print none.

## Where the shipped runtime comes from

The archives carry Python 3.14.10 from python-build-standalone release 20261201. The packaging step fetches the `install_only_stripped` asset for the target, verifies the SHA256 pinned in `scripts/release/runtime.py` and extracts it under `rune/runtime`. A corrupted archive fails before extraction.

To stage the runtime for a local build, fetch it into `target/runtime`, where the debug binary looks for it:

```bash
python3 -m scripts.release.runtime --out-dir target/runtime
```

The packaging step caches a fetched tree in `target/runtime-cache/<triple>`.

## Arguments and version

`rune python --version` starts the resolved runtime, so the version comes from Python itself. Every argument is forwarded, including `-c`, `-m` and a script path, and rune exits with the runtime exit code.

The resolved version is recorded in `rune.lock` as `python = "..."`, and the native cache key includes it, so a runtime change does not reuse a binary built for another Python. See [the lock file](packages.md) and [the run command](run.md).

## Bytecode cache

CPython processes started by rune itself, and the in process bridge, use `PYTHONPYCACHEPREFIX` when it is already set and not empty. Otherwise rune points it at `pycache` under its user cache directory, so no `__pycache__` directory appears next to source. The cache is disposable and can be removed. `PYTHONDONTWRITEBYTECODE=1` disables bytecode writes entirely. Rune's native compiled path does not need Python bytecode.

## The in process bridge

The `python-bridge` feature links the pinned runtime into rune. Release builds enable it, and every artifact carries the runtime: the archives under `rune/runtime`, the Debian package under `/usr/lib/rune/runtime`, and the Windows install next to `rune.exe`. Building it locally needs the staged runtime and `PYO3_PYTHON`:

```bash
python3 -m scripts.release.runtime --out-dir target/runtime
PYO3_PYTHON="$PWD/target/runtime/bin/python3" cargo test --features python-bridge --lib bridge
```

`build.rs` adds `<runtime>/lib` to the link search and rpaths relative to the binary, including `$ORIGIN/../lib/rune/runtime/lib` for the Debian package, so a release archive finds its runtime without `LD_LIBRARY_PATH`. `scripts/release/build.py` fetches the runtime for the target and sets `PYO3_PYTHON` before `cargo build`. Windows has no rpath: the packaging step and the installer copy every DLL of the runtime root into the directory that holds `rune.exe`, and the loader finds `python314.dll` there.

With the feature on, a script that falls back to Python runs in the rune process when the shipped runtime is present. `RUNE_PYTHON` and the host fallback keep the subprocess path, because the linked interpreter is the pinned one. `rune --cpython main.py` forces that path, so a file rune could interpret or compile still reaches it.

On a Ryzen 5 4500U with rustc 1.100.0, a `print("Hello")` file takes 13.5 ms through the bridge and 28.5 ms through the subprocess that `RUNE_PYTHON` forces, against 13.4 ms for the runtime on its own (30 runs each, median, `taskset -c 0`, `--release` with `--features python-bridge`). The CI job `bridge` builds and tests the feature on Linux x86_64, macOS x86_64, macOS arm64 and Windows x86_64, and every release build enables it. See [RFC-0002](rfc/0002-pyo3-bridge.md).
