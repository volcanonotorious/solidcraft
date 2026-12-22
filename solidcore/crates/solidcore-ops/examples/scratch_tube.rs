//! Scratch, never committed: a ball on the end of a swept tube whose section is off square.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout, clippy::indexing_slicing, clippy::panic)]
use solidcore_ops::boolean::{boolean, BooleanOp};
use solidcore_ops::check::CheckLevel;
use solidcore_ops::sweep::{sweep_placed, Curve, SweepFrame};
use solidcore_ops::{make_sphere, session};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<&str> = solidcore::kernel::UpstreamFixes::all().flags().filter(|&(_, on)| on).map(|(n, _)| n).collect();
    session::set_fixes(names).unwrap();
    let ops = args[0].clone();
    for deg in &args[1..] {
        let a = deg.parse::<f64>().unwrap().to_radians();
        let tube = || {
            let circle = Curve::Arc { center: [0.0; 3], axis: [a.cos(), a.sin(), 0.0], reference: [0.0, 0.0, 1.0], radius: 1.0, start: 0.0, end: std::f64::consts::TAU };
            let path = [Curve::Line { start: [0.0; 3], end: [20.0, 0.0, 0.0] }];
            sweep_placed(&[circle], &path, SweepFrame::Follow, true).unwrap().0
        };
        let ball = || make_sphere([20.0, 0.0, 0.0], 1.0).unwrap();
        // the ball inside the tube: half of the ball inside the endless elliptic cylinder
        let n = 200_000;
        let h = std::f64::consts::TAU / f64::from(n);
        let common: f64 = (0..n).map(|i| { let s = (a.sin() * (f64::from(i) * h).cos()).abs(); (1.0 - s.powi(3)) / (3.0 * (1.0 - s * s)) }).sum::<f64>() * h * a.cos();
        let (vt, vb) = (20.0 * std::f64::consts::PI * a.cos(), 4.0 * std::f64::consts::PI / 3.0);
        println!("== {deg} deg: tube {:.9} want {vt:.9} counts {:?}", tube().volume(1e-10).unwrap(), tube().counts().unwrap());
        for op in ops.split(',') {
            let (o, want) = match op { "union" => (BooleanOp::Union, vt + vb - common), "subtract" => (BooleanOp::Subtract, vt - common), _ => (BooleanOp::Intersect, common) };
            let t = std::time::Instant::now();
            match boolean(tube(), ball(), o) {
                Ok(Some(b)) => {
                    let v = b.volume(1e-10).unwrap();
                    let r = b.check(CheckLevel::All).unwrap();
                    println!("{op}: {v:.9} want {want:.9} (off {:.2e}) counts {:?} valid {} tol {:?} {:?}", v - want, b.counts().unwrap(), r.is_valid(), b.tolerance().unwrap(), t.elapsed());
                }
                Ok(None) => println!("{op}: empty"),
                Err(e) => println!("{op}: REFUSED {e} | {:?}", session::take_failure_detail()),
            }
        }
    }
}
