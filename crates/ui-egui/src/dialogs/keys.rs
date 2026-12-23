//! The open dialog's own keys (issue 18121).
//!
//! - Tab and Shift+Tab go round the dialog's fields and stay in it. A value box in the view stands
//!   for the same value's field in the window, so Tab goes on from there.
//! - While a value is typed, Shift+Space turns Symmetric on and off and Ctrl+Shift+Space reverses
//!   the direction. Space alone belongs to the value ("30 mm", "width + 5"), so it only turns
//!   Symmetric while the whole value is selected, where typing a space would only clear it.

use super::{Dialog, Kind, TO_OBJECT2, object_on, to_object_on, two_sided};
use crate::SolveApp;
use crate::dialogs_surface::Surf;
use crate::sketch_modify_ui::{Mod, SYMMETRIC};
use serde_json::{Map, Value, json};

/// Extrude's Symmetric, among its `direction` values.
const EXTRUDE_SYMMETRIC: usize = 2;
/// Surface Extrude's sides, in the order its Direction row shows them.
const SURFACE_ONE_SIDE: usize = 0;
const SURFACE_SYMMETRIC: usize = 1;
const SURFACE_FLIPPED: usize = 2;
/// Revolve's sides, in the order its Direction row shows them.
const REVOLVE_TWO_SIDES: usize = 1;
const REVOLVE_SYMMETRIC: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    Symmetric,
    Reverse,
}

/// What these keys keep between frames; never part of a command.
#[derive(Clone, Debug, Default)]
pub(super) struct State {
    /// The length of the text of the value field that has the keyboard.
    pub(super) value_length: usize,
    /// The direction Symmetric was turned on from, to go back to.
    before: Option<usize>,
    /// The layer the dialog's window was last drawn in.
    pub(super) layer: Option<egui::LayerId>,
    /// The window's value fields, and the value boxes in the view, each in the order drawn.
    pub(super) fields: Vec<egui::Id>,
    pub(super) boxes: Vec<egui::Id>,
    /// The field Tab went to, until it is scrolled into view.
    reached: Option<egui::Id>,
}

/// Draw the dialog's rows with `rows`, and bring the row Tab went to into view when it is one of them.
/// The header's and the footer's buttons are drawn outside and always show.
pub(super) fn show_reached<R>(d: &mut Dialog, ui: &mut egui::Ui, rows: impl FnOnce(&mut Dialog, &mut egui::Ui) -> R) -> R {
    let Some(id) = d.keys.reached.filter(|_| !ui.is_sizing_pass()) else { return rows(d, ui) };
    let drawn = |ui: &egui::Ui| ui.ctx().viewport(|viewport| viewport.this_pass.widgets.get(id).map(|widget| widget.rect));
    let outside = drawn(ui).is_some();
    let result = rows(d, ui);
    d.keys.reached = None;
    if let Some(rect) = drawn(ui).filter(|_| !outside) {
        ui.scroll_to_rect(rect, None);
    }
    result
}

/// Move the keyboard to the dialog's next or previous field on Tab or Shift+Tab, round from the last
/// to the first. Runs once the name completion had its Tab. Everything outside the dialog keeps the
/// Tab it has, as do a list opened from a field, a table's cell and a Move box, which steps through its values.
pub(crate) fn take_tab(app: &mut SolveApp, ctx: &egui::Context) {
    if app.applying.is_some() || app.issue_report.draft.is_some() || crate::keymap::capturing(app) || crate::ui_kit::input_blocked() {
        return;
    }
    let Some(d) = app.dialog.as_ref() else { return };
    let Some(back) = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Key { key: egui::Key::Tab, pressed: true, modifiers, .. } if !modifiers.any() || modifiers.shift_only() => {
                Some(modifiers.shift)
            }
            _ => None,
        })
    }) else {
        return;
    };
    let focused = ctx.memory(|m| m.focused());
    // From a pick field the form's own Tab enters the first control after the picks.
    if focused.is_none() && !back {
        return;
    }
    let steps_values = focused == Some(egui::Id::unique("sc_canvas_value")) && crate::dialogs_move::box_steps_values(d);
    if steps_values || focused.is_some_and(|id| crate::ui_kit::keeps_tab(ctx, id)) {
        return;
    }
    let Some(layer) = d.keys.layer else { return };
    let stops = crate::ui_kit::tab_stops(ctx, layer);
    // Another window of the app, which does not show the dialog.
    if stops.is_empty() {
        return;
    }
    let Some(target) = next_stop(&stops, &d.keys.fields, &d.keys.boxes, focused, back) else { return };
    let is_tab = |e: &egui::Event| matches!(e, egui::Event::Key { key: egui::Key::Tab, pressed: true, .. });
    ctx.input_mut(|i| {
        i.events.retain(|e| !is_tab(e));
        i.raw.events.retain(|e| !is_tab(e));
    });
    if let Some(d) = &mut app.dialog {
        d.keys.reached = Some(target);
    }
    ctx.memory_mut(|m| {
        // egui would otherwise move the keyboard on as well.
        m.move_focus(egui::FocusDirection::None);
        m.request_focus(target);
    });
    ctx.request_repaint();
}

