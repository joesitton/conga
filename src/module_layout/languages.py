"""Tree-sitter extractors that turn Python and Go sources into the neutral declaration model."""

from collections.abc import Callable, Sequence
from dataclasses import replace
from pathlib import Path

from tree_sitter import Language, Node, Parser
import tree_sitter_go
import tree_sitter_python

from module_layout.model import FileLayout, MemberGroup, Unit
from module_layout.python_names import Names, dynamic_reason, expand, statement_names

Extractor = Callable[[bytes], FileLayout]

SKIPPED_PARTS = {".git", ".venv", "__pycache__", "node_modules", "pb", "vendor"}

_PYTHON_IMPORTS = {"import_statement", "import_from_statement", "future_import_statement"}
_PYTHON_DEFINITIONS = {"function_definition", "class_definition"}


def extract_python(source: bytes) -> FileLayout:
    nodes = list(_parse(tree_sitter_python.language(), source).children)
    layout = FileLayout(blank_lines=2)
    statements: list[tuple[Unit, Names]] = []
    seen_code = False
    for index, node in enumerate(nodes):
        if node.type == "comment":
            continue
        is_first = not seen_code
        seen_code = True
        if is_first and _is_docstring(node):
            continue
        start = _span_start(source, nodes, index)
        definition = _python_definition(node)
        if node.type in _PYTHON_IMPORTS:
            unit = Unit("import", "", _line(node), start, node.end_byte)
        elif definition is not None:
            unit = _python_unit(definition, start, node)
            if definition.type == "class_definition":
                layout.groups.append(_python_members(source, definition))
        else:
            unit = Unit("setup", "", _line(node), start, node.end_byte, calls=_references(node))
        statements.append((unit, statement_names(node)))
    expanded = _with_names(statements)
    layout.declarations = [unit for unit, _ in expanded]
    layout.dynamic = dynamic_reason(names for _, names in expanded)
    return layout


def extract_go(source: bytes) -> FileLayout:
    nodes = list(_parse(tree_sitter_go.language(), source).children)
    layout = FileLayout()
    methods: dict[str, list[Unit]] = {}
    types = {name for node in nodes if node.type == "type_declaration" for name in _go_type_names(node)}
    for index, node in enumerate(nodes):
        start = _span_start(source, nodes, index)
        unit: Unit | None = None
        if node.type == "import_declaration":
            layout.declarations.append(Unit("import", "", _line(node), start, node.end_byte))
        elif node.type in {"const_declaration", "var_declaration"}:
            unit = Unit("const" if node.type == "const_declaration" else "var", "", _line(node), start, node.end_byte)
        elif node.type == "type_declaration":
            unit = Unit("class", _go_type_name(node), _line(node), start, node.end_byte)
            layout.declarations.append(unit)
        elif node.type == "function_declaration":
            name = _field_text(node, "name")
            calls = _references(node.child_by_field_name("body"))
            if name == "init":
                unit = Unit("setup", name, _line(node), start, node.end_byte, anchors_bottom=True, calls=calls)
            else:
                owner = _go_constructed_type(node, types)
                private = _go_private(name)
                unit = Unit("function", name, _line(node), start, node.end_byte, private, owner=owner, calls=calls)
            layout.declarations.append(unit)
        elif node.type == "method_declaration":
            name = _field_text(node, "name")
            receiver = _go_receiver(node)
            calls = _references(node.child_by_field_name("body"))
            private = _go_private(name)
            unit = Unit("method", name, _line(node), start, node.end_byte, private, owner=receiver, calls=calls)
            methods.setdefault(receiver, []).append(unit)
        if unit is not None:
            layout.kind_units.append(unit)
    layout.groups.extend(MemberGroup(owner, tuple(members)) for owner, members in methods.items())
    return layout


def is_generated(source: bytes, path: Path) -> bool:
    head = source[:2048]
    return path.suffix == ".go" and (b"Code generated" in head or b"DO NOT EDIT" in head)


def _parse(language: object, source: bytes) -> Node:
    return Parser(Language(language)).parse(source).root_node


def _is_docstring(node: Node) -> bool:
    return node.type == "expression_statement" and bool(node.children) and node.children[0].type == "string"


def _span_start(source: bytes, siblings: Sequence[Node], index: int) -> int:
    """Start of a declaration, extended upward over the comment blocks above it (at most one blank line apart)."""
    first = siblings[index]
    for previous in reversed(siblings[:index]):
        adjacent = first.start_point.row - previous.end_point.row <= 2
        if previous.type != "comment" or not adjacent or not _starts_line(source, previous):
            break
        first = previous
    return first.start_byte


def _starts_line(source: bytes, node: Node) -> bool:
    line_start = source.rfind(b"\n", 0, node.start_byte) + 1
    return not source[line_start : node.start_byte].strip()


def _python_definition(node: Node) -> Node | None:
    if node.type == "decorated_definition":
        return node.child_by_field_name("definition")
    return node if node.type in _PYTHON_DEFINITIONS else None


def _line(node: Node) -> int:
    return node.start_point.row + 1


