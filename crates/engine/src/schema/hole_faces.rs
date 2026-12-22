//! Contract and result types for `select.hole_faces` in `cmd/hole_faces.rs`.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::model_select::Range;

/// Which holes `select.hole_faces` selects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WhichHoles {
    /// The holes the faces are part of.
    #[default]
    Picked,
    /// Those, and every hole of the same bodies with the same diameters, step for step, whatever
    /// its depth.
    SameSize,
    /// Every round hole of the bodies.
    All,
}

/// Select every face of a round hole from any one of them (#18102), read from the body's exact
/// faces, not from its mesh. A hole is its walls, with any countersink or chamfer, the rounds of
/// its rim and floor, and its floor, drill point or ball end; a counterbore and the hole under it
/// are one hole. A wall a keyway interrupts is a hole while it goes more than half a turn round.
/// The face a hole opens on is not part of it. Through and blind holes, round recesses and the
/// bore of a tube are all holes; obround slots, tapers with no cylinder, holes that are not round
/// and modelled threads are not. `body` and `faces` name the faces; without them, the selected
/// faces. With `which: all`, the bodies are `body`, or those of everything selected. Refused, with
/// the selection as it was, when no hole is left to select, or on a mesh or surface body. Not an
/// undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(deny_unknown_fields)]
pub struct HoleFacesParams {
    /// The name of a solid body in the design. Default: the bodies of the selected faces.
    #[serde(default)]
    pub body: Option<String>,
    /// Face indices of that body; needs `body`. Default: the selected faces (those on `body`, when given).
    #[serde(default)]
    pub faces: Option<Vec<usize>>,
    /// `picked` (default): the holes the faces are part of. `same_size`: every hole of those bodies
    /// with the same diameters too. `all`: every round hole of the bodies, whatever the faces.
    #[serde(default)]
    pub which: Option<WhichHoles>,
    /// Only holes whose narrowest diameter is in this range, in mm. Both ends count as inside.
    #[serde(default)]
    pub diameter: Option<Range>,
    /// Only holes this deep, in mm: along the axis over every step and countersink, without a drill
    /// point. Both ends count as inside.
    #[serde(default)]
    pub depth: Option<Range>,
    /// Add the faces to the current selection instead of replacing it. Default: false.
    #[serde(default)]
    pub add: Option<bool>,
}

/// One hole `select.hole_faces` selected.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SelectedHole {
    /// Its body.
    pub body: String,
    /// The body's faces that make it, ascending.
    pub faces: Vec<usize>,
    /// The diameters of its bores in mm, narrowest first: one for a plain hole, two for a
    /// counterbored one.
    pub diameters: Vec<f64>,
    /// Its depth in mm, as the `depth` filter reads it.
    pub depth: f64,
}

/// What `select.hole_faces` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct HoleFacesResult {
    /// How many items are selected now.
    pub selected: usize,
    /// The holes, body by body.
    pub holes: Vec<SelectedHole>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
