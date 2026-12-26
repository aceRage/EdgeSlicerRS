//! The tower of a plate whose filaments print from nozzles of several
//! sizes, laid in slabs (WipeTower.cpp at the pin, "PR-C": Bambu Studio
//! 2.9.1's `set_multi_diameter_print`): a larger nozzle lays one slab where
//! the finest lays several layers, as it does on the objects beside it.
//!
//! Four plans, each on top of the one before. The layers with no change
//! take the heights of the filament in hand ([`Tower::ladder`],
//! `plan_tower_ladder`). A purge on a layer too thin for its nozzle digs
//! into those below, which its band leaves empty ([`Tower::purges`],
//! `plan_merged_slabs`); purges that would dig into each other take lanes of
//! their own. What fills a band between its purges ([`Tower::fill`],
//! `plan_merged_block_fill`) and the wall ([`Tower::wall`],
//! `plan_merged_outer_wall`) have ladders of their own.
//!
//! Not done: the fill under a TPU's purge, which the reference lays as
//! thick as the nozzle can (`prefer_max_fill`); a TPU is refused.

use std::collections::{BTreeMap, BTreeSet};

use super::plan::{Block, Change, Layer, LayerType};
use super::settings::Settings;

const EPSILON: f32 = 1e-4;
const WT_EPSILON: f32 = 1e-3;

/// How a filament's nozzle takes the layers (`NozzleLadder`): the heights it
/// lays, and how many layers one of its slabs spans.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ladder {
    pub min: f32,
    pub max: f32,
    pub band: usize,
}

/// A tower in slabs (`set_multi_diameter_print`).
#[derive(Clone, Debug, PartialEq)]
pub struct Slabs {
    /// The layer height the objects are sliced at.
    pub grid: f32,
    /// Something else prints on the tower's first layer, which stays a layer
    /// of its own (`set_foundation_required`).
    pub foundation: bool,
    /// One for each filament.
    pub ladders: Vec<Ladder>,
}

impl Slabs {
    fn ladder(&self, filament: usize) -> Ladder {
        self.ladders.get(filament).copied().unwrap_or(Ladder {
            min: 0.0,
            max: f32::MAX,
            band: 1,
        })
    }

    /// Whether a filament's nozzle lays a slab of `height`
    /// (`filament_can_print_height`).
    pub(super) fn lays(&self, filament: usize, height: f32) -> bool {
        let own = self.ladder(filament);
        height + WT_EPSILON >= own.min && height <= own.max + WT_EPSILON
    }

    /// The height of a filament's slabs (`preferred_height_for_filament`).
    fn preferred(&self, filament: usize) -> f32 {
        self.ladder(filament).band as f32 * self.grid
    }
}

/// The lane of a block's key.
pub(super) const LANE: i32 = 0xF;

/// The key of the block of an adhesiveness `category` and nozzle size, the
/// first of its lanes (`encode_block_key`).
pub(super) fn block_key(category: i32, nozzle: f32) -> i32 {
    let units = ((nozzle / 0.05 + 0.5) as i32).min(0x3F);
    (category.max(0) << 10) | (units << 4)
}

/// What the tower lays where, as far as it goes in slabs; empty where it
/// lays every layer as it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Merged {
    /// Something is laid in slabs (`m_merged_slabs_active`).
    pub active: bool,
    /// The layers laid with the one above, and what each layer lays where
    /// no block says otherwise (`m_layer_skipped`, `m_layer_slab_height`).
    pub skipped: Vec<bool>,
    pub layer_height: Vec<f32>,
    /// The lane each filament purges or rams into on a layer
    /// (`m_lane_assignment`), and how high the slab is by block
    /// (`m_block_slab_height`).
    pub lanes: Vec<BTreeMap<usize, i32>>,
    pub purges: Vec<BTreeMap<i32, f32>>,
    /// The blocks a slab from above reaches into (`m_reserved_blocks`).
    pub reserved: Vec<BTreeSet<i32>>,
    /// Which filament lays the wall and how high, and the layers whose wall
    /// one above draws (`m_wall_filament`, `m_wall_slab_height`,
    /// `m_wall_reserved`).
    pub wall_filament: Vec<Option<usize>>,
    pub wall_height: Vec<f32>,
    pub wall_reserved: Vec<bool>,
}

impl Merged {
    /// The block a filament purges into on a layer (`get_block_key`).
    pub fn key(&self, settings: &Settings, filament: usize, layer: usize) -> i32 {
        let lane = (self.lanes.get(layer))
            .and_then(|lanes| lanes.get(&filament))
            .copied()
            .unwrap_or(0);
        settings.group_key(filament) | lane
    }

