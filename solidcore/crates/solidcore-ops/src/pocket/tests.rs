#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::float_arithmetic,
    clippy::disallowed_methods
)] // test helpers: shapes from hand-set numbers

use super::*;
use crate::blend::{blend_ordered, Blend, BlendOptions, Corners};
use crate::body::{make_box, make_cylinder, Body};
use crate::boolean::{boolean, BooleanOp};
use crate::prism::extrude_planar_regions;
use solidcore_record::{Loop2, Plane, Region2, Seg2, Vec2, Vec3};
use std::f64::consts::PI;

const SMOOTH: f64 = PI / 180.0;

fn cut(a: Body, b: Body) -> Body {
    boolean(a, b, BooleanOp::Subtract).unwrap().unwrap()
}

fn join(a: Body, b: Body) -> Body {
    boolean(a, b, BooleanOp::Union).unwrap().unwrap()
}

/// A plate 60 × 40 × 10 from the origin.
fn plate() -> Body {
    make_box([0.0; 3], [60.0, 40.0, 10.0]).unwrap()
}

/// `outline` cut through the plate's whole thickness, or down to `bottom`.
fn plate_cut(outline: Loop2, bottom: f64) -> Body {
    let region = Region2 {
        outer: outline,
        holes: Vec::new(),
    };
    cut(
        plate(),
        extrude_planar_regions(&Plane::XY, &[region], bottom, 11.0).unwrap(),
    )
}

fn face_at(record: &Brep, p: [f64; 3]) -> usize {
    let at = Query::new(record).faces_at(Vec3::new(p[0], p[1], p[2]), 1e-6);
    assert_eq!(at.len(), 1, "one face at {p:?}: {at:?}");
    at[0].1
}

/// The pocket at `p`: it holds the faces at `within`, as many as `count`, and every one of them
/// gives the same pocket.
fn holds(record: &Brep, count: usize, within: &[[f64; 3]]) {
    let first = pocket_faces(record, face_at(record, within[0]), SMOOTH);
    let faces = first.clone().unwrap_or_default();
    assert_eq!(faces.len(), count, "{first:?}");
    for p in within {
        assert!(faces.contains(&face_at(record, *p)), "{p:?} in {faces:?}");
    }
    for f in &faces {
        assert_eq!(pocket_faces(record, *f, SMOOTH), first, "from face {f}");
    }
}

fn none_at(record: &Brep, at: &[[f64; 3]]) {
    for p in at {
        assert_eq!(
            pocket_faces(record, face_at(record, *p), SMOOTH),
            None,
            "{p:?}"
        );
    }
}

/// `body` with the edges whose middles are at `at` rounded.
fn rounded(body: Body, at: &[[f64; 3]], radius: f64) -> Body {
    let (record, order) = body.to_record().unwrap();
    let query = Query::new(&record);
    let edges: Vec<usize> = at
        .iter()
        .map(|p| {
            let p = Vec3::new(p[0], p[1], p[2]);
            (0..record.edges.len())
                .find(|&e| query.edge_distance(e, p, 1e-6).is_some_and(|d| d < 1e-6))
                .unwrap()
        })
        .collect();
    let sizes = vec![radius; edges.len()];
    blend_ordered(
        &body,
        &order,
        Blend::Round,
        &edges,
        &sizes,
        &[],
        Corners::Filled,
        BlendOptions::default(),
    )
    .unwrap();
    body
}

/// A blind pocket is its four walls and its floor; the plate's own faces are in none.
#[test]
fn a_blind_pocket_is_its_walls_and_its_floor() {
    let body = cut(
        plate(),
        make_box([10.0, 10.0, 4.0], [20.0, 15.0, 7.0]).unwrap(),
    );
    let (record, _) = body.to_record().unwrap();
    holds(&record, 5, &[[20.0, 15.0, 4.0], [10.0, 15.0, 7.0]]);
    none_at(
        &record,
        &[[2.0, 2.0, 10.0], [2.0, 2.0, 0.0], [0.0, 20.0, 5.0]],
    );
    assert_eq!(pocket_faces(&record, usize::MAX, SMOOTH), None);
    assert_eq!(pocket_faces(&record, 0, f64::NAN), None);
}

