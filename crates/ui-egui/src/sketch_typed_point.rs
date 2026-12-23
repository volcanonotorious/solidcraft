//! Typed coordinates for the next point of a sketch drawing tool (#18125). A digit typed before a
//! shape's first click opens X and Y boxes where the pointer's coordinates are shown, as it does
//! for a horizontal or vertical construction line. So does a digit wherever a tool has no value
//! box of its own: a spline's points, a 3-Point Circle's. After the first point, the Sketch
//! Palette's Next Point row says what the boxes take: the shape's own size, X and Y from the
//! sketch origin, or X and Y from the last point.
//!
//! Typed coordinates place the point and add no dimension. A box left alone follows the pointer.

use cad_values::Vec2;
use egui::{Pos2, vec2};
use solidcraft_engine::doc::expr::Kind as ValueKind;
use solidcraft_engine::geom::prelude::*;

use crate::SolveApp;
use crate::sketch_dims::{DimBox, is_typed};
use crate::tools::Tool;

pub(crate) const X: &str = "X";
pub(crate) const Y: &str = "Y";
pub(crate) const DX: &str = "ΔX";
pub(crate) const DY: &str = "ΔY";

/// How near a typed point takes an existing sketch point as itself: the engine joins points this
/// near when a shape is drawn (`CONNECT_TOL`).
const SAME_POINT: f64 = 1e-6;

/// What the value boxes take for the points after a shape's first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NextPoint {
    /// The shape's own values: a line's length and angle, a rectangle's width and height.
    #[default]
    Size,
    /// X and Y from the sketch origin.
    Position,
    /// X and Y from the last point.
    Offset,
}

impl NextPoint {
    pub(crate) const ALL: [NextPoint; 3] = [NextPoint::Size, NextPoint::Position, NextPoint::Offset];
}

thread_local! {
    /// The choice last made in the Sketch Palette while the app runs: the next tool starts at it.
    static LAST: std::cell::Cell<NextPoint> = const { std::cell::Cell::new(NextPoint::Size) };
}

pub(crate) fn last_choice() -> NextPoint {
    LAST.with(std::cell::Cell::get)
}

pub(crate) fn choose(t: &mut Tool, choice: NextPoint) {
    LAST.with(|last| last.set(choice));
    t.next_point = choice;
}

/// How many points the tool takes when they can be typed as coordinates (0: until finished).
/// Tangent Arc and Blend Curve are left out, as they start on a curve's end, and so are the
/// construction lines, which have coordinate boxes of their own.
fn points_of(cmd: &str) -> Option<usize> {
    Some(match cmd {
        "sketch.point" | "sketch.text" => 1,
        "sketch.line.midpoint"
        | "sketch.rectangle.two_point"
        | "sketch.rectangle.center"
        | "sketch.rectangle.rounded"
        | "sketch.circle.center"
        | "sketch.circle.two_point"
        | "sketch.polygon.inscribed"
        | "sketch.polygon.circumscribed"
        | "sketch.polygon.edge" => 2,
        "sketch.rectangle.three_point"
        | "sketch.rectangle.edge_center"
        | "sketch.circle.three_point"
        | "sketch.arc.three_point"
        | "sketch.arc.center_point"
        | "sketch.ellipse"
        | "sketch.conic"
        | "sketch.slot.center_to_center"
        | "sketch.slot.overall"
        | "sketch.slot.center_point" => 3,
        "sketch.slot.arc_three_point" | "sketch.slot.arc_center" => 4,
        "sketch.line" | "sketch.spline.fit_point" | "sketch.spline.control_point" | "sketch.spline.control_point_5" => 0,
        _ => return None,
    })
}

/// Whether the tool's next point can be typed as coordinates now.
fn available(app: &SolveApp, t: &Tool) -> bool {
    points_of(t.cmd).is_some()
        // An Edge-Center Rectangle turns its edge onto a near axis, so only its first point goes
        // exactly where it is typed.
        && (t.cmd != "sketch.rectangle.edge_center" || t.pts.is_empty())
        && !crate::sketch3d::takes_points(app, t.cmd)
}

