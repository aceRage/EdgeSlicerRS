//! The printer's own tower with a band of its depth to each kind of
//! material (`wipe_tower_material_blocks`; WipeTower2.cpp
//! `plan_material_blocks` and what goes with it): where each tool change
//! goes, which filament fills what its band has left, which lays the
//! wall, and which purges land on another kind and so begin slowly.
//!
//! Depths are in single precision, from a layer's own front, as there.

use crate::bands::{self, Placement};
use crate::{Change, TowerSettings, WIDTH_TO_NOZZLE, WT_EPSILON, Wall};

/// What the tower goes by in telling filaments apart (WipeTower2.cpp
/// `set_extruder`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    /// The adhesiveness category, by which filaments share a band.
    pub category: i32,
    /// `filament_soluble`; with `wipe_tower_filament` set, every filament
    /// but that one.
    pub soluble: bool,
    /// `filament_is_support`; never with `wipe_tower_filament` set.
    pub support: bool,
    pub flexible: bool,
}

impl Kind {
    /// Whether the tower's wall may be laid in it.
    pub(crate) fn walls(&self) -> bool {
        !self.soluble && !self.support
    }
}

/// Which of a layer's changes the wall is laid after, the per-layer rule
/// (WipeTower2.cpp `first_toolchange_to_nonsoluble`): the first to a
/// filament neither soluble nor a support's; none for before them all, by
/// the filament in hand, where that is such a one or
/// `wipe_tower_filament` decides; else the first.
pub(crate) fn wall_after(changes: &[Change], settings: &TowerSettings) -> Option<usize> {
    let walls = |tool: usize| settings.kind(tool).walls();
    let first = changes.first()?;
    if let Some(at) = changes.iter().position(|change| walls(change.filament)) {
        return Some(at);
    }
    if settings.forced_filament || first.old.is_none_or(walls) {
        None
    } else {
        Some(0)
    }
}

/// Whether a layer changes to or from a soluble filament, under which the
/// tower's fill is laid close (`layer_has_soluble_toolchange`).
pub(crate) fn changes_soluble(changes: &[Change], settings: &TowerSettings) -> bool {
    changes.iter().any(|change| {
        settings.kind(change.filament).soluble
            || change.old.is_some_and(|old| settings.kind(old).soluble)
    })
}

/// One tool change on its bands.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BandedChange {
    /// The ram is in the old filament's band and the rows in the new
    /// one's.
    pub split: bool,
    pub at: Placement,
    /// How deep its ram is; nothing without one.
    pub ramming: f32,
    /// How deep its rows are.
    pub rows: f32,
    /// Its first row lands on another kind of material, and is laid as
    /// slowly as the tower's first layer begins.
    pub slow_first_row: bool,
    /// It is a tower interface ([`crate::Interfaces`]): its first row lands
    /// on a material the trigger tells from its own.
    pub interface: bool,
}

/// Who fills what a band has left on a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FillBy {
    /// The new filament of a change, right after it: the band's last.
    Change(usize),
    /// The filament in hand as the layer starts, before the changes.
    Start,
    /// Whichever lays the wall: none of the band's own is about.
    Wall,
}

/// What a band has left, to fill: from `low` to `high`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fill {
    pub low: f32,
    pub high: f32,
    /// Lines close together, for what is laid on it next.
    pub solid: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Blocks {
    plan: bands::Plan,
    /// The changes of each layer up to the last with one.
    changes: Vec<Vec<BandedChange>>,
    /// The band each change purges into.
    into: Vec<Vec<usize>>,
    fills: Vec<Vec<FillBy>>,
    /// Which change of each layer the wall goes after; none for before.
    wall: Vec<Option<usize>>,
    /// Whether the layer above, as laid, has a soluble change, and which
    /// bands it purges into.
    next: Vec<(bool, Vec<usize>)>,
    /// Where the last filament is unloaded: the start of its band on the
    /// last layer.
    last_band: f32,
    line: f32,
}

