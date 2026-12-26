# 💃 conga

**Puts your declarations in line:** public before private, callers above their helpers.

It checks, and it fixes.

```diff
-def _load(path):
-    return path.read_text()
-
-
 def run(path):
     return _load(path)
+
+
+def _load(path):
+    return path.read_text()
```

## Why

Code order is usually an accident: a function sits wherever someone happened to add it.
conga makes the order mean something. What a file offers is at the top, and how it works
is below, in the order you'd need it.

This is a convention, like a formatter's. It won't make code faster or more correct, but
you know where to look in any file, and nobody has to think about it in review.

## Languages

| Language | Files | Public means | Types first | Call order | Setup last |
| --- | --- | --- | :---: | :---: | :---: |
| Python | `.py` | no leading `_` | ✅ | ✅ | ✅ |
| Go | `.go` | uppercase name | ✅ | ✅ | ✅ |
| JavaScript | `.js` `.jsx` `.mjs` `.cjs` | exported | ✅ | ✅ | |
| TypeScript | `.ts` `.tsx` `.mts` `.cts` | exported | ✅ | ✅ | |
| Rust | `.rs` | `pub`, `pub(crate)` | ✅ | ✅ | ✅ |

## Install

```sh
mise use -g github:joesitton/conga
cargo binstall --git https://github.com/joesitton/conga conga-cli
cargo install --locked --git https://github.com/joesitton/conga # from source
```

Or download a Linux or macOS binary from the [releases](https://github.com/joesitton/conga/releases).

## Use

```sh
conga src           # report what is out of order
conga --diff src    # preview the fix
conga --fix src     # reorder files in place
```

Add `--format json` for scripts. Exits 0 when all is in line, 1 when something is out of
order, and 2 on errors.

## What it does

- **Reads top-down.** Types first, then public code, then each private helper below its first caller.
- **Respects load order.** It tracks what runs at import time and keeps those dependencies in place.
- **Refuses when unsure.** If it can't track a file's names, it reports the file and leaves it alone.

The [full rules](docs/rules.md) cover each language and the known limits.

## Configure

Optional. Put a `conga.toml` in your project, or a `[tool.conga]` table in `pyproject.toml`:

```toml
exclude = ["gen/**"]

[python]
rules = ["kind", "visibility", "setup"] # leaves out "stepdown"
```

## Develop

You need Rust and [mise](https://mise.jdx.dev), which installs the other tools.

```sh
mise run setup  # install the git hooks
mise run lint && mise run typecheck && mise run test
```

[stan](https://github.com/joesitton/stan) generates the setup from `stan.toml`.

Start pull request titles with a type, such as `feat:` or `fix:`.

## License

[MIT](LICENSE)
