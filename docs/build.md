# How do I build an executable with rune?

`rune build main.py` compiles the supported subset ahead of time, copies the cached native binary to `dist/` and prints the output path.

```bash
rune build main.py
./dist/main
```

On Windows the output is `dist\main.exe`. The directory is created when it is missing. The file name comes from the source stem, so `examples/fib.py` becomes `dist/fib`.

A source inside the compiled subset produces a standalone native binary: it does not need Python, rune or clang at run time. It runs on the same operating system and architecture that built it. Building again with an unchanged source reuses the cached binary and overwrites the file in `dist/` with the same bytes.

A source outside the compiled subset still produces an executable, but it is a **CPython launcher**, not native acceleration. It starts Python on the original source file, with arguments forwarded. At run time it needs CPython, the original source, and any packages the source imports. Python is selected by `RUNE_PYTHON`, then the runtime resolved by rune when the launcher was built, then the host interpreter. When the launcher was built, that resolution prefers project local `@rune`, then rune shipped runtime, then the host. It is not standalone and it does not embed FastAPI, Pydantic, or other packages. The original `.py` file must remain at the absolute path recorded in the launcher.

`rune build` can therefore accept a source it cannot accelerate, but it does not mean every source is compiled natively. Use `rune main.py` to run source through the CPython fallback without building a launcher.

`rune build` is the production path, so it has no separate `--prod` flag. Before writing a binary, it checks the imports of a source outside the compiled subset. An import of a package classified `dev` in `rune.lock`, or declared in a non `build` `[dependency-groups]` entry when no lock exists, stops the build with a `path:line: R0501: dev-only package <name> is not available in a production build` line. The runtime and build groups stay available. No binary is written. The same rule is reported by `rune check` and fails there under `--strict`.

The distribution name is mapped to an import name with `importlib.metadata.packages_distributions()` when the package is installed, so `python-dateutil` / `dateutil`, `PyYAML` / `yaml`, and `beautifulsoup4` / `bs4` are matched. A lowercased name with `-` and `.` replaced by `_` is checked as a fallback. Without installed package metadata, rune cannot infer a module name that differs from its distribution name.

`rune build` takes one source path. It accepts no other flag yet. See [the run page](run.md) for the subset and the fallback.
