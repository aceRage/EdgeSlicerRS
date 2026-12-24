//! "Auto-paint seam": the seams an aligned position would have
//! ([`crate::Sliced::planned_seams`]) painted on the object as seam
//! enforcers, so that they stay there whatever its seam position is and
//! can be touched up by hand (GCode/SeamAutoPaint.cpp).
//!
//! The seams of one layer and the next are chained where the aligner could
//! have made that step, and each link is painted as a ball drawn from one to
//! the other over the surface; a seam with no link gets a ball. The strokes
//! are the brush's own ([`Selector::select_patch`]), so the triangles are cut
//! along the strip's edge as they are by hand.

use edge_gcode::PlannedSeam;
use edge_mesh::{
    raycast::Tree,
    selector::{Affine, Cursor, Selector, Shape},
};
use rayon::prelude::*;

/// The state of a triangle painted to have the seam.
const ENFORCER: u8 = 1;
/// How far from one layer to the next a seam may move and still be one
/// line, in line widths (`SeamPlacer::seam_align_tolerable_dist_factor`).
const STEP: f32 = 4.0;

/// One printed part the strips may be painted on.
pub struct Part<'a> {
    pub tree: &'a Tree,
    /// Its mesh's coordinates to the seams'.
    pub world: Affine,
    pub selector: &'a mut Selector,
}