impl Blocks {
    /// The bands of a tower `span` wide; none where the setting is off or
    /// every filament on the tower is of one kind (`material_blocks_wanted`).
    /// `laid` says which layers are laid at all.
    pub(crate) fn plan(
        changes: &[Vec<Change>],
        heights: &[f64],
        laid: &[bool],
        settings: &TowerSettings,
        span: f64,
    ) -> Option<Self> {
        if !settings.material_blocks {
            return None;
        }
        let category = |tool: usize| settings.kind(tool).category;
        let old_of = |change: &Change| change.old.unwrap_or(change.filament);
        let line = WIDTH_TO_NOZZLE * settings.nozzle_diameter;
        let line32 = line as f32;

        let mut banded: Vec<Vec<BandedChange>> = Vec::with_capacity(changes.len());
        let mut layers: Vec<bands::Layer> = Vec::with_capacity(changes.len() + 1);
        for (at, changes) in changes.iter().enumerate() {
            let mut layer = bands::Layer::default();
            let mut row = Vec::new();
            for change in changes {
                let beads = settings.beads(change.old, change.filament);
                let planned = |ram| {
                    settings.planned_by(span, heights[at], at == 0, ram, change.volume, beads)
                };
                let whole = planned(change.ram);
                let mut seen = bands::Change {
                    old_category: category(old_of(change)),
                    new_category: category(change.filament),
                    required_depth: whole.depth32(),
                    ramming_depth: whole.ramming32,
                    split_wipe_depth: 0.0,
                };
                if seen.split() {
                    // The whole volume from a row of its own, none of it
                    // in the ram's last.
                    seen.split_wipe_depth = planned(None).wiping32;
                }
                row.push(BandedChange {
                    split: seen.split(),
                    ramming: whole.ramming32,
                    rows: if seen.split() {
                        seen.split_wipe_depth
                    } else {
                        whole.wiping32
                    },
                    ..BandedChange::default()
                });
                layer.changes.push(seen);
            }
            banded.push(row);
            layers.push(layer);
        }
        if bands::categories_of(&layers).len() < 2 {
            return None;
        }

        // The last row of a box may go half a line past it, so each band
        // is that much deeper, by the widest line there is.
        let widest = (changes.iter().flatten())
            .flat_map(|change| [old_of(change), change.filament])
            .map(|tool| settings.line_of(tool) as f32)
            .fold(line32, f32::max);
        let guard = (widest * settings.extra_flow as f32 - 0.5 * line32).max(0.0);
        // The last filament's ram at the end of the print goes in its own
        // band, which has to hold it.
        let last_tool = changes.last()?.last()?.filament;
        let last_ram = (settings.ramming.get(last_tool))
            .or(settings.ramming.first())
            .copied()
            .flatten()
            .filter(|_| settings.printer_ramming);
        if last_ram.is_some() {
            let beads = settings.beads(Some(last_tool), last_tool);
            let height = heights[changes.len() - 1];
            let depth = settings
                .planned_by(span, height, false, last_ram, 0.0, beads)
                .ramming32;
            layers.push(bands::Layer {
                changes: vec![bands::Change {
                    old_category: category(last_tool),
                    new_category: category(last_tool),
                    required_depth: depth,
                    ramming_depth: depth,
                    split_wipe_depth: 0.0,
                }],
                sizing_only: true,
            });
        }

        // A cone keeps every band to the top.
        let shrink = !settings.cone_wall;
        let turned = |layer: usize| layer.is_multiple_of(2);
        let mut plan = bands::plan(&layers, turned, guard, shrink, 0.0);
        if let Wall::Ribs { width, .. } = settings.wall
            && shrink
        {
            // No layer is made so shallow that the ribs, which cross in
            // the middle of the whole tower, stand off its box.
            let (depth, span) = (plan.total + line32, span as f32);
            let rib = (width as f32).min(depth.min(span) / 2.0);
            let floor = 0.5 * depth - 0.5 * rib * (span * span + depth * depth).sqrt() / span;
            if floor > 0.0 {
                plan = bands::plan(&layers, turned, guard, shrink, floor);
            }
        }

        for (row, layer) in banded.iter_mut().zip(&plan.layers) {
            for (change, at) in row.iter_mut().zip(&layer.placements) {
                change.at = *at;
            }
        }
        let band_of = |tool: usize| plan.band_of(category(tool)).unwrap_or(0);
        let into: Vec<Vec<usize>> = changes
            .iter()
            .map(|row| row.iter().map(|change| band_of(change.filament)).collect())
            .collect();
        // Which filament is in hand as each layer starts.
        let mut held = changes.iter().flatten().next().map_or(0, old_of);
        let starts: Vec<usize> = changes
            .iter()
            .map(|row| {
                let start = row.first().map_or(held, old_of);
                held = row.last().map_or(held, |change| change.filament);
                start
            })
            .collect();
        // A band's own filament fills what it has left, right after its
        // last purge there or while in hand at the start of the layer.
        let fills = (into.iter().zip(&starts))
            .map(|(into, start)| {
                let mut by = vec![FillBy::Wall; plan.categories.len()];
                for (at, band) in into.iter().enumerate() {
                    by[*band] = FillBy::Change(at);
                }
                let own = &mut by[band_of(*start)];
                if *own == FillBy::Wall {
                    *own = FillBy::Start;
                }
                by
            })
            .collect();
        let next = (0..changes.len())
            .map(|layer| {
                let above = (layer + 1..changes.len()).find(|above| laid[*above]);
                above.map_or((false, Vec::new()), |above| {
                    (
                        changes_soluble(&changes[above], settings),
                        into[above].clone(),
                    )
                })
            })
            .collect();
        let last_band = plan.layers[changes.len() - 1].local_start[band_of(last_tool)];
        let wall = walls(changes, &starts, laid, settings);
        let mut blocks = Self {
            changes: banded,
            into,
            fills,
            wall,
            next,
            last_band,
            line: line32,
            plan,
        };
        blocks.find_foreign(changes, &starts, laid, settings);
        Some(blocks)
    }

