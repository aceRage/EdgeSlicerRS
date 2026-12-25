//! Supports: scaffolding under whatever would otherwise be printed over air.
//!
//! With them the raft a part may stand on, supports or none (`raft.rs`).
//!
//! Two styles: normal supports, here, a first working version of the
//! reference's rather than a port of it; and tree supports, in `tree/`, a
//! port of the reference's organic trees and, in `tree/older/`, of its
//! older styles: `tree_slim`, `tree_strong` and `tree_hybrid`.
//! They share the gaps above, beside and below a support; overhangs are
//! found each its own way, as in the reference. Normal supports use:
//!
//! - what counts as an overhang (`support_threshold_angle`, or by overlap);
//! - the gap above a support, a whole number of layers, and the dense
//!   interface layers under it;
//! - the gaps beside and below a support wherever it passes the part;
//! - the loop round a top contact where it faces the overhang
//!   (`support_interface_loop_pattern`, `loops.rs`);
//! - support enforcers and blockers, and supports painted on or off
//!   ([`Annotations`]), with the "(manual)" types that hold up nothing
//!   else.
//!
//! Normal supports are columns that stop where they meet the part on the
//! way down. Their areas are squared off to a grid one line spacing wide,
//! turned with the lines by `support_angle`, as the reference's default
//! "grid" style does, which makes them a little larger than what they hold
//! up and gives every column whole lines to stand on; or, in the "snug"
//! style, they keep to the outline of what they hold up (`outline.rs`).
//!
//! Not done: bridges left unsupported.

mod dense;
mod groups;
mod interlock;
mod loops;
mod need;
mod nozzles;
mod outline;
mod raft;
mod settings;
mod smooth;
mod tails;
mod tree;

use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionPath, Flow, FlowError, Role};
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};
use groups::Claims;
use nozzles::{Kind, Level, Piece};
use outline::Outline;
use raft::Reaching;
use rayon::prelude::*;

pub use dense::{InterfacePattern, SupportIroning};
pub use groups::PartGroup;
pub use interlock::Interlock;
pub use need::{Need, needed};
pub use nozzles::{Nozzle, Nozzles};
pub use raft::Raft;
pub use settings::{OlderTree, Pattern, Style, SupportSettings};

