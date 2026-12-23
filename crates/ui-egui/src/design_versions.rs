//! Named versions in the window (#7733): the Browser's Versions folder with each version's menu,
//! the dialog that names one, the question before one is deleted, and a version opened in a tab of
//! its own. What a version is and does is the engine's (`version.*`).

use std::sync::mpsc::{Receiver, TryRecvError};

use serde_json::{Value, json};
use solidcraft_engine::Session;

use crate::browser::{Actions, Spec, is_open, node_row, toggle};
use crate::context_menu::Target;
use crate::ui_kit::browser::Rows;
use crate::ui_kit::{self, Item, Row, TreeAction};
use crate::{SolveApp, tr};

/// The folder's key among the Browser's folded and unfolded rows.
const FOLDER: &str = "designversions";

#[derive(Default)]
pub(crate) struct State {
    /// The dialog shown.
    ask: Option<Ask>,
    /// A version being opened: read and evaluated on a thread of its own.
    opening: Option<Receiver<Result<Session, String>>>,
    /// The restore that is computing beside the window (its [`crate::operations::serial`]).
    restoring: Option<u64>,
}

/// What a dialog asks, in the design it was opened for ([`Session::uid`]).
struct Ask {
    session: u64,
    what: What,
    /// The first frame puts the keyboard in the name.
    focused: bool,
}

enum What {
    /// The name and note of a new version (`version` none) or of one there is.
    Details {
        version: Option<String>,
        name: String,
        note: String,
    },
    Delete {
        version: String,
    },
}

/// The Versions folder: a row per version, newest first, with a button that restores it. Drawn
/// only while the design has one, so designs without any look as they did.
pub(crate) fn rows(app: &mut SolveApp, rows: &mut Rows<'_>, depth: usize, acts: &mut Actions) {
    if app.session.doc.design_versions.is_empty() {
        return;
    }
    let open = is_open(app, FOLDER, true);
    let r = node_row(
        rows,
        Spec { key: FOLDER, ..Default::default() },
        Row { depth, fold: Some(open), icon: "folder", label: tr!("ui.versions"), ..Default::default() },
    );
    if r.fold || r.clicked {
        toggle(app, FOLDER, true);
    }
    if !open {
        return;
    }
    let versions = app.session.doc.design_versions.clone();
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    for (i, version) in versions.iter().enumerate().rev() {
        let key = format!("designversion:{i}");
        let restore = format!("{key}:restore");
        let actions = [TreeAction { icon: "restore", hover_only: true, label: tr!("ui.version_restore"), reason: None, target: &restore }];
        let mut tip = version.note.clone();
        if version.made > 0 {
            if !tip.is_empty() {
                tip.push('\n');
            }
            tip.push_str(&format!("{} · {}", crate::recovery_ui::ago_between(now, version.made), made(version.made)));
        }
        let r = node_row(
            rows,
            Spec { key: &key, ..Default::default() },
            Row {
                depth: depth + 1,
                icon: "checkpoint",
                label: &version.name,
                name: true,
                tip: (!tip.is_empty()).then_some(tip.as_str()),
                actions: &actions,
                ..Default::default()
            },
        );
        if r.actions.contains(&restore) {
            self::restore(app, &version.name);
        } else if r.double {
            open_copy(app, &version.name);
        }
        if let Some(at) = r.secondary {
            acts.menu = Some((at, Target::DesignVersion { name: version.name.clone() }));
        }
    }
}

/// When a version was made, to the minute, as the crash reports write a time.
fn made(secs: u64) -> String {
    let time = solidcraft_engine::crash::utc(secs).replace('T', " ");
    format!("{} UTC", time.get(..16).unwrap_or(&time))
}

/// The menu of a version.
pub(crate) fn items(app: &SolveApp, name: &str) -> Vec<Item> {
    let restorable = solidcraft_engine::find_command("version.restore").is_some_and(|spec| spec.allowed(&app.session).is_ok());
    let of = || json!({ "version": name });
    vec![
        Item::action("ui.versionRestore", tr!(app, "ui.version_restore"), "restore").with(of()).on_if(restorable),
        Item::action("ui.versionOpen", tr!(app, "ui.version_open"), "open").with(of()),
        Item::sep(),
        Item::action("ui.versionEdit", tr!(app, "ui.version_edit"), "rename").with(of()),
        Item::action("ui.versionDelete", tr!(app, "ui.version_delete"), "delete").with(of()),
    ]
}

