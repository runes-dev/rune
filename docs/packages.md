# How do I manage packages with rune?

`rune add`, `rune remove`, `rune sync` and `rune publish` delegate to uv with the same arguments. rune uses an installed `uv` binary and never installs or downloads a package by itself.

```bash
rune add requests
rune remove requests
rune sync
rune publish --dry-run
```

`RUNE_UV` overrides the uv binary, for example the uv of an activated `@rune` environment. uv output goes straight to stdout and stderr. rune exits non-zero when uv fails or cannot be started.

The commands use standard Python wheels and the `uv.lock` file of the project. Replacing uv behind the same command names comes later, after compatibility and speed budgets pass. See [Issue #7](https://github.com/runes-dev/rune/issues/7).

`rune search` and the `rune.lock` file have their own contracts and are not part of this slice.
