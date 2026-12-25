//! Drawings taken apart and simple shapes, against areas worked out by hand.

use std::f64::consts::PI;

use edge_svg::{SimpleKind, SimpleShape, Split, hex, parse, shapes, split, tolerance};

/// A drawing 100 mm square, a unit a millimetre.
fn taken_apart(inside: &str) -> Split {
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="100mm" viewBox="0 0 100 100">{inside}</svg>"#
    );
    split(&parse(text.as_bytes()).unwrap()).unwrap()
}

/// The area of a file's shapes, and the box round them.
fn measured(data: &[u8]) -> (f64, [f64; 2]) {
    let image = parse(data).unwrap();
    let found = shapes(&image, tolerance(1.0)).unwrap();
    let all = || found.iter().flat_map(|one| &one.shape);
    let (low, high) = edge_text::extents(all()).unwrap();
    (
        all().map(|one| one.area_mm2()).sum(),
        [high.x - low.x, high.y - low.y].map(|v| v as f64 * edge_svg::SCALE),
    )
}

#[track_caller]
fn near(found: f64, wanted: f64, by: f64) {
    assert!((found - wanted).abs() < by, "{found} for {wanted}");
}

#[test]
fn what_is_painted_later_cuts_away_what_it_covers() {
    let found = taken_apart(
        r##"<rect x="0" y="0" width="40" height="20" fill="#ff0000"/>
           <rect x="30" y="10" width="20" height="20" fill="blue" stroke="orange" stroke-width="2"/>
           <rect x="5" y="5" width="10" height="10" fill="rgb(255,0,0)"/>
           <rect x="6" y="6" width="2" height="2"/>
           <rect x="0" y="60" width="10" height="10" fill="lime"/>
           <rect x="0" y="60" width="10" height="10" fill="white"/>"##,
    );
    // The lime square lies wholly under the white one.
    assert_eq!(found.covered, 1);
    let ids: Vec<usize> = found.parts.iter().map(|part| part.id).collect();
    assert_eq!(ids, [0, 2, 3, 4, 6, 10]);
    let areas = [
        // Less the corner under the blue one with its stroke, and the red one.
        800.0 - 11.0 * 11.0 - 100.0,
        // Its stroke is painted over its own edge.
        18.0 * 18.0,
        22.0 * 22.0 - 18.0 * 18.0,
        96.0,
        4.0,
        100.0,
    ];
    for (part, area) in found.parts.iter().zip(areas) {
        near(part.area, area, 0.01);
        near(measured(&part.data).0, area, 0.01);
    }
    let colours: Vec<_> = (found.colours().iter())
        .map(|one| (hex(one.colour), one.parts.clone(), one.area.round()))
        .collect();
    let of = |colour: &str, parts: &[usize], area: f64| (colour.to_owned(), parts.to_vec(), area);
    assert_eq!(
        colours,
        [
            of("#ff0000", &[0, 3], 675.0),
            of("#0000ff", &[1], 324.0),
            of("#ffa500", &[2], 160.0),
            of("#000000", &[4], 4.0),
            of("#ffffff", &[5], 100.0),
        ]
    );
}

#[test]
fn parts_know_where_in_the_drawing_they_are() {
    let found = taken_apart(
        r#"<rect x="10" y="10" width="20" height="10"/><rect x="60" y="40" width="10" height="30"/>"#,
    );
    // The box round both is 10 to 70 and 10 to 70, its middle at 40, 40.
    let offsets: Vec<_> = found.parts.iter().map(|part| part.offset).collect();
    assert_eq!(offsets, [[-20.0, 25.0], [25.0, -15.0]]);
    let [wide, tall] = measured(&found.parts[1].data).1;
    near(wide, 10.0, 0.001);
    near(tall, 30.0, 0.001);
}

