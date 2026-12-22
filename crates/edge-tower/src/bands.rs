//! Which part of the depth of a printer's own tower each kind of material
//! takes (WipeTowerBands.hpp; `wipe_tower_material_blocks`).
//!
//! Every adhesiveness category on the tower gets one band across it, as
//! deep as the most the category takes on any layer, in the same place on
//! every layer, so that what is purged always lands on its own kind. With
//! `shrink` the bands are ordered by their last use, longest first, and
//! each is laid only up to it: they drop out from the back, and each
//! layer stands on the one below.
//!
//! Worked in single precision, as there.

/// One tool change, as the bands see it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Change {
    pub old_category: i32,
    pub new_category: i32,
    /// What the change takes in one box: the ram, and the rows that carry
    /// on in the ram's last.
    pub required_depth: f32,
    /// The ram's rows; nothing when the old filament is not rammed.
    pub ramming_depth: f32,
    /// The new filament's rows laid from a row of their own, for a change
    /// that is split.
    pub split_wipe_depth: f32,
}

impl Change {
    /// A change from one kind to another with a ram: the ram goes in the
    /// old filament's band and the rows in the new one's. Any other change
    /// has one box, in the new filament's band.
    pub fn split(&self) -> bool {
        self.old_category != self.new_category && self.ramming_depth > 0.0
    }
}

/// One layer's tool changes.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub changes: Vec<Change>,
    /// Only makes its bands deep enough (the last filament's unload, laid
    /// in the last layer's frame), and is no use of them.
    pub sizing_only: bool,
}

/// Where a change lies on its layer, in depth from the layer's own front,
/// before the layer is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placement {
    /// Where its box starts, or for a split change its ram.
    pub ram: f32,
    /// Where its rows start: the same, unless it is split.
    pub wipe: f32,
}

/// The bands on one layer.
#[derive(Clone, Debug, Default)]
pub struct LayerPlan {
    /// Where each band starts on this layer.
    pub local_start: Vec<f32>,
    /// How much of each band the layer's changes take.
    pub used: Vec<f32>,
    pub placements: Vec<Placement>,
    /// Whether each band is laid on this layer.
    pub live: Vec<bool>,
    /// How deep the layer is: its live bands together.
    pub depth: f32,
    /// How far back the layer is laid, so that its bands stand on the
    /// same ground turned or not.
    pub shift: f32,
    pub turned: bool,
}

/// The bands of a whole tower.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// The category of each band, front to back.
    pub categories: Vec<i32>,
    pub start: Vec<f32>,
    pub depth: Vec<f32>,
    /// The last layer whose changes use each band.
    pub last_use: Vec<usize>,
    /// The last layer that lays each band.
    pub last_laid: Vec<usize>,
    pub total: f32,
    pub layers: Vec<LayerPlan>,
}

impl Plan {
    pub fn band_of(&self, category: i32) -> Option<usize> {
        self.categories.iter().position(|c| *c == category)
    }

    /// Whether any band stops below the last layer of changes.
    #[cfg(test)]
    pub fn shrunk(&self, last_layer: usize) -> bool {
        self.last_laid.iter().any(|laid| *laid < last_layer)
    }
}

/// The kinds of material in the order they are met, the old filament's
/// before the new one's.
pub fn categories_of(layers: &[Layer]) -> Vec<i32> {
    let mut found = Vec::new();
    for change in layers.iter().flat_map(|layer| &layer.changes) {
        for category in [change.old_category, change.new_category] {
            if !found.contains(&category) {
                found.push(category);
            }
        }
    }
    found
}

