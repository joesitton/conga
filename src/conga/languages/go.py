"""Extract the declaration model from Go sources; Go declarations carry no ordering constraints."""

from collections.abc import Iterator
from pathlib import Path

from tree_sitter import Node
import tree_sitter_go

from conga.languages.syntax import field_text, line_number, node_text, references, root_node, span_start
from conga.model import FileLayout, MemberGroup, Unit


def extract_go(source: bytes) -> FileLayout:
    nodes = root_node(tree_sitter_go.language(), source).children
    layout = FileLayout()
    methods: dict[str, list[Unit]] = {}
    types = {name for node in nodes if node.type == "type_declaration" for name in _type_names(node)}
    for index, node in enumerate(nodes):
        unit = _unit(node, span_start(source, nodes, index), types)
        if unit is None:
            continue
        if unit.kind == "method":
            methods.setdefault(unit.owner, []).append(unit)
        elif unit.kind not in {"const", "var"}:
            layout.declarations.append(unit)
        if unit.kind != "import":
            layout.kind_units.append(unit)
    layout.groups.extend(MemberGroup(owner, tuple(members)) for owner, members in methods.items())
    return layout


def is_generated_go(_path: Path, source: bytes) -> bool:
    head = source[:2048]
    return b"Code generated" in head or b"DO NOT EDIT" in head


def _type_names(node: Node) -> Iterator[str]:
    """Every name a type declaration declares, including grouped `type ( ... )` specs and aliases."""
    for spec in node.children:
        if spec.type in {"type_spec", "type_alias"}:
            yield field_text(spec, "name")


def _unit(node: Node, start: int, types: set[str]) -> Unit | None:
    line, end = line_number(node), node.end_byte
    match node.type:
        case "import_declaration":
            return Unit("import", "", line, start, end)
        case "const_declaration":
            return Unit("const", "", line, start, end)
        case "var_declaration":
            return Unit("var", "", line, start, end)
        case "type_declaration":
            return Unit("class", next(_type_names(node), ""), line, start, end)
        case "function_declaration":
            return _function(node, start, types)
        case "method_declaration":
            name = field_text(node, "name")
            calls = references(node.child_by_field_name("body"))
            return Unit("method", name, line, start, end, _is_private(name), owner=_receiver(node), calls=calls)
        case _:
            return None


def _function(node: Node, start: int, types: set[str]) -> Unit:
    name = field_text(node, "name")
    line, end = line_number(node), node.end_byte
    calls = references(node.child_by_field_name("body"))
    if name == "init":
        return Unit("setup", name, line, start, end, anchors_bottom=True, calls=calls)
    owner = _constructed_type(node, types)
    return Unit("function", name, line, start, end, _is_private(name), owner=owner, calls=calls)


def _constructed_type(function: Node, types: set[str]) -> str:
    """
    The type a function builds, as funcorder v0.6.0 defines a constructor.

    A constructor is an exported name starting with new or must (any case) and longer than that prefix, whose first
    result is a type declared in the same file or a pointer to one. Generic instantiations do not count.
    """
    name = field_text(function, "name")
    result = function.child_by_field_name("result")
    lowered = name.lower()
    prefixed = any(lowered.startswith(prefix) and len(name) > len(prefix) for prefix in ("new", "must"))
    if _is_private(name) or not prefixed or result is None:
        return ""
    first: Node | None = result
    if result.type == "parameter_list":
        parameters = [child for child in result.named_children if child.type == "parameter_declaration"]
        first = parameters[0].child_by_field_name("type") if parameters else None
    if first is not None and first.type == "pointer_type":
        first = next(iter(first.named_children), None)
    type_name = node_text(first) if first is not None and first.type == "type_identifier" else ""
    return type_name if type_name in types else ""


def _is_private(name: str) -> bool:
    return not name[:1].isupper()


def _receiver(method: Node) -> str:
    receiver = method.child_by_field_name("receiver")
    pending = [receiver] if receiver is not None else []
    while pending:
        node = pending.pop(0)
        if node.type == "type_identifier":
            return node_text(node)
        pending.extend(node.children)
    return ""
