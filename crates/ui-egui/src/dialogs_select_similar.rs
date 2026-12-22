//! Select Similar (`select.similar`, #18103): pick a face or an edge, choose what the others are
//! compared by and how close they must be. The matches are lit in the view and counted while the
//! choices change, and OK selects them. Everything is measured and compared by the engine
//! ([`similar`]), once per pick and attribute and beside the window; a new tolerance only sorts
//! that list again.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use solidcraft_engine::cmd::select_similar::{Similar, SimilarBy, similar};
use solidcraft_engine::doc::expr::Kind as ValueKind;
use solidcraft_engine::{Sel, Session};
use solidcraft_ui_text::tr_by_id;

use crate::SolveApp;
use crate::dialogs::Kind;
use crate::dialogs::tool_body::ToolBody;
use crate::selection::{EDGES, FACES, SelInput};
use crate::tool_form::Field;

pub const COMMAND: &str = "select.similar";

/// What the measured list belongs to: the design and what it shows, the pick and the choices.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    design: (String, usize, u64),
    pick: Sel,
    by: SimilarBy,
    all_bodies: bool,
}

/// How long a frame waits for a comparison: nearly all are done by then, and show at once.
const AT_ONCE: Duration = Duration::from_millis(30);

/// A comparison being measured beside the window. Dropped once another one is wanted.
#[derive(Clone, Debug)]
struct Measuring {
    of: Of,
    reply: Arc<Mutex<Receiver<Option<Similar>>>>,
}

#[derive(Clone, Debug)]
pub struct SelectSimilar {
    by: SimilarBy,
    /// The person chose `by`: it stays for the next pick, where that pick has it.
    chosen: bool,
    /// The pick is new and its first comparison has not come back.
    new_pick: bool,
    /// Each attribute's own tolerance, as typed.
    tolerances: BTreeMap<&'static str, String>,
    all_bodies: bool,
    /// The last measured comparison. `None` in it: this pick has no such attribute.
    measured: Option<(Of, Option<Arc<Similar>>)>,
    measuring: Option<Measuring>,
    /// What the tolerance leaves of it, lit in the view.
    matches: Vec<Sel>,
    /// The tolerance `matches` was sorted with; `None` once it is to be sorted again.
    sorted: Option<f64>,
}

pub fn start(app: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == COMMAND).then(|| {
        let tolerances = SimilarBy::FACE.into_iter().chain(SimilarBy::EDGE).filter_map(|by| Some((by.word(), usual_tolerance(app, by)?))).collect();
        let state = SelectSimilar {
            by: SimilarBy::Radius,
            chosen: false,
            new_pick: false,
            tolerances,
            all_bodies: false,
            measured: None,
            measuring: None,
            matches: Vec::new(),
            sorted: None,
        };
        (Kind::SelectSimilar(Box::new(state)), vec![SelInput::new("select_similar.pick", FACES | EDGES, false)])
    })
}

/// The unit kind `by`'s tolerance is typed in.
fn unit_kind(by: SimilarBy) -> ValueKind {
    match by {
        SimilarBy::Area => ValueKind::Area,
        SimilarBy::Normal | SimilarBy::Parallel => ValueKind::Angle,
        _ => ValueKind::Length,
    }
}

/// The engine's own tolerance for `by`, written in the design's unit.
fn usual_tolerance(app: &SolveApp, by: SimilarBy) -> Option<String> {
    let (usual, _) = by.tolerance()?;
    let doc = &app.session.doc;
    Some(match unit_kind(by) {
        ValueKind::Angle => format!("{usual} deg"),
        // 0.1 mm² is a number with many zeros in inches, so an inch design starts at a round one.
        ValueKind::Area if matches!(crate::length_input::unit(doc), "in" | "ft") => "0.0002 in²".into(),
        ValueKind::Area => format!("{usual} mm²"),
        _ => crate::length_input::default(doc, &usual.to_string()),
    })
}

/// The message id of an attribute's name: the one the rest of the app names it with, where there
/// is one, as a second message with the same English text would take over its label elsewhere.
fn name(by: SimilarBy) -> &'static str {
    match by {
        SimilarBy::Radius => "Radius",
        SimilarBy::Area => "Area",
        SimilarBy::Perimeter => "measure.perimeter",
        SimilarBy::Normal => "select_similar.by_normal",
        SimilarBy::Parallel => "ui.parallel",
        SimilarBy::Plane => "select_similar.by_plane",
        SimilarBy::Length => "Length",
        SimilarBy::Appearance => "cmd.appearance_assign",
    }
}

