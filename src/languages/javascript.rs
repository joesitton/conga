//! Extract the declaration model from JavaScript and TypeScript sources.
//!
//! Exported declarations are public. Load-time code stays where it is; functions, types and classes move around it.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use tree_sitter::Language;

use crate::languages::import_names::{CALL_EFFECT, Statement, with_import_names};
use crate::languages::javascript_names::{
    decorators, is_class, is_function_declaration, is_function_value, is_type_declaration, is_value_declaration,
    load_names, references, uses_commonjs_exports, value_names,
};
use crate::languages::syntax::{Node, parse, span_start};
use crate::model::{FileLayout, Kind, NameSet, Unit};

/// Comments that tools apply to the whole file; `eslint-disable-next-line` belongs to the line below it.
static FILE_COMMENT: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = r"@ts-(?:no)?check\b|eslint-disable(?:[^-]|$)|^///\s*<|@jsx|@flow\b|@(?:jest|vitest)-environment\b";
    Regex::new(pattern).expect("the pattern is valid")
});

/// One statement or class member with its span; overloads and accessor pairs count as one.
struct Item<'s, 't> {
    node: Node<'s, 't>,
    start: usize,
    end: usize,
    decorated: bool,
}

pub fn extract_javascript(source: &str) -> FileLayout<'_> {
    extract(tree_sitter_javascript::LANGUAGE, source)
}

pub fn extract_typescript(source: &str) -> FileLayout<'_> {
    extract(tree_sitter_typescript::LANGUAGE_TYPESCRIPT, source)
}

pub fn extract_tsx(source: &str) -> FileLayout<'_> {
    extract(tree_sitter_typescript::LANGUAGE_TSX, source)
}

/// Whether a JS file is built from the TypeScript file beside it, or exports through CommonJS.
pub fn is_bundle_or_commonjs(path: &Path, source: &str) -> bool {
    let typescript: &[&str] = match path.extension().and_then(|extension| extension.to_str()) {
        Some("js") => &["ts", "tsx"],
        Some("jsx") => &["tsx"],
        Some("mjs") => &["mts"],
        Some("cjs") => &["cts"],
        _ => &[],
    };
    if typescript
        .iter()
        .any(|extension| path.with_extension(extension).is_file())
    {
        return true;
    }
    let tree = parse(tree_sitter_javascript::LANGUAGE, source);
    let root = Node::root(&tree, source);
    let is_module_syntax = |node: &Node| matches!(node.kind(), "import_statement" | "export_statement");
    !root.children().iter().any(is_module_syntax) && uses_commonjs_exports(root)
}

fn extract(language: impl Into<Language>, source: &str) -> FileLayout<'_> {
    let tree = parse(language, source);
    let root = Node::root(&tree, source);
    let nodes = root.children();
    let items = items(&nodes);
    let exported = exported_names(&nodes);
    let mut layout = FileLayout::new(1);
    layout.dynamic = root.has_error().then(|| "the file has a syntax error".to_owned());
    layout.entry = exported.is_empty() && !items.iter().any(|item| exports_declaration(item.node));
    layout.statement_count = statement_count(&nodes);
    let mut statements = Vec::new();
    for item in &items {
        let declared = declared(item.node);
        if is_class(declared) {
            let body = declared.field("body").map(Node::children).unwrap_or_default();
            layout.add_group(declared.field_text("name"), self::items(&body).iter().map(member));
            layout.statement_count += statement_count(&body);
        }
        statements.push(Statement {
            unit: declaration(item, &exported),
            names: load_names(item.node),
        });
    }
    hand_over(&mut statements);
    for statement in with_import_names(statements) {
        let unit = layout.add(statement.unit);
        layout.declarations.push(unit);
    }
    layout
}

fn items<'s, 't>(siblings: &[Node<'s, 't>]) -> Vec<Item<'s, 't>> {
    let mut items: Vec<Item> = Vec::new();
    for item in single_items(below_file_header(siblings)) {
        match items.last_mut() {
            Some(last) if continues(last.node, item.node) => {
                *last = Item {
                    start: last.start,
                    decorated: last.decorated || item.decorated,
                    ..item
                };
            }
            _ => items.push(item),
        }
    }
    items
}

