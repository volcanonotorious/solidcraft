//! Select Every Nth Item (`select.every_nth`, #18111): the items to choose from, and every nth one
//! or a list of numbers. The view lights the items OK would leave selected, not all those picked.
use crate::dialogs::{Kind, tool_body::ToolBody};
use crate::selection::{BODIES, EDGES, FACES, SelInput, items};
use crate::{SolveApp, tool_form::Field};
use serde_json::{Value, json};
use solidcraft_engine::cmd::select_nth::{Nth, NthOrder, NthRule, every_nth};
use solidcraft_engine::doc::expr::Kind as ValueKind;
use solidcraft_engine::{Sel, Session};
use solidcraft_ui_intent::form::Quantity;

pub(crate) const COMMAND: &str = "select.every_nth";

#[derive(Clone, Debug)]
pub struct SelectNth {
    /// Keep the numbers in `numbers` instead of every nth item.
    pub listed: bool,
    pub step: String,
    pub offset: String,
    /// Numbers counted from 1, as typed: `1, 3, 4`.
    pub numbers: String,
    pub reverse: bool,
    /// What the picks and values now keep, or why they keep nothing.
    shown: Option<Shown>,
}

/// The result shown, and what it was worked out from.
#[derive(Clone, Debug)]
struct Shown {
    revision: u64,
    picks: Vec<Sel>,
    rule: Result<NthRule, String>,
    reverse: bool,
    nth: Result<Nth, String>,
}

impl Default for SelectNth {
    fn default() -> Self {
        Self { listed: false, step: "2".into(), offset: "0".into(), numbers: String::new(), reverse: false, shown: None }
    }
}

pub fn start(_: &SolveApp, id: &str) -> Option<(Kind, Vec<SelInput>)> {
    (id == COMMAND).then(|| (Kind::SelectNth(SelectNth::default()), vec![SelInput::new("ui.select_nth.items", FACES | EDGES | BODIES, true)]))
}

pub fn rows(app: &SolveApp, host: &mut impl ToolBody, k: &mut SelectNth, inputs: &[SelInput]) -> bool {
    let listed = k.listed;
    let mut fields = vec![Field::binary("nth_keep", "ui.select_nth.keep", &mut k.listed, ["ui.select_nth.regular", "ui.select_nth.listed"])];
    if listed {
        fields.push(Field::text("nth_numbers", "ui.select_nth.numbers", &mut k.numbers, "1, 3, 4").with_help(tr!(app, "ui.select_nth.numbers_tip")));
    } else {
        fields.push(
            Field::positive("nth_step", "ui.select_nth.step", &mut k.step, "")
                .with_quantity(Quantity::Unitless)
                .with_help(tr!(app, "ui.select_nth.step_tip")),
        );
        fields.push(
            Field::expr("nth_offset", "ui.select_nth.offset", &mut k.offset, "")
                .with_quantity(Quantity::Unitless)
                .with_help(tr!(app, "ui.select_nth.offset_tip")),
        );
    }
    fields.push(Field::toggle("nth_reverse", "ui.select_nth.reverse", &mut k.reverse).with_help(tr!(app, "ui.select_nth.reverse_tip")));
    let enter = host.show(fields);
    // The view was painted before these rows: paint it again for what they keep now.
    if sync(app, k, inputs) {
        host.request_repaint();
    }
    if let Some(Ok(nth)) = k.shown.as_ref().map(|shown| &shown.nth) {
        let (kept, of) = (nth.kept.len().to_string(), nth.of.to_string());
        let text = match nth.order {
            NthOrder::Ring => tr!(app, "ui.select_nth.of_ring", kept = &kept, of = &of),
            NthOrder::Row => tr!(app, "ui.select_nth.of_row", kept = &kept, of = &of),
            NthOrder::Selected => tr!(app, "ui.select_nth.of_selected", kept = &kept, of = &of),
        };
        host.show([Field::hint("nth_count", &text)]);
    }
    enter
}

