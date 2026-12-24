//! Python: order within modules and classes, and import-time dependencies and side effects.

use std::fs;
use std::process::Command;

use conga::languages::python::extract_python;

use crate::support::{assert_in_order, conga, fix, is_installed, messages, refusal};

const IMPORT_TIME_CASES: [(&str, &str); 11] = [
    (
        "subscript assignment",
        "ENV = {}\n\n\ndef main():\n    pass\n\n\nENV[\"TOKEN\"] = \"x\"\n\n\nclass Settings:\n    token = ENV[\"TOKEN\"]\n",
    ),
    (
        "attribute assignment",
        concat!(
            "class _State:\n    pass\n\n\nSTATE = _State()\n\n\ndef main():\n    pass\n\n\n",
            "STATE.token = \"x\"\n\n\n",
            "class Settings:\n    token = STATE.token\n",
        ),
    ),
    (
        "mutating call",
        concat!(
            "STATE = {}\n\n\ndef main():\n    pass\n\n\n",
            "STATE.update(token=\"x\")\n\n\n",
            "class Settings:\n    token = STATE[\"token\"]\n",
        ),
    ),
    (
        "call order with a class body",
        concat!(
            "LOG = []\n\n\ndef main():\n    pass\n\n\nLOG.append(\"setup\")\n\n\n",
            "class C:\n    a = LOG.append(\"class\")\n",
        ),
    ),
    (
        "call order with a registration decorator",
        concat!(
            "LOG = []\n\n\ndef register(fn):\n    LOG.append(fn.__name__)\n    return fn\n\n\n",
            "def start():\n    LOG.append('start')\n\n\n",
            "def _h():\n    pass\n\n\n",
            "start()\n\n\n",
            "@register\ndef run():\n    pass\n",
        ),
    ),
    (
        "global written by a helper called at import time",
        concat!(
            "def main():\n    pass\n\n\n",
            "def _setup():\n    global CONFIG\n    CONFIG = 1\n\n\n",
            "_setup()\n\n\n",
            "class C:\n    x = CONFIG\n",
        ),
    ),
    (
        "second name of a global statement, written without a visible call",
        concat!(
            "class _Registry:\n    def __class_getitem__(cls, key):\n",
            "        global FIRST, SECOND\n        FIRST = SECOND = key\n\n\n",
            "def main():\n    pass\n\n\n",
            "_Registry[\"x\"]\n\n\n",
            "class C:\n    x = SECOND\n",
        ),
    ),
    (
        "lambda that calls a helper defined below it",
        concat!(
            "load = lambda: _make()\n\n\n",
            "def main():\n    pass\n\n\n",
            "def _make():\n    return 1\n\n\n",
            "class C:\n    x = load()\n",
        ),
    ),
    (
        "decorator that instantiates the class",
        concat!(
            "LOG = []\n\n\ndef singleton(cls):\n    LOG.append(cls().x)\n    return cls\n\n\n",
            "def main():\n    pass\n\n\n",
            "def _load():\n    return 1\n\n\n",
            "@singleton\nclass Config:\n    def __init__(self):\n        self.x = _load()\n",
        ),
    ),
    (
        "deletion of several items",
        concat!(
            "LOG = {\"a\": 1, \"b\": 2}\n\n\ndef main():\n    pass\n\n\n",
            "del LOG[\"a\"], LOG[\"b\"]\n\n\n",
            "class C:\n    x = LOG[\"a\"]\n",
        ),
    ),
    (
        "call in a pure decorator's arguments",
        concat!(
            "from functools import lru_cache\n\nLOG = []\n\n\n",
            "def _bump():\n    LOG.append(1)\n    return 1\n\n\n",
            "def main():\n    pass\n\n\n",
            "@lru_cache(maxsize=_bump())\ndef f():\n    pass\n\n\n",
            "class Snap:\n    first = LOG[0]\n",
        ),
    ),
];

