# First vertical slice: fib(35)

This page reports rune measurements. The main workload is the recursive `fib(35)` in [examples/fib.py](../examples/fib.py), which prints `9227465`. Compile time, cache lookup time and run time are separate numbers. No number here is a comparison claim without the command that produced it.

## Machine and toolchain

| Item | Value |
| --- | --- |
| Date | 2026-12-03 |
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

The script clears the cache, builds the release binary, runs each workload three times, prints the median, and compares compiled and CPython output. Machine metadata and resource budget placeholders are printed by the script.

## Runs (2026-12-03, 3 runs, median)

| Workload | Cold compile wall | Cache hit wall | Rune/fallback wall | CPython wall | `rustc -O` wall | Bridge | Parity |
| --- | --- | --- | --- | --- | --- | --- | --- |
| fib.py | 0.14 s | 0.06 s | 28.31 s (fallback) | 1.38 s | 0.03 s | n/a | ok |
| plain.py | n/a | n/a | 0.01 s | 0.01 s | n/a | n/a | ok |
| http-loopback.py | n/a | n/a | 0.09 s | 0.05 s | n/a | n/a | ok |
| stream-scan.py | n/a | n/a | 0.68 s | 0.62 s | n/a | n/a | ok |

For `plain.py`, the rune column is the native compiled path (cache hit median; the first of the three runs includes compilation). For `http-loopback.py` and `stream-scan.py`, the rune column currently reflects the CPython fallback path because those workloads are outside the compiled subset. The `rustc -O` number is limited by the 10 ms resolution of `/usr/bin/time`.

## Re-run after `def main` transform corrections (2026-12-08, 3 runs, median)

No performance improvement is claimed; this run verifies parity after a correctness change.

### Machine and toolchain

| Item | Value |
| --- | --- |
| Date | 2026-12-08 |
| CPU | AMD Ryzen 5 4500U with Radeon Graphics |
| Logical CPUs | 6 |
| System | Linux 7.0.0-44-generic x86_64 |
| Rust | rustc 1.100.0, cargo 1.100.0 |
| C compiler | Ubuntu clang version 21.1.8 (6ubuntu1) |
| Python | Python 3.14.4 |
| Pinning | `taskset -c 0` |

### Results

| Workload | Cold compile wall | Cache hit wall | Rune/fallback wall | CPython wall | `rustc -O` wall | Bridge | Parity |
| --- | --- | --- | --- | --- | --- | --- | --- |
| fib.py | 0.10 s | 0.04 s | 27.26 s | 1.31 s | 0.03 s | n/a | ok |
| plain.py | n/a | n/a | 0.01 s | 0.01 s | n/a | n/a | ok |
| http-loopback.py | n/a | n/a | 0.10 s | 0.05 s | n/a | n/a | ok |
| stream-scan.py | n/a | n/a | 0.60 s | 0.58 s | n/a | n/a | ok |

Command: `./benchmarks/run.sh`. The `n/a` fields match the script output. The `fib.py` `Rune/fallback wall` column is `fallback wall`, and `CPython wall`, `rustc -O`, cache columns are shown when printed. Bridge is `n/a` because `RUNE_BRIDGE` is not set, tracked in #98.

## Re-run after mutable integer local slots (2026-12-29, 3 runs, median)

