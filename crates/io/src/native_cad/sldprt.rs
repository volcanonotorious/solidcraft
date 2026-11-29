//! A SolidWorks part's design history, read by cadmpeg's unreleased reader (`cadmpeg-next-*`, which
//! reads sketches the pinned 0.6.12 release gets wrong) and restated in the wire form
//! [`super::design`] rebuilds from: that of cadmpeg 0.6.12's design arenas.
//!
//! Only what the rebuild reads is restated. What has no counterpart there (an operation the
//! rebuild does not know, an extent it cannot state) is passed on under a name the rebuild
//! refuses, so the file's solids import instead, saying why.

use std::collections::HashMap;
use std::io::Cursor;

use cadmpeg_next_ir::{Codec, DecodeFailure, DecodeOptions};
use serde_json::{Value, json};

use super::design::Arenas;

/// The body every solid feature of a part acts on: the rebuild is for single-body parts, and the
/// comparison with the file's solids refuses the others.
const BODY: &str = "sldprt:brep:body#1";

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)?.as_str()
}

fn list<'a>(v: &'a Value, pointer: &str) -> impl Iterator<Item = &'a Value> {
    v.pointer(pointer).and_then(Value::as_array).into_iter().flatten()
}

/// The design arenas of the SolidWorks part in `bytes` (a file called `name`).
pub(super) fn arenas(name: &str, bytes: &[u8]) -> Result<Arenas, String> {
    crate::limits::check(crate::limits::Kind::Step, bytes.len() as u64).map_err(|e| format!("{name}: {e}"))?;
    let decoded = cadmpeg_next_sldprt::SldprtCodec.decode(&mut Cursor::new(bytes), &DecodeOptions::default()).map_err(|e| match e {
        DecodeFailure::Codec(e) => format!("{name}: could not read this SolidWorks part: {e}"),
        other => format!("{name}: {other}"),
    })?;
    let design = serde_json::to_value(&decoded.ir().design).map_err(|e| format!("could not read the design history: {e}"))?;
    Ok(restate(&design))
}

/// The design layer `design` (cadmpeg's CADIR 11 wire) as 0.6.12 design arenas.
fn restate(design: &Value) -> Arenas {
    let parameters: HashMap<String, Value> = list(design, "/parameters").filter_map(parameter).collect();
    // History order: the timeline's; a feature outside it comes after.
    let order: HashMap<&str, usize> = list(design, "/containers")
        .filter(|c| c.pointer("/value/kind").and_then(Value::as_str) == Some("timeline"))
        .flat_map(|c| list(c, "/value/members"))
        .filter(|m| s(m, "kind") == Some("feature"))
        .filter_map(|m| s(m, "value"))
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let features = list(design, "/features")
        .enumerate()
        .map(|(i, f)| {
            let id = s(f, "id").unwrap_or_default();
            let ordinal = order.get(id).copied().unwrap_or(order.len() + i);
            feature(f, ordinal, &parameters)
        })
        .collect();
    let sketches = list(design, "/sketches").filter_map(sketch).collect();
    let entities = list(design, "/sketch_entities").filter_map(entity).collect();
    let constraints = list(design, "/sketch_constraints").filter_map(constraint).collect();
    Arenas::from_wire(features, sketches, entities, constraints, parameters)
}

/// A parameter with its value in millimetres or radians, by id.
fn parameter(p: &Value) -> Option<(String, Value)> {
    let id = s(p, "id")?;
    let value = p.pointer("/value/value").and_then(Value::as_f64).filter(|v| v.is_finite())?;
    let dimension = |k: &str| p.pointer(&format!("/kind/value/{k}")).and_then(Value::as_i64).unwrap_or(0);
    let kind = match (dimension("length"), dimension("angle")) {
        (1, 0) => "length",
        (0, 1) => "angle",
        _ => "real",
    };
    Some((id.to_string(), json!({ "id": id, "value": { "kind": kind, "value": value } })))
}

