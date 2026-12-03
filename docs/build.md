# How do I build an executable with rune?

`rune build main.py` compiles the supported subset ahead of time, copies the cached native binary to `dist/` and prints the output path.

```bash
rune build main.py
./dist/main
```

On Windows the output is `dist\main.exe`. The directory is created when it is missing. The file name comes from the source stem, so `examples/fib.py` becomes `dist/fib`.

The binary is standalone: it does not need Python, rune or clang at run time. It runs on the same operating system and architecture that built it. Building again with an unchanged source reuses the cached binary and overwrites the file in `dist/` with the same bytes.

A source outside the compiled subset fails with a `rune build` error and writes nothing to `dist/`. Use `rune main.py` to run that source through the CPython fallback instead.

`rune build` takes one source path. It accepts no other flag yet. See [the run page](run.md) for the subset and the fallback.
