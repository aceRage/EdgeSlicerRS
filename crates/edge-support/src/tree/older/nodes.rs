//! The branches of the older tree styles, from the bottom of what they hold
//! up to the bed (TreeSupport.cpp `drop_nodes`, `smooth_nodes`): on every
//! layer each node is given one a layer lower, moved towards its neighbours
//! and away from the part, and nodes that come close become one.

use std::collections::{BTreeMap, VecDeque};

use edge_geom::{Coord, ExPolygon, Point2, scaled, unscaled};
use rayon::prelude::*;

use super::super::geometry::{Polys, contains, diff};
use super::space::{RESOLUTION, Space, along, apart, apart2, length, move_out, onto, within};
use crate::SupportError;

pub(super) const MIN_RADIUS: f64 = 0.4;
const MAX_RADIUS: f64 = 10.0;
const EPSILON: f64 = 1e-4;
/// How far under a sharp tail its branch goes straight down, in mm.
const TAIL: f64 = 3.0;

/// A branch where it passes a layer, or an area of support as wide as what
/// it holds up (`SupportNode`).
#[derive(Clone, Debug)]
pub(super) struct Node {
    pub position: Point2,
    /// How many layers of branch are over it; negative in the gap under
    /// what it holds up, where nothing is printed.
    pub over: i32,
    /// The same in mm.
    pub drop: f64,
    /// Dense layers still to come from here down, this one included.
    pub roofs: i32,
    pub to_bed: bool,
    /// The node over it that it goes on from, and with it those merged
    /// into that one.
    pub parent: Option<usize>,
    pub parents: Vec<usize>,
    pub child: Option<usize>,
    pub merged: VecDeque<usize>,
    /// How far it moved from the node over it; once smoothed, half the way
    /// between its neighbours on the branch.
    pub movement: Point2,
    pub height: f64,
    /// In mm; 0 until known.
    pub radius: f64,
    /// How far the next may be from it, in mm; 0 until known.
    pub reach: f64,
    /// An area and no branch (`ePolygon`).
    pub area: bool,
    /// What it holds up.
    pub overhang: ExPolygon,
    pub sharp_tail: bool,
    pub valid: bool,
    /// Taken out, or smoothed.
    pub done: bool,
}

/// What the branches of an object go by.
pub(super) struct Rules {
    /// `tree_slim`, whose branches lean from the bed up, and `tree_strong`,
    /// whose lean to the middle of their neighbours.
    pub slim: bool,
    pub strong: bool,
    pub on_bed_only: bool,
    /// The branch's radius under its tip, and how much it grows a mm.
    pub base_radius: f64,
    pub growth: f64,
    /// The tangent of `tree_support_branch_angle`.
    pub lean: f64,
    pub walls: usize,
    pub line_width: f64,
    pub layer_height: f64,
    pub has_roofs: bool,
    /// Each layer of the object: its height and its top, over the bed.
    pub heights: Vec<f64>,
    pub tops: Vec<f64>,
}

impl Rules {
    /// How many layers the gap `gap` mm under an overhang takes, `layer` the
    /// topmost of them, and the height of a node in it: as many whole layers
    /// as it is not less than (TreeSupport.cpp `plan_layer_heights`: "one gap
    /// layer is not enough, we need to split it into multiple layers").
    pub fn gap(&self, layer: usize, gap: f64) -> (usize, f64) {
        const EPSILON: f64 = 1e-4;
        // A float in the reference (`top_z_distance`): how far a branch
        // moves from its first layer on goes by it.
        let gap = f64::from(gap as f32);
        let height = self.heights[layer];
        if gap < EPSILON || (gap - height).abs() < EPSILON {
            return (usize::from(gap > 0.0), gap);
        }
        let mut deep = 0.0;
        let layers = (self.heights[..=layer].iter().rev())
            .take_while(|height| {
                let more = deep <= gap - EPSILON;
                deep += **height;
                more
            })
            .count();
        (layers, height)
    }