/// Works out what the dialog keeps, when its picks, its values or the design changed. Whether it
/// did.
fn sync(app: &SolveApp, k: &mut SelectNth, inputs: &[SelInput]) -> bool {
    let picks = items(inputs, 0);
    let rule = rule(app, k);
    let revision = app.session.revision;
    if k.shown.as_ref().is_some_and(|s| s.revision == revision && s.reverse == k.reverse && s.rule == rule && s.picks == picks) {
        return false;
    }
    let nth = match &rule {
        Ok(rule) => every_nth(&app.session, picks, rule, k.reverse).map_err(|e| e.to_string()),
        Err(why) => Err(why.clone()),
    };
    k.shown = Some(Shown { revision, picks: picks.to_vec(), rule, reverse: k.reverse, nth });
    true
}

/// The items the dialog would leave selected; `None` while it keeps nothing, or its picks changed
/// since they were counted.
pub(crate) fn kept<'a>(k: &'a SelectNth, s: &Session, inputs: &[SelInput]) -> Option<&'a [Sel]> {
    let shown = k.shown.as_ref().filter(|shown| shown.revision == s.revision && shown.picks == items(inputs, 0))?;
    shown.nth.as_ref().ok().map(|nth| nth.kept.as_slice())
}

/// The items lit, for the view's highlight key.
pub(crate) fn lit(k: &SelectNth) -> Option<&[Sel]> {
    k.shown.as_ref()?.nth.as_ref().ok().map(|nth| nth.kept.as_slice())
}

/// The step and offset, or the list, as the command takes them.
fn rule(app: &SolveApp, k: &SelectNth) -> Result<NthRule, String> {
    if k.listed {
        let numbers = k.numbers.split([',', ';', ' ']).map(str::trim).filter(|n| !n.is_empty());
        let numbers = numbers.map(|n| n.parse::<u64>().ok().filter(|n| *n > 0)).collect::<Option<Vec<u64>>>();
        return match numbers {
            Some(numbers) if !numbers.is_empty() => Ok(NthRule::Positions(numbers)),
            _ => Err(tr!(app, "ui.select_nth.numbers_needed").to_string()),
        };
    }
    let whole = |text: &str, least: f64| {
        let value = app.session.doc.eval(text, ValueKind::Unitless).ok()?;
        let near = value.round();
        ((value - near).abs() < 1e-9 && (least..=1e9).contains(&near)).then_some(near as u64)
    };
    Ok(NthRule::Step {
        step: whole(&k.step, 1.0).ok_or_else(|| tr!(app, "ui.select_nth.step_needed").to_string())?,
        offset: whole(&k.offset, 0.0).ok_or_else(|| tr!(app, "ui.select_nth.offset_needed").to_string())?,
    })
}

