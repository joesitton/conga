"""Behavior tests for scripts/try_project.py: it reports what a fix breaks and never changes the project."""

from pathlib import Path
import subprocess
import sys

import pytest

SCRIPT = Path(__file__).parents[1] / "scripts" / "try_project.py"
DISORDER = "def _helper():\n    return 1\n\n\ndef run():\n    return _helper()\n"


@pytest.mark.parametrize(
    ("check", "code"),
    [
        ("python3 -c 'import mod; assert mod.run() == 1'", 0),
        # Passes only while the helper comes first, so the fix breaks it.
        ("head -1 mod.py | grep -q _helper", 1),
        ("false", 2),
    ],
)
def test_exit_code_says_whether_the_fix_broke_a_check(tmp_path: Path, check: str, code: int):
    (tmp_path / "mod.py").write_text(DISORDER)

    done = subprocess.run(
        [sys.executable, str(SCRIPT), str(tmp_path), "--run", check], capture_output=True, text=True, check=False
    )

    assert done.returncode == code, done.stdout + done.stderr
    assert (tmp_path / "mod.py").read_text() == DISORDER
    assert [path.name for path in tmp_path.iterdir()] == ["mod.py"]


@pytest.mark.parametrize("path", ["{project}/mod.py", "../elsewhere", "linked.py"])
def test_a_path_or_link_out_of_the_copy_is_refused(tmp_path: Path, path: str):
    project = tmp_path / "project"
    project.mkdir()
    (project / "mod.py").write_text(DISORDER)
    if path == "linked.py":
        (project / path).symlink_to(project / "mod.py")

    done = subprocess.run(
        [sys.executable, str(SCRIPT), str(project), "--run", "true", "--", path.format(project=project)],
        capture_output=True,
        text=True,
        check=False,
    )

    assert done.returncode == 2, done.stdout + done.stderr
    assert "outside the copy" in done.stderr
    assert (project / "mod.py").read_text() == DISORDER


def test_a_link_within_the_project_is_followed_in_the_copy(tmp_path: Path):
    (tmp_path / "mod.py").write_text(DISORDER)
    (tmp_path / "linked.py").symlink_to("mod.py")

    done = subprocess.run(
        [sys.executable, str(SCRIPT), str(tmp_path), "--run", "true"], capture_output=True, text=True, check=False
    )

    assert done.returncode == 0, done.stdout + done.stderr
    assert (tmp_path / "mod.py").read_text() == DISORDER
