//! `select.protrusion` (#18101): which faces it selects from one face of a boss, rib or wing, and
//! what it refuses. Every face is named by a point on it, worked out from the solid's dimensions.

use serde_json::Value;
use solidcraft_derive::json;

use crate::{Sel, Session};

type Point = [f64; 3];

fn run(s: &mut Session, id: &str, params: Value) -> Value {
    s.execute(id, &params).unwrap_or_else(|e| panic!("{id} {params}: {e}"))
}

/// The box from `corner`, `size` long, wide and high, joined to or cut from what is there.
fn block(s: &mut Session, corner: Point, size: Point, operation: &str) {
    run(
        s,
        "solid.box",
        json!({"corner": corner, "length": size[0], "width": size[1], "height": size[2], "operation": operation, "body_name": "Part"}),
    );
}

/// The cylinder standing on `base` along Z, joined to or cut from what is there.
fn round(s: &mut Session, base: Point, radius: f64, height: f64, operation: &str) {
    run(s, "solid.cylinder", json!({"radius": radius, "height": height, "base": base, "axis": "Z", "operation": operation, "body_name": "Part"}));
}

/// A 40 × 40 × 5 plate, its top at Z 5.
fn plate() -> Session {
    let mut s = Session::default();
    block(&mut s, [0.0, 0.0, 0.0], [40.0, 40.0, 5.0], "new");
    s
}

fn face_at(s: &mut Session, p: Point) -> u64 {
    run(s, "select.set", json!({"items": [{"type": "face", "body": "Part", "point": p}]}));
    match s.selection.as_slice() {
        [Sel::Face { index, .. }] => *index as u64,
        other => panic!("{p:?}: {other:?}"),
    }
}

fn faces_at(s: &mut Session, points: &[Point]) -> Vec<u64> {
    let mut faces: Vec<u64> = points.iter().map(|p| face_at(s, *p)).collect();
    faces.sort_unstable();
    faces.dedup();
    assert_eq!(faces.len(), points.len(), "each point is on a face of its own");
    faces
}

/// From each point of `picks`, the protrusion is exactly the faces at `faces`, standing on those
/// at `base`, and they are what is selected.
fn gives(s: &mut Session, picks: &[Point], faces: &[Point], base: &[Point]) {
    let (faces, base) = (faces_at(s, faces), faces_at(s, base));
    for pick in picks {
        face_at(s, *pick);
        let r = run(s, "select.protrusion", json!({}));
        assert_eq!((&r["faces"], &r["base"]), (&json!(faces), &json!(base)), "from {pick:?}: {r}");
        assert_eq!(r["selected"], faces.len(), "{r}");
        let mut selected: Vec<u64> =
            s.selection.iter().filter_map(|x| if let Sel::Face { index, .. } = x { Some(*index as u64) } else { None }).collect();
        selected.sort_unstable();
        assert_eq!(selected, faces, "from {pick:?}");
    }
}

/// From each point of `picks` the command is refused, and the picked face stays selected.
fn refuses(s: &mut Session, picks: &[Point]) {
    for pick in picks {
        face_at(s, *pick);
        let before = s.selection.clone();
        let refused = s.execute("select.protrusion", &json!({}));
        assert!(refused.as_ref().is_err_and(|e| e.to_string().contains("not on a boss, rib or wing")), "from {pick:?}: {refused:?}");
        assert_eq!(s.selection, before);
    }
}

/// The issue's two criteria: a boss on a flat base gives its side and top faces, not the base.
#[test]
fn a_boss_on_a_plate_gives_its_sides_and_top_without_the_plate() {
    let mut s = plate();
    block(&mut s, [10.0, 10.0, 5.0], [10.0, 8.0, 12.0], "join");
    let boss = [[10.0, 14.0, 9.0], [20.0, 14.0, 9.0], [15.0, 10.0, 9.0], [15.0, 18.0, 9.0], [15.0, 14.0, 17.0]];
    gives(&mut s, &boss, &boss, &[[2.0, 2.0, 5.0]]);
    refuses(&mut s, &[[2.0, 2.0, 5.0], [20.0, 20.0, 0.0], [0.0, 20.0, 2.0]]);

    // A round boss taller than the plate is wide.
    let mut s = plate();
    round(&mut s, [20.0, 20.0, 5.0], 6.0, 90.0, "join");
    let boss = [[26.0, 20.0, 30.0], [20.0, 20.0, 95.0]];
    gives(&mut s, &boss, &boss, &[[2.0, 2.0, 5.0]]);
    refuses(&mut s, &[[2.0, 2.0, 5.0]]);
}

