# rune

rune is an installable Python compiler and runtime written in Rust. It runs ordinary `.py` files today: supported code is compiled ahead of time through LLVM and cached, and code outside the supported subset runs in Python 3.14.10, the runtime every release archive carries. Version 0.6.0 publishes verified archives and installers for Linux x86_64, macOS x86_64, macOS arm64 and Windows x86_64.

```bash
curl -fsSL https://runes-dev.github.io/rune/install.sh | sh
```

Open a new terminal, then run:

```bash
rune main.py
```

On Windows, install with `irm https://runes-dev.github.io/rune/install.ps1 | iex`.

rune is to Python what Node and Deno are to JavaScript in terms of one runtime and one toolchain, but its engine is ahead of time compilation, not a JIT. rune is inspired by [Yidika](https://github.com/yidika-lab/yidika) and its `yidi main.yk` command: compile on demand, cache the result, execute.

rune is not a new language. The JSX-like element syntax is an optional layer for UI, not the identity of the project.

Status: v0.6.0 is installable. `rune main.py` runs ordinary Python source and `rx main.py` does the same. The shipped command surface covers running, watch mode, project scripts, tests, formatting, checks, packages, environments, a development server, upgrades and the Python runtime probe. The subset listed below is compiled ahead of time; everything else runs in the shipped Python 3.14.10 runtime, and a source build without the staged runtime falls back to the host interpreter. Every number is published with the machine that produced it in [benchmarks/README.md](benchmarks/README.md).

## What runs today

```bash
cargo build --release
./target/release/rune examples/fib.py
./target/release/rune examples/greeting.py
./target/release/rune examples/fib.py --fallback
./target/release/rune examples/fib.py --emit-ir
./target/release/rune build examples/fib.py
./target/release/rune python --version
./target/release/rune --watch examples/fib.py
./target/release/rune test
./target/release/rune venv
eval "$(./target/release/rune venv --active)"
eval "$(./target/release/rune venv --desactive)"
```

The supported source today is integer literals, one parameter functions with annotations, `if` and `else`, `return`, addition, subtraction, `<`, recursion and `print`. Rust emits LLVM IR as text, clang compiles it with `-O2`, and the cache key hashes the source, the compiler version and the Python runtime version. `--fallback` evaluates the same AST in Rust and prints the same output. `--no-cache` forces a rebuild. Program output goes to stdout. Element templates are parsed and run by the interpreter: a returned element lowers to the neutral IR described in [docs/elements.md](docs/elements.md), and printing an element renders it as markup such as `<p>hi</p>`.

The source file stays valid Python and still runs with `python3 examples/fib.py`. The measured numbers are in [benchmarks/README.md](benchmarks/README.md). `rune venv` creates the project environment `@rune`. `rune venv --active` and `rune venv --desactive` print shell commands for the caller to evaluate. See [docs/venv.md](docs/venv.md).

## Install

See [docs/install.md](docs/install.md). One shell command or one PowerShell command installs rune from the site. A release publishes archives for Linux x86_64, macOS x86_64 and arm64, and Windows x86_64, with a SHA256 file for each archive. The installers verify the archive checksum before extraction and add the binaries to `PATH` for new shells. Open a new terminal before using them. Package manager manifests are generated from those checksums for winget, Scoop and Homebrew. `clang` must be on `PATH` because rune compiles generated LLVM IR at compile time.

## Why

Python has the widest package ecosystem. Rust has native speed and memory safety. rune keeps Python source and Python packages, then adds five things:

- ahead of time native compilation through Rust and LLVM, with no JIT at any tier
- compile on demand with a content addressed binary cache in the user cache directory
- function level incremental compilation: edit one function and recompile and relink only what changed
- annotations checked before compilation in strict mode, used as contracts by the compiler
- an interpreter fallback for code that cannot be compiled yet, with the same output

One command surface covers running, testing, formatting, checking, packaging and serving. The framework-neutral element syntax stays optional and lowers to a tree with no HTML or DOM semantics.

## What makes this runtime different

| Project | Engine | Per edit rebuild | Types from source | One toolchain | Plain Python source |
| --- | --- | --- | --- | --- | --- |
| CPython | C interpreter | none | advisory | no | yes |
| PyPy | tracing JIT in RPython | none | inferred at runtime | no | yes |
| Cython | ahead of time C | per file | required in practice | no | extended dialect |
| Nuitka | whole program ahead of time C | none | advisory | no | yes |
| RustPython | Rust interpreter | none | advisory | no | yes |
| Yidika | LLVM ahead of time plus interpreter | none | static, new language | registry | no |
| rune | Rust and LLVM ahead of time plus interpreter fallback | function level | optional, strict contracts | yes | yes |

Yidika is the model for the execution path. rune applies that path to Python source instead of a new language, and adds incremental rebuilds and a single toolchain.

## Inspiration

- [Yidika](https://github.com/yidika-lab/yidika) provides the execution model: `yidi` type checks a program, compiles it through LLVM, caches the native binary and runs it, with an interpreter fallback. rune keeps that model and changes the source language to Python.
- [Rust](https://www.rust-lang.org/) provides the compiler and toolchain shape: one command for build, check, format, test and packages, plus ownership ideas in strict mode.
- [Node](https://nodejs.org/) and [Deno](https://deno.com/) provide the runtime shape: a single command to run a source file and a built in server, not a separate tool per task.
- [uv](https://github.com/astral-sh/uv) and [ruff](https://github.com/astral-sh/ruff) set the speed and simplicity target for package and format commands.
- [CPython](https://github.com/python/cpython) is the compatibility baseline. rune does not ask projects to abandon it.

Inspiration is attribution, not a claim of affiliation. rune is an independent project.

## Compilation pipeline

1. Parse `.py` into an AST and check annotations in strict mode.
2. Lower the supported subset to LLVM IR in Rust.
3. Compile to a native object and link a cached binary.
4. Run the binary. A cache hit skips the first three steps.
5. Code that cannot be compiled runs on the CPython compatible fallback with the same output.

`rune build` copies the cached binary into `dist/`. A watch restart recompiles the changed functions and relinks from cached objects. There is no JIT tier and no deoptimization loop.

## Rules that do not move

1. A plain `.py` file stays valid Python and still runs under CPython.
2. Enhanced syntax is opt-in. An element expression is the only new surface.
3. The intermediate tree has no DOM, HTML or framework semantics.
4. Compiled and fallback paths return the same observable result, proved by parity tests.
5. A speed or memory claim always names the machine, the command and the workload.

## Template structure

A component is a function whose name starts with an uppercase letter. Its template is the returned element. Everything before the return is ordinary Python. Inside a template, `{}` holds Python expressions or Python block statements. There is no Jinja2 and no second template language.

```python
# rune: strict

from rune import Borrowed

def total(prices: list[float]) -> float:
    return sum(prices)

def Button(label: str, items: Borrowed[list[str]]):
    variant = "primary" if items else "empty"
    return <button class={variant}>{label}</button>
```

### Conditions

```python
def Header(user: User):
    return <header>
        {
            if user.is_admin:
                <AdminBadge />
            else:
                <UserBadge />
        }
    </header>
```

### Loops

```python
def UserList(users: list[User]):
    return <ul>
        {
            for user in users:
                <li>{user.name}</li>
        }
    </ul>
```

### Nested condition and loop

```python
def Dashboard(user: User, users: list[User]):
    return <main>
        <h1>{user.name}</h1>
        {
            if not users:
                <p>No users</p>
            else:
                <ul>
                    {
                        for index, member in enumerate(users):
                            <li>{index + 1}: {member.name}</li>
                    }
                </ul>
        }
    </main>
```

### Fragments

```python
def Detail(name: str, value: str):
    return <>
        <dt>{name}</dt>
        <dd>{value}</dd>
    </>
```

Lowercase names are intrinsic elements. Uppercase names are component calls. Attribute values and `{}` expressions are Python. Block statements inside `{}` use Python `if`, `else` and `for`, with the same indentation rules as the rest of the file.

## Planned command surface

```bash
rune main.py                  # run a source file
rune new [name]               # create a project, asking for the name
rune main.py --watch          # restart on change
rune venv                     # create the project environment named @rune
rune venv --active            # print shell commands to enter @rune
rune venv --desactive         # print shell commands to leave @rune
rune upgrade                  # install the latest release
rune test                     # run the test suite
rune format                   # format source and templates
rune check                    # warn about native readiness
rune add <package>            # add a dependency
rune remove <package>         # remove a dependency
rune search <query>           # search the package index
rune sync                     # sync the environment
rune lock                     # freeze hashes and compiler version
rune build main.py            # build an executable or a bundle
rune task <name>              # run a project script from pyproject.toml
rune dev                      # run the project script named dev
```

The shipped commands today are `rune <file.py>`, `rune run <file.py>`, `rune init [name]`, `rune new [name]`, `rune --watch <file.py>`, `rune build <file.py>`, `rune task [name] [args...]`, `rune test [directory]`, `rune check [--strict] [path...]`, `rune format [path...]`, `rune fmt [path...]`, `rune add|remove <package>`, `rune search <query>`, `rune lock [--check]`, `rune sync|publish [args...]`, `rune serve <file.py> [--host h] [--port p] [--watch]`, `rx <file.py>`, `rune venv`, `rune venv --active`, `rune venv --desactive` and `rune upgrade`. The others are planned. The init command is described in [docs/init.md](docs/init.md) and the run command in [docs/run.md](docs/run.md); `rx` is in [docs/rx.md](docs/rx.md). Watch mode is described in [docs/watch.md](docs/watch.md), the build command in [docs/build.md](docs/build.md), project scripts in [docs/tasks.md](docs/tasks.md), the test command in [docs/test.md](docs/test.md), the check command in [docs/check.md](docs/check.md), the format command in [docs/format.md](docs/format.md), package commands in [docs/packages.md](docs/packages.md) and the serve command in [docs/serve.md](docs/serve.md). `rune upgrade` is described in [docs/upgrade.md](docs/upgrade.md).

`rune check` warns in normal mode and fails only in strict mode, except for syntax errors, which always fail. Migration is advisory by default. It also reports `R0501` when production source imports a dev-only package, and `rune build` refuses that source before writing a binary.

The project environment is named `@rune` and lives at the project root. `rune venv` creates it and asks whether to activate it. `rune venv --active` and `rune venv --desactive` print the commands for the caller to evaluate, for example `eval "$(rune venv --active)"` in bash or zsh. A subprocess cannot change the parent shell directly.

## Roadmap

| Phase | Issues | Goal |
| --- | --- | --- |
| Syntax and IR | [#1](https://github.com/runes-dev/rune/issues/1), [#3](https://github.com/runes-dev/rune/issues/3), [#4](https://github.com/runes-dev/rune/issues/4), [#5](https://github.com/runes-dev/rune/issues/5) | One written grammar and a neutral element tree |
| CLI and toolchain | [#2](https://github.com/runes-dev/rune/issues/2), [#7](https://github.com/runes-dev/rune/issues/7), [#14](https://github.com/runes-dev/rune/issues/14), [#15](https://github.com/runes-dev/rune/issues/15) | Run, watch, test, format, check, packages, serve |
| Compiler and cache | [#16](https://github.com/runes-dev/rune/issues/16), [#17](https://github.com/runes-dev/rune/issues/17), [#18](https://github.com/runes-dev/rune/issues/18) | Ahead of time Rust compiler, function level incremental rebuild, published benchmarks |
| Types and engine | [#8](https://github.com/runes-dev/rune/issues/8), [#10](https://github.com/runes-dev/rune/issues/10), [#13](https://github.com/runes-dev/rune/issues/13) | Checked annotations, native cache, ownership and move |
| Targets and shipping | [#9](https://github.com/runes-dev/rune/issues/9), [#11](https://github.com/runes-dev/rune/issues/11), [#12](https://github.com/runes-dev/rune/issues/12) | Executable, WASM, mobile and desktop |

The north star is tracked in [#6](https://github.com/runes-dev/rune/issues/6).

## How we measure

- a CPython compatibility suite runs every supported construct
- compiled and fallback paths run the same examples and compare output
- compile time and run time are reported as separate numbers, with cache hit and cache miss cases
- benchmarks publish the machine, the command and the workload
- every added compiler line is covered by a test

Yidika reports `fib(35)` at 0.034 s with LLVM ahead of time compilation on a Ryzen 5 4500U, against 0.036 s for `rustc -O`. Inspired by that protocol, rune publishes compile time, cache hit time and run time on a named machine, against CPython, `rustc -O` and Yidika. The [first measurement](benchmarks/README.md) is `fib(35)` on an AMD Ryzen 5 4500U. The next compiler target is annotated numeric loops.

## Contributing

Read [AGENTS.md](AGENTS.md) and [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. The [documentation index](docs/README.md) holds accepted decisions and proposals. Syntax proposals start as an RFC with examples and the exact lowering they imply. Questions belong in [Discussions](https://github.com/runes-dev/rune/discussions).

## License

MIT. See [LICENSE](LICENSE).
