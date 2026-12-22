//! Select Every Nth Item (`select.every_nth`, #18111): from a set of selected items, every nth
//! one, counted from the item selected first.
//!
//! Faces or edges that run round a ring are counted round it, not in the order they were clicked
//! or box-selected: the neighbours come from the body's exact topology.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use solidcraft_kernel::api::topology::BodyTopology;

use super::CommandSpec;
use super::edit::{MAX_SELECTION, select_set, selection_item};
use crate::params::bad;
pub use crate::schema::select_nth::NthOrder;
use crate::schema::select_nth::{SelectNthParams, SelectNthResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Sel, Session};

const CMD: &str = "select.every_nth";
const CONTRACT: TypedContract<SelectNthParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new(CMD, "Select Every Nth Item", crate::checked!("select.every_nth", select_every_nth))
    .icon("select")
    .noundo()
    .contract(&CONTRACT)
    .output(output_schema_for::<SelectNthResult>)
    .params(
        "items?: as select.set takes them, first item first (default: the current selection), step?: 1 or more (default 2), offset?: items past the \
         first one (default 0), reverse?: bool, positions?: [numbers counted from 1] instead of step and offset → selected, of, order: \
         ring|row|selected. Keeps every nth item: faces or edges of one body that form a ring or a row are counted along it from the first \
         item, anything else in the order given",
    )];

/// Which items [`every_nth`] keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NthRule {
    /// One in `step`, starting `offset` items past the first.
    Step { step: u64, offset: u64 },
    /// These numbers, the first item being 1.
    Positions(Vec<u64>),
}

/// What [`every_nth`] kept.
#[derive(Clone, Debug, PartialEq)]
pub struct Nth {
    /// The kept items, in the order counted.
    pub kept: Vec<Sel>,
    /// How many items they were chosen from: a face or edge selected twice counts once.
    pub of: usize,
    pub order: NthOrder,
}

/// The items of `items` that `rule` keeps, counted from the first one (`reverse`: the other way).
/// Reads the design only; the dialog's preview and the command both come here.
pub fn every_nth(s: &Session, items: &[Sel], rule: &NthRule, reverse: bool) -> Result<Nth> {
    let items = once_each(items);
    let count = items.len();
    if count < 2 {
        return Err(bad(CMD, "select at least two items to choose from"));
    }
    if count > MAX_SELECTION {
        return Err(bad(CMD, "too many items"));
    }
    let (order, mut places) = counted(s, &items)?;
    let n = i64::try_from(count).map_err(|_| bad(CMD, "too many items"))?;
    if reverse {
        for (place, _) in &mut places {
            *place = if order == NthOrder::Row { -*place } else { (n - *place) % n };
        }
    }
    let keep: Box<dyn Fn(i64) -> bool> = match rule {
        NthRule::Step { step: 0, .. } => return Err(bad(CMD, "`step` must be 1 or more")),
        NthRule::Step { step, offset } => {
            // Past the number of items a step keeps one item at most, wherever it starts.
            let offset = offset % step;
            let step = i64::try_from(*step).unwrap_or(i64::MAX);
            let offset = i64::try_from(offset).unwrap_or(i64::MAX);
            Box::new(move |place| place.rem_euclid(step) == offset)
        }
        NthRule::Positions(positions) => {
            if positions.is_empty() {
                return Err(bad(CMD, "`positions` needs at least one number"));
            }
            if let Some(wrong) = positions.iter().find(|p| **p == 0 || **p > count as u64) {
                return Err(bad(CMD, format!("there is no item {wrong}: the items are numbered 1 to {count}")));
            }
            let wanted: BTreeSet<i64> = positions.iter().filter_map(|p| i64::try_from(*p).ok()).collect();
            Box::new(move |place| wanted.contains(&(place.rem_euclid(n) + 1)))
        }
    };
    places.retain(|(place, _)| keep(*place));
    if places.is_empty() {
        return Err(bad(CMD, format!("no item is that far along: there are {count}")));
    }
    // From the first item on; on a row, the items behind it after the row's end.
    places.sort_by_key(|(place, _)| place.rem_euclid(n));
    let kept = places.iter().filter_map(|(_, i)| items.get(*i).map(|x| (*x).clone())).collect();
    Ok(Nth { kept, of: count, order })
}

/// `items` with a face or edge picked at two points, or any item listed twice, only once.
fn once_each(items: &[Sel]) -> Vec<&Sel> {
    let mut picked: BTreeSet<(bool, &str, usize)> = BTreeSet::new();
    let mut out: Vec<&Sel> = Vec::with_capacity(items.len());
    for item in items {
        let new = match item {
            Sel::Face { body, index, .. } => picked.insert((true, body, *index)),
            Sel::Edge { body, index, .. } => picked.insert((false, body, *index)),
            // Every other kind is equal only to itself, and `select.set` lists it once.
            _ => true,
        };
        if new {
            out.push(item);
        }
    }
    out
}

