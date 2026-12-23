//! The faces that form a pocket ([`pocket_faces`]): its walls, its floor where it has one, and the
//! inside rounds between them, walked over a record's faces from one of them. How two faces meet at
//! an edge is the kernel's measure ([`crate::query::Query::edge_bend`]); this module only decides
//! which edges the walk crosses.
//!
//! **The walk** goes on over an edge where the pocket goes on:
//! - an inside corner (a wall and the floor, two walls), and
//! - a smooth edge neither of whose faces bends away from the outside across it: a wall and an
//!   inside round, the two halves of a hole's wall, a floor in several pieces.
//!
//! It stops at outside corners (the mouth, a hole drilled in the floor) and at outside rounds (a
//! rounded mouth), with one addition: an **opening**. Where an inner loop of a face outside the
//! pocket runs along one of its walls, and every edge of that loop is an outside corner or round,
//! every face along the loop is a wall of the one opening. So a T-shaped window's walls are found
//! past its outside corners, and a kidney-shaped one's past its outside bends.
//!
//! **What stands on a face** is not a pocket: a boss and the plate it stands on also meet in an
//! inside corner. A face is such a **base** when that corner is on an inner loop of it and nothing
//! rises from its outer loop (or from that of a flat face it runs on into), as something does round
//! a pocket's floor. The walk does not cross between a base and what stands on it, unless that
//! stands between two bases: a groove round a shaft is a pocket, its sides two bases and its floor
//! what stands between them.
//!
//! **The answer** is a pocket when the walk met an inside corner or an inside bend, or an opening,
//! and was not stopped at a base. A step along a part's side is therefore a pocket open to the side;
//! a flat side, a boss and a shaft are not.
//!
//! A face's first loop is its outer loop, the kernel's form, which every body's record has.
//! An edge whose bend cannot be read stops the walk.

use std::collections::{BTreeMap, BTreeSet};

use crate::query::{EdgeBend, Query};
use solidcore_record::brep::{Brep, Loop, Surface};

/// Below this normal curvature (1/mm, a radius of a kilometre) a face runs flat across an edge:
/// a flat face that an import holds as a spline bends by its rounding.
const FLAT: f64 = 1e-6;

/// How the walk takes an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The pocket goes on, at an inside corner or an inside bend.
    Inside,
    /// The face goes on, flat on both sides.
    Flat,
    /// The material's outside: an outside corner or an outside bend.
    Outside,
    /// Not decided, or no edge between two faces.
    Unknown,
}

/// A face's use of an edge: the loop it is in.
#[derive(Clone, Copy, Debug)]
struct Use {
    edge: usize,
    inner: bool,
}

struct Walk<'a> {
    query: Query<'a>,
    smooth: f64,
    steps: BTreeMap<usize, Step>,
    bases: BTreeMap<usize, bool>,
}

