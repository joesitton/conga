"""
Language-neutral tracking of the names statements use at import time.

A language's extractor says what each statement reads, binds, and affects on its own; this module follows
references between the statements of one namespace and attaches the result to their units.
"""

from collections.abc import Mapping, Sequence
from dataclasses import dataclass, replace

from conga.model import Unit

CALL_EFFECT = "<call>"
# Pseudo-name for state a call may change without naming it (os.environ through load_dotenv(), a registry
# through a decorator): every import-time call writes it and every unit that reads names at import time reads
# it, so the two keep their order.
SHARED_STATE = "<state>"


@dataclass(frozen=True, slots=True)
class Names:
    reads: frozenset[str]
    writes: frozenset[str]
    effects: frozenset[str]
    # Names a function body (or a class's method bodies) reads when it is eventually called.
    deferred: frozenset[str] = frozenset()
    # Module names a function body (or a class's method bodies) binds when it is called (Python's `global`).
    deferred_writes: frozenset[str] = frozenset()
    # Names bound before any statement runs (JS function declarations), so readers may sit above them.
    hoisted: frozenset[str] = frozenset()
    star_import: bool = False
    # Calls that reach the namespace by string (Python's `globals()`): those the statement makes at import time,
    # and those a function body makes when it is called.
    dynamic: frozenset[str] = frozenset()
    deferred_dynamic: frozenset[str] = frozenset()

    def with_deferred(self, other: Names) -> Names:
        """Add what the other definition of the same name does when it is called."""
        return replace(
            self,
            deferred=self.deferred | other.deferred,
            deferred_writes=self.deferred_writes | other.deferred_writes,
            deferred_dynamic=self.deferred_dynamic | other.deferred_dynamic,
        )


@dataclass(frozen=True, slots=True)
class Statement:
    unit: Unit
    names: Names


def with_import_names(statements: Sequence[Statement]) -> list[Statement]:
    """Attach import-time names, following references to same-namespace functions and classes into their bodies."""
    bodies: dict[str, Names] = {}
    for statement in statements:
        for name in statement.names.writes | statement.names.hoisted:
            known = bodies.get(name)
            bodies[name] = statement.names if known is None else known.with_deferred(statement.names)
    written = {name for statement in statements for name in statement.names.writes}
    result: list[Statement] = []
    for statement in statements:
        names = _expand(statement.names, bodies)
        # A hoisted name that another statement also binds or changes keeps its order with that statement.
        writes = names.writes | (names.hoisted & written)
        unit = replace(statement.unit, reads=names.reads, writes=writes, effects=names.effects)
        result.append(Statement(unit, names))
    return result


def _expand(names: Names, bodies: Mapping[str, Names]) -> Names:
    """
    Add what every same-namespace function or class the statement reads at import time reads and binds.

    Names those bodies bind when called are included; import-time calls and reads are then linked through
    SHARED_STATE.
    """
    reads = set(names.reads)
    writes = set(names.writes)
    dynamic = set(names.dynamic)
    pending = list(names.reads)
    while pending:
        body = bodies.get(pending.pop())
        if body is None:
            continue
        writes |= body.deferred_writes
        dynamic |= body.deferred_dynamic
        for name in body.deferred:
            if name not in reads:
                reads.add(name)
                pending.append(name)
    calls = CALL_EFFECT in names.effects
    effects = names.effects | (frozenset(reads) if calls else frozenset())
    if calls:
        writes.add(SHARED_STATE)
    if reads:
        reads.add(SHARED_STATE)
    return replace(names, reads=frozenset(reads), writes=frozenset(writes), effects=effects, dynamic=frozenset(dynamic))
