"""
What a Python statement reads, binds, and affects when its module or class body runs.

Function bodies, lambda bodies, and annotations (lazy since Python 3.14, PEP 649) run later, so they add no
import-time reads of their own. A name read at import time that refers to a function or class defined in the
same namespace pulls in what that function body (or the class's method bodies) reads, because the reference
is usually a call.
"""

from collections.abc import Iterable, Mapping
from dataclasses import dataclass, replace

from tree_sitter import Node

# Decorators that only wrap or mark the definition; applying them registers nothing in source order.
PURE_DECORATORS = frozenset(
    {
        "abstractmethod",
        "asynccontextmanager",
        "cache",
        "cached_property",
        "classmethod",
        "contextmanager",
        "dataclass",
        "final",
        "lru_cache",
        "overload",
        "override",
        "property",
        "staticmethod",
        "total_ordering",
        "wraps",
    }
)
_ACCESSOR_DECORATORS = frozenset({"setter", "getter", "deleter"})
# Calls that read or write the module namespace by string, which name tracking cannot follow.
DYNAMIC_CALLS = frozenset({"globals", "vars", "exec", "eval"})
CALL_EFFECT = "<call>"
# Pseudo-name for state a call may change without naming it (os.environ through load_dotenv(), a registry
# through a decorator): every import-time call writes it and every unit that reads names at import time reads
# it, so the two keep their order.
SHARED_STATE = "<state>"

_IMPORTS = frozenset({"import_statement", "import_from_statement", "future_import_statement"})
# Nodes that are statements even where an expression is expected (a class body, a nested definition).
_NESTED_STATEMENTS = frozenset({"function_definition", "class_definition", "decorated_definition"} | _IMPORTS)
# Nodes whose names come only from one field; their other children add nothing.
_SINGLE_CHILD_FIELDS = {"attribute": "object", "keyword_argument": "value"}
_TARGET_CONTAINERS = frozenset(
    {
        "pattern_list",
        "tuple_pattern",
        "list_pattern",
        "tuple",
        "list",
        "parenthesized_expression",
        "list_splat_pattern",
        # `del a[k], b[k]` groups its targets this way.
        "expression_list",
    }
)


@dataclass(frozen=True, slots=True)
class Names:
    reads: frozenset[str]
    writes: frozenset[str]
    effects: frozenset[str]
    # Names a function body (or a class's method bodies) reads when it is eventually called.
    deferred: frozenset[str] = frozenset()
    # Module names a function body (or a class's method bodies) binds through `global` when it is called.
    deferred_writes: frozenset[str] = frozenset()
    star_import: bool = False
    # DYNAMIC_CALLS the statement makes at import time, and those a function body makes when it is called.
    dynamic: frozenset[str] = frozenset()
    deferred_dynamic: frozenset[str] = frozenset()


