"""Behavior tests that --fix keeps what a Python module does at import time, and that check and fix agree."""

from pathlib import Path
import runpy

import pytest

from conga.findings import layout_findings
from conga.fix import Unfixable, fixed_source
from conga.languages.go import extract_go
from conga.languages.python import extract_python


def py_fix(source: str) -> str:
    return fixed_source(source.encode(), extract_python).decode()


def go_fix(source: str) -> str:
    return fixed_source(source.encode(), extract_go).decode()


def findings(extract, source: str) -> list[str]:
    return [finding.message for finding in layout_findings(Path("m"), extract(source.encode()))]


def outcome(directory: Path, source: str) -> object:
    """The import-time result of a module: the error it raises, or the LOG it builds."""
    module = directory / f"m{len(list(directory.iterdir()))}.py"
    module.write_text(source)
    try:
        namespace = runpy.run_path(str(module))
    except (AttributeError, IndexError, KeyError, NameError) as error:
        return type(error).__name__
    return namespace.get("LOG")


IMPORT_TIME_CASES = {
    "subscript assignment": (
        'ENV = {}\n\n\ndef main():\n    pass\n\n\nENV["TOKEN"] = "x"\n\n\nclass Settings:\n    token = ENV["TOKEN"]\n'
    ),
    "attribute assignment": (
        "class _State:\n    pass\n\n\nSTATE = _State()\n\n\ndef main():\n    pass\n\n\n"
        'STATE.token = "x"\n\n\n'
        "class Settings:\n    token = STATE.token\n"
    ),
    "mutating call": (
        "STATE = {}\n\n\ndef main():\n    pass\n\n\n"
        'STATE.update(token="x")\n\n\n'
        'class Settings:\n    token = STATE["token"]\n'
    ),
    "call order with a class body": (
        'LOG = []\n\n\ndef main():\n    pass\n\n\nLOG.append("setup")\n\n\nclass C:\n    a = LOG.append("class")\n'
    ),
    "call order with a registration decorator": (
        "LOG = []\n\n\ndef register(fn):\n    LOG.append(fn.__name__)\n    return fn\n\n\n"
        "def start():\n    LOG.append('start')\n\n\n"
        "def _h():\n    pass\n\n\n"
        "start()\n\n\n"
        "@register\ndef run():\n    pass\n"
    ),
    "global written by a helper called at import time": (
        "def main():\n    pass\n\n\n"
        "def _setup():\n    global CONFIG\n    CONFIG = 1\n\n\n"
        "_setup()\n\n\n"
        "class C:\n    x = CONFIG\n"
    ),
    "decorator that instantiates the class": (
        "LOG = []\n\n\ndef singleton(cls):\n    LOG.append(cls().x)\n    return cls\n\n\n"
        "def main():\n    pass\n\n\n"
        "def _load():\n    return 1\n\n\n"
        "@singleton\nclass Config:\n    def __init__(self):\n        self.x = _load()\n"
    ),
    "deletion of several items": (
        'LOG = {"a": 1, "b": 2}\n\n\ndef main():\n    pass\n\n\n'
        'del LOG["a"], LOG["b"]\n\n\n'
        'class C:\n    x = LOG["a"]\n'
    ),
    "call in a pure decorator's arguments": (
        "from functools import lru_cache\n\nLOG = []\n\n\n"
        "def _bump():\n    LOG.append(1)\n    return 1\n\n\n"
        "def main():\n    pass\n\n\n"
        "@lru_cache(maxsize=_bump())\ndef f():\n    pass\n\n\n"
        "class Snap:\n    first = LOG[0]\n"
    ),
}


@pytest.mark.parametrize("source", IMPORT_TIME_CASES.values(), ids=IMPORT_TIME_CASES.keys())
def test_fix_keeps_what_the_module_does_at_import_time(tmp_path: Path, source: str):
    fixed = py_fix(source)

    assert outcome(tmp_path, fixed) == outcome(tmp_path, source)
    if fixed == source:
        assert findings(extract_python, source) == []


def test_pure_decorated_class_still_moves_above_functions():
    source = (
        "from dataclasses import dataclass\n\n\n"
        "def main():\n    pass\n\n\n"
        "@dataclass(frozen=True)\nclass C:\n    x: int = 1\n"
    )

    fixed = py_fix(source)

    assert fixed.index("class C") < fixed.index("def main")