    /// How deep the tower's bands are together.
    pub(crate) fn total(&self) -> f32 {
        self.plan.total
    }

    /// How deep a layer is laid, and how far back.
    pub(crate) fn layer(&self, layer: usize) -> (f32, f32) {
        (self.plan.layers[layer].depth, self.plan.layers[layer].shift)
    }

    pub(crate) fn change(&self, layer: usize, index: usize) -> BandedChange {
        self.changes[layer][index]
    }

    pub(crate) fn wall_after(&self, layer: usize) -> Option<usize> {
        self.wall[layer]
    }

    pub(crate) fn last_band(&self) -> f32 {
        self.last_band
    }

    /// Where the first row of a change lies that is laid whole, from a row
    /// of its own (`banded_first_wipe_row_y`): half a line further back
    /// than on a tower without bands, so that a band's lines stay in it.
    /// Its lines are `wipe` wide.
    pub(crate) fn first_row(
        &self,
        settings: &TowerSettings,
        cursor: f32,
        first: bool,
        wipe: f64,
    ) -> f32 {
        let wipe = wipe as f32;
        let step = settings.row_step32(first) * wipe;
        let row = wipe * settings.extra_flow as f32;
        0.5 * self.line + cursor + step - 0.5 * (wipe + row) + 0.5 * self.line
    }

    /// What `band` has left on `layer`, front and back, where it is laid
    /// and has room for a line (`band_fill_box`).
    fn left_over(&self, layer: usize, band: usize) -> Option<(f32, f32)> {
        let plan = &self.plan.layers[layer];
        if !plan.live[band] {
            return None;
        }
        let low = plan.local_start[band] + plan.used[band] + self.line;
        let high = plan.local_start[band] + self.plan.depth[band];
        (high - low > self.line - WT_EPSILON as f32).then_some((low, high))
    }

