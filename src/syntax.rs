//! Tree-sitter helpers the language extractors share.

use std::collections::HashSet;
use std::iter;

use tree_sitter::{Language, Parser, Tree};

use crate::text::is_blank;

/// A syntax node together with the source it was parsed from.
#[derive(Clone, Copy)]
pub struct Node<'s, 't> {
    inner: tree_sitter::Node<'t>,
    source: &'s str,
}

impl<'s, 't> Node<'s, 't> {
    pub fn root(tree: &'t Tree, source: &'s str) -> Self {
        Node {
            inner: tree.root_node(),
            source,
        }
    }

    pub fn kind(self) -> &'t str {
        self.inner.kind()
    }

    /// The kind as a number, which is much cheaper to compare than its name. See `kind_ids`.
    pub fn kind_id(self) -> u16 {
        self.inner.kind_id()
    }

    /// The numbers of some named kinds in the node's language.
    pub fn kind_ids<const N: usize>(self, kinds: [&str; N]) -> [u16; N] {
        let language = self.inner.language();
        kinds.map(|kind| language.id_for_node_kind(kind, true))
    }

    pub fn text(self) -> &'s str {
        &self.source[self.inner.byte_range()]
    }

    pub fn field(self, name: &str) -> Option<Self> {
        self.inner.child_by_field_name(name).map(|inner| self.with(inner))
    }

    /// The text of a field, or nothing when the node has no such field.
    pub fn field_text(self, name: &str) -> &'s str {
        self.field(name).map_or("", Node::text)
    }

    pub fn parent(self) -> Option<Self> {
        self.inner.parent().map(|inner| self.with(inner))
    }

    pub fn children(self) -> Vec<Self> {
        let mut cursor = self.inner.walk();
        self.inner.children(&mut cursor).map(|inner| self.with(inner)).collect()
    }

    pub fn named_children(self) -> Vec<Self> {
        let mut cursor = self.inner.walk();
        self.inner
            .named_children(&mut cursor)
            .map(|inner| self.with(inner))
            .collect()
    }

    /// The node and the named nodes under it in source order, without the subtrees whose root `keep` rejects.
    ///
    /// This never recurses, because a long expression nests thousands of levels deep.
    pub fn descendants(self, keep: impl Fn(Self) -> bool) -> impl Iterator<Item = Self> {
        let mut cursor = self.inner.walk();
        let mut depth = 0_usize;
        let mut start = Some(self).filter(|&node| keep(node));
        let mut finished = start.is_none();
        iter::from_fn(move || {
            if let Some(node) = start.take() {
                return Some(node);
            }
            // The last node returned was kept, so its children come next.
            let mut descend = true;
            while !finished {
                if descend && cursor.goto_first_child() {
                    depth += 1;
                } else {
                    while depth > 0 && !cursor.goto_next_sibling() {
                        cursor.goto_parent();
                        depth -= 1;
                    }
                    finished = depth == 0;
                }
                let node = self.with(cursor.node());
                if !finished && node.inner.is_named() && keep(node) {
                    return Some(node);
                }
                descend = false;
            }
            None
        })
    }

    pub fn has_error(self) -> bool {
        self.inner.has_error()
    }

    pub fn start(self) -> usize {
        self.inner.start_byte()
    }

    pub fn end(self) -> usize {
        self.inner.end_byte()
    }

    pub fn start_row(self) -> usize {
        self.inner.start_position().row
    }

    pub fn end_row(self) -> usize {
        self.inner.end_position().row
    }

    /// The 1-based line the node starts on.
    pub fn line(self) -> usize {
        self.start_row() + 1
    }

    fn with(self, inner: tree_sitter::Node<'t>) -> Self {
        Node {
            inner,
            source: self.source,
        }
    }

    /// Whether only whitespace precedes the node on its line.
    fn starts_line(self) -> bool {
        let above = &self.source[..self.start()];
        is_blank(&above[above.rfind('\n').map_or(0, |newline| newline + 1)..])
    }
}

/// Names with where they start, in source order. It finds the names under a node without walking the tree again.
#[derive(Default)]
pub struct NameIndex<'s>(Vec<(usize, &'s str)>);

impl<'s> NameIndex<'s> {
    /// Names under a node in order of first appearance, for call order.
    pub fn references(&self, node: Node) -> Vec<&'s str> {
        unique(self.under(node))
    }

    /// Add a name; its position must not be before the last one.
    pub fn push(&mut self, start: usize, name: &'s str) {
        self.0.push((start, name));
    }

    pub fn under(&self, node: Node) -> impl Iterator<Item = &'s str> + '_ {
        let from = self.0.partition_point(|&(start, _)| start < node.start());
        let below = self.0[from..].iter();
        let end = node.end();
        below.take_while(move |&&(start, _)| start < end).map(|&(_, name)| name)
    }
}

pub fn parse(language: impl Into<Language>, source: &str) -> Tree {
    let mut parser = Parser::new();
    parser
        .set_language(&language.into())
        .expect("the grammar crates are built for this tree-sitter version");
    parser
        .parse(source, None)
        .expect("parsing only stops early when it is cancelled")
}

/// Start of a declaration, extended upward over the comment blocks above it (at most `blank_lines` apart).
pub fn span_start(siblings: &[Node], index: usize, blank_lines: usize) -> usize {
    let mut first = siblings[index];
    for &previous in siblings[..index].iter().rev() {
        let adjacent = first.start_row() <= previous.end_row() + blank_lines + 1;
        // Rust's `//!` (an `inner` doc comment) documents what contains it, not the item below.
        let belongs = is_comment(previous) && previous.starts_line() && previous.field("inner").is_none();
        if !belongs || !adjacent {
            break;
        }
        first = previous;
    }
    first.start()
}

/// End of a declaration, with the terminators (such as semicolons) and comments that follow it on its last line.
pub fn span_end(siblings: &[Node], index: usize, is_terminator: fn(Node) -> bool) -> usize {
    let mut end = siblings[index];
    for &follower in &siblings[index + 1..] {
        // A comment that starts its line belongs to what is below it, as in `span_start`. It can still be on the row
        // a declaration ends on, when a terminator includes its newline.
        // Rust's `///` (an `outer` doc comment) documents the next item wherever it starts.
        let is_trailing_comment = is_comment(follower) && !follower.starts_line() && follower.field("outer").is_none();
        let belongs = is_terminator(follower) || is_trailing_comment;
        if !belongs || follower.start_row() != end.end_row() {
            break;
        }
        end = follower;
    }
    end.end()
}

pub fn is_comment(node: Node) -> bool {
    matches!(node.kind(), "comment" | "line_comment" | "block_comment")
}

pub fn is_semicolon(node: Node) -> bool {
    matches!(node.kind(), ";" | "empty_statement")
}

/// Names (including attribute and Go selector names) in order of first appearance, for call order.
pub fn references<'s>(node: Node<'s, '_>) -> Vec<&'s str> {
    let names = node
        .descendants(|_| true)
        .filter(|node| matches!(node.kind(), "identifier" | "field_identifier"));
    unique(names.map(Node::text))
}

/// The names without repeats, in order of first appearance.
pub fn unique<'s>(names: impl IntoIterator<Item = &'s str>) -> Vec<&'s str> {
    let mut seen = HashSet::new();
    names.into_iter().filter(|&name| seen.insert(name)).collect()
}
