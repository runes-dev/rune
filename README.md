# rune

A Python runtime and compiler written in Rust. rune keeps ordinary `.py` source, runs it on a CPython compatible engine and compiles hot or annotated code just in time. It is to Python what Node and Deno are to JavaScript: one runtime, one toolchain, one command surface.

rune is not a new language. The JSX-like element syntax is an optional layer for UI, not the identity of the project.

Status: this repository is in the design phase. No command below is shipped yet. Every goal is tracked as an issue with a test plan, and every number will be published with the machine that produced it.

## Why

Python has the widest package ecosystem. Rust has native speed and memory safety. rune keeps Python source and Python packages, then adds four things:

- a Rust tiered JIT that compiles hot functions with guards and falls back to CPython when a guard fails
- function level incremental compilation: edit one function and only that function and its dependents recompile
- annotations as speculative hints at runtime and as checked contracts in strict mode
- one command surface for running, testing, formatting, checking, packaging and serving

The framework-neutral element syntax stays optional. It lowers to a tree with no HTML or DOM semantics.

## What makes this runtime different

| Project | Engine | Per edit rebuild | Types from source | Toolchain | Plain Python source |
| --- | --- | --- | --- | --- | --- |
| CPython | C interpreter, limited JIT | none | advisory | separate tools | yes |
| PyPy | tracing JIT in RPython | none | inferred at runtime | separate tools | yes |
| Cython | ahead of time C | per file | required in practice | separate tools | extended dialect |
| Nuitka | whole program ahead of time C | none | advisory | separate tools | yes |
| RustPython | Rust interpreter | none | advisory | separate tools | yes |
| Yidika | LLVM ahead of time plus interpreter | none | static, new language | registry | no |
| rune | CPython compatible engine plus Rust JIT tiers | function level | hints or contracts | one command | yes |

The distinction is the combination: full CPython compatibility, Rust JIT tiers, function level incremental rebuilds and a single toolchain. No other runtime offers all four with unchanged `.py` source.

## Tiered execution

- Tier 0 runs on a CPython compatible engine, including native wheels.
- Tier 1 compiles annotated or hot functions to machine code with guards.
- Tier 2 adds inline caches and specialization from observed types.
- A failed guard deoptimizes to Tier 0 with no change in observable behavior.
- `rune build` freezes the compiled tiers into an executable or a bundle.

The incremental cache is content addressed and lives in the user cache directory. It keys on source, annotation shapes and compiler version, so a watch restart recompiles only what changed.

## Rules that do not move

1. A plain `.py` file stays valid Python and still runs under CPython.
2. Enhanced syntax is opt-in. An element expression is the only new surface.
3. The intermediate tree has no DOM, HTML or framework semantics.
4. The Rust JIT preserves CPython observable behavior. A failed guard deoptimizes instead of changing semantics.
5. A speed or memory claim always names the machine, the command and the workload.

## Target syntax

```python
# rune: strict

from rune import Borrowed, move

def total(prices: list[float]) -> float:
    return sum(prices)

def Button(label: str, items: Borrowed[list[str]]):
    return <button class="primary">{label}</button>
```

The code before the returned element is ordinary Python. Lowercase names are intrinsic elements. Uppercase names are component calls. Conditions use Python blocks, not a template language.

## Planned command surface

```bash
rune main.py                  # run a source file
rune main.py --watch          # restart on change
rune test                     # run the test suite
rune format                   # format source and templates
rune check                    # warn about native readiness
rune add <package>            # add a dependency
rune remove <package>         # remove a dependency
rune search <query>           # search the package index
rune sync                     # sync the environment
rune lock                     # freeze hashes and compiler version
rune build main.py            # build an executable or a bundle
rune serve main.py            # start a framework-neutral HTTP server
```

`rune check` warns in normal mode and fails only in strict mode. Migration is advisory by default.

## Roadmap

| Phase | Issues | Goal |
| --- | --- | --- |
| Syntax and IR | [#1](https://github.com/runes-dev/rune/issues/1), [#3](https://github.com/runes-dev/rune/issues/3), [#4](https://github.com/runes-dev/rune/issues/4), [#5](https://github.com/runes-dev/rune/issues/5) | One written grammar and a neutral element tree |
| CLI and toolchain | [#2](https://github.com/runes-dev/rune/issues/2), [#7](https://github.com/runes-dev/rune/issues/7), [#14](https://github.com/runes-dev/rune/issues/14), [#15](https://github.com/runes-dev/rune/issues/15) | Run, watch, test, format, check, packages, serve |
| Runtime and JIT | [#16](https://github.com/runes-dev/rune/issues/16), [#17](https://github.com/runes-dev/rune/issues/17), [#18](https://github.com/runes-dev/rune/issues/18) | Rust tiered JIT, function level incremental rebuild, published benchmarks |
| Types and engine | [#8](https://github.com/runes-dev/rune/issues/8), [#10](https://github.com/runes-dev/rune/issues/10), [#13](https://github.com/runes-dev/rune/issues/13) | Checked annotations, native cache, ownership and move |
| Targets and shipping | [#9](https://github.com/runes-dev/rune/issues/9), [#11](https://github.com/runes-dev/rune/issues/11), [#12](https://github.com/runes-dev/rune/issues/12) | Executable, WASM, mobile and desktop |

The north star is tracked in [#6](https://github.com/runes-dev/rune/issues/6).

## How we measure

- a CPython compatibility suite runs every supported construct
- interpreter and JIT tiers run the same examples and compare output
- cold start and warm steady state are reported as separate numbers
- benchmarks publish the machine, the command and the workload
- every added compiler line is covered by a test

Yidika reports `fib(35)` at 0.034 s with LLVM ahead of time compilation on a Ryzen 5 4500U, against 0.036 s for `rustc -O`. That is an ahead of time number, not a JIT number. rune will publish both cold and warm numbers on a named machine, against CPython, PyPy, `rustc -O` and Yidika. The first JIT target is annotated numeric loops.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Syntax proposals start as an issue with examples and the exact lowering they imply. Questions belong in [Discussions](https://github.com/runes-dev/rune/discussions).

## License

MIT. See [LICENSE](LICENSE).
