//! `select.similar` (#18103) on a plate whose radii, areas and lengths are known by hand: a
//! 100 × 60 × 10 mm box with its corner at the origin and four holes through it, of radius 4, 4,
//! 4.05 and 8 mm.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]
use std::f64::consts::PI;

use cad_geom::det::DetMath;
use serde_json::{Value, json};

use super::{SimilarBy, similar};
use crate::{Sel, Session};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    match s.execute(id, &p) {
        Ok(v) => v,
        Err(e) => panic!("{id} {p}: {e}"),
    }
}

fn refused(s: &mut Session, p: Value) -> String {
    match s.execute("select.similar", &p) {
        Ok(v) => panic!("select.similar {p} should refuse, gave {v}"),
        Err(e) => e.to_string(),
    }
}

const HOLES: [(f64, f64, f64); 4] = [(20.0, 15.0, 4.0), (20.0, 45.0, 4.0), (50.0, 15.0, 4.05), (75.0, 30.0, 8.0)];

fn plate() -> Session {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"corner": [0, 0, 0], "length": 100, "width": 60, "height": 10, "body_name": "Plate"}));
    for (x, y, r) in HOLES {
        run(&mut s, "solid.cylinder", json!({"radius": r, "height": 10, "base": [x, y, 0], "operation": "cut"}));
    }
    s
}

fn pick(s: &mut Session, kind: &str, body: &str, point: [f64; 3]) {
    run(s, "select.set", json!({"items": [{"type": kind, "body": body, "point": point}]}));
}

/// The one point every selected item is at, rounded: enough to tell the plate's parts apart.
fn points(s: &Session) -> Vec<[f64; 3]> {
    s.selection
        .iter()
        .map(|x| match x {
            Sel::Face { point, .. } | Sel::Edge { point, .. } => [point.x, point.y, point.z],
            other => panic!("not a face or an edge: {other:?}"),
        })
        .collect()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// Which holes' walls are selected, by the hole each picked point lies on.
fn holes(s: &Session) -> Vec<usize> {
    let mut found: Vec<usize> = points(s)
        .iter()
        .map(|p| {
            HOLES.iter().position(|(x, y, r)| ((p[0] - x).det_hypot(p[1] - y) - r).abs() < 1e-3).unwrap_or_else(|| panic!("{p:?} is on no hole"))
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// The two equal holes are alike; the 0.05 mm larger one joins them once the tolerance allows it,
/// and exactly there.
#[test]
fn equal_holes_are_found_by_radius_within_the_tolerance() {
    let mut s = plate();
    let history = (s.undo.len(), s.redo.len());
    pick(&mut s, "face", "Plate", [24.0, 15.0, 5.0]);
    let r = run(&mut s, "select.similar", json!({"by": "radius"}));
    assert!(near(r["value"].as_f64().unwrap(), 4.0), "{r}");
    assert_eq!(r["matched"], r["selected"]);
    assert_eq!(holes(&s), [0, 1]);
    pick(&mut s, "face", "Plate", [24.0, 15.0, 5.0]);
    run(&mut s, "select.similar", json!({"by": "radius", "tolerance": 0.049}));
    assert_eq!(holes(&s), [0, 1]);
    pick(&mut s, "face", "Plate", [24.0, 15.0, 5.0]);
    run(&mut s, "select.similar", json!({"by": "radius", "tolerance": 0.051}));
    assert_eq!(holes(&s), [0, 1, 2]);
    // The same by the area of the wall, 2πrh: 251.33 mm² at 4 mm, 254.47 mm² at 4.05 mm.
    pick(&mut s, "face", "Plate", [24.0, 15.0, 5.0]);
    let r = run(&mut s, "select.similar", json!({"by": "area", "tolerance": 3}));
    assert!((r["value"].as_f64().unwrap() - 2.0 * PI * 4.0 * 10.0).abs() < 1e-3, "{r}");
    assert_eq!(holes(&s), [0, 1]);
    pick(&mut s, "face", "Plate", [24.0, 15.0, 5.0]);
    run(&mut s, "select.similar", json!({"by": "area", "tolerance": 3.2}));
    assert_eq!(holes(&s), [0, 1, 2]);
    // A rim's radius: the top and bottom rims of the two equal holes.
    pick(&mut s, "edge", "Plate", [24.0, 15.0, 10.0]);
    let r = run(&mut s, "select.similar", json!({"by": "radius"}));
    assert_eq!((r["matched"].as_u64(), holes(&s)), (Some(4), vec![0, 1]));
    assert_eq!(history, (s.undo.len(), s.redo.len()), "a selection is no undo step");
}

/// A round's radius is a cylinder's along a straight edge and a torus's tube round a rim.
#[test]
fn a_fillet_round_a_boss_matches_one_along_an_edge() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"corner": [0, 0, 0], "length": 40, "width": 40, "height": 10, "body_name": "Block"}));
    run(&mut s, "solid.cylinder", json!({"radius": 8, "height": 10, "base": [20, 20, 10], "operation": "join"}));
    run(&mut s, "solid.fillet", json!({"edges": [[20, 0, 10]], "radius": 2}));
    run(&mut s, "solid.fillet", json!({"edges": [[28, 20, 20]], "radius": 2}));
    let half = 2.0 * std::f64::consts::FRAC_1_SQRT_2;
    pick(&mut s, "face", "Block", [20.0, 2.0 - half, 8.0 + half]);
    let r = run(&mut s, "select.similar", json!({"by": "radius"}));
    assert!(near(r["value"].as_f64().unwrap(), 2.0), "{r}");
    let heights = points(&s);
    assert!(heights.iter().any(|p| p[2] < 10.0) && heights.iter().any(|p| p[2] > 18.0), "both rounds: {heights:?}");
    assert!(heights.iter().all(|p| (8.0..=10.0).contains(&p[2]) || p[2] >= 18.0), "not the boss's own 8 mm wall: {heights:?}");
}

