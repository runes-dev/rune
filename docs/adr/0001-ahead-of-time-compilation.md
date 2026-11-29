# ADR-0001: Ahead of time compilation, not a JIT

Status: accepted, 2026-11-29.

## Context

rune is a Python runtime in the Node and Deno sense: one command to run, test, format, check, package and serve a source file. The execution engine still had to be chosen. Yidika shows that a language can type check a program, compile it through LLVM, cache the native binary, run it and fall back to an interpreter. A JIT would add hot loop detection, guards, tier transitions and deoptimization, with no way to reuse a compiled result between two processes.

## Decision

rune compiles ahead of time. `rune main.py` checks the source, lowers the supported subset to LLVM IR in Rust, compiles a native binary, caches it in the user cache directory and runs it. A cache hit skips parsing, checking and compilation. Code that cannot be compiled runs on the interpreter fallback with the same observable output. `rune build` copies the cached binary into `dist/`. There is no JIT tier and no deoptimization path.

## Consequences

- Benchmarks publish compile time, cache hit time and run time as separate numbers.
- The incremental cache is content addressed and keyed on source, annotation shapes, compiler version and target.
- Compiled and fallback paths need parity tests for every feature.
- A watch restart recompiles changed functions and relinks from cached objects, instead of relying on runtime profiling.
- Attribution goes to Yidika and `yidi main.yk` in the README. This is inspiration, not affiliation.

## Alternatives considered

A tracing JIT like PyPy was rejected because it cannot reuse compiled code across processes and needs a warm-up. Whole program ahead of time compilation like Nuitka was rejected because it rebuilds too much after an edit. Both remain useful references for measurement.
