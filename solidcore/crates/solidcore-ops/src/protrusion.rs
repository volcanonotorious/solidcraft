//! The faces that form a protrusion ([`protrusion`]): a boss, rib or wing with all that stands on
//! it, from one of its faces. How two faces meet at an edge, where a point is over a surface and
//! how a surface curves are the kernel's measures; this module only chooses faces.
//!
//! **A base** is a face another face rises from: over an inside corner, or a smooth edge into an
//! inside round (a foot fillet). Where the whole outer loop of a face is such edges it is the floor
//! of a pocket or a blind hole, and only what rises from its inner loops (an island) stands on it.
//!
//! **What stands on a base** is the picked face and the faces joined to it, over any edges, that
//! lie wholly on the outer side of the base's surface. A face with a part below it (a hole bored on
//! through the base, a side flush with the base's) is shared with the base and left out, and
//! nothing past it is reached.
//!
//! **Of several bases** the protrusion is what stands on all of them: the upper of two stacked
//! bosses, a gusset between a plate and a wall. A step of the protrusion that itself stands on
//! another base is left out of the count (`Part::outranked`), so the arms of a cross-shaped boss
//! are one protrusion. Where too little stands on all of them to be one, it is the most that stands
//! on any. Neither does a face count that itself comes up through the picked part
//! (`Part::is_host`): a plate does not stand on its boss, a collar does stand on its shaft.
//!
//! **The answer** must stick out: an outside corner or an outside round between two of its faces
//! that is no hole's rim, or a face round the material (a dome). A pocket's walls do not.
//!
//! A face's first loop is its outer loop, the kernel's form, which every body's record has. An edge
//! whose bend cannot be read is no foot, and a face whose boundary cannot be read is left out. A
//! face's side of a surface is read at points along its boundary: a sample, not a bound.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use solidcore_record::brep::{Brep, Loop, Shell, Surface};
use solidcore_record::Vec3;

use crate::constraint::{of, plane_distance};
use crate::eval_surface::{principal_curvatures, ExactSurface};
use crate::query::{shape, EdgeBend, Query};

/// Below this curvature (1/mm, a radius of a kilometre) a face runs flat: a flat face that an
/// import holds as a spline bends by its rounding.
const FLAT: f64 = 1e-6;

/// A point no farther than this (mm) from a surface is on it, however tight the record.
const ON: f64 = 1e-6;

/// How closely (mm) the points a curved edge is judged at follow it. A tight bend gets a point
/// every twentieth of a turn as well ([`Query::edge_points`]).
const SAG: f64 = 1.0;

/// About how many of those points are judged, evenly along the edge, its ends among them.
const STATIONS: usize = 12;

/// How many bases of one picked face are weighed, nearest first.
const MAX_BASES: usize = 256;

/// A protrusion of a record ([`protrusion`]), in the record's face indices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protrusion {
    /// Its faces, ascending, the face asked about among them.
    pub faces: Vec<usize>,
    /// The faces it stands on, ascending; none of them is one of `faces`.
    pub bases: Vec<usize>,
}

/// What stands on one base.
struct Standing {
    base: usize,
    faces: BTreeSet<usize>,
}

/// One use of an edge by a face, seen from that face.
#[derive(Clone, Copy)]
struct Side {
    edge: usize,
    /// The loop it is in: 0 is the outer loop.
    in_loop: usize,
    /// The face across the edge: the face itself at a seam, `None` at a free edge or one of more
    /// than two faces.
    across: Option<usize>,
}

/// The points an edge is judged at; `None` where its curve gives none.
type Stations = Option<Rc<[Vec3]>>;

struct Part<'a> {
    query: Query<'a>,
    /// The same faces for points, normals and distances only.
    shapes: Query<'a>,
    smooth: f64,
    /// Per face, its uses of edges.
    sides: Vec<Rc<[Side]>>,
    /// Per face, whether its shell uses it along its natural normal.
    forward: Vec<Option<bool>>,
    /// Filled as edges and faces are met.
    bends: BTreeMap<usize, Option<EdgeBend>>,
    walled: BTreeMap<usize, bool>,
    risers: BTreeMap<usize, Rc<BTreeSet<usize>>>,
    stations: BTreeMap<usize, Stations>,
}

