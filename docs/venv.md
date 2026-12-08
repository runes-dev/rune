# How do I use the @rune environment?

`rune venv` creates a project local Python virtual environment named `@rune` at the project root. `rune venv --active` prints the commands that put it in the current shell, and `rune venv --desactive` prints the commands that remove it. A subprocess cannot change its parent shell, so the output must be evaluated by the caller.

## Create

From the project root:

```bash
rune venv
```

The command runs `python3 -m venv @rune`, or `python -m venv @rune` on Windows. If Python cannot bootstrap pip because `ensurepip` is missing, rune prints a warning and retries with `--without-pip`. The environment still works for running Python code.

After creation, rune asks:

```text
Activate @rune now? [Y/n]
```

An empty line, a closed input, `y`, `yes`, `o` or `oui` prints the activation script described below. Answer `n` or `no` to skip it. The default is yes. Remember that printing the script is not the same as running it. To apply the commands, run `eval "$(rune venv --active)"` in the current shell. To activate later, use the same command. The script uses the shell named by `$SHELL`, or PowerShell on Windows.

Add `@rune/` to `.gitignore`. The environment is local state, not source.

`rune add` creates `@rune` when it does not exist and installs packages there. No activation is required: rune chooses `@rune` for its CPython fallback and Python subprocesses when `@rune` exists, unless `RUNE_PYTHON` explicitly selects another interpreter. Project local packages are third-party packages; Python standard library and rune itself do not need an `@rune` install. `rune add -g` is the separate explicit global form.

## Activate

From the project root or any child directory:

```bash
eval "$(rune venv --active)"
```

For zsh the command is the same. For fish:

```fish
rune venv --active --shell fish | source
```

For PowerShell:

```powershell
rune venv --active --shell powershell | Invoke-Expression
```

The generated commands set `VIRTUAL_ENV`, prepend the environment `bin` directory, or `Scripts` on Windows, to `PATH`, and unset `PYTHONHOME`. The directory name follows the host operating system, because that is where Python creates the environment. Paths with spaces and apostrophes are quoted for the target shell.

## Desactivate

Use the matching flag to leave the environment:

```bash
eval "$(rune venv --desactive)"
```

The script removes the environment entry from `PATH`, unsets `VIRTUAL_ENV` and unsets `PYTHONHOME`. On fish it removes the first `PATH` entry, which is the one activation prepended. Paths are matched from the generated script, so the environment directory is resolved before any command is printed.

The command `rune activate` was removed. It now fails with a message pointing to `rune venv --active`.

Supported shell names are `bash`, `sh`, `zsh`, `fish`, `powershell` and `pwsh`. The default is `bash`. The two flags are mutually exclusive.

## Why activation prints commands

`rune venv --active` runs as a child process. A child process cannot change the environment of the shell that started it. Printing shell commands is the portable solution, and it makes the effect visible before execution.

## Checks

The Rust unit suite checks target paths, parent directory lookup, shell names and each generated activation and deactivation script. Integration tests run `rune venv`, `rune venv --active` and `rune venv --desactive` in temporary projects, and assert that the removed `rune activate` command points to the new flag.
