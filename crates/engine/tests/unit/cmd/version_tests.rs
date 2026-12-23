#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use crate::{Sel, Session};
use serde_json::{Value, json};
use solidcraft_geom::MeshGeom;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.execute(command, &params).unwrap_or_else(|e| panic!("{command}: {e}"))
}

fn refused(s: &mut Session, command: &str, params: Value) -> String {
    s.execute(command, &params).expect_err(command).to_string()
}

fn names(s: &Session) -> Vec<&str> {
    s.doc.design_versions.iter().map(|v| v.name.as_str()).collect()
}

fn bodies(s: &Session) -> Vec<String> {
    s.model.state().bodies.iter().map(|b| b.name.clone()).collect()
}

fn add_box(s: &mut Session, name: &str, length: f64) {
    run(s, "solid.box", json!({"length": length, "width": 10, "height": 10, "body_name": name}));
}

/// The size of a body along X, from the evaluated model.
fn length(s: &Session, body: &str) -> f64 {
    let state = s.model.state();
    let bounds = state.body(body).unwrap().mesh().bounds();
    bounds.max.x - bounds.min.x
}

/// #7733: a version is the whole design under a name; restoring it brings that design back, keeps
/// what it replaced as a version, and is one undo step.
#[test]
fn a_restored_version_brings_the_design_back_and_keeps_what_it_replaced() {
    let mut s = crate::session();
    run(&mut s, "parameters.add", json!({"name": "len", "expression": "20 mm"}));
    run(&mut s, "solid.box", json!({"length": "len", "width": 10, "height": 10, "body_name": "Base"}));
    let saved = run(&mut s, "version.save", json!({"name": " First ", "note": "before the lid"}));
    assert_eq!((saved["version"].as_str(), saved["count"].as_u64()), (Some("First"), Some(1)));

    run(&mut s, "parameters.change", json!({"name": "len", "expression": "50 mm"}));
    add_box(&mut s, "Lid", 5.0);
    run(&mut s, "browser.visibility", json!({"items": ["Base"], "visible": false}));
    assert!((length(&s, "Base") - 50.0).abs() < 1e-6);
    let (steps, highest) = (s.undo.len(), s.doc.next_id);

    s.selection = vec![Sel::Body { name: "Lid".into() }];
    let done = run(&mut s, "version.restore", json!({"version": "First"}));
    assert_eq!((done["changed"].as_bool(), done["kept"].as_str()), (Some(true), Some("Before restoring First")));
    assert_eq!(bodies(&s), ["Base"]);
    assert!((length(&s, "Base") - 20.0).abs() < 1e-6, "the parameter and the model are the version's");
    assert!(!s.visibility.hidden_bodies.contains(&"Base".to_string()), "what was hidden since is shown again");
    assert!(s.selection.is_empty());
    assert_eq!(names(&s), ["First", "Before restoring First"]);
    assert_eq!(s.undo.len(), steps + 1, "one undo step");
    assert!(s.doc.next_id >= highest, "ids given out since are not given again");

    // Undo takes the restore back; the versions stay, and redo restores again.
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(bodies(&s), ["Base", "Lid"]);
    assert!((length(&s, "Base") - 50.0).abs() < 1e-6 && s.visibility.hidden_bodies.contains(&"Base".to_string()));
    assert_eq!(names(&s), ["First", "Before restoring First"]);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(bodies(&s), ["Base"]);

    // Back to the design as it was: the state left is First, so nothing new is kept.
    let done = run(&mut s, "version.restore", json!({"version": "Before restoring First"}));
    assert_eq!((done["changed"].as_bool(), done.get("kept")), (Some(true), None), "{done}");
    assert_eq!(bodies(&s), ["Base", "Lid"]);
    // And restoring what the design already is does nothing at all.
    let steps = s.undo.len();
    let done = run(&mut s, "version.restore", json!({"version": "Before restoring First"}));
    assert_eq!(done["changed"], false);
    assert_eq!((s.undo.len(), names(&s).len()), (steps, 2));
}

#[test]
fn undoing_edits_never_takes_a_version_with_it() {
    let mut s = crate::session();
    add_box(&mut s, "A", 10.0);
    add_box(&mut s, "B", 20.0);
    let steps = s.undo.len();
    let evaluations = s.evaluations();
    run(&mut s, "version.save", json!({}));
    run(&mut s, "version.save", json!({}));
    assert_eq!(names(&s), ["Version 1", "Version 2"]);
    assert_eq!((s.undo.len(), s.evaluations()), (steps, evaluations), "no undo step, and nothing evaluated again");
    assert!(s.is_dirty(), "the versions are not in the file yet");
    // Back past the moment they were made, then another way on: they are still there.
    run(&mut s, "edit.undo", json!({}));
    run(&mut s, "edit.undo", json!({}));
    assert!(bodies(&s).is_empty());
    add_box(&mut s, "C", 5.0);
    assert_eq!(names(&s), ["Version 1", "Version 2"]);
    run(&mut s, "version.restore", json!({"version": "Version 1", "keep_current": false}));
    assert_eq!((bodies(&s), names(&s).len()), (vec!["A".to_string(), "B".to_string()], 2));
    // One deleted stays deleted, in a checkpoint of the design from before too.
    let checkpoint = run(&mut s, "edit.checkpoint", json!({}))["checkpoint"].clone();
    run(&mut s, "version.delete", json!({"version": "Version 2"}));
    add_box(&mut s, "D", 5.0);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), ["Version 1"]);
    run(&mut s, "edit.restore_checkpoint", json!({"checkpoint": checkpoint}));
    assert_eq!(names(&s), ["Version 1"]);
}

