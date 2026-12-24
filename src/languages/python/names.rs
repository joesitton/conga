//! What a Python statement reads, binds, and affects when its module or class body runs.
//!
//! Function bodies, lambda bodies, and annotations (lazy since Python 3.14, PEP 649) run later, so they add no
//! import-time reads of their own. A name read at import time that refers to a function or class defined in the same
//! namespace pulls in what that function body (or the class's method bodies) reads, because the reference is usually
//! a call.

use crate::load_order::{CALL_EFFECT, Names};
use crate::model::NameSet;
use crate::syntax::{NameIndex, Node};

/// Decorators that only wrap or mark the definition; applying them registers nothing in source order.
const PURE_DECORATORS: [&str; 15] = [
    "abstractmethod",
    "asynccontextmanager",
    "cache",
    "cached_property",
    "classmethod",
    "contextmanager",
    "dataclass",
    "final",
    "lru_cache",
    "overload",
    "override",
    "property",
    "staticmethod",
    "total_ordering",
    "wraps",
];
const ACCESSOR_DECORATORS: [&str; 3] = ["setter", "getter", "deleter"];
/// Calls that read or write the module namespace by string, which name tracking cannot follow.
const DYNAMIC_CALLS: [&str; 4] = ["globals", "vars", "exec", "eval"];

/// What function bodies and call order need to know, from one walk over the file.
#[derive(Default)]
pub struct Index<'s> {
    pub identifiers: NameIndex<'s>,
    /// Names in `global` statements.
    globals: NameIndex<'s>,
    /// `DYNAMIC_CALLS` functions that are called.
    dynamic: NameIndex<'s>,
}

impl<'s> Index<'s> {
    pub fn new(root: Node<'s, '_>) -> Self {
        let [identifier, call, global] = root.kind_ids(["identifier", "call", "global_statement"]);
        let mut index = Index::default();
        for node in root.descendants(|_| true) {
            let kind = node.kind_id();
            if kind == identifier {
                index.identifiers.push(node.start(), node.text());
            } else if kind == call {
                if let Some(name) = dynamic_call(node) {
                    index.dynamic.push(node.start(), name);
                }
            } else if kind == global {
                for child in node.named_children() {
                    if child.kind_id() == identifier {
                        index.globals.push(child.start(), child.text());
                    }
                }
            }
        }
        index
    }
}

struct Walker<'a, 's> {
    index: &'a Index<'s>,
    names: Names<'s>,
    /// Names whose object an assignment or deletion changes in place (`x[k] = v`, `x.a = v`).
    mutations: NameSet<'s>,
    calls: bool,
}

impl<'a, 's> Walker<'a, 's> {
    fn new(index: &'a Index<'s>) -> Self {
        Walker {
            index,
            names: Names::default(),
            mutations: NameSet::new(),
            calls: false,
        }
    }

    fn statement(&mut self, node: Node<'s, '_>) {
        match node.kind() {
            "decorated_definition" => self.decorated(node),
            "function_definition" => self.function(node),
            "class_definition" => self.class(node),
            "type_alias_statement" => add_targets(&mut self.names.writes, node.field("left")),
            _ if is_import(node) => self.import(node),
            _ => self.expression(node),
        }
    }

    fn decorated(&mut self, node: Node<'s, '_>) {
        let mut impure = false;
        for child in node.children() {
            if child.kind() == "decorator" {
                impure |= self.decorator(child);
            }
        }
        let Some(definition) = node.field("definition") else {
            return;
        };
        let mut inner = Walker::new(self.index);
        inner.statement(definition);
        if impure {
            // Applying the decorator is a call that may call the definition (or instantiate the class).
            self.calls = true;
            self.names.reads.extend(&inner.names.deferred);
            self.names.writes.extend(&inner.names.deferred_writes);
            self.names.dynamic.extend(&inner.names.deferred_dynamic);
        }
        self.names.writes.extend(&inner.names.writes);
        self.merge(inner);
    }