/// What the picked face or edge can be compared by.
fn choices(pick: Option<&Sel>) -> &'static [SimilarBy] {
    if matches!(pick, Some(Sel::Edge { .. })) { &SimilarBy::EDGE } else { &SimilarBy::FACE }
}

fn picked(inputs: &[SelInput]) -> Option<&Sel> {
    crate::selection::items(inputs, 0).first()
}

impl SelectSimilar {
    /// The faces or edges OK selects, the pick among them; empty until something is picked.
    pub fn matches(&self) -> &[Sel] {
        &self.matches
    }

    /// The tolerance in the engine's unit: mm, mm² or degrees. `None`: not a value it takes.
    fn tolerance(&self, app: &SolveApp) -> Option<f64> {
        let Some((_, most)) = self.by.tolerance() else { return Some(0.0) };
        let kind = unit_kind(self.by);
        let value = crate::length_input::eval(&app.session.doc, self.tolerances.get(self.by.word())?, kind).ok()?;
        let value = if kind == ValueKind::Angle { value.to_degrees() } else { value };
        (0.0..=most).contains(&value).then_some(value)
    }

    /// Measure again when the pick, the choices or the design changed. The work runs on a copy of
    /// the design beside the window (the areas of a part with hundreds of faces take a while);
    /// what it measures is kept with the bodies, so OK does not measure it again.
    fn measure(&mut self, s: &Session, pick: &Sel) {
        let (id, doc, model) = crate::dialogs::measured_design(s);
        // Which bodies are shown matters only when they are all compared.
        let of =
            Of { design: (id, doc, if self.all_bodies { s.revision } else { model }), pick: pick.clone(), by: self.by, all_bodies: self.all_bodies };
        if self.measured.as_ref().is_some_and(|(was, _)| *was == of) {
            self.measuring = None;
            return;
        }
        let asked = self.measuring.as_ref().is_some_and(|m| m.of == of);
        if !asked {
            (self.measured, self.sorted) = (None, None);
            let (send, reply) = channel();
            let (copy, wanted) = (s.scratch(), of.clone());
            let started = crate::worker::spawn_with_main_stack("select similar", move || {
                // Nobody listens once another comparison is wanted.
                let _ = send.send(similar(&copy, &wanted.pick, wanted.by, wanted.all_bodies).ok());
            });
            if started.is_err() {
                // No threads (the web build): measured here.
                self.keep(of, similar(s, pick, self.by, self.all_bodies).ok());
                return;
            }
            self.measuring = Some(Measuring { of: of.clone(), reply: Arc::new(Mutex::new(reply)) });
        }
        let Some(reply) = self.measuring.as_ref().map(|m| m.reply.clone()) else { return };
        let Ok(reply) = reply.lock() else { return };
        let wait = if asked { Duration::ZERO } else { AT_ONCE };
        match reply.recv_timeout(wait) {
            Ok(found) => self.keep(of, found),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => self.keep(of, None),
        }
    }

    fn keep(&mut self, of: Of, found: Option<Similar>) {
        self.measured = Some((of, found.map(Arc::new)));
        (self.measuring, self.sorted) = (None, None);
    }

    /// Whether a comparison is still being measured.
    pub fn busy(&self) -> bool {
        self.measuring.is_some()
    }

    fn found(&self) -> Option<&Similar> {
        self.measured.as_ref()?.1.as_deref()
    }
}

/// Keep the matches in step with the pick, the choices and the design. Whether they changed.
pub fn update(app: &SolveApp, k: &mut SelectSimilar, inputs: &[SelInput]) -> bool {
    let Some(pick) = picked(inputs) else {
        (k.measured, k.measuring, k.sorted) = (None, None, None);
        return !std::mem::take(&mut k.matches).is_empty();
    };
    let last = k.measured.as_ref().map(|(of, _)| of).or(k.measuring.as_ref().map(|m| &m.of));
    if last.is_none_or(|of| of.pick != *pick) {
        k.new_pick = true;
        if !k.chosen {
            k.by = SimilarBy::usual(&app.session, pick).unwrap_or(k.by);
        }
    }
    k.measure(&app.session, pick);
    // The attribute chosen for the last pick may be one this pick does not have.
    if !k.busy()
        && std::mem::take(&mut k.new_pick)
        && k.found().is_none()
        && let Some(usual) = SimilarBy::usual(&app.session, pick)
    {
        (k.by, k.chosen) = (usual, false);
        k.measure(&app.session, pick);
    }
    if k.busy() {
        return !std::mem::take(&mut k.matches).is_empty();
    }
    let tolerance = k.tolerance(app);
    if tolerance.is_some() && tolerance == k.sorted {
        return false;
    }
    let matches = match (k.found(), tolerance) {
        (Some(found), Some(tolerance)) => found.within(tolerance).cloned().collect(),
        _ => Vec::new(),
    };
    k.sorted = tolerance;
    let changed = matches != k.matches;
    k.matches = matches;
    changed
}