/// Whether a face with the curvature `k` bends away from the normal it is signed towards.
fn is_away(k: f64) -> bool {
    k.is_sign_negative() && k.abs() > FLAT
}

fn sides(record: &Brep, face: usize) -> Rc<[Side]> {
    let mut out = Vec::new();
    let loops = record.faces.get(face).map_or(&[][..], |f| &f.loops);
    for (in_loop, lp) in loops.iter().enumerate() {
        let Loop::Edges { edges } = lp else { continue };
        for u in edges {
            let edge = u.edge as usize;
            let uses = record.edges.get(edge).map_or(&[][..], |e| &e.uses);
            let across = match uses {
                [a, b] if a.face as usize == face => Some(b.face as usize),
                [a, b] if b.face as usize == face => Some(a.face as usize),
                _ => None,
            };
            out.push(Side {
                edge,
                in_loop,
                across,
            });
        }
    }
    out.into()
}

impl<'a> Part<'a> {
    fn new(record: &'a Brep, smooth: f64) -> Part<'a> {
        let mut forward = vec![None; record.faces.len()];
        for shell in &record.shells {
            if let Shell::Faces { faces, .. } = shell {
                for f in faces {
                    if let Some(slot) = forward.get_mut(f.face as usize) {
                        *slot = Some(f.forward);
                    }
                }
            }
        }
        Part {
            query: Query::new(record),
            shapes: Query::of_shapes(record),
            smooth,
            sides: (0..record.faces.len()).map(|f| sides(record, f)).collect(),
            forward,
            bends: BTreeMap::new(),
            walled: BTreeMap::new(),
            risers: BTreeMap::new(),
            stations: BTreeMap::new(),
        }
    }

    fn sides(&self, face: usize) -> Rc<[Side]> {
        self.sides.get(face).cloned().unwrap_or_default()
    }

    /// The faces across `face`'s edges, itself left out.
    fn neighbours(&self, face: usize) -> impl Iterator<Item = usize> + '_ {
        self.sides
            .get(face)
            .into_iter()
            .flat_map(|sides| sides.iter())
            .filter_map(move |s| s.across.filter(|g| *g != face))
    }

    fn is_plane(&self, face: usize) -> bool {
        let face = self.query.record().faces.get(face);
        matches!(face.map(|f| &f.surface), Some(Surface::Plane { .. }))
    }

    /// The edge's own tolerance, or the record's where that is larger.
    fn tolerance(&self, edge: usize) -> f64 {
        let record = self.query.record();
        let own = record.edges.get(edge).map_or(0.0, |e| e.tolerance);
        own.max(record.tolerance)
    }

    fn bend(&mut self, edge: usize) -> Option<EdgeBend> {
        if let Some(bend) = self.bends.get(&edge) {
            return *bend;
        }
        let bend = self
            .query
            .edge_bend(edge, self.smooth, self.tolerance(edge));
        self.bends.insert(edge, bend);
        bend
    }

    /// The face across `side` where it rises from `face`: over an inside corner, or smoothly into
    /// an inside round that `face` is not a part of.
    fn riser(&mut self, face: usize, side: Side) -> Option<usize> {
        let across = side.across.filter(|g| *g != face)?;
        let rises = match self.bend(side.edge)? {
            EdgeBend::Concave => true,
            EdgeBend::Smooth { across: [a, b] } => {
                let first = self.query.edge_faces(side.edge).first() == Some(&face);
                let (own, other) = if first { (a, b) } else { (b, a) };
                own <= FLAT && other > FLAT
            }
            EdgeBend::Convex | EdgeBend::Varying | EdgeBend::Seam { .. } => false,
        };
        rises.then_some(across)
    }

    /// Whether something rises from `face` all round its outer loop.
    fn is_walled(&mut self, face: usize) -> bool {
        if let Some(walled) = self.walled.get(&face) {
            return *walled;
        }
        let sides = self.sides(face);
        let mut outer = sides.iter().filter(|s| s.in_loop == 0);
        let walled = outer.all(|s| self.riser(face, *s).is_some());
        self.walled.insert(face, walled);
        walled
    }

