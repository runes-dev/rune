# Contributing to rune

Read [AGENTS.md](AGENTS.md) first. It is the contract for every change in this repository.

rune is in the design phase. The most useful contribution today is a precise issue with examples, not a large pull request.

## Before you write code

- Read the README and the issue for the change you want to make.
- For a syntax change, show the source, the neutral tree it lowers to and the diagnostics it should produce.
- For a performance claim, name the machine, the command and the workload.

## Working rules

- Keep plain Python valid. A change that breaks CPython execution of a plain `.py` file needs an explicit decision first.
- Write the test before the implementation.
- One behavior per change, with the test that proves it.
- Keep functions short and give each module one responsibility.
- All code and comments are in English.
- No emoji in code, logs, docs or commit messages.

## Checks

When the Python package lands, run these before opening a pull request:

```bash
rune format --check
rune check
rune test
```

While the repository has no code, run the checks described in the issue you are addressing and state the exact command in the pull request.

## Pull requests

- One unit of work per pull request.
- Describe the behavior, the test and the command you ran.
- Link the issue on its own line with `Closes #N`, `Fixes #N` or `Resolves #N`.
- Do not add AI tool attribution in commits or descriptions.

## Questions

Use [Discussions](https://github.com/runes-dev/rune/discussions). Security issues go to [SECURITY.md](SECURITY.md), never to a public issue.
