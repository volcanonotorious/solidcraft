#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use solidcraft_kernel::{BoolOp, boolean, box_solid, cylinder, fillet, sphere};

use super::*;

fn v(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3::new(x, y, z)
}

fn cut(a: &Body, b: &Body) -> Body {
    boolean(a, b, BoolOp::Cut).unwrap().unwrap()
}

/// A plate 60 x 40 x 20 from the origin.
fn plate() -> Body {
    box_solid(Vec3::ZERO, v(60., 40., 20.)).unwrap()
}

/// `body` drilled down z at (x, y) from z = 30 to `floor`.
fn drilled(body: &Body, [x, y]: [f64; 2], radius: f64, floor: f64) -> Body {
    cut(body, &cylinder(v(x, y, floor), Vec3::Z, radius, 30.0 - floor).unwrap())
}

/// Each hole's surfaces, its diameters and its depth, in micrometres, in a fixed order.
fn read(body: &Body) -> Vec<(String, Vec<i64>, i64)> {
    let um = |x: f64| (x * 1e3).round() as i64;
    let mut out: Vec<_> = holes(body)
        .unwrap()
        .into_iter()
        .map(|h| {
            let mut kinds: Vec<&str> = h
                .faces
                .iter()
                .map(|f| match face_surface(body, *f) {
                    Some(FaceSurface::Plane { .. }) => "plane",
                    Some(FaceSurface::Cylinder { .. }) => "cylinder",
                    Some(FaceSurface::Cone { .. }) => "cone",
                    Some(FaceSurface::Sphere { .. }) => "sphere",
                    Some(FaceSurface::Torus { .. }) => "torus",
                    None => "other",
                })
                .collect();
            kinds.sort_unstable();
            // A wall may be one face or two halves.
            kinds.dedup_by(|a, b| a == b && *a == "cylinder");
            (kinds.join(" "), h.diameters.iter().map(|d| um(*d)).collect(), um(h.depth))
        })
        .collect();
    out.sort();
    out
}

fn hole(kinds: &str, diameters: &[i64], depth: i64) -> (String, Vec<i64>, i64) {
    (kinds.into(), diameters.to_vec(), depth)
}

/// A through hole is its wall; a flat-bottomed one has its floor too. The faces a hole opens on,
/// and a boss, are never part of one.
#[test]
fn a_through_hole_is_its_wall_and_a_blind_one_has_its_floor() {
    let body = drilled(&drilled(&plate(), [15., 20.], 3.0, -5.0), [40., 20.], 4.0, 8.0);
    let boss = cylinder(v(28., 20., 20.), Vec3::Z, 3.0, 5.0).unwrap();
    let body = boolean(&body, &boss, BoolOp::Union).unwrap().unwrap();
    assert_eq!(read(&body), [hole("cylinder", &[6000], 20_000), hole("cylinder plane", &[8000], 12_000)]);
}

/// A counterbore, the hole under it and the step between them are one hole, and so are two
/// counterbores with one hole between them, whichever bore is walked first.
#[test]
fn a_counterbore_and_its_hole_are_one_hole() {
    let one = drilled(&drilled(&plate(), [15., 20.], 3.0, -5.0), [15., 20.], 6.0, 14.0);
    assert_eq!(read(&one), [hole("cylinder plane", &[6000, 12_000], 20_000)]);
    let both = cut(&one, &cylinder(v(15., 20., -5.), Vec3::Z, 7.0, 9.0).unwrap());
    assert_eq!(read(&both), [hole("cylinder plane plane", &[6000, 12_000, 14_000], 20_000)]);
}

/// Bolt holes in a round recess's floor are holes of their own, and the recess keeps its floor.
#[test]
fn bolt_holes_in_a_recess_stay_apart() {
    let mut body = drilled(&plate(), [30., 20.], 15.0, 12.0);
    for x in [20., 40.] {
        body = drilled(&body, [x, 20.], 2.0, -5.0);
    }
    assert_eq!(read(&body), [hole("cylinder", &[4000], 12_000), hole("cylinder", &[4000], 12_000), hole("cylinder plane", &[30_000], 8000)]);
}

/// Two holes that cross are two holes.
#[test]
fn crossing_holes_stay_apart() {
    let body = drilled(&plate(), [30., 20.], 5.0, -5.0);
    let body = cut(&body, &cylinder(v(-5., 20., 10.), Vec3::X, 3.0, 35.0).unwrap());
    let read = read(&body);
    assert_eq!(read.iter().map(|h| h.1.clone()).collect::<Vec<_>>(), [[6000], [10_000]], "{read:?}");
    assert!(read.iter().all(|h| h.0 == "cylinder"), "{read:?}");
}

/// The end of a round bar round its bore is not the bore's: its outer loop is the bar's.
#[test]
fn a_tube_s_ends_and_outside_are_not_its_bore() {
    let tube = cut(&cylinder(Vec3::ZERO, Vec3::Z, 10.0, 20.0).unwrap(), &cylinder(v(0., 0., -5.), Vec3::Z, 6.0, 30.0).unwrap());
    assert_eq!(read(&tube), [hole("cylinder", &[12_000], 20_000)]);
}

/// A ball end is part of its hole; the hollow a hole opens into, and the ball it is drilled
/// in, are not.
#[test]
fn a_ball_end_belongs_and_a_hollow_ball_does_not() {
    let body = drilled(&plate(), [30., 20.], 4.0, 8.0);
    let body = cut(&body, &sphere(v(30., 20., 8.), 4.0).unwrap());
    assert_eq!(read(&body), [hole("cylinder sphere", &[8000], 12_000)]);

    let ball = cut(&sphere(Vec3::ZERO, 20.0).unwrap(), &sphere(Vec3::ZERO, 12.0).unwrap());
    let ball = cut(&ball, &cylinder(Vec3::ZERO, Vec3::Z, 3.0, 30.0).unwrap());
    let read = read(&ball);
    assert_eq!(read.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["cylinder"], "{read:?}");
}

/// The rounds of a hole's rim and of its floor's corner are part of it.
#[test]
fn a_hole_s_own_rounds_belong() {
    let body = drilled(&plate(), [30., 20.], 6.0, 8.0);
    let body = fillet(&body, &[v(36., 20., 20.)], 1.0).unwrap();
    let body = fillet(&body, &[v(36., 20., 8.)], 2.0).unwrap();
    // The walls reach from the floor's round to the rim's: 20 - 8 - 1 - 2.
    assert_eq!(read(&body), [hole("cylinder plane torus torus", &[12_000], 9000)]);
}

/// Holes are the same size when their diameters are, whatever their depths.
#[test]
fn the_same_size_is_the_same_diameters() {
    let body = drilled(&drilled(&plate(), [10., 20.], 3.0, -5.0), [25., 20.], 3.0, 8.0);
    let body = drilled(&drilled(&body, [45., 20.], 3.0, -5.0), [45., 20.], 6.0, 14.0);
    let holes = holes(&body).unwrap();
    let (plain, stepped): (Vec<&Hole>, Vec<&Hole>) = holes.iter().partition(|h| h.diameters.len() == 1);
    assert_eq!((plain.len(), stepped.len()), (2, 1));
    assert!(plain[0].same_size(plain[1]) && !plain[0].same_size(stepped[0]));
}
