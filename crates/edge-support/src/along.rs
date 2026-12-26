//! Places picked along an outline, spread as evenly as they come (a port of
//! `outline_pick` of the reference's Support/SupportAnchors.cpp).

use edge_geom::Point2;

use crate::fins::{Vec2, dot, in_mm, less};

/// A place on an outline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub(crate) at: Point2,
    /// How far along the outline from its first point, in mm.
    pub(crate) along: f64,
}

/// Up to `count` of `spots` on an outline `long` mm round, by index and in
/// the order they are picked: the one nearest `target` first, then one per
/// even slot from there, each at least `spacing` from the others, and for
/// slots with none what lies furthest from those there are. One that
/// `accept` turns down is passed over.
pub(crate) fn pick(
    spots: &[Spot],
    long: f64,
    target: Vec2,
    count: usize,
    spacing: f64,
    mut accept: impl FnMut(usize) -> bool,
) -> Vec<usize> {
    let mut chosen: Vec<usize> = Vec::new();
    if count == 0 {
        return chosen;
    }
    let mut open = vec![true; spots.len()];
    let from = |index: usize| {
        let off = less(in_mm(spots[index].at), target);
        dot(off, off)
    };
    let mut order: Vec<usize> = (0..spots.len()).collect();
    order.sort_by(|a, b| from(*a).total_cmp(&from(*b)));
    for index in order {
        if accept(index) {
            chosen.push(index);
            break;
        }
        open[index] = false;
    }
    let Some(&first) = chosen.first() else {
        return chosen;
    };
    // The shorter way round.
    let apart = |a: f64, b: f64| {
        let off = (a - b).abs();
        if long > 0.0 { off.min(long - off) } else { off }
    };
    let count = match long > 0.0 {
        true => count.min(((long / spacing + 1e-9) as usize).max(1)),
        false => 1,
    };
    let slot = long / count as f64;
    for index in 1..count {
        let middle = (spots[first].along + index as f64 * slot) % long;
        let mut near: Vec<usize> = (0..spots.len())
            .filter(|at| open[*at] && apart(spots[*at].along, middle) < 0.5 * slot)
            .collect();
        near.sort_by(|a, b| {
            apart(spots[*a].along, middle).total_cmp(&apart(spots[*b].along, middle))
        });
        for at in near {
            let clear = |other: &usize| apart(spots[at].along, spots[*other].along) >= spacing;
            if !chosen.iter().all(clear) {
                continue;
            }
            if accept(at) {
                chosen.push(at);
                break;
            }
            open[at] = false;
        }
    }
    while chosen.len() < count {
        let free = |at: usize| {
            let off = chosen
                .iter()
                .map(|other| apart(spots[at].along, spots[*other].along));
            off.fold(f64::MAX, f64::min)
        };
        let mut best: Option<(usize, f64)> = None;
        for at in (0..spots.len()).filter(|at| open[*at]) {
            let free = free(at);
            if free > 0.0 && best.is_none_or(|(_, most)| free > most) {
                best = Some((at, free));
            }
        }
        let Some((at, _)) = best.filter(|(_, free)| *free >= spacing) else {
            break;
        };
        if accept(at) {
            chosen.push(at);
        } else {
            open[at] = false;
        }
    }
    chosen
}