/// Run one of [`items`]; `false` for any other menu entry.
pub(crate) fn run(app: &mut SolveApp, id: &str, params: &Value) -> bool {
    if !id.starts_with("ui.version") {
        return false;
    }
    let Some(name) = params.get("version").and_then(Value::as_str) else { return true };
    match id {
        "ui.versionRestore" => restore(app, name),
        "ui.versionOpen" => open_copy(app, name),
        "ui.versionEdit" => {
            let Some(version) = app.session.doc.design_versions.iter().find(|v| v.name == name) else { return true };
            let what = What::Details { version: Some(name.to_owned()), name: name.to_owned(), note: version.note.clone() };
            ask(app, what);
        }
        "ui.versionDelete" => ask(app, What::Delete { version: name.to_owned() }),
        _ => return false,
    }
    true
}

/// A version command started from the ribbon, a key or the command search, where it has no
/// version to work on yet: Save Version asks for the name, the others show the versions there
/// are. `false` for any other command.
pub(crate) fn start(app: &mut SolveApp, id: &str) -> bool {
    if !matches!(id, "version.save" | "version.restore" | "version.rename" | "version.delete" | "version.list") {
        return false;
    }
    if let Some(Err(why)) = solidcraft_engine::find_command(id).map(|spec| spec.allowed(&app.session)) {
        app.set_status(why, true);
        return true;
    }
    if id == "version.save" {
        let taken = |name: &str| app.session.doc.design_versions.iter().any(|v| v.name == name);
        let first = app.session.doc.design_versions.len() + 1;
        let name = (first..).map(|k| tr!(app, "ui.version_default_name", number = &k.to_string())).find(|name| !taken(name)).unwrap_or_default();
        ask(app, What::Details { version: None, name, note: String::new() });
    } else {
        reveal(app);
        let hint = if app.session.doc.design_versions.is_empty() { tr!(app, "ui.version_none") } else { tr!(app, "ui.version_pick") };
        app.set_status(hint, false);
    }
    true
}

fn ask(app: &mut SolveApp, what: What) {
    app.design_versions.ask = Some(Ask { session: app.session.uid, what, focused: false });
}

/// Unfold the folder, so that a version just made is seen.
fn reveal(app: &mut SolveApp) {
    app.tree.collapsed.remove(FOLDER);
    app.tree.expanded.insert(FOLDER.into());
}

/// Bring the design back to the version `name`, computed beside the window when it takes a while.
fn restore(app: &mut SolveApp, name: &str) {
    let serial = crate::operations::serial();
    let done = app.run_heavy_as("version.restore", json!({ "version": name }), serial);
    if app.heavy_waiting(serial) {
        app.design_versions.restoring = Some(serial);
    } else {
        restored(app, &done);
    }
}

/// The command `serial` that was computing beside the window has run.
pub(crate) fn heavy_finished(app: &mut SolveApp, serial: u64, done: &Result<Value, String>) {
    if app.design_versions.restoring == Some(serial) {
        app.design_versions.restoring = None;
        restored(app, done);
    }
}

/// Say what became of the design as it was before a restore. A refusal is already on the status
/// line.
fn restored(app: &mut SolveApp, done: &Result<Value, String>) {
    let Ok(done) = done else { return };
    let name = done.get("version").and_then(Value::as_str).unwrap_or_default();
    let said = if done.get("changed").and_then(Value::as_bool) == Some(false) {
        tr!(app, "ui.version_restored_same", name = name)
    } else if let Some(kept) = done.get("kept").and_then(Value::as_str) {
        reveal(app);
        tr!(app, "ui.version_restored_kept", name = name, kept = kept)
    } else {
        tr!(app, "ui.version_restored", name = name)
    };
    app.set_status(said, false);
}

