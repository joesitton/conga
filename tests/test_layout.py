"""Behavior tests for the declaration-order checker and fixer."""

from pathlib import Path
import shutil
import subprocess

import pytest

from conga.cli import main
from conga.findings import layout_findings
from conga.fix import Unfixable, fixed_source
from conga.languages.go import extract_go
from conga.languages.javascript import extract_typescript
from conga.languages.python import extract_python

PATH = Path("sample")


def messages(extract, source: str) -> list[str]:
    return [finding.message for finding in layout_findings(PATH, extract(source.encode()))]


def test_go_cascade_is_reported_once_with_the_move_to_make():
    source = "package p\n\nfunc helper() {}\n\nfunc A() {}\n\nfunc B() {}\n\nfunc C() {}\n"

    found = messages(extract_go, source)

    assert found == ["private helper helper precedes 3 public definitions (lines 5-9); move it below them"]


def test_go_type_after_function_and_after_helper_is_one_finding():
    source = "package p\n\nfunc helper() {}\n\ntype T struct{}\n"

    found = messages(extract_go, source)

    assert len(found) == 1
    assert "type" in found[0]


def test_go_fix_moves_helper_with_its_doc_comment_and_is_idempotent():
    source = "package p\n\n// helper does work.\nfunc helper() {}\n\n// A is public.\nfunc A() {}\n"

    fixed = fixed_source(source.encode(), extract_go).decode()

    assert fixed == "package p\n\n// A is public.\nfunc A() {}\n\n// helper does work.\nfunc helper() {}\n"
    assert fixed_source(fixed.encode(), extract_go).decode() == fixed


def test_go_section_banner_moves_with_its_declaration():
    source = "package p\n\n// ---- helper ----\n\nfunc helper() {}\n\n// ---- A ----\n\nfunc A() {}\n"

    fixed = fixed_source(source.encode(), extract_go).decode()

    assert (
        fixed.index("---- A ----")
        < fixed.index("func A")
        < fixed.index("---- helper ----")
        < fixed.index("func helper")
    )


def test_go_init_must_come_last_and_private_helpers_precede_it():
    source = "package p\n\nfunc init() {}\n\nfunc A() {}\n\nfunc helper() {}\n"

    fixed = fixed_source(source.encode(), extract_go).decode()

    assert fixed.index("func A") < fixed.index("func helper") < fixed.index("func init")


def test_go_methods_are_ordered_per_receiver():
    source = "package p\n\ntype T struct{}\n\nfunc (T) helper() {}\n\nfunc (T) Run() {}\n"

    fixed = fixed_source(source.encode(), extract_go).decode()

    assert fixed.index("Run") < fixed.index("helper")


GO_KIND_DISORDER = (
    "package p\n\n"
    "func A() {}\n\n"
    "// Limit caps work.\n"
    "const Limit = 1\n\n"
    "type T struct{}\n\n"
    "func (T) Run() {}\n\n"
    "var registry = map[string]int{}\n\n"
    "func helper() {}\n"
)


def test_go_fix_orders_declaration_kinds_and_keeps_function_order():
    fixed = fixed_source(GO_KIND_DISORDER.encode(), extract_go).decode()

    order = ["type T", "// Limit", "const Limit", "var registry", "func A", "func (T) Run", "func helper"]
    assert [fixed.index(marker) for marker in order] == sorted(fixed.index(marker) for marker in order)
    assert fixed_source(fixed.encode(), extract_go).decode() == fixed


