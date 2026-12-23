"""Extract the declaration model from Python sources, with the names each statement uses at import time."""

from tree_sitter import Node
import tree_sitter_python

from conga.languages.import_names import Statement, with_import_names
from conga.languages.python_names import IMPORTS, dynamic_reason, statement_names
from conga.languages.syntax import field_text, line_number, references, span_start, top_level_nodes
from conga.model import FileLayout, MemberGroup, Unit

_DEFINITIONS = {"function_definition", "class_definition"}


def extract_python(source: bytes) -> FileLayout:
    nodes = top_level_nodes(tree_sitter_python.language(), source)
    layout = FileLayout(blank_lines=2)
    statements: list[Statement] = []
    seen_code = False
    for index, node in enumerate(nodes):
        if node.type == "comment":
            continue
        is_first = not seen_code
        seen_code = True
        if is_first and _is_docstring(node):
            continue
        definition = _definition(node)
        if definition is not None and definition.type == "class_definition":
            layout.groups.append(_members(source, definition))
        unit = _declaration(node, definition, span_start(source, nodes, index))
        statements.append(Statement(unit, statement_names(node)))
    expanded = with_import_names(statements)
    layout.declarations = [statement.unit for statement in expanded]
    layout.dynamic = dynamic_reason(statement.names for statement in expanded)
    return layout


def _is_docstring(node: Node) -> bool:
    return node.type == "expression_statement" and bool(node.children) and node.children[0].type == "string"


def _definition(node: Node) -> Node | None:
    if node.type == "decorated_definition":
        return node.child_by_field_name("definition")
    return node if node.type in _DEFINITIONS else None


def _members(source: bytes, class_node: Node) -> MemberGroup:
    """Methods move; dunder methods and every other class-body statement stay in place."""
    body = class_node.child_by_field_name("body")
    nodes = list(body.children) if body is not None else []
    members = [
        Statement(_member(node, span_start(source, nodes, index)), statement_names(node))
        for index, node in enumerate(nodes)
        if node.type != "comment"
    ]
    return MemberGroup(field_text(class_node, "name"), tuple(member.unit for member in with_import_names(members)))


def _member(node: Node, start: int) -> Unit:
    definition = _definition(node)
    name = field_text(definition, "name") if definition is not None else ""
    if definition is None or definition.type != "function_definition" or _is_dunder(name):
        return Unit("fixed", name, line_number(node), start, node.end_byte, calls=references(node))
    calls = _calls(definition, node)
    return Unit("method", name, line_number(definition), start, node.end_byte, _is_private(name), calls=calls)


def _is_dunder(name: str) -> bool:
    return name.startswith("__") and name.endswith("__")


def _calls(definition: Node, outer: Node) -> tuple[str, ...]:
    """References in a definition's decorators, then its body: the decorators move with it."""
    decorators = [child for child in outer.children if child.type == "decorator"]
    names = [name for node in [*decorators, definition.child_by_field_name("body")] for name in references(node)]
    return tuple(dict.fromkeys(names))


def _is_private(name: str) -> bool:
    return name.startswith("_") and not _is_dunder(name)


def _declaration(node: Node, definition: Node | None, start: int) -> Unit:
    if node.type in IMPORTS:
        return Unit("import", "", line_number(node), start, node.end_byte)
    if definition is None:
        return Unit("setup", "", line_number(node), start, node.end_byte, calls=references(node))
    name = field_text(definition, "name")
    line, calls = line_number(definition), _calls(definition, node)
    if definition.type == "class_definition":
        return Unit("class", name, line, start, node.end_byte, calls=calls)
    return Unit("function", name, line, start, node.end_byte, _is_private(name), calls=calls)
