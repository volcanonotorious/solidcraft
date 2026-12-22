//! `select.hole_faces`: select whole round holes, from one of their faces or all of a body's
//! (#18102). Which faces make a hole is [`solidcraft_feature_holes::hole_faces`]'s to say, from the
//! body's exact faces; this file reads the call and the selection and picks the holes.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use solidcraft_doc::ModelState;
use solidcraft_feature_holes::hole_faces::{Hole, holes};

use super::CommandSpec;
use super::edit::{MAX_SELECTION, select_set};
use crate::params::bad;
use crate::schema::hole_faces::{HoleFacesParams, HoleFacesResult, SelectedHole, WhichHoles};
use crate::schema::model_select::Range;
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Sel, Session};

const CMD: &str = "select.hole_faces";
const CONTRACT: TypedContract<HoleFacesParams> = TypedContract::new();

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new("select.hole_faces", "Select Hole Faces", crate::checked!("select.hole_faces", hole_faces))
    .icon("select")
    .noundo()
    .doc_only()
    .contract(&CONTRACT)
    .output(output_schema_for::<HoleFacesResult>)
    .params(
        "body?: solid body name, faces?: face indices of it (default: the selected faces), which?: picked (default: the round holes those faces are part of) | \
         same_size (every hole of those bodies with the same diameters too) | all (every round hole of body, or of the bodies selected), \
         diameter?: {min?, max?} (mm, the narrowest), depth?: {min?, max?} (mm, without a drill point), add?: bool → selects every face of the holes: walls, countersinks, \
         counterbore steps, floors, drill points and rounds → selected, holes: [{body, faces, diameters, depth}]",
    )];

fn hole_faces(s: &mut Session, p: &Value) -> Result<Value> {
    let request: HoleFacesParams = serde_json::from_value(p.clone()).map_err(|e| bad(CMD, e.to_string()))?;
    let which = request.which.unwrap_or_default();
    let (diameter, depth) = (range("diameter", request.diameter)?, range("depth", request.depth)?);
    let picked = picked_faces(s, request.body, request.faces, which)?;
    let state = s.world_state()?;
    let mut found = Vec::new();
    let mut any_picked = false;
    for (name, faces) in &picked {
        let holes = body_holes(&state, name, faces)?;
        let of_faces: Vec<&Hole> = holes.iter().filter(|h| h.faces.iter().any(|f| faces.contains(f))).collect();
        any_picked |= !of_faces.is_empty();
        let wanted = |h: &Hole| match which {
            WhichHoles::Picked => of_faces.contains(&h),
            WhichHoles::SameSize => of_faces.iter().any(|o| o.same_size(h)),
            WhichHoles::All => true,
        };
        found.extend(
            holes
                .iter()
                .filter(|h| wanted(h) && h.diameters.first().is_some_and(|d| within(diameter, *d)) && within(depth, h.depth))
                .map(|h| SelectedHole { body: name.clone(), faces: h.faces.clone(), diameters: h.diameters.clone(), depth: h.depth }),
        );
    }
    drop(state);
    if found.is_empty() {
        return Err(bad(
            CMD,
            match which {
                WhichHoles::Picked | WhichHoles::SameSize if !any_picked => "the faces are not part of a round hole",
                WhichHoles::All if diameter.is_none() && depth.is_none() => "no round holes found",
                _ => "no round hole is in the diameter and depth ranges",
            },
        ));
    }
    if found.iter().map(|h| h.faces.len()).sum::<usize>() > MAX_SELECTION {
        return Err(bad(CMD, "more than 10,000 faces: give a `diameter` or `depth` range"));
    }
    let add = request.add.unwrap_or(false);
    // With `add`, a face already selected stays as it was picked (its pick point is part of the
    // selection), so it is not added again at another point.
    let mut kept: BTreeMap<&str, BTreeSet<usize>> = BTreeMap::new();
    if add {
        for x in &s.selection {
            if let Sel::Face { body, index, .. } = x {
                kept.entry(body).or_default().insert(*index);
            }
        }
    }
    let items: Vec<Value> = found
        .iter()
        .flat_map(|h| h.faces.iter().map(move |f| (h.body.as_str(), *f)))
        .filter(|(body, f)| !kept.get(body).is_some_and(|k| k.contains(f)))
        .map(|(body, f)| json!({"type": "face", "body": body, "index": f}))
        .collect();
    let set = select_set(s, &json!({"items": items, "add": add}))?;
    let selected = set.get("selected").and_then(Value::as_u64).unwrap_or_default() as usize;
    serde_json::to_value(HoleFacesResult { selected, holes: found, param_warnings: Vec::new() }).map_err(|e| bad(CMD, e.to_string()))
}

