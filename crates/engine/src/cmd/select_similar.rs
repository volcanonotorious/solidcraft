//! Select Similar (`select.similar`, #18103): from one face, the faces like it; from one edge, the
//! edges like it, by one attribute and a tolerance in that attribute's own unit.
//!
//! [`similar`] measures the pick and every candidate once and keeps how far each is from the pick;
//! a tolerance then only sorts them ([`Similar::within`]). The window's dialog previews from the
//! same list, so changing the tolerance there measures nothing again and the command selects what
//! the preview showed. Surfaces, areas and edges are the kernel's exact ones; the angles are
//! solidcore's (`cad_geom::vector`).

use std::collections::{HashMap, HashSet};

use cad_geom::affine::{PARALLEL_ANGLE, directions_parallel};
use cad_geom::vector::{EFF_ZERO_SQ, angle_between, distance_along};
use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_doc::ModelBody;
use solidcraft_doc::naming::{FaceSpot, face_spots};
use solidcraft_kernel::{EdgeCurveKind, FaceSurface, face_surface};

use super::CommandSpec;
use crate::params::bad;
pub use crate::schema::select_similar::SimilarBy;
use crate::schema::select_similar::{SelectSimilarParams, SelectSimilarResult};
use crate::schema::{TypedContract, output_schema_for};
use crate::{EngineError, Result, Sel, Session};

const CMD: &str = "select.similar";

const CONTRACT: TypedContract<SelectSimilarParams> = TypedContract::new();

/// The most matches a call selects, as `select.set` takes them.
const MAX_MATCHES: usize = 10_000;

pub static COMMANDS: &[CommandSpec] =
    &[CommandSpec::new("select.similar", "Select Similar", crate::checked!("select.similar", select_similar))
        .icon("select")
        .noundo()
        .doc_only()
        .contract(&CONTRACT)
        .output(output_schema_for::<SelectSimilarResult>)
        .params(
            "by: radius|area|perimeter|normal|parallel|plane|appearance (faces), radius|length (edges); tolerance?: mm (radius, perimeter, plane, length; default 0.01), \
             mm² (area; default 0.1) or degrees (normal, parallel; default 0.1); body?: world body name with face?: face index or edge?: edge index \
             (default: the last selected face or edge); all_bodies?: bool (every shown body, not only the picked one's); add?: bool \
             → selects the faces or edges like that one, itself included, measured on the exact geometry → selected, matched, value? (the pick's radius, area, perimeter or length)",
        )];

impl SimilarBy {
    /// What a face can be compared by, in the order the window lists them.
    pub const FACE: [SimilarBy; 7] =
        [SimilarBy::Radius, SimilarBy::Area, SimilarBy::Perimeter, SimilarBy::Normal, SimilarBy::Parallel, SimilarBy::Plane, SimilarBy::Appearance];
    /// What an edge can be compared by.
    pub const EDGE: [SimilarBy; 2] = [SimilarBy::Radius, SimilarBy::Length];

    /// The word `by` takes.
    pub fn word(self) -> &'static str {
        match self {
            SimilarBy::Radius => "radius",
            SimilarBy::Area => "area",
            SimilarBy::Perimeter => "perimeter",
            SimilarBy::Normal => "normal",
            SimilarBy::Parallel => "parallel",
            SimilarBy::Plane => "plane",
            SimilarBy::Length => "length",
            SimilarBy::Appearance => "appearance",
        }
    }

    /// The tolerance used when a call gives none, and the largest one taken: mm, mm² for an area,
    /// degrees for a direction. `None`: compared as equal or not.
    pub fn tolerance(self) -> Option<(f64, f64)> {
        match self {
            SimilarBy::Radius | SimilarBy::Perimeter | SimilarBy::Plane | SimilarBy::Length => Some((0.01, 1e9)),
            SimilarBy::Area => Some((0.1, 1e18)),
            SimilarBy::Normal | SimilarBy::Parallel => Some((0.1, 90.0)),
            SimilarBy::Appearance => None,
        }
    }

    /// What `pick` is most likely compared by: a round face's or edge's radius, a flat or freeform
    /// face's area, any other edge's length. `None` for a pick that is not on a solid or surface
    /// body of the design.
    pub fn usual(s: &Session, pick: &Sel) -> Option<SimilarBy> {
        let state = s.world_state().ok()?;
        let on = |name: &str| state.body(name).filter(|b| !b.body.is_mesh());
        match pick {
            Sel::Face { body, index, .. } => {
                let b = on(body).filter(|b| *index < b.body.face_count())?;
                Some(if round_radius(face_surface(&b.body, *index)).is_some() { SimilarBy::Radius } else { SimilarBy::Area })
            }
            Sel::Edge { body, index, .. } => {
                let b = on(body).filter(|b| *index < b.body.edge_count())?;
                Some(if matches!(b.body.edge_curve_kind(*index), EdgeCurveKind::Circle { .. }) { SimilarBy::Radius } else { SimilarBy::Length })
            }
            _ => None,
        }
    }
}

