//! One mesh of shells that touch: along whole faces, along edges and at
//! corners. Where they do, one edge of the mesh belongs to four triangles
//! or more, and what is said of an edge (that it lies inside a flat face,
//! so the point cut on it is no corner) has to be said of two of them.

use edge_mesh::primitives::cuboid;
use edge_mesh::{Mesh, SlicingMesh, Transform};
use edge_slice::{Body, Layer, slice, slice_cut, slice_regions};

/// A block: where its corner stands (x, y, z), and its size.
type Block = [f32; 6];

/// The blocks as one mesh, its corners shared as a project's are. Its
/// triangles stand in the file `step` apart, so that the four of a shared
/// edge come in one order or another.
fn one_mesh(blocks: &[Block], step: usize) -> Mesh {
    let soup: Vec<_> = (blocks.iter())
        .flat_map(|&[x, y, z, dx, dy, dz]| cuboid([x, y, z], [x + dx, y + dy, z + dz]))
        .collect();
    Mesh::from_triangle_soup((0..soup.len()).map(|k| soup[k * step % soup.len()]))
}

/// What the blocks, none of which lies in another, cover at `z`, in mm².
fn covered(blocks: &[Block], z: f64) -> f64 {
    (blocks.iter())
        .filter(|b| f64::from(b[2]) < z && z <= f64::from(b[2] + b[5]))
        .map(|b| f64::from(b[3]) * f64::from(b[4]))
        .sum()
}

/// What a layer's contours enclose, each counted as it runs round.
fn enclosed(layer: &Layer) -> f64 {
    (layer.polygons.iter()).map(|p| p.signed_area_mm2()).sum()
}

fn shapes() -> Vec<(&'static str, Vec<Block>)> {
    let four = [
        [115.5, 121.0, 0.0, 4.0, 30.0, 3.0],
        [127.5, 121.0, 0.0, 28.0, 30.0, 3.0],
        [119.5, 121.0, 0.0, 8.0, 11.0, 3.0],
        [119.5, 140.0, 0.0, 8.0, 11.0, 3.0],
    ];
    let grid = |keep: fn(usize, usize) -> bool| {
        (0..16)
            .map(|k| (k / 4, k % 4))
            .filter(|&(i, j)| keep(i, j))
            .map(|(i, j)| {
                [
                    100.0 + 10.0 * i as f32,
                    100.0 + 10.0 * j as f32,
                    0.0,
                    10.0,
                    10.0,
                    5.0,
                ]
            })
            .collect::<Vec<_>>()
    };
    vec![
        ("four blocks round a hole", four.to_vec()),
        ("three of them", vec![four[0], four[1], four[3]]),
        (
            "a frame, its long sides first",
            vec![
                [100.0, 100.0, 0.0, 10.0, 40.0, 5.0],
                [130.0, 100.0, 0.0, 10.0, 40.0, 5.0],
                [110.0, 100.0, 0.0, 20.0, 10.0, 5.0],
                [110.0, 130.0, 0.0, 20.0, 10.0, 5.0],
            ],
        ),
        (
            "a chessboard's black squares",
            grid(|i, j| (i + j) % 2 == 0),
        ),
        ("all its squares", grid(|_, _| true)),
        (
            "steps",
            (0..4)
                .map(|k| {
                    [
                        100.0,
                        100.0,
                        5.0 * k as f32,
                        30.0 - 5.0 * k as f32,
                        30.0,
                        5.0,
                    ]
                })
                .collect(),
        ),
        (
            "two blocks that touch along a part of a face",
            vec![
                [0.0, 0.0, 0.0, 10.0, 10.0, 5.0],
                [10.0, 0.0, 0.0, 10.0, 4.0, 3.0],
            ],
        ),
    ]
}

#[test]
fn shells_that_touch_lose_nothing() {
    let planes = [0.1, 0.7, 2.9, 3.0, 4.3, 5.0];
    // Steps that share no factor with a count of triangles, 12 to a block
    // of 2 to 16 blocks.
    for ((name, blocks), step) in
        (shapes().iter()).flat_map(|s| [1, 17, 19, 23, 97].map(|k| (s, k)))
    {
        let mesh = one_mesh(blocks, step);
        let mut cut = SlicingMesh::at([0, 0]);
        cut.append(&mesh, &Transform::translation([-127.0, -121.0, 0.0]));
        for (how, layers) in [
            ("mesh", slice(&mesh, &planes)),
            ("cut", slice_cut(&cut, &planes)),
        ] {
            for layer in layers {
                let (is, due) = (enclosed(&layer), covered(blocks, layer.z));
                assert!(
                    (is - due).abs() < 1e-3 && layer.open_chains == 0,
                    "{name}, {how}, step {step}, z {}: {is} mm² of {due}",
                    layer.z
                );
            }
        }
        let body = Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        for layer in slice_regions(&[body], &planes, 0).unwrap() {
            let is: f64 = layer.regions.iter().map(|r| r.area_mm2()).sum();
            let due = covered(blocks, layer.z);
            assert!(
                (is - due).abs() < 1e-3,
                "{name}, regions, step {step}, z {}: {is} of {due}",
                layer.z
            );
        }
    }
}

/// Closing gaps joins blocks that touch at a corner, and what they leave
/// empty between them stays so.
#[test]
fn closing_gaps_fills_nothing_between_shells() {
    for (name, blocks) in shapes() {
        let mesh = one_mesh(&blocks, 1);
        let body = Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        for layer in slice_regions(&[body], &[0.1, 2.9], edge_geom::scaled(0.049)).unwrap() {
            for region in &layer.regions {
                let contour = region.contour.signed_area_mm2();
                assert!(contour > 0.0, "{name}: an outline of {contour} mm²");
                for hole in &region.holes {
                    let hole = hole.signed_area_mm2();
                    assert!(hole < 0.0, "{name}: a hole of {hole} mm²");
                }
            }
            let is: f64 = layer.regions.iter().map(|r| r.area_mm2()).sum();
            let due = covered(&blocks, layer.z);
            // The corners between two blocks are filled a hair.
            assert!((is - due).abs() < 0.1, "{name}: {is} of {due}");
        }
    }
}