    /// How high a filament lays on a layer, in the block that is its there,
    /// where the layer itself is `or` high (`slab_height_for`).
    pub fn height(&self, settings: &Settings, filament: usize, layer: usize, or: f32) -> f32 {
        (self.purges.get(layer))
            .and_then(|purges| purges.get(&self.key(settings, filament, layer)))
            .copied()
            .unwrap_or_else(|| self.layer_height(layer, or))
    }

    pub fn is_skipped(&self, layer: usize) -> bool {
        self.skipped.get(layer).copied().unwrap_or(false)
    }

    /// `layer_slab_height`.
    pub fn layer_height(&self, layer: usize, or: f32) -> f32 {
        match self.layer_height.get(layer) {
            Some(height) if *height > 0.0 => *height,
            _ => or,
        }
    }

    pub fn wall_is_reserved(&self, layer: usize) -> bool {
        self.wall_reserved.get(layer).copied().unwrap_or(false)
    }
}

/// Some of the tower's printed steps laid as one slab (`MergeLadderGroup`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Group {
    begin: usize,
    top: usize,
    filament: usize,
    height: f32,
}

/// The planned tower, for the plans on top of it.
pub(super) struct Tower<'a> {
    pub settings: &'a Settings,
    pub slabs: &'a Slabs,
    pub layers: &'a [Layer],
    /// `m_first_layer_idx` and the filament in hand before the first change.
    pub first: usize,
    pub start_tool: usize,
}

fn rams(change: &Change) -> bool {
    change.nozzle_change.is_some() && change.nozzle_change_depth > EPSILON
}

/// `split_adaptive_layer_span`: the layers from `bottom` to `top` in groups
/// of a height `own` lays, as near its band as they go.
fn split(heights: &[f32], bottom: usize, top: usize, own: Ladder) -> Option<Vec<(usize, usize)>> {
    let count = top - bottom + 1;
    let mut cost = vec![usize::MAX; count + 1];
    let mut before = vec![0; count + 1];
    cost[0] = 0;
    for end in 1..=count {
        let mut height = 0.0f64;
        for begin in (0..end).rev() {
            height += f64::from(heights[bottom + begin]);
            if height > f64::from(own.max + EPSILON) {
                break;
            }
            if cost[begin] == usize::MAX || height < f64::from(own.min - EPSILON) {
                continue;
            }
            let penalty = (end - begin).abs_diff(own.band);
            if cost[begin] + penalty <= cost[end] {
                cost[end] = cost[begin] + penalty;
                before[end] = begin;
            }
        }
    }
    if cost[count] == usize::MAX {
        return None;
    }
    let mut groups = Vec::new();
    let mut end = count;
    while end > 0 {
        groups.push((bottom + before[end], bottom + end - 1));
        end = before[end];
    }
    groups.reverse();
    Some(groups)
}

