//! A configuration can set which configuration of its own design a linked component shows
//! (#22155). Saved: a configuration table column `{"component_configuration": <component id>}`,
//! whose cells are empty (the linked design's saved state) or JSON text naming a row of that
//! design, `{"row": <id>, "identity": <creation identity>, "name": <as it was picked>}`. The link
//! still says which row the component shows now. An older design has no such column: each linked
//! component keeps the one row its link has, as before. The last release opens a design that has
//! such a column with a warning about the newer format: it can't read that configuration table, so
//! it opens the design without the table, each component as it was last shown, and saving keeps
//! the table as it came.
