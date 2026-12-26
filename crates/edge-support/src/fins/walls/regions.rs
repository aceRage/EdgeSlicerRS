//! What hangs over, gathered from layer to layer into regions, and how the
//! underside of each runs (`overhang_regions`).

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Polygon, scaled};
use rayon::prelude::*;

use super::{EPSILON, Layer, Vec2, distance, dot, in_mm, length, less, placed, plus, times, unit};
use crate::SupportError;
use crate::fins::area_and_middle;

/// Bands at least as wide as on a slope this far from level, in degrees,
/// are level (`LEVEL_SLOPE_DEG`).
const LEVEL: f64 = 10.0;
/// A slope whose bands' middles drift less than this with height, in mm a
/// mm, has no way it runs and is taken as level (`SLOPE_MIN_DRIFT`).
const LEAST_DRIFT: f64 = 0.2;
/// Cracks this wide between the bands of a slope, twice in mm, are closed.
const CRACK: f64 = 0.05;
/// The part's edge under a region is looked at this often, in mm
/// (`SLOPE_SAMPLE`).
const STEP: f64 = 1.0;
/// A region slopes several ways when the ways its underside rises along
/// this share of its edge spread further than so many degrees, and so much
/// of it rises away from the region's middle (`CURVED_MIN_SPREAD_DEG`,
/// `CURVED_SPREAD_SHARE`, `CURVED_MIN_DIVERGING`).
const LEAST_SPREAD: f64 = 25.0;
const SPREAD_SHARE: f64 = 0.9;
const LEAST_AWAY: f64 = 0.8;

/// A piece of the part's edge that a band hangs from: where it is, the way
/// the underside rises there, and how long the piece is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rise {
    pub(super) at: Vec2,
    pub(super) up: Vec2,
    long: f64,
}

/// What hangs over of a part in one place, over some layers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Region {
    pub(crate) first: usize,
    pub(crate) last: usize,
    /// Seen from above.
    pub(crate) shadow: Vec<ExPolygon>,
    /// All its layers' together, in mm².
    pub(crate) area: f64,
    pub(crate) level: bool,
    /// The way it rises, away from the part, where it is not level.
    pub(crate) uphill: Vec2,
    /// The ceiling of a hole too narrow for walls.
    pub(crate) small_hole: bool,
    /// It slopes several ways, `slope`.
    pub(crate) curved: bool,
    pub(super) slope: Vec<Rise>,
}

/// A step along an outline: from where to where, and the way out of the
/// region there.
pub(super) struct Step {
    pub(super) from: Vec2,
    pub(super) to: Vec2,
    pub(super) long: f64,
    pub(super) out: Vec2,
}

/// `ring` in steps no longer than [`STEP`].
pub(super) fn steps(ring: &Polygon, hole: bool) -> impl Iterator<Item = Step> + '_ {
    let points = &ring.points;
    // The region lies on the left of a contour that runs counter-clockwise
    // and of a hole that runs clockwise.
    let turned = ring.is_ccw() == hole;
    let edges = if points.len() < 3 { 0 } else { points.len() };
    (0..edges).flat_map(move |index| {
        let from = in_mm(points[index]);
        let line = less(in_mm(points[(index + 1) % points.len()]), from);
        let long = length(line);
        let count = match long < EPSILON {
            true => 0,
            false => (long / STEP).ceil().max(1.0) as usize,
        };
        let way = times(line, 1.0 / long);
        let out = match turned {
            true => [-way[1], way[0]],
            false => [way[1], -way[0]],
        };
        let at = move |step: usize| plus(from, times(way, long * step as f64 / count as f64));
        (0..count).map(move |step| Step {
            from: at(step),
            to: at(step + 1),
            long: long / count as f64,
            out,
        })
    })
}

/// Each ring of `region`, and whether it is a hole.
pub(super) fn sides(region: &ExPolygon) -> impl Iterator<Item = (&Polygon, bool)> {
    (region.rings().enumerate()).map(|(index, ring)| (ring, index > 0))
}

