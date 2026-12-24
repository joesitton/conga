//! Extract the declaration model from Rust sources.
//!
//! The compiler accepts items in any order, except that a `macro_rules!` macro only exists below its definition. So
//! a macro definition binds its name, and an item reads the names of the macros it invokes. A top-level macro call may
//! define macros conga cannot see, so items that invoke any macro do not cross it.

use std::ops::Range;
use std::path::Path;

use crate::languages::import_names::{CALL_EFFECT, Names, Statement, with_import_names};
use crate::languages::syntax::{Node, is_comment, is_semicolon, parse, references, span_end, span_start};
use crate::model::{FileLayout, Kind, NameSet, Unit};

/// One item with the attributes and doc comments above it.
struct Item<'a, 's, 't> {
    node: Node<'s, 't>,
    /// Attributes, comments, and the item itself last.
    nodes: &'a [Node<'s, 't>],
    span: Range<usize>,
}

pub fn extract_rust(source: &str) -> FileLayout<'_> {
    let tree = parse(tree_sitter_rust::LANGUAGE, source);
    let root = Node::root(&tree, source);
    let nodes = root.children();
    let items = items(below_file_header(&nodes), 0);
    let mut layout = FileLayout::new(1);
    layout.has_error = root.has_error();
    layout.dynamic = layout.has_error.then(|| "the file has a syntax error".to_owned());
    layout.entry = !items.iter().any(is_public);
    let definitions = items.iter().filter(|item| item.node.kind() == "macro_definition");
    let defined: NameSet = definitions
        .map(|item| macro_name(item.node.field_text("name")))
        .collect();
    let mut statements = Vec::new();
    for item in &items {
        if item.node.kind() == "impl_item" && item.node.field("trait").is_none() {
            let body = item.node.field("body").map(Node::children).unwrap_or_default();
            let members: Vec<Unit> = self::items(&body, 1).iter().map(member).collect();
            layout.add_group(type_name(item.node), members);
        }
        statements.push(Statement {
            unit: declaration(item),
            names: macro_names(item, &defined),
        });
    }
    for statement in with_import_names(statements) {
        let unit = layout.add(statement.unit);
        layout.declarations.push(unit);
    }
    layout
}

/// Whether a file lies in Cargo's build directory. Cargo marks it, so a source directory may be named `target` too.
pub fn is_build_output(path: &Path) -> bool {
    path.ancestors()
        .any(|directory| directory.ends_with("target") && directory.join("CACHEDIR.TAG").is_file())
}

/// The items among siblings. A comment more than `blank_lines` above the first one describes the file.
fn items<'a, 's, 't>(siblings: &'a [Node<'s, 't>], mut blank_lines: usize) -> Vec<Item<'a, 's, 't>> {
    let mut items = Vec::new();
    for (index, &node) in siblings.iter().enumerate() {
        if is_comment(node) || is_semicolon(node) || matches!(node.kind(), "attribute_item" | "{" | "}") {
            continue;
        }
        let first = first_attached(siblings, index);
        items.push(Item {
            node,
            nodes: &siblings[first..=index],
            span: span_start(siblings, first, blank_lines)..span_end(siblings, index),
        });
        blank_lines = 1;
    }
    items
}

/// Index of the topmost attribute or doc comment of an item, or of the item when it has none.
fn first_attached(siblings: &[Node], item: usize) -> usize {
    let mut first = item;
    for (index, &node) in siblings[..item].iter().enumerate().rev() {
        if node.kind() == "attribute_item" || node.field("outer").is_some() {
            first = index;
        } else if !is_comment(node) {
            break;
        }
    }
    first
}

/// The nodes without the leading ones that apply to the whole file: `//!`, `#![...]` and the shebang.
fn below_file_header<'a, 's, 't>(nodes: &'a [Node<'s, 't>]) -> &'a [Node<'s, 't>] {
    let mut below = 0;
    for (index, &node) in nodes.iter().enumerate() {
        if matches!(node.kind(), "shebang" | "inner_attribute_item") || node.field("inner").is_some() {
            below = index + 1;
        } else if !is_comment(node) {
            break;
        }
    }
    &nodes[below..]
}

/// Whether code outside the file uses an item: other modules, the test runner, or the program's start.
fn is_public(item: &Item) -> bool {
    let is_function = item.node.kind() == "function_item";
    is_visible(item.node) || (is_function && (item.node.field_text("name") == "main" || is_test(item)))
}

/// Whether an item's own visibility opens it to other modules.
fn is_visible(item: Node) -> bool {
    item.children()
        .iter()
        .any(|child| child.kind() == "visibility_modifier" && child.text().replace(' ', "") != "pub(self)")
}

/// Whether an attribute such as `#[test]` or `#[tokio::test]` hands a function to the test runner.
fn is_test(item: &Item) -> bool {
    attributes(item).any(|attribute| {
        let path = attribute.split(['(', '=']).next().unwrap_or_default();
        matches!(path.rsplit("::").next(), Some("test" | "bench"))
    })
}

/// An item's attributes without `#[...]` and spaces.
fn attributes<'a>(item: &'a Item) -> impl Iterator<Item = String> + 'a {
    let attributes = item.nodes.iter().filter(|node| node.kind() == "attribute_item");
    attributes.map(|node| {
        let text: String = node.text().split_whitespace().collect();
        text.trim_start_matches("#[").trim_end_matches(']').to_owned()
    })
}

