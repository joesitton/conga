//! What a JavaScript or TypeScript statement reads, binds, and affects while its module loads.
//!
//! Function bodies run later, except those handed to a call (`xs.map(() => ...)`, an IIFE), which the call may run at
//! once. Methods, constructors and instance fields run when the class is used. Types never run.

use crate::languages::import_names::{CALL_EFFECT, Names};
use crate::languages::syntax::{Node, unique};
use crate::model::NameSet;

struct Pending<'s, 't> {
    node: Node<'s, 't>,
    /// Code handed to a call, which may run its functions.
    called: bool,
}

/// Collects names with a stack instead of recursion, because a long expression nests thousands of levels deep.
#[derive(Default)]
struct Walker<'s, 't> {
    names: Names<'s>,
    calls: bool,
    decorated: bool,
    pending: Vec<Pending<'s, 't>>,
}

impl<'s, 't> Walker<'s, 't> {
    /// Record what evaluating a node does.
    fn walk(&mut self, node: Node<'s, 't>) {
        self.visit([node], false);
        while let Some(Pending { node, called }) = self.pending.pop() {
            self.evaluate(node, called);
        }
    }

    fn visit(&mut self, nodes: impl IntoIterator<Item = Node<'s, 't>>, called: bool) {
        self.pending
            .extend(nodes.into_iter().map(|node| Pending { node, called }));
    }

    fn evaluate(&mut self, node: Node<'s, 't>, called: bool) {
        match node.kind() {
            _ if !runs(node) => {}
            _ if is_identifier(node) => {
                self.names.reads.insert(node.text());
            }
            _ if is_function(node) => self.function(node, called),
            _ if is_class(node) => self.class(node, called),
            "variable_declarator" => self.declarator(node, called),
            "internal_module" | "module" => {
                self.calls = true;
                add_binding_names(&mut self.names.writes, node.field("name"));
                self.later(node, true);
            }
            "call_expression" | "new_expression" | "await_expression" | "decorator" => {
                self.calls = true;
                self.decorated |= node.kind() == "decorator";
                self.visit(node.named_children(), true);
            }
            _ => {
                self.record_changes(node);
                self.visit(node.named_children(), called);
            }
        }
    }

    fn function(&mut self, node: Node<'s, 't>, called: bool) {
        let is_top_level = || {
            let parent = node.parent();
            parent.is_some_and(|parent| matches!(parent.kind(), "program" | "export_statement"))
        };
        if !is_function_declaration(node) {
            self.later(node, called);
        } else if is_top_level() {
            add_binding_names(&mut self.names.hoisted, node.field("name"));
            self.later(node, called);
        } else {
            // Declared inside a block that runs now, which may also call it.
            self.later(node, true);
        }
    }

    fn later(&mut self, node: Node<'s, 't>, called: bool) {
        let names = node
            .descendants(runs)
            .filter(|&node| is_identifier(node))
            .map(Node::text);
        if called {
            self.names.reads.extend(names);
        } else {
            self.names.deferred.extend(names);
        }
    }

    fn class(&mut self, node: Node<'s, 't>, called: bool) {
        if node.kind() != "class" {
            self.names.writes.extend(node.field("name").map(Node::text));
        }
        let mut children = node.named_children();
        children.retain(|child| matches!(child.kind(), "class_heritage" | "decorator"));
        self.visit(children, called);
        for member in node.field("body").map(Node::named_children).unwrap_or_default() {
            self.member(member, called);
        }
    }

    fn member(&mut self, member: Node<'s, 't>, called: bool) {
        if matches!(member.kind(), "decorator" | "class_static_block") {
            self.visit([member], called);
            return;
        }
        self.visit(decorators(member), called);
        let mut computed = member.named_children();
        computed.retain(|child| child.kind() == "computed_property_name");
        self.visit(computed, called);
        if member.kind() == "method_definition" {
            self.later(member, called);
        } else if matches!(member.kind(), "public_field_definition" | "field_definition")
            && let Some(value) = member.field("value")
        {
            if member.children().iter().any(|child| child.kind() == "static") {
                self.visit([value], called);
            } else {
                self.later(value, called);
            }
        }
    }

    fn declarator(&mut self, node: Node<'s, 't>, called: bool) {
        let name = node.field("name");
        add_binding_names(&mut self.names.writes, name);
        // A destructuring pattern can hold default values and computed keys.
        self.visit(name.filter(|name| name.kind() != "identifier"), called);
        self.visit(node.field("value"), called);
    }

    fn record_changes(&mut self, node: Node<'s, 't>) {
        let target = match node.kind() {
            "assignment_expression" | "augmented_assignment_expression" | "for_in_statement" => node.field("left"),
            // `delete x.y` changes x; other unary operators only add a harmless ordering constraint.
            "update_expression" | "unary_expression" => node.field("argument"),
            "enum_declaration" => node.field("name"),
            // `import A = NS.B` runs in place, unlike other imports.
            "import_alias" => node.named_children().first().copied(),
            _ => None,
        };
        add_binding_names(&mut self.names.writes, target);
    }
}