/// The fillet round the foot goes with the boss, from the fillet too, as do its rounded top edge
/// and a blind hole in it.
#[test]
fn a_foot_fillet_and_a_blind_hole_go_with_the_boss() {
    let mut s = plate();
    round(&mut s, [20.0, 20.0, 5.0], 8.0, 15.0, "join");
    round(&mut s, [20.0, 20.0, 12.0], 3.0, 8.0, "cut");
    run(&mut s, "solid.fillet", json!({"edges": [[28, 20, 5]], "radius": 2}));
    run(&mut s, "solid.fillet", json!({"edges": [[28, 20, 20]], "radius": 1}));
    let d = std::f64::consts::FRAC_1_SQRT_2;
    let boss = [
        [28.0, 20.0, 12.0],
        // The foot's R2 round is centred at (30, 7), the top edge's R1 round at (27, 19).
        [30.0 - 2.0 * d, 20.0, 7.0 - 2.0 * d],
        [27.0 + d, 20.0, 19.0 + d],
        [25.0, 20.0, 20.0],
        [23.0, 20.0, 15.0],
        [20.0, 20.0, 12.0],
    ];
    gives(&mut s, &boss, &boss, &[[2.0, 2.0, 5.0]]);
    refuses(&mut s, &[[2.0, 2.0, 5.0]]);
}

/// A hole bored on through the plate is the plate's as much as the boss's: left out, and nothing
/// past it is reached.
#[test]
fn a_hole_through_boss_and_plate_is_left_out() {
    let mut s = plate();
    round(&mut s, [20.0, 20.0, 5.0], 8.0, 15.0, "join");
    round(&mut s, [20.0, 20.0, 0.0], 3.0, 20.0, "cut");
    let boss = [[28.0, 20.0, 12.0], [25.0, 20.0, 20.0]];
    gives(&mut s, &boss, &boss, &[[2.0, 2.0, 5.0]]);
    refuses(&mut s, &[[23.0, 20.0, 10.0], [20.0, 2.0, 0.0]]);
}

/// Of two stacked bosses the upper one's faces give the upper one, the lower one's give both,
/// round or square.
#[test]
fn stacked_bosses_are_taken_from_the_picked_one_up() {
    let mut s = plate();
    round(&mut s, [20.0, 20.0, 5.0], 10.0, 6.0, "join");
    round(&mut s, [20.0, 20.0, 11.0], 5.0, 6.0, "join");
    let (upper, lower) = ([[25.0, 20.0, 14.0], [20.0, 20.0, 17.0]], [[30.0, 20.0, 8.0], [28.0, 20.0, 11.0]]);
    gives(&mut s, &upper, &upper, &[lower[1]]);
    gives(&mut s, &lower, &[upper, lower].concat(), &[[2.0, 2.0, 5.0]]);

    let mut s = plate();
    block(&mut s, [10.0, 10.0, 5.0], [20.0, 20.0, 6.0], "join");
    block(&mut s, [15.0, 15.0, 11.0], [10.0, 10.0, 6.0], "join");
    let upper = [[15.0, 20.0, 14.0], [25.0, 20.0, 14.0], [20.0, 15.0, 14.0], [20.0, 25.0, 14.0], [20.0, 20.0, 17.0]];
    let lower = [[10.0, 20.0, 8.0], [30.0, 20.0, 8.0], [20.0, 10.0, 8.0], [20.0, 30.0, 8.0], [12.0, 12.0, 11.0]];
    gives(&mut s, &upper, &upper, &[lower[4]]);
    gives(&mut s, &lower, &[upper, lower].concat(), &[[2.0, 2.0, 5.0]]);
}

