//! Notes in the sketch being edited (#8092): the Sketch Note tool pins one where the plane is
//! clicked and takes its text in a box there; a double-click on a note edits its text; a note is
//! picked, dragged and deleted in the view. The text box is the model notes' (`model_notes`). The
//! work is the note commands (`sketch.note.add`, `.update`, `.delete`), each one undo step. The
//! notes are drawn only while their sketch is edited.

use cad_values::Vec2;
use egui::{Pos2, Rect};
use serde_json::{Value, json};
use solidcraft_engine::geom::prelude::*;
use solidcraft_engine::sketch::SketchNote;

use crate::SolveApp;
use crate::dialogs::{Dialog, Kind};
use crate::model_notes::Draft;
use crate::viewport::Proj;

/// The command the tool runs, and the id its ribbon button and the command search start.
pub(crate) const ADD: &str = "sketch.note.add";

/// Where the note being written or edited is, in a sketch ([`Draft::sketch`]).
#[derive(Clone, Debug, PartialEq)]
pub struct InSketch {
    pub sketch: u64,
    /// The place it is pinned to (sketch coordinates, mm).
    pub at: Vec2,
    /// The note whose text is edited; `None` while a new one is written.
    pub note: Option<String>,
}

/// A note of one open design's sketch: ids repeat from one sketch, and one design, to the next.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picked {
    session: u64,
    sketch: u64,
    pub(crate) note: String,
}

/// A note following the pointer; the design changes once, when it is let go.
#[derive(Clone, Debug)]
struct Drag {
    picked: Picked,
    /// From the pointer's place on the plane to the note's.
    grab: Vec2,
    /// Where the note is now; `None` until the pointer moves it.
    at: Option<Vec2>,
}

/// The sketch notes in the view between frames.
#[derive(Default)]
pub(crate) struct State {
    pub(crate) selected: Option<Picked>,
    hovered: Option<String>,
    drag: Option<Drag>,
    /// (tile, note, callout box), screen space.
    drawn: Vec<(Rect, String, Rect)>,
}

fn picked(app: &SolveApp, note: &str) -> Option<Picked> {
    Some(Picked { session: app.session.uid, sketch: crate::sketch_view::active_sketch(app)?, note: note.to_owned() })
}

/// The note `picked` names, while its sketch is the one being edited.
fn find<'a>(app: &'a SolveApp, picked: &Picked) -> Option<&'a SketchNote> {
    if picked.session != app.session.uid || app.session.active_sketch != Some(picked.sketch) {
        return None;
    }
    app.session.doc.sketch(picked.sketch).ok()?.note(&picked.note)
}

/// The text box for a note at `at`, with `text` in it.
fn open(app: &mut SolveApp, at: Vec2, note: Option<String>, text: String) {
    let Some(sketch) = crate::sketch_view::active_sketch(app) else { return };
    let Some(plane) = crate::open_meshing::session_world(&app.session).sketch(sketch).map(|ss| ss.plane) else { return };
    let w = plane.to_world(at);
    let draft = Draft { anchor: Some([w.x, w.y, w.z]), text, sketch: Some(InSketch { sketch, at, note }), ..Default::default() };
    app.dialog = Some(Dialog::new(Kind::Note(draft), Vec::new()));
    app.tool = None;
}

/// The Sketch Note tool's click: the text box opens at `at` (sketch coordinates).
pub(crate) fn place(app: &mut SolveApp, at: Vec2) {
    open(app, at, None, String::new());
}

/// Edit a note's text in place (a double-click on it, or Edit Note).
pub(crate) fn edit(app: &mut SolveApp, note: &str) {
    let Some(picked) = picked(app, note) else { return };
    let Some((at, text)) = find(app, &picked).map(|n| (n.at, n.text.clone())) else { return };
    select(app, note);
    open(app, at, Some(picked.note), text);
}

/// Is a note of a sketch being written or edited?
pub(crate) fn writing(app: &SolveApp) -> bool {
    matches!(app.dialog.as_ref().map(|d| &d.kind), Some(Kind::Note(k)) if k.sketch.is_some())
}

