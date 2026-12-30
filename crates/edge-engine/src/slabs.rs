//! Slabs: on a plate printed from nozzles of two sizes the finest nozzle
//! prints every layer and a larger one several layers as one line of their
//! summed height, laid on the last of them (aceRage/EdgeSlicer#1308).
//!
//! Which layers a nozzle takes together is its ladder ([`ladder`]), the
//! same for everything it prints. [`plan`] then says for each region what
//! area of which layers is laid as one slab, so that no slab reaches down
//! into lines another nozzle lays, and none hangs under the part.
//! AdaptiveLayerMerge.cpp has the ladder, PrintObject.cpp
//! `compute_adaptive_merge_groups` the rest.

use edge_clip::{ClipError, Join};
use edge_geom::{ExPolygon, scaled};
use edge_infill::{Surface, SurfaceKind};

use crate::nozzle_process::Laying;

const EPSILON: f64 = 1e-4;

/// The heights a nozzle can lay, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Range {
    pub min: f64,
    pub max: f64,
}

impl Range {
    /// What a nozzle of `diameter` lays (`adaptive_layer_height_range`).
    pub(crate) fn of(diameter: f64) -> Self {
        Self {
            min: 0.2 * diameter,
            max: 0.7 * diameter,
        }
    }

    pub(crate) fn contains(self, height: f64) -> bool {
        height >= self.min - EPSILON && height <= self.max + EPSILON
    }
}

/// Layers `bottom..=top` laid as one line of `height`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Band {
    pub bottom: usize,
    pub top: usize,
    pub height: f64,
}

/// How many layers of `base` a nozzle of `diameter` lays as one beside the
/// finest of `finest`, within `range` (`adaptive_layer_band_size`).
pub(crate) fn band_size(diameter: f64, finest: f64, base: f64, range: Range) -> usize {
    if diameter <= EPSILON || finest <= EPSILON || base <= EPSILON || diameter <= finest + EPSILON {
        return 1;
    }
    let mut size = (diameter / finest + 0.5).floor().max(1.0) as usize;
    while (size as f64) * base + EPSILON < range.min {
        size += 1;
    }
    while size > 1 && (size as f64) * base > range.max + EPSILON {
        size -= 1;
    }
    if (size as f64) * base + EPSILON < range.min {
        1
    } else {
        size
    }
}

/// How many layers of `base` a nozzle lays as one whose process has layers
/// of `height`: the nearest number of whole ones, within `range`
/// (`nozzle_process_band_size`).
pub(crate) fn band_of_height(height: f64, base: f64, range: Range) -> usize {
    let mut size = (height / base + 0.5).floor().max(1.0) as usize;
    if size < 2 {
        return 1;
    }
    while (size as f64) * base + EPSILON < range.min {
        size += 1;
    }
    while size > 1 && (size as f64) * base > range.max + EPSILON {
        size -= 1;
    }
    if (size as f64) * base + EPSILON < range.min {
        1
    } else {
        size
    }
}

/// The range a ladder is cut in: `limits`, unless they hold a single
/// count of layers, which could not cover an odd number of them; then up
/// to the nozzle's diameter, or what the nozzle lays at all
/// (`adaptive_ladder_height_range`).
pub(crate) fn ladder_range(limits: Range, diameter: f64, finest: f64, base: f64) -> Range {
    if band_size(diameter, finest, base, limits) < 2 {
        return limits;
    }
    let tiles = |range: Range| {
        (1..)
            .map(f64::from)
            .take_while(|count| (count + 1.0) * base <= range.max + EPSILON)
            .any(|count| range.contains(count * base))
    };
    let relaxed = Range {
        min: limits.min,
        max: limits.max.max(diameter),
    };
    if tiles(limits) {
        limits
    } else if tiles(relaxed) {
        relaxed
    } else {
        Range::of(diameter)
    }
}

fn total(heights: &[f64], bottom: usize, top: usize) -> f64 {
    heights[bottom..=top].iter().sum()
}

/// Layers `bottom..=top` cut into bands within `range`, each as near
/// `size` layers as they allow; none where no cut serves. Of two as near,
/// from the bed up the regular one is kept and what is left over comes
/// last, and elsewhere the thicker band comes last (`cover_span_from_base`,
/// `cover_span_with_bands`, `split_adaptive_layer_span`).
fn cover(
    heights: &[f64],
    (bottom, top): (usize, usize),
    size: usize,
    range: Range,
    from_base: bool,
) -> Option<Vec<Band>> {
    if bottom > top || top >= heights.len() || size == 0 {
        return None;
    }
    let count = top - bottom + 1;
    // Straying from `size` over the layers from (or up to) each cut, and
    // the next cut on the best way.
    let mut cost: Vec<Option<usize>> = vec![None; count + 1];
    let mut next = vec![0; count + 1];
    let mut bands = Vec::new();
    let band = |from: usize, to: usize| Band {
        bottom: bottom + from,
        top: bottom + to - 1,
        height: total(heights, bottom + from, bottom + to - 1),
    };
    if from_base {
        cost[count] = Some(0);
        for from in (0..count).rev() {
            let mut height = 0.0;
            for to in from + 1..=count {
                height += heights[bottom + to - 1];
                if height > range.max + EPSILON {
                    break;
                }
                let Some(above) = cost[to].filter(|_| range.contains(height)) else {
                    continue;
                };
                let all = above + size.abs_diff(to - from);
                if cost[from]
                    .is_none_or(|best| all < best || (all == best && next[from] - from != size))
                {
                    cost[from] = Some(all);
                    next[from] = to;
                }
            }
        }
        cost[0]?;
        let mut from = 0;
        while from < count {
            bands.push(band(from, next[from]));
            from = next[from];
        }
    } else {
        cost[0] = Some(0);
        for to in 1..=count {
            let mut height = 0.0;
            for from in (0..to).rev() {
                height += heights[bottom + from];
                if height > range.max + EPSILON {
                    break;
                }
                let Some(below) = cost[from].filter(|_| range.contains(height)) else {
                    continue;
                };
                let all = below + size.abs_diff(to - from);
                if cost[to].is_none_or(|best| all <= best) {
                    cost[to] = Some(all);
                    next[to] = from;
                }
            }
        }
        cost[count]?;
        let mut to = count;
        while to > 0 {
            bands.push(band(next[to], to));
            to = next[to];
        }
        bands.reverse();
    }
    Some(bands)
}

/// The top layer of the slab a nozzle lays on the bed where the first layer
/// is too thin for it: the layers from the bed whose sum is nearest half its
/// diameter and no higher than `most`; none where the first layer serves or
/// none fit (`adaptive_first_slab_top`).
pub(crate) fn bed_slab_top(heights: &[f64], diameter: f64, most: f64) -> Option<usize> {
    let mut range = Range::of(diameter);
    range.max = range.max.min(most);
    if heights.len() < 2 || heights[0] >= range.min - EPSILON {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    let mut height = heights[0];
    for (top, own) in heights.iter().enumerate().skip(1) {
        height += own;
        if height > range.max + EPSILON {
            break;
        }
        let off = (height - 0.5 * diameter).abs();
        if range.contains(height) && best.is_none_or(|(_, least)| off < least - EPSILON) {
            best = Some((top, off));
        }
    }
    best.map(|(top, _)| top)
}

/// The bands of a nozzle that takes `size` layers together, over layers of
/// `heights` from the bed up: the first layer is printed as it is and the
/// bands are cut above it. A band of one layer is not listed
/// (`build_adaptive_layer_ladder`, `build_adaptive_layer_bands`, whose
/// marked layers nothing passes).
///
/// `bed_slab` is the top layer of what the region lays as one on the bed,
/// and `nozzle_slab` that of the nozzle's highest such slab, above which
/// everything it prints goes on.
pub(crate) fn ladder(
    heights: &[f64],
    size: usize,
    range: Range,
    bed_slab: Option<usize>,
    nozzle_slab: Option<usize>,
) -> Vec<Band> {
    if heights.len() < 2 || bed_slab.is_some_and(|top| top >= heights.len()) {
        return Vec::new();
    }
    let mut bands: Vec<Band> = (bed_slab.iter())
        .map(|top| Band {
            bottom: 0,
            top: *top,
            height: total(heights, 0, *top),
        })
        .collect();
    let start = bed_slab.max(nozzle_slab).unwrap_or(0) + 1;
    if size >= 2 && start + 1 < heights.len() {
        bands.extend(
            cover(heights, (start, heights.len() - 1), size, range, true)
                .into_iter()
                .flatten()
                .filter(|band| band.top > band.bottom),
        );
    }
    bands
}

/// `band` ended at the last of its layers that has material: none where
/// that leaves nothing a nozzle lays in one
/// (`pull_adaptive_band_top_to_material`).
fn ended_at_material(band: Band, heights: &[f64], range: Range, has: &[bool]) -> Option<Band> {
    if has[band.top] {
        return Some(band);
    }
    let top = (band.bottom..band.top).rev().find(|layer| has[*layer])?;
    let height = total(heights, band.bottom, top);
    (top > band.bottom && range.contains(height)).then_some(Band {
        top,
        height,
        ..band
    })
}

/// One region of one object, as [`plan`] takes it.
pub(crate) struct Printed<'a> {
    /// The diameter of the nozzle its walls print from.
    pub nozzle: f64,
    /// The heights it is laid at ([`ladder_range`]).
    pub range: Range,
    /// How many layers it takes together ([`band_size`]).
    pub size: usize,
    /// Its area on each layer, as sliced.
    pub slices: Vec<&'a [ExPolygon]>,
    /// The top layer of the slab it lays on the bed, where it does
    /// ([`straight_up`], [`bed_slab_top`]).
    pub bed: Option<usize>,
    /// The area of that slab where it is not the first layer's outline
    /// ([`nearly_straight`]).
    pub bed_area: Option<&'a [ExPolygon]>,
    /// How many layers from the bed up it stands straight ([`straight_up`]):
    /// so far up that slab may take what is too thin above it.
    pub stands: usize,
    /// The top layer of the highest slab its nozzle lays on the bed anywhere
    /// on the plate, where it lays one: its bands go on above that, so that
    /// one nozzle has one ladder.
    pub from_bed: Option<usize>,
}

