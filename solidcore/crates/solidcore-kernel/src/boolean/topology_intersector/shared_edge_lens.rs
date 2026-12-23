//! Not upstream (issue 36677): where two faces of a pair meet along an
//! edge they share, a surface/surface curve of the pair that leaves the edge and comes back
//! to it over a strip too narrow to tell the two faces apart is no event: the faces meet
//! there in the edge, and the curve's interval is dropped from the pair before any edge or
//! vertex definition is made of it ([`drop_lenses_beside_shared_edges`]).
//!
//! **The case.** Half a body is joined to its mirror image. The two halves touch in the
//! mirror plane, over the coincident faces B and B', and an edge E of B is the same edge as
//! E' of B'. Across E lies a wall A of the one half, across E' its mirror image A'. The walls
//! meet the mirror plane at a few degrees, so A and A' meet each other along E at twice that
//! angle. E lies on A only within its tolerance, and across so flat a crossing that error
//! grows by one over the sine of the angle: the curve C in which the surfaces of A and A'
//! really cross lies beside E, up to 1.2e-4 from it for an edge tolerance of 1e-5, and comes
//! back to E where the error passes through zero.
//!
//! **What went wrong.** C's intervals away from E are classified inside both walls, past the
//! band of E, so each was imprinted beside E, which the pair (B, B') imprints whole. E and C
//! then bound a sliver on A and another on A', lens-shaped, of two edges each. The two
//! slivers lie within the tolerance of each other over their whole width, so the order of
//! the faces round their edges is not a property of the model, and the merge read it from
//! the noise: "the merge put a face in the wrong sector".
//!
//! **The rule.** An interval of a pair (A, A') that is not coincident is dropped, from both
//! faces' classifications, when all of these hold:
//! - its middle is inside A and inside A';
//! - some edge E of A and some edge E' of A' are one edge in this intersection: a curve of a
//!   coincident pair is E whole on the one side and E' whole on the other
//!   ([`is_whole_edge`]), so E is imprinted on both B-reps without the interval;
//! - each end of the interval is on E, or at one of E's vertices, as A's classification reads
//!   it, and on E' or at one of its vertices as A''s does;
//! - on A, and on A', the strip between the interval and the edge bulges by no more than half
//!   the intersection tolerance ([`Side::bulge_within`]).
//!
//! **Why the strip holds nothing.** At the strip's two sides the faces are one within the
//! tolerance already: along E because E lies on A, E' on A' and E is E' (each by the
//! B-reps' own tolerances and the classification), along C because C lies on both. Between
//! them, take a point of E and the point of C matched to it. On each face the straight line
//! between the two in the face's parameters is a curve that leaves its chord by at most the
//! face's bulge, and the two chords join the same two places. So the faces come no farther
//! apart inside the strip than at its sides, but for the two bulges, and those are together
//! within the tolerance. A lens that is a feature of the model, two faces that part between
//! E and C by more than the tolerance and meet again, has a bulge past it on one of the
//! faces, and is imprinted as before.
//!
//! **The bulge** is enclosed, never sampled. C is cut into pieces, and the ends of each are
//! dropped onto E. The matching that runs linearly from drop to drop is continuous and joins
//! the strip's two ends, so the segments between matched points of E's trim and of C's UV
//! curve cover the whole strip on the face: they sweep a region with the strip's boundary.
//! The segments of a piece lie in the box of the two curves' hulls there
//! ([`Curve::piece_hull_points`]), and over the box the surface's first derivatives are
//! enclosed ([`nurbs_partials_over_box`]). A continuous function that is differentiable but
//! at finitely many points leaves its chord, at the fraction `x` of the way, by `x (1 - x)`
//! times the difference of its mean derivatives before and after, so by at most a quarter of
//! what its derivative varies: `(|D S_u| w + |D S_v| h) / 4` for a box `w` by `h`, where `D`
//! is the width of the enclosure. This needs no second derivative, so it holds across a kink
//! of the net too. The bound falls with the square of the piece's length where the surface is
//! smooth, so a piece past the budget is halved, up to [`MAX_PIECES`] in all.
//!
//! What is ARGUED, not proven: that the faces are one within the tolerance along E and along
//! C (read from the B-reps' tolerances and the classification, not enclosed again here).
//!
//! What it leaves alone: an interval with an end off E (the faces cross there and part), a
//! surface with no net or not continuous across the strip, a strip over a seam (its box is a period
//! wide), and an edge met by the faces of one operand only
//! ([`super::edge_along_face`]).
//!
//! | Rust | Upstream |
//! |------|----------|
//! | [`drop_lenses_beside_shared_edges`] (super) | none (own design) |
//!
//! Deviations: not upstream at all; always on. No recursion.