class _Walker:
    def __init__(self) -> None:
        self.reads: set[str] = set()
        self.writes: set[str] = set()
        # Names whose object an assignment or deletion changes in place (`x[k] = v`, `x.a = v`).
        self.mutations: set[str] = set()
        self.effects: set[str] = set()
        self.deferred: set[str] = set()
        self.deferred_writes: set[str] = set()
        self.dynamic: set[str] = set()
        self.deferred_dynamic: set[str] = set()
        self.calls = False
        self.star_import = False

    def statement(self, node: Node) -> None:
        if node.type == "decorated_definition":
            impure = False
            for child in node.children:
                if child.type == "decorator":
                    impure = self._decorator(child) or impure
            definition = node.child_by_field_name("definition")
            if definition is None:
                return
            inner = _Walker()
            inner.statement(definition)
            self._merge(inner, keep_writes=True)
            if impure:
                # Applying the decorator is a call that may call the definition (or instantiate the class).
                self.calls = True
                self.reads |= inner.deferred
                self.writes |= inner.deferred_writes
                self.dynamic |= inner.deferred_dynamic
        elif node.type == "function_definition":
            self._function(node)
        elif node.type == "class_definition":
            self._class(node)
        elif node.type in _IMPORTS:
            self._import(node)
        elif node.type == "type_alias_statement":
            self.writes |= _targets(node.child_by_field_name("left"))
        else:
            self._expression(node)

    def _decorator(self, decorator: Node) -> bool:
        """Walk one decorator; whether applying it may do more than wrap or mark the definition."""
        expression = next((child for child in decorator.named_children if child.type != "comment"), None)
        if expression is None:
            return False
        target = expression.child_by_field_name("function") if expression.type == "call" else expression
        if target is not None and _is_pure(target):
            # Configuring a pure decorator (`@dataclass(frozen=True)`) is not a call with effects, but calls in
            # its arguments are.
            self._expression(target)
            arguments = expression.child_by_field_name("arguments") if expression.type == "call" else None
            if arguments is not None:
                self._expression(arguments)
            return False
        self._expression(expression)
        root = _root(target) if target is not None else ""
        if root:
            self.effects.add(root)
        return True

    def _expression(self, node: Node) -> None:
        kind = node.type
        if kind == "comment":
            return
        if kind in _NESTED_STATEMENTS:
            self.statement(node)
        elif kind == "lambda":
            self.deferred |= _identifiers(node)
            self.deferred_dynamic |= _dynamic_calls(node)
        elif kind == "identifier":
            self.reads.add(_text(node))
        elif kind in _SINGLE_CHILD_FIELDS:
            self._expression_field(node, _SINGLE_CHILD_FIELDS[kind])
        elif kind in {"assignment", "augmented_assignment"}:
            self._assignment(node)
        else:
            self._record_bindings(node)
            for child in node.named_children:
                self._expression(child)

    def _expression_field(self, node: Node, field: str) -> None:
        child = node.child_by_field_name(field)
        if child is not None:
            self._expression(child)

    def _assignment(self, node: Node) -> None:
        self.writes |= _targets(node.child_by_field_name("left"))
        self.mutations |= _mutated(node.child_by_field_name("left"))
        self._expression_field(node, "left")
        self._expression_field(node, "right")

    def _record_bindings(self, node: Node) -> None:
        kind = node.type
        if kind == "call":
            self.calls = True
            self.dynamic |= _dynamic_calls(node, deep=False)
        elif kind in {"for_statement", "for_in_clause"}:
            self.writes |= _targets(node.child_by_field_name("left"))
        elif kind == "as_pattern":
            self.writes |= _targets(node.child_by_field_name("alias"))
        elif kind == "named_expression":
            self.writes |= _targets(node.child_by_field_name("name"))
        elif kind == "delete_statement":
            for child in node.named_children:
                self.writes |= _targets(child)
                self.mutations |= _mutated(child)

    def _merge(self, inner: _Walker, *, keep_writes: bool) -> None:
        self.reads |= inner.reads
        if keep_writes:
            self.writes |= inner.writes
        self.mutations |= inner.mutations
        self.effects |= inner.effects
        self.deferred |= inner.deferred
        self.deferred_writes |= inner.deferred_writes
        self.dynamic |= inner.dynamic
        self.deferred_dynamic |= inner.deferred_dynamic
        self.calls = self.calls or inner.calls
        self.star_import = self.star_import or inner.star_import

    def _function(self, node: Node) -> None:
        self.writes |= _targets(node.child_by_field_name("name"))
        parameters = node.child_by_field_name("parameters")
        for parameter in parameters.named_children if parameters is not None else []:
            value = parameter.child_by_field_name("value")
            if value is not None:
                self._expression(value)
        body = node.child_by_field_name("body")
        if body is not None:
            self.deferred |= _identifiers(body)
            self.deferred_writes |= _global_names(body)
            self.deferred_dynamic |= _dynamic_calls(body)

    def _class(self, node: Node) -> None:
        self.writes |= _targets(node.child_by_field_name("name"))
        superclasses = node.child_by_field_name("superclasses")
        if superclasses is not None:
            before = set(self.reads)
            self._expression(superclasses)
            # Subclass creation can register with the base (__init_subclass__, metaclasses).
            self.effects |= self.reads - before
        body = node.child_by_field_name("body")
        for statement in body.named_children if body is not None else []:
            inner = _Walker()
            inner.statement(statement)
            # Class-body bindings are class attributes, not module names; in-place changes still reach out.
            self._merge(inner, keep_writes=False)

    def _import(self, node: Node) -> None:
        if node.type == "future_import_statement":
            return
        if any(child.type == "wildcard_import" for child in node.children):
            self.star_import = True
            return
        module = node.child_by_field_name("module_name")
        for child in node.named_children:
            if child is module:
                continue
            if child.type == "aliased_import":
                self.writes |= _targets(child.child_by_field_name("alias"))
            elif child.type == "dotted_name":
                parts = [part for part in child.named_children if part.type == "identifier"]
                if parts:
                    bound = parts[-1] if node.type == "import_from_statement" else parts[0]
                    self.writes.add(_text(bound))