    /// What is filled at one point of a layer: what the filament `by`
    /// fills of its own band, and with the wall the bands nobody else
    /// does. `solid` has them all laid close.
    pub(crate) fn fills(&self, layer: usize, by: FillBy, wall: bool, solid: bool) -> Vec<Fill> {
        let (soluble, purged) = &self.next[layer];
        (self.fills[layer].iter().enumerate())
            .filter(|(_, own)| **own == by || (wall && **own == FillBy::Wall))
            .filter_map(|(band, own)| {
                let (low, high) = self.left_over(layer, band)?;
                // Another kind's fill is laid close where the band's own
                // is purged on it next.
                let under = *own == FillBy::Wall && purged.contains(&band);
                Some(Fill {
                    low,
                    high,
                    solid: solid || *soluble || under,
                })
            })
            .collect()
    }

    /// Marks the changes whose first row lands on another kind of
    /// material (`plan_block_substrates`): each band is followed up the
    /// tower as cells of its depth, with the filament the layer laid last
    /// put in each.
    fn find_foreign(
        &mut self,
        changes: &[Vec<Change>],
        starts: &[usize],
        laid: &[bool],
        settings: &TowerSettings,
    ) {
        const CELL: f32 = 0.05;
        let category = |tool: usize| settings.kind(tool).category;
        let line = self.line;
        let mut top: Vec<Vec<Option<usize>>> = (self.plan.depth.iter())
            .map(|depth| vec![None; (depth / CELL).ceil() as usize + 1])
            .collect();
        for layer in (0..changes.len()).filter(|layer| laid[*layer]) {
            let first = layer == 0;
            let plan = &self.plan.layers[layer];
            let start = &plan.local_start;
            let cell = |band: usize, at: f32| {
                let depth = self.plan.depth[band];
                let at = if plan.turned { depth - at } else { at };
                ((at / CELL).floor().max(0.0) as usize).min((depth / CELL).ceil() as usize)
            };
            let mut slow = Vec::with_capacity(changes[layer].len());
            for (index, change) in changes[layer].iter().enumerate() {
                let banded = &self.changes[layer][index];
                let band = self.into[layer][index];
                let wipe = settings.line_of(change.filament);
                let at = if banded.split || change.ram.is_none() {
                    self.first_row(settings, banded.at.wipe, first, wipe) - start[band] - 0.5 * line
                } else {
                    banded.at.ram + banded.ramming - start[band]
                };
                let stagger =
                    settings.stagger_in(layer, index, f64::from(banded.rows), wipe) as f32;
                // Judged by where its rows start otherwise; as an interface
                // they start unstaggered (`plan_interfaces`).
                let mut under = top[band][cell(band, at + stagger)];
                let from = under.or(change.old);
                let interface = !first
                    && from.is_some_and(|from| settings.interfaces.between(from, change.filament));
                if interface {
                    under = top[band][cell(band, at)];
                }
                let foreign = under.is_some_and(|tool| category(tool) != category(change.filament));
                slow.push((!first && foreign, interface));
            }

            // What this layer leaves on top.
            let mut on: Vec<Vec<Option<usize>>> =
                top.iter().map(|cells| vec![None; cells.len()]).collect();
            let mut lay = |band: usize, from: f32, to: f32, tool: usize| {
                if to > from {
                    let (a, b) = (cell(band, from), cell(band, to));
                    on[band][a.min(b)..=a.max(b)].fill(Some(tool));
                }
            };
            for (index, change) in changes[layer].iter().enumerate() {
                let banded = &self.changes[layer][index];
                let new = self.into[layer][index];
                let old_tool = change.old.unwrap_or(change.filament);
                let (ramming, rows) = (banded.ramming, banded.rows);
                if banded.split {
                    let old = self.plan.band_of(category(old_tool)).unwrap_or(0);
                    let at = banded.at.ram - start[old];
                    lay(old, at, at + ramming, old_tool);
                    let at = banded.at.wipe - start[new];
                    lay(new, at, at + rows, change.filament);
                } else {
                    let at = banded.at.ram - start[new];
                    lay(new, at + ramming, at + ramming + rows, change.filament);
                    lay(new, at, at + ramming, old_tool);
                }
            }
            let wall_tool =
                self.wall[layer].map_or(starts[layer], |index| changes[layer][index].filament);
            for (band, begins) in start.iter().enumerate() {
                if let Some((low, high)) = self.left_over(layer, band) {
                    let tool = match self.fills[layer][band] {
                        FillBy::Change(index) => changes[layer][index].filament,
                        FillBy::Start => starts[layer],
                        FillBy::Wall => wall_tool,
                    };
                    let front = begins + 0.5 * line;
                    lay(band, low - front, high - front, tool);
                }
            }
            // The thin seams between are taken for their nearest neighbour.
            for (top, on) in top.iter_mut().zip(&on) {
                if on.iter().all(Option::is_none) {
                    continue;
                }
                *top = (0..on.len())
                    .map(|at| {
                        (0..on.len()).find_map(|away| {
                            (at.checked_sub(away).and_then(|below| on[below]))
                                .or_else(|| on.get(at + away).copied().flatten())
                        })
                    })
                    .collect();
            }
            for (change, slow) in self.changes[layer].iter_mut().zip(slow) {
                (change.slow_first_row, change.interface) = slow;
            }
        }
    }
}