/// A seam brought onto the surface.
struct Anchor {
    /// On the middle of the wall's line, across the bed.
    seam: [f32; 2],
    surface: [f64; 3],
    flow_width: f32,
    radius: f32,
    /// The parts it is painted on, each with the triangle nearest it.
    owners: Vec<(usize, usize)>,
    linked: bool,
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Half the width of the strip: of the one asked for, or a line's width, for
/// a strip of two.
fn radius(strip: Option<f32>, flow_width: f32) -> f32 {
    strip.map_or(flow_width.max(0.2), |strip| strip / 2.0)
}

/// Paints strips along `layers`' seams, one layer after another from the
/// bottom, but for those round holes, each `strip` mm wide or two lines.
/// Every seam goes on the part nearest it and on any other within half the
/// strip's radius of that place: a seam where two parts meet is painted on
/// both. What is painted already stays. Says how many seams were painted.
pub fn paint(layers: &[Vec<PlannedSeam>], parts: &mut [Part<'_>], strip: Option<f32>) -> usize {
    let places: Vec<(&Tree, Affine, Option<Affine>)> = (parts.iter())
        .map(|part| (part.tree, part.world, part.world.inverse()))
        .collect();
    let closest = |part: usize, at: [f64; 3]| -> Option<(usize, [f64; 3], f64)> {
        let (tree, world, back) = &places[part];
        let (on, facet, _) = tree.closest_point((*back)?.apply64(at))?;
        let on = world.apply64(on);
        Some((facet, on, apart(on, at)))
    };
    let anchor = |seam: &PlannedSeam| -> Option<Anchor> {
        let at = seam.position.map(f64::from);
        let radius = radius(strip, seam.flow_width);
        let (_, surface, _) = (0..places.len())
            .filter_map(|part| closest(part, at))
            .min_by(|a, b| a.2.total_cmp(&b.2))?;
        let owners = (0..places.len())
            .filter_map(|part| {
                let (facet, _, away) = closest(part, surface)?;
                (away <= 0.5 * f64::from(radius)).then_some((part, facet))
            })
            .collect();
        Some(Anchor {
            seam: [seam.position[0], seam.position[1]],
            surface,
            flow_width: seam.flow_width,
            radius,
            owners,
            linked: false,
        })
    };
    let mut anchors: Vec<Vec<Anchor>> = (layers.par_iter())
        .map(|seams| {
            (seams.iter().filter(|seam| !seam.is_hole))
                .filter_map(anchor)
                .filter(|anchor| !anchor.owners.is_empty())
                .collect()
        })
        .collect();

    let mut stroke = |(part, facet): (usize, usize), a: [f64; 3], b: [f64; 3], radius: f32| {
        let Some(back) = places[part].2 else {
            return;
        };
        let local = |at: [f64; 3]| back.apply64(at).map(|axis| axis as f32);
        let (from, to) = (local(a), local(b));
        let shape = if apart(a, b) < 1e-4 {
            Shape::Sphere
        } else {
            Shape::Capsule3D
        };
        // Seen from straight off the surface. The reference looks from
        // above, along an upright wall, and then finds that the ball is on no
        // triangle where none of its edges are within it: a seam in the
        // middle of a large one is left unpainted.
        let normal = places[part].0.normal(facet);
        let source = std::array::from_fn(|axis| from[axis] + normal[axis] as f32);
        let world = places[part].1;
        let cursor = Cursor::new(shape, from, to, source, radius, world, None);
        (parts[part].selector).select_patch(facet, cursor, ENFORCER, &world, true, 0.0, false);
    };
    for at in 1..anchors.len() {
        let (below, above) = anchors.split_at_mut(at);
        let below = &mut below[at - 1];
        for upper in &mut above[0] {
            let away = |lower: &Anchor| {
                (lower.seam[0] - upper.seam[0]).hypot(lower.seam[1] - upper.seam[1])
            };
            let Some(lower) = below.iter_mut().min_by(|a, b| away(a).total_cmp(&away(b))) else {
                continue;
            };
            if away(lower) > STEP * upper.flow_width.max(lower.flow_width).max(0.2) {
                continue;
            }
            let radius = upper.radius.max(lower.radius);
            // Each part once for a link, from the end that lies on it.
            for owner in &upper.owners {
                stroke(*owner, lower.surface, upper.surface, radius);
            }
            for owner in &lower.owners {
                if !upper.owners.iter().any(|(part, _)| *part == owner.0) {
                    stroke(*owner, lower.surface, upper.surface, radius);
                }
            }
            (upper.linked, lower.linked) = (true, true);
        }
    }
    let mut painted = 0;
    for anchor in anchors.iter().flatten() {
        painted += 1;
        if !anchor.linked {
            for owner in &anchor.owners {
                stroke(*owner, anchor.surface, anchor.surface, anchor.radius);
            }
        }
    }
    painted
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_mesh::{Mesh, primitives::cuboid, selector::Topology};

    fn seam(x: f32, y: f32, z: f32) -> PlannedSeam {
        PlannedSeam {
            position: [x, y, z],
            flow_width: 0.4,
            is_hole: false,
        }
    }

    /// Paints on boxes given by their corners, each moved by `by`; the
    /// corners of what is painted on each, in the seams' coordinates.
    fn painted(
        boxes: &[([f32; 3], [f32; 3])],
        by: [f64; 3],
        layers: &[Vec<PlannedSeam>],
        strip: Option<f32>,
    ) -> (usize, Vec<Vec<[f32; 3]>>) {
        let world = Affine {
            t: by,
            ..Affine::IDENTITY
        };
        let held: Vec<(Mesh, Tree)> = (boxes.iter())
            .map(|(low, high)| {
                let mesh = Mesh::from_triangle_soup(cuboid(*low, *high));
                let tree = Tree::new(&mesh);
                (mesh, tree)
            })
            .collect();
        let mut selectors: Vec<Selector> = (held.iter())
            .map(|(mesh, _)| Selector::new(mesh, Topology::of(mesh)))
            .collect();
        let mut parts: Vec<Part<'_>> = (held.iter().zip(&mut selectors))
            .map(|((_, tree), selector)| Part {
                tree,
                world,
                selector,
            })
            .collect();
        let count = paint(layers, &mut parts, strip);
        drop(parts);
        let corners = (selectors.iter().zip(&held))
            .map(|(selector, (mesh, _))| {
                let mut leaves = Vec::new();
                for at in 0..mesh.triangles.len() {
                    selector.leaves(at, &mut leaves);
                }
                (leaves.iter())
                    .filter(|(_, state, _)| *state == ENFORCER)
                    .flat_map(|(corners, _, _)| corners.map(|corner| world.apply(corner)))
                    .collect()
            })
            .collect();
        (count, corners)
    }

    /// A seam up the middle of a box's side, its wall's line inside it.
    fn up(x: f32) -> Vec<Vec<PlannedSeam>> {
        (0..50)
            .map(|layer| vec![seam(x, 0.2, 0.1 + 0.2 * layer as f32)])
            .collect()
    }

    #[test]
    fn a_line_of_seams_is_a_strip_two_lines_wide_up_the_surface() {
        let by = [100.0, 50.0, 0.0];
        let layers: Vec<Vec<PlannedSeam>> = (up(5.0).into_iter())
            .map(|seams| {
                (seams.into_iter())
                    .map(|one| seam(one.position[0] + 100.0, 50.2, one.position[2]))
                    .collect()
            })
            .collect();
        for (strip, half) in [(None, 0.4f32), (Some(2.0), 1.0)] {
            let boxes = [([0.0; 3], [10.0; 3])];
            let (count, on) = painted(&boxes, by, &layers, strip);
            assert_eq!(count, 50);
            let on = &on[0];
            let reach = |axis: usize| {
                on.iter().fold((f32::MAX, f32::MIN), |(low, high), at| {
                    (low.min(at[axis]), high.max(at[axis]))
                })
            };
            // On the face at y = 50, about the line, from the bottom to the
            // top and no further round those edges than the ball reaches.
            // The lowest seam is nearer the bottom, and is on that at its
            // line's middle, 0.2 mm in.
            assert!(on.iter().all(|at| at[1] < 50.2 + half + 0.1));
            assert!((on.iter().filter(|at| at[1] > 50.0)).all(|at| at[2] == 0.0 || at[2] == 10.0));
            let (low, high) = reach(0);
            assert!((low - (105.0 - half)).abs() < 0.1, "{low}");
            assert!((high - (105.0 + half)).abs() < 0.1, "{high}");
            assert_eq!(reach(2), (0.0, 10.0));
        }
    }

    #[test]
    fn a_seam_where_two_parts_meet_is_painted_on_both() {
        let boxes = [
            ([0.0; 3], [10.0; 3]),
            ([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]),
        ];
        let (count, on) = painted(&boxes, [0.0; 3], &up(10.0), None);
        assert_eq!(count, 50);
        assert!(!on[0].is_empty() && !on[1].is_empty());
        // Away from the joint, the one it is on alone.
        let (_, on) = painted(&boxes, [0.0; 3], &up(5.0), None);
        assert!(!on[0].is_empty() && on[1].is_empty());
    }

    #[test]
    fn what_is_too_far_apart_is_not_joined_and_holes_are_left() {
        let boxes = [([0.0; 3], [10.0; 3])];
        // More than four lines from the one below: two balls, and nothing
        // between them.
        let apart = [vec![seam(2.0, 0.2, 4.9)], vec![seam(8.0, 0.2, 5.1)]];
        let (count, on) = painted(&boxes, [0.0; 3], &apart, None);
        assert_eq!(count, 2);
        assert!(!on[0].is_empty());
        assert!(on[0].iter().all(|at| at[0] < 3.0 || at[0] > 7.0));
        let near = [vec![seam(4.5, 0.2, 4.9)], vec![seam(5.5, 0.2, 5.1)]];
        let (_, on) = painted(&boxes, [0.0; 3], &near, None);
        assert!(on[0].iter().any(|at| (at[0] - 5.0).abs() < 0.2));

        let hole = PlannedSeam {
            is_hole: true,
            ..seam(5.0, 0.2, 5.0)
        };
        let (count, on) = painted(&boxes, [0.0; 3], &[vec![hole]], None);
        assert_eq!((count, on[0].len()), (0, 0));
    }
}