def test_globals_in_a_helper_called_at_import_time_makes_a_needed_move_unfixable():
    source = (
        "def _h():\n    pass\n\n\ndef run():\n    pass\n\n\ndef _install():\n    globals()['X'] = 1\n\n\n_install()\n"
    )

    with pytest.raises(Unfixable, match="globals"):
        py_fix(source)


def test_calls_that_cannot_touch_the_module_namespace_do_not_block_fixing():
    source = (
        "def _h():\n    pass\n\n\n"
        "def main(model, args):\n    model.eval()\n    print(vars(args))\n    return args.vars\n\n\n"
        'if __name__ == "__main__":\n    main(None, None)\n'
    )

    fixed = py_fix(source)

    assert fixed.index("def main") < fixed.index("def _h")


STEPDOWN_AFTER_OTHER_MOVES = {
    "python class below a caller": (
        extract_python,
        (
            "def run():\n    _a()\n\n\n"
            "class C:\n    def go(self):\n        _b()\n\n\n"
            "def _b():\n    pass\n\n\n"
            "def _a():\n    pass\n"
        ),
    ),
    "python class whose methods reorder": (
        extract_python,
        (
            "class C:\n    def _p(self):\n        _b()\n\n    def go(self):\n        _a()\n\n\n"
            "def _a():\n    pass\n\n\n"
            "def _b():\n    pass\n"
        ),
    ),
    "python decorated class that moves down": (
        extract_python,
        (
            "def _a():\n    pass\n\n\n"
            "def _register(cls):\n    return cls\n\n\n"
            "@_register\nclass C:\n    def go(self):\n        _a()\n\n\n"
            "def f():\n    pass\n"
        ),
    ),
    "go constructor below a method": (
        extract_go,
        (
            "package p\n\n"
            "type T struct{}\n\n"
            "func (t T) A() { helperB() }\n\n"
            "func NewT() *T { helperA(); return &T{} }\n\n"
            "func helperB() {}\n\n"
            "func helperA() {}\n"
        ),
    ),
}


@pytest.mark.parametrize(
    ("extract", "source"), STEPDOWN_AFTER_OTHER_MOVES.values(), ids=STEPDOWN_AFTER_OTHER_MOVES.keys()
)
def test_stepdown_fix_settles_when_other_moves_change_caller_order(extract, source: str):
    fixed = fixed_source(source.encode(), extract).decode()

    assert findings(extract, fixed) == []
    assert fixed_source(fixed.encode(), extract).decode() == fixed


@pytest.mark.parametrize(
    ("extract", "source"), STEPDOWN_AFTER_OTHER_MOVES.values(), ids=STEPDOWN_AFTER_OTHER_MOVES.keys()
)
def test_stepdown_findings_match_the_helper_moves_fix_makes(extract, source: str):
    fixed = fixed_source(source.encode(), extract).decode()
    keyword = "func" if extract is extract_go else "def"
    helpers = [f"{keyword} {name}(" for name in ("_a", "_b", "_register", "helperA", "helperB")]
    helpers = [helper for helper in helpers if helper in source]

    reported = any("out of call order" in message for message in findings(extract, source))

    assert reported == (sorted(helpers, key=source.index) != sorted(helpers, key=fixed.index))


GO_CONSTRUCTOR_CASES = {
    "non-struct type": (
        'type Kind string\n\nfunc (k Kind) S() string { return string(k) }\n\nfunc NewKind() Kind { return "" }\n',
        True,
    ),
    "three results": (
        "type T struct{}\n\nfunc (t *T) M() {}\n\nfunc NewT() (*T, int, error) { return nil, 0, nil }\n",
        True,
    ),
    "generic type": (
        "type T[K any] struct{}\n\nfunc (t *T[K]) M() {}\n\nfunc NewT[K any]() *T[K] { return nil }\n",
        False,
    ),
    "bare New": (
        "type T struct{}\n\nfunc (t *T) M() {}\n\nfunc New() *T { return nil }\n",
        False,
    ),
}


@pytest.mark.parametrize(("body", "is_constructor"), GO_CONSTRUCTOR_CASES.values(), ids=GO_CONSTRUCTOR_CASES.keys())
def test_go_constructors_match_funcorder(body: str, *, is_constructor: bool):
    source = "package p\n\n" + body

    fixed = go_fix(source)

    if is_constructor:
        assert fixed.index("func New") < fixed.index(") M(" if ") M(" in fixed else ") S(")
    else:
        assert fixed == source
