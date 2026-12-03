# How do I rerun rune when a file changes?

`rune --watch main.py` restarts the program once each time the source file changes. The flag also works after the path, as in `rune main.py --watch`.

The watcher compares the content hash of the source file every 50 ms. One write produces one restart, even when the new file has the same length. When the program exits on its own, the watcher waits for the next change before starting it again.

```bash
rune --watch main.py
rune main.py --watch
```

The child process runs with the same flags as the original command, except `--watch`. Flags such as `--fallback`, `--cpython`, `--no-cache` and `--emit-ir` therefore apply to every restart.

The compiled binary stays in the user cache directory. No generated file is written to the project root. Timings go to stderr and program output goes to stdout, as in a normal run.

See [Issue #2](https://github.com/runes-dev/rune/issues/2) for the run contract and [Issue #7](https://github.com/runes-dev/rune/issues/7) for the toolchain surface.
