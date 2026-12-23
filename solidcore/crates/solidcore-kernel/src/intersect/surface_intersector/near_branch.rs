//! Not upstream (issue 37154): two intersection curves that pass each other close by, told
//! from two that cross.
//!
//! Where two surfaces have parallel normals and curve away from each other as a saddle, the
//! height of one over the other along the common normal is, to second order, `h(x) = g + Q(x)
//! / 2`: `g` the gap there and `Q` the difference of their second fundamental forms. With `g
//! = 0` the surfaces meet at the point and two intersection curves cross in it (a branch point,
//! `docs/ssi.md` §4.4). With any other `g` they do not meet there, and `h = 0` is a hyperbola:
//! two curves, each turning from the direction of one branch to that of the other. For the
//! principal values `d` and `e` of `Q`, `d` the one whose sign is not `g`'s, their vertices lie
//! `a = sqrt(2 |g| / |d|)` to either side of the point, and the curves turn there with the
//! radius `a |d| / |e|`.
//!
//! The marcher takes a point of parallel normals near its step for a branch point and goes
//! straight on through it, whatever the gap, as long as the span lies within the tolerance
//! of both surfaces. Between nearly parallel surfaces that says little about where the span
//! lies beside the curves: a web's foot 3.7e-6 off a sheet, which part at 0.008 per unit of
//! length, makes a hyperbola whose curves are 0.06 apart. A trace that went straight on had
//! changed curves, those from the other ends did not, and the pair came back with a curve
//! laid over halves of two others.
//!
//! So a point counts as a branch point only when the curves are one there within the
//! tolerance: their vertices no farther than it from the point, or their turn sharper than it.
//! Otherwise the trace keeps the point its step found, and follows its curve round the turn. The
//! two curves lie on either side of the point along the principal direction of `d`: a step from
//! one side to the other has changed curves, and one that lands on the point itself is on
//! neither. Both are taken again shorter.
//!
//! Beside such a gap the surfaces are nearly parallel, and a curve within the tolerance of both can
//! lie many times that beside the exact one. [`seed_on_found_curve`] tells a start point on a
//! curve already found from one on the other curve.
//!
//! The gap is the difference of two evaluated points, and a gap within their rounding is none:
//! where three curves of a shelled block's offsets meet, 1600 from the origin, the two points
//! came out 1e-13 to 1e-12 apart, which reads as curves 5e-6 to 8e-6 from the junction.

use crate::curve::curve::p6::DropPointCaches;
use crate::curve::curve::Curve;
use crate::error::{ignored, Result};
use crate::geom::global_solver::SolverOperation;
use crate::geom::vector2d::Point2;
use crate::geom::vector3d::{sqrt, Point3, Vec3};
use crate::kernel::Kernel;
use crate::math::{det, EFF_ZERO_SQRT};
use crate::nurbs::math::gamma;
use crate::surface::surface::p4::NoObject;

use super::p1::{
    surface_local_surface_intersect, IntersectionPointType, SrfIndex, SurfaceIntersector, TsectPnt,
};