/// The way a face faces, faces parallel to it, and faces in its plane are three different things.
#[test]
fn normal_parallel_and_plane_tell_a_steps_faces_apart() {
    let mut s = Session::default();
    // Two 10 mm steps on a base: tops at z = 5 (twice, apart) and z = 10, the bottom at z = 0.
    run(&mut s, "solid.box", json!({"corner": [0, 0, 0], "length": 30, "width": 10, "height": 5, "body_name": "Step"}));
    run(&mut s, "solid.box", json!({"corner": [10, 0, 5], "length": 10, "width": 10, "height": 5, "operation": "join"}));
    let mut heights = |by: &str| {
        pick(&mut s, "face", "Step", [5.0, 5.0, 5.0]);
        let r = run(&mut s, "select.similar", json!({"by": by}));
        assert_eq!(r.get("value"), None, "{r}");
        let mut z: Vec<i64> = points(&s).iter().map(|p| p[2].round() as i64).collect();
        z.sort_unstable();
        z
    };
    assert_eq!(heights("normal"), [5, 5, 10]);
    assert_eq!(heights("parallel"), [0, 5, 5, 10]);
    assert_eq!(heights("plane"), [5, 5]);
    // The plane's tolerance is a distance: 5 mm takes in the planes 5 mm away.
    pick(&mut s, "face", "Step", [5.0, 5.0, 5.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "plane", "tolerance": 5}))["matched"], 4);
    // Every normal is within 90° of parallel to any other.
    pick(&mut s, "face", "Step", [5.0, 5.0, 5.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "parallel", "tolerance": 90}))["matched"], 10);
}

/// A face's perimeter counts its holes' rims but not a round face's seam; an edge's length is its
/// curve's.
#[test]
fn perimeter_and_length_are_the_exact_boundarys() {
    let mut s = plate();
    pick(&mut s, "face", "Plate", [5.0, 5.0, 10.0]);
    let r = run(&mut s, "select.similar", json!({"by": "perimeter"}));
    let rims: f64 = HOLES.iter().map(|(_, _, r)| 2.0 * PI * r).sum();
    assert!((r["value"].as_f64().unwrap() - (320.0 + rims)).abs() < 1e-6, "{r}");
    assert_eq!(r["matched"], 2, "the top and the bottom");
    let mut wall = Session::default();
    run(&mut wall, "solid.cylinder", json!({"radius": 5, "height": 20, "base": [0, 0, 0], "body_name": "Pin"}));
    pick(&mut wall, "face", "Pin", [5.0, 0.0, 10.0]);
    let r = run(&mut wall, "select.similar", json!({"by": "perimeter"}));
    assert!((r["value"].as_f64().unwrap() - 2.0 * 2.0 * PI * 5.0).abs() < 1e-6, "two rims, no seam: {r}");
    pick(&mut s, "edge", "Plate", [50.0, 0.0, 0.0]);
    let r = run(&mut s, "select.similar", json!({"by": "length"}));
    assert_eq!((r["matched"].as_u64(), near(r["value"].as_f64().unwrap(), 100.0)), (Some(4), true), "{r}");
}