use crate::blend::fillet_section::interval::Ivl;
use crate::blend::fillet_section::series::V3;
use crate::blend::fillet_section::station::Nurbs;
use crate::curve::curve::Curve;
use crate::error::Result;
use crate::geom::extent1d::Extent1d;
use crate::geom::extent2d::Extent2d;
use crate::geom::global_solver::SolverOperation;
use crate::geom::nurbs_enclosure::nurbs_partials_over_box;
use crate::intersect::curve_class::p1::CurveInterval;
use crate::intersect::point_class::{
    ClassGeometry, ClassObject, PointClassType, PointClassification,
};
use crate::kernel::Kernel;
use crate::surface::surface::exact_pieces::exact_nurbs_surface;
use crate::surface::surface::p2::SurfaceKind;
use crate::topology::brep::p1::uv_copy_3d;
use crate::topology::{edge, Brep, EdgeId, VertexId};
use crate::EntityRef;

use super::coincident_strip::FacePairIntersection;
use super::curved_strip::{hull_box, inside_domain, net_of, remove_intervals, trim_on};
use super::duplicate_edge_run::{edge_ends, end_on_edge, is_whole_edge, vertex_of};
use super::p2::IntersectorBrepP2;

const OP: &str = "boolean::topology_intersector::shared_edge_lens::drop_lenses_beside_shared_edges";

/// The most pieces a strip is cut into on one face ([`Side::bulge_within`]).
const MAX_PIECES: usize = 4096;

/// Drops from each face pair that is not coincident every curve interval that bounds, with an
/// edge both faces share, a strip within `tol` of the other face (module docs). The interval
/// is removed from both faces' classifications.
///
/// Returns the number of intervals dropped.
///
/// # Errors
///
/// Those of the curve evaluations and drops and of the topology walks; cancellation.
pub(super) fn drop_lenses_beside_shared_edges<O: ClassObject + Ord>(
    k: &Kernel,
    brep: &impl IntersectorBrepP2<O>,
    intersections: &mut [FacePairIntersection<O>],
    tol: f64,
) -> Result<usize> {
    let shared = shared_edges(brep, intersections)?;
    if shared.is_empty() {
        return Ok(0);
    }
    let mut dropped: Vec<[usize; 3]> = Vec::new();
    for (pi, (f1, f2, are_coincident, fi, _)) in intersections.iter().enumerate() {
        if *are_coincident {
            continue;
        }
        k.check_cancelled(OP)?;
        for (ci, (c1, c2)) in fi.cc1.iter().zip(&fi.cc2).enumerate() {
            // the curve and its UV curves on the two faces: the surface/surface curve lists
            // hold them side by side
            let [cc_3d, cc_uv1, cc_uv2] = &fi.cc_curves;
            let at = cc_3d.iter().position(|&h| Some(h) == c1.curve());
            let curve_in = |list: &[O]| {
                at.and_then(|j| list.get(j))
                    .and_then(|&h| ClassGeometry::curve(brep, h))
            };
            let (Some(curve), Some(uv1), Some(uv2)) =
                (curve_in(cc_3d), curve_in(cc_uv1), curve_in(cc_uv2))
            else {
                continue;
            };
            for ll in 0..c1.size().min(c2.size()) {
                let (i1, i2) = (c1.at(ll)?, c2.at(ll)?);
                if !(is_lens_shaped(i1) && is_lens_shaped(i2)) {
                    continue;
                }
                for &[e1, e2] in &shared {
                    let (Some(s1), Some(s2)) = (
                        Side::of(k, brep, (*f1, uv1, i1), e1)?,
                        Side::of(k, brep, (*f2, uv2, i2), e2)?,
                    ) else {
                        continue;
                    };
                    let range = [i1.interval.min(), i1.interval.max()];
                    if s1.bulge_within(k, curve, range, tol)?
                        && s2.bulge_within(k, curve, range, tol)?
                    {
                        dropped.push([pi, ci, ll]);
                        break;
                    }
                }
            }
        }
    }
    remove_intervals(intersections, &dropped)?;
    Ok(dropped.len())
}

