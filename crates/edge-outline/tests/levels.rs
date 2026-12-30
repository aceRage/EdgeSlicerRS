//! The cases of the reference's tests/libslic3r/test_image_trace.cpp about
//! the drawings a trace becomes, and what may be wrong with one.

use edge_outline::levels::{self, Kept, LevelPart, Settings};
use edge_outline::picture::Picture;
use edge_outline::trace::{Params, ShapeFrom, trace};

const WHITE: [u8; 4] = [255; 4];

fn drawn(w: usize, h: usize, colour: impl Fn(f64, f64) -> [u8; 4]) -> Picture {
    let at = (0..w * h).map(|i| ((i % w) as f64 + 0.5, (i / w) as f64 + 0.5));
    Picture::new(w, h, at.flat_map(|(x, y)| colour(x, y)).collect()).unwrap()
}

/// A red square at the top left, a blue disc at the bottom right.
fn two(w: usize, h: usize) -> Picture {
    drawn(w, h, |x, y| {
        if (20.0..80.0).contains(&x) && (20.0..80.0).contains(&y) {
            [220, 20, 20, 255]
        } else if (x - 140.0).hypot(y - 140.0) <= 40.0 {
            [20, 40, 220, 255]
        } else {
            WHITE
        }
    })
}

fn settings(colours: usize) -> Settings {
    Settings {
        trace: Params {
            colours,
            ..Params::default()
        },
        ..Settings::default()
    }
}

fn made(picture: &Picture, settings: &Settings, png: &[u8]) -> Vec<LevelPart> {
    let traced = trace(picture, &settings.trace).unwrap();
    levels::parts(&traced, settings, "0123456789abcdef", png)
}

#[test]
fn levels_are_drawings_in_their_places() {
    let picture = two(200, 200);
    let settings = settings(3);
    let parts = made(&picture, &settings, &[]);
    assert_eq!(parts.len(), 2);
    for (at, part) in parts.iter().enumerate() {
        let red = part.colour[0] > 128;
        let wanted = if red { [-10.0, 10.0] } else { [8.0, -8.0] };
        for (has, wants) in part.offset.iter().zip(wanted) {
            assert!((has - wants).abs() < 0.1, "{:?}", part.offset);
        }
        // The drawing raised is centred, so the offset puts it back.
        let image = edge_svg::parse(&part.data).unwrap();
        let shapes = edge_svg::shapes(&image, edge_svg::tolerance(1.0)).unwrap();
        let (low, high) =
            edge_text::extents(shapes.iter().flat_map(|one| &one.shape)).expect("a shape");
        assert!((low.x + high.x).abs() <= 4 && (low.y + high.y).abs() <= 4);
        let wide = (high.x - low.x) as f64 / edge_geom::UNITS_PER_MM;
        let expected = if red { 12.0 } else { 16.0 };
        assert!((wide - expected).abs() < 0.2, "{wide}");

        let kept = Kept::read(&part.data).unwrap();
        assert_eq!(kept.settings, settings);
        assert_eq!((kept.level, kept.levels), (at, 2));
        assert_eq!((kept.colour, kept.offset), (part.colour, part.offset));
        assert_eq!(kept.size, [40.0, 40.0]);
        assert_eq!(kept.group, "0123456789abcdef");
    }
    let again = made(&picture, &settings, &[]);
    assert!(parts.iter().zip(&again).all(|(a, b)| a.data == b.data));
}

#[test]
fn stacked_levels_are_raised_further() {
    let mut settings = settings(3);
    settings.trace.stacked = true;
    settings.depth = 0.6;
    let parts = made(&two(200, 200), &settings, &[]);
    for (at, part) in parts.iter().enumerate() {
        assert!((part.depth - (0.6 + 0.4 * at as f64)).abs() < 1e-9);
    }
}

#[test]
fn the_picture_is_kept_in_the_first_level_only() {
    let picture = two(200, 200);
    let png = picture.small_png(64, 1 << 20).unwrap();
    let mut settings = settings(3);
    let parts = made(&picture, &settings, &png);
    let first = Kept::read_with_picture(&parts[0].data).unwrap();
    assert_eq!(first.picture, png);
    assert_eq!(Picture::read(&first.picture).unwrap().width(), 64);
    let second = Kept::read_with_picture(&parts[1].data).unwrap();
    assert!(second.picture.is_empty());
    assert!(Kept::read(&parts[0].data).unwrap().picture.is_empty());

    settings.keep_picture = false;
    let without = made(&picture, &settings, &png);
    let kept = Kept::read_with_picture(&without[0].data).unwrap();
    assert!(kept.picture.is_empty() && !kept.settings.keep_picture);
    assert!(without[0].data.len() < parts[0].data.len());
}