/// Which change of each layer the wall goes after (WipeTower2.cpp
/// `plan_block_wall`): one filament lays it all the way up where it can,
/// so that the wall stands on its own kind. That is one neither soluble,
/// a support's nor flexible: rather one in hand on the last layer laid,
/// then the one in hand on the most layers, then the first. A layer it is
/// not on has one of its kind lay it, else another that is not flexible,
/// else goes by [`wall_after`]; and so does the whole tower with
/// `wipe_tower_filament` set or layers left out.
fn walls(
    changes: &[Vec<Change>],
    starts: &[usize],
    laid: &[bool],
    settings: &TowerSettings,
) -> Vec<Option<usize>> {
    let rigid = |tool: usize| settings.kind(tool).walls() && !settings.kind(tool).flexible;
    // Right after the first change to a filament `pick` takes, else before
    // the changes where it takes the one in hand.
    let place = |layer: usize, pick: &dyn Fn(usize) -> bool| -> Option<Option<usize>> {
        let after = changes[layer]
            .iter()
            .position(|change| pick(change.filament));
        after.map(Some).or(pick(starts[layer]).then_some(None))
    };
    let mut chosen: Option<usize> = None;
    if !settings.forced_filament && !settings.skip_sparse {
        let in_hand = |layer: usize, tool: usize| {
            starts[layer] == tool || changes[layer].iter().any(|c| c.filament == tool)
        };
        let count = |tool: usize| {
            (0..changes.len())
                .filter(|layer| laid[*layer] && in_hand(*layer, tool))
                .count()
        };
        let last = laid.iter().rposition(|laid| *laid);
        let mut tools: Vec<usize> = (starts.iter().copied())
            .chain(changes.iter().flatten().map(|change| change.filament))
            .filter(|tool| rigid(*tool))
            .collect();
        tools.sort_unstable();
        tools.dedup();
        chosen = tools.into_iter().rev().max_by_key(|tool| {
            let on_last = last.is_some_and(|last| in_hand(last, *tool));
            (on_last, count(*tool))
        });
    }
    (0..changes.len())
        .map(|layer| {
            let own = chosen.and_then(|wall| {
                let category = settings.kind(wall).category;
                place(layer, &|tool| tool == wall)
                    .or_else(|| {
                        place(layer, &|tool| {
                            rigid(tool) && settings.kind(tool).category == category
                        })
                    })
                    .or_else(|| place(layer, &rigid))
            });
            own.unwrap_or_else(|| wall_after(&changes[layer], settings))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ramming, Tower, TowerLayer, plan_changes};
    use edge_extrusion::ExtrusionPath;
    use edge_geom::unscaled;

    const PLA: Kind = Kind {
        category: 100,
        soluble: false,
        support: false,
        flexible: false,
    };
    const PETG: Kind = Kind {
        category: 300,
        ..PLA
    };
    const TPU: Kind = Kind {
        category: 600,
        flexible: true,
        ..PLA
    };
    const PVA: Kind = Kind {
        category: 704,
        soluble: true,
        ..PLA
    };

    fn settings(kinds: &[Kind]) -> TowerSettings {
        TowerSettings {
            enabled: true,
            x: 0.0,
            y: 0.0,
            width: 35.0,
            nozzle_diameter: 0.4,
            prime_volume: 45.0,
            brim_width: 0.0,
            single_nozzle: false,
            material_blocks: true,
            kinds: kinds.to_vec(),
            ..TowerSettings::default()
        }
    }

    /// Each layer's changes, as the filaments taken up in turn, starting
    /// with filament 0 in hand.
    fn changes(layers: &[&[usize]], ram: bool) -> Vec<Vec<Change>> {
        let mut held = 0;
        layers
            .iter()
            .map(|layer| {
                layer
                    .iter()
                    .map(|new| Change {
                        ram: ram.then_some(Ramming {
                            volume: 10.0,
                            flow: 10.0,
                        }),
                        volume: 45.0,
                        filament: *new,
                        old: Some(std::mem::replace(&mut held, *new)),
                    })
                    .collect()
            })
            .collect()
    }

    fn laid(layers: &[&[usize]], ram: bool, settings: &TowerSettings) -> Tower {
        plan_changes(&changes(layers, ram), &vec![0.2; layers.len()], settings).unwrap()
    }

    /// How far to the front and the back lines go.
    fn reach<'a>(lines: impl IntoIterator<Item = &'a ExtrusionPath>) -> (f64, f64) {
        lines
            .into_iter()
            .filter(|line| line.part != ExtrusionPath::TOWER_WAY)
            .flat_map(|line| &line.points)
            .map(|point| unscaled(point.y))
            .fold((f64::MAX, f64::MIN), |(low, high), y| {
                (low.min(y), high.max(y))
            })
    }

    /// What filament 1 lays in `layer`, where the layer changes to it
    /// first and then to 0, or the other way about: its rows, its fill and
    /// its ram.
    fn of_one(layer: &TowerLayer, first: bool) -> Vec<&ExtrusionPath> {
        let (own, other) = (&layer.changes[usize::from(!first)], &layer.changes);
        let ram = if first { &other[1].ram } else { &other[0].ram };
        (own.lines.iter().chain(&own.fill))
            .chain(ram.iter().flat_map(|ram| &ram.lines))
            .collect()
    }

    #[test]
    fn each_kind_keeps_to_its_own_ground_on_every_layer() {
        for ram in [false, true] {
            let settings = settings(&[PLA, PETG]);
            let layers: [&[usize]; 6] = [&[1, 0]; 6];
            let tower = laid(&layers, ram, &settings);
            // PLA lays the wall, after the change to it.
            assert!(tower.layers.iter().all(|l| l.finish_after == Some(1)));
            let petg: Vec<(f64, f64)> = (tower.layers.iter())
                .map(|layer| reach(of_one(layer, true)))
                .collect();
            let low = petg.iter().map(|p| p.0).fold(f64::MAX, f64::min);
            let high = petg.iter().map(|p| p.1).fold(f64::MIN, f64::max);
            for layer in &tower.layers {
                let own = &layer.changes[1];
                let rammed = layer.changes[0].ram.iter().flat_map(|ram| &ram.lines);
                let pla = reach(own.lines.iter().chain(&own.fill).chain(rammed));
                assert!(
                    pla.1 < low + 1e-6 || pla.0 > high - 1e-6,
                    "ram {ram}: PLA {pla:?} on PETG's {low}..{high}"
                );
            }
        }
    }

    #[test]
    fn one_kind_or_the_setting_off_leaves_the_tower_as_it_was() {
        let same = settings(&[PLA, PLA]);
        let off = TowerSettings {
            material_blocks: false,
            ..same.clone()
        };
        let layers: [&[usize]; 3] = [&[1], &[0], &[1]];
        let lines = |settings: &TowerSettings| {
            let tower = laid(&layers, true, settings);
            format!("{:?}", tower.layers)
        };
        assert_eq!(lines(&same), lines(&off));
        let two = settings(&[PLA, PETG]);
        assert_ne!(lines(&two), lines(&off));
    }

    #[test]
    fn a_split_change_starts_its_rows_away_from_its_ram() {
        let tower = laid(&[&[1], &[0]], true, &settings(&[PLA, PETG]));
        let block = &tower.layers[1].changes[0];
        let ram = reach(&block.ram.as_ref().unwrap().lines);
        let rows = reach(&block.lines);
        assert!(rows.1 < ram.0 || rows.0 > ram.1, "{rows:?} {ram:?}");
        // The whole volume is laid from its own first row: 45 mm³ at 0.2
        // mm, in lines half a millimetre wide, are 492.3 mm.
        let length: f64 = (block.lines.iter())
            .flat_map(|line| line.points.windows(2))
            .map(|pair| unscaled(pair[1].x - pair[0].x).hypot(unscaled(pair[1].y - pair[0].y)))
            .sum();
        assert!(length > 492.0, "{length}");
    }

    #[test]
    fn one_filament_lays_the_wall_where_it_can() {
        // PLA, PLA, PETG and TPU: the TPU never lays it, and the PLA that
        // is in hand on the last layer does all the way up.
        let kinds = settings(&[PLA, PLA, PETG, TPU]);
        let layers: [&[usize]; 4] = [&[1, 2, 3], &[2, 1, 0], &[3, 2, 1], &[0]];
        let tower = laid(&layers, false, &kinds);
        let after: Vec<Option<usize>> = tower.layers.iter().map(|l| l.finish_after).collect();
        // Both are in hand on all four at one time or another, so it is
        // filament 0: in hand as the first and the third layer start.
        assert_eq!(after, [None, Some(2), None, Some(0)]);
        // With no filament fit for it the layers go by their own rule.
        let tower = laid(&[&[1], &[0]], false, &settings(&[TPU, PVA]));
        let after: Vec<Option<usize>> = tower.layers.iter().map(|l| l.finish_after).collect();
        assert_eq!(after, [None, Some(0)]);
    }

    #[test]
    fn a_purge_on_another_kind_starts_slowly() {
        // PETG is away for a layer, whose PLA fills its band; the next
        // purge of it lands on the PLA.
        let settings = settings(&[PLA, PETG, PLA]);
        let made = changes(&[&[1, 0], &[2, 0], &[1, 0], &[1, 0]], false);
        let blocks = Blocks::plan(&made, &[0.2; 4], &[true; 4], &settings, 35.0).unwrap();
        let slow: Vec<bool> = (0..4).map(|l| blocks.change(l, 0).slow_first_row).collect();
        assert_eq!(slow, [false, false, true, false]);
        // The band is laid close under it.
        let fills = blocks.fills(1, FillBy::Change(1), true, false);
        let petg = blocks.plan.band_of(300).unwrap();
        let depth = blocks.plan.depth[petg];
        assert!(
            (fills.iter())
                .any(|fill| fill.solid && (fill.high - fill.low + 0.5 - depth).abs() < 1e-4),
            "{fills:?}"
        );
    }

    #[test]
    fn the_wall_goes_after_a_filament_that_can_lay_it() {
        // Without bands: PLA in hand, a change to PVA and back.
        let off = TowerSettings {
            material_blocks: false,
            ..settings(&[PLA, PVA])
        };
        let tower = laid(&[&[1], &[0], &[1, 0]], false, &off);
        let after: Vec<Option<usize>> = tower.layers.iter().map(|l| l.finish_after).collect();
        assert_eq!(after, [None, Some(0), Some(1)]);
    }
}
