//! The whole holes of a body, each with every face that belongs to it, for selecting a hole by
//! one of its faces (#18102).
//!
//! [`hole_bores`] finds the walls: round holes, whole or interrupted by a keyway, with the
//! countersinks and chamfers that open out of them. A hole is one bore or several coaxial ones
//! that meet (a counterbore and the hole under it), with the faces between and below them:
//! - a flat face whose outer loop runs only along the hole's own faces: the floor of a
//!   counterbore or of a flat-bottomed hole. The face a hole opens on is bounded by other faces
//!   too, so it is never taken;
//! - a coaxial cone whose material lies outside it: a drill point, or a taper between two bores;
//! - a ball end: a sphere centred on the axis, on the bore's side of the edge they share, whose
//!   material lies outside it. Centred past that edge it is a hollow the hole opens into;
//! - a coaxial torus that stays within its own ring or the edge it shares with the hole: the round
//!   of a floor's corner or of the hole's rim. One that goes on past its ring is a lip, which the
//!   outside of a tube shares.
//!
//! Holes that cross, or a bolt hole in a counterbore's floor, are not coaxial and stay apart.
//! Obround slots, tapers with no cylinder and holes that are not round are not found here.

use std::collections::{BTreeMap, VecDeque};

use cad_geom::affine::distance_along;
use cad_geom::vec_geom::line_point_distance;
use cad_values::Vec3;
use solidcraft_kernel::api::record::brep::{Brep, Loop};
use solidcraft_kernel::{Body, FaceSurface, face_surface};

use crate::hole_stacks::{Bore, COAXIAL, apart, edge_uses, extent, label_side, material_outside, parallel, shell_forward};
use crate::hole_stacks_api::HoleStacksRefused;
use crate::hole_stacks_route::hole_bores;

/// One round hole of a body.
#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    /// The body's faces that make the hole, ascending.
    pub faces: Vec<usize>,
    /// The diameters of its bores in mm, narrowest first, each once: one for a plain hole, two for
    /// a counterbored one.
    pub diameters: Vec<f64>,
    /// How far its walls reach along the axis in mm, countersinks included and a drill point not.
    pub depth: f64,
}

impl Hole {
    /// Whether `other` has the same diameters, step for step, whatever their depths.
    #[must_use]
    pub fn same_size(&self, other: &Hole) -> bool {
        self.diameters.len() == other.diameters.len() && self.diameters.iter().zip(&other.diameters).all(|(a, b)| (a - b).abs() <= COAXIAL)
    }
}

/// The round holes of `body`, in the order of their first faces.
///
/// # Errors
/// As [`hole_bores`]: a body of more than 20000 faces, or one the kernel holds no record of.
pub fn holes(body: &Body) -> Result<Vec<Hole>, HoleStacksRefused> {
    let bores: Vec<Bore> = hole_bores(body)?.into_iter().filter(|b| b.slot.is_none()).collect();
    let record = body.try_record().map_err(|e| HoleStacksRefused(e.to_string()))?;
    let mut walk = Walk::new(body, record, &bores);
    for bore in 0..bores.len() {
        walk.grow(bore);
    }
    Ok(walk.finish())
}

/// Bores growing into holes, face by face.
struct Walk<'a> {
    body: &'a Body,
    record: &'a Brep,
    bores: &'a [Bore],
    /// The faces on each edge.
    edge_faces: Vec<Vec<usize>>,
    /// The side each face's shell uses.
    forward: Vec<Option<bool>>,
    /// The bore each wall face is of.
    bore_of: BTreeMap<usize, usize>,
    /// The hole each face was put in, by the bore it grew from.
    hole_of: BTreeMap<usize, usize>,
    /// Each hole's faces and bores, by the bore it grew from.
    holes: BTreeMap<usize, (Vec<usize>, Vec<usize>)>,
}