/// A length or angle the design states outright or through a parameter.
fn amount(v: Option<&Value>, parameters: &HashMap<String, Value>) -> Option<f64> {
    let v = v?;
    match s(v, "kind")? {
        "literal" => v.get("value")?.as_f64(),
        "parameter" => parameters.get(s(v, "value")?)?.pointer("/value/value")?.as_f64(),
        _ => None,
    }
    .filter(|x| x.is_finite())
}

fn feature(f: &Value, ordinal: usize, parameters: &HashMap<String, Value>) -> Value {
    let id = s(f, "id").unwrap_or_default();
    let op = f.pointer("/definition/operation").unwrap_or(&Value::Null);
    let kind = s(op, "kind").unwrap_or("unread");
    let value = op.get("value").unwrap_or(&Value::Null);
    // An operation the rebuild refuses by this name.
    let refused = |what: &str| json!({ "definition": what });
    let mut solid = false;
    let definition = match kind {
        // Reference geometry builds nothing.
        "datum" => json!({ "definition": "datum_plane" }),
        "sketch" => json!({ "definition": "sketch", "sketch": { "sketch": value, "space": "planar" } }),
        "extrude" => {
            solid = true;
            extrude(value, parameters).unwrap_or_else(|why| refused(&why))
        }
        "fillet" => {
            solid = true;
            fillet(value, parameters).unwrap_or_else(|why| refused(&why))
        }
        // An operation cadmpeg names without reading all of it.
        "unresolved" if s(value, "family") == Some("chamfer") => {
            solid = true;
            unread_chamfer(id, parameters).unwrap_or_else(|why| refused(&why))
        }
        "unresolved" => refused(&format!("{} cadmpeg does not read in full", s(value, "family").unwrap_or("operation"))),
        other => refused(other),
    };
    let suppressed = f.pointer("/suppressed/value").and_then(Value::as_bool).unwrap_or(false);
    json!({
        "id": id,
        "name": f.get("name"),
        "ordinal": ordinal,
        "suppressed": suppressed,
        "source_tag": kind,
        "outputs": if solid { json!([BODY]) } else { json!([]) },
        "definition": definition,
    })
}

/// One end of an extrusion's span, as a 0.6.12 termination.
fn termination(limit: Option<&Value>, parameters: &HashMap<String, Value>) -> Result<Option<Value>, String> {
    let limit = limit.ok_or("extrusion without an extent")?;
    match s(limit, "kind") {
        Some("at_origin") => Ok(None),
        Some("through_all") => Ok(Some(json!({ "termination": { "kind": "through_all" } }))),
        Some("amount") => {
            let length = amount(limit.get("value"), parameters).ok_or("extrusion whose depth is not a number")?;
            Ok(Some(json!({ "termination": { "kind": "blind", "length": length } })))
        }
        Some(other) => Err(format!("extrusion {}", other.replace('_', " "))),
        None => Err("extrusion without an extent".into()),
    }
}