#[test]
fn a_gradient_goes_by_its_first_stop_and_groups_hand_on_their_colour() {
    let found = taken_apart(
        r##"<defs>
             <linearGradient id="a"><stop offset="90%" stop-color="blue"/><stop offset="0.1" style="stop-color: #0f0"/></linearGradient>
             <radialGradient id="b" xlink:href="#a"/>
           </defs>
           <g fill="teal"><rect width="10" height="10"/><rect x="20" width="10" height="10" style="fill:#123456"/></g>
           <rect x="40" width="10" height="10" fill="url(#b)"/>
           <rect x="60" width="10" height="10"/>"##,
    );
    let colours: Vec<String> = found.parts.iter().map(|part| hex(part.colour)).collect();
    assert_eq!(colours, ["#008080", "#123456", "#00ff00", "#000000"]);
}

#[test]
fn specks_and_slivers_are_no_parts() {
    let found = taken_apart(
        r#"<rect width="50" height="50"/>
           <rect width="50" height="49.997" fill="red"/>
           <rect x="70" width="0.05" height="0.05"/>"#,
    );
    assert_eq!(found.covered, 2);
    assert_eq!(found.parts.len(), 1);
    assert!(taken_apart("").parts.is_empty());
}

#[test]
fn simple_shapes_are_as_wide_as_they_are_asked_for() {
    let of = |kind: SimpleKind| SimpleShape {
        kind,
        size: 20.0,
        ..SimpleShape::default()
    };
    let half = |sides: f64| (PI / sides).tan();
    for (kind, tall, area) in [
        (SimpleKind::Circle, 20.0, 100.0 * PI),
        (SimpleKind::Square, 20.0, 400.0),
        (
            SimpleKind::Triangle,
            20.0 * 0.75f64.sqrt(),
            100.0 * 3f64.sqrt(),
        ),
        // On an edge, a corner to each side: 20 across the corners.
        (
            SimpleKind::Hexagon,
            20.0 * 0.75f64.sqrt(),
            150.0 * 3f64.sqrt(),
        ),
        (SimpleKind::Octagon, 20.0, 800.0 * half(8.0)),
        (SimpleKind::Ring, 20.0, 75.0 * PI),
    ] {
        let (data, size) = of(kind).file().unwrap();
        let (found, wide) = measured(&data);
        near(found, area, 0.2);
        for (at, wanted) in [20.0, tall].into_iter().enumerate() {
            near(size[at], wanted, 0.002);
            near(wide[at], wanted, 0.002);
        }
        let read = SimpleShape::read(&data).unwrap();
        assert_eq!(read, of(kind));
        assert_eq!(SimpleKind::of(kind.key()), Some(kind));
    }
}

#[test]
fn corners_are_rounded_and_the_width_kept() {
    let square = SimpleShape {
        kind: SimpleKind::Square,
        size: 10.0,
        corner: 2.0,
        ..SimpleShape::default()
    };
    let (data, size) = square.file().unwrap();
    assert_eq!(size, [10.0, 10.0]);
    near(measured(&data).0, 100.0 - 4.0 * (4.0 - PI), 0.1);
    // A star gets narrower by its rounded points, and is as wide again.
    let star = SimpleShape {
        kind: SimpleKind::Star,
        points: 7,
        inner: 0.4,
        corner: 0.5,
        ..square
    };
    let (data, size) = star.file().unwrap();
    assert_eq!(size[0], 10.0);
    near(measured(&data).1[0], 10.0, 0.002);
    assert_eq!(SimpleShape::read(&data), Some(star));
    // Rounder than it can be: left with its corners.
    let round = SimpleShape {
        corner: 5.5,
        ..square
    };
    near(measured(&round.file().unwrap().0).0, 100.0, 0.01);
}

#[test]
fn only_a_file_made_of_a_shape_is_one() {
    assert_eq!(SimpleShape::read(b"<svg/>"), None);
    let held = |json: &str| {
        let text = format!(r#"<svg><metadata id="edgeslicer-shape">{json}</metadata></svg>"#);
        SimpleShape::read(text.as_bytes())
    };
    assert_eq!(held("{"), None);
    assert_eq!(held(r#"{"type":"blob"}"#), None);
    assert_eq!(held(r#"{"type":"star","size":"wide"}"#), None);
    let star = held(r#"{"type":"star","size":1e9,"star_points":-4,"inner_ratio":0}"#).unwrap();
    assert_eq!((star.size, star.points, star.inner), (500.0, 3, 0.05));
}
