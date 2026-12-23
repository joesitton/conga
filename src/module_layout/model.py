"""Language-neutral declaration model, the dependency-aware order planner, and cause-grouped findings."""

from collections.abc import Callable, Sequence
from dataclasses import dataclass, field, replace
from pathlib import Path
from typing import Literal

# "fixed" marks a class-body statement that stays where it is (attributes, dunder methods).
Kind = Literal["import", "class", "const", "var", "function", "setup", "method", "fixed"]
# kind: types before functions (Go also type -> const -> var -> func, fix-only);
# visibility: public before private; setup: Python setup code and Go `init` last;
# constructor: Go New*/Must* constructors before their type's methods (fix-only; funcorder reports it).
# stepdown: each private helper right after the first caller that reaches it, depth-first.
Rule = Literal["kind", "visibility", "setup", "constructor", "stepdown"]

RULES: frozenset[Rule] = frozenset({"kind", "visibility", "setup", "constructor", "stepdown"})

TYPE_RANK = 1
PUBLIC_RANK = 2
PRIVATE_RANK = 3
BOTTOM_RANK = 4

# Fix-only declaration-kind order (type -> const -> var -> func), matching golangci-lint's decorder,
# which owns reporting it. Functions, methods, and `init` share one rank so their order is kept.
KIND_RANKS: dict[Kind, int] = {"class": 1, "const": 2, "var": 3, "function": 4, "method": 4, "setup": 4}


class PlanError(Exception):
    """Raised when no order satisfies both the rules and the import-time dependencies."""


@dataclass(frozen=True, slots=True)
class Unit:
    """
    One top-level declaration or class member, with the byte span a fixer moves as a whole.

    reads, writes, and effects describe what the unit does when its module or class body runs: names it
    reads, names it binds, and the names its side effects go through (registration decorators, calls).
    """

    kind: Kind
    name: str
    line: int
    start: int = 0
    end: int = 0
    private: bool = False
    # A setup unit that belongs at the very bottom even before any private helper appears (Go `init`).
    anchors_bottom: bool = False
    # The type a Go method belongs to, or the type a Go constructor builds.
    owner: str = ""
    reads: frozenset[str] = frozenset()
    writes: frozenset[str] = frozenset()
    effects: frozenset[str] = frozenset()
    # Names the unit's body refers to, in order of first appearance (for stepdown).
    calls: tuple[str, ...] = ()


@dataclass(frozen=True, slots=True)
class MemberGroup:
    """The members of one class or receiver type in source order, including members that stay in place."""

    owner: str
    members: tuple[Unit, ...]
    # Blank lines the formatter requires around a moved member.
    blank_lines: int = 1


@dataclass(slots=True)
class FileLayout:
    declarations: list[Unit] = field(default_factory=list)
    groups: list[MemberGroup] = field(default_factory=list)
    # Every top-level declaration in source order, for the fix-only kind ordering (Go only).
    kind_units: list[Unit] = field(default_factory=list)
    # Why names cannot be tracked statically (star import, globals()); such files are reported but not fixed.
    dynamic: str = ""
    # Blank lines the formatter requires around a moved top-level declaration.
    blank_lines: int = 1


@dataclass(frozen=True, slots=True)
class Finding:
    path: Path
    line: int
    message: str


def layout_findings(path: Path, layout: FileLayout, rules: frozenset[Rule] = RULES) -> list[Finding]:
    """Report the moves the planner would make; violations a dependency holds in place are not findings."""
    tracked = not layout.dynamic
    findings = _declaration_findings(path, layout, rules)
    if "visibility" in rules:
        for group in layout.groups:
            findings.extend(_member_findings(path, group, rules, tracked=tracked))
    return sorted(findings, key=lambda finding: finding.line)


def declaration_ranks(declarations: Sequence[Unit], rules: frozenset[Rule] = RULES) -> list[int | None]:
    """Target rank per declaration; None marks units that stay where they are (imports, early setup)."""
    ranks: list[int | None] = []
    seen_private = False
    for unit in declarations:
        if unit.kind == "import":
            ranks.append(None)
        elif unit.kind == "setup":
            at_bottom = "setup" in rules and (unit.anchors_bottom or seen_private)
            ranks.append(BOTTOM_RANK if at_bottom else None)
        elif unit.kind == "class":
            ranks.append(TYPE_RANK if "kind" in rules else PUBLIC_RANK)
        else:
            seen_private = seen_private or unit.private
            ranks.append(PRIVATE_RANK if unit.private and "visibility" in rules else PUBLIC_RANK)
    return ranks


def member_ranks(group: MemberGroup, rules: frozenset[Rule] = RULES) -> list[int | None]:
    return [
        None if member.kind == "fixed" else PRIVATE_RANK if member.private and "visibility" in rules else PUBLIC_RANK
        for member in group.members
    ]


