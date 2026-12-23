"""Reorder a source file so it satisfies the layout rules, or refuse without writing anything."""

from collections.abc import Callable, Sequence
from dataclasses import dataclass
from functools import partial
from pathlib import Path

from conga.findings import layout_findings
from conga.model import RULES, Extractor, FileLayout, Rule, Unit
from conga.plan import Plan, PlanError, constructor_order, declaration_plan, kind_ranks, member_plan


class Unfixable(Exception):
    """Raised when a file cannot be reordered automatically; the reason is user-facing."""


@dataclass(frozen=True, slots=True)
class _Edit:
    start: int
    end: int
    text: bytes


def fixed_source(source: bytes, extract: Extractor, rules: frozenset[Rule] = RULES) -> bytes:
    if b"\n" not in source or source.count(b"\n") != source.count(b"\r\n"):
        return _reordered(source, extract, rules)
    # Every line ends the Windows way: reorder with plain newlines, then restore them.
    return _reordered(source.replace(b"\r\n", b"\n"), extract, rules).replace(b"\n", b"\r\n")


def _reordered(source: bytes, extract: Extractor, rules: frozenset[Rule]) -> bytes:
    original = extract(source)
    current = _apply(source, _member_edits(source, original, rules))
    layout = extract(current)
    _refuse_joined_statements(original, layout)
    if "kind" in rules:
        current = _apply(current, _kind_edits(current, layout))
        layout = extract(current)
    current = _apply(current, _declaration_edits(current, layout, rules))
    if "constructor" in rules:
        current = _apply(current, _constructor_edits(current, extract(current)))
    result = extract(current)
    _refuse_joined_statements(original, result)
    if "constructor" in rules and constructor_order(_callables(result)) != list(range(len(_callables(result)))):
        raise Unfixable("a constructor still follows a method of its type")
    if layout_findings(Path(), result, rules):
        raise Unfixable("violations remain after reordering (for example an import below code); fix them by hand")
    if "kind" in rules and kind_ranks(result.kind_units) != sorted(kind_ranks(result.kind_units)):
        raise Unfixable("declaration kinds are still out of type -> const -> var -> func order")
    if _code_lines(source) != _code_lines(current):
        raise Unfixable("reordering would change more than declaration order")
    return current


def _apply(source: bytes, edits: Sequence[_Edit]) -> bytes:
    result = bytearray(source)
    for edit in sorted(edits, key=lambda item: item.start, reverse=True):
        result[edit.start : edit.end] = edit.text
    return bytes(result)


def _member_edits(source: bytes, layout: FileLayout, rules: frozenset[Rule]) -> list[_Edit]:
    edits: list[_Edit] = []
    for group in layout.groups:
        plan = partial(member_plan, group, rules, tracked=not layout.dynamic)
        edits.extend(_planned_edits(source, layout, group.members, plan, group.blank_lines))
    return edits


def _planned_edits(
    source: bytes,
    layout: FileLayout,
    units: Sequence[Unit],
    plan: Callable[[], Plan],
    blank_lines: int,
) -> list[_Edit]:
    try:
        order = plan().order
    except PlanError as error:
        raise Unfixable(f"no order satisfies the rules and import-time dependencies ({error})") from error
    edits = _edits(source, units, order, blank_lines)
    if edits and layout.dynamic:
        raise Unfixable(f"{layout.dynamic}; names cannot be tracked, so reorder by hand")
    return edits


def _edits(source: bytes, units: Sequence[Unit], order: Sequence[int], blank_lines: int) -> list[_Edit]:
    """Refill each unit's slot with the unit planned for it, and respace the blank gaps that gained new neighbors."""
    slots = [
        _Edit(units[slot].start, units[slot].end, source[units[planned].start : units[planned].end])
        for slot, planned in enumerate(order)
        if planned != slot
    ]
    gaps = [_gap_edit(source, units, order, slot, blank_lines) for slot in range(1, len(order))]
    return slots + [edit for edit in gaps if edit is not None]


def _gap_edit(source: bytes, units: Sequence[Unit], order: Sequence[int], slot: int, blank_lines: int) -> _Edit | None:
    """Keep a pair's original gap when it stays adjacent; otherwise widen the gap to the formatter's minimum."""
    before, after = order[slot - 1], order[slot]
    start, end = units[slot - 1].end, units[slot].start
    gap = source[start:end]
    if (before, after) == (slot - 1, slot) or gap.strip():
        return None
    original = source[units[before].end : units[after].start]
    if after == before + 1 and not original.strip():
        text = original
    else:
        indent = gap[gap.rfind(b"\n") + 1 :]
        text = b"\n" * max(gap.count(b"\n"), blank_lines + 1) + indent
    return _Edit(start, end, text) if text != gap else None


def _refuse_joined_statements(before: FileLayout, after: FileLayout) -> None:
    """Refuse a move that made two statements parse as one, or stopped the file from parsing."""
    if after.statement_count != before.statement_count or (after.dynamic and not before.dynamic):
        raise Unfixable("a moved statement would join the next one; end it with a semicolon, then fix again")


def _kind_edits(source: bytes, layout: FileLayout) -> list[_Edit]:
    """Go-only declaration-kind order; Go initializes package state by dependency, so moves are safe."""
    units = layout.kind_units
    order = sorted(range(len(units)), key=kind_ranks(units).__getitem__)
    return _edits(source, units, order, layout.blank_lines)


def _declaration_edits(source: bytes, layout: FileLayout, rules: frozenset[Rule]) -> list[_Edit]:
    plan = partial(declaration_plan, layout, rules)
    return _planned_edits(source, layout, layout.declarations, plan, layout.blank_lines)


def _constructor_edits(source: bytes, layout: FileLayout) -> list[_Edit]:
    units = _callables(layout)
    return _edits(source, units, constructor_order(units), layout.blank_lines)


def _callables(layout: FileLayout) -> list[Unit]:
    """Go functions and methods in source order; other languages have none here."""
    return [unit for unit in layout.kind_units if unit.kind in {"function", "method"}]


def _code_lines(source: bytes) -> list[bytes]:
    """Non-blank lines in sorted order; reordering may respace blank lines but must not change code."""
    return sorted(line for line in source.splitlines() if line.strip())
