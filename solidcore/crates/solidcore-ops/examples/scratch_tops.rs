//! Scratch, never committed: two blocks whose curved tops touch along one edge. Args: OPS WIDTH GAP...
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout, clippy::indexing_slicing, clippy::panic)]
use solidcore_ops::boolean::{boolean, BooleanOp};
use solidcore_ops::check::CheckLevel;
use solidcore_ops::session;
use solidcore_ops::sweep::{extrude, Curve, DraftCorner};
use solidcore_ops::Body;

fn block(w: f64, drop: f64, floor: f64, z: f64) -> Body {
    let l = |a: [f64; 2], b: [f64; 2]| Curve::Line { start: [a[0], a[1], z], end: [b[0], b[1], z] };
    let top = Curve::Nurbs { degree: 2, points: vec![[-w, -drop, z, 1.0], [-w / 2.0, 0.0, z, 1.0], [0.0, 0.0, z, 1.0]], knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0] };
    let profile = [top, l([0.0, 0.0], [0.0, -floor]), l([0.0, -floor], [-w, -floor]), l([-w, -floor], [-w, -drop])];
    extrude(&profile, [0.0, 0.0, 1.0], 10.0, 0.0, DraftCorner::Curvature, true).unwrap()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<&str> = solidcore::kernel::UpstreamFixes::all().flags().filter(|&(_, on)| on).map(|(n, _)| n).collect();
    session::set_fixes(names).unwrap();
    let w: f64 = a[1].parse().unwrap();
    for g in &a[2..] {
        let gap: f64 = g.parse().unwrap();
        // the top of the first block `gap` below the second's at x = -30
        let drop = (0.2 + gap) * (w / 30.0) * (w / 30.0);
        let (x, y) = (|| block(w, drop, 10.0, 5.0), || block(30.0, 0.2, 20.0, 0.0));
        let (vx, vy) = (10.0 * (10.0 * w - drop * w / 3.0), 10.0 * (600.0 - 2.0));
        let common = 5.0 * (300.0 - 10.0 * (0.2 + gap.max(0.0)));
        println!("== w {w} gap {gap}: {:.9} want {vx:.9}; {:.9} want {vy:.9}", x().volume(1e-10).unwrap(), y().volume(1e-10).unwrap());
        for op in a[0].split(',') {
            let (o, want) = match op { "union" => (BooleanOp::Union, vx + vy - common), "subtract" => (BooleanOp::Subtract, vx - common), _ => (BooleanOp::Intersect, common) };
            match boolean(x(), y(), o) {
                Ok(Some(b)) => {
                    let v = b.volume(1e-10).unwrap();
                    let r = b.check(CheckLevel::All).unwrap();
                    println!("{op}: {v:.9} want {want:.9} (off {:.2e}) counts {:?} valid {} tol {:?}", v - want, b.counts().unwrap(), r.is_valid(), b.tolerance().unwrap());
                }
                Ok(None) => println!("{op}: empty"),
                Err(e) => println!("{op}: REFUSED {e} | {:?}", session::take_failure_detail()),
            }
        }
    }
}