/// A window through the plate is its four walls. One with outside corners, a T (eight walls), is
/// found past them, and so is a kidney's inner bend, which only outside bends join to its ends.
#[test]
fn a_window_is_all_its_walls_past_outside_corners_and_bends() {
    let window = cut(
        plate(),
        make_box([10.0, 10.0, -1.0], [20.0, 15.0, 12.0]).unwrap(),
    );
    let (record, _) = window.to_record().unwrap();
    holds(&record, 4, &[[20.0, 10.0, 5.0], [10.0, 15.0, 5.0]]);

    let tee = [
        [10.0, 25.0],
        [10.0, 20.0],
        [18.0, 20.0],
        [18.0, 8.0],
        [24.0, 8.0],
        [24.0, 20.0],
        [32.0, 20.0],
        [32.0, 25.0],
    ]
    .map(|[x, y]| Vec2::new(x, y));
    let (record, _) = plate_cut(Loop2::polygon(&tee), -1.0).to_record().unwrap();
    holds(&record, 8, &[[21.0, 8.0, 5.0], [14.0, 20.0, 5.0]]);

    // Round (30, 10) from 0 to 180 degrees between radii 8 and 14, its ends half circles.
    let arc = |x: f64, radius: f64, start: f64, sweep: f64| Seg2::Arc {
        center: Vec2::new(x, 10.0),
        radius,
        start,
        sweep,
    };
    let kidney = Loop2 {
        segs: vec![
            arc(30.0, 14.0, 0.0, PI),
            arc(19.0, 3.0, PI, PI),
            arc(30.0, 8.0, PI, -PI),
            arc(41.0, 3.0, PI, PI),
        ],
    };
    let (record, _) = plate_cut(kidney, -1.0).to_record().unwrap();
    holds(
        &record,
        4,
        &[[30.0, 24.0, 5.0], [30.0, 18.0, 5.0], [19.0, 7.0, 5.0]],
    );
}

/// Inside rounds belong to the pocket, its rounded mouth does not: four walls, the floor, four
/// upright rounds, and round the floor four rounds and four corners.
#[test]
fn inside_rounds_are_in_the_pocket_and_a_rounded_mouth_is_not() {
    let body = cut(
        plate(),
        make_box([10.0, 10.0, 4.0], [20.0, 15.0, 7.0]).unwrap(),
    );
    let upright =
        [[10.0, 10.0], [30.0, 10.0], [30.0, 25.0], [10.0, 25.0]].map(|[x, y]| [x, y, 7.0]);
    let body = rounded(body, &upright, 3.0);
    let (record, _) = body.to_record().unwrap();
    holds(&record, 9, &[[20.0, 15.0, 4.0], [10.0, 15.0, 7.0]]);
    // The floor's outline runs on tangentially, so one round chain takes it; then the mouth's.
    let ring = |z: f64| {
        let c = 3.0 * (1.0 - 0.5_f64.sqrt());
        [
            [20.0, 10.0, z],
            [30.0, 17.0, z],
            [20.0, 25.0, z],
            [10.0, 17.0, z],
            [10.0 + c, 10.0 + c, z],
            [30.0 - c, 10.0 + c, z],
            [30.0 - c, 25.0 - c, z],
            [10.0 + c, 25.0 - c, z],
        ]
    };
    let body = rounded(body, &ring(4.0), 1.0);
    let (record, _) = body.to_record().unwrap();
    holds(&record, 17, &[[20.0, 15.0, 4.0], [10.0, 17.0, 7.0]]);
    let body = rounded(body, &ring(10.0), 1.0);
    let (record, _) = body.to_record().unwrap();
    holds(&record, 17, &[[20.0, 15.0, 4.0], [10.0, 17.0, 7.0]]);
}

