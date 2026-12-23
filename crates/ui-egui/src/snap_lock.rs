//! Lock Snap Target (`view.snap_lock`, F4 by default): while its key is held, a point being placed
//! keeps the snap target it has, so moving the pointer can't jump to a neighbouring one. Nothing
//! under the pointer when the key goes down: the first target reached is kept.
//!
//! What "the target" is follows what the pointer is on:
//! - a point (a corner, a centre, a midpoint, a sketch point) stays exactly that point;
//! - an edge, a face or a curve stays the only item picked from, so its own snap points can still
//!   be chosen, also where something else lies in front of them.
//!
//! One lock serves everything that places a point: the dialogs' point inputs (joint origins,
//! Move, Align, Measure) and a hole's place here, the 2D sketch tools and dragged sketch points in
//! `sketch_snap_lock`, the 3D sketch tools in `sketch3d`, and a part dragged in Assemble mode in
//! `occurrence_drag`. Shift's Keep Snap Points is unchanged: it keeps the points that show, not
//! the target.
//!
//! The command without the key (from command search, a script) keeps the lock on until it is run
//! again, or the tool, dialog, drag or sketch direction it was used in ends.

use egui::{Key, Pos2};

use crate::SolveApp;
use crate::viewport::{Hit, Proj, same_target};

pub(crate) const COMMAND: &str = "view.snap_lock";

/// The lock's state: view state only, never saved.
#[derive(Default)]
pub(crate) struct State {
    /// Turned on by the command rather than by holding the key.
    latched: bool,
    /// The held key, until it goes up: a modifier pressed with it later doesn't end the lock.
    key: Option<Key>,
    /// Something is being placed that the lock serves.
    placing: bool,
    /// What a dialog's point input is locked to.
    target: Option<Target>,
}

/// A locked target of a dialog's point input.
#[derive(Clone, Debug, PartialEq)]
struct Target {
    hit: Hit,
    /// Exactly this point; otherwise anywhere on the item.
    exact: bool,
    /// The design's revision it was found in: an edit, undo or redo drops it.
    revision: u64,
}

impl State {
    /// The command's `on` (`None` toggles).
    pub fn latch(&mut self, on: Option<bool>) {
        self.latched = on.unwrap_or(!self.latched);
    }
}

/// Whether the target of what is being placed is locked now.
pub(crate) fn on(app: &SolveApp) -> bool {
    let s = &app.viewport.snap_lock;
    s.placing && (s.latched || s.key.is_some())
}

/// Per frame, before anything is picked: whether the lock is on, and an ended one forgotten.
pub(crate) fn track(app: &mut SolveApp, ctx: &egui::Context) {
    let key = ctx.input(|i| crate::keymap::held_key(app, COMMAND, i, app.viewport.snap_lock.key));
    // A key that types belongs to the text box it is typed in (a tool's size boxes).
    let key = key.filter(|k| !types(*k) || !ctx.text_edit_focused());
    let placing = placing(app);
    let revision = app.session.revision;
    let s = &mut app.viewport.snap_lock;
    // The command's lock ends with the tool, and with the click that ends a locked direction.
    if s.placing && !placing || crate::sketch_tools::snap_lock::spent() {
        s.latched = false;
    }
    (s.key, s.placing) = (key, placing);
    if !on(app) {
        app.viewport.snap_lock.target = None;
        crate::sketch_tools::snap_lock::release();
        crate::sketch3d::release_lock();
    } else if app.viewport.snap_lock.target.as_ref().is_some_and(|t| t.revision != revision) {
        app.viewport.snap_lock.target = None;
    }
}

/// Whether `key` enters text: anything but a function key.
fn types(key: Key) -> bool {
    !key.name().strip_prefix('F').is_some_and(|n| n.parse::<u8>().is_ok())
}

/// Whether something the lock serves is being placed.
fn placing(app: &SolveApp) -> bool {
    in_dialog(app)
        || app.tool.as_ref().is_some_and(crate::sketch_tools::places_points)
        || crate::sketch3d::drawing(app)
        || crate::occurrence_drag::active(app)
        || app.viewport.point_drag.is_some()
}

/// Whether a dialog's active input places a point.
fn in_dialog(app: &SolveApp) -> bool {
    crate::snap_wake::input_takes(app) || crate::hole_place::placing(app)
}

/// What the pointer at `pos` picks in a dialog, out of the hits `found` there: only the locked
/// target when there is one. On an item, its own snap point within reach comes first, then the
/// item under the pointer, whatever covers it; off the item, where it was last.
pub(crate) fn hits(app: &mut SolveApp, proj: &Proj, pos: Pos2, found: Vec<Hit>) -> Vec<Hit> {
    let Some(target) = app.viewport.snap_lock.target.clone().filter(|_| on(app) && in_dialog(app)) else { return found };
    if target.exact {
        return vec![target.hit];
    }
    if let Some(point) = crate::snap_wake::point_of(app, proj, pos, &target.hit) {
        return vec![point];
    }
    let hit = on_item(app, proj, pos, &target.hit, &found);
    if let Some(t) = app.viewport.snap_lock.target.as_mut() {
        t.hit = hit.clone();
    }
    let mut hits = vec![hit];
    crate::hole_place::snap_hits(app, proj, pos, &mut hits);
    hits
}

/// The item `last` was picked on, picked at `pos`: among `found`, else through what covers it,
/// else as it was.
pub(crate) fn on_item(app: &SolveApp, proj: &Proj, pos: Pos2, last: &Hit, found: &[Hit]) -> Hit {
    let same = |h: &&Hit| same_target(h, last);
    let covered = || crate::viewport::pick_through(app, proj, pos).iter().find(same).cloned();
    found.iter().find(same).cloned().or_else(covered).unwrap_or_else(|| last.clone())
}

/// After the hover was found this frame: with the lock on and nothing kept yet, the hover is the
/// target. An item's own snap points wake, so they show and can be picked.
pub(crate) fn hold(app: &mut SolveApp) {
    if !on(app) || !in_dialog(app) || app.viewport.snap_lock.target.is_some() {
        return;
    }
    let Some(hit) = app.viewport.hover.clone() else { return };
    let exact = match &hit {
        Hit::Face { body, index, point } if crate::hole_place::placing(app) => crate::hole_place::on_snap(app, body, *index, *point),
        Hit::Edge { .. } | Hit::Face { .. } | Hit::SketchCurve { .. } | Hit::Plane { .. } | Hit::Axis { .. } | Hit::Profile { .. } => false,
        _ => true,
    };
    if !exact {
        crate::snap_wake::wake(app, &hit);
    }
    app.viewport.snap_lock.target = Some(Target { hit, exact, revision: app.session.revision });
}

/// Whether a dialog's point input has a locked target: its woken points stay as they are.
pub(crate) fn holds(app: &SolveApp) -> bool {
    on(app) && app.viewport.snap_lock.target.is_some()
}

/// A padlock by the pointer while a target is kept. The 2D sketch tools show it among their own
/// snap badges.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &Proj) {
    let dragged = app.viewport.occurrence_drag.as_ref().is_some_and(|d| d.snapped.is_some() || d.flush.is_some());
    if !on(app) || !(holds(app) || crate::sketch3d::locked() || dragged) {
        return;
    }
    if let Some(at) = app.viewport.mouse {
        crate::sketch_tools::paint_snap_badges(app, painter, proj.rect, at, &[crate::sketch_tools::LOCK_BADGE], true);
    }
}