#[derive(Debug, thiserror::Error)]
pub enum SupportError {
    #[error(transparent)]
    Clip(#[from] ClipError),
    #[error(transparent)]
    Flow(#[from] FlowError),
    #[error(transparent)]
    Fill(#[from] edge_infill::FillError),
}

/// Gap kept beside a support from the part's layers just above and below
/// it, which it does not share a height with (SupportMaterial.cpp
/// `no_overlap_xy_gap`).
const NEIGHBOUR_GAP: f64 = 0.2;
/// How far past its grid a support area reaches beyond half a line, in
/// scaled units, so the lines on the grid's edge fall inside it
/// (SupportMaterial.cpp `expansion_to_slice`).
const GRID_MARGIN: i64 = 5;
/// What of a snug support is narrower than this, in mm, both ways is dropped.
const SPLINTER: f64 = 0.05;
/// An overhang that reaches this far from the layer below, in mm, is kept
/// however thin it is: it sticks out with nothing under its far end.
const CANTILEVER: f64 = 3.0;

/// Extent of a region's contour in scaled units: min x, min y, max x, max y.
fn bounds(region: &ExPolygon) -> [i64; 4] {
    region.contour.points.iter().fold(
        [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
        |[min_x, min_y, max_x, max_y], p| {
            [
                min_x.min(p.x),
                min_y.min(p.y),
                max_x.max(p.x),
                max_y.max(p.y),
            ]
        },
    )
}

/// Squares regions off to a grid of `cell`-sized squares fixed to the
/// plane: every square a region reaches into is taken whole. After the
/// reference's SupportGridPattern, which samples the same way.
fn snap(regions: &[ExPolygon], cell: i64) -> Result<Vec<ExPolygon>, SupportError> {
    if regions.is_empty() || cell <= 0 {
        return Ok(regions.to_vec());
    }
    // How far into a square its edge is still no part of it: squaring off
    // twice changes nothing, and what is thinner is no reason to fill it.
    let rim = scaled(0.005).min(cell / 4);
    let mut cells = std::collections::BTreeSet::new();
    for region in regions {
        // Every square an edge passes through...
        for ring in region.rings() {
            let points = &ring.points;
            for index in 0..points.len() {
                let (a, b) = (points[index], points[(index + 1) % points.len()]);
                let (low, high) = if a.y <= b.y { (a, b) } else { (b, a) };
                for row in low.y.div_euclid(cell)..=high.y.div_euclid(cell) {
                    // Its stretch within the row, off the row's rim.
                    let (from, to) = (
                        low.y.max(row * cell + rim),
                        high.y.min((row + 1) * cell - rim),
                    );
                    if from > to {
                        continue;
                    }
                    let at = |y: i64| {
                        let along = (y - low.y) as f64 / (high.y - low.y) as f64;
                        low.x + ((high.x - low.x) as f64 * along).round() as i64
                    };
                    let (x0, x1) = if low.y == high.y {
                        (low.x, high.x)
                    } else {
                        (at(from), at(to))
                    };
                    let (left, right) = (x0.min(x1), x0.max(x1));
                    for column in left.div_euclid(cell)..=right.div_euclid(cell) {
                        if right >= column * cell + rim && left <= (column + 1) * cell - rim {
                            cells.insert((row, column));
                        }
                    }
                }
            }
        }
        // ...and those between, which lie in it whole.
        let [_, min_y, _, max_y] = bounds(region);
        for row in min_y.div_euclid(cell)..=max_y.div_euclid(cell) {
            let y = row * cell + cell / 2;
            let mut crossings: Vec<i64> = Vec::new();
            for ring in region.rings() {
                let points = &ring.points;
                for index in 0..points.len() {
                    let (a, b) = (points[index], points[(index + 1) % points.len()]);
                    if (a.y <= y) != (b.y <= y) {
                        let along = (y - a.y) as f64 / (b.y - a.y) as f64;
                        crossings.push(a.x + ((b.x - a.x) as f64 * along).round() as i64);
                    }
                }
            }
            crossings.sort_unstable();
            for pair in crossings.as_chunks::<2>().0 {
                // Those whose middle it covers.
                let first = (pair[0] - cell / 2).div_euclid(cell) + 1;
                let last = (pair[1] - cell / 2).div_euclid(cell);
                cells.extend((first..=last).map(|column| (row, column)));
            }
        }
    }
    // One rectangle for each run of squares side by side.
    let mut blocks = Vec::new();
    let mut cells = cells.into_iter().peekable();
    while let Some((row, first)) = cells.next() {
        let mut last = first;
        while cells.peek() == Some(&(row, last + 1)) {
            cells.next();
            last += 1;
        }
        let (x0, x1, y0, y1) = (
            first * cell,
            (last + 1) * cell,
            row * cell,
            (row + 1) * cell,
        );
        blocks.push(ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2 { x, y })
                    .to_vec(),
            },
            holes: Vec::new(),
        });
    }
    Ok(edge_clip::union_ex(&blocks)?)
}

/// Of `regions`, those that share some area with `kept`.
fn touching(regions: Vec<ExPolygon>, kept: &[ExPolygon]) -> Result<Vec<ExPolygon>, SupportError> {
    let mut out = Vec::with_capacity(regions.len());
    for region in regions {
        if !edge_clip::intersection(std::slice::from_ref(&region), kept)?.is_empty() {
            out.push(region);
        }
    }
    Ok(out)
}

/// `overhangs` grown by `distance`, off the layer below: half a millimetre
/// at a time, dropping what a step reaches only across that layer, so that
/// the growth never gets past a wall however thin (SupportMaterial.cpp
/// `expand_overhangs_inside_walls`, EdgeSlicer #1149).
fn expand_inside_walls(
    overhangs: Vec<ExPolygon>,
    distance: i64,
    lower: &[ExPolygon],
) -> Result<Vec<ExPolygon>, SupportError> {
    let step = scaled(0.5);
    let mut grown = overhangs;
    let mut done = 0;
    while done < distance && !grown.is_empty() {
        let wider = edge_clip::offset(&grown, step.min(distance - done), Join::Square)?;
        grown = touching(edge_clip::difference(&wider, lower)?, &grown)?;
        done += step;
    }
    Ok(grown)
}

/// What of a layer hangs over the one below and needs holding up, after
/// `normal_support_region_overhangs`.
fn overhang(
    current: &[ExPolygon],
    lower: &[ExPolygon],
    lower_height: f64,
    covered: Option<&[ExPolygon]>,
    settings: &SupportSettings,
    wall_width: f64,
    enforced: bool,
) -> Result<Vec<ExPolygon>, SupportError> {
    if current.is_empty() {
        return Ok(Vec::new());
    }
    // How far a layer may reach past the one below unsupported: by the
    // threshold angle (the reference adds a degree), or, with no angle
    // set, by a share of the wall's width. Not at all on the layers held up
    // in any case (`normal_support_lower_layer_offset`).
    let reach = if enforced {
        0.0
    } else if settings.threshold_angle > 0.0 {
        let angle = (settings.threshold_angle + 1.0).min(89.0);
        lower_height / angle.to_radians().tan()
    } else {
        wall_width
            - settings
                .threshold_overlap
                .resolve(wall_width)
                .min(wall_width)
    };
    let reach = scaled(reach.max(0.0));
    let mut beyond =
        edge_clip::difference(current, &edge_clip::offset(lower, reach, Join::Square)?)?;
    if let Some(covered) = covered {
        beyond = edge_clip::difference(&beyond, covered)?;
    }
    if beyond.is_empty() {
        return Ok(Vec::new());
    }
    // Grown back to the edge of the layer below, so the support reaches
    // under the whole of what hangs, not just the part past the threshold.
    let grown =
        edge_clip::intersection(&edge_clip::offset(&beyond, reach, Join::Square)?, current)?;
    let mut whole = edge_clip::difference(&grown, lower)?;
    // Slivers thinner than a fifth of a wall hold nothing up.
    if edge_clip::offset(&whole, scaled(-0.1 * wall_width), Join::MITER)?.is_empty() {
        return Ok(Vec::new());
    }
    if settings.expansion > 0.0 {
        whole = expand_inside_walls(whole, scaled(settings.expansion), lower)?;
    } else if settings.expansion < 0.0 {
        whole = edge_clip::offset(&whole, scaled(settings.expansion), Join::Square)?;
    }
    Ok(whole)
}

/// Where the dense top goes under what a layer needs holding up: only
/// where that is more than about 0.6 of a wall past the layer below;
/// nearer in, the wall carries itself (SupportMaterial.cpp
/// `fill_contact_layer`). The corners are squared off as there, which
/// leaves a little of them past the line on a slope just too steep for a
/// dense top along its middle.
fn dense_under(
    whole: &[ExPolygon],
    lower: &[ExPolygon],
    wall_width: f64,
) -> Result<Vec<ExPolygon>, SupportError> {
    if whole.is_empty() {
        return Ok(Vec::new());
    }
    let near = edge_clip::offset2(
        lower,
        scaled(-0.5 * wall_width),
        scaled(1.1 * wall_width),
        Join::Square,
    )?;
    let far = edge_clip::difference(whole, &near)?;
    if far.is_empty() {
        return Ok(far);
    }
    let evened = edge_clip::offset(&far, scaled(0.1 * wall_width), Join::MITER)?;
    Ok(edge_clip::difference(&evened, lower)?)
}

/// Drops overhangs too small to need support (`support_remove_small_overhang`):
/// groups of overhangs that all but touch, on a layer or the next, and that, taken
/// together, are under two walls wide and neither a cantilever nor under a
/// sharp tail.
///
/// A cantilever is one that reaches further than [`CANTILEVER`] from where
/// it lies along the layer below; a step however long that runs beside a
/// wall is none. The reference measures that to the nearest corner of where
/// they meet, and so takes the middle of a long step for one where the
/// outline happens to have a corner there; here it is to the edge.
///
/// An overhang that touches several groups joins them into one. The
/// reference (`add_overhang`) counts it for the first of them alone, so of
/// four corners alike that a later layer's ring joins, three are dropped as
/// small and one is kept.
fn drop_small(
    overhangs: &mut [Vec<ExPolygon>],
    slices: &[&[ExPolygon]],
    tails: &[Vec<ExPolygon>],
    wall_width: f64,
) -> Result<(), SupportError> {
    // Every island, with its layer, extent and a copy grown by a wall.
    let mut islands = Vec::new();
    for (layer, overhang) in overhangs.iter().enumerate() {
        for (index, region) in overhang.iter().enumerate() {
            let grown = edge_clip::offset(
                std::slice::from_ref(region),
                scaled(wall_width),
                Join::MITER,
            )?;
            islands.push((layer, index, bounds(region), grown));
        }
    }
    let mut group: Vec<usize> = (0..islands.len()).collect();
    fn root(group: &mut [usize], mut at: usize) -> usize {
        while group[at] != at {
            group[at] = group[group[at]];
            at = group[at];
        }
        at
    }
    let margin = scaled(wall_width);
    let mut from = 0;
    while from < islands.len() {
        let layer = islands[from].0;
        let until = islands[from..]
            .iter()
            .position(|island| island.0 != layer)
            .map_or(islands.len(), |offset| from + offset);
        let next_until = islands[until..]
            .iter()
            .position(|island| island.0 != layer + 1)
            .map_or(islands.len(), |offset| until + offset);
        let has_next = until < islands.len() && islands[until].0 == layer + 1;
        // With those of its own layer, and with the next one's.
        let last = if has_next { next_until } else { until };
        for a in from..until {
            for b in a + 1..last {
                let ([a0, a1, a2, a3], [b0, b1, b2, b3]) = (islands[a].2, islands[b].2);
                let apart = a0 - margin > b2 + margin
                    || b0 - margin > a2 + margin
                    || a1 - margin > b3 + margin
                    || b1 - margin > a3 + margin;
                if apart {
                    continue;
                }
                if !edge_clip::intersection(&islands[a].3, &islands[b].3)?.is_empty() {
                    let (ra, rb) = (root(&mut group, a), root(&mut group, b));
                    group[ra.max(rb)] = ra.min(rb);
                }
            }
        }
        from = until;
    }
    // Each group's extent decides for all its islands.
    let mut extent: Vec<[i64; 4]> = vec![[i64::MAX, i64::MAX, i64::MIN, i64::MIN]; islands.len()];
    for (index, island) in islands.iter().enumerate() {
        let at = root(&mut group, index);
        let [a, b, c, d] = island.2;
        let [e, f, g, h] = extent[at];
        extent[at] = [a.min(e), b.min(f), c.max(g), d.max(h)];
    }
    let reaches = |island: &(usize, usize, [i64; 4], Vec<ExPolygon>)| {
        let (layer, index, [min_x, min_y, max_x, max_y], grown) = island;
        if !edge_clip::intersection(grown, &tails[*layer])?.is_empty() {
            return Ok(true);
        }
        if unscaled(max_x - min_x).hypot(unscaled(max_y - min_y)) <= CANTILEVER {
            return Ok(false);
        }
        let own = std::slice::from_ref(&overhangs[*layer][*index]);
        let lower = layer.checked_sub(1).map_or(&[][..], |lower| slices[lower]);
        let near = edge_clip::offset(lower, scaled(wall_width + 0.1), Join::MITER)?;
        let along = edge_clip::intersection(own, &near)?;
        if along.is_empty() {
            return Ok(false);
        }
        let near = edge_clip::offset(
            &along,
            scaled(CANTILEVER),
            Join::Round {
                tolerance: scaled(0.01),
            },
        )?;
        // By its corners: what lies on the layer below at both ends has none
        // that far out, however long it is, and is a bridge.
        let beyond = edge_clip::difference(own, &near)?;
        let corners = &own[0].contour.points;
        Ok((beyond.iter().flat_map(ExPolygon::rings))
            .any(|ring| ring.points.iter().any(|p| corners.contains(p))))
    };
    let reach: Vec<bool> = (islands.par_iter())
        .map(reaches)
        .collect::<Result<_, SupportError>>()?;
    let mut far = vec![false; islands.len()];
    for (index, reach) in reach.into_iter().enumerate() {
        far[root(&mut group, index)] |= reach;
    }
    let mut small: Vec<Vec<usize>> = vec![Vec::new(); overhangs.len()];
    for (index, island) in islands.iter().enumerate() {
        let at = root(&mut group, index);
        let [min_x, min_y, max_x, max_y] = extent[at];
        let (across, deep) = (unscaled(max_x - min_x), unscaled(max_y - min_y));
        if across.min(deep) < 2.0 * wall_width && !far[at] {
            small[island.0].push(island.1);
        }
    }
    for (overhang, dropped) in overhangs.iter_mut().zip(small) {
        if dropped.is_empty() {
            continue;
        }
        let mut index = 0;
        overhang.retain(|_| {
            index += 1;
            !dropped.contains(&(index - 1))
        });
    }
    Ok(())
}

/// A part's supports, layer by layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Supports {
    pub lines: Vec<Vec<ExtrusionPath>>,
    /// What they cover, bodies and dense layers united: a move to a line
    /// of a body that stays within one piece of it needs no retraction
    /// (Layer.hpp `SupportLayer::support_islands`, SupportCommon.cpp
    /// `generate_support_toolpaths`). None on the layers of a raft under
    /// its contact layer, as there.
    pub islands: Vec<Vec<ExPolygon>>,
}