/// Open the version `name` as a design of its own in a new tab, the design it is of left as it is.
/// It is read and evaluated off the window thread, where there are threads.
fn open_copy(app: &mut SolveApp, name: &str) {
    if app.design_versions.opening.is_some() {
        return;
    }
    if let Err(why) = crate::documents::tab_room(app) {
        app.set_status(why, true);
        return;
    }
    let (design, path, version) = (app.session.doc.clone(), app.session.path.clone(), name.to_owned());
    let read = move || {
        solidcraft_engine::version_copy(&design, path.as_deref(), &version).map(|doc| Session::opened_at(doc, None, None)).map_err(|e| e.to_string())
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let (send, receive) = std::sync::mpsc::channel();
        let started = crate::worker::spawn_with_main_stack("open-version", move || {
            let _ = send.send(read());
        });
        match started {
            Ok(()) => {
                app.design_versions.opening = Some(receive);
                app.set_status(tr!(app, "ui.version_opening", name = name), false);
            }
            Err(why) => app.set_status(why.to_string(), true),
        }
    }
    #[cfg(target_arch = "wasm32")]
    opened(app, read());
}

fn opened(app: &mut SolveApp, version: Result<Session, String>) {
    match version {
        Ok(session) => {
            // It is shown now: no longer "Opening the version…".
            app.status = None;
            crate::documents::adopt_in_new_tab(app, session);
        }
        Err(why) => app.set_status(why, true),
    }
}

/// Each frame: show a version once it is read, and the dialog that is open.
pub(crate) fn show(app: &mut SolveApp, ctx: &egui::Context) {
    match app.design_versions.opening.as_ref().map(Receiver::try_recv) {
        None => {}
        Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
        Some(Err(TryRecvError::Disconnected)) => {
            app.design_versions.opening = None;
            app.set_status(tr!(app, "ui.version_open_failed"), true);
        }
        Some(Ok(version)) => {
            app.design_versions.opening = None;
            opened(app, version);
        }
    }
    let Some(mut asked) = app.design_versions.ask.take() else { return };
    // Another design is shown: the names there are other versions'.
    if asked.session != app.session.uid {
        return;
    }
    let (closed, answer) = match &mut asked.what {
        What::Delete { version } => {
            let title = tr!(app, "ui.version_delete_title", name = version);
            ui_kit::Confirm::new(egui::Id::unique("design_version_delete"), "delete", &title)
                .tone(ui_kit::Tone::Danger)
                .actions(tr!(app, "ui.version_delete"), tr!(app, "ui.cancel"), None)
                .show(ctx, true, |ui| {
                    ui_kit::text(ui, tr!(app, "ui.version_delete_detail"), ui_kit::Text::Report("version_delete", false));
                })
        }
        What::Details { version, name, note } => {
            let new = version.is_none();
            let title = if new { tr!(app, "ui.version_save_title") } else { tr!(app, "ui.version_edit") };
            let ok = if new { tr!(app, "ui.version_save") } else { tr!(app, "ui.save") };
            let focused = std::mem::replace(&mut asked.focused, true);
            ui_kit::Confirm::new(egui::Id::unique("design_version_details"), "checkpoint", title).actions(ok, tr!(app, "ui.cancel"), None).show(
                ctx,
                !name.trim().is_empty(),
                |ui| {
                    if new {
                        ui_kit::text(ui, tr!(app, "ui.version_save_help"), ui_kit::Text::Note("ui.version_save_help"));
                    }
                    ui_kit::row(ui, tr!(app, "ui.version_name"), |ui| {
                        let (_, field) = ui_kit::text_field_reserving(ui, name, "", 0.0);
                        if !focused {
                            field.request_focus();
                        }
                    });
                    ui_kit::row(ui, tr!(app, "ui.version_note"), |ui| {
                        ui_kit::text_field(ui, note, "");
                    });
                },
            )
        }
    };
    if answer == ui_kit::Action::Ok {
        // A name that is taken or too long is refused on the status line, and asked again.
        if answered(app, &asked.what) {
            return;
        }
    } else if closed || answer == ui_kit::Action::Cancel {
        return;
    }
    app.design_versions.ask = Some(asked);
}

/// Do what the dialog asked for; whether it is done.
fn answered(app: &mut SolveApp, what: &What) -> bool {
    match what {
        What::Delete { version } => app.run("version.delete", json!({ "version": version })).is_ok(),
        What::Details { version: Some(version), name, note } => {
            app.run("version.rename", json!({ "version": version, "name": name, "note": note })).is_ok()
        }
        What::Details { version: None, name, note } => {
            let saved = app.run("version.save", json!({ "name": name, "note": note })).is_ok();
            if saved {
                reveal(app);
                app.set_status(tr!(app, "ui.version_saved", name = name.trim()), false);
            }
            saved
        }
    }
}

#[cfg(test)]
#[path = "design_versions_tests.rs"]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
