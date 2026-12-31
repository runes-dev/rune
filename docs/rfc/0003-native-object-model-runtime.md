# RFC-0003: Native object model runtime (stage 1 of #150)

Status: draft. Tracked by [issue #264](https://github.com/runes-dev/rune/issues/264), part of [issue #150](https://github.com/runes-dev/rune/issues/150). Destination recorded in [ADR-0003](../adr/0003-full-python-compatibility-north-star.md).

## Question

What runtime object model lets rune compile and run Python values natively, with memory management and Python-compatible exceptions and tracebacks, so the CPython fallback can be removed once coverage is complete?

## Context (measured 2026-12-31, Linux x86_64, debug build)

- The native path lowers a compile-time tagged enum (`CgValue`: Int, Bool, Float, Str/StrPtr, IntList, Dict, ListPtr, Fn, Instance, None) directly to LLVM IR (`src/codegen.rs`). There is no runtime object header and no uniform value representation.
- Memory: `src/codegen.rs` emits 16 `@malloc` call sites and 0 `free()` call sites (counted by `grep`). Allocations live until process exit.
- Exceptions: codegen keeps one `exc_slot` (an `i64` alloca per function) and a `raise` path that stores into it; there are no exception objects and no traceback objects. The tree-walker fallback (`src/interp.rs`, ~6193 lines) carries Python-like values but is not the native runtime.
- Parity today is enforced by running the same source through the native path and through CPython (or the interpreter fallback) and comparing observable output (ADR-0001 rule 4).
- The gap probe (`rune --emit-ir`, 44 constructs) compiles about half natively; comprehensions, non-int dicts, most string methods, *args/**kwargs, inheritance, except binding, with, generators/decorators/match/async, the iteration protocol and stdlib imports decline (#150 measures 21/168 differential-probe programs native).

This means stage 1 cannot be "bolt GC onto CgValue". It must introduce a runtime value/object representation that later stages (containers/strings/classes/imports, then generators/async, dunders, escape hatches) reuse.

## Proposal

### 1. Value representation

Use a uniform runtime value `RValue` carried across native code as a single machine word:

- Immediate (no heap): small int (tagged pointer / boxed i63), bool, None, and a sentinel for "uninitialized". Immediates need no allocation and no refcount traffic.
- Heap object pointer: a pointer to a heap object with a common header.

Heap object header (first fields of every object):

- `refcount: usize` (saturating on overflow; debug builds assert on underflow).
- `kind: u8` (or enum id) selecting the payload layout: str, bytes, list, tuple, dict, set, function, class, instance, module, cell, exception, traceback, frame-descr, bigint, float-box (if floats are not immediate), iterator/generator later.
- `flags: u8` for GC bookkeeping (mark bit, "tracked"/may-contain-refs).
- `payload...` kind-specific fields (length/capacity/data pointers for containers; ob_type pointer for instances; args/traceback for exceptions).

The codegen lowers expressions to operations that produce/consume `RValue` (or unboxed i64/double on proven-fast paths) and calls into the runtime for operations that need objects (allocation, attribute/subscript dispatch, truthiness, string/compare, iteration).

### 2. Memory management

Primary: **automatic reference counting** with a **cycle collector** (CPython model), chosen for these reasons:

- Deterministic, prompt destruction matches Python semantics that real code relies on today (`__del__`, file/lock scope via refcount drop, RAII-like resource patterns). This preserves parity with CPython-visible behavior for the supported subset.
- Predictable RSS and no stop-the-world pauses; fits rune's "managed memory, better than ever" goal when paired with unboxed immediates.
- The runtime already targets CPython-compatible semantics (#150/#154); refcounting is the smallest semantic delta from CPython's object lifetime.

Cycle collector: track only container objects that can form cycles (list/dict/set/instance/class/module/frame). Use the standard CPython-style generational cycle detector (track on alloc when container, untrack on dealloc; periodically collect by subtracting internal refs and freeing unreachable cycles). The collector is opt-in per allocation (only tracked kinds) so pure scalar programs pay no scan cost.

Rules enforced in codegen/runtime boundary:

- Every runtime function that returns a new owned reference documents "new ref" / "borrowed ref" (naming convention: `_new` / `_borrow`).
- Codegen emits `incref`/`decref` at defined points (store/load into locals, container insert/get, call args/returns, exception capture). A later pass can elide provably redundant refcount ops (escape analysis / local unboxed scalars) but correctness comes first.
- `decref` on zero runs the kind destructor, which decrefs contained `RValue`s, then frees the object; destructor must not recurse unboundedly on deep structures (use an iterative release list).

Alternative considered and rejected for stage 1: tracing GC (mark-sweep). Lower implementation risk for cycles but changes destruction timing (breaks `__del__`/resource expectations) and makes parity with CPython behavior harder. It remains an option for a later mode only if measurements justify it, but the default semantic model is refcount + cycle collector.

### 3. Exceptions and tracebacks

Represent exceptions as heap objects (kind = exception) holding:

- `type_name` (and later the type object), `message` (string object), `args` tuple.
- `traceback` pointer to a traceback object: a linked list of frames (filename string, function name string, line, column). The traceback is built at raise time from the current frame stack.

Frame stack: maintain a lightweight runtime frame stack (push on function entry, pop on return) with filename/func/line updated at statement/line boundaries that codegen already tracks (source spans exist in the parser/AST). `raise` allocates the exception + captures the traceback; `except` matches by type name/kind; bare `raise` re-raises the current exception object from the `exc_slot` (now a `RValue`/ptr slot, not a bare i64).

Traceback rendering: format to match CPython's text form (`Traceback (most recent call last):`, `  File "<file>", line N, in <func>`, source line when available, `TypeName: message`) so parity tests can compare byte-for-byte. The renderer lives in the runtime and is used by both the native main wrapper and tests.

### 4. Codegen bridge (no parity break)

Migration is incremental and must keep parity green at every commit:

- Stage 1a: add `runtime/obj` module (Rust, linked into the native binary) exposing C ABI helpers (`rune_alloc`, `rune_incref`, `rune_decref`, `rune_make_*`, `rune_raise`, `rune_exc_match`, `rune_traceback_render`, `rune_print_value`). Add unit tests in Rust for alloc/refcount/drop and traceback formatting against fixed strings.
- Stage 1b: make the native main/print/exception paths use the runtime exception/traceback objects while keeping the existing `CgValue` lowering for scalars that already work (dual representation at the boundary). Bare `raise` and `try/except` lower to runtime calls.
- Stage 1c: move container/string values to heap objects behind `RValue` one kind at a time (str, list, dict, instance) with parity tests per kind; retire the corresponding raw-malloc lowering when the runtime path is proven.
- Stage 1d: delete the raw-malloc/no-free lowering and the i64-only `exc_slot` once all native-lowered kinds go through the runtime.

At no point does the compiler emit "wrong but fast" code; an unsupported construct still declines to the interpreter/CPython fallback (ADR-0001 / existing `try_emit_ir` behavior).

### 5. What this enables (stages 2-6)

- Stage 2 (containers/strings/classes/imports): uniform `RValue` + refcounted heap objects give real lists/dicts/strings/instances/modules.
- Stage 3 (generators/async): frame objects + heap-stored locals.
- Stage 4 (bignum): bigint heap kind.
- Stage 5 (dunders/descriptors): object model dispatch on `ob_type`.
- Stage 6 (eval/exec/introspection): frame/traceback objects already exist.

## Parity and measurement

- Parity: for every construct lowered through the new runtime, run compiled output vs CPython (and vs interpreter) and compare stdout/stderr/exit byte-for-byte (existing parity harness). Exception tests compare type + message + traceback structure.
- Memory: run a long-lived loop allocating strings/lists/instances under the native binary and assert RSS is bounded (no growth proportional to iterations) and that refcount drops to zero (debug counter / allocator stats). Add a leak test for cycles collected by the cycle detector.
- Performance: benchmark `fib`/allocation-heavy micro-benchmarks before/after; publish machine/command/median (benchmarks/README.md rules). Refcount fast path must keep integer/fib hot loop unboxed.
- Native share: differential probe count (#150) must not drop at any commit.

## Risks

- Refcount overhead on tight loops: mitigate by keeping unboxed i64/double/bool in registers (the current CgValue fast path) and boxing only at object boundaries; measure.
- Cycle collector pauses: mitigate by generational thresholds and by collecting only tracked container kinds.
- Traceback parity is fiddly (filenames, line numbers, `<module>` frames): lock with golden parity tests against CPython.
- ABI/linking: the runtime is Rust code linked into the produced binary (same as current helper symbols like `rune_file_open`); no CPython ABI.

## Open questions (to settle in implementation issues)

- Exact tagged-pointer layout (NaN-box vs low-bit tag) per target; start with a simple enum/boxed representation for correctness, then optimize.
- Whether to expose a `__del__` equivalent in stage 1 or defer to stage 5 (dunders).
- How much source text to retain for traceback line rendering in the native binary (embed line table; do not read source at runtime unless present).

## Evidence to collect before merging stage 1 code

- `cargo test` green (runtime unit tests + existing tests).
- `python3 scripts/verify.py` green.
- New parity tests: raise/except/bare-raise/traceback, and a refcount-leak stress case.
- Differential-probe native-share delta recorded in the PR.
