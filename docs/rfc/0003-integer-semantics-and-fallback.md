# RFC-0003: Integer semantics and the role of the fallback

Status: draft. Needs an owner decision before it becomes an ADR.

## Question

What does an `int` mean on the compiled, Rust fallback and CPython paths, and how should overflow preserve parity?

## Why this blocks other work

The README promises the same observable result on the compiled path and on the fallback, and a plain `.py` file that still runs under CPython. Several integer overflow paths break that promise today.

- CPython integers are unbounded. The compiled path uses LLVM `i64`, and `src/codegen.rs` emits unchecked `add` and `sub`. The Rust interpreter in `src/interp.rs` also uses `i64`. Overflow in explicit arithmetic can therefore wrap or fail instead of matching CPython.
- Integer-literal lexing is separate from checked arithmetic on values already read. `src/lexer.rs::push_int` now uses `checked_mul` / `checked_add`. A literal outside `i64` rejects native lexing and reaches CPython through the existing fallback; it no longer silently wraps. Literals inside `i64` still feed unchecked native arithmetic.
- `sum` in `src/codegen.rs` accumulates with unchecked `add`. Whether it belongs in the first overflow change must be decided explicitly.

The fallback routing is already distinct. `--fallback` runs the Rust interpreter for the supported subset. `--cpython` runs CPython. Source outside the supported subset and native build failures run CPython. RFC-0002 tracks running that CPython fallback in process. Source outside the supported subset still works on CPython without needing integer overflow checks in rune's native subset.

### Measurements

Measured on Linux x86_64 with CPython `python3 3.14.4`, rune commit `c84ac41`, and no local source changes, on 2026-12-07.

This source:

```python
print(9223372036854775807 + 1)
```

prints `9223372036854775808` with `python3`. It prints `-9223372036854775808` with `target/release/rune overflow.py --no-cache`, `target/release/rune overflow.py --fallback` in a release build, and on stdout with `target/release/rune overflow.py --cpython`. `i64::MAX` is `9223372036854775807`.

A CPython-only check confirms that unbounded integers are not an artifact of the test:

```bash
python3 -c "a,b=0,1
for _ in range(100): a,b=b,a+b
print(a)"
```

prints `354224848179261915075`, which is larger than `i64::MAX`. That source uses constructs outside rune's compiled subset, so it does not measure native `i64` overflow in rune.

A separate regression check uses:

```python
print(9223372036854775808)
```

CPython prints `9223372036854775808`. Rune rejects native lexing and reaches CPython. `test_int_literal_overflow_matches_cpython` checks compiled routing and `test_int_literal_overflow_matches_cpython_fallback` checks `--fallback`. Before checked integer-literal lexing, rune printed `-9223372036854775808`. This checks integer-literal accumulation, not overflow from `i64::MAX + 1`.

## Part 1: integer semantics

Options.

1. Wrap at 64 bits. Fast, simplest IR, and silently wrong against CPython. Breaks rule 4 of the README. This is the current behavior; reject it.
2. Trap on overflow with `llvm.sadd.with.overflow` and friends, then abort with a clear error. Still fast, never silently wrong, but a program that CPython accepts fails.
3. Trap on overflow and re-run the whole program on CPython. Correct, keeps rule 1 and rule 4, costs one failed native run. Only safe if the program has had no side effects before the trap, so output must be buffered or the program must be pure up to that point.
4. Promote to a big integer on overflow (small int fast path, heap big int slow path). Correct and in-process, but needs a runtime library and a value representation.

Recommendation: option 2 now, option 3 or 4 later.

- Option 2 is a small change (overflow intrinsics plus a trap block) and turns a silent wrong answer into a loud one. It is the smallest step that keeps the parity rule honest.
- Option 4 is the real answer for a Python compiler, but it is a runtime design, not a patch. It should have its own RFC once lists, strings and loops compile.
- Option 1 is rejected because it violates rule 4.

The interpreter in `src/interp.rs` must follow the same rule: use `checked_add`, `checked_sub` and report the same error, so the two paths still agree. The current `fallback()` in `src/cli.rs` re-runs CPython when `Interpreter::run` returns `Err`. There are two `Err(_)` re-runs: one for parse failure and one for interpreter failure. A documented overflow error must not be swallowed by either infrastructure fallback.

