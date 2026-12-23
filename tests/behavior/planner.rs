//! Dependency-aware reordering: Python import-time dependencies and side effects.

use std::fs;

use conga::languages::go::extract_go;
use conga::languages::python::extract_python;

use crate::support::{assert_in_order, conga, fix, messages, refusal};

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
fn go_inits_and_vars_keep_their_relative_order() {
    let source = concat!(
        "package p\n\n",
        "func init() { a() }\n\n",
        "var second = b()\n\n",
        "func init() { c() }\n\n",
        "var first = d()\n\n",
        "func A() {}\n",
    );

    let fixed = fix(extract_go, source);

    assert_in_order(&fixed, &["var second", "var first"]);
    assert_in_order(&fixed, &["init() { a() }", "init() { c() }"]);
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
