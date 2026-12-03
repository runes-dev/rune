# How do I run project scripts with rune?

Declare named shell scripts under `[tool.rune.scripts]` in `pyproject.toml`, then run one with `rune task <name>` or with its bare name.

```toml
[project]
name = "demo"

[tool.rune.scripts]
dev = "rune serve app.py --watch"
start = "rune serve app.py"
lint = "rune check --strict src"
```

```bash
rune task dev
rune dev
rune start
rune task lint -- --fix
```

`rune task` with no name lists the scripts of the project, one `name: command` line each, in alphabetical order.

## Resolution order

A bare `rune <name>` looks for, in this order:

1. a native command such as `add`, `sync`, `build` or `serve`;
2. an existing file or directory named `<name>`, run as Python;
3. a script in `[tool.rune.scripts]`.

A native command always wins, so a script named `add` never replaces `rune add`. Use the explicit form to run it: `rune task add`. A script named like an existing file also needs `rune task`.

The shorthand accepts no flag and no extra argument. Use `rune task <name>` for both.

## Arguments

Arguments after the script name are appended to the shell command, quoted for the shell:

```bash
rune task lint src tests
rune task dev --port 3000
```

`--` is accepted as an optional separator and is not forwarded.

## Hooks

A script `<name>` may declare `pre<name>` and `post<name>` hooks in the same table:

```toml
[tool.rune.scripts]
predeploy = "rune check --strict src"
deploy = "rune build app.py"
postdeploy = "echo deployed"
```

The order is `pre<name>`, `<name>`, `post<name>`. Only the main script receives the arguments. When a step exits non zero, the following steps do not run and rune exits with that code.

## Execution

Scripts run from the project root, the directory that holds `pyproject.toml`, even when the command starts in a subdirectory. rune finds the manifest by walking up from the current directory.

On Linux and macOS the command runs through `/bin/sh -c`. On Windows it runs through `cmd /C`. Scripts can call rune, uv, a compiler or any program on `PATH`. Standard input, output and error are inherited, so interactive tools keep working.

`rune dev` is therefore not a built in development mode. It runs the `dev` script of the project. This differs from `rune sync --dev`, which installs the Python development dependency group through uv; see [the package page](packages.md).
