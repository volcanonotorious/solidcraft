//! Named versions in the window (#7733).
use serde_json::json;

use crate::context_menu::{self, Target};
use crate::scenario::{Harness, handle_at};
use crate::test_support::click;

fn harness() -> Harness {
    let mut h = Harness::new();
    h.app.home.open = false;
    h.app.run("solid.box", json!({"length": 10, "width": 10, "height": 10, "body_name": "Base"})).unwrap();
    h.settle();
    h
}

fn names(h: &Harness) -> Vec<&str> {
    h.app.session.doc.design_versions.iter().map(|v| v.name.as_str()).collect()
}

/// Pick `id` on the menu of the version `name`, and draw what comes of it.
fn pick(h: &mut Harness, name: &str, id: &str) {
    pick_only(h, name, id);
    h.frames(3);
}

fn pick_only(h: &mut Harness, name: &str, id: &str) {
    let menu = context_menu::items(&h.app, &Target::DesignVersion { name: name.into() });
    let item = menu.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("{id} is offered"));
    context_menu::run_item(&mut h.app, item, egui::Pos2::ZERO);
}

#[test]
fn a_version_is_saved_from_the_ribbon_and_restored_from_the_browser() {
    let mut h = harness();
    assert!(handle_at("row:Versions").is_none(), "no folder while the design has none");
    h.app.start("version.save");
    h.frames(3);
    // The dialog offers a name and has the keyboard in it.
    h.step(&json!({"key": "A", "cmd": true})).unwrap();
    h.step(&json!({"text": "Before the lid"})).unwrap();
    click(&mut h, "dialog:Save Version");
    h.settle();
    assert_eq!(names(&h), ["Before the lid"]);
    assert!(handle_at("row:Versions").is_some() && handle_at("row:Before the lid").is_some());

    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [20, 0, 0], "body_name": "Lid"})).unwrap();
    h.settle();
    pick(&mut h, "Before the lid", "ui.versionRestore");
    h.settle();
    assert_eq!(h.app.session.model.state().bodies.len(), 1);
    assert_eq!(names(&h), ["Before the lid", "Before restoring Before the lid"]);
    assert!(h.app.status.as_ref().is_some_and(|s| s.0.contains("Before restoring Before the lid")), "{:?}", h.app.status);
    h.app.start("edit.undo");
    h.settle();
    assert_eq!(h.app.session.model.state().bodies.len(), 2);
}

/// A restore of a design that takes a while computes beside the window, and says how it went once
/// it is in.
#[test]
fn a_restore_that_takes_a_while_computes_beside_the_window() {
    let mut h = harness();
    h.app.run("version.save", json!({"name": "One"})).unwrap();
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [20, 0, 0], "body_name": "Lid"})).unwrap();
    h.app.apply_off_thread = Some(std::time::Duration::ZERO);
    pick_only(&mut h, "One", "ui.versionRestore");
    assert!(h.app.deferred.is_some() && h.app.session.model.state().bodies.len() == 2);
    for _ in 0..500 {
        if h.app.deferred.is_none() {
            break;
        }
        h.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!((h.app.session.model.state().bodies.len(), names(&h)), (1, vec!["One", "Before restoring One"]));
    assert!(h.app.status.as_ref().is_some_and(|s| s.0.contains("Before restoring One")), "{:?}", h.app.status);
}

#[test]
fn deleting_a_version_asks_first_and_editing_one_changes_its_name() {
    let mut h = harness();
    h.app.run("version.save", json!({"name": "One"})).unwrap();
    pick(&mut h, "One", "ui.versionDelete");
    click(&mut h, "dialog:Cancel");
    h.frames(3);
    assert_eq!(names(&h), ["One"]);
    pick(&mut h, "One", "ui.versionEdit");
    h.step(&json!({"key": "A", "cmd": true})).unwrap();
    h.step(&json!({"text": "Uno"})).unwrap();
    click(&mut h, "dialog:Save");
    h.frames(3);
    assert_eq!(names(&h), ["Uno"]);
    pick(&mut h, "Uno", "ui.versionDelete");
    click(&mut h, "dialog:Delete");
    h.settle();
    assert!(names(&h).is_empty() && handle_at("row:Versions").is_none());
}

#[test]
fn a_version_opens_in_a_tab_of_its_own_and_leaves_the_design_as_it_is() {
    let mut h = harness();
    h.app.run("version.save", json!({"name": "One"})).unwrap();
    h.app.run("solid.box", json!({"length": 5, "width": 5, "height": 5, "corner": [20, 0, 0], "body_name": "Lid"})).unwrap();
    h.settle();
    pick(&mut h, "One", "ui.versionOpen");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while h.app.design_versions.opening.is_some() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.frame();
    }
    h.settle();
    assert_eq!(h.app.docs.count(), 2, "{:?}", h.app.status);
    assert!(h.app.session.doc.name.ends_with("(One)"), "{}", h.app.session.doc.name);
    assert_eq!(h.app.session.model.state().bodies.len(), 1);
    assert!(h.app.session.doc.design_versions.is_empty() && !h.app.session.is_dirty());
    crate::documents::switch(&mut h.app, 0);
    h.settle();
    assert_eq!((h.app.session.model.state().bodies.len(), names(&h)), (2, vec!["One"]));
}
