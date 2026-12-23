# 💃 conga

**Puts your declarations in line:** public before private, callers above their helpers.

Works on Python, Go, JavaScript and TypeScript. It checks, and it fixes.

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

## Install

Needs Python 3.14 or later and [uv](https://docs.astral.sh/uv/).

```sh
uv tool install git+https://github.com/joesitton/conga
```

## Use

```sh
conga src           # report what is out of order
conga --diff src    # preview the fix
conga --fix src     # reorder files in place
```

Add `--format json` for machine-readable findings.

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

```sh
make bootstrap            # install the locked environment
make lint typecheck test  # run every check
```

## License

[MIT](LICENSE)