/// The edges the coincident pairs find to be one edge of both B-reps, each as its handle on
/// the first and on the second: a curve of the pair is the whole of the edge on either side.
fn shared_edges<O: ClassObject>(
    g: &impl ClassGeometry<O>,
    intersections: &[FacePairIntersection<O>],
) -> Result<Vec<[O; 2]>> {
    let mut out: Vec<[O; 2]> = Vec::new();
    for (_, _, are_coincident, fi, _) in intersections {
        if !*are_coincident {
            continue;
        }
        for (c1, c2) in fi.cc1.iter().zip(&fi.cc2) {
            for ll in 0..c1.size().min(c2.size()) {
                let (i1, i2) = (c1.at(ll)?, c2.at(ll)?);
                let (Some(e1), Some(e2)) = (i1.mid.object(), i2.mid.object()) else {
                    continue;
                };
                let whole = |i: &CurveInterval<O>, e: O| {
                    edge_ends(g, e).is_some_and(|ends| is_whole_edge(g, i, ends))
                };
                if whole(i1, e1) && whole(i2, e2) && !out.contains(&[e1, e2]) {
                    out.push([e1, e2]);
                }
            }
        }
    }
    Ok(out)
}

/// Whether an interval runs inside its face from its boundary to its boundary.
fn is_lens_shaped<O: ClassObject>(ivl: &CurveInterval<O>) -> bool {
    let on_boundary = |c: &PointClassification<O>| {
        matches!(
            c.point_class(),
            PointClassType::Edge | PointClassType::Vertex
        )
    };
    ivl.mid.point_class() == PointClassType::Face
        && on_boundary(&ivl.start)
        && on_boundary(&ivl.end)
}

/// The strip on one of the two faces: the edge's curve, the 3D copies of the edge's trim and
/// of the interval's UV curve on the face, the edge's parameters at the interval's two ends,
/// and the face's net (`None` for a plane, which does not bulge) with its distance from the
/// face's surface.
struct Side<'b> {
    edge_curve: &'b Curve,
    trim: Curve,
    uv: Curve,
    params: [f64; 2],
    net: Option<Net>,
}

/// A face's net, its domain, and the certified distance of the surface from it.
struct Net {
    nurbs: Nurbs,
    domain: Extent2d,
    bound: f64,
}

