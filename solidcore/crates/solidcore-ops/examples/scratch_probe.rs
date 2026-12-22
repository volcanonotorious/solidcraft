//! Scratch, never committed: `scratch_probe OP A.smb B.smb [OUT]`: a boolean of two bodies.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout, clippy::indexing_slicing, clippy::panic)]
use solidcore_ops::boolean::{boolean, BooleanOp};
use solidcore_ops::body::Body;
use solidcore_ops::check::CheckLevel;
use solidcore_ops::session;

fn show(name: &str, b: &Body, out: Option<&str>) {
    let c = b.counts();
    let v = b.volume(1e-10);
    let r = b.check(CheckLevel::All).map(|r| (r.is_valid(), r.failed_tests()));
    println!("{name}: counts {c:?} volume {v:?} tol {:?} check {r:?}", b.tolerance());
    if let Some(out) = out {
        let (rec, _) = b.to_record().unwrap();
        std::fs::write(format!("{out}{name}.json"), serde_json::to_string(&rec).unwrap()).unwrap();
        std::fs::write(format!("{out}{name}.smb"), b.to_smb(true).unwrap()).unwrap();
    }
}

fn read(p: &str) -> Body {
    let d = std::fs::read(p).unwrap();
    if p.ends_with(".json") {
        let rec = serde_json::from_slice(&d).unwrap();
        return Body::from_record(&rec, true).unwrap().0;
    }
    Body::from_smb(d.clone(), true).or_else(|_| Body::from_smb(d, false)).unwrap()
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let names: Vec<&str> = solidcore::kernel::UpstreamFixes::all().flags().filter(|&(_, on)| on).map(|(n, _)| n).collect();
    session::set_fixes(names).unwrap();
    let (x, y) = (read(&a[1]), read(&a[2]));
    let out = a.get(3).map(String::as_str);
    show("A", &x, out);
    show("B", &y, out);
    for op in a[0].split(',') {
        let o = match op { "union" => BooleanOp::Union, "subtract" => BooleanOp::Subtract, _ => BooleanOp::Intersect };
        let t = std::time::Instant::now();
        match boolean(x.copy().unwrap(), y.copy().unwrap(), o) {
            Ok(Some(b)) => show(op, &b, out),
            Ok(None) => println!("{op}: empty"),
            Err(e) => println!("{op}: REFUSED {e} | {:?}", session::take_failure_detail()),
        }
        println!("  ({:?})", t.elapsed());
    }
}
