# Rules

| Rule | Order |
| --- | --- |
| `kind` | Types before functions. In Go, also `type` → `const` → `var` → `func`; that part is fix-only because golangci-lint's `decorder` reports it. |
| `visibility` | Public definitions and methods before private helpers. |
| `setup` | Python module-level setup after private helpers, Go `init`, and inline Rust `#[cfg(test)]` modules move to the end of the file. |
| `constructor` | Go constructors move above the first method of the type they build. Fix-only, because golangci-lint's `funcorder` reports it; a constructor is an exported function named `new…` or `must…` (any case, longer than the prefix) whose first result is a non-generic type declared in the same file, or a pointer to one, as `funcorder` v0.6.0 defines it. |
| `stepdown` | Private helpers (and private methods within a class or receiver type) follow call order: each sits right after the first caller that reaches it, depth-first, so the file reads top-down. Callers are visited in the order the other rules leave them, and a Python definition's decorators count as part of it; helpers nothing calls keep their order at the end. Needs `visibility`. |

All rules are on by default. Import-time dependencies win over `stepdown`.

## JavaScript and TypeScript

- Exported declarations are public, including through `export { a }` and
  `export default a`. In a class, `private`, `protected` and `#` methods are
  private; fields, constructors and static blocks stay in place.
- `kind` moves types, interfaces, enums and classes above functions. A `const`
  that holds a function counts as a function.
- Load-time code stays where it is. An exported value moves only to get above a
  private function.
- A file that exports nothing (an entry file, a script, a test) only gets
  `stepdown`, among its functions, and `kind`.
- Overloads, and a getter with its setter, move as one.

## Rust

- `pub`, `pub(crate)`, `pub(super)` and `pub(in ...)` items are public, and so
  are `main` and test functions. `pub(self)` is private.
- `kind` moves structs, enums, unions, traits, type aliases and `impl` blocks
  above functions, and keeps their order among themselves.
- Methods are ordered within each `impl` block that has no trait. Trait
  definitions, trait `impl` blocks, fields, variants and the contents of inline
  modules are left alone.
- `use`, `extern`, `mod`, macros, constants and statics stay in place. A public
  constant or static moves only to get above a private function or the test
  module.
- Attributes and comments move with their item. `//!`, `#![...]` and a comment
  set apart at the top stay there.
- A file with nothing public only gets `stepdown`, among its functions, `kind`
  and `setup`.
- Clippy's optional `arbitrary_source_item_ordering` wants alphabetical order, so
  it conflicts with `stepdown`.

# Safe reordering

conga keeps what runs at import time in a working order. For Python, it tracks
the names each top-level statement and class-body statement reads and binds when
its module or class body runs: decorators, default values, base classes, class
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

JavaScript and TypeScript follow the same rules while a module loads, with these
differences:

- `function` declarations are hoisted, so code that uses one may sit above it.
  What its body needs at load time still counts. A `const`, `let`, class or enum
  never moves below code that needs it while the module loads.
- A function handed to a call may run at once, or during any later load-time
  call, so what it reads counts for both.
- Using a value counts what it was built from, such as an object that holds a
  function, or a base class.
- A file with a syntax error is reported but not fixed. Neither is one where a
  moved statement without a semicolon would join the next one.
- Directives (`'use strict'`) and comments at the top that apply to the whole
  file, such as `// @ts-nocheck`, stay there. So does a top comment that only
  mentions one, such as `// Finds eslint-disable comments.`

Go declarations carry no ordering constraints: package variables initialize by
dependency, and `init` functions and same-kind declarations keep their relative
order.

Rust items work in any order, except that a `macro_rules!` macro only exists
below its definition:

- An item stays below the macros it uses, directly or through another macro.
- Any other top-level macro call, or a `#[macro_use]` module, may define macros
  conga can't see. An item that uses a macro doesn't cross it.
- Moving code changes what `line!()` returns.
- A file with a syntax error is reported but not fixed.

Calls are matched by name, so two things with the same name can put a helper
below the wrong caller. Private helpers that share a name, such as overloads,
move together.

A fix that would cause a syntax error is refused.

# Configuration

conga uses the nearest `conga.toml`, or a `[tool.conga]` table in
`pyproject.toml`, found by walking up from each file to the git root. A
`pyproject.toml` without `[tool.conga]` is skipped. With no configuration, the
defaults apply.

```toml
# Globs are relative to the configuration file.
exclude = ["gen/**"]

[python]
rules = ["kind", "visibility", "setup", "stepdown"]

[go]
rules = ["kind", "visibility", "setup", "constructor", "stepdown"]

[javascript] # TypeScript too
rules = ["kind", "visibility", "stepdown"]

[rust]
rules = ["kind", "visibility", "setup", "stepdown"]

# The last matching override replaces the language rules for its paths.
[[override]]
paths = ["tests/**", "**/*_test.go"]
rules = ["kind", "setup"]
```

In a glob, `**` stands for any number of whole directories, `*` and `?` stay
within one name, and `[ab]` or `[!ab]` matches one character. Hidden files match,
case matters, and braces have no special meaning. A glob that starts with `/`
matches nothing.

A file that is not UTF-8 is checked, but not fixed.

In a git repository, files that git ignores are skipped. A file that is tracked is
always checked, and so is an ignored file or directory you name yourself. If git
cannot answer, conga says so and checks every file.

Unknown keys, unknown or repeated rules, and invalid TOML stop conga with exit
code 2. Generated Go files and `.git`, `.venv`, `__pycache__`, `node_modules`,
`pb` and `vendor` directories are always skipped. So are JavaScript files that
sit beside a TypeScript file of the same name (bundles), or that use CommonJS
exports and have no top-level `import` or `export`. So are Rust files marked
`@generated` or written by bindgen, and Cargo's `target` directory.

# Trying a fix on a real project

`examples/try_project.rs` copies a project to a scratch directory, runs its
checks, applies `conga --fix` and runs them again. It refuses paths and symlinks
that lead out of the copy:

```sh
cargo run --example try_project -- ~/my-project --run "npm test" --run "npx tsc --noEmit"
```
