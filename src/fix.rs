//! Reorder a source file so it satisfies the layout rules, or refuse without writing anything.

use std::cmp::Reverse;
use std::fmt;
use std::ops::Range;

use crate::findings::layout_findings;
use crate::model::{Extractor, FileLayout, Kind, MEMBER_BLANK_LINES, Rule, Rules, Unit};
use crate::plan::{Plan, PlanError, constructor_order, declaration_plan, kind_rank, member_plan};
use crate::text::is_blank;

/// A file cannot be reordered automatically; the reason is user-facing.
#[derive(Debug)]
pub struct Unfixable(pub String);

impl fmt::Display for Unfixable {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

struct Edit {
    range: Range<usize>,
    text: String,
}

/// One kind of move: the edits it makes to a source with this layout.
type Step = fn(&str, &FileLayout, &Rules) -> Result<Vec<Edit>, Unfixable>;

/// The source in the order the rules ask for; `layout` is what `extract` finds in it.
pub fn fixed_source(source: &str, layout: &FileLayout, extract: Extractor, rules: &Rules) -> Result<String, Unfixable> {
    let newlines = source.matches('\n').count();
    if newlines == 0 || newlines != source.matches("\r\n").count() {
        return reordered(source, layout, extract, rules);
    }
    // Every line ends the Windows way: reorder with plain newlines, then restore them.
    let plain = source.replace("\r\n", "\n");
    let fixed = reordered(&plain, &extract(&plain), extract, rules)?;
    Ok(fixed.replace('\n', "\r\n"))
}

fn reordered(source: &str, layout: &FileLayout, extract: Extractor, rules: &Rules) -> Result<String, Unfixable> {
    let steps: [Step; 4] = [member_edits, kind_edits, declaration_edits, constructor_edits];
    let fixed = after_steps(source, layout, &steps, extract, rules)?;
    if code_lines(source) != code_lines(&fixed) {
        return Err(refusal("reordering would change more than declaration order"));
    }
    Ok(fixed)
}

fn member_edits(source: &str, layout: &FileLayout, rules: &Rules) -> Result<Vec<Edit>, Unfixable> {
    let mut edits = Vec::new();
    for group in &layout.groups {
        let plan = member_plan(layout, group, rules);
        edits.extend(planned_edits(source, layout, &group.members, plan, MEMBER_BLANK_LINES)?);
    }
    Ok(edits)
}

fn planned_edits(
    source: &str,
    layout: &FileLayout,
    indices: &[usize],
    plan: Result<Plan, PlanError>,
    blank_lines: usize,
) -> Result<Vec<Edit>, Unfixable> {
    let plan = plan.map_err(|error| {
        Unfixable(format!(
            "no order satisfies the rules and import-time dependencies ({error})"
        ))
    })?;
    let edits = order_edits(source, &layout.select(indices), &plan.order, blank_lines);
    match &layout.dynamic {
        Some(reason) if !edits.is_empty() => Err(Unfixable(format!(
            "{reason}; names cannot be tracked, so reorder by hand"
        ))),
        _ => Ok(edits),
    }
}

/// Refill each unit's slot with the unit planned for it, and respace the blank gaps that gained new neighbors.
fn order_edits(source: &str, units: &[&Unit], order: &[usize], blank_lines: usize) -> Vec<Edit> {
    let moved = order.iter().enumerate().filter(|&(slot, &planned)| planned != slot);
    let slots = moved.map(|(slot, &planned)| Edit {
        range: units[slot].span.clone(),
        text: source[units[planned].span.clone()].to_owned(),
    });
    let gaps = (1..order.len()).filter_map(|slot| gap_edit(source, units, order, slot, blank_lines));
    slots.chain(gaps).collect()
}

/// Keep a pair's original gap when it stays adjacent; otherwise widen the gap to the formatter's minimum.
fn gap_edit(source: &str, units: &[&Unit], order: &[usize], slot: usize, blank_lines: usize) -> Option<Edit> {
    let (before, after) = (order[slot - 1], order[slot]);
    let range = units[slot - 1].span.end..units[slot].span.start;
    let gap = &source[range.clone()];
    if (before, after) == (slot - 1, slot) || !is_blank(gap) {
        return None;
    }
    let original = (after == before + 1)
        .then(|| &source[units[before].span.end..units[after].span.start])
        .filter(|original| is_blank(original));
    let text = match original {
        Some(original) => original.to_owned(),
        None => {
            // Without a newline, the gap only separates two statements on one line: `X = 1; Y = 2`.
            let indent = gap.rfind('\n').map_or("", |newline| &gap[newline + 1..]);
            "\n".repeat(gap.matches('\n').count().max(blank_lines + 1)) + indent
        }
    };
    (text != gap).then_some(Edit { range, text })
}

/// Go-only declaration-kind order; Go initializes package state by dependency, so moves are safe.
fn kind_edits(source: &str, layout: &FileLayout, rules: &Rules) -> Result<Vec<Edit>, Unfixable> {
    if !rules.contains(&Rule::Kind) {
        return Ok(Vec::new());
    }
    let units = layout.select(&layout.kind_units);
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by_key(|&index| kind_rank(units[index].kind));
    Ok(order_edits(source, &units, &order, layout.blank_lines))
}

fn declaration_edits(source: &str, layout: &FileLayout, rules: &Rules) -> Result<Vec<Edit>, Unfixable> {
    let plan = declaration_plan(layout, rules);
    planned_edits(source, layout, &layout.declarations, plan, layout.blank_lines)
}

fn constructor_edits(source: &str, layout: &FileLayout, rules: &Rules) -> Result<Vec<Edit>, Unfixable> {
    if !rules.contains(&Rule::Constructor) {
        return Ok(Vec::new());
    }
    let units = callables(layout);
    let order = constructor_order(&units);
    Ok(order_edits(source, &units, &order, layout.blank_lines))
}

/// Go functions and methods in source order; other languages have none here.
fn callables<'a, 's>(layout: &'a FileLayout<'s>) -> Vec<&'a Unit<'s>> {
    let mut units = layout.select(&layout.kind_units);
    units.retain(|unit| matches!(unit.kind, Kind::Function | Kind::Method));
    units
}

/// Apply the steps in order. Extracting is the slow part, so only a step that changes the source causes another one.
fn after_steps(
    source: &str,
    layout: &FileLayout,
    steps: &[Step],
    extract: Extractor,
    rules: &Rules,
) -> Result<String, Unfixable> {
    for (index, step) in steps.iter().enumerate() {
        let edits = step(source, layout, rules)?;
        if !edits.is_empty() {
            let changed = apply(source, edits);
            let changed_layout = extract(&changed);
            refuse_joined_statements(layout, &changed_layout)?;
            return after_steps(&changed, &changed_layout, &steps[index + 1..], extract, rules);
        }
    }
    refuse_remaining_disorder(layout, rules)?;
    Ok(source.to_owned())
}

fn apply(source: &str, mut edits: Vec<Edit>) -> String {
    let mut result = source.to_owned();
    // From the end, so earlier offsets stay valid.
    edits.sort_by_key(|edit| Reverse(edit.range.start));
    for edit in edits {
        result.replace_range(edit.range, &edit.text);
    }
    result
}

/// Refuse a move that made two statements parse as one, or stopped the file from parsing.
fn refuse_joined_statements(before: &FileLayout, after: &FileLayout) -> Result<(), Unfixable> {
    if after.statement_count != before.statement_count || (after.dynamic.is_some() && before.dynamic.is_none()) {
        return Err(refusal(
            "a moved statement would join the next one; end it with a semicolon, then fix again",
        ));
    }
    if after.has_error && !before.has_error {
        return Err(refusal("reordering would cause a syntax error; reorder by hand"));
    }
    Ok(())
}

fn refusal(reason: &str) -> Unfixable {
    Unfixable(reason.to_owned())
}

fn refuse_remaining_disorder(result: &FileLayout, rules: &Rules) -> Result<(), Unfixable> {
    if rules.contains(&Rule::Constructor) && !constructor_order(&callables(result)).is_sorted() {
        return Err(refusal("a constructor still follows a method of its type"));
    }
    if !layout_findings(result, rules).is_empty() {
        return Err(refusal(
            "violations remain after reordering (for example an import below code); fix them by hand",
        ));
    }
    let kinds = result.select(&result.kind_units);
    if rules.contains(&Rule::Kind) && !kinds.is_sorted_by_key(|unit| kind_rank(unit.kind)) {
        return Err(refusal(
            "declaration kinds are still out of type -> const -> var -> func order",
        ));
    }
    Ok(())
}

/// Non-blank lines in sorted order; reordering may respace blank lines but must not change code.
fn code_lines(source: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = source.split(['\n', '\r']).filter(|line| !is_blank(line)).collect();
    lines.sort_unstable();
    lines
}