/// How many layers from the bed up region `at` stands as it does on the bed,
/// to within what no line of `diameter` fits in, with nothing of the other
/// `regions` over it. A slab on the bed is laid with the outline of the first
/// layer, so it goes no higher than this. The reference has it go on: a rim
/// one layer high grows to the slab's height, and a part that begins inside
/// the slab loses its lowest layers.
fn straight_up(slices: &[Vec<&[ExPolygon]>], at: usize, diameter: f64) -> Result<usize, ClipError> {
    let on_bed = slices[at].first().copied().unwrap_or(&[]);
    if on_bed.is_empty() {
        return Ok(0);
    }
    for layer in 1..slices[at].len() {
        let own = slices[at][layer];
        let changed = |from: &[ExPolygon], to: &[ExPolygon]| -> Result<bool, ClipError> {
            Ok(!printable(edge_clip::difference(from, to)?, diameter)?.is_empty())
        };
        if own.is_empty() || changed(on_bed, own)? || changed(own, on_bed)? {
            return Ok(layer);
        }
        for others in (slices.iter().enumerate()).filter(|(other, _)| *other != at) {
            let over = edge_clip::intersection(others.1[layer], on_bed)?;
            // A strip as thin as this is where two outlines meet.
            if !edge_clip::opening(&over, scaled(0.05), Join::MITER)?.is_empty() {
                return Ok(layer);
            }
        }
    }
    Ok(slices[at].len())
}

/// The most of a region's ground on the bed, of 1, that a slab may leave out
/// or grow by where it does not stand straight ([`nearly_straight`]).
const JITTER: f64 = 0.15;

/// The slab region `at` lays on the bed where it does not stand straight but
/// nearly so: paint ends a little further in on one layer than on the next.
/// Its top layer, and its area: the region there without what other nozzles
/// have on any of its layers, as the reference has it. None where more than
/// [`JITTER`] of its ground changes: the first layer is then laid as thin as
/// it is, and that is told of ([`crate::bed_slabs`]).
fn nearly_straight(
    slices: &[Vec<&[ExPolygon]>],
    at: usize,
    laying: &Laying,
    heights: &[f64],
) -> Result<Option<(usize, Vec<ExPolygon>)>, ClipError> {
    let own = &slices[at];
    let stands = own.iter().take_while(|layer| !layer.is_empty()).count();
    let Some(top) = bed_slab_top(&heights[..stands], laying.nozzle, laying.range.max) else {
        return Ok(None);
    };
    // What another lays over it from a layer in the slab on would lie on
    // nothing until the slab is laid.
    for (_, slices) in (slices.iter().enumerate()).filter(|(other, _)| *other != at) {
        for island in slices[1..=top].iter().flat_map(|layer| layer.iter()) {
            let island = std::slice::from_ref(island);
            if edge_clip::intersection(island, slices[0])?.is_empty()
                && !edge_clip::intersection(island, own[0])?.is_empty()
            {
                return Ok(None);
            }
        }
    }
    let others: Vec<ExPolygon> = (slices.iter().enumerate())
        .filter(|(other, _)| *other != at)
        .flat_map(|(_, slices)| &slices[..=top])
        .flat_map(|layer| layer.iter().cloned())
        .collect();
    let area = edge_clip::difference(own[top], &edge_clip::union_ex(&others)?)?;
    let area = printable(area, laying.nozzle)?;
    let size = |areas: &[ExPolygon]| areas.iter().map(ExPolygon::area_mm2).sum::<f64>();
    let most = JITTER * size(own[0]);
    for layer in &own[..=top] {
        if size(&edge_clip::difference(layer, &area)?) > most
            || size(&edge_clip::difference(&area, layer)?) > most
        {
            return Ok(None);
        }
    }
    Ok(Some((top, area)))
}

/// An area laid once for several layers, on the last of them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Slab {
    /// The lowest of its layers.
    pub bottom: usize,
    /// The layer it is laid on.
    pub top: usize,
    /// What its layers sum to.
    pub height: f64,
    pub area: Vec<ExPolygon>,
}

/// What a region in slabs lays on a layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Laid {
    /// The slabs that end here: none where a slab above has this layer in
    /// it, or nothing of the region can be laid.
    pub slabs: Vec<Slab>,
    /// What of the region no slab could take: too thin for its nozzle, and
    /// laid by nobody.
    pub lost: Vec<ExPolygon>,
}

/// The slabs of one object.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    /// By region and layer: none where the region prints the layer as it
    /// is sliced.
    pub laid: Vec<Vec<Option<Laid>>>,
    /// By layer, the outline nobody lays anything in: what is on it hangs
    /// over air (`adaptive_suppressed_orphan_area`).
    pub bare: Vec<Vec<ExPolygon>>,
    /// The regions and layers where something of a part is left out: too
    /// thin for its nozzle, with nothing of its own above or below to go
    /// with. The underside of an overhang that begins a little higher for
    /// it is not told of.
    pub left_out: Vec<(usize, usize)>,
}

/// The pieces a nozzle of `diameter` can lay a line in, whole. The area is
/// asked first: two outlines of one shape never meet point for point, and
/// growing or shrinking the slivers between them gives areas that are not
/// there (`adaptive_printable_pieces`).
fn printable(pieces: Vec<ExPolygon>, diameter: f64) -> Result<Vec<ExPolygon>, ClipError> {
    let mut kept = Vec::with_capacity(pieces.len());
    for piece in pieces {
        if piece.area_mm2() >= 0.25 * diameter * diameter
            && !edge_clip::offset(
                std::slice::from_ref(&piece),
                -scaled(0.5 * diameter),
                Join::MITER,
            )?
            .is_empty()
        {
            kept.push(piece);
        }
    }
    Ok(kept)
}

/// The same, each piece cut to where a line fits
/// (`adaptive_printable_core`).
fn printable_core(pieces: Vec<ExPolygon>, diameter: f64) -> Result<Vec<ExPolygon>, ClipError> {
    let mut core = Vec::new();
    for piece in printable(pieces, diameter)? {
        let piece = std::slice::from_ref(&piece);
        let opened = edge_clip::opening(piece, scaled(0.5 * diameter), Join::MITER)?;
        core.extend(edge_clip::intersection(&opened, piece)?);
    }
    printable(core, diameter)
}

/// A band of a region, before what else is in its layers is looked at.
struct Event {
    region: usize,
    band: Band,
}

/// Layers of a region that no slab could take, and what of them.
struct Orphan {
    region: usize,
    bottom: usize,
    top: usize,
    area: Vec<ExPolygon>,
    /// Its bottom hangs over nothing: it is left out, and the slab above
    /// keeps its own bottom and bridges over it.
    floating: bool,
}

/// Where the band `bottom..=low_top` is cut again so that the tail
/// `low_top + 1..=tail_top`, too thin alone, gets enough of its layers: the
/// new top of the lower part.
fn cut_before_tail(
    heights: &[f64],
    (bottom, low_top, tail_top): (usize, usize, usize),
    range: Range,
) -> Option<usize> {
    // What lies on the bed gives nothing away.
    if bottom == 0 || bottom >= low_top || low_top >= tail_top {
        return None;
    }
    if total(heights, low_top + 1, tail_top) >= range.min - EPSILON {
        return None;
    }
    let from = (bottom + 1..=low_top)
        .rev()
        .find(|from| total(heights, *from, tail_top) >= range.min - EPSILON)?;
    (range.contains(total(heights, from, tail_top))
        && range.contains(total(heights, bottom, from - 1)))
    .then_some(from - 1)
}

/// The bands of one region: the ladder's, each ended where the region
/// does, with the layers left over laid as bands of their own or taken by
/// the one above or below. What nothing takes is left to `orphans`. With
/// the bands goes the top of the slab on the bed, which takes the layers
/// above it as any other does, as far up as the part stands straight.
fn bands_of(
    region: usize,
    printed: &Printed<'_>,
    heights: &[f64],
    orphans: &mut Vec<Orphan>,
) -> Result<(Vec<Band>, Option<usize>), ClipError> {
    let (count, range) = (heights.len(), printed.range);
    let mut bed = printed.bed;
    let has: Vec<bool> = (printed.slices.iter()).map(|own| !own.is_empty()).collect();
    let mut covered = vec![false; count];
    covered[..=printed.bed.unwrap_or(0)].fill(true);
    let mut bands: Vec<Band> = Vec::new();
    for band in ladder(heights, printed.size, range, printed.bed, printed.from_bed) {
        // What lies on the bed is settled ([`plan`]).
        if band.bottom == 0 {
            continue;
        }
        if let Some(live) = ended_at_material(band, heights, range, &has) {
            covered[live.bottom..=live.top].fill(true);
            bands.push(live);
        }
    }
    let mut layer = 0;
    while layer < count {
        if covered[layer] || !has[layer] {
            layer += 1;
            continue;
        }
        let mut top = layer;
        while top + 1 < count && !covered[top + 1] && has[top + 1] {
            top += 1;
        }
        let bottom = layer;
        layer = top + 1;
        if let Some(own) = cover(heights, (bottom, top), printed.size, range, false) {
            bands.extend(own);
            continue;
        }
        let below = bands.iter().position(|band| band.top + 1 == bottom);
        let above = bands.iter().position(|band| band.bottom == top + 1);
        // The one above first: it keeps its top, so no height comes up that
        // is not on the ladder.
        let on_bed = bed.is_some_and(|under| under + 1 == bottom) && top < printed.stands;
        let mut take = |bands: &mut Vec<Band>, most: f64| {
            let fits = |height: f64| height >= range.min - EPSILON && height <= most + EPSILON;
            if let Some(at) = above {
                let height = total(heights, bottom, bands[at].top);
                if fits(height) {
                    (bands[at].bottom, bands[at].height) = (bottom, height);
                    return true;
                }
            }
            if let Some(at) = below {
                let height = total(heights, bands[at].bottom, top);
                if fits(height) {
                    (bands[at].top, bands[at].height) = (top, height);
                    return true;
                }
            }
            if on_bed && fits(total(heights, 0, top)) {
                bed = Some(top);
                return true;
            }
            false
        };
        let cut = |bands: &mut Vec<Band>| {
            let Some(at) = below else { return false };
            let own = bands[at];
            let Some(low) = cut_before_tail(heights, (own.bottom, own.top, top), range) else {
                return false;
            };
            bands[at].top = low;
            bands[at].height = total(heights, own.bottom, low);
            bands.push(Band {
                bottom: low + 1,
                top,
                height: total(heights, low + 1, top),
            });
            true
        };
        // What the nozzle lays well first, then up to its whole diameter.
        if !(take(&mut bands, range.max) || cut(&mut bands) || take(&mut bands, printed.nozzle)) {
            let all: Vec<ExPolygon> = (printed.slices[bottom..=top].iter())
                .flat_map(|own| own.iter().cloned())
                .collect();
            orphans.push(Orphan {
                region,
                bottom,
                top,
                area: edge_clip::union_ex(&all)?,
                floating: false,
            });
        }
    }
    Ok((bands, bed))
}

