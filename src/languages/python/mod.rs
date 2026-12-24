//! Extract the declaration model from Python sources, with the names each statement uses at import time.

use std::ops::Range;

use crate::load_order::{Statement, with_import_names};
use crate::model::{FileLayout, Kind, Unit};
use crate::syntax::{Node, is_semicolon, parse, span_end, span_start, unique};

use names::{Index, dynamic_reason, is_import, statement_names};

mod names;

pub fn extract_python(source: &str) -> FileLayout<'_> {
    let tree = parse(tree_sitter_python::LANGUAGE, source);
    let root = Node::root(&tree, source);
    let nodes = root.children();
    let names = Index::new(root);
    let mut layout = FileLayout::new(2);
    // Python rejects a file that ends right after a trailing backslash, but the parser accepts it.
    let ends_in_backslash = |last: &Node| is_line_continuation(*last) && last.end() == source.len();
    layout.has_error = root.has_error() || nodes.last().is_some_and(ends_in_backslash);
    let mut statements = Vec::new();
    let mut seen_code = false;
    for (index, &node) in nodes.iter().enumerate() {
        if !is_statement(node) {
            continue;
        }
        let is_first = !seen_code;
        seen_code = true;
        if is_first && is_docstring(node) {
            continue;
        }
        let definition = definition(node);
        if let Some(class) = definition.filter(|definition| definition.kind() == "class_definition") {
            layout.add_group(class.field_text("name"), members(class, &names));
        }
        statements.push(Statement {
            unit: declaration(node, definition, span(&nodes, index), &names),
            names: statement_names(node, &names),
        });
    }
    let expanded = with_import_names(statements);
    layout.dynamic = dynamic_reason(expanded.iter().map(|statement| &statement.names));
    for statement in expanded {
        let unit = layout.add(statement.unit);
        layout.declarations.push(unit);
    }
    layout
}

/// Whether a node is a backslash that ends a line, with its newline.
fn is_line_continuation(node: Node) -> bool {
    node.kind() == "line_continuation"
}

/// Whether a child of a module or class body is a statement.
fn is_statement(node: Node) -> bool {
    node.kind() != "comment" && !is_terminator(node)
}

/// Whether a node belongs to the statement before it: a semicolon or a trailing backslash.
fn is_terminator(node: Node) -> bool {
    is_semicolon(node) || is_line_continuation(node)
}

fn is_docstring(node: Node) -> bool {
    node.kind() == "expression_statement" && node.children().first().is_some_and(|child| child.kind() == "string")
}

fn definition<'s, 't>(node: Node<'s, 't>) -> Option<Node<'s, 't>> {
    match node.kind() {
        "decorated_definition" => node.field("definition"),
        "function_definition" | "class_definition" => Some(node),
        _ => None,
    }
}

/// Methods move; dunder methods and every other class-body statement stay in place.
fn members<'s>(class: Node<'s, '_>, names: &Index<'s>) -> Vec<Unit<'s>> {
    let nodes = class.field("body").map(Node::children).unwrap_or_default();
    let statements = nodes
        .iter()
        .enumerate()
        .filter(|&(_, &node)| is_statement(node))
        .map(|(index, &node)| Statement {
            unit: member(node, span(&nodes, index), names),
            names: statement_names(node, names),
        })
        .collect();
    let expanded = with_import_names(statements);
    expanded.into_iter().map(|statement| statement.unit).collect()
}

fn member<'s>(node: Node<'s, '_>, span: Range<usize>, names: &Index<'s>) -> Unit<'s> {
    let definition = definition(node);
    let name = definition.map_or("", |definition| definition.field_text("name"));
    match definition {
        Some(method) if method.kind() == "function_definition" && !is_dunder(name) => Unit {
            private: is_private(name),
            calls: calls(method, node, names),
            ..Unit::new(Kind::Method, name, method.line(), span)
        },
        _ => Unit {
            calls: names.identifiers.references(node),
            ..Unit::new(Kind::Fixed, name, node.line(), span)
        },
    }
}

fn is_dunder(name: &str) -> bool {
    name.starts_with("__") && name.ends_with("__")
}

fn is_private(name: &str) -> bool {
    name.starts_with('_') && !is_dunder(name)
}

/// References in a definition's decorators, then its body: the decorators move with it.
fn calls<'s>(definition: Node<'s, '_>, outer: Node<'s, '_>, names: &Index<'s>) -> Vec<&'s str> {
    let decorators = outer.children().into_iter().filter(|child| child.kind() == "decorator");
    let parts = decorators.chain(definition.field("body"));
    unique(parts.flat_map(|part| names.identifiers.under(part)))
}

fn span(siblings: &[Node], index: usize) -> Range<usize> {
    span_start(siblings, index, 1)..span_end(siblings, index, is_terminator)
}

fn declaration<'s>(
    node: Node<'s, '_>,
    definition: Option<Node<'s, '_>>,
    span: Range<usize>,
    names: &Index<'s>,
) -> Unit<'s> {
    if is_import(node) {
        return Unit::new(Kind::Import, "", node.line(), span);
    }
    let Some(definition) = definition else {
        return Unit {
            calls: names.identifiers.references(node),
            ..Unit::new(Kind::Setup, "", node.line(), span)
        };
    };
    let name = definition.field_text("name");
    let is_class = definition.kind() == "class_definition";
    let kind = if is_class { Kind::Class } else { Kind::Function };
    Unit {
        private: !is_class && is_private(name),
        calls: calls(definition, node, names),
        ..Unit::new(kind, name, definition.line(), span)
    }
}
