# Documentation index

## Start here

- [README](../README.md): what rune is, the command surface and the roadmap.
- [AGENTS](../AGENTS.md): contract for every change in this repository.
- [How do I start a new rune project?](init.md): the new and init commands and the generated files.
- [How do I run a Python file with rune?](run.md): the run command, its shorthand and its flags.
- [How do I see which Python runtime rune uses?](python.md): `rune python`, the resolution order, the shipped runtime and the fallback warning.
- [How do I build an executable with rune?](build.md): the build command, the `dist/` output and the compiled subset.
- [How do I run project scripts with rune?](tasks.md): `[tool.rune.scripts]`, `rune task`, hooks and the bare-name shorthand.
- [What is rx?](rx.md): the short alias that runs a Python file like rune.
- [How do I rerun rune when a file changes?](watch.md): watch mode and one restart per change.
- [How do I run my Python tests with rune?](test.md): the test command and interpreter selection.
- [How do I format Python files with rune?](format.md): the format command, its shorthand and `--check`.
- [How do I check Python files for native readiness?](check.md): the check command, rule ids and `--strict`.
- [How do I write a UI element in rune?](elements.md): the element grammar, the neutral IR and its lowering rules.
- [How do I manage packages with rune?](packages.md): add, remove, sync, publish, search and the rune.lock file.
- [How do I serve a Python app with rune?](serve.md): the HTTP server, routes, static files and watch mode.
- [The @rune environment](venv.md): create and activate the project virtual environment.
- [How do I upgrade rune?](upgrade.md): `rune upgrade`, the version pin and the package manager paths.
- [Install](install.md): how to verify and install a release on each supported platform.
- [Issue #1](https://github.com/runes-dev/rune/issues/1): syntax and neutral element IR.
- [Issue #6](https://github.com/runes-dev/rune/issues/6): north star and compatibility contract.

## Accepted decisions

Decisions are recorded once and never rewritten in place. A replacement decision records the old one, the date and the new evidence.

- [ADR-0001: Ahead of time compilation, not a JIT](adr/0001-ahead-of-time-compilation.md)
- [ADR-0002: Default CPython FFI through the pinned runtime ABI](adr/0002-default-cpython-ffi.md)
- [ADR-0003: Full Python compatibility as the north star, CPython as a transitional auxiliary](adr/0003-full-python-compatibility-north-star.md)

## Proposals

A proposal names the problem, the source form, the lowering and the tests that would prove it.

- [RFC-0001: Template syntax with Python blocks](rfc/0001-template-syntax.md)
- [RFC-0002: PyO3 bridge for unsupported Python](rfc/0002-pyo3-bridge.md)

## Design work in progress

- [Issue #16](https://github.com/runes-dev/rune/issues/16): ahead of time compiler contract.
- [Issue #17](https://github.com/runes-dev/rune/issues/17): function level incremental rebuild.
- [Issue #18](https://github.com/runes-dev/rune/issues/18): compile time and run time benchmarks.
- [First measurement](benchmarks/README.md): `fib(35)` with the machine, commands and three runs.
- [Issue #8](https://github.com/runes-dev/rune/issues/8): engine and native cache.
- [Issue #10](https://github.com/runes-dev/rune/issues/10): annotations as checked types.
- [Issue #13](https://github.com/runes-dev/rune/issues/13): ownership and move.

## Writing rules

- One question per page. The title is the question a person types.
- The first paragraph answers the question in one sentence.
- Headings and file names reuse the words of the question.
- A claim with a number names the machine, the command, the workload and the date.
- A page that is added here is linked from this index in the same change.
