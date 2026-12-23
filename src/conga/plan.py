"""Dependency-aware order planner: where each declaration and class member belongs under the active rules."""

from collections.abc import Sequence
from dataclasses import dataclass, replace

from conga.model import RULES, FileLayout, Kind, MemberGroup, Rule, Unit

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
class Plan:
    """Target order of a sequence of units; both lists are parallel to it."""

    # Target rank per unit; None marks units that stay where they are.
    ranks: list[int | None]
    # The source index of the unit planned for each slot.
    order: list[int]

    def positions(self) -> list[int]:
        """The planned slot of each unit, by source index."""
        position = [0] * len(self.order)
        for slot, index in enumerate(self.order):
            position[index] = slot
        return position


@dataclass(frozen=True, slots=True, order=True)
class _Place:
    """Where a caller ends up: a top-level slot, then an offset that orders the units sharing it."""

    slot: int
    offset: int


def declaration_plan(layout: FileLayout, rules: frozenset[Rule] = RULES) -> Plan:
    """Plan the top-level declarations; raises PlanError when no safe order exists."""
    declarations = layout.declarations
    ranks = declaration_ranks(declarations, rules)
    tracked = not layout.dynamic
    if "stepdown" not in rules:
        return Plan(ranks, _planned_order(declarations, ranks, tracked=tracked))
    priority = _stepdown_priority(declarations, ranks, _callers_in_planned_order(layout, ranks, rules))
    return Plan(ranks, _planned_order(declarations, ranks, tracked=tracked, priority=priority))


def member_plan(group: MemberGroup, rules: frozenset[Rule], *, tracked: bool) -> Plan:
    """Plan one class's or receiver type's members; raises PlanError when no safe order exists."""
    members = group.members
    ranks = _member_ranks(group, rules)
    if "stepdown" not in rules:
        return Plan(ranks, _planned_order(members, ranks, tracked=tracked))
    callers = [members[index] for index in _planned_order(members, ranks, tracked=tracked)]
    priority = _stepdown_priority(members, ranks, callers)
    return Plan(ranks, _planned_order(members, ranks, tracked=tracked, priority=priority))


def declaration_ranks(declarations: Sequence[Unit], rules: frozenset[Rule] = RULES) -> list[int | None]:
    """Target rank per declaration; None marks units that stay where they are (imports, early setup)."""
    ranks: list[int | None] = []
    seen_private = False
    for unit in declarations:
        ranks.append(_declaration_rank(unit, rules, below_private=seen_private))
        seen_private = seen_private or unit.private
    return ranks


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