/// Names for one top-level statement.
pub fn load_names<'s>(node: Node<'s, '_>) -> Names<'s> {
    let mut walker = Walker::default();
    walker.walk(node);
    let mut names = walker.names;
    // Using a value may call what it was built from: `const actions = { load }`, an alias, a base class.
    let deferred = &names.deferred | &names.reads;
    if walker.decorated {
        // A decorator may call what it decorates, or instantiate the class.
        names.reads.extend(&names.deferred);
    }
    if walker.calls {
        names.effects.extend(&names.reads);
        names.effects.insert(CALL_EFFECT);
    }
    names.deferred = deferred;
    names
}

/// Decorators of a class member and of its parameters; all run when the class is defined.
pub fn decorators<'s, 't>(member: Node<'s, 't>) -> Vec<Node<'s, 't>> {
    let parameters = member.field("parameters").map(Node::named_children).unwrap_or_default();
    std::iter::once(member)
        .chain(parameters)
        .flat_map(Node::named_children)
        .filter(|child| child.kind() == "decorator")
        .collect()
}

/// Names a `const`, `let` or `var` statement binds.
pub fn value_names<'s>(declaration: Node<'s, '_>) -> NameSet<'s> {
    let mut names = NameSet::new();
    for child in declaration.named_children() {
        if child.kind() == "variable_declarator" {
            add_binding_names(&mut names, child.field("name"));
        }
    }
    names
}

/// Whether a file uses the `exports` or `module.exports` of CommonJS, not a variable of its own with that name.
pub fn uses_commonjs_exports(root: Node) -> bool {
    let undeclared = |name| root.descendants(move |node| runs(node) && !declares(node, name));
    undeclared("exports").any(|node| is_identifier(node) && node.text() == "exports")
        || undeclared("module").any(|node| node.kind() == "member_expression" && node.text() == "module.exports")
}

/// Names a declaration refers to in order of first appearance, with its own members (`this.x`, `a.#x`).
pub fn references<'s>(node: Node<'s, '_>) -> Vec<&'s str> {
    unique(node.descendants(runs).filter_map(|node| {
        if is_identifier(node) {
            return Some(node.text());
        }
        if node.kind() != "member_expression" {
            return None;
        }
        let is_own = node.field("object").is_some_and(|owner| owner.kind() == "this");
        node.field("property")
            .filter(|member| is_own || member.kind() == "private_property_identifier")
            .map(Node::text)
    }))
}

pub fn is_type_declaration(node: Node) -> bool {
    matches!(node.kind(), "type_alias_declaration" | "interface_declaration")
}

pub fn is_class(node: Node) -> bool {
    matches!(
        node.kind(),
        "class_declaration" | "abstract_class_declaration" | "class"
    )
}

pub fn is_function_value(node: Node) -> bool {
    matches!(
        node.kind(),
        "arrow_function" | "function_expression" | "generator_function"
    )
}

pub fn is_function_declaration(node: Node) -> bool {
    matches!(
        node.kind(),
        "function_declaration" | "generator_function_declaration" | "function_signature"
    )
}

pub fn is_value_declaration(node: Node) -> bool {
    matches!(node.kind(), "lexical_declaration" | "variable_declaration")
}

/// Whether syntax names anything at run time. An export list exposes live bindings, so it reads nothing.
fn runs(node: Node) -> bool {
    !is_type_declaration(node)
        && !matches!(
            node.kind(),
            "ambient_declaration"
                | "export_clause"
                | "implements_clause"
                | "import_statement"
                | "type_annotation"
                | "type_arguments"
                | "type_parameters"
        )
}

fn is_identifier(node: Node) -> bool {
    matches!(node.kind(), "identifier" | "shorthand_property_identifier")
}

fn is_function(node: Node) -> bool {
    is_function_value(node) || is_function_declaration(node) || node.kind() == "method_definition"
}

/// Add the names a declaration or assignment target binds, or whose object it changes in place (`x.a = v`).
fn add_binding_names<'s>(names: &mut NameSet<'s>, target: Option<Node<'s, '_>>) {
    let Some(target) = target else {
        return;
    };
    match target.kind() {
        "identifier" | "shorthand_property_identifier_pattern" => {
            names.insert(target.text());
        }
        "member_expression" | "subscript_expression" | "non_null_expression" => {
            let object = target.field("object");
            add_binding_names(names, object.or_else(|| target.named_children().first().copied()));
        }
        "pair_pattern" => add_binding_names(names, target.field("value")),
        "assignment_pattern" | "object_assignment_pattern" => add_binding_names(names, target.field("left")),
        "object_pattern" | "array_pattern" | "rest_pattern" | "parenthesized_expression" => {
            for child in target.named_children() {
                add_binding_names(names, Some(child));
            }
        }
        _ => {}
    }
}

/// Whether a function takes a name as a parameter, or a block declares it directly.
///
/// A top-level `var` is left out: in Node, `var exports` there is the CommonJS variable itself.
fn declares(scope: Node, name: &str) -> bool {
    let mut names = NameSet::new();
    if is_function(scope) {
        add_binding_names(&mut names, scope.field("parameter"));
        for parameter in scope.field("parameters").map(Node::named_children).unwrap_or_default() {
            add_binding_names(&mut names, Some(parameter));
        }
    } else if matches!(scope.kind(), "program" | "statement_block") {
        for statement in scope.named_children() {
            if is_value_declaration(statement) {
                if scope.kind() != "program" || statement.kind() != "variable_declaration" {
                    names.extend(value_names(statement));
                }
            } else if is_function_declaration(statement) || is_class(statement) {
                add_binding_names(&mut names, statement.field("name"));
            }
        }
    }
    names.contains(name)
}
