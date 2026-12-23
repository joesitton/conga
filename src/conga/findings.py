"""Turn the planner's moves into findings, one per cause rather than one per moved declaration."""

from collections.abc import Callable, Sequence
from dataclasses import dataclass, field
from pathlib import Path

from conga.model import RULES, FileLayout, MemberGroup, Rule, Unit
from conga.plan import (
    BOTTOM_RANK,
    PRIVATE_RANK,
    PUBLIC_RANK,
    Plan,
    PlanError,
    declaration_plan,
    declaration_ranks,
    member_plan,
)


@dataclass(frozen=True, slots=True)
class Finding:
    path: Path
    line: int
    message: str


@dataclass(slots=True)
class _Late:
    """Units the plan moves above something that precedes them, with the first such offender of each."""

    units: list[Unit] = field(default_factory=list)
    offenders: list[int] = field(default_factory=list)


@dataclass(slots=True)
class _LateDeclarations:
    # Types below functions.
    types: _Late = field(default_factory=_Late)
    # Public definitions below private helpers.
    public: _Late = field(default_factory=_Late)
    # Any definition below setup code.
    after_setup: _Late = field(default_factory=_Late)


def layout_findings(path: Path, layout: FileLayout, rules: frozenset[Rule] = RULES) -> list[Finding]:
    """Report the moves the planner would make; violations a dependency holds in place are not findings."""
    tracked = not layout.dynamic
    findings = _declaration_findings(path, layout, rules)
    if "visibility" in rules:
        for group in layout.groups:
            findings.extend(_member_findings(path, group, rules, tracked=tracked))
    return sorted(findings, key=lambda finding: finding.line)


def _declaration_findings(path: Path, layout: FileLayout, rules: frozenset[Rule]) -> list[Finding]:
    declarations = layout.declarations
    findings = _import_findings(path, declarations)
    try:
        plan = declaration_plan(layout, rules)
    except PlanError as error:
        ranks = declaration_ranks(declarations, rules)
        first = next(unit for unit, rank in zip(declarations, ranks, strict=True) if rank is not None)
        return [
            *findings,
            Finding(path, first.line, f"declarations cannot be reordered safely ({error}); reorder by hand"),
        ]

    late = _late_declarations(declarations, plan, rules)
    if late.types.units:
        units, anchor = late.types.units, declarations[min(late.types.offenders)]
        findings.append(
            Finding(
                path,
                units[0].line,
                f"{_count(units, 'type')} ({_names(units)}) {_verb(units)} after top-level function "
                f"{anchor.name} (line {anchor.line}); move them above the functions",
            )
        )
    if late.public.units:
        units, anchor = late.public.units, declarations[min(late.public.offenders)]
        findings.append(
            Finding(
                path,
                anchor.line,
                f"private helper {anchor.name} precedes {_count(units, 'public definition')} "
                f"({_lines(units)}); move it below them",
            )
        )
    if late.after_setup.units:
        units, anchor = late.after_setup.units, declarations[min(late.after_setup.offenders)]
        findings.append(
            Finding(
                path,
                anchor.line,
                f"setup code precedes {_count(units, 'definition')} ({_lines(units)}); move it to the end of the file",
            )
        )
    stray = _out_of_call_order(declarations, plan)
    if stray:
        findings.append(
            Finding(
                path,
                stray[0].line,
                f"{_count(stray, 'function' if layout.entry else 'private helper')} ({_names(stray)}) {_be(stray)} out of call order; "
                f"move {_pronoun(stray)} below its first caller",
            )
        )
    return findings


def _import_findings(path: Path, declarations: Sequence[Unit]) -> list[Finding]:
    findings: list[Finding] = []
    first_code: Unit | None = None
    for unit in declarations:
        if unit.kind != "import":
            first_code = first_code or unit
        elif first_code is not None:
            findings.append(
                Finding(path, unit.line, f"import appears after module code at line {first_code.line}; move it up")
            )
    return findings


