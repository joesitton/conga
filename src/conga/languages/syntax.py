"""Tree-sitter helpers the language extractors share."""

from collections.abc import Sequence

from tree_sitter import Language, Node, Parser


def root_node(language: object, source: bytes) -> Node:
    return Parser(Language(language)).parse(source).root_node


def node_text(node: Node) -> str:
    return (node.text or b"").decode()


def field_text(node: Node, field: str) -> str:
    child = node.child_by_field_name(field)
    return node_text(child) if child is not None else ""


def line_number(node: Node) -> int:
    return node.start_point.row + 1


def span_start(source: bytes, siblings: Sequence[Node], index: int, *, blank_lines: int = 1) -> int:
    """Start of a declaration, extended upward over the comment blocks above it (at most blank_lines apart)."""
    first = siblings[index]
    for previous in reversed(siblings[:index]):
        adjacent = first.start_point.row - previous.end_point.row <= blank_lines + 1
        if previous.type != "comment" or not adjacent or not _starts_line(source, previous):
            break
        first = previous
    return first.start_byte


def references(node: Node | None) -> tuple[str, ...]:
    """Names (including attribute and Go selector names) in order of first appearance, for call order."""
    names: dict[str, None] = {}
    pending = [node] if node is not None else []
    while pending:
        current = pending.pop()
        if current.type in {"identifier", "field_identifier"}:
            names.setdefault(node_text(current), None)
        pending.extend(reversed(current.named_children))
    return tuple(names)


def _starts_line(source: bytes, node: Node) -> bool:
    line_start = source.rfind(b"\n", 0, node.start_byte) + 1
    return not source[line_start : node.start_byte].strip()