impl<'b> Side<'b> {
    /// The strip between interval `ivl` of the curve with UV curve `uv` on face `face` and the
    /// edge `edge`; `None` when an end of the interval is not on the edge, the edge has no
    /// trim of its own on the face (it is not one of its edges, or a seam of it) or is
    /// closed, or the face's surface has no net.
    fn of<O: ClassObject + Ord>(
        k: &Kernel,
        brep: &'b impl IntersectorBrepP2<O>,
        (face, uv, ivl): (O, &Curve, &CurveInterval<O>),
        edge: O,
    ) -> Result<Option<Self>> {
        let Some((b, e, v1, v2)) = edge_ends(brep, edge) else {
            return Ok(None);
        };
        let ends = (b, e, v1, v2);
        let on = |c: &PointClassification<O>| end_on_edge(brep, ends, c.point_class(), c.object());
        if v1 == v2 || !on(&ivl.start) || !on(&ivl.end) {
            return Ok(None);
        }
        let Some((fb, EntityRef::Face(fa))) = ClassGeometry::topology_entity(brep, face) else {
            return Ok(None);
        };
        if !core::ptr::eq(fb, b) {
            return Ok(None);
        }
        let (Some(t0), Some(t1)) = (
            param_on(brep, b, e, &ivl.start)?,
            param_on(brep, b, e, &ivl.end)?,
        ) else {
            return Ok(None);
        };
        let (Some(edge_curve), Some(trim), Some(surface)) = (
            b.edge(e)?.curve.as_ref(),
            trim_on(b, e, fa)?,
            b.face(fa)?.surface.as_ref(),
        ) else {
            return Ok(None);
        };
        let (Some(trim), Some(uv)) = (uv_copy_3d(trim)?, uv_copy_3d(uv)?) else {
            return Ok(None);
        };
        let net = if matches!(surface.kind(), SurfaceKind::Plane(_)) {
            None
        } else {
            let (net, bound) = match net_of(surface) {
                Some(found) => found,
                None => match exact_nurbs_surface(k, surface)? {
                    Some(exact) => (exact.into_owned(), 0.0),
                    None => return Ok(None),
                },
            };
            // (a net the enclosure does not read decides nothing: the interval stays)
            let Ok(nurbs) = Nurbs::of(&net) else {
                return Ok(None);
            };
            Some(Net {
                nurbs,
                domain: net.natural_uv_domain(),
                bound,
            })
        };
        Ok(Some(Self {
            edge_curve,
            trim,
            uv,
            params: [t0, t1],
            net,
        }))
    }

    /// Whether every segment on the face between matched points of the edge's trim and of the
    /// curve's UV curve over `range` leaves its chord by at most half of `tol` (module docs,
    /// "The bulge").
    ///
    /// # Errors
    ///
    /// Those of the curve's evaluations and the drops onto the edge; cancellation.
    fn bulge_within(&self, k: &Kernel, curve: &Curve, range: [f64; 2], tol: f64) -> Result<bool> {
        let Some(net) = &self.net else {
            return Ok(true);
        };
        let [t0, t1] = self.params;
        let along = Extent1d::from_min_max(t0.min(t1), t0.max(t1));
        // (written so that a parameter that is not a number refuses)
        if !(along.min() < along.max() && range[0] < range[1]) {
            return Ok(false);
        }
        let mut pieces = 1_usize;
        let mut pending = vec![(range, self.params)];
        while let Some(([sa, sb], [ta, tb])) = pending.pop() {
            k.check_cancelled(OP)?;
            let Some(bulge) = self.piece_bulge(net, [sa, sb], [ta, tb], &along) else {
                return Ok(false);
            };
            if bulge <= 0.5 * tol {
                continue;
            }
            let sm = 0.5 * (sa + sb);
            if pieces >= MAX_PIECES || !(sa < sm && sm < sb) {
                return Ok(false);
            }
            pieces += 1;
            let dropped = self.edge_curve.drop_point(
                k,
                &along,
                curve.evaluate_point(k, sm)?,
                None,
                tol,
                Some(0.5 * (ta + tb)),
                SolverOperation::Minimize,
            )?;
            if !dropped.success {
                return Ok(false);
            }
            pending.push(([sm, sb], [dropped.parameter, tb]));
            pending.push(([sa, sm], [ta, dropped.parameter]));
        }
        Ok(true)
    }

