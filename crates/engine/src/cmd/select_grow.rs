//! Grow and Shrink Selection (#18106): the selected faces and edges take in their neighbours, or
//! lose their outer ring, a step at a time. Faces are neighbours across an edge, edges at a
//! vertex, both read from the bodies' exact topology.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use super::CommandSpec;
use super::edit::{MAX_SELECTION, edge_chord};
use crate::params::bad;
use crate::schema::select_grow::{GrowParams, GrowResult, MAX_STEPS, ShrinkParams};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Sel, Session};

const GROW: &str = "select.grow";
const SHRINK: &str = "select.shrink";
const GROW_CONTRACT: TypedContract<GrowParams> = TypedContract::new();
const SHRINK_CONTRACT: TypedContract<ShrinkParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("select.grow", "Grow Selection", crate::checked!("select.grow", grow))
        .icon("select")
        .noundo()
        .contract(&GROW_CONTRACT)
        .output(output_schema_for::<GrowResult>)
        .params("steps?: 1…1000 (default 1) → each step adds the faces that share an edge with a selected face, and the edges that share a vertex with a selected edge; stops when nothing is left to add → selected, steps: steps made; refused when nothing can be added"),
    CommandSpec::new("select.shrink", "Shrink Selection", crate::checked!("select.shrink", shrink))
        .icon("select")
        .noundo()
        .contract(&SHRINK_CONTRACT)
        .output(output_schema_for::<GrowResult>)
        .params("steps?: 1…1000 (default 1) → each step removes the outer ring: the selected faces that share an edge with an unselected face, and the selected edges that share a vertex with an unselected edge; stops before no face or edge is left → selected, steps: steps made; refused when no step can be made"),
];

/// The selected faces, or the selected edges, of one body.
struct Region {
    body: String,
    face: bool,
    /// The indices selected.
    picked: BTreeSet<usize>,
    /// The faces at each edge of the body, or the edges at each vertex: the items of one entry
    /// are neighbours.
    meetings: Vec<Vec<usize>>,
}

impl Region {
    /// `picked` with every neighbour of its items.
    fn grown(&self) -> BTreeSet<usize> {
        let mut out = self.picked.clone();
        out.extend(self.meetings.iter().filter(|m| m.iter().any(|i| self.picked.contains(i))).flatten());
        out
    }

    /// `picked` without the items that have a neighbour outside it.
    fn shrunk(&self) -> BTreeSet<usize> {
        let ring: BTreeSet<usize> = self.meetings.iter().filter(|m| m.iter().any(|i| !self.picked.contains(i))).flatten().copied().collect();
        self.picked.difference(&ring).copied().collect()
    }
}

/// The selected faces and edges, by body and kind. An item whose body or index is not there is in
/// no region.
fn regions(s: &Session, cmd: &str) -> Result<Vec<Region>> {
    let state = s.world_state()?;
    let mut out: Vec<Region> = Vec::new();
    for sel in &s.selection {
        let (name, index, face) = match sel {
            Sel::Face { body, index, .. } => (body, *index, true),
            Sel::Edge { body, index, .. } => (body, *index, false),
            _ => continue,
        };
        if let Some(region) = out.iter_mut().find(|r| r.face == face && r.body == *name) {
            region.picked.insert(index);
            continue;
        }
        let Some(b) = state.body(name) else { continue };
        let topology = b.body.topology();
        if topology.face_count() == 0 {
            return Err(bad(cmd, format!("`{name}` is a mesh body: its faces and edges have no neighbours to read")));
        }
        let meetings = if face {
            (0..topology.edge_count()).map(|e| topology.edge_faces(e)).collect()
        } else {
            let mut at: Vec<Vec<usize>> = vec![Vec::new(); topology.vertex_count()];
            for e in 0..topology.edge_count() {
                for v in topology.edge_vertices(e).into_iter().flatten() {
                    if let Some(edges) = at.get_mut(v as usize).filter(|edges| !edges.contains(&e)) {
                        edges.push(e);
                    }
                }
            }
            at
        };
        out.push(Region { body: name.clone(), face, picked: BTreeSet::from([index]), meetings });
    }
    if out.is_empty() {
        return Err(bad(cmd, "select faces or edges first"));
    }
    Ok(out)
}

