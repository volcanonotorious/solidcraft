//! Typed coordinates through real keys: the first point, the next ones, and what stays as it was.

use serde_json::json;
use solidcraft_engine::geom::prelude::*;

use super::NextPoint;
use crate::scenario::Harness;
use cad_values::Vec2;

fn sketch(units: Option<&str>) -> Harness {
    let mut h = Harness::new();
    if let Some(units) = units {
        h.app.run("document.units", json!({"units": units})).unwrap();
    }
    h.app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    h.settle();
    h
}

fn start(h: &mut Harness, command: &str) {
    h.step(&json!({"start": command})).unwrap();
    h.step(&json!({"move": {"sketch": [12, 7]}})).unwrap();
    h.settle();
}

/// Type `text` one real key at a time, as a keyboard sends it.
fn keys(h: &mut Harness, text: &str) {
    for c in text.chars() {
        let mut events = Vec::new();
        if let Some(key) = egui::Key::from_name(&c.to_string()) {
            events.push(egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE });
        }
        events.push(egui::Event::Text(c.to_string()));
        h.frame_with(events);
        h.frames(2);
    }
}

fn press(h: &mut Harness, key: &str) {
    h.step(&json!({"key": key})).unwrap();
    h.frames(2);
}

/// Type a pair of coordinates and place the point with Enter.
fn enter(h: &mut Harness, x: &str, y: &str) {
    keys(h, x);
    press(h, "Tab");
    keys(h, y);
    press(h, "Enter");
}

fn labels(h: &Harness) -> Vec<&'static str> {
    h.app.tool.as_ref().unwrap().dims.iter().map(|b| b.label).collect()
}

fn drawn(h: &Harness) -> solidcraft_engine::sketch::Sketch {
    h.app.session.world_state().unwrap().sketch(h.app.session.active_sketch.unwrap()).unwrap().sketch.clone()
}

fn last_point(h: &Harness) -> Vec2 {
    h.app.tool.as_ref().unwrap().pts.last().unwrap().0
}

fn choose(h: &mut Harness, target: &str) {
    h.step(&json!({"click": {"handle": format!("sketch_palette:next_point:{target}")}})).unwrap();
    h.step(&json!({"move": {"sketch": [12, 7]}})).unwrap();
    h.settle();
}

fn near(p: Vec2, x: f64, y: f64) {
    assert!(p.dist(Vec2::new(x, y)) < 1e-9, "{p:?}, not ({x}, {y})");
}

/// The first point goes exactly where its X and Y say, whatever the tool; letters still start
/// other tools before a digit is typed, and the shape's own boxes follow.
#[test]
fn a_first_point_takes_typed_x_and_y() {
    for command in ["sketch.line", "sketch.rectangle.two_point", "sketch.circle.center", "sketch.ellipse", "sketch.spline.fit_point"] {
        let mut h = sketch(None);
        start(&mut h, command);
        assert!(labels(&h).is_empty(), "{command}: no boxes until a digit");
        keys(&mut h, "-12.5");
        assert_eq!(labels(&h), ["X", "Y"], "{command}");
        press(&mut h, "Tab");
        keys(&mut h, "4");
        press(&mut h, "Enter");
        let tool = h.app.tool.as_ref().unwrap();
        assert_eq!(tool.pts.len(), 1, "{command}: {:?}", h.app.status);
        near(last_point(&h), -12.5, 4.0);
        assert!(!labels(&h).contains(&"X"), "{command}: the next point has the shape's own boxes: {:?}", labels(&h));
    }
    let mut h = sketch(None);
    start(&mut h, "sketch.rectangle.two_point");
    press(&mut h, "L");
    assert_eq!(h.app.tool.as_ref().map(|t| t.cmd), Some("sketch.line"), "a letter is a shortcut");
}

/// Units come with the number; a bare number is in the design's unit, and a parameter works.
#[test]
fn typed_coordinates_take_units_and_expressions() {
    let mut h = sketch(None);
    h.app.run("parameters.add", json!({"name": "reach", "expression": "30 mm"})).unwrap();
    start(&mut h, "sketch.point");
    enter(&mut h, "1 in", "reach / 2");
    let sk = drawn(&h);
    assert!(sk.points.iter().any(|p| p.pos.dist(Vec2::new(25.4, 15.0)) < 1e-9), "{:?} {:?}", sk.points, h.app.status);
    assert!(sk.constraints.is_empty(), "a typed place adds no dimension: {:?}", sk.constraints);
    // The tool goes on: another point can be typed at once.
    enter(&mut h, "3", "-4");
    assert!(drawn(&h).points.iter().any(|p| p.pos.dist(Vec2::new(3.0, -4.0)) < 1e-9), "{:?}", h.app.status);

    let mut h = sketch(Some("in"));
    start(&mut h, "sketch.line");
    enter(&mut h, "2", "10 mm");
    near(last_point(&h), 50.8, 10.0);
}

