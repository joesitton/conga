"""
What a JavaScript or TypeScript statement reads, binds, and affects while its module loads.

Function bodies run later, except those handed to a call (`xs.map(() => ...)`, an IIFE), which the call may run
at once. Methods, constructors and instance fields run when the class is used. Types never run.
"""

from collections.abc import Iterator
from dataclasses import dataclass

from tree_sitter import Node

from conga.languages.import_names import CALL_EFFECT, Names
from conga.languages.syntax import node_text

TYPE_DECLARATIONS = frozenset({"type_alias_declaration", "interface_declaration"})
CLASSES = frozenset({"class_declaration", "abstract_class_declaration", "class"})
FUNCTION_VALUES = frozenset({"arrow_function", "function_expression", "generator_function"})
FUNCTION_DECLARATIONS = frozenset({"function_declaration", "generator_function_declaration", "function_signature"})
VALUE_DECLARATIONS = frozenset({"lexical_declaration", "variable_declaration"})

_FUNCTIONS = FUNCTION_VALUES | FUNCTION_DECLARATIONS | {"method_definition"}
_FIELDS = frozenset({"public_field_definition", "field_definition"})
_IDENTIFIERS = frozenset({"identifier", "shorthand_property_identifier"})
# Syntax that names nothing at run time. An export list exposes live bindings, so it reads nothing either.
_NOT_RUN = TYPE_DECLARATIONS | {
    "ambient_declaration",
    "export_clause",
    "implements_clause",
    "import_statement",
    "type_annotation",
    "type_arguments",
    "type_parameters",
}


@dataclass(frozen=True, slots=True)
class _Pending:
    node: Node
    # Code handed to a call, which may run its functions.
    called: bool


class _Walker:
    """Collects names with a stack instead of recursion, because a long expression nests thousands of levels deep."""

    def __init__(self) -> None:
        self.reads: set[str] = set()
        self.writes: set[str] = set()
        self.hoisted: set[str] = set()
        self.deferred: set[str] = set()
        self.calls = False
        self.decorated = False
        self._pending: list[_Pending] = []

    def walk(self, node: Node) -> None:
        """Record what evaluating a node does."""
        self._visit(node, called=False)
        while self._pending:
            item = self._pending.pop()
            self._evaluate(item.node, called=item.called)

    def _visit(self, node: Node, *, called: bool) -> None:
        self._pending.append(_Pending(node, called))

    def _evaluate(self, node: Node, *, called: bool) -> None:
        match node.type:
            case kind if kind in _NOT_RUN:
                return
            case kind if kind in _IDENTIFIERS:
                self.reads.add(node_text(node))
            case kind if kind in _FUNCTIONS:
                self._function(node, called=called)
            case kind if kind in CLASSES:
                self._class(node, called=called)
            case "variable_declarator":
                self._declarator(node, called=called)
            case "internal_module" | "module":
                self._namespace(node)
            case "call_expression" | "new_expression" | "await_expression" | "decorator":
                self.calls = True
                self.decorated = self.decorated or node.type == "decorator"
                self._children(node, called=True)
            case _:
                self._record_changes(node)
                self._children(node, called=called)

    def _function(self, node: Node, *, called: bool) -> None:
        parent = node.parent
        if node.type in FUNCTION_DECLARATIONS and parent is not None and parent.type in {"program", "export_statement"}:
            self.hoisted |= binding_names(node.child_by_field_name("name"))
        elif node.type in FUNCTION_DECLARATIONS:
            # Declared inside a block that runs now, which may also call it.
            called = True
        self._later(node, called=called)

    def _later(self, node: Node, *, called: bool) -> None:
        names = {node_text(item) for item in _run_nodes(node) if item.type in _IDENTIFIERS}
        if called:
            self.reads |= names
        else:
            self.deferred |= names

    def _class(self, node: Node, *, called: bool) -> None:
        if node.type != "class":
            name = node.child_by_field_name("name")
            self.writes |= {node_text(name)} if name is not None else set()
        body = node.child_by_field_name("body")
        for child in node.named_children:
            if child.type in {"class_heritage", "decorator"}:
                self._visit(child, called=called)
        for member in body.named_children if body is not None else []:
            self._member(member, called=called)

    def _member(self, member: Node, *, called: bool) -> None:
        if member.type in {"decorator", "class_static_block"}:
            self._visit(member, called=called)
            return
        computed = [child for child in member.named_children if child.type == "computed_property_name"]
        for child in [*decorators(member), *computed]:
            self._visit(child, called=called)
        value = member.child_by_field_name("value")
        if member.type == "method_definition":
            self._later(member, called=called)
        elif member.type in _FIELDS and value is not None:
            if any(child.type == "static" for child in member.children):
                self._visit(value, called=called)
            else:
                self._later(value, called=called)

    def _declarator(self, node: Node, *, called: bool) -> None:
        name, value = node.child_by_field_name("name"), node.child_by_field_name("value")
        self.writes |= binding_names(name)
        if name is not None and name.type != "identifier":
            # A destructuring pattern can hold default values and computed keys.
            self._visit(name, called=called)
        if value is not None:
            self._visit(value, called=called)

    def _namespace(self, node: Node) -> None:
        self.calls = True
        self.writes |= binding_names(node.child_by_field_name("name"))
        self._later(node, called=True)

    def _children(self, node: Node, *, called: bool) -> None:
        for child in node.named_children:
            self._visit(child, called=called)

    def _record_changes(self, node: Node) -> None:
        match node.type:
            case "assignment_expression" | "augmented_assignment_expression" | "for_in_statement":
                self.writes |= binding_names(node.child_by_field_name("left"))
            case "update_expression" | "unary_expression":
                # `delete x.y` changes x; other unary operators only add a harmless ordering constraint.
                self.writes |= binding_names(node.child_by_field_name("argument"))
            case "enum_declaration":
                self.writes |= binding_names(node.child_by_field_name("name"))
            case "import_alias":
                # `import A = NS.B` runs in place, unlike other imports.
                self.writes |= binding_names(node.named_children[0])


