# 💃 conga

**Puts your declarations in line:** public before private, callers above their helpers.

Works on Python, Go, JavaScript, TypeScript and Rust. It checks, and it fixes.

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

## Install

Each [release](https://github.com/joesitton/conga/releases) has binaries for Linux and macOS, on
x86_64 and ARM. Pick your target, such as `aarch64-apple-darwin`, `x86_64-apple-darwin`,
`aarch64-unknown-linux-musl` or `x86_64-unknown-linux-musl`, and unpack it into a directory on
your `PATH`:

```sh
mkdir -p ~/.local/bin
curl -fsSL https://github.com/joesitton/conga/releases/latest/download/conga-aarch64-apple-darwin.tar.gz | tar -xz -C ~/.local/bin conga
```

Or let a tool pick it:

```sh
mise use -g github:joesitton/conga
cargo binstall --git https://github.com/joesitton/conga conga-cli
```

The macOS binaries are not signed by Apple, so macOS may block one you download in a browser.

To build it yourself, you need [Rust](https://rustup.rs) 1.100 or later and a C compiler:

```sh
cargo install --locked --git https://github.com/joesitton/conga
```

## Use

```sh
conga src           # report what is out of order
conga --diff src    # preview the fix
conga --fix src     # reorder files in place
```

Add `--format json` for machine-readable findings. `reason` says why a file can't be
fixed; `line` is `null` when the whole file is the problem.

Exit codes: 0 when nothing is left to do, 1 for findings, files that can't be fixed
or changes that `--diff` shows, and 2 for a wrong option, path or configuration.

To check only the files in each commit, call it from a git hook. With
[lefthook](https://lefthook.dev), in `lefthook.yml`:

```yaml
pre-commit:
  jobs:
    - name: declaration order
      glob: "*.{py,go,js,jsx,mjs,cjs,ts,mts,cts,tsx,rs}"
      run: conga {staged_files}
```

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
make setup      # install the git hooks (needs uv)
make lint test  # run every check
```

Some tests also run `node`, `python3` or `golangci-lint`, and check less without them.

Start pull request titles with a type, such as `feat: ` or `fix: `, and squash-merge them.
Release Please turns those titles into a release pull request with the next version and the
changelog. Merging that one publishes the release.

If a release build fails, use "Re-run failed jobs", not "Re-run all jobs": a full rerun does not
find the release again and leaves it a draft. To recover from that, delete the draft, put the
`autorelease: pending` label back on the release pull request, and rerun the workflow.

## License

[MIT](LICENSE)
