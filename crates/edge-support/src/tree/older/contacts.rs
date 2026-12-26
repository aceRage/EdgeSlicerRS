//! Where the branches of the older styles meet what they hold up
//! (TreeSupport.cpp `generate_contact_points`): at the corners of each
//! overhang, along its outline and on a grid within it.

use std::collections::HashSet;
use std::iter;

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use rayon::prelude::*;

use super::super::geometry::{Polys, UNIT, area, diff, extent, intersection, offset};
use super::super::overhangs::Overhangs;
use super::nodes::{MIN_RADIUS, Node, Nodes, Rules};
use super::space::{Space, length, within};
use crate::SupportError;

/// How the contacts are laid out.
pub(super) struct Layout {
    /// `tree_support_branch_distance`, and `max_bridge_length`, half of
    /// which the points within an overhang are apart at the least.
    pub apart: f64,
    pub bridge: f64,
    /// `tree_hybrid`: under what is wide, one area as wide.
    pub hybrid: bool,
    /// How many dense layers: the object's number for all its parts.
    pub roofs: usize,
    pub gap: f64,
}

/// `thresh_big_overhang` and `minimum_roof_area`, in square units.
const WIDE: f64 = 1e14;
const ROOF: f64 = 1e12;

/// The nodes under every overhang, and how they lie.
pub(super) fn place(
    rules: &Rules,
    space: &Space,
    overhangs: &[Overhangs],
    layout: &Layout,
    size: Option<Point2>,
) -> Result<Nodes, SupportError> {
    let count = space.outlines.len();
    let grid = grid(space, layout, size);
    let placed: Vec<Vec<Node>> = (1..count.max(1))
        .into_par_iter()
        .map(|layer| under(rules, space, &overhangs[layer], layout, layer, &grid))
        .collect::<Result<_, _>>()?;
    let mut nodes = Nodes {
        all: Vec::new(),
        by_layer: vec![Vec::new(); count],
    };
    for (layer, placed) in placed.into_iter().enumerate() {
        for node in placed {
            nodes.by_layer[layer].push(nodes.all.len());
            nodes.all.push(node);
        }
    }
    Ok(nodes)
}

/// Points at even distances, turned by 22 degrees, over the whole part: as
/// far as its model reaches (`PrintObject::bounding_box`), where that is
/// known, and not only its layers.
pub(super) fn grid(space: &Space, layout: &Layout, size: Option<Point2>) -> Vec<Point2> {
    let step = scaled(layout.apart.max(layout.bridge / 2.0)).max(1);
    let reach = size.map(|size| [-size.x / 2, -size.y / 2, size.x / 2, size.y / 2]);
    match reach.or_else(|| space.below.last().and_then(|all| extent(all))) {
        Some(bounds) => turned_grid(bounds, step),
        None => Vec::new(),
    }
}

/// The points `step` apart over `[x0, y0, x1, y1]`. All is in whole units,
/// as in the reference: which of its neighbours a branch joins hangs on the
/// last of them, since they are all as far away.
pub(super) fn turned_grid([x0, y0, x1, y1]: [Coord; 4], step: Coord) -> Vec<Point2> {
    let (wide, deep) = ((x1 - x0) as f64, (y1 - y0) as f64);
    let (sin, cos) = 22f64.to_radians().sin_cos();
    let across = (wide * cos + deep * sin).round() as Coord / 2;
    let along = (wide * sin + deep * cos).round() as Coord / 2;
    let steps = |half: Coord| (-half..half).step_by(step as usize);
    let mut points = Vec::new();
    for x in steps(across) {
        for y in steps(along) {
            let (x, y) = (x as f64, y as f64);
            let point = Point2 {
                x: (cos * x - sin * y).round() as Coord + (x0 + x1) / 2,
                y: (cos * y + sin * x).round() as Coord + (y0 + y1) / 2,
            };
            if (x0..=x1).contains(&point.x) && (y0..=y1).contains(&point.y) {
                points.push(point);
            }
        }
    }
    points
}