def test_go_kind_order_is_fix_only_and_not_reported(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    target = tmp_path / "kinds.go"
    target.write_text("package p\n\nfunc A() {}\n\nconst Limit = 1\n")

    with pytest.raises(SystemExit) as check:
        main([str(target)])
    assert check.value.code == 0

    with pytest.raises(SystemExit) as fix:
        main(["--fix", str(target)])
    assert fix.value.code == 0
    assert target.read_text() == "package p\n\nconst Limit = 1\n\nfunc A() {}\n"
    capsys.readouterr()


@pytest.mark.skipif(shutil.which("golangci-lint") is None, reason="golangci-lint is not installed")
def test_go_fix_output_satisfies_decorder(tmp_path: Path):
    (tmp_path / "go.mod").write_text("module example.com/p\n\ngo 1.24\n")
    (tmp_path / "p.go").write_text(fixed_source(GO_KIND_DISORDER.encode(), extract_go).decode())
    (tmp_path / ".golangci.yml").write_text(
        'version: "2"\nlinters:\n  default: none\n  enable: [decorder]\n  settings:\n    decorder:\n'
        "      dec-order: [type, const, var, func]\n      disable-dec-order-check: false\n"
        "      disable-init-func-first-check: true\n      disable-dec-num-check: true\n"
    )

    result = subprocess.run(
        ["golangci-lint", "run", "./..."], cwd=tmp_path, capture_output=True, text=True, check=False
    )

    assert result.returncode == 0, result.stdout + result.stderr


GO_CONSTRUCTOR_DISORDER = (
    "package p\n\n"
    "type Client struct{}\n\n"
    "func (c *Client) Get() {}\n\n"
    "func helper() {}\n\n"
    "// NewClient builds a Client.\n"
    "func NewClient() *Client { return &Client{} }\n\n"
    "func MustClient() (*Client, error) { return NewClient(), nil }\n\n"
    "func (c *Client) do() {}\n"
)


def test_go_fix_moves_constructors_above_their_type_methods():
    fixed = fixed_source(GO_CONSTRUCTOR_DISORDER.encode(), extract_go).decode()

    assert fixed == (
        "package p\n\n"
        "type Client struct{}\n\n"
        "// NewClient builds a Client.\n"
        "func NewClient() *Client { return &Client{} }\n\n"
        "func MustClient() (*Client, error) { return NewClient(), nil }\n\n"
        "func (c *Client) Get() {}\n\n"
        "func helper() {}\n\n"
        "func (c *Client) do() {}\n"
    )
    assert fixed_source(fixed.encode(), extract_go).decode() == fixed


def test_go_constructor_order_is_fix_only_and_can_be_turned_off():
    source = "package p\n\ntype T struct{}\n\nfunc (t T) M() {}\n\nfunc NewT() T { return T{} }\n"

    assert messages(extract_go, source) == []
    assert fixed_source(source.encode(), extract_go, frozenset({"kind", "visibility", "setup"})).decode() == source


@pytest.mark.skipif(shutil.which("golangci-lint") is None, reason="golangci-lint is not installed")
def test_go_fix_output_satisfies_funcorder(tmp_path: Path):
    (tmp_path / "go.mod").write_text("module example.com/p\n\ngo 1.24\n")
    (tmp_path / "p.go").write_text(fixed_source(GO_CONSTRUCTOR_DISORDER.encode(), extract_go).decode())
    (tmp_path / ".golangci.yml").write_text(
        'version: "2"\nlinters:\n  default: none\n  enable: [funcorder, decorder]\n  settings:\n'
        "    funcorder:\n      constructor: true\n      struct-method: true\n"
        "    decorder:\n      dec-order: [type, const, var, func]\n      disable-dec-order-check: false\n"
        "      disable-init-func-first-check: true\n      disable-dec-num-check: true\n"
    )

    result = subprocess.run(
        ["golangci-lint", "run", "./..."], cwd=tmp_path, capture_output=True, text=True, check=False
    )

    assert result.returncode == 0, result.stdout + result.stderr


def test_clean_go_file_has_no_findings():
    assert messages(extract_go, "package p\n\ntype T struct{}\n\nfunc A() {}\n\nfunc helper() {}\n") == []


def test_python_class_after_function_is_reported():
    assert len(messages(extract_python, "def run():\n    pass\n\n\nclass C:\n    pass\n")) == 1


def test_python_public_method_after_private_is_fixed_inside_the_class():
    source = "class C:\n    def _h(self):\n        pass\n\n    def run(self):\n        pass\n"

    fixed = fixed_source(source.encode(), extract_python).decode()

    assert fixed == "class C:\n    def run(self):\n        pass\n\n    def _h(self):\n        pass\n"


def test_python_late_setup_after_private_helper_is_a_finding():
    source = "def _h():\n    pass\n\n\nX = 1\n\n\ndef run():\n    pass\n"

    assert messages(extract_python, source) == [
        "private helper _h precedes 1 public definition (line 8); move it below them"
    ]


def test_python_module_docstring_and_early_setup_are_not_findings():
    source = '"""Doc."""\n\nimport os\n\nX = os.sep\n\n\ndef run():\n    pass\n\n\ndef _h():\n    pass\n'

    assert messages(extract_python, source) == []


def test_python_import_below_code_is_reported_and_not_fixable():
    source = "def run():\n    pass\n\n\nimport os\n"

    assert messages(extract_python, source) == ["import appears after module code at line 1; move it up"]
    with pytest.raises(Unfixable):
        fixed_source(source.encode(), extract_python)


@pytest.mark.parametrize(
    ("extract", "source"),
    [
        (
            extract_python,
            (
                "X = 1\ndef _h():\n    return 1  # one\nY = 2\n\nclass C:\n    def _p(self):\n        pass\n"
                "    def run(self):\n        self._p()\n\ndef run():\n    return _h()\n"
            ),
        ),
        (extract_go, GO_CONSTRUCTOR_DISORDER + "\nconst Limit = 1\n\nfunc Run() { helper() }\n"),
        (
            extract_typescript,
            (
                "const x = 1\nfunction helper() {} // helps\nclass A {\n  #p() {}\n  run() {}\n}\n\n"
                "export function run() {\n  helper()\n}\n"
            ),
        ),
    ],
    ids=["python", "go", "typescript"],
)
def test_a_fix_keeps_windows_line_endings(extract, source: str):
    fixed = fixed_source(source.encode(), extract)
    assert fixed != source.encode()

    assert fixed_source(source.replace("\n", "\r\n").encode(), extract) == fixed.replace(b"\n", b"\r\n")


def test_cli_check_diff_and_fix_modes(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    target = tmp_path / "sample.go"
    original = "package p\n\nfunc helper() {}\n\nfunc A() {}\n"
    target.write_text(original)

    with pytest.raises(SystemExit) as check:
        main([str(target)])
    assert check.value.code == 1
    assert "private helper helper precedes" in capsys.readouterr().out

    with pytest.raises(SystemExit):
        main(["--diff", str(target)])
    diff = capsys.readouterr()
    assert "+func A() {}" in diff.out
    assert "passed" not in diff.err
    assert target.read_text() == original

    with pytest.raises(SystemExit) as fix:
        main(["--fix", str(target)])
    assert fix.value.code == 0
    assert target.read_text() == "package p\n\nfunc A() {}\n\nfunc helper() {}\n"


def test_cli_skips_generated_go_files(tmp_path: Path):
    (tmp_path / "gen.go").write_text("// Code generated by x. DO NOT EDIT.\npackage p\n\nfunc h() {}\n\nfunc A() {}\n")

    with pytest.raises(SystemExit) as result:
        main([str(tmp_path)])

    assert result.value.code == 0


def test_cli_json_format(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    target = tmp_path / "sample.go"
    target.write_text("package p\n\nfunc helper() {}\n\nfunc A() {}\n")

    with pytest.raises(SystemExit):
        main(["--format", "json", str(target)])

    assert '"fixable": true' in capsys.readouterr().out