#[test]
fn fix_keeps_what_the_module_does_at_import_time() {
    for (name, source) in IMPORT_TIME_CASES {
        let fixed = fix(extract_python, source);

        if is_installed("python3") {
            assert_eq!(import_outcome(&fixed), import_outcome(source), "{name}");
        }
        if fixed == source {
            assert!(messages(extract_python, source).is_empty(), "{name}");
        }
    }
}

#[test]
fn pure_decorated_class_still_moves_above_functions() {
    let source = concat!(
        "from dataclasses import dataclass\n\n\n",
        "def main():\n    pass\n\n\n",
        "@dataclass(frozen=True)\nclass C:\n    x: int = 1\n",
    );

    assert_in_order(&fix(extract_python, source), &["class C", "def main"]);
}

#[test]
fn globals_in_a_helper_called_at_import_time_makes_a_needed_move_unfixable() {
    let source = concat!(
        "def _h():\n    pass\n\n\ndef run():\n    pass\n\n\n",
        "def _install():\n    globals()['X'] = 1\n\n\n_install()\n",
    );

    assert!(refusal(extract_python, source).contains("globals"));
}

#[test]
fn globals_in_a_lambda_called_at_import_time_makes_a_needed_move_unfixable() {
    let source = concat!(
        "def _h():\n    pass\n\n\ndef run():\n    pass\n\n\n",
        "install = lambda: globals().update(X=1)\n\n\ninstall()\n",
    );

    assert!(refusal(extract_python, source).contains("globals"));
}

#[test]
fn calls_that_cannot_touch_the_module_namespace_do_not_block_fixing() {
    let source = concat!(
        "def _h():\n    pass\n\n\n",
        "def main(model, args):\n    model.eval()\n    print(vars(args))\n    return args.vars\n\n\n",
        "if __name__ == \"__main__\":\n    main(None, None)\n",
    );

    assert_in_order(&fix(extract_python, source), &["def main", "def _h"]);
}

#[test]
fn decorated_definition_moves_when_nothing_depends_on_its_position() {
    let source = "def _h():\n    pass\n\n\n@register\ndef run():\n    pass\n";

    assert_eq!(
        fix(extract_python, source),
        "@register\ndef run():\n    pass\n\n\ndef _h():\n    pass\n"
    );
}

#[test]
fn class_moves_across_independent_setup_code() {
    let source = "def run():\n    pass\n\n\nX = 1\n\n\nclass C:\n    pass\n";

    assert_eq!(
        fix(extract_python, source),
        "class C:\n    pass\n\n\nX = 1\n\n\ndef run():\n    pass\n"
    );
}

#[test]
fn class_body_reading_setup_keeps_the_class_below_it_and_is_not_reported() {
    let source = "def run():\n    pass\n\n\nX = 1\n\n\nclass C:\n    y = X\n";

    assert!(messages(extract_python, source).is_empty());
    assert_eq!(fix(extract_python, source), source);
}

#[test]
fn helper_used_by_a_decorator_argument_stays_above_its_user() {
    let source = concat!(
        "def _default():\n    return 1\n\n\n",
        "@command(default=_default())\ndef run():\n    pass\n\n\n",
        "def stop():\n    pass\n",
    );

    assert_eq!(
        fix(extract_python, source),
        concat!(
            "def stop():\n    pass\n\n\n",
            "def _default():\n    return 1\n\n\n",
            "@command(default=_default())\ndef run():\n    pass\n",
        )
    );
    assert_eq!(
        messages(extract_python, source),
        ["private helper _default precedes 1 public definition (line 10); move it below them"]
    );
}

#[test]
fn helper_called_through_a_function_at_import_time_stays_above_the_call() {
    let source = concat!(
        "def _h():\n    return 1\n\n\ndef build():\n    return _h()\n\n\n",
        "VALUE = build()\n\n\ndef run():\n    pass\n",
    );

    let fixed = fix(extract_python, source);

    assert_in_order(&fixed, &["def _h", "VALUE = build()"]);
    assert_in_order(&fixed, &["def build", "VALUE = build()"]);
}

