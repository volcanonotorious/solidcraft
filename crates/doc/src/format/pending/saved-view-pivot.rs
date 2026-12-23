//! A named view may keep the pivot placed when it was saved (`named_views[].pivot`, a world point in
//! mm; #18124), and restoring the view places that pivot again. Older designs' views have none, and
//! restoring one leaves the pivot as it is, as before. The last release warns about the newer format
//! number, turns to such a view without its pivot and keeps what it cannot read
//! (`crates/doc/src/newer_file.rs`).