/// How what a slab could not take is taken back, column by column.
#[derive(Clone, Copy, PartialEq)]
enum Recovery {
    /// The slab above reaches down over it.
    FromAbove,
    /// The slab below reaches up over it.
    FromBelow,
    /// It and the slab below are cut again into two.
    Cut,
}

/// Which slabs the regions of one object lay, `heights` being its layers
/// from the bed up and `outlines` what of the whole object is on each
/// (PrintObject.cpp `compute_adaptive_merge_groups`). The first layer is
/// laid as sliced by every nozzle it is not too thin for; one it is too thin
/// for lays a slab on the bed ([`Printed::bed`]) in the first layer's outline.
///
/// A slab never takes a layer where another nozzle's lines lie in its area:
/// there its bottom is raised over them, piece by piece, and what is too
/// thin then goes to the slab above or below, or is left out. What the region
/// has in the band under those lines is laid as slabs of its own. The
/// reference leaves that out without a word, whole layers of a mix painted on
/// where its filaments take turns: it has the band's lower layers covered by
/// what is on its last one, whatever lies between.
pub(crate) fn plan(
    heights: &[f64],
    outlines: &[&[ExPolygon]],
    regions: &[Printed<'_>],
) -> Result<Plan, ClipError> {
    let count = heights.len();
    let mut laid: Vec<Vec<Option<Laid>>> = vec![vec![None; count]; regions.len()];
    let mut out = Plan {
        bare: vec![Vec::new(); count],
        ..Plan::default()
    };
    if count < 2 || regions.iter().all(|region| region.size < 2) {
        out.laid = laid;
        return Ok(out);
    }
    /// A slab, and the lowest layer of the band it was made for: below its
    /// own bottom the region lays nothing either.
    struct Planned {
        region: usize,
        from: usize,
        slab: Slab,
    }
    let mut planned: Vec<Planned> = Vec::new();
    let mut orphans: Vec<Orphan> = Vec::new();
    let mut events: Vec<Event> = Vec::new();
    // What of each layer is taken: every layer a slab goes through, not
    // only the one it is laid on.
    let mut occupied: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    let occupy = |occupied: &mut Vec<Vec<ExPolygon>>, layer: usize, area: &[ExPolygon]| {
        if !area.is_empty() {
            occupied[layer] = edge_clip::union_ex(&[&occupied[layer], area].concat())?;
        }
        Ok::<_, ClipError>(())
    };
    for (region, printed) in regions.iter().enumerate() {
        if printed.size < 2 {
            // Laid as sliced, whatever slabs there are.
            for (layer, own) in printed.slices.iter().enumerate() {
                occupy(&mut occupied, layer, own)?;
            }
            continue;
        }
        let (bands, bed) = bands_of(region, printed, heights, &mut orphans)?;
        let on_bed = (printed.bed_area.filter(|_| bed.is_some())).unwrap_or(printed.slices[0]);
        for layer in 0..=bed.unwrap_or(0) {
            occupy(&mut occupied, layer, on_bed)?;
        }
        if let Some(top) = bed {
            planned.push(Planned {
                region,
                from: 0,
                slab: Slab {
                    bottom: 0,
                    top,
                    height: total(heights, 0, top),
                    area: on_bed.to_vec(),
                },
            });
        }
        events.extend(bands.into_iter().map(|band| Event { region, band }));
    }
    // From the bottom up, the larger nozzle first.
    events.sort_by(|a, b| {
        let (p, q) = (&regions[a.region], &regions[b.region]);
        (a.band.bottom.cmp(&b.band.bottom))
            .then_with(|| {
                if (p.nozzle - q.nozzle).abs() > EPSILON {
                    q.nozzle.total_cmp(&p.nozzle)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .then(a.band.top.cmp(&b.band.top))
            .then(a.region.cmp(&b.region))
    });
    for Event { region, band } in events {
        let printed = &regions[region];
        let (nozzle, range) = (printed.nozzle, printed.range);
        let slices = &printed.slices;
        // The outline of the band's last layer, and what ends lower down in
        // it, on the highest layer it is on. The strip a sloped wall leaves
        // is no such thing: no line fits in it.
        let mut tops: Vec<(usize, Vec<ExPolygon>)> = vec![(band.top, slices[band.top].to_vec())];
        let inside: Vec<ExPolygon> = (slices[band.bottom..band.top].iter())
            .flat_map(|own| own.iter().cloned())
            .collect();
        let mut ends = printable_core(
            edge_clip::difference(&edge_clip::union_ex(&inside)?, slices[band.top])?,
            nozzle,
        )?;
        for layer in (band.bottom..band.top).rev() {
            if ends.is_empty() {
                break;
            }
            let here = printable_core(edge_clip::intersection(&ends, slices[layer])?, nozzle)?;
            if !here.is_empty() {
                ends = edge_clip::difference(&ends, &here)?;
                tops.push((layer, here));
            }
        }
        let mut slabs: Vec<Slab> = Vec::new();
        // Where in `orphans` those of this band begin.
        let own_orphans = orphans.len();
        let mut tops = tops.into_iter();
        let mut under = (band.bottom..band.top).rev();
        loop {
            let (top, area) = match tops.next() {
                Some(own) => own,
                None => {
                    let Some(layer) = under.next() else {
                        break;
                    };
                    let taken: Vec<ExPolygon> = (slabs.iter())
                        .filter(|slab| (slab.bottom..=slab.top).contains(&layer))
                        .map(|slab| &slab.area)
                        .chain(
                            (orphans[own_orphans..].iter())
                                .filter(|orphan| (orphan.bottom..=orphan.top).contains(&layer))
                                .map(|orphan| &orphan.area),
                        )
                        .flat_map(|area| area.iter().cloned())
                        .collect();
                    let left = edge_clip::difference(slices[layer], &taken)?;
                    let over: Vec<ExPolygon> = (occupied[layer + 1..=band.top].iter())
                        .flat_map(|others| others.iter().cloned())
                        .collect();
                    if left.is_empty() || over.is_empty() {
                        continue;
                    }
                    let cut_off = printable_core(edge_clip::intersection(&left, &over)?, nozzle)?;
                    if cut_off.is_empty() {
                        continue;
                    }
                    // Up to its own outline, which a sloped wall has further out.
                    let round = edge_clip::offset(&cut_off, scaled(nozzle), Join::MITER)?;
                    (layer, edge_clip::intersection(&left, &round)?)
                }
            };
            let area = edge_clip::difference(&area, &occupied[top])?;
            if area.is_empty() {
                continue;
            }
            // Where the object has nothing on a layer below, and what is
            // over that is too thin to lay alone, the slab does not hang
            // down into it.
            let mut unsupported: Vec<Vec<ExPolygon>> = Vec::with_capacity(top - band.bottom);
            let mut thin: Vec<ExPolygon> = Vec::new();
            for (layer, outline) in outlines.iter().enumerate().take(top).skip(band.bottom) {
                let open = printable(edge_clip::difference(&area, outline)?, nozzle)?;
                if total(heights, layer + 1, top) < range.min - EPSILON {
                    thin.extend(open.iter().cloned());
                }
                unsupported.push(open);
            }
            let thin = edge_clip::union_ex(&thin)?;
            for open in &mut unsupported {
                *open = if thin.is_empty() {
                    Vec::new()
                } else {
                    printable(edge_clip::intersection(open, &thin)?, nozzle)?
                };
            }
            // Each piece begins right over the highest thing in its way.
            let mut assigned: Vec<ExPolygon> = Vec::new();
            let mut thin_from = None;
            for bottom in band.bottom..=top {
                let height = total(heights, bottom, top);
                if height > nozzle + EPSILON {
                    continue;
                }
                if height < range.min - EPSILON {
                    thin_from = Some(bottom);
                    break;
                }
                let mut in_the_way = assigned.clone();
                for layer in bottom..top {
                    in_the_way.extend(occupied[layer].iter().cloned());
                    in_the_way.extend(unsupported[layer - band.bottom].iter().cloned());
                }
                let clear = edge_clip::difference(&area, &in_the_way)?;
                if clear.is_empty() {
                    continue;
                }
                assigned = edge_clip::union_ex(&[&assigned[..], &clear[..]].concat())?;
                slabs.push(Slab {
                    bottom,
                    top,
                    height,
                    area: clear,
                });
            }
            let left = edge_clip::difference(&area, &assigned)?;
            if let Some(bottom) = thin_from.filter(|_| !left.is_empty()) {
                let floating = match bottom.checked_sub(1) {
                    Some(below) => {
                        !printable(edge_clip::difference(&left, outlines[below])?, nozzle)?
                            .is_empty()
                    }
                    None => false,
                };
                orphans.push(Orphan {
                    region,
                    bottom,
                    top,
                    area: left,
                    floating,
                });
            }
        }
        // With nothing laid the region still lays nothing in these layers,
        // unless all it has there is for the orphans to settle.
        if slabs.is_empty() {
            let mut settled = orphans.len() > own_orphans;
            for (layer, own) in slices
                .iter()
                .enumerate()
                .take(band.top + 1)
                .skip(band.bottom)
            {
                if !settled || own.is_empty() {
                    continue;
                }
                let theirs: Vec<ExPolygon> = (orphans[own_orphans..].iter())
                    .filter(|orphan| (orphan.bottom..=orphan.top).contains(&layer))
                    .flat_map(|orphan| orphan.area.iter().cloned())
                    .collect();
                settled = !theirs.is_empty()
                    && edge_clip::opening(
                        &edge_clip::difference(own, &theirs)?,
                        scaled(0.01),
                        Join::MITER,
                    )?
                    .is_empty();
            }
            if !settled {
                slabs.push(Slab {
                    bottom: band.bottom,
                    top: band.top,
                    height: band.height,
                    area: Vec::new(),
                });
            }
        }
        for slab in slabs {
            for layer in slab.bottom..=slab.top {
                occupy(&mut occupied, layer, &slab.area)?;
            }
            planned.push(Planned {
                region,
                from: band.bottom,
                slab,
            });
        }
    }
    let mut missed: Vec<(usize, usize, Vec<ExPolygon>)> = Vec::new();
    for orphan in orphans {
        let region = &regions[orphan.region];
        let mut left = orphan.area;
        let mut recover = |how: Recovery, most: f64| -> Result<bool, ClipError> {
            for at in 0..planned.len() {
                if left.is_empty() {
                    break;
                }
                let own = &planned[at];
                let slab = &own.slab;
                if own.region != orphan.region || slab.area.is_empty() {
                    continue;
                }
                let touches = match how {
                    Recovery::FromAbove => slab.bottom == orphan.top + 1,
                    _ => slab.bottom != 0 && slab.top + 1 == orphan.bottom,
                };
                if !touches {
                    continue;
                }
                let mut cut = None;
                let fits = match how {
                    Recovery::FromAbove => {
                        total(heights, orphan.bottom, slab.top) <= most + EPSILON
                    }
                    Recovery::FromBelow => {
                        total(heights, slab.bottom, orphan.top) <= most + EPSILON
                    }
                    Recovery::Cut => {
                        let span = (slab.bottom, slab.top, orphan.top);
                        cut = cut_before_tail(heights, span, region.range);
                        cut.is_some()
                    }
                };
                if !fits {
                    continue;
                }
                // The column has to be there on every layer from its new
                // top or bottom on, and nothing of another's in it.
                let mut column = edge_clip::intersection(&slab.area, &left)?;
                let from = cut.unwrap_or(orphan.bottom);
                for (layer, others) in occupied.iter().enumerate().take(orphan.top + 1).skip(from) {
                    column = edge_clip::intersection(&column, region.slices[layer])?;
                    if layer >= orphan.bottom {
                        column = edge_clip::difference(&column, others)?;
                    }
                }
                let column = printable(column, region.nozzle)?;
                if column.is_empty() {
                    continue;
                }
                let piece = |bottom: usize, top: usize| Slab {
                    bottom,
                    top,
                    height: total(heights, bottom, top),
                    area: column.clone(),
                };
                let (from, bottom, top) = (own.from, slab.bottom, slab.top);
                let made: Vec<(usize, Slab)> = match (how, cut) {
                    (Recovery::FromAbove, _) => vec![(from, piece(orphan.bottom, top))],
                    (_, Some(low)) => vec![
                        (from, piece(bottom, low)),
                        (low + 1, piece(low + 1, orphan.top)),
                    ],
                    _ => vec![(from, piece(bottom, orphan.top))],
                };
                let rest = edge_clip::difference(&slab.area, &column)?;
                left = edge_clip::difference(&left, &column)?;
                for layer in orphan.bottom..=orphan.top {
                    occupy(&mut occupied, layer, &column)?;
                }
                let mut made = made.into_iter().map(|(from, slab)| Planned {
                    region: orphan.region,
                    from,
                    slab,
                });
                if rest.is_empty() {
                    if let Some(first) = made.next() {
                        planned[at] = first;
                    }
                } else {
                    planned[at].slab.area = rest;
                }
                planned.extend(made);
            }
            Ok(left.is_empty())
        };
        let (well, whole) = (region.range.max, region.nozzle);
        if !orphan.floating
            && (recover(Recovery::FromAbove, well)?
                || recover(Recovery::FromBelow, well)?
                || recover(Recovery::Cut, well)?
                || recover(Recovery::FromAbove, whole)?
                || recover(Recovery::FromBelow, whole)?)
        {
            continue;
        }
        let layers = laid[orphan.region].iter_mut().enumerate();
        for (layer, own) in layers.take(orphan.top + 1).skip(orphan.bottom) {
            let lost = edge_clip::intersection(&left, region.slices[layer])?;
            if !orphan.floating {
                missed.push((orphan.region, layer, lost.clone()));
            }
            own.get_or_insert_default().lost.extend(lost);
        }
    }
    let mut through: Vec<Vec<ExPolygon>> = vec![Vec::new(); count];
    for Planned { region, from, slab } in planned {
        for layer in from.min(slab.bottom)..=slab.top {
            laid[region][layer].get_or_insert_default();
            through[layer].extend(slab.area.iter().cloned());
        }
        if !slab.area.is_empty() {
            laid[region][slab.top]
                .get_or_insert_default()
                .slabs
                .push(slab);
        }
    }
    for (layer, bare) in out.bare.iter_mut().enumerate() {
        let lost: Vec<ExPolygon> = (laid.iter())
            .filter_map(|own| own[layer].as_ref())
            .flat_map(|own| own.lost.iter().cloned())
            .collect();
        if lost.is_empty() {
            continue;
        }
        let mut carried = std::mem::take(&mut through[layer]);
        for (own, printed) in laid.iter().zip(regions) {
            if own[layer].is_none() {
                carried.extend(printed.slices[layer].iter().cloned());
            }
        }
        *bare = edge_clip::difference(&edge_clip::union_ex(&lost)?, &carried)?;
    }
    for (region, layer, lost) in missed {
        let nobodys = edge_clip::intersection(&lost, &out.bare[layer])?;
        if !printable(nobodys, regions[region].nozzle)?.is_empty() {
            out.left_out.push((region, layer));
        }
    }
    out.left_out.sort_unstable();
    out.left_out.dedup();
    out.laid = laid;
    Ok(out)
}

/// The slabs of everything on a plate, by region and layer; without any,
/// nothing of it is there.
#[derive(Default)]
pub(crate) struct OfPlate {
    laid: Vec<Vec<Option<Laid>>>,
    bare: Vec<Vec<ExPolygon>>,
    /// See [`Plan::left_out`].
    pub(crate) left_out: Vec<(usize, usize)>,
}

/// The fill of a slab.
pub(crate) struct Fill {
    /// Whether it lies on the bed: all of it is the part's bottom then.
    pub on_bed: bool,
    /// How high the slab is.
    pub height: f64,
    /// How many layers it has in it.
    pub layers: usize,
    pub surfaces: Vec<Surface>,
}

/// The widest strip of its ground, in diameters of its nozzle, that a slab on
/// the bed leaves to a finer nozzle ([`give_ground`]).
const GIVEN: f64 = 2.0;

/// Where a nozzle the first layer is too thin for would lay a slab on the
/// bed, but paint of a finer nozzle reaches further in, or begins, on one of
/// the slab's layers: gives that strip of its ground to the finer nozzle,
/// from the bed up to the slab's top, so that the rest stands straight.
///
/// The reference lays the slab without the strip as well, but nobody lays the
/// strip then (PrintObject.cpp `compute_adaptive_merge_groups`): the part
/// begins above the bed there. A strip wider than [`GIVEN`], or one in the
/// middle of the ground, would show as another colour from below, so the
/// ground stays as it is there, and so it does where nothing else lies on
/// the bed; `elsewhere` is whether an object sliced apart from these does.
pub(crate) fn give_ground(
    layings: &[Laying],
    home: &dyn Fn(usize) -> Option<usize>,
    heights: &[f64],
    shares: &mut [Vec<Vec<ExPolygon>>],
    elsewhere: bool,
) -> Result<(), ClipError> {
    let first = heights.first().copied().unwrap_or(0.0);
    let thin = |laying: &Laying| laying.size > 1 && first < Range::of(laying.nozzle).min - EPSILON;
    if shares.len() != layings.len() {
        return Ok(());
    }
    // Strips alone are no first layer: something else has to be laid on it,
    // as in [`of_plate`].
    let laid = |slot: usize| !thin(&layings[slot]) && !shares[slot][0].is_empty();
    if !elsewhere && !(0..layings.len()).any(laid) {
        return Ok(());
    }
    for slot in (0..layings.len()).filter(|slot| thin(&layings[*slot])) {
        let laying = &layings[slot];
        let up = (shares[slot].iter())
            .take_while(|own| !own.is_empty())
            .count();
        let Some(top) = bed_slab_top(&heights[..up], laying.nozzle, laying.range.max) else {
            continue;
        };
        // The finest first: what two of them reach is its.
        let mut others: Vec<usize> = (0..layings.len())
            .filter(|other| *other != slot && home(*other) == home(slot))
            .filter(|other| !thin(&layings[*other]))
            .collect();
        others.sort_by(|a, b| layings[*a].nozzle.total_cmp(&layings[*b].nozzle));
        let ground = shares[slot][0].clone();
        let mut own: Vec<Vec<ExPolygon>> = shares[slot][..=top].to_vec();
        let mut given: Vec<(usize, Vec<Vec<ExPolygon>>)> = Vec::new();
        let mut patch = false;
        for other in others {
            let reach: Vec<ExPolygon> = (shares[other][..=top].iter())
                .flat_map(|layer| layer.iter().cloned())
                .collect();
            let reach = edge_clip::union_ex(&reach)?;
            let mut strips = Vec::with_capacity(top + 1);
            for layer in &mut own {
                strips.push(edge_clip::intersection(layer, &reach)?);
                *layer = edge_clip::difference(layer, &reach)?;
            }
            // A strip as thin as this is where two outlines meet.
            let on_bed = edge_clip::opening(&strips[0], scaled(0.05), Join::MITER)?;
            if on_bed.is_empty() {
                continue;
            }
            // What begins over the middle of the ground would show from
            // below as a patch in it.
            for strip in &on_bed {
                let round =
                    edge_clip::offset(std::slice::from_ref(strip), scaled(0.1), Join::MITER)?;
                patch = patch || edge_clip::difference(&round, &ground)?.is_empty();
            }
            given.push((other, strips));
        }
        let wide = |strips: &[Vec<ExPolygon>]| -> Result<bool, ClipError> {
            let most = scaled(GIVEN * laying.nozzle / 2.0);
            for strip in strips {
                if !edge_clip::opening(strip, most, Join::MITER)?.is_empty() {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        if patch || given.is_empty() || own.iter().any(Vec::is_empty) {
            continue;
        }
        let mut too_wide = false;
        for (_, strips) in &given {
            too_wide = too_wide || wide(strips)?;
        }
        let alone: Vec<Vec<&[ExPolygon]>> = vec![own.iter().map(Vec::as_slice).collect()];
        if too_wide || straight_up(&alone, 0, laying.nozzle)? <= top {
            continue;
        }
        for (other, strips) in given {
            for (layer, strip) in shares[other].iter_mut().zip(strips) {
                if !strip.is_empty() {
                    *layer = edge_clip::union_ex(&[&layer[..], &strip[..]].concat())?;
                }
            }
        }
        for (layer, own) in shares[slot].iter_mut().zip(own) {
            *layer = own;
        }
    }
    Ok(())
}

/// The slabs of each region, those of one object (`home`) settled together
/// over the layers it has. `share` is a region's area on a layer, `outlines`
/// the plate's. `from_bed` is there where a nozzle the first layer is too thin
/// for may lay a slab there instead, and has the sizes of those that lay one
/// under supports; `elsewhere` is whether an object that is
/// sliced apart from these lays the plate's first layer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn of_plate<'a>(
    layings: &[Laying],
    home: &dyn Fn(usize) -> Option<usize>,
    heights: &[f64],
    outlines: &[&[ExPolygon]],
    share: &dyn Fn(usize, usize) -> &'a [ExPolygon],
    from_bed: Option<&[f64]>,
    elsewhere: bool,
) -> Result<OfPlate, ClipError> {
    let mut out = OfPlate {
        laid: vec![vec![None; heights.len()]; layings.len()],
        bare: vec![Vec::new(); heights.len()],
        left_out: Vec::new(),
    };
    let mut homes: Vec<Option<usize>> = (0..layings.len()).map(home).collect();
    homes.sort_unstable();
    homes.dedup();
    let slots_of = |object: Option<usize>| -> (Vec<usize>, usize) {
        let slots: Vec<usize> = (0..layings.len())
            .filter(|slot| home(*slot) == object)
            .collect();
        let count = (0..heights.len())
            .rev()
            .find(|layer| slots.iter().any(|slot| !share(*slot, *layer).is_empty()))
            .map_or(0, |last| last + 1);
        (slots, count)
    };
    // The slabs on the bed first, over the whole plate: a nozzle goes on
    // above its highest, whatever it prints (Print.cpp
    // `plate_bed_slab_nozzles`).
    let mut beds: Vec<Option<usize>> = vec![None; layings.len()];
    let mut stands = vec![0; layings.len()];
    let mut near: Vec<Option<Vec<ExPolygon>>> = vec![None; layings.len()];
    let first = heights.first().copied().unwrap_or(0.0);
    let thin = |laying: &Laying| laying.size > 1 && first < Range::of(laying.nozzle).min - EPSILON;
    if from_bed.is_some() && layings.iter().any(thin) {
        for object in &homes {
            let (slots, count) = slots_of(*object);
            // No slab is higher than its nozzle is wide.
            let within = |layer: &usize| {
                let widest = (slots.iter()).fold(0.0, |most, slot| layings[*slot].nozzle.max(most));
                total(heights, 0, *layer) <= widest
            };
            let low: Vec<usize> = (0..count).take_while(within).collect();
            let slices: Vec<Vec<&[ExPolygon]>> = (slots.iter())
                .map(|slot| low.iter().map(|layer| share(*slot, *layer)).collect())
                .collect();
            for (at, slot) in slots
                .iter()
                .enumerate()
                .filter(|(_, at)| thin(&layings[**at]))
            {
                let laying = &layings[*slot];
                let up = straight_up(&slices, at, laying.nozzle)?;
                stands[*slot] = up;
                beds[*slot] = bed_slab_top(&heights[..up], laying.nozzle, laying.range.max);
                if beds[*slot].is_none()
                    && let Some((top, area)) = nearly_straight(&slices, at, laying, heights)?
                {
                    (beds[*slot], near[*slot]) = (Some(top), Some(area));
                }
            }
        }
        // The plate has a first layer: something has to be laid on it.
        let laid = |slot: usize| beds[slot].is_none() && !share(slot, 0).is_empty();
        if !elsewhere && !(0..layings.len()).any(laid) {
            beds.fill(None);
        }
    }
    // Those of supports count as well, so that a part and what holds it up
    // are laid on the same layers (PrintObject.cpp
    // `compute_adaptive_merge_groups`, `bed_slab_nozzles`).
    let held_up = from_bed.unwrap_or_default();
    let from_bed = |nozzle: f64| {
        let same = |own: f64| (own - nozzle).abs() < EPSILON;
        (beds.iter().zip(layings))
            .filter(|(_, laying)| same(laying.nozzle))
            .filter_map(|(bed, laying)| {
                let under = (held_up.iter().any(|own| same(*own)) && laying.size > 1)
                    .then(|| bed_slab_top(heights, laying.nozzle, laying.range.max))
                    .flatten();
                (*bed).max(under)
            })
            .max()
    };
    for object in homes {
        let (slots, count) = slots_of(object);
        let printed: Vec<Printed<'_>> = (slots.iter())
            .map(|slot| Printed {
                nozzle: layings[*slot].nozzle,
                range: layings[*slot].range,
                size: layings[*slot].size,
                slices: (0..count).map(|layer| share(*slot, layer)).collect(),
                bed: beds[*slot],
                bed_area: near[*slot].as_deref(),
                stands: stands[*slot],
                from_bed: from_bed(layings[*slot].nozzle),
            })
            .collect();
        let own = plan(&heights[..count], &outlines[..count], &printed)?;
        (out.left_out).extend((own.left_out.iter()).map(|(at, layer)| (slots[*at], *layer)));
        for (slot, laid) in slots.iter().zip(own.laid) {
            for (layer, laid) in laid.into_iter().enumerate() {
                out.laid[*slot][layer] = laid;
            }
        }
        for (all, bare) in out.bare.iter_mut().zip(own.bare) {
            all.extend(bare);
        }
    }
    Ok(out)
}

impl OfPlate {
    /// What region `slot` lays on a layer it does not print as sliced.
    pub(crate) fn at(&self, slot: usize, layer: usize) -> Option<&Laid> {
        self.laid.get(slot)?.get(layer)?.as_ref()
    }

    /// Whether region `slot` lays slabs anywhere.
    pub(crate) fn takes_part(&self, slot: usize) -> bool {
        (self.laid.get(slot)).is_some_and(|own| own.iter().any(Option::is_some))
    }

    /// The top layer of the slab region `slot` lays on the bed, if it does.
    pub(crate) fn bed(&self, slot: usize) -> Option<usize> {
        (self.laid.get(slot)?.iter()).position(|laid| {
            (laid.iter().flat_map(|laid| &laid.slabs)).any(|slab| slab.bottom == 0)
        })
    }

    /// `outline`, of layer `layer`, less what nobody could lay of it.
    pub(crate) fn carried(
        &self,
        layer: usize,
        outline: &[ExPolygon],
    ) -> Result<Vec<ExPolygon>, ClipError> {
        match self.bare.get(layer) {
            Some(bare) if !bare.is_empty() => edge_clip::difference(outline, bare),
            _ => Ok(outline.to_vec()),
        }
    }

    /// What lies under the slabs each region lays, by layer: the outline
    /// below the lowest layer in each, `outlines` being the plate's. The
    /// layer right under the one a slab is laid on is part of the slab.
    /// Empty without slabs.
    pub(crate) fn ground(
        &self,
        outlines: &[&[ExPolygon]],
    ) -> Result<Vec<Vec<Option<Vec<ExPolygon>>>>, ClipError> {
        if !(0..self.laid.len()).any(|slot| self.takes_part(slot)) {
            return Ok(Vec::new());
        }
        let under = |laid: &Laid| -> Result<Option<Vec<ExPolygon>>, ClipError> {
            let size = |slab: &Slab| slab.area.iter().map(ExPolygon::area_mm2).sum::<f64>();
            let mut slabs: Vec<&Slab> = laid.slabs.iter().collect();
            slabs.sort_by(|a, b| size(b).total_cmp(&size(a)));
            let mut out: Option<Vec<ExPolygon>> = None;
            for slab in slabs {
                let own = match slab.bottom.checked_sub(1) {
                    Some(below) => self.carried(below, outlines[below])?,
                    // The bed is under all of it.
                    None => slab.area.clone(),
                };
                out = Some(match out {
                    None => own,
                    // Beside the largest, each by what is under itself.
                    Some(all) => {
                        let mut all = edge_clip::difference(&all, &slab.area)?;
                        all.extend(edge_clip::intersection(&own, &slab.area)?);
                        edge_clip::union_ex(&all)?
                    }
                });
            }
            Ok(out)
        };
        (self.laid.iter())
            .map(|own| {
                (own.iter())
                    .map(|laid| match laid {
                        Some(laid) => under(laid),
                        None => Ok(None),
                    })
                    .collect()
            })
            .collect()
    }

    /// Takes the fill of region `slot`'s slabs out of its layers (by layer
    /// in `surfaces`, which keep what is laid at their own height), and
    /// gives it by the layer it is laid on.
    ///
    /// What is solid on any of a slab's layers is solid in the slab: its
    /// tops and bridges as they are, a top or a bottom lower down in it as
    /// solid fill, since the slab goes on past it. Only a bottom that begins
    /// on the layer the slab is laid on is laid apart, at that layer's
    /// height (PrintObject.cpp `combine_adaptive_infill`).
    pub(crate) fn fold_fill(
        &self,
        slot: usize,
        surfaces: &mut [Vec<Surface>],
    ) -> Result<Vec<Vec<Fill>>, ClipError> {
        let mut thick: Vec<Vec<Fill>> = Vec::new();
        thick.resize_with(surfaces.len(), Vec::new);
        if !self.takes_part(slot) {
            return Ok(thick);
        }
        let areas = |own: &[Surface], which: &dyn Fn(SurfaceKind) -> bool| -> Vec<ExPolygon> {
            (own.iter().filter(|surface| which(surface.kind)))
                .map(|surface| surface.area.clone())
                .collect()
        };
        for (layer, out) in thick.iter_mut().enumerate() {
            let Some(laid) = self.at(slot, layer) else {
                continue;
            };
            for slab in &laid.slabs {
                if slab.bottom == 0 {
                    // The part's first layer, only thicker (PrintObject.cpp
                    // `prepare_infill`).
                    let all = edge_clip::union_ex(&areas(&surfaces[layer], &|_| true))?;
                    out.push(Fill {
                        on_bed: true,
                        height: slab.height,
                        layers: slab.top + 1,
                        surfaces: (edge_clip::intersection(&all, &slab.area)?.into_iter())
                            .map(|area| Surface {
                                kind: SurfaceKind::Bottom,
                                area,
                                angle: None,
                            })
                            .collect(),
                    });
                    continue;
                }
                let fill = areas(&surfaces[layer], &|kind| !is_bottom(kind));
                let bottoms = areas(&surfaces[layer], &is_bottom);
                let area = edge_clip::intersection(&edge_clip::union_ex(&fill)?, &slab.area)?;
                let area = edge_clip::difference(&area, &bottoms)?;
                if area.is_empty() {
                    continue;
                }
                let mut left = area;
                let mut own = Vec::new();
                let mut claim = |surface: &Surface, kind: SurfaceKind| -> Result<(), ClipError> {
                    let piece = std::slice::from_ref(&surface.area);
                    for area in edge_clip::intersection(piece, &left)? {
                        own.push(Surface {
                            kind,
                            area,
                            angle: surface.angle,
                        });
                    }
                    left = edge_clip::difference(&left, piece)?;
                    Ok(())
                };
                let span = &surfaces[slab.bottom..=layer];
                for surface in &surfaces[layer] {
                    if surface.kind == SurfaceKind::Top {
                        claim(surface, SurfaceKind::Top)?;
                    }
                }
                for surface in span.iter().flatten() {
                    if is_bridge(surface.kind) {
                        claim(surface, surface.kind)?;
                    }
                }
                for surface in span.iter().flatten() {
                    match surface.kind {
                        SurfaceKind::Sparse => {}
                        _ => claim(surface, SurfaceKind::InternalSolid)?,
                    }
                }
                for surface in &surfaces[layer] {
                    claim(surface, surface.kind)?;
                }
                out.push(Fill {
                    on_bed: false,
                    height: slab.height,
                    layers: slab.top - slab.bottom + 1,
                    surfaces: own,
                });
            }
        }
        // Read before anything was taken out: what is left on the layers.
        for (layer, own) in surfaces.iter_mut().enumerate() {
            let Some(laid) = self.at(slot, layer) else {
                continue;
            };
            let within: Vec<ExPolygon> = (laid.slabs.iter())
                .filter(|slab| slab.bottom > 0)
                .flat_map(|slab| slab.area.iter().cloned())
                .collect();
            let mut kept = Vec::new();
            for surface in own.iter().filter(|surface| is_bottom(surface.kind)) {
                let piece = std::slice::from_ref(&surface.area);
                for area in edge_clip::intersection(piece, &within)? {
                    kept.push(Surface {
                        kind: surface.kind,
                        area,
                        angle: surface.angle,
                    });
                }
            }
            *own = kept;
        }
        Ok(thick)
    }
}

fn is_bottom(kind: SurfaceKind) -> bool {
    matches!(
        kind,
        SurfaceKind::Bottom | SurfaceKind::Bridge | SurfaceKind::OverSupport
    )
}

fn is_bridge(kind: SurfaceKind) -> bool {
    matches!(kind, SurfaceKind::Bridge | SurfaceKind::InternalBridge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Point2, Polygon};

    const WIDE: Range = Range {
        min: 0.16,
        max: 0.56,
    };

    fn spans(bands: &[Band]) -> Vec<(usize, usize)> {
        bands.iter().map(|band| (band.bottom, band.top)).collect()
    }

    #[test]
    fn a_nozzle_takes_as_many_layers_as_it_is_wider() {
        assert_eq!(band_size(0.8, 0.4, 0.2, WIDE), 2);
        assert_eq!(band_size(0.4, 0.4, 0.2, Range::of(0.4)), 1);
        // One in four of a 0.2 mm nozzle's.
        assert_eq!(band_size(0.8, 0.2, 0.1, WIDE), 4);
        // Held to what the nozzle lays, both ways.
        assert_eq!(band_size(0.8, 0.2, 0.2, WIDE), 2);
        assert_eq!(band_size(0.8, 0.4, 0.05, WIDE), 4);
        assert_eq!(band_size(0.8, 0.4, 0.6, WIDE), 1);
    }

    /// NozzleProcess.cpp `nozzle_process_band_size`: 0.4 on layers of 0.2
    /// is two, 0.24 is one.
    #[test]
    fn a_chosen_process_says_how_many_layers_a_nozzle_takes() {
        assert_eq!(band_of_height(0.4, 0.2, WIDE), 2);
        assert_eq!(band_of_height(0.24, 0.2, WIDE), 1);
        assert_eq!(band_of_height(0.4, 0.1, WIDE), 4);
        assert_eq!(band_of_height(0.32, 0.1, WIDE), 3);
        // Held to what the nozzle lays, both ways.
        assert_eq!(band_of_height(0.8, 0.1, WIDE), 5);
        assert_eq!(band_of_height(0.1, 0.05, WIDE), 4);
        assert_eq!(band_of_height(0.6, 0.3, Range { min: 0.7, max: 0.8 }), 1);
    }

    #[test]
    fn a_window_of_one_count_is_widened() {
        // 0.24 to 0.56 at 0.2 mm holds two layers alone: an odd number of
        // layers could not be cut.
        let narrow = Range {
            min: 0.24,
            max: 0.56,
        };
        let widened = ladder_range(narrow, 0.8, 0.4, 0.2);
        assert_eq!((widened.min, widened.max), (0.24, 0.8));
        assert_eq!(ladder_range(WIDE, 0.8, 0.4, 0.2), WIDE);
    }

    #[test]
    fn ladders_leave_the_short_band_on_top() {
        // AdaptiveLayerMerge.hpp: eight layers in fives are 5 + 3.
        let five = Range { min: 0.1, max: 1.0 };
        let cut = cover(&[0.1; 8], (0, 7), 5, five, true).unwrap();
        assert_eq!(spans(&cut), [(0, 4), (5, 7)]);
        // 21 layers of 0.2 mm for a 0.8 nozzle: the first as sliced, then
        // two at a time; one more is not a band.
        let bands = ladder(&[0.2; 21], 2, WIDE, None, None);
        assert_eq!(bands.len(), 10);
        assert_eq!((bands[0].bottom, bands[9].top), (1, 20));
        assert_eq!(ladder(&[0.2; 22], 2, WIDE, None, None), bands);
        assert!(ladder(&[0.2; 21], 1, WIDE, None, None).is_empty());
        // Over a slab on the bed the ladder goes on above it, and above the
        // nozzle's slab where this region has none.
        let on_bed = ladder(&[0.1; 12], 2, WIDE, Some(3), Some(3));
        assert_eq!(spans(&on_bed)[..2], [(0, 3), (4, 5)]);
        assert!((on_bed[0].height - 0.4).abs() < 1e-9);
        let off = ladder(&[0.1; 12], 2, WIDE, None, Some(3));
        assert_eq!(spans(&off)[0], (4, 5));
    }

    #[test]
    fn the_slab_on_the_bed_is_nearest_half_the_nozzle() {
        assert_eq!(bed_slab_top(&[0.1; 10], 0.8, 0.56), Some(3));
        assert_eq!(bed_slab_top(&[0.2; 10], 0.8, 0.56), None);
        assert_eq!(bed_slab_top(&[0.1], 0.8, 0.56), None);
        // Where a finer nozzle prints part of it, no higher than that lays.
        assert_eq!(bed_slab_top(&[0.1; 10], 0.8, 0.28), Some(1));
        assert_eq!(bed_slab_top(&[0.1; 10], 0.8, 0.14), None);
    }

    #[test]
    fn a_thin_tail_takes_layers_of_the_band_below() {
        // 0.5 + 0.1 becomes 0.4 + 0.2 for a 0.8 nozzle.
        assert_eq!(cut_before_tail(&[0.1; 8], (1, 5, 6), WIDE), Some(4));
        // Not what lies on the bed, nor a tail that is thick enough.
        assert_eq!(cut_before_tail(&[0.1; 8], (0, 5, 6), WIDE), None);
        assert_eq!(cut_before_tail(&[0.1; 8], (1, 4, 6), WIDE), None);
    }

    fn block(x0: f64, x1: f64) -> Vec<ExPolygon> {
        let points = [(x0, 0.0), (x1, 0.0), (x1, 10.0), (x0, 10.0)];
        vec![ExPolygon {
            contour: Polygon {
                points: points
                    .iter()
                    .map(|(x, y)| Point2::from_mm(*x, *y))
                    .collect(),
            },
            holes: Vec::new(),
        }]
    }

    fn area(of: &[ExPolygon]) -> f64 {
        of.iter().map(ExPolygon::area_mm2).sum()
    }

    /// The slabs of a coarse region and a fine one over layers of 0.2 mm,
    /// with the volume laid for each.
    fn planned(coarse: &[Vec<ExPolygon>], fine: &[Vec<ExPolygon>]) -> (Plan, f64) {
        let heights = vec![0.2; coarse.len()];
        let all: Vec<Vec<ExPolygon>> = (coarse.iter().zip(fine))
            .map(|(a, b)| edge_clip::union_ex(&[&a[..], &b[..]].concat()).unwrap())
            .collect();
        let outlines: Vec<&[ExPolygon]> = all.iter().map(Vec::as_slice).collect();
        let region = |nozzle: f64, size: usize, own: &'static str| Printed {
            nozzle,
            range: Range::of(nozzle),
            size,
            slices: match own {
                "coarse" => coarse.iter().map(Vec::as_slice).collect(),
                _ => fine.iter().map(Vec::as_slice).collect(),
            },
            bed: None,
            bed_area: None,
            stands: 0,
            from_bed: None,
        };
        let plan = plan(
            &heights,
            &outlines,
            &[region(0.8, 2, "coarse"), region(0.4, 1, "fine")],
        )
        .unwrap();
        let laid: f64 = (0..heights.len())
            .map(|layer| match &plan.laid[0][layer] {
                Some(own) => own
                    .slabs
                    .iter()
                    .map(|slab| slab.height * area(&slab.area))
                    .sum(),
                None => 0.2 * area(&coarse[layer]),
            })
            .sum();
        assert!(
            plan.laid[1].iter().all(Option::is_none),
            "the fine region prints as sliced"
        );
        (plan, laid)
    }

    /// What a 0.8 mm nozzle and a 0.2 mm one lay on layers of 0.1 mm:
    /// the slab the larger lays on the bed, and the lowest layer each of its
    /// slabs takes.
    fn on_the_bed(
        coarse: &[Vec<ExPolygon>],
        fine: &[Vec<ExPolygon>],
        most: f64,
        may: bool,
    ) -> (Option<usize>, Vec<(usize, usize)>) {
        let layings = [(0.8, 4), (0.2, 1)].map(|(nozzle, size)| Laying {
            nozzle,
            range: Range {
                max: Range::of(nozzle).max.min(most),
                ..Range::of(nozzle)
            },
            size,
        });
        let all: Vec<Vec<ExPolygon>> = (coarse.iter().zip(fine))
            .map(|(a, b)| edge_clip::union_ex(&[&a[..], &b[..]].concat()).unwrap())
            .collect();
        let outlines: Vec<&[ExPolygon]> = all.iter().map(Vec::as_slice).collect();
        let share = |slot: usize, layer: usize| [coarse, fine][slot][layer].as_slice();
        let heights = vec![0.1; coarse.len()];
        let plan = of_plate(
            &layings,
            &|_| None,
            &heights,
            &outlines,
            &share,
            may.then_some(&[]),
            false,
        )
        .unwrap();
        let slabs = (plan.laid[0].iter().flatten())
            .flat_map(|laid| &laid.slabs)
            .map(|slab| (slab.bottom, slab.top))
            .collect();
        (plan.bed(0), slabs)
    }

    #[test]
    fn a_nozzle_the_first_layer_is_too_thin_for_lays_a_slab_on_the_bed() {
        let fine = vec![block(20.0, 30.0); 12];
        let coarse = vec![block(0.0, 10.0); 12];
        let (bed, slabs) = on_the_bed(&coarse, &fine, 1.0, true);
        assert_eq!(bed, Some(3));
        assert_eq!(slabs, [(0, 3), (4, 7), (8, 11)]);
        // No higher than the finer nozzle of the same part lays.
        assert_eq!(on_the_bed(&coarse, &fine, 0.28, true).0, Some(1));
        // On a raft; and where nobody else lays the first layer.
        assert_eq!(on_the_bed(&coarse, &fine, 1.0, false).0, None);
        let none = vec![Vec::new(); 12];
        assert_eq!(on_the_bed(&coarse, &none, 1.0, true).0, None);
    }

    /// A part above the bed goes by the slab the same nozzle lays under
    /// supports: 0.4 mm on the bed and then four layers at a time, where it
    /// would else count from the second layer.
    #[test]
    fn a_part_goes_by_the_slab_under_its_supports() {
        let layings = [(0.8, 4), (0.2, 1)].map(|(nozzle, size)| Laying {
            nozzle,
            range: Range::of(nozzle),
            size,
        });
        let mut coarse = vec![block(0.0, 10.0); 16];
        coarse[..5].fill(Vec::new());
        let fine = vec![block(10.0, 20.0); 16];
        let all: Vec<Vec<ExPolygon>> = (coarse.iter().zip(&fine))
            .map(|(a, b)| edge_clip::union_ex(&[&a[..], &b[..]].concat()).unwrap())
            .collect();
        let outlines: Vec<&[ExPolygon]> = all.iter().map(Vec::as_slice).collect();
        let share = |slot: usize, layer: usize| [&coarse, &fine][slot][layer].as_slice();
        let tops = |held_up: Option<&[f64]>| -> Vec<usize> {
            let heights = [0.1; 16];
            let plan = of_plate(
                &layings,
                &|_| None,
                &heights,
                &outlines,
                &share,
                held_up,
                false,
            )
            .unwrap();
            (plan.laid[0].iter().flatten())
                .flat_map(|laid| &laid.slabs)
                .filter(|slab| slab.top < 15)
                .map(|slab| slab.top)
                .collect()
        };
        assert_eq!(bed_slab_top(&[0.1; 16], 0.8, f64::INFINITY), Some(3));
        assert_eq!(tops(Some(&[])), [8, 12]);
        assert_eq!(tops(Some(&[0.6])), [8, 12]);
        assert_eq!(tops(Some(&[0.8])), [7, 11]);
        assert_eq!(tops(None), [8, 12]);
    }

    #[test]
    fn a_slab_on_the_bed_takes_what_is_too_thin_above_it() {
        // Of five layers the slab of 0.4 mm leaves one, which nothing else
        // could lay.
        let mut fine = vec![block(20.0, 30.0); 12];
        for (high, slabs) in [(5, vec![(0, 4)]), (6, vec![(0, 3), (4, 5)])] {
            let mut coarse = vec![Vec::new(); 12];
            coarse[..high].fill(block(0.0, 10.0));
            assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).1, slabs, "{high}");
        }
        // The nozzle goes on above the slab it would lay all the same.
        let coarse = |high: usize| {
            let mut coarse = vec![Vec::new(); 12];
            coarse[..high].fill(block(0.0, 10.0));
            coarse
        };
        let layings = [(0.8, 4), (0.2, 1), (0.8, 4)].map(|(nozzle, size)| Laying {
            nozzle,
            range: Range::of(nozzle),
            size,
        });
        let (short, tall) = (coarse(5), vec![block(40.0, 50.0); 12]);
        let slices = [&short, &fine, &tall];
        let all: Vec<Vec<ExPolygon>> = (0..12)
            .map(|layer| slices.map(|own| own[layer].clone()).concat())
            .collect();
        let outlines: Vec<&[ExPolygon]> = all.iter().map(Vec::as_slice).collect();
        let share = |slot: usize, layer: usize| slices[slot][layer].as_slice();
        let plan = of_plate(
            &layings,
            &|_| None,
            &[0.1; 12],
            &outlines,
            &share,
            Some(&[]),
            false,
        )
        .unwrap();
        assert_eq!((plan.bed(0), plan.bed(2)), (Some(4), Some(3)));
        assert!(plan.left_out.is_empty());
        // Not where the fifth layer is another shape: it is told of.
        let mut short = coarse(5);
        short[4] = block(3.0, 7.0);
        fine.iter_mut().for_each(|own| own.truncate(1));
        let slices = [&short, &fine, &tall];
        let share = |slot: usize, layer: usize| slices[slot][layer].as_slice();
        let plan = of_plate(
            &layings,
            &|_| None,
            &[0.1; 12],
            &outlines,
            &share,
            Some(&[]),
            false,
        )
        .unwrap();
        assert_eq!(plan.bed(0), Some(3));
        assert_eq!(plan.left_out, [(0, 4)]);
    }

    #[test]
    fn a_slab_on_the_bed_goes_no_higher_than_its_part_stands_straight() {
        let fine = vec![block(20.0, 30.0); 12];
        // A foot two layers high, and one of a single layer.
        for (high, slab) in [(2, Some(1)), (1, None)] {
            let mut coarse = vec![block(0.0, 10.0); 12];
            coarse[high..].fill(block(3.0, 7.0));
            assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).0, slab, "{high}");
            // The same where it widens there.
            let mut coarse = vec![block(0.0, 10.0); 12];
            coarse[..high].fill(block(3.0, 7.0));
            assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).0, slab, "{high}");
        }
        // Nor into what the finer nozzle prints on it.
        let mut coarse = vec![block(0.0, 10.0); 12];
        let mut fine = fine;
        coarse[2..].fill(block(0.0, 5.0));
        fine[2..].fill([block(5.0, 10.0), block(20.0, 30.0)].concat());
        assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).0, Some(1));
    }

    #[test]
    fn paint_that_ends_further_in_above_the_bed_still_gets_a_slab() {
        // The colours meet at 10 mm on the first layer and at `edge` above.
        let painted = |edge: f64, begins: bool| {
            let mut coarse = vec![block(0.0, edge); 12];
            coarse[0] = block(0.0, 10.0);
            let mut fine = vec![block(edge, 20.0); 12];
            fine[0] = block(10.0, 20.0);
            if begins {
                // Its own ground lies apart, and it begins over the other's.
                fine[0] = block(30.0, 40.0);
                fine[1..].fill([block(edge, 10.0), block(30.0, 40.0)].concat());
            }
            (coarse, fine)
        };
        let (coarse, fine) = painted(9.0, false);
        assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).0, Some(3));
        // In what is the larger nozzle's on every layer of it.
        let layings = [(0.8, 4), (0.2, 1)].map(|(nozzle, size)| Laying {
            nozzle,
            range: Range::of(nozzle),
            size,
        });
        let slices = [&coarse, &fine];
        let all: Vec<Vec<ExPolygon>> = (0..12)
            .map(|layer| slices.map(|own| own[layer].clone()).concat())
            .collect();
        let outlines: Vec<&[ExPolygon]> = all.iter().map(Vec::as_slice).collect();
        let share = |slot: usize, layer: usize| slices[slot][layer].as_slice();
        let plan = of_plate(
            &layings,
            &|_| None,
            &[0.1; 12],
            &outlines,
            &share,
            Some(&[]),
            false,
        )
        .unwrap();
        let laid: f64 = (plan.at(0, 3).unwrap().slabs.iter())
            .flat_map(|slab| &slab.area)
            .map(ExPolygon::area_mm2)
            .sum();
        assert!(
            (laid / coarse[1][0].area_mm2() - 1.0).abs() < 1e-3,
            "{laid}"
        );
        // Not where more of the ground would be left bare, nor under what
        // begins over it before the slab is laid.
        for (edge, begins) in [(8.0, false), (9.0, true)] {
            let (coarse, fine) = painted(edge, begins);
            assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).0, None, "{edge}");
        }
    }

    /// The shares on layers of 0.1 mm of a 0.8 mm nozzle and a 0.2 mm one
    /// after [`give_ground`].
    fn shared(
        coarse: &[Vec<ExPolygon>],
        fine: &[Vec<ExPolygon>],
        elsewhere: bool,
    ) -> [Vec<Vec<ExPolygon>>; 2] {
        let layings = [(0.8, 4), (0.2, 1)].map(|(nozzle, size)| Laying {
            nozzle,
            range: Range::of(nozzle),
            size,
        });
        let mut shares = [coarse.to_vec(), fine.to_vec()];
        give_ground(&layings, &|_| None, &[0.1; 12], &mut shares, elsewhere).unwrap();
        shares
    }

    #[test]
    fn a_finer_nozzle_lays_the_strip_its_paint_takes_of_a_slabs_ground() {
        // The colours meet at 10 mm on the first layer and at 8.45 above:
        // more than a slab may leave bare.
        let mut coarse = vec![block(0.0, 8.45); 12];
        coarse[0] = block(0.0, 10.0);
        let mut fine = vec![block(8.45, 20.0); 12];
        fine[0] = block(10.0, 20.0);
        let near = |of: &[ExPolygon], size: &[ExPolygon]| (area(of) - area(size)).abs() < 1e-3;
        assert_eq!(on_the_bed(&coarse, &fine, 1.0, true).0, None);
        let [slab, strip] = shared(&coarse, &fine, false);
        assert!(near(&slab[0], &block(0.0, 8.45)));
        assert!(near(&strip[0], &block(8.45, 20.0)));
        assert_eq!(on_the_bed(&slab, &strip, 1.0, true).0, Some(3));
        // Nothing changes over the slab, nor where all stands straight.
        assert_eq!((&slab[4..], &strip[4..]), (&coarse[4..], &fine[4..]));
        let straight = [vec![block(0.0, 10.0); 12], vec![block(10.0, 20.0); 12]];
        assert_eq!(shared(&straight[0], &straight[1], false), straight);

        // Not a strip as wide as this, which shows from below.
        let mut wide = coarse.clone();
        wide[1..].fill(block(0.0, 8.0));
        let mut over = fine.clone();
        over[1..].fill(block(8.0, 20.0));
        assert_eq!(shared(&wide, &over, false), [wide, over]);

        // What begins over the edge of the ground gets it from the bed up.
        let mut begins = fine.clone();
        begins[0] = block(30.0, 40.0);
        begins[1..].fill([block(8.45, 10.0), block(30.0, 40.0)].concat());
        let [slab, strip] = shared(&coarse, &begins, false);
        assert!(near(&strip[0], &begins[1]));
        assert_eq!(on_the_bed(&slab, &strip, 1.0, true).0, Some(3));
        // Not where it would be all there is on the bed, unless another
        // object lies there.
        begins[0].clear();
        begins[1..].fill(block(8.45, 10.0));
        let same = [coarse.clone(), begins.clone()];
        assert_eq!(shared(&coarse, &begins, false), same);
        assert_ne!(shared(&coarse, &begins, true), same);
        // Nor in the middle of the ground.
        let middle = edge_clip::offset(&block(3.0, 7.0), -scaled(1.5), Join::MITER).unwrap();
        let mut cut = coarse.clone();
        cut[1..].fill(edge_clip::difference(&coarse[0], &middle).unwrap());
        let mut patch = fine.clone();
        patch[1..].fill([&middle[..], &fine[0][..]].concat());
        assert_eq!(shared(&cut, &patch, false), [cut, patch]);
    }

    #[test]
    fn a_block_keeps_its_volume_whatever_its_height() {
        for count in 2..30 {
            let (plan, laid) = planned(&vec![block(0.0, 10.0); count], &vec![Vec::new(); count]);
            assert!((laid - 20.0 * count as f64).abs() < 1e-3, "{count}: {laid}");
            assert!(
                plan.laid[0][0].is_none(),
                "the first layer prints as sliced"
            );
            for slab in plan.laid[0].iter().flatten().flat_map(|own| &own.slabs) {
                assert!(Range::of(0.8).contains(slab.height));
            }
        }
    }

    #[test]
    fn a_step_inside_a_band_has_a_top_of_its_own() {
        // Layers 1 and 2 are a band; the right half ends with layer 1.
        let mut coarse = vec![block(0.0, 20.0), block(0.0, 20.0)];
        coarse.resize(5, block(0.0, 10.0));
        let (plan, laid) = planned(&coarse, &vec![Vec::new(); 5]);
        let low = plan.laid[0][1].as_ref().unwrap();
        assert_eq!((low.slabs[0].bottom, low.slabs[0].top), (1, 1));
        assert!((area(&low.slabs[0].area) - 100.0).abs() < 1e-3);
        assert!((laid - (2.0 * 40.0 + 3.0 * 20.0)).abs() < 1e-3, "{laid}");
    }

    #[test]
    fn no_slab_reaches_into_the_finer_nozzles_lines() {
        // The fine region stands under the coarse one up to layer 5, and
        // beside it: the band of layers 5 and 6 may not reach down into it.
        let mut coarse = vec![Vec::new(); 6];
        coarse.resize(11, block(0.0, 10.0));
        let mut fine = vec![block(0.0, 20.0); 6];
        fine.resize(11, block(10.0, 20.0));
        let (plan, laid) = planned(&coarse, &fine);
        let first = plan.laid[0][6].as_ref().unwrap();
        assert_eq!((first.slabs[0].bottom, first.slabs[0].top), (6, 6));
        assert!((laid - 5.0 * 20.0).abs() < 1e-3, "{laid}");
        assert!(plan.laid[0][5].as_ref().unwrap().slabs.is_empty());
    }

    #[test]
    fn a_layer_cut_off_inside_a_band_is_laid_by_itself() {
        // The two take turns, layer by layer: a band of three has one or two
        // layers of the coarse region, with a fine one between them.
        for first in [0, 1] {
            let turn = |own: usize| -> Vec<Vec<ExPolygon>> {
                (0..9)
                    .map(|layer| match (layer + first) % 2 == own {
                        true => block(0.0, 10.0),
                        false => Vec::new(),
                    })
                    .collect()
            };
            let coarse = turn(0);
            let (heights, whole) = ([0.12; 9], block(0.0, 10.0));
            let fine = turn(1);
            let outlines: Vec<&[ExPolygon]> = vec![&whole; 9];
            let region = |nozzle: f64, size: usize, own: &'static str| Printed {
                nozzle,
                range: Range::of(nozzle),
                size,
                slices: match own {
                    "coarse" => coarse.iter().map(Vec::as_slice).collect(),
                    _ => fine.iter().map(Vec::as_slice).collect(),
                },
                bed: None,
                bed_area: None,
                stands: 0,
                from_bed: None,
            };
            let regions = [region(0.6, 3, "coarse"), region(0.2, 1, "fine")];
            let plan = plan(&heights, &outlines, &regions).unwrap();
            let laid: Vec<usize> = (plan.laid[0].iter().flatten())
                .flat_map(|own| &own.slabs)
                .map(|slab| {
                    assert_eq!(slab.bottom, slab.top);
                    slab.top
                })
                .collect();
            let own: Vec<usize> = (1..9).filter(|layer| !coarse[*layer].is_empty()).collect();
            assert_eq!(laid, own);
            assert!(plan.left_out.is_empty());
        }
    }

    #[test]
    fn what_is_too_thin_goes_to_the_slab_above() {
        // Layers of 0.12 mm, two to a band, of which the fine region has
        // the lower: the 0.12 mm left are too thin for a 0.8 nozzle, so the
        // slab above reaches down over them.
        let heights = [0.12; 7];
        let mut coarse = vec![Vec::new(); 2];
        coarse.resize(7, block(0.0, 10.0));
        let mut fine = vec![block(0.0, 10.0); 2];
        fine.resize(7, Vec::new());
        let slices = |own: &[Vec<ExPolygon>]| own.to_vec();
        let (coarse, fine) = (slices(&coarse), slices(&fine));
        let whole = block(0.0, 10.0);
        let outlines: Vec<&[ExPolygon]> = vec![&whole; 7];
        let plan = plan(
            &heights,
            &outlines,
            &[
                Printed {
                    nozzle: 0.8,
                    range: WIDE,
                    size: 2,
                    slices: coarse.iter().map(Vec::as_slice).collect(),
                    bed: None,
                    bed_area: None,
                    stands: 0,
                    from_bed: None,
                },
                Printed {
                    nozzle: 0.4,
                    range: Range::of(0.4),
                    size: 1,
                    slices: fine.iter().map(Vec::as_slice).collect(),
                    bed: None,
                    bed_area: None,
                    stands: 0,
                    from_bed: None,
                },
            ],
        )
        .unwrap();
        let laid: Vec<(usize, usize)> = (plan.laid[0].iter().flatten())
            .flat_map(|own| &own.slabs)
            .map(|slab| (slab.bottom, slab.top))
            .collect();
        assert_eq!(laid, [(2, 4), (5, 6)]);
        assert!(plan.laid[0].iter().flatten().all(|own| own.lost.is_empty()));
        assert!(plan.bare.iter().all(Vec::is_empty));
    }
}