/// The support for every layer of a part. `slices` are the part's layers
/// from the bed up, the first `first_layer_height` mm thick and the rest
/// `layer_height`; the result has a layer's support lines at the same index.
///
/// `centre` is the middle of the part as seen from above. The grid that
/// supports are squared off to, and their lines, are laid out from there,
/// as the reference lays them out from the middle of each object, so a
/// part's supports do not change with where it sits on the bed.
pub fn generate(
    slices: &[&[ExPolygon]],
    centre: Point2,
    first_layer_height: f64,
    layer_height: f64,
    settings: &SupportSettings,
) -> Result<Vec<Vec<ExtrusionPath>>, SupportError> {
    generate_with(
        slices,
        centre,
        first_layer_height,
        layer_height,
        settings,
        &Annotations::default(),
        None,
        None,
    )
    .map(|supports| supports.lines)
}

/// Where supports are asked for and kept off, layer by layer, whatever
/// the overhangs: the support enforcers and blockers cut at each layer,
/// with what is painted to have supports or keep them off projected onto
/// it (PrintObject.cpp `slice_support_enforcers`,
/// `slice_support_blockers`, `project_and_append_custom_facets`). A list
/// shorter than the layers has nothing on the rest.
#[derive(Clone, Debug, Default)]
pub struct Annotations {
    pub enforcers: Vec<Vec<ExPolygon>>,
    pub blockers: Vec<Vec<ExPolygon>>,
    /// Of the blockers, the volumes alone, without what is painted: what
    /// tree branches may not pass through (TreeModelVolumes.cpp
    /// `m_anti_overhang`, `slice_support_blockers()` alone).
    pub blocking_volumes: Vec<Vec<ExPolygon>>,
    /// What carries itself over a gap and is to have no support under it
    /// that is not asked for by an enforcer (`bridge_no_support`,
    /// `max_bridge_length`).
    pub bridges: Vec<Vec<ExPolygon>>,
    /// The parts whose dense layers have settings of their own, first those
    /// that go by the object's; none where all do.
    pub groups: Vec<PartGroup>,
}

impl Annotations {
    /// What is asked for on layer `index`, and what is kept off it.
    pub(crate) fn enforcer(&self, index: usize) -> &[ExPolygon] {
        self.enforcers.get(index).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn blocker(&self, index: usize) -> &[ExPolygon] {
        self.blockers.get(index).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn blocking_volume(&self, index: usize) -> &[ExPolygon] {
        self.blocking_volumes.get(index).map_or(&[], Vec::as_slice)
    }

    /// What of layer `index` carries itself, a hair wider, so that nothing
    /// is left along its edge (`ApplySafetyOffset`).
    pub(crate) fn bridged(&self, index: usize) -> Result<Vec<ExPolygon>, SupportError> {
        match self.bridges.get(index) {
            Some(bridges) if !bridges.is_empty() => {
                Ok(edge_clip::offset(bridges, 10, Join::MITER)?)
            }
            _ => Ok(Vec::new()),
        }
    }

    fn is_empty(&self) -> bool {
        (self.enforcers.iter())
            .chain(&self.blockers)
            .chain(&self.bridges)
            .chain(&self.blocking_volumes)
            .all(Vec::is_empty)
            && self.groups.len() < 2
    }
}

/// The filament of a line that any will do for, whatever its object asks
/// for, until [`generate_with`] has given the others the object's.
const ANY: u32 = u32::MAX;

/// The filament of a woven stripe of the body's ([`Interlock`]) where none
/// is chosen for it: one the part is printed in, other than the dense
/// layers'.
pub const WOVEN: u32 = u32::MAX - 1;

/// Marks the filament of a line that goes by its nozzle where none is
/// chosen for it ([`made_for`]): one planned for it, or the one it leans on.
const PLANNED: u32 = 1 << 29;
const LEANS: u32 = 1 << 30;
/// And, on nozzles of two sizes, a body stripe of a woven layer.
const STRIPE: u32 = 1 << 28;

/// The filament a line of `part` is made for where, on nozzles of two
/// sizes, none is chosen for it, and whether that one has to lay it: it
/// has where a slab or a dense layer was planned for its nozzle. Else any
/// other on its layer whose nozzle lays it does as well (SupportMergePlan.cpp
/// `apply_support_merge_result` names a filament for what it planned only).
pub fn made_for(part: u32) -> Option<(u32, bool)> {
    if part >= 2 * LEANS {
        return None;
    }
    let own = part & !(LEANS | PLANNED | STRIPE);
    (own != part).then_some((own, part & PLANNED != 0))
}

/// Whether a line of `part` is one of the body's stripes in a woven layer
/// that no filament is chosen for.
pub fn is_stripe(part: u32) -> bool {
    part == WOVEN || (part < 2 * LEANS && part & STRIPE != 0)
}

/// No annotations, for a [`Job`] made without any.
#[cfg(test)]
pub(crate) static NO_ANNOTATIONS: Annotations = Annotations {
    enforcers: Vec::new(),
    blockers: Vec::new(),
    blocking_volumes: Vec::new(),
    bridges: Vec::new(),
    groups: Vec::new(),
};

/// [`generate`], with support enforcers and blockers and parts that have
/// settings of their own, and with the raft the part stands on: the result
/// then has the lines of the raft's layers and of those in the gap over it
/// ([`Raft::count`]) before those of the part's own, all of which are
/// `layer_height` thick.
///
/// Each line's [`ExtrusionPath::part`] is the filament it is asked to be
/// laid in, from 1, and 0 where any will do. With `nozzles` it is settled
/// for every line, and some layers of the supports are laid as one
/// (`nozzles.rs`).
#[allow(clippy::too_many_arguments)]
pub fn generate_with(
    slices: &[&[ExPolygon]],
    centre: Point2,
    first_layer_height: f64,
    layer_height: f64,
    settings: &SupportSettings,
    annotations: &Annotations,
    raft: Option<&Raft>,
    nozzles: Option<&Nozzles>,
) -> Result<Supports, SupportError> {
    // Areas are made for the lines of the filament chosen for them.
    let widened = nozzles.and_then(|nozzles| nozzles.widened(settings));
    let settings = widened.as_ref().unwrap_or(settings);
    let supported = settings.enabled && slices.len() >= 2;
    let under = raft.map_or(0, Raft::count);
    if !supported && raft.is_none() || slices.is_empty() {
        return Ok(Supports {
            lines: vec![Vec::new(); under + slices.len()],
            islands: vec![Vec::new(); under + slices.len()],
        });
    }
    let moved = |polygon: &Polygon| Polygon {
        points: polygon
            .points
            .iter()
            .map(|p| Point2 {
                x: p.x - centre.x,
                y: p.y - centre.y,
            })
            .collect(),
    };
    // Layers under a part on a raft have nothing of it on them.
    let local: Vec<Vec<ExPolygon>> = std::iter::repeat_n(&[][..], under)
        .chain(slices.iter().copied())
        .map(|layer| {
            layer
                .iter()
                .map(|region| ExPolygon {
                    contour: moved(&region.contour),
                    holes: region.holes.iter().map(moved).collect(),
                })
                .collect()
        })
        .collect();
    let local: Vec<&[ExPolygon]> = local.iter().map(Vec::as_slice).collect();
    let shift = |layers: &Vec<Vec<ExPolygon>>| -> Vec<Vec<ExPolygon>> {
        if layers.is_empty() {
            return Vec::new();
        }
        let none = Vec::new();
        std::iter::repeat_n(&none, under)
            .chain(layers)
            .map(|layer| {
                layer
                    .iter()
                    .map(|region| ExPolygon {
                        contour: moved(&region.contour),
                        holes: region.holes.iter().map(moved).collect(),
                    })
                    .collect()
            })
            .collect()
    };
    let annotations = if annotations.is_empty() {
        Annotations::default()
    } else {
        Annotations {
            enforcers: shift(&annotations.enforcers),
            blockers: shift(&annotations.blockers),
            blocking_volumes: shift(&annotations.blocking_volumes),
            bridges: shift(&annotations.bridges),
            groups: (annotations.groups.iter())
                .map(|group| PartGroup {
                    settings: group.settings.clone(),
                    mask: shift(&group.mask),
                })
                .collect(),
        }
    };
    let bed = (settings.bed.len() >= 3).then(|| ExPolygon {
        contour: moved(&Polygon {
            points: settings
                .bed
                .iter()
                .map(|(x, y)| Point2::from_mm(*x, *y))
                .collect(),
        }),
        holes: Vec::new(),
    });
    let moved_nozzles = nozzles.map(|nozzles| Nozzles {
        slabs: (nozzles.slabs.iter())
            .map(|layer| {
                (layer.iter())
                    .map(|area| ExPolygon {
                        contour: moved(&area.contour),
                        holes: area.holes.iter().map(moved).collect(),
                    })
                    .collect()
            })
            .collect(),
        ..nozzles.clone()
    });
    let mut supports = about_origin(
        &local,
        first_layer_height,
        layer_height,
        settings,
        bed,
        &annotations,
        raft,
        moved_nozzles.as_ref(),
    )?;
    for path in supports.lines.iter_mut().flatten() {
        if path.part == 0 {
            path.part = match path.role {
                Role::SupportInterface | Role::SupportIroning => settings.interface_filament,
                _ => settings.filament,
            } as u32;
        } else if path.part == ANY {
            path.part = 0;
        }
        // A stripe of the body's in whichever filament is in use: not in the
        // dense layers', which may be all its layer has.
        if path.part == WOVEN && settings.filament != 0 {
            path.part = settings.filament as u32;
        }
    }
    let lines = (supports.lines.iter_mut().flatten()).flat_map(|path| &mut path.points);
    let islands = (supports.islands.iter_mut().flatten())
        .flat_map(|island| std::iter::once(&mut island.contour).chain(&mut island.holes))
        .flat_map(|ring| &mut ring.points);
    for point in lines.chain(islands) {
        point.x += centre.x;
        point.y += centre.y;
    }
    Ok(supports)
}

/// A part to be supported, its middle at the origin, and how.
pub(crate) struct Job<'a> {
    /// The part's layers from the bed up, after an empty one for each layer
    /// under it where it stands on a raft.
    pub slices: &'a [&'a [ExPolygon]],
    pub first_layer_height: f64,
    pub layer_height: f64,
    pub settings: &'a SupportSettings,
    /// Layers of air left above a support and below one that stands on
    /// the part: `top_z_distance` and `bottom_z_distance` in whole layers.
    pub gap_above: usize,
    pub gap_below: usize,
    /// The bed's outline, the part's middle at the origin, when known.
    pub bed: Option<ExPolygon>,
    /// Where supports are asked for and kept off.
    pub annotations: &'a Annotations,
    pub raft: Option<&'a Raft>,
    /// Who lays what, on a plate printed from nozzles of two sizes.
    pub nozzles: Option<&'a Nozzles>,
}