    /// `calc_radius`: the tip widens at 45 degrees.
    pub fn radius(&self, drop: f64) -> f64 {
        let radius = if drop > self.base_radius {
            self.base_radius + (drop - self.base_radius) * self.growth
        } else {
            drop
        }
        .clamp(MIN_RADIUS, MAX_RADIUS);
        if self.has_roofs {
            radius.max(self.base_radius)
        } else {
            radius
        }
    }

    /// `get_max_move_dist`.
    fn settle(&self, node: &mut Node) {
        if node.reach == 0.0 {
            if node.radius == 0.0 {
                node.radius = self.radius(node.drop);
            }
            node.reach = (self.lean * node.height).min(self.line_width);
        }
    }
}

/// The nodes of an object, those of each layer by their places in `all`.
#[derive(Default)]
pub(super) struct Nodes {
    pub all: Vec<Node>,
    pub by_layer: Vec<Vec<usize>>,
}

impl Nodes {
    /// A node on `layer` that goes on from `parent` (`create_node`).
    fn lower(
        &mut self,
        rules: &Rules,
        parent: usize,
        layer: usize,
        position: Point2,
        to_bed: bool,
    ) -> usize {
        let at = self.all.len();
        let over = &self.all[parent];
        let drop = over.drop + over.height;
        let mut parents = vec![parent];
        parents.extend(over.merged.iter().copied());
        let node = Node {
            position,
            over: over.over + 1,
            drop,
            roofs: over.roofs - i32::from(over.over >= 0),
            to_bed,
            parent: Some(parent),
            child: None,
            merged: VecDeque::new(),
            movement: Point2 {
                x: position.x - over.position.x,
                y: position.y - over.position.y,
            },
            height: rules.heights[layer],
            radius: if over.radius > 0.0 {
                over.radius + (drop - over.drop) * rules.growth
            } else {
                0.0
            },
            reach: 0.0,
            area: over.area,
            overhang: over.overhang.clone(),
            sharp_tail: over.sharp_tail,
            valid: true,
            done: false,
            parents,
        };
        for over in node.parents.clone() {
            self.all[over].child = Some(at);
        }
        self.all.push(node);
        self.by_layer[layer].push(at);
        at
    }

    /// Takes a branch that ends in mid-air out, all the way up and with
    /// what was merged into it.
    fn prune(&mut self, mut leaves: VecDeque<usize>) {
        while let Some(leaf) = leaves.pop_front() {
            let mut next = Some(leaf);
            while let Some(at) = next {
                let node = self.all[at].clone();
                next = node.parent;
                for over in node.parent.iter().chain(&node.parents) {
                    if self.all[*over].child == Some(at) {
                        self.all[*over].child = node.child;
                    }
                }
                if let Some(child) = node.child {
                    let child = &mut self.all[child];
                    child.parent = node.parent;
                    child.parents.retain(|over| *over != at);
                    child.parents.extend(node.parents.iter().copied());
                }
                self.all[at].done = true;
                leaves.extend(
                    node.merged
                        .iter()
                        .copied()
                        .filter(|own| !self.all[*own].done),
                );
            }
        }
    }
}

/// The least tree over some points, as each one's neighbours
/// (MinimumSpanningTree.cpp `prim`): of two as near, the one further left,
/// then the lower. `points` are in that order.
pub(super) fn spanning_tree(points: &[Point2]) -> Vec<Vec<usize>> {
    let square = |a: Point2, b: Point2| {
        let (x, y) = (unscaled(b.x - a.x), unscaled(b.y - a.y));
        x * x + y * y
    };
    let mut beside = vec![Vec::new(); points.len()];
    if points.len() < 2 {
        return beside;
    }
    let mut nearest: Vec<(f64, usize)> = (points.iter())
        .map(|point| (square(points[0], *point), 0))
        .collect();
    let mut left: Vec<usize> = (1..points.len()).collect();
    while let Some(best) = (0..left.len()).min_by(|a, b| {
        let (a, b) = (left[*a], left[*b]);
        nearest[a].0.total_cmp(&nearest[b].0).then(a.cmp(&b))
    }) {
        let added = left.swap_remove(best);
        let to = nearest[added].1;
        beside[added].push(to);
        beside[to].push(added);
        for other in &left {
            let distance = square(points[added], points[*other]);
            if distance < nearest[*other].0 {
                nearest[*other] = (distance, added);
            }
        }
    }
    beside
}