/// Adds what of the part's edge `under` a band hangs from
/// (`add_slope_samples`).
fn rises(under: &[ExPolygon], band: &ExPolygon, found: &mut Vec<Rise>) -> Result<(), SupportError> {
    let grown = edge_clip::offset_by(std::slice::from_ref(band), distance(0.1), Join::MITER)?;
    let Some((low, high)) = extents(&grown) else {
        return Ok(());
    };
    for (ring, hole) in under.iter().flat_map(sides) {
        for step in steps(ring, hole) {
            let at = times(plus(step.from, step.to), 0.5);
            let point = placed(at);
            if (low.0..=high.0).contains(&point.x)
                && (low.1..=high.1).contains(&point.y)
                && crate::tree::geometry::contains(&grown, point)
            {
                found.push(Rise {
                    at,
                    up: step.out,
                    long: step.long,
                });
            }
        }
    }
    Ok(())
}

type Corner = (Coord, Coord);

fn extents(regions: &[ExPolygon]) -> Option<(Corner, Corner)> {
    (regions.iter().filter_map(ExPolygon::extents))
        .map(|(low, high)| ((low.x, low.y), (high.x, high.y)))
        .reduce(|(a, b), (c, d)| ((a.0.min(c.0), a.1.min(c.1)), (b.0.max(d.0), b.1.max(d.1))))
}

/// Whether the ways an underside rises spread far, and most of it rises
/// away from the region's `middle` (`slope_is_curved`).
fn is_curved(slope: &[Rise], middle: Vec2) -> bool {
    let count = slope.len();
    if count < 3 {
        return false;
    }
    let all: f64 = slope.iter().map(|rise| rise.long).sum();
    let away: f64 = (slope.iter())
        .filter(|rise| dot(less(rise.at, middle), rise.up) > 0.0)
        .map(|rise| rise.long)
        .sum();
    if all <= EPSILON || away < LEAST_AWAY * all {
        return false;
    }
    // The narrowest range of ways that has that share of the edge.
    let mut ways: Vec<(f64, f64)> = (slope.iter())
        .map(|rise| (rise.up[1].atan2(rise.up[0]), rise.long))
        .collect();
    ways.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let round = std::f64::consts::TAU;
    let way = |index: usize| {
        let over = if index >= count { round } else { 0.0 };
        ways[index % count].0 + over
    };
    let need = SPREAD_SHARE * all;
    let (mut narrowest, mut sum, mut end) = (round, 0.0, 0);
    for begin in 0..count {
        if end < begin {
            (end, sum) = (begin, 0.0);
        }
        while sum < need - EPSILON && end < begin + count {
            sum += ways[end % count].1;
            end += 1;
        }
        if sum < need - EPSILON {
            break;
        }
        narrowest = narrowest.min(way(end - 1) - way(begin));
        sum -= ways[begin].1;
    }
    narrowest > LEAST_SPREAD.to_radians()
}

fn root(of: &mut [usize], mut index: usize) -> usize {
    while of[index] != index {
        of[index] = of[of[index]];
        index = of[index];
    }
    index
}

