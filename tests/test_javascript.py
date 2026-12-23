"""Behavior tests for JavaScript and TypeScript: load-time safety, public-first order, and entry files."""

from pathlib import Path
import shutil
import subprocess

import pytest

from conga.cli import main
from conga.findings import layout_findings
from conga.fix import Unfixable, fixed_source
from conga.languages.javascript import extract_javascript, extract_tsx, extract_typescript


def fix(source: str) -> str:
    fixed = fixed_source(source.encode(), extract_typescript).decode()
    assert fixed_source(fixed.encode(), extract_typescript).decode() == fixed
    return fixed


def messages(source: str) -> list[str]:
    return [finding.message for finding in layout_findings(Path("m.ts"), extract_typescript(source.encode()))]


def in_order(text: str, *markers: str) -> bool:
    positions = [text.index(marker) for marker in markers]
    return positions == sorted(positions)


def outcome(directory: Path, source: str) -> tuple[int, str]:
    """What running a module prints, and whether it crashes."""
    module = directory / "module.mts"
    module.write_text(source)
    done = subprocess.run(["node", "--no-warnings", str(module)], capture_output=True, text=True, check=False)
    return done.returncode, done.stdout


# Every case prints something that depends on load order, and the fix changes most of them.
LOAD_TIME_CASES = {
    "const helper called by a constant": (
        "const helper = (n: number) => n * 2\nconst LIMIT = helper(21)\n\n"
        "export function run() {\n  return helper(LIMIT)\n}\n\nconsole.log(run())\n"
    ),
    "const helper reached through a hoisted function": (
        "const helper = () => 1\n\nfunction build() {\n  return helper()\n}\n\nconst VALUE = build()\n\n"
        "export function run() {\n  return VALUE\n}\n\nconsole.log(run())\n"
    ),
    "class that extends a class below a function": (
        "export function run() {\n  return new Child().name\n}\n\n"
        "class Base {\n  name = 'base'\n}\n\nclass Child extends Base {}\n\nconsole.log(run())\n"
    ),
    "class with a static field read from a constant": (
        "export function run() {\n  return C.size\n}\n\nconst SIZE = 3\n\n"
        "class C {\n  static size = SIZE\n}\n\nconsole.log(run())\n"
    ),
    "class instantiated by a constant above a function": (
        "function helper() {\n  return new State()\n}\n\nclass State {\n  n = 1\n}\n\n"
        "const state = helper()\n\nexport const run = () => state.n\n\nconsole.log(run())\n"
    ),
    "callback run at once": (
        "const double = (n: number) => n * 2\nconst ALL = [1, 2].map((n) => double(n))\n\n"
        "export const run = () => ALL\n\nconsole.log(run())\n"
    ),
    "callback handed over and run by a later call": (
        "const handlers: (() => void)[] = []\nconst draw = () => console.log('draw')\nconst other = () => draw()\n\n"
        "handlers.push(() => other())\nhandlers.forEach((run) => run())\n\nexport function run() {\n  other()\n}\n"
    ),
    "start-up call above the state it needs": (
        "let count = 0\n\nfunction bump() {\n  count++\n}\n\nfunction draw() {\n  bump()\n}\n\ndraw()\n"
        "console.log(count)\n"
    ),
    "side effects keep their order": (
        "const log = (text: string) => {\n  console.log(text)\n  return text\n}\n\nconst A = log('a')\n"
        "export const B = log('b')\nconst C = log('c')\nexport const D = log('d')\n"
    ),
    "exported value changed in place": (
        "const helper = () => 1\n\nconst table: Record<string, number> = {}\n\ntable.a = helper()\n\n"
        "export const total = table.a\n\nconsole.log(total)\n"
    ),
    "semicolon that protects the next line": (
        "const first = () => second()\nconst second = () => 1\n;[1].forEach(() => console.log(first()))\n"
    ),
    "function called through an object": (
        "const load = () => parse('x')\nconst actions = { load }\nconst parse = (text: string) => text\n"
        "const first = actions.load()\n\nexport function run() {\n  return first\n}\n\nconsole.log(run())\n"
    ),
    "function called through an alias": (
        "const load = () => parse('x')\nconst alias = load\nconst parse = (text: string) => text\n"
        "const first = alias()\n\nexport function run() {\n  return first\n}\n\nconsole.log(run())\n"
    ),
    "function called through an option": (
        "const load = () => parse('x')\nconst config = { onLoad: load }\nconst parse = (text: string) => text\n"
        "function start(options: typeof config) {\n  return options.onLoad()\n}\nconst first = start(config)\n\n"
        "export function run() {\n  return first\n}\n\nconsole.log(run())\n"
    ),
    "helper needed by the base class of an instance": (
        "class Base {\n  value: number\n  constructor() {\n    this.value = make()\n  }\n}\n"
        "class Child extends Base {}\nconst make = () => 1\nconst first = new Child().value\n\n"
        "export function run() {\n  return first\n}\n\nconsole.log(run())\n"
    ),
    "function reassigned at load time": (
        "function helper() {\n  return 1\n}\n\nexport function run() {\n  return helper()\n}\n\n"
        "helper = () => 2\n\nconsole.log(run())\n"
    ),
}