/// The nodes under one layer's overhangs, on the layer below it.
fn under(
    rules: &Rules,
    space: &Space,
    overhangs: &Overhangs,
    layout: &Layout,
    layer: usize,
    grid: &[Point2],
) -> Result<Vec<Node>, SupportError> {
    let radius = scaled(rules.base_radius);
    let (gap_layers, height) = rules.gap(layer - 1, layout.gap);
    let mut nodes = Vec::new();
    // One a square as wide as a branch's radius.
    let mut taken: HashSet<(Coord, Coord)> = HashSet::new();
    let mut insert = |position: Point2, overhang: &ExPolygon, radius_mm: f64, kind: Kind| {
        let square = (position.x / (radius + 1), position.y / (radius + 1));
        if !taken.insert(square) && kind != Kind::Area {
            return;
        }
        nodes.push(Node {
            position,
            over: -(gap_layers as i32),
            drop: 0.0,
            roofs: match kind {
                Kind::Roofed | Kind::Area => layout.roofs as i32,
                Kind::Bare | Kind::Tail => 0,
            },
            to_bed: true,
            parent: None,
            parents: Vec::new(),
            child: None,
            merged: Default::default(),
            movement: Point2 { x: 0, y: 0 },
            height,
            radius: radius_mm,
            reach: 0.0,
            area: kind == Kind::Area,
            overhang: overhang.clone(),
            sharp_tail: kind == Kind::Tail,
            valid: true,
            done: false,
        });
    };
    for (index, held) in overhangs.areas.iter().enumerate() {
        let tail = index >= overhangs.tails_from;
        let one = std::slice::from_ref(held);
        let mut branched: Polys = one.to_vec();
        if layout.hybrid && !tail && area(one) > WIDE {
            // Branches where the part is under it, an area elsewhere.
            let over_part = offset(
                &intersection(one, &space.below[layer - 1])?,
                radius,
                Join::MITER,
            )?;
            let free = diff(one, &over_part)?;
            if area(&free) > WIDE {
                for part in &free {
                    if let Some([x0, y0, x1, y1]) = extent(std::slice::from_ref(part)) {
                        let middle = Point2 {
                            x: (x0 + x1) / 2,
                            y: (y0 + y1) / 2,
                        };
                        let radius = half_across([x0, y0, x1, y1]);
                        insert(middle, part, radius, Kind::Area);
                    }
                }
                branched = over_part;
            }
        }
        for overhang in &branched {
            let own = std::slice::from_ref(overhang);
            let kind = if tail {
                Kind::Tail
            } else if area(own) > ROOF {
                Kind::Roofed
            } else {
                Kind::Bare
            };
            let tip = extent(own)
                .map_or(0.0, half_across)
                .clamp(MIN_RADIUS, rules.base_radius.max(MIN_RADIUS));
            for corner in corners(&overhang.contour) {
                insert(corner, overhang, tip, kind);
            }
            for ring in overhang.rings() {
                for point in evenly(ring, layout.apart / UNIT) {
                    insert(point, overhang, tip, kind);
                }
            }
            if tail {
                continue;
            }
            let inner = offset(own, -radius, Join::MITER)?;
            for point in grid.iter().filter(|point| within(&inner, **point)) {
                insert(*point, overhang, tip, kind);
            }
        }
    }
    Ok(nodes)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// A branch with dense layers at its top, or without.
    Roofed,
    Bare,
    /// The start of something thin, held right up to it.
    Tail,
    Area,
}

/// Half the diagonal of a box, in mm (`BoundingBox::radius`).
fn half_across([x0, y0, x1, y1]: [Coord; 4]) -> f64 {
    length(Point2 {
        x: x1 - x0,
        y: y1 - y0,
    }) / 2.0
}

/// Where a ring turns by more than 45 degrees.
pub(super) fn corners(ring: &Polygon) -> impl Iterator<Item = Point2> + '_ {
    let points = &ring.points;
    let count = points.len();
    (0..count)
        .filter(move |at| {
            let here = points[*at];
            let towards = |other: Point2| {
                let (x, y) = ((here.x - other.x) as f64, (here.y - other.y) as f64);
                let length = x.hypot(y);
                (x / length, y / length)
            };
            let a = towards(points[(at + count - 1) % count]);
            let b = towards(points[(at + 1) % count]);
            a.0 * b.0 + a.1 * b.1 > -0.7
        })
        .map(move |at| points[at])
}

/// Points along a ring, from its first one, `step` apart (libnest2d's
/// `EdgeCache`, in shares of the whole way round as there: branches of a
/// round part are all as near to each other, and which of them join hangs
/// on the last digit).
pub(super) fn evenly(ring: &Polygon, step: f64) -> Vec<Point2> {
    let points = &ring.points;
    let edge = |at: usize| {
        let (a, b) = (points[at], points[(at + 1) % points.len()]);
        ((b.x - a.x) as f64, (b.y - a.y) as f64)
    };
    // How far round each edge ends.
    let mut whole = 0.0;
    let ends: Vec<f64> = (0..points.len())
        .map(|at| {
            let (x, y) = edge(at);
            whole += (x * x + y * y).sqrt();
            whole
        })
        .collect();
    let mut out = Vec::new();
    if whole <= 0.0 || step <= 0.0 {
        return out;
    }
    let mut share = 0.0;
    while share < 1.0 {
        let far = share * whole;
        let at = (ends.partition_point(|end| *end < far)).min(points.len() - 1);
        let on = far - if at > 0 { ends[at - 1] } else { 0.0 };
        let (x, y) = edge(at);
        let mut angle = y.atan2(x);
        if angle.is_sign_negative() {
            angle += 2.0 * std::f64::consts::PI;
        }
        out.push(Point2 {
            x: points[at].x + (on * angle.cos()).round() as Coord,
            y: points[at].y + (on * angle.sin()).round() as Coord,
        });
        share += step / whole;
    }
    out
}

/// How many nodes a layer has that has any, and the direction they lie in
/// (`avg_node_per_layer`, `nodes_angle`: a line fitted through all).
pub(super) fn lie(nodes: &Nodes) -> (usize, f64) {
    let layers = nodes.by_layer.iter().filter(|layer| !layer.is_empty());
    // An area is there twice (`generate_contact_points` lists its node again).
    let all =
        || (nodes.all.iter()).flat_map(|node| iter::repeat_n(node, 1 + usize::from(node.area)));
    let count = all().count();
    if count == 0 {
        return (0, 0.0);
    }
    let (mut x, mut y, mut xy, mut xx) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for node in all() {
        let at = (
            (f64::from(node.position.x as f32) * UNIT) as f32,
            (f64::from(node.position.y as f32) * UNIT) as f32,
        );
        x += at.0;
        y += at.1;
        xy += at.0 * at.1;
        xx += at.0 * at.0;
    }
    let many = count as f32;
    (
        count / layers.count().max(1),
        f64::from((many * xy - x * y).atan2(many * xx - x * x)),
    )
}
