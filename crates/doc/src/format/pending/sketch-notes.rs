//! A sketch can hold notes (`notes: [{id, at, text}]` in the sketch, #8092): text pinned to a
//! place on the sketch plane, for people to read. No feature reads them. Its Sketch Palette
//! options can hide them (`view.hide_notes`). Older designs have no notes and open unchanged. The
//! last release warns about the newer format number, opens the design with all its geometry, does
//! not show the notes, and keeps them as data it doesn't know, so saving there loses none.
