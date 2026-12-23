"""Command line entry point: check, preview, or fix declaration order for Python, Go, JavaScript and TypeScript files."""

import argparse
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
import difflib
import json
from pathlib import Path
import sys

from conga.config import ConfigError, ConfigResolver
from conga.findings import Finding, layout_findings
from conga.fix import Unfixable, fixed_source
from conga.languages.registry import BY_SUFFIX, Language
from conga.model import Rule

SKIPPED_PARTS = {".git", ".venv", "__pycache__", "node_modules", "pb", "vendor"}


@dataclass(frozen=True, slots=True)
class _Target:
    path: Path
    language: Language
    rules: frozenset[Rule]


@dataclass(frozen=True, slots=True)
class _Result:
    path: Path
    source: bytes
    findings: list[Finding]
    fixed: bytes | None = None
    reason: str = ""


def main(argv: Sequence[str] | None = None) -> None:
    args = _parser().parse_args(argv)
    rewriting = args.fix or args.diff
    resolver = ConfigResolver()
    try:
        checked = [_check(target, rewriting=rewriting) for target in _targets(args.paths, resolver)]
    except ConfigError as error:
        print(f"conga: {error}", file=sys.stderr)
        sys.exit(2)
    results = [result for result in checked if _needs_attention(result)]

    if args.diff:
        _print_diffs(results)
    if args.fix:
        _write_fixes(results)

    remaining = [result for result in results if result.reason or (result.findings and not rewriting)]
    changed = any(result.fixed is not None for result in results)
    if remaining or not results:
        _report(remaining, args.format)
    sys.exit(1 if remaining or (args.diff and changed) else 0)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="conga", description=__doc__)
    parser.add_argument("paths", nargs="+", type=Path, help="files or directories to check")
    parser.add_argument("--format", choices=["text", "json"], default="text")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--fix", action="store_true", help="reorder files in place")
    mode.add_argument("--diff", action="store_true", help="print the fix as a diff without writing")
    return parser


def _check(target: _Target, *, rewriting: bool) -> _Result:
    """
    Report findings; compute a fix when there are findings or when rewriting.

    Fix-only rules (Go declaration-kind order, reported by decorder) can require a reorder without any finding here.
    """
    path, rules, extract = target.path, target.rules, target.language.extract
    source = path.read_bytes()
    if target.language.is_skipped(path, source):
        return _Result(path, source, [])
    findings = layout_findings(path, extract(source), rules)
    if not findings and not rewriting:
        return _Result(path, source, [])
    try:
        fixed = fixed_source(source, extract, rules)
    except Unfixable as error:
        return _Result(path, source, findings, reason=str(error))
    return _Result(path, source, findings, fixed=fixed if fixed != source else None)


def _targets(paths: Sequence[Path], resolver: ConfigResolver) -> Iterator[_Target]:
    """Source files under paths with the rules their nearest configuration assigns; excluded files are dropped."""
    for path in _source_files(paths):
        language = BY_SUFFIX[path.suffix]
        rules = resolver.config_for(path).rules_for(path, language.name)
        if rules is not None:
            yield _Target(path, language, rules)


def _source_files(paths: Sequence[Path]) -> Iterator[Path]:
    for root in paths:
        candidates = [root] if root.is_file() else sorted(root.rglob("*"))
        for path in candidates:
            if path.suffix in BY_SUFFIX and path.is_file() and not SKIPPED_PARTS & set(path.parts):
                yield path


def _needs_attention(result: _Result) -> bool:
    return bool(result.findings or result.fixed is not None or result.reason)


def _print_diffs(results: Sequence[_Result]) -> None:
    for result in results:
        if result.fixed is not None:
            before, after = (
                result.source.decode().splitlines(keepends=True),
                result.fixed.decode().splitlines(keepends=True),
            )
            sys.stdout.writelines(difflib.unified_diff(before, after, f"a/{result.path}", f"b/{result.path}"))


def _write_fixes(results: Sequence[_Result]) -> None:
    for result in results:
        if result.fixed is not None:
            result.path.write_bytes(result.fixed)
            print(f"fixed {result.path}", file=sys.stderr)


def _report(results: Sequence[_Result], output_format: str) -> None:
    if output_format == "json":
        print(json.dumps([_as_json(result, finding) for result in results for finding in result.findings], indent=2))
        return
    if not results:
        print("Declaration order check passed.", file=sys.stderr)
        return
    for result in results:
        for finding in result.findings:
            print(f"{finding.path}:{finding.line}: {finding.message}")
        if result.reason:
            print(f"{result.path}: not auto-fixable: {result.reason}")
    total = sum(len(result.findings) for result in results)
    fixable = sum(result.fixed is not None for result in results)
    print(f"{total} findings in {len(results)} files, {fixable} files auto-fixable (--fix)", file=sys.stderr)


def _as_json(result: _Result, finding: Finding) -> dict[str, object]:
    return {
        "path": str(finding.path),
        "line": finding.line,
        "message": finding.message,
        "fixable": result.fixed is not None,
    }
