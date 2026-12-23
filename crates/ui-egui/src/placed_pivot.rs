//! The pivot placed with Set Pivot (#18124): a point the design's view keeps, as other tools' 3D
//! cursor. Free Move and Rotate turn about it and Scale scales about it while they are given no
//! pivot or base point of their own and Use Pivot is ticked. It is view state (`Session::pivot`):
//! never an undo step, saved with a named view and placed again when that view is restored.

use cad_values::Vec3;
use serde_json::{Value, json};
use solidcraft_engine::doc::expr::Kind as ValueKind;
use solidcraft_engine::{Sel, view::GridDrawContext};
use solidcraft_theme::Tokens;

use crate::SolveApp;
use crate::dialogs::tool_body::{ToolBody, render};
use crate::dialogs::{Dialog, Kind};
use crate::gizmo::{Change, Drag, Triad};
use crate::selection::SelInput;
use crate::tool_form::Field;
use crate::viewport::Proj;

/// The command that places it and opens the Set Pivot dialog.
pub(crate) const COMMAND: &str = "view.set_pivot";
/// `extra` key of Use Pivot, kept only while it is unticked.
const USE: &str = "use_pivot";

/// The Set Pivot dialog's values beside its Point pick.
#[derive(Clone, Debug)]
pub struct Form {
    /// Pivot X, Y and Z as shown: the picked point's, or typed.
    pub(crate) at: [String; 3],
    /// The pick they were filled in from.
    filled: Option<Sel>,
    /// Where the pivot was when the triad's drag began, with the fields as they were.
    from: Option<(Vec3, [String; 3])>,
}

/// The Set Pivot dialog: the pivot as it is, or the origin to start from.
pub(crate) fn start(app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == COMMAND).then(|| {
        let doc = &app.session.doc;
        let at = match app.session.pivot {
            Some(p) => <[f64; 3]>::from(p).map(|v| crate::length_input::model(doc, v)),
            None => std::array::from_fn(|_| crate::length_input::default(doc, "0")),
        };
        (Kind::SetPivot(Form { at, filled: None, from: None }), vec![SelInput::new("Point", crate::dialogs_move::PLACEMENT_POINTS, false)])
    })
}

/// Where the open Set Pivot dialog puts the pivot: the point picked, else Pivot X, Y and Z (blank
/// is 0).
pub(crate) fn place(app: &SolveApp, d: &Dialog) -> Result<Vec3, String> {
    let Kind::SetPivot(form) = &d.kind else { return Err("not a pivot".into()) };
    if let Some(at) = crate::dialogs_move::sel_point(app, d, crate::selection::items(&d.inputs, 0).first()) {
        return Ok(at);
    }
    let length = |text: &String| crate::length_input::eval_or_zero(&app.session.doc, text, ValueKind::Length).map_err(|e| e.to_string());
    let [x, y, z] = &form.at;
    Ok(Vec3::new(length(x)?, length(y)?, length(z)?))
}

pub(crate) fn commands(app: &SolveApp, d: &Dialog) -> Result<Vec<(String, Value)>, String> {
    let at = place(app, d)?;
    Ok(vec![(COMMAND.into(), json!({"at": <[f64; 3]>::from(at)}))])
}

/// Shows the point picked in Pivot X, Y and Z, once for each pick.
fn fill(app: &SolveApp, d: &mut Dialog) {
    let pick = crate::selection::items(&d.inputs, 0).first().cloned();
    let at = pick.as_ref().and_then(|_| place(app, d).ok());
    let Kind::SetPivot(form) = &mut d.kind else { return };
    if form.filled == pick {
        return;
    }
    if let Some(at) = at {
        form.at = <[f64; 3]>::from(at).map(|v| crate::length_input::model(&app.session.doc, v));
    }
    form.filled = pick;
}

/// Pivot X, Y and Z under the Point pick: they show the point picked, and typing in one takes the
/// pick back. Returns true when Enter was pressed in one.
pub(crate) fn rows(app: &SolveApp, d: &mut Dialog, host: &mut impl ToolBody) -> bool {
    fill(app, d);
    let Kind::SetPivot(form) = &mut d.kind else { return false };
    let before = form.at.clone();
    let mut enter = false;
    for ((key, label), text) in [("pivot_x", "Pivot X"), ("pivot_y", "Pivot Y"), ("pivot_z", "Pivot Z")].into_iter().zip(&mut form.at) {
        enter |= render(host, [Field::expr(key, label, text, "").with_quantity(solidcraft_ui_intent::form::Quantity::Length)]);
    }
    if form.at != before {
        drop_pick(d);
    }
    enter
}