def kind_ranks(units: Sequence[Unit]) -> list[int]:
    return [KIND_RANKS[unit.kind] for unit in units]


def constructor_order(units: Sequence[Unit]) -> list[int]:
    """
    Order of functions and methods (source indices), with constructors moved above their type's methods.

    Each constructor moves just above the first method of the type it builds, when it sits below one.
    Constructors of one type keep their relative order.
    """
    order = list(range(len(units)))
    for index, unit in enumerate(units):
        if unit.kind != "function" or not unit.owner:
            continue
        first_method = next(
            (
                slot
                for slot, other in enumerate(order)
                if units[other].kind == "method" and units[other].owner == unit.owner
            ),
            None,
        )
        current = order.index(index)
        if first_method is not None and first_method < current:
            order.insert(first_method, order.pop(current))
    return order


def declaration_plan(layout: FileLayout, rules: frozenset[Rule] = RULES) -> tuple[list[int | None], list[int]]:
    """Ranks and planned order of the top-level declarations; raises PlanError when no safe order exists."""
    declarations = layout.declarations
    ranks = declaration_ranks(declarations, rules)
    tracked = not layout.dynamic
    if "stepdown" not in rules:
        return ranks, planned_order(declarations, ranks, tracked=tracked)
    priority = _stepdown_priority(declarations, ranks, _callers_in_planned_order(layout, ranks, rules))
    return ranks, planned_order(declarations, ranks, tracked=tracked, priority=priority)


def member_plan(group: MemberGroup, rules: frozenset[Rule], *, tracked: bool) -> tuple[list[int | None], list[int]]:
    """Ranks and planned order of one class's or receiver type's members."""
    members = group.members
    ranks = member_ranks(group, rules)
    if "stepdown" not in rules:
        return ranks, planned_order(members, ranks, tracked=tracked)
    callers = [members[index] for index in planned_order(members, ranks, tracked=tracked)]
    priority = _stepdown_priority(members, ranks, callers)
    return ranks, planned_order(members, ranks, tracked=tracked, priority=priority)


def planned_order(
    units: Sequence[Unit],
    ranks: Sequence[int | None],
    *,
    tracked: bool = True,
    priority: Sequence[int] | None = None,
) -> list[int]:
    """
    Planned position of every unit, as source indices.

    Units ranked None stay in place; the others refill their slots in rank order, then priority order (source
    order by default), except that a unit never moves across one it depends on at import time.
    """
    tiebreak = priority if priority is not None else range(len(units))
    after = precedence(units) if tracked else [frozenset[int]() for _ in units]
    before: list[set[int]] = [set() for _ in units]
    for earlier, later_units in enumerate(after):
        for later in later_units:
            before[later].add(earlier)

    slots = [index for index, rank in enumerate(ranks) if rank is not None]
    # A unit that must stay above a unit that does not move has to land in a slot before it.
    deadline = {
        index: min((other for other in after[index] if ranks[other] is None), default=len(units)) for index in slots
    }
    order = list(range(len(units)))
    placed: set[int] = set()
    for slot in slots:
        candidates = [
            index
            for index in slots
            if index not in placed and _fits(index, slot, before[index], after[index], ranks, placed)
        ]
        candidates = _urgent(candidates, slot, slots, deadline, placed)
        if not candidates:
            raise PlanError(f"{units[slot].name or 'line ' + str(units[slot].line)} cannot be placed")
        chosen = min(candidates, key=lambda index: (ranks[index], tiebreak[index], index))
        placed.add(chosen)
        order[slot] = chosen
    return order


def precedence(units: Sequence[Unit]) -> list[frozenset[int]]:
    """
    For each unit, the later units it must stay above, transitively.

    They share a name one of them binds (read after bind, rebind after read, or bound twice), or a side effect.
    """
    direct = [
        [later for later in range(index + 1, len(units)) if _conflict(unit, units[later])]
        for index, unit in enumerate(units)
    ]
    closure: list[frozenset[int]] = [frozenset()] * len(units)
    for index in reversed(range(len(units))):
        reach = set(direct[index])
        for later in direct[index]:
            reach |= closure[later]
        closure[index] = frozenset(reach)
    return closure