/// Whether any of the line from `a` to `b` lies in some regions, all of it
/// as much as a piece (`is_line_cut_by_contour`, `intersection_ln`); not
/// where it only touches them.
pub(super) fn crosses(regions: &[ExPolygon], a: Point2, b: Point2) -> Result<bool, SupportError> {
    let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let square = x * x + y * y;
    if square == 0.0 {
        return Ok(false);
    }
    let (low, high) = ((a.x.min(b.x), a.y.min(b.y)), (a.x.max(b.x), a.y.max(b.y)));
    // Where on the line, from 0 to 1, it meets an outline.
    let mut meets = vec![0.0, 1.0];
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        for at in 0..ring.points.len() {
            let (c, d) = (ring.points[at], ring.points[(at + 1) % ring.points.len()]);
            if c.x.min(d.x) > high.0
                || c.x.max(d.x) < low.0
                || c.y.min(d.y) > high.1
                || c.y.max(d.y) < low.1
            {
                continue;
            }
            let beside = |p: Point2| x * (p.y - a.y) as f64 - y * (p.x - a.x) as f64;
            let (from, to) = (beside(c), beside(d));
            // Along an edge of theirs it counts as within or not by the side
            // the edge is on and where the line begins, as the clipping
            // library has it. Tips under what an enforcer asks for stand in
            // rows on the outline of the layer below.
            if from.abs().max(to.abs()) <= square.sqrt() {
                return Ok(!edge_clip::clip_lines(&[vec![b, a]], regions)?.is_empty());
            }
            if from != to {
                let part = from / (from - to);
                if (0.0..=1.0).contains(&part) {
                    let meet = (
                        (c.x - a.x) as f64 + (d.x - c.x) as f64 * part,
                        (c.y - a.y) as f64 + (d.y - c.y) as f64 * part,
                    );
                    meets.push(((meet.0 * x + meet.1 * y) / square).clamp(0.0, 1.0));
                }
            }
        }
    }
    meets.sort_by(f64::total_cmp);
    Ok(meets.windows(2).any(|pair| {
        let middle = (pair[0] + pair[1]) / 2.0;
        if (pair[1] - pair[0]) * square.sqrt() > 4.0 {
            return contains(
                regions,
                Point2 {
                    x: a.x + (x * middle).round() as Coord,
                    y: a.y + (y * middle).round() as Coord,
                },
            );
        }
        // One of a few units is there when it ends on two points in whole
        // units.
        let unit = |part: f64| ((x * part).round(), (y * part).round());
        unit(pair[0]) != unit(pair[1])
            && holds(regions, (a.x as f64 + x * middle, a.y as f64 + y * middle))
    }))
}

/// Whether a point between whole units lies in some regions.
fn holds(regions: &[ExPolygon], (x, y): (f64, f64)) -> bool {
    let mut inside = false;
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        for at in 0..ring.points.len() {
            let (c, d) = (ring.points[at], ring.points[(at + 1) % ring.points.len()]);
            let (low, high) = (c.y as f64, d.y as f64);
            if (low > y) != (high > y)
                && x < c.x as f64 + (d.x - c.x) as f64 * (y - low) / (high - low)
            {
                inside = !inside;
            }
        }
    }
    inside
}

/// What a node is to merge (`TreeMergePlan`).
enum Merge {
    None,
    /// Into itself: an area takes every branch under it, a branch every
    /// one a step away.
    Take(Vec<usize>),
    /// The last two make one between them.
    Pair {
        other: usize,
        position: Point2,
        to_bed: bool,
    },
}

/// Where a node goes next (`TreeMovePlan`).
enum Move {
    Skip,
    Area(Polys),
    DropUnsupported,
    Invalidate,
    To {
        position: Point2,
        to_bed: bool,
        /// How far the outline is from it, in mm.
        room: f64,
    },
}