impl Job<'_> {
    pub fn height_of(&self, index: usize) -> f64 {
        if let Some(raft) = self.raft {
            raft.heights().nth(index).unwrap_or(self.layer_height)
        } else if index == 0 {
            self.first_layer_height
        } else {
            self.layer_height
        }
    }

    /// How far apart the lines of a body are, laid with `flow`: by a layer
    /// as thick as the part's whatever that one is, so that they lie over
    /// one another (SupportCommon.cpp `generate_support_toolpaths`).
    pub(crate) fn open(&self, flow: &Flow) -> Result<f64, SupportError> {
        Ok(self.nominal(flow)?.spacing + self.settings.base_spacing)
    }

    /// `flow` in a layer as thick as the part's.
    fn nominal(&self, flow: &Flow) -> Result<Flow, SupportError> {
        Ok(Flow::new(
            flow.width,
            self.layer_height,
            flow.nozzle_diameter,
        )?)
    }

    /// The index of the part's own first layer.
    pub fn ground(&self) -> usize {
        self.raft.map_or(0, Raft::count)
    }

    /// Whether a layer is one of the first of the part, on which all that
    /// hangs over is held up (`enforce_support_layers`).
    pub fn enforced(&self, index: usize) -> bool {
        (index.checked_sub(self.ground())).is_some_and(|own| own < self.settings.enforced_layers)
    }

    /// How many layers the raft has, those in the gap over it left out.
    pub fn raft_layers(&self) -> usize {
        self.raft.map_or(0, |raft| raft.layers.len())
    }

    /// Where no support may be on a layer: within the set distance of the
    /// part on that layer, and within a little of the part on the layers
    /// inside the gaps above and below. The second is also what leaves the
    /// gap under a support that rests on the part.
    pub fn keep_off(&self, index: usize) -> Result<Vec<ExPolygon>, SupportError> {
        let mut near_part = edge_clip::offset(
            self.slices[index],
            scaled(self.settings.gap_beside()),
            Join::MITER,
        )?;
        let last = (index + self.gap_above).min(self.slices.len() - 1);
        for near in (index.saturating_sub(self.gap_below)..=last).filter(|near| *near != index) {
            near_part.extend(edge_clip::offset(
                self.slices[near],
                scaled(NEIGHBOUR_GAP),
                Join::MITER,
            )?);
        }
        Ok(edge_clip::union_ex(&near_part)?)
    }
}

/// [`generate`] for a part whose middle is at the origin.
#[allow(clippy::too_many_arguments)]
fn about_origin(
    slices: &[&[ExPolygon]],
    first_layer_height: f64,
    layer_height: f64,
    settings: &SupportSettings,
    bed: Option<ExPolygon>,
    annotations: &Annotations,
    raft: Option<&Raft>,
    nozzles: Option<&Nozzles>,
) -> Result<Supports, SupportError> {
    let groups = &annotations.groups;
    let whole = groups::shared(settings, groups);
    let settings = &whole;
    // A support's top sits a whole number of layers under what it holds
    // up, leaving `top_z_distance` of air: an overhang on layer L is met by
    // a contact on layer L - 1 - gap.
    let layers_in = |distance: f64| (distance / layer_height + 1e-4).round().max(0.0) as usize;
    let job = Job {
        slices,
        first_layer_height,
        layer_height,
        settings,
        gap_above: layers_in(settings.top_z_distance),
        gap_below: layers_in(settings.bottom_z_distance),
        bed,
        annotations,
        raft,
        nozzles,
    };
    let (mut lines, mut reaching) = if !settings.enabled || slices.len() < job.ground() + 2 {
        (vec![Vec::new(); slices.len()], Reaching::default())
    } else {
        let claims = if groups.len() < 2 {
            Claims::whole(settings)
        } else {
            Claims::new(groups, layer_height, job.raft_layers())?
        };
        match settings.style {
            Style::Normal => normal(&job, overhangs(&job)?, &claims)?,
            Style::Tree => tree::build(&job, &claims)?,
            Style::OlderTree(style) => tree::older::build(&job, &claims, style)?,
        }
    };
    let mut islands = std::mem::take(&mut reaching.islands);
    islands.resize(slices.len(), Vec::new());
    if let Some(raft) = raft {
        let (laid, contact) = raft::lay(
            raft,
            slices[job.ground()],
            &reaching,
            &islands[raft.layers.len().min(slices.len() - 1)],
            layer_height,
            settings,
            nozzles,
        )?;
        islands[laid.len() - 1] = contact;
        for (layer, paths) in lines.iter_mut().zip(laid) {
            *layer = paths;
        }
    }
    Ok(Supports { lines, islands })
}