def _declaration_findings(path: Path, layout: FileLayout, rules: frozenset[Rule]) -> list[Finding]:
    declarations = layout.declarations
    findings = _import_findings(path, declarations)
    ranks = declaration_ranks(declarations, rules)
    try:
        ranks, order = declaration_plan(layout, rules)
        position = _positions(order)
    except PlanError as error:
        first = next(unit for unit, rank in zip(declarations, ranks, strict=True) if rank is not None)
        return [
            *findings,
            Finding(path, first.line, f"declarations cannot be reordered safely ({error}); reorder by hand"),
        ]

    (late_types, type_anchors), (late_public, private_anchors), (after_setup, setup_anchors) = _late_declarations(
        declarations, ranks, rules, position
    )
    if late_types:
        anchor = declarations[min(type_anchors)]
        findings.append(
            Finding(
                path,
                late_types[0].line,
                f"{_count(late_types, 'type')} ({_names(late_types)}) {_verb(late_types)} after top-level function "
                f"{anchor.name} (line {anchor.line}); move them above the functions",
            )
        )
    if late_public:
        anchor = declarations[min(private_anchors)]
        findings.append(
            Finding(
                path,
                anchor.line,
                f"private helper {anchor.name} precedes {_count(late_public, 'public definition')} "
                f"({_lines(late_public)}); move it below them",
            )
        )
    if after_setup:
        anchor = declarations[min(setup_anchors)]
        findings.append(
            Finding(
                path,
                anchor.line,
                f"setup code precedes {_count(after_setup, 'definition')} ({_lines(after_setup)}); "
                "move it to the end of the file",
            )
        )
    stray = _out_of_call_order(declarations, ranks, position)
    if stray:
        findings.append(
            Finding(
                path,
                stray[0].line,
                f"{_count(stray, 'private helper')} ({_names(stray)}) {_be(stray)} out of call order; "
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


def _positions(order: Sequence[int]) -> list[int]:
    position = [0] * len(order)
    for slot, index in enumerate(order):
        position[index] = slot
    return position


def _late_declarations(
    declarations: Sequence[Unit], ranks: Sequence[int | None], rules: frozenset[Rule], position: Sequence[int]
) -> list[tuple[list[Unit], list[int]]]:
    """
    Declarations the plan moves below something that should follow them, with the first such offender of each.

    Three categories, each a pair of the late units and their anchors: types below functions, public definitions
    below private helpers, and any definition below setup code. A unit lands in the first category that applies.
    """

    def moved_above(index: int, offender: Callable[[int], bool]) -> list[int]:
        return [earlier for earlier in range(index) if offender(earlier) and position[earlier] > position[index]]

    categories: list[tuple[list[Unit], list[int]]] = [([], []), ([], []), ([], [])]
    for index, unit in enumerate(declarations):
        if ranks[index] is None or unit.kind == "setup":
            continue
        checks = (
            (unit.kind == "class" and "kind" in rules, lambda earlier: declarations[earlier].kind == "function"),
            (ranks[index] == PUBLIC_RANK, lambda earlier: ranks[earlier] == PRIVATE_RANK),
            (True, lambda earlier: ranks[earlier] == BOTTOM_RANK),
        )
        for (applies, offender), (late, anchors) in zip(checks, categories, strict=True):
            offenders = moved_above(index, offender) if applies else []
            if offenders:
                late.append(unit)
                anchors.append(offenders[0])
                break
    return categories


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


def _out_of_call_order(units: Sequence[Unit], ranks: Sequence[int | None], position: Sequence[int]) -> list[Unit]:
    """Private helpers the plan moves among the others: those off a longest run already in planned order."""
    helpers = [index for index, rank in enumerate(ranks) if rank == PRIVATE_RANK]
    keep = set(_longest_increasing(helpers, position))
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
    try:
        ranks, order = member_plan(group, rules, tracked=tracked)
        position = _positions(order)
    except PlanError as error:
        first = group.members[0]
        return [
            Finding(path, first.line, f"members of {group.owner} cannot be reordered safely ({error}); reorder by hand")
        ]
    late_public: list[Unit] = []
    anchors: list[int] = []
    for index, member in enumerate(group.members):
        if ranks[index] != PUBLIC_RANK:
            continue
        offenders = [
            earlier
            for earlier in range(index)
            if ranks[earlier] == PRIVATE_RANK and position[earlier] > position[index]
        ]
        if offenders:
            late_public.append(member)
            anchors.append(offenders[0])
    findings: list[Finding] = []
    if late_public:
        anchor = group.members[min(anchors)]
        findings.append(
            Finding(
                path,
                anchor.line,
                f"private method {group.owner}.{anchor.name} precedes {_count(late_public, 'public method')} "
                f"({_lines(late_public)}); move it below them",
            )
        )
    stray = _out_of_call_order(group.members, ranks, position)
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


def _stepdown_priority(units: Sequence[Unit], ranks: Sequence[int | None], callers: Sequence[Unit]) -> list[int]:
    """
    Priority that orders private helpers depth-first from their callers.

    Each helper goes right after the first caller that reaches it, in call order (callers come in the order they
    will end up in). Helpers nothing calls keep their order after the rest.
    """
    helpers = {unit.name: index for index, unit in enumerate(units) if ranks[index] == PRIVATE_RANK and unit.name}
    sequence: list[int] = []

    def visit(calls: Sequence[str]) -> None:
        for name in calls:
            index = helpers.get(name)
            if index is not None and index not in sequence:
                sequence.append(index)
                visit(units[index].calls)

    helper_units = {id(units[index]) for index in helpers.values()}
    for caller in callers:
        if id(caller) not in helper_units:
            visit(caller.calls)
    for index in helpers.values():
        if index not in sequence:
            sequence.append(index)
            visit(units[index].calls)
    position = {index: order for order, index in enumerate(sequence)}
    return [position.get(index, index) for index in range(len(units))]


def _callers_in_planned_order(layout: FileLayout, ranks: Sequence[int | None], rules: frozenset[Rule]) -> list[Unit]:
    """
    Declarations and members in the order every move except stepdown leaves them.

    Stepdown does not change that order for callers: types and public definitions take their planned slots, class
    members their planned places inside the class, and Go constructors move above the first method of their type.
    """
    declarations = layout.declarations
    tracked = not layout.dynamic
    # Go's fix-only kind order runs first and moves types, consts and vars above the functions, so positions are
    # taken after it. Imports are not kind units and stay on top.
    kind_order = sorted(layout.kind_units, key=lambda unit: KIND_RANKS[unit.kind]) if "kind" in rules else []
    after_kind = {id(unit): index for index, unit in enumerate(kind_order)}

    def place(unit: Unit) -> int:
        return after_kind.get(id(unit), -1) if after_kind else unit.start

    slots = sorted(place(unit) for unit in declarations)
    landing = {planned: slots[slot] for slot, planned in enumerate(planned_order(declarations, ranks, tracked=tracked))}
    key: dict[int, tuple[int, int]] = {
        id(unit): (landing[index], landing[index]) for index, unit in enumerate(declarations)
    }
    for group in layout.groups:
        members = group.members
        try:
            _, order = member_plan(group, rules, tracked=tracked)
        except PlanError:
            order = list(range(len(members)))
        container = next(
            (
                landing[index]
                for index, unit in enumerate(declarations)
                if members and unit.kind == "class" and unit.start <= members[0].start < unit.end
            ),
            None,
        )
        for slot, planned in enumerate(order):
            own = place(members[slot])
            # Class members sit inside the class, after it and in their planned order.
            key[id(members[planned])] = (own, own) if container is None else (container, container + 1 + slot)
    if "constructor" in rules:
        for unit in declarations:
            methods = [
                key[id(member)]
                for group in layout.groups
                for member in group.members
                if member.kind == "method" and member.owner == unit.owner
            ]
            if unit.kind == "function" and unit.owner and methods and min(methods) < key[id(unit)]:
                first = min(methods)
                key[id(unit)] = (first[0], first[1] - 1)
    declared = [_without_member_calls(unit, layout.groups) for unit in declarations]
    key.update({id(new): key[id(old)] for new, old in zip(declared, declarations, strict=True)})
    callers = [*declared, *(member for group in layout.groups for member in group.members)]
    return sorted(callers, key=lambda unit: key[id(unit)])


def _without_member_calls(unit: Unit, groups: Sequence[MemberGroup]) -> Unit:
    """
    For a class whose methods move, drop the calls its methods make.

    Its own calls in source order would follow the methods' old order, so keep only the names its methods don't
    call (class attributes, dunder methods); the methods call the rest, in their planned order.
    """
    if unit.kind != "class":
        return unit
    inside = [member for group in groups for member in group.members if unit.start <= member.start < unit.end]
    if not inside:
        return unit
    called = {name for member in inside for name in member.calls}
    return replace(unit, calls=tuple(name for name in unit.calls if name not in called))


def _fits(
    index: int,
    slot: int,
    must_follow: set[int],
    must_precede: frozenset[int],
    ranks: Sequence[int | None],
    placed: set[int],
) -> bool:
    """
    Whether a unit may fill the slot.

    Its movable predecessors are placed, and it stays on the right side of every unit that does not move.
    """
    for other in must_follow:
        if (ranks[other] is None and other > slot) or (ranks[other] is not None and other not in placed):
            return False
    return not any(ranks[other] is None and other < slot for other in must_precede)


def _urgent(
    candidates: list[int], slot: int, slots: Sequence[int], deadline: dict[int, int], placed: set[int]
) -> list[int]:
    """Narrow the candidates to units whose deadline leaves no spare slot, so a rank preference cannot strand them."""
    waiting = [index for index in slots if index not in placed]
    for limit in sorted({deadline[index] for index in waiting}):
        due = sum(deadline[index] <= limit for index in waiting)
        free = sum(slot <= other < limit for other in slots)
        if due >= free:
            return [index for index in candidates if deadline[index] <= limit]
    return candidates


def _conflict(first: Unit, second: Unit) -> bool:
    return bool(
        first.writes & (second.reads | second.writes) or first.reads & second.writes or first.effects & second.effects
    )
