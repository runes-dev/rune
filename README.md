# rune

A framework-neutral toolchain for Python. One `.py` source can run on CPython, compile to native code, target WebAssembly and ship to mobile.

Status: this repository is in the design phase. No command below is shipped yet. Every goal is tracked as an issue with a test plan, and every number will be published with the machine that produced it.

## Why

Python has the widest package ecosystem. Rust has native speed and memory safety. rune keeps Python source and Python packages, then adds one opt-in layer:

- annotations become checked contracts in strict mode
- JSX-like element expressions lower to a neutral tree, not to HTML
- a native engine compiles the provable subset and falls back to CPython
- `rune build` creates an executable only when the user asks for one

This is not a fork of Nexy and not a fork of CPython. rune is standalone, like JSX is standalone from React.

## Rules that do not move

1. A plain `.py` file stays valid Python and still runs under CPython.
2. Enhanced syntax is opt-in. An element expression is the only new surface.
3. The intermediate tree has no DOM, HTML or framework semantics.
4. Compatibility comes from CPython first. Rust components are added at the edges.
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
| Types and engine | [#8](https://github.com/runes-dev/rune/issues/8), [#10](https://github.com/runes-dev/rune/issues/10), [#13](https://github.com/runes-dev/rune/issues/13) | Checked annotations, native cache, ownership and move |
| Targets and shipping | [#9](https://github.com/runes-dev/rune/issues/9), [#11](https://github.com/runes-dev/rune/issues/11), [#12](https://github.com/runes-dev/rune/issues/12) | Executable, WASM, mobile and desktop |

The north star is tracked in [#6](https://github.com/runes-dev/rune/issues/6).

## How we measure

- a CPython compatibility suite runs every supported construct
- interpreter and native engines run the same examples and compare output
- benchmarks publish the machine, the command and the workload
- every added compiler line is covered by a test

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Syntax proposals start as an issue with examples and the exact lowering they imply. Questions belong in [Discussions](https://github.com/runes-dev/rune/discussions).

## License

MIT. See [LICENSE](LICENSE).