impl Tower<'_> {
    fn category(&self, filament: usize) -> i32 {
        self.settings.category(filament)
    }

    /// The first lane of a filament's block (`get_gap_key`).
    fn group_key(&self, filament: usize) -> i32 {
        self.settings.group_key(filament)
    }

    /// `get_block_key`.
    fn key(&self, merged: &Merged, filament: usize, layer: usize) -> i32 {
        merged.key(self.settings, filament, layer)
    }

    /// The bed under the tower (`tower_bed_z`).
    fn bed(&self) -> f32 {
        (self.layers.get(self.first)).map_or(0.0, |layer| layer.z - layer.height)
    }

    /// The filament in hand as the tower is come to on a layer, once some
    /// change was made (`loaded_filament`).
    fn loaded(&self, layer: usize) -> Option<usize> {
        let below = || (self.layers[..layer].iter().rev()).find_map(Layer::ends_with);
        (self.layers.get(layer).and_then(|own| own.in_hand)).or_else(below)
    }

    /// The layers something is laid on (`collect_printed_steps`).
    fn printed(&self, merged: &Merged) -> Vec<usize> {
        (self.first..self.layers.len())
            .filter(|layer| !merged.is_skipped(*layer))
            .collect()
    }

    /// Hands the layers from `begin` to `end`, which have no change, to the
    /// change above them, where every nozzle that lays there can
    /// (`absorb_run_into_next_layer`).
    fn absorb(&self, merged: &mut Merged, begin: usize, end: usize) -> bool {
        let above = end + 1;
        let Some(layer) = (self.layers.get(above)).filter(|layer| !layer.changes.is_empty()) else {
            return false;
        };
        let mut grown = layer.height;
        for below in &self.layers[begin..=end] {
            grown += below.height;
        }
        let can = layer.changes.iter().all(|change| {
            self.slabs.lays(change.new, grown)
                && (change.nozzle_change.is_none() || self.slabs.lays(change.old, grown))
        });
        if can {
            merged.skipped[begin..=end].fill(true);
            merged.layer_height[begin..=end].fill(0.0);
            merged.layer_height[above] = grown;
            merged.active = true;
        }
        can
    }

    /// The heights of the layers with no change (`plan_tower_ladder`).
    pub fn ladder(&self) -> Merged {
        let count = self.layers.len();
        let mut merged = Merged {
            skipped: vec![false; count],
            layer_height: self.layers.iter().map(|layer| layer.height).collect(),
            ..Merged::default()
        };
        let heights: Vec<f32> = merged.layer_height.clone();
        let span = |bottom: usize, top: usize| -> f32 { heights[bottom..=top].iter().sum() };
        let mut in_hand = self.start_tool;
        let loaded: Vec<usize> = (self.layers.iter())
            .map(|layer| {
                in_hand = layer.ends_with().unwrap_or(in_hand);
                in_hand
            })
            .collect();
        let quiet = |layer: usize| self.layers[layer].changes.is_empty();
        let mut begin = self.first + usize::from(self.slabs.foundation);
        loop {
            while begin < count && !quiet(begin) {
                begin += 1;
            }
            if begin >= count {
                return merged;
            }
            let mut end = begin;
            while end + 1 < count && quiet(end + 1) && loaded[end + 1] == loaded[begin] {
                end += 1;
            }
            let next = end + 1;
            // Before anything else prints, the whole of it is the first
            // change's.
            if !self.slabs.foundation && begin == self.first && self.absorb(&mut merged, begin, end)
            {
                begin = next;
                continue;
            }
            let filament = loaded[begin];
            let own = self.slabs.ladder(filament);
            let preferred = self.slabs.preferred(filament);
            // The change above is laid at its own top: what its nozzle needs
            // of the run is kept for it.
            let mut suffix = next;
            let mut most = own.max;
            if let Some(above) = (self.layers.get(next)).filter(|layer| !layer.changes.is_empty()) {
                let mut target = 0.0f32;
                most = f32::MAX;
                for change in &above.changes {
                    let old = change.nozzle_change.map(|_| change.old);
                    for tool in [Some(change.new), old].into_iter().flatten() {
                        target = target.max(self.slabs.preferred(tool));
                        most = most.min(self.slabs.ladder(tool).max);
                    }
                }
                target = target.min(most);
                let mut grown = above.height;
                if grown + WT_EPSILON < target {
                    for layer in (begin..=end).rev() {
                        let taller = grown + heights[layer];
                        if taller > most + WT_EPSILON {
                            break;
                        }
                        grown = taller;
                        suffix = layer;
                        if grown + WT_EPSILON >= target {
                            break;
                        }
                    }
                }
            }
            let apply = |merged: &mut Merged, (bottom, top): (usize, usize)| {
                merged.skipped[bottom..top].fill(true);
                merged.layer_height[bottom..top].fill(0.0);
                merged.layer_height[top] = span(bottom, top);
                merged.active |= bottom != top;
            };
            if suffix == begin {
                self.absorb(&mut merged, begin, end);
            } else if let Some(mut groups) = split(&heights, begin, suffix - 1, own) {
                // Short ones join the one above, or the one below.
                while let Some(at) = (0..groups.len()).find_map(|at| {
                    let (bottom, top) = groups[at];
                    if span(bottom, top) + WT_EPSILON >= preferred {
                        return None;
                    }
                    let fits = |low: usize| {
                        low + 1 < groups.len()
                            && span(groups[low].0, groups[low + 1].1) <= own.max + WT_EPSILON
                    };
                    (fits(at).then_some(at)).or_else(|| at.checked_sub(1).filter(|low| fits(*low)))
                }) {
                    groups[at + 1].0 = groups[at].0;
                    groups.remove(at);
                }
                let mut pulled = None;
                if suffix <= end
                    && let Some(&(bottom, top)) = groups.last()
                {
                    let tail = span(bottom, top);
                    let grown = span(suffix, end) + heights[next];
                    if tail + WT_EPSILON < preferred && grown + tail <= most + WT_EPSILON {
                        pulled = groups.pop();
                        suffix = bottom;
                    }
                }
                for group in groups {
                    apply(&mut merged, group);
                }
                if suffix <= end
                    && !self.absorb(&mut merged, suffix, end)
                    && let Some(group) = pulled
                {
                    apply(&mut merged, group);
                }
            } else {
                self.absorb(&mut merged, begin, end);
            }
            begin = next;
        }
    }
}

/// What a lane of a block holds on a step.
#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Free,
    Purge,
    Reserved,
}

/// The filaments that lay into a block on a step.
struct Event {
    step: usize,
    filaments: Vec<usize>,
}

/// How a purge is laid: over how many steps, and the lane; none for a new
/// one.
#[derive(Clone, Copy)]
struct Choice {
    merge: usize,
    lane: Option<usize>,
    /// How many slabs thinner than the nozzle's own it takes.
    thin: usize,
    delta: f32,
}