/// Carries every node down to the bed or the part (`drop_nodes`).
pub(super) fn drop(nodes: &mut Nodes, space: &Space, rules: &Rules) -> Result<(), SupportError> {
    // Thick branches may lean further.
    let furthest = rules.lean * rules.layer_height * rules.walls.max(1) as f64;
    let sample = furthest + RESOLUTION + EPSILON;
    for layer in (1..nodes.by_layer.len()).rev() {
        if nodes.by_layer[layer].is_empty() {
            continue;
        }
        let next = layer - 1;
        // Branches that end here in mid-air.
        let mut leaves: VecDeque<usize> = VecDeque::new();
        // By the part of the object they are over, the first those that
        // reach the bed; in the order of their places, so that nothing
        // hangs on the order they were made in.
        let parts = &space.below[layer];
        let mut groups: Vec<BTreeMap<(Coord, Coord), usize>> =
            vec![BTreeMap::new(); parts.len() + 1];
        for &at in &nodes.by_layer[layer] {
            let node = &nodes.all[at];
            let place = (node.position.x, node.position.y);
            if rules.on_bed_only && !node.to_bed {
                leaves.push_back(at);
            } else if node.to_bed || parts.is_empty() {
                groups[0].insert(place, at);
            } else {
                let own = std::slice::from_ref;
                let inside = parts
                    .iter()
                    .position(|part| within(own(part), node.position));
                let part = inside.unwrap_or_else(|| {
                    let near = |part: &ExPolygon| {
                        (part.contour.points.iter())
                            .map(|point| apart(*point, node.position))
                            .fold(f64::MAX, f64::min)
                    };
                    (0..parts.len())
                        .min_by(|a, b| near(&parts[*a]).total_cmp(&near(&parts[*b])))
                        .unwrap_or(0)
                });
                groups[part + 1].insert(place, at);
            }
        }
        for (number, group) in groups.iter().enumerate() {
            if group.is_empty() {
                continue;
            }
            let ids: Vec<usize> = group.values().copied().collect();
            let places: Vec<Point2> = ids.iter().map(|at| nodes.all[*at].position).collect();
            let beside = spanning_tree(&places);
            for at in &ids {
                rules.settle(&mut nodes.all[*at]);
            }
            merge(nodes, space, rules, &ids, &beside, (number, next, sample))?;
            let moves = (0..ids.len())
                .into_par_iter()
                .map(|own| fate(nodes, space, rules, ids[own], (number, layer)))
                .collect::<Result<Vec<Move>, _>>()?;
            for (at, plan) in ids.iter().zip(&moves) {
                match plan {
                    Move::DropUnsupported => leaves.push_back(*at),
                    Move::Invalidate => nodes.all[*at].valid = false,
                    _ => {}
                }
            }
            let moves = (moves.into_par_iter().enumerate())
                .map(|(own, plan)| match plan {
                    Move::To { .. } => {
                        // Whether the way between two is free is asked
                        // once, by the first in order that goes by its
                        // neighbours: along an edge of the part the answer
                        // can hang on which end it is asked from. Not as
                        // the reference, where it is the first thread that
                        // asks, and one file gives several trees.
                        let asks = |own: usize, other: usize| {
                            beside[own].len() > 1
                                || a_step_off(places[own], places[other], nodes.all[ids[own]].reach)
                        };
                        let near: Vec<(usize, bool)> = (beside[own].iter())
                            .map(|&other| (ids[other], other < own && asks(other, own)))
                            .collect();
                        step(
                            nodes,
                            space,
                            rules,
                            ids[own],
                            &near,
                            (layer, furthest, sample),
                        )
                    }
                    plan => Ok(plan),
                })
                .collect::<Result<Vec<Move>, _>>()?;
            for (at, plan) in ids.iter().zip(moves) {
                match plan {
                    Move::Area(overhangs) => {
                        for overhang in overhangs {
                            let middle = middle_of(&overhang);
                            let made = nodes.lower(rules, *at, next, middle, true);
                            nodes.all[made].overhang = overhang;
                        }
                    }
                    Move::To {
                        position,
                        to_bed,
                        room,
                    } => {
                        let made = nodes.lower(rules, *at, next, position, to_bed);
                        let least = nodes.all[*at].radius;
                        let made = &mut nodes.all[made];
                        made.radius = least.max(made.radius.min(room));
                        rules.settle(made);
                    }
                    _ => {}
                }
            }
        }
        if next == 0 && rules.on_bed_only {
            let lost = |at: &&usize| !nodes.all[**at].to_bed;
            leaves.extend(nodes.by_layer[0].iter().filter(lost));
        }
        nodes.prune(leaves);
    }
    let all = &nodes.all;
    for layer in &mut nodes.by_layer {
        layer.retain(|at| !all[*at].done);
    }
    Ok(())
}

