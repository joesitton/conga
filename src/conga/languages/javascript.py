"""
Extract the declaration model from JavaScript and TypeScript sources.

Exported declarations are public. Load-time code stays where it is; functions, types and classes move around it.
"""

from collections.abc import Iterator, Sequence
from dataclasses import dataclass, replace
from pathlib import Path
import re

from tree_sitter import Node
import tree_sitter_javascript
import tree_sitter_typescript

from conga.languages.import_names import CALL_EFFECT, Statement, with_import_names
from conga.languages.javascript_names import (
    CLASSES,
    FUNCTION_DECLARATIONS,
    FUNCTION_VALUES,
    TYPE_DECLARATIONS,
    binding_names,
    decorators,
    load_names,
    references,
)
from conga.languages.syntax import field_text, line_number, node_text, root_node, span_start
from conga.model import FileLayout, MemberGroup, Unit

_TYPESCRIPT_SUFFIXES = {".js": (".ts", ".tsx"), ".jsx": (".tsx",), ".mjs": (".mts",), ".cjs": (".cts",)}
_VALUE_DECLARATIONS = {"lexical_declaration", "variable_declaration"}
_SIGNATURES = {"function_signature", "method_signature", "abstract_method_signature"}
_METHODS = {"method_definition", "method_signature", "abstract_method_signature"}
_SEMICOLONS = {";", "empty_statement"}
_NOT_ITEMS = _SEMICOLONS | {"comment", "hash_bang_line", "{", "}"}
# Expressions that wrap a value without changing it.
_WRAPPERS = {"parenthesized_expression", "satisfies_expression", "as_expression"}
# Comments that tools apply to the whole file; `eslint-disable-next-line` belongs to the line below it.
_FILE_COMMENT = re.compile(
    r"@ts-(?:no)?check\b|eslint-disable(?!-)|^///\s*<|@jsx|@flow\b|@(?:jest|vitest)-environment\b"
)


@dataclass(frozen=True, slots=True)
class _Item:
    """One statement or class member with its span; overloads and accessor pairs count as one."""

    node: Node
    start: int
    end: int
    decorated: bool = False


def extract_javascript(source: bytes) -> FileLayout:
    return _extract(tree_sitter_javascript.language(), source)


def extract_typescript(source: bytes) -> FileLayout:
    return _extract(tree_sitter_typescript.language_typescript(), source)


def extract_tsx(source: bytes) -> FileLayout:
    return _extract(tree_sitter_typescript.language_tsx(), source)


def is_bundle_or_commonjs(path: Path, source: bytes) -> bool:
    """Whether a JS file is built from the TypeScript file beside it, or exports through CommonJS."""
    if any(path.with_suffix(suffix).is_file() for suffix in _TYPESCRIPT_SUFFIXES[path.suffix]):
        return True
    statements = root_node(tree_sitter_javascript.language(), source).children
    if any(node.type in {"import_statement", "export_statement"} for node in statements):
        return False
    return any(_uses_commonjs_exports(node) for node in statements)


def _extract(language: object, source: bytes) -> FileLayout:
    root = root_node(language, source)
    items = _items(source, root.children)
    while items and _is_directive(items[0].node):
        items.pop(0)
    exported = _exported_names(root.children)
    layout = FileLayout(dynamic="the file has a syntax error" if root.has_error else "")
    layout.entry = not exported and not any(_exports_declaration(item.node) for item in items)
    layout.statement_count = _statement_count(root)
    statements: list[Statement] = []
    for item in items:
        declared = _declared(item.node)
        if declared.type in CLASSES:
            layout.groups.append(_members(source, declared))
            layout.statement_count += _statement_count(declared.child_by_field_name("body"))
        statements.append(Statement(_declaration(item, exported), load_names(item.node)))
    layout.declarations = [statement.unit for statement in with_import_names(_with_handed_over(statements))]
    return layout


def _items(source: bytes, siblings: Sequence[Node]) -> list[_Item]:
    items: list[_Item] = []
    for item in _single_items(source, siblings):
        if items and _continues(items[-1].node, item.node):
            first = items.pop()
            items.append(replace(item, start=first.start, decorated=first.decorated or item.decorated))
        else:
            items.append(item)
    return items


def _single_items(source: bytes, siblings: Sequence[Node]) -> Iterator[_Item]:
    siblings = _below_file_comments(siblings)
    # Where the decorators above a TypeScript class member start; they are its siblings.
    above: int | None = None
    # A comment set apart at the top describes the file, not its first statement.
    blank_lines = 0
    for index, node in enumerate(siblings):
        if node.type in _NOT_ITEMS:
            continue
        start = span_start(source, siblings, index, blank_lines=blank_lines)
        if node.type == "decorator":
            above = start if above is None else above
            continue
        decorated = above is not None or bool(decorators(node))
        yield _Item(node, start if above is None else above, _end(siblings, index), decorated)
        above = None
        blank_lines = 1


def _below_file_comments(siblings: Sequence[Node]) -> Sequence[Node]:
    """The siblings without the leading comments that apply to the whole file, which stay at the top."""
    below = 0
    for index, node in enumerate(siblings):
        if node.type not in _NOT_ITEMS:
            break
        if node.type == "comment" and _FILE_COMMENT.search(node_text(node)):
            below = index + 1
    return siblings[below:]


def _end(siblings: Sequence[Node], index: int) -> int:
    """End of a statement, with the semicolon and comment that follow it on its last line."""
    node = siblings[index]
    tail = node
    while tail.children:
        *others, last = tail.children
        if others and last.type == ";" and last.start_point.row > others[-1].end_point.row:
            # `;[1].forEach()`: the semicolon protects the next line, so it stays there.
            return others[-1].end_byte
        tail = last
    end = node
    for follower in siblings[index + 1 :]:
        if follower.type not in _SEMICOLONS | {"comment"} or follower.start_point.row != end.end_point.row:
            break
        end = follower
    return end.end_byte


