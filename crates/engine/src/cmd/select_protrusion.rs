//! Select Protrusion Faces (#18101): from one face of a boss, rib or wing, every face that stands
//! on the same base. The kernel decides which faces they are, from the body's exact geometry.

use serde_json::{Value, json};

use super::CommandSpec;
use super::edit::select_set;
use crate::params::bad;
use crate::schema::select::{ProtrusionParams, ProtrusionResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Sel, Session};

const CMD: &str = "select.protrusion";

pub static COMMANDS: &[CommandSpec] = &[CommandSpec::new(CMD, "Select Protrusion Faces", crate::checked!("select.protrusion", select_protrusion))
    .icon("select")
    .noundo()
    .doc_only()
    .contract(&PROTRUSION_CONTRACT)
    .output(output_schema_for::<ProtrusionResult>)
    .params("body?: solid body name and face?: face index, together (default: the last selected face), add?: bool → selects the faces of the boss, rib or wing that face is on: all that stand on the same base face, with foot fillets, blind holes and smaller bosses on it, without the base or a face shared with it (exact geometry) → selected, body, faces, base")];

const PROTRUSION_CONTRACT: TypedContract<ProtrusionParams> = TypedContract::new();

/// Faces whose normals turn by no more than this across an edge meet smoothly there: the
/// degree Select Sharp Edges takes as tangent.
const SMOOTH_DEG: f64 = 1.0;

fn select_protrusion(s: &mut Session, p: &Value) -> Result<Value> {
    let request: ProtrusionParams = serde_json::from_value(p.clone()).map_err(|e| bad(CMD, e.to_string()))?;
    let (name, face) = match (request.body, request.face) {
        (Some(body), Some(face)) => (body, face),
        (None, None) => s
            .selection
            .iter()
            .rev()
            .find_map(|x| match x {
                Sel::Face { body, index, .. } => Some((body.clone(), *index)),
                _ => None,
            })
            .ok_or_else(|| bad(CMD, "select a face, or give body and face"))?,
        _ => return Err(bad(CMD, "give body and face together")),
    };
    let state = s.world_state()?;
    let body = state.body(&name).ok_or_else(|| bad(CMD, format!("no body `{name}`")))?;
    if body.body.is_mesh() || body.is_surface() {
        let kind = if body.body.is_mesh() { "mesh" } else { "surface" };
        return Err(bad(CMD, format!("`{name}` is a {kind} body: protrusions are found on solid bodies")));
    }
    if face >= body.body.face_count() {
        return Err(bad(CMD, format!("no face {face} of `{name}`")));
    }
    let (faces, base) = crate::kernel::protrusion_faces(&body.body, face, SMOOTH_DEG.to_radians())?.ok_or_else(|| {
        bad(CMD, "that face is not on a boss, rib or wing: nothing stands on another face there. Pick a side or the top of the part that sticks out")
    })?;
    drop(state);
    // With `add`, a face already selected stays as it was picked (its pick point is part of the
    // selection): it is the same body and face index, so it is not added again at another point.
    let add = request.add.unwrap_or(false);
    let picked = |f: usize| s.selection.iter().any(|x| matches!(x, Sel::Face { body, index, .. } if *body == name && *index == f));
    let items: Vec<Value> = faces.iter().filter(|f| !(add && picked(**f))).map(|f| json!({"type": "face", "body": name, "index": f})).collect();
    let set = select_set(s, &json!({"items": items, "add": add}))?;
    let selected = set.get("selected").and_then(Value::as_u64).unwrap_or_default() as usize;
    let result = ProtrusionResult { selected, body: name, faces, base, param_warnings: Vec::new() };
    serde_json::to_value(result).map_err(|e| bad(CMD, e.to_string()))
}