/// What every layer of the part needs holding up.
fn overhangs(job: &Job<'_>) -> Result<Vec<Vec<ExPolygon>>, SupportError> {
    let (slices, settings) = (job.slices, job.settings);
    let count = slices.len();
    let ground = job.ground();
    let wall_width = settings.wall_width(job.layer_height)?;

    let detect = |index: usize, covered: Option<&[ExPolygon]>| {
        // With "(manual)" supports, only what is enforced.
        let enforced = job.enforced(index);
        if index <= ground || !(settings.auto || enforced) {
            return Ok(Vec::new());
        }
        overhang(
            slices[index],
            slices[index - 1],
            job.height_of(index - 1),
            covered,
            settings,
            wall_width,
            enforced,
        )
    };
    let mut overhangs: Vec<Vec<ExPolygon>> = (0..count)
        .into_par_iter()
        .map(|index| detect(index, None))
        .collect::<Result<_, SupportError>>()?;
    // Where the part starts in mid-air it is held up step by step.
    let tails = if settings.auto {
        tails::find(job, wall_width)?
    } else {
        tails::Tails::none(count)
    };
    // With supports on the build plate only, nothing is held up that has
    // any of the part beneath it. What lies beneath a layer is everything
    // under it put together, which is only worth working out for the
    // layers that have an overhang at all.
    // Enforcers are held to it as well (SupportMaterial.cpp
    // `detect_overhangs`, EdgeSlicer #1478).
    let covers_for = |index: usize| {
        index > ground
            && !(job.annotations.enforcer(index).is_empty() && tails.hanging[index].is_empty())
    };
    let highest = (0..count).rfind(|&index| !overhangs[index].is_empty() || covers_for(index));
    let mut covers: Vec<Vec<ExPolygon>> = Vec::new();
    if let (true, Some(highest)) = (settings.on_build_plate_only, highest) {
        covers.resize(count, Vec::new());
        let mut beneath: Vec<ExPolygon> = Vec::new();
        for index in 1..=highest {
            beneath.extend(edge_clip::offset(
                slices[index - 1],
                scaled(0.01),
                Join::MITER,
            )?);
            let hangs = !overhangs[index].is_empty();
            if hangs || covers_for(index) {
                beneath = edge_clip::union_ex(&beneath)?;
            }
            if hangs {
                overhangs[index] = detect(index, Some(&beneath))?;
            }
            if covers_for(index) {
                covers[index].clone_from(&beneath);
            }
        }
    }
    for (index, hanging) in tails.hanging.iter().enumerate() {
        if hanging.is_empty() {
            continue;
        }
        let all = &mut overhangs[index];
        match covers.get(index) {
            Some(beneath) => all.extend(edge_clip::difference(hanging, beneath)?),
            None => all.extend(hanging.iter().cloned()),
        }
        *all = edge_clip::union_ex(all)?;
    }
    for (index, overhang) in overhangs.iter_mut().enumerate() {
        let bridged = job.annotations.bridged(index)?;
        if !overhang.is_empty() && !bridged.is_empty() {
            *overhang = edge_clip::difference(overhang, &bridged)?;
        }
    }
    if settings.remove_small_overhang {
        drop_small(&mut overhangs, slices, &tails.slices, wall_width)?;
    }
    // Blockers take away what they cover; enforcers hold up whatever of
    // the layer within them the layer below does not, as if at 90 degrees
    // (SupportMaterial.cpp `detect_overhangs`: "Apply the support
    // blockers", "Enforce supports").
    let annotations = job.annotations;
    overhangs.par_iter_mut().enumerate().try_for_each(
        |(index, overhang)| -> Result<(), SupportError> {
            // Grown a little: painted blockers come as thin strips
            // (SupportMaterial.cpp `SupportAnnotations`: "Expand the
            // blocker a bit", by 1000 times SCALED_EPSILON).
            let blocker = annotations.blocker(index);
            let blocker = if blocker.is_empty() || overhang.is_empty() {
                Vec::new()
            } else {
                edge_clip::offset(&edge_clip::union_ex(blocker)?, 100_000, Join::MITER)?
            };
            if !blocker.is_empty() {
                *overhang = edge_clip::difference(overhang, &blocker)?;
            }
            // Bridges and blockers leave strips some hundredths of a mm wide
            // along their edges: with nothing wider on the layer there is
            // nothing to hold up (`normal_support_overhang_too_thin`).
            let cut = !blocker.is_empty() || !annotations.bridged(index)?.is_empty();
            if cut
                && !overhang.is_empty()
                && edge_clip::offset(overhang, -scaled(0.1 * wall_width), Join::MITER)?.is_empty()
            {
                overhang.clear();
            }
            let enforcer = annotations.enforcer(index);
            if index > ground && !enforcer.is_empty() {
                let lower =
                    edge_clip::offset(slices[index - 1], scaled(0.05 * wall_width), Join::Square)?;
                let mut enforced = edge_clip::difference(
                    &edge_clip::intersection(slices[index], enforcer)?,
                    &lower,
                )?;
                if let Some(beneath) = covers.get(index) {
                    enforced = edge_clip::difference(&enforced, beneath)?;
                }
                if !enforced.is_empty() {
                    overhang.extend(enforced);
                    *overhang = edge_clip::union_ex(overhang)?;
                }
            }
            Ok(())
        },
    )?;
    Ok(overhangs)
}

/// What normal supports come to on a layer.
#[derive(Default)]
struct Made {
    /// All of it.
    area: Vec<ExPolygon>,
    /// Dense layers under what is held up and over the part, by the parts
    /// whose settings they go by.
    interfaces: Vec<Vec<ExPolygon>>,
    footings: Vec<Vec<ExPolygon>>,
    base: Vec<ExPolygon>,
}