    /// An upper bound of how far the face's surface leaves the chords of the segments between
    /// the curve over `[sa, sb]` and the edge between `ta` and `tb`; infinite where the
    /// piece's box reaches past the net's domain (a shorter piece's hull may not), `None`
    /// where the hulls or the surface's derivatives have no enclosure.
    fn piece_bulge(
        &self,
        net: &Net,
        [sa, sb]: [f64; 2],
        [ta, tb]: [f64; 2],
        along: &Extent1d,
    ) -> Option<f64> {
        // (the edge's piece is widened within the strip, so one whose ends dropped onto the
        // same point is still a piece with a hull)
        #[allow(clippy::cast_precision_loss)]
        let pad = (along.max() - along.min()) / MAX_PIECES as f64;
        let on_edge = hull_box(
            &self.trim,
            (ta.min(tb) - pad).max(along.min()),
            (ta.max(tb) + pad).min(along.max()),
        )?;
        let mut strip = hull_box(&self.uv, sa, sb)?;
        strip.add_point(on_edge.min());
        strip.add_point(on_edge.max());
        if !inside_domain(&strip, &net.domain) {
            return Some(f64::INFINITY);
        }
        let (lo, hi) = (strip.min(), strip.max());
        let (d_lo, d_hi) = (net.domain.min(), net.domain.max());
        let s = nurbs_partials_over_box(
            &net.nurbs,
            lo.x.max(d_lo.x),
            hi.x.min(d_hi.x),
            lo.y.max(d_lo.y),
            hi.y.min(d_hi.y),
            1,
            0,
        )
        .ok()?;
        let varies = spread(s.at(1, 0)) * (hi.x - lo.x) + spread(s.at(0, 1)) * (hi.y - lo.y);
        // (each end of a segment and each point of it lie within the net's bound of the
        // surface's own)
        let bulge = (varies / 4.0 + 2.0 * net.bound) * (1.0 + 32.0 * f64::EPSILON);
        (!bulge.is_nan()).then_some(bulge)
    }
}

/// The most two vectors of the enclosure `v` can differ by.
fn spread(v: V3<Ivl>) -> f64 {
    let (x, y, z) = (v.x.hi - v.x.lo, v.y.hi - v.y.lo, v.z.hi - v.z.lo);
    (x * x + y * y + z * z).sqrt()
}