/// The picked face or edge, and every face or edge that can be compared with it.
#[derive(Clone, Debug)]
pub struct Similar {
    /// The pick's own measure: a radius, perimeter or length (mm) or an area (mm²).
    pub value: Option<f64>,
    /// Each face or edge that has the attribute, with how far it is from the pick in the
    /// tolerance's unit. The pick is there, at 0.
    found: Vec<(Sel, f64)>,
}

impl Similar {
    /// The faces or edges no further than `tolerance` from the pick, the pick included.
    pub fn within(&self, tolerance: f64) -> impl Iterator<Item = &Sel> {
        self.found.iter().filter(move |(_, off)| *off <= tolerance).map(|(sel, _)| sel)
    }
}

/// What one face or edge is compared by.
enum Trait {
    Number(f64),
    Normal(Vec3),
    Plane { normal: Vec3, point: Vec3 },
    Look(Option<solidcraft_doc::appearance::Look>),
}

impl Trait {
    fn number(&self) -> Option<f64> {
        if let Trait::Number(x) = self { Some(*x) } else { None }
    }

    /// How far `other` is from this one, in the unit of `by`'s tolerance; `None`: not alike at all.
    fn off(&self, other: &Trait, by: SimilarBy) -> Option<f64> {
        let turn = |a: Vec3, b: Vec3| angle_between(a.into(), b.into(), EFF_ZERO_SQ).map(f64::to_degrees);
        match (self, other) {
            (Trait::Number(a), Trait::Number(b)) => Some((a - b).abs()),
            (Trait::Normal(a), Trait::Normal(b)) if by == SimilarBy::Parallel => turn(*a, *b).map(|t| t.min(180.0 - t)),
            (Trait::Normal(a), Trait::Normal(b)) => turn(*a, *b),
            (Trait::Plane { normal, point }, Trait::Plane { normal: n, point: p }) => {
                directions_parallel((*normal).into(), (*n).into(), PARALLEL_ANGLE)
                    .then(|| distance_along((*p).into(), (*point).into(), (*normal).into()).abs())
            }
            (Trait::Look(a), Trait::Look(b)) => (a == b).then_some(0.0),
            _ => None,
        }
        .filter(|off| off.is_finite())
    }
}

/// The length round face `face`: its edges' lengths, without a seam (an edge the face uses twice).
fn perimeter(b: &ModelBody, face: usize, lengths: &HashMap<usize, f64>) -> Option<f64> {
    let mut uses: HashMap<usize, usize> = HashMap::new();
    for (edge, _) in b.body.topology().face_edge_loops(face)?.into_iter().flatten() {
        *uses.entry(edge as usize).or_default() += 1;
    }
    let mut round: Vec<usize> = uses.into_iter().filter(|(_, n)| *n == 1).map(|(edge, _)| edge).collect();
    // Added in one order, so equal faces give equal sums whatever the map's order.
    round.sort_unstable();
    let total = round.iter().map(|e| lengths.get(e).copied()).sum::<Option<f64>>()?;
    (total > 0.0).then_some(total)
}

/// The radius of a round surface: a cylinder's, a sphere's or a torus's tube.
fn round_radius(surface: Option<FaceSurface>) -> Option<f64> {
    match surface? {
        FaceSurface::Cylinder { radius, .. } | FaceSurface::Sphere { radius, .. } => Some(radius),
        FaceSurface::Torus { minor, .. } => Some(minor.abs()),
        FaceSurface::Plane { .. } | FaceSurface::Cone { .. } => None,
    }
}