@pytest.mark.skipif(shutil.which("node") is None, reason="node is not installed")
@pytest.mark.parametrize("source", LOAD_TIME_CASES.values(), ids=LOAD_TIME_CASES.keys())
def test_fix_keeps_what_the_module_does_while_it_loads(tmp_path: Path, source: str):
    before = outcome(tmp_path, source)

    after = outcome(tmp_path, fix(source))

    assert after == before


def test_exports_move_above_private_functions_and_helpers_follow_call_order():
    source = (
        "import { x } from './x'\n\n"
        "function third() {}\n\nconst second = () => third()\n\nfunction first() {}\n\n"
        "// Runs it.\nexport function run() {\n  first()\n  second()\n  x()\n}\n"
    )

    fixed = fix(source)

    assert in_order(
        fixed, "import", "// Runs it.", "export function run", "function first", "const second", "third() {}"
    )
    assert messages(source) == [
        "private helper third precedes 1 public definition (line 10); move it below them",
        "2 private helpers (third, second) are out of call order; move each below its first caller",
    ]


@pytest.mark.parametrize("export", ["export { run }", "export { run as start }", "export default run"])
def test_a_separate_export_makes_a_function_public(export: str):
    source = f"function helper() {{}}\n\nfunction run() {{\n  helper()\n}}\n\n{export}\n"

    assert in_order(fix(source), "function run", "function helper")
    assert "private helper helper precedes 1 public definition" in messages(source)[0]


def test_a_reexport_does_not_make_a_local_function_public():
    source = "function run() {}\n\nexport { run } from './other'\n"

    assert extract_typescript(source.encode()).declarations[0].private


def test_types_and_classes_move_above_functions():
    source = "export function run(o: Options) {}\n\ntype Options = { a: string }\n\nclass Store {}\n"

    assert in_order(fix(source), "type Options", "class Store", "export function run")
    assert messages(source) == [
        "2 types (Options, Store) appear after top-level function run (line 1); move them above the functions"
    ]


ENTRY = "let count = 0\n\nfunction bump() {\n  count++\n}\n\nfunction draw() {\n  bump()\n}\n\ndraw()\n"


def test_an_entry_file_only_gets_call_order():
    assert fix(ENTRY) == (
        "let count = 0\n\nfunction draw() {\n  bump()\n}\n\nfunction bump() {\n  count++\n}\n\ndraw()\n"
    )
    assert messages(ENTRY) == ["1 function (bump) is out of call order; move it below its first caller"]


def test_an_entry_file_in_call_order_has_no_findings():
    source = "let count = 0\n\nfunction draw() {\n  bump()\n}\n\nfunction bump() {\n  count++\n}\n\ndraw()\n"

    assert messages(source) == []


def test_private_methods_move_below_public_ones_and_other_members_stay():
    source = (
        "export class Store {\n"
        "  #load() {\n    this.parse()\n  }\n\n"
        "  size = 1\n\n"
        "  constructor() {}\n\n"
        "  private parse() {}\n\n"
        "  run() {\n    this.#load()\n  }\n"
        "}\n"
    )

    fixed = fix(source)

    assert in_order(fixed, "  run()", "  size = 1", "  constructor()", "  #load()", "  private parse()")
    assert messages(source) == ["private method Store.#load precedes 1 public method (line 12); move it below them"]


def test_decorated_methods_move_with_their_decorator():
    source = "export class A {\n  private help() {}\n\n  @log()\n  run() {\n    this.help()\n  }\n}\n"

    assert in_order(fix(source), "@log()", "run()", "private help()")