/// Makes one of nodes that have come close.
fn merge(
    nodes: &mut Nodes,
    space: &Space,
    rules: &Rules,
    ids: &[usize],
    beside: &[Vec<usize>],
    (group, next, sample): (usize, usize, f64),
) -> Result<(), SupportError> {
    let all = &nodes.all;
    let plans = (0..ids.len())
        .into_par_iter()
        .map(|own| -> Result<Merge, SupportError> {
            let node = &all[ids[own]];
            if !node.valid {
                return Ok(Merge::None);
            }
            let near = &beside[own];
            let close =
                |other: usize| apart2(all[ids[other]].position, node.position) < node.reach.powi(2);
            if node.area {
                let over = std::slice::from_ref(&node.overhang);
                let under = |other: &Node| {
                    let radius = scaled(other.radius);
                    [(0, 0), (0, radius), (0, -radius), (radius, 0), (-radius, 0)]
                        .iter()
                        .all(|(x, y)| {
                            let point = Point2 {
                                x: other.position.x + x,
                                y: other.position.y + y,
                            };
                            within(over, point)
                        })
                };
                return Ok(Merge::Take(
                    (near.iter().map(|other| ids[*other]))
                        .filter(|other| !all[*other].area && under(&all[*other]))
                        .collect(),
                ));
            }
            if let [other] = near[..]
                && close(other)
                && beside[other].len() == 1
                && !all[ids[other]].area
            {
                let there = all[ids[other]].position;
                let mut position = Point2 {
                    x: (node.position.x + there.x) / 2,
                    y: (node.position.y + there.y) / 2,
                };
                if group == 0 {
                    let radius = rules.radius(node.drop + rules.heights[next]);
                    let avoid = space.avoidance(radius, next)?;
                    move_out(&avoid, &mut position, RESOLUTION + EPSILON, sample)?;
                }
                return Ok(Merge::Pair {
                    other: ids[other],
                    position,
                    to_bed: !within(&space.collision(0.0, next)?, position),
                });
            }
            // Not one at the end of a line, which would have to move
            // further than it may; and only the smaller into the larger.
            if near.len() > 1 {
                return Ok(Merge::Take(
                    (near.iter().filter(|other| close(**other)))
                        .map(|other| ids[*other])
                        .filter(|other| !all[*other].area && node.drop >= all[*other].drop)
                        .collect(),
                ));
            }
            Ok(Merge::None)
        })
        .collect::<Result<Vec<_>, _>>()?;
    for (&at, plan) in ids.iter().zip(plans) {
        if !nodes.all[at].valid {
            continue;
        }
        match plan {
            Merge::None => {}
            Merge::Take(others) => {
                for other in others {
                    if !nodes.all[other].valid {
                        continue;
                    }
                    let taken = nodes.all[other].clone();
                    nodes.all[other].valid = false;
                    let node = &mut nodes.all[at];
                    if node.area {
                        node.over = node.over.max(taken.over);
                        node.roofs = node.roofs.max(taken.roofs);
                        node.drop = node.drop.max(taken.drop);
                    }
                    node.merged.push_front(other);
                    node.merged.extend(taken.merged);
                }
            }
            Merge::Pair {
                other,
                position,
                to_bed,
            } => {
                if !nodes.all[other].valid {
                    continue;
                }
                let (own, theirs) = (&nodes.all[at], &nodes.all[other]);
                let first = match (own.parent, theirs.parent) {
                    (Some(_), Some(_)) => own.drop >= theirs.drop,
                    (own, _) => own.is_some(),
                };
                let (parent, joined) = if first { (at, other) } else { (other, at) };
                nodes.all[parent].merged.push_front(joined);
                let made = nodes.lower(rules, parent, next, position, to_bed);
                rules.settle(&mut nodes.all[made]);
                nodes.all[at].valid = false;
                nodes.all[other].valid = false;
            }
        }
    }
    Ok(())
}

