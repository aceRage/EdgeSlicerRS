//! Drawings among the letters of a text (InlineShapes.cpp), after the
//! reference's own checks of them.

use std::{path::Path, sync::Arc};

use edge_engine::{
    InlineAnchor, InlineShape, InlineSource, PartKind, TextConfiguration, add_inline,
    emboss::{self, TextFonts},
    is_inline_code,
};
use edge_mesh::Mesh;
use edge_svg::{Library, SvgError, UnitBox, unit};
use edge_text::{
    Font, FontProp, Glyph, Typesetter,
    inline::{Anchor, Place, UNIT, Unit},
};

mod emboss_common;
use emboss_common::*;

const CH: char = '\u{f700}';

fn block() -> Mesh {
    cube([0.0; 3], [60.0, 60.0, 20.0])
}

/// How far a capital reaches over the base line, in shape units (this
/// font's go a little under it too).
fn capital_top(font: &Font) -> f64 {
    let glyph = edge_text::raw_glyph(font, 'H', 0.1).unwrap().unwrap();
    edge_text::extents(&glyph.shape).unwrap().1.y as f64
}

fn library() -> Library {
    Library::open(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/shapes/inline"),
    )
}

fn drawn<'a>(font: &'a Font, library: &'a Library) -> TextFonts<'a> {
    TextFonts {
        font,
        fallback: None,
        drawings: Some(library),
    }
}

/// The library's drawing as it is put into a text.
fn entry(library: &Library, id: &str) -> InlineShape {
    let place = library.find(id).unwrap().place;
    InlineShape {
        scale: place.scale,
        gap_l: place.gap_l,
        gap_r: place.gap_r,
        flip_x: place.flip_x,
        anchor: match place.anchor {
            Anchor::Baseline => InlineAnchor::Baseline,
            Anchor::XHeightCenter => InlineAnchor::XHeightCenter,
            Anchor::CapCenter => InlineAnchor::CapCenter,
        },
        ..InlineShape::new(InlineSource::Builtin, id)
    }
}

/// A text of which each `*` is `shape`.
fn with(text: &str, shape: InlineShape) -> TextConfiguration {
    let mut config = config("");
    let ch = add_inline(&mut config.inline_shapes, shape, |_| false).unwrap();
    config.text = text.replace('*', &ch.to_string());
    config
}

fn svg(body: &str) -> Arc<Vec<u8>> {
    let head = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"#;
    Arc::new(format!("{head}{body}</svg>").into_bytes())
}

fn area(shape: &[edge_geom::ExPolygon]) -> f64 {
    let ring = |ring: &edge_geom::Polygon| -> f64 {
        let p = &ring.points;
        (0..p.len())
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64
            })
            .sum::<f64>()
            / 2.0
    };
    shape.iter().flat_map(|one| one.rings()).map(ring).sum()
}

#[test]
fn every_drawing_of_the_library_is_read_and_fits_its_box() {
    let library = library();
    assert_eq!(library.shapes().len(), 25);
    for info in library.shapes() {
        let unit = library.unit(&info.id).unwrap();
        assert_eq!((unit.width, unit.height), (UNIT as i64, UNIT as i64));
        let (low, high) = edge_text::extents(&unit.shape).unwrap();
        let slack = UNIT as i64 / 500;
        assert!(low.x >= -slack && low.y >= -slack, "{}", info.id);
        assert!(high.x <= unit.width + slack && high.y <= unit.height + slack);
        assert!(high.y - low.y >= unit.height / 5);
        if info.place.anchor == Anchor::Baseline {
            assert!(low.y <= UNIT as i64 / 100, "{} floats", info.id);
        }
        assert!(area(&unit.shape) > 0.0);
    }
    let holes = |id: &str| -> usize {
        let unit = library.unit(id).unwrap();
        unit.shape.iter().map(|one| one.holes.len()).sum()
    };
    assert_eq!(
        ["ring", "gear", "flower", "smile", "circle", "star"].map(holes),
        [1, 1, 1, 3, 0, 0]
    );
    assert!(library.unit("nothing").is_none());
    assert!(Library::open(Path::new("/nowhere")).shapes().is_empty());
}

