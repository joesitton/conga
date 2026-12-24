//! Dependency-aware order planner: where each declaration and class member belongs under the active rules.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;

use crate::model::{FileLayout, Kind, MemberGroup, Rule, Rules, Unit};

/// Where a unit belongs in its file or class, from top to bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Type,
    Public,
    Private,
    Bottom,
}

/// No order satisfies both the rules and the import-time dependencies.
#[derive(Debug)]
pub struct PlanError(String);

impl fmt::Display for PlanError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Target order of a sequence of units; both lists are parallel to it.
#[derive(Debug)]
pub struct Plan {
    /// Target rank per unit; None marks units that stay where they are.
    pub ranks: Vec<Option<Rank>>,
    /// The source index of the unit planned for each slot.
    pub order: Vec<usize>,
}

impl Plan {
    /// The planned slot of each unit, by source index.
    pub fn positions(&self) -> Vec<usize> {
        let mut position = vec![0; self.order.len()];
        for (slot, &index) in self.order.iter().enumerate() {
            position[index] = slot;
        }
        position
    }
}

/// Where a caller ends up: a top-level slot, then an offset that orders the units sharing it.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    slot: isize,
    offset: isize,
}

/// A unit (by index in the layout) and the calls that count as its own.
struct Caller<'a, 's> {
    unit: usize,
    calls: Cow<'a, [&'s str]>,
}

struct Stepdown<'a, 's> {
    units: &'a [&'a Unit<'s>],
    /// Helpers without a position yet, by name; those that share a name (overloads) stay together.
    waiting: HashMap<&'a str, Vec<usize>>,
    position: Vec<Option<usize>>,
    placed: usize,
}

impl Stepdown<'_, '_> {
    fn visit(&mut self, calls: &[&str]) {
        for name in calls {
            self.place(name);
        }
    }

    /// Give the helpers with this name the next positions, then place what they call.
    fn place(&mut self, name: &str) {
        let Some(group) = self.waiting.remove(name) else {
            return;
        };
        for &index in &group {
            self.position[index] = Some(self.placed);
            self.placed += 1;
        }
        let units = self.units;
        for index in group {
            self.visit(&units[index].calls);
        }
    }
}

/// What limits the slots each unit may take. The first three lists are parallel to the units.
struct Slotting {
    /// The first slot below every unmoving unit it must stay below.
    earliest: Vec<usize>,
    /// The first unmoving unit it must stay above; it has to land in a slot before it.
    deadlines: Vec<usize>,
    /// How many movable units it must stay below have no slot yet.
    blockers: Vec<usize>,
    /// Movable units without a slot yet, in source order.
    waiting: Vec<usize>,
}

impl Slotting {
    /// Units that may fill the slot, narrowed to those whose deadline leaves no spare slot, so a rank preference
    /// cannot strand them. `free` holds this slot and the later ones.
    fn candidates(&self, slot: usize, free: &[usize]) -> Vec<usize> {
        let mut candidates: Vec<usize> = self
            .waiting
            .iter()
            .copied()
            .filter(|&index| self.fits(index, slot))
            .collect();
        let mut deadlines: Vec<usize> = self.waiting.iter().map(|&index| self.deadlines[index]).collect();
        deadlines.sort_unstable();
        let mut due = 0;
        for group in deadlines.chunk_by(|first, second| first == second) {
            let limit = group[0];
            due += group.len();
            if due >= free.partition_point(|&other| other < limit) {
                candidates.retain(|&index| self.deadlines[index] <= limit);
                break;
            }
        }
        candidates
    }

    fn fits(&self, index: usize, slot: usize) -> bool {
        self.blockers[index] == 0 && (self.earliest[index]..self.deadlines[index]).contains(&slot)
    }
}

/// Plan the top-level declarations.
pub fn declaration_plan(layout: &FileLayout, rules: &Rules) -> Result<Plan, PlanError> {
    let declarations = layout.select(&layout.declarations);
    let ranks = declaration_ranks(&declarations, rules);
    let tracked = layout.dynamic.is_none();
    let priority = if rules.contains(&Rule::Stepdown) {
        let callers = callers_in_planned_order(layout, &ranks, rules)?;
        Some(stepdown_priority(layout, &layout.declarations, &ranks, &callers))
    } else {
        None
    };
    let order = planned_order(&declarations, &ranks, tracked, priority.as_deref())?;
    Ok(Plan { ranks, order })
}

