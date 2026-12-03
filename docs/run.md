# How do I run a Python file with rune?

`rune main.py` checks the source, compiles the supported subset ahead of time, caches the native binary and runs it. `rune run main.py` is the explicit form of the same command.

```bash
rune main.py
rune run main.py
rune run main.py --fallback
rune run main.py --cpython
rune run main.py --no-cache
rune run main.py --emit-ir
```

A file with no rune constructs is handed to the Python runtime resolved by [the python command](python.md) unchanged. When the native build fails, rune runs the file with that runtime and keeps the compiler diagnostics out of the output, so the Python traceback is what you read. The compiled binary stays in the user cache directory, never at the project root. The cache key covers the source, the compiler version and the version of the Python runtime rune resolves, so a runtime change rebuilds. Program output goes to stdout. The command exits with the executed program exit code.

`--fallback` forces the interpreter, `--cpython` skips the interpreter and the native path and runs the file on the Python runtime directly, `--no-cache` skips the cached binary and `--emit-ir` prints the generated LLVM IR. Add `--watch` to restart on each source change; see [docs/watch.md](watch.md).

`rx main.py` is a second executable that runs the same CLI; see [docs/rx.md](rx.md).