/// A boss, its foot rounded or not, is no pocket, nor is the plate it stands on; standing in a
/// pocket its side is one of the pocket's walls.
#[test]
fn a_boss_is_no_pocket_unless_it_stands_in_one() {
    let boss = |z: f64, h: f64| make_cylinder([20.0, 17.0, z], 3.0, h).unwrap();
    let body = join(plate(), boss(10.0, 6.0));
    let (record, _) = body.to_record().unwrap();
    none_at(
        &record,
        &[[2.0, 2.0, 10.0], [17.0, 17.0, 13.0], [20.0, 17.0, 16.0]],
    );
    let (record, _) = rounded(body, &[[17.0, 17.0, 10.0]], 1.0)
        .to_record()
        .unwrap();
    none_at(&record, &[[2.0, 2.0, 10.0], [17.0, 17.0, 13.0]]);

    let pocket = cut(
        plate(),
        make_box([10.0, 10.0, 4.0], [20.0, 15.0, 7.0]).unwrap(),
    );
    let (record, _) = join(pocket, boss(4.0, 4.0)).to_record().unwrap();
    holds(&record, 6, &[[12.0, 12.0, 4.0], [17.0, 17.0, 6.0]]);
    none_at(&record, &[[20.0, 17.0, 8.0]]);
}

/// Round features: a hole through, a counterbore (its bore and shoulder, the hole below apart), a
/// ring groove in a face, and a groove round a shaft; a shaft and its shoulder are none.
#[test]
fn round_pockets_and_grooves_are_found_and_shafts_are_not() {
    let cylinder = |r: f64, z: f64, h: f64| make_cylinder([30.0, 20.0, z], r, h).unwrap();
    let body = cut(
        cut(plate(), cylinder(3.0, -1.0, 12.0)),
        cylinder(8.0, 6.0, 5.0),
    );
    let (record, _) = body.to_record().unwrap();
    holds(&record, 2, &[[22.0, 20.0, 8.0], [25.0, 20.0, 6.0]]);
    holds(&record, 1, &[[27.0, 20.0, 3.0]]);

    let ring = cut(cylinder(8.0, 6.0, 5.0), cylinder(5.0, 5.0, 7.0));
    let (record, _) = cut(plate(), ring).to_record().unwrap();
    holds(
        &record,
        3,
        &[[22.0, 20.0, 8.0], [25.0, 20.0, 8.0], [23.5, 20.0, 6.0]],
    );
    none_at(&record, &[[30.0, 20.0, 10.0]]);

    let ring = cut(cylinder(9.0, 10.0, 4.0), cylinder(5.0, 9.0, 6.0));
    let (record, _) = cut(cylinder(8.0, 0.0, 30.0), ring).to_record().unwrap();
    holds(
        &record,
        3,
        &[[25.0, 20.0, 12.0], [23.5, 20.0, 10.0], [23.5, 20.0, 14.0]],
    );
    none_at(&record, &[[22.0, 20.0, 5.0], [30.0, 20.0, 30.0]]);

    let (record, _) = join(cylinder(8.0, 0.0, 10.0), cylinder(5.0, 10.0, 10.0))
        .to_record()
        .unwrap();
    none_at(
        &record,
        &[[22.0, 20.0, 5.0], [23.5, 20.0, 10.0], [25.0, 20.0, 15.0]],
    );
}

/// A window in a tube's wall and a step along a plate's side.
#[test]
fn a_tube_s_window_and_a_step_are_pockets() {
    let tube = cut(
        make_cylinder([0.0; 3], 20.0, 60.0).unwrap(),
        make_cylinder([0.0, 0.0, -1.0], 15.0, 62.0).unwrap(),
    );
    let body = cut(
        tube,
        make_box([10.0, -4.0, 20.0], [15.0, 8.0, 12.0]).unwrap(),
    );
    let (record, _) = body.to_record().unwrap();
    holds(&record, 4, &[[17.0, -4.0, 26.0], [17.0, 0.0, 20.0]]);
    none_at(&record, &[[-20.0, 0.0, 5.0]]);

    let body = cut(
        plate(),
        make_box([-1.0, -1.0, 6.0], [62.0, 11.0, 5.0]).unwrap(),
    );
    let (record, _) = body.to_record().unwrap();
    holds(&record, 2, &[[30.0, 5.0, 6.0], [30.0, 10.0, 8.0]]);
}
