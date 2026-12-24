//! The stepdown rule: private helpers follow their first caller, depth-first.

use conga::languages::go::extract_go;
use conga::languages::python::extract_python;
use conga::model::{Extractor, Rule, Rules};

use crate::support::{assert_in_order, fix, fix_with, messages, messages_with};

const GO_HELPERS: &str = concat!(
    "package p\n\n",
    "func Run() error {\n\tdata := load()\n\treturn save(normalize(data))\n}\n\n",
    "func Validate() error {\n\treturn check()\n}\n\n",
    "func save(d int) error { return nil }\n\n",
    "func check() error { return nil }\n\n",
    "func normalize(d int) int { return trim(d) }\n\n",
    "func load() int { return 0 }\n\n",
    "func trim(d int) int { return d }\n",
);

const STEPDOWN_AFTER_OTHER_MOVES: [(&str, Extractor, &str); 4] = [
    (
        "python class below a caller",
        extract_python,
        concat!(
            "def run():\n    _a()\n\n\n",
            "class C:\n    def go(self):\n        _b()\n\n\n",
            "def _b():\n    pass\n\n\n",
            "def _a():\n    pass\n",
        ),
    ),
    (
        "python class whose methods reorder",
        extract_python,
        concat!(
            "class C:\n    def _p(self):\n        _b()\n\n    def go(self):\n        _a()\n\n\n",
            "def _a():\n    pass\n\n\n",
            "def _b():\n    pass\n",
        ),
    ),
    (
        "python decorated class that moves down",
        extract_python,
        concat!(
            "def _a():\n    pass\n\n\n",
            "def _register(cls):\n    return cls\n\n\n",
            "@_register\nclass C:\n    def go(self):\n        _a()\n\n\n",
            "def f():\n    pass\n",
        ),
    ),
    (
        "go constructor below a method",
        extract_go,
        concat!(
            "package p\n\n",
            "type T struct{}\n\n",
            "func (t T) A() { helperB() }\n\n",
            "func NewT() *T { helperA(); return &T{} }\n\n",
            "func helperB() {}\n\n",
            "func helperA() {}\n",
        ),
    ),
];

#[test]
fn stepdown_fix_settles_when_other_moves_change_caller_order() {
    for (name, extract, source) in STEPDOWN_AFTER_OTHER_MOVES {
        let fixed = fix(extract, source);

        assert!(messages(extract, &fixed).is_empty(), "{name}");
        assert_eq!(fix(extract, &fixed), fixed, "{name}");
    }
}

#[test]
fn stepdown_findings_match_the_helper_moves_fix_makes() {
    for (name, extract, source) in STEPDOWN_AFTER_OTHER_MOVES {
        let fixed = fix(extract, source);
        let mut helpers = vec!["def _a(", "def _b(", "def _register(", "func helperA(", "func helperB("];
        helpers.retain(|helper| source.contains(helper));
        let order_in = |text: &str| {
            let mut order = helpers.clone();
            order.sort_by_key(|helper| text.find(helper));
            order
        };

        let found = messages(extract, source);
        let reported = found.iter().any(|message| message.contains("out of call order"));

        assert_eq!(reported, order_in(source) != order_in(&fixed), "{name}");
    }
}

#[test]
fn go_helpers_follow_their_first_caller_depth_first() {
    let fixed = fix(extract_go, GO_HELPERS);

    assert_in_order(
        &fixed,
        &[
            "func Run",
            "func Validate",
            "func load",
            "func save",
            "func normalize",
            "func trim",
            "func check",
        ],
    );
    assert_eq!(fix(extract_go, &fixed), fixed);
}

#[test]
fn out_of_order_helpers_are_reported() {
    assert_eq!(
        messages(extract_go, GO_HELPERS),
        ["2 private helpers (check, load) are out of call order; move each below its first caller"]
    );
}

#[test]
fn stepdown_can_be_turned_off() {
    let rules = Rules::from([Rule::Kind, Rule::Visibility, Rule::Setup, Rule::Constructor]);

    assert_eq!(fix_with(extract_go, GO_HELPERS, &rules), GO_HELPERS);
    assert!(messages_with(extract_go, GO_HELPERS, &rules).is_empty());
}

#[test]
fn go_helper_called_only_from_a_method_follows_call_order() {
    let source = concat!(
        "package p\n\n",
        "type T struct{}\n\n",
        "func (t T) Run() { second(); first() }\n\n",
        "func first() {}\n\n",
        "func second() {}\n",
    );

    assert_in_order(&fix(extract_go, source), &["func second", "func first"]);
}