/// Plan one class's or receiver type's members.
pub fn member_plan(layout: &FileLayout, group: &MemberGroup, rules: &Rules) -> Result<Plan, PlanError> {
    let members = layout.select(&group.members);
    let ranks: Vec<_> = members.iter().map(|member| member_rank(member, rules)).collect();
    let tracked = layout.dynamic.is_none();
    let mut order = planned_order(&members, &ranks, tracked, None)?;
    if rules.contains(&Rule::Stepdown) {
        let callers: Vec<_> = order
            .iter()
            .map(|&index| Caller {
                unit: group.members[index],
                calls: Cow::Borrowed(&members[index].calls),
            })
            .collect();
        let priority = stepdown_priority(layout, &group.members, &ranks, &callers);
        order = planned_order(&members, &ranks, tracked, Some(&priority))?;
    }
    Ok(Plan { ranks, order })
}

/// Target rank per declaration; None marks units that stay where they are (imports, early setup).
pub fn declaration_ranks(declarations: &[&Unit], rules: &Rules) -> Vec<Option<Rank>> {
    // Whether a private helper, or a unit that moves to the bottom, is above.
    let mut below_later = false;
    declarations
        .iter()
        .map(|unit| {
            let rank = declaration_rank(unit, rules, below_later);
            below_later |= unit.private || rank == Some(Rank::Bottom);
            rank
        })
        .collect()
}

/// Fix-only declaration-kind order (type -> const -> var -> func), matching golangci-lint's decorder, which owns
/// reporting it. Functions, methods and `init` share one rank so their order is kept.
pub fn kind_rank(kind: Kind) -> usize {
    match kind {
        Kind::Class => 1,
        Kind::Const => 2,
        Kind::Var => 3,
        _ => 4,
    }
}

/// Order of functions and methods (source indices), with constructors moved above their type's methods.
///
/// Each constructor moves just above the first method of the type it builds, when it sits below one. Constructors of
/// one type keep their relative order.
pub fn constructor_order(units: &[&Unit]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..units.len()).collect();
    for (index, unit) in units.iter().enumerate() {
        if !is_constructor(unit) {
            continue;
        }
        let first_method = order
            .iter()
            .position(|&other| units[other].kind == Kind::Method && units[other].owner == unit.owner);
        let current = order.iter().position(|&other| other == index);
        if let (Some(first_method), Some(current)) = (first_method, current)
            && first_method < current
        {
            order.remove(current);
            order.insert(first_method, index);
        }
    }
    order
}

/// Declarations and members in the order every move except stepdown leaves them.
///
/// Stepdown does not change that order for callers: types and public definitions take their planned slots, class
/// members their planned places inside the class, and Go constructors move above the first method of their type.
fn callers_in_planned_order<'a, 's>(
    layout: &'a FileLayout<'s>,
    ranks: &[Option<Rank>],
    rules: &Rules,
) -> Result<Vec<Caller<'a, 's>>, PlanError> {
    let origins = origins(layout, rules);
    let mut places = declaration_places(layout, ranks, &origins)?;
    for group in &layout.groups {
        place_members(layout, group, rules, &origins, &mut places);
    }
    if rules.contains(&Rule::Constructor) {
        place_constructors(layout, &mut places);
    }
    let declared = layout.declarations.iter().map(|&unit| Caller {
        unit,
        calls: calls_outside_members(layout, &layout.units[unit]),
    });
    let members = layout
        .groups
        .iter()
        .flat_map(|group| &group.members)
        .map(|&unit| Caller {
            unit,
            calls: Cow::Borrowed(&layout.units[unit].calls),
        });
    let mut callers: Vec<_> = declared.chain(members).collect();
    callers.sort_by_key(|caller| places[caller.unit]);
    Ok(callers)
}

/// Sort position of every unit before the planner moves it.
///
/// Go's fix-only kind order runs first and moves types, consts and vars above the functions, so positions are taken
/// after it. Imports are not kind units and stay on top.
fn origins(layout: &FileLayout, rules: &Rules) -> Vec<isize> {
    if !rules.contains(&Rule::Kind) || layout.kind_units.is_empty() {
        return layout.units.iter().map(|unit| unit.span.start as isize).collect();
    }
    let mut kind_order = layout.kind_units.clone();
    kind_order.sort_by_key(|&unit| kind_rank(layout.units[unit].kind));
    let mut origins = vec![-1; layout.units.len()];
    for (position, unit) in kind_order.into_iter().enumerate() {
        origins[unit] = position as isize;
    }
    origins
}

