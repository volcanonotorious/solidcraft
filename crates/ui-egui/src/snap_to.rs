//! Snap To (#18124): what a pick or a drag snaps to while something is placed in 3D. The section
//! shows in the options of Move/Copy, Set Pivot, Align and the primitives placed by a point:
//! - a switch for each kind of point a hovered edge or face offers (`snap_wake`): corners, edge
//!   middles, the centres of round edges, and face centres;
//! - in a dialog with a triad, While Dragging: the triad's centre lands on such a point of another
//!   body when the pointer is on it, and an arrow or a plane square goes level with it;
//! - Increments: a drag moves in even steps, the grid's on screen or the Step typed here.
//!
//! The choices are remembered between uses and start as the tools always worked. Assemble mode's
//! drag (`assemble_snap`), joint origins and sketch tools keep their own.

use cad_values::Vec3;
use egui::Pos2;
use solidcraft_engine::Sel;
use solidcraft_engine::doc::expr::Kind as ValueKind;
use solidcraft_engine::geom::prelude::*;
use solidcraft_engine::snap::SnapKind;
use solidcraft_engine::view::GridDrawContext;

use crate::SolveApp;
use crate::dialogs::tool_body::{ToolBody, render};
use crate::dialogs::{Dialog, Kind};
use crate::gizmo::{Change, Drag};
use crate::prefs::Prefs;
use crate::selection::SNAP_POINTS;
use crate::tool_form::Field;
use crate::viewport::Proj;

/// How close on screen (points) the pointer comes to a target before a drag snaps to it.
const REACH: f32 = 12.0;

/// Most faces read for targets when a drag starts: a large design snaps to the bodies read first
/// rather than stall the press.
const MAX_FACES: usize = 1500;

/// Whether the dialog shows the Snap To section, so its switches rule its picks.
pub(crate) fn applies(d: &Dialog) -> bool {
    match &d.kind {
        Kind::Move { .. } | Kind::SetPivot(_) => true,
        Kind::Align { .. } | Kind::Primitive { .. } => d.inputs.iter().any(|i| i.accept & SNAP_POINTS != 0),
        _ => false,
    }
}

/// Whether the dialog places with a triad, so the choices for a drag show too.
fn drags(d: &Dialog) -> bool {
    matches!(d.kind, Kind::Move { mode: crate::dialogs_move::FREE | crate::dialogs_move::TRANSLATE, .. } | Kind::SetPivot(_))
}

fn on(p: &Prefs, kind: SnapKind) -> bool {
    match kind {
        SnapKind::End | SnapKind::Vertex => p.snap_corners,
        SnapKind::Middle => p.snap_middles,
        SnapKind::Centre => p.snap_centres,
        SnapKind::FaceCentre => p.snap_face_centres,
    }
}

/// Whether the open dialog's picks take snap points of this kind.
pub(crate) fn takes(app: &SolveApp, kind: SnapKind) -> bool {
    on(&app.preferences, kind) || !app.dialog.as_ref().is_some_and(applies)
}

/// Whether the open dialog takes a body's corner at `at`: with Corners off only a point a hovered
/// item offers there (an edge's middle, a centre) is taken, and the edge or face under it is.
pub(crate) fn takes_vertex(app: &SolveApp, at: Vec3) -> bool {
    takes(app, SnapKind::Vertex) || app.viewport.woken.points.iter().any(|p| p.at.dist(at) <= 1e-6 * (1.0 + at.len()))
}

/// The step a triad's drag moves in, mm: the Step typed, else the grid's on screen; none with
/// Increments off, when it moves freely.
pub(crate) fn step(app: &SolveApp, grid_ctx: GridDrawContext) -> Option<f64> {
    let p = &app.preferences;
    p.snap_increments.then(|| typed_step(app).unwrap_or_else(|| crate::canvas::snap_step(app.cam.half_height(), grid_ctx)))
}

fn typed_step(app: &SolveApp) -> Option<f64> {
    let typed = crate::length_input::eval_optional(&app.session.doc, &app.preferences.snap_step, ValueKind::Length)?;
    typed.ok().filter(|v| v.is_finite() && *v > 0.0)
}

/// How a triad's drag writes the distance `mm`: rounded for the step it moves in, or as it is while
/// nothing rounds it (Increments off, the free-drag key held, or the drag on a target).
pub(crate) fn dragged_length(app: &SolveApp, mm: f64, grid_ctx: GridDrawContext) -> String {
    let doc = &app.session.doc;
    let held = app.viewport.snap_drag.as_ref().is_some_and(|s| s.on.is_some());
    match step(app, grid_ctx).filter(|_| !held && !crate::tool_modifiers::manipulator_free()) {
        Some(step) => crate::canvas::format_len_triad_drag(doc, mm, step, app.preferences.length_decimals),
        None => crate::length_input::model(doc, mm),
    }
}