    /// The faces that rise from `base`; from one walled in all round, only those that rise from its
    /// inner loops.
    fn risers(&mut self, base: usize) -> Rc<BTreeSet<usize>> {
        if let Some(risers) = self.risers.get(&base) {
            return Rc::clone(risers);
        }
        let walled = self.is_walled(base);
        let sides = self.sides(base);
        let from = sides.iter().filter(|s| !walled || s.in_loop > 0);
        let risers: Rc<BTreeSet<usize>> =
            Rc::new(from.filter_map(|s| self.riser(base, *s)).collect());
        self.risers.insert(base, Rc::clone(&risers));
        risers
    }

    fn protrusion(&mut self, face: usize) -> Option<Protrusion> {
        let mut found: Vec<Standing> = Vec::new();
        for base in self.nearest_bases(face) {
            if let Some(faces) = self.standing_on(base, face) {
                found.push(Standing { base, faces });
            }
        }
        let mut kept: Vec<&Standing> = Vec::new();
        for b in &found {
            if !found.iter().any(|other| self.outranked(b, other)) {
                kept.push(b);
            }
        }
        let (first, rest) = kept.split_first()?;
        let on_all = |f: &usize| rest.iter().all(|b| b.faces.contains(f));
        let common: BTreeSet<usize> = first.faces.iter().copied().filter(on_all).collect();
        let mut faces = self.joined(face, |_, f| common.contains(&f));
        let mut bases: Vec<usize> = kept.iter().map(|b| b.base).collect();
        if !self.sticks_out(&faces) {
            // One end of a boss that hangs over the plate's side: it stands on the top and on the
            // side, and no more of the boss does on both.
            let most = kept.iter().rev().max_by_key(|b| b.faces.len())?;
            faces.clone_from(&most.faces);
            bases = vec![most.base];
        }
        bases.retain(|b| !self.risers(*b).is_disjoint(&faces));
        bases.sort_unstable();
        Some(Protrusion {
            faces: faces.into_iter().collect(),
            bases,
        })
    }

    /// The faces something rises from, by how many edges away from `face` they are.
    fn nearest_bases(&mut self, face: usize) -> Vec<usize> {
        let mut seen = BTreeSet::from([face]);
        let mut next = VecDeque::from([face]);
        let mut bases = Vec::new();
        while let Some(f) = next.pop_front() {
            if f != face && !self.risers(f).is_empty() {
                bases.push(f);
                if bases.len() == MAX_BASES {
                    break;
                }
            }
            next.extend(self.neighbours(f).filter(|g| seen.insert(*g)));
        }
        bases
    }

    /// What stands on `base` and holds `face`. `None` where `face` does not stand on it, where none
    /// of what does rises from `base`, or where it does not stick out.
    fn standing_on(&mut self, base: usize, face: usize) -> Option<BTreeSet<usize>> {
        let risers = self.risers(base);
        // A plane's point and normal are the same everywhere.
        let plane = self
            .is_plane(base)
            .then(|| self.tangent(base, Vec3::ZERO))
            .flatten();
        let mut off = BTreeMap::new();
        let faces = self.joined(face, |part, f| {
            f != base && part.lies_outside(base, plane, f, risers.contains(&f), &mut off)
        });
        let stands = !risers.is_disjoint(&faces)
            && !self.is_host(base, &faces)
            && !self.lines_a_pocket(&faces)
            && self.sticks_out(&faces);
        stands.then_some(faces)
    }

    /// Whether `faces` hold a floor without all the walls round it, as a pocket's floor beside one
    /// of its walls is. A blind hole in a boss is there with its walls; a dome or a strut between
    /// two walls, walled in as a floor is, curves round the material and is none.
    fn lines_a_pocket(&mut self, faces: &BTreeSet<usize>) -> bool {
        faces.iter().any(|f| {
            self.is_walled(*f)
                && self
                    .sides(*f)
                    .iter()
                    .any(|s| s.in_loop == 0 && s.across.is_some_and(|g| !faces.contains(&g)))
                && !self.is_round(*f)
        })
    }

