# How do I start a new rune project?

`rune init [name]` creates a minimal project in the current directory: `main.py` with a program rune compiles ahead of time and a `pyproject.toml` with the project name. Without a name, the current directory name is used.

```bash
mkdir demo
cd demo
rune init
rune main.py
```

The generated `main.py` is valid Python and runs under CPython. It stays inside the supported subset of the rune compiler, so the first run produces a native binary in the user cache. See [docs/run.md](run.md).

`rune init` never overwrites an existing file. If `main.py` or `pyproject.toml` already exists, the command fails before writing anything. It downloads nothing and creates no virtual environment; see [docs/venv.md](venv.md) for that.
