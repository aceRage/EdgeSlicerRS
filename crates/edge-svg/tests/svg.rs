//! Drawings read and made into shapes, against areas worked out by hand.

use std::f64::consts::PI;

use edge_svg::{Paint, SvgError, Unsupported, Warning, count_points, parse, shapes, tolerance};

fn svg(size: &str, inside: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" {size}>{inside}</svg>"#)
}

/// A drawing 100 mm square, a unit a millimetre.
fn mm(inside: &str) -> String {
    svg(
        r#"width="100mm" height="100mm" viewBox="0 0 100 100""#,
        inside,
    )
}

/// The area of each fill and stroke, by id.
fn areas(text: &str) -> Vec<(usize, f64)> {
    let image = parse(text.as_bytes()).unwrap();
    shapes(&image, tolerance(1.0))
        .unwrap()
        .iter()
        .map(|one| {
            assert!(one.healed);
            (one.id, one.shape.iter().map(|part| part.area_mm2()).sum())
        })
        .collect()
}

#[track_caller]
fn near(found: &[(usize, f64)], wanted: &[(usize, f64)], by: f64) {
    assert_eq!(found.len(), wanted.len(), "{found:?}");
    for (found, wanted) in found.iter().zip(wanted) {
        assert_eq!(found.0, wanted.0, "{found:?}");
        assert!((found.1 - wanted.1).abs() < by, "{found:?} for {wanted:?}");
    }
}

