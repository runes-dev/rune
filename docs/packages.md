# How do I manage packages with rune?

`rune add`, `rune remove`, `rune sync` and `rune publish` delegate to uv with the same arguments. rune uses an installed `uv` binary and never installs or downloads a package by itself. `rune search <query>` looks up a package name on PyPI through the standard library of the active interpreter.

```bash
rune add requests
rune remove requests
rune sync
rune publish --dry-run
rune search requests
rune lock
rune lock --check
```

`RUNE_UV` overrides the uv binary, for example the uv of an activated `@rune` environment. uv output goes straight to stdout and stderr. rune exits non-zero when uv fails or cannot be started.

`rune search` prints one plain line with the package name, its latest version and its summary. It does not change the project or its environment. `RUNE_PYTHON` selects the interpreter used for the lookup. For offline tests, `RUNE_SEARCH_JSON` points to a local PyPI JSON fixture instead of calling the network.

`rune lock` runs `uv lock`, then writes a `rune.lock` file next to `uv.lock`:

```text
version = 1
compiler = 0.1.1
source = uv.lock
sha256 = 6d3c...
```

`version` is the lock file format. `compiler` is the exact rune version that produced the file. `sha256` is the hash of `uv.lock` as it was at that moment. `rune lock --check` verifies that hash without writing and prints `rune.lock: ok`. When `rune.lock` exists, `rune sync` verifies it first and stops before calling uv if `uv.lock` changed, so the environment cannot drift from the recorded compiler version.

The commands use standard Python wheels and the `uv.lock` file of the project. Replacing uv behind the same command names comes later, after compatibility and speed budgets pass. See [Issue #7](https://github.com/runes-dev/rune/issues/7).
