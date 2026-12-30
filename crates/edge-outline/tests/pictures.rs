//! The cases of the reference's tests/libslic3r/test_image_trace.cpp, as
//! far as they are about shapes and not about the SVG written of them, and
//! what may be wrong with a file.

use std::f64::consts::PI;
use std::path::PathBuf;

use edge_geom::ExPolygon;
use edge_outline::picture::{self, Picture};
use edge_outline::trace::{Params, Traced, trace};

type Colour = [u8; 4];
const WHITE: Colour = [255; 4];
const BLACK: Colour = [0, 0, 0, 255];
const CLEAR: Colour = [0; 4];

/// Every point the mean of 4 x 4 places in it, as the softened edges of a
/// logo.
fn drawn(w: usize, h: usize, colour: impl Fn(f64, f64) -> Colour) -> Picture {
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0.0; 4];
            for i in 0..16 {
                let (sx, sy) = (i % 4, i / 4);
                let at = |v: usize, s: usize| v as f64 + (s as f64 + 0.5) / 4.0;
                for (sum, c) in sum.iter_mut().zip(colour(at(x, sx), at(y, sy))) {
                    *sum += f64::from(c);
                }
            }
            rgba.extend(sum.map(|c| (c / 16.0).round() as u8));
        }
    }
    Picture::new(w, h, rgba).unwrap()
}

fn in_disc(x: f64, y: f64, cx: f64, cy: f64, r: f64) -> bool {
    (x - cx).hypot(y - cy) <= r
}

fn area(shape: &[ExPolygon]) -> f64 {
    shape.iter().map(ExPolygon::area_mm2).sum()
}

/// The middle of a shape's box in mm, from the picture's top left.
fn middle(shape: &[ExPolygon]) -> [f64; 2] {
    let of = |v: &dyn Fn(&edge_geom::Point2) -> i64| {
        let all = || shape.iter().flat_map(|e| &e.contour.points).map(v);
        (all().min().unwrap() + all().max().unwrap()) as f64 / 2e6
    };
    [of(&|p| p.x), of(&|p| p.y)]
}

#[track_caller]
fn near(value: f64, wanted: f64, part: f64) {
    assert!(
        (value - wanted).abs() <= part * wanted.abs(),
        "{value} is not {wanted}"
    );
}

fn params(colours: usize) -> Params {
    Params {
        colours,
        ..Params::default()
    }
}

fn sample(name: &str) -> Vec<u8> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = root
        .join("../../reference/EdgeSlicer/tests/data/image_trace")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn find(traced: &Traced, rgb: [i32; 3], by: i32) -> Option<usize> {
    (traced.levels.iter())
        .position(|l| (0..3).all(|c| (i32::from(l.colour[c]) - rgb[c]).abs() <= by))
}

#[test]
fn a_ring_is_one_shape_with_one_hole() {
    let ring = drawn(200, 200, |x, y| {
        if in_disc(x, y, 100.0, 100.0, 60.0) && !in_disc(x, y, 100.0, 100.0, 30.0) {
            BLACK
        } else {
            WHITE
        }
    });
    let traced = trace(&ring, &params(1)).unwrap();
    assert!(!traced.from_alpha);
    assert!((1..255).contains(&traced.threshold.unwrap()));
    let [level] = &traced.levels[..] else {
        panic!("one level");
    };
    assert_eq!((level.shape.len(), level.shape[0].holes.len()), (1, 1));
    // 0.2 mm a point.
    let expected = PI * (12.0 * 12.0 - 6.0 * 6.0);
    near(area(&level.shape), expected, 0.015);
    for at in middle(&level.shape) {
        near(at, 20.0, 0.0025);
    }
    near(traced.height, 40.0, 1e-9);

    let light = Params {
        invert: true,
        ..params(1)
    };
    let traced = trace(&ring, &light).unwrap();
    assert_eq!(traced.levels[0].shape.len(), 2);
    near(area(&traced.levels[0].shape), 1600.0 - expected, 0.015);
}