/// Whether the Sketch Palette shows the Next Point row for the running tool.
pub(crate) fn has_choice(app: &SolveApp) -> bool {
    app.tool.as_ref().is_some_and(|t| {
        t.cmd != "sketch.rectangle.edge_center" && points_of(t.cmd).is_some_and(|n| n != 1) && !crate::sketch3d::takes_points(app, t.cmd)
    })
}

/// Keep the tool's typed-point state in step before its boxes are made for this frame.
pub(crate) fn sync(app: &SolveApp, t: &mut Tool) {
    t.coordinates = available(app, t);
    // A digit opens the boxes for one point: the next one waits for a digit of its own.
    if t.dims_stage != t.pts.len() {
        t.typing_point = false;
    }
}

/// The boxes for the tool's next point, given the `size` boxes it has without coordinates.
pub(crate) fn boxes(t: &Tool, size: Vec<DimBox>) -> Vec<DimBox> {
    let pair = |x, y| vec![DimBox::new(x, ValueKind::Length), DimBox::new(y, ValueKind::Length)];
    if !t.coordinates {
        return size;
    }
    if t.pts.is_empty() || (t.next_point == NextPoint::Size && size.is_empty()) {
        return if t.typing_point { pair(X, Y) } else { size };
    }
    let mut out = match t.next_point {
        NextPoint::Size => return size,
        NextPoint::Position => pair(X, Y),
        NextPoint::Offset => pair(DX, DY),
    };
    // Values that a point does not give stay: a polygon's sides, a conic's rho, a corner radius.
    out.extend(size.into_iter().filter(|b| matches!(b.label, "Sides" | "Rho") || (t.cmd == "sketch.rectangle.rounded" && b.label == "Radius")));
    out
}

/// Whether a box holds a coordinate of the next point.
pub(crate) fn is_coordinate(label: &str) -> bool {
    matches!(label, X | Y | DX | DY)
}

/// Whether the tool shows coordinate boxes for its next point.
pub(crate) fn shown(t: &Tool) -> bool {
    t.dims.first().is_some_and(|b| is_coordinate(b.label))
}

/// Whether a coordinate of the next point is typed.
pub(crate) fn typed(t: &Tool) -> bool {
    t.dims.iter().any(|b| is_coordinate(b.label) && is_typed(b))
}

/// Where the offsets are measured from: the last point.
fn base(t: &Tool) -> Vec2 {
    t.pts.last().map_or(Vec2::ZERO, |p| p.0)
}

/// The value the coordinate box `label` shows for a next point at `p`.
pub(crate) fn live(t: &Tool, label: &str, p: Vec2) -> Option<f64> {
    let offset = p - base(t);
    match label {
        X => Some(p.x),
        Y => Some(p.y),
        DX => Some(offset.x),
        DY => Some(offset.y),
        _ => None,
    }
}

/// Where the typed coordinates put the next point for the cursor at `h`: a coordinate that is not
/// typed stays the cursor's. None while neither is typed.
pub(crate) fn at(app: &SolveApp, t: &Tool, h: Vec2) -> Option<Vec2> {
    if !typed(t) {
        return None;
    }
    let value = |label: &str| t.dims.iter().find(|b| b.label == label && is_typed(b)).and_then(|b| crate::sketch_dims::box_value(app, b));
    let from = base(t);
    let x = value(X).or_else(|| value(DX).map(|d| from.x + d)).unwrap_or(h.x);
    let y = value(Y).or_else(|| value(DY).map(|d| from.y + d)).unwrap_or(h.y);
    Some(Vec2::new(x, y))
}