fn extrude(v: &Value, parameters: &HashMap<String, Value>) -> Result<Value, String> {
    let picks: Vec<&Value> = list(v, "/profile/picks/value").collect();
    let [pick] = picks.as_slice() else { return Err("extrusion of several profiles".into()) };
    let sketch = match (pick.pointer("/target/kind").and_then(Value::as_str), pick.pointer("/target/value").and_then(Value::as_str)) {
        (Some("sketch"), Some(id)) => id,
        _ => return Err("extrusion of a profile that is not a sketch".into()),
    };
    let direction =
        match (v.pointer("/direction/kind").and_then(Value::as_str), v.pointer("/direction/value/reversed/value").and_then(Value::as_bool)) {
            (Some("profile_normal"), Some(true)) => "reversed_profile_normal",
            (Some("profile_normal"), _) => "profile_normal",
            _ => return Err("extrusion along a direction of its own".into()),
        };
    if v.pointer("/origin/kind").and_then(Value::as_str) != Some("profile_plane") {
        return Err("extrusion that starts off its sketch plane".into());
    }
    let extent = match v.pointer("/span/kind").and_then(Value::as_str) {
        Some("between") => match (termination(v.pointer("/span/start"), parameters)?, termination(v.pointer("/span/end"), parameters)?) {
            (None, Some(side)) => json!({ "kind": "one_sided", "side": side }),
            (Some(second), Some(first)) => json!({ "kind": "two_sided", "first": first, "second": second }),
            _ => return Err("extrusion without an extent".into()),
        },
        Some("symmetric") => {
            let length = amount(v.pointer("/span/amount"), parameters).ok_or("extrusion whose depth is not a number")?;
            json!({ "kind": "symmetric", "side": { "termination": { "kind": "blind", "length": length } } })
        }
        _ => return Err("extrusion without an extent".into()),
    };
    if v.pointer("/output/body/kind").and_then(Value::as_str) != Some("solid") {
        return Err("surface extrusion".into());
    }
    let op = match v.pointer("/output/boolean/kind").and_then(Value::as_str) {
        Some("new_body") => "join",
        Some("apply") => v.pointer("/output/boolean/op/kind").and_then(Value::as_str).ok_or("extrusion without a boolean")?,
        _ => return Err("extrusion without a boolean".into()),
    };
    Ok(json!({
        "definition": "extrude",
        "profile": { "kind": "sketch", "value": sketch },
        "direction": { "kind": direction },
        "start": { "kind": "profile_plane" },
        "extent": extent,
        "op": op,
        "solid": true,
    }))
}

/// A fillet's edge sets. SolidWorks names its edges in a way cadmpeg leaves unresolved, so each
/// set states how many there are and the rebuild finds them from the file's solids.
fn fillet(v: &Value, parameters: &HashMap<String, Value>) -> Result<Value, String> {
    let mut groups = Vec::new();
    for set in list(v, "/sets") {
        if s(set, "kind") != Some("edges") {
            return Err("fillet of faces".into());
        }
        if set.pointer("/section/size/kind").and_then(Value::as_str) != Some("radius") {
            return Err("fillet that is not a constant radius".into());
        }
        let radius = amount(set.pointer("/section/size/value"), parameters).ok_or("fillet whose radius is not a number")?;
        let edges: Vec<Value> = list(set, "/edges/picks/value").enumerate().map(|(i, _)| json!({ "local_id": i.to_string() })).collect();
        if edges.is_empty() {
            return Err("fillet without edges".into());
        }
        groups.push(json!({ "edges": { "kind": "generated", "value": { "edges": edges } }, "radius": { "kind": "constant", "radius": radius } }));
    }
    if groups.is_empty() {
        return Err("fillet without edges".into());
    }
    Ok(json!({ "definition": "fillet", "groups": groups }))
}

/// A chamfer cadmpeg names without reading its definition: its size is its length dimension (and
/// its angle dimension, when it has one), and its edges, of which no count is known, are found
/// from the file's solids.
fn unread_chamfer(id: &str, parameters: &HashMap<String, Value>) -> Result<Value, String> {
    // A feature's parameters are `sldprt:model:parameter#<feature>:<n>`.
    let prefix = format!("sldprt:model:parameter#{}:", id.rsplit_once('#').map_or(id, |(_, n)| n));
    let of_kind = |kind: &str| -> Vec<f64> {
        let mut owned: Vec<(&String, f64)> = parameters
            .iter()
            .filter(|(pid, p)| pid.starts_with(&prefix) && p.pointer("/value/kind").and_then(Value::as_str) == Some(kind))
            .filter_map(|(pid, p)| Some((pid, p.pointer("/value/value")?.as_f64()?)))
            .collect();
        owned.sort_by(|a, b| a.0.cmp(b.0));
        owned.into_iter().map(|(_, v)| v).collect()
    };
    let (lengths, angles) = (of_kind("length"), of_kind("angle"));
    let spec = match (lengths.as_slice(), angles.as_slice()) {
        ([distance], []) => json!({ "kind": "distance", "distance": distance }),
        ([distance], [angle]) => json!({ "kind": "distance_angle", "distance": distance, "angle": angle }),
        _ => return Err("chamfer cadmpeg does not read in full".into()),
    };
    Ok(json!({ "definition": "chamfer", "flip_direction": false, "groups": [{ "edges": { "kind": "by_shape" }, "spec": spec }] }))
}