#[test]
fn what_is_not_clear_is_the_shape() {
    let two = drawn(200, 100, |x, y| {
        if in_disc(x, y, 50.0, 50.0, 30.0) || in_disc(x, y, 160.0, 50.0, 20.0) {
            [200, 30, 30, 255]
        } else {
            CLEAR
        }
    });
    assert!(two.has_alpha());
    let traced = trace(&two, &params(1)).unwrap();
    assert!(traced.from_alpha);
    let level = &traced.levels[0];
    assert_eq!(level.shape.len(), 2);
    near(traced.height, 20.0, 1e-9);
    near(area(&level.shape), PI * (6.0 * 6.0 + 4.0 * 4.0), 0.015);
    assert!(level.colour[0] > 150 && level.colour[1] < 80);
}

#[test]
fn colours_become_levels() {
    let picture = drawn(200, 200, |x, y| {
        if (20.0..80.0).contains(&x) && (20.0..80.0).contains(&y) {
            [220, 20, 20, 255]
        } else if in_disc(x, y, 140.0, 140.0, 40.0) {
            [20, 40, 220, 255]
        } else if (20.0..180.0).contains(&x) && (185.0..195.0).contains(&y) {
            [10, 90, 10, 255]
        } else {
            WHITE
        }
    });
    let p = params(4);
    let traced = trace(&picture, &p).unwrap();
    assert_eq!((traced.levels.len(), traced.colours_found), (3, 3));
    let red = &traced.levels[find(&traced, [220, 20, 20], 12).unwrap()];
    let [x, y] = middle(&red.shape);
    near(x, 10.0, 0.01);
    near(y, 10.0, 0.01);
    near(area(&red.shape), 144.0, 0.03);
    let blue = &traced.levels[find(&traced, [20, 40, 220], 12).unwrap()];
    let [x, y] = middle(&blue.shape);
    near(x, 28.0, 0.004);
    near(y, 28.0, 0.004);
    assert!(find(&traced, [10, 90, 10], 12).is_some());

    // The same again, and the same colours from a coarser trace.
    let again = trace(&picture, &p).unwrap();
    let low = Params {
        max_side: 100,
        ..p.clone()
    };
    let low = trace(&picture, &low).unwrap();
    assert_eq!(low.levels.len(), 3);
    for (i, level) in traced.levels.iter().enumerate() {
        assert_eq!(level.shape, again.levels[i].shape);
        assert_eq!(level.colour, again.levels[i].colour);
        assert_eq!(level.colour, low.levels[i].colour);
    }

    assert_eq!(trace(&picture, &params(2)).unwrap().levels.len(), 2);

    let all = Params {
        remove_background: false,
        ..p.clone()
    };
    let all = trace(&picture, &all).unwrap();
    assert_eq!(all.levels.len(), 4);
    let sum: f64 = all.levels.iter().map(|l| area(&l.shape)).sum();
    assert!((1600.0 * 0.999..=1600.0 * 1.05).contains(&sum), "{sum}");

    let stacked = Params { stacked: true, ..p };
    let stacked = trace(&picture, &stacked).unwrap();
    assert_eq!(stacked.levels.len(), 3);
    for pair in stacked.levels.windows(2) {
        assert!(area(&pair[1].shape) < area(&pair[0].shape));
    }
}

#[test]
fn pngs_come_back_as_they_were() {
    let grey = drawn(30, 20, |x, _| if x < 15.0 { BLACK } else { WHITE });
    let colour = drawn(30, 20, |x, y| [(x * 8.0) as u8, (y * 12.0) as u8, 7, 255]);
    let clear = drawn(
        30,
        20,
        |x, _| {
            if x < 15.0 { [200, 10, 10, 255] } else { CLEAR }
        },
    );
    for (picture, channels) in [(grey, 0), (colour, 2), (clear, 6)] {
        let png = picture.small_png(64, 1 << 20).unwrap();
        // Grey, RGB or RGBA, in the header.
        assert_eq!(png[25], channels);
        assert_eq!(picture::dimensions(&png), Some((30, 20)));
        assert_eq!(Picture::read(&png).unwrap(), picture);
    }
}