/// Plans the bands. `turned` says whether a layer is laid turned end for
/// end. `guard` is added to the back of every band, for the row a purge
/// may lay past its box. With `shrink`, no layer is made shallower than
/// `min_depth`: a band that starts below it is laid to the last layer.
pub fn plan(
    layers: &[Layer],
    turned: impl Fn(usize) -> bool,
    guard: f32,
    shrink: bool,
    min_depth: f32,
) -> Plan {
    let mut plan = Plan {
        categories: categories_of(layers),
        ..Plan::default()
    };
    let count = plan.categories.len();
    let index = |categories: &[i32], category: i32| {
        categories.iter().position(|c| *c == category).unwrap_or(0)
    };

    let mut last = vec![0usize; count];
    for (at, layer) in layers.iter().enumerate().filter(|(_, l)| !l.sizing_only) {
        for change in &layer.changes {
            for category in [change.old_category, change.new_category] {
                last[index(&plan.categories, category)] = at;
            }
        }
    }
    if shrink {
        // Stable, so that bands used as long keep the order they are met.
        let mut order: Vec<usize> = (0..count).collect();
        order.sort_by(|a, b| last[*b].cmp(&last[*a]));
        plan.categories = order.iter().map(|b| plan.categories[*b]).collect();
        last = order.iter().map(|b| last[*b]).collect();
    }
    plan.last_use = last;

    plan.depth = vec![0.0; count];
    for layer in layers {
        let mut used = vec![0.0f32; count];
        for change in &layer.changes {
            let new = index(&plan.categories, change.new_category);
            if change.split() {
                used[index(&plan.categories, change.old_category)] += change.ramming_depth;
                used[new] += change.split_wipe_depth;
            } else {
                used[new] += change.required_depth;
            }
        }
        for (depth, used) in plan.depth.iter_mut().zip(used) {
            *depth = depth.max(used);
        }
    }
    for depth in &mut plan.depth {
        *depth += guard;
        plan.start.push(plan.total);
        plan.total += *depth;
    }
    let last_layer = layers.iter().rposition(|l| !l.sizing_only).unwrap_or(0);
    plan.last_laid = (0..count)
        .map(|band| {
            if shrink && plan.start[band] >= min_depth {
                plan.last_use[band]
            } else {
                last_layer
            }
        })
        .collect();

    for (at, layer) in layers.iter().enumerate() {
        let turned = turned(at);
        let live: Vec<bool> = (0..count)
            .map(|band| !shrink || layer.sizing_only || at <= plan.last_laid[band])
            .collect();
        let depth = (plan.depth.iter().zip(&live))
            .filter(|(_, live)| **live)
            .fold(0.0f32, |sum, (depth, _)| sum + depth);
        let local_start: Vec<f32> = (plan.start.iter().zip(&plan.depth))
            .map(
                |(start, deep)| {
                    if turned { depth - start - deep } else { *start }
                },
            )
            .collect();
        let mut used = vec![0.0f32; count];
        let mut placements = Vec::with_capacity(layer.changes.len());
        for change in &layer.changes {
            let old = index(&plan.categories, change.old_category);
            let new = index(&plan.categories, change.new_category);
            placements.push(if change.split() {
                let ram = local_start[old] + used[old];
                used[old] += change.ramming_depth;
                let wipe = local_start[new] + used[new];
                used[new] += change.split_wipe_depth;
                Placement { ram, wipe }
            } else {
                let at = local_start[new] + used[new];
                used[new] += change.required_depth;
                Placement { ram: at, wipe: at }
            });
        }
        plan.layers.push(LayerPlan {
            local_start,
            used,
            placements,
            live,
            depth,
            shift: if turned { plan.total - depth } else { 0.0 },
            turned,
        });
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(old: i32, new: i32, required: f32, ram: f32, split: f32) -> Change {
        Change {
            old_category: old,
            new_category: new,
            required_depth: required,
            ramming_depth: ram,
            split_wipe_depth: split,
        }
    }

    fn layer(changes: &[Change]) -> Layer {
        Layer {
            changes: changes.to_vec(),
            sizing_only: false,
        }
    }

    fn even(layer: usize) -> bool {
        layer.is_multiple_of(2)
    }

    #[test]
    fn a_change_between_kinds_is_split_and_each_band_stays_in_place() {
        // PLA (100) to PETG (300) and back: 2 mm of ram and 4 mm of rows.
        let there = change(100, 300, 5.0, 2.0, 4.0);
        let back = change(300, 100, 5.0, 2.0, 4.0);
        let made = plan(&[layer(&[there]), layer(&[back])], even, 0.5, false, 0.0);
        assert_eq!(made.categories, [100, 300]);
        // Each holds the deeper of a ram (2) and the rows (4), and 0.5.
        assert_eq!(made.depth, [4.5, 4.5]);
        assert_eq!(made.start, [0.0, 4.5]);
        assert_eq!(made.total, 9.0);
        // The first layer is turned: the band at the front is at its back.
        assert_eq!(made.layers[0].local_start, [4.5, 0.0]);
        let at = |ram, wipe| Placement { ram, wipe };
        assert_eq!(made.layers[0].placements, [at(4.5, 0.0)]);
        // The second is not: the ram of the PETG at 4.5, the PLA at 0.
        assert_eq!(made.layers[1].placements, [at(4.5, 0.0)]);
        assert_eq!(made.layers[1].used, [4.0, 2.0]);
    }

    #[test]
    fn a_change_within_a_kind_or_without_a_ram_keeps_one_box() {
        let within = change(100, 100, 5.0, 2.0, 0.0);
        let without = change(100, 300, 3.0, 0.0, 0.0);
        let made = plan(&[layer(&[within, without])], |_| false, 0.0, false, 0.0);
        assert_eq!(made.depth, [5.0, 3.0]);
        let ground: Vec<(f32, f32)> = (made.layers[0].placements.iter())
            .map(|p| (p.ram, p.wipe))
            .collect();
        assert_eq!(ground, [(0.0, 0.0), (5.0, 5.0)]);
    }

    #[test]
    fn bands_drop_out_from_the_back_after_their_last_use() {
        // PETG is met first and used on two layers, PLA on all four.
        let (a, b) = (
            change(300, 100, 2.0, 0.0, 0.0),
            change(100, 300, 3.0, 0.0, 0.0),
        );
        let own = change(100, 100, 1.0, 0.0, 0.0);
        let layers = [layer(&[a]), layer(&[b]), layer(&[a, own]), layer(&[own])];
        let made = plan(&layers, even, 0.0, true, 0.0);
        assert_eq!(made.categories, [100, 300]);
        assert_eq!(made.last_laid, [3, 2]);
        assert!(made.shrunk(3));
        assert_eq!(made.depth, [3.0, 3.0]);
        // The last layer has only the PLA's band, unturned where it was.
        assert_eq!(made.layers[3].live, [true, false]);
        assert_eq!((made.layers[3].depth, made.layers[3].shift), (3.0, 0.0));
        // A turned layer as shallow is laid further back: the turn brings
        // it to the same ground.
        let five = [&layers[..], &[layer(&[own])]].concat();
        let made = plan(&five, even, 0.0, true, 0.0);
        assert_eq!((made.layers[4].depth, made.layers[4].shift), (3.0, 3.0));
        // Under the floor a band is laid to the last layer.
        let made = plan(&layers, even, 0.0, true, 3.5);
        assert_eq!(made.last_laid, [3, 3]);
        assert!(!made.shrunk(3));
    }

    #[test]
    fn the_last_unload_deepens_its_band_and_is_no_use_of_it() {
        let mut sizing = layer(&[change(300, 300, 6.0, 6.0, 0.0)]);
        sizing.sizing_only = true;
        let layers = [
            layer(&[change(100, 300, 3.0, 0.0, 0.0)]),
            layer(&[change(300, 100, 3.0, 0.0, 0.0)]),
            sizing,
        ];
        let made = plan(&layers, even, 0.0, true, 0.0);
        assert_eq!(made.depth, [3.0, 6.0]);
        assert_eq!(made.last_use, [1, 1]);
    }
}