#[test]
fn versions_are_named_listed_renamed_and_deleted() {
    let mut s = crate::session();
    add_box(&mut s, "A", 10.0);
    assert!(refused(&mut s, "version.delete", json!({"version": "X"})).contains("no named versions"));
    run(&mut s, "version.save", json!({"name": "One", "note": " first try "}));
    assert!(refused(&mut s, "version.save", json!({"name": "One"})).contains("another version"));
    assert!(refused(&mut s, "version.save", json!({"name": "x".repeat(129)})).contains("128"));
    assert!(refused(&mut s, "version.save", json!({"note": "x".repeat(4001)})).contains("4000"));
    run(&mut s, "version.save", json!({"name": "Two"}));
    let list = run(&mut s, "version.list", json!({}));
    assert_eq!((list["versions"][0]["name"].as_str(), list["versions"][0]["note"].as_str()), (Some("One"), Some("first try")));
    assert!(list["versions"][0]["made"].as_str().unwrap().ends_with('Z') && list["versions"][1].get("note").is_none());
    assert!(list["bytes"].as_u64().unwrap() > 0);

    assert!(refused(&mut s, "version.rename", json!({"version": "One", "name": "Two"})).contains("another version"));
    assert!(refused(&mut s, "version.rename", json!({"version": "One"})).contains("give a new"));
    assert!(refused(&mut s, "version.rename", json!({"version": "None", "name": "x"})).contains("no version `None`"));
    run(&mut s, "version.rename", json!({"version": "One", "name": "Uno", "note": ""}));
    assert_eq!((names(&s), s.doc.design_versions[0].note.as_str()), (vec!["Uno", "Two"], ""));
    assert_eq!(run(&mut s, "version.delete", json!({"version": "Uno"}))["deleted"], "Uno");
    assert_eq!(names(&s), ["Two"]);
}

#[test]
fn versions_are_saved_with_the_design_and_restored_after_it_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("part.sc").to_string_lossy().into_owned();
    let mut s = crate::session();
    add_box(&mut s, "A", 10.0);
    run(&mut s, "version.save", json!({"name": "One"}));
    add_box(&mut s, "B", 20.0);
    run(&mut s, "file.save", json!({"path": path}));
    assert!(!s.is_dirty());

    let mut s = crate::session();
    run(&mut s, "doc.open", json!({"path": path}));
    assert_eq!((bodies(&s).len(), names(&s)), (2, vec!["One"]));
    let name = s.doc.name.clone();
    run(&mut s, "version.restore", json!({"version": "One"}));
    assert_eq!((bodies(&s), s.doc.name.as_str(), s.path.as_deref()), (vec!["A".to_string()], name.as_str(), Some(path.as_str())));
    assert!(s.is_dirty());
    run(&mut s, "file.save", json!({}));

    // A version opened as a design of its own has no file and no versions.
    let copy = crate::version_copy(&s.doc, s.path.as_deref(), "Before restoring One").unwrap();
    assert!(copy.name.ends_with("(Before restoring One)") && copy.design_versions.is_empty());
    let copy = Session::opened_at(copy, None, None);
    assert_eq!((bodies(&copy).len(), copy.is_dirty()), (2, false));
}

#[test]
fn a_restore_brings_back_drawings_and_undo_puts_them_back_as_they_were() {
    let mut s = crate::session();
    add_box(&mut s, "A", 10.0);
    let drawing = run(&mut s, "drawing.create", json!({"name": "Sheet A"}))["id"].clone();
    run(&mut s, "version.save", json!({"name": "One"}));
    run(&mut s, "drawing.set", json!({"name": "Changed"}));
    run(&mut s, "drawing.close", json!({}));
    let sheets = |s: &Session| s.doc.drawings.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
    run(&mut s, "version.restore", json!({"version": "One"}));
    assert_eq!(sheets(&s), ["Sheet A"]);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(sheets(&s), ["Changed"]);
    run(&mut s, "edit.redo", json!({}));
    assert_eq!(sheets(&s), ["Sheet A"]);
    // With the drawing open a restore waits: it would replace the sheet being looked at.
    run(&mut s, "drawing.open", json!({"drawing": drawing}));
    assert!(refused(&mut s, "version.restore", json!({"version": "Before restoring One"})).contains("close the drawing"));
    // The drawing's own history begins again at the restore.
    assert!(refused(&mut s, "edit.undo", json!({})).contains("nothing to undo in this drawing"));
}

#[test]
fn a_design_half_way_through_an_edit_is_no_version() {
    let mut s = crate::session();
    add_box(&mut s, "A", 10.0);
    run(&mut s, "version.save", json!({"name": "One"}));
    run(&mut s, "sketch.create", json!({"plane": "XY"}));
    for (command, params) in [("version.save", json!({})), ("version.restore", json!({"version": "One"}))] {
        assert!(refused(&mut s, command, params).contains("sketch"), "{command}");
    }
    // One renamed or deleted meanwhile stays so when the sketch is cancelled.
    run(&mut s, "version.rename", json!({"version": "One", "name": "Uno"}));
    run(&mut s, "sketch.cancel", json!({}));
    assert_eq!(names(&s), ["Uno"]);
}