/// The direction across the gap between the intersection curves beside `point`, a point of
/// parallel normals on both surfaces, when they pass each other there farther than `tol` from it,
/// each round a turn wider than `tol` (module docs). One curve lies on either side of `point`
/// along it. `None` when the curves cross.
///
/// Asked of a branch point and of a tangent curve: where both surfaces are straight along one
/// of the branches, the point's classification finds the other branch alone and names it a
/// tangent curve. Along a true one the surfaces part in one direction only, and their curvatures
/// in the other are equal to within the limit the classification takes (`EFF_ZERO_SQRT`):
/// `None` there, as where they do not curve apart as a saddle or a value is not finite.
pub(super) fn gap_between_branches(point: &TsectPnt, tol: f64) -> Option<Vec3> {
    if !matches!(
        point.point_type,
        IntersectionPointType::Singularity | IntersectionPointType::TangentCurve
    ) {
        return None;
    }
    let n = point.srf_norm(SrfIndex::First);
    let seed = if n.x.abs() < 0.6 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let (_, a) = (seed - n * n.dot(seed)).length_and_unit()?;
    let b = n.cross(a);
    // the second fundamental form of a surface along `n`, on the basis `(a, b)`: (aa, ab, bb)
    let form = |s: SrfIndex| -> Option<[f64; 3]> {
        let (du, dv) = (point.srf_du(s), point.srf_dv(s));
        let det = du.dot(a) * dv.dot(b) - du.dot(b) * dv.dot(a);
        if !(det.is_finite() && det != 0.0) {
            return None;
        }
        // the drops of `a` and `b` into the surface's parameters
        let pa = (dv.dot(b) / det, -du.dot(b) / det);
        let pb = (-dv.dot(a) / det, du.dot(a) / det);
        let second = [point.srf_duu(s), point.srf_duv(s), point.srf_dvv(s)].map(|d| n.dot(d));
        let [uu, uv, vv] = second;
        let of = |p: (f64, f64), q: (f64, f64)| {
            uu * p.0 * q.0 + uv * (p.0 * q.1 + p.1 * q.0) + vv * p.1 * q.1
        };
        Some([of(pa, pa), of(pa, pb), of(pb, pb)])
    };
    let ([a1, b1, c1], [a2, b2, c2]) = (form(SrfIndex::First)?, form(SrfIndex::Second)?);
    let (p1, p2) = (
        point.srf_pos(SrfIndex::First),
        point.srf_pos(SrfIndex::Second),
    );
    let gap = (p1 - p2).dot(n);
    // the rounding of the two points' coordinates
    if gap.abs() <= gamma(64) * (1.0 + p1.length() + p2.length()) {
        return None;
    }
    let (aa, ab, bb) = (a1 - a2, b1 - b2, c1 - c2);
    let mean = 0.5 * (aa + bb);
    let half = 0.5 * (aa - bb);
    let spread = sqrt(half * half + ab * ab);
    let (above, below) = (mean + spread, spread - mean);
    // a saddle: one principal value above 0, one below
    if !(above > EFF_ZERO_SQRT && below > EFF_ZERO_SQRT) {
        return None;
    }
    // the principal direction of the value above 0; the other's is square to it
    let (x, y) = if half >= 0.0 {
        (half + spread, ab)
    } else {
        (ab, spread - half)
    };
    let (d, e, across) = if gap > 0.0 {
        (below, above, b * x - a * y)
    } else {
        (above, below, a * x + b * y)
    };
    let vertex = sqrt(2.0 * gap.abs() / d);
    if !(vertex > tol && vertex * d > tol * e) {
        return None;
    }
    across.length_and_unit().map(|(_, unit)| unit)
}

/// Whether a step from `from` to `to` crossed the gap at `at` from one curve to the other,
/// `across` the direction [`gap_between_branches`] gives there.
pub(super) fn changed_curves(from: &TsectPnt, to: &TsectPnt, at: &TsectPnt, across: Vec3) -> bool {
    let side = |p: &TsectPnt| (p.crv_pos() - at.crv_pos()).dot(across);
    side(from) * side(to) < 0.0
}

