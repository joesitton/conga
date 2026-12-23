# module-layout

Checks and fixes declaration order in Python and Go files.

```sh
module-layout PATH...            # report findings
module-layout --diff PATH...     # print the fix as a diff
module-layout --fix PATH...      # reorder files in place
module-layout --format json ...  # machine-readable findings
```

## Rules

| Rule | Order |
| --- | --- |
| `kind` | Types before functions. In Go, also `type` → `const` → `var` → `func`; that part is fix-only because golangci-lint's `decorder` reports it. |
| `visibility` | Public definitions and methods before private helpers. |
| `setup` | Python module-level setup after private helpers, and Go `init`, move to the end of the file. |
| `constructor` | Go constructors move above the first method of the type they build. Fix-only, because golangci-lint's `funcorder` reports it; a constructor is an exported function named `new…` or `must…` (any case, longer than the prefix) whose first result is a non-generic type declared in the same file, or a pointer to one, as `funcorder` v0.6.0 defines it. |
| `stepdown` | Private helpers (and private methods within a class or receiver type) follow call order: each sits right after the first caller that reaches it, depth-first, so the file reads top-down. Callers are visited in the order the other rules leave them, and a Python definition's decorators count as part of it; helpers nothing calls keep their order at the end. Needs `visibility`. |

All rules are on by default. Import-time dependencies win over `stepdown`.

## Safe reordering

Moves never break what runs at import time. For Python, module-layout tracks the names
each top-level statement and class-body statement reads and binds when its
module or class body runs: decorators, default values, base classes, class
bodies and module-level setup. A reference to a function or class in the same
namespace also counts what its body reads and the module names it binds through
`global`, since the reference is usually a call. Function bodies, lambdas and
annotations (lazy since Python 3.14) don't count otherwise.

- A statement stays below every statement that binds a name it reads, and two
  statements that bind the same name keep their order. Assigning to an item or
  attribute (`ENV["K"] = v`, `obj.a = v`) changes the object it is rooted at.
- Every import-time call may change state it doesn't name (`load_dotenv()`), so
  a statement that calls stays in order with every statement that reads or
  calls at import time. This covers calls in decorators, base classes, default
  values and class bodies.
- A decorator other than a wrapping one may call what it decorates
  (`@singleton` instantiating its class), so the decorated body's reads count
  too. Wrapping decorators such as `@property` and `@dataclass` don't pin
  order.
- A rule that a dependency prevents is not reported: the check reports exactly
  the moves `--fix` would make.
- A module that uses `from ... import *` or calls `globals()`, `vars()`,
  `exec()` or `eval()` at import time, directly or through a same-module
  function it calls, is reported but not fixed.

Go declarations carry no ordering constraints: package variables initialize by
dependency, and `init` functions and same-kind declarations keep their relative
order.

## Configuration

module-layout uses the nearest `module-layout.toml`, or a
`[tool.module-layout]` table in `pyproject.toml`, found by walking up from each
file to the git root. A `pyproject.toml` without `[tool.module-layout]` is
skipped. With no configuration, the
defaults apply.

```toml
# Globs are relative to the configuration file.
exclude = ["gen/**"]

[python]
rules = ["kind", "visibility", "setup", "stepdown"]

[go]
rules = ["kind", "visibility", "setup", "constructor", "stepdown"]

# The last matching override replaces the language rules for its paths.
[[override]]
paths = ["tests/**", "**/*_test.go"]
rules = ["kind", "setup"]
```

Unknown keys, unknown or repeated rules, and invalid TOML stop module-layout with exit
code 2. Generated Go files and `.git`, `.venv`, `__pycache__`, `node_modules`,
`pb` and `vendor` directories are always skipped.

## Development

Needs [uv](https://docs.astral.sh/uv/) and make. `make help` lists every target.

```sh
make bootstrap            # install the locked environment
make setup                # install the git hooks (lefthook.yml)
make lint typecheck test  # everything the pre-push hook runs
```

`make lint` runs Ruff, the Semgrep rules in `.semgrep/` and module-layout on its
own source. Each `.semgrep/X.yml` is tested against the fixtures in `X.py`.