/// The bodies to look in, each with the faces picked on it: the call's, else the selection's. With
/// `which: all` a body needs no faces, so everything selected on a body counts.
fn picked_faces(s: &Session, body: Option<String>, faces: Option<Vec<usize>>, which: WhichHoles) -> Result<BTreeMap<String, BTreeSet<usize>>> {
    let all = which == WhichHoles::All;
    let mut picked: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    match (body, faces) {
        (Some(body), Some(faces)) => {
            if faces.is_empty() && !all {
                return Err(bad(CMD, "faces is empty"));
            }
            picked.insert(body, faces.into_iter().collect());
        }
        (None, Some(_)) => return Err(bad(CMD, "give body with faces")),
        (Some(body), None) if all => {
            picked.insert(body, BTreeSet::new());
        }
        (body, None) => {
            for x in s.selected_items()? {
                match &x {
                    Sel::Face { body: b, index, .. } if body.as_ref().is_none_or(|name| name == b) => {
                        picked.entry(b.clone()).or_default().insert(*index);
                    }
                    other if all => {
                        if let Some(name) = other.body_name() {
                            picked.entry(name.to_string()).or_default();
                        }
                    }
                    _ => {}
                }
            }
            if picked.is_empty() {
                return Err(bad(CMD, if all { "select a body, or give body" } else { "select a face of a hole, or give body and faces" }));
            }
        }
    }
    Ok(picked)
}

/// The round holes of the solid body `name`, once it has every one of `faces`.
fn body_holes(state: &ModelState, name: &str, faces: &BTreeSet<usize>) -> Result<Vec<Hole>> {
    let body = state.body(name).ok_or_else(|| bad(CMD, format!("no body `{name}`")))?;
    if body.body.is_mesh() {
        return Err(bad(CMD, format!("`{name}` is a mesh body: holes are found on solid bodies")));
    }
    if body.is_surface() {
        return Err(bad(CMD, format!("`{name}` is a surface body: holes are found on solid bodies")));
    }
    if let Some(face) = faces.iter().find(|f| **f >= body.body.face_count()) {
        return Err(bad(CMD, format!("no face {face} of `{name}`")));
    }
    holes(&body.body).map_err(|e| bad(CMD, e.to_string()))
}

/// Whether a selected face is part of a round hole, so the window's menu offers to select it. A
/// body the command would refuse has none.
#[must_use]
pub fn selected_face_in_hole(s: &Session) -> bool {
    let Ok(picked) = picked_faces(s, None, None, WhichHoles::Picked) else { return false };
    let Ok(state) = s.world_state() else { return false };
    picked
        .iter()
        .any(|(name, faces)| body_holes(&state, name, faces).is_ok_and(|holes| holes.iter().any(|h| h.faces.iter().any(|f| faces.contains(f)))))
}

/// A filter's range, checked: finite ends, not negative, in order.
fn range(key: &str, r: Option<Range>) -> Result<Option<Range>> {
    let Some(r) = r else { return Ok(None) };
    if [r.min, r.max].into_iter().flatten().any(|x| !(x.is_finite() && x >= 0.0)) {
        return Err(bad(CMD, format!("`{key}`: `min` and `max` must be finite and not negative")));
    }
    if let (Some(min), Some(max)) = (r.min, r.max)
        && min > max
    {
        return Err(bad(CMD, format!("`{key}`: `min` {min} is more than `max` {max}")));
    }
    Ok(Some(r))
}

/// Whether `x` mm is in `r`, to a nanometre: a hole drilled 6 mm wide is in 6 to 6.
fn within(r: Option<Range>, x: f64) -> bool {
    const SLACK: f64 = 1e-6;
    r.is_none_or(|r| r.min.is_none_or(|min| x >= min - SLACK) && r.max.is_none_or(|max| x <= max + SLACK))
}
