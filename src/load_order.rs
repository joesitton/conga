//! Language-neutral tracking of the names statements use at import time.
//!
//! A language's extractor says what each statement reads, binds, and affects on its own; this module follows
//! references between the statements of one namespace and attaches the result to their units.

use std::collections::HashMap;

use crate::model::{NameSet, Unit};

pub const CALL_EFFECT: &str = "<call>";
/// Pseudo-name for state a call may change without naming it (os.environ through load_dotenv(), a registry through a
/// decorator): every import-time call writes it and every unit that reads names at import time reads it, so the two
/// keep their order.
const SHARED_STATE: &str = "<state>";

#[derive(Clone, Default)]
pub struct Names<'s> {
    pub reads: NameSet<'s>,
    pub writes: NameSet<'s>,
    pub effects: NameSet<'s>,
    /// Names a function body (or a class's method bodies) reads when it is eventually called.
    pub deferred: NameSet<'s>,
    /// Module names a function body (or a class's method bodies) binds when it is called (Python's `global`).
    pub deferred_writes: NameSet<'s>,
    /// Names bound before any statement runs (JS function declarations), so readers may sit above them.
    pub hoisted: NameSet<'s>,
    pub star_import: bool,
    /// Calls that reach the namespace by string (Python's `globals()`): those the statement makes at import time, and
    /// those a function body makes when it is called.
    pub dynamic: NameSet<'s>,
    pub deferred_dynamic: NameSet<'s>,
}

pub struct Statement<'s> {
    pub unit: Unit<'s>,
    pub names: Names<'s>,
}

/// Attach import-time names, following references to same-namespace functions and classes into their bodies.
pub fn with_import_names(statements: Vec<Statement>) -> Vec<Statement> {
    // Every statement that defines a name; the ones after the first may run in its place.
    let mut bodies: HashMap<&str, Vec<&Names>> = HashMap::new();
    for statement in &statements {
        for name in statement.names.writes.union(&statement.names.hoisted) {
            bodies.entry(name).or_default().push(&statement.names);
        }
    }
    let written: NameSet = statements
        .iter()
        .flat_map(|statement| statement.names.writes.iter().copied())
        .collect();
    let expanded: Vec<Names> = statements
        .iter()
        .map(|statement| expand(&statement.names, &bodies))
        .collect();
    statements
        .into_iter()
        .zip(expanded)
        .map(|(statement, names)| {
            let mut unit = statement.unit;
            unit.reads = names.reads.clone();
            // A hoisted name that another statement also binds or changes keeps its order with that statement.
            unit.writes = names.writes.clone();
            unit.writes.extend(names.hoisted.intersection(&written));
            unit.effects = names.effects.clone();
            Statement { unit, names }
        })
        .collect()
}

/// Add what every same-namespace function or class the statement reads at import time reads and binds.
///
/// Names those bodies bind when called are included; import-time calls and reads are then linked through
/// `SHARED_STATE`.
fn expand<'s>(names: &Names<'s>, bodies: &HashMap<&str, Vec<&Names<'s>>>) -> Names<'s> {
    let mut expanded = names.clone();
    let mut pending: Vec<&str> = names.reads.iter().copied().collect();
    while let Some(name) = pending.pop() {
        for body in bodies.get(name).into_iter().flatten() {
            expanded.writes.extend(&body.deferred_writes);
            expanded.dynamic.extend(&body.deferred_dynamic);
            for &deferred in &body.deferred {
                if expanded.reads.insert(deferred) {
                    pending.push(deferred);
                }
            }
        }
    }
    if names.effects.contains(CALL_EFFECT) {
        expanded.effects.extend(&expanded.reads);
        expanded.writes.insert(SHARED_STATE);
    }
    if !expanded.reads.is_empty() {
        expanded.reads.insert(SHARED_STATE);
    }
    expanded
}
