//! A construction point can be `{"type": "coordinates", "at": [x, y, z], "from": <reference>}`
//! (#18125): X, Y and Z as length expressions, measured from the origin of its component, or with
//! `from` along the same axes from that point. A plain number is in millimetres, as in every other
//! placement. Older designs have no such point and open unchanged. The last release warns about
//! the newer format number, keeps the point as it was saved and builds the rest of the design.
