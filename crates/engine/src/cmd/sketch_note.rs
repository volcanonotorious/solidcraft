//! Notes in a sketch (#8092): text pinned to a place on the sketch plane, for people to read. They
//! are saved in the sketch and undone like any other change to it, but they are no geometry: no
//! command here solves the sketch or evaluates the model again. Notes on the model are
//! `cmd/notes.rs`; words cut or raised as geometry are `sketch.text`.

use serde_json::Value;

use super::{CommandSpec, in_sketch, sketch_store};
use crate::params::{bad, opt_vec2, req_vec2, str_};
use crate::schema::sketch_note::{
    SketchNoteAddParams, SketchNoteDeleteParams, SketchNoteDeleted, SketchNoteId, SketchNoteItem, SketchNoteListParams, SketchNoteUpdateParams,
    SketchNotesList,
};
use crate::schema::{TypedContract, output_schema_for};
use crate::{Result, Session};

const ADD: TypedContract<SketchNoteAddParams> = TypedContract::new();
const UPDATE: TypedContract<SketchNoteUpdateParams> = TypedContract::new();
const DELETE: TypedContract<SketchNoteDeleteParams> = TypedContract::new();
const LIST: TypedContract<SketchNoteListParams> = TypedContract::new();

/// The `sketch` note of these commands: they take no snap, so the shared note does not fit.
macro_rules! note_sketch_doc {
    () => {
        "; sketch?: id or name (default: the sketch being edited; with it the command works with no sketch open)"
    };
}

pub static COMMANDS: &[CommandSpec] = &[
    CommandSpec::new("sketch.note.add", "Sketch Note", crate::checked!("sketch.note.add", add))
        .at("SKETCH", "CREATE")
        .icon("drawing_note")
        .enabled(in_sketch)
        .doc_only()
        .contract(&ADD)
        .output(output_schema_for::<SketchNoteId>)
        .params(concat!(
            "at: [x,y] the place in the sketch (mm); text: the note (may span lines). The note is shown while the sketch is edited; the solver, profiles and features ignore it",
            note_sketch_doc!(),
            " → note: id"
        )),
    CommandSpec::new("sketch.note.update", "Edit Sketch Note", crate::checked!("sketch.note.update", update))
        .icon("edit")
        .enabled(in_sketch)
        .doc_only()
        .contract(&UPDATE)
        .output(output_schema_for::<SketchNoteId>)
        .params(concat!("note: id; text?: the new text; at?: [x,y] (move it)", note_sketch_doc!(), " → note: id")),
    CommandSpec::new("sketch.note.delete", "Delete Sketch Note", crate::checked!("sketch.note.delete", delete))
        .icon("delete")
        .enabled(in_sketch)
        .doc_only()
        .contract(&DELETE)
        .output(output_schema_for::<SketchNoteDeleted>)
        .params(concat!("note: id", note_sketch_doc!(), " → deleted: id")),
    CommandSpec::new("sketch.note.list", "List Sketch Notes", crate::checked!("sketch.note.list", list))
        .icon("list")
        .enabled(in_sketch)
        .noundo()
        .read_only()
        .doc_only()
        .contract(&LIST)
        .output(output_schema_for::<SketchNotesList>)
        .params(concat!("notes: [{id, at: [x,y], text}], oldest first", note_sketch_doc!())),
];

fn reply(cmd: &str, reply: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(reply).map_err(|e| bad(cmd, e.to_string()))
}

/// The sketch a note command changes. An annotation plane's sketch holds only what its
/// dimensions measure: a note there is `note.add` with the plane.
fn target(s: &Session, p: &Value, cmd: &str) -> Result<u64> {
    let id = sketch_store::target(s, p, cmd)?;
    if sketch_store::is_annotation(s, id) {
        return Err(bad(cmd, "a note on an annotation plane is made with note.add and its `plane`"));
    }
    Ok(id)
}

fn note_id<'a>(p: &'a Value, cmd: &str) -> Result<&'a str> {
    str_(p, "note").ok_or_else(|| bad(cmd, "`note` must be the id of a note in the sketch"))
}

fn add(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "sketch.note.add";
    let at = req_vec2(cmd, p, "at")?;
    let text = str_(p, "text").ok_or_else(|| bad(cmd, "`text` is required"))?;
    let id = target(s, p, cmd)?;
    let note = sketch_store::update(s, id, |_, _, sk| Ok(sk.add_note(at, text)?))?;
    reply(cmd, SketchNoteId { note, param_warnings: Vec::new() })
}

fn update(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "sketch.note.update";
    let note = note_id(p, cmd)?;
    let at = opt_vec2(cmd, p, "at")?;
    let text = match p.get("text") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_str().ok_or_else(|| bad(cmd, "`text` must be text"))?),
    };
    if at.is_none() && text.is_none() {
        return Err(bad(cmd, "give at least one of `text` and `at`"));
    }
    let id = target(s, p, cmd)?;
    sketch_store::update(s, id, |_, _, sk| Ok(sk.update_note(note, at, text)?))?;
    reply(cmd, SketchNoteId { note: note.to_owned(), param_warnings: Vec::new() })
}

fn delete(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "sketch.note.delete";
    let note = note_id(p, cmd)?;
    let id = target(s, p, cmd)?;
    sketch_store::update(s, id, |_, _, sk| Ok(sk.remove_note(note)?))?;
    reply(cmd, SketchNoteDeleted { deleted: note.to_owned(), param_warnings: Vec::new() })
}

fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "sketch.note.list";
    let id = target(s, p, cmd)?;
    let notes = &sketch_store::read(&s.doc, id)?.notes;
    let notes = notes.iter().map(|n| SketchNoteItem { id: n.id.clone(), at: [n.at.x, n.at.y], text: n.text.clone() }).collect();
    reply(cmd, SketchNotesList { notes, param_warnings: Vec::new() })
}
