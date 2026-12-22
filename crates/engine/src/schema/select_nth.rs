//! Contract and result types for `select.every_nth` (`cmd/select_nth.rs`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::select::SelectItem;

/// Keep every nth item of a set of selected items and drop the rest (#18111): alternate faces of a
/// knob for knurling, every third bolt hole, every other edge of a rim.
///
/// The count starts at the first item (the one selected first), which is number 1. Faces or edges
/// of one body that form a closed ring, or an open row, are counted along it by the body's exact
/// topology, whatever order they were selected in: faces that share an edge are neighbours, and
/// edges that meet at a vertex, or else lie on one face (the upright edges of a prism). The count
/// runs towards the first item's neighbour that comes first in the selection. Anything else is
/// counted in the order it was selected.
///
/// At least two items; at most 10,000. The kept items become the selection, in the order counted.
/// Not an undo step.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(deny_unknown_fields)]
pub struct SelectNthParams {
    /// The items to choose from, first item first, as `select.set` takes them. Default: the
    /// current selection.
    #[serde(default)]
    pub items: Option<Vec<SelectItem>>,
    /// Keep one item in this many: 2 is every other one. 1 or more. Default: 2.
    #[serde(default)]
    #[schemars(range(min = 1))]
    pub step: Option<u64>,
    /// How many items further along than the first one the kept items start. Counted within one
    /// step, so with `step` 3, an offset of 3 is the same as 0. Default: 0.
    #[serde(default)]
    pub offset: Option<u64>,
    /// Count the other way round the ring, or back through the order. The first item stays
    /// number 1. Default: false.
    #[serde(default)]
    pub reverse: Option<bool>,
    /// Keep exactly these numbers instead of a regular step, for an irregular rhythm: `[1, 3, 4]`.
    /// The first item is 1. Not with `step` or `offset`. On an open row the items behind the
    /// first one follow after the row's end.
    #[serde(default)]
    pub positions: Option<Vec<u64>>,
}

/// What the items were counted along.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NthOrder {
    /// A closed ring of neighbouring faces or edges.
    Ring,
    /// An open row of neighbouring faces or edges.
    Row,
    /// The order the items were selected in.
    Selected,
}

/// What `select.every_nth` returns.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SelectNthResult {
    /// How many items are selected now.
    pub selected: usize,
    /// How many items they were chosen from.
    pub of: usize,
    /// What the items were counted along.
    pub order: NthOrder,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