def _late_declarations(declarations: Sequence[Unit], plan: Plan, rules: frozenset[Rule]) -> _LateDeclarations:
    """Sort the declarations the plan moves up by what they sit below; each lands in the first category that applies."""
    ranks, position = plan.ranks, plan.positions()
    late = _LateDeclarations()
    for index, unit in enumerate(declarations):
        if ranks[index] is None or unit.kind == "setup":
            continue
        checks = (
            (
                late.types,
                unit.kind == "class" and "kind" in rules,
                lambda earlier: declarations[earlier].kind == "function",
            ),
            (late.public, ranks[index] == PUBLIC_RANK, lambda earlier: ranks[earlier] == PRIVATE_RANK),
            (late.after_setup, True, lambda earlier: ranks[earlier] == BOTTOM_RANK),
        )
        for category, applies, offends in checks:
            offender = _first_moved_above(index, position, offends) if applies else None
            if offender is not None:
                category.units.append(unit)
                category.offenders.append(offender)
                break
    return late


def _first_moved_above(index: int, position: Sequence[int], offends: Callable[[int], bool]) -> int | None:
    """The first offending unit above this one that the plan moves below it."""
    return next((earlier for earlier in range(index) if offends(earlier) and position[earlier] > position[index]), None)


def _count(units: Sequence[Unit], noun: str) -> str:
    return f"{len(units)} {noun}" + ("" if len(units) == 1 else "s")


def _names(units: Sequence[Unit]) -> str:
    shown = ", ".join(unit.name for unit in units[:3])
    return shown + (", ..." if len(units) > 3 else "")


def _verb(units: Sequence[Unit]) -> str:
    return "appears" if len(units) == 1 else "appear"


def _lines(units: Sequence[Unit]) -> str:
    first, last = units[0].line, units[-1].line
    return f"line {first}" if first == last else f"lines {first}-{last}"


def _out_of_call_order(units: Sequence[Unit], plan: Plan) -> list[Unit]:
    """Private helpers the plan moves among the others: those off a longest run already in planned order."""
    helpers = [index for index, rank in enumerate(plan.ranks) if rank == PRIVATE_RANK]
    keep = set(_longest_increasing(helpers, plan.positions()))
    return [units[index] for index in helpers if index not in keep]


def _longest_increasing(indices: Sequence[int], position: Sequence[int]) -> list[int]:
    tails: list[int] = []
    parent: dict[int, int | None] = {}
    for index in indices:
        low, high = 0, len(tails)
        while low < high:
            middle = (low + high) // 2
            if position[tails[middle]] < position[index]:
                low = middle + 1
            else:
                high = middle
        parent[index] = tails[low - 1] if low else None
        if low == len(tails):
            tails.append(index)
        else:
            tails[low] = index
    run: list[int] = []
    current = tails[-1] if tails else None
    while current is not None:
        run.append(current)
        current = parent[current]
    return run


def _be(units: Sequence[Unit]) -> str:
    return "is" if len(units) == 1 else "are"


def _pronoun(units: Sequence[Unit]) -> str:
    return "it" if len(units) == 1 else "each"


def _member_findings(path: Path, group: MemberGroup, rules: frozenset[Rule], *, tracked: bool) -> list[Finding]:
    members = group.members
    try:
        plan = member_plan(group, rules, tracked=tracked)
    except PlanError as error:
        return [
            Finding(
                path, members[0].line, f"members of {group.owner} cannot be reordered safely ({error}); reorder by hand"
            )
        ]
    findings: list[Finding] = []
    late = _late_public_members(members, plan)
    if late.units:
        anchor = members[min(late.offenders)]
        findings.append(
            Finding(
                path,
                anchor.line,
                f"private method {group.owner}.{anchor.name} precedes {_count(late.units, 'public method')} "
                f"({_lines(late.units)}); move it below them",
            )
        )
    stray = _out_of_call_order(members, plan)
    if stray:
        findings.append(
            Finding(
                path,
                stray[0].line,
                f"{_count(stray, 'private method')} of {group.owner} ({_names(stray)}) {_be(stray)} out of call "
                f"order; move {_pronoun(stray)} below its first caller",
            )
        )
    return findings


def _late_public_members(members: Sequence[Unit], plan: Plan) -> _Late:
    ranks, position = plan.ranks, plan.positions()
    late = _Late()
    for index, member in enumerate(members):
        if ranks[index] != PUBLIC_RANK:
            continue
        offender = _first_moved_above(index, position, lambda earlier: ranks[earlier] == PRIVATE_RANK)
        if offender is not None:
            late.units.append(member)
            late.offenders.append(offender)
    return late