#[test]
fn each_element_is_drawn_at_its_size() {
    near(
        &areas(&mm(r#"<rect x="10" y="10" width="20" height="10"/>
             <circle cx="50" cy="50" r="10"/>
             <ellipse cx="50" cy="50" rx="10" ry="5"/>
             <polygon points="0,0 10,0 0,10"/>
             <path d="M0 0h10v10h-10z"/>
             <rect width="20" height="10" rx="5"/>"#)),
        &[
            (0, 200.0),
            (2, 100.0 * PI),
            (4, 50.0 * PI),
            (6, 50.0),
            (8, 100.0),
            (10, 200.0 - 100.0 + 25.0 * PI),
        ],
        1.6,
    );
}

#[test]
fn arcs_and_curves_come_out_as_circles() {
    let half = areas(&mm(
        r#"<path d="M0 50a10 10 0 0120 0z"/><path d="M0 50A10 10 0 1 0 20 50"/>"#,
    ));
    near(&half, &[(0, 50.0 * PI), (2, 50.0 * PI)], 1.0);
    // The same curve given whole, smooth and as quadratics.
    let curves = areas(&mm(
        r#"<path d="M0 0C0 10 10 10 10 0Z"/><path d="M0 0c0 10 10 10 10 0z"/>
        <path d="M0 0Q5 10 10 0T20 0"/>"#,
    ));
    near(&curves, &[(0, 60.0), (2, 60.0), (4, 200.0 / 3.0)], 1.0);
}

#[test]
fn units_and_the_view_box() {
    // 96 px to the inch where nothing else is said.
    let px = areas(&svg("", r#"<rect width="96" height="96"/>"#));
    near(&px, &[(0, 25.4 * 25.4)], 1e-3);
    let named = areas(&svg(
        r#"width="1in" height="2.54cm" viewBox="0 0 10 10""#,
        r#"<rect width="50%" height="10"/>"#,
    ));
    near(&named, &[(0, 25.4 * 12.7)], 1e-2);
    // Kept in shape in the middle of a wider picture, unless told not to.
    let square = r#"<rect width="10" height="10"/>"#;
    let kept = areas(&svg(
        r#"width="40mm" height="20mm" viewBox="0 0 10 10""#,
        square,
    ));
    near(&kept, &[(0, 400.0)], 1e-2);
    let filled = r#"width="40mm" height="20mm" viewBox="0 0 10 10" preserveAspectRatio="none""#;
    near(&areas(&svg(filled, square)), &[(0, 800.0)], 1e-2);
    let sliced =
        r#"width="40mm" height="20mm" viewBox="0 0 10 10" preserveAspectRatio="xMinYMin slice""#;
    near(&areas(&svg(sliced, square)), &[(0, 1600.0)], 1e-2);
    // Only one side given.
    let wide = areas(&svg(r#"width="40mm" viewBox="0 0 10 20""#, square));
    near(&wide, &[(0, 1600.0)], 1e-2);
}

#[test]
fn groups_hand_on_their_paint_and_place() {
    let text = mm(
        r##"<g fill="none" stroke="#000" stroke-width="2" transform="scale(2)">
          <g transform="translate(5,5) rotate(90)"><line x1="0" y1="0" x2="10" y2="0"/></g>
          <path style="fill:red; stroke : none" d="M0 0h1v1h-1z"/>
        </g>
        <rect width="1" height="1" display="none"/>
        <rect width="3" height="1"/>"##,
    );
    near(&areas(&text), &[(1, 80.0), (2, 4.0), (6, 3.0)], 1e-3);
}

#[test]
fn fill_rules_and_holes() {
    let star = |rule: &str| {
        areas(&mm(&format!(
            r#"<path {rule} d="M0 0h30v30h-30z M10 10h10v10h-10z"/>"#
        )))
    };
    near(&star(""), &[(0, 900.0)], 1e-3);
    near(&star(r#"fill-rule="evenodd""#), &[(0, 800.0)], 1e-3);
    let wound = areas(&mm(r#"<path d="M0 0h30v30h-30z M10 10v10h10v-10z"/>"#));
    near(&wound, &[(0, 800.0)], 1e-3);
    // Squares that touch at a corner are parted there, not lost.
    let touching = r#"<path fill-rule="evenodd" d="M0 0h10v10h-10z M10 10h10v10h-10z"/>"#;
    near(&areas(&mm(touching)), &[(0, 200.0)], 1e-3);
}

#[test]
fn strokes_have_joins_caps_and_dashes() {
    let stroke = |more: &str, d: &str| {
        let text = mm(&format!(
            r#"<path fill="none" stroke="black" stroke-width="2" {more} d="{d}"/>"#
        ));
        let found = areas(&text);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 1);
        found[0].1
    };
    let line = "M10 10h20";
    assert!((stroke("", line) - 40.0).abs() < 1e-3);
    assert!((stroke(r#"stroke-linecap="square""#, line) - 44.0).abs() < 1e-3);
    assert!((stroke(r#"stroke-linecap="round""#, line) - 40.0 - PI).abs() < 0.02);
    // A corner of a square: whole, cut, round.
    let square = "M10 10h20v20h-20z";
    assert!((stroke("", square) - 160.0).abs() < 1e-3);
    assert!((stroke(r#"stroke-linejoin="bevel""#, square) - 158.0).abs() < 1e-3);
    assert!((stroke(r#"stroke-linejoin="round""#, square) - 156.0 - PI).abs() < 0.02);
    // A corner of 5.7 degrees: past the limit of 4 it is cut, not drawn out
    // to twenty times the pen.
    let sharp = "M10 10L60 12.5L10 15";
    let cut = stroke("", sharp);
    let drawn = stroke(r#"stroke-miterlimit="40""#, sharp);
    assert!(cut < 205.0, "{cut}");
    assert!((15.0..25.0).contains(&(drawn - cut)), "{drawn} {cut}");
    // Six dashes of 2, the pattern started a millimetre in; dots.
    assert!((stroke(r#"stroke-dasharray="2""#, "M10 10h24") - 24.0).abs() < 1e-3);
    let set_off = stroke(
        r#"stroke-dasharray="2 2" stroke-dashoffset="1""#,
        "M10 10h4",
    );
    assert!((set_off - 4.0).abs() < 1e-3, "{set_off}");
    let dots = stroke(
        r#"stroke-linecap="round" stroke-dasharray="0 5""#,
        "M10 10h9",
    );
    assert!((dots - 2.0 * PI).abs() < 0.05, "{dots}");
}

#[test]
fn gradients_paint_and_unknown_ones_do_not() {
    let text = mm(
        r##"<defs><linearGradient id="a"><stop offset="0"/></linearGradient>
            <radialGradient id="b" href="#a"/><linearGradient id="c" xlink:href="#c"/></defs>
        <rect width="1" height="1" fill="url(#a)"/>
        <rect width="2" height="1" fill="url('#b')" opacity=".5"/>
        <rect width="3" height="1" fill="url(#c)"/>
        <rect width="4" height="1" fill="url(#gone)"/>"##,
    );
    let image = parse(text.as_bytes()).unwrap();
    let kinds: Vec<Paint> = image.shapes.iter().map(|shape| shape.fill).collect();
    use Paint::{LinearGradient, None, RadialGradient};
    assert_eq!(kinds, [LinearGradient, RadialGradient, None, None]);
    let made = shapes(&image, tolerance(1.0)).unwrap();
    assert_eq!(made.len(), 2);
    let said = edge_svg::warnings(&image, &made, true, 1.0);
    let gradient = |name: &str| Unsupported::Gradient(name.into());
    assert_eq!(
        said,
        [
            Warning::Fill(String::new(), vec![gradient("a")]),
            Warning::Fill(
                String::new(),
                vec![Unsupported::Opacity(0.5), gradient("b")]
            ),
        ]
    );
}

#[test]
fn what_is_never_drawn_is_not() {
    let text = mm(r##"<!-- <g><rect width="9" height="9"/></g> -->
        <clipPath id="c"><rect width="8" height="8"/></clipPath>
        <symbol><g><path d="M0 0h7v7z"/></g></symbol>
        <script>alert("<rect width='6' height='6'/>")</script>
        <image href="http://example.com/a.png" width="5" height="5"/>
        <style><![CDATA[ .a > rect { fill: none } ]]></style>
        <a href="file:///etc/passwd" title="1 > 0"><rect width="1" height="1"/></a>"##);
    // What a script writes is text to a browser; here, as to NanoSVG, a
    // tag in it is a tag. Nothing is run.
    near(&areas(&text), &[(0, 36.0), (2, 1.0)], 1e-3);
}

#[test]
fn the_drawing_is_centred_with_y_up() {
    let image = parse(mm(r#"<path d="M10 10h20v10h-10v10h-10z"/>"#).as_bytes()).unwrap();
    let made = shapes(&image, tolerance(1.0)).unwrap();
    let points = &made[0].shape[0].contour.points;
    let has = |x: f64, y: f64| points.contains(&edge_geom::Point2::from_mm(x, y));
    // The long side of the L is at the drawing's top.
    assert!(has(-10.0, 10.0) && has(10.0, 10.0) && has(-10.0, -10.0));
    assert!(!has(10.0, -10.0));
}

#[test]
fn a_larger_part_gets_finer_curves() {
    let image = parse(mm(r#"<circle cx="9" cy="9" r="9"/>"#).as_bytes()).unwrap();
    let coarse = count_points(&shapes(&image, tolerance(1.0)).unwrap());
    let fine = count_points(&shapes(&image, tolerance(50.0)).unwrap());
    assert!(coarse >= 8 && fine > 3 * coarse, "{coarse} {fine}");
}

/// Files made to break a reader: an answer, soon, and no panic.
#[test]
fn hostile_files_are_refused_or_read() {
    let started = std::time::Instant::now();
    let make = |text: &str| parse(text.as_bytes()).and_then(|image| shapes(&image, tolerance(1.0)));
    assert!(matches!(make(""), Err(SvgError::NotSvg)));
    assert!(matches!(make("solid cube"), Err(SvgError::NotSvg)));
    assert!(matches!(
        parse(&vec![b'<'; 9 << 20]),
        Err(SvgError::TooLarge)
    ));
    // Not text at all, tags cut off anywhere.
    let noise: Vec<u8> = (0..60_000u32).map(|k| (k * k % 251) as u8).collect();
    let _ = parse(&noise);
    let whole = mm(
        r##"<g transform="rotate(3 4 5)" style="stroke:red;stroke-dasharray:1,2">
        <path d="M1 2a3 4 5 0 1 6 7zq1 2 3 4t5 6s1 2 3 4é"/></g><!-- é --><![CDATA[é]]>"##,
    );
    for (end, _) in whole.char_indices() {
        let _ = make(&whole[..end]);
    }
    // Numbers that are not lengths.
    for bad in ["1e999", "-1e999", "nan", "1e38", "--", "+.e", "é"] {
        let _ = make(&mm(&format!(
            r#"<path d="M{bad} {bad}L1 {bad}L{bad} 2A{bad} 1 0 0 1 {bad} 3Z" stroke="red"
                stroke-width="{bad}" stroke-dasharray="{bad}" stroke-dashoffset="{bad}"
                transform="scale({bad})"/>"#
        )));
        let _ = make(&svg(
            &format!(r#"width="{bad}" height="{bad}" viewBox="{bad} {bad} {bad} {bad}""#),
            r#"<rect width="1" height="1" rx="-1"/>"#,
        ));
    }
    let far = mm(r#"<rect width="1e9" height="1"/>"#);
    assert!(matches!(make(&far), Err(SvgError::OutOfReach)));
    // A million points; a million groups; a million shapes.
    let long = format!(r#"<path d="M0 0L{}"/>"#, "1 2 3 4 ".repeat(500_000));
    assert!(matches!(make(&mm(&long)), Err(SvgError::TooComplex)));
    let polygon = format!(r#"<polygon points="{}"/>"#, "1,2 3 4 ".repeat(500_000));
    assert!(matches!(make(&mm(&polygon)), Err(SvgError::TooComplex)));
    assert!(matches!(
        make(&mm(&"<g>".repeat(1_000_000))),
        Err(SvgError::TooComplex)
    ));
    assert!(matches!(
        make(&mm(&"<mask>".repeat(1_000_000))),
        Err(SvgError::TooComplex)
    ));
    let many = "<path d='M0 0h1'/>".repeat(400_000);
    assert!(matches!(make(&mm(&many)), Err(SvgError::TooComplex)));
    // Dashes of a hair's breadth, a pen wider than the drawing, lines that
    // all cross each other: small files that ask for endless work.
    let dashed = r#"<path fill="none" stroke="red" stroke-dasharray="1e-5" d="M0 0h90"/>"#;
    assert!(matches!(make(&mm(dashed)), Err(SvgError::TooComplex)));
    let zigzag = "1 90 2 0 ".repeat(20_000);
    let wide = format!(
        r#"<path fill="none" stroke="red" stroke-width="500" stroke-linejoin="round" d="M0 0L{zigzag}"/>"#
    );
    assert!(matches!(make(&mm(&wide)), Err(SvgError::TooComplex)));
    let star: String = (0..5001)
        .map(|k| {
            let angle = f64::from(k) * 2500.0 / 5001.0 * 2.0 * PI;
            format!(
                "{:.4} {:.4} ",
                50.0 + 50.0 * angle.cos(),
                50.0 + 50.0 * angle.sin()
            )
        })
        .collect();
    assert!(matches!(
        make(&mm(&format!(r#"<path d="M{star}z"/>"#))),
        Err(SvgError::TooComplex)
    ));
    let took = started.elapsed();
    assert!(took.as_secs() < 60, "{took:?}");
}