def statement_names(node: Node) -> Names:
    walker = _Walker()
    walker.statement(node)
    effects = set(walker.effects)
    if walker.calls:
        effects |= walker.reads | {CALL_EFFECT}
    return Names(
        reads=frozenset(walker.reads),
        writes=frozenset(walker.writes | walker.mutations),
        effects=frozenset(effects),
        deferred=frozenset(walker.deferred),
        deferred_writes=frozenset(walker.deferred_writes),
        star_import=walker.star_import,
        dynamic=frozenset(walker.dynamic),
        deferred_dynamic=frozenset(walker.deferred_dynamic),
    )


def expand(names: Names, bodies: Mapping[str, Names]) -> Names:
    """
    Add what every same-namespace function or class the statement reads at import time reads and binds.

    Names bound through `global` when called are included; import-time calls and reads are then linked through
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


def dynamic_reason(all_names: Iterable[Names]) -> str:
    for names in all_names:
        if names.star_import:
            return "the module uses `from ... import *`"
        if names.dynamic:
            return f"the module calls {min(names.dynamic)}() at import time"
    return ""


def _targets(node: Node | None) -> set[str]:
    if node is None:
        return set()
    if node.type == "identifier":
        return {_text(node)}
    if node.type in _TARGET_CONTAINERS:
        names: set[str] = set()
        for child in node.named_children:
            names |= _targets(child)
        return names
    return set()


def _text(node: Node) -> str:
    return (node.text or b"").decode()


def _is_pure(target: Node) -> bool:
    if target.type == "attribute":
        attribute = target.child_by_field_name("attribute")
        name = _text(attribute) if attribute is not None else ""
        return name in PURE_DECORATORS or name in _ACCESSOR_DECORATORS
    return target.type == "identifier" and _text(target) in PURE_DECORATORS


def _root(node: Node) -> str:
    while node.type in {"attribute", "call", "subscript"}:
        child = node.child_by_field_name("object" if node.type != "call" else "function")
        if child is None:
            child = node.child_by_field_name("value")
        if child is None:
            return ""
        node = child
    return _text(node) if node.type == "identifier" else ""


def _identifiers(node: Node) -> set[str]:
    names: set[str] = set()
    pending = [node]
    while pending:
        current = pending.pop()
        if current.type == "identifier":
            names.add(_text(current))
        pending.extend(current.named_children)
    return names


def _dynamic_calls(node: Node, *, deep: bool = True) -> set[str]:
    """
    DYNAMIC_CALLS called by bare name: the call itself, or (deep) every such call inside the node.

    `vars(obj)` only reads obj's attributes; just `vars()` reaches the namespace.
    """
    names: set[str] = set()
    pending = [node]
    while pending:
        current = pending.pop()
        if current.type == "call":
            function = current.child_by_field_name("function")
            name = _text(function) if function is not None and function.type == "identifier" else ""
            arguments = current.child_by_field_name("arguments")
            with_arguments = arguments is not None and bool(arguments.named_children)
            if name in DYNAMIC_CALLS and not (name == "vars" and with_arguments):
                names.add(name)
        if deep:
            pending.extend(current.named_children)
    return names


def _mutated(node: Node | None) -> set[str]:
    """Root names of subscript and attribute targets, whose objects the assignment changes in place."""
    if node is None:
        return set()
    if node.type in {"subscript", "attribute"}:
        root = _root(node)
        return {root} if root else set()
    if node.type in _TARGET_CONTAINERS:
        names: set[str] = set()
        for child in node.named_children:
            names |= _mutated(child)
        return names
    return set()


def _global_names(body: Node) -> set[str]:
    names: set[str] = set()
    pending = [body]
    while pending:
        current = pending.pop()
        if current.type == "global_statement":
            names |= {_text(child) for child in current.named_children if child.type == "identifier"}
        pending.extend(current.named_children)
    return names
