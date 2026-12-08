# How do I check Python files for native readiness with rune?

`rune check [path...]` parses Python files with the standard `ast` module and prints plain warnings for code that is not ready for native compilation. Pass paths to select files, or no path to scan the current directory.

```bash
rune check
rune check src tests
rune check --strict main.py
```

Each line has the form `path:line: RULEID: message` with one suggestion. The first slice reports four rules:

- `S0001`: syntax error. Always an error.
- `R0101`: missing return type on a function. Suggests adding an annotation.
- `R0401`: an import inside a function. Suggests moving it to module scope.
- `R0501`: an import of a package that is only available in development. A production build cannot provide it.

`R0501` reads the nearest `pyproject.toml`. When a `rune.lock` exists next to it, the `dev` entries of the lock are authoritative, including transitive dependencies and the runtime over build over dev precedence. Without a lock, rune reads the `[dependency-groups]` of the manifest; every group except `build` counts as dev. The lock is the better source because it knows transitive packages.

The check maps a distribution name to an import name by lowercasing it and replacing `-` and `.` with `_`, so `pytest` is found. Packages whose import name differs from their distribution name, such as `python-dateutil` and `dateutil`, are not detected. `rune build` uses the same rule and refuses the source before writing a binary.

Warnings do not fail the command. `--strict` makes them fail. Syntax errors always fail. rune never writes a source file during a check.

The interpreter is resolved as with [docs/test.md](test.md): `RUNE_PYTHON`, then the runtime shipped with rune, then the host. A directory scan skips hidden directories, `__pycache__` and `@rune`.

Ownership rule `R0201`, reference cycle rule `R0301` and `--fix` stay in [Issue #14](https://github.com/runes-dev/rune/issues/14) until annotations and ownership are defined in [Issue #10](https://github.com/runes-dev/rune/issues/10) and [Issue #13](https://github.com/runes-dev/rune/issues/13).
