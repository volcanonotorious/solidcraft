//! Lock Snap Target (`crate::snap_lock`) in a 2D sketch. A sketch point query (`sketch_point_at`)
//! answers with the locked target instead of looking for the nearest one:
//! - a point, a midpoint, a crossing, or any place two snaps fix together stays where it is;
//! - a point on a curve slides along that curve;
//! - a point on a direction from a line, or level or plumb with a point, slides along it.
//!
//! A click that places a point ends a locked direction, and the next lock takes a new press:
//! the pointer is often square to the segment it just placed, which nobody asked to keep.
//!
//! The badges, guides and constraints of the snap stay with it, so what a click places and
//! constrains is what the badges show.

use std::cell::{Cell, RefCell};

use cad_values::Vec2;
use egui::Pos2;
use solidcraft_engine::geom::prelude::*;
use solidcraft_engine::sketch::Sketch;

use super::{CLOUD_SNAP, LINED, Lined, SNAP, SnapState, active_sketch, grid_coordinate, nearest_on_curve, running_tool};
use crate::SolveApp;
use crate::inference::Inference;
use crate::viewport::Proj;

/// A sketch point query's answer: where, and the snap argument the command takes.
type Placed = (Vec2, Option<String>);

/// What a locked sketch point may still do.
#[derive(Clone, Debug)]
enum Along {
    /// Nothing: it stays on this point (a snap argument, or plain coordinates).
    Point(Option<String>),
    /// Slide on this curve.
    Curve(String),
    /// Slide on the line through the two points.
    Line([Vec2; 2]),
    /// Slide level (`true`: the y stays) or plumb (the x stays), the other coordinate on the grid.
    Axis(bool),
}

#[derive(Clone, Debug)]
struct Lock {
    sketch: u64,
    /// The tool's last point when the target was taken: directions are measured from it.
    from: Option<Vec2>,
    along: Along,
    snap: SnapState,
    lined: Vec<Lined>,
    inferred: Vec<Inference>,
    cloud: Option<solidcraft_engine::point_cloud_pick::SketchProjection>,
}

thread_local! {
    /// The locked target of the sketch point queries, beside the snap state they share.
    static LOCK: RefCell<Option<Lock>> = const { RefCell::new(None) };
    /// The press that locked a direction has done its work: it locks nothing more.
    static SPENT: Cell<bool> = const { Cell::new(false) };
}

/// Forget the locked target. The next press takes a new one.
pub(crate) fn release() {
    SPENT.with(|s| s.set(false));
    LOCK.with(|l| *l.borrow_mut() = None);
}

/// Whether a sketch point query answers with a locked target.
pub(crate) fn locked() -> bool {
    LOCK.with(|l| l.borrow().is_some())
}

/// Whether a click ended the direction this press had locked.
pub(crate) fn spent() -> bool {
    SPENT.with(Cell::get)
}

/// Whether `at` is the locked target's place: no later adjustment moves a point off it.
pub(crate) fn is_locked_point(at: Vec2) -> bool {
    LOCK.with(|l| l.borrow().as_ref().is_some_and(|l| l.snap.at.dist(at) < 1e-9))
}

/// The sketch point under `pos`: the locked target's when there is one, else what `find` snaps
/// to, which a lock that is on then keeps.
pub(crate) fn point_at(app: &SolveApp, proj: &Proj, pos: Pos2, find: impl FnOnce() -> Option<Placed>) -> Option<Placed> {
    if !crate::snap_lock::on(app) {
        return find();
    }
    if let Some(at) = held(app, proj, pos) {
        return Some(at);
    }
    let found = find()?;
    if !spent() {
        take(app, &found);
    }
    Some(found)
}

/// Where the locked target puts the point for a pointer at `pos`; `None` with nothing locked, or
/// when the target is gone.
fn held(app: &SolveApp, proj: &Proj, pos: Pos2) -> Option<Placed> {
    let mut lock = LOCK.with(|l| l.borrow_mut().take())?;
    let sid = active_sketch(app).filter(|s| *s == lock.sketch)?;
    let st = crate::open_meshing::shown_world(app);
    let sk = &st.sketch(sid)?.sketch;
    let from = running_tool(app).0.last().copied();
    if from != lock.from {
        // A click placed a point: a direction was measured from the one before it. A place stays,
        // without what tied it to that point.
        if matches!(lock.along, Along::Line(_) | Along::Axis(_)) {
            SPENT.with(|s| s.set(true));
            return None;
        }
        lock.from = from;
        lock.snap.labels.retain(|l| !matches!(*l, "H" | "V" | "//" | "\u{22a5}" | "T" | "Ext"));
        lock.lined.clear();
        lock.inferred.clear();
    }
    let cursor = || crate::viewport::sketch_plane_cursor(app, proj, pos);
    let (at, arg) = match &lock.along {
        Along::Point(None) => (lock.snap.at, None),
        Along::Point(Some(id)) => (crate::sketch_line_arc::chain_point(sk, id, lock.snap.at)?, Some(id.clone())),
        Along::Curve(id) => on_curve(sk, id, cursor()?)?,
        Along::Line(line) => (cad_geom::loop_lines::foot(cursor()?, *line)?, None),
        Along::Axis(level) => {
            let (free, kept) = (cursor()?, lock.snap.at);
            let place = |along: f64| if *level { Vec2::new(along, kept.y) } else { Vec2::new(kept.x, along) };
            let (along, fixed) = if *level { (free.x, kept.y) } else { (free.y, kept.x) };
            // Off the grid beside an existing point, which the new one would be joined to.
            let on_grid = Some(place(grid_coordinate(app, sk, along, fixed))).filter(|p| !crate::viewport::on_existing_sketch_point(sk, *p));
            (on_grid.unwrap_or_else(|| place(along)), None)
        }
    };
    lock.snap.at = at;
    for i in &mut lock.inferred {
        i.at = at;
        i.guide.1 = at;
    }
    show(&lock);
    LOCK.with(|l| *l.borrow_mut() = Some(lock));
    Some((at, arg))
}