/// The regions of `overhangs`, from the lowest up: pieces of one layer and
/// the next that lie within a step of one another belong together.
pub(super) fn gather(
    layers: &[Layer<'_>],
    overhangs: &[Vec<ExPolygon>],
    reaches: &[f64],
) -> Result<Vec<Region>, SupportError> {
    let pieces: Vec<(usize, &ExPolygon)> = (overhangs.iter().enumerate())
        .flat_map(|(layer, pieces)| pieces.iter().map(move |piece| (layer, piece)))
        .collect();
    let mut begin = vec![0];
    for overhang in overhangs {
        begin.push(begin.last().unwrap_or(&0) + overhang.len());
    }
    let near: Vec<Vec<(usize, usize)>> = (1..overhangs.len())
        .into_par_iter()
        .map(|layer| {
            let mut near = Vec::new();
            if overhangs[layer - 1].is_empty() {
                return Ok(near);
            }
            let step = scaled(reaches[layer] + 0.5);
            for (own, piece) in (begin[layer]..).zip(&overhangs[layer]) {
                let mut grown = None;
                for (other, under) in (begin[layer - 1]..).zip(&overhangs[layer - 1]) {
                    if !piece.may_reach(under, step) {
                        continue;
                    }
                    let grown = match &mut grown {
                        Some(grown) => grown,
                        none => none.insert(edge_clip::offset_by(
                            std::slice::from_ref(piece),
                            step as f64,
                            Join::MITER,
                        )?),
                    };
                    if !edge_clip::intersection(grown, std::slice::from_ref(under))?.is_empty() {
                        near.push((own, other));
                    }
                }
            }
            Ok(near)
        })
        .collect::<Result<_, SupportError>>()?;
    let mut of: Vec<usize> = (0..pieces.len()).collect();
    for (a, b) in near.into_iter().flatten() {
        let (a, b) = (root(&mut of, a), root(&mut of, b));
        of[a] = b;
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut group_of = vec![None; pieces.len()];
    for index in 0..pieces.len() {
        let own = *group_of[root(&mut of, index)].get_or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[own].push(index);
    }
    let regions: Vec<Option<Region>> = (groups.into_par_iter())
        .map(|group| {
            let group: Vec<(usize, &ExPolygon)> =
                group.into_iter().map(|index| pieces[index]).collect();
            region(layers, &group)
        })
        .collect::<Result<_, _>>()?;
    Ok(regions.into_iter().flatten().collect())
}

/// The region of `pieces`, each with its layer, from the lowest up.
fn region(
    layers: &[Layer<'_>],
    pieces: &[(usize, &ExPolygon)],
) -> Result<Option<Region>, SupportError> {
    let (Some((first, _)), Some((last, _))) = (pieces.first(), pieces.last()) else {
        return Ok(None);
    };
    let level_as = LEVEL.to_radians().tan();
    let mut bands = Vec::with_capacity(pieces.len());
    let (mut all, mut level) = (0.0, 0.0);
    for (layer, piece) in pieces {
        let (area, middle) = area_and_middle(std::slice::from_ref(piece));
        let layer = &layers[*layer];
        bands.push((area, layer.top, middle));
        all += area;
        // About as wide as twice the area over the way round it.
        let round: f64 = piece.rings().map(Polygon::perimeter_mm).sum();
        if round > EPSILON && 2.0 * area / round >= layer.height / level_as - EPSILON {
            level += area;
        }
    }
    if all <= EPSILON {
        return Ok(None);
    }
    let shadow: Vec<ExPolygon> = pieces.iter().map(|(_, piece)| (*piece).clone()).collect();
    let mut shadow = edge_clip::union_ex(&shadow)?;
    if last > first {
        // A layer's band ends where the next one's begins, and off the axes
        // rounding leaves cracks between them. The reference closes those of
        // curved undersides alone, and lays no wall at all under most flat
        // slopes that are turned on the bed.
        let hair = distance(CRACK);
        shadow = edge_clip::offset2_by(&shadow, hair, -hair, Join::MITER)?;
    }
    let mut region = Region {
        first: *first,
        last: *last,
        shadow,
        area: all,
        level: last - first < 2 || level > 0.5 * all,
        ..Region::default()
    };
    if region.level {
        return Ok(Some(region));
    }
    // The way it rises: how the middle of its bands moves with height.
    let mean = |of: &dyn Fn(&(f64, f64, Vec2)) -> f64| -> f64 {
        bands.iter().map(|band| band.0 * of(band)).sum::<f64>() / all
    };
    let height = mean(&|band| band.1);
    let middle = [mean(&|band| band.2[0]), mean(&|band| band.2[1])];
    let (mut spread, mut moved) = (0.0, [0.0; 2]);
    for (area, top, at) in &bands {
        spread += area * (top - height) * (top - height);
        moved = plus(moved, times(less(*at, middle), area * (top - height)));
    }
    let drift = match spread > EPSILON {
        true => times(moved, 1.0 / spread),
        false => [0.0; 2],
    };
    if length(drift) < LEAST_DRIFT {
        region.level = true;
    } else {
        region.uphill = unit(drift);
    }
    for (layer, piece) in pieces {
        if *layer > 0 {
            rises(layers[layer - 1].islands, piece, &mut region.slope)?;
        }
    }
    region.curved = is_curved(&region.slope, middle);
    if !region.curved {
        region.slope = Vec::new();
    }
    Ok(Some(region))
}