/// The chord edges are listed at; their lengths are the exact curves' own.
fn edge_chord(b: &ModelBody) -> f64 {
    (b.body.size() * 2e-3).max(1e-3)
}

/// Every face of `b` that has the attribute, with it.
fn face_traits(s: &Session, b: &ModelBody, by: SimilarBy) -> Result<Vec<(Sel, usize, Trait)>> {
    let lengths: HashMap<usize, f64> =
        if by == SimilarBy::Perimeter { b.edge_measures(edge_chord(b))?.iter().map(|e| (e.index, e.length)).collect() } else { HashMap::new() };
    let (own, body_look) =
        if by == SimilarBy::Appearance { (s.doc.face_colors(b).into_iter().collect(), s.doc.model_display_look(b)) } else { (HashMap::new(), None) };
    let spots = face_spots(b);
    let mut out = Vec::new();
    for face in 0..b.body.face_count() {
        // A face that shows no triangles has no point to pick it at.
        let Some(FaceSpot { point, surface }) = spots.get(face).copied().flatten() else { continue };
        let surface = || surface.or_else(|| face_surface(&b.body, face));
        let plane = || match surface() {
            Some(FaceSurface::Plane { normal, point }) => Some((Vec3::from(normal), point)),
            _ => None,
        };
        let found = match by {
            SimilarBy::Radius => round_radius(surface()).map(Trait::Number),
            SimilarBy::Area => b.body.face_area(face).ok().flatten().map(Trait::Number),
            SimilarBy::Perimeter => perimeter(b, face, &lengths).map(Trait::Number),
            SimilarBy::Normal | SimilarBy::Parallel => plane().map(|(normal, _)| Trait::Normal(normal)),
            SimilarBy::Plane => plane().map(|(normal, point)| Trait::Plane { normal, point }),
            SimilarBy::Appearance => Some(Trait::Look(own.get(&face).cloned().or_else(|| body_look.clone()))),
            SimilarBy::Length => None,
        };
        if let Some(found) = found {
            out.push((Sel::Face { body: b.name.clone(), index: face, point }, face, found));
        }
    }
    Ok(out)
}

/// Every edge of `b` that has the attribute, with it.
fn edge_traits(b: &ModelBody, by: SimilarBy) -> Result<Vec<(Sel, usize, Trait)>> {
    Ok(b.edge_measures(edge_chord(b))?
        .iter()
        .filter_map(|e| {
            let found = match by {
                SimilarBy::Radius => match b.body.edge_curve_kind(e.index) {
                    EdgeCurveKind::Circle { radius, .. } => radius,
                    _ => return None,
                },
                SimilarBy::Length => e.length,
                _ => return None,
            };
            Some((Sel::Edge { body: b.name.clone(), index: e.index, point: e.mid }, e.index, Trait::Number(found)))
        })
        .collect())
}

