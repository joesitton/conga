"""Behavior tests for module-layout configuration: discovery, rule selection, overrides, and validation."""

from pathlib import Path

import pytest

from module_layout.cli import main

PRIVATE_FIRST_PY = "def _helper():\n    pass\n\n\ndef run():\n    pass\n"
PRIVATE_FIRST_GO = "package p\n\nfunc helper() {}\n\nfunc A() {}\n"


def run_module_layout(*args: str) -> int:
    with pytest.raises(SystemExit) as result:
        main(list(args))
    code = result.value.code
    return code if isinstance(code, int) else 1


@pytest.fixture
def repo(tmp_path: Path) -> Path:
    (tmp_path / ".git").mkdir()
    return tmp_path


def test_module_layout_toml_can_turn_off_the_visibility_rule(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "module-layout.toml").write_text('[python]\nrules = ["kind", "setup"]\n')
    (repo / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(repo / "mod.py")) == 0
    capsys.readouterr()


def test_rules_are_per_language(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "module-layout.toml").write_text('[python]\nrules = ["kind", "setup"]\n')
    (repo / "main.go").write_text(PRIVATE_FIRST_GO)

    assert run_module_layout(str(repo / "main.go")) == 1
    assert "private helper helper precedes" in capsys.readouterr().out


def test_pyproject_tool_section_is_discovered(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "pyproject.toml").write_text(
        '[project]\nname = "x"\n\n[tool.module-layout.python]\nrules = ["kind", "setup"]\n'
    )
    (repo / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(repo / "mod.py")) == 0
    capsys.readouterr()


def test_pyproject_without_a_module_layout_section_does_not_stop_discovery(
    repo: Path, capsys: pytest.CaptureFixture[str]
):
    (repo / "module-layout.toml").write_text('[python]\nrules = ["kind", "setup"]\n')
    package = repo / "pkg"
    package.mkdir()
    (package / "pyproject.toml").write_text('[project]\nname = "pkg"\n')
    (package / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(package / "mod.py")) == 0
    capsys.readouterr()


def test_nearest_config_wins(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "module-layout.toml").write_text('[python]\nrules = ["kind", "setup"]\n')
    package = repo / "pkg"
    package.mkdir()
    (package / "module-layout.toml").write_text("")
    (package / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(package / "mod.py")) == 1
    capsys.readouterr()


def test_discovery_stops_at_the_git_root(tmp_path: Path, capsys: pytest.CaptureFixture[str]):
    (tmp_path / "module-layout.toml").write_text('[python]\nrules = ["kind", "setup"]\n')
    repo = tmp_path / "repo"
    (repo / ".git").mkdir(parents=True)
    (repo / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(repo / "mod.py")) == 1
    capsys.readouterr()


def test_override_changes_rules_for_matching_paths(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "module-layout.toml").write_text('[[override]]\npaths = ["tests/**"]\nrules = ["kind", "setup"]\n')
    (repo / "tests").mkdir()
    (repo / "tests" / "test_mod.py").write_text(PRIVATE_FIRST_PY)
    (repo / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(repo / "tests" / "test_mod.py")) == 0
    assert run_module_layout(str(repo / "mod.py")) == 1
    capsys.readouterr()


def test_exclude_skips_matching_files(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "module-layout.toml").write_text('exclude = ["gen/**"]\n')
    (repo / "gen").mkdir()
    (repo / "gen" / "mod.py").write_text(PRIVATE_FIRST_PY)

    assert run_module_layout(str(repo)) == 0
    capsys.readouterr()


def test_turning_off_kind_stops_go_kind_reordering(repo: Path, capsys: pytest.CaptureFixture[str]):
    (repo / "module-layout.toml").write_text('[go]\nrules = ["visibility", "setup"]\n')
    target = repo / "kinds.go"
    original = "package p\n\nfunc A() {}\n\nconst Limit = 1\n"
    target.write_text(original)

    assert run_module_layout("--fix", str(target)) == 0
    assert target.read_text() == original
    capsys.readouterr()


@pytest.mark.parametrize(
    ("config", "error"),
    [
        ('[python]\nrules = ["visibility", "nope"]\n', "unknown rule 'nope'"),
        ('[python]\nrules = ["setup", "setup"]\n', "rule 'setup' is listed twice"),
        ('colour = "blue"\n', "unknown key 'colour'"),
        ("[rust]\nrules = []\n", "unknown key 'rust'"),
        ('[[override]]\nrules = ["setup"]\n', "override needs a non-empty 'paths' list"),
        ("[python\n", "invalid TOML"),
    ],
)
def test_invalid_config_is_rejected(repo: Path, capsys: pytest.CaptureFixture[str], config: str, error: str):
    (repo / "module-layout.toml").write_text(config)
    (repo / "mod.py").write_text("def run():\n    pass\n")

    assert run_module_layout(str(repo / "mod.py")) == 2
    err = capsys.readouterr().err
    assert str(repo / "module-layout.toml") in err
    assert error in err
