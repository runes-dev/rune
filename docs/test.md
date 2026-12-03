# How do I run my Python tests with rune?

`rune test` runs the Python `unittest` suite of the current project with the active interpreter. Add a directory to select the suite, as in `rune test tests/unit`.

```bash
rune test
rune test tests/unit
```

The command resolves the interpreter as [the python command](python.md) does: `RUNE_PYTHON` first, then the runtime shipped with rune, then the host `python3` on Linux and macOS or `python` on Windows. Set `RUNE_PYTHON` to use another interpreter, for example the one from an activated `@rune` environment. rune downloads nothing and installs nothing.

Test output goes straight to stdout and stderr. A failing suite makes rune exit non-zero and print `rune: tests failed` on stderr. A missing interpreter does the same.

The command runs the Python suite as CPython would run it. It does not use the ahead of time compiler and it does not change the source files.