def test_overloads_and_accessor_pairs_move_as_one():
    source = (
        "function helper() {}\n\n"
        "export function run(a: string): void\nexport function run(a: number): void\n"
        "export function run(a: unknown) {\n  helper()\n}\n\n"
        "export class A {\n  private get x() {\n    return 1\n  }\n\n  private set x(v) {}\n\n  go() {}\n}\n"
    )

    fixed = fix(source)

    assert (
        "export function run(a: string): void\nexport function run(a: number): void\nexport function run(a: unknown) {"
        in fixed
    )
    assert in_order(fixed, "class A", "go()", "get x()", "set x(v)", "function run(a: string)", "function helper")


def test_accessors_that_a_move_brings_together_are_not_mistaken_for_joined_statements():
    source = "export class A {\n  private get x() {\n    return 1\n  }\n\n  go() {}\n\n  private set x(v) {}\n}\n"

    assert in_order(fix(source), "go()", "get x()", "set x(v)")


def test_the_file_header_and_trailing_comments_stay_with_their_code():
    source = (
        "#!/usr/bin/env node\n// About this file.\n\n"
        "function helper() {} // helps\n\nexport function run() {\n  helper()\n}\n"
    )

    assert fix(source) == (
        "#!/usr/bin/env node\n// About this file.\n\n"
        "export function run() {\n  helper()\n}\n\nfunction helper() {} // helps\n"
    )


def test_a_file_with_a_syntax_error_is_not_fixed():
    with pytest.raises(Unfixable, match="syntax error"):
        fix("function helper() {}\n\nexport function run() {\n  helper()\n}\n\nconst = = 1\n")


@pytest.mark.parametrize(
    "source",
    [
        "const log = (m) => console.log(m)\n\nfunction main() {\n  log('hi')\n}\n\n(async () => {\n  main()\n})()\n",
        "const log = (m) => console.log(m)\n\nfunction each(n) {\n  log(n)\n}\n\n[1, 2].forEach(each)\n",
        "class A {\n  *#items() {}\n  size = 1\n  run() {\n    return this.#items()\n  }\n}\n",
    ],
    ids=["parenthesis", "bracket", "generator method"],
)
def test_a_move_that_would_join_statements_without_a_semicolon_is_refused(source: str):
    with pytest.raises(Unfixable, match="semicolon"):
        fixed_source(source.encode(), extract_javascript)


@pytest.mark.parametrize(
    ("needed", "user"),
    [
        (
            "export const IFoo = makeDecorator('foo')",
            "export class A {\n  constructor(@IFoo private foo: string) {}\n}",
        ),
        ("const TOKEN = Symbol()", "export class A {\n  set(@Inject(TOKEN) foo: string) {}\n}"),
        ("import Alias = NS.T", "export class A extends Alias {}"),
    ],
    ids=["parameter decorator", "parameter decorator argument", "import alias"],
)
def test_a_class_stays_below_what_it_needs_when_it_is_defined(needed: str, user: str):
    source = f"export function run() {{}}\n\n{needed}\n\n{user}\n"

    assert in_order(fix(source), needed, user)


def test_methods_with_parameter_decorators_keep_their_order():
    source = "export class A {\n  private help(@a() x: string) {}\n\n  run(@b() x: string) {}\n}\n"

    assert fix(source) == source


@pytest.mark.parametrize("expression", [" + ".join(["'x'"] * 2000), "z" + ".string()" * 2000], ids=["sum", "chain"])
def test_a_very_long_expression_is_handled(expression: str):
    source = f"function helper() {{}}\n\nconst long = {expression}\n\nexport function run() {{\n  helper()\n}}\n"

    assert in_order(fix(source), "function run", "function helper")


def test_a_function_assigned_to_an_empty_pattern_is_not_a_declaration():
    assert messages("const {} = () => 1\n") == []


@pytest.mark.parametrize(
    "comment",
    [
        "// @ts-nocheck",
        "// @ts-check",
        "/* eslint-disable no-console */",
        '/// <reference types="node" />',
        "/** @jsx h */",
    ],
)
def test_a_file_wide_comment_stays_at_the_top(comment: str):
    source = f"{comment}\n// Helps.\nfunction helper() {{}}\n\nexport function run() {{\n  helper()\n}}\n"

    assert fix(source) == f"{comment}\nexport function run() {{\n  helper()\n}}\n\n// Helps.\nfunction helper() {{}}\n"