/// The pivot goes where the fields say from here on, not where the point was picked.
fn drop_pick(d: &mut Dialog) {
    if let Some(input) = d.inputs.first_mut() {
        input.items.clear();
    }
    if let Kind::SetPivot(form) = &mut d.kind {
        form.filled = None;
    }
}

/// The arrows, squares and ball that drag the pivot while Set Pivot is open.
pub(crate) fn triad(app: &SolveApp, d: &Dialog) -> Option<Triad> {
    matches!(d.kind, Kind::SetPivot(_)).then(|| place(app, d).ok()).flatten().map(|at| Triad::world(at, true, false))
}

/// A drag of the triad: the values it moves, from where the pivot was when the drag began.
pub(crate) fn drag(app: &SolveApp, d: &mut Dialog, g: Drag, grid_ctx: GridDrawContext) {
    let Change::Translate(delta) = g.change else { return };
    fill(app, d);
    let now = place(app, d).ok();
    let Kind::SetPivot(form) = &mut d.kind else { return };
    if g.started || form.from.is_none() {
        form.from = now.map(|at| (at, form.at.clone()));
    }
    let Some((from, fields)) = &form.from else { return };
    let moved = <[f64; 3]>::from(*from).into_iter().zip(<[f64; 3]>::from(delta));
    for (i, ((slot, field), (from, delta))) in form.at.iter_mut().zip(fields).zip(moved).enumerate() {
        if crate::canvas::handle_moves_axis(g.handle, i) && delta != 0.0 {
            *slot = crate::snap_to::dragged_length(app, from + delta, grid_ctx);
        } else {
            slot.clone_from(field);
        }
    }
    if g.done {
        form.from = None;
    }
    if delta != Vec3::ZERO {
        drop_pick(d);
    }
}

/// The pivot a tool turns or scales about while it is given none of its own: the placed one, for a
/// new feature with Use Pivot ticked. An edited feature keeps the point it was made with.
pub(crate) fn used(app: &SolveApp, d: &Dialog) -> Option<Vec3> {
    app.session.pivot.filter(|_| offered(app, d) && d.extra.get(USE).and_then(Value::as_bool) != Some(false))
}

/// Whether the tool could use the placed pivot: Free Move, Rotate and Scale making a new feature.
fn offered(app: &SolveApp, d: &Dialog) -> bool {
    let turns = match d.kind {
        Kind::Move { mode, .. } => matches!(mode, crate::dialogs_move::FREE | crate::dialogs_move::ROTATE),
        Kind::Scale { .. } => true,
        _ => false,
    };
    turns && app.session.pivot.is_some() && d.editing.is_none()
}

/// Use Pivot, while a pivot is placed and the tool can use it. `own`: the tool has a pivot or base
/// point of its own, which comes first.
pub(crate) fn use_row(app: &SolveApp, d: &mut Dialog, host: &mut impl ToolBody, own: bool) {
    if !offered(app, d) {
        return;
    }
    let mut on = !own && used(app, d).is_some();
    let before = on;
    render(host, [Field::toggle(USE, "ui.use_pivot", &mut on).with_help(tr!("ui.use_pivot_tip")).enabled(!own)]);
    if on && !before {
        d.extra.remove(USE);
    } else if before && !on {
        d.extra.insert(USE.into(), json!(false));
    }
}

/// The pivot's marker in the view: a ring with four ticks, over the model. While Set Pivot is open
/// its triad stands for it.
pub(crate) fn draw(app: &SolveApp, painter: &egui::Painter, proj: &Proj) {
    if app.dialog.as_ref().is_some_and(|d| matches!(d.kind, Kind::SetPivot(_))) || crate::render_workspace::active(app) {
        return;
    }
    let Some(c) = app.session.pivot.and_then(|at| proj.to_screen(at)) else { return };
    let t = Tokens::get();
    let halo = egui::Stroke::new(4.0, t.hover_edge_halo);
    let line = egui::Stroke::new(1.5, t.accent);
    let (ring, inner, outer) = (6.0, 3.0, 11.0);
    for stroke in [halo, line] {
        painter.circle_stroke(c, ring, stroke);
        for dir in [egui::vec2(1.0, 0.0), egui::vec2(-1.0, 0.0), egui::vec2(0.0, 1.0), egui::vec2(0.0, -1.0)] {
            painter.line_segment([c + dir * inner, c + dir * outer], stroke);
        }
    }
}