pub fn rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut SelectSimilar, inputs: &[SelInput]) -> bool {
    let pick = picked(inputs);
    let list = choices(pick);
    let names: Vec<&str> = list.iter().map(|by| tr_by_id(name(*by))).collect();
    let was = list.iter().position(|by| *by == k.by).unwrap_or(0);
    let mut selected = was;
    let all_bodies = k.all_bodies;
    host.show([Field::choice("by", tr!("select_similar.by"), &mut selected, &names)
        .with_help(tr!("select_similar.by_help"))
        .target("dialog:similar:by")]);
    if selected != was
        && let Some(by) = list.get(selected)
    {
        (k.by, k.chosen) = (*by, true);
    }
    let word = k.by.word();
    let mut enter = false;
    if let Some(typed) = k.tolerances.get_mut(word) {
        enter = host.show([Field::expr("tolerance", tr!("Tolerance"), typed, "")
            .with_help(tr!("select_similar.tolerance_help"))
            .target("dialog:similar:tolerance")]);
    }
    host.show([Field::toggle("all_bodies", tr!("ui.drawing_panel.shows_all"), &mut k.all_bodies)
        .with_help(tr!("select_similar.all_bodies_help"))
        .target("dialog:similar:all_bodies")]);
    // The choices just made count in this frame, and the view lights them in the next one.
    if update(app, k, inputs) || selected != was || k.all_bodies != all_bodies {
        host.request_repaint();
    }
    if pick.is_none() {
        return enter;
    }
    if k.busy() {
        host.show([Field::status("measuring", tr!("ui.properties.measuring"))]);
        host.request_frame_after(AT_ONCE);
        return enter;
    }
    let Some(found) = k.found() else {
        host.show([Field::status("none", tr!("select_similar.not_here"))]);
        return enter;
    };
    if k.tolerance(app).is_none() {
        host.show([Field::status("bad_tolerance", tr!("select_similar.bad_tolerance"))]);
        return enter;
    }
    let power = if k.by == SimilarBy::Area { 2 } else { 1 };
    let value = found.value.map(|v| crate::prefs::show_measure(app, v, power, false));
    let count = k.matches.len().to_string();
    let mut fields = Vec::new();
    if let Some(value) = &value {
        fields.push(Field::value("value", tr!("select_similar.picked_value"), value));
    }
    fields.push(Field::value("matches", tr!("select_similar.matches"), &count).target("dialog:similar:matches"));
    host.show(fields);
    enter
}

/// The command OK runs.
pub fn commands(app: &SolveApp, k: &SelectSimilar, inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let (body, key, index) = match picked(inputs) {
        Some(Sel::Face { body, index, .. }) => (body, "face", index),
        Some(Sel::Edge { body, index, .. }) => (body, "edge", index),
        _ => return Err(tr!("select_similar.need_pick").into()),
    };
    if k.busy() {
        return Err(tr!("ui.properties.measuring").into());
    }
    if k.found().is_none() {
        return Err(tr!("select_similar.not_here").into());
    }
    let tolerance = k.tolerance(app).ok_or_else(|| tr!("select_similar.bad_tolerance").to_string())?;
    let mut params = json!({"by": k.by.word(), "body": body, key: index, "all_bodies": k.all_bodies});
    if k.by.tolerance().is_some() {
        params["tolerance"] = json!(tolerance);
    }
    Ok(vec![(COMMAND.to_string(), params)])
}

