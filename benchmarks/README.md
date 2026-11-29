# First vertical slice: fib(35)

This page reports the first rune measurement. The workload is the recursive `fib(35)` in [examples/fib.py](../examples/fib.py), which prints `9227465`. Compile time, cache lookup time and run time are separate numbers. No number here is a comparison claim without the command that produced it.

## Machine and toolchain

| Item | Value |
| --- | --- |
| Date | 2026-11-29 |
| CPU | AMD Ryzen 5 4500U with Radeon Graphics |
| Logical CPUs | 6 |
| System | Linux 7.0.0-44-generic x86_64 |
| Rust | rustc 1.100.0, cargo 1.100.0 |
| C compiler | clang 21.1.8 |
| Python | 3.14.4 |
| Pinning | `taskset -c 0` for every measured command |

## Command

```bash
./benchmarks/run.sh
```

The script clears the cache, builds the release binary, runs the cold compile, runs the cache hit, runs the interpreter fallback, times CPython, builds the Rust reference with `rustc -O`, times it, and compares the compiled and fallback output.

## Three consecutive runs

| Path | Run 1 | Run 2 | Run 3 | Median |
| --- | --- | --- | --- | --- |
| rune cold compile, including clang | 50.649 ms | 49.085 ms | 51.493 ms | 50.649 ms |
| rune cache hit lookup | 0.008 ms | 0.008 ms | 0.015 ms | 0.008 ms |
| rune native run after cold compile | 27.189 ms | 27.776 ms | 28.227 ms | 27.776 ms |
| rune native run after cache hit | 28.357 ms | 27.642 ms | 28.204 ms | 28.204 ms |
| rune interpreter fallback | 23.273 s | 23.632 s | 23.821 s | 23.632 s |
| CPython 3.14.4 | 1.18 s | 1.20 s | 1.21 s | 1.20 s |
| `rustc -O` reference | 0.02 s | 0.02 s | 0.02 s | 0.02 s |

The `rustc -O` number is limited by the 10 ms resolution of `/usr/bin/time`. The generated program is [benchmarks/fib.rs](fib.rs), the same recursive function in Rust.

## Parity

The script compares stdout from the native binary and from `--fallback`. All three runs printed `9227465` on both paths and exited with status 0. The Rust unit suite also checks `fib(20)` through the same parser and interpreter and checks that the generated IR contains the function definition, the printf call and the conditional branch.

## Reading the numbers

The native binary runs `fib(35)` in about 28 ms. CPython needs about 1.20 s on the same core. The fallback is a correctness baseline, not a performance path: it evaluates the AST in Rust without optimization and needs about 23.6 s. A cold start pays about 50 ms for parsing and clang. A cache hit skips that step and costs about 0.008 ms before execution.

[Yidika](https://github.com/yidika-lab/yidika) publishes `fib(35)` at 0.034 s with LLVM ahead of time compilation on a Ryzen 5 4500U, against 0.036 s for `rustc -O`. Those figures come from the Yidika project and are quoted as attribution, not reproduced here. rune reports its own numbers with its own command and workload.

## What is not measured yet

- function level incremental rebuild, tracked in issue #17
- memory use and binary size
- the template syntax and neutral IR, tracked in issues #1 and #3
- watch mode, packaging and server runtime
