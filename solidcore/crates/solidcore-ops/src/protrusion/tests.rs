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
use solidcore_record::{Loop2, Plane, Region2, Seg2, Vec2};
use std::f64::consts::PI;

const SMOOTH: f64 = PI / 180.0;

fn join(a: Body, b: Body) -> Body {
    boolean(a, b, BooleanOp::Union).unwrap().unwrap()
}

fn cut(a: Body, b: Body) -> Body {
    boolean(a, b, BooleanOp::Subtract).unwrap().unwrap()
}

/// A plate 60 × 40 × 10 from the origin.
fn plate() -> Body {
    make_box([0.0; 3], [60.0, 40.0, 10.0]).unwrap()
}

fn face_at(record: &Brep, p: [f64; 3]) -> usize {
    let at = Query::new(record).faces_at(Vec3::new(p[0], p[1], p[2]), 1e-6);
    assert_eq!(at.len(), 1, "one face at {p:?}: {at:?}");
    at[0].1
}

fn faces_at(record: &Brep, points: &[[f64; 3]]) -> Vec<usize> {
    let mut faces: Vec<usize> = points.iter().map(|p| face_at(record, *p)).collect();
    faces.sort_unstable();
    faces
}

/// The faces at `faces` are one protrusion, standing on those at `bases`, from each of them.
fn gives(record: &Brep, faces: &[[f64; 3]], bases: &[[f64; 3]]) {
    let expected = Protrusion {
        faces: faces_at(record, faces),
        bases: faces_at(record, bases),
    };
    for p in faces {
        let got = protrusion(record, face_at(record, *p), SMOOTH);
        assert_eq!(got.as_ref(), Some(&expected), "from {p:?}");
    }
}

fn none_at(record: &Brep, at: &[[f64; 3]]) {
    for p in at {
        let got = protrusion(record, face_at(record, *p), SMOOTH);
        assert_eq!(got, None, "from {p:?}");
    }
}

/// A boss is its four sides and its top; the plate under it is on none, and neither is a face
/// that is not there or one asked about with an angle that is no angle.
#[test]
fn a_boss_is_its_sides_and_its_top() {
    let boss = make_box([10.0, 10.0, 10.0], [20.0, 15.0, 7.0]).unwrap();
    let (record, _) = join(plate(), boss).to_record().unwrap();
    let faces = [
        [10.0, 17.0, 13.0],
        [30.0, 17.0, 13.0],
        [20.0, 10.0, 13.0],
        [20.0, 25.0, 13.0],
        [20.0, 17.0, 17.0],
    ];
    gives(&record, &faces, &[[2.0, 2.0, 10.0]]);
    none_at(
        &record,
        &[[2.0, 2.0, 10.0], [2.0, 2.0, 0.0], [0.0, 20.0, 5.0]],
    );
    assert_eq!(protrusion(&record, usize::MAX, SMOOTH), None);
    assert_eq!(protrusion(&record, faces.len(), f64::NAN), None);
}

/// Some files hold a round wall as two halves. Its foot fillet is then two halves as well, which
/// run on into each other: neither is a base of the other, and both go with the boss.
#[test]
fn a_boss_held_in_halves_is_one_protrusion_with_its_foot_fillet() {
    let half = |start: f64| Seg2::Arc {
        center: Vec2::new(30.0, 20.0),
        radius: 8.0,
        start,
        sweep: PI,
    };
    let round = Region2 {
        outer: Loop2 {
            segs: vec![half(0.0), half(PI)],
        },
        holes: Vec::new(),
    };
    let boss = extrude_planar_regions(&Plane::XY, &[round], 10.0, 25.0).unwrap();
    let body = join(plate(), boss);
    let (record, order) = body.to_record().unwrap();
    let query = Query::new(&record);
    let foot: Vec<usize> = [[30.0, 28.0, 10.0], [30.0, 12.0, 10.0]]
        .iter()
        .map(|p| {
            let p = Vec3::new(p[0], p[1], p[2]);
            let near = |e: &usize| query.edge_distance(*e, p, 1e-6).is_some_and(|d| d < 1e-6);
            (0..record.edges.len()).find(near).unwrap()
        })
        .collect();
    assert_ne!(foot[0], foot[1], "the wall is held in halves");
    blend_ordered(
        &body,
        &order,
        Blend::Round,
        &foot,
        &[2.0, 2.0],
        &[],
        Corners::Filled,
        BlendOptions::default(),
    )
    .unwrap();
    let (record, _) = body.to_record().unwrap();
    // The fillet is centred 10 from the axis, at Z 12.
    let (r, z) = (10.0 - 2.0_f64.sqrt(), 12.0 - 2.0_f64.sqrt());
    let faces = [
        [30.0, 28.0, 20.0],
        [30.0, 12.0, 20.0],
        [30.0, 20.0 + r, z],
        [30.0, 20.0 - r, z],
        [30.0, 20.0, 25.0],
    ];
    gives(&record, &faces, &[[2.0, 2.0, 10.0]]);
    none_at(&record, &[[2.0, 2.0, 10.0]]);
}

/// A ring standing on the plate is its two walls and its top, not the plate's face inside it.
#[test]
fn a_ring_is_its_two_walls_and_its_top() {
    let cylinder = |r: f64, z: f64, h: f64| make_cylinder([30.0, 20.0, z], r, h).unwrap();
    let ring = cut(cylinder(8.0, 10.0, 6.0), cylinder(5.0, 9.0, 8.0));
    let (record, _) = join(plate(), ring).to_record().unwrap();
    let faces = [[38.0, 20.0, 13.0], [35.0, 20.0, 13.0], [36.5, 20.0, 16.0]];
    gives(&record, &faces, &[[2.0, 2.0, 10.0]]);
    none_at(&record, &[[30.0, 20.0, 10.0], [2.0, 2.0, 10.0]]);
}

/// A rib against a round boss goes with it, and the plate still stands on neither: the boss comes
/// up through its top.
#[test]
fn a_boss_with_a_rib_is_one_protrusion_and_the_plate_is_none() {
    let boss = make_cylinder([20.0, 20.0, 10.0], 6.0, 15.0).unwrap();
    let rib = make_box([24.0, 19.0, 10.0], [10.0, 2.0, 8.0]).unwrap();
    let (record, _) = join(join(plate(), boss), rib).to_record().unwrap();
    let faces = [
        [14.0, 20.0, 12.0],
        [20.0, 20.0, 25.0],
        [30.0, 19.0, 14.0],
        [30.0, 21.0, 14.0],
        [34.0, 20.0, 14.0],
        [30.0, 20.0, 18.0],
    ];
    gives(&record, &faces, &[[2.0, 2.0, 10.0]]);
    none_at(&record, &[[2.0, 2.0, 10.0], [0.0, 20.0, 5.0]]);
}

/// A boss that hangs over the plate's side stands on its top. Its end there is off the side as
/// well, and gives the boss still, not only what is off both.
#[test]
fn a_boss_that_hangs_over_the_plate_s_side_is_whole_from_its_end() {
    let boss = make_box([50.0, 10.0, 10.0], [20.0, 10.0, 6.0]).unwrap();
    let (record, _) = join(plate(), boss).to_record().unwrap();
    let faces = [
        [70.0, 15.0, 13.0],
        [50.0, 15.0, 13.0],
        [55.0, 10.0, 13.0],
        [55.0, 20.0, 13.0],
        [55.0, 15.0, 16.0],
    ];
    gives(&record, &faces, &[[2.0, 2.0, 10.0]]);
}