/// The stop after (`back`: before) `focused` in the window's `stops`; `None` when `focused` is not
/// the dialog's. The `boxes` in the view take the place of the first of the window's value `fields`.
/// With nothing focused it is the last stop.
fn next_stop(stops: &[egui::Id], fields: &[egui::Id], boxes: &[egui::Id], focused: Option<egui::Id>, back: bool) -> Option<egui::Id> {
    let round =
        |at: usize| if back { at.checked_sub(1).or(stops.len().checked_sub(1)) } else { Some(at + 1).filter(|n| *n < stops.len()).or(Some(0)) };
    let stop = |at: Option<usize>| at.and_then(|at| stops.get(at)).copied();
    let position = |id: &egui::Id| stops.iter().position(|s| s == id);
    let Some(focused) = focused else { return stops.last().copied() };
    if let Some(at) = boxes.iter().position(|b| *b == focused) {
        let beside = if back { at.checked_sub(1) } else { at.checked_add(1) };
        if let Some(next) = beside.and_then(|at| boxes.get(at)) {
            return Some(*next);
        }
        let twin = fields.get(at).or(fields.last()).and_then(position);
        return twin.map_or_else(|| stop(Some(0)), |at| stop(round(at)));
    }
    position(&focused).and_then(|at| stop(round(at)))
}

/// Take the direction keys before the value field or the name completion (Ctrl+Space) sees them.
pub(crate) fn take_direction(app: &mut SolveApp, ctx: &egui::Context) {
    if app.applying.is_some() || app.issue_report.draft.is_some() || crate::keymap::capturing(app) {
        return;
    }
    if app.dialog.is_none() {
        return;
    }
    let Some((modifiers, repeat, typed)) = ctx.input(|i| {
        let typed = i.events.iter().any(|e| matches!(e, egui::Event::Text(text) if text != " "));
        i.events.iter().find_map(|e| match e {
            egui::Event::Key { key: egui::Key::Space, pressed: true, repeat, modifiers, .. } => Some((*modifiers, *repeat, typed)),
            _ => None,
        })
    }) else {
        return;
    };
    let focused = ctx.memory(|m| m.focused());
    let turn = match (modifiers.shift, modifiers.ctrl || modifiers.command, modifiers.alt) {
        (true, false, false) => Turn::Symmetric,
        (true, true, false) => Turn::Reverse,
        (false, false, false) if !typed && whole_value_selected(app, ctx) => Turn::Symmetric,
        _ => return,
    };
    // With no field focused, a chord the user gave a command is that command's.
    if focused.is_none() && !crate::keymap::commands_for(app, &crate::keymap::key_name(egui::Key::Space, modifiers)).is_empty() {
        return;
    }
    // A name, a drop-down or a button keeps its own Space.
    let Some(d) = app.dialog.as_mut().filter(|d| (focused.is_none() || focused == d.value_focus) && offers(d, turn)) else { return };
    // The space the same press types goes with it, also from the raw events some editors read.
    ctx.input_mut(|i| {
        i.events.retain(|e| !is_space(e));
        i.raw.events.retain(|e| !is_space(e));
    });
    // A key held down turns it once.
    if !repeat {
        apply(d, turn);
        ctx.request_repaint();
    }
}

fn is_space(event: &egui::Event) -> bool {
    match event {
        egui::Event::Key { key: egui::Key::Space, pressed: true, .. } => true,
        egui::Event::Text(text) => text == " ",
        _ => false,
    }
}

fn whole_value_selected(app: &SolveApp, ctx: &egui::Context) -> bool {
    let Some(d) = &app.dialog else { return false };
    d.keys.value_length > 0
        && d.value_focus
            .and_then(|id| egui::text_edit::TextEditState::load(ctx, id))
            .and_then(|state| state.cursor.char_range())
            .is_some_and(|range| range.primary.index.0.abs_diff(range.secondary.index.0) == d.keys.value_length)
}