/// Compare every face with a picked face, or every edge with a picked edge, by `by`: on the pick's
/// own body, or with `all_bodies` on every shown solid and surface body. The pick may be on a
/// hidden body; that body is searched all the same.
///
/// # Errors
///
/// A pick that is not a face or an edge, is not in the design, is on a mesh body, or does not have
/// the attribute.
pub fn similar(s: &Session, pick: &Sel, by: SimilarBy, all_bodies: bool) -> Result<Similar> {
    let (name, index, face) = match pick {
        Sel::Face { body, index, .. } => (body, *index, true),
        Sel::Edge { body, index, .. } => (body, *index, false),
        _ => return Err(bad(CMD, "select a face or an edge")),
    };
    let what = if face { "face" } else { "edge" };
    let fits: &[SimilarBy] = if face { &SimilarBy::FACE } else { &SimilarBy::EDGE };
    if !fits.contains(&by) {
        let words: Vec<&str> = fits.iter().map(|b| b.word()).collect();
        return Err(bad(CMD, format!("`by`: {what}s are not compared by {}; give one of {}", by.word(), words.join(", "))));
    }
    let state = s.world_state()?;
    let own = state.body(name).ok_or_else(|| bad(CMD, format!("no body `{name}`")))?;
    if own.body.is_mesh() {
        return Err(bad(CMD, format!("`{name}` is a mesh body: similar faces and edges are found on solid and surface bodies")));
    }
    let count = if face { own.body.face_count() } else { own.body.edge_count() };
    if index >= count {
        return Err(bad(CMD, format!("`{name}` has no {what} {index}")));
    }
    let measured = |b: &ModelBody| if face { face_traits(s, b, by) } else { edge_traits(b, by) };
    let on_own = measured(own)?;
    let (_, _, like) =
        on_own.iter().find(|(_, i, _)| *i == index).ok_or_else(|| bad(CMD, format!("{what} {index} of `{name}` has no {} to compare", by.word())))?;
    let mut found: Vec<(Sel, f64)> = Vec::new();
    let mut compare = |list: &[(Sel, usize, Trait)]| {
        found.extend(list.iter().filter_map(|(sel, _, t)| Some((sel.clone(), like.off(t, by)?))));
    };
    compare(&on_own);
    if all_bodies {
        for b in state.bodies.iter().filter(|b| b.name != *name && !b.body.is_mesh() && s.body_visible(&b.name)) {
            compare(&measured(b)?);
        }
    }
    Ok(Similar { value: like.number(), found })
}

fn select_similar(s: &mut Session, p: &Value) -> Result<Value> {
    let args: SelectSimilarParams = serde_json::from_value(p.clone()).map_err(|e| bad(CMD, e.to_string()))?;
    let pick = match (args.body, args.face, args.edge) {
        (_, Some(_), Some(_)) => return Err(bad(CMD, "give a `face` or an `edge`, not both")),
        (Some(body), Some(index), None) => Sel::Face { body, index, point: Vec3::ZERO },
        (Some(body), None, Some(index)) => Sel::Edge { body, index, point: Vec3::ZERO },
        (None, None, None) => s
            .selection
            .iter()
            .rev()
            .find(|x| matches!(x, Sel::Face { .. } | Sel::Edge { .. }))
            .cloned()
            .ok_or_else(|| bad(CMD, "select a face or an edge, or give `body` with a `face` or an `edge`"))?,
        _ => return Err(bad(CMD, "give `body` together with a `face` or an `edge`")),
    };
    let tolerance = match (args.tolerance, args.by.tolerance()) {
        (Some(_), None) => return Err(bad(CMD, format!("`tolerance`: {} is the same or not, it takes no tolerance", args.by.word()))),
        (Some(t), Some((_, most))) if !(0.0..=most).contains(&t) => {
            return Err(bad(CMD, format!("`tolerance` must be a number from 0 to {most} for {}", args.by.word())));
        }
        (Some(t), Some(_)) => t,
        (None, usual) => usual.map_or(0.0, |(t, _)| t),
    };
    let found = similar(s, &pick, args.by, args.all_bodies.unwrap_or(false))?;
    let mut items: Vec<Sel> = found.within(tolerance).take(MAX_MATCHES + 1).cloned().collect();
    if items.len() > MAX_MATCHES {
        return Err(bad(CMD, format!("more than {MAX_MATCHES} matches: give a smaller `tolerance`, or leave out `all_bodies`")));
    }
    let matched = items.len();
    let add = args.add.unwrap_or(false);
    if add {
        // A face or edge already selected is the same one whatever point it was picked at.
        let key = |x: &Sel| match x {
            Sel::Face { body, index, .. } => Some((true, body.clone(), *index)),
            Sel::Edge { body, index, .. } => Some((false, body.clone(), *index)),
            _ => None,
        };
        let picked: HashSet<_> = s.selection.iter().filter_map(key).collect();
        items.retain(|x| key(x).is_none_or(|k| !picked.contains(&k)));
    }
    let set = super::edit::select_set(s, &json!({"items": items, "add": add}))?;
    let selected = set.get("selected").and_then(Value::as_u64).unwrap_or_default() as usize;
    let reply = SelectSimilarResult { selected, matched, value: found.value, param_warnings: Vec::new() };
    serde_json::to_value(reply).map_err(|e| EngineError::Other(e.to_string()))
}

#[cfg(test)]
#[path = "select_similar_tests.rs"]
mod tests;