If checked arithmetic returns `Err`, `fallback()` must be changed as part of the implementation. Use a distinct integer-overflow error kind, or another check that runs before the current `Err(_)` arm. Re-run CPython for parse failure or source outside the compiled subset, but return `rune: integer overflow` with the same failure exit code as the compiled path for integer overflow; do not call `run_with_cpython`. `test_add_overflow_aborts_fallback` must verify that CPython was not invoked, not merely inspect output, because CPython would print the correct unbounded result.

Scope for option 2: checked explicit `+` and `-`, checked fallback arithmetic, and separate decisions for `sum`, integer operations already inside `i64`, and big integers. Integer-literal lexing rejects literals outside `i64` and uses CPython; it does not make literals inside `i64` big integers. Simply adding `checked_add` / `checked_sub` does not cover those other paths.

## Part 2: what the fallback is

RFC-0002 covers CPython routing and in-process execution. Current routing has three distinct paths.

- `--fallback` runs the Rust interpreter for the supported subset. It is a parity reference for work rune can compile, not a replacement for CPython.
- `--cpython` runs CPython directly.
- Source outside the compiled subset and native build failures run CPython. Releases resolve the shipped runtime; source builds can use a host runtime.

Keep those names and jobs. Do not route integer overflow into CPython unless option 3 above is explicitly selected; silently re-running a failed native run is not equivalent to reporting a documented overflow error.

- Parity tests compare the compiled binary, the Rust interpreter and CPython on the same file. CPython is the oracle. A test passes only if all three agree, or if the compiled path reports a documented error.
- The Rust interpreter stops growing features of its own. It only grows when the compiler does.

## Lowering sketch for option 2

```text
%r = call { i64, i1 } @llvm.sadd.with.overflow.i64(i64 %a, i64 %b)
%v = extractvalue { i64, i1 } %r, 0
%o = extractvalue { i64, i1 } %r, 1
br i1 %o, label %overflow, label %ok
```

The `overflow` block prints `rune: integer overflow` to stderr and exits with a failure code. The interpreter returns the same message through its `Result`.

## Test plan

One behavior per test, named `test_<thing>_<scenario>`.

- `test_add_overflow_aborts_compiled`: `print(9223372036854775807 + 1)` exits with failure and the message above.
- `test_add_overflow_aborts_fallback`: the same source on the Rust interpreter gives the same message and exit code, not a CPython re-run.
- `test_sub_overflow_aborts_compiled` and `test_sub_overflow_aborts_fallback`.
- `test_fib_35_matches_cpython`: ordinary recursive Fibonacci below overflow prints what CPython prints; keep this separate from overflow tests. Do not use recursive `fib(100)` as a bounded overflow test because it requires exponential runtime.
- `test_int_literal_overflow_matches_cpython`: `print(9223372036854775808)` prints what CPython prints instead of `-9223372036854775808`. Literal rejection uses CPython; big-integer native support would need a separate implementation. `test_int_literal_overflow_matches_cpython_fallback` checks `--fallback`.
- `test_unsupported_source_runs_on_cpython`: a file with a `for` loop prints what CPython prints.
- The parity harness in `tests/parity_harness.rs` already compares native output with CPython. Add a Rust `--fallback` column for sources inside the compiled subset, and keep unsupported source on the CPython path.

## Consequences if accepted

- The README sentence "same output" becomes "same output, or the documented overflow error".
- The README fallback sentence names CPython as the fallback for unsupported source and native build failures, and the Rust interpreter as the parity reference.
- If option 2 is accepted for explicit arithmetic, emitted `+` and `-` operations use overflow intrinsics; `checked_add` / `checked_sub` covers the Rust interpreter. The current `fallback()` `Err(_)` re-runs must distinguish integer overflow from parse or unsupported-source re-runs.
- Integer-literal lexing rejects literals outside `i64` and uses CPython; `sum`, other integer operations, and overflow inside `i64` need explicit scope and are not covered merely by checking explicit `+` and `-`.
- A later RFC covers big integers.

## Open questions for the owner

- Is option 2 acceptable as a first step, or should rune wait for option 4 before claiming parity?
- Which integer operations need overflow checks first: explicit `+`, explicit `-`, `sum`, internal list loops, or all of them?