#[test]
fn a_drawing_stands_as_a_letter_as_high_as_a_capital() {
    let (font, library) = (nanum(), library());
    let square = library.unit("square").unwrap();
    let usual = library.find("square").unwrap().place;
    let set = |prop: FontProp, unit: &Unit, place: Place| -> Glyph {
        let mut setter = Typesetter::new(&font, None, prop);
        setter.draw(CH, Some((unit, &place))).unwrap();
        setter.drawings([CH]).pop().unwrap().1
    };
    let prop = FontProp::new(10.0);
    let of = |place: Place| set(prop, &square, place);
    let cap = capital_top(&font);
    let em = f64::from(font.units_per_em) * 1000.0;
    let near = |a: i64, b: f64| assert!((a as f64 - b).abs() <= 1500.0, "{a} is not {b}");

    let plain = of(usual);
    let (low, high) = edge_text::extents(&plain.shape).unwrap();
    assert_eq!(low.y, 0);
    near(high.y, cap);
    near(high.x - low.x, cap);
    near(low.x, 0.06 * em);
    near(plain.advance, cap + 0.12 * em);

    let half = of(Place {
        scale: 0.5,
        dy: 0.1,
        ..usual
    });
    let (low, high) = edge_text::extents(&half.shape).unwrap();
    near(low.y, 0.1 * em);
    near(high.y - low.y, cap / 2.0);
    let middle = of(Place {
        scale: 0.4,
        anchor: Anchor::CapCenter,
        ..usual
    });
    let (low, high) = edge_text::extents(&middle.shape).unwrap();
    near((low.y + high.y) / 2, cap / 2.0);

    // Mirrored it has the same ground, and its rings run the same way.
    let arrow = library.unit("arrow_right").unwrap();
    let there = set(prop, &arrow, usual);
    let back = set(
        prop,
        &arrow,
        Place {
            flip_x: true,
            ..usual
        },
    );
    let (one, other) = (area(&there.shape), area(&back.shape));
    assert!(one > 0.0 && (one / other - 1.0).abs() < 1e-4);
    assert_ne!(there.shape, back.shape);

    // Its room as wide as the gap between letters makes it, bold and
    // slanted as they are.
    let styled = FontProp {
        char_gap: Some(100),
        boldness: Some(100.0),
        skew: Some(0.25),
        ..prop
    };
    let styled = set(styled, &square, usual);
    assert_eq!(styled.advance, plain.advance + 100_000);
    let (low, high) = edge_text::extents(&styled.shape).unwrap();
    near(high.y - low.y, cap + 20_000.0);
    near(high.x - low.x, (cap + 20_000.0) * 1.25);

    // The library's room for a narrow one is less than its box.
    let bolt = library.unit("lightning").unwrap();
    assert!(bolt.advance < bolt.width);
    let bolt = set(prop, &bolt, usual);
    let (low, high) = edge_text::extents(&bolt.shape).unwrap();
    near(low.x, (bolt.advance - high.x) as f64);
}