No performance improvement or regression is claimed. This run verifies parity after the mutable integer and boolean local slots change (#167). `fib.py` stays on the native compiled path and reports parity ok. The wall times are within run-to-run variance of the 2026-12-08 run.

### Machine and toolchain

| Item | Value |
| --- | --- |
| Date | 2026-12-29 |
| CPU | AMD Ryzen 5 4500U with Radeon Graphics |
| Logical CPUs | 6 |
| System | Linux 7.0.0-56-generic x86_64 |
| Rust | rustc 1.100.0, cargo 1.100.0 |
| C compiler | clang version 21.0.0 (swiftlang llvm-project fb5f84d9) |
| Python | Python 3.14.4 |
| Pinning | `taskset -c 0` |

### Results

| Workload | Cold compile wall | Cache hit wall | Rune/fallback wall | CPython wall | `rustc -O` wall | Bridge | Parity |
| --- | --- | --- | --- | --- | --- | --- | --- |
| fib.py | 0.14 s | 0.08 s | 22.60 s | 1.43 s | 0.03 s | n/a | ok |
| plain.py | n/a | n/a | 0.00 s | 0.01 s | n/a | n/a | ok |
| http-loopback.py | n/a | n/a | 0.08 s | 0.05 s | n/a | n/a | ok |
| stream-scan.py | n/a | n/a | 0.73 s | 0.64 s | n/a | n/a | ok |

Command: `TMPDIR=$PWD/tmp/tmpdir ./benchmarks/run.sh`. The `fib.py` `Rune/fallback wall` column is `fallback wall`. `plain.py`, `http-loopback.py` and `stream-scan.py` run on the interpreter fallback because they are outside the compiled subset; `print` with a string argument is one such form, tracked separately from #167. Bridge is `n/a` because `RUNE_BRIDGE` is not set, tracked in #98.

## Parity

The script compares stdout from the native binary and CPython for each workload. For fib, it also compares the interpreter fallback. The 2026-12-03 run reported parity ok for all four workloads.

The parity harness in `tests/parity_harness.rs` compares stdout, normalized stderr and exit status byte for byte across four workloads: `examples/fib.py`, plain Python without annotations, an HTTP loopback response and a large streaming scan. The bridge path is optional through `RUNE_BRIDGE` until #98 lands.

## Resource budgets (#121)

The runtime resource budgets are not implemented yet. The script reports them as `n/a` until #121 lands:

- cpu_workers: n/a
- suspended_task_memory: n/a
- queue_depth: n/a
- gpu_context_creation_delay: n/a
- gpu_memory_headroom: n/a

## Reading the numbers

On this machine, a cache hit for `fib(35)` completes in 0.06 s wall time and CPython needs 1.38 s. The cache hit includes the runtime version probe that keys the cache. The interpreter fallback is a correctness baseline, not a performance path: it needs 28.31 s. A cold start pays compilation and linking before the same run.

`plain.py` now compiles natively and runs in 0.01 s wall time on this measurement (10 ms resolution), against 0.01 s for CPython. `http-loopback.py` and `stream-scan.py` still fall back to CPython in the current subset, so their rune and CPython times are the same in this run.

[Yidika](https://github.com/yidika-lab/yidika) publishes `fib(35)` at 0.034 s with LLVM ahead of time compilation on a Ryzen 5 4500U, against 0.036 s for `rustc -O`. Those figures come from the Yidika project and are quoted as attribution, not reproduced here. rune reports its own numbers with its own command and workload.

## Re-run after hardware profiling and stack-slot codegen (2026-12-25)

Machine: AMD Ryzen 5 4500U with Radeon Graphics, 6 logical CPUs, 6784 MB RAM, Linux x86_64, clang 21.1.8, CPython 3.14.10. Every timed command was pinned with `taskset -c 0`; `/usr/bin/time` has 10 ms resolution.

Commands:

```bash
python3 scripts/verify.py
python3 scripts/compat.py
python3 scripts/compat.py --fallback
./benchmarks/run.sh
./target/debug/rune --emit-ir examples/fib.py > fib.ll
clang -O2 -Wno-override-module -o fib-o2 fib.ll
clang -O3 -march=native -Wno-override-module -o fib-native fib.ll
```

| Workload | Before (-O2, median of 3) | Hardware-selected (-O3 -march=native, median of 3) | CPython 3.14.10 | Parity |
| --- | --- | --- | --- | --- |
| fib(35) | 0.05 s | 0.05 s | 1.32 s | ok |
| fib.py fallback | 22.83 s | n/a | 1.41 s | ok |
| plain.py | 0.00 s | n/a | 0.01 s | ok |
| http-loopback.py | 0.08 s | n/a | 0.05 s | ok |
| stream-scan.py | 0.74 s | n/a | 0.63 s | ok |

Detected profile from `rune build examples/fib.py`: `hardware: cpus=6 ram_mb=6784 simd=avx2 flags=-O3 -march=native`. The fib(35) difference between `-O2` and the hardware-selected flags is below timer resolution, so no speed improvement is claimed. Compatibility gate: 13/13 selected CPython `Lib/test` modules match on both default and `--fallback` after the bridge PYTHONPATH fix.

## Interleaved comparison against rustc -O (2027-01-02)

Median-of-3 wall times on this shared machine vary by roughly 30 percent
between sessions (the same rustc binary measured 34 ms, then 47 ms), so
this run interleaves the binaries round-robin on one pinned core and
reports the minimum alongside the median. Workload: fib(35) from
examples/fib.py, whose compiled form is a naive two-call recursion.

| Binary | Median (21 runs) | Min (21 runs) |
| --- | --- | --- |
| rune IR compiled by clang -O3 -march=native | 51.7 ms | 49.7 ms |
| same IR at -O1, -O2, -Os | 51.9-52.3 ms | 50.0-50.6 ms |
| benchmarks/fib.rs with rustc -O | 31.1 ms | 29.3 ms |

Two candidate causes were tested and ruled out:

- Overflow checks: recompiling the same IR with every checked operation
  replaced by a plain add/sub/mul measured 45.5 ms against 45.9 ms with
  checks in the same session, which is inside the noise. The checks are
  not the gap.
- Opt level: no clang level from -O1 to -Os closes it.

The rest is in the disassembly. rustc -O rewrites the recursion into a
loop with an accumulator: one recursive call per level plus a Fibonacci
summation identity. Clang keeps the naive two-call form at every opt
level, and so does rune, whose generated fib is already the tight
two-call shape (compare at 50 ms against a hand-written C fib at
43-52 ms in the same conditions). Closing the remaining distance to
rustc on this workload needs that loop transform, not cheaper checks.

Startup was the larger gap on short programs and is fixed separately:
the Linux run path recompiled the cached IR with clang on every
invocation (89.1 ms warm for a one-line script, debug binaries). It now
caches the compiled binary next to the IR and still executes it from a
memfd copy (5.7 ms warm, same machine and binaries).

## What is not measured yet

- function level incremental rebuild, tracked in issue #17
- memory use and binary size
- the template syntax and neutral IR, tracked in issues #1 and #3
- watch mode, packaging and server runtime
- resource budget thresholds from #121, measured before publication