/// A sketch with the frame of its plane, by id.
fn sketch(sk: &Value) -> Option<(String, Value)> {
    let id = s(sk, "id")?;
    let frame = sk.pointer("/plane/resolved");
    let placement = match frame.and_then(|f| Some((f.get("origin")?, f.get("z_axis")?, f.get("x_axis")?))) {
        Some((origin, normal, u_axis)) => json!({ "kind": "resolved", "frame": { "origin": origin, "normal": normal, "u_axis": u_axis } }),
        None => Value::Null,
    };
    Some((id.to_string(), json!({ "id": id, "name": sk.get("name"), "placement": placement })))
}

/// A sketch entity. A point that is an end or the centre of a curve is left out: the rebuild makes
/// each curve's points itself.
fn entity(e: &Value) -> Option<Value> {
    let definition = e.get("definition")?;
    let shape = definition.get("value").unwrap_or(&Value::Null);
    let g = shape.get("value").unwrap_or(&Value::Null);
    let geometry = match (s(definition, "kind"), s(shape, "kind")) {
        (Some("free"), Some("point")) => {
            if e.get("roles").and_then(Value::as_array).is_some_and(|r| !r.is_empty()) {
                return None;
            }
            json!({ "kind": "point", "position": g })
        }
        (Some("free"), Some("line")) => json!({ "kind": "line", "start": g.get("start"), "end": g.get("end") }),
        (Some("free"), Some("circle")) => json!({ "kind": "circle", "center": g.get("center"), "radius": g.get("radius") }),
        (Some("free"), Some("arc")) => {
            json!({ "kind": "arc", "center": g.get("center"), "radius": g.get("radius"), "start_angle": g.get("start"), "end_angle": g.get("end") })
        }
        // Anything else is passed on by name, for the rebuild to refuse.
        (kind, shape) => json!({ "kind": format!("{} {}", kind.unwrap_or("unread"), shape.unwrap_or("entity")) }),
    };
    Some(json!({
        "id": e.get("id"),
        "sketch": e.get("sketch"),
        "construction": e.get("construction").and_then(Value::as_bool).unwrap_or(false),
        "geometry": geometry,
    }))
}

/// A sketch relation the rebuild knows; the others (dimensions, and the relations cadmpeg keeps
/// in SolidWorks' own terms) are left out.
fn constraint(c: &Value) -> Option<Value> {
    let relation = c.get("relation")?;
    let v = relation.get("value")?;
    let entity = |k: &str| v.get(k).filter(|o| s(o, "kind") == Some("entity")).and_then(|o| o.get("value")).filter(|id| id.is_string());
    let definition = match s(relation, "kind")? {
        kind @ ("horizontal" | "vertical") if v.get("b").is_none_or(Value::is_null) => json!({ "kind": kind, "entity": entity("a")? }),
        kind @ ("parallel" | "perpendicular" | "collinear" | "concentric" | "tangent") => {
            json!({ "kind": kind, "first": entity("a")?, "second": entity("b")? })
        }
        "equal" => match v.get("members")?.as_array()?.as_slice() {
            [a, b] if s(a, "kind") == Some("entity") && s(b, "kind") == Some("entity") => {
                json!({ "kind": "equal", "first": a.get("value")?, "second": b.get("value")? })
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(json!({ "id": c.get("id"), "sketch": c.get("sketch"), "definition": definition }))
}