pub fn run(app: &mut SolveApp, k: &SelectSimilar, inputs: &[SelInput]) -> Result<(), String> {
    for (id, params) in commands(app, k, inputs)? {
        app.run(&id, params)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_menu::{Target, items};
    use crate::scenario::Harness;

    /// A 100 × 60 × 10 mm plate with holes of radius 4, 4, 4.05 and 8 mm, and a second body, a
    /// 10 mm cube with a hole of radius 4.
    fn plate() -> Harness {
        let mut h = Harness::new();
        h.app.home.open = false;
        h.app.run("solid.box", json!({"length": 100, "width": 60, "height": 10, "body_name": "Plate"})).unwrap();
        for (x, y, r) in [(20.0, 15.0, 4.0), (20.0, 45.0, 4.0), (50.0, 15.0, 4.05), (75.0, 30.0, 8.0)] {
            h.app.run("solid.cylinder", json!({"radius": r, "height": 10, "base": [x, y, 0], "operation": "cut"})).unwrap();
        }
        h.app
            .run("solid.box", json!({"corner": [120, 0, 0], "length": 10, "width": 10, "height": 10, "operation": "new", "body_name": "Cube"}))
            .unwrap();
        h.app.run("solid.cylinder", json!({"radius": 4, "height": 10, "base": [125, 5, 0], "operation": "cut"})).unwrap();
        h.app.cam.set_view(solidcraft_viewport::StandardView::Top);
        h.settle();
        h
    }

    fn select(h: &mut Harness, kind: &str, point: [f64; 3]) {
        h.app.run("select.set", json!({"items": [{"type": kind, "body": "Plate", "point": point}]})).unwrap();
    }

    fn state(h: &Harness) -> &SelectSimilar {
        match h.app.dialog.as_ref().map(|d| &d.kind) {
            Some(Kind::SelectSimilar(k)) => k,
            _ => panic!("Select Similar is not open: {:?}", h.app.status),
        }
    }

    fn edit(h: &mut Harness, change: impl FnOnce(&mut SelectSimilar)) {
        match h.app.dialog.as_mut().map(|d| &mut d.kind) {
            Some(Kind::SelectSimilar(k)) => change(k),
            _ => panic!("Select Similar is not open"),
        }
        h.frames(3);
    }

    /// Opened on a selected hole, the dialog compares by radius and lights the equal hole; a wider
    /// tolerance lights the 0.05 mm larger one too, and OK selects exactly what was lit.
    #[test]
    fn the_matches_are_lit_while_the_tolerance_changes_and_ok_selects_them() {
        let mut h = plate();
        select(&mut h, "face", [24.0, 15.0, 5.0]);
        let steps = h.app.session.doc.features.len();
        h.app.start(COMMAND);
        h.settle();
        assert_eq!((state(&h).by, state(&h).matches().len()), (SimilarBy::Radius, 2));
        assert_eq!(h.app.highlighted(), state(&h).matches(), "the matches are lit, the pick once");
        h.step(&json!({"click": {"handle": "dialog:similar:tolerance"}, "double": true})).unwrap();
        h.step(&json!({"key": "A", "cmd": true})).unwrap();
        h.step(&json!({"text": "0.06"})).unwrap();
        h.step(&json!({"key": "Tab"})).unwrap();
        h.settle();
        assert_eq!(state(&h).matches().len(), 3);
        let lit = h.app.highlighted();
        h.step(&json!({"click": {"handle": "dialog:ok"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().and_then(|d| d.error.clone()));
        assert_eq!(h.app.session.selection, lit);
        assert_eq!(h.app.session.doc.features.len(), steps, "the design is as it was");
    }

    /// Choosing another attribute in the list compares by it, with that attribute's own tolerance;
    /// All bodies takes in the other body's hole.
    #[test]
    fn the_attribute_and_the_bodies_are_chosen_in_the_dialog() {
        let mut h = plate();
        select(&mut h, "face", [24.0, 15.0, 5.0]);
        h.app.start(COMMAND);
        h.settle();
        h.step(&json!({"click": {"handle": "dialog:similar:all_bodies"}})).unwrap();
        h.settle();
        assert_eq!(state(&h).matches().len(), 3, "two holes in the plate and one in the cube");
        h.step(&json!({"click": {"handle": "dialog:similar:by"}})).unwrap();
        h.step(&json!({"widget": "Perimeter"})).unwrap();
        h.settle();
        assert_eq!(state(&h).by, SimilarBy::Perimeter);
        assert_eq!(state(&h).tolerances["perimeter"], "0.01 mm");
        // Two rims of radius 4 round each wall: the same three.
        assert_eq!(state(&h).matches().len(), 3);
        // A direction is not something a round wall has: the dialog says so and OK waits.
        edit(&mut h, |k| (k.by, k.chosen) = (SimilarBy::Normal, true));
        h.settle();
        assert!(state(&h).matches().is_empty());
        assert_eq!(crate::scenario::count_of("dialog:ok:enabled"), Some(0.0));
        // A tolerance that is not a value keeps OK waiting too.
        edit(&mut h, |k| {
            k.by = SimilarBy::Radius;
            k.tolerances.insert("radius", "-1".into());
        });
        h.settle();
        assert!(state(&h).matches().is_empty());
        assert_eq!(crate::scenario::count_of("dialog:ok:enabled"), Some(0.0));
    }

    /// A pick made in the dialog brings the attribute that suits it, and one the person chose
    /// stays where the new pick has it. Cancel gives back the selection the dialog started with.
    #[test]
    fn a_new_pick_brings_its_own_attribute_and_cancel_restores_the_selection() {
        let mut h = plate();
        select(&mut h, "edge", [50.0, 0.0, 10.0]);
        let before = h.app.session.selection.clone();
        h.app.start(COMMAND);
        h.settle();
        // The plate's four 100 mm edges.
        assert_eq!((state(&h).by, state(&h).matches().len()), (SimilarBy::Length, 4));
        h.step(&json!({"click": {"world": [50, 40, 10]}})).unwrap();
        h.settle();
        assert_eq!((state(&h).by, state(&h).matches().len()), (SimilarBy::Area, 2), "the plate's top and bottom");
        edit(&mut h, |k| (k.by, k.chosen) = (SimilarBy::Plane, true));
        h.settle();
        assert_eq!(state(&h).matches().len(), 1);
        h.step(&json!({"click": {"world": [121.0, 1.0, 10]}})).unwrap();
        h.settle();
        assert_eq!(state(&h).by, SimilarBy::Plane, "the chosen attribute stays");
        h.step(&json!({"click": {"handle": "dialog:cancel"}})).unwrap();
        h.settle();
        assert!(h.app.dialog.is_none());
        assert_eq!(h.app.session.selection, before);
    }

    /// An inch design writes the tolerances in inches.
    #[test]
    fn an_inch_design_starts_with_inch_tolerances() {
        let mut h = Harness::new();
        h.app.run("document.units", json!({"units": "in"})).unwrap();
        h.app.start(COMMAND);
        h.settle();
        let k = state(&h);
        assert_eq!((k.tolerances["radius"].as_str(), k.tolerances["area"].as_str()), ("0.0005 in", "0.0002 in²"));
        for by in SimilarBy::FACE.into_iter().chain(SimilarBy::EDGE) {
            let k = SelectSimilar { by, ..k.clone() };
            assert!(k.tolerance(&h.app).is_some(), "{by:?}");
        }
    }

    /// While a comparison is measured beside the window the dialog says so, lights nothing and OK
    /// waits; another choice drops it, and its answer is not taken for the new one's.
    #[test]
    fn ok_waits_while_a_comparison_is_measured() {
        let mut h = plate();
        select(&mut h, "face", [50.0, 40.0, 10.0]);
        h.app.start(COMMAND);
        h.settle();
        assert_eq!((state(&h).by, state(&h).matches().len()), (SimilarBy::Area, 2));
        let (answer, reply) = channel();
        let measured = state(&h).measured.clone().unwrap();
        edit(&mut h, |k| {
            k.measured = None;
            k.measuring = Some(Measuring { of: measured.0.clone(), reply: Arc::new(Mutex::new(reply)) });
        });
        assert!(state(&h).busy() && state(&h).matches().is_empty());
        assert_eq!(crate::scenario::count_of("dialog:ok:enabled"), Some(0.0));
        answer.send(measured.1.as_deref().cloned()).unwrap();
        h.frames(2);
        assert_eq!((state(&h).busy(), state(&h).matches().len()), (false, 2));
        assert_eq!(crate::scenario::count_of("dialog:ok:enabled"), Some(1.0));
        // One that never answers, and then the attribute changes.
        let (_answer, reply) = channel();
        edit(&mut h, |k| {
            k.measured = None;
            k.measuring = Some(Measuring { of: measured.0.clone(), reply: Arc::new(Mutex::new(reply)) });
        });
        edit(&mut h, |k| (k.by, k.chosen) = (SimilarBy::Plane, true));
        h.settle();
        assert_eq!((state(&h).by, state(&h).busy(), state(&h).matches().len()), (SimilarBy::Plane, false, 1));
    }

    #[test]
    fn the_face_and_edge_menus_offer_it() {
        let mut h = plate();
        for (kind, point) in [("face", [24.0, 15.0, 5.0]), ("edge", [50.0, 0.0, 10.0])] {
            select(&mut h, kind, point);
            let menu = items(&h.app, &Target::Viewport);
            let item = menu.iter().find(|i| i.id == COMMAND).unwrap_or_else(|| panic!("no Select Similar for a {kind}"));
            assert!(item.enabled);
            crate::context_menu::run_item(&mut h.app, item, egui::pos2(0.0, 0.0));
            h.settle();
            assert!(!state(&h).matches().is_empty(), "{kind}");
            crate::dialogs::cancel(&mut h.app);
        }
    }
}
