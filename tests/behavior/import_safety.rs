//! A fix keeps what a Python module does at import time, and check and fix agree.

use std::fs;
use std::process::Command;

use conga::languages::go::extract_go;
use conga::languages::python::extract_python;
use conga::model::Extractor;

use crate::support::{assert_in_order, fix, is_installed, messages, refusal};

const IMPORT_TIME_CASES: [(&str, &str); 9] = [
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
fn calls_that_cannot_touch_the_module_namespace_do_not_block_fixing() {
    let source = concat!(
        "def _h():\n    pass\n\n\n",
        "def main(model, args):\n    model.eval()\n    print(vars(args))\n    return args.vars\n\n\n",
        "if __name__ == \"__main__\":\n    main(None, None)\n",
    );

    assert_in_order(&fix(extract_python, source), &["def main", "def _h"]);
}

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
fn go_constructors_match_funcorder() {
    let constructors = [
        concat!(
            "package p\n\ntype Kind string\n\nfunc (k Kind) M() string { return string(k) }\n\n",
            "func NewKind() Kind { return \"\" }\n",
        ),
        concat!(
            "package p\n\ntype T struct{}\n\nfunc (t *T) M() {}\n\n",
            "func NewT() (*T, int, error) { return nil, 0, nil }\n",
        ),
    ];
    let others = [
        // Generic type.
        "package p\n\ntype T[K any] struct{}\n\nfunc (t *T[K]) M() {}\n\nfunc NewT[K any]() *T[K] { return nil }\n",
        // Bare New.
        "package p\n\ntype T struct{}\n\nfunc (t *T) M() {}\n\nfunc New() *T { return nil }\n",
    ];

    for source in constructors {
        assert_in_order(&fix(extract_go, source), &["func New", ") M("]);
    }
    for source in others {
        assert_eq!(fix(extract_go, source), source);
    }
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