/// The commands OK runs for `text`. A new note is shown even when the sketch's notes were hidden.
pub(crate) fn commands(app: &SolveApp, k: &InSketch, text: &str) -> Vec<(String, Value)> {
    if let Some(note) = &k.note {
        return vec![("sketch.note.update".into(), json!({"sketch": k.sketch, "note": note, "text": text}))];
    }
    let add = (ADD.to_owned(), json!({"sketch": k.sketch, "at": [k.at.x, k.at.y], "text": text}));
    if app.session.doc.sketch(k.sketch).is_ok_and(|sk| sk.view.hide_notes) {
        return vec![add, ("sketch.options".into(), json!({"sketch": k.sketch, "show_notes": true}))];
    }
    vec![add]
}

/// The note whose callout is drawn at `p` (screen), the top one where callouts overlap.
pub(crate) fn callout_at(app: &SolveApp, p: Pos2) -> Option<String> {
    crate::sketch_view::active_sketch(app)?;
    app.viewport.sketch_notes.drawn.iter().rev().find(|(tile, _, rect)| tile.contains(p) && rect.contains(p)).map(|(_, id, _)| id.clone())
}

/// Select the note `note`: it is picked on its own, as a dimension is.
pub(crate) fn select(app: &mut SolveApp, note: &str) {
    if !app.session.selection.is_empty() {
        let _ = app.run("select.clear", json!({}));
    }
    app.viewport.sketch_notes.selected = picked(app, note);
}

/// A click in the view with no tool running: on a callout it selects that note, and a double-click
/// edits its text. A click elsewhere lets the selected note go. True when it was on a callout.
pub(crate) fn click(app: &mut SolveApp, p: Pos2, double: bool) -> bool {
    let Some(note) = callout_at(app, p) else {
        app.viewport.sketch_notes.selected = None;
        return false;
    };
    if double {
        edit(app, &note)
    } else {
        select(app, &note)
    }
    true
}

/// Whether a note is selected for Delete to take.
pub(crate) fn any_selected(app: &SolveApp) -> bool {
    app.viewport.sketch_notes.selected.as_ref().is_some_and(|p| find(app, p).is_some())
}

/// Delete with a note selected: the note goes, one undo step.
pub(crate) fn delete_selected(app: &mut SolveApp) -> bool {
    if !any_selected(app) {
        return false;
    }
    // While its text is typed, Delete belongs to the text: the note itself stays.
    if writing(app) {
        return true;
    }
    let Some(p) = app.viewport.sketch_notes.selected.take() else { return false };
    if let Err(why) = app.run("sketch.note.delete", json!({"sketch": p.sketch, "note": p.note})) {
        app.set_status(why, true);
    }
    true
}

/// Delete a note (its right-click menu).
pub(crate) fn delete(app: &mut SolveApp, note: &str) {
    select(app, note);
    delete_selected(app);
}

/// A drag starting on a callout at `press`, over `on_plane` of the sketch (true: the note took it).
pub(crate) fn drag_start(app: &mut SolveApp, press: Pos2, on_plane: Option<Vec2>) -> bool {
    let Some(picked) = callout_at(app, press).and_then(|note| picked(app, &note)) else { return false };
    let (Some(from), Some(at)) = (on_plane, find(app, &picked).map(|n| n.at)) else { return false };
    select(app, &picked.note);
    app.viewport.sketch_notes.drag = Some(Drag { picked, grab: at - from, at: None });
    true
}

/// Is a note being dragged?
pub(crate) fn dragging(app: &SolveApp) -> bool {
    app.viewport.sketch_notes.drag.is_some()
}

/// The dragged note follows the pointer to `to` (sketch coordinates).
pub(crate) fn drag_to(app: &mut SolveApp, to: Vec2) {
    if let Some(d) = &mut app.viewport.sketch_notes.drag {
        d.at = Some(to + d.grab).filter(|at| at.is_finite());
    }
}