/// Whether the start point `seed`, at `uvs` on the two surfaces of `si` and exact there, lies on
/// one of `curves`, the curves already found. `angle` is the angle between the surfaces at it.
///
/// A span is accepted within the tolerance of both surfaces, so it can lie `tol / sin(angle / 2)`
/// beside the exact curve: 3e-4 for a tolerance of 1e-5 at 0.06.
/// [`SurfaceIntersector::is_point_on_curve`] looks ten tolerances away, and a start point missed
/// there traced the same curve again. Within that reach, the found curve's point nearest the seed
/// is solved onto both surfaces in the plane square to the curve, which holds the seed: it comes
/// to the seed when the curve is the seed's own, and to its own place when it is another one.
///
/// A solve that fails says nothing.
///
/// # Errors
///
/// Unported dependencies and cancellations.
pub(in crate::intersect) fn seed_on_found_curve(
    si: &SurfaceIntersector<'_>,
    k: &Kernel,
    (seed, uvs): (Point3, [Point2; 2]),
    angle: f64,
    curves: &[Curve],
    caches: &mut DropPointCaches,
) -> Result<bool> {
    let tol = si.this_approx_tol_3d;
    let reach = tol / det::sin(0.5 * angle);
    if !(reach.is_finite() && reach > 10.0 * tol) {
        return Ok(false);
    }
    let [first, second] = [SrfIndex::First, SrfIndex::Second].map(|s| si.surface(s));
    let [domain1, domain2] = &si.uv_domains;
    for (i, curve) in curves.iter().enumerate() {
        let op = SolverOperation::Minimize;
        let interval = curve.natural_interval();
        let drop = curve.drop_point_in(k, &interval, seed, None, reach, None, op, caches, i);
        let Some(near) = ignored(drop)?.filter(|d| d.success && d.distance <= reach) else {
            continue;
        };
        let Some(ends) = ignored(curve.evaluate(k, near.parameter, 1, true, true))? else {
            continue;
        };
        let (Some(&at), Some(&along)) = (ends.first(), ends.get(1)) else {
            continue;
        };
        let mut guess = uvs;
        for (uv, (surface, domain)) in guess.iter_mut().zip([(first, domain1), (second, domain2)]) {
            let foot = surface.local_point_solve::<NoObject>(k, domain, op, at, *uv);
            if let Some(foot) = ignored(foot)?.filter(|f| f.found) {
                let start = &foot.solution.start;
                *uv = Point2::new(start.param(0)?, start.param(1)?);
            }
        }
        let [uv1, uv2] = guess;
        let solved = surface_local_surface_intersect(
            k,
            first,
            domain1,
            second,
            domain2,
            tol / 100.0,
            uv1,
            uv2,
            Some(along),
            None,
            false,
        );
        let Some((true, [u, v, ..])) = ignored(solved)? else {
            continue;
        };
        if ignored(first.evaluate_point(k, Point2::new(u, v)))?
            .is_some_and(|p| p.distance(seed) < tol)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::extent2d::Extent2d;
    use crate::intersect::surface_intersector::p5::do_intersection;
    use crate::nurbs::b_spline_surface::BSplineSurface;
    use crate::nurbs::math::{CPoint, NOW};
    use crate::nurbs::srf_basic::Surface as Patch;
    use crate::surface::surface::Surface;

    /// `z = b x^2 + c y^2 + k (y^2 - m x y) + g` over `|x| <= 50`, `|y| <= 5`, exactly (degree 2).
    fn sheet([b, c]: [f64; 2], k: f64, m: f64, g: f64) -> Surface {
        // the controls of a value and its square, quadratic over [-half, half]
        let controls = |half: f64| {
            [
                (-half, half * half),
                (0.0, -half * half),
                (half, half * half),
            ]
        };
        let row = |(x, xx): (f64, f64)| {
            controls(5.0)
                .map(|(y, yy)| CPoint::new(x, y, b * xx + (c + k) * yy - k * m * x * y + g, NOW))
                .to_vec()
        };
        let ends = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        let net = Patch::new(controls(50.0).map(row).to_vec(), 2, 2, ends.clone(), ends).unwrap();
        Surface::from(BSplineSurface::from_gw_nurb(&net))
    }

    fn unit() -> Extent2d {
        Extent2d::from_bounds(0.0, 0.0, 1.0, 1.0)
    }

    /// The heights part by `k (y^2 - m x y) + g`, whose principal values are `k (1 +- sqrt(1 +
    /// m^2))`: the vertices of `k (y^2 - m x y) = -g` lie `sqrt(2 |g| / |d|)` from the origin and
    /// turn with the radius `sqrt(2 |g| / |d|) |d| / |e|`. The curves count as apart below the
    /// smaller of the two, and as one crossing above it, on whichever side the gap lies.
    #[test]
    fn curves_pass_apart_only_past_the_tolerance() {
        let kernel = Kernel::default();
        let (k, m) = (0.004, 0.2);
        let root = f64::sqrt(1.0 + m * m);
        for g in [3.7e-6, -3.7e-6, 1e-9] {
            let (one, other) = (
                sheet([5e-4, -0.004], k, m, g),
                sheet([5e-4, -0.004], 0.0, 0.0, 0.0),
            );
            let si =
                SurfaceIntersector::new(&kernel, &one, &unit(), &other, &unit(), false).unwrap();
            let mut at = TsectPnt::new();
            let mid = Point2::new(0.5, 0.5);
            // the plain intersector evaluates the point and leaves its kind open
            let _ = si.compute_point_values(&kernel, [mid, mid], &mut at, None, None);
            assert!(gap_between_branches(&at, 1e-9).is_none(), "{g:e}");
            at.point_type = IntersectionPointType::Singularity;
            let (d, e) = if g > 0.0 {
                (k * (root - 1.0), k * (root + 1.0))
            } else {
                (k * (root + 1.0), k * (root - 1.0))
            };
            let vertex = f64::sqrt(2.0 * f64::abs(g) / d);
            let limit = vertex.min(vertex * d / e);
            assert!(gap_between_branches(&at, 0.999 * limit).is_some(), "{g:e}");
            assert!(gap_between_branches(&at, 1.001 * limit).is_none(), "{g:e}");
        }
    }

    /// The heights of the sheets above at the origin are 0 and `g`: with `g` under the rounding of
    /// the points (`gamma(64)`, 7.1e-15) the curves cross, though `g` alone would put them 1.1e-6
    /// from the origin.
    #[test]
    fn a_gap_within_rounding_is_none() {
        let kernel = Kernel::default();
        let apart = |g: f64| {
            let sheet = |k, g| sheet([5e-4, -0.004], k, 0.2, g);
            let (one, other) = (sheet(0.004, g), sheet(0.0, 0.0));
            let si =
                SurfaceIntersector::new(&kernel, &one, &unit(), &other, &unit(), false).unwrap();
            let mut at = TsectPnt::new();
            let mid = Point2::new(0.5, 0.5);
            let _ = si.compute_point_values(&kernel, [mid, mid], &mut at, None, None);
            at.point_type = IntersectionPointType::Singularity;
            gap_between_branches(&at, 1e-9).is_some()
        };
        assert!(!apart(-5e-15));
        assert!(apart(-5e-13));
    }

    /// Two sheets that part by `k (y^2 - m x y) + g` meet in the two branches of a hyperbola about
    /// `y = 0` and `y = m x`. With `g` below 0 they pass the origin 0.06 apart: one runs from
    /// `(-50, 0)` to `(25, 5)`, the other from `(50, 0)` to `(-25, -5)`. The first trace went
    /// straight on along `y = 0`, from one curve onto the other, and lay over half of each of the
    /// others. With `g` above 0 each curve turns back 0.3 short of the origin, from `(50, 0)` to
    /// `(25, 5)` and from `(-50, 0)` to `(-25, -5)`: a step over the origin ends on the other one.
    #[test]
    fn each_branch_of_a_near_miss_keeps_its_own_ends() {
        let kernel = Kernel::default();
        let beside = [[[-50.0, 0.0], [25.0, 5.0]], [[-25.0, -5.0], [50.0, 0.0]]];
        let behind = [[[-50.0, 0.0], [-25.0, -5.0]], [[25.0, 5.0], [50.0, 0.0]]];
        // straight along `y = 0`, and curved along it
        for (b, g, want) in [
            (0.0, -3.7e-6, beside),
            (5e-4, -3.7e-6, beside),
            (0.0, 3.7e-6, behind),
            (5e-4, 3.7e-6, behind),
        ] {
            let sheet = |k, g| sheet([b, -0.004], k, 0.2, g);
            let (one, other) = (sheet(0.004, g), sheet(0.0, 0.0));
            let found = do_intersection(
                &kernel,
                &one,
                &unit(),
                &other,
                &unit(),
                [true; 2],
                Some(1e-5),
                None,
            )
            .unwrap();
            let mut ends: Vec<[[f64; 2]; 2]> = found
                .curves_3d
                .iter()
                .map(|c| {
                    let t = c.natural_interval();
                    let mut at = [0.0, 1.0].map(|s| {
                        let p = c.evaluate_point(&kernel, t.evaluate(s)).unwrap();
                        [p.x, p.y]
                    });
                    if at[0][0] > at[1][0] {
                        at.reverse();
                    }
                    at
                })
                .collect();
            // at `x = 50` the origin's line is within the tolerance of both sheets, 9.25e-5 from the
            // curve: a start there leaves a piece that long along the side
            ends.retain(|[a, b]| (a[0] - b[0]).abs() > 1.0);
            ends.sort_by(|a, b| a[0][0].total_cmp(&b[0][0]));
            let near =
                |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-2 && (a[1] - b[1]).abs() < 1e-2;
            assert_eq!(ends.len(), 2, "{b} {g:e}: {ends:?}");
            for (got, want) in ends.iter().zip(want) {
                assert!(
                    near(got[0], want[0]) && near(got[1], want[1]),
                    "{b} {g:e}: {ends:?}"
                );
            }
        }
    }
}