def load_names(node: Node) -> Names:
    """Names for one top-level statement."""
    walker = _Walker()
    walker.walk(node)
    # A decorator may call what it decorates, or instantiate the class.
    reads = walker.reads | (walker.deferred if walker.decorated else set())
    return Names(
        reads=frozenset(reads),
        writes=frozenset(walker.writes),
        effects=frozenset(reads | {CALL_EFFECT}) if walker.calls else frozenset(),
        # Using a value may call what it was built from: `const actions = { load }`, an alias, a base class.
        deferred=frozenset(walker.deferred | walker.reads),
        hoisted=frozenset(walker.hoisted),
    )


def decorators(member: Node) -> list[Node]:
    """Decorators of a class member and of its parameters; all run when the class is defined."""
    parameters = member.child_by_field_name("parameters")
    owners = [member, *(parameters.named_children if parameters is not None else [])]
    return [child for owner in owners for child in owner.named_children if child.type == "decorator"]


def binding_names(target: Node | None) -> set[str]:
    """Names a declaration or assignment target binds, or whose object it changes in place (`x.a = v`)."""
    if target is None:
        return set()
    match target.type:
        case "identifier" | "shorthand_property_identifier_pattern":
            return {node_text(target)}
        case "member_expression" | "subscript_expression" | "non_null_expression":
            return binding_names(target.child_by_field_name("object") or target.named_children[0])
        case "pair_pattern":
            return binding_names(target.child_by_field_name("value"))
        case "assignment_pattern" | "object_assignment_pattern":
            return binding_names(target.child_by_field_name("left"))
        case "object_pattern" | "array_pattern" | "rest_pattern" | "parenthesized_expression":
            return {name for child in target.named_children for name in binding_names(child)}
        case _:
            return set()


def value_names(declaration: Node) -> set[str]:
    """Names a `const`, `let` or `var` statement binds."""
    declarators = [child for child in declaration.named_children if child.type == "variable_declarator"]
    return {name for item in declarators for name in binding_names(item.child_by_field_name("name"))}


def uses_commonjs_exports(root: Node) -> bool:
    """Whether a file uses the `exports` or `module.exports` of CommonJS, not a variable of its own with that name."""
    return any(
        node.type in _IDENTIFIERS and node_text(node) == "exports"
        for node in _run_nodes(root, unless_declared="exports")
    ) or any(
        node.type == "member_expression" and node_text(node) == "module.exports"
        for node in _run_nodes(root, unless_declared="module")
    )


def references(node: Node) -> tuple[str, ...]:
    """Names a declaration refers to in order of first appearance, with its own members (`this.x`, `a.#x`)."""
    names: dict[str, None] = {}
    for item in _run_nodes(node):
        if item.type in _IDENTIFIERS:
            names.setdefault(node_text(item), None)
        elif item.type == "member_expression":
            owner, member = item.child_by_field_name("object"), item.child_by_field_name("property")
            own = owner is not None and owner.type == "this"
            if member is not None and (own or member.type == "private_property_identifier"):
                names.setdefault(node_text(member), None)
    return tuple(names)


def _run_nodes(node: Node, *, unless_declared: str = "") -> Iterator[Node]:
    """
    The node and everything under it in source order, without type syntax.

    With unless_declared, functions and blocks that declare that name themselves are left out.
    """
    pending = [node]
    while pending:
        current = pending.pop()
        if current.type in _NOT_RUN or (unless_declared and unless_declared in _scope_names(current)):
            continue
        yield current
        pending.extend(reversed(current.named_children))


def _scope_names(scope: Node) -> set[str]:
    """
    Names a function takes as parameters, or a block declares directly.

    A top-level `var` is left out: in Node, `var exports` there is the CommonJS variable itself.
    """
    if scope.type in _FUNCTIONS:
        parameters = scope.child_by_field_name("parameters")
        targets = [scope.child_by_field_name("parameter"), *(parameters.named_children if parameters else [])]
        return {name for target in targets for name in binding_names(target)}
    if scope.type not in {"program", "statement_block"}:
        return set()
    ignored = "variable_declaration" if scope.type == "program" else ""
    statements = [statement for statement in scope.named_children if statement.type != ignored]
    return {name for statement in statements for name in _declared_names(statement)}


def _declared_names(statement: Node) -> set[str]:
    if statement.type in VALUE_DECLARATIONS:
        return value_names(statement)
    if statement.type in FUNCTION_DECLARATIONS | CLASSES:
        return binding_names(statement.child_by_field_name("name"))
    return set()