#[test]
fn a_drawing_of_someone_else_is_brought_within_limits() {
    let read = |json: &str| {
        let text = format!(
            "<svg><metadata id=\"edgeslicer-imagetrace\">{json}</metadata><path d=\"M0 0\"/></svg>"
        );
        Kept::read(text.as_bytes())
    };
    let kept = read(
        r##"{"group":"ab","layer":9,"layers":99,"color":"#0aFF10","offset":[1e9,-3],"size":[-1,2],
        "colors":40,"max_side":1e9,"width":0,"depth":-5,"depth_step":"x","threshold":-7,
        "auto_threshold":false,"shape_from":"brightness","layout":"stacked","detail":null}"##,
    )
    .unwrap();
    assert_eq!((kept.level, kept.levels), (7, 8));
    assert_eq!(kept.colour, [10, 255, 16]);
    assert_eq!((kept.offset, kept.size), ([1e4, -3.0], [0.0, 2.0]));
    let s = &kept.settings;
    assert_eq!((s.trace.colours, s.trace.max_side), (8, 2048));
    assert_eq!((s.depth, s.depth_step, s.trace.width), (0.01, 0.4, 0.1));
    assert_eq!((s.trace.threshold, s.threshold), (Some(0), 0));
    assert_eq!(s.trace.shape_from, ShapeFrom::Brightness);
    assert!(s.trace.stacked && s.trace.detail == 0.5);
    let shown = s.clone().for_dialog();
    assert_eq!((shown.depth, shown.trace.width), (0.05, 1.0));

    // Escaped as an XML writer may leave it.
    let kept = read("{&quot;group&quot;:&quot;a-b&quot;}").unwrap();
    assert_eq!((kept.settings, kept.levels), (Settings::default(), 1));
    for none in [
        "",
        "[]",
        "{}",
        r#"{"group":""}"#,
        r#"{"group":7}"#,
        r#"{"group":"../a"}"#,
    ] {
        assert!(read(none).is_none(), "{none}");
    }
    assert!(Kept::read(b"<svg/>").is_none());
}

#[test]
fn dxf_layers_stand_upright_in_their_places() {
    // test_dxf.cpp: 10 x 5 mm at the top left of 40 x 20 mm.
    let picture = drawn(400, 200, |x, y| {
        if x < 100.0 && y < 50.0 {
            [0, 0, 0, 255]
        } else {
            WHITE
        }
    });
    let traced = trace(&picture, &settings(1).trace).unwrap();
    let layers = levels::dxf_layers(&traced, &[]);
    assert_eq!((layers.len(), layers[0].0.as_str()), (1, "Trace"));
    let (low, high) = edge_text::extents(&layers[0].1).unwrap();
    let mm = |v: i64| v as f64 / edge_geom::UNITS_PER_MM;
    for (has, wants) in [
        (mm(low.x), 0.0),
        (mm(high.x), 10.0),
        (mm(low.y), 15.0),
        (mm(high.y), 20.0),
    ] {
        assert!((has - wants).abs() < 0.1, "{has} is not {wants}");
    }
    let signs = |shape: &[edge_geom::ExPolygon]| shape[0].area_mm2() > 0.0;
    assert_eq!(signs(&layers[0].1), signs(&traced.levels[0].shape));

    let traced = trace(&two(200, 200), &settings(3).trace).unwrap();
    let layers = levels::dxf_layers(&traced, &["Filament 1".into()]);
    assert_eq!(layers[0].0, "Filament 1");
    assert!(layers[1].0.starts_with("Level 2 #"));
    let text = edge_svg::dxf::write(&layers).unwrap();
    assert!(text.contains("\nFilament_1\n"));
}

#[test]
fn a_part_goes_by_the_picture_and_its_level() {
    assert_eq!(levels::part_name("Logo", 0, 1), "Logo");
    assert_eq!(levels::part_name("Logo", 2, 3), "Logo - 3");
    assert_eq!(levels::picture_name("Logo - 3", 3), "Logo");
    assert_eq!(levels::picture_name("Logo - 3", 1), "Logo - 3");
    assert_eq!(levels::picture_name("Logo - x", 3), "Logo - x");
}