/// Whether a node goes on, and what of an area is left on the next layer.
fn fate(
    nodes: &Nodes,
    space: &Space,
    rules: &Rules,
    at: usize,
    (group, layer): (usize, usize),
) -> Result<Move, SupportError> {
    let node = &nodes.all[at];
    if !node.valid {
        return Ok(Move::Skip);
    }
    if node.area {
        let over = std::slice::from_ref(&node.overhang);
        return Ok(Move::Area(diff(over, &space.collision(0.0, layer - 1)?)?));
    }
    let near = space.collision(0.0, layer)?;
    if group > 0 && within(&near, node.position) {
        // So far in that nothing of it is left once cut by the gap.
        if apart(onto(&near, node.position), node.position) >= node.radius {
            return Ok(if rules.on_bed_only {
                Move::DropUnsupported
            } else {
                Move::Invalidate
            });
        }
        if let Some(over) = node.parent
            && crosses(
                &space.outlines[layer],
                node.position,
                nodes.all[over].position,
            )?
        {
            return Ok(Move::Invalidate);
        }
    }
    Ok(Move::To {
        position: node.position,
        to_bed: node.to_bed,
        room: 0.0,
    })
}

/// Whether two nodes are a step or more from one another, in a float
/// (`dist2_to_first_neighbor`): nearer, they are about to be one.
pub(super) fn a_step_off(a: Point2, b: Point2, reach: f64) -> bool {
    f64::from(apart2(a, b) as f32) >= reach.powi(2)
}

/// Where a node's branch is a layer lower.
fn step(
    nodes: &Nodes,
    space: &Space,
    rules: &Rules,
    at: usize,
    near: &[(usize, bool)],
    (layer, furthest, sample): (usize, f64, f64),
) -> Result<Move, SupportError> {
    let node = &nodes.all[at];
    let from = node.position;
    let next = layer - 1;
    let outline = &space.outlines[layer];
    let away = |to: Point2| Point2 {
        x: to.x - from.x,
        y: to.y - from.y,
    };
    // Nothing leans this near the bed, but for slim trees.
    let upright = if rules.slim { 0.0 } else { 5.0 };
    let top = rules.tops[layer];
    let mut together = Point2 { x: 0, y: 0 };
    let gathers = match near {
        [] => false,
        [(other, _)] => a_step_off(from, nodes.all[*other].position, node.reach),
        _ => true,
    };
    if top > upright && gathers {
        for (other, asked) in near
            .iter()
            .map(|(other, asked)| (&nodes.all[*other], *asked))
        {
            if !other.valid {
                continue;
            }
            // Not towards one it would not meet before the bed.
            let far = apart2(other.position, from) as f32;
            let foot = |drop: f64| rules.radius(drop + top);
            let meets = rules.lean * (top - upright) + foot(node.drop).max(foot(other.drop));
            let (one, two) = match asked {
                true => (other.position, from),
                false => (from, other.position),
            };
            if f64::from(far) > meets * meets || crosses(outline, one, two)? {
                continue;
            }
            let towards = away(other.position);
            // In whole units for each neighbour, by a float.
            let by = match rules.strong {
                true => 1.0,
                false => f64::from(1.0 / far),
            };
            together.x += (towards.x as f64 * by).round() as Coord;
            together.y += (towards.y as f64 * by).round() as Coord;
        }
    }
    if rules.strong && length(together) > node.reach {
        together = along(together, node.reach);
    }
    let radius = rules.radius(node.drop + rules.heights[next]);
    let avoid = space.avoidance(radius, next)?;
    let mut outward = away(onto(&avoid, from));
    if !within(&avoid, from)
        || length(outward) > furthest * layer as f64
        || crosses(outline, from, onto(&avoid, from))?
    {
        // It is clear, or cannot get clear: then at least of the next
        // layer.
        let mut to = from;
        let collision = space.collision(radius, next)?;
        outward = if move_out(&collision, &mut to, sample, sample)? {
            away(to)
        } else {
            Point2 { x: 0, y: 0 }
        };
    }
    // What holds up a sharp tail goes straight down at first: it leans the
    // way the wall over it does, and only one painted on has any.
    let movement = if node.sharp_tail && node.drop < TAIL {
        Point2 { x: 0, y: 0 }
    } else if outward.x != 0 || outward.y != 0 {
        along(outward, node.reach)
    } else {
        along(together, node.reach)
    };
    let position = Point2 {
        x: from.x + movement.x,
        y: from.y + movement.y,
    };
    let part = space.collision(0.0, next)?;
    Ok(Move::To {
        position,
        to_bed: !within(&part, position),
        // Not as the reference, which measures to the object's middle
        // where the layer has no part on it.
        room: if part.is_empty() {
            f64::MAX
        } else {
            apart(onto(&part, position), from)
        },
    })
}