    /// Whether `faces`, outside `base`'s surface, are what `base` stands on and not the other way
    /// round: it comes up through one of them (its foot in an inner loop there, or past a foot
    /// fillet there), as a round boss does from a plate. Where something comes up through them in a
    /// second place they are a collar, with the shaft on both sides.
    fn is_host(&mut self, base: usize, faces: &BTreeSet<usize>) -> bool {
        let mut through = BTreeSet::new();
        let mut is_through = false;
        for f in faces {
            for s in self.sides(*f).iter().filter(|s| s.in_loop > 0) {
                let Some(g) = self.riser(*f, *s) else {
                    continue;
                };
                let outside: Vec<usize> = if !faces.contains(&g) {
                    vec![g]
                } else if matches!(self.bend(s.edge), Some(EdgeBend::Smooth { .. })) {
                    self.neighbours(g).filter(|h| !faces.contains(h)).collect()
                } else {
                    Vec::new()
                };
                if !outside.is_empty() {
                    through.insert((*f, s.in_loop));
                    is_through |= outside.contains(&base);
                }
            }
        }
        is_through && through.len() == 1
    }

    /// `face` and the faces joined to it, edge by edge, through faces `keep` takes; empty where it
    /// does not take `face`.
    fn joined(
        &mut self,
        face: usize,
        mut keep: impl FnMut(&mut Self, usize) -> bool,
    ) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let mut met = BTreeSet::from([face]);
        let mut next = vec![face];
        while let Some(f) = next.pop() {
            if keep(self, f) {
                out.insert(f);
                next.extend(self.neighbours(f).filter(|g| met.insert(*g)));
            }
        }
        out
    }

    /// Whether `b` is no base of its own beside `other`: it is itself part of what stands on
    /// `other`, and what stands on it rises from `other` too (one arm of a cross-shaped boss seen
    /// from the side of the next arm). Where each stands on the other (a plate and a wall with a
    /// gusset between) neither outranks the other, except a flat base a curved one.
    fn outranked(&mut self, b: &Standing, other: &Standing) -> bool {
        b.base != other.base
            && other.faces.contains(&b.base)
            && !self.risers(other.base).is_disjoint(&b.faces)
            && (!b.faces.contains(&other.base)
                || (self.is_plane(other.base) && !self.is_plane(b.base)))
    }

    /// Whether `faces` have a side turned outwards, which a pocket's walls and floor do not.
    fn sticks_out(&mut self, faces: &BTreeSet<usize>) -> bool {
        for f in faces {
            for s in self.sides(*f).iter() {
                let Some(g) = s.across.filter(|g| g != f && faces.contains(g)) else {
                    continue;
                };
                let outside = match self.bend(s.edge) {
                    Some(EdgeBend::Convex) => true,
                    Some(EdgeBend::Smooth { across }) => {
                        across.iter().all(|k| *k <= FLAT) && across.iter().any(|k| is_away(*k))
                    }
                    _ => false,
                };
                if outside && s.in_loop == 0 && !self.is_rim(g, s.edge) {
                    return true;
                }
            }
        }
        faces.iter().any(|f| self.is_round(*f))
    }

    /// Whether `edge` is in an inner loop of `face`: on the flat round a hole, its rim.
    fn is_rim(&self, face: usize, edge: usize) -> bool {
        self.sides(face)
            .iter()
            .any(|s| s.edge == edge && s.in_loop > 0)
    }

    /// Whether `face` curves round the material and nowhere away from it, at every point of its
    /// boundary that can be read.
    fn is_round(&mut self, face: usize) -> bool {
        let record = self.query.record();
        let (Some(of), Some(Some(forward))) =
            (record.faces.get(face), self.forward.get(face).copied())
        else {
            return false;
        };
        let (surface, turned) = shape(of);
        let Ok(surface) = ExactSurface::new(surface) else {
            return false;
        };
        let forward = forward != turned;
        let mut round = false;
        for (p, on) in self.outline(face) {
            let read = surface
                .project(p, None, on)
                .and_then(|[u, v]| principal_curvatures(&surface.partials(u, v)?));
            // Signed towards the natural normal, `k1 >= k2`: round the material is away from the
            // outward one.
            match read {
                Some([k1, k2]) if forward && k1 <= FLAT => round |= is_away(k2),
                Some([k1, k2]) if !forward && !is_away(k2) => round |= k1 > FLAT,
                Some(_) => return false,
                None => {}
            }
        }
        round
    }

    /// Whether `face` lies on the outer side of `base`'s surface: no part of its boundary below it,
    /// and some of it above, or all of it on the surface and `rises` from it (a dome). `off` keeps
    /// what is found of `base` and each edge, which two faces share.
    fn lies_outside(
        &mut self,
        base: usize,
        plane: Option<(Vec3, Vec3)>,
        face: usize,
        rises: bool,
        off: &mut BTreeMap<usize, Option<bool>>,
    ) -> bool {
        let mut above = rises;
        for s in self.sides(face).iter() {
            let known = off.get(&s.edge).copied();
            let edge = known.unwrap_or_else(|| self.edge_above(base, plane, s.edge));
            off.insert(s.edge, edge);
            match edge {
                Some(edge) => above |= edge,
                None => return false,
            }
        }
        above
    }

    /// Whether some of edge `e` is above `base`'s surface, the rest of it on it; `None` where some
    /// of it is below, or cannot be read.
    fn edge_above(&mut self, base: usize, plane: Option<(Vec3, Vec3)>, e: usize) -> Option<bool> {
        let on = self.tolerance(e).max(ON);
        let mut above = false;
        for p in self.stations(e)?.iter() {
            let (foot, normal) = plane.or_else(|| self.tangent(base, *p))?;
            let height: f64 = plane_distance(of(*p), of(foot), of(normal));
            // A height that is no number is not on the outer side.
            if !(height > 0.0 || height.abs() <= on) {
                return None;
            }
            above |= height > on;
        }
        Some(above)
    }

    /// The point of `base`'s surface nearest `p`, and the unit normal out of the material there.
    fn tangent(&self, base: usize, p: Vec3) -> Option<(Vec3, Vec3)> {
        let uv = self.shapes.face_uv(base, p, f64::INFINITY)?;
        Some((
            self.shapes.face_point(base, uv)?,
            self.shapes.face_normal(base, uv)?,
        ))
    }

    /// Points of edge `e`'s exact curve, its ends among them.
    fn stations(&mut self, e: usize) -> Stations {
        if let Some(stations) = self.stations.get(&e) {
            return stations.clone();
        }
        let stations: Stations = self.query.edge_points(e, SAG).map(|points| {
            let step = points.len().div_ceil(STATIONS).max(1);
            let last = points.last().map(|(_, p)| *p);
            let some = points.iter().step_by(step).map(|(_, p)| *p);
            some.chain(last).collect()
        });
        self.stations.insert(e, stations.clone());
        stations
    }

    /// The points of `face`'s boundary, each with how far off the face it may be.
    fn outline(&mut self, face: usize) -> Vec<(Vec3, f64)> {
        let mut out = Vec::new();
        for s in self.sides(face).iter() {
            let on = self.tolerance(s.edge).max(ON);
            let stations = self.stations(s.edge);
            out.extend(stations.iter().flat_map(|e| e.iter()).map(|p| (*p, on)));
        }
        out
    }
}

/// The boss, rib or wing that face `face` of `record` is on: every face that stands on the same
/// base, with foot fillets, blind holes and what stands on it, by the rules in the module
/// documentation. Faces that turn by no more than `smooth` radians (in `(0, π/2)`) across an edge
/// run on into each other there. `None` where `face` is on none, or is out of range.
#[must_use]
pub fn protrusion(record: &Brep, face: usize, smooth: f64) -> Option<Protrusion> {
    if face >= record.faces.len() {
        return None;
    }
    Part::new(record, smooth).protrusion(face)
}

#[cfg(test)]
mod tests;
