# What is rx?

`rx` is a second executable shipped with rune. It runs a Python file exactly like `rune main.py`, using the same ahead of time compiler, native cache and interpreter fallback.

```bash
rx main.py
rx main.py --fallback
rx main.py --emit-ir
```

`rx` is not a package runner. It downloads nothing and installs nothing. It is a short alias for the same CLI, so every flag accepted by `rune` is accepted by `rx`. Both binaries are built for every release target and both are named with `.exe` on Windows.

The two executables share the same library. A test runs both against `examples/fib.py` with `--emit-ir` and compares the output byte for byte, so the alias cannot drift from `rune`.