/// The siblings without the leading directives and comments that apply to the whole file, which stay at the top.
fn below_file_header<'a, 's, 't>(siblings: &'a [Node<'s, 't>]) -> &'a [Node<'s, 't>] {
    let mut below = 0;
    for (index, &node) in siblings.iter().enumerate() {
        if is_directive(node) || (node.kind() == "comment" && FILE_COMMENT.is_match(node.text())) {
            below = index + 1;
        } else if is_item(node) {
            break;
        }
    }
    &siblings[below..]
}

/// Whether a leading statement is a directive such as `'use strict'`.
fn is_directive(node: Node) -> bool {
    node.kind() == "expression_statement"
        && node
            .named_children()
            .first()
            .is_some_and(|child| child.kind() == "string")
}

fn is_item(node: Node) -> bool {
    !is_semicolon(node) && !matches!(node.kind(), "comment" | "hash_bang_line" | "{" | "}")
}

fn is_semicolon(node: Node) -> bool {
    matches!(node.kind(), ";" | "empty_statement")
}

fn single_items<'s, 't>(siblings: &[Node<'s, 't>]) -> Vec<Item<'s, 't>> {
    let mut items = Vec::new();
    // Where the decorators above a TypeScript class member start; they are its siblings.
    let mut above: Option<usize> = None;
    // A comment set apart at the top describes the file, not its first statement.
    let mut blank_lines = 0;
    for (index, &node) in siblings.iter().enumerate() {
        if !is_item(node) {
            continue;
        }
        let start = span_start(siblings, index, blank_lines);
        if node.kind() == "decorator" {
            above = above.or(Some(start));
            continue;
        }
        items.push(Item {
            node,
            start: above.unwrap_or(start),
            end: end(siblings, index),
            decorated: above.is_some() || !decorators(node).is_empty(),
        });
        above = None;
        blank_lines = 1;
    }
    items
}

/// End of a statement, with the semicolon and comment that follow it on its last line.
fn end(siblings: &[Node], index: usize) -> usize {
    let mut tail = siblings[index].children();
    while let Some(last) = tail.pop() {
        if let Some(other) = tail.last()
            && last.kind() == ";"
            && last.start_row() > other.end_row()
        {
            // `;[1].forEach()`: the semicolon protects the next line, so it stays there.
            return other.end();
        }
        tail = last.children();
    }
    let mut end = siblings[index];
    for &follower in &siblings[index + 1..] {
        if !(is_semicolon(follower) || follower.kind() == "comment") || follower.start_row() != end.end_row() {
            break;
        }
        end = follower;
    }
    end.end()
}

/// Whether a node belongs with the one above it: an overload's next signature, or the other accessor.
fn continues(previous: Node, node: Node) -> bool {
    let (first, second) = (declared(previous), declared(node));
    let is_signature = matches!(
        first.kind(),
        "function_signature" | "method_signature" | "abstract_method_signature"
    );
    let name = first.field_text("name");
    (is_signature || (is_accessor(first) && is_accessor(second)))
        && !name.is_empty()
        && name == second.field_text("name")
}

fn is_accessor(node: Node) -> bool {
    node.children()
        .iter()
        .any(|child| matches!(child.kind(), "get" | "set"))
}

/// What an export statement declares, or the node itself.
fn declared<'s, 't>(node: Node<'s, 't>) -> Node<'s, 't> {
    if node.kind() != "export_statement" {
        return node;
    }
    node.field("declaration")
        .or_else(|| node.field("value"))
        .unwrap_or(node)
}

/// Names exported apart from their declaration: `export { a }`, `export default a` and `export = a`.
fn exported_names<'s>(nodes: &[Node<'s, '_>]) -> NameSet<'s> {
    let mut names = NameSet::new();
    for node in nodes {
        if node.kind() != "export_statement" || node.field("source").is_some() {
            continue;
        }
        for child in node.named_children() {
            if child.kind() == "identifier" {
                names.insert(child.text());
            } else if child.kind() == "export_clause" {
                let children = child.named_children();
                let specifiers = children.iter().filter(|item| item.kind() == "export_specifier");
                names.extend(specifiers.map(|item| item.field_text("name")));
            }
        }
    }
    names
}

