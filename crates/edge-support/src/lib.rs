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

mod air;
mod along;
mod anchors;
mod beside;
mod dense;
mod fins;
mod grid;
mod groups;
mod hanging;
mod interlock;
mod loops;
mod need;
mod nozzles;
mod outline;
mod raft;
mod settings;
mod smooth;
mod stabilizers;
mod tails;
mod tree;

use std::sync::Arc;

use air::Air;
use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionPath, Flow, FlowError, Role};
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};
use grid::Squared;
use groups::Claims;
use nozzles::{Kind, Level, Piece};
use outline::Outline;
use raft::Reaching;
use rayon::prelude::*;

pub use anchors::AnchorSettings;
pub use beside::bake::{
    Bake, Baked, Baking, LEAST_GAP as BAKED_GAP, Unbaked, WEB_INTO as BAKED_WEB_INTO,
    WIDE as BAKED_WIDE,
};
pub use beside::{AnchorReport, Beside, Mark, Planned};
pub use dense::{InterfacePattern, SupportIroning};
pub use fins::brim::{BrimFinReport, BrimFinSettings};
pub use fins::walls::{WallReport, WallSettings};
pub use fins::{FinReport, FinSettings};
pub use groups::PartGroup;
pub use hanging::Hanging;
pub use interlock::Interlock;
pub use need::{Need, needed};
pub use nozzles::{Nozzle, Nozzles};
pub use raft::Raft;
pub use settings::{OlderTree, Pattern, Style, SupportSettings};
pub use stabilizers::ribs::LEAST_GAP as RIB_GAP;
pub use stabilizers::{Filled, StabilizerReport, StabilizerSettings};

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

/// How much wider [`joined`] makes areas (`ClipperSafetyOffset`).
const SAFETY: i64 = 10;

/// `areas` in one, a hair wider so that those that only touch are too
/// (ClipperUtils.hpp `union_safety_offset`).
fn joined(areas: &[ExPolygon]) -> Result<Vec<ExPolygon>, SupportError> {
    Ok(edge_clip::offset(areas, SAFETY, Join::MITER)?)
}

/// The areas as one, the hair closed that is left between those one was cut
/// off with [`joined`] from.
fn sealed(areas: &[ExPolygon]) -> Result<Vec<ExPolygon>, SupportError> {
    Ok(edge_clip::offset(&joined(areas)?, -SAFETY, Join::MITER)?)
}