#[test]
fn registration_decorators_keep_their_relative_order() {
    let source = concat!(
        "@app.command()\ndef _zeta():\n    pass\n\n\n",
        "@app.command()\ndef alpha():\n    pass\n\n\n",
        "def beta():\n    pass\n",
    );

    assert_in_order(&fix(extract_python, source), &["def _zeta", "def alpha"]);
    assert_eq!(
        messages(extract_python, source),
        ["private helper _zeta precedes 1 public definition (line 11); move it below them"]
    );
}

#[test]
fn pure_decorators_do_not_pin_order() {
    let source = concat!(
        "class C:\n    @property\n    def _x(self):\n        return 1\n\n",
        "    @property\n    def y(self):\n        return 2\n",
    );

    assert_in_order(&fix(extract_python, source), &["def y", "def _x"]);
}

#[test]
fn property_setter_stays_below_its_getter() {
    let source = concat!(
        "class C:\n",
        "    @property\n    def _value(self):\n        return 1\n\n",
        "    @_value.setter\n    def value(self, v):\n        pass\n\n",
        "    def run(self):\n        pass\n",
    );

    assert_in_order(&fix(extract_python, source), &["def run", "def _value", "def value("]);
}

#[test]
fn class_attribute_reading_a_method_keeps_the_method_above_it() {
    let source = concat!(
        "class C:\n    def _h(self):\n        pass\n\n    alias = _h\n\n",
        "    def run(self):\n        pass\n",
    );

    assert_in_order(&fix(extract_python, source), &["def _h", "alias = _h"]);
}

#[test]
fn main_guard_moves_to_the_end_and_keeps_its_dependencies_above() {
    let source = concat!(
        "def main():\n    _h()\n\n\n",
        "def _h():\n    pass\n\n\n",
        "if __name__ == \"__main__\":\n    main()\n\n\n",
        "def other():\n    pass\n",
    );

    assert_eq!(
        fix(extract_python, source),
        concat!(
            "def main():\n    _h()\n\n\n",
            "def other():\n    pass\n\n\n",
            "def _h():\n    pass\n\n\n",
            "if __name__ == \"__main__\":\n    main()\n",
        )
    );
}

#[test]
fn star_import_makes_a_needed_move_unfixable() {
    let source = "from os import *\n\n\ndef _h():\n    pass\n\n\ndef run():\n    pass\n";

    assert!(refusal(extract_python, source).contains("import *"));
}

#[test]
fn globals_at_import_time_makes_a_needed_move_unfixable() {
    let source = "def _h():\n    pass\n\n\ndef run():\n    pass\n\n\nglobals()['x'] = 1\n";

    assert!(refusal(extract_python, source).contains("globals"));
}

#[test]
fn python_setup_moves_with_the_comment_at_the_end_of_its_line() {
    let source = "def _h():\n    pass\n\n\nX = 1  # note\n\n\ndef run():\n    _h()\n";

    assert_eq!(
        fix(extract_python, source),
        "def run():\n    _h()\n\n\ndef _h():\n    pass\n\n\nX = 1  # note\n"
    );
}

#[test]
fn python_statements_that_share_a_line_move_together() {
    let source = "def _h():\n    pass\n\n\nX = 1; Y = 2;  # note\n\n\ndef run():\n    _h()\n";

    assert_eq!(
        fix(extract_python, source),
        "def run():\n    _h()\n\n\ndef _h():\n    pass\n\n\nX = 1; Y = 2;  # note\n"
    );
}

#[test]
fn python_statements_that_share_a_line_can_get_a_new_neighbor() {
    let source = concat!(
        "def _a():\n    pass\n\n\nX = 1; Y = 2\n\n\ndef _b():\n    pass\n\n\n",
        "def run():\n    _b()\n    _a()\n",
    );

    assert_eq!(
        fix(extract_python, source),
        concat!(
            "def run():\n    _b()\n    _a()\n\n\ndef _b():\n    pass\n\n\n",
            "def _a():\n    pass\n\n\nX = 1; Y = 2\n",
        )
    );
}