    /// Walk one decorator; whether applying it may do more than wrap or mark the definition.
    fn decorator(&mut self, decorator: Node<'s, '_>) -> bool {
        let children = decorator.named_children();
        let Some(&expression) = children.iter().find(|child| child.kind() != "comment") else {
            return false;
        };
        let is_call = expression.kind() == "call";
        let target = if is_call {
            expression.field("function")
        } else {
            Some(expression)
        };
        if let Some(target) = target.filter(|&target| is_pure(target)) {
            // Configuring a pure decorator (`@dataclass(frozen=True)`) is not a call with effects, but calls in its
            // arguments are.
            self.expression(target);
            if let Some(arguments) = expression.field("arguments").filter(|_| is_call) {
                self.expression(arguments);
            }
            return false;
        }
        self.expression(expression);
        self.names.effects.extend(target.and_then(root));
        true
    }

    /// Record what evaluating a node does, with a stack instead of recursion.
    fn expression(&mut self, node: Node<'s, '_>) {
        let mut pending = vec![node];
        while let Some(node) = pending.pop() {
            match node.kind() {
                "comment" => {}
                "lambda" => {
                    self.names.deferred.extend(self.index.identifiers.under(node));
                    self.names.deferred_dynamic.extend(self.index.dynamic.under(node));
                }
                "identifier" => {
                    self.names.reads.insert(node.text());
                }
                "assignment" | "augmented_assignment" => {
                    add_targets(&mut self.names.writes, node.field("left"));
                    add_mutated(&mut self.mutations, node.field("left"));
                    pending.extend(node.field("right"));
                    pending.extend(node.field("left"));
                }
                "function_definition" | "class_definition" | "decorated_definition" => self.statement(node),
                _ if is_import(node) => self.statement(node),
                // Nodes whose names come only from one field; their other children add nothing.
                "attribute" => pending.extend(node.field("object")),
                "keyword_argument" => pending.extend(node.field("value")),
                _ => {
                    self.record_bindings(node);
                    pending.extend(node.named_children().into_iter().rev());
                }
            }
        }
    }

    fn record_bindings(&mut self, node: Node<'s, '_>) {
        let writes = &mut self.names.writes;
        match node.kind() {
            "call" => {
                self.calls = true;
                self.names.dynamic.extend(dynamic_call(node));
            }
            "for_statement" | "for_in_clause" => add_targets(writes, node.field("left")),
            "as_pattern" => add_targets(writes, node.field("alias")),
            "named_expression" => add_targets(writes, node.field("name")),
            "delete_statement" => {
                for child in node.named_children() {
                    add_targets(writes, Some(child));
                    add_mutated(&mut self.mutations, Some(child));
                }
            }
            _ => {}
        }
    }

    /// Add everything an inner statement does, except the names it binds.
    fn merge(&mut self, inner: Walker<'_, 's>) {
        let names = &mut self.names;
        names.reads.extend(inner.names.reads);
        names.effects.extend(inner.names.effects);
        names.deferred.extend(inner.names.deferred);
        names.deferred_writes.extend(inner.names.deferred_writes);
        names.dynamic.extend(inner.names.dynamic);
        names.deferred_dynamic.extend(inner.names.deferred_dynamic);
        names.star_import |= inner.names.star_import;
        self.mutations.extend(inner.mutations);
        self.calls |= inner.calls;
    }

    fn function(&mut self, node: Node<'s, '_>) {
        add_targets(&mut self.names.writes, node.field("name"));
        for parameter in node.field("parameters").map(Node::named_children).unwrap_or_default() {
            if let Some(value) = parameter.field("value") {
                self.expression(value);
            }
        }
        if let Some(body) = node.field("body") {
            self.names.deferred.extend(self.index.identifiers.under(body));
            self.names.deferred_writes.extend(self.index.globals.under(body));
            self.names.deferred_dynamic.extend(self.index.dynamic.under(body));
        }
    }

    fn class(&mut self, node: Node<'s, '_>) {
        add_targets(&mut self.names.writes, node.field("name"));
        if let Some(superclasses) = node.field("superclasses") {
            let before = self.names.reads.clone();
            self.expression(superclasses);
            // Subclass creation can register with the base (__init_subclass__, metaclasses).
            self.names.effects.extend(self.names.reads.difference(&before));
        }
        for statement in node.field("body").map(Node::named_children).unwrap_or_default() {
            let mut inner = Walker::new(self.index);
            inner.statement(statement);
            // Class-body bindings are class attributes, not module names; in-place changes still reach out.
            self.merge(inner);
        }
    }