/// Whether the dialog has the choice `turn` changes, so the key is its own. Symmetric has nothing to
/// reverse, but Ctrl+Shift+Space must not go on to open the name completion there.
fn offers(d: &Dialog, turn: Turn) -> bool {
    match (&d.kind, turn) {
        (Kind::Extrude { .. }, _) => true,
        (Kind::Revolve { .. }, Turn::Symmetric) => !to_object_on(&d.inputs),
        (Kind::Surface(Surf::Extrude { to_object, to_next, .. }), Turn::Symmetric) => !to_object && !to_next,
        (Kind::Surface(Surf::Extrude { to_object, .. }), Turn::Reverse) => !to_object,
        (Kind::Surface(Surf::Revolve { .. } | Surf::Thicken { .. }), Turn::Symmetric) => true,
        (Kind::SketchModify(Mod::Offset { .. }), _) => true,
        _ => false,
    }
}

/// Make the change a click on the dialog's own Direction or Reverse row makes.
fn apply(d: &mut Dialog, turn: Turn) {
    let before = &mut d.keys.before;
    let mut second_side = None;
    match (&mut d.kind, turn) {
        (
            Kind::Extrude { direction: EXTRUDE_SYMMETRIC, .. }
            | Kind::Surface(Surf::Extrude { direction: SURFACE_SYMMETRIC, .. })
            | Kind::SketchModify(Mod::Offset { mode: SYMMETRIC, .. }),
            Turn::Reverse,
        ) => {}
        (Kind::Extrude { direction, smart, auto_op, .. }, turn) => {
            let was = *direction;
            *direction = match turn {
                Turn::Symmetric => {
                    d.extra.insert("convention".into(), json!(solidcraft_engine::doc::ExtrudeConvention::TotalDistance));
                    symmetric(was, EXTRUDE_SYMMETRIC, before)
                }
                Turn::Reverse => crate::canvas::reversed_direction(was).unwrap_or(was),
            };
            smart.manual_dir = true;
            *auto_op = false;
            if two_sided(was) != two_sided(*direction) {
                second_side = Some(two_sided(*direction));
            }
        }
        (Kind::Revolve { .. }, Turn::Symmetric) => {
            let to = symmetric(revolve_direction(&d.extra), REVOLVE_SYMMETRIC, before);
            set_revolve_direction(&mut d.extra, &mut d.revolve_second_angle, to);
        }
        (Kind::Surface(Surf::Extrude { direction, .. }), Turn::Symmetric) => *direction = symmetric(*direction, SURFACE_SYMMETRIC, before),
        (Kind::Surface(Surf::Extrude { direction, .. }), Turn::Reverse) => {
            *direction = if *direction == SURFACE_FLIPPED { SURFACE_ONE_SIDE } else { SURFACE_FLIPPED };
        }
        (Kind::Surface(Surf::Revolve { symmetric, .. } | Surf::Thicken { symmetric, .. }), Turn::Symmetric) => *symmetric = !*symmetric,
        (Kind::SketchModify(Mod::Offset { mode, .. }), Turn::Symmetric) => *mode = symmetric(*mode, SYMMETRIC, before),
        (Kind::SketchModify(Mod::Offset { flip, .. }), Turn::Reverse) => *flip = !*flip,
        _ => {}
    }
    // The second side's object leaves with that side and comes back with it, as from the row.
    match second_side {
        Some(false) => d.mode_drafts.second_to_object = object_on(&d.inputs, TO_OBJECT2),
        Some(true) if d.mode_drafts.second_to_object => d.mode_drafts.object(&mut d.inputs, &mut d.active, TO_OBJECT2, true),
        _ => {}
    }
}

/// `now` turned to `symmetric`, or back to the direction it was turned on from.
fn symmetric(now: usize, symmetric: usize, before: &mut Option<usize>) -> usize {
    if now == symmetric {
        return before.take().filter(|direction| *direction != symmetric).unwrap_or(0);
    }
    *before = Some(now);
    symmetric
}

/// The side Revolve's Direction row shows: One Side, Two Sides (a second angle) or Symmetric.
pub(super) fn revolve_direction(extra: &Map<String, Value>) -> usize {
    if extra.contains_key("angle2") {
        REVOLVE_TWO_SIDES
    } else if extra.contains_key("direction") {
        REVOLVE_SYMMETRIC
    } else {
        0
    }
}

/// Choose a side of Revolve's Direction row; `second_angle` keeps Two Sides' second angle meanwhile.
pub(super) fn set_revolve_direction(extra: &mut Map<String, Value>, second_angle: &mut Option<String>, direction: usize) {
    if let Some(value) = extra.remove("angle2") {
        *second_angle = value.as_str().map(str::to_owned);
    }
    extra.remove("direction");
    match direction {
        REVOLVE_TWO_SIDES => {
            extra.insert("angle2".into(), json!(second_angle.as_deref().unwrap_or("90 deg")));
        }
        REVOLVE_SYMMETRIC => {
            extra.insert("direction".into(), json!("symmetric"));
        }
        _ => {}
    }
}