#[test]
fn python_comment_below_a_trailing_backslash_belongs_to_the_next_definition() {
    let source = "def _h():\n    pass\n\n\nX = 1 \\\n# about run\ndef run():\n    _h()\n";

    assert_eq!(
        fix(extract_python, source),
        "# about run\ndef run():\n    _h()\n\n\ndef _h():\n    pass\n\n\nX = 1 \\\n\n"
    );
}

#[test]
fn a_trailing_backslash_after_a_python_import_is_not_code() {
    assert!(messages(extract_python, "import os \\\n\nimport sys\n").is_empty());
}

#[test]
fn a_move_that_would_leave_invalid_python_is_refused() {
    // Without a final newline, a trailing backslash is only valid above another line.
    let source = "def _h():\n    pass\n\n\nX = 1 \\\n# about run\ndef run():\n    _h()";

    assert!(refusal(extract_python, source).contains("syntax error"));
}

#[test]
fn python_class_statements_that_share_a_line_stay_in_place() {
    let source = "class C:\n    x = 1; y = 2;\n\n    def _h(self): pass;\n\n    def run(self): pass;\n";

    assert_eq!(
        fix(extract_python, source),
        "class C:\n    x = 1; y = 2;\n\n    def run(self): pass;\n\n    def _h(self): pass;\n"
    );
}

#[test]
fn python_imports_that_share_a_line_are_not_a_finding() {
    assert!(messages(extract_python, "import os; import sys\n").is_empty());
}

#[test]
fn python_class_after_function_is_reported() {
    let source = "def run():\n    pass\n\n\nclass C:\n    pass\n";

    assert_eq!(messages(extract_python, source).len(), 1);
}

#[test]
fn python_public_method_after_private_is_fixed_inside_the_class() {
    let source = "class C:\n    def _h(self):\n        pass\n\n    def run(self):\n        pass\n";

    assert_eq!(
        fix(extract_python, source),
        "class C:\n    def run(self):\n        pass\n\n    def _h(self):\n        pass\n"
    );
}

#[test]
fn python_late_setup_after_private_helper_is_a_finding() {
    let source = "def _h():\n    pass\n\n\nX = 1\n\n\ndef run():\n    pass\n";

    assert_eq!(
        messages(extract_python, source),
        ["private helper _h precedes 1 public definition (line 8); move it below them"]
    );
}

#[test]
fn python_module_docstring_and_early_setup_are_not_findings() {
    let source = concat!(
        "\"\"\"Doc.\"\"\"\n\nimport os\n\nX = os.sep\n\n\n",
        "def run():\n    pass\n\n\ndef _h():\n    pass\n",
    );

    assert!(messages(extract_python, source).is_empty());
}

#[test]
fn python_import_below_code_is_reported_and_not_fixable() {
    let source = "def run():\n    pass\n\n\nimport os\n";

    assert_eq!(
        messages(extract_python, source),
        ["import appears after module code at line 1; move it up"]
    );
    refusal(extract_python, source);
}

#[test]
fn cli_fixes_a_decorated_python_definition() {
    let directory = tempfile::tempdir().unwrap();
    fs::create_dir(directory.path().join(".git")).unwrap();
    let target = directory.path().join("mod.py");
    fs::write(&target, "def _h():\n    pass\n\n\n@register\ndef run():\n    pass\n").unwrap();

    assert_eq!(conga(&["--fix"], &target).code, Some(0));

    assert!(fs::read_to_string(&target).unwrap().starts_with("@register"));
}

/// The import-time result of a module: the error it raises, or the LOG it builds.
fn import_outcome(source: &str) -> String {
    let runner = concat!(
        "import runpy, sys\n",
        "try:\n",
        "    print(repr(runpy.run_path(sys.argv[1]).get('LOG')))\n",
        "except (AttributeError, IndexError, KeyError, NameError) as error:\n",
        "    print(type(error).__name__)\n",
    );
    let directory = tempfile::tempdir().unwrap();
    let module = directory.path().join("m.py");
    fs::write(&module, source).unwrap();
    let done = Command::new("python3")
        .args(["-c", runner])
        .arg(&module)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
    String::from_utf8(done.stdout).unwrap()
}
