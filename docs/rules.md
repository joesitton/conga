# Rules

| Rule | Languages | Order |
| --- | --- | --- |
| `kind` | All | Types before functions. |
| `visibility` | All | Public definitions and methods before private helpers. |
| `stepdown` | All | Each private helper right after the first caller that reaches it, depth-first, so the file reads top-down. |
| `setup` | Python, Go, Rust | Python setup code, Go `init` and Rust test modules at the end of the file. |
| `constructor` | Go | Constructors before the methods of the type they build. |

All rules are on by default; [configuration](#configuration) can turn them off.

`stepdown` also orders private methods within a class or receiver type. It visits
callers in the order the other rules leave them, and helpers nothing calls keep
their order at the end. It needs `visibility`.

## What a fix never does

- **Break load order.** Code that runs while a file loads stays below what it
  needs, whatever the rules say. A rule that such a dependency prevents is not
  reported either: the check reports exactly the moves `--fix` would make. Each
  language section says what counts.
- **Cause a syntax error.** Such a fix is refused.

Calls are matched by name, so two things with the same name can put a helper
below the wrong caller. Private helpers that share a name, such as overloads,
move together.

# Languages

## Python

Names that start with `_` are private, except dunder names such as `__init__`.
Classes always count as types.

- Dunder methods and class attributes stay in place.
- Module-level setup, including `if __name__ == "__main__":`, moves to the end only
  when it is below a private helper.
- A definition's decorators move with it, and what they call counts for `stepdown`.
- An import below other code is reported but not fixed.

### Load order

conga tracks the names each top-level statement and class-body statement reads and
binds when it runs: decorators, default values, base classes, class bodies and
setup. Function bodies, lambdas and annotations (lazy since Python 3.14) run later,
so they only count when something refers to them, as described below.

- A statement stays below every statement that binds a name it reads, and two
  statements that bind the same name keep their order. Assigning to an item or
  attribute (`ENV["K"] = v`, `obj.a = v`) changes the object it is rooted at.
- A reference to a function or class in the same namespace is usually a call, so it
  also counts what the body reads and the names it binds through `global`.
- Every import-time call may change state it doesn't name (`load_dotenv()`), so a
  statement that calls stays in order with every statement that reads or calls at
  import time.
- A decorator may call what it decorates (`@singleton` instantiating its class), so
  what the decorated body reads counts too. Decorators that only wrap, such as
  `@property` and `@dataclass`, don't pin order.
- A module that uses `from ... import *` or calls `globals()`, `vars()`, `exec()` or
  `eval()` at import time, directly or through a same-module function it calls, is
  reported but not fixed.

## Go

Names that start with an uppercase letter are public. Methods are ordered per
receiver type.

Two orders are fix-only, because golangci-lint already reports them:

- `kind` also puts declarations in the order `type`, `const`, `var`, `func`, as
  `decorder` does.
- `constructor` follows `funcorder` v0.6.0. A constructor is an exported function
  named `new…` or `must…` (any case, longer than the prefix) whose first result is a
  non-generic type declared in the same file, or a pointer to one.

### Load order

Nothing pins the order: package variables initialize by dependency. `init` functions
keep their order among themselves, and so do types, constants and variables.

## JavaScript and TypeScript

Exported declarations are public, including through `export { a }` and
`export default a`. In a class, `private`, `protected` and `#` methods are private.

- Types, interfaces, enums and classes count as types. A `const` that holds a
  function counts as a function.
- Fields, constructors and static blocks stay in place.
- Code that runs at load time stays in place. An exported value moves only to get
  above a private function.
- A file that exports nothing (an entry file, a script, a test) only gets `kind`, and
  `stepdown` among its functions.
- Overloads, and a getter with its setter, move as one.
- Directives (`'use strict'`) and comments at the top that apply to the whole file,
  such as `// @ts-nocheck`, stay there. So does a top comment that only mentions one,
  such as `// Finds eslint-disable comments.`

### Load order

The Python rules for names, calls and decorators apply here too, with these
differences:

- `function` declarations are hoisted, so code that uses one may sit above it. What
  its body needs at load time still counts. A `const`, `let`, class or enum never
  moves below code that needs it while the module loads.
- A function handed to a call may run at once, or during any later load-time call, so
  what it reads counts for both.
- Using a value counts what it was built from, such as an object that holds a
  function, or a base class.
- A file with a syntax error is reported but not fixed. Neither is one where a moved
  statement without a semicolon would join the next one.

## Rust

`pub`, `pub(crate)`, `pub(super)` and `pub(in ...)` items are public, and so are `main`
and test functions. `pub(self)` is private.

- Structs, enums, unions, traits, type aliases and `impl` blocks count as types, and
  keep their order among themselves.
- Methods are ordered within each `impl` block that has no trait. Trait definitions,
  trait `impl` blocks, fields, variants and the contents of inline modules are left
  alone.
- `use`, `extern`, `mod`, macros, constants and statics stay in place. A public constant
  or static moves only to get above a private function or the test module.
- `setup` moves an inline `#[cfg(test)]` module to the end.
- Attributes and comments move with their item. `//!`, `#![...]` and a comment set apart
  at the top stay there.
- A file with nothing public only gets `kind`, `setup`, and `stepdown` among its
  functions.
- Clippy's optional `arbitrary_source_item_ordering` wants alphabetical order, so it
  conflicts with `stepdown`.

### Load order

Items work in any order, except that a `macro_rules!` macro only exists below its
definition:

- An item stays below the macros it uses, directly or through another macro.
- Any other top-level macro call, or a `#[macro_use]` module, may define macros conga
  can't see. An item that uses a macro doesn't cross it.
- Moving code changes what `line!()` returns.
- A file with a syntax error is reported but not fixed.

# Files conga skips

- **Directories:** `.git`, `.venv`, `__pycache__`, `node_modules`, `pb` and `vendor`, even
  when you name them.
- **Files git ignores.** A tracked file is always checked, and so is an ignored file or
  directory you name yourself. If git cannot answer, conga says so and checks every
  file.
- **Generated files:** Go files marked `Code generated` or `DO NOT EDIT`, and Rust files
  marked `@generated`, written by bindgen, or in Cargo's `target` directory.
- **JavaScript bundles and CommonJS:** files that sit beside a TypeScript file of the same
  name, or that use CommonJS exports and have no top-level `import` or `export`.
- **Files your configuration excludes.**

A file that is not UTF-8 is checked, but not fixed.

# Configuration

conga uses the nearest `conga.toml`, or a `[tool.conga]` table in `pyproject.toml`,
found by walking up from each file to the git root. A `pyproject.toml` without
`[tool.conga]` is skipped. With no configuration, the defaults apply:

```toml
[python]
rules = ["kind", "visibility", "setup", "stepdown"]

[go]
rules = ["kind", "visibility", "setup", "constructor", "stepdown"]

[javascript] # TypeScript too
rules = ["kind", "visibility", "stepdown"]

[rust]
rules = ["kind", "visibility", "setup", "stepdown"]
```

You can also exclude files, or use other rules for some paths:

```toml
# Globs are relative to the configuration file.
exclude = ["gen/**"]

# The last matching override replaces the language rules for its paths.
[[override]]
paths = ["tests/**", "**/*_test.go"]
rules = ["kind", "setup"]
```

In a glob, `**` stands for any number of whole directories, `*` and `?` stay within one
name, and `[ab]` or `[!ab]` matches one character. Hidden files match, case matters, and
braces have no special meaning. A glob that starts with `/` matches nothing.

Unknown keys, unknown or repeated rules, and invalid TOML stop conga with exit code 2.

# Trying a fix on a real project

`examples/try_project.rs` copies a project to a scratch directory, runs its checks,
applies `conga --fix` and runs them again. It refuses paths and symlinks that lead out
of the copy:

```sh
cargo run --example try_project -- ~/my-project --run "npm test" --run "npx tsc --noEmit"
```
