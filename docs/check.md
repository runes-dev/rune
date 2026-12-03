# How do I check Python files for native readiness with rune?

`rune check [path...]` parses Python files with the standard `ast` module and prints plain warnings for code that is not ready for native compilation. Pass paths to select files, or no path to scan the current directory.

```bash
rune check
rune check src tests
rune check --strict main.py
```

Each line has the form `path:line: RULEID: message` with one suggestion. The first slice reports three rules:

- `S0001`: syntax error. Always an error.
- `R0101`: missing return type on a function. Suggests adding an annotation.
- `R0401`: an import inside a function. Suggests moving it to module scope.

Warnings do not fail the command. `--strict` makes them fail. Syntax errors always fail. rune never writes a source file during a check.

The interpreter is resolved as with [docs/test.md](test.md): `RUNE_PYTHON`, then the runtime shipped with rune, then the host. A directory scan skips hidden directories, `__pycache__` and `@rune`.

Ownership rule `R0201`, reference cycle rule `R0301` and `--fix` stay in [Issue #14](https://github.com/runes-dev/rune/issues/14) until annotations and ownership are defined in [Issue #10](https://github.com/runes-dev/rune/issues/10) and [Issue #13](https://github.com/runes-dev/rune/issues/13).
