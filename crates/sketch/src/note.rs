//! Notes in a sketch: text pinned to a place on the sketch plane, to say where a dimension comes
//! from or why the sketch is drawn the way it is (#8092). A note is only read and shown. It is no
//! geometry: the solver, profiles, projections and features never see it.

use serde::{Deserialize, Serialize};

use crate::model::{Result, Sketch, SketchError, Vec2, in_range};

/// Longest text a note may hold (characters).
pub const MAX_NOTE_CHARS: usize = 4000;
/// The most notes one sketch may be given.
pub const MAX_NOTES: usize = 1000;
/// What a note's id starts with (`note1`, `note2`…).
pub(crate) const ID_PREFIX: &str = "note";

/// A note of a sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SketchNote {
    pub id: String,
    /// The place it is pinned to (sketch coordinates, mm).
    pub at: Vec2,
    /// Its text (may span lines).
    pub text: String,
}

/// True when `text` can be a note's: not blank, and within [`MAX_NOTE_CHARS`].
pub fn note_text_is_valid(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= MAX_NOTE_CHARS
}

fn checked_text(text: &str) -> Result<()> {
    if note_text_is_valid(text) {
        return Ok(());
    }
    Err(SketchError::Invalid(format!("a note's text must not be empty and must be at most {MAX_NOTE_CHARS} characters")))
}

fn checked_place(at: Vec2) -> Result<()> {
    if in_range(at) { Ok(()) } else { Err(SketchError::Invalid("a note's place is out of range".into())) }
}

impl Sketch {
    /// The note `id`.
    pub fn note(&self, id: &str) -> Option<&SketchNote> {
        self.notes.iter().find(|n| n.id == id)
    }

    /// Pin a new note at `at`. Returns its id.
    pub fn add_note(&mut self, at: Vec2, text: &str) -> Result<String> {
        checked_place(at)?;
        checked_text(text)?;
        if self.notes.len() >= MAX_NOTES {
            return Err(SketchError::Invalid(format!("a sketch holds at most {MAX_NOTES} notes")));
        }
        let id = self.fresh(ID_PREFIX)?;
        self.notes.push(SketchNote { id: id.clone(), at, text: text.to_owned() });
        Ok(id)
    }

    /// Move the note `id`, change its text, or both; what is `None` stays.
    pub fn update_note(&mut self, id: &str, at: Option<Vec2>, text: Option<&str>) -> Result<()> {
        at.map_or(Ok(()), checked_place)?;
        text.map_or(Ok(()), checked_text)?;
        let note = self.notes.iter_mut().find(|n| n.id == id).ok_or_else(|| SketchError::Unknown(id.to_owned()))?;
        if let Some(at) = at {
            note.at = at;
        }
        if let Some(text) = text {
            text.clone_into(&mut note.text);
        }
        Ok(())
    }

    /// Remove the note `id`.
    pub fn remove_note(&mut self, id: &str) -> Result<()> {
        let i = self.notes.iter().position(|n| n.id == id).ok_or_else(|| SketchError::Unknown(id.to_owned()))?;
        self.notes.remove(i);
        Ok(())
    }
}
