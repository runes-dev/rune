# How do I start a new rune project?

`rune new [name]` creates a new project directory, and `rune init [name]` fills the current directory; both write `main.py` and a `pyproject.toml` with the project name.

## A new directory

```bash
rune new demo
cd demo
rune main.py
```

Without a name, `rune new` asks for one. The prompt uses the current directory name as its default and an empty answer accepts it.

```bash
$ rune new
? Project name (workspace): demo
Created demo

  main.py
  pyproject.toml

Next steps:
  cd demo
  rune main.py
```

The prompt is colored when the output is a terminal and `NO_COLOR` is unset. Piped input works too: `printf "demo\n" | rune new`.

`rune new` rejects a name that contains a path separator, starts with a dot or a dash, or names a directory that already exists and is not empty. An existing empty directory is reused.

## The current directory

```bash
mkdir demo
cd demo
rune init
rune main.py
```

The generated `main.py` is valid Python and runs under CPython. It stays inside the supported subset of the rune compiler, so the first run produces a native binary in the user cache. See [docs/run.md](run.md).

`rune init` never overwrites an existing `main.py`. If `main.py` exists, the command fails before writing anything. An existing `pyproject.toml` is updated by adding `[tool.rune]` when it is missing; unknown sections are preserved. It downloads nothing and creates no virtual environment; see [docs/venv.md](venv.md) for that.