/// A cross-shaped boss has inside corners of its own between its arms: a pick on any arm still
/// gives all twelve sides and the top.
#[test]
fn a_cross_shaped_boss_is_one_protrusion() {
    let mut s = plate();
    block(&mut s, [5.0, 15.0, 5.0], [30.0, 10.0, 8.0], "join");
    block(&mut s, [15.0, 5.0, 5.0], [10.0, 30.0, 8.0], "join");
    let z = 9.0;
    let cross = [
        [5.0, 20.0, z],
        [35.0, 20.0, z],
        [20.0, 5.0, z],
        [20.0, 35.0, z],
        [10.0, 15.0, z],
        [10.0, 25.0, z],
        [30.0, 15.0, z],
        [30.0, 25.0, z],
        [15.0, 10.0, z],
        [25.0, 10.0, z],
        [15.0, 30.0, z],
        [25.0, 30.0, z],
        [20.0, 20.0, 13.0],
    ];
    gives(&mut s, &cross, &cross, &[[2.0, 2.0, 5.0]]);
}

/// A rib as long as the plate is wide shares its two ends with the plate's sides: it gives its two
/// long sides and its top, from either.
#[test]
fn a_rib_flush_with_the_plate_gives_the_faces_that_are_its_own() {
    let mut s = plate();
    block(&mut s, [18.0, 0.0, 5.0], [4.0, 40.0, 10.0], "join");
    let rib = [[18.0, 20.0, 10.0], [22.0, 20.0, 10.0], [20.0, 20.0, 15.0]];
    gives(&mut s, &rib, &rib, &[[2.0, 2.0, 5.0], [38.0, 2.0, 5.0]]);
}

/// A gusset between a plate and a wall stands on both: its two flanks and its slope, without the
/// wall, which stands on the plate as well.
#[test]
fn a_gusset_between_two_walls_is_taken_alone() {
    let mut s = plate();
    block(&mut s, [0.0, 0.0, 5.0], [5.0, 40.0, 25.0], "join");
    block(&mut s, [5.0, 18.0, 5.0], [15.0, 4.0, 15.0], "join");
    // The block's far upper edge cut back 14 of its 15: a slope from (20, 6) to (6, 20).
    run(&mut s, "solid.chamfer", json!({"edges": [[20, 20, 20]], "distance": 14}));
    let gusset = [[8.0, 18.0, 8.0], [8.0, 22.0, 8.0], [13.0, 20.0, 13.0], [20.0, 20.0, 5.5], [5.5, 20.0, 20.0]];
    gives(&mut s, &gusset, &gusset, &[[30.0, 5.0, 5.0], [5.0, 5.0, 20.0]]);
}

/// A branch on a round bar stands on a curved face, and a collar on a shaft on two; a dome that
/// does not come out below the plate is a protrusion of one face.
#[test]
fn a_protrusion_may_stand_on_a_curved_face_or_be_one() {
    let mut s = Session::default();
    run(&mut s, "solid.cylinder", json!({"radius": 10, "height": 60, "base": [0, 0, 0], "axis": "X", "body_name": "Part"}));
    round(&mut s, [30.0, 0.0, 0.0], 4.0, 25.0, "join");
    let branch = [[34.0, 0.0, 18.0], [30.0, 0.0, 25.0]];
    gives(&mut s, &branch, &branch, &[[10.0, 0.0, 10.0]]);

    let mut s = Session::default();
    round(&mut s, [0.0, 0.0, 0.0], 5.0, 40.0, "new");
    round(&mut s, [0.0, 0.0, 18.0], 9.0, 4.0, "join");
    let collar = [[9.0, 0.0, 20.0], [7.0, 0.0, 18.0], [7.0, 0.0, 22.0]];
    gives(&mut s, &collar[..1], &collar, &[[5.0, 0.0, 10.0], [5.0, 0.0, 30.0]]);

    let mut s = plate();
    run(&mut s, "solid.sphere", json!({"radius": 4, "center": [20, 20, 5], "operation": "join"}));
    let dome = [[20.0, 20.0, 9.0]];
    refuses(&mut s, &[[2.0, 2.0, 5.0]]);
    gives(&mut s, &dome, &dome, &[[2.0, 2.0, 5.0]]);
}

