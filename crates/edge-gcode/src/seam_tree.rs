//! The places a seam may go on a layer, held so that those near a point are
//! found quickly. A port of KDTreeIndirect.hpp, which the reference finds
//! them with.
//!
//! It is held to the reference's own order and not only to its answers: of
//! two places as near, or as good, the one met first is taken, and a part
//! that is the same either way round has such pairs on every layer (the two
//! ends of a bevelled corner, seen from the corner above).

use edge_visibility::partition;

use crate::seam_plan::Candidate;

/// A spare node: the tree is a full one, and its last row need not be.
const NONE: u32 = u32::MAX;

/// How much further than the reach, in mm squared, a split is still looked
/// past (`EPSILON` in `descent_mask`).
const LEEWAY: f32 = 1e-4;

/// The candidates of a layer in a balanced tree: a node's left branch holds
/// what lies no higher along the axis the node splits, its right one what
/// lies no lower; its axis is x, y or z by how deep it is.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tree {
    nodes: Vec<u32>,
}

impl Tree {
    /// `KDTreeIndirect::build`.
    pub(crate) fn new(points: &[Candidate]) -> Self {
        if points.is_empty() {
            return Self::default();
        }
        let mut order: Vec<u32> = (0..points.len() as u32).collect();
        let mut nodes = vec![NONE; (points.len() + 1).next_power_of_two()];
        plant(points, &mut order, 0, 0, &mut nodes);
        Self { nodes }
    }

    /// The candidates nearer `centre` than `reach`, in the order the tree
    /// is gone down in (`find_nearby_points`).
    pub(crate) fn nearby(&self, points: &[Candidate], centre: [f32; 3], reach: f32) -> Vec<usize> {
        let mut found = Vec::new();
        self.visit(0, 0, points, centre, &mut |index, away| {
            if away < reach * reach {
                found.push(index);
            }
            reach * reach
        });
        found
    }

    /// The candidate nearest `at`, of those as near the last met
    /// (`find_closest_point`: a place as near goes in before the one held).
    pub(crate) fn closest(&self, points: &[Candidate], at: [f32; 3]) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        self.visit(0, 0, points, at, &mut |index, away| {
            if best.is_none_or(|(nearest, _)| nearest >= away) {
                best = Some((away, index));
            }
            best.map_or(away, |(nearest, _)| nearest)
        });
        best.map(|(_, index)| index)
    }

    /// Goes down the tree from `node`, telling `seen` each candidate and how
    /// far it is, squared; it says how far to look on, squared
    /// (`visit_recursive`, `descent_mask`).
    fn visit(
        &self,
        node: usize,
        axis: usize,
        points: &[Candidate],
        centre: [f32; 3],
        seen: &mut impl FnMut(usize, f32) -> f32,
    ) {
        let Some(&index) = self.nodes.get(node).filter(|&&index| index != NONE) else {
            return;
        };
        let index = index as usize;
        let at = points[index].position;
        let (dx, dy, dz) = (centre[0] - at[0], centre[1] - at[1], centre[2] - at[2]);
        let away = dz.mul_add(dz, dy.mul_add(dy, dx * dx));
        let reach = seen(index, away);
        let beyond = centre[axis] - at[axis];
        let both = beyond * beyond < reach + LEEWAY;
        let next = (axis + 1) % 3;
        if both || beyond <= 0.0 {
            self.visit(2 * node + 1, next, points, centre, seen);
        }
        if both || beyond > 0.0 {
            self.visit(2 * node + 2, next, points, centre, seen);
        }
    }
}

/// Puts the middle one of `order` along `axis` at `node`, and what lies
/// before and after it in the branches below (`build_recursive`).
fn plant(points: &[Candidate], order: &mut [u32], node: usize, axis: usize, nodes: &mut [u32]) {
    let Some(last) = order.len().checked_sub(1) else {
        return;
    };
    let middle = last / 2;
    partition(order, middle, |index| points[index as usize].position[axis]);
    nodes[node] = order[middle];
    let next = (axis + 1) % 3;
    let (before, after) = order.split_at_mut(middle);
    plant(points, before, 2 * node + 1, next, nodes);
    plant(points, &mut after[1..], 2 * node + 2, next, nodes);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seam_plan::tests::candidate;

    /// Ten by ten places, 3 mm apart, row by row.
    fn rows() -> Vec<Candidate> {
        (0..100)
            .map(|at| candidate((at % 10) as f32 * 3.0, (at / 10) as f32 * 3.0))
            .collect()
    }

    #[test]
    fn the_places_near_a_point_are_all_found_and_no_other() {
        let points = rows();
        let tree = Tree::new(&points);
        let near = |at, reach| {
            let mut found = tree.nearby(&points, at, reach);
            found.sort_unstable();
            found
        };
        assert_eq!(near([9.0, 9.0, 0.1], 3.5), [23, 32, 33, 34, 43]);
        // Nearer than the reach, not as near.
        assert_eq!(near([9.0, 9.0, 0.1], 3.0), [33]);
        assert!(near([100.0, 9.0, 0.1], 3.0).is_empty());
        assert_eq!(tree.closest(&points, [9.4, 8.9, 0.1]), Some(33));
        // However far off.
        assert_eq!(tree.closest(&points, [-50.0, -40.0, 0.1]), Some(0));
        assert_eq!(tree.closest(&points, [200.0, 13.6, 0.1]), Some(59));
        assert_eq!(Tree::new(&[]).closest(&[], [0.0; 3]), None);
    }

    #[test]
    fn of_places_as_near_the_one_met_last_down_the_tree_is_taken() {
        // Three places in a row: the middle one is the root, the first and
        // the last its branches. Seen from above the middle of the last two,
        // the root is met first and the last place after it.
        let points = [
            candidate(0.0, 0.0),
            candidate(4.0, 0.0),
            candidate(8.0, 0.0),
        ];
        let tree = Tree::new(&points);
        assert_eq!(tree.nodes, [1, 0, 2, NONE]);
        assert_eq!(tree.closest(&points, [6.0, 1.0, 0.1]), Some(2));
        // From between the first two the root is met first again.
        assert_eq!(tree.closest(&points, [2.0, 1.0, 0.1]), Some(0));
        // All three are near, told as the tree is gone down in.
        assert_eq!(tree.nearby(&points, [4.0, 0.0, 0.1], 5.0), [1, 0, 2]);
    }
}
