"""Command line entry point: check, preview, or fix declaration order for Python and Go files."""

import argparse
from collections.abc import Iterator, Sequence
from dataclasses import dataclass
import difflib
import json
from pathlib import Path
import sys

from module_layout.config import ConfigError, ConfigResolver
from module_layout.fix import Unfixable, fixed_source
from module_layout.languages import EXTRACTORS, LANGUAGE_NAMES, SKIPPED_PARTS, is_generated
from module_layout.model import Finding, Rule, layout_findings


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
        checked = [_check(path, rules, rewriting=rewriting) for path, rules in _selected_files(args.paths, resolver)]
    except ConfigError as error:
        print(f"module-layout: {error}", file=sys.stderr)
        sys.exit(2)
    results = [result for result in checked if _needs_attention(result)]

    if args.diff:
        _print_diffs(results)
    if args.fix:
        for result in results:
            if result.fixed is not None:
                result.path.write_bytes(result.fixed)
                print(f"fixed {result.path}", file=sys.stderr)

    remaining = [result for result in results if result.reason or (result.findings and not rewriting)]
    changed = any(result.fixed is not None for result in results)
    if remaining or not results:
        _report(remaining, args.format)
    sys.exit(1 if remaining or (args.diff and changed) else 0)


def _parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="module-layout", description=__doc__)
    parser.add_argument("paths", nargs="+", type=Path, help="files or directories to check")
    parser.add_argument("--format", choices=["text", "json"], default="text")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--fix", action="store_true", help="reorder files in place")
    mode.add_argument("--diff", action="store_true", help="print the fix as a diff without writing")
    return parser


def _check(path: Path, rules: frozenset[Rule], *, rewriting: bool) -> _Result:
    """
    Report findings; compute a fix when there are findings or when rewriting.

    Fix-only rules (Go declaration-kind order, reported by decorder) can require a reorder without any finding here.
    """
    source = path.read_bytes()
    if is_generated(source, path):
        return _Result(path, source, [])
    extract = EXTRACTORS[path.suffix]
    findings = layout_findings(path, extract(source), rules)
    if not findings and not rewriting:
        return _Result(path, source, [])
    try:
        fixed = fixed_source(source, extract, rules)
    except Unfixable as error:
        return _Result(path, source, findings, reason=str(error))
    return _Result(path, source, findings, fixed=fixed if fixed != source else None)


def _selected_files(paths: Sequence[Path], resolver: ConfigResolver) -> Iterator[tuple[Path, frozenset[Rule]]]:
    """Source files under paths with the rules their nearest configuration assigns; excluded files are dropped."""
    for path in _source_files(paths):
        rules = resolver.config_for(path).rules_for(path, LANGUAGE_NAMES[path.suffix])
        if rules is not None:
            yield path, rules


def _source_files(paths: Sequence[Path]) -> Iterator[Path]:
    for root in paths:
        candidates = [root] if root.is_file() else sorted(root.rglob("*"))
        for path in candidates:
            if path.suffix in EXTRACTORS and path.is_file() and not SKIPPED_PARTS & set(path.parts):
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


def _report(results: Sequence[_Result], output_format: str) -> None:
    if output_format == "json":
        print(json.dumps([_as_json(result, finding) for result in results for finding in result.findings], indent=2))
        return
    if not results:
        print("Module layout check passed.", file=sys.stderr)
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