/// The place of every declaration, by unit index; the other units get theirs later.
fn declaration_places(layout: &FileLayout, ranks: &[Option<Rank>], origins: &[isize]) -> Result<Vec<Place>, PlanError> {
    let mut slots: Vec<isize> = layout.declarations.iter().map(|&unit| origins[unit]).collect();
    slots.sort_unstable();
    let declarations = layout.select(&layout.declarations);
    let order = planned_order(&declarations, ranks, layout.dynamic.is_none(), None)?;
    let mut places = vec![Place::default(); layout.units.len()];
    for (slot, planned) in slots.into_iter().zip(order) {
        places[layout.declarations[planned]] = Place { slot, offset: slot };
    }
    Ok(places)
}

/// Planned position of every unit, as source indices.
///
/// Units ranked None stay in place; the others refill their slots in rank order, then priority order (source order by
/// default), except that a unit never moves across one it depends on at import time.
fn planned_order(
    units: &[&Unit],
    ranks: &[Option<Rank>],
    tracked: bool,
    priority: Option<&[usize]>,
) -> Result<Vec<usize>, PlanError> {
    let after = if tracked {
        precedence(units)
    } else {
        vec![BTreeSet::new(); units.len()]
    };
    let slots: Vec<usize> = (0..units.len()).filter(|&index| ranks[index].is_some()).collect();
    let mut slotting = Slotting {
        earliest: vec![0; units.len()],
        deadlines: after
            .iter()
            .map(|later| later.iter().copied().find(|&other| ranks[other].is_none()))
            .map(|deadline| deadline.unwrap_or(units.len()))
            .collect(),
        blockers: vec![0; units.len()],
        waiting: slots.clone(),
    };
    for (earlier, later_units) in after.iter().enumerate() {
        for &later in later_units {
            if ranks[earlier].is_some() {
                slotting.blockers[later] += 1;
            } else {
                slotting.earliest[later] = earlier + 1;
            }
        }
    }
    let mut order: Vec<usize> = (0..units.len()).collect();
    for (filled, &slot) in slots.iter().enumerate() {
        let chosen = slotting
            .candidates(slot, &slots[filled..])
            .into_iter()
            .min_by_key(|&index| (ranks[index], priority.map_or(index, |priority| priority[index]), index));
        let Some(chosen) = chosen else {
            let unit = units[slot];
            let name = if unit.name.is_empty() {
                format!("line {}", unit.line)
            } else {
                unit.name.to_string()
            };
            return Err(PlanError(format!("{name} cannot be placed")));
        };
        slotting.waiting.retain(|&index| index != chosen);
        for &later in &after[chosen] {
            slotting.blockers[later] -= 1;
        }
        order[slot] = chosen;
    }
    Ok(order)
}

/// For each unit, the later units it must stay above, transitively.
///
/// They share a name one of them binds (read after bind, rebind after read, or bound twice), or a side effect.
fn precedence(units: &[&Unit]) -> Vec<BTreeSet<usize>> {
    let mut closure = vec![BTreeSet::new(); units.len()];
    for index in (0..units.len()).rev() {
        let mut reach = BTreeSet::new();
        for later in index + 1..units.len() {
            if conflict(units[index], units[later]) {
                reach.insert(later);
                reach.extend(&closure[later]);
            }
        }
        closure[index] = reach;
    }
    closure
}

fn conflict(first: &Unit, second: &Unit) -> bool {
    !first.writes.is_disjoint(&second.reads)
        || !first.writes.is_disjoint(&second.writes)
        || !first.reads.is_disjoint(&second.writes)
        || !first.effects.is_disjoint(&second.effects)
}

/// Place one group's members: inside their class and after it, or in their own slots for Go receivers.
fn place_members(layout: &FileLayout, group: &MemberGroup, rules: &Rules, origins: &[isize], places: &mut [Place]) {
    let Some(&first) = group.members.first() else {
        return;
    };
    let order = match member_plan(layout, group, rules) {
        Ok(plan) => plan.order,
        Err(PlanError(_)) => (0..group.members.len()).collect(),
    };
    let container = layout
        .declarations
        .iter()
        .find(|&&unit| layout.units[unit].kind == Kind::Class && layout.units[unit].contains(&layout.units[first]))
        .map(|&unit| places[unit].slot);
    for (slot, planned) in order.into_iter().enumerate() {
        let origin = origins[group.members[slot]];
        places[group.members[planned]] = match container {
            None => Place {
                slot: origin,
                offset: origin,
            },
            Some(container) => Place {
                slot: container,
                offset: container + 1 + slot as isize,
            },
        };
    }
}