/// The drag is over: the note stays where it was let go, one undo step.
pub(crate) fn drag_end(app: &mut SolveApp) {
    let Some(Drag { picked, at: Some(at), .. }) = app.viewport.sketch_notes.drag.take() else { return };
    if find(app, &picked).is_some_and(|n| n.at != at)
        && let Err(why) = app.run("sketch.note.update", json!({"sketch": picked.sketch, "note": picked.note, "at": [at.x, at.y]}))
    {
        app.set_status(why, true);
    }
}

/// A note as it is drawn this frame.
struct Drawn {
    id: String,
    anchor: Pos2,
    callout: crate::viewport::Callout,
}

fn drawn(app: &SolveApp, painter: &egui::Painter, proj: &Proj) -> Vec<Drawn> {
    let Some(sketch) = crate::sketch_view::active_sketch(app) else { return Vec::new() };
    let Ok(sk) = app.session.doc.sketch(sketch) else { return Vec::new() };
    if sk.notes.is_empty() || sk.view.hide_notes {
        return Vec::new();
    }
    let Some(plane) = crate::open_meshing::shown_world(app).sketch(sketch).map(|ss| ss.plane) else { return Vec::new() };
    // The note whose text is edited: its box stands where its callout was.
    let edited = match app.dialog.as_ref().map(|d| &d.kind) {
        Some(Kind::Note(Draft { sketch: Some(k), .. })) if k.sketch == sketch => k.note.as_deref(),
        _ => None,
    };
    let dragged = app.viewport.sketch_notes.drag.as_ref().filter(|d| d.picked.sketch == sketch);
    sk.notes
        .iter()
        .filter(|n| Some(n.id.as_str()) != edited)
        .filter_map(|n| {
            let at = dragged.filter(|d| d.picked.note == n.id).and_then(|d| d.at).unwrap_or(n.at);
            let anchor = Some(plane.to_world(at)).filter(|w| w.is_finite()).and_then(|w| proj.to_screen(w))?;
            Some(Drawn { id: n.id.clone(), anchor, callout: crate::viewport::Callout::new(painter, anchor, &n.text) })
        })
        .collect()
}

/// Each frame: draw the callouts and keep the selection in step with the design.
pub(crate) fn show(app: &mut SolveApp, painter: &egui::Painter, proj: &Proj, pointer: Option<Pos2>) {
    let notes = drawn(app, painter, proj);
    // This tile's callouts replace its own; the other tiles keep theirs, as for model notes.
    let tile = painter.clip_rect();
    app.viewport.sketch_notes.drawn.retain(|(other, ..)| !other.intersects(tile));
    app.viewport.sketch_notes.drawn.extend(notes.iter().map(|n| (tile, n.id.clone(), n.callout.rect.intersect(tile))));
    app.viewport.sketch_notes.hovered = pointer.filter(|_| app.tool.is_none() && app.dialog.is_none()).and_then(|p| callout_at(app, p));
    // Something else picked, the note gone (undo, a script), its sketch finished, or Esc: it is
    // let go, and so is a drag of it, which leaves it where it was.
    let escape = app.dialog.is_none() && painter.ctx().input(|i| i.key_pressed(egui::Key::Escape));
    let state = &app.viewport.sketch_notes;
    if escape || !app.session.selection.is_empty() || state.selected.as_ref().is_some_and(|p| find(app, p).is_none()) {
        app.viewport.sketch_notes.selected = None;
    }
    let state = &app.viewport.sketch_notes;
    if escape || state.drag.as_ref().is_some_and(|d| find(app, &d.picked).is_none()) {
        app.viewport.sketch_notes.drag = None;
    }
    let state = &app.viewport.sketch_notes;
    for n in &notes {
        crate::scenario::publish_target(&format!("sketch_note:{}", n.id), n.callout.rect);
        let selected = state.selected.as_ref().is_some_and(|p| p.note == n.id);
        n.callout.paint(painter, n.anchor, selected, state.hovered.as_ref() == Some(&n.id));
    }
}
