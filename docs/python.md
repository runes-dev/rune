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
2. The runtime shipped next to the rune executable, at `<root>/runtime/bin/python3` on Linux and macOS or `<root>/runtime/python.exe` on Windows.
3. The host `python3` on Linux and macOS, or `python` on Windows.

Release archives do not embed the runtime yet, so an installed release falls through to the host until they do.

The override wins over the shipped runtime, so a script can test against another interpreter without reinstalling rune. When `rune python` or a file run falls back to the host, it prints one warning on stderr. The shipped runtime and the override print none.

## Arguments and version

`rune python --version` starts the resolved runtime, so the version comes from Python itself. Every argument is forwarded, including `-c`, `-m` and a script path, and rune exits with the runtime exit code.

The resolved version is recorded in `rune.lock` as `python = "..."`, and the native cache key includes it, so a runtime change does not reuse a binary built for another Python. See [the lock file](packages.md) and [the run command](run.md).
