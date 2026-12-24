//! Turn the planner's moves into findings, one per cause rather than one per moved declaration.

use std::collections::HashSet;

use crate::model::{FileLayout, Kind, MemberGroup, Rule, Rules, Unit};
use crate::plan::{Plan, Rank, declaration_plan, declaration_ranks, member_plan};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub line: usize,
    pub message: String,
}

/// Units the plan moves above something that precedes them, with the topmost such offender.
#[derive(Default)]
struct Late<'a, 's> {
    units: Vec<&'a Unit<'s>>,
    offender: Option<usize>,
}

impl<'a, 's> Late<'a, 's> {
    fn add(&mut self, unit: &'a Unit<'s>, offender: usize) {
        self.units.push(unit);
        self.offender = Some(self.offender.map_or(offender, |first| first.min(offender)));
    }

    /// The late units and the unit they should be above, when there are any.
    fn found(&self, all: &[&'a Unit<'s>]) -> Option<(&[&'a Unit<'s>], &'a Unit<'s>)> {
        self.offender.map(|offender| (self.units.as_slice(), all[offender]))
    }
}

#[derive(Default)]
struct LateDeclarations<'a, 's> {
    /// Types below functions.
    types: Late<'a, 's>,
    /// Public definitions below private helpers.
    public: Late<'a, 's>,
    /// Any definition below setup code.
    after_setup: Late<'a, 's>,
}

/// Report the moves the planner would make; violations a dependency holds in place are not findings.
pub fn layout_findings(layout: &FileLayout, rules: &Rules) -> Vec<Finding> {
    let mut findings = declaration_findings(layout, rules);
    if rules.contains(&Rule::Visibility) {
        for group in &layout.groups {
            findings.extend(member_findings(layout, group, rules));
        }
    }
    findings.sort_by_key(|finding| finding.line);
    findings
}

fn declaration_findings(layout: &FileLayout, rules: &Rules) -> Vec<Finding> {
    let declarations = layout.select(&layout.declarations);
    let mut findings = import_findings(&declarations);
    let plan = match declaration_plan(layout, rules) {
        Ok(plan) => plan,
        Err(error) => {
            let ranks = declaration_ranks(&declarations, rules);
            let first = declarations.iter().zip(ranks).find(|(_, rank)| rank.is_some());
            findings.extend(first.map(|(unit, _)| Finding {
                line: unit.line,
                message: format!("declarations cannot be reordered safely ({error}); reorder by hand"),
            }));
            return findings;
        }
    };

    let late = late_declarations(&declarations, &plan, rules);
    if let Some((units, anchor)) = late.types.found(&declarations) {
        findings.push(Finding {
            line: units[0].line,
            message: format!(
                "{} ({}) {} after top-level function {} (line {}); move them above the functions",
                count(units, "type"),
                names(units),
                if units.len() == 1 { "appears" } else { "appear" },
                anchor.name,
                anchor.line,
            ),
        });
    }
    if let Some((units, anchor)) = late.public.found(&declarations) {
        findings.push(Finding {
            line: anchor.line,
            message: format!(
                "private helper {} precedes {} ({}); move it below them",
                anchor.name,
                count(units, "public definition"),
                lines(units),
            ),
        });
    }
    if let Some((units, anchor)) = late.after_setup.found(&declarations) {
        let subject = if anchor.kind == Kind::Tests {
            format!("test module {}", anchor.name)
        } else {
            "setup code".to_owned()
        };
        findings.push(Finding {
            line: anchor.line,
            message: format!(
                "{subject} precedes {} ({}); move it to the end of the file",
                count(units, "definition"),
                lines(units),
            ),
        });
    }
    let stray = out_of_call_order(&declarations, &plan);
    let noun = if layout.entry { "function" } else { "private helper" };
    findings.extend(call_order_finding(&stray, &count(&stray, noun)));
    findings
}

fn import_findings(declarations: &[&Unit]) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut first_code: Option<&Unit> = None;
    for unit in declarations {
        if unit.kind != Kind::Import {
            first_code = first_code.or(Some(unit));
        } else if let Some(first_code) = first_code {
            findings.push(Finding {
                line: unit.line,
                message: format!(
                    "import appears after module code at line {}; move it up",
                    first_code.line
                ),
            });
        }
    }
    findings
}

