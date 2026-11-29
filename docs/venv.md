# How do I use the @rune environment?

`rune venv` creates a project local Python virtual environment named `@rune` at the project root. `rune activate` finds the nearest `@rune` and prints the commands that put it in the current shell. A subprocess cannot change its parent shell, so the output must be evaluated by the caller.

## Create

From the project root:

```bash
rune venv
```

The command runs `python3 -m venv @rune`, or `python -m venv @rune` on Windows. If Python cannot bootstrap pip because `ensurepip` is missing, rune prints a warning and retries with `--without-pip`. The environment still works for running Python code.

Add `@rune/` to `.gitignore`. The environment is local state, not source.

## Activate

From the project root or any child directory:

```bash
eval "$(rune activate)"
```

For zsh the command is the same. For fish:

```fish
rune activate --shell fish | source
```

For PowerShell:

```powershell
rune activate --shell powershell | Invoke-Expression
```

The generated commands set `VIRTUAL_ENV`, prepend the environment `bin` directory, or `Scripts` on Windows, to `PATH`, and unset `PYTHONHOME`. Paths with spaces are quoted.

Supported shell names are `bash`, `sh`, `zsh`, `fish`, `powershell` and `pwsh`. The default is `bash`.

## Why activation prints commands

`rune activate` runs as a child process. A child process cannot change the environment of the shell that started it. Printing shell commands is the portable solution, and it makes the effect visible before execution.

## Checks

The Rust unit suite checks target paths, parent directory lookup, shell names and each generated script. An integration test runs `rune venv` in a temporary project and asserts that `@rune/pyvenv.cfg` is created. Another integration test runs `rune activate` and asserts that the output contains `VIRTUAL_ENV=`.