fn exports_declaration(node: Node) -> bool {
    node.kind() == "export_statement" && !matches!(declared(node).kind(), "export_statement" | "identifier")
}

fn statement_count(nodes: &[Node]) -> usize {
    nodes.iter().filter(|&&node| is_item(node)).count()
}

/// Methods move; fields, constructors, static blocks and computed names stay in place.
fn member<'s>(item: &Item<'s, '_>) -> Unit<'s> {
    let node = item.node;
    let name = node.field_text("name");
    let is_method = matches!(
        node.kind(),
        "method_definition" | "method_signature" | "abstract_method_signature"
    );
    let has_computed_name = || {
        let children = node.named_children();
        children.iter().any(|child| child.kind() == "computed_property_name")
    };
    let moves = is_method && name != "constructor" && !has_computed_name();
    let kind = if moves { Kind::Method } else { Kind::Fixed };
    let is_restricted = node
        .children()
        .iter()
        .any(|child| child.kind() == "accessibility_modifier" && matches!(child.text(), "private" | "protected"));
    Unit {
        private: moves && (name.starts_with('#') || is_restricted),
        writes: moves.then_some(name).into_iter().collect(),
        // Decorators run in member order.
        effects: item.decorated.then_some(CALL_EFFECT).into_iter().collect(),
        calls: references(node),
        ..Unit::new(kind, name, node.line(), item.start..item.end)
    }
}

fn declaration<'s>(item: &Item<'s, '_>, exported: &NameSet) -> Unit<'s> {
    let declared = declared(item.node);
    let new = |kind, name| Unit::new(kind, name, item.node.line(), item.start..item.end);
    let name = declared.field_text("name");
    if declared.kind() == "import_statement" {
        return new(Kind::Import, "");
    }
    if is_type_declaration(declared) {
        return new(Kind::Class, name);
    }
    let calls = references(item.node);
    if is_class(declared) || declared.kind() == "enum_declaration" {
        return Unit {
            calls,
            ..new(Kind::Class, name)
        };
    }
    let names = if is_value_declaration(declared) {
        value_names(declared)
    } else {
        BTreeSet::from([name])
    };
    let public = exports_declaration(item.node) || !names.is_disjoint(exported);
    if is_function_declaration(declared) || is_function_value(declared) || is_function_constant(declared) {
        return Unit {
            private: !public,
            calls,
            ..new(Kind::Function, names.first().copied().unwrap_or_default())
        };
    }
    if is_value_declaration(declared) && public {
        let name = names.into_iter().collect::<Vec<_>>().join(", ");
        return Unit {
            name: name.into(),
            calls,
            ..new(Kind::Const, "")
        };
    }
    Unit {
        calls,
        ..new(Kind::Fixed, "")
    }
}

/// Whether a declaration only names a function: `const run = () => ...`.
fn is_function_constant(declaration: Node) -> bool {
    if !is_value_declaration(declaration) {
        return false;
    }
    let mut declarators = declaration.named_children();
    declarators.retain(|child| child.kind() == "variable_declarator");
    let [declarator] = declarators[..] else {
        return false;
    };
    let mut value = declarator.field("value");
    // Expressions that wrap a value without changing it.
    while let Some(wrapper) = value.filter(|value| {
        matches!(
            value.kind(),
            "parenthesized_expression" | "satisfies_expression" | "as_expression"
        )
    }) {
        value = wrapper
            .named_children()
            .into_iter()
            .find(|child| child.kind() != "comment");
    }
    declarator.field("name").is_some_and(|name| name.kind() == "identifier") && value.is_some_and(is_function_value)
}

/// Let each load-time call also read what earlier calls were given.
///
/// `bus.on("x", draw)` hands draw over, and a later `bus.emit("x")` runs it without naming it.
fn hand_over(statements: &mut [Statement]) {
    let mut handed_over = NameSet::new();
    for statement in statements {
        if statement.names.effects.contains(CALL_EFFECT) {
            handed_over.extend(&statement.names.reads);
            statement.names.reads = handed_over.clone();
        }
    }
}