/// A macro's name; `r#one` and `one` are the same macro.
fn macro_name(name: &str) -> &str {
    name.trim_start_matches("r#")
}

/// Methods move; constants, types and macro calls stay in place.
fn member<'s>(item: &Item<'_, 's, '_>) -> Unit<'s> {
    let is_method = item.node.kind() == "function_item";
    let kind = if is_method { Kind::Method } else { Kind::Fixed };
    Unit {
        private: is_method && !is_visible(item.node),
        calls: body_references(item.node),
        ..Unit::new(kind, item.node.field_text("name"), item.node.line(), item.span.clone())
    }
}

fn body_references<'s>(item: Node<'s, '_>) -> Vec<&'s str> {
    item.field("body").map(references).unwrap_or_default()
}

/// The name of the type an impl block is for, without its generic arguments.
fn type_name<'s>(block: Node<'s, '_>) -> &'s str {
    match block.field("type") {
        Some(node) if node.kind() == "generic_type" => node.field_text("type"),
        Some(node) => node.text(),
        None => "",
    }
}

fn declaration<'s>(item: &Item<'_, 's, '_>) -> Unit<'s> {
    let node = item.node;
    let new = |kind, name| Unit::new(kind, name, node.line(), item.span.clone());
    let name = node.field_text("name");
    match node.kind() {
        "struct_item" | "enum_item" | "union_item" | "type_item" => new(Kind::Class, name),
        "trait_item" => Unit {
            calls: body_references(node),
            ..new(Kind::Class, name)
        },
        "impl_item" => Unit {
            name: impl_name(node).into(),
            calls: body_references(node),
            ..new(Kind::Class, "")
        },
        "function_item" => Unit {
            private: !is_public(item),
            calls: body_references(node),
            ..new(Kind::Function, name)
        },
        "const_item" | "static_item" => Unit {
            calls: node.field("value").map(references).unwrap_or_default(),
            ..if is_public(item) {
                new(Kind::Const, name)
            } else {
                new(Kind::Fixed, "")
            }
        },
        "mod_item" if node.field("body").is_some() && is_test_only(item) => new(Kind::Tests, name),
        _ => new(Kind::Fixed, ""),
    }
}

fn impl_name(block: Node) -> String {
    let name = type_name(block);
    let name = match block.field("trait") {
        Some(implemented) => format!("impl {} for {name}", implemented.text()),
        None => format!("impl {name}"),
    };
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether an item only exists in test builds.
fn is_test_only(item: &Item) -> bool {
    attributes(item).any(|attribute| attribute == "cfg(test)" || attribute.starts_with("cfg(all(test,"))
}

/// The macros an item uses or defines. Only those have an order; every other name works from anywhere.
///
/// `defined` holds the macros the file defines.
fn macro_names<'s>(item: &Item<'_, 's, '_>, defined: &NameSet) -> Names<'s> {
    let mut names = Names::default();
    let mut used: NameSet = item.nodes.iter().flat_map(|&node| used_macros(node, defined)).collect();
    match item.node.kind() {
        "macro_definition" => {
            names.writes.insert(macro_name(item.node.field_text("name")));
            // Whoever uses the macro needs the macros it expands to.
            names.deferred.append(&mut used);
        }
        "macro_invocation" | "expression_statement" => {
            names.effects.insert(CALL_EFFECT);
        }
        "mod_item" if exports_macros(item) => {
            names.effects.insert(CALL_EFFECT);
        }
        _ => {}
    }
    names.reads = used;
    names
}

/// Names of the macros used anywhere in a node, including inside the arguments and bodies of other macros.
fn used_macros<'s>(node: Node<'s, '_>, defined: &NameSet) -> NameSet<'s> {
    let mut names = NameSet::new();
    for node in node.descendants(|_| true) {
        match node.kind() {
            // A path such as `log::info!` finds its macro from anywhere.
            "macro_invocation" => {
                names.extend(
                    node.field("macro")
                        .filter(|name| name.kind() == "identifier")
                        .map(|name| macro_name(name.text())),
                );
            }
            // Macro arguments are not parsed: an invocation is a name followed by `!`. A macro can also be handed over
            // by its name alone, and any word can be a macro's name, so every word that names a known macro counts.
            "token_tree" | "token_repetition" => {
                let tokens = node.children();
                names.extend(
                    tokens
                        .iter()
                        .map(|token| macro_name(token.text()))
                        .filter(|name| defined.contains(name)),
                );
                for pair in tokens.windows(2) {
                    if pair[0].kind() == "identifier" && pair[1].kind() == "!" {
                        names.insert(macro_name(pair[0].text()));
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// Whether a module has `#[macro_use]`, above or inside it, possibly in a `cfg_attr`.
fn exports_macros(module: &Item) -> bool {
    let inside = module.node.field("body").map(Node::children).unwrap_or_default();
    module.nodes.iter().chain(&inside).any(|node| {
        matches!(node.kind(), "attribute_item" | "inner_attribute_item") && node.text().contains("macro_use")
    })
}