/// The point a click or Enter places for typed coordinates. On an existing point of the sketch it
/// is that point, as a click there would be: an outline typed back to its start closes.
pub(crate) fn placed(app: &SolveApp, t: &Tool, h: Vec2) -> Option<(Vec2, Option<String>)> {
    let p = at(app, t, h)?;
    let state = crate::open_meshing::session_world(&app.session);
    let there = app.session.active_sketch.and_then(|sid| state.sketch(sid)).and_then(|ss| {
        let visible = solidcraft_engine::view::SketchPointVisibility::new(&ss.sketch);
        ss.sketch.points.iter().find(|q| visible.takes(q) && q.pos.dist(p) < SAME_POINT).map(|q| (q.pos, Some(q.id.clone())))
    });
    Some(there.unwrap_or((p, None)))
}

/// A digit, a minus sign or a decimal point typed while the tool has no value box opens the X and
/// Y boxes with that character first. Letters still reach the shortcuts. True when it did.
pub(crate) fn claim(app: &mut SolveApp, ctx: &egui::Context) -> bool {
    let Some(t) = app.tool.as_ref() else { return false };
    if t.typing_point || !t.dims.is_empty() || t.hover.is_none() || !available(app, t) || ctx.memory(|m| m.focused().is_some()) {
        return false;
    }
    let number = ctx.input(|i| {
        !i.modifiers.command
            && !i.modifiers.alt
            && i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Text(text) if text.chars().next().is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '.'))))
    });
    if !number {
        return false;
    }
    if let Some(t) = app.tool.as_mut() {
        // The stage is current: only a point placed after this closes the boxes again.
        t.dims_stage = t.pts.len();
        t.typing_point = true;
    }
    ctx.memory_mut(|m| m.request_focus(crate::sketch_dims::box_id(0)));
    true
}

/// One entry of a coordinate row: the axis letters, the label of its box, and the value shown in
/// grey when it has no box.
pub(crate) struct Entry {
    pub axis: &'static str,
    pub label: &'static str,
    pub value: f64,
}

/// The entries of the row for typed coordinates; every one of them has a box.
pub(crate) fn entries(t: &Tool) -> Vec<Entry> {
    t.dims.iter().filter(|b| is_coordinate(b.label)).map(|b| Entry { axis: b.label, label: b.label, value: 0.0 }).collect()
}

/// Paint a row of coordinates from `start`, each value after its axis letters, as X, Y value pairs
/// are named in the app's dialogs (`value_pair`), and say where the box of each of `dims` goes.
/// An entry with no box shows its value in grey.
pub(crate) fn row(app: &SolveApp, ui: &egui::Ui, start: Pos2, entries: &[Entry], dims: &[DimBox], frame: &egui::Frame) -> Vec<Option<Pos2>> {
    let tk = solidcraft_theme::Tokens::get();
    let font = egui::FontId::proportional(tk.font_small);
    let mut positions = vec![None; dims.len()];
    let size = |value: &str| crate::ui_kit::placement_field_content_size(ui, value) + vec2(2.0 * tk.form_inset, 0.0) + frame.total_margin().sum();
    // Letters and grey values centred on the boxes' height.
    let mid = egui::Rect::from_min_size(start, size("0")).center().y;
    let mut x = start.x;
    for (k, entry) in entries.iter().enumerate() {
        if k > 0 {
            x += tk.space_8;
        }
        let letter = ui.painter().text(egui::pos2(x, mid), egui::Align2::LEFT_CENTER, entry.axis, font.clone(), tk.dialog_label);
        x = letter.right() + tk.space_3;
        match dims.iter().position(|b| b.label == entry.label) {
            Some(i) => {
                if let (Some(slot), Some(b)) = (positions.get_mut(i), dims.get(i)) {
                    *slot = Some(egui::pos2(x, start.y));
                    x += size(&b.value).x + tk.space_2;
                }
            }
            None => {
                let grey = solidcraft_theme::Tokens::view().text_dim;
                let text = crate::prefs::show_mm(app, entry.value, 1);
                x = ui.painter().text(egui::pos2(x, mid), egui::Align2::LEFT_CENTER, text, font.clone(), grey).right();
            }
        }
    }
    positions
}

#[cfg(test)]
#[path = "sketch_typed_point_tests.rs"]
mod tests;