/// Place the constructors that sit below the first method of the type they build: just above it.
fn place_constructors(layout: &FileLayout, places: &mut [Place]) {
    let mut first_methods: HashMap<&str, Place> = HashMap::new();
    for &index in layout.groups.iter().flat_map(|group| &group.members) {
        let member = &layout.units[index];
        if member.kind == Kind::Method {
            let first = first_methods.entry(member.owner).or_insert(places[index]);
            *first = places[index].min(*first);
        }
    }
    for &index in &layout.declarations {
        let unit = &layout.units[index];
        if let Some(first) = first_methods.get(unit.owner)
            && is_constructor(unit)
            && *first < places[index]
        {
            places[index] = Place {
                slot: first.slot,
                offset: first.offset - 1,
            };
        }
    }
}

fn is_constructor(unit: &Unit) -> bool {
    unit.kind == Kind::Function && !unit.owner.is_empty()
}

/// A unit's calls; for a class whose methods move, without the calls its methods make.
///
/// Its own calls in source order would follow the methods' old order, so keep only the names its methods don't call
/// (class attributes, dunder methods); the methods call the rest, in their planned order.
fn calls_outside_members<'a, 's>(layout: &'a FileLayout<'s>, unit: &'a Unit<'s>) -> Cow<'a, [&'s str]> {
    if unit.kind != Kind::Class {
        return Cow::Borrowed(&unit.calls);
    }
    let called: HashSet<&str> = layout
        .groups
        .iter()
        .flat_map(|group| &group.members)
        .map(|&member| &layout.units[member])
        .filter(|member| unit.contains(member))
        .flat_map(|member| member.calls.iter().copied())
        .collect();
    Cow::Owned(
        unit.calls
            .iter()
            .copied()
            .filter(|name| !called.contains(name))
            .collect(),
    )
}

/// Priority that orders private helpers depth-first from their callers.
///
/// Each helper goes right after the first caller that reaches it, in call order (callers come in the order they will
/// end up in). Helpers nothing calls keep their order after the rest.
fn stepdown_priority(layout: &FileLayout, indices: &[usize], ranks: &[Option<Rank>], callers: &[Caller]) -> Vec<usize> {
    let units = layout.select(indices);
    let is_helper = |&index: &usize| ranks[index] == Some(Rank::Private) && !units[index].name.is_empty();
    let helpers: Vec<usize> = (0..units.len()).filter(is_helper).collect();
    let mut waiting: HashMap<&str, Vec<usize>> = HashMap::new();
    for &index in &helpers {
        waiting.entry(&units[index].name).or_default().push(index);
    }
    let mut stepdown = Stepdown {
        units: &units,
        waiting,
        position: vec![None; units.len()],
        placed: 0,
    };
    let helper_units: HashSet<usize> = helpers.iter().map(|&index| indices[index]).collect();
    for caller in callers {
        if !helper_units.contains(&caller.unit) {
            stepdown.visit(&caller.calls);
        }
    }
    for index in helpers {
        stepdown.place(&units[index].name);
    }
    let position = stepdown.position.into_iter().enumerate();
    position.map(|(index, position)| position.unwrap_or(index)).collect()
}

fn member_rank(member: &Unit, rules: &Rules) -> Option<Rank> {
    (member.kind != Kind::Fixed).then(|| visibility_rank(member, rules))
}

fn visibility_rank(unit: &Unit, rules: &Rules) -> Rank {
    if unit.private && rules.contains(&Rule::Visibility) {
        Rank::Private
    } else {
        Rank::Public
    }
}

fn declaration_rank(unit: &Unit, rules: &Rules, below_later: bool) -> Option<Rank> {
    match unit.kind {
        Kind::Import | Kind::Fixed => None,
        // An exported JS value or public Rust constant: it only moves to get above a private function or test module.
        Kind::Const => (below_later && rules.contains(&Rule::Visibility)).then_some(Rank::Public),
        Kind::Setup => (rules.contains(&Rule::Setup) && (unit.anchors_bottom || below_later)).then_some(Rank::Bottom),
        Kind::Tests => rules.contains(&Rule::Setup).then_some(Rank::Bottom),
        Kind::Class if rules.contains(&Rule::Kind) => Some(Rank::Type),
        Kind::Class => Some(Rank::Public),
        _ => Some(visibility_rank(unit, rules)),
    }
}