pub fn commands(app: &SolveApp, k: &SelectNth, inputs: &[SelInput]) -> Result<Vec<(String, Value)>, String> {
    let picks = items(inputs, 0);
    if picks.len() < 2 {
        return Err(tr!(app, "ui.select_nth.items_needed").to_string());
    }
    let mut params = json!({"items": picks, "reverse": k.reverse});
    match rule(app, k)? {
        NthRule::Step { step, offset } => {
            params["step"] = json!(step);
            params["offset"] = json!(offset);
        }
        NthRule::Positions(numbers) => params["positions"] = json!(numbers),
    }
    Ok(vec![(COMMAND.into(), params)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::Harness;

    /// An eight-sided bar, its side faces selected from the box selection's kind of jumble: the
    /// face looking along +x first.
    fn knob() -> (Harness, Vec<Sel>) {
        let mut h = Harness::new();
        h.app.home.open = false;
        let corner = |k: usize| {
            let (a, b) = [(10, 4), (4, 10), (-4, 10), (-10, 4), (-10, -4), (-4, -10), (4, -10), (10, -4)][k % 8];
            json!([a, b])
        };
        h.app.run("sketch.create", json!({"plane": "XY", "name": "Outline"})).unwrap();
        h.app.run("sketch.line", json!({"points": (0..=8).map(corner).collect::<Vec<_>>()})).unwrap();
        h.app.run("sketch.finish", json!({})).unwrap();
        h.app.run("solid.extrude", json!({"sketch": "Outline", "distance": 8, "operation": "new", "body_name": "Knob"})).unwrap();
        // The middles of the sides round the bar, from +x.
        let sides = [[10, 0], [7, 7], [0, 10], [-7, 7], [-10, 0], [-7, -7], [0, -10], [7, -7]];
        let faces: Vec<Value> =
            [0, 5, 1, 3, 7, 2, 6, 4].iter().map(|k| json!({"type": "face", "body": "Knob", "point": [sides[*k][0], sides[*k][1], 4]})).collect();
        h.app.run("select.set", json!({"items": faces})).unwrap();
        let picks = h.app.session.selection.clone();
        assert_eq!(picks.len(), 8);
        h.call("ui.view", json!({"view": "iso"}));
        h.app.fit_view();
        h.settle();
        (h, picks)
    }

    fn form(h: &mut Harness) -> &mut SelectNth {
        match h.app.dialog.as_mut().map(|d| &mut d.kind) {
            Some(Kind::SelectNth(k)) => k,
            other => panic!("not the Every Nth dialog: {other:?}"),
        }
    }

    fn points(items: &[Sel]) -> Vec<(i64, i64)> {
        items
            .iter()
            .map(|x| if let Sel::Face { point, .. } = x { (point.x.round() as i64, point.y.round() as i64) } else { panic!("{x:?}") })
            .collect()
    }

    /// #18111: the dialog takes the selection as its items, lights only what it would keep as the
    /// values change, and OK leaves that selected, without an undo step.
    #[test]
    fn the_dialog_lights_what_it_keeps_and_ok_selects_it() {
        let (mut h, _) = knob();
        let depth = h.app.session.undo.len();
        let menu = crate::context_menu::items(&h.app, &crate::context_menu::Target::Viewport);
        assert!(menu.iter().any(|i| i.id == COMMAND && i.enabled), "the faces' menu offers it");
        h.step(&json!({"start": COMMAND})).unwrap();
        h.frames(3);
        assert_eq!(h.app.dialog.as_ref().map(|d| d.inputs[0].items.len()), Some(8), "the selection is what it chooses from");
        assert_eq!(points(&h.app.highlighted()), [(10, 0), (0, 10), (-10, 0), (0, -10)]);
        let key = h.app.dialog.as_ref().unwrap().highlight_key();
        form(&mut h).offset = "1".into();
        h.frames(3);
        assert_eq!(points(&h.app.highlighted()), [(7, 7), (-7, 7), (-7, -7), (7, -7)]);
        assert_ne!(h.app.dialog.as_ref().unwrap().highlight_key(), key, "the view paints the new faces");
        // A step the command refuses keeps the dialog open with its picks lit, and OK says why.
        form(&mut h).step = "0".into();
        h.frames(3);
        assert_eq!(h.app.highlighted().len(), 8);
        let k = form(&mut h).clone();
        assert!(commands(&h.app, &k, &h.app.dialog.as_ref().unwrap().inputs).is_err());
        form(&mut h).listed = true;
        form(&mut h).numbers = "1, 2; 4".into();
        h.frames(3);
        assert_eq!(points(&h.app.highlighted()), [(10, 0), (7, 7), (-7, 7)]);
        crate::dialogs::confirm(&mut h.app);
        h.frames(4);
        assert!(h.app.dialog.is_none(), "{:?}", h.app.dialog.as_ref().and_then(|d| d.error.clone()));
        assert_eq!(points(&h.app.session.selection), [(10, 0), (7, 7), (-7, 7)]);
        assert_eq!(h.app.session.undo.len(), depth, "selecting is not an undo step");
        // What was kept goes into the next tool.
        h.step(&json!({"start": "solid.offset_face"})).unwrap();
        h.frames(2);
        assert_eq!(h.app.dialog.as_ref().map(|d| d.inputs[0].items.len()), Some(3));
    }

    /// Cancel gives the selection back as it was, and a list that is no numbers is refused.
    #[test]
    fn cancel_gives_the_selection_back() {
        let (mut h, picks) = knob();
        h.step(&json!({"start": COMMAND})).unwrap();
        form(&mut h).listed = true;
        for wrong in ["", "one", "0", "1, -2", "1.5"] {
            form(&mut h).numbers = wrong.into();
            h.frames(2);
            let k = form(&mut h).clone();
            assert!(rule(&h.app, &k).is_err(), "{wrong:?}");
        }
        h.step(&json!({"key": "Escape"})).unwrap();
        h.frames(3);
        assert!(h.app.dialog.is_none());
        assert_eq!(h.app.session.selection, picks);
    }
}
