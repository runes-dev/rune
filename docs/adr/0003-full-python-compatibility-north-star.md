# ADR-0003: Full Python compatibility as the north star, CPython as a transitional auxiliary

Status: accepted, 2026-12-31. Tracked by [issue #150](https://github.com/runes-dev/rune/issues/150) (staged plan), [issue #154](https://github.com/runes-dev/rune/issues/154) (test-suite gate) and [issue #155](https://github.com/runes-dev/rune/issues/155) (extension modules).

## Context

ADR-0002 positioned the in-process CPython bridge as the compatibility floor and left replacing the shipped runtime as a numeric gate (#154 pass rate, #155 package compatibility), "not a premise". Issue #6's north star stated that "a Rust rewrite of CPython is not a prerequisite" and that "a full rewrite is a separate program".

The owner reaffirmed the direction on 2026-12-31: rune aims to be a complete, 100 percent standard-Python compatible implementation. rune is a native compiler plus a whole toolchain in one binary (run, test, format, add, build, watch and serve), the bun position applied to Python, with Rust speed and managed memory. The destination: rune itself compiles and runs every Python program, including PyPI packages and existing frameworks, without CPython. The embedded CPython exists only as a transitional aid (toolchain runtime and fallback) while the native path grows, and it is removed once the native path covers it, or earlier wherever it conflicts with that direction.

Measured gap on 2026-12-31, Linux x86_64, debug build: a 44-case construct battery through `rune --emit-ir` compiles about half natively (arithmetic, f-strings, lists, sets, tuples and unpacking, basic classes, try/finally, walrus, lambdas, float arithmetic, 2**100), while comprehensions, non-int dict keys, most string methods, `*args`/`**kwargs`, inheritance, `except` binding, `with`, generators, decorators, match, async, the iteration protocol, `enumerate`/`zip`, `sorted`, `isinstance` and stdlib imports (served by the bridge) decline to the fallback. Issue #150 measures 21 of 168 differential-probe programs compiling natively. `print` of a float declines until the float rendering lands (#150 stage 2 work, tracked under #175).

## Decision

1. The north star is a complete, 100 percent standard-Python compatible native implementation: rune compiles and runs every Python program, including PyPI packages and existing frameworks, on its own.
2. CPython (the shipped runtime, the in-process bridge and the fallback) is a transitional auxiliary, not the semantic foundation. It stays in place to keep the toolchain useful while the native path grows, and it is removed when the native path covers it. The removal is gated by the #154 CPython test-suite pass rate and the #155 extension compatibility, never by date or premise alone.
3. The path is the staged plan of #150, in dependency order: (1) native object model runtime, (2) native containers, strings, classes, instances, imports and modules, (3) native generators, coroutines and async, (4) arbitrary precision integers, (5) dunder dispatch, descriptors and monkeypatching, (6) dynamic escape hatches. Each stage lands as its own issue with tests.
4. Until the gates pass, the interpreter and CPython remain the parity oracle: compiled and fallback paths return the same observable result, proved by parity tests. The parity contract of ADR-0001 does not change.
5. This ADR supersedes the "not a prerequisite" and "separate program" lines of issue #6, and clarifies ADR-0002: the bridge stays the compatibility floor for now, but the destination and its gates are explicit.

## Evidence

- Owner direction stated 2026-12-31: full reimplementation, CPython auxiliary, removal when it conflicts; rune as the bun position for Python with PyPI and framework compatibility.
- 44-case construct battery, 2026-12-31, `rune --emit-ir` classification (script kept under tmp/gap-probe): about half the constructs compile natively; the declined list above is the working gap.
- Issue #150 differential probe: 21 of 168 ordinary programs compile to LLVM IR today.
- Issue #155: C extensions (`zlib`, `ctypes`, `cmath`, `_json`, `array`, `socket`, `select`) run only through the bridge; the native binary has no import machinery.

## Consequences

- Every native feature is measured two ways: the differential-probe native share (must rise at every stage) and the CPython test-suite gate.
- PyPI and framework compatibility is part of the destination: pure-Python packages need the full language; C-extension packages need the #155 extension strategy.
- Removing the shipped runtime is a future release gated on #154 and #155; until then the README keeps describing the fallback as current behavior.
- Stage issues carry the work; this ADR carries the destination so the staged plan is not read as the final architecture.

## Alternatives considered

- Keep CPython as the permanent semantic foundation (issue #6's original line): rejected by the owner: the destination is rune running everything on its own.
- Remove CPython immediately: rejected, the native path covers a small subset today, so immediate removal would break every declined program. Coverage first, removal gated.