/// Sort the declarations the plan moves up by what they sit below; each lands in the first category that applies.
fn late_declarations<'a, 's>(declarations: &[&'a Unit<'s>], plan: &Plan, rules: &Rules) -> LateDeclarations<'a, 's> {
    let position = plan.positions();
    let mut late = LateDeclarations::default();
    for (index, unit) in declarations.iter().enumerate() {
        let Some(rank) = plan.ranks[index] else {
            continue;
        };
        if matches!(unit.kind, Kind::Setup | Kind::Tests) {
            continue;
        }
        let below = |offends: &dyn Fn(usize) -> bool| first_moved_above(index, &position, offends);
        let is_late_type = unit.kind == Kind::Class && rules.contains(&Rule::Kind);
        if let Some(offender) = below(&|earlier| is_late_type && declarations[earlier].kind == Kind::Function) {
            late.types.add(unit, offender);
        } else if let Some(offender) =
            below(&|earlier| rank == Rank::Public && plan.ranks[earlier] == Some(Rank::Private))
        {
            late.public.add(unit, offender);
        } else if let Some(offender) = below(&|earlier| plan.ranks[earlier] == Some(Rank::Bottom)) {
            late.after_setup.add(unit, offender);
        }
    }
    late
}

/// The first offending unit above this one that the plan moves below it.
fn first_moved_above(index: usize, position: &[usize], offends: &dyn Fn(usize) -> bool) -> Option<usize> {
    (0..index).find(|&earlier| offends(earlier) && position[earlier] > position[index])
}

fn count(units: &[&Unit], noun: &str) -> String {
    let plural = if units.len() == 1 { "" } else { "s" };
    format!("{} {noun}{plural}", units.len())
}

fn names(units: &[&Unit]) -> String {
    let shown: Vec<&str> = units.iter().take(3).map(|unit| unit.name.as_ref()).collect();
    let more = if units.len() > 3 { ", ..." } else { "" };
    shown.join(", ") + more
}

fn lines(units: &[&Unit]) -> String {
    let (first, last) = (units[0].line, units[units.len() - 1].line);
    if first == last {
        format!("line {first}")
    } else {
        format!("lines {first}-{last}")
    }
}

/// Private helpers the plan moves among the others: those off a longest run already in planned order.
fn out_of_call_order<'a, 's>(units: &[&'a Unit<'s>], plan: &Plan) -> Vec<&'a Unit<'s>> {
    let helpers: Vec<usize> = (0..units.len())
        .filter(|&index| plan.ranks[index] == Some(Rank::Private))
        .collect();
    let keep = longest_increasing(&helpers, &plan.positions());
    helpers
        .into_iter()
        .filter(|index| !keep.contains(index))
        .map(|index| units[index])
        .collect()
}

fn longest_increasing(indices: &[usize], position: &[usize]) -> HashSet<usize> {
    let mut tails: Vec<usize> = Vec::new();
    let mut parent: Vec<Option<usize>> = vec![None; position.len()];
    for &index in indices {
        let length = tails.partition_point(|&tail| position[tail] < position[index]);
        parent[index] = length.checked_sub(1).map(|previous| tails[previous]);
        tails.truncate(tails.len().max(length));
        if length == tails.len() {
            tails.push(index);
        } else {
            tails[length] = index;
        }
    }
    std::iter::successors(tails.last().copied(), |&index| parent[index]).collect()
}

/// The finding for helpers out of call order; `subject` counts them.
fn call_order_finding(stray: &[&Unit], subject: &str) -> Option<Finding> {
    let (be, pronoun) = if stray.len() == 1 {
        ("is", "it")
    } else {
        ("are", "each")
    };
    stray.first().map(|first| Finding {
        line: first.line,
        message: format!(
            "{subject} ({}) {be} out of call order; move {pronoun} below its first caller",
            names(stray)
        ),
    })
}

fn member_findings(layout: &FileLayout, group: &MemberGroup, rules: &Rules) -> Vec<Finding> {
    let members = layout.select(&group.members);
    let plan = match member_plan(layout, group, rules) {
        Ok(plan) => plan,
        Err(error) => {
            return vec![Finding {
                line: members[0].line,
                message: format!(
                    "members of {} cannot be reordered safely ({error}); reorder by hand",
                    group.owner
                ),
            }];
        }
    };
    let mut findings = Vec::new();
    if let Some((units, anchor)) = late_public_members(&members, &plan).found(&members) {
        findings.push(Finding {
            line: anchor.line,
            message: format!(
                "private method {}.{} precedes {} ({}); move it below them",
                group.owner,
                anchor.name,
                count(units, "public method"),
                lines(units),
            ),
        });
    }
    let stray = out_of_call_order(&members, &plan);
    let subject = format!("{} of {}", count(&stray, "private method"), group.owner);
    findings.extend(call_order_finding(&stray, &subject));
    findings
}

fn late_public_members<'a, 's>(members: &[&'a Unit<'s>], plan: &Plan) -> Late<'a, 's> {
    let position = plan.positions();
    let mut late = Late::default();
    for (index, member) in members.iter().enumerate() {
        if plan.ranks[index] != Some(Rank::Public) {
            continue;
        }
        let is_private = |earlier: usize| plan.ranks[earlier] == Some(Rank::Private);
        if let Some(offender) = first_moved_above(index, &position, &is_private) {
            late.add(member, offender);
        }
    }
    late
}