/// Nothing stands out of a plain box, a pocket or a hole; a boss on a pocket's floor does.
#[test]
fn a_box_a_pocket_and_a_hole_are_no_protrusion() {
    let mut s = plate();
    refuses(&mut s, &[[20.0, 20.0, 5.0], [0.0, 20.0, 2.0]]);
    block(&mut s, [5.0, 5.0, 2.0], [20.0, 20.0, 3.0], "cut");
    round(&mut s, [32.0, 32.0, 1.0], 3.0, 4.0, "cut");
    let floor = [8.0, 8.0, 2.0];
    refuses(&mut s, &[[2.0, 2.0, 5.0], floor, [5.0, 15.0, 3.0], [15.0, 25.0, 3.0], [35.0, 32.0, 3.0], [32.0, 32.0, 1.0]]);
    // A hole through the pocket's floor turns outside corners up in it, but none that stand out.
    round(&mut s, [10.0, 20.0, 0.0], 2.0, 2.0, "cut");
    refuses(&mut s, &[floor, [5.0, 15.0, 3.0], [12.0, 20.0, 1.0]]);
    // An island, lower than the pocket is deep.
    block(&mut s, [14.0, 10.0, 2.0], [6.0, 6.0, 2.0], "join");
    let island = [[14.0, 13.0, 3.0], [20.0, 13.0, 3.0], [17.0, 10.0, 3.0], [17.0, 16.0, 3.0], [17.0, 13.0, 4.0]];
    gives(&mut s, &island, &island, &[floor]);
    refuses(&mut s, &[[2.0, 2.0, 5.0], floor, [5.0, 15.0, 3.0]]);
}

/// The face can be named, `add` keeps what is selected as it was picked, a bad call is refused with
/// the selection as it was, and selecting is no undo step.
#[test]
fn the_call_names_a_face_adds_and_refuses_what_it_cannot_read() {
    let mut s = plate();
    assert!(s.execute("select.protrusion", &json!({})).is_err(), "nothing selected");
    round(&mut s, [20.0, 20.0, 5.0], 6.0, 10.0, "join");
    run(&mut s, "solid.box", json!({"corner": [60, 0, 0], "length": 5, "width": 5, "height": 5, "operation": "new", "body_name": "Other"}));
    let boss = [[26.0, 20.0, 10.0], [20.0, 20.0, 15.0]];
    let faces = faces_at(&mut s, &boss);
    let history = (s.undo.len(), s.redo.len());

    run(&mut s, "select.clear", json!({}));
    let r = run(&mut s, "select.protrusion", json!({"body": "Part", "face": faces[0]}));
    assert_eq!((&r["selected"], &r["body"], &r["faces"]), (&json!(2), &json!("Part"), &json!(faces)));

    // Picked off its middle, the side stays at the point it was picked at, once.
    run(&mut s, "select.set", json!({"items": [{"type": "body", "name": "Other"}, {"type": "face", "body": "Part", "point": [20, 26, 7]}]}));
    let picked = s.selection.clone();
    assert_eq!(run(&mut s, "select.protrusion", json!({"add": true}))["selected"], 3);
    assert_eq!(s.selection[..2], picked[..]);
    assert_eq!(run(&mut s, "select.protrusion", json!({"body": "Part", "face": faces[0], "add": true}))["selected"], 3);

    let selected = s.selection.clone();
    for params in [
        json!({"body": "Part"}),
        json!({"face": faces[0]}),
        json!({"body": "Missing", "face": 0}),
        json!({"body": "Part", "face": u64::MAX}),
        json!({"body": "Part", "face": -1}),
        json!({"body": "Other", "face": 0}),
        json!({"body": "Part", "face": faces[0], "extra": true}),
        json!([]),
    ] {
        assert!(s.execute("select.protrusion", &params).is_err(), "{params}");
        assert_eq!(s.selection, selected, "{params}");
    }
    assert_eq!(history, (s.undo.len(), s.redo.len()));

    // A surface body has no material for a face to stand out of.
    run(&mut s, "sketch.create", json!({"plane": "XY", "name": "Square"}));
    run(&mut s, "sketch.rectangle.two_point", json!({"p0": [80, 0], "p1": [90, 10]}));
    run(&mut s, "sketch.finish", json!({}));
    run(&mut s, "surface.extrude", json!({"sketch": "Square", "distance": "10 mm", "name": "Tube", "body_name": "Tube"}));
    let e = s.execute("select.protrusion", &json!({"body": "Tube", "face": 0})).unwrap_err().to_string();
    assert!(e.contains("surface body"), "{e}");
}
