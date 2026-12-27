# AGENTS.md - rune

## Scope

rune is a standalone Python compiler and runtime written in Rust. `rune main.py` checks the source, compiles the supported subset ahead of time through LLVM, caches the native binary and runs it. It is inspired by Yidika and its `yidi` command, but it is not a new language, not a fork of Nexy and not a fork of CPython. A plain `.py` file stays valid Python and still runs under CPython. The JSX-like element syntax is an optional UI layer.

## Sources of truth

| File | Role |
| --- | --- |
| `README.md` | Public pitch and command surface |
| `docs/README.md` | Documentation index and update rules |
| `docs/adr/` | Accepted decisions, immutable once recorded |
| `docs/rfc/` | Proposals with examples and a test plan |
| Issues | Tracked work, one behavior per issue |

When two documents disagree, the accepted ADR wins, then the RFC that produced it, then the README. Fix the source of truth before continuing work.

## One rule that matters: compiled and fallback parity

Every language feature must produce the same observable result on the compiled path and on the interpreter fallback. They are separate implementations of the same semantics, and only tests enforce that. A feature without a parity test is not done.

## Order of work

1. Read the issue, the README and the primary documentation of every tool involved. Check versions and advisories with commands, not from memory. Record what you checked and the date.
2. Verify the research with a command that answers the question. A claim without a command is not a fact.
3. Write the failing test. One behavior, one assertion, named `test_<thing>_<scenario>`.
4. Write the least code that passes.
5. Refactor while the tests stay green.
6. Run every gate and quote what it printed. A gate that was not run does not exist.
7. Open one pull request per issue, with the gate output in the description.

## Design rules

- KISS: the simplest design that passes the tests wins. No speculative abstraction.
- TDD: the test comes first. Refactoring never changes behavior.
- SOLID: one responsibility per module, depend on traits at module boundaries, inject collaborators.
- A function does one thing and stays under 20 lines. A type has one intent.
- No duplicated tables or lists. There is one source of truth for syntax, builtins and targets.
- Research before building. State what was checked and why the chosen approach wins.

## Measurement

A speed or memory claim needs a before and after table, the machine, the exact command and the workload. Compare against CPython, `rustc -O` and Yidika. Run the benchmark gate on a pinned core. Publish the numbers with the change.

## Writing and characters

Code, comments, identifiers, docs, issues, pull requests and commits are in English. Use only characters typed on an English or French keyboard. No emoji, no smart punctuation, no decorative symbols. Lists use `-`, not symbols.

No AI tool or agent is an author, co-author or committer. No `Co-authored-by` trailer for an assistant, no generated footer. Attribution belongs in the Inspiration section of the README, not in commit metadata.

## Branches and commits

`develop` is the integration branch and `main` is the release branch. Work happens on one branch per unit of work: start it from an up to date `develop`, name it `feature/*`, `fix/*`, `docs/*`, `perf/*` or `refactor/*` after the issue, and land it by a pull request from that branch into `develop`. Never commit directly to `develop` or `main`, and never open a work pull request against `main`. Watch the pull request checks after opening it (`gh pr checks --watch`), and fix failures and review comments on the same branch. Merge only when every check is green, then delete the work branch. A new release is cut by one pull request from `develop` into `main`; get every check green on that pull request before merging it, and tag the release from `main`. Commits use Conventional Commits and carry one unit of work. A pull request links its issue on its own line with `Closes #N`, `Fixes #N` or `Resolves #N`.

## Gates

Run `python3 scripts/verify.py` before a pull request. It runs `cargo fmt --check`, `cargo test`, `cargo build --release`, the release tests with `python3 -m unittest discover -s tests/release`, a character check and an attribution check. Documentation changes must update `docs/README.md` when a page is added. Every claim must point to an issue or a published measurement.

Enable the repository hooks with `git config core.hooksPath .githooks`. The pre-commit hook runs `cargo fmt` and restages formatted Rust files. The pre-push hook runs `python3 scripts/verify.py` before code is sent online. Pull requests also run an autofix workflow that applies `cargo fmt` when needed.

`./benchmarks/run.sh` runs the timed slice and the compiled versus fallback parity check. Run it when compiler or cache code changes, and publish its numbers with the machine in `benchmarks/README.md`.

The build system has one entry per responsibility: `python3 -m scripts.release.build` compiles one target, `python3 -m scripts.release.package` creates one archive and its checksum, `python3 -m scripts.release.collect` gathers checksums, `python3 -m scripts.generate_packaging` writes package manager manifests, `python3 -m scripts.release.validate_manifests` checks them, `python3 -m scripts.release.debian` builds the Debian package, and `python3 scripts/verify.py` runs every gate. The release workflow only calls those scripts. Do not put build logic in YAML.

Every added line in `src/` and `scripts/` must run in a test, and every branch it opens must be taken. A shell installer is tested with a stub `curl` and local fixtures, never against the network.
