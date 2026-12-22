//! How the two faces at an edge meet ([`Query::edge_bend`]): the measure a walk over a body's
//! faces reads to tell an inside corner from an outside one, and an inside round from an outside
//! one. Read on the edge's own curve and the faces' own surfaces at a few stations, no mesh.

use super::{Loop, Query, Surface};
use crate::eval::normal_section::normal_section;
use crate::eval::vec::VecExt;
use crate::math::{det, Vec3};

/// The stations along an edge's interval, clear of its ends, where a round can run out.
const STATIONS: [f64; 5] = [0.1, 0.3, 0.5, 0.7, 0.9];

/// How the faces at an edge meet, all along it ([`Query::edge_bend`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EdgeBend {
    /// An outside corner, as a box's edges: less than a straight angle of material.
    Convex,
    /// An inside corner, as a pocket's floor and wall: more than a straight angle of material.
    Concave,
    /// An outside corner on one stretch and an inside corner on another.
    Varying,
    /// The faces run on into each other within the angle asked, everywhere it was read.
    Smooth {
        /// Each face's normal curvature square across the edge (1/mm), in the order
        /// [`Query::edge_faces`] gives the faces: positive where the face bends towards its
        /// outward normal (an inside round, a hole's wall), negative where it bends away (an
        /// outside round, a shaft), 0 for a flat one. The largest in size of those read.
        across: [f64; 2],
    },
    /// One face closing on itself.
    Seam {
        /// Its normal curvature square across the seam, signed as in [`EdgeBend::Smooth`].
        across: f64,
    },
}

/// A face at an edge: its index, whether its shell uses it along its natural normal, and whether
/// its loop runs along the edge.
pub(super) type Side = (usize, bool, bool);

/// The two faces of an edge at one of its points.
pub(super) struct Fold {
    /// The edge's unit tangent.
    along: Vec3,
    /// Each face's parameters there.
    uv: [[f64; 2]; 2],
    /// Each face's unit normal, out of the material.
    normals: [Vec3; 2],
    /// The direction from the edge into each face against the other's outward normal: the sine
    /// of the angle between the faces, negative for an outside corner.
    rise: [f64; 2],
}

impl Fold {
    /// The cosine of the angle between the two outward normals.
    pub(super) fn cos(&self) -> f64 {
        self.normals[0].dot(self.normals[1])
    }

    /// Whether each face falls away behind the other: an outside corner.
    pub(super) fn is_convex(&self) -> bool {
        self.rise.iter().all(|r| *r < 0.0)
    }

    /// Whether each face rises before the other: an inside corner.
    fn is_concave(&self) -> bool {
        self.rise.iter().all(|r| *r > 0.0)
    }
}

/// `a` or `b`, the larger in size.
fn larger(a: f64, b: f64) -> f64 {
    if b.abs() > a.abs() {
        b
    } else {
        a
    }
}

impl Query {
    /// The two distinct faces edge `e` lies between, each using it once; `None` for a free edge,
    /// a seam, an edge of three or more faces, and a face no shell lists.
    pub(super) fn edge_sides(&self, e: usize) -> Option<[Side; 2]> {
        let faces = self.edge_faces(e);
        let &[f0, f1] = faces.as_slice() else {
            return None;
        };
        let side = |f: usize| {
            Some((
                f,
                self.record.faces.get(f)?.forward?,
                self.unique_edge_use_forward(f, e)?,
            ))
        };
        Some([side(f0)?, side(f1)?])
    }

    /// Edge `e` at its parameter `t` against its two faces, each within `accept` mm of the point.
    pub(super) fn fold_at(&self, e: usize, sides: [Side; 2], t: f64, accept: f64) -> Option<Fold> {
        let (p, derivative) = self.edge_at(e, t)?;
        let along = derivative.normalized()?;
        // The normal out of the material, and the direction from the edge into the face:
        // the natural normal × the loop's tangent.
        let read = |(f, face_forward, use_forward): Side| {
            let uv = self.face_uv(f, p, accept)?;
            let normal = self.face_normal(f, uv)?;
            let natural = if face_forward { normal } else { -normal };
            let tangent = if use_forward { along } else { -along };
            Some((uv, normal, natural.cross(tangent)))
        };
        let (uv0, n0, into0) = read(sides[0])?;
        let (uv1, n1, into1) = read(sides[1])?;
        Some(Fold {
            along,
            uv: [uv0, uv1],
            normals: [n0, n1],
            rise: [into0.dot(n1), into1.dot(n0)],
        })
    }

