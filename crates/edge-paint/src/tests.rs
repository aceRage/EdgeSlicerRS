use edge_geom::{Point2, Polygon, scaled};

use super::*;

/// A block's twelve triangles, each side painted as `paint` says of it:
/// 0 and 1 are the sides at the least and greatest x, 2 and 3 those at
/// the least and greatest y, 4 the bottom and 5 the top.
fn block(low: [f32; 3], high: [f32; 3], paint: impl Fn(usize) -> u8) -> Vec<Facet> {
    let [x0, y0, z0] = low;
    let [x1, y1, z1] = high;
    let sides: [[[f32; 3]; 4]; 6] = [
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
        [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        [[x0, y0, z0], [x0, y1, z0], [x1, y1, z0], [x1, y0, z0]],
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
    ];
    sides
        .iter()
        .enumerate()
        .flat_map(|(side, [a, b, c, d])| {
            [[*a, *b, *c], [*a, *c, *d]].map(|corners| Facet {
                corners,
                filament: paint(side),
            })
        })
        .collect()
}

fn square(low: f64, high: f64) -> Vec<ExPolygon> {
    vec![ExPolygon {
        contour: Polygon {
            points: [(low, low), (high, low), (high, high), (low, high)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        },
        holes: Vec::new(),
    }]
}

fn settings(top_layers: usize, bottom_layers: usize) -> PaintSettings {
    PaintSettings {
        top: Shell {
            layers: top_layers,
            thickness: 0.0,
            penetration: 0,
        },
        bottom: Shell {
            layers: bottom_layers,
            thickness: 0.0,
            penetration: 0,
        },
        lines: Lines {
            wall_width: scaled(0.5),
            wall_spacing: scaled(0.5),
            keeps: scaled(0.5) + scaled(0.5),
            small: scaled(0.1),
            gaps_filled: true,
        },
        colours: BTreeMap::new(),
        classic: false,
        run_scale: 1.0,
        depth: depth::Depth::default(),
        bed: None,
    }
}

/// Each layer's bottom and top, for layers all of `height`.
fn z(count: usize, height: f64) -> Vec<[f64; 2]> {
    (0..count)
        .map(|layer| [layer as f64 * height, (layer + 1) as f64 * height])
        .collect()
}

/// Ten layers of a 10 mm block, 0.2 mm each, cut through their middles.
fn layers() -> (Vec<Vec<ExPolygon>>, Vec<f64>) {
    (
        vec![square(0.0, 10.0); 10],
        (0..10).map(|layer| 0.1 + 0.2 * f64::from(layer)).collect(),
    )
}

/// Each layer's painted area by filament, in mm².
fn areas(painted: &[Vec<(u8, Vec<ExPolygon>)>]) -> Vec<Vec<(u8, f64)>> {
    painted
        .iter()
        .map(|layer| {
            layer
                .iter()
                .map(|(filament, regions)| {
                    let area: f64 = regions.iter().map(ExPolygon::area_mm2).sum();
                    (*filament, (area * 10.0).round() / 10.0)
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_painted_side_takes_what_lies_nearest_it() {
    let (outlines, planes) = layers();
    let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
    // The side at the greatest x for filament 2, the one at the least y
    // for filament 5, the rest bare. No shells, so only the sides count.
    let facets = block([0.0; 3], [10.0, 10.0, 2.0], |side| match side {
        1 => 2,
        2 => 5,
        _ => 0,
    });
    let painted = segment(&outlines, &planes, &z(10, 0.2), &facets, &settings(0, 0)).unwrap();
    // Each side's share is the triangle from it to the middle: a quarter.
    for layer in areas(&painted) {
        assert_eq!(layer, [(2, 25.0), (5, 25.0)]);
    }
    // The filament-2 share lies against its own side.
    let (_, share) = &painted[4][0];
    assert!(
        share
            .iter()
            .flat_map(|region| &region.contour.points)
            .all(|point| point.x >= scaled(4.99))
    );

    // Nothing painted, nothing moved.
    let bare = block([0.0; 3], [10.0, 10.0, 2.0], |_| 0);
    let painted = segment(&outlines, &planes, &z(10, 0.2), &bare, &settings(3, 3)).unwrap();
    assert!(painted.iter().all(Vec::is_empty));
}

#[test]
fn one_colour_all_round_takes_the_whole_layer() {
    let (outlines, planes) = layers();
    let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
    let facets = block(
        [0.0; 3],
        [10.0, 10.0, 2.0],
        |side| if side < 4 { 3 } else { 0 },
    );
    let painted = segment(&outlines, &planes, &z(10, 0.2), &facets, &settings(0, 0)).unwrap();
    for layer in areas(&painted) {
        assert_eq!(layer, [(3, 100.0)]);
    }
}

#[test]
fn a_painted_top_goes_down_through_the_shell_and_no_further() {
    let (outlines, planes) = layers();
    let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
    let facets = block(
        [0.0; 3],
        [10.0, 10.0, 2.0],
        |side| if side == 5 { 4 } else { 0 },
    );
    let painted =
        areas(&segment(&outlines, &planes, &z(10, 0.2), &facets, &settings(3, 0)).unwrap());
    // The top layer whole; the two behind it in by a wall and a space,
    // which is as far in as an open face is ever drawn; nothing below.
    assert_eq!(painted[9], [(4, 100.0)]);
    assert_eq!(painted[8], [(4, 64.0)]);
    assert_eq!(painted[7], [(4, 64.0)]);
    assert!(painted[..7].iter().all(Vec::is_empty));
    // The same beside a taller part, whose next layer is cut right at the
    // height of this top, or under it by a rounding.
    let mut taller = outlines.clone();
    taller.push(&[]);
    for next in [2.0, 2.0f64.next_down(), 1.999_999] {
        let (mut cut_at, mut tall) = (planes.clone(), z(10, 0.2));
        cut_at.push(next);
        tall.push([2.0, 2.2]);
        let beside = areas(&segment(&taller, &cut_at, &tall, &facets, &settings(3, 0)).unwrap());
        assert_eq!(beside[..10], painted, "{next}");
        assert!(beside[10].is_empty());
    }
    // A layer cut that near under the top, but still in the part, is its own.
    taller[10] = outlines[9];
    let (mut cut_at, mut tall) = (planes.clone(), z(10, 0.2));
    cut_at.push(2.0f64.next_down());
    tall.push([1.8, 2.2]);
    let own = areas(&segment(&taller, &cut_at, &tall, &facets, &settings(3, 0)).unwrap());
    assert_eq!(own[10], [(4, 100.0)]);

    // A bottom goes up the same way, and takes the first layer.
    let facets = block(
        [0.0; 3],
        [10.0, 10.0, 2.0],
        |side| if side == 4 { 6 } else { 0 },
    );
    let painted =
        areas(&segment(&outlines, &planes, &z(10, 0.2), &facets, &settings(0, 2)).unwrap());
    assert_eq!(painted[0], [(6, 100.0)]);
    assert_eq!(painted[1], [(6, 64.0)]);
    assert!(painted[2..].iter().all(Vec::is_empty));
}

#[test]
fn a_face_wins_over_the_sides_on_the_layers_it_reaches() {
    let (outlines, planes) = layers();
    let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
    // Sides for filament 1, top for filament 2, bottom left bare.
    let facets = block([0.0; 3], [10.0, 10.0, 2.0], |side| match side {
        5 => 2,
        4 => 0,
        _ => 1,
    });
    let painted =
        areas(&segment(&outlines, &planes, &z(10, 0.2), &facets, &settings(2, 2)).unwrap());
    // On top the face has it all; a layer down it has the middle and
    // the sides the rim.
    assert_eq!(painted[9], [(2, 100.0)]);
    assert_eq!(painted[8], [(1, 36.0), (2, 64.0)]);
    // The bare bottom keeps the part's own filament where it reaches:
    // all of the first layer, the middle of the second.
    assert!(painted[0].is_empty());
    assert_eq!(painted[1], [(1, 36.0)]);
    // Between the two the sides have everything.
    assert_eq!(painted[4], [(1, 100.0)]);
}

/// What fuzzy skin painted on covers (`fuzzy_skin_segmentation_by_painting`):
/// the sides alone, as deep as it is told.
#[test]
fn paint_on_the_sides_alone_is_a_band_along_them() {
    let (outlines, planes) = layers();
    let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
    let on = |painted: usize| {
        let facets = block([0.0; 3], [10.0, 10.0, 2.0], |side| {
            u8::from(side == painted)
        });
        segment_sides(&outlines, &planes, &facets, 0.5).unwrap()
    };
    let one = on(1);
    assert_eq!(one.len(), 10);
    for layer in &one {
        // A trapezium along the side: at each end the corner is halved
        // between it and the side beside it.
        let area: f64 = layer.iter().map(ExPolygon::area_mm2).sum();
        assert!((area - (10.0 * 0.5 - 0.5 * 0.5)).abs() < 0.02, "{area}");
        let near = (layer.iter().flat_map(|piece| &piece.contour.points))
            .all(|at| edge_geom::unscaled(at.x) > 9.499);
        assert!(near);
    }
    // A top painted is no side.
    assert!(on(5).iter().all(Vec::is_empty));
}

/// What a painted slope claims of a layer from above and what it claims
/// from the side meet along lines that rounding puts some nanometres
/// apart. They are one area all the same (MultiMaterialSegmentation.cpp
/// `merge_segmented_layers`, `offset2_ex` by `SCALED_EPSILON`), which a
/// hairline would give an outer wall for each piece: 30 by 20 mm that rise
/// from 4 mm to 8, painted at the high end, had 90 mm of filament in the
/// paint's outer walls for the 79 mm of the C++.
#[test]
fn a_painted_slope_is_one_piece_with_the_side_it_ends_at() {
    let [low, high, wide, deep] = [4.0f32, 8.0, 30.0, 20.0];
    let corner = |x: f32, y: f32, top: bool| {
        let rise = low + (high - low) * x / wide;
        [x, y, if top { rise } else { 0.0 }]
    };
    let round = [(0.0, 0.0), (wide, 0.0), (wide, deep), (0.0, deep)];
    let [a, b, c, d] = round.map(|(x, y)| corner(x, y, true));
    let [e, f, g, h] = round.map(|(x, y)| corner(x, y, false));
    let facets: Vec<Facet> = [
        ([a, b, c], 1),
        ([a, c, d], 0),
        ([e, g, f], 1),
        ([e, h, g], 0),
        ([e, f, b], 1),
        ([e, b, a], 0),
        ([f, g, c], 1),
        ([f, c, b], 1),
        ([g, h, d], 0),
        ([g, d, c], 1),
        ([h, e, a], 0),
        ([h, a, d], 0),
    ]
    .map(|(corners, filament)| Facet { corners, filament })
    .to_vec();
    let planes: Vec<f64> = (0..40).map(|layer| 0.1 + 0.2 * f64::from(layer)).collect();
    let outlines: Vec<Vec<ExPolygon>> = (planes.iter())
        .map(|plane| {
            let [wide, deep] = [f64::from(wide), f64::from(deep)];
            let from = ((plane - f64::from(low)) / f64::from(high - low) * wide).max(0.0);
            vec![ExPolygon {
                contour: Polygon {
                    points: [(from, 0.0), (wide, 0.0), (wide, deep), (from, deep)]
                        .map(|(x, y)| Point2::from_mm(x, y))
                        .to_vec(),
                },
                holes: Vec::new(),
            }]
        })
        .collect();
    let outlines: Vec<&[ExPolygon]> = outlines.iter().map(Vec::as_slice).collect();
    let claims = segment(&outlines, &planes, &z(40, 0.2), &facets, &settings(5, 3)).unwrap();
    for (layer, claims) in claims.iter().enumerate() {
        for (_, own) in claims {
            let joined = edge_clip::closing(own, 100, edge_clip::Join::MITER).unwrap();
            assert_eq!(own.len(), joined.len(), "layer {layer}");
        }
    }
}