/// A face's own appearance counts before its body's, and faces are selected, not bodies.
#[test]
fn faces_are_found_by_the_appearance_they_show() {
    let mut s = Session::default();
    run(&mut s, "solid.box", json!({"corner": [0, 0, 0], "length": 10, "width": 10, "height": 10, "body_name": "A"}));
    run(&mut s, "solid.box", json!({"corner": [30, 0, 0], "length": 10, "width": 10, "height": 10, "body_name": "B"}));
    run(&mut s, "appearance.assign", json!({"faces": [[5, 5, 10]], "color": "#c81e1e"}));
    run(&mut s, "appearance.assign", json!({"faces": [[35, 5, 10]], "color": "#c81e1e"}));
    pick(&mut s, "face", "A", [5.0, 5.0, 10.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "appearance"}))["matched"], 1);
    pick(&mut s, "face", "A", [5.0, 5.0, 10.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "appearance", "all_bodies": true}))["matched"], 2);
    pick(&mut s, "face", "A", [5.0, 5.0, 0.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "appearance"}))["matched"], 5);
}

/// Only the picked body is searched unless every shown one is asked for, hidden ones never; `add`
/// keeps what is selected and lists nothing twice.
#[test]
fn other_bodies_are_searched_only_when_asked_and_shown() {
    let mut s = Session::default();
    for (i, name) in ["A", "B", "C"].iter().enumerate() {
        run(&mut s, "solid.box", json!({"corner": [i * 20, 0, 0], "length": 10, "width": 10, "height": 10, "body_name": name}));
    }
    run(&mut s, "browser.visibility", json!({"items": ["C"], "visible": false}));
    pick(&mut s, "edge", "A", [5.0, 0.0, 0.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "length"}))["matched"], 12);
    pick(&mut s, "edge", "A", [5.0, 0.0, 0.0]);
    assert_eq!(run(&mut s, "select.similar", json!({"by": "length", "all_bodies": true}))["matched"], 24);
    run(&mut s, "select.set", json!({"items": [{"type": "body", "name": "B"}, {"type": "edge", "body": "A", "point": [4, 0, 0]}]}));
    let r = run(&mut s, "select.similar", json!({"by": "length", "add": true}));
    assert_eq!((r["selected"].as_u64(), r["matched"].as_u64()), (Some(13), Some(12)));
}

/// One measuring serves every tolerance, so what the window previews is what the command selects.
#[test]
fn the_previewed_matches_are_the_commands() {
    let mut s = plate();
    pick(&mut s, "face", "Plate", [24.0, 15.0, 5.0]);
    let seed = s.selection[0].clone();
    let found = similar(&s, &seed, SimilarBy::Radius, false).unwrap();
    for tolerance in [0.0, 0.01, 0.06, 5.0] {
        let previewed: Vec<Sel> = found.within(tolerance).cloned().collect();
        s.selection = vec![seed.clone()];
        run(&mut s, "select.similar", json!({"by": "radius", "tolerance": tolerance}));
        assert_eq!(s.selection, previewed, "at {tolerance}");
        assert!(!previewed.is_empty(), "the pick itself always matches");
    }
}

#[test]
fn a_call_it_cannot_answer_is_refused_and_keeps_the_selection() {
    let mut s = plate();
    assert!(refused(&mut s, json!({"by": "area"})).contains("select a face or an edge"));
    pick(&mut s, "face", "Plate", [5.0, 5.0, 10.0]);
    let selected = s.selection.clone();
    let history = (s.undo.len(), s.redo.len());
    for (params, why) in [
        (json!({"by": "radius"}), "has no radius"),
        (json!({"by": "length"}), "faces are not compared by length"),
        (json!({"by": "area", "body": "Plate", "edge": 0}), "edges are not compared by area"),
        (json!({"by": "area", "tolerance": -1}), "`tolerance` must be"),
        (json!({"by": "normal", "tolerance": 91}), "`tolerance` must be"),
        (json!({"by": "appearance", "tolerance": 1}), "takes no tolerance"),
        (json!({"by": "area", "body": "Plate", "face": 0, "edge": 0}), "not both"),
        (json!({"by": "area", "face": 0}), "give `body`"),
        (json!({"by": "area", "body": "Plate"}), "give `body`"),
        (json!({"by": "area", "body": "Missing", "face": 0}), "no body"),
        (json!({"by": "area", "body": "Plate", "face": 100_000}), "has no face"),
        (json!({"by": "length", "body": "Plate", "edge": 100_000}), "has no edge"),
    ] {
        let said = refused(&mut s, params.clone());
        assert!(said.contains(why), "{params}: {said}");
        assert_eq!(s.selection, selected, "{params}");
    }
    for params in
        [json!({}), json!({"by": "colour"}), json!({"by": "area", "tolerance": "1"}), json!({"by": "area", "extra": 1}), json!([]), Value::Null]
    {
        refused(&mut s, params);
        assert_eq!(s.selection, selected);
    }
    assert_eq!(history, (s.undo.len(), s.redo.len()));
}