def _planned_order(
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
    after = _precedence(units) if tracked else [frozenset[int]() for _ in units]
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


def _precedence(units: Sequence[Unit]) -> list[frozenset[int]]:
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


def _conflict(first: Unit, second: Unit) -> bool:
    return bool(
        first.writes & (second.reads | second.writes) or first.reads & second.writes or first.effects & second.effects
    )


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
    # Units compare by value, so places are keyed by identity.
    origins = _origins(layout, rules)
    places = _declaration_places(layout, ranks, origins)
    for group in layout.groups:
        places |= _member_places(layout, group, rules, places, origins)
    if "constructor" in rules:
        places |= _constructor_places(layout, places)
    declared = [_without_member_calls(unit, layout.groups) for unit in layout.declarations]
    places |= {id(new): places[id(old)] for new, old in zip(declared, layout.declarations, strict=True)}
    callers = [*declared, *(member for group in layout.groups for member in group.members)]
    return sorted(callers, key=lambda unit: places[id(unit)])


def _origins(layout: FileLayout, rules: frozenset[Rule]) -> dict[int, int]:
    """
    Sort position of every declaration and member before the planner moves it.

    Go's fix-only kind order runs first and moves types, consts and vars above the functions, so positions are
    taken after it. Imports are not kind units and stay on top.
    """
    units = [*layout.declarations, *(member for group in layout.groups for member in group.members)]
    if "kind" not in rules or not layout.kind_units:
        return {id(unit): unit.start for unit in units}
    kind_order = sorted(layout.kind_units, key=lambda unit: KIND_RANKS[unit.kind])
    after_kind = {id(unit): index for index, unit in enumerate(kind_order)}
    return {id(unit): after_kind.get(id(unit), -1) for unit in units}


def _declaration_places(layout: FileLayout, ranks: Sequence[int | None], origins: dict[int, int]) -> dict[int, _Place]:
    declarations = layout.declarations
    slots = sorted(origins[id(unit)] for unit in declarations)
    order = _planned_order(declarations, ranks, tracked=not layout.dynamic)
    return {id(declarations[planned]): _Place(slots[slot], slots[slot]) for slot, planned in enumerate(order)}


def _member_places(
    layout: FileLayout,
    group: MemberGroup,
    rules: frozenset[Rule],
    places: dict[int, _Place],
    origins: dict[int, int],
) -> dict[int, _Place]:
    """Places of one group's members: inside their class and after it, or in their own slots for Go receivers."""
    members = group.members
    if not members:
        return {}
    try:
        order = member_plan(group, rules, tracked=not layout.dynamic).order
    except PlanError:
        order = list(range(len(members)))
    slots = [origins[id(member)] for member in members]
    container = next(
        (places[id(unit)].slot for unit in layout.declarations if unit.kind == "class" and _contains(unit, members[0])),
        None,
    )
    if container is None:
        return {id(members[planned]): _Place(slots[slot], slots[slot]) for slot, planned in enumerate(order)}
    return {id(members[planned]): _Place(container, container + 1 + slot) for slot, planned in enumerate(order)}


def _contains(outer: Unit, inner: Unit) -> bool:
    return outer.start <= inner.start < outer.end


def _constructor_places(layout: FileLayout, places: dict[int, _Place]) -> dict[int, _Place]:
    """New places for the constructors that sit below the first method of the type they build: just above it."""
    methods = [member for group in layout.groups for member in group.members if member.kind == "method"]
    moved: dict[int, _Place] = {}
    for unit in layout.declarations:
        if unit.kind != "function" or not unit.owner:
            continue
        own = places[id(unit)]
        first = min((places[id(method)] for method in methods if method.owner == unit.owner), default=own)
        if first < own:
            moved[id(unit)] = _Place(first.slot, first.offset - 1)
    return moved


def _without_member_calls(unit: Unit, groups: Sequence[MemberGroup]) -> Unit:
    """
    For a class whose methods move, drop the calls its methods make.

    Its own calls in source order would follow the methods' old order, so keep only the names its methods don't
    call (class attributes, dunder methods); the methods call the rest, in their planned order.
    """
    if unit.kind != "class":
        return unit
    inside = [member for group in groups for member in group.members if _contains(unit, member)]
    if not inside:
        return unit
    called = {name for member in inside for name in member.calls}
    return replace(unit, calls=tuple(name for name in unit.calls if name not in called))


def _member_ranks(group: MemberGroup, rules: frozenset[Rule]) -> list[int | None]:
    return [None if member.kind == "fixed" else _visibility_rank(member, rules) for member in group.members]


def _visibility_rank(unit: Unit, rules: frozenset[Rule]) -> int:
    return PRIVATE_RANK if unit.private and "visibility" in rules else PUBLIC_RANK


def _declaration_rank(unit: Unit, rules: frozenset[Rule], *, below_private: bool) -> int | None:
    match unit.kind:
        case "import" | "fixed":
            return None
        case "const":
            # An exported JS value: it only moves to get above a private function.
            return PUBLIC_RANK if below_private and "visibility" in rules else None
        case "setup":
            return BOTTOM_RANK if "setup" in rules and (unit.anchors_bottom or below_private) else None
        case "class":
            return TYPE_RANK if "kind" in rules else PUBLIC_RANK
        case _:
            return _visibility_rank(unit, rules)
