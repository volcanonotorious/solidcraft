//! Contract and reply of `select.similar`, `cmd/select_similar.rs` (#18103).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a face or an edge must share with the picked one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SimilarBy {
    /// The radius: of a round face (a cylinder, a sphere, or the tube of a torus, so of a fillet
    /// too), or of a circular edge or an arc.
    Radius,
    /// A face's area.
    Area,
    /// The length of a face's boundary, its holes' rims included. A seam, where a round face
    /// meets itself, is not part of it.
    Perimeter,
    /// The way a flat face faces: its outward normal.
    Normal,
    /// Flat faces parallel to the picked one, facing the same way or the opposite way.
    Parallel,
    /// Flat faces in the picked one's plane, facing either way.
    Plane,
    /// An edge's length.
    Length,
    /// A face's appearance, its own or its body's.
    Appearance,
}

/// Select every face that is like one face, or every edge that is like one edge (the picked one
/// included), by one attribute (#18103): its radius, area, perimeter, normal, plane, length or
/// appearance. The pick is `body` with a `face` or an `edge`; without them, the last selected face
/// or edge. Everything is measured on the exact faces and edges, never on the mesh; faces and edges
/// that don't have the attribute (a flat face has no radius) are left out, and a pick that doesn't
/// have it is refused. A mesh body is refused. More than 10,000 matches are refused. Not an undo
/// step.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(deny_unknown_fields)]
pub struct SelectSimilarParams {
    /// What the matches share with the pick. For faces: `radius`, `area`, `perimeter`, `normal`,
    /// `parallel`, `plane` or `appearance`. For edges: `radius` or `length`.
    pub by: SimilarBy,
    /// How far a match may be from the pick, at least 0: in mm for `radius`, `perimeter`, `plane`
    /// and `length` (default 0.01), in mm² for `area` (default 0.1), in degrees, at most 90, for
    /// `normal` and `parallel` (default 0.1). `appearance` takes none.
    #[serde(default)]
    #[schemars(range(min = 0.0))]
    pub tolerance: Option<f64>,
    /// The name of a body in the design. Given with `face` or `edge`; default: the body of the
    /// last selected face or edge.
    #[serde(default)]
    pub body: Option<String>,
    /// The index of a face of that body. Not with `edge`.
    #[serde(default)]
    pub face: Option<usize>,
    /// The index of an edge of that body. Not with `face`.
    #[serde(default)]
    pub edge: Option<usize>,
    /// Look on every shown solid and surface body, not only on the picked one's. Default: false.
    #[serde(default)]
    pub all_bodies: Option<bool>,
    /// Add the matches to the current selection instead of replacing it. Default: false.
    #[serde(default)]
    pub add: Option<bool>,
}

/// What `select.similar` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SelectSimilarResult {
    /// How many items are selected now.
    pub selected: usize,
    /// How many faces or edges are like the pick, the pick included.
    pub matched: usize,
    /// The pick's own radius, perimeter or length (mm) or area (mm²); absent for the other
    /// attributes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
