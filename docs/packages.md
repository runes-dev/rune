# How do I manage packages with rune?

`rune add`, `rune remove`, `rune sync`, `rune lock` and `rune publish` delegate to uv. `rune add` creates `@rune`, `rune add -g` uses an explicit system install, and otherwise rune uses an installed `uv` binary and does not reimplement a Python resolver itself. `rune search <query>` looks up a package name on PyPI through the standard library of the active interpreter.

```bash
rune add requests
rune add --dev pytest
rune add --group build cffi
rune add -g requests
rune remove requests
rune sync
rune publish --dry-run
rune search requests
rune lock
rune lock --check
```

`rune add --dev pytest` passes `--group dev` to uv and writes to `[dependency-groups].dev`. `rune add --group build cffi` passes the named group. Without a flag, `rune add` writes to `[project].dependencies`.

`rune add` never falls back to a system or global environment. If the nearest project has no `@rune/pyvenv.cfg`, rune creates `@rune`, then runs `uv add`. uv receives `UV_PROJECT_ENVIRONMENT` pointing at the project local `@rune`, whether or not another virtual environment is active. `@rune` is created when it does not exist. Packages installed are third-party packages; the Python standard library comes from CPython and rune itself needs no package. No separate `rune venv` step is needed first.

`rune add -g <package>` (alias `--global`) is the explicit global form. It runs `uv pip install --system`, does not create or use `@rune`, and does not change project dependencies.

`RUNE_UV` overrides the uv binary, for example the uv of an activated `@rune` environment. For `rune add`, rune sets `UV_PROJECT_ENVIRONMENT` to project local `@rune`. For other package commands, an already set `UV_PROJECT_ENVIRONMENT` wins; otherwise it is `@rune`. `rune add -g` does not set it. See [the @rune environment](venv.md). uv output goes straight to stdout and stderr. rune exits non-zero when uv fails or cannot be started.

`rune search` prints one plain line with the package name, its latest version and its summary. It does not change the project or its environment. `RUNE_PYTHON` selects the interpreter used for the lookup. For offline tests, `RUNE_SEARCH_JSON` points to a local PyPI JSON fixture instead of calling the network.

## The rune.lock file

`rune lock` runs `uv lock`, then writes a `rune.lock` file next to `uv.lock`:

```text
version = 1
compiler = "0.3.0"
python = "3.13.0"
source = "pyproject.toml"
sha256 = "6d3c..."
uv_lock_sha256 = "a91f..."

[[package]]
name = "requests"
version = "2.32.3"
hash = "sha256:..."
kind = "runtime"
```

`version` is the lock file format. `compiler` is the exact rune version that produced the file. `python` is the version of the Python runtime that rune resolved when it wrote the file. `source` is always `pyproject.toml`. `sha256` is the hash of `pyproject.toml` as it was at that moment. `uv_lock_sha256` is the hash of the imported `uv.lock` when it exists.

Each `[[package]]` entry records a resolved package and tags it `runtime`, `dev` or `build`. Runtime roots come from `[project].dependencies` and `[project.optional-dependencies]`, build roots come from the `build` group, and every other `[dependency-groups]` group is dev. PEP 735 `include-group` entries are expanded before classification. Transitive dependencies take the kind of the root that pulls them in, with runtime winning over build and build winning over dev.

`rune lock --check` verifies both hashes and the recorded Python runtime without writing and prints `rune.lock: ok`. A lock written before the `python` field existed stays valid until the next `rune lock`. When `rune.lock` exists, `rune sync` verifies it first and stops before calling uv if `pyproject.toml` or `uv.lock` changed. A `rune sync --dev` that updates `uv.lock` is therefore reported by the next `rune lock --check`.

## Dev packages and capabilities

When `pyproject.toml` declares `[tool.rune.capabilities]` with an empty `net` list, `rune sync --dev`, `rune add --dev`, `rune add --group dev` and `rune add --group test` fail before uv runs. Fetching a dev package needs network access at sync time only. A production build expects the cache to be populated and does not need `net`.

`rune build` is the production path and reads the `kind` of each lock entry. A source outside the compiled subset that imports a `dev` package stops with a named `R0501` error and no binary is written. Runtime and build packages stay available. Without a lock, rune reads the manifest groups directly. See [docs/build.md](build.md) and [docs/check.md](check.md).

## Migrate from rune.toml

A legacy `rune.toml` is never imported. Every project command stops with a one line message that points to `[tool.rune]` in `pyproject.toml`: `rune init`, `rune run`, `rune build`, `rune serve`, `rune task`, `rune test`, `rune check`, `rune format`, `rune lock`, `rune add`, `rune remove`, `rune sync`, `rune publish` and `rune venv`. `rune python` and `rune search` do not read the project manifest and keep working.

The commands use standard Python wheels and the `uv.lock` file of the project. Replacing uv behind the same command names comes later, after compatibility and speed budgets pass. See [Issue #7](https://github.com/runes-dev/rune/issues/7).