impl Walk<'_> {
    fn uses(&self, face: usize) -> Vec<Use> {
        let loops = self
            .query
            .record()
            .faces
            .get(face)
            .map_or(&[][..], |f| f.loops.as_slice());
        loops
            .iter()
            .enumerate()
            .flat_map(|(l, lp)| {
                let edges = match lp {
                    Loop::Edges { edges } => edges.as_slice(),
                    Loop::Vertex { .. } => &[],
                };
                edges.iter().map(move |u| Use {
                    edge: u.edge as usize,
                    inner: l > 0,
                })
            })
            .collect()
    }

    /// The other face at `edge` of `face`; `None` for a free edge, a seam, or more than two faces.
    fn across(&self, face: usize, edge: usize) -> Option<usize> {
        let uses = &self.query.record().edges.get(edge)?.uses;
        match uses.as_slice() {
            [a, b] if a.face as usize == face && b.face as usize != face => Some(b.face as usize),
            [a, b] if b.face as usize == face && a.face as usize != face => Some(a.face as usize),
            _ => None,
        }
    }

    fn step(&mut self, edge: usize) -> Step {
        if let Some(step) = self.steps.get(&edge) {
            return *step;
        }
        let record = self.query.record();
        let accept = record
            .edges
            .get(edge)
            .map_or(record.tolerance, |e| e.tolerance.max(record.tolerance));
        let step = match self.query.edge_bend(edge, self.smooth, accept) {
            Some(EdgeBend::Concave) => Step::Inside,
            Some(EdgeBend::Convex) => Step::Outside,
            Some(EdgeBend::Smooth { across }) => bend(&across),
            Some(EdgeBend::Seam { across }) => bend(&[across]),
            Some(EdgeBend::Varying) | None => Step::Unknown,
        };
        self.steps.insert(edge, step);
        step
    }

    fn is_plane(&self, face: usize) -> bool {
        matches!(
            self.query.record().faces.get(face).map(|f| &f.surface),
            Some(Surface::Plane { .. })
        )
    }

    /// Whether `face` is a base: something rises from an inner loop of it, and nothing from the
    /// outer loop of it or of the flat faces it runs on into.
    fn is_base(&mut self, face: usize) -> bool {
        if let Some(base) = self.bases.get(&face) {
            return *base;
        }
        let mut sheet = BTreeSet::from([face]);
        let mut next = vec![face];
        let (mut stood_on, mut walled) = (false, false);
        while let Some(f) = next.pop() {
            for u in self.uses(f) {
                match self.step(u.edge) {
                    Step::Inside if u.inner => stood_on |= f == face,
                    Step::Inside => walled |= self.across(f, u.edge).is_some(),
                    Step::Flat if self.is_plane(f) => {
                        if let Some(g) = self.across(f, u.edge) {
                            if self.is_plane(g) && sheet.insert(g) {
                                next.push(g);
                            }
                        }
                    }
                    Step::Flat | Step::Outside | Step::Unknown => {}
                }
            }
        }
        let base = stood_on && !walled;
        self.bases.insert(face, base);
        base
    }

    /// Whether `edge` is the foot of something standing on a base, and that base.
    fn foot(&mut self, edge: usize, faces: [usize; 2]) -> Option<usize> {
        if self.step(edge) != Step::Inside {
            return None;
        }
        faces
            .into_iter()
            .find(|&f| self.uses(f).iter().any(|u| u.edge == edge && u.inner) && self.is_base(f))
    }

    /// The faces walked to from `from` with no foot crossed, and the bases met at its feet.
    fn standing(&mut self, from: usize) -> (BTreeSet<usize>, BTreeSet<usize>) {
        let mut faces = BTreeSet::from([from]);
        let mut bases = BTreeSet::new();
        let mut next = vec![from];
        while let Some(f) = next.pop() {
            for u in self.uses(f) {
                if !matches!(self.step(u.edge), Step::Inside | Step::Flat) {
                    continue;
                }
                let Some(g) = self.across(f, u.edge) else {
                    continue;
                };
                match self.foot(u.edge, [f, g]) {
                    Some(base) => {
                        bases.insert(base);
                    }
                    None => {
                        if faces.insert(g) {
                            next.push(g);
                        }
                    }
                }
            }
        }
        (faces, bases)
    }

    /// The walls of the opening in the face across `edge` from `face`, where that edge is on an
    /// inner loop of it made of outside corners and rounds only.
    fn opening(&mut self, face: usize, edge: usize) -> Option<Vec<usize>> {
        let outside = self.across(face, edge)?;
        let rim: Vec<usize> = self
            .query
            .record()
            .faces
            .get(outside)?
            .loops
            .iter()
            .skip(1)
            .find_map(|l| match l {
                Loop::Edges { edges } if edges.iter().any(|u| u.edge as usize == edge) => {
                    Some(edges.iter().map(|u| u.edge as usize).collect())
                }
                _ => None,
            })?;
        let mut walls = Vec::with_capacity(rim.len());
        for e in rim {
            if self.step(e) != Step::Outside {
                return None;
            }
            walls.push(self.across(outside, e)?);
        }
        Some(walls)
    }

    fn pocket(&mut self, seed: usize) -> Option<Vec<usize>> {
        let mut faces = BTreeSet::from([seed]);
        let mut next = vec![seed];
        let mut found = false;
        // The groups that stand on bases, each face once: with two bases or more they are crossed.
        let mut between: BTreeMap<usize, bool> = BTreeMap::new();
        while let Some(f) = next.pop() {
            for u in self.uses(f) {
                let step = self.step(u.edge);
                let Some(g) = self.across(f, u.edge) else {
                    // A hole's wall closing on itself.
                    found |= step == Step::Inside;
                    continue;
                };
                match step {
                    Step::Inside | Step::Flat => {
                        if let Some(base) = self.foot(u.edge, [f, g]) {
                            let stands = if base == f { g } else { f };
                            let crossed = between.get(&stands).copied().unwrap_or_else(|| {
                                let (group, bases) = self.standing(stands);
                                let crossed = bases.len() > 1;
                                between.extend(group.into_iter().map(|m| (m, crossed)));
                                crossed
                            });
                            if !crossed {
                                return None;
                            }
                        }
                        found |= step == Step::Inside;
                        if faces.insert(g) {
                            next.push(g);
                        }
                    }
                    Step::Outside if !faces.contains(&g) => {
                        if let Some(walls) = self.opening(f, u.edge) {
                            found = true;
                            next.extend(walls.into_iter().filter(|w| faces.insert(*w)));
                        }
                    }
                    Step::Outside | Step::Unknown => {}
                }
            }
        }
        found.then(|| faces.into_iter().collect())
    }
}

/// How the walk takes a smooth edge from its faces' bends across it.
fn bend(across: &[f64]) -> Step {
    let bends = |inside: bool| {
        across
            .iter()
            .any(|k| k.abs() > FLAT && k.is_sign_positive() == inside)
    };
    if bends(false) {
        Step::Outside
    } else if bends(true) {
        Step::Inside
    } else {
        Step::Flat
    }
}

/// The faces of the pocket that face `face` of `record` is a wall, the floor or an inside round
/// of, ascending (record face indices, `face` among them), by the rules in the module
/// documentation. Faces that turn by no more than `smooth` radians (in `(0, π/2)`) across an edge
/// run on into each other there. `None` where `face` is in no pocket, or is out of range.
#[must_use]
pub fn pocket_faces(record: &Brep, face: usize, smooth: f64) -> Option<Vec<usize>> {
    if face >= record.faces.len() {
        return None;
    }
    let mut walk = Walk {
        query: Query::new(record),
        smooth,
        steps: BTreeMap::new(),
        bases: BTreeMap::new(),
    };
    walk.pocket(face)
}

#[cfg(test)]
mod tests;
