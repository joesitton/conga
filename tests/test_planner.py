"""Behavior tests for dependency-aware reordering: Python import-time dependencies and side effects."""

from pathlib import Path

import pytest

from conga.cli import main
from conga.findings import layout_findings
from conga.fix import Unfixable, fixed_source
from conga.languages.go import extract_go
from conga.languages.python import extract_python


def fix(source: str) -> str:
    return fixed_source(source.encode(), extract_python).decode()


def findings(source: str) -> list[str]:
    return [finding.message for finding in layout_findings(Path("m.py"), extract_python(source.encode()))]


def test_decorated_definition_moves_when_nothing_depends_on_its_position():
    source = "def _h():\n    pass\n\n\n@register\ndef run():\n    pass\n"

    assert fix(source) == "@register\ndef run():\n    pass\n\n\ndef _h():\n    pass\n"


def test_class_moves_across_independent_setup_code():
    source = "def run():\n    pass\n\n\nX = 1\n\n\nclass C:\n    pass\n"

    assert fix(source) == "class C:\n    pass\n\n\nX = 1\n\n\ndef run():\n    pass\n"


def test_class_body_reading_setup_keeps_the_class_below_it_and_is_not_reported():
    source = "def run():\n    pass\n\n\nX = 1\n\n\nclass C:\n    y = X\n"

    assert findings(source) == []
    assert fix(source) == source


def test_helper_used_by_a_decorator_argument_stays_above_its_user():
    source = (
        "def _default():\n    return 1\n\n\n"
        "@command(default=_default())\ndef run():\n    pass\n\n\n"
        "def stop():\n    pass\n"
    )

    assert fix(source) == (
        "def stop():\n    pass\n\n\n"
        "def _default():\n    return 1\n\n\n"
        "@command(default=_default())\ndef run():\n    pass\n"
    )
    assert findings(source) == ["private helper _default precedes 1 public definition (line 10); move it below them"]


def test_helper_called_through_a_function_at_import_time_stays_above_the_call():
    source = (
        "def _h():\n    return 1\n\n\ndef build():\n    return _h()\n\n\nVALUE = build()\n\n\ndef run():\n    pass\n"
    )

    fixed = fix(source)

    assert fixed.index("def _h") < fixed.index("VALUE = build()")
    assert fixed.index("def build") < fixed.index("VALUE = build()")


def test_registration_decorators_keep_their_relative_order():
    source = (
        "@app.command()\ndef _zeta():\n    pass\n\n\n"
        "@app.command()\ndef alpha():\n    pass\n\n\n"
        "def beta():\n    pass\n"
    )

    fixed = fix(source)

    assert fixed.index("def _zeta") < fixed.index("def alpha")
    assert findings(source) == ["private helper _zeta precedes 1 public definition (line 11); move it below them"]


def test_pure_decorators_do_not_pin_order():
    source = "class C:\n    @property\n    def _x(self):\n        return 1\n\n    @property\n    def y(self):\n        return 2\n"

    fixed = fix(source)

    assert fixed.index("def y") < fixed.index("def _x")


def test_property_setter_stays_below_its_getter():
    source = (
        "class C:\n"
        "    @property\n    def _value(self):\n        return 1\n\n"
        "    @_value.setter\n    def value(self, v):\n        pass\n\n"
        "    def run(self):\n        pass\n"
    )

    fixed = fix(source)

    assert fixed.index("def _value") < fixed.index("def value(")
    assert fixed.index("def run") < fixed.index("def _value")


def test_class_attribute_reading_a_method_keeps_the_method_above_it():
    source = "class C:\n    def _h(self):\n        pass\n\n    alias = _h\n\n    def run(self):\n        pass\n"

    fixed = fix(source)

    assert fixed.index("def _h") < fixed.index("alias = _h")


def test_main_guard_moves_to_the_end_and_keeps_its_dependencies_above():
    source = (
        "def main():\n    _h()\n\n\n"
        "def _h():\n    pass\n\n\n"
        'if __name__ == "__main__":\n    main()\n\n\n'
        "def other():\n    pass\n"
    )

    assert fix(source) == (
        "def main():\n    _h()\n\n\n"
        "def other():\n    pass\n\n\n"
        "def _h():\n    pass\n\n\n"
        'if __name__ == "__main__":\n    main()\n'
    )


def test_star_import_makes_a_needed_move_unfixable():
    source = "from os import *\n\n\ndef _h():\n    pass\n\n\ndef run():\n    pass\n"

    with pytest.raises(Unfixable, match="import \\*"):
        fix(source)


def test_globals_at_import_time_makes_a_needed_move_unfixable():
    source = "def _h():\n    pass\n\n\ndef run():\n    pass\n\n\nglobals()['x'] = 1\n"

    with pytest.raises(Unfixable, match="globals"):
        fix(source)


def test_go_inits_and_vars_keep_their_relative_order():
    source = (
        "package p\n\n"
        "func init() { a() }\n\n"
        "var second = b()\n\n"
        "func init() { c() }\n\n"
        "var first = d()\n\n"
        "func A() {}\n"
    )

    fixed = fixed_source(source.encode(), extract_go).decode()

    assert fixed.index("var second") < fixed.index("var first")
    assert fixed.index("init() { a() }") < fixed.index("init() { c() }")


def test_cli_fixes_a_decorated_python_definition(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    (tmp_path / ".git").mkdir()
    target = tmp_path / "mod.py"
    target.write_text("def _h():\n    pass\n\n\n@register\ndef run():\n    pass\n")

    with pytest.raises(SystemExit) as result:
        main(["--fix", str(target)])

    assert result.value.code == 0
    assert target.read_text().startswith("@register")
    capsys.readouterr()
