"""Language-neutral declaration model that extractors produce and the planner orders."""

from collections.abc import Callable
from dataclasses import dataclass, field
from typing import Literal

# "fixed" marks a statement that stays where it is (class attributes, dunder methods, JS load-time code).
type Kind = Literal["import", "class", "const", "var", "function", "setup", "method", "fixed"]
# kind: types before functions (Go also type -> const -> var -> func, fix-only);
# visibility: public before private; setup: Python setup code and Go `init` last;
# constructor: Go New*/Must* constructors before their type's methods (fix-only; funcorder reports it).
# stepdown: each private helper right after the first caller that reaches it, depth-first.
type Rule = Literal["kind", "visibility", "setup", "constructor", "stepdown"]
type Extractor = Callable[[bytes], FileLayout]

RULES: frozenset[Rule] = frozenset({"kind", "visibility", "setup", "constructor", "stepdown"})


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
    # Nothing is public by design (a JS file without exports): functions are only put in call order.
    entry: bool = False
    # Statements and class members in the file, for languages where a move can join two of them (JS without
    # semicolons); a fix must not change it.
    statement_count: int = 0