#[test]
fn helper_shared_by_two_callers_follows_the_first() {
    let source = concat!(
        "def run():\n    _b()\n    _shared()\n\n\n",
        "def stop():\n    _shared()\n\n\n",
        "def _shared():\n    pass\n\n\n",
        "def _b():\n    pass\n",
    );

    assert_in_order(&fix(extract_python, source), &["def _b", "def _shared"]);
}

#[test]
fn moved_definitions_keep_formatter_blank_lines() {
    let source = "def _helper():\n    return 1\n\n\nA = 1\nB = 2\n\n\ndef run():\n    return _helper()\n";

    let fixed = fix(extract_python, source);

    assert_eq!(
        fixed,
        "def run():\n    return _helper()\n\n\ndef _helper():\n    return 1\n\n\nA = 1\nB = 2\n"
    );
    assert_eq!(fix(extract_python, &fixed), fixed);
}

#[test]
fn moved_definitions_widen_tight_gaps() {
    let source = concat!(
        "def _a():\n    return 1\n\n\n",
        "X = 1\nY = 2\n\n\n",
        "def _b():\n    return 2\n\n\n",
        "def run():\n    return _b() + _a()\n",
    );

    let fixed = fix(extract_python, source);

    assert_eq!(
        fixed,
        concat!(
            "def run():\n    return _b() + _a()\n\n\n",
            "def _b():\n    return 2\n\n\n",
            "def _a():\n    return 1\n\n\n",
            "X = 1\nY = 2\n",
        )
    );
    assert_eq!(fix(extract_python, &fixed), fixed);
}

#[test]
fn moved_compound_statements_widen_tight_gaps() {
    let source = concat!(
        "def _h():\n    pass\n\n\n",
        "if A:\n\n    def g():\n        pass\n\n\n",
        "def _k():\n    pass\n\n\n",
        "B = 2\nC = 3\n\n\n",
        "def run():\n    _k()\n    _h()\n",
    );

    let fixed = fix(extract_python, source);

    assert_eq!(
        fixed,
        concat!(
            "def run():\n    _k()\n    _h()\n\n\n",
            "def _k():\n    pass\n\n\n",
            "def _h():\n    pass\n\n\n",
            "if A:\n\n    def g():\n        pass\n\n\n",
            "B = 2\nC = 3\n",
        )
    );
    assert_eq!(fix(extract_python, &fixed), fixed);
}

#[test]
fn mutually_recursive_helpers_stay_together() {
    let source = concat!(
        "def run():\n    _b()\n\n\ndef _other():\n    pass\n\n\n",
        "def _a():\n    _b()\n\n\ndef _b():\n    _a()\n",
    );

    assert_in_order(&fix(extract_python, source), &["def _b", "def _a", "def _other"]);
}

#[test]
fn helpers_that_share_a_name_move_together() {
    let source = concat!(
        "def run():\n    _b()\n    _a(1)\n\n\n",
        "@overload\ndef _a(x: int): ...\n\n\n@overload\ndef _a(x: str): ...\n\n\ndef _a(x):\n    _c()\n\n\n",
        "def _b():\n    pass\n\n\ndef _c():\n    pass\n",
    );

    let fixed = fix(extract_python, source);

    assert_in_order(
        &fixed,
        &["def _b", "def _a(x: int)", "def _a(x: str)", "def _a(x):", "def _c"],
    );
    assert_eq!(fix(extract_python, &fixed), fixed);
}

#[test]
fn separated_helpers_that_share_a_name_are_brought_together() {
    let source = concat!(
        "def run():\n    _a()\n\n\n",
        "def _a():\n    _b()\n\n\ndef _b():\n    pass\n\n\ndef _a():\n    _c()\n\n\ndef _c():\n    pass\n",
    );

    let fixed = fix(extract_python, source);

    assert_in_order(
        &fixed,
        &["def _a():\n    _b()", "def _a():\n    _c()", "def _b", "def _c"],
    );
    assert_eq!(fix(extract_python, &fixed), fixed);
}

#[test]
fn python_private_methods_follow_their_caller() {
    let source = concat!(
        "class C:\n",
        "    def run(self):\n        self._second()\n        self._first()\n\n",
        "    def _first(self):\n        pass\n\n",
        "    def _second(self):\n        pass\n",
    );

    assert_in_order(&fix(extract_python, source), &["def _second", "def _first"]);
    assert_eq!(
        messages(extract_python, source),
        ["1 private method of C (_first) is out of call order; move it below its first caller"]
    );
}

#[test]
fn import_time_dependency_wins_over_stepdown() {
    let source = concat!(
        "def run():\n    _late()\n    _early()\n\n\n",
        "def _early():\n    return 1\n\n\n",
        "VALUE = _early()\n\n\n",
        "def _late():\n    pass\n",
    );

    assert_in_order(&fix(extract_python, source), &["def _early", "VALUE = _early()"]);
}