impl<'a> Walk<'a> {
    fn new(body: &'a Body, record: &'a Brep, bores: &'a [Bore]) -> Self {
        let mut edge_faces: Vec<Vec<usize>> = vec![Vec::new(); record.edges.len()];
        for (face, f) in record.faces.iter().enumerate() {
            for edge in edge_uses(f).into_keys() {
                if let Some(faces) = edge_faces.get_mut(edge) {
                    faces.push(face);
                }
            }
        }
        let bore_of = bores.iter().enumerate().flat_map(|(i, b)| b.faces.iter().map(move |f| (*f, i))).collect();
        Self { body, record, bores, edge_faces, forward: shell_forward(record), bore_of, hole_of: BTreeMap::new(), holes: BTreeMap::new() }
    }

    /// Grows the hole of bore `start` over the faces next to it, taking in the coaxial bores it
    /// meets and the holes they already grew into.
    fn grow(&mut self, start: usize) {
        let Some(first) = self.bores.get(start) else { return };
        if first.faces.iter().any(|f| self.hole_of.contains_key(f)) {
            return; // an earlier bore's hole took it in
        }
        self.holes.insert(start, (Vec::new(), Vec::new()));
        let mut queue = VecDeque::new();
        self.take_bore(start, start, &mut queue);
        while let Some(face) = queue.pop_front() {
            for (next, edge) in self.neighbours(face) {
                match self.hole_of.get(&next).copied() {
                    Some(hole) if hole == start => {}
                    Some(hole) => {
                        if self.bores.get(hole).is_some_and(|b| coaxial(first, b)) {
                            self.merge(hole, start);
                        }
                    }
                    None => match self.bore_of.get(&next).copied() {
                        Some(bore) => {
                            if self.bores.get(bore).is_some_and(|b| coaxial(first, b)) {
                                self.take_bore(bore, start, &mut queue);
                            }
                        }
                        None => {
                            if self.belongs(next, edge, first, start) {
                                self.take_face(next, start, &mut queue);
                            }
                        }
                    },
                }
            }
        }
    }

    /// The faces across `face`'s edges, each with the edge.
    fn neighbours(&self, face: usize) -> Vec<(usize, usize)> {
        let Some(f) = self.record.faces.get(face) else { return Vec::new() };
        edge_uses(f)
            .into_keys()
            .flat_map(|edge| self.edge_faces.get(edge).into_iter().flatten().filter(move |next| **next != face).map(move |next| (*next, edge)))
            .collect()
    }

    fn take_face(&mut self, face: usize, hole: usize, queue: &mut VecDeque<usize>) {
        self.hole_of.insert(face, hole);
        if let Some((faces, _)) = self.holes.get_mut(&hole) {
            faces.push(face);
        }
        queue.push_back(face);
    }

    fn take_bore(&mut self, bore: usize, hole: usize, queue: &mut VecDeque<usize>) {
        let bores = self.bores;
        for face in bores.get(bore).into_iter().flat_map(|b| &b.faces) {
            self.take_face(*face, hole, queue);
        }
        if let Some((_, members)) = self.holes.get_mut(&hole) {
            members.push(bore);
        }
    }

    /// Moves everything of hole `from` into hole `into`. Its faces were walked already.
    fn merge(&mut self, from: usize, into: usize) {
        let Some((faces, bores)) = self.holes.remove(&from) else { return };
        for face in &faces {
            self.hole_of.insert(*face, into);
        }
        if let Some(hole) = self.holes.get_mut(&into) {
            hole.0.extend(faces);
            hole.1.extend(bores);
        }
    }

    /// Whether `face`, no bore's wall, which meets hole `hole` along `edge`, is part of it, by the
    /// rules at the top of this file. `bore` gives the hole's axis.
    fn belongs(&self, face: usize, edge: usize, bore: &Bore, hole: usize) -> bool {
        let outside = || material_outside(label_side(self.record, face, self.forward.get(face).copied().flatten()));
        let on_axis = |p: Vec3| line_point_distance(bore.point, bore.axis, p) <= COAXIAL;
        match face_surface(self.body, face) {
            Some(FaceSurface::Plane { .. }) => self.outer_loop_on(face, hole),
            Some(FaceSurface::Cylinder { origin, axis, .. }) => parallel(axis.vec(), bore.axis) && on_axis(origin) && outside(),
            Some(FaceSurface::Cone { apex, axis, .. }) => parallel(axis.vec(), bore.axis) && on_axis(apex) && outside(),
            Some(FaceSurface::Sphere { center, .. }) => on_axis(center) && outside() && self.on_bore_side(center, edge, bore),
            Some(FaceSurface::Torus { center, axis, major, .. }) => {
                let reach = |edge: usize| self.edge_ends(edge).map(|p| line_point_distance(bore.point, bore.axis, p)).fold(0.0, f64::max);
                parallel(axis.vec(), bore.axis)
                    && on_axis(center)
                    && self.record.faces.get(face).is_some_and(|f| {
                        let ring = reach(edge).max(major.abs()) + COAXIAL;
                        edge_uses(f).into_iter().all(|(e, uses)| uses > 1 || reach(e) <= ring)
                    })
            }
            None => false,
        }
    }