/// The parameter on edge `e` of B-rep `b` of an interval's end classified to the edge or to
/// one of its two vertices; `None` for another end, or one past the edge's interval.
fn param_on<O: ClassObject>(
    g: &impl ClassGeometry<O>,
    b: &Brep,
    e: EdgeId,
    end: &PointClassification<O>,
) -> Result<Option<f64>> {
    let ivl = b.edge(e)?.interval;
    let t = match end.point_class() {
        PointClassType::Edge => end.t_param(),
        PointClassType::Vertex => {
            let v: Option<VertexId> = end.object().and_then(|o| vertex_of(g, b, o));
            if v.is_some() && edge::start_vertex(b, e)? == v {
                ivl.min()
            } else if v.is_some() && edge::end_vertex(b, e)? == v {
                ivl.max()
            } else {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    };
    Ok((ivl.min() <= t && t <= ivl.max()).then_some(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curve::line::Line;
    use crate::math::{Point2, Point3};
    use crate::nurbs::b_spline_curve::KnotType;
    use crate::nurbs::b_spline_surface::{
        BSplineSurface, BSplineSurfaceForm, CanonicalSurfaceData,
    };

    /// The sheet over `x` in `[0, 2]` and `y` in `[0, 1]` (its parameters) through the profile
    /// `points` (their `x` and `z`) of degree `degree` with the interior knot `knot`.
    fn sheet(degree: usize, points: &[[f64; 2]], knot: Option<f64>) -> Net {
        let control: Vec<Point3> = points
            .iter()
            .flat_map(|&[x, z]| [Point3::new(x, 0.0, z), Point3::new(x, 1.0, z)])
            .collect();
        let ends = degree + 1;
        let (knots, mults) = match knot {
            Some(t) => (vec![0.0, t, 2.0], vec![ends, 1, ends]),
            None => (vec![0.0, 2.0], vec![ends, ends]),
        };
        let net = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: degree,
            v_degree: 1,
            control_points: &control,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &mults,
            v_multiplicities: &[2, 2],
            u_knots: &knots,
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            uv_domain: None,
        })
        .unwrap();
        Net {
            nurbs: Nurbs::of(&net).unwrap(),
            domain: net.natural_uv_domain(),
            bound: 0.0,
        }
    }

    /// Whether the strip of `net` between the lines `x = x0` and `x = x1` is within `tol`.
    fn strip_within(net: Net, [x0, x1]: [f64; 2], tol: f64) -> bool {
        let k = Kernel::default();
        let line = |x: f64| {
            Curve::from(Line::from_points(
                Point3::new(x, 0.0, 0.0),
                Point3::new(x, 1.0, 0.0),
                3,
            ))
        };
        let edge = line(x0);
        let side = Side {
            edge_curve: &edge,
            trim: line(x0),
            uv: line(x1),
            params: [0.0, 1.0],
            net: Some(net),
        };
        side.bulge_within(&k, &line(x1), [0.0, 1.0], tol).unwrap()
    }

    /// The parabolic sheet `z = c x^2`: as a quadratic over `[0, 2]`, its points at `x` 0, 1, 2.
    fn parabolic(c: f64) -> Net {
        sheet(2, &[[0.0, 0.0], [1.0, 0.0], [2.0, 4.0 * c]], None)
    }

    /// Across a strip of width `w` the sheet `z = c x^2` leaves its chord by `c w^2 / 4`, and
    /// its slope varies by `2 c w`, so the enclosed bulge is `c w^2 / 2`. A strip whose bulge
    /// is past half the tolerance is a feature and stays; one enclosed within it is not.
    #[test]
    fn a_strip_is_told_from_a_feature_by_its_bulge() {
        let (c, w) = (0.01, 0.5);
        let bulge = c * w * w / 4.0;
        assert!(!strip_within(
            parabolic(c),
            [1.0, 1.0 + w],
            2.0 * bulge * 0.99
        ));
        assert!(strip_within(
            parabolic(c),
            [1.0, 1.0 + w],
            4.0 * bulge * 1.01
        ));
        // the bulge falls with the square of the width: a tenth as wide, a hundredth
        assert!(strip_within(
            parabolic(c),
            [1.0, 1.0 + 0.1 * w],
            0.04 * bulge * 1.01
        ));
    }

    /// Across a crease the sheet leaves its chord by a quarter of the jump in slope times the
    /// strip's width: the roof `z = s |x - 1|` over `[1 - h, 1 + h]` by `s h`. The bound holds
    /// there too, where a bound of the second derivative beside the crease would be 0.
    #[test]
    fn a_crease_across_the_strip_counts() {
        let (s, h) = (0.001, 0.25);
        let roof = || sheet(1, &[[0.0, s], [1.0, 0.0], [2.0, s]], Some(1.0));
        assert!(!strip_within(
            roof(),
            [1.0 - h, 1.0 + h],
            2.0 * s * h * 0.99
        ));
        assert!(strip_within(roof(), [1.0 - h, 1.0 + h], 2.0 * s * h * 1.01));
        // beside the crease the sheet is flat
        assert!(strip_within(roof(), [1.1, 1.9], 1e-12));
    }

    /// A strip reaching past the sheet's domain is not enclosed, whatever the tolerance.
    #[test]
    fn a_strip_past_the_domain_is_not_enclosed() {
        assert!(!strip_within(parabolic(0.0), [1.5, 2.5], 1.0));
        assert_eq!(parabolic(0.0).domain.max(), Point2::new(2.0, 1.0));
    }
}