    /// Face `f`'s normal curvature at `uv` square across the unit tangent `along`, positive
    /// towards the unit normal `outward`.
    fn curvature_across(&self, f: usize, uv: [f64; 2], outward: Vec3, along: Vec3) -> Option<f64> {
        let d = self.surfaces.get(f)?.as_ref()?.partials(uv[0], uv[1])?;
        let across = outward.cross(along).normalized()?;
        Some(normal_section(&d, outward, across)?.curvature)
    }

    /// How the faces at edge `e` meet: an outside corner, an inside corner, or smoothly, where
    /// their normals turn by no more than `smooth` radians (in `(0, π/2)`) at every station read,
    /// and then which way each bends across the edge. The stations are five, clear of the edge's
    /// ends (one between two planes, whose angle is the same all along), each within `accept` mm
    /// of both surfaces; one that cannot be read is left out. A stretch where the faces run
    /// smoothly beside one where they do not counts as the corner.
    ///
    /// `None` is no answer, never a guess: a free edge, an edge of three or more faces or of a
    /// face used from both sides, faces folded back onto each other within `smooth`, an angle out
    /// of range, or no station that can be read.
    #[must_use]
    pub fn edge_bend(&self, e: usize, smooth: f64, accept: f64) -> Option<EdgeBend> {
        if !(smooth > 0.0 && smooth < std::f64::consts::FRAC_PI_2) {
            return None;
        }
        let [t0, t1] = self.edge_interval(e)?;
        if !(t0.is_finite() && t1.is_finite() && t1 > t0) {
            return None;
        }
        let at = |fraction: f64| t0 + (t1 - t0) * fraction;
        if let Some(f) = self.seam_face(e) {
            return STATIONS
                .iter()
                .filter_map(|&s| {
                    let (p, derivative) = self.edge_at(e, at(s))?;
                    let uv = self.face_uv(f, p, accept)?;
                    let outward = self.face_normal(f, uv)?;
                    self.curvature_across(f, uv, outward, derivative.normalized()?)
                })
                .reduce(larger)
                .map(|across| EdgeBend::Seam { across });
        }
        let sides = self.edge_sides(e)?;
        let flat = |(f, ..): Side| {
            matches!(
                self.record.faces.get(f).and_then(|f| f.surface.as_ref()),
                Some(Surface::Plane { .. })
            )
        };
        let stations: &[f64] = if sides.into_iter().all(flat) {
            &[0.5]
        } else {
            &STATIONS
        };
        let (cos_smooth, sin_smooth) = (det::cos(smooth), det::sin(smooth));
        let (mut convex, mut concave) = (false, false);
        let mut across: Option<[f64; 2]> = None;
        for &s in stations {
            let Some(fold) = self.fold_at(e, sides, at(s), accept) else {
                continue;
            };
            if fold.cos() >= cos_smooth {
                let bend = |i: usize| {
                    let (f, ..) = *sides.get(i)?;
                    self.curvature_across(f, *fold.uv.get(i)?, *fold.normals.get(i)?, fold.along)
                };
                if let (Some(a), Some(b)) = (bend(0), bend(1)) {
                    let [c, d] = across.unwrap_or([0.0; 2]);
                    across = Some([larger(c, a), larger(d, b)]);
                }
            } else if fold.rise.iter().all(|r| r.abs() > sin_smooth) {
                convex |= fold.is_convex();
                concave |= fold.is_concave();
            }
        }
        match (convex, concave) {
            (true, true) => Some(EdgeBend::Varying),
            (true, false) => Some(EdgeBend::Convex),
            (false, true) => Some(EdgeBend::Concave),
            (false, false) => across.map(|across| EdgeBend::Smooth { across }),
        }
    }

    /// The face edge `e` closes on itself: the one face it bounds, used twice, once each way.
    fn seam_face(&self, e: usize) -> Option<usize> {
        let faces = self.edge_faces(e);
        let &[f, other] = faces.as_slice() else {
            return None;
        };
        if f != other {
            return None;
        }
        let uses: Vec<bool> = self
            .record
            .faces
            .get(f)?
            .loops
            .iter()
            .filter_map(|l| match l {
                Loop::Edges(uses) => Some(uses),
                Loop::Vertex(_) => None,
            })
            .flatten()
            .filter(|u| u.edge == e)
            .map(|u| u.forward)
            .collect();
        matches!(uses.as_slice(), [a, b] if a != b).then_some(f)
    }
}