    /// Whether every edge of `face`'s outer loop has a face of `hole` across it. A face's first
    /// loop is its outer one (SMLib's form, which every B-rep body is imported into).
    fn outer_loop_on(&self, face: usize, hole: usize) -> bool {
        let Some(Loop::Edges { edges }) = self.record.faces.get(face).and_then(|f| f.loops.first()) else { return false };
        edges
            .iter()
            .all(|u| self.edge_faces.get(u.edge as usize).is_some_and(|faces| faces.iter().any(|f| *f != face && self.hole_of.get(f) == Some(&hole))))
    }

    /// Whether `center`, on the axis, lies no farther out than `edge` from the middle of the bore
    /// nearest that edge's hole: a ball end's centre is inside its bore, a hollow's is past it.
    fn on_bore_side(&self, center: Vec3, edge: usize, bore: &Bore) -> bool {
        let height = |p: Vec3| distance_along(bore.point.into(), bore.axis.into(), p.into());
        let walls: Vec<(f64, f64)> = self
            .edge_faces
            .get(edge)
            .into_iter()
            .flatten()
            .filter_map(|f| self.bore_of.get(f))
            .filter_map(|b| self.bores.get(*b))
            .map(|b| extent(b, bore.point, bore.axis))
            .collect();
        let ends: Vec<f64> = self.edge_ends(edge).map(height).collect();
        !ends.is_empty()
            && !walls.is_empty()
            && walls.iter().all(|(low, high)| {
                ends.iter().all(|end| {
                    // The end of the wall the edge is on.
                    if (end - low).abs() < (end - high).abs() { height(center) >= end - COAXIAL } else { height(center) <= end + COAXIAL }
                })
            })
    }

    /// The points an edge starts and ends at (one point for a circle).
    fn edge_ends(&self, edge: usize) -> impl Iterator<Item = Vec3> + '_ {
        let vertices = self.record.edges.get(edge).map(|e| e.vertices);
        vertices.into_iter().flatten().filter_map(|v| self.record.vertices.get(v as usize)).map(|v| Vec3::from(v.point))
    }

    fn finish(self) -> Vec<Hole> {
        let bores = self.bores;
        let mut holes: Vec<Hole> = self
            .holes
            .into_values()
            .filter_map(|(mut faces, members)| {
                faces.sort_unstable();
                faces.dedup();
                let members: Vec<&Bore> = members.iter().filter_map(|b| bores.get(*b)).collect();
                let first = members.first()?;
                let (low, high) = members
                    .iter()
                    .map(|b| extent(b, first.point, first.axis))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (a, b)| (low.min(a), high.max(b)));
                let mut diameters: Vec<f64> = members.iter().map(|b| b.d).collect();
                diameters.sort_by(f64::total_cmp);
                diameters.dedup_by(|a, b| (*a - *b).abs() <= COAXIAL);
                Some(Hole { faces, diameters, depth: high - low })
            })
            .collect();
        holes.sort_by(|a, b| a.faces.cmp(&b.faces));
        holes
    }
}

/// Two round bores on one axis.
fn coaxial(a: &Bore, b: &Bore) -> bool {
    parallel(a.axis, b.axis) && apart(a, b) <= COAXIAL
}

#[cfg(all(test, feature = "solidcore"))]
#[path = "hole_faces_tests.rs"]
mod tests;