#[test]
fn a_picture_is_made_smaller_by_means() {
    let picture = Picture::new(
        4,
        2,
        [
            [10, 0, 0, 255],
            [20, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 0, 255, 0],
            [30, 0, 0, 255],
            [40, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 0, 255, 0],
        ]
        .concat(),
    )
    .unwrap();
    let small = picture.smaller(2);
    assert_eq!((small.width(), small.height()), (2, 1));
    // The clear blue is not seen in the red it is laid with.
    assert_eq!(small.rgba(), [25, 0, 0, 255, 255, 0, 0, 128]);
    // Not a whole number of points in one: 1.5 of 3.
    let three = Picture::new(3, 1, [[0, 0, 0, 255], [90, 0, 0, 255], [255; 4]].concat()).unwrap();
    assert_eq!(three.smaller(2).rgba()[..4], [30, 0, 0, 255]);
    // The small copy keeps to its bytes.
    let noise = Picture::new(
        300,
        300,
        (0..300 * 300 * 4u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect(),
    )
    .unwrap();
    assert!(noise.small_png(300, 20_000).unwrap().len() <= 20_000);
}

#[test]
fn a_jpeg_is_read() {
    let data = sample("sign_on_white.jpg");
    assert_eq!(picture::dimensions(&data), Some((320, 200)));
    let picture = Picture::read(&data).unwrap();
    assert_eq!((picture.width(), picture.height()), (320, 200));
    assert!(!picture.has_alpha());
    // Frame, heart and triangle; the ground is left out.
    assert_eq!(trace(&picture, &params(4)).unwrap().levels.len(), 3);
}

/// A photo says which way up it is in its Exif part; the reference does not
/// look.
#[test]
fn a_jpeg_is_shown_the_way_up_it_says() {
    let plain = sample("sign_on_white.jpg");
    let upright = Picture::read(&plain).unwrap();
    let told = |orientation: u8, little: bool| {
        let mut exif = b"Exif\0\0".to_vec();
        exif.extend(if little {
            [
                &b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0"[..],
                &[orientation, 0, 0, 0, 0, 0, 0, 0],
            ]
            .concat()
        } else {
            [
                &b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01"[..],
                &[0, orientation, 0, 0, 0, 0, 0, 0],
            ]
            .concat()
        });
        let mut data = vec![0xff, 0xd8, 0xff, 0xe1];
        data.extend((exif.len() as u16 + 2).to_be_bytes());
        data.extend(exif);
        data.extend(&plain[2..]);
        Picture::read(&data).unwrap()
    };
    let at = |picture: &Picture, x: usize, y: usize| {
        let i = (y * picture.width() + x) * 4;
        picture.rgba()[i..i + 4].to_vec()
    };
    let (w, h) = (320, 200);
    for little in [true, false] {
        assert_eq!(told(1, little), upright);
        assert_eq!(told(9, little), upright);
        // Held so that the picture has to be turned clockwise.
        let turned = told(6, little);
        assert_eq!((turned.width(), turned.height()), (h, w));
        assert_eq!(at(&turned, h - 1 - 20, 30), at(&upright, 30, 20));
        let other = told(8, little);
        assert_eq!(at(&other, 20, w - 1 - 30), at(&upright, 30, 20));
        assert_eq!(
            at(&told(3, little), w - 1 - 30, h - 1 - 20),
            at(&upright, 30, 20)
        );
        assert_eq!(at(&told(2, little), w - 1 - 30, 20), at(&upright, 30, 20));
        assert_eq!(at(&told(5, little), 20, 30), at(&upright, 30, 20));
        assert_eq!(
            at(&told(7, little), h - 1 - 20, w - 1 - 30),
            at(&upright, 30, 20)
        );
    }
}

fn refusal(data: &[u8]) -> String {
    Picture::read(data).unwrap_err().to_string()
}

#[test]
fn a_huge_picture_is_refused_from_its_header() {
    let small = drawn(30, 20, |x, _| if x < 15.0 { BLACK } else { WHITE });
    let mut png = small.png().unwrap();
    png[16..20].copy_from_slice(&30_000u32.to_be_bytes());
    png[20..24].copy_from_slice(&30_000u32.to_be_bytes());
    assert_eq!(refusal(&png), "The image is too large (30000 x 30000 px).");
    // Within the sides and still too many points.
    png[16..20].copy_from_slice(&20_000u32.to_be_bytes());
    png[20..24].copy_from_slice(&20_000u32.to_be_bytes());
    assert!(refusal(&png).contains("too large"));
}

#[test]
fn broken_files_are_refused_without_a_panic() {
    assert_eq!(refusal(b""), "The image file is empty.");
    let unknown = "Unsupported image format. Use a PNG or JPG image.";
    assert_eq!(refusal(b"GIF89a not supported"), unknown);
    assert_eq!(refusal(&[0xff, 0xd8]), unknown);
    assert_eq!(refusal(&[0xff, 0xd8, 0xff, 0xff, 0xff]), unknown);

    let small = drawn(30, 20, |x, _| if x < 15.0 { BLACK } else { WHITE });
    let png = small.png().unwrap();
    assert_eq!(refusal(&png[..40]), "The image could not be decoded.");
    let jpeg = sample("sign_on_white.jpg");
    for data in [&png, &jpeg] {
        // Cut off anywhere, and a byte changed anywhere near the start.
        for end in (0..data.len()).step_by(data.len() / 60 + 1) {
            let _ = Picture::read(&data[..end]);
        }
        for at in 0..data.len().min(700) {
            for byte in [0, 0x7f, 0xff] {
                let mut data = data.clone();
                data[at] = byte;
                let _ = Picture::read(&data);
            }
        }
    }
}

#[test]
fn noise_is_too_detailed() {
    // Every point an outline of its own.
    let board = drawn(700, 700, |x, y| {
        if (x as i32 + y as i32) % 2 == 1 {
            BLACK
        } else {
            WHITE
        }
    });
    let p = Params {
        blur: 0.0,
        despeckle: 0.0,
        detail: 0.05,
        threshold: Some(128),
        ..params(1)
    };
    let error = trace(&board, &p).unwrap_err().to_string();
    assert!(error.contains("too detailed"), "{error}");
    let smooth = Params {
        blur: 2.0,
        despeckle: 0.05,
        ..p
    };
    if let Err(error) = trace(&board, &smooth) {
        assert!(!error.to_string().contains("too detailed"));
    }
}

#[test]
fn the_references_samples() {
    let read = |name| Picture::read(&sample(name)).unwrap();
    // Three colours: softened edges are none.
    let badge = read("badge_transparent.png");
    assert!(badge.has_alpha());
    let traced = trace(&badge, &params(4)).unwrap();
    assert_eq!(traced.levels.len(), 3);
    assert!(traced.levels.iter().all(|level| level.shape.len() == 1));

    let sign = read("sign_on_white.png");
    assert_eq!(trace(&sign, &params(4)).unwrap().levels.len(), 3);
    let one = trace(&sign, &params(1)).unwrap();
    assert_eq!((one.levels.len(), one.levels[0].shape.len()), (1, 3));

    let p = Params {
        remove_background: false,
        stacked: true,
        ..params(4)
    };
    let traced = trace(&read("radial_gradient.png"), &p).unwrap();
    assert_eq!(traced.levels.len(), 4);
    for pair in traced.levels.windows(2) {
        assert!(area(&pair[1].shape) < area(&pair[0].shape));
    }
}

fn line_art(colours: usize) -> Params {
    Params {
        blur: 0.0,
        detail: 0.1,
        stacked: true,
        ..params(colours)
    }
}

#[test]
fn line_art_keeps_its_small_colours() {
    // Five rings on a dark ground that covers nine tenths of the picture,
    // with and without a glow round them.
    let ground = [30.0, 28.0, 34.0];
    let rings: [([f64; 2], [i32; 3]); 5] = [
        ([40.0, 40.0], [150, 70, 235]),
        ([110.0, 50.0], [240, 90, 200]),
        ([160.0, 120.0], [50, 215, 205]),
        ([60.0, 150.0], [90, 225, 80]),
        ([130.0, 170.0], [245, 245, 245]),
    ];
    let picture = |radius: f64, half: f64, glow: bool| {
        drawn(200, 200, |x, y| {
            let mut c = ground;
            for (at, colour) in rings {
                let off = ((x - at[0]).hypot(y - at[1]) - radius).abs();
                let g = if off <= half {
                    1.0
                } else if glow {
                    (1.0 - (off - half) / 7.0).clamp(0.0, 1.0) * 0.55
                } else {
                    0.0
                };
                if g > 0.0 {
                    for k in 0..3 {
                        c[k] = ground[k] * (1.0 - g) + f64::from(colour[k]) * g;
                    }
                }
            }
            let [r, g, b] = c.map(|c| c.round() as u8);
            [r, g, b, 255]
        })
    };
    let flat = Params {
        stacked: false,
        ..line_art(6)
    };
    for (picture, p) in [
        (picture(18.0, 3.0, false), line_art(6)),
        (picture(18.0, 3.0, true), line_art(6)),
        (picture(18.0, 3.0, true), flat),
        (picture(7.0, 1.0, false), line_art(6)),
        (picture(7.0, 1.0, true), line_art(5)),
    ] {
        let traced = trace(&picture, &p).unwrap();
        assert_eq!((traced.colours_found, traced.levels.len()), (5, 5));
        let mut found = rings.map(|(_, colour)| find(&traced, colour, 30).unwrap());
        found.sort_unstable();
        assert_eq!(found, [0, 1, 2, 3, 4]);
    }
}

#[test]
fn a_logo_of_two_colours_gives_two_levels() {
    let logo = drawn(200, 200, |x, y| {
        if (x - 135.0).abs() <= 35.0 && (y - 100.0).abs() <= 35.0 {
            [20, 50, 200, 255]
        } else if in_disc(x, y, 80.0, 100.0, 50.0) {
            [200, 20, 30, 255]
        } else {
            WHITE
        }
    });
    for colours in [2, 4, 6, 8] {
        let traced = trace(&logo, &params(colours)).unwrap();
        assert_eq!(traced.levels.len(), 2);
        assert!(find(&traced, [200, 20, 30], 12).is_some());
        assert!(find(&traced, [20, 50, 200], 12).is_some());
    }
    let all = Params {
        remove_background: false,
        ..params(6)
    };
    assert_eq!(trace(&logo, &all).unwrap().levels.len(), 3);
    let one = trace(&logo, &params(1)).unwrap();
    assert_eq!((one.levels.len(), one.levels[0].shape.len()), (1, 1));
}

#[test]
fn neon_line_art_keeps_the_tiny_pink_diamond() {
    let picture = Picture::read(&sample("neon_on_dark.jpg")).unwrap();
    let p = Params {
        width: 90.0,
        max_side: 512,
        ..line_art(6)
    };
    let traced = trace(&picture, &p).unwrap();
    assert_eq!(traced.levels.len(), 5);
    for colour in [
        [235, 95, 235],
        [150, 85, 240],
        [125, 250, 215],
        [95, 225, 120],
    ] {
        assert!(find(&traced, colour, 35).is_some(), "{colour:?}");
    }
    assert!((traced.levels.iter()).all(|l| l.colour.iter().max() > Some(&180)));
}