/// Each item's place in the count, with its index in `items`: the first item's is 0. Places run
/// from 0 up, and below 0 for the items behind the first one on an open row.
fn counted(s: &Session, items: &[&Sel]) -> Result<(NthOrder, Vec<(i64, usize)>)> {
    if let Some((name, faces, indices)) = one_body(items) {
        let state = s.world_state()?;
        let body = state.body(name).ok_or_else(|| bad(CMD, format!("no body `{name}`")))?;
        let topology = body.body.topology();
        let shared: &[fn(BodyTopology<'_>, usize) -> Vec<usize>] = if faces { &[edges_of_face] } else { &[ends_of_edge, faces_of_edge] };
        for shared in shared {
            let touching: Vec<Vec<usize>> = indices.iter().map(|i| shared(topology, *i)).collect();
            if let Some(walked) = neighbours(&touching).and_then(|n| walk(&n)) {
                return Ok(walked);
            }
        }
    }
    Ok((NthOrder::Selected, (0i64..).zip(0..items.len()).collect()))
}

/// The one body whose faces (true) or edges (false) `items` all are, with their indices.
fn one_body<'a>(items: &[&'a Sel]) -> Option<(&'a str, bool, Vec<usize>)> {
    let face_or_edge = |x: &'a Sel| match x {
        Sel::Face { body, index, .. } => Some((body.as_str(), true, *index)),
        Sel::Edge { body, index, .. } => Some((body.as_str(), false, *index)),
        _ => None,
    };
    let (name, faces, _) = face_or_edge(items.first()?)?;
    let indices = items
        .iter()
        .map(|x| face_or_edge(x).filter(|(body, face, _)| *body == name && *face == faces).map(|(_, _, index)| index))
        .collect::<Option<Vec<usize>>>()?;
    Some((name, faces, indices))
}

fn edges_of_face(topology: BodyTopology<'_>, face: usize) -> Vec<usize> {
    topology.face_edge_loops(face).into_iter().flatten().flatten().map(|(edge, _)| edge as usize).collect()
}

fn ends_of_edge(topology: BodyTopology<'_>, edge: usize) -> Vec<usize> {
    topology.edge_vertices(edge).into_iter().flatten().map(|v| v as usize).collect()
}

fn faces_of_edge(topology: BodyTopology<'_>, edge: usize) -> Vec<usize> {
    topology.edge_faces(edge)
}

/// Each item's neighbours, the items that touch something it touches, in selection order. `None`
/// when an item has none or more than two: the items are not one ring or row.
fn neighbours(touching: &[Vec<usize>]) -> Option<Vec<Vec<usize>>> {
    let mut at: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (item, things) in touching.iter().enumerate() {
        for thing in things {
            let there = at.entry(*thing).or_default();
            if there.last() != Some(&item) {
                there.push(item);
            }
        }
    }
    // Three items round one thing are each other's neighbours, a branch or a loop of three; past
    // that every one of them has too many.
    if at.values().any(|there| there.len() > 3) {
        return None;
    }
    let mut out: Vec<Vec<usize>> = Vec::with_capacity(touching.len());
    for (item, things) in touching.iter().enumerate() {
        let near: BTreeSet<usize> = things.iter().filter_map(|t| at.get(t)).flatten().copied().filter(|other| *other != item).collect();
        if !(1..=2).contains(&near.len()) {
            return None;
        }
        out.push(near.into_iter().collect());
    }
    Some(out)
}

/// The places along the ring or row that `neighbours` make, from item 0 towards its neighbour
/// selected first. `None` when they make several.
fn walk(neighbours: &[Vec<usize>]) -> Option<(NthOrder, Vec<(i64, usize)>)> {
    let count = neighbours.len();
    // From item 0 through `next` to the end of the row, or back round to item 0.
    let run = |next: usize| -> Option<(Vec<usize>, bool)> {
        let (mut from, mut at, mut passed) = (0, next, Vec::new());
        while at != 0 {
            if passed.len() >= count {
                return None;
            }
            passed.push(at);
            let Some(on) = neighbours.get(at)?.iter().copied().find(|other| *other != from) else { return Some((passed, false)) };
            (from, at) = (at, on);
        }
        Some((passed, true))
    };
    let first = neighbours.first()?;
    let (ahead, closed) = run(*first.first()?)?;
    let mut places: Vec<(i64, usize)> = vec![(0, 0)];
    places.extend((1i64..).zip(ahead));
    if !closed && let Some(back) = first.get(1) {
        places.extend((1i64..).map(|place| -place).zip(run(*back)?.0));
    }
    (places.len() == count).then_some((if closed { NthOrder::Ring } else { NthOrder::Row }, places))
}

fn select_every_nth(s: &mut Session, p: &Value) -> Result<Value> {
    let request: SelectNthParams = serde_json::from_value(p.clone()).map_err(|e| bad(CMD, e.to_string()))?;
    let rule = match request.positions {
        Some(_) if request.step.is_some() || request.offset.is_some() => {
            return Err(bad(CMD, "give `positions`, or `step` and `offset`, not both"));
        }
        Some(positions) => NthRule::Positions(positions),
        None => NthRule::Step { step: request.step.unwrap_or(2), offset: request.offset.unwrap_or(0) },
    };
    let items = match p.get("items").and_then(Value::as_array) {
        Some(items) if items.len() > MAX_SELECTION => return Err(bad(CMD, "too many items")),
        Some(items) => items.iter().map(|item| selection_item(s, item.clone())).collect::<Result<Vec<Sel>>>()?,
        None => s.selected_items()?,
    };
    // `select.set` checks the items kept; one that is dropped has to be there too.
    let state = s.world_state()?;
    let bodies: BTreeSet<&str> = state.bodies.iter().map(|b| b.name.as_str()).collect();
    if let Some(missing) = items.iter().filter_map(Sel::body_name).find(|name| !bodies.contains(name)) {
        return Err(bad(CMD, format!("no body `{missing}`")));
    }
    let nth = every_nth(s, &items, &rule, request.reverse.unwrap_or(false))?;
    select_set(s, &json!({"items": nth.kept}))?;
    let result = SelectNthResult { selected: s.selection.len(), of: nth.of, order: nth.order, param_warnings: Vec::new() };
    serde_json::to_value(result).map_err(|e| EngineError::Other(e.to_string()))
}
