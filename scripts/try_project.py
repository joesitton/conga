"""
Check that `conga --fix` keeps a real project working.

Copies the project to a scratch directory, runs its checks, fixes the copy, and runs the checks again. The project
itself is never changed: a path or symlink that leads out of the copy is refused. Exits 1 when the fix breaks a
check, and 2 when the project is refused or a check already fails before the fix.
"""

import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

# conga skips these, and package managers link out of them.
DEPENDENCIES = {"node_modules", ".venv"}


def main() -> None:
    args = _parser().parse_args()
    project = args.project.resolve()
    with tempfile.TemporaryDirectory(prefix="conga-try-", delete=not args.keep) as scratch:
        copy = Path(scratch).resolve() / project.name
        # Without .git: a worktree's .git file would lead back to the real repository.
        shutil.copytree(project, copy, symlinks=True, ignore=shutil.ignore_patterns(".git"))
        outside = _leading_outside(copy, args.paths)
        if outside:
            print(f"refused, these lead outside the copy: {', '.join(outside)}", file=sys.stderr)
            sys.exit(2)
        subprocess.run(["git", "init", "--quiet"], cwd=copy, check=True)
        if args.keep:
            print(f"copy: {copy}")
        if not _checks_pass("before", copy, args.run):
            sys.exit(2)
        _conga(copy, "--fix", *args.paths)
        remaining = _conga(copy, *args.paths)
        print(f"findings left after the fix: exit {remaining}")
        if not _checks_pass("after", copy, args.run):
            sys.exit(1)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("project", type=Path)
    parser.add_argument("--run", action="append", required=True, metavar="COMMAND", help="a check to run; repeatable")
    parser.add_argument("--keep", action="store_true", help="keep the scratch copy")
    parser.add_argument("paths", nargs="*", default=["."], help="what to fix, relative to the project (default: all)")
    return parser


def _leading_outside(copy: Path, paths: list[str]) -> list[str]:
    """The paths to fix, and the symlinks anywhere in the copy, through which a write would leave the copy."""
    found = [path for path in paths if not (copy / path).resolve().is_relative_to(copy)]
    for directory, folders, files in copy.walk():
        folders[:] = [name for name in folders if name not in DEPENDENCIES]
        entries = [directory / name for name in [*folders, *files]]
        links = [entry for entry in entries if entry.is_symlink()]
        found.extend(str(link.relative_to(copy)) for link in links if not link.resolve().is_relative_to(copy))
    return found


def _checks_pass(stage: str, copy: Path, commands: list[str]) -> bool:
    passed = True
    for command in commands:
        done = subprocess.run(["bash", "-c", command], cwd=copy, capture_output=True, text=True, check=False)
        print(f"{stage}: {command}: {'passed' if done.returncode == 0 else f'FAILED (exit {done.returncode})'}")
        if done.returncode != 0:
            print((done.stdout + done.stderr)[-4000:])
            passed = False
    return passed


def _conga(copy: Path, *args: str) -> int:
    # The command installed beside this Python, so the copy is fixed by this checkout's version.
    command = Path(sys.executable).with_name("conga")
    return subprocess.run([str(command), *args], cwd=copy, check=False).returncode


if __name__ == "__main__":
    main()
