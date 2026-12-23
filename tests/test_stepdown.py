"""Behavior tests for the stepdown rule: private helpers follow their first caller, depth-first."""

from pathlib import Path

from conga.findings import layout_findings
from conga.fix import fixed_source
from conga.languages.go import extract_go
from conga.languages.python import extract_python
from conga.model import Rule

WITHOUT_STEPDOWN: frozenset[Rule] = frozenset({"kind", "visibility", "setup", "constructor"})


def go_fix(source: str) -> str:
    return fixed_source(source.encode(), extract_go).decode()


def py_fix(source: str) -> str:
    return fixed_source(source.encode(), extract_python).decode()


def order(text: str, *names: str) -> list[str]:
    return sorted(names, key=text.index)


GO_HELPERS = (
    "package p\n\n"
    "func Run() error {\n\tdata := load()\n\treturn save(normalize(data))\n}\n\n"
    "func Validate() error {\n\treturn check()\n}\n\n"
    "func save(d int) error { return nil }\n\n"
    "func check() error { return nil }\n\n"
    "func normalize(d int) int { return trim(d) }\n\n"
    "func load() int { return 0 }\n\n"
    "func trim(d int) int { return d }\n"
)


def test_go_helpers_follow_their_first_caller_depth_first():
    fixed = go_fix(GO_HELPERS)

    assert order(
        fixed, "func Run", "func Validate", "func load", "func save", "func normalize", "func trim", "func check"
    ) == [
        "func Run",
        "func Validate",
        "func load",
        "func save",
        "func normalize",
        "func trim",
        "func check",
    ]
    assert go_fix(fixed) == fixed


def test_out_of_order_helpers_are_reported():
    messages = [finding.message for finding in layout_findings(Path("p.go"), extract_go(GO_HELPERS.encode()))]

    assert messages == ["2 private helpers (check, load) are out of call order; move each below its first caller"]


def test_stepdown_can_be_turned_off():
    assert fixed_source(GO_HELPERS.encode(), extract_go, WITHOUT_STEPDOWN).decode() == GO_HELPERS
    assert layout_findings(Path("p.go"), extract_go(GO_HELPERS.encode()), WITHOUT_STEPDOWN) == []


def test_go_helper_called_only_from_a_method_follows_call_order():
    source = (
        "package p\n\n"
        "type T struct{}\n\n"
        "func (t T) Run() { second(); first() }\n\n"
        "func first() {}\n\n"
        "func second() {}\n"
    )

    fixed = go_fix(source)

    assert fixed.index("func second") < fixed.index("func first")


def test_helper_shared_by_two_callers_follows_the_first():
    source = (
        "def run():\n    _b()\n    _shared()\n\n\n"
        "def stop():\n    _shared()\n\n\n"
        "def _shared():\n    pass\n\n\n"
        "def _b():\n    pass\n"
    )

    fixed = py_fix(source)

    assert order(fixed, "def _b", "def _shared") == ["def _b", "def _shared"]


def test_moved_definitions_keep_formatter_blank_lines():
    source = "def _helper():\n    return 1\n\n\nA = 1\nB = 2\n\n\ndef run():\n    return _helper()\n"

    fixed = py_fix(source)

    assert fixed == "def run():\n    return _helper()\n\n\ndef _helper():\n    return 1\n\n\nA = 1\nB = 2\n"
    assert py_fix(fixed) == fixed


def test_moved_definitions_widen_tight_gaps():
    source = (
        "def _a():\n    return 1\n\n\n"
        "X = 1\nY = 2\n\n\n"
        "def _b():\n    return 2\n\n\n"
        "def run():\n    return _b() + _a()\n"
    )

    fixed = py_fix(source)

    assert fixed == (
        "def run():\n    return _b() + _a()\n\n\n"
        "def _b():\n    return 2\n\n\n"
        "def _a():\n    return 1\n\n\n"
        "X = 1\nY = 2\n"
    )
    assert py_fix(fixed) == fixed


def test_moved_compound_statements_widen_tight_gaps():
    source = (
        "def _h():\n    pass\n\n\n"
        "if A:\n\n    def g():\n        pass\n\n\n"
        "def _k():\n    pass\n\n\n"
        "B = 2\nC = 3\n\n\n"
        "def run():\n    _k()\n    _h()\n"
    )

    fixed = py_fix(source)

    assert fixed == (
        "def run():\n    _k()\n    _h()\n\n\n"
        "def _k():\n    pass\n\n\n"
        "def _h():\n    pass\n\n\n"
        "if A:\n\n    def g():\n        pass\n\n\n"
        "B = 2\nC = 3\n"
    )
    assert py_fix(fixed) == fixed


def test_mutually_recursive_helpers_stay_together():
    source = "def run():\n    _b()\n\n\ndef _other():\n    pass\n\n\ndef _a():\n    _b()\n\n\ndef _b():\n    _a()\n"

    fixed = py_fix(source)

    assert order(fixed, "def _a", "def _b", "def _other") == ["def _b", "def _a", "def _other"]


def test_python_private_methods_follow_their_caller():
    source = (
        "class C:\n"
        "    def run(self):\n        self._second()\n        self._first()\n\n"
        "    def _first(self):\n        pass\n\n"
        "    def _second(self):\n        pass\n"
    )

    fixed = py_fix(source)

    assert fixed.index("def _second") < fixed.index("def _first")
    assert [finding.message for finding in layout_findings(Path("m.py"), extract_python(source.encode()))] == [
        "1 private method of C (_first) is out of call order; move it below its first caller"
    ]


def test_import_time_dependency_wins_over_stepdown():
    source = (
        "def run():\n    _late()\n    _early()\n\n\n"
        "def _early():\n    return 1\n\n\n"
        "VALUE = _early()\n\n\n"
        "def _late():\n    pass\n"
    )

    fixed = py_fix(source)

    assert fixed.index("def _early") < fixed.index("VALUE = _early()")