impl Choice {
    /// Fewer thin slabs first, then a lower lane, then the height nearest
    /// the nozzle's own.
    fn better(&self, than: &Option<Self>) -> bool {
        let Some(than) = than else { return true };
        (self.thin, self.lane)
            .cmp(&(than.thin, than.lane))
            .then_with(|| match self.delta <= than.delta + 1e-3 {
                true => std::cmp::Ordering::Less,
                false => std::cmp::Ordering::Greater,
            })
            .is_lt()
    }
}

/// A lane takes a purge on `step` over `merge` steps: nothing above reaches
/// into the step, and the ones below it are untouched.
fn fits(lane: &[Cell], step: usize, merge: usize) -> bool {
    lane[step] != Cell::Reserved
        && lane[step + 1 - merge..step]
            .iter()
            .all(|cell| *cell == Cell::Free)
}

impl Tower<'_> {
    /// The filament of a block's own nozzle and material on a layer, else
    /// one of its material (`same_category_filler`).
    fn own_filler(&self, layer: &Layer, key: i32) -> Option<usize> {
        let (mut group, mut category) = (None, None);
        for filament in layer
            .changes
            .iter()
            .flat_map(|change| [change.old, change.new])
        {
            if self.group_key(filament) == key & !LANE {
                group = Some(filament);
            } else if category.is_none() && self.category(filament) == key >> 10 {
                category = Some(filament);
            }
        }
        group.or(category)
    }

    /// The slab each purge is laid as, and its lane (`plan_merged_slabs`).
    pub fn purges(&self, merged: &mut Merged) {
        /// As many lanes as are opened of choice, as a key holds, and as many
        /// steps as one slab takes.
        const LANES: usize = 4;
        const KEYS: usize = 16;
        const MOST: usize = 8;
        let count = self.layers.len();
        merged.lanes = vec![BTreeMap::new(); count];
        merged.purges = vec![BTreeMap::new(); count];
        merged.reserved = vec![BTreeSet::new(); count];
        let printed = self.printed(merged);
        let bed = self.bed();
        // The top of a step's layer, counted from 1: 0 is the bed.
        let top = |steps: usize| match steps {
            0 => bed,
            _ => self.layers[printed[steps - 1]].z,
        };
        // Who lays into which block, and which nozzles a material has.
        let mut events: BTreeMap<i32, Vec<Event>> = BTreeMap::new();
        let mut groups: BTreeMap<i32, BTreeSet<i32>> = BTreeMap::new();
        for (step, layer) in printed.iter().enumerate() {
            let mut add = |filament: usize| {
                let own = events.entry(self.group_key(filament)).or_default();
                match own.last_mut().filter(|event| event.step == step) {
                    Some(event) => event.filaments.push(filament),
                    None => own.push(Event {
                        step,
                        filaments: vec![filament],
                    }),
                }
            };
            for change in &self.layers[*layer].changes {
                add(change.new);
                if rams(change) {
                    add(change.old);
                }
                for tool in [change.new, change.old] {
                    (groups.entry(self.category(tool)).or_default()).insert(self.group_key(tool));
                }
            }
        }
        for (key, events) in &events {
            let filament = events[0].filaments[0];
            let own = self.slabs.ladder(filament);
            let preferred = self.slabs.preferred(filament);
            let thin = |height: f32| height + WT_EPSILON < preferred;
            // Where another nozzle lays the same material, that fills up.
            let alone = groups.get(&(key >> 10)).is_none_or(|own| own.len() <= 1);
            // Who can fill the block on a step: a filament on its way there
            // over several steps, the one in hand on a layer with no change
            // over that alone.
            #[derive(Clone, Copy, PartialEq)]
            enum Filler {
                None,
                Single,
                Merged,
            }
            let fillers: Vec<Filler> = (printed.iter())
                .map(|at| {
                    let layer = &self.layers[*at];
                    let in_hand = || self.loaded(*at).map(|tool| self.category(tool));
                    if self.own_filler(layer, *key).is_some() {
                        Filler::Merged
                    } else if layer.changes.is_empty() && in_hand() == Some(key >> 10) {
                        Filler::Single
                    } else {
                        Filler::None
                    }
                })
                .collect();
            // The fewest thin slabs that bring a lane up from the top of
            // `from` steps to that of `to`; none where nothing can.
            let fill = |from: usize, to: usize| -> Option<usize> {
                if to <= from || fillers[from..to].iter().all(|own| *own == Filler::None) {
                    return Some(0);
                }
                if fillers[to - 1] == Filler::None {
                    return None;
                }
                if !alone {
                    return Some(0);
                }
                let mut best: Vec<Option<usize>> = vec![None; to - from + 1];
                best[0] = Some(0);
                for t in from + 1..=to {
                    let lowest = match fillers[t - 1] {
                        Filler::None => continue,
                        Filler::Single => t - 1,
                        Filler::Merged => from,
                    };
                    for u in (lowest..t).rev() {
                        let height = top(t) - top(u);
                        if height > own.max + WT_EPSILON {
                            break;
                        }
                        if height + WT_EPSILON < own.min {
                            continue;
                        }
                        if let Some(below) = best[u - from] {
                            let all = below + usize::from(thin(height));
                            best[t - from] =
                                Some(best[t - from].map_or(all, |best: usize| best.min(all)));
                        }
                    }
                }
                best[to - from]
            };
            let surface = |lane: &[Cell], below: usize| {
                (0..below)
                    .rev()
                    .find(|step| lane[*step] == Cell::Purge)
                    .map_or(0, |step| step + 1)
            };
            let mut lanes = vec![vec![Cell::Free; printed.len()]];
            for event in events {
                let step = event.step;
                let height = |merge: usize| top(step + 1) - top(step + 1 - merge);
                // No slab reaches into a first layer of its own.
                let available = match self.slabs.foundation {
                    true => step.max(1),
                    false => step + 1,
                }
                .min(MOST);
                let laid = |merge: usize| {
                    height(merge) <= own.max + WT_EPSILON && height(merge) + WT_EPSILON >= own.min
                };
                let (mut in_use, mut fresh): (Option<Choice>, Option<Choice>) = (None, None);
                let mut nearest: Option<(usize, f32)> = None;
                for merge in (1..=available).filter(|merge| laid(*merge)) {
                    let delta = (height(merge) - preferred).abs();
                    if nearest.is_none_or(|(_, best)| delta <= best + WT_EPSILON) {
                        nearest = Some((merge, delta));
                    }
                    let below = step + 1 - merge;
                    let own_thin = usize::from(thin(height(merge)));
                    let choice = |lane: Option<usize>, filled: usize| Choice {
                        merge,
                        lane,
                        thin: own_thin + filled,
                        delta,
                    };
                    if let Some(filled) = fill(0, below)
                        && choice(None, filled).better(&fresh)
                    {
                        fresh = Some(choice(None, filled));
                    }
                    for (at, lane) in lanes.iter().enumerate() {
                        if fits(lane, step, merge)
                            && let Some(filled) = fill(surface(lane, below), below)
                            && choice(Some(at), filled).better(&in_use)
                        {
                            in_use = Some(choice(Some(at), filled));
                        }
                    }
                }
                let free = |lanes: &[Vec<Cell>], merge: usize| {
                    lanes.iter().position(|lane| fits(lane, step, merge))
                };
                let mut found = in_use.and_then(|own| Some((own.lane?, own.merge)));
                if found.is_none() {
                    // Where the nozzle lays no height that ends here, the
                    // layer's own, in a lane that is there.
                    let merge = (fresh.map(|own| own.merge))
                        .or(nearest.map(|own| own.0))
                        .unwrap_or(1);
                    found = (free(&lanes, merge).map(|lane| (lane, merge))).or_else(|| {
                        // As thick as a lane still takes.
                        (lanes.iter().enumerate()).find_map(|(at, lane)| {
                            let most = (1..=available)
                                .take_while(|merge| fits(lane, step, *merge))
                                .filter(|merge| laid(*merge))
                                .last()?;
                            Some((at, most))
                        })
                    });
                    if found.is_none()
                        && lanes.len() < LANES
                        && let Some(fresh) = fresh
                    {
                        lanes.push(vec![Cell::Free; printed.len()]);
                        found = Some((lanes.len() - 1, fresh.merge));
                    }
                }
                // The last resort is still a height the nozzle lays.
                let found = found
                    .or_else(|| nearest.and_then(|(merge, _)| Some((free(&lanes, merge)?, merge))))
                    .or_else(|| {
                        let whole = |lane: &Vec<Cell>| lane[step] != Cell::Reserved;
                        (laid(1).then(|| lanes.iter().position(whole)).flatten())
                            .map(|lane| (lane, 1))
                    });
                let (lane, merge) = found.unwrap_or_else(|| {
                    let merge = nearest.map_or(1, |own| own.0);
                    if lanes.len() < KEYS {
                        lanes.push(vec![Cell::Free; printed.len()]);
                        (lanes.len() - 1, merge)
                    } else {
                        (0, merge)
                    }
                });
                lanes[lane][step + 1 - merge..step].fill(Cell::Reserved);
                lanes[lane][step] = Cell::Purge;

                let block = key | lane as i32;
                let layer = printed[step];
                for filament in &event.filaments {
                    merged.lanes[layer].insert(*filament, lane as i32);
                }
                merged.purges[layer].insert(block, height(merge));
                for below in &printed[step + 1 - merge..step] {
                    merged.reserved[*below].insert(block);
                }
                merged.active |= merge > 1;
            }
        }
    }
}

