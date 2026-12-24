//! JavaScript and TypeScript: load-time safety, public-first order, and entry files.

use std::fs;
use std::process::Command;

use conga::languages::javascript::{extract_javascript, extract_tsx, extract_typescript};

use crate::support::{self, assert_in_order, conga, is_installed, refusal};

/// Every case prints something that depends on load order, and the fix changes most of them.
const LOAD_TIME_CASES: [(&str, &str); 16] = [
    (
        "const helper called by a constant",
        concat!(
            "const helper = (n: number) => n * 2\nconst LIMIT = helper(21)\n\n",
            "export function run() {\n  return helper(LIMIT)\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "const helper reached through a hoisted function",
        concat!(
            "const helper = () => 1\n\nfunction build() {\n  return helper()\n}\n\nconst VALUE = build()\n\n",
            "export function run() {\n  return VALUE\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "class that extends a class below a function",
        concat!(
            "export function run() {\n  return new Child().name\n}\n\n",
            "class Base {\n  name = 'base'\n}\n\nclass Child extends Base {}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "class with a static field read from a constant",
        concat!(
            "export function run() {\n  return C.size\n}\n\nconst SIZE = 3\n\n",
            "class C {\n  static size = SIZE\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "class instantiated by a constant above a function",
        concat!(
            "function helper() {\n  return new State()\n}\n\nclass State {\n  n = 1\n}\n\n",
            "const state = helper()\n\nexport const run = () => state.n\n\nconsole.log(run())\n",
        ),
    ),
    (
        "callback run at once",
        concat!(
            "const double = (n: number) => n * 2\nconst ALL = [1, 2].map((n) => double(n))\n\n",
            "export const run = () => ALL\n\nconsole.log(run())\n",
        ),
    ),
    (
        "callback handed over and run by a later call",
        concat!(
            "const handlers: (() => void)[] = []\nconst draw = () => console.log('draw')\nconst other = () => draw()\n\n",
            "handlers.push(() => other())\nhandlers.forEach((run) => run())\n\nexport function run() {\n  other()\n}\n",
        ),
    ),
    (
        "start-up call above the state it needs",
        concat!(
            "let count = 0\n\nfunction bump() {\n  count++\n}\n\nfunction draw() {\n  bump()\n}\n\ndraw()\n",
            "console.log(count)\n",
        ),
    ),
    (
        "side effects keep their order",
        concat!(
            "const log = (text: string) => {\n  console.log(text)\n  return text\n}\n\nconst A = log('a')\n",
            "export const B = log('b')\nconst C = log('c')\nexport const D = log('d')\n",
        ),
    ),
    (
        "exported value changed in place",
        concat!(
            "const helper = () => 1\n\nconst table: Record<string, number> = {}\n\ntable.a = helper()\n\n",
            "export const total = table.a\n\nconsole.log(total)\n",
        ),
    ),
    (
        "semicolon that protects the next line",
        "const first = () => second()\nconst second = () => 1\n;[1].forEach(() => console.log(first()))\n",
    ),
    (
        "function called through an object",
        concat!(
            "const load = () => parse('x')\nconst actions = { load }\nconst parse = (text: string) => text\n",
            "const first = actions.load()\n\nexport function run() {\n  return first\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "function called through an alias",
        concat!(
            "const load = () => parse('x')\nconst alias = load\nconst parse = (text: string) => text\n",
            "const first = alias()\n\nexport function run() {\n  return first\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "function called through an option",
        concat!(
            "const load = () => parse('x')\nconst config = { onLoad: load }\nconst parse = (text: string) => text\n",
            "function start(options: typeof config) {\n  return options.onLoad()\n}\nconst first = start(config)\n\n",
            "export function run() {\n  return first\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "helper needed by the base class of an instance",
        concat!(
            "class Base {\n  value: number\n  constructor() {\n    this.value = make()\n  }\n}\n",
            "class Child extends Base {}\nconst make = () => 1\nconst first = new Child().value\n\n",
            "export function run() {\n  return first\n}\n\nconsole.log(run())\n",
        ),
    ),
    (
        "function reassigned at load time",
        concat!(
            "function helper() {\n  return 1\n}\n\nexport function run() {\n  return helper()\n}\n\n",
            "helper = () => 2\n\nconsole.log(run())\n",
        ),
    ),
];

const ENTRY: &str = "let count = 0\n\nfunction bump() {\n  count++\n}\n\nfunction draw() {\n  bump()\n}\n\ndraw()\n";
const ENTRY_IN_ORDER: &str =
    "let count = 0\n\nfunction draw() {\n  bump()\n}\n\nfunction bump() {\n  count++\n}\n\ndraw()\n";
const DISORDER: &str = "function helper() {}\n\nexport function run() {\n  helper()\n}\n";
const ORDER: &str = "export function run() {\n  helper()\n}\n\nfunction helper() {}\n";
/// Out of call order, so a script that starts with this is only clean when it is skipped.
const SCRIPT_DISORDER: &str = "function b() {}\n\nfunction a() {\n  b()\n}\n\na()\n";

#[test]
fn fix_keeps_what_the_module_does_while_it_loads() {
    for (name, source) in LOAD_TIME_CASES {
        let fixed = fix(source);

        if is_installed("node") {
            assert_eq!(load_outcome(&fixed), load_outcome(source), "{name}");
        }
    }
}

#[test]
fn exports_move_above_private_functions_and_helpers_follow_call_order() {
    let source = concat!(
        "import { x } from './x'\n\n",
        "function third() {}\n\nconst second = () => third()\n\nfunction first() {}\n\n",
        "// Runs it.\nexport function run() {\n  first()\n  second()\n  x()\n}\n",
    );

    assert_in_order(
        &fix(source),
        &[
            "import",
            "// Runs it.",
            "export function run",
            "function first",
            "const second",
            "third() {}",
        ],
    );
    assert_eq!(
        messages(source),
        [
            "private helper third precedes 1 public definition (line 10); move it below them",
            "2 private helpers (third, second) are out of call order; move each below its first caller",
        ]
    );
}

#[test]
fn a_separate_export_makes_a_function_public() {
    for export in ["export { run }", "export { run as start }", "export default run"] {
        let source = format!("function helper() {{}}\n\nfunction run() {{\n  helper()\n}}\n\n{export}\n");

        assert_in_order(&fix(&source), &["function run", "function helper"]);
        assert!(messages(&source)[0].contains("private helper helper precedes 1 public definition"));
    }
}

#[test]
fn a_reexport_does_not_make_a_local_function_public() {
    let layout = extract_typescript("function run() {}\n\nexport { run } from './other'\n");

    assert!(layout.units[layout.declarations[0]].private);
}

#[test]
fn types_and_classes_move_above_functions() {
    let source = "export function run(o: Options) {}\n\ntype Options = { a: string }\n\nclass Store {}\n";

    assert_in_order(&fix(source), &["type Options", "class Store", "export function run"]);
    assert_eq!(
        messages(source),
        ["2 types (Options, Store) appear after top-level function run (line 1); move them above the functions"]
    );
}

#[test]
fn an_entry_file_only_gets_call_order() {
    assert_eq!(fix(ENTRY), ENTRY_IN_ORDER);
    assert_eq!(
        messages(ENTRY),
        ["1 function (bump) is out of call order; move it below its first caller"]
    );
}

#[test]
fn an_entry_file_in_call_order_has_no_findings() {
    assert!(messages(ENTRY_IN_ORDER).is_empty());
}

#[test]
fn private_methods_move_below_public_ones_and_other_members_stay() {
    let source = concat!(
        "export class Store {\n",
        "  #load() {\n    this.parse()\n  }\n\n",
        "  size = 1\n\n",
        "  constructor() {}\n\n",
        "  private parse() {}\n\n",
        "  run() {\n    this.#load()\n  }\n",
        "}\n",
    );

    assert_in_order(
        &fix(source),
        &[
            "  run()",
            "  size = 1",
            "  constructor()",
            "  #load()",
            "  private parse()",
        ],
    );
    assert_eq!(
        messages(source),
        ["private method Store.#load precedes 1 public method (line 12); move it below them"]
    );
}

#[test]
fn decorated_methods_move_with_their_decorator() {
    let source = "export class A {\n  private help() {}\n\n  @log()\n  run() {\n    this.help()\n  }\n}\n";

    assert_in_order(&fix(source), &["@log()", "run()", "private help()"]);
}

#[test]
fn overloads_and_accessor_pairs_move_as_one() {
    let source = concat!(
        "function helper() {}\n\n",
        "export function run(a: string): void\nexport function run(a: number): void\n",
        "export function run(a: unknown) {\n  helper()\n}\n\n",
        "export class A {\n  private get x() {\n    return 1\n  }\n\n  private set x(v) {}\n\n  go() {}\n}\n",
    );

    let fixed = fix(source);

    assert!(fixed.contains(
        "export function run(a: string): void\nexport function run(a: number): void\nexport function run(a: unknown) {"
    ));
    assert_in_order(
        &fixed,
        &[
            "class A",
            "go()",
            "get x()",
            "set x(v)",
            "function run(a: string)",
            "function helper",
        ],
    );
}

#[test]
fn accessors_that_a_move_brings_together_are_not_mistaken_for_joined_statements() {
    let source = "export class A {\n  private get x() {\n    return 1\n  }\n\n  go() {}\n\n  private set x(v) {}\n}\n";

    assert_in_order(&fix(source), &["go()", "get x()", "set x(v)"]);
}

#[test]
fn the_file_header_and_trailing_comments_stay_with_their_code() {
    let source = concat!(
        "#!/usr/bin/env node\n// About this file.\n\n",
        "function helper() {} // helps\n\nexport function run() {\n  helper()\n}\n",
    );

    assert_eq!(
        fix(source),
        concat!(
            "#!/usr/bin/env node\n// About this file.\n\n",
            "export function run() {\n  helper()\n}\n\nfunction helper() {} // helps\n",
        )
    );
}

#[test]
fn a_file_with_a_syntax_error_is_not_fixed() {
    let source = format!("{DISORDER}\nconst = = 1\n");

    assert!(refusal(extract_typescript, &source).contains("syntax error"));
}

#[test]
fn a_move_that_would_join_statements_without_a_semicolon_is_refused() {
    let cases = [
        "const log = (m) => console.log(m)\n\nfunction main() {\n  log('hi')\n}\n\n(async () => {\n  main()\n})()\n",
        "const log = (m) => console.log(m)\n\nfunction each(n) {\n  log(n)\n}\n\n[1, 2].forEach(each)\n",
        "class A {\n  *#items() {}\n  size = 1\n  run() {\n    return this.#items()\n  }\n}\n",
    ];
    for source in cases {
        assert!(refusal(extract_javascript, source).contains("semicolon"), "{source}");
    }
}

#[test]
fn a_class_stays_below_what_it_needs_when_it_is_defined() {
    let cases = [
        (
            "export const IFoo = makeDecorator('foo')",
            "export class A {\n  constructor(@IFoo private foo: string) {}\n}",
        ),
        (
            "const TOKEN = Symbol()",
            "export class A {\n  set(@Inject(TOKEN) foo: string) {}\n}",
        ),
        ("import Alias = NS.T", "export class A extends Alias {}"),
    ];
    for (needed, user) in cases {
        let source = format!("export function run() {{}}\n\n{needed}\n\n{user}\n");

        assert_in_order(&fix(&source), &[needed, user]);
    }
}

#[test]
fn methods_with_parameter_decorators_keep_their_order() {
    let source = "export class A {\n  private help(@a() x: string) {}\n\n  run(@b() x: string) {}\n}\n";

    assert_eq!(fix(source), source);
}

#[test]
fn a_very_long_expression_is_handled() {
    let sum = vec!["'x'"; 2000].join(" + ");
    let chain = format!("z{}", ".string()".repeat(2000));
    for expression in [sum, chain] {
        let source = format!(
            "function helper() {{}}\n\nconst long = {expression}\n\nexport function run() {{\n  helper()\n}}\n"
        );

        assert_in_order(&fix(&source), &["function run", "function helper"]);
    }
}

#[test]
fn a_function_assigned_to_an_empty_pattern_is_not_a_declaration() {
    assert!(messages("const {} = () => 1\n").is_empty());
}

#[test]
fn a_file_wide_comment_stays_at_the_top() {
    let comments = [
        "// @ts-nocheck",
        "// @ts-check",
        "/* eslint-disable no-console */",
        "// eslint-disable",
        "/// <reference types=\"node\" />",
        "/** @jsx h */",
    ];
    for comment in comments {
        let source = format!("{comment}\n// Helps.\n{DISORDER}");

        assert_eq!(
            fix(&source),
            format!("{comment}\nexport function run() {{\n  helper()\n}}\n\n// Helps.\nfunction helper() {{}}\n")
        );
    }
}

#[test]
fn a_file_comment_below_a_directive_stays_there() {
    for comment in ["/* eslint-disable */\n", "// About this file.\n\n"] {
        let header = format!("// License.\n'use client'\n'use strict'\n{comment}");

        assert_eq!(fix(&format!("{header}{DISORDER}")), format!("{header}{ORDER}"));
    }
}

#[test]
fn a_comment_for_the_next_line_moves_with_it() {
    let source = format!("// eslint-disable-next-line\n{DISORDER}");

    assert_in_order(
        &fix(&source),
        &["function run", "// eslint-disable-next-line", "function helper"],
    );
}

#[test]
fn jsx_components_count_as_calls() {
    let source = concat!(
        "const Cell = () => <td />\n\nconst Row = () => <Cell />\n\n",
        "export const Table = () => <table><Row /></table>\n",
    );

    assert_in_order(
        &support::fix(extract_tsx, source),
        &["const Table", "const Row", "const Cell"],
    );
    assert_in_order(
        &support::fix(extract_javascript, source),
        &["const Table", "const Row", "const Cell"],
    );
}

#[test]
fn cli_skips_bundles_and_commonjs_but_checks_plain_modules() {
    let directory = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| fs::write(directory.path().join(name), text).unwrap();
    fs::create_dir(directory.path().join(".git")).unwrap();
    write("main.ts", "export {}\n");
    write("main.js", DISORDER);
    write(
        "common.js",
        "function b() {}\n\nfunction a() {\n  b()\n}\n\nmodule.exports = { a }\n",
    );
    assert_eq!(conga(&[], directory.path()).code, Some(0));

    write("plain.js", DISORDER);
    let check = conga(&[], directory.path());
    assert_eq!(check.code, Some(1));
    assert!(check.out.contains("plain.js:1:"));
}

#[test]
fn cli_skips_every_commonjs_export_form() {
    let exports = [
        "var app = exports = module.exports = {}",
        "const c = exports.c = 1",
        "Object.defineProperty(exports, 'a', {})",
        "exports.a = a",
        "(function (root, make) { if (typeof exports === 'object') make(exports) })(this, function (exports) {})",
        "if (typeof module === 'object') { module.exports = a }",
        // In Node, a top-level `var` with these names is the CommonJS variable itself.
        "var exports = exports || {}\nexports.a = a",
        "var exports\nexports.a = a",
        "var module = module || {}\nmodule.exports = a",
        "if (typeof exports === 'undefined') { var exports = {} }\nexports.a = a",
    ];
    for export in exports {
        assert_eq!(script_exit_code(export), Some(0), "{export}");
    }
}

#[test]
fn cli_checks_a_script_with_its_own_variable_named_exports() {
    let own = [
        "function load() {\n  const exports = {}\n  return exports\n}",
        "function load() {\n  var exports = {}\n  return () => exports.a\n}",
        "const { exports } = instance\nexports.start()",
        "const read = (exports) => exports.a",
        "const read = exports => exports.a",
        "function exports() {}\nexports()",
        "const module = compile()\nmodule.exports.start()",
        "log('module.exports', module)",
    ];
    for code in own {
        assert_eq!(script_exit_code(code), Some(1), "{code}");
    }
}

#[test]
fn cli_checks_an_es_module_with_a_variable_named_exports() {
    let directory = tempfile::tempdir().unwrap();
    let source = format!("{DISORDER}\nconst exports = load()\nexports.start()\n");
    fs::write(directory.path().join("wasm.js"), source).unwrap();

    assert_eq!(conga(&[], directory.path()).code, Some(1));
}

#[test]
fn one_config_table_covers_javascript_and_typescript() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join(".git")).unwrap();
    fs::write(
        directory.path().join("conga.toml"),
        "[javascript]\nrules = [\"kind\"]\n",
    )
    .unwrap();
    for name in ["a.js", "b.ts", "c.tsx"] {
        fs::write(directory.path().join(name), DISORDER).unwrap();
    }

    assert_eq!(conga(&[], directory.path()).code, Some(0));
}

/// The fixed source, which a second fix must leave alone.
#[track_caller]
fn fix(source: &str) -> String {
    let fixed = support::fix(extract_typescript, source);
    assert_eq!(support::fix(extract_typescript, &fixed), fixed);
    fixed
}

/// What running a module prints, and whether it crashes.
fn load_outcome(source: &str) -> (Option<i32>, String) {
    let directory = tempfile::tempdir().unwrap();
    let module = directory.path().join("module.mts");
    fs::write(&module, source).unwrap();
    let done = Command::new("node").arg("--no-warnings").arg(&module).output().unwrap();
    (done.status.code(), String::from_utf8(done.stdout).unwrap())
}

fn messages(source: &str) -> Vec<String> {
    support::messages(extract_typescript, source)
}

/// The exit code for a script that is out of order and ends with some code.
fn script_exit_code(end: &str) -> Option<i32> {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("script.js"), format!("{SCRIPT_DISORDER}{end}\n")).unwrap();
    conga(&[], directory.path()).code
}
