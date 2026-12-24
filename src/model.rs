//! Language-neutral declaration model that extractors produce and the planner orders.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::Range;

/// Names borrowed from the source text.
pub type NameSet<'s> = BTreeSet<&'s str>;
pub type Rules = BTreeSet<Rule>;
pub type Extractor = for<'s> fn(&'s str) -> FileLayout<'s>;

/// Every rule, in alphabetical order.
pub const RULES: [Rule; 5] = [
    Rule::Constructor,
    Rule::Kind,
    Rule::Setup,
    Rule::Stepdown,
    Rule::Visibility,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    /// Go New*/Must* constructors before their type's methods (fix-only; funcorder reports it).
    Constructor,
    /// Types before functions (Go also type -> const -> var -> func, fix-only).
    Kind,
    /// Python setup code and Go `init` last.
    Setup,
    /// Each private helper right after the first caller that reaches it, depth-first.
    Stepdown,
    /// Public before private.
    Visibility,
}

impl Rule {
    /// The rule's name in configuration files.
    pub fn name(self) -> &'static str {
        match self {
            Rule::Constructor => "constructor",
            Rule::Kind => "kind",
            Rule::Setup => "setup",
            Rule::Stepdown => "stepdown",
            Rule::Visibility => "visibility",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Import,
    Class,
    Const,
    Var,
    Function,
    Setup,
    Method,
    /// An inline Rust test module, which belongs at the very bottom.
    Tests,
    /// A statement that stays where it is (class attributes, dunder methods, JS load-time code).
    Fixed,
}

/// One top-level declaration or class member, with the byte span a fixer moves as a whole.
///
/// `reads`, `writes` and `effects` describe what the unit does when its module or class body runs: names it reads,
/// names it binds, and the names its side effects go through (registration decorators, calls).
#[derive(Clone, Debug)]
pub struct Unit<'s> {
    pub kind: Kind,
    pub name: Cow<'s, str>,
    pub line: usize,
    pub span: Range<usize>,
    pub private: bool,
    /// A setup unit that belongs at the very bottom even before any private helper appears (Go `init`).
    pub anchors_bottom: bool,
    /// The type a Go method belongs to, or the type a Go constructor builds.
    pub owner: &'s str,
    pub reads: NameSet<'s>,
    pub writes: NameSet<'s>,
    pub effects: NameSet<'s>,
    /// Names the unit's body refers to, in order of first appearance (for stepdown).
    pub calls: Vec<&'s str>,
}

impl<'s> Unit<'s> {
    pub fn new(kind: Kind, name: impl Into<Cow<'s, str>>, line: usize, span: Range<usize>) -> Self {
        Unit {
            kind,
            name: name.into(),
            line,
            span,
            private: false,
            anchors_bottom: false,
            owner: "",
            reads: NameSet::new(),
            writes: NameSet::new(),
            effects: NameSet::new(),
            calls: Vec::new(),
        }
    }

    pub fn contains(&self, inner: &Unit) -> bool {
        self.span.contains(&inner.span.start)
    }
}

/// The members of one class or receiver type in source order, including members that stay in place.
#[derive(Debug)]
pub struct MemberGroup<'s> {
    pub owner: &'s str,
    /// Indices into the layout's units.
    pub members: Vec<usize>,
}

/// Blank lines the formatter requires around a moved class member.
pub const MEMBER_BLANK_LINES: usize = 1;

/// What one file declares. Every other list holds indices into `units`.
#[derive(Debug)]
pub struct FileLayout<'s> {
    pub units: Vec<Unit<'s>>,
    pub declarations: Vec<usize>,
    pub groups: Vec<MemberGroup<'s>>,
    /// Every top-level declaration in source order, for the fix-only kind ordering (Go only).
    pub kind_units: Vec<usize>,
    /// Why names cannot be tracked statically (star import, globals()); such files are reported but not fixed.
    pub dynamic: Option<String>,
    /// Whether the file has a syntax error; a fix must not cause one.
    pub has_error: bool,
    /// Blank lines the formatter requires around a moved top-level declaration.
    pub blank_lines: usize,
    /// Nothing is public by design (a JS file without exports): functions are only put in call order.
    pub entry: bool,
    /// Statements and class members in the file, for languages where a move can join two of them (JS without
    /// semicolons); a fix must not change it.
    pub statement_count: usize,
}

impl<'s> FileLayout<'s> {
    pub fn new(blank_lines: usize) -> Self {
        FileLayout {
            units: Vec::new(),
            declarations: Vec::new(),
            groups: Vec::new(),
            kind_units: Vec::new(),
            dynamic: None,
            has_error: false,
            blank_lines,
            entry: false,
            statement_count: 0,
        }
    }

    /// Store a unit and return its index.
    pub fn add(&mut self, unit: Unit<'s>) -> usize {
        self.units.push(unit);
        self.units.len() - 1
    }

    pub fn add_group(&mut self, owner: &'s str, members: impl IntoIterator<Item = Unit<'s>>) {
        let members = members.into_iter().map(|member| self.add(member)).collect();
        self.groups.push(MemberGroup { owner, members });
    }

    pub fn select(&self, indices: &[usize]) -> Vec<&Unit<'s>> {
        indices.iter().map(|&index| &self.units[index]).collect()
    }
}
