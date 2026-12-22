# How do I format Python files with rune?

`rune format` formats Python files by delegating to `ruff format`. `rune fmt` is the same command. Pass paths to select files, or no path to format the current directory.

A file that contains element templates is formatted in two steps: rune replaces each template with a marker, runs `ruff format` on the Python through stdin, then puts each template back unchanged. The Python around the templates is formatted; the templates themselves are not. `rune format` handles template files passed as explicit paths, and delegates directories to ruff as before.

```bash
rune format
rune format main.py tests
rune fmt main.py
rune format --check main.py
```

rune uses an installed `ruff` binary. It never downloads or installs a formatter. Set `RUNE_RUFF` to use another binary, for example the ruff of an activated `@rune` environment.

`--check` reports files that would change without writing them. Formatter output goes straight to stdout and stderr. rune exits non-zero when the formatter reports a problem or cannot be found.

Replacing ruff with a native formatter is planned behind the same command, after compatibility and speed budgets pass. See [Issue #7](https://github.com/runes-dev/rune/issues/7).