def _python_unit(definition: Node, start: int, outer: Node) -> Unit:
    name = _field_text(definition, "name")
    is_class = definition.type == "class_definition"
    return Unit(
        "class" if is_class else "function",
        name,
        _line(definition),
        start,
        outer.end_byte,
        private=not is_class and _python_private(name),
        calls=_python_calls(definition, outer),
    )


def _field_text(node: Node, field: str) -> str:
    child = node.child_by_field_name(field)
    return _text(child) if child is not None else ""


def _text(node: Node) -> str:
    return (node.text or b"").decode()


def _python_private(name: str) -> bool:
    return name.startswith("_") and not (name.startswith("__") and name.endswith("__"))


def _python_calls(definition: Node, outer: Node) -> tuple[str, ...]:
    """References in a definition's decorators, then its body: the decorators move with it."""
    decorators = [child for child in outer.children if child.type == "decorator"]
    names = [name for node in [*decorators, definition.child_by_field_name("body")] for name in _references(node)]
    return tuple(dict.fromkeys(names))


def _references(node: Node | None) -> tuple[str, ...]:
    """Names (including attribute and Go selector names) in order of first appearance, for call order."""
    names: dict[str, None] = {}
    pending = [node] if node is not None else []
    while pending:
        current = pending.pop()
        if current.type in {"identifier", "field_identifier"}:
            names.setdefault(_text(current), None)
        pending.extend(reversed(current.named_children))
    return tuple(names)


def _python_members(source: bytes, class_node: Node) -> MemberGroup:
    """Methods move; dunder methods and every other class-body statement stay in place."""
    body = class_node.child_by_field_name("body")
    nodes = list(body.children) if body is not None else []
    members: list[tuple[Unit, Names]] = []
    for index, node in enumerate(nodes):
        if node.type == "comment":
            continue
        definition = _python_definition(node)
        start = _span_start(source, nodes, index)
        name = _field_text(definition, "name") if definition is not None else ""
        dunder = name.startswith("__") and name.endswith("__")
        if definition is not None and definition.type == "function_definition" and not dunder:
            calls = _python_calls(definition, node)
            unit = Unit("method", name, _line(definition), start, node.end_byte, _python_private(name), calls=calls)
        else:
            unit = Unit("fixed", name, _line(node), start, node.end_byte, calls=_references(node))
        members.append((unit, statement_names(node)))
    return MemberGroup(_field_text(class_node, "name"), tuple(unit for unit, _ in _with_names(members)))


def _with_names(statements: Sequence[tuple[Unit, Names]]) -> list[tuple[Unit, Names]]:
    """Attach import-time names, following references to same-namespace functions and classes into their bodies."""
    bodies: dict[str, Names] = {}
    for _, names in statements:
        for name in names.writes:
            known = bodies.get(name)
            bodies[name] = (
                names
                if known is None
                else replace(
                    known,
                    deferred=known.deferred | names.deferred,
                    deferred_writes=known.deferred_writes | names.deferred_writes,
                    deferred_dynamic=known.deferred_dynamic | names.deferred_dynamic,
                )
            )
    result: list[tuple[Unit, Names]] = []
    for unit, names in statements:
        expanded = expand(names, bodies)
        result.append((replace(unit, reads=expanded.reads, writes=expanded.writes, effects=expanded.effects), expanded))
    return result


def _go_type_names(node: Node) -> set[str]:
    """Every name a type declaration declares, including grouped `type ( ... )` specs and aliases."""
    return {
        _field_text(spec, "name")
        for spec in node.children
        if spec.type in {"type_spec", "type_alias"} and _field_text(spec, "name")
    }


def _go_type_name(node: Node) -> str:
    for spec in node.children:
        if spec.type in {"type_spec", "type_alias"}:
            return _field_text(spec, "name")
    return ""


def _go_constructed_type(function: Node, types: set[str]) -> str:
    """
    The type a function builds, as funcorder v0.6.0 defines a constructor.

    A constructor is an exported name starting with new or must (any case) and longer than that prefix, whose first
    result is a type declared in the same file or a pointer to one. Generic instantiations do not count.
    """
    name = _field_text(function, "name")
    result = function.child_by_field_name("result")
    lowered = name.lower()
    prefixed = any(lowered.startswith(prefix) and len(name) > len(prefix) for prefix in ("new", "must"))
    if _go_private(name) or not prefixed or result is None:
        return ""
    first: Node | None = result
    if result.type == "parameter_list":
        parameters = [child for child in result.named_children if child.type == "parameter_declaration"]
        first = parameters[0].child_by_field_name("type") if parameters else None
    if first is not None and first.type == "pointer_type":
        first = next(iter(first.named_children), None)
    type_name = _text(first) if first is not None and first.type == "type_identifier" else ""
    return type_name if type_name in types else ""


def _go_private(name: str) -> bool:
    return not name[:1].isupper()


def _go_receiver(method: Node) -> str:
    receiver = method.child_by_field_name("receiver")
    pending = [receiver] if receiver is not None else []
    while pending:
        node = pending.pop(0)
        if node.type == "type_identifier":
            return _text(node)
        pending.extend(node.children)
    return ""


EXTRACTORS: dict[str, Extractor] = {
    ".py": extract_python,
    ".go": extract_go,
}

LANGUAGE_NAMES: dict[str, str] = {
    ".py": "python",
    ".go": "go",
}
