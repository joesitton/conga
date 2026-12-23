//! Extract the declaration model from Go sources; Go declarations carry no ordering constraints.

use std::collections::{HashSet, VecDeque};
use std::ops::Range;

use crate::languages::syntax::{Node, parse, references, span_end, span_start};
use crate::model::{FileLayout, Kind, MemberGroup, Unit};

pub fn extract_go(source: &str) -> FileLayout<'_> {
    let tree = parse(tree_sitter_go::LANGUAGE, source);
    let root = Node::root(&tree, source);
    let nodes = root.children();
    let types: HashSet<&str> = nodes
        .iter()
        .filter(|node| node.kind() == "type_declaration")
        .flat_map(|&node| type_names(node))
        .collect();
    let mut layout = FileLayout::new(1);
    layout.has_error = root.has_error();
    for (index, &node) in nodes.iter().enumerate() {
        let span = span_start(&nodes, index, 1)..span_end(&nodes, index);
        let Some(unit) = unit(node, span, &types) else {
            continue;
        };
        let (kind, owner) = (unit.kind, unit.owner);
        let unit = layout.add(unit);
        match kind {
            Kind::Method => add_method(&mut layout.groups, owner, unit),
            Kind::Const | Kind::Var => {}
            _ => layout.declarations.push(unit),
        }
        if kind != Kind::Import {
            layout.kind_units.push(unit);
        }
    }
    layout
}

pub fn is_generated_go(source: &str) -> bool {
    let head = String::from_utf8_lossy(&source.as_bytes()[..source.len().min(2048)]);
    head.contains("Code generated") || head.contains("DO NOT EDIT")
}

/// Every name a type declaration declares, including grouped `type ( ... )` specs and aliases.
fn type_names<'s>(node: Node<'s, '_>) -> Vec<&'s str> {
    node.children()
        .into_iter()
        .filter(|spec| matches!(spec.kind(), "type_spec" | "type_alias"))
        .map(|spec| spec.field_text("name"))
        .collect()
}

fn unit<'s>(node: Node<'s, '_>, span: Range<usize>, types: &HashSet<&str>) -> Option<Unit<'s>> {
    let new = |kind, name| Unit::new(kind, name, node.line(), span.clone());
    match node.kind() {
        "import_declaration" => Some(new(Kind::Import, "")),
        "const_declaration" => Some(new(Kind::Const, "")),
        "var_declaration" => Some(new(Kind::Var, "")),
        "type_declaration" => Some(new(Kind::Class, type_names(node).first().copied().unwrap_or_default())),
        "function_declaration" => Some(function(node, span, types)),
        "method_declaration" => {
            let name = node.field_text("name");
            Some(Unit {
                private: is_private(name),
                owner: receiver(node),
                calls: body_references(node),
                ..new(Kind::Method, name)
            })
        }
        _ => None,
    }
}

fn function<'s>(node: Node<'s, '_>, span: Range<usize>, types: &HashSet<&str>) -> Unit<'s> {
    let name = node.field_text("name");
    let is_init = name == "init";
    let kind = if is_init { Kind::Setup } else { Kind::Function };
    Unit {
        private: !is_init && is_private(name),
        anchors_bottom: is_init,
        owner: constructed_type(node, types),
        calls: body_references(node),
        ..Unit::new(kind, name, node.line(), span)
    }
}

fn is_private(name: &str) -> bool {
    !name.starts_with(char::is_uppercase)
}

/// The type a function builds, as funcorder v0.6.0 defines a constructor.
///
/// A constructor is an exported name starting with new or must (any case) and longer than that prefix, whose first
/// result is a type declared in the same file or a pointer to one. Generic instantiations do not count.
fn constructed_type<'s>(function: Node<'s, '_>, types: &HashSet<&str>) -> &'s str {
    let name = function.field_text("name");
    let lowered = name.to_lowercase();
    let is_prefixed = ["new", "must"]
        .iter()
        .any(|prefix| lowered.starts_with(prefix) && name.chars().count() > prefix.len());
    if is_private(name) || !is_prefixed {
        return "";
    }
    let mut first = function.field("result");
    if let Some(result) = first
        && result.kind() == "parameter_list"
    {
        let parameters = result.named_children();
        let parameter = parameters.iter().find(|child| child.kind() == "parameter_declaration");
        first = parameter.and_then(|parameter| parameter.field("type"));
    }
    if let Some(pointer) = first
        && pointer.kind() == "pointer_type"
    {
        first = pointer.named_children().first().copied();
    }
    first
        .filter(|node| node.kind() == "type_identifier")
        .map(Node::text)
        .filter(|name| types.contains(name))
        .unwrap_or_default()
}

fn body_references<'s>(function: Node<'s, '_>) -> Vec<&'s str> {
    function.field("body").map(references).unwrap_or_default()
}

fn receiver<'s>(method: Node<'s, '_>) -> &'s str {
    let mut pending: VecDeque<Node> = method.field("receiver").into_iter().collect();
    while let Some(node) = pending.pop_front() {
        if node.kind() == "type_identifier" {
            return node.text();
        }
        pending.extend(node.children());
    }
    ""
}

fn add_method<'s>(groups: &mut Vec<MemberGroup<'s>>, owner: &'s str, method: usize) {
    match groups.iter_mut().find(|group| group.owner == owner) {
        Some(group) => group.members.push(method),
        None => groups.push(MemberGroup {
            owner,
            members: vec![method],
        }),
    }
}