def _continues(previous: Node, node: Node) -> bool:
    """Whether a node belongs with the one above it: an overload's next signature, or the other accessor."""
    first, second = _declared(previous), _declared(node)
    name = field_text(first, "name")
    paired = first.type in _SIGNATURES or (_is_accessor(first) and _is_accessor(second))
    return paired and bool(name) and name == field_text(second, "name")


def _declared(node: Node) -> Node:
    """What an export statement declares, or the node itself."""
    if node.type != "export_statement":
        return node
    return node.child_by_field_name("declaration") or node.child_by_field_name("value") or node


def _is_accessor(node: Node) -> bool:
    return any(child.type in {"get", "set"} for child in node.children)


def _is_directive(node: Node) -> bool:
    return node.type == "expression_statement" and node.named_children[0].type == "string"


def _exported_names(nodes: Sequence[Node]) -> set[str]:
    """Names exported apart from their declaration: `export { a }`, `export default a` and `export = a`."""
    names: set[str] = set()
    for node in nodes:
        if node.type != "export_statement" or node.child_by_field_name("source") is not None:
            continue
        for child in node.named_children:
            if child.type == "identifier":
                names.add(node_text(child))
            elif child.type == "export_clause":
                names |= {field_text(item, "name") for item in child.named_children if item.type == "export_specifier"}
    return names


def _exports_declaration(node: Node) -> bool:
    return node.type == "export_statement" and _declared(node).type not in {"export_statement", "identifier"}


def _statement_count(body: Node | None) -> int:
    return sum(node.type not in _NOT_ITEMS for node in body.children) if body is not None else 0


def _members(source: bytes, class_node: Node) -> MemberGroup:
    body = class_node.child_by_field_name("body")
    items = _items(source, body.children) if body is not None else []
    return MemberGroup(field_text(class_node, "name"), tuple(_member(item) for item in items))


def _member(item: _Item) -> Unit:
    """Methods move; fields, constructors, static blocks and computed names stay in place."""
    node = item.node
    name = field_text(node, "name")
    computed = any(child.type == "computed_property_name" for child in node.named_children)
    # Decorators run in member order.
    effects = frozenset({CALL_EFFECT}) if item.decorated else frozenset[str]()
    calls = references(node)
    if node.type not in _METHODS or name == "constructor" or computed:
        return Unit("fixed", name, line_number(node), item.start, item.end, effects=effects, calls=calls)
    modifiers = {node_text(child) for child in node.children if child.type == "accessibility_modifier"}
    return Unit(
        "method",
        name,
        line_number(node),
        item.start,
        item.end,
        private=name.startswith("#") or bool(modifiers & {"private", "protected"}),
        writes=frozenset({name}),
        effects=effects,
        calls=calls,
    )


def _declaration(item: _Item, exported: set[str]) -> Unit:
    declared = _declared(item.node)
    line, start, end = line_number(item.node), item.start, item.end
    name = field_text(declared, "name")
    if declared.type == "import_statement":
        return Unit("import", "", line, start, end)
    if declared.type in TYPE_DECLARATIONS:
        return Unit("class", name, line, start, end)
    calls = references(item.node)
    if declared.type in CLASSES | {"enum_declaration"}:
        return Unit("class", name, line, start, end, calls=calls)
    names = _value_names(declared) if declared.type in _VALUE_DECLARATIONS else {name}
    public = _exports_declaration(item.node) or bool(names & exported)
    if declared.type in FUNCTION_DECLARATIONS | FUNCTION_VALUES or _is_function_constant(declared):
        return Unit("function", next(iter(names)), line, start, end, private=not public, calls=calls)
    if declared.type in _VALUE_DECLARATIONS and public:
        return Unit("const", ", ".join(sorted(names)), line, start, end, calls=calls)
    return Unit("fixed", "", line, start, end, calls=calls)


def _value_names(declaration: Node) -> set[str]:
    declarators = [child for child in declaration.named_children if child.type == "variable_declarator"]
    return {name for item in declarators for name in binding_names(item.child_by_field_name("name"))}


def _is_function_constant(declaration: Node) -> bool:
    """Whether a declaration only names a function: `const run = () => ...`."""
    declarators = [child for child in declaration.named_children if child.type == "variable_declarator"]
    if declaration.type not in _VALUE_DECLARATIONS or len(declarators) != 1:
        return False
    name, value = declarators[0].child_by_field_name("name"), declarators[0].child_by_field_name("value")
    if name is None or name.type != "identifier":
        return False
    while value is not None and value.type in _WRAPPERS:
        value = next((child for child in value.named_children if child.type != "comment"), None)
    return value is not None and value.type in FUNCTION_VALUES


def _with_handed_over(statements: Sequence[Statement]) -> list[Statement]:
    """
    Let each load-time call also read what earlier calls were given.

    `bus.on("x", draw)` hands draw over, and a later `bus.emit("x")` runs it without naming it.
    """
    handed_over: frozenset[str] = frozenset()
    result: list[Statement] = []
    for statement in statements:
        names = statement.names
        if CALL_EFFECT in names.effects:
            handed_over |= names.reads
            names = replace(names, reads=handed_over)
        result.append(Statement(statement.unit, names))
    return result


def _uses_commonjs_exports(statement: Node) -> bool:
    names = references(statement)
    return "exports" in names or ("module" in names and "module.exports" in node_text(statement))
