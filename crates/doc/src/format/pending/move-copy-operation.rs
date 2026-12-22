//! A Move that copies bodies may save an `operation`: its copies join, cut or intersect other
//! bodies, the feature's participants, instead of staying bodies of their own (#24379). An older
//! design has none, and its copies stay bodies of their own, as they always did. The last release
//! opens a design with one with a warning about the newer format, makes each copy a body of its
//! own there, and keeps the field it cannot read when saving.