#[test]
fn a_drawing_of_ones_own_is_one_solid_shape() {
    let of = |body: &str| unit(&svg(body), UnitBox::Ink);
    // White on red and a circle over the edge: all of it one.
    let mixed = of(r##"<rect width="60" height="60" fill="#f00"/>
        <circle cx="60" cy="30" r="30" fill="#00f"/>
        <rect x="20" y="20" width="20" height="20" fill="#fff"/>"##)
    .unwrap();
    assert_eq!((mixed.shape.len(), mixed.shape[0].holes.len()), (1, 0));
    let per = mixed.width as f64 / 90.0;
    let ground = 3600.0 + 0.5 * std::f64::consts::PI * 900.0;
    assert!((area(&mixed.shape) / (per * per) / ground - 1.0).abs() < 0.01);
    // A dashed line is a whole one, its width in the box.
    let line = of(
        r#"<path d="M10 50 L90 50" fill="none" stroke="red" stroke-width="10" stroke-dasharray="5"/>"#,
    )
    .unwrap();
    assert_eq!(line.shape.len(), 1);
    assert!((line.width as f64 / line.height as f64 - 8.0).abs() < 0.01);
    let donut = of(r#"<path fill-rule="evenodd" d="M0 0H100V100H0Z M25 25H75V75H25Z"/>"#).unwrap();
    assert_eq!(donut.shape[0].holes.len(), 1);
    // What cannot be used is refused in words.
    assert!(matches!(of(""), Err(SvgError::Empty)));
    assert!(matches!(
        of(r#"<rect width="50" height="50" fill="none"/>"#),
        Err(SvgError::Empty)
    ));
    assert!(matches!(
        of(r#"<rect width="100" height="1"/>"#),
        Err(SvgError::TooThin)
    ));
    assert!(matches!(unit(b"x", UnitBox::Ink), Err(SvgError::NotSvg)));
    // Very fine outlines are made simpler, not refused.
    let teeth: String = (0..4000)
        .map(|i| format!("L{} {}", f64::from(i) / 40.0, 50 + i % 2))
        .collect();
    let fine = of(&format!(r#"<path d="M0 0{teeth}L100 0Z"/>"#)).unwrap();
    let points: usize = fine.shape[0].contour.points.len();
    assert!(points <= 5000, "{points}");
}

#[test]
fn a_text_is_made_with_its_drawings_and_named_after_them() {
    let (font, library) = (nanum(), library());
    let fonts = drawn(&font, &library);
    let make = |config: &TextConfiguration| emboss::emboss(fonts, config, 1.0, PartKind::Normal);
    let mut config = with("I * you", entry(&library, "heart"));
    // One more in the table, which the text does not use.
    add_inline(&mut config.inline_shapes, entry(&library, "star"), |_| {
        false
    })
    .unwrap();
    let made = make(&config).unwrap();
    assert_eq!(made.name, "I [heart] you");
    assert!(closed(&made.mesh));
    let bare = make(&TextConfiguration {
        text: "I  you".into(),
        ..config.clone()
    })
    .unwrap();
    assert!(volume(&made.mesh) > volume(&bare.mesh) * 1.1);
    let wide = |mesh: &Mesh| {
        let (low, high) = mesh.bounds().unwrap();
        high[0] - low[0]
    };
    assert!(wide(&made.mesh) > wide(&bare.mesh) + 5.0);
    let emboss::Embossed::Text(kept) = &made.volume else {
        panic!("not a text")
    };
    assert_eq!(kept.text.inline_shapes.len(), 1);

    // A text of nothing but a drawing; one that is not in the library here.
    assert!(make(&with("*", entry(&library, "gear"))).is_ok());
    let gone = with("*", InlineShape::new(InlineSource::Builtin, "gone"));
    assert!(make(&gone).is_err());
    // One's own, which needs no library.
    let own = with(
        "a*",
        InlineShape::svg("logo.svg", svg(r#"<circle cx="9" cy="9" r="9"/>"#)),
    );
    let fonts = TextFonts {
        drawings: None,
        ..fonts
    };
    let made = emboss::emboss(fonts, &own, 1.0, PartKind::Normal).unwrap();
    assert_eq!(made.name, "a[logo]");
    assert!(closed(&made.mesh));
}

#[test]
fn drawings_bend_with_the_letters_and_follow_a_surface() {
    let (font, library) = (nanum(), library());
    let fonts = drawn(&font, &library);
    let config = with("a*b", entry(&library, "star"));
    let flat = emboss::emboss(fonts, &config, 1.0, PartKind::Normal).unwrap();
    let curve = edge_3mf::EmbossBend {
        angle: Some(120.0),
        radius: None,
        inside: false,
        rigid: true,
    };
    let bent =
        emboss::emboss_bent(fonts, &config, Some(&curve), 1.0, PartKind::Normal, None).unwrap();
    assert!(closed(&bent.mesh));
    assert!((volume(&bent.mesh) / volume(&flat.mesh) - 1.0).abs() < 3e-3);
    assert_ne!(bent.mesh.vertices, flat.mesh.vertices);

    let dir = tempfile::tempdir().unwrap();
    let mut on = placed(dir.path(), &block());
    let (_, surface) = on.frame([30.0, 30.0, 20.0], [0.0, 0.0, 1.0]);
    let cut = emboss::emboss_on_surface(fonts, &config, 1.0, PartKind::Normal, &surface).unwrap();
    assert!(closed(&cut.mesh));
    let letters = emboss::line_centers(&font, &config);
    assert_eq!(letters.len(), 1);
    let (set, _) =
        emboss::emboss_on_arc(fonts, &config, &curve, 1.0, PartKind::Normal, &surface).unwrap();
    assert!(closed(&set.mesh));
}

#[test]
fn the_text_boxs_font_has_the_drawings() {
    let (font, library) = (nanum(), library());
    let mut config = with("*", entry(&library, "ring"));
    config.skew = Some(0.5);
    for id in ["heart", "gear"] {
        add_inline(&mut config.inline_shapes, entry(&library, id), |_| false).unwrap();
    }
    let data = emboss::drawings_font(drawn(&font, &library), &config).unwrap();
    let made = Font::from_bytes(data.clone(), "made").unwrap();
    assert_eq!(made.units_per_em, font.units_per_em);
    let of = |font: &Font, ch: char| {
        let glyph = edge_text::raw_glyph(font, ch, 0.1).unwrap()?;
        let (low, high) = edge_text::extents(&glyph.shape)?;
        Some(([high.x - low.x, high.y - low.y], glyph))
    };
    let (ring, glyph) = of(&made, CH).unwrap();
    assert_eq!(glyph.shape[0].holes.len(), 1);
    // As high as a capital, and not slanted.
    assert!((ring[1] as f64 - capital_top(&font)).abs() <= 2000.0);
    assert!((ring[0] - ring[1]).abs() <= 2000);
    assert!(glyph.advance * 1000 > ring[0]);
    assert!(of(&made, '\u{f702}').is_some() && of(&made, 'a').is_none());
    assert!(is_inline_code(CH) && !is_inline_code('a'));
    // One without any is a font too.
    let none = edge_text::shown::font(1000, 800, -200, &[]);
    assert!(Font::from_bytes(none, "none").is_ok());
    if let Some(keep) = std::env::var_os("EDGE_KEEP") {
        std::fs::write(Path::new(&keep).join("drawings.ttf"), &data).unwrap();
    }
}

#[test]
fn drawings_travel_in_the_project_with_their_files() {
    let (font, library) = (nanum(), library());
    let fonts = drawn(&font, &library);
    let dir = tempfile::tempdir().unwrap();
    let on = placed(dir.path(), &block());
    let (mut model, object, copy) = (on.model, on.object, on.copy);
    let disc = svg(r#"<circle cx="9" cy="9" r="9"/>"#);
    let bar = svg(r#"<rect width="90" height="20"/>"#);
    let mut first = with("a*", InlineShape::svg("disc.svg", disc.clone()));
    let star = add_inline(&mut first.inline_shapes, entry(&library, "star"), |_| false).unwrap();
    first.text.push(star);
    // Two texts of one drawing share its file; another that came under the
    // same name goes under one of its own.
    let second = with("*", InlineShape::svg("again.svg", disc.clone()));
    let mut third = InlineShape::svg("bar.svg", bar.clone());
    third.source = InlineSource::Svg {
        data: Some(bar.clone()),
        path: edge_engine::inline_entry_name(&disc),
    };
    let third = with("*", third);
    for (at, config) in [first, second, third].iter().enumerate() {
        let made = emboss::emboss(fonts, config, 1.0, PartKind::Normal).unwrap();
        let point = on.scene.apply([0.0, 15.0 * at as f64 - 15.0, 20.0]);
        model
            .add_emboss(
                Some(&BED),
                object,
                copy,
                Some((point, [0.0, 0.0, 1.0])),
                None,
                None,
                PartKind::Normal,
                made,
            )
            .unwrap();
    }
    let entries = |path: &Path| -> Vec<String> {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
        let mut names: Vec<String> = (0..zip.len())
            .map(|at| zip.by_index(at).unwrap().name().unwrap().into_owned())
            .filter(|name| name.starts_with("3D/inline_"))
            .collect();
        names.sort();
        names
    };
    let read = |model: &edge_engine::Model| -> Vec<Arc<edge_engine::TextVolume>> {
        let object = &model.objects()[0];
        (object.shape().part_ids().iter())
            .filter_map(|part| model.text_of(object.id(), *part).unwrap())
            .collect()
    };
    let path = dir.path().join("one.3mf");
    model
        .save(&path, &edge_engine::Saving::None, Some(&BED))
        .unwrap();
    if let Some(keep) = std::env::var_os("EDGE_KEEP") {
        std::fs::copy(&path, Path::new(&keep).join("inline.3mf")).unwrap();
    }
    let hash = edge_engine::inline_entry_name(&disc);
    let other = hash.replace(".svg", "_2.svg");
    assert_eq!(entries(&path), [hash.clone(), other.clone()]);
    let again = edge_engine::Model::open(&path).unwrap();
    let texts = read(&again);
    let data = |at: usize| match &texts[at].text.inline_shapes[0].source {
        InlineSource::Svg {
            data: Some(data),
            path,
        } => (data.clone(), path.clone()),
        other => panic!("{other:?}"),
    };
    assert_eq!(data(0), (disc.clone(), hash.clone()));
    assert_eq!(data(1), (disc, hash.clone()));
    assert_eq!(data(2), (bar, other.clone()));
    assert_eq!(texts[0].text.inline_shapes[1].id, "star");
    assert_eq!(texts[0].text.text, read(&model)[0].text.text);
    // Saved again as it was read.
    let path2 = dir.path().join("two.3mf");
    again
        .save(&path2, &edge_engine::Saving::None, Some(&BED))
        .unwrap();
    assert_eq!(entries(&path2), [hash, other]);
    assert_eq!(read(&edge_engine::Model::open(&path2).unwrap()), texts);
}