/// How many steps the call asks for.
fn steps(cmd: &str, steps: Option<u32>) -> Result<u32> {
    let steps = steps.unwrap_or(1);
    if (1..=MAX_STEPS).contains(&steps) { Ok(steps) } else { Err(bad(cmd, format!("`steps` must be 1…{MAX_STEPS}"))) }
}

/// The call's parameters. No parameters at all (command search, a key) are the defaults.
fn read<T: for<'de> Deserialize<'de>>(cmd: &str, p: &Value) -> Result<T> {
    let p = if p.is_null() { Value::Object(Default::default()) } else { p.clone() };
    if !p.is_object() {
        return Err(bad(cmd, "the parameters must be an object"));
    }
    serde_json::from_value(p).map_err(|e| bad(cmd, e.to_string()))
}

fn finish(s: &mut Session, steps: u32) -> Result<Value> {
    s.refresh_display();
    let reply = GrowResult { selected: s.selection.len(), steps, param_warnings: Vec::new() };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

fn grow(s: &mut Session, p: &Value) -> Result<Value> {
    let request: GrowParams = read(GROW, p)?;
    let wanted = steps(GROW, request.steps)?;
    let mut regions = regions(s, GROW)?;
    let before: Vec<BTreeSet<usize>> = regions.iter().map(|r| r.picked.clone()).collect();
    let mut done = 0;
    while done < wanted {
        let next: Vec<BTreeSet<usize>> = regions.iter().map(Region::grown).collect();
        if regions.iter().zip(&next).all(|(r, n)| r.picked == *n) {
            break;
        }
        for (region, picked) in regions.iter_mut().zip(next) {
            region.picked = picked;
        }
        done += 1;
    }
    if done == 0 {
        return Err(bad(GROW, "the selection has no unselected neighbours to add"));
    }
    let state = s.world_state()?;
    let mut added: Vec<Sel> = Vec::new();
    for (region, before) in regions.iter().zip(&before) {
        let new: BTreeSet<usize> = region.picked.difference(before).copied().collect();
        if s.selection.len() + added.len() + new.len() > MAX_SELECTION {
            return Err(bad(GROW, format!("more than {MAX_SELECTION} items would be selected")));
        }
        let Some(b) = state.body(&region.body).filter(|_| !new.is_empty()) else { continue };
        // A point on each new item, as `select.set` gives one picked by its index. An item with no
        // point to stand for it (a degenerate face or edge) is left out.
        let body = || region.body.clone();
        if region.face {
            let spots = solidcraft_doc::naming::face_spots(b);
            added.extend(new.iter().filter_map(|&index| {
                let point = spots.get(index)?.as_ref()?.point;
                point.is_finite().then(|| Sel::Face { body: body(), index, point })
            }));
        } else {
            let edges = b.body.edges(edge_chord(b))?;
            added.extend(edges.iter().filter(|e| new.contains(&e.index) && e.mid.is_finite()).map(|e| Sel::Edge {
                body: body(),
                index: e.index,
                point: e.mid,
            }));
        }
    }
    s.selection.extend(added);
    finish(s, done)
}

fn shrink(s: &mut Session, p: &Value) -> Result<Value> {
    let request: ShrinkParams = read(SHRINK, p)?;
    let wanted = steps(SHRINK, request.steps)?;
    let mut regions = regions(s, SHRINK)?;
    let mut done = 0;
    let mut runs_out = false;
    while done < wanted {
        let next: Vec<BTreeSet<usize>> = regions.iter().map(Region::shrunk).collect();
        if regions.iter().zip(&next).all(|(r, n)| r.picked == *n) {
            break;
        }
        runs_out = next.iter().all(BTreeSet::is_empty);
        if runs_out {
            break;
        }
        for (region, picked) in regions.iter_mut().zip(next) {
            region.picked = picked;
        }
        done += 1;
    }
    if done == 0 {
        return Err(bad(
            SHRINK,
            if runs_out {
                "shrinking would leave no face or edge selected"
            } else {
                "the selection has no outer ring: nothing next to it is unselected"
            },
        ));
    }
    let kept =
        |name: &str, index: usize, face: bool| regions.iter().find(|r| r.face == face && r.body == name).is_none_or(|r| r.picked.contains(&index));
    s.selection.retain(|sel| match sel {
        Sel::Face { body, index, .. } => kept(body, *index, true),
        Sel::Edge { body, index, .. } => kept(body, *index, false),
        _ => true,
    });
    finish(s, done)
}
