//! Typed contracts for the sketch note commands (`cmd/sketch_note.rs`, #8092).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::sketch_ends::SketchTarget;
use super::types::Point2;

/// Pin a note to a place in a sketch: text to read, ignored by the solver, profiles and features.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct SketchNoteAddParams {
    /// The sketch. Default: the one being edited.
    #[serde(default)]
    pub sketch: Option<SketchTarget>,
    /// The place the note is pinned to: `[x, y]` in sketch coordinates (mm).
    pub at: Point2,
    /// The note's text (may span lines).
    pub text: String,
}

/// Move a sketch's note, change its text, or both.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct SketchNoteUpdateParams {
    /// The sketch. Default: the one being edited.
    #[serde(default)]
    pub sketch: Option<SketchTarget>,
    /// The note's id.
    pub note: String,
    /// The new place: `[x, y]` in sketch coordinates (mm).
    #[serde(default)]
    pub at: Option<Point2>,
    /// The new text (may span lines).
    #[serde(default)]
    pub text: Option<String>,
}

/// Delete a sketch's note.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct SketchNoteDeleteParams {
    /// The sketch. Default: the one being edited.
    #[serde(default)]
    pub sketch: Option<SketchTarget>,
    /// The note's id.
    pub note: String,
}

/// List a sketch's notes.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(deny_unknown_fields)]
pub struct SketchNoteListParams {
    /// The sketch. Default: the one being edited.
    #[serde(default)]
    pub sketch: Option<SketchTarget>,
}

/// The result of `sketch.note.add` and `sketch.note.update`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchNoteId {
    /// The note's id, unique in its sketch.
    pub note: String,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// The result of `sketch.note.delete`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchNoteDeleted {
    /// The id of the note removed.
    pub deleted: String,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}

/// One note as `sketch.note.list` returns it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchNoteItem {
    pub id: String,
    /// The place it is pinned to: `[x, y]` in sketch coordinates (mm).
    pub at: [f64; 2],
    pub text: String,
}

/// The result of `sketch.note.list`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SketchNotesList {
    /// The notes, oldest first.
    pub notes: Vec<SketchNoteItem>,
    /// In the warn parameter-check mode: what the call's parameters got wrong.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub param_warnings: Vec<String>,
}