/// The layers with what a larger nozzle lays in one folded together, those
/// of a raft empty; none on a plate of one nozzle size. Not folded where
/// parts of the object have dense layers of their own, as in the reference.
/// `tops` and `dense` are what the contacts are dense in and what the dense
/// layers are made for, `reach` how far a contact goes past that.
fn folded(
    job: &Job<'_>,
    made: &[Made],
    claims: &Claims,
    tops: &[Vec<ExPolygon>],
    dense: &[Vec<ExPolygon>],
    reach: impl Fn(usize) -> Result<edge_geom::Coord, SupportError> + Sync,
) -> Result<Option<Vec<Level>>, SupportError> {
    let ([own], Some(_)) = (&claims.settings[..], job.nozzles) else {
        return Ok(None);
    };
    let spacing = job.stripe_spacing(own)?;
    let woven = (made.par_iter().enumerate())
        .map(|(index, made)| -> Result<bool, SupportError> {
            let (Some(_), Some(interface)) = (own.interlock, made.interfaces.first()) else {
                return Ok(false);
            };
            let keep = edge_clip::offset(
                &edge_clip::union_ex(&tops[index])?,
                reach(index)?,
                Join::MITER,
            )?;
            let woven = interlock::weave(
                &mut interface.clone(),
                &interlock::over(dense, index + 1, own),
                &keep,
                interlock::margin(own, spacing),
                own,
                spacing,
            )?;
            Ok(!woven.is_empty())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let piece = |areas: Option<&Vec<ExPolygon>>| Piece {
        areas: areas.cloned().unwrap_or_default(),
        down: 0,
    };
    // What lies on the bed is laid as it is, and nothing is folded with it.
    let mut levels: Vec<Level> = (made.iter().zip(woven).enumerate())
        .map(|(index, (made, woven))| Level {
            woven,
            feet: piece(made.footings.first()),
            dense: piece(made.interfaces.first().filter(|_| index > 0)),
            body: piece(Some(&made.base)),
            ..Level::default()
        })
        .collect();
    job.fold(&mut levels[job.ground()..], true)?;
    Ok(Some(levels))
}

/// Normal supports: columns squared off to a grid and filled with lines.
fn normal(
    job: &Job<'_>,
    overhangs: Vec<Vec<ExPolygon>>,
    claims: &Claims,
) -> Result<(Vec<Vec<ExtrusionPath>>, Reaching), SupportError> {
    let (slices, settings, layer_height) = (job.slices, job.settings, job.layer_height);
    let (gap_above, gap_below) = (job.gap_above, job.gap_below);
    let count = slices.len();
    let height_of = |index: usize| job.height_of(index);
    let flow = settings.flow(layer_height, false)?;
    let wall_width = settings.wall_width(layer_height)?;
    let outline = Outline::new(settings, &flow);
    let mut contacts: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    // By the parts whose settings they go by (`Claims`): where a contact is
    // dense, and what the dense layers under it are made for. On a grid
    // that is the same; a snug support's go by what is held up itself, so
    // that those of neighbouring layers join without a gap (SupportCommon.cpp
    // `generate_interface_layers`).
    let mut tops: Vec<Vec<Vec<ExPolygon>>> = vec![vec![Vec::new(); count]; claims.settings.len()];
    let mut dense = tops.clone();
    // What each contact holds up, as it is (the reference's snug
    // `overhang_polygons`), for the contact's loop.
    let mut held: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    let mut spread: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    for (layer, overhang) in overhangs.into_iter().enumerate() {
        // An overhang too near the bed for a support to fit under is left.
        // Over a raft one too near it is held up by its contact layer
        // (SupportMaterial.cpp `new_contact_layer`).
        let at = match (layer.checked_sub(1 + gap_above), job.raft_layers()) {
            (None, 0) => continue,
            (Some(at), 0) => at,
            (at, raft) => at.unwrap_or(0).max(raft - 1),
        };
        if claims.settings.iter().any(|own| own.interface_loops) {
            held[at].extend(overhang.iter().cloned());
        }
        // Where supports are spread (`support_expansion`), what goes past the
        // part's own edge has nothing to hold up: the dense top keeps to the
        // part and the spread body ends a layer under it (SupportMaterial.cpp
        // `detect_contacts`, `bottom_contact_layers_and_layer_support_areas`).
        let contact = if settings.expansion > 0.0 {
            if let Some(under) = at.checked_sub(1) {
                spread[under].extend(outline.even(&overhang)?);
            }
            outline.even(&edge_clip::intersection(&overhang, slices[layer])?)?
        } else {
            outline.even(&overhang)?
        };
        if layer > 0 {
            // All of it under a gap of nothing and in a snug support
            // (`reduce_interfaces`).
            let far = if settings.snug || settings.top_z_distance <= 0.0 {
                contact.clone()
            } else {
                let far = dense_under(&overhang, slices[layer - 1], wall_width)?;
                outline.even(&edge_clip::intersection(&far, &contact)?)?
            };
            for (own, (tops, dense)) in tops.iter_mut().zip(&mut dense).enumerate() {
                let top = claims.piece(&far, layer, own)?;
                if settings.snug {
                    dense[at].extend(claims.piece(&overhang, layer, own)?);
                } else {
                    dense[at].extend(top.iter().cloned());
                }
                tops[at].extend(top);
            }
        }
        contacts[at].extend(contact);
    }

    // Each contact stands on a column that goes down until it meets the
    // part, and no further: what is cut off stays cut off below.
    // In a snug support the top of a slope is narrower than a line, and is
    // held up with what comes under it.
    let stick = scaled(if settings.snug {
        SPLINTER
    } else {
        0.5 * flow.width
    });
    // Supports that stand on the bed alone go down only where no layer of
    // the part lies anywhere beneath (SupportMaterial.cpp
    // `buildplate_covered`, `project_support_to_grid`): cut at the top of a
    // slope, a column would else go on beside it, its foot on the slope.
    let mut beneath: Vec<Vec<ExPolygon>> = Vec::new();
    if settings.on_build_plate_only
        && let Some(highest) = contacts.iter().rposition(|contact| !contact.is_empty())
    {
        beneath.push(Vec::new());
        for index in 1..=highest {
            let mut all = edge_clip::offset(slices[index - 1], scaled(0.01), Join::MITER)?;
            all.extend(beneath[index - 1].iter().cloned());
            beneath.push(edge_clip::union_ex(&all)?);
        }
    }
    // A column begins at the contact's own layer. The reference lays its
    // body up to the bottom of the highest contact only
    // (`raft_and_intermediate_support_layers`), so where that one has no
    // dense part it ends a layer lower than `support_top_z_distance` asks.
    let mut columns: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    let mut above: Vec<ExPolygon> = Vec::new();
    for index in (0..count).rev() {
        above.extend(contacts[index].iter().cloned());
        above.append(&mut spread[index]);
        if above.is_empty() {
            continue;
        }
        // The layer itself is not among them, only kept off by the lines.
        let part = match beneath.get(index) {
            Some(beneath) => beneath.clone(),
            None => edge_clip::offset(slices[index], 1, Join::MITER)?,
        };
        let clear = edge_clip::difference(&edge_clip::union_ex(&above)?, &part)?;
        // Slivers left by the cut carry nothing.
        // Sharp corners must not come out of it longer than they were, or
        // the column would creep over its grid.
        let clear =
            edge_clip::intersection(&edge_clip::opening(&clear, stick, Join::MITER)?, &clear)?;
        // Evened out again, but never into a place the column did not
        // already reach: a square the part cuts in two keeps only the side
        // the column is on, and the bore of a narrow tube a snug support
        // goes round stays empty, where the reference fills it.
        let squared = edge_clip::difference(&outline.even(&clear)?, &part)?;
        above = touching(squared, &clear)?;
        columns[index] = above.clone();
    }

    // Where a column comes to rest on a top surface of the part, a line's
    // width wider: the part there is one layer and the gap below the
    // column's foot. A step too narrow for a top surface is none
    // (`detect_bottom_contacts`, PrintObject.cpp `detect_surfaces_type`).
    let mut feet: Vec<Vec<Vec<ExPolygon>>> = vec![vec![Vec::new(); count]; claims.settings.len()];
    if settings.interface_bottom_layers > 0 {
        for index in (1 + gap_below)..count {
            if columns[index].is_empty() {
                continue;
            }
            let under = index - 1 - gap_below;
            let top = edge_clip::difference(slices[under], slices[under + 1])?;
            let top = edge_clip::opening(&top, scaled(0.1 * wall_width), Join::MITER)?;
            let landing = edge_clip::intersection(&columns[under + 1], &top)?;
            let mut landing = edge_clip::offset(&landing, flow.scaled_width(), Join::Square)?;
            // The foot counts as filling the gap under it, so it keeps the
            // whole distance from what of the part goes on through that gap
            // (`trim_support_layers_by_object`, a contact's `bottom_z`).
            for beside in &slices[under + 1..index] {
                if !landing.is_empty() {
                    let beside =
                        edge_clip::offset(beside, scaled(settings.gap_beside()), Join::MITER)?;
                    landing = edge_clip::difference(&landing, &beside)?;
                }
            }
            for (own, feet) in feet.iter_mut().enumerate() {
                feet[index] = claims.piece(&landing, under, own)?;
            }
        }
    }

    // What of it lies in the raft is drawn with the raft.
    let in_raft = job.raft_layers();
    let mut reaching = match in_raft.checked_sub(1) {
        None => Reaching::default(),
        Some(last) => Reaching {
            contacts: contacts[last].clone(),
            dense: (dense.iter())
                .flat_map(|dense| dense[last..].iter().take(settings.interface_top_layers))
                .flatten()
                .cloned()
                .collect(),
            beside: Vec::new(),
            bodies: columns[..in_raft].to_vec(),
            trees: false,
            islands: Vec::new(),
        },
    };

    // A snug support's dense layers beside its topmost and its lowest,
    // closed up, a line wider and rounded, as a tree's are
    // (`generate_interface_layers`, `regularize`).
    let line = settings.flow(layer_height, false)?.scaled_spacing();
    let rounded = |areas: Vec<ExPolygon>, open: f64| -> Result<Vec<ExPolygon>, SupportError> {
        if !settings.snug {
            return Ok(areas);
        }
        let (closed, smoothing) = tree::closed_up(&areas, line, line + scaled(open.max(0.0)))?;
        outline::fill_notches(&closed, smoothing)
    };
    // What of each layer is dense, by the parts whose settings it goes by,
    // and what is body. The body on the bed is spread out as it is laid.
    let made: Vec<Made> = (0..count)
        .into_par_iter()
        .map(|index| -> Result<Made, SupportError> {
            if index < in_raft || columns[index].is_empty() {
                return Ok(Made::default());
            }
            let keep_off = job.keep_off(index)?;
            // On the bed columns are as wide as above it, however thick and
            // wide the first layer's own lines are (SupportMaterial.cpp takes
            // `support_material_flow` for every layer).
            let first = index == 0;
            let height = if first {
                layer_height
            } else {
                height_of(index)
            };
            let flow = settings.flow(height, false)?;
            let reach = outline.reach(&flow);
            let area = edge_clip::difference(
                &edge_clip::offset(&columns[index], reach, Join::MITER)?,
                &keep_off,
            )?;
            // The contact and the layers just under it are dense, so the
            // part has something even to rest on; the rest is sparse.
            let near_top = (dense.iter().zip(&tops).zip(&claims.settings))
                .map(|((dense, tops), own)| {
                    let top = (index + own.interface_top_layers).min(count);
                    if top == index {
                        return Ok(Vec::new());
                    }
                    // A snug support's own contact is widened like those
                    // above it where the column goes on up beside it.
                    let from = if settings.snug { index } else { index + 1 };
                    let under: Vec<_> = dense[from..top].iter().flatten().cloned().collect();
                    let mut near = rounded(under, own.top_gap())?;
                    near.extend(tops[index].iter().cloned());
                    Ok(near)
                })
                .collect::<Result<Vec<Vec<ExPolygon>>, SupportError>>()?;
            let mut interfaces: Vec<Vec<ExPolygon>> = Vec::with_capacity(near_top.len());
            for (own, near) in near_top.iter().enumerate() {
                if near.is_empty() {
                    interfaces.push(Vec::new());
                    continue;
                }
                let mut interface = edge_clip::intersection(
                    &area,
                    &edge_clip::offset(&edge_clip::union_ex(near)?, reach, Join::MITER)?,
                )?;
                // Up to where another part's begin.
                let others: Vec<ExPolygon> = (near_top.iter().enumerate())
                    .filter(|(other, _)| *other != own)
                    .flat_map(|(_, near)| near)
                    .chain(interfaces.iter().flatten())
                    .cloned()
                    .collect();
                if !others.is_empty() {
                    interface = edge_clip::difference(&interface, &edge_clip::union_ex(&others)?)?;
                }
                interfaces.push(interface);
            }
            if first {
                return Ok(Made {
                    area,
                    interfaces,
                    ..Made::default()
                });
            }
            // The first layers of a support standing on the part are dense
            // too, so it comes away from the surface under it cleanly.
            let mut footings: Vec<Vec<ExPolygon>> = Vec::with_capacity(feet.len());
            for (own, feet) in claims.settings.iter().zip(&feet) {
                let near = match own.interface_bottom_layers {
                    0 => Vec::new(),
                    bottom => {
                        let lowest = index.saturating_sub(bottom - 1);
                        let over = feet[lowest..index].iter().flatten().cloned().collect();
                        let mut near = rounded(over, own.bottom_interface_spacing)?;
                        near.extend(feet[index].iter().cloned());
                        near
                    }
                };
                if near.is_empty() {
                    footings.push(Vec::new());
                    continue;
                }
                let mut foot = edge_clip::intersection(&area, &edge_clip::union_ex(&near)?)?;
                for taken in interfaces.iter().chain(&footings) {
                    foot = edge_clip::difference(&foot, taken)?;
                }
                footings.push(foot);
            }
            let mut base = area.clone();
            for dense in interfaces.iter().chain(&footings) {
                base = edge_clip::difference(&base, dense)?;
            }
            Ok(Made {
                area,
                interfaces,
                footings,
                base,
            })
        })
        .collect::<Result<_, _>>()?;
    let levels = folded(job, &made, claims, &tops[0], &dense[0], |index| {
        Ok(outline.reach(&settings.flow(height_of(index), false)?))
    })?;
    let turns = dense::turns(&claims.settings, job.raft, count, |index| {
        let own = &made[index];
        if own.area.is_empty() {
            return Ok(dense::Has::Nothing);
        }
        if own.footings.iter().any(|foot| !foot.is_empty()) {
            return Ok(dense::Has::Dense);
        }
        let near: Vec<ExPolygon> = own.interfaces.concat();
        if near.is_empty() {
            return Ok(dense::Has::Body);
        }
        let flow = settings.flow(height_of(index), false)?;
        let top = edge_clip::offset(
            &edge_clip::union_ex(&contacts[index])?,
            outline.reach(&flow),
            Join::MITER,
        )?;
        let rest = edge_clip::difference(&near, &top)?;
        let rest = edge_clip::opening(&rest, flow.scaled_width() / 2, Join::MITER)?;
        Ok(match rest.is_empty() {
            true => dense::Has::Contact,
            false => dense::Has::Dense,
        })
    })?;
    // What lies over a layer's tops is not ironed.
    let covers: Vec<Vec<ExPolygon>> = match claims.settings.iter().any(|own| own.ironing.is_some())
    {
        true => made.iter().map(|made| made.area.clone()).collect(),
        false => Vec::new(),
    };
    let under = bodies_under(count, |index| match &levels {
        Some(levels) => {
            !levels[index].body.areas.is_empty() || !levels[index].slab.areas.is_empty()
        }
        None => !made[index].base.is_empty(),
    });
    // How far up what a slab took from a layer can be.
    let loops_reach = (levels.iter().flatten().map(|level| level.dense.down)).max();
    let loops_reach = loops_reach.unwrap_or(0);
    let (lines, islands): (Vec<_>, Vec<_>) = (made.into_par_iter().enumerate())
        .map(|(index, made)| -> Result<_, SupportError> {
            let Made {
                mut area,
                mut interfaces,
                mut footings,
                mut base,
            } = made;
            if area.is_empty() {
                return Ok((Vec::new(), Vec::new()));
            }
            let mut paths = Vec::new();
            if index == 0 {
                // On the bed a support's body spreads out for a firmer
                // footing, keeping its own small distance from the part, but
                // not over what is dense there (SupportCommon.cpp
                // `generate_raft_base`, without a raft).
                let line = job.line(Kind::Body, index, 0, None, None)?;
                let flow = line.flow;
                let trimming =
                    edge_clip::offset(slices[0], scaled(settings.first_layer_gap), Join::Square)?;
                let spread = scaled(settings.first_layer_expansion).max(0);
                let dense = edge_clip::union_ex(&interfaces.concat())?;
                // A contact on the bed is let be likewise where it is body,
                // no dense layers being asked for.
                let reach = outline.reach(&settings.flow(layer_height, false)?);
                let bare: Vec<ExPolygon> = (claims.settings.iter().zip(&tops))
                    .filter(|(own, _)| own.interface_top_layers == 0)
                    .flat_map(|(_, tops)| tops[0].iter().cloned())
                    .collect();
                let bare = edge_clip::intersection(
                    &area,
                    &edge_clip::offset(&edge_clip::union_ex(&bare)?, reach, Join::MITER)?,
                )?;
                let bare = edge_clip::difference(&bare, &dense)?;
                let still = [dense.as_slice(), &bare].concat();
                let body = edge_clip::difference(&area, &still)?;
                let body = raft::spread_out(body, spread, &flow, &trimming)?;
                let body = edge_clip::difference(&body, &still)?;
                let body = edge_clip::union_ex(&[body, bare].concat())?;
                let spacing = flow.spacing / settings.first_layer_density.clamp(0.1, 1.0);
                raft::sheathed(
                    &body,
                    spacing,
                    settings.angle + 90.0,
                    &flow,
                    Laid::Swept,
                    &mut paths,
                )?;
                line.ask(&mut paths);
                if dense.is_empty() {
                    return Ok((paths, body));
                }
                area = edge_clip::union_ex(&[body, dense].concat())?;
            }
            let nominal = settings.flow(height_of(index), false)?;
            let reach = outline.reach(&nominal);
            let level = (levels.as_ref().filter(|_| index > 0)).map(|levels| &levels[index]);
            let mut down = 0;
            if let Some(level) = level {
                interfaces[0].clone_from(&level.dense.areas);
                footings[0].clone_from(&level.feet.areas);
                base.clone_from(&level.body.areas);
                down = level.dense.down;
                area = level.covered()?;
            }
            // What of the contacts is laid in one here, and what further up.
            let low = index - down;
            let further = (levels.iter().flatten().enumerate().skip(index + 1))
                .take(loops_reach)
                .filter(|(over, level)| over - level.dense.down <= index)
                .flat_map(|(_, level)| level.dense.areas.iter().cloned())
                .collect::<Vec<ExPolygon>>();
            let gathered = |of: &[Vec<ExPolygon>]| of[low..=index].concat();
            // The top contact edged with a loop where it faces the
            // overhang (SupportCommon.cpp `LoopInterfaceProcessor`, with
            // dense tops only, as there), its fill kept off the loop.
            let mut ironed = Vec::new();
            for (at, own) in claims.settings.iter().enumerate() {
                let edged =
                    own.interface_loops && !held[low..=index].iter().all(|held| held.is_empty());
                if !(edged || own.ironing.is_some())
                    || own.interface_top_layers == 0
                    || contacts[low..=index].iter().all(Vec::is_empty)
                {
                    continue;
                }
                let line = job.line(Kind::Dense, index, down, level, Some(own))?;
                let contact = edge_clip::intersection(
                    &area,
                    &edge_clip::offset(
                        &edge_clip::union_ex(&gathered(&contacts))?,
                        reach,
                        Join::MITER,
                    )?,
                )?;
                let mut contact = claims.piece(&contact, index + 1 + gap_above, at)?;
                if !further.is_empty() {
                    let laid = edge_clip::offset(&further, reach, Join::MITER)?;
                    contact = edge_clip::difference(&contact, &laid)?;
                }
                let from = ironed.len();
                let above = covers.get(index + 1).map_or(&[][..], Vec::as_slice);
                dense::iron(&contact, above, own, turns[index], &nominal, &mut ironed)?;
                own.asks_for(&mut ironed[from..]);
                line.ask(&mut ironed[from..]);
                if !edged {
                    continue;
                }
                // The loop goes round what of the contact is dense: nearer
                // the walls it is body, and has none (SupportCommon.cpp
                // `LoopInterfaceProcessor::generate`, the contact layer's
                // `polygons`).
                let contact = edge_clip::intersection(
                    &contact,
                    &edge_clip::offset(
                        &edge_clip::union_ex(&gathered(&tops[at]))?,
                        reach,
                        Join::MITER,
                    )?,
                )?;
                let (mut loops, covered) =
                    loops::contact_loops(&contact, &gathered(&held), &line.flow)?;
                if !loops.is_empty() {
                    interfaces[at] = edge_clip::difference(&interfaces[at], &covered)?;
                    own.asks_for(&mut loops);
                    line.ask(&mut loops);
                    paths.extend(loops);
                }
            }
            for (foot, own) in footings.iter().zip(&claims.settings) {
                if foot.is_empty() {
                    continue;
                }
                let from = paths.len();
                let line = job.line(Kind::Dense, index, 0, level, Some(own))?;
                let gap = own.bottom_interface_spacing;
                dense::lay(foot, own, gap, turns[index], &line.flow, &mut paths)?;
                own.asks_for(&mut paths[from..]);
                line.ask(&mut paths[from..]);
            }
            // `tree_support_wall_count` is the walls of normal supports'
            // bodies too, one for any count (`with_sheath`).
            let slab = level.map(|level| &level.slab);
            let bodies = std::iter::once((&base, 0))
                .chain(slab.map(|slab| (&slab.areas, slab.down)))
                .filter(|(areas, _)| !areas.is_empty());
            for (areas, down) in bodies {
                let from = paths.len();
                let line = job.line(Kind::Body, index, down, level, None)?;
                let (flow, angle) = (&line.flow, settings.body_angle(under[index]));
                let open = job.open(flow)?;
                if settings.tree_wall_count > 0 {
                    // Within walls the reference lays them as any straight
                    // fill (SupportParameters.hpp, `base_fill_pattern`).
                    let laid = settings.body_laid(Laid::Swept);
                    raft::sheathed(areas, open, angle, flow, laid, &mut paths)?;
                } else {
                    let (role, laid) = (Role::Support, settings.body_laid(Laid::Grid));
                    fill(areas, open, angle, role, flow, laid, &mut paths)?;
                }
                line.ask(&mut paths[from..]);
            }
            for (((mut interface, own), dense), tops) in
                (interfaces.into_iter().zip(&claims.settings).zip(&dense)).zip(&tops)
            {
                // On slabs the layers that are woven are set beforehand.
                let woven = if own.interlock.is_some() && level.is_none_or(|level| level.woven) {
                    let stripe_line = job.stripe_spacing(own)?;
                    // The topmost of this layer itself is let be.
                    let keep =
                        edge_clip::offset(&edge_clip::union_ex(&tops[index])?, reach, Join::MITER)?;
                    interlock::weave(
                        &mut interface,
                        &interlock::over(dense, index + 1, own),
                        &keep,
                        interlock::margin(own, stripe_line),
                        own,
                        stripe_line,
                    )?
                } else {
                    interlock::Woven::default()
                };
                if !woven.is_empty() {
                    woven.lay(own, &job.stripes(index, own)?, &mut paths)?;
                }
                if interface.is_empty() {
                    continue;
                }
                let from = paths.len();
                let line = job.line(Kind::Dense, index, down, level, Some(own))?;
                let gap = own.top_gap();
                // On the bed they are apart as above it.
                let apart = match index {
                    0 => job.nominal(&line.flow)?,
                    _ => line.flow,
                };
                dense::lay(&interface, own, gap, turns[index], &apart, &mut paths)?;
                for path in &mut paths[from..] {
                    path.flow = line.flow;
                }
                own.asks_for(&mut paths[from..]);
                line.ask(&mut paths[from..]);
            }
            // After everything else of the layer, the loops too.
            paths.extend(ironed);
            Ok((paths, area))
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .unzip();
    reaching.islands = islands;
    Ok((lines, reaching))
}

/// How many layers with a body, as `has` tells, are under each of `count`.
fn bodies_under(count: usize, has: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut under = 0;
    (0..count)
        .map(|index| {
            let own = under;
            under += usize::from(has(index));
            own
        })
        .collect()
}

/// How a support's lines are laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Laid {
    /// Joined at their ends, on one grid for the whole plane: the first
    /// layer.
    Grid,
    /// As the reference's support pattern (`ipSupportBase`) lays them,
    /// `gap` mm apart from edge to edge: [`edge_infill::support_lines`].
    Base,
    /// As the reference's straight fill (`ipRectilinear`) lays them where
    /// it is not solid: on one grid, joined row by row with no limit.
    Swept,
    /// In honeycomb: [`edge_infill::support_cells`].
    Cells,
}

/// How far within a region its lines run and turn, in line spacings
/// (FillRectilinear.cpp `fill_surface_by_lines`).
const LINES_INSET: f64 = 0.05;
const TURNS_INSET: f64 = 0.5;
/// libslic3r's `SCALED_EPSILON`.
const SCALED_EPSILON: i64 = 100;

/// Lines `spacing` mm apart at `angle` degrees across each region, joined
/// into zigzags. A region too narrow for a line to cross still gets its
/// outline, so nothing above it is left standing on air.
///
/// Lines closer than one in 0.95 of their width are a solid layer
/// (SupportParameters.hpp: `ipRectilinear` over 0.95), where each region's
/// lines start at its own edge, so the edge of a dense layer is held up
/// wherever it happens to fall.
pub(crate) fn fill(
    regions: &[ExPolygon],
    spacing: f64,
    angle: f64,
    role: Role,
    flow: &Flow,
    laid: Laid,
    paths: &mut Vec<ExtrusionPath>,
) -> Result<(), SupportError> {
    if laid == Laid::Cells {
        for region in regions {
            let density = (flow.spacing / spacing).min(1.0);
            // The cells are `spacing` across whatever the layer is thick,
            // and so stand on those beneath them.
            let line = spacing * density;
            let cells = edge_infill::support_cells(region, line, density, angle.to_radians())?;
            paths.extend(cells.into_iter().map(|points| ExtrusionPath {
                points,
                role,
                flow: *flow,
                in_turn: false,
                part: 0,
            }));
        }
        return Ok(());
    }
    if laid == Laid::Base && flow.spacing / spacing <= 0.95 {
        let mut refused = Vec::new();
        for region in regions {
            // Supports are worked out with the part's middle at the
            // origin, which is where the reference lays its lines through.
            let Some(lines) = edge_infill::support_lines(
                region,
                flow.spacing,
                flow.spacing / spacing,
                angle.to_radians(),
                Some(Point2 { x: 0, y: 0 }),
            )?
            else {
                // The reference leaves such a region empty.
                refused.push(region.clone());
                continue;
            };
            paths.extend(lines.into_iter().map(|points| ExtrusionPath {
                points,
                role,
                flow: *flow,
                in_turn: false,
                part: 0,
            }));
        }
        if refused.is_empty() {
            return Ok(());
        }
        return fill(&refused, spacing, angle, role, flow, Laid::Grid, paths);
    }
    if laid != Laid::Grid {
        // Solid lines lie half a line beside the grid open ones lie on,
        // and a hair more.
        let first = if flow.spacing / spacing > 0.95 {
            (scaled(spacing) + SCALED_EPSILON) as f64 / 2.0
        } else {
            0.0
        };
        let inset = |by: f64| -scaled(by * flow.spacing);
        for region in regions {
            let region = std::slice::from_ref(region);
            let outer = edge_clip::offset(region, inset(LINES_INSET), Join::MITER)?;
            let inner = edge_clip::offset(region, inset(TURNS_INSET), Join::MITER)?;
            paths.extend(
                edge_infill::lines::paths_turned(
                    &outer,
                    &inner,
                    scaled(spacing) as f64,
                    first,
                    angle.to_radians(),
                    i64::MAX / 4,
                    edge_infill::lines::Order::Sweep,
                )
                .into_iter()
                .map(|points| ExtrusionPath {
                    points,
                    role,
                    flow: *flow,
                    in_turn: false,
                    part: 0,
                }),
            );
        }
        return Ok(());
    }
    let anchored = laid != Laid::Grid;
    // Lines stop half a line spacing short of the edge, as the reference's
    // do; areas reach that much past the grid, plus a hair, so a line on
    // the grid's own edge is kept.
    let half = flow.scaled_spacing() / 2;
    let (sin, cos) = angle.to_radians().sin_cos();
    for mut region in edge_clip::offset(regions, -half, Join::MITER)? {
        // Rows lie where this is a whole number of spacings; the region is
        // moved so that its edge is just short of one, and the lines are
        // moved back.
        let across = |p: &Point2| -unscaled(p.x) * sin + unscaled(p.y) * cos;
        let (dx, dy) = if anchored {
            let low = region
                .contour
                .points
                .iter()
                .map(across)
                .fold(f64::INFINITY, f64::min);
            let slide = (low / spacing).ceil() * spacing - low - 0.002;
            (scaled(-sin * slide), scaled(cos * slide))
        } else {
            (0, 0)
        };
        if (dx, dy) != (0, 0) {
            for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
                for point in &mut ring.points {
                    *point = Point2 {
                        x: point.x + dx,
                        y: point.y + dy,
                    };
                }
            }
        }
        let mut lines = edge_infill::lines::paths(
            &region,
            scaled(spacing),
            &[angle.to_radians()],
            half,
            scaled(3.0 * spacing),
        );
        for point in lines.iter_mut().flatten().chain(
            std::iter::once(&mut region.contour)
                .chain(&mut region.holes)
                .flat_map(|ring| &mut ring.points),
        ) {
            *point = Point2 {
                x: point.x - dx,
                y: point.y - dy,
            };
        }
        if lines.is_empty() {
            let mut points = region.contour.points;
            if points.len() >= 3 {
                points.push(points[0]);
                paths.push(ExtrusionPath {
                    points,
                    role,
                    flow: *flow,
                    in_turn: false,
                    part: 0,
                });
            }
            continue;
        }
        paths.extend(lines.into_iter().map(|points| ExtrusionPath {
            points,
            role,
            flow: *flow,
            in_turn: false,
            part: 0,
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