/// The middle of an area's outline by its weight (`centroid`).
pub(super) fn middle_of(area: &ExPolygon) -> Point2 {
    let points = &area.contour.points;
    let Some(first) = points.first() else {
        return Point2 { x: 0, y: 0 };
    };
    let (mut whole, mut x, mut y) = (0.0, 0.0, 0.0);
    for at in 0..points.len() {
        let (a, b) = (points[at], points[(at + 1) % points.len()]);
        let (ax, ay) = ((a.x - first.x) as f64, (a.y - first.y) as f64);
        let (bx, by) = ((b.x - first.x) as f64, (b.y - first.y) as f64);
        let weight = ax * by - bx * ay;
        whole += weight;
        x += (ax + bx) * weight;
        y += (ay + by) * weight;
    }
    if whole == 0.0 {
        return *first;
    }
    Point2 {
        x: first.x + (x / (3.0 * whole)).round() as Coord,
        y: first.y + (y / (3.0 * whole)).round() as Coord,
    }
}

/// Straightens every branch out, from the bed up, by the mean of three
/// nodes a hundred times over (`smooth_nodes`). The node under it, where
/// it runs into another, and its last stay where they are.
pub(super) fn smooth(nodes: &mut Nodes) {
    for layer in 0..nodes.by_layer.len() {
        for &start in &nodes.by_layer[layer] {
            if nodes.all[start].done {
                continue;
            }
            let mut branch = Vec::new();
            branch.extend(
                nodes.all[start]
                    .child
                    .filter(|child| !nodes.all[*child].area),
            );
            let mut at = Some(start);
            while let Some(own) = at.filter(|own| branch.len() < 2 || !nodes.all[*own].done) {
                branch.push(own);
                at = nodes.all[own].parent;
            }
            if branch.len() < 3 {
                continue;
            }
            let mut points: Vec<(Point2, f64)> = (branch.iter())
                .map(|at| (nodes.all[*at].position, nodes.all[*at].radius))
                .collect();
            let mut smoothed = points.clone();
            for _ in 0..ROUNDS {
                for (at, three) in points.windows(3).enumerate() {
                    let [a, b, c] = [three[0], three[1], three[2]];
                    smoothed[at + 1] = (
                        Point2 {
                            x: (a.0.x + b.0.x + c.0.x) / 3,
                            y: (a.0.y + b.0.y + c.0.y) / 3,
                        },
                        (a.1 + b.1 + c.1) / 3.0,
                    );
                }
                std::mem::swap(&mut points, &mut smoothed);
            }
            // `smoothed` is the round before the last by now.
            for at in 1..branch.len() - 1 {
                let node = &mut nodes.all[branch[at]];
                (node.position, node.radius) = points[at];
                node.movement = Point2 {
                    x: (smoothed[at + 1].0.x - smoothed[at - 1].0.x) / 2,
                    y: (smoothed[at + 1].0.y - smoothed[at - 1].0.y) / 2,
                };
                node.done = true;
            }
        }
    }
}

const ROUNDS: usize = 100;