/// A click places the point too, and a coordinate that is not typed is the pointer's.
#[test]
fn an_untyped_coordinate_follows_the_pointer() {
    let mut h = sketch(None);
    start(&mut h, "sketch.line");
    keys(&mut h, "40");
    h.step(&json!({"move": {"sketch": [20, 9]}})).unwrap();
    h.settle();
    let y = h.app.tool.as_ref().unwrap().hover.as_ref().unwrap().0.y;
    press(&mut h, "Enter");
    near(last_point(&h), 40.0, y);
}

/// The palette's Next Point row switches the later points to coordinates from the origin or from
/// the last point. An outline typed back to its start closes, with its corners exactly in place.
#[test]
fn an_outline_is_drawn_from_typed_coordinates_and_closes() {
    let area = |h: &Harness| {
        let state = h.app.session.world_state().unwrap();
        let sketch = state.sketch(h.app.session.active_sketch.unwrap()).unwrap();
        assert_eq!(sketch.profiles.len(), 1, "one closed profile: {:?}", h.app.status);
        sketch.profiles[0].area
    };
    // From the origin: a right trapezium, (50 + 30) / 2 x 20.
    let mut h = sketch(None);
    start(&mut h, "sketch.line");
    enter(&mut h, "5", "5");
    choose(&mut h, "position");
    assert_eq!(labels(&h), ["X", "Y"]);
    for (x, y) in [("55", "5"), ("35", "25"), ("5", "25"), ("5", "5")] {
        enter(&mut h, x, y);
    }
    assert_eq!(drawn(&h).curves.len(), 4);
    assert!((area(&h) - 800.0).abs() < 1e-9, "{}", area(&h));
    assert!(h.app.tool.as_ref().unwrap().pts.is_empty(), "the chain closed on its first point");
    assert_eq!(h.app.tool.as_ref().unwrap().next_point, NextPoint::Position, "the choice stays");

    // The same outline from offsets.
    let mut h = sketch(None);
    start(&mut h, "sketch.line");
    enter(&mut h, "5", "5");
    choose(&mut h, "offset");
    assert_eq!(labels(&h), ["ΔX", "ΔY"]);
    for (x, y) in [("50", "0"), ("-20", "20"), ("-30", "0"), ("0", "-20")] {
        enter(&mut h, x, y);
    }
    assert!((area(&h) - 800.0).abs() < 1e-9, "{}", area(&h));
}

/// A line typed a little off horizontal stays off it: no snap moves a typed point.
#[test]
fn a_typed_point_is_not_pulled_onto_an_axis() {
    let mut h = sketch(None);
    start(&mut h, "sketch.line");
    enter(&mut h, "1", "2");
    choose(&mut h, "offset");
    enter(&mut h, "50", "0.5");
    near(last_point(&h), 51.0, 2.5);
}

/// Values that a point does not give keep their box beside the coordinates.
#[test]
fn a_polygon_keeps_its_sides_box() {
    let mut h = sketch(None);
    start(&mut h, "sketch.polygon.inscribed");
    enter(&mut h, "0.5", "1");
    choose(&mut h, "offset");
    assert_eq!(labels(&h), ["ΔX", "ΔY", "Sides"]);
    keys(&mut h, "10");
    press(&mut h, "Tab");
    keys(&mut h, "0");
    press(&mut h, "Tab");
    keys(&mut h, "4");
    press(&mut h, "Enter");
    let state = h.app.session.world_state().unwrap();
    let sketch = state.sketch(h.app.session.active_sketch.unwrap()).unwrap();
    assert_eq!(sketch.profiles.len(), 1, "{:?}", h.app.status);
    // A square on a circle of radius 10.
    assert!((sketch.profiles[0].area - 200.0).abs() < 1e-6, "{}", sketch.profiles[0].area);
}

/// Text that is no length is refused in its box, and a definition, which nothing would keep.
#[test]
fn a_refused_coordinate_stays_in_its_box() {
    for bad in ["5 +", "9e99", "1 deg"] {
        let mut h = sketch(None);
        start(&mut h, "sketch.line");
        enter(&mut h, bad, "3");
        let tool = h.app.tool.as_ref().unwrap();
        assert!(tool.pts.is_empty(), "{bad}");
        assert_eq!(tool.dims[0].value, bad);
        assert!(h.app.status.as_ref().is_some_and(|s| s.2), "{bad}: says why");
    }
}