/// What a ladder of slabs is laid over: which filaments come to each of the
/// printed steps, whether a step may be left empty for a slab above, and
/// whether one may end on it.
struct Steps<'a> {
    printed: &'a [usize],
    visitors: &'a [Vec<usize>],
    empty: &'a [bool],
    tops: &'a [bool],
}

impl Tower<'_> {
    /// The steps from `first` to `last` over what stands at `bottom` in
    /// slabs one of their visitors lays, each as near `preferred` (else its
    /// own nozzle's height) as they go, none higher than `ceiling`
    /// (`plan_band_merge_ladder`).
    fn steps(
        &self,
        on: &Steps<'_>,
        (first, last): (usize, usize),
        bottom: f32,
        preferred: Option<f32>,
        ceiling: Option<f32>,
    ) -> Option<Vec<Group>> {
        let span = last + 1 - first;
        // The top of the first `steps` of them.
        let top = |steps: usize| match steps {
            0 => bottom,
            _ => self.layers[on.printed[first + steps - 1]].z,
        };
        let widest = (0..self.settings.filaments.len())
            .map(|filament| self.slabs.ladder(filament).max)
            .fold(0.0, f32::max);
        let most = ceiling.map_or(widest, |ceiling| ceiling.min(widest));
        let mut best: Vec<Option<(f32, usize, usize)>> = vec![None; span + 1];
        best[0] = Some((0.0, 0, 0));
        for end in 1..=span {
            let step = first + end - 1;
            for begin in (0..end).rev() {
                let merged = begin + 1 < end;
                let height = top(end) - top(begin);
                if merged
                    && (!on.tops[step] || !on.empty[first + begin] || height > most + WT_EPSILON)
                {
                    break;
                }
                let Some((below, ..)) = best[begin] else {
                    continue;
                };
                let mut chosen: Option<(f32, usize)> = None;
                for own in &on.visitors[step] {
                    if !self.slabs.lays(*own, height) {
                        continue;
                    }
                    let target = preferred.unwrap_or_else(|| self.slabs.preferred(*own));
                    let penalty = (height - target).abs();
                    if chosen.is_none_or(|(best, _)| penalty + WT_EPSILON < best) {
                        chosen = Some((penalty, *own));
                    }
                }
                if let Some((penalty, own)) = chosen
                    && best[end].is_none_or(|(cost, ..)| below + penalty <= cost + WT_EPSILON)
                {
                    best[end] = Some((below + penalty, begin, own));
                }
            }
        }
        let mut groups = Vec::new();
        let mut end = span;
        while end > 0 {
            let (_, begin, filament) = best[end]?;
            groups.push(Group {
                begin: first + begin,
                top: first + end - 1,
                filament,
                height: top(end) - top(begin),
            });
            end = begin;
        }
        groups.reverse();
        self.fold(on, &mut groups, ceiling);
        Some(groups)
    }

    /// Short slabs join the one above, or the one below, where a visitor
    /// lays both together (`fold_thin_ladder_groups`).
    fn fold(&self, on: &Steps<'_>, groups: &mut Vec<Group>, ceiling: Option<f32>) {
        let joined = |low: &Group, high: &Group| -> Option<Group> {
            let height = low.height + high.height;
            if !on.tops[high.top]
                || !on.empty[low.begin..=low.top].iter().all(|empty| *empty)
                || ceiling.is_some_and(|ceiling| height > ceiling + WT_EPSILON)
            {
                return None;
            }
            let mut best: Option<(f32, usize)> = None;
            for own in on.visitors[high.top]
                .iter()
                .filter(|own| self.slabs.lays(**own, height))
            {
                let delta = (height - self.slabs.preferred(*own)).abs();
                if best.is_none_or(|(least, _)| delta + WT_EPSILON < least) {
                    best = Some((delta, *own));
                }
            }
            Some(Group {
                begin: low.begin,
                top: high.top,
                filament: best?.1,
                height,
            })
        };
        while let Some((at, group)) = (0..groups.len()).find_map(|at| {
            let own = &groups[at];
            if own.height + WT_EPSILON >= self.slabs.preferred(own.filament) {
                return None;
            }
            let above = groups.get(at + 1).and_then(|above| joined(own, above));
            (above.map(|group| (at, group))).or_else(|| {
                let low = at.checked_sub(1)?;
                Some((low, joined(&groups[low], own)?))
            })
        }) {
            groups[at] = group;
            groups.remove(at + 1);
        }
    }

    /// The filaments that come to a layer, in their order: the one in hand
    /// first, or alone where nothing changes.
    fn arrivals(&self, layer: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let changes = &self.layers[layer].changes;
        let first = changes
            .first()
            .map_or_else(|| self.loaded(layer), |change| Some(change.old));
        for filament in first
            .into_iter()
            .chain(changes.iter().map(|change| change.new))
        {
            if !out.contains(&filament) {
                out.push(filament);
            }
        }
        out
    }

    /// Which filament fills a block up on a layer, whatever its height
    /// (`block_fill_filament_base`); `last` says whether a filament may
    /// still lay on the layer.
    pub fn filler(
        &self,
        merged: &Merged,
        layer: usize,
        key: i32,
        last: &dyn Fn(usize, usize) -> bool,
    ) -> Option<usize> {
        let own = &self.layers[layer];
        let is = |filament: usize| self.key(merged, filament, layer) == key;
        let purged = own
            .changes
            .iter()
            .rev()
            .map(|change| change.new)
            .find(|tool| is(*tool));
        let rammed = || {
            (own.changes.iter().rev().filter(|change| rams(change)))
                .map(|change| change.old)
                .find(|tool| is(*tool) && last(*tool, layer))
        };
        let brought = || {
            own.changes
                .first()
                .map(|change| change.old)
                .filter(|tool| is(*tool))
        };
        (purged.or_else(rammed).or_else(brought))
            .or_else(|| self.own_filler(own, key))
            .or_else(|| {
                (self.loaded(layer))
                    .filter(|tool| own.changes.is_empty() && self.category(*tool) == key >> 10)
            })
    }

    /// What fills each block between its purges, in slabs of its own nozzle
    /// (`plan_merged_block_fill`).
    pub fn fill(
        &self,
        merged: &mut Merged,
        blocks: &mut [Block],
        line: f32,
        last: &dyn Fn(usize, usize) -> bool,
    ) {
        let printed = self.printed(merged);
        let count = printed.len();
        if count == 0 {
            return;
        }
        let mut empty = vec![true; count];
        empty[0] = !self.slabs.foundation;
        // Only a layer laid block by block has a height for each.
        let tops: Vec<bool> = (printed.iter())
            .map(|layer| {
                !self.layers[*layer].changes.is_empty()
                    || (blocks.iter()).any(|block| block.layer_types[*layer] != LayerType::Normal)
            })
            .collect();
        for block in blocks.iter_mut() {
            let key = block.key;
            let of_block = |filament: &usize| self.group_key(*filament) == key & !LANE;
            let own: Vec<usize> = (0..self.settings.filaments.len())
                .filter(of_block)
                .collect();
            let most =
                |of: &dyn Fn(usize) -> f32| own.iter().map(|own| of(*own)).fold(0.0, f32::max);
            let ceiling = most(&|own| self.slabs.ladder(own).max);
            let preferred = most(&|own| self.slabs.preferred(own)).min(ceiling);
            let visitors: Vec<Vec<usize>> = (printed.iter())
                .map(|layer| self.filler(merged, *layer, key, last).into_iter().collect())
                .collect();
            // Settled already: a purge, the trench under one, and nothing to
            // fill.
            let purge =
                |merged: &Merged, step: usize| merged.purges[printed[step]].contains_key(&key);
            let fixed: Vec<bool> = (0..count)
                .map(|step| {
                    let layer = printed[step];
                    block.reserved[layer]
                        || purge(merged, step)
                        || block.layer_depths[layer] <= 2.0 * line
                })
                .collect();
            let mut stands = self.bed();
            let mut begin = 0;
            while begin < count {
                if fixed[begin] {
                    if purge(merged, begin) {
                        stands = self.layers[printed[begin]].z;
                    }
                    begin += 1;
                    continue;
                }
                // One depth, and steps its own material comes to or none of
                // it does, which others fill up at their own heights.
                let depth = block.layer_depths[printed[begin]];
                let ours = !visitors[begin].is_empty();
                let mut end = begin;
                while end + 1 < count
                    && !fixed[end + 1]
                    && (block.layer_depths[printed[end + 1]] - depth).abs() <= WT_EPSILON
                    && visitors[end + 1].is_empty() != ours
                {
                    end += 1;
                }
                let next = end + 1;
                let others: Vec<Vec<usize>>;
                let by = if ours {
                    &visitors
                } else {
                    others = (printed.iter())
                        .map(|layer| {
                            let mut come = self.arrivals(*layer);
                            come.retain(|filament| self.category(*filament) != key >> 10);
                            come
                        })
                        .collect();
                    &others
                };
                let Some(end) = (begin..next).rev().find(|step| !by[*step].is_empty()) else {
                    begin = next;
                    continue;
                };
                let on = Steps {
                    printed: &printed,
                    visitors: by,
                    empty: &empty,
                    tops: &tops,
                };
                let target = ours.then_some(preferred);
                let groups = self.steps(&on, (begin, end), stands, target, Some(ceiling));
                for group in groups.into_iter().flatten() {
                    let top = printed[group.top];
                    let mut height = group.height;
                    // Another block's nozzle may lay a thicker slab there
                    // itself: this fill goes as deep where it can.
                    if !ours && height + WT_EPSILON < self.slabs.preferred(group.filament) {
                        let carrier = merged.height(self.settings, group.filament, top, height);
                        if carrier > height + WT_EPSILON
                            && self.layers[top].z - carrier + WT_EPSILON >= stands
                            && carrier <= ceiling + WT_EPSILON
                        {
                            height = carrier;
                        }
                    }
                    let bottom = self.layers[top].z - height;
                    for layer in (printed.iter().copied()).filter(|layer| *layer < top) {
                        if self.layers[layer].z <= bottom + WT_EPSILON
                            || merged.purges[layer].contains_key(&key)
                        {
                            continue;
                        }
                        block.reserved[layer] = true;
                        // As solid as anything it takes the place of.
                        if block.layer_types[layer].rank() > block.layer_types[top].rank() {
                            block.layer_types[top] = block.layer_types[layer];
                        }
                    }
                    block.fillers[top] = Some(group.filament);
                    block.layer_heights[top] = height;
                    merged.active |= height > self.layers[top].height + WT_EPSILON;
                }
                stands = self.layers[printed[end]].z;
                begin = next;
            }
        }
        self.joints(merged, blocks, line, last);
    }

    /// Where a block's fill meets one of another material, both slabs are
    /// laid solid.
    fn joints(
        &self,
        merged: &Merged,
        blocks: &mut [Block],
        line: f32,
        last: &dyn Fn(usize, usize) -> bool,
    ) {
        for block in blocks {
            // The layer, the material, the top and the bottom.
            let slabs: Vec<(usize, i32, f32, f32)> = (0..self.layers.len())
                .filter(|layer| {
                    !merged.is_skipped(*layer)
                        && !block.reserved[*layer]
                        && block.layer_depths[*layer] > 2.0 * line
                })
                .filter_map(|layer| {
                    let filament = (block.fillers[layer])
                        .or_else(|| self.filler(merged, layer, block.key, last))?;
                    let own = &self.layers[layer];
                    let height = match block.layer_heights[layer] {
                        height if height > WT_EPSILON => height,
                        _ => own.height,
                    };
                    Some((layer, self.category(filament), own.z, own.z - height))
                })
                .collect();
            for (layer, category, _, bottom) in &slabs {
                let under = (slabs.iter())
                    .filter(|low| low.0 < *layer && low.2 <= bottom + WT_EPSILON)
                    .max_by(|a, b| a.2.total_cmp(&b.2));
                if let Some((below, other, top, _)) = under
                    && top + WT_EPSILON >= *bottom
                    && other != category
                {
                    block.layer_types[*below] = LayerType::Contact;
                    block.layer_types[*layer] = LayerType::Contact;
                }
            }
        }
    }

    /// The outer wall's slabs: one drawn on the top layer of each, by the
    /// `wall` filament or another of its material where one comes there
    /// (`plan_merged_outer_wall`).
    pub fn wall(&self, merged: &mut Merged, wall: Option<usize>) {
        let count = self.layers.len();
        merged.wall_filament = vec![None; count];
        merged.wall_height = vec![0.0; count];
        merged.wall_reserved = vec![false; count];
        let printed = self.printed(merged);
        if printed.len() < 2 {
            return;
        }
        let initial = (self.layers.iter()).find_map(Layer::begins_with);
        let visitors: Vec<Vec<usize>> = (printed.iter())
            .map(|layer| {
                let mut come = self.arrivals(*layer);
                if come.is_empty() {
                    come.extend(initial);
                }
                let mut own: Vec<usize> = (come.iter().copied())
                    .filter(|tool| {
                        wall.is_some_and(|own| self.category(own) == self.category(*tool))
                    })
                    .collect();
                own.sort_by_key(|tool| Some(*tool) != wall);
                if own.is_empty() { come } else { own }
            })
            .collect();
        let all = vec![true; printed.len()];
        let on = Steps {
            printed: &printed,
            visitors: &visitors,
            empty: &all,
            tops: &all,
        };
        // A first layer of its own keeps its wall and brim.
        let first = usize::from(self.slabs.foundation);
        let bottom = match first {
            0 => self.bed(),
            _ => self.layers[printed[0]].z,
        };
        let groups = self.steps(&on, (first, printed.len() - 1), bottom, None, None);
        for group in groups.into_iter().flatten() {
            for below in &printed[group.begin..group.top] {
                merged.wall_reserved[*below] = true;
            }
            merged.wall_filament[printed[group.top]] = Some(group.filament);
            merged.wall_height[printed[group.top]] = group.height;
            merged.active |= group.begin < group.top;
        }
    }
}