/// The point of curve `id` nearest `cursor`, as a snap onto the curve, or as the curve's own point
/// when it lies there (an end).
fn on_curve(sk: &Sketch, id: &str, cursor: Vec2) -> Option<Placed> {
    let index = sk.curve_index(id)?;
    let at = nearest_within(sk, index, cursor)?;
    let own = sk.curves.get(index)?.kind.point_ids().into_iter().filter_map(|p| sk.points.get(p)).find(|p| p.pos.dist(at) <= 1e-6);
    Some(own.map_or_else(|| (at, Some(format!("on:{id}:{},{}", at.x, at.y))), |p| (p.pos, Some(p.id.clone()))))
}

/// The point of curve `index` nearest `p`. A snap finds its curve near the pointer, so it can
/// take the point of the curve carried on past its ends; a locked one is often out there, and
/// stops at the nearer end. A construction line without ends has none to stop at.
pub(crate) fn nearest_within(sk: &Sketch, index: usize, p: Vec2) -> Option<Vec2> {
    let (away, at) = nearest_on_curve(sk, index, p)?;
    if sk.curves.get(index)?.infinite || (p.dist(at) - away).abs() <= 1e-9 {
        return Some(at);
    }
    let shape = sk.shape(index)?;
    let (start, end) = shape.range();
    [shape.point(start), shape.point(end)].into_iter().min_by(|a, b| a.dist(p).total_cmp(&b.dist(p)))
}

/// The locked snap's badges, guides and constraints, as a query that found it leaves them.
fn show(lock: &Lock) {
    SNAP.with(|s| *s.borrow_mut() = Some(lock.snap.clone()));
    LINED.with(|l| *l.borrow_mut() = (!lock.lined.is_empty()).then(|| (lock.snap.at, lock.lined.clone())));
    CLOUD_SNAP.with(|c| c.set(lock.cloud));
    crate::inference::clear();
    for i in &lock.inferred {
        crate::inference::add_pending(i.clone());
    }
}

/// Keep what a query just found, unless it snapped to nothing but the grid.
fn take(app: &SolveApp, (at, arg): &Placed) {
    let Some(sketch) = active_sketch(app) else { return };
    let snapped = SNAP.with(|s| s.borrow().clone()).filter(|s| s.at.dist(*at) < 1e-9 && !s.labels.is_empty());
    let snap = match (snapped, arg) {
        (Some(snap), _) => snap,
        // An existing point under the pointer is taken before any snap is looked for.
        (None, Some(_)) => {
            let mut snap = SnapState::new(*at);
            snap.push_label("Pt");
            snap.push_point(*at);
            snap
        }
        (None, None) => return,
    };
    let inferred: Vec<Inference> = crate::inference::all().into_iter().filter(|i| i.at.dist(*at) < 1e-9).collect();
    let (points, line_tool, _) = running_tool(app);
    let from = points.last().copied();
    let st = crate::open_meshing::shown_world(app);
    let Some(ss) = st.sketch(sketch) else { return };
    let along = match (snap.labels.as_slice(), arg, inferred.as_slice()) {
        (["On"], Some(on), _) => match on.strip_prefix("on:").and_then(|on| on.rsplit_once(':')) {
            Some((curve, _)) => Along::Curve(curve.to_string()),
            None => Along::Point(arg.clone()),
        },
        (["H"], None, _) => Along::Axis(true),
        (["V"], None, _) => Along::Axis(false),
        ([_], None, [one]) if line_tool => from
            .and_then(|from| crate::inference::direction_line(&ss.sketch, from, one))
            .map_or(Along::Point(None), |(origin, dir)| Along::Line([origin, origin + dir])),
        _ => Along::Point(arg.clone()),
    };
    let lock = Lock { sketch, from, along, snap, lined: super::lined_at(*at), inferred, cloud: super::cloud_snap() };
    show(&lock);
    LOCK.with(|l| *l.borrow_mut() = Some(lock));
}
