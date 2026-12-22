//! Contracts and result type for `select.grow` and `select.shrink`, `cmd/select_grow.rs` (#18106).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most steps one call takes.
pub(crate) const MAX_STEPS: u32 = 1000;

/// Add the neighbours of the selected faces and edges to the selection, a step at a time: the
/// faces that share an edge with a selected face, whether they meet it smoothly or at a corner,
/// and the edges that share a vertex with a selected edge. Neighbours are read from the body's
/// exact topology. Each kind grows on its own, inside its body; other selected items stay. Growing
/// stops when nothing is left to add, and a call that can add nothing is refused, as are a mesh
/// body, a selection with no face or edge, and more than 10,000 items. Not an undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(deny_unknown_fields)]
pub struct GrowParams {
    /// How many steps to grow, 1 to 1000. Default: 1.
    #[serde(default)]
    #[schemars(range(min = 1, max = 1000))]
    pub steps: Option<u32>,
}

/// Take the outer ring off the selected faces and edges, a step at a time: the selected faces
/// that share an edge with a face that isn't selected, and the selected edges that share a vertex
/// with an edge that isn't. Each kind shrinks on its own, inside its body; other selected items
/// stay. Shrinking stops before no face or edge is left selected, and a call that can make no
/// step is refused with the selection as it was: one face alone, or every face of a closed body,
/// which has no outer ring. A mesh body and a selection with no face or edge are refused too. Not
/// an undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(deny_unknown_fields)]
pub struct ShrinkParams {
    /// How many steps to shrink, 1 to 1000. Default: 1.
    #[serde(default)]
    #[schemars(range(min = 1, max = 1000))]
    pub steps: Option<u32>,
}

/// What `select.grow` and `select.shrink` return.
#[derive(Debug, Serialize, JsonSchema)]
pub struct GrowResult {
    /// How many items are selected now.
    pub selected: usize,
    /// How many steps were made: fewer than asked for when the selection could go no further.
    pub steps: u32,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