/// The Snap To section, last in the dialog's options. Returns true when Enter was pressed in Step.
pub(crate) fn rows(app: &mut SolveApp, d: &Dialog, host: &mut impl ToolBody) -> bool {
    let step_wrong = !app.preferences.snap_step.trim().is_empty() && typed_step(app).is_none();
    let p = &mut app.preferences;
    let before = (p.snap_corners, p.snap_middles, p.snap_centres, p.snap_face_centres);
    let drags = drags(d);
    // With hover snapping off in Preferences only a drag still takes these.
    let live = p.snap_points || (drags && p.snap_while_dragging);
    let mut fields = Vec::new();
    if !p.snap_points {
        fields.push(Field::hint("snap_points_off", tr!("ui.snap_points_off")));
    }
    fields.extend([
        Field::toggle("snap_corners", "ui.snap_corners", &mut p.snap_corners).enabled(live),
        Field::toggle("snap_middles", "ui.snap_middles", &mut p.snap_middles).enabled(live),
        Field::toggle("snap_centres", "ui.snap_centres", &mut p.snap_centres).enabled(live),
        Field::toggle("snap_face_centres", "ui.snap_face_centres", &mut p.snap_face_centres).enabled(live),
    ]);
    if drags {
        let increments = p.snap_increments;
        fields.extend([
            Field::toggle("snap_while_dragging", "ui.snap_while_dragging", &mut p.snap_while_dragging).with_help(tr!("ui.snap_while_dragging_tip")),
            Field::toggle("snap_increments", "ui.snap_increments", &mut p.snap_increments).with_help(tr!("ui.snap_increments_tip")),
            Field::expr("snap_step", "ui.snap_step", &mut p.snap_step, tr!("ui.snap_step_grid"))
                .with_quantity(solidcraft_ui_intent::form::Quantity::Length)
                .with_help(tr!("ui.snap_step_tip"))
                .enabled(increments),
        ]);
        if step_wrong && increments {
            fields.push(Field::error_status("snap_step_wrong", tr!("ui.snap_step_wrong")));
        }
    }
    let enter = render(host, [Field::section("snap_to", "ui.snap_to", false, fields)]);
    // The points awake were found with the switches as they were: the next hover finds them again.
    let p = &app.preferences;
    if before != (p.snap_corners, p.snap_middles, p.snap_centres, p.snap_face_centres) {
        app.viewport.woken = Default::default();
    }
    enter
}

/// A triad's drag with While Dragging on: the points it can land on, read once when it starts, and
/// the one it is on.
#[derive(Clone, Debug, Default)]
pub struct Held {
    targets: Vec<(Vec3, SnapKind)>,
    on: Option<(Vec3, SnapKind)>,
}

/// The snap points of every body shown but those that move, of the kinds switched on.
fn targets(app: &SolveApp, moving: &[String]) -> Vec<(Vec3, SnapKind)> {
    let world = crate::open_meshing::session_world(&app.session);
    let mut left = MAX_FACES;
    let mut out = Vec::new();
    for b in &world.bodies {
        if moving.contains(&b.name) || !crate::viewport::body_shown(app, &b.name) {
            continue;
        }
        let faces = b.body.try_record().map_or(0, |r| r.faces.len()).min(left);
        left -= faces;
        for index in 0..faces {
            // The face's point only says where it was picked; its points come from its exact shape.
            let face = Sel::Face { body: b.name.clone(), index, point: Vec3::ZERO };
            let found = solidcraft_engine::snap::snap_points(&app.session, &face);
            out.extend(found.into_iter().filter(|p| on(&app.preferences, p.kind)).map(|p| (p.at, p.kind)));
        }
    }
    out
}

/// The target nearest the pointer on screen, within [`REACH`]; of two in one place there, the one
/// nearer the eye.
fn nearest(targets: &[(Vec3, SnapKind)], proj: &Proj, pointer: Pos2) -> Option<(Vec3, SnapKind)> {
    let around = egui::Rect::from_center_size(pointer, egui::Vec2::splat(2.0 * REACH + 2.0));
    let mut near: Vec<_> = targets.iter().filter_map(|&target| Some((proj.to_screen(target.0).filter(|p| around.contains(*p))?, target))).collect();
    let eye = proj.cam.eye();
    near.sort_by(|(_, a), (_, b)| a.0.dist(eye).total_cmp(&b.0.dist(eye)));
    // Whole points: two targets the eye sees in one place are as near as each other, so the first is taken.
    let whole = |p: Pos2| [f64::from(p.x.round()), f64::from(p.y.round())];
    let found = cad_geom::dimension::nearest_within(near.iter().map(|(p, _)| whole(*p)), whole(pointer), f64::from(REACH))?;
    near.get(found).map(|(_, target)| *target)
}

/// One frame of a triad's drag that began with its centre at `from`, `moving` going with it: with
/// While Dragging on and the pointer on a target, the drag goes there instead and the target is
/// marked. An arrow's or a square's own directions are all the dialog takes of it, so those go
/// level with the target.
pub(crate) fn follow(
    app: &mut SolveApp,
    painter: &egui::Painter,
    proj: &Proj,
    g: &mut Drag,
    (from, pointer): (Vec3, Pos2),
    moving: impl FnOnce(&SolveApp) -> Vec<String>,
) {
    let wanted = app.preferences.snap_while_dragging && matches!(g.change, Change::Translate(_));
    if g.started || !wanted {
        app.viewport.snap_drag = wanted.then(|| Held { targets: targets(app, &moving(app)), on: None });
    }
    let free = crate::tool_modifiers::manipulator_free();
    let Some(held) = &mut app.viewport.snap_drag else { return };
    held.on = if free { None } else { nearest(&held.targets, proj, pointer) };
    let Some((at, kind)) = held.on else { return };
    g.change = Change::Translate(at - from);
    if let Some(c) = proj.to_screen(at) {
        // A vertex has no glyph of its own while it only shows: marked here as an end is.
        crate::snap_wake::glyph(painter, c, if kind == SnapKind::Vertex { SnapKind::End } else { kind });
    }
}