@pytest.mark.parametrize("comment", ["/* eslint-disable */\n", "// About this file.\n\n"])
def test_a_file_comment_below_a_directive_stays_there(comment: str):
    header = f"// License.\n'use client'\n'use strict'\n{comment}"
    source = f"{header}function helper() {{}}\n\nexport function run() {{\n  helper()\n}}\n"

    assert fix(source) == f"{header}export function run() {{\n  helper()\n}}\n\nfunction helper() {{}}\n"


def test_a_comment_for_the_next_line_moves_with_it():
    source = "// eslint-disable-next-line\nfunction helper() {}\n\nexport function run() {\n  helper()\n}\n"

    assert in_order(fix(source), "function run", "// eslint-disable-next-line", "function helper")


def test_jsx_components_count_as_calls():
    source = (
        "const Cell = () => <td />\n\nconst Row = () => <Cell />\n\nexport const Table = () => <table><Row /></table>\n"
    )

    for extract in (extract_tsx, extract_javascript):
        fixed = fixed_source(source.encode(), extract).decode()
        assert in_order(fixed, "const Table", "const Row", "const Cell")


def exit_code(*args: str) -> int | str | None:
    with pytest.raises(SystemExit) as result:
        main(list(args))
    return result.value.code


DISORDER = "function helper() {}\n\nexport function run() {\n  helper()\n}\n"


def test_cli_skips_bundles_and_commonjs_but_checks_plain_modules(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    (tmp_path / ".git").mkdir()
    (tmp_path / "main.ts").write_text("export {}\n")
    (tmp_path / "main.js").write_text(DISORDER)
    (tmp_path / "common.js").write_text("function b() {}\n\nfunction a() {\n  b()\n}\n\nmodule.exports = { a }\n")
    assert exit_code(str(tmp_path)) == 0

    (tmp_path / "plain.js").write_text(DISORDER)
    assert exit_code(str(tmp_path)) == 1
    assert "plain.js:1:" in capsys.readouterr().out


@pytest.mark.parametrize(
    "export",
    [
        "var app = exports = module.exports = {}",
        "const c = exports.c = 1",
        "Object.defineProperty(exports, 'a', {})",
        "exports.a = a",
        "(function (root, make) { if (typeof exports === 'object') make(exports) })(this, function (exports) {})",
        "if (typeof module === 'object') { module.exports = a }",
        # In Node, a top-level `var` with these names is the CommonJS variable itself.
        "var exports = exports || {}\nexports.a = a",
        "var exports\nexports.a = a",
        "var module = module || {}\nmodule.exports = a",
        "if (typeof exports === 'undefined') { var exports = {} }\nexports.a = a",
    ],
)
def test_cli_skips_every_commonjs_export_form(tmp_path: Path, export: str):
    # Out of call order, so the file is only clean when it is skipped.
    (tmp_path / "common.js").write_text(f"function b() {{}}\n\nfunction a() {{\n  b()\n}}\n\na()\n{export}\n")

    assert exit_code(str(tmp_path)) == 0


@pytest.mark.parametrize(
    "own",
    [
        "function load() {\n  const exports = {}\n  return exports\n}",
        "function load() {\n  var exports = {}\n  return () => exports.a\n}",
        "const { exports } = instance\nexports.start()",
        "const read = (exports) => exports.a",
        "const read = exports => exports.a",
        "function exports() {}\nexports()",
        "const module = compile()\nmodule.exports.start()",
        "log('module.exports', module)",
    ],
    ids=["local", "local var", "destructured", "parameter", "bare parameter", "function", "own module", "text"],
)
def test_cli_checks_a_script_with_its_own_variable_named_exports(tmp_path: Path, own: str):
    (tmp_path / "script.js").write_text(f"function b() {{}}\n\nfunction a() {{\n  b()\n}}\n\na()\n{own}\n")

    assert exit_code(str(tmp_path)) == 1


def test_cli_checks_an_es_module_with_a_variable_named_exports(tmp_path: Path):
    (tmp_path / "wasm.js").write_text(f"{DISORDER}\nconst exports = load()\nexports.start()\n")

    assert exit_code(str(tmp_path)) == 1


def test_one_config_table_covers_javascript_and_typescript(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    (tmp_path / ".git").mkdir()
    (tmp_path / "conga.toml").write_text('[javascript]\nrules = ["kind"]\n')
    for name in ("a.js", "b.ts", "c.tsx"):
        (tmp_path / name).write_text(DISORDER)

    assert exit_code(str(tmp_path)) == 0
    capsys.readouterr()