/// What of `slice` is a top to the reference, `over` it and `under` it
/// being the layers next to it: not what hangs over nothing too, but for a
/// crack, less than three walls wide, that is no part of a larger bottom
/// (PrintObject.cpp `detect_surfaces_type`).
fn top_of(
    slice: &[ExPolygon],
    under: &[ExPolygon],
    over: &[ExPolygon],
    wall_width: f64,
) -> Result<Vec<ExPolygon>, SupportError> {
    let bare = |other: &[ExPolygon]| {
        let bare = edge_clip::difference(slice, other)?;
        edge_clip::opening(&bare, scaled(0.1 * wall_width), Join::MITER)
    };
    let small = scaled(1.5 * wall_width);
    let is_small = |area: &[ExPolygon]| -> Result<bool, SupportError> {
        Ok(edge_clip::offset(area, -small, Join::MITER)?.is_empty())
    };
    let top = bare(over)?;
    if top.is_empty() {
        return Ok(top);
    }
    let mut bottoms = bare(under)?;
    for crack in edge_clip::intersection(&top, &bottoms)? {
        let crack = std::slice::from_ref(&crack);
        if !is_small(crack)? {
            continue;
        }
        let mut within = false;
        for bottom in &bottoms {
            let bottom = std::slice::from_ref(bottom);
            within |= bottom[0].area_mm2() > crack[0].area_mm2() * 2.0
                && edge_clip::difference(crack, &joined(bottom)?)?.is_empty()
                && !is_small(&edge_clip::difference(bottom, crack)?)?;
        }
        if !within {
            let wider = edge_clip::offset(crack, small, Join::MITER)?;
            bottoms = edge_clip::difference(&bottoms, &wider)?;
        }
    }
    Ok(edge_clip::difference(&top, &bottoms)?)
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

/// How far a layer may reach past the one below, `lower_height` mm thick,
/// unsupported: by the threshold angle (the reference adds a degree), or,
/// with no angle set, by a share of the wall's width. Not at all on the
/// layers held up in any case (`normal_support_lower_layer_offset`).
fn unsupported(
    lower_height: f64,
    settings: &SupportSettings,
    wall_width: f64,
    enforced: bool,
) -> i64 {
    let reach = if enforced {
        0.0
    } else if settings.threshold_angle > 0.0 {
        let angle = (settings.threshold_angle + 1.0).min(89.0);
        lower_height / angle.to_radians().tan()
    } else {
        let overlap = settings.threshold_overlap.resolve(wall_width);
        wall_width - overlap.min(wall_width)
    };
    scaled(reach.max(0.0))
}

/// What of a layer hangs over the one below, past `reach`, and needs
/// holding up, after `normal_support_region_overhangs`.
fn overhang(
    current: &[ExPolygon],
    lower: &[ExPolygon],
    reach: i64,
    covered: Option<&[ExPolygon]>,
) -> Result<Vec<ExPolygon>, SupportError> {
    if current.is_empty() {
        return Ok(Vec::new());
    }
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
    Ok(edge_clip::difference(&grown, lower)?)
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
    part: &[ExPolygon],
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
    Ok(edge_clip::difference(&evened, part)?)
}

/// Drops overhangs too small to need support (`support_remove_small_overhang`):
/// groups of overhangs that all but touch, whichever of their layers they
/// are on, and that, taken together, are under two lines wide and neither a
/// cantilever nor beside a sharp tail.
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
    line_width: f64,
    beside: impl Fn(usize) -> i64 + Sync,
) -> Result<(), SupportError> {
    // Every island, with its layer, extent and a copy grown by a line.
    type Island = (usize, usize, [i64; 4], Vec<ExPolygon>);
    let margin = scaled(line_width);
    let islands: Vec<Island> = (overhangs.par_iter().enumerate())
        .flat_map_iter(|(layer, overhang)| {
            (overhang.iter().enumerate()).map(move |(index, region)| {
                let grown = edge_clip::offset(std::slice::from_ref(region), margin, Join::MITER)?;
                Ok((layer, index, bounds(region), grown))
            })
        })
        .collect::<Result<_, SupportError>>()?;
    let apart = |[a0, a1, a2, a3]: [i64; 4], [b0, b1, b2, b3]: [i64; 4]| {
        a0 - margin > b2 + margin
            || b0 - margin > a2 + margin
            || a1 - margin > b3 + margin
            || b1 - margin > a3 + margin
    };
    let extent =
        |[a, b, c, d]: [i64; 4], [e, f, g, h]: [i64; 4]| [a.min(e), b.min(f), c.max(g), d.max(h)];
    // A group takes in what lies over any of it, on whichever layer that
    // is, as long as it goes on without leaving a layer out.
    struct Group {
        islands: Vec<usize>,
        extent: [i64; 4],
        last: usize,
    }
    let mut done: Vec<Group> = Vec::new();
    let mut open: Vec<Group> = Vec::new();
    for (at, (layer, _, own, grown)) in islands.iter().enumerate() {
        let (still, ended): (Vec<_>, Vec<_>) =
            open.into_iter().partition(|group| group.last + 1 >= *layer);
        done.extend(ended);
        open = Vec::with_capacity(still.len() + 1);
        let mut joined = Group {
            islands: Vec::new(),
            extent: *own,
            last: *layer,
        };
        for group in still {
            let mut joins = false;
            if !apart(group.extent, *own) {
                for &other in &group.islands {
                    let (_, _, theirs, other) = &islands[other];
                    if !apart(*theirs, *own) && !edge_clip::intersection(other, grown)?.is_empty() {
                        joins = true;
                        break;
                    }
                }
            }
            match joins {
                true => {
                    joined.extent = extent(joined.extent, group.extent);
                    joined.islands.extend(group.islands);
                }
                false => open.push(group),
            }
        }
        joined.islands.push(at);
        open.push(joined);
    }
    done.append(&mut open);
    let is_cantilever = |island: &Island| -> Result<bool, SupportError> {
        let (layer, index, [min_x, min_y, max_x, max_y], _) = island;
        if unscaled(max_x - min_x).hypot(unscaled(max_y - min_y)) <= CANTILEVER {
            return Ok(false);
        }
        let own = std::slice::from_ref(&overhangs[*layer][*index]);
        let lower = layer.checked_sub(1).map_or(&[][..], |lower| slices[lower]);
        let near = edge_clip::offset(lower, beside(*layer) + scaled(0.1), Join::MITER)?;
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
    let is_small = |group: &Group| -> Result<bool, SupportError> {
        let [min_x, min_y, max_x, max_y] = group.extent;
        let (across, deep) = (unscaled(max_x - min_x), unscaled(max_y - min_y));
        if across.min(deep) >= 2.0 * line_width {
            return Ok(false);
        }
        // A tail of any layer it goes through counts for all of it.
        let first = islands[group.islands.iter().copied().min().unwrap_or(0)].0;
        for tails in tails[first..=group.last].iter().filter(|t| !t.is_empty()) {
            for &at in &group.islands {
                if !edge_clip::intersection(&islands[at].3, tails)?.is_empty() {
                    return Ok(false);
                }
            }
        }
        for &at in &group.islands {
            if is_cantilever(&islands[at])? {
                return Ok(false);
            }
        }
        Ok(true)
    };
    let dropped: Vec<bool> = (done.par_iter())
        .map(is_small)
        .collect::<Result<_, SupportError>>()?;
    let mut small: Vec<Vec<usize>> = vec![Vec::new(); overhangs.len()];
    for (group, dropped) in done.iter().zip(dropped) {
        if dropped {
            for &at in &group.islands {
                small[islands[at].0].push(islands[at].1);
            }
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
    /// All a tree of an older style covers, by layer: its dense layers are
    /// no part of `islands` (`tree_support_areas`). Empty for any other.
    pub dense: Vec<Vec<ExPolygon>>,
    /// What of each layer hangs over the one below, held up or not, whether
    /// there are supports or none.
    pub hanging: Vec<Hanging>,
    /// What is laid as support beside the supports themselves, by layer:
    /// fins. The islands cover it too.
    pub added: Vec<Vec<ExtrusionPath>>,
    pub beside: Beside,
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
    /// Of the blockers, what is painted alone, without the volumes: it
    /// takes away whole fins (`fin_blockers`).
    pub painted_blockers: Vec<Vec<ExPolygon>>,
    /// What each printed part is painted with for the things that stand
    /// beside it, by the triangle, in mm.
    pub painted: Vec<(Mark, Vec<[[f64; 3]; 3]>)>,
    /// Whether the part hangs over the bed on purpose, its lowest point off
    /// it (`floating_gap`).
    pub lifted: bool,
    /// The brim ears put on the part by hand, for brim fins: each a place on
    /// the bed and a radius, in mm.
    pub ears: Vec<([f64; 2], f64)>,
    /// How thick each of the part's layers is, where that is known better
    /// than by the first's and the others' heights.
    pub heights: Vec<f64>,
    /// How far the part's model reaches along the bed, which may be further
    /// than any of its layers does (`PrintObject::size`), where known.
    pub size: Option<Point2>,
    /// The filaments the part itself is printed in, from 1, where known.
    pub printed_in: Vec<usize>,
    /// How wide the outer walls of each region of the part are, those of its
    /// first body first, in mm; empty where all are as the settings say.
    pub walls: Vec<f64>,
    /// What is to stand beside the part, where that is planned already
    /// ([`plan_beside`]).
    pub planned: Option<Arc<Planned>>,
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

    /// How wide the outer wall is that overhangs are measured against, on a
    /// layer `height` mm thick: that of the part's first body, whichever
    /// nozzle prints it (`layer.regions().front()->flow(frExternalPerimeter)`).
    pub(crate) fn wall_width(
        &self,
        settings: &SupportSettings,
        height: f64,
    ) -> Result<f64, SupportError> {
        match self.walls.first() {
            Some(width) => Ok(*width),
            None => Ok(settings.wall_width(height)?),
        }
    }

    fn is_empty(&self) -> bool {
        (self.enforcers.iter())
            .chain(&self.blockers)
            .chain(&self.bridges)
            .chain(&self.blocking_volumes)
            .chain(&self.painted_blockers)
            .all(Vec::is_empty)
            && self.groups.len() < 2
    }
}

/// The filament of a line that any will do for, whatever its object asks
/// for, until [`generate_with`] has given the others the object's.
const ANY: u32 = 1 << 26;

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

/// What says of a line's `part` that it goes round
/// ([`ExtrusionPath::ROUND`]), whatever filament it is asked for.
pub fn round(part: u32) -> u32 {
    if part < 2 * LEANS {
        part & ExtrusionPath::ROUND
    } else {
        0
    }
}

/// The filament a line of `part` is made for where, on nozzles of two
/// sizes, none is chosen for it, and whether that one has to lay it: it
/// has where a slab or a dense layer was planned for its nozzle. Else any
/// other on its layer whose nozzle lays it does as well (SupportMergePlan.cpp
/// `apply_support_merge_result` names a filament for what it planned only).
pub fn made_for(part: u32) -> Option<(u32, bool)> {
    if part >= 2 * LEANS {
        return None;
    }
    let part = part & !ExtrusionPath::ROUND;
    let own = part & !(LEANS | PLANNED | STRIPE);
    (own != part).then_some((own, part & PLANNED != 0))
}

/// Whether a line of `part` is one of the body's stripes in a woven layer
/// that no filament is chosen for.
pub fn is_stripe(part: u32) -> bool {
    part == WOVEN || (part < 2 * LEANS && part & STRIPE != 0)
}

/// `polygon` as it lies about `centre`.
fn moved(polygon: &Polygon, centre: Point2) -> Polygon {
    let about = |point: &Point2| Point2 {
        x: point.x - centre.x,
        y: point.y - centre.y,
    };
    Polygon {
        points: polygon.points.iter().map(about).collect(),
    }
}

/// A part's layers about its middle, how thick each is, and what is asked
/// for on them, with `under` empty layers of a raft first.
struct Local {
    slices: Vec<Vec<ExPolygon>>,
    heights: Vec<f64>,
    annotations: Annotations,
}

fn about_middle(
    slices: &[&[ExPolygon]],
    centre: Point2,
    first_layer_height: f64,
    layer_height: f64,
    annotations: &Annotations,
    under: usize,
) -> Local {
    let moved = |polygon: &Polygon| moved(polygon, centre);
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
    let about = |painted: &Vec<(Mark, Vec<[[f64; 3]; 3]>)>| {
        let (x, y) = (unscaled(centre.x), unscaled(centre.y));
        let moved = |corner: [f64; 3]| [corner[0] - x, corner[1] - y, corner[2]];
        (painted.iter())
            .map(|(mark, triangles)| {
                let triangles = triangles.iter().map(|corners| corners.map(moved));
                (*mark, triangles.collect())
            })
            .collect::<Vec<_>>()
    };
    // As thick as they are on the plate, not as supports are laid out for.
    let heights: Vec<f64> = (0..local.len())
        .map(|index| {
            match index
                .checked_sub(under)
                .and_then(|at| annotations.heights.get(at))
            {
                Some(height) => *height,
                None if index == 0 => first_layer_height,
                None => layer_height,
            }
        })
        .collect();
    let (x, y) = (unscaled(centre.x), unscaled(centre.y));
    let own = Annotations {
        size: annotations.size,
        lifted: annotations.lifted,
        ears: (annotations.ears.iter())
            .map(|(at, radius)| ([at[0] - x, at[1] - y], *radius))
            .collect(),
        printed_in: annotations.printed_in.clone(),
        walls: annotations.walls.clone(),
        painted: about(&annotations.painted),
        planned: annotations.planned.clone(),
        heights: annotations.heights.clone(),
        ..Annotations::default()
    };
    let annotations = if annotations.is_empty() {
        own
    } else {
        Annotations {
            enforcers: shift(&annotations.enforcers),
            blockers: shift(&annotations.blockers),
            blocking_volumes: shift(&annotations.blocking_volumes),
            painted_blockers: shift(&annotations.painted_blockers),
            bridges: shift(&annotations.bridges),
            groups: (annotations.groups.iter())
                .map(|group| PartGroup {
                    settings: group.settings.clone(),
                    mask: shift(&group.mask),
                })
                .collect(),
            ..own
        }
    };
    Local {
        slices: local,
        heights,
        annotations,
    }
}

/// What is to stand beside a part, planned before its supports are made and
/// before it is known what of it lies on them, for [`Annotations::planned`]:
/// none that is to stand there on a raft. The part is given as to
/// [`generate_with`], which plans it for itself where that was not done.
pub fn plan_beside(
    slices: &[&[ExPolygon]],
    centre: Point2,
    first_layer_height: f64,
    layer_height: f64,
    settings: &SupportSettings,
    annotations: &Annotations,
) -> Result<Planned, SupportError> {
    let local = about_middle(
        slices,
        centre,
        first_layer_height,
        layer_height,
        annotations,
        0,
    );
    let slices: Vec<&[ExPolygon]> = local.slices.iter().map(Vec::as_slice).collect();
    beside::plan(&slices, &local.heights, settings, &local.annotations)
}

/// Makes what stands beside a part a solid, about the part's middle, for a
/// model that is to have it as geometry, and says what is in it. The part is
/// given as to [`generate_with`]; none on a raft can be made.
pub fn bake(
    slices: &[&[ExPolygon]],
    centre: Point2,
    [first_layer_height, layer_height]: [f64; 2],
    settings: &SupportSettings,
    annotations: &Annotations,
    how: Bake,
) -> Result<(Result<Baked, Unbaked>, Beside), SupportError> {
    let mut beside = Beside::default();
    if slices.len() < 2 {
        return Ok((Err("the object is not sliced"), beside));
    }
    let local = about_middle(
        slices,
        centre,
        first_layer_height,
        layer_height,
        annotations,
        0,
    );
    let slices: Vec<&[ExPolygon]> = local.slices.iter().map(Vec::as_slice).collect();
    let made = beside::bake::bake(
        &slices,
        &local.heights,
        settings,
        &local.annotations,
        how,
        &mut beside,
    )?;
    Ok((made, beside))
}

/// No annotations, for a [`Job`] made without any.
#[cfg(test)]
pub(crate) static NO_ANNOTATIONS: Annotations = Annotations {
    enforcers: Vec::new(),
    blockers: Vec::new(),
    blocking_volumes: Vec::new(),
    bridges: Vec::new(),
    groups: Vec::new(),
    painted_blockers: Vec::new(),
    painted: Vec::new(),
    lifted: false,
    ears: Vec::new(),
    heights: Vec::new(),
    size: None,
    printed_in: Vec::new(),
    walls: Vec::new(),
    planned: None,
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
    let under = raft.map_or(0, Raft::count);
    if slices.is_empty() {
        return Ok(Supports {
            lines: vec![Vec::new(); under],
            islands: vec![Vec::new(); under],
            hanging: vec![Hanging::default(); under],
            added: vec![Vec::new(); under],
            ..Supports::default()
        });
    }
    let Local {
        slices: local,
        heights,
        mut annotations,
    } = about_middle(
        slices,
        centre,
        first_layer_height,
        layer_height,
        annotations,
        under,
    );
    let local: Vec<&[ExPolygon]> = local.iter().map(Vec::as_slice).collect();
    let moved = |polygon: &Polygon| moved(polygon, centre);
    let planned = match annotations.planned.take() {
        Some(planned) => planned,
        None if under > 0 => Arc::new(beside::plan_on_raft(
            &local[under.min(local.len())..],
            &heights[under.min(heights.len())..],
            settings,
            &annotations,
            raft.map_or(0.0, |raft| raft.gap.iter().sum()),
        )?),
        None => Arc::new(beside::plan(&local, &heights, settings, &annotations)?),
    };
    planned.keep_supports_off(&mut annotations);
    annotations.planned = Some(Arc::clone(&planned));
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
    supports.beside = beside::lay(
        &local,
        &heights,
        settings,
        &annotations,
        &planned,
        layer_height,
        under,
        moved_nozzles.as_ref(),
        &mut supports,
    )?;
    let lines = supports.lines.iter_mut().chain(&mut supports.added);
    for path in lines.flatten() {
        let round = round(path.part);
        if path.part == round {
            path.part |= match path.role {
                Role::SupportInterface | Role::SupportIroning => settings.interface_filament,
                _ => settings.filament,
            } as u32;
        } else if path.part == ANY | round {
            path.part = round;
        }
        // A stripe of the body's in whichever filament is in use: not in the
        // dense layers', which may be all its layer has.
        if path.part == WOVEN && settings.filament != 0 {
            path.part = settings.filament as u32;
        }
    }
    let lines = (supports.lines.iter_mut().chain(&mut supports.added))
        .flatten()
        .flat_map(|path| &mut path.points);
    let feet = (supports.beside.brim_fins.iter_mut()).flat_map(|fins| &mut fins.foot);
    let hanging =
        (supports.hanging.iter_mut()).flat_map(|of| of.held.iter_mut().chain(&mut of.loose));
    let islands = (supports.islands.iter_mut().chain(&mut supports.dense))
        .flatten()
        .chain(feet)
        .chain(hanging)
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
    /// the part: `top_z_distance` and `bottom_z_distance` in whole layers
    /// of `layer_height`, as organic trees count them everywhere.
    pub gap_above: usize,
    pub gap_below: usize,
    /// The same at each layer, by how thick the layers there are.
    pub air: Air,
    /// The bed's outline, the part's middle at the origin, when known.
    pub bed: Option<ExPolygon>,
    /// Where supports are asked for and kept off.
    pub annotations: &'a Annotations,
    pub raft: Option<&'a Raft>,
    /// Who lays what, on a plate printed from nozzles of two sizes.
    pub nozzles: Option<&'a Nozzles>,
}

impl Job<'_> {
    /// [`Annotations::wall_width`].
    pub(crate) fn wall_width(&self) -> Result<f64, SupportError> {
        (self.annotations).wall_width(self.settings, self.layer_height)
    }

    /// The widest outer wall of the part, half of which organic branches
    /// keep off what they hold up (TreeSupportCommon.hpp
    /// `support_xy_distance_overhang`).
    pub(crate) fn widest_wall(&self) -> Result<f64, SupportError> {
        let widest = self.annotations.walls.iter().copied().reduce(f64::max);
        widest.map_or_else(|| self.wall_width(), Ok)
    }

    /// Layers of air between a support's top and `layer`, which it holds up:
    /// as many as come nearest to the distance, and one where a distance is asked for that is less than
    /// half a layer (SupportMaterial.cpp `sync_gap_with_object_layer`), so
    /// that nothing is welded on. With no distance asked for there is none;
    /// the reference leaves a layer there too unless the top is dense.
    pub fn air_under(&self, layer: usize) -> usize {
        self.air.under(layer).max(self.least_air())
    }

    fn least_air(&self) -> usize {
        usize::from(self.settings.top_z_distance > 0.0)
    }

    /// The layer that a support ending with layer `index` holds up.
    pub fn held_over(&self, index: usize) -> usize {
        index + 1 + self.air.above(index).max(self.least_air())
    }

    /// The layers of air at each layer: `gap_above` and `gap_below` of them
    /// where the part's layers are alike, else the nearest to the distance
    /// asked for. (On purpose not as in the reference, which rounds that to
    /// whole layers of `layer_height` first, Slicing.cpp
    /// `create_from_config`: 0.3 mm on an object of 0.2 mm layers are 0.4 mm
    /// there, also between layers of 0.08 mm, where 0.32 mm fit.)
    fn count_air(&mut self) {
        let count = self.slices.len();
        let own = &self.annotations.heights;
        let varying = (own.iter().skip(1)).any(|own| (own - self.layer_height).abs() > 1e-9);
        // Organic trees count in layers of `layer_height` throughout.
        self.air = if varying && self.settings.style != Style::Tree {
            let heights: Vec<f64> = (0..count)
                .map(|index| match index < self.ground() {
                    true => self.layer_height,
                    false => self.thickness_of(index),
                })
                .collect();
            let settings = self.settings;
            Air::of(
                &heights,
                settings.top_z_distance,
                settings.bottom_z_distance,
            )
        } else {
            Air::even(count, self.gap_above, self.gap_below)
        };
    }

    pub fn height_of(&self, index: usize) -> f64 {
        if let Some(raft) = self.raft {
            raft.heights().nth(index).unwrap_or(self.layer_height)
        } else if index == 0 {
            self.first_layer_height
        } else {
            self.layer_height
        }
    }

    /// How thick a layer is on the plate: other than [`Job::height_of`], by
    /// which its lines are laid out, where the part has layers of several
    /// heights. What hangs over is found by it (Layer::height).
    pub fn thickness_of(&self, index: usize) -> f64 {
        (index.checked_sub(self.ground()))
            .and_then(|at| self.annotations.heights.get(at).copied())
            .unwrap_or_else(|| self.height_of(index))
    }

    /// The height the lines of layer `index` are laid out by. Slim, strong
    /// and hybrid trees go by the layer as it is (TreeSupport.cpp
    /// `generate_toolpaths`, `ts_layer->height`): lines side by side are
    /// further apart in a thin layer than in a thick one. All others go by
    /// `layer_height`, and only the plastic by the layer (SupportCommon.cpp,
    /// `with_height`), but for solid dense layers ([`Job::lay_dense`]).
    pub fn laid_by(&self, index: usize) -> f64 {
        let usual = self.height_of(index);
        match self.settings.style {
            Style::OlderTree(_) => {
                // Summed up, a layer may be off by a hair.
                Some(self.thickness_of(index)).filter(|own| (own - usual).abs() > 1e-9)
            }
            Style::Normal | Style::Tree => None,
        }
        .unwrap_or(usual)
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
}

/// What normal supports keep off on each layer (SupportMaterial.cpp
/// `trim_support_layers_by_object`): the part on that layer by the set
/// distance, and what of it lies in the gaps above and below by a little.
/// The second is also what leaves the gap under a support that rests on the
/// part.
struct Trimming<'a> {
    job: &'a Job<'a>,
    /// Each layer of the part grown by the one and by the other.
    beside: Vec<Vec<ExPolygon>>,
    near: Vec<Vec<ExPolygon>>,
}

impl<'a> Trimming<'a> {
    /// For supports on the first `count` layers. The supports of `tails`,
    /// the part's sharp tails, stand closer to them.
    fn new(job: &'a Job<'a>, tails: &[Vec<ExPolygon>], count: usize) -> Result<Self, SupportError> {
        let over = count.checked_sub(1).map_or(0, |top| job.air.above(top));
        let count = (count + over).min(job.slices.len());
        let gap = job.settings.gap_beside();
        let grown = |layer: &[ExPolygon], by: f64| match layer.is_empty() {
            true => Ok(Vec::new()),
            false => edge_clip::offset(layer, scaled(by), Join::Square),
        };
        let (beside, near) = (job.slices[..count].par_iter().zip(&tails[..count]))
            .map(|(slice, tails)| -> Result<_, SupportError> {
                let near = grown(slice, NEIGHBOUR_GAP)?;
                if tails.is_empty() {
                    return Ok((grown(slice, gap)?, near));
                }
                let (tails, rest): (Vec<_>, Vec<_>) = {
                    let mut split = (Vec::new(), Vec::new());
                    for region in *slice {
                        let one = std::slice::from_ref(region);
                        match edge_clip::intersection(one, tails)?.is_empty() {
                            true => split.1.push(region.clone()),
                            false => split.0.push(region.clone()),
                        }
                    }
                    split
                };
                let mut beside = grown(&rest, gap)?;
                beside.extend(grown(&tails, NEIGHBOUR_GAP)?);
                Ok((beside, near))
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .unzip();
        Ok(Self { job, beside, near })
    }

    /// Where no support may be on layer `index`.
    fn keep_off(&self, index: usize) -> Result<Vec<ExPolygon>, SupportError> {
        let last = (index + self.job.air.above(index)).min(self.near.len() - 1);
        let first = index.saturating_sub(self.job.air.below(index));
        let mut part = self.beside[index].clone();
        for near in (first..=last).filter(|near| *near != index) {
            part.extend(self.near[near].iter().cloned());
        }
        Ok(edge_clip::union_ex(&part)?)
    }

    /// `foot`, the lowest layer of a support that stands on layer `under`,
    /// where it may be: it counts as filling the gap under it, layer `index`
    /// with it, so it keeps the whole distance from what of the part goes on
    /// through that gap.
    fn foot(
        &self,
        foot: &[ExPolygon],
        under: usize,
        index: usize,
    ) -> Result<Vec<ExPolygon>, SupportError> {
        let last = (index + self.job.air.above(index)).min(self.near.len() - 1);
        let mut part = self.beside[under + 1..=index.min(last)].concat();
        for near in index + 1..=last {
            part.extend(self.near[near].iter().cloned());
        }
        Ok(edge_clip::difference(foot, &edge_clip::union_ex(&part)?)?)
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
    let mut whole = groups::shared(settings, groups);
    whole.printed_in(&annotations.printed_in);
    let settings = &whole;
    // A support's top sits a whole number of layers under what it holds
    // up, leaving `top_z_distance` of air: an overhang on layer L is met by
    // a contact on layer L - 1 - gap.
    let layers_in = |distance: f64| (distance / layer_height + 1e-4).round().max(0.0) as usize;
    let mut job = Job {
        slices,
        first_layer_height,
        layer_height,
        settings,
        gap_above: layers_in(settings.top_z_distance),
        gap_below: layers_in(settings.bottom_z_distance),
        air: Air::default(),
        bed,
        annotations,
        raft,
        nozzles,
    };
    job.count_air();
    let job = job;
    let (mut lines, mut reaching) = if !settings.enabled || slices.len() < job.ground() + 2 {
        (vec![Vec::new(); slices.len()], Reaching::default())
    } else {
        let claims = if groups.len() < 2 {
            Claims::whole(settings)
        } else {
            Claims::new(groups, layer_height, job.raft_layers())?
        };
        match settings.style {
            Style::Normal => {
                let (overhangs, tails) = overhangs(&job)?;
                let made_for = overhangs.clone();
                let (lines, mut reaching) = normal(&job, overhangs, &tails, &claims)?;
                reaching.made_for = made_for;
                (lines, reaching)
            }
            Style::Tree => tree::build(&job, &claims)?,
            Style::OlderTree(style) => tree::older::build(&job, &claims, style)?,
        }
    };
    let mut islands = std::mem::take(&mut reaching.islands);
    islands.resize(slices.len(), Vec::new());
    if let Some(raft) = raft {
        if let Some(planned) = &annotations.planned {
            reaching.feet.clone_from(&planned.feet);
        }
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
    let covers = match reaching.covers.is_empty() {
        true => &islands,
        false => &reaching.covers,
    };
    let hanging = hanging::of(&job, &reaching.made_for, covers)?;
    Ok(Supports {
        lines,
        islands,
        dense: reaching.covers,
        hanging,
        ..Supports::default()
    })
}

/// Some areas on each layer.
type Layers = Vec<Vec<ExPolygon>>;

/// What every layer of the part needs holding up, and its sharp tails
/// (SupportMaterial.cpp `detect_overhangs` and the first half of
/// `top_contact_layers`).
fn overhangs(job: &Job<'_>) -> Result<(Layers, Layers), SupportError> {
    let (slices, settings, annotations) = (job.slices, job.settings, job.annotations);
    let count = slices.len();
    let ground = job.ground();
    let wall_width = job.wall_width()?;
    let reach = |index: usize| {
        let lower = job.thickness_of(index - 1);
        unsupported(lower, settings, wall_width, job.enforced(index))
    };
    let detect = |index: usize, covered: Option<&[ExPolygon]>| {
        // With "(manual)" supports, only what is enforced.
        if index <= ground || !(settings.auto || job.enforced(index)) {
            return Ok(Vec::new());
        }
        overhang(slices[index], slices[index - 1], reach(index), covered)
    };
    let mut overhangs: Vec<Vec<ExPolygon>> = (0..count)
        .into_par_iter()
        .map(|index| detect(index, None))
        .collect::<Result<_, SupportError>>()?;
    // Grown a little: painted blockers come as thin strips
    // (SupportMaterial.cpp `SupportAnnotations`: "Expand the blocker a bit",
    // by 1000 times SCALED_EPSILON).
    let blockers: Vec<Vec<ExPolygon>> = (0..count)
        .into_par_iter()
        .map(|index| match annotations.blocker(index) {
            [] => Ok(Vec::new()),
            blocker => edge_clip::offset(&edge_clip::union_ex(blocker)?, 100_000, Join::MITER),
        })
        .collect::<Result<_, _>>()?;
    // Where the part starts in mid-air it is held up step by step. Not
    // where all that hangs over is held up.
    let mut tails = if settings.auto {
        tails::find(job, wall_width, &blockers, |index| reach(index) > 0)?
    } else {
        tails::Tails::none(count)
    };
    // With supports on the build plate only, nothing is held up that has
    // any of the part beneath it: enforced or not (`detect_overhangs`,
    // EdgeSlicer #1478), and neither is a sharp tail, whose support the
    // reference leaves in mid-air. What lies beneath a layer is everything
    // under it put together, which is only worth working out for the layers
    // that have an overhang at all.
    let mut covers: Vec<Vec<ExPolygon>> = Vec::new();
    let hangs = |index: usize, overhangs: &[Vec<ExPolygon>]| {
        index > ground
            && !(overhangs[index].is_empty()
                && annotations.enforcer(index).is_empty()
                && tails.starts[index].is_empty()
                && tails.rises[index].is_empty())
    };
    let highest = (0..count).rfind(|&index| hangs(index, &overhangs));
    if let (true, Some(highest)) = (settings.on_build_plate_only, highest) {
        covers.resize(count, Vec::new());
        let mut beneath: Vec<ExPolygon> = Vec::new();
        for index in 1..=highest {
            beneath.extend(edge_clip::offset(
                slices[index - 1],
                scaled(0.01),
                Join::MITER,
            )?);
            if hangs(index, &overhangs) {
                beneath = edge_clip::union_ex(&beneath)?;
                if !overhangs[index].is_empty() {
                    overhangs[index] = detect(index, Some(&beneath))?;
                }
                covers[index].clone_from(&beneath);
            }
        }
        for tails in [&mut tails.starts, &mut tails.rises] {
            for (hanging, beneath) in tails.iter_mut().zip(&covers) {
                if !hanging.is_empty() {
                    *hanging = edge_clip::difference(hanging, beneath)?;
                }
            }
        }
    }
    overhangs.par_iter_mut().enumerate().try_for_each(
        |(index, overhang)| -> Result<(), SupportError> {
            overhang.extend(tails.starts[index].iter().cloned());
            if !overhang.is_empty() {
                if !blockers[index].is_empty() {
                    *overhang = edge_clip::difference(overhang, &blockers[index])?;
                }
                let bridged = annotations.bridged(index)?;
                if !bridged.is_empty() {
                    *overhang = edge_clip::difference(overhang, &bridged)?;
                }
                // Slivers thinner than a fifth of a wall hold nothing up
                // (`normal_support_overhang_too_thin`).
                let core = edge_clip::offset(overhang, scaled(-0.1 * wall_width), Join::MITER)?;
                if core.is_empty() {
                    overhang.clear();
                } else if settings.expansion > 0.0 {
                    let whole = edge_clip::union_ex(overhang)?;
                    *overhang =
                        expand_inside_walls(whole, scaled(settings.expansion), slices[index - 1])?;
                } else if settings.expansion < 0.0 {
                    *overhang =
                        edge_clip::offset(overhang, scaled(settings.expansion), Join::Square)?;
                }
            }
            // Further up a tail neither bridges nor the expansion count.
            overhang.extend(tails.rises[index].iter().cloned());
            *overhang = edge_clip::union_ex(overhang)?;
            Ok(())
        },
    )?;
    if settings.remove_small_overhang {
        let line_width = match settings.line_width.resolve(settings.nozzle_diameter) {
            width if width > 0.0 => width,
            _ => wall_width,
        };
        drop_small(&mut overhangs, slices, &tails.slices, line_width, |index| {
            (index.checked_sub(1)).map_or(0, |_| scaled(wall_width).max(reach(index)))
        })?;
    }
    // Enforcers hold up whatever of the layer within them the layer below
    // does not, as if at 90 degrees (`detect_contacts`, "Enforce supports").
    overhangs.par_iter_mut().enumerate().try_for_each(
        |(index, overhang)| -> Result<(), SupportError> {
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
    Ok((overhangs, tails.slices))
}

/// What normal supports come to on a layer.
#[derive(Default)]
struct Made {
    /// Which of the reference's kinds of layer it has, dense or not.
    has: dense::Has,
    /// All of it.
    area: Vec<ExPolygon>,
    /// Dense layers under what is held up and over the part, by the parts
    /// whose settings they go by.
    interfaces: Vec<Vec<ExPolygon>>,
    footings: Vec<Vec<ExPolygon>>,
    base: Vec<ExPolygon>,
    /// Contacts that no dense layers are asked for at, where they are not
    /// laid as part of the body.
    alone: Vec<ExPolygon>,
}

/// The layers with what a larger nozzle lays in one folded together, those
/// of a raft empty; none on a plate of one nozzle size. Not folded where
/// parts of the object have dense layers of their own, as in the reference.
/// `tops` and `dense` are what the contacts are dense in and what the dense
/// layers are made for.
fn folded(
    job: &Job<'_>,
    made: &[Made],
    claims: &Claims,
    tops: &[Vec<ExPolygon>],
    dense: &[Vec<ExPolygon>],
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
            let keep = edge_clip::union_ex(&tops[index])?;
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
    // What lies on the bed is laid as it is, and nothing is folded with it
    // but where a nozzle lays a slab there.
    let from_bed = job.ground() == 0 && job.nozzles.is_some_and(Nozzles::slab_on_bed);
    let bed = match made.first().filter(|_| from_bed) {
        Some(first) => edge_clip::difference(&first.area, &first.interfaces.concat())?,
        None => Vec::new(),
    };
    let mut levels: Vec<Level> = (made.iter().zip(woven).enumerate())
        .map(|(index, (made, woven))| Level {
            woven,
            feet: piece(made.footings.first()),
            dense: piece((made.interfaces.first()).filter(|_| index > 0 || from_bed)),
            body: piece(Some(if index == 0 { &bed } else { &made.base })),
            ..Level::default()
        })
        .collect();
    job.fold(&mut levels[job.ground()..], true)?;
    Ok(Some(levels))
}

/// What stands under the overhangs of a layer (SupportMaterial.cpp
/// `fill_contact_layer`): as it is laid, as it goes on down, and what of it
/// is dense.
#[derive(Default)]
struct Contact {
    laid: Vec<ExPolygon>,
    kept: Vec<ExPolygon>,
    top: Vec<ExPolygon>,
}

/// Normal supports: columns squared off to a grid and filled with lines.
/// `tails` are the part's sharp tails.
fn normal(
    job: &Job<'_>,
    overhangs: Vec<Vec<ExPolygon>>,
    tails: &[Vec<ExPolygon>],
    claims: &Claims,
) -> Result<(Vec<Vec<ExtrusionPath>>, Reaching), SupportError> {
    let (slices, settings, layer_height) = (job.slices, job.settings, job.layer_height);
    let count = slices.len();
    let height_of = |index: usize| job.height_of(index);
    let flow = settings.flow(layer_height, false)?;
    let wall_width = job.wall_width()?;
    let outline = Outline::new(settings, &flow);
    // What stands under the overhangs of a layer, as it is laid; and by the
    // parts whose settings they go by (`Claims`): where that is dense, and
    // what the dense layers under it are made for. On a grid that is the
    // same; a snug support's go by what is held up itself, so that those of
    // neighbouring layers join without a gap (SupportCommon.cpp
    // `generate_interface_layers`).
    let mut contacts: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    let mut tops: Vec<Vec<Vec<ExPolygon>>> = vec![vec![Vec::new(); count]; claims.settings.len()];
    let mut dense = tops.clone();
    // What each contact holds up, as it is (the reference's snug
    // `overhang_polygons`), for the contact's loop.
    let mut held: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    // What goes down from each layer.
    let mut down: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    // Supports that stand on the bed alone go down only where no layer of
    // the part lies anywhere beneath (SupportMaterial.cpp
    // `buildplate_covered`, `project_support_to_grid`): cut at the top of a
    // slope, a column would else go on beside it, its foot on the slope.
    let mut beneath: Vec<Vec<ExPolygon>> = Vec::new();
    if settings.on_build_plate_only
        && let Some(highest) = overhangs.iter().rposition(|overhang| !overhang.is_empty())
    {
        beneath.push(Vec::new());
        for index in 1..=highest {
            let mut all = edge_clip::offset(slices[index - 1], scaled(0.01), Join::MITER)?;
            all.extend(beneath[index - 1].iter().cloned());
            beneath.push(edge_clip::union_ex(&all)?);
        }
    }
    // An overhang too near the bed for a support to fit under is left. Over
    // a raft one too near it is held up by its contact layer
    // (SupportMaterial.cpp `new_contact_layer`). The reference leaves it
    // too, but with `independent_support_layer_height` off lays a support
    // that touches it: its search for the layer a gap below stops at the
    // lowest (`sync_gap_with_object_layer`).
    let under = |layer: usize| match (
        layer.checked_sub(1 + job.air_under(layer)),
        job.raft_layers(),
    ) {
        (at, 0) => at,
        (at, raft) => Some(at.unwrap_or(0).max(raft - 1)),
    };
    let highest = (overhangs.iter().enumerate())
        .filter(|(_, overhang)| !overhang.is_empty())
        .filter_map(|(layer, _)| under(layer))
        .max();
    // SupportMaterial.cpp `detect_contacts`, `fill_contact_layer`.
    let grids: Vec<Contact> = (overhangs.par_iter().enumerate())
        .map(|(layer, overhang)| -> Result<Contact, SupportError> {
            if overhang.is_empty() || layer == 0 || under(layer).is_none() {
                return Ok(Contact::default());
            }
            let lower = slices[layer - 1];
            let with_covered = |part: &[ExPolygon]| match beneath.get(layer) {
                Some(beneath) => [part, beneath].concat(),
                None => part.to_vec(),
            };
            let part = edge_clip::union_ex(&with_covered(lower))?;
            // What goes past the part's own edge, where supports are spread
            // (`support_expansion`) and round the start of a sharp tail, has
            // nothing to hold up: the contact keeps to the part.
            let own = edge_clip::intersection(overhang, slices[layer])?;
            let own = edge_clip::difference(&own, &part)?;
            let trimming = if settings.snug { &[][..] } else { &part };
            let Squared { laid, kept } = outline.even(&own, trimming, true)?;
            // All of it under a gap of nothing and in a snug support
            // (`reduce_interfaces`).
            let top = if settings.snug || settings.top_z_distance <= 0.0 {
                laid.clone()
            } else {
                let far = dense_under(overhang, lower, &part, wall_width)?;
                let far = edge_clip::intersection(&far, &kept)?;
                outline.even(&far, trimming, false)?.laid
            };
            Ok(Contact { laid, kept, top })
        })
        .collect::<Result<_, _>>()?;
    for (layer, (overhang, contact)) in overhangs.into_iter().zip(grids).enumerate() {
        let Some(at) = under(layer).filter(|_| !overhang.is_empty() && layer > 0) else {
            continue;
        };
        for (own, (tops, dense)) in tops.iter_mut().zip(&mut dense).enumerate() {
            let top = claims.piece(&contact.top, layer, own)?;
            if settings.snug {
                dense[at].extend(claims.piece(&overhang, layer, own)?);
            } else {
                dense[at].extend(top.iter().cloned());
            }
            tops[at].extend(top);
        }
        // What is spread past the part ends a layer under the highest
        // contact (`raft_and_intermediate_support_layers`).
        let lower = match settings.expansion > 0.0 && highest == Some(at) {
            true => at.checked_sub(1),
            false => Some(at),
        };
        if let Some(lower) = lower {
            down[lower].extend(edge_clip::offset(&overhang, SCALED_EPSILON, Join::MITER)?);
        }
        contacts[at].extend(contact.laid);
        down[at].extend(contact.kept);
        if claims.settings.iter().any(|own| own.interface_loops) {
            held[at].extend(overhang);
        }
    }

    // Each contact stands on a column that goes down until it meets the
    // part, and no further: what is cut off stays cut off below
    // (`bottom_contact_layers_and_layer_support_areas`).
    // A column begins at the contact's own layer. The reference lays its
    // body up to the bottom of the highest contact only
    // (`raft_and_intermediate_support_layers`), so where that one has no
    // dense part it ends a layer lower than `support_top_z_distance` asks.
    let mut columns: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    // Where a column comes to rest on a top surface of the part, a line's
    // width wider: the part there is one layer and the gap below the
    // column's foot. A step too narrow for a top surface is none
    // (`detect_bottom_contacts`, PrintObject.cpp `detect_surfaces_type`).
    let mut feet: Vec<Vec<Vec<ExPolygon>>> = vec![vec![Vec::new(); count]; claims.settings.len()];
    let trimming = Trimming::new(job, tails, highest.map_or(0, |highest| highest + 1))?;
    let mut above: Vec<ExPolygon> = Vec::new();
    let ground = job.ground();
    for index in (0..count).rev() {
        // Through a raft it goes as it stands beside the part's first layer.
        if index < ground {
            let over = columns.get(index + 1).map_or(&[][..], Vec::as_slice);
            columns[index] = edge_clip::union_ex(&[over, &contacts[index]].concat())?;
            continue;
        }
        above.append(&mut down[index]);
        if above.is_empty() {
            continue;
        }
        above = edge_clip::union_ex(&above)?;
        let foot = index + 1 + job.air.over(index);
        // With no dense layers over the part a foot is laid as body.
        if beneath.is_empty() && foot < count && !slices[index].is_empty() {
            let top = match index > ground {
                true => top_of(
                    slices[index],
                    slices[index - 1],
                    slices[index + 1],
                    wall_width,
                )?,
                // The part's first layer is all bottom.
                false => Vec::new(),
            };
            let landing = edge_clip::intersection(&top, &above)?;
            if !landing.is_empty() {
                let wider = edge_clip::offset(&landing, flow.scaled_width(), Join::Square)?;
                let wider = trimming.foot(&wider, index, foot)?;
                for (own, feet) in feet.iter_mut().enumerate() {
                    let wider = claims.piece(&wider, index, own)?;
                    // Two steps of the part may have their feet on one layer
                    // where its layers vary.
                    feet[foot] = match feet[foot].is_empty() {
                        true => wider,
                        false => edge_clip::union_ex(&[&wider[..], &feet[foot]].concat())?,
                    };
                }
                // The columns go no further down than the foot.
                let landing = edge_clip::offset(&landing, SCALED_EPSILON, Join::MITER)?;
                for column in &mut columns[index + 1..foot] {
                    *column = edge_clip::difference(column, &landing)?;
                }
            }
        }
        // The layer itself is not among them, only kept off by the lines.
        let part = match beneath.get(index) {
            Some(beneath) => beneath.clone(),
            None => edge_clip::offset(slices[index], SCALED_EPSILON, Join::MITER)?,
        };
        let clear = edge_clip::difference(&above, &part)?;
        let Squared { laid, kept } = outline.even(&clear, &part, true)?;
        columns[index] = laid;
        above = kept;
    }

    // What nothing of each layer is laid on: the part and what is round it,
    // and the lowest layer of what stands on the part, which is kept off it
    // by itself and has nothing else of the support in it
    // (`trim_support_layers_by_object`, `generate_base_layers`,
    // `trim_top_contacts_by_bottom_contacts`).
    let off: Vec<Vec<ExPolygon>> = (columns.par_iter().enumerate())
        .map(|(index, column)| {
            if column.is_empty() {
                return Ok(Vec::new());
            }
            let mut off = trimming.keep_off(index)?;
            off.extend(feet.iter().flat_map(|feet| feet[index].iter().cloned()));
            Ok(off)
        })
        .collect::<Result<_, SupportError>>()?;
    for areas in tops
        .iter_mut()
        .chain(dense.iter_mut().filter(|_| !settings.snug))
    {
        areas.par_iter_mut().zip(&off).try_for_each(|(area, off)| {
            if !area.is_empty() {
                *area = edge_clip::difference(area, off)?;
            }
            Ok::<_, SupportError>(())
        })?;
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
            bodies: columns[..in_raft].to_vec(),
            ..Reaching::default()
        },
    };

    // A snug support's dense layers beside its topmost and its lowest,
    // closed up, a line wider and rounded, as a tree's are
    // (`generate_interface_layers`, `regularize`).
    let line = settings.dense_flow(layer_height)?.scaled_spacing();
    let rounded = |areas: Vec<ExPolygon>, open: f64| -> Result<Vec<ExPolygon>, SupportError> {
        if !settings.snug {
            return joined(&areas);
        }
        let (closed, smoothing) = tree::closed_up(&areas, line, line + scaled(open.max(0.0)))?;
        Ok(edge_clip::union_ex(&smooth::outward(&closed, smoothing))?)
    };
    // What of each layer is dense, by the parts whose settings it goes by,
    // and what is body.
    let made: Vec<Made> = (0..count)
        .into_par_iter()
        .map(|index| -> Result<Made, SupportError> {
            if index < in_raft || columns[index].is_empty() {
                return Ok(Made::default());
            }
            let mut rest = edge_clip::difference(&columns[index], &off[index])?;
            // Contacts and feet with no dense layers asked for are body, but
            // no dense layer goes on into them.
            let mut plain: Vec<ExPolygon> = Vec::new();
            let mut has = dense::Has::Body;
            for ((tops, feet), own) in tops.iter().zip(&feet).zip(&claims.settings) {
                if own.interface_top_layers == 0 {
                    plain.extend(tops[index].iter().cloned());
                }
                if own.interface_bottom_layers == 0 {
                    plain.extend(feet[index].iter().cloned());
                }
                if !feet[index].is_empty() {
                    has = dense::Has::Dense;
                } else if !tops[index].is_empty() && has == dense::Has::Body {
                    has = dense::Has::Contact;
                }
            }
            // The contact and the layers just under it are dense, so the
            // part has something even to rest on; the rest is sparse.
            let mut interfaces: Vec<Vec<ExPolygon>> = (tops.iter().zip(&claims.settings))
                .map(
                    |(tops, own)| match (own.interface_top_layers, settings.snug) {
                        (0, _) => Ok(Vec::new()),
                        (_, true) => edge_clip::intersection(&tops[index], &rest),
                        (_, false) => Ok(tops[index].clone()),
                    },
                )
                .collect::<Result<_, _>>()?;
            let mut area = [rest.clone(), interfaces.concat()].concat();
            area.extend(feet.iter().flat_map(|feet| feet[index].iter().cloned()));
            let area = edge_clip::union_ex(&area)?;
            // A hair more than they are, so that a dense layer beside them
            // that only touches them is none (`generate_base_layers`).
            let mut laid = [interfaces.concat(), plain.clone()].concat();
            laid.extend(feet.iter().flat_map(|feet| feet[index].iter().cloned()));
            rest = edge_clip::difference(&rest, &joined(&laid)?)?;
            for (interface, (dense, own)) in
                (interfaces.iter_mut()).zip(dense.iter().zip(&claims.settings))
            {
                let top = (index + own.interface_top_layers).min(count);
                // A snug support's own contact is widened like those above
                // it where the column goes on up beside it.
                let from = if settings.snug { index } else { index + 1 };
                if from >= top || own.interface_top_layers < 2 {
                    continue;
                }
                let under: Vec<_> = dense[from..top].iter().flatten().cloned().collect();
                let near = edge_clip::union_ex(&rounded(under, own.top_gap())?)?;
                let near = edge_clip::intersection(&near, &rest)?;
                if !near.is_empty() {
                    has = dense::Has::Dense;
                    rest = edge_clip::difference(&rest, &near)?;
                    interface.extend(near);
                    *interface = sealed(interface)?;
                }
            }
            // The first layers of a support standing on the part are dense
            // too, so it comes away from the surface under it cleanly.
            let mut footings: Vec<Vec<ExPolygon>> = Vec::with_capacity(feet.len());
            for (own, feet) in claims.settings.iter().zip(&feet) {
                if own.interface_bottom_layers == 0 {
                    footings.push(Vec::new());
                    continue;
                }
                let mut foot = feet[index].clone();
                let lowest = (index + 1).saturating_sub(own.interface_bottom_layers);
                let over: Vec<_> = feet[lowest..index].iter().flatten().cloned().collect();
                if !over.is_empty() {
                    let near = edge_clip::union_ex(&rounded(over, own.bottom_interface_spacing)?)?;
                    let near = edge_clip::intersection(&near, &rest)?;
                    if !near.is_empty() {
                        has = dense::Has::Dense;
                    }
                    rest = edge_clip::difference(&rest, &near)?;
                    foot.extend(near);
                    foot = sealed(&foot)?;
                }
                footings.push(foot);
            }
            // Where body and dense layers have a filament each they are laid
            // by themselves (SupportCommon.cpp `generate_support_toolpaths`,
            // `can_merge_support_regions`), but on a plate of several nozzle
            // sizes, whose slabs know nothing of them.
            let mut alone = Vec::new();
            if settings.two_filaments && index > 0 && job.nozzles.is_none() {
                alone = edge_clip::difference(&plain, &interfaces.concat())?;
            } else if !plain.is_empty() {
                rest = joined(&[rest, plain].concat())?;
            }
            Ok(Made {
                has,
                area,
                interfaces,
                footings,
                // The body on the bed is spread out as it is laid.
                base: if index == 0 { Vec::new() } else { rest },
                alone,
            })
        })
        .collect::<Result<_, _>>()?;
    let levels = folded(job, &made, claims, &tops[0], &dense[0])?;
    let raft = job.raft.map(|raft| (raft, &[][..]));
    let turns = dense::turns(&claims.settings, raft, count, |index| made[index].has);
    // What lies over a layer's tops is not ironed.
    let covers: Vec<Vec<ExPolygon>> = match claims.settings.iter().any(|own| own.ironing.is_some())
    {
        true => made.iter().map(|made| made.area.clone()).collect(),
        false => Vec::new(),
    };
    let under = layers_under(count, |index| match &levels {
        _ if index < job.raft_layers() => true,
        Some(levels) => levels[index].is_laid(),
        None => !made[index].area.is_empty(),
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
                alone,
                ..
            } = made;
            // What slabs on the bed leave of the first layer.
            let slabs_on_bed = match (&levels, job.nozzles) {
                (Some(levels), Some(nozzles))
                    if index == 0 && job.ground() == 0 && !area.is_empty() =>
                {
                    if nozzles.slab_on_bed() {
                        interfaces[0].clone_from(&levels[0].dense.areas);
                        area = levels[0].covered()?;
                    }
                    nozzles::slabs_on_bed(levels)
                }
                _ => Vec::new(),
            };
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
                let mut trimming =
                    edge_clip::offset(slices[0], scaled(settings.first_layer_gap), Join::Square)?;
                if !slabs_on_bed.is_empty() {
                    trimming = edge_clip::union_ex(&[trimming, slabs_on_bed].concat())?;
                }
                let spread = scaled(settings.first_layer_expansion).max(0);
                let dense = edge_clip::union_ex(&interfaces.concat())?;
                // A contact on the bed is let be likewise where it is body,
                // no dense layers being asked for.
                let bare: Vec<ExPolygon> = (claims.settings.iter().zip(&tops))
                    .filter(|(own, _)| own.interface_top_layers == 0)
                    .flat_map(|(_, tops)| tops[0].iter().cloned())
                    .collect();
                let bare = edge_clip::intersection(&area, &bare)?;
                let bare = edge_clip::difference(&bare, &dense)?;
                let still = [dense.as_slice(), &bare].concat();
                let body = edge_clip::difference(&area, &still)?;
                let body = raft::spread_out(body, spread, &flow, &trimming)?;
                let body = edge_clip::difference(&body, &still)?;
                let body = edge_clip::union_ex(&[body, bare].concat())?;
                let spacing = flow.spacing / settings.first_layer_density.clamp(0.1, 1.0);
                raft::sheathed(
                    &body,
                    (spacing, settings.angle + 90.0),
                    &flow,
                    Laid::Swept,
                    true,
                    &mut paths,
                )?;
                line.ask(&mut paths);
                if dense.is_empty() {
                    return Ok((paths, body));
                }
                area = edge_clip::union_ex(&[body, dense].concat())?;
            }
            let nominal = settings.flow(height_of(index), false)?;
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
                let contact = edge_clip::intersection(&area, &gathered(&contacts))?;
                let mut contact = claims.piece(&contact, job.held_over(index), at)?;
                if !further.is_empty() {
                    contact = edge_clip::difference(&contact, &further)?;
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
                let contact = edge_clip::intersection(&contact, &gathered(&tops[at]))?;
                let (mut loops, covered) =
                    loops::contact_loops(&contact, &gathered(&held), &line.flow)?;
                if !loops.is_empty() {
                    // Kept off by the contact's fill, not by that of the
                    // interface layers beside it.
                    let covered = edge_clip::intersection(&covered, &contact)?;
                    interfaces[at] = edge_clip::difference(&interfaces[at], &covered)?;
                    own.asks_for(&mut loops);
                    line.ask(&mut loops);
                    paths.extend(loops);
                }
            }
            // The dense layers under a top and over a foot are one to the
            // reference, and are laid as the tops are wherever on the layer
            // it has a top within reach. With a contact on it the feet
            // themselves are too (`generate_support_toolpaths`,
            // `could_merge`).
            if let ([own], [interface], [foot]) =
                (&claims.settings[..], &mut interfaces[..], &mut footings[..])
                && own.interlock.is_none()
                && down == 0
                && !foot.is_empty()
            {
                let reach = (index + own.interface_top_layers).min(count);
                let contact = own.interface_top_layers > 0 && !tops[0][index].is_empty();
                if contact {
                    interface.append(foot);
                } else if own.interface_top_layers > 1
                    && dense[0][index..reach].iter().any(|held| !held.is_empty())
                {
                    let own_foot = edge_clip::intersection(foot, &feet[0][index])?;
                    interface.extend(edge_clip::difference(foot, &own_foot)?);
                    *foot = own_foot;
                }
            }
            for (foot, own) in footings.iter().zip(&claims.settings) {
                if foot.is_empty() {
                    continue;
                }
                let from = paths.len();
                let line = job.line(Kind::Dense, index, 0, level, Some(own))?;
                let gap = own.bottom_interface_spacing;
                let how = (gap, turns[index]);
                job.lay_dense(&joined(foot)?, own, how, index, &line, &mut paths)?;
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
                if down > 0 && down == index {
                    // On the bed, as the first layer is.
                    let open = flow.spacing / settings.first_layer_density.clamp(0.1, 1.0);
                    let how = (open, settings.angle + 90.0);
                    raft::sheathed(areas, how, flow, Laid::Swept, true, &mut paths)?;
                    line.ask(&mut paths[from..]);
                    continue;
                }
                let open = job.open(flow)?;
                if settings.tree_wall_count > 0 {
                    // Within walls the reference lays them as any straight
                    // fill (SupportParameters.hpp, `base_fill_pattern`).
                    let laid = settings.body_laid(Laid::Swept);
                    raft::sheathed(areas, (open, angle), flow, laid, false, &mut paths)?;
                } else {
                    let (role, laid) = (Role::Support, settings.body_laid(Laid::Grid));
                    fill(areas, open, angle, role, flow, laid, &mut paths)?;
                }
                line.ask(&mut paths[from..]);
            }
            if !alone.is_empty() {
                // The body's way, in what dense layers are filled with.
                let line = job.line(Kind::Body, index, 0, None, None)?;
                let (flow, angle) = (&line.flow, settings.body_angle(under[index]));
                let from = paths.len();
                dense::lay_along(&alone, settings, job.open(flow)?, angle, flow, &mut paths)?;
                for path in &mut paths[from..] {
                    path.role = Role::Support;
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
                    let keep = edge_clip::union_ex(&tops[index])?;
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
                let interface = joined(&interface)?;
                if index == 0 {
                    // On the bed they are apart as above it.
                    let apart = job.nominal(&line.flow)?;
                    dense::lay(&interface, own, gap, turns[index], &apart, &mut paths)?;
                    for path in &mut paths[from..] {
                        path.flow = line.flow;
                    }
                } else {
                    let how = (gap, turns[index]);
                    job.lay_dense(&interface, own, how, index, &line, &mut paths)?;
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

/// How many layers with anything of a support, as `has` tells, are under
/// each of `count`, a raft's too: by it a grid's lines turn (SupportCommon.cpp
/// `generate_support_toolpaths`, `support_layer_id`).
fn layers_under(count: usize, has: impl Fn(usize) -> bool) -> Vec<usize> {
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
    /// Solid ones as [`Laid::Swept`].
    Base,
    /// As that pattern lays them however close they are.
    Open,
    /// As the reference's straight fill (`ipRectilinear`) lays them where
    /// it is not solid: on one grid, joined row by row with no limit.
    Swept,
    /// In honeycomb: [`edge_infill::support_cells`].
    Cells,
}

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
    if laid == Laid::Open || laid == Laid::Base && flow.spacing / spacing <= 0.95 {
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
        for region in regions {
            let density = (flow.spacing / spacing).min(1.0);
            let middle = Some(Point2 { x: 0, y: 0 });
            let angle = angle.to_radians();
            let lines = edge_infill::swept_lines(region, flow.spacing, density, angle, middle)?;
            paths.extend(lines.into_iter().map(|points| ExtrusionPath {
                points,
                role,
                flow: *flow,
                in_turn: false,
                part: 0,
            }));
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