    fn import(&mut self, node: Node<'s, '_>) {
        if node.kind() == "future_import_statement" {
            return;
        }
        if node.children().iter().any(|child| child.kind() == "wildcard_import") {
            self.names.star_import = true;
            return;
        }
        for child in node.named_children() {
            if child.kind() == "aliased_import" {
                add_targets(&mut self.names.writes, child.field("alias"));
            } else if child.kind() == "dotted_name" {
                let parts = child.named_children();
                let mut parts = parts.iter().filter(|part| part.kind() == "identifier");
                let bound = if node.kind() == "import_from_statement" {
                    parts.next_back()
                } else {
                    parts.next()
                };
                self.names.writes.extend(bound.map(|part| part.text()));
            }
        }
    }
}

pub fn statement_names<'s>(node: Node<'s, '_>, index: &Index<'s>) -> Names<'s> {
    let mut walker = Walker::new(index);
    walker.statement(node);
    let mut names = walker.names;
    if walker.calls {
        names.effects.extend(&names.reads);
        names.effects.insert(CALL_EFFECT);
    }
    names.writes.extend(walker.mutations);
    names
}

pub fn dynamic_reason<'a, 's: 'a>(all_names: impl Iterator<Item = &'a Names<'s>>) -> Option<String> {
    for names in all_names {
        if names.star_import {
            return Some("the module uses `from ... import *`".to_owned());
        }
        if let Some(call) = names.dynamic.first() {
            return Some(format!("the module calls {call}() at import time"));
        }
    }
    None
}

pub fn is_import(node: Node) -> bool {
    matches!(
        node.kind(),
        "import_statement" | "import_from_statement" | "future_import_statement"
    )
}

/// The name an attribute, call or subscript chain starts from.
fn root<'s>(mut node: Node<'s, '_>) -> Option<&'s str> {
    loop {
        node = match node.kind() {
            "attribute" | "subscript" => node.field("object").or_else(|| node.field("value"))?,
            "call" => node.field("function")?,
            "identifier" => return Some(node.text()),
            _ => return None,
        };
    }
}

/// The name of the `DYNAMIC_CALLS` function a call node calls by bare name.
///
/// `vars(obj)` only reads obj's attributes; just `vars()` reaches the namespace.
fn dynamic_call<'s>(node: Node<'s, '_>) -> Option<&'s str> {
    if node.kind() != "call" {
        return None;
    }
    let function = node
        .field("function")
        .filter(|function| function.kind() == "identifier")?;
    let name = function.text();
    let has_arguments = || {
        node.field("arguments")
            .is_some_and(|list| !list.named_children().is_empty())
    };
    (DYNAMIC_CALLS.contains(&name) && !(name == "vars" && has_arguments())).then_some(name)
}

fn add_targets<'s>(names: &mut NameSet<'s>, node: Option<Node<'s, '_>>) {
    let Some(node) = node else {
        return;
    };
    if node.kind() == "identifier" {
        names.insert(node.text());
    } else if is_target_container(node) {
        for child in node.named_children() {
            add_targets(names, Some(child));
        }
    }
}

fn is_target_container(node: Node) -> bool {
    matches!(
        node.kind(),
        "pattern_list"
            | "tuple_pattern"
            | "list_pattern"
            | "tuple"
            | "list"
            | "parenthesized_expression"
            | "list_splat_pattern"
            // `del a[k], b[k]` groups its targets this way.
            | "expression_list"
    )
}

fn is_pure(target: Node) -> bool {
    match target.kind() {
        "attribute" => {
            let name = target.field_text("attribute");
            PURE_DECORATORS.contains(&name) || ACCESSOR_DECORATORS.contains(&name)
        }
        "identifier" => PURE_DECORATORS.contains(&target.text()),
        _ => false,
    }
}

/// Add the root names of subscript and attribute targets, whose objects the assignment changes in place.
fn add_mutated<'s>(names: &mut NameSet<'s>, node: Option<Node<'s, '_>>) {
    let Some(node) = node else {
        return;
    };
    if matches!(node.kind(), "subscript" | "attribute") {
        names.extend(root(node));
    } else if is_target_container(node) {
        for child in node.named_children() {
            add_mutated(names, Some(child));
        }
    }
}
