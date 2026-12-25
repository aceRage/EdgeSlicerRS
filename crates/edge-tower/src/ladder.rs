//! Which of the print's layers the prime tower has a layer of its own for,
//! where objects of different layer heights share it (MixedLayeringTower.cpp
//! `mixed_layering_tower_ladder`; ToolOrdering.cpp
//! `fill_wipe_tower_partitions`): the tower follows the finest object, and a
//! layer that comes too soon above the tower's last has its tool changes
//! purged down there, at that layer's height.

use crate::{Change, Tower, TowerError, TowerLayer, TowerSettings, plan_changes};

/// The reference's `EPSILON`, in mm.
const EPSILON: f64 = 1e-4;

/// How a layer of the print stands to the tower.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// It has a layer of the tower of its own.
    Own,
    /// What it has on the tower goes onto the tower's layer below.
    Joins,
    /// The tower has nothing to do with it (`has_wipe_tower` false).
    Absent,
}

/// One object's layers: where the first begins and each one's top,
/// ascending.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectTops {
    pub bottom: f64,
    pub tops: Vec<f64>,
}

/// What decides whether a layer joins the tower's below
/// (`MixedLayeringTowerParams`).
#[derive(Clone, Debug, Default)]
pub struct Ladder {
    /// A layer nearer than this over the tower's last always joins it.
    pub least: f64,
    /// No join makes the tower's next layer thicker than this.
    pub most: f64,
    /// The finest object's layer height; 0 where the objects' layers do
    /// not differ, and then only `least` counts.
    pub finest: f64,
    /// Every object's layers, where one's vary: the finest of those that
    /// print at a height counts there in place of `finest`
    /// (`MixedLayeringLocalHeight`).
    pub objects: Vec<ObjectTops>,
}

impl Ladder {
    /// For nozzles whose `min_layer_height` and `max_layer_height` are the
    /// two lists (0 in the second for three quarters of the nozzle), and
    /// objects from `finest` to `coarsest` (`tower_min_layer_height`,
    /// `tower_max_layer_height`).
    pub fn new(nozzles: &[f64], least: &[f64], most: &[f64], finest: f64, coarsest: f64) -> Self {
        let at = |list: &[f64], index: usize| list.get(index).or(list.first()).copied();
        let least = (0..nozzles.len())
            .map(|index| at(least, index).unwrap_or(0.07))
            .fold(f64::INFINITY, f64::min);
        let most = (nozzles.iter().enumerate())
            .map(|(index, nozzle)| match at(most, index) {
                Some(most) if most != 0.0 => most,
                _ => 0.75 * nozzle,
            })
            .fold(f64::INFINITY, f64::min);
        Self {
            least: if least.is_finite() { least } else { 0.0 }.max(1e-3),
            most: most.max(coarsest),
            finest,
            objects: Vec::new(),
        }
    }

    /// Below what distance a layer at `z` joins the tower's last.
    pub fn threshold(&self, z: f64) -> f64 {
        if self.objects.is_empty() || self.finest <= 0.0 {
            return self.finest;
        }
        let mut thinnest = 0.0;
        for object in &self.objects {
            let Some(top) = object.tops.last() else {
                continue;
            };
            if z <= object.bottom + EPSILON || z > top + EPSILON {
                continue;
            }
            let at = object.tops.partition_point(|top| *top < z - EPSILON);
            let below = if at == 0 {
                object.bottom
            } else {
                object.tops[at - 1]
            };
            let height = object.tops[at] - below;
            if height > EPSILON && (thinnest == 0.0 || height < thinnest) {
                thinnest = height;
            }
        }
        thinnest
    }

    /// Puts the tower on what more of `layers` it takes to be printed at
    /// all: the first, and in a stretch it is not on (the gap over a raft,
    /// layers with nothing but supports) each one without which its next
    /// layer would be thicker than `most`. `layers` are the tops of those up
    /// to the tower's last, and whether it is on them; one that is not
    /// `free` to have it, printed in the pass of another, is passed over.
    ///
    /// ToolOrdering.cpp `fill_wipe_tower_partitions`, which puts one layer
    /// into the gap over a raft, half way, however thick the two then are;
    /// here there are as many as it takes.
    pub fn close_gaps(&self, layers: &mut [(f64, bool)], free: impl Fn(usize) -> bool) {
        let free: Vec<usize> = (0..layers.len()).filter(|index| free(*index)).collect();
        let mut last = None;
        for (nth, index) in free.iter().enumerate() {
            let (z, on) = layers[*index];
            let too_far = match (last, free.get(nth + 1)) {
                (None, _) => true,
                (Some(last), Some(next)) => layers[*next].0 - last > self.most + EPSILON,
                (Some(_), None) => false,
            };
            if on || too_far {
                layers[*index].1 = true;
                last = Some(z);
            }
        }
    }

    /// How each layer stands to the tower: `layers` are their tops and
    /// whether the tower is on them at all, from the bed up.
    pub fn stands(&self, layers: &[(f64, bool)]) -> Vec<Stand> {
        let mut last: Option<f64> = None;
        (layers.iter().enumerate())
            .map(|(index, (z, on))| {
                if !on {
                    return Stand::Absent;
                }
                if let Some(last) = last {
                    let gap = z - last;
                    let too_thin = gap + EPSILON < self.least;
                    if too_thin {
                        return Stand::Joins;
                    }
                    // Unless what comes next would then be too thick.
                    let next = layers[index + 1..].iter().find(|(_, on)| *on);
                    if gap + EPSILON < self.threshold(*z)
                        && next.is_none_or(|(next, _)| next - last <= self.most + EPSILON)
                    {
                        return Stand::Joins;
                    }
                }
                last = Some(*z);
                Stand::Own
            })
            .collect()
    }
}

/// The tower's layers where the print's stand to it as `stands` says: the
/// print's that make each up, the one it has the height of first.
pub fn members(stands: &[Stand]) -> Vec<Vec<usize>> {
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (index, stand) in stands.iter().enumerate() {
        match stand {
            Stand::Own => members.push(vec![index]),
            Stand::Joins => match members.last_mut() {
                Some(on) => on.push(index),
                None => members.push(vec![index]),
            },
            Stand::Absent => {}
        }
    }
    members
}

/// The tower for a print whose layers stand to it as `stands` says, with
/// `tops` their tops: planned for the layers it has of its own
/// ([`plan_changes`]), each with the changes of those that join it, and
/// given back layer by layer of the print. A layer that joins one has its
/// changes at that one's height ([`TowerLayer::z`]).
pub fn plan_standing(
    changes: &[Vec<Change>],
    tops: &[f64],
    stands: &[Stand],
    settings: &TowerSettings,
) -> Result<Tower, TowerError> {
    let members = members(stands);
    let mut below = 0.0;
    let mut heights = Vec::with_capacity(members.len());
    let mut merged = Vec::with_capacity(members.len());
    for on in &members {
        heights.push(tops[on[0]] - below);
        below = tops[on[0]];
        merged.push(
            (on.iter())
                .flat_map(|index| changes[*index].iter().copied())
                .collect::<Vec<_>>(),
        );
    }
    let planned = plan_changes(&merged, &heights, settings)?;
    let mut layers = vec![TowerLayer::default(); changes.len()];
    for (on, laid) in members.iter().zip(planned.layers) {
        let z = laid.z.unwrap_or(tops[on[0]]);
        // Who lays the wall and what is left to fill: the one that makes
        // the change it follows, the first that makes one where it goes
        // before them all, and with none the last.
        let mut left = laid.finish_after;
        let finisher = (on.iter().copied())
            .find(|index| match &mut left {
                Some(after) if *after < changes[*index].len() => true,
                Some(after) => {
                    *after -= changes[*index].len();
                    false
                }
                None => !changes[*index].is_empty(),
            })
            .or(on.last().copied());
        let first = (on.iter().copied()).find(|index| !changes[*index].is_empty());
        let TowerLayer {
            finish,
            before,
            changes: blocks,
            sparse,
            final_purge,
            mut first_speed,
            ..
        } = laid;
        let mut blocks = blocks.into_iter();
        for index in on {
            let layer = &mut layers[*index];
            layer.changes = blocks.by_ref().take(changes[*index].len()).collect();
            layer.first_speed = first_speed;
            first_speed = first_speed.saturating_sub(changes[*index].len());
            if *index != on[0] || laid.z.is_some() {
                layer.z = Some(z);
            }
        }
        if let Some(index) = finisher {
            layers[index].finish = finish;
            layers[index].finish_after = left;
            layers[index].sparse = sparse;
        }
        if let Some(index) = first {
            layers[index].before = before;
        }
        if let Some(index) = on.last() {
            layers[*index].final_purge = final_purge;
        }
    }
    Ok(Tower { layers, ..planned })
}

/// An object as the tower's size is estimated from it
/// (`MixedLayeringObject`): its layers' tops as it will print them, as the
/// reference plans them, what they would be at the finest object's layer
/// height, and its filaments.
#[derive(Clone, Debug, PartialEq)]
pub struct PlateObject {
    pub tops: Vec<f64>,
    pub planned: Vec<f64>,
    pub at_finest: Vec<f64>,
    pub filaments: Vec<usize>,
}

/// How many times as much the worst layer of the tower holds as it would
/// were every object printed at the finest one's height, and no less than 1
/// (WipeTowerEstimate.cpp `mixed_layering_purge_factor`). `shared` where the
/// objects are sure to share their tool passes wherever their layers may
/// (`shared.rs`).
pub fn purge_factor(ladder: &Ladder, objects: &[PlateObject], shared: bool) -> f64 {
    if ladder.finest <= EPSILON {
        return 1.0;
    }
    let mixed = worst_load(ladder, objects, shared, |object| &object.planned);
    let plain = Ladder {
        objects: Vec::new(),
        ..ladder.clone()
    };
    let even = worst_load(&plain, objects, false, |object| &object.at_finest);
    if even <= EPSILON || mixed <= even {
        1.0
    } else {
        mixed / even
    }
}

/// The layers with those that share a tool pass as one, at the lowest's
/// height, where that saves a tool change (`mixed_layering_shared_layers`).
fn shared_layers(
    ladder: &Ladder,
    layers: Vec<(f64, std::collections::BTreeSet<usize>)>,
    on: Vec<Vec<usize>>,
) -> Vec<(f64, std::collections::BTreeSet<usize>)> {
    let shared: Vec<crate::SharedLayer> = (layers.iter().zip(on).enumerate())
        .map(|(index, ((z, _), objects))| crate::SharedLayer {
            z: *z,
            objects,
            groupable: index > 0,
            span: ladder.threshold(*z),
        })
        .collect();
    let anchors = crate::shared_groups(&shared, |_, _| true);
    let filaments: Vec<Vec<usize>> = (layers.iter())
        .map(|(_, filaments)| filaments.iter().copied().collect())
        .collect();
    let (without, with) = crate::shared_tool_changes(&filaments, &anchors);
    if with >= without {
        return layers;
    }
    let mut merged: Vec<(f64, std::collections::BTreeSet<usize>)> = Vec::new();
    for (index, (z, filaments)) in layers.into_iter().enumerate() {
        match merged.last_mut() {
            Some((_, all)) if anchors[index] != index => all.extend(filaments),
            _ => merged.push((z, filaments)),
        }
    }
    merged
}

/// The most tool changes a mm of the tower holds in one of its layers
/// (`replay_mixed_layering`, `mixed_layering_depth_measure`).
fn worst_load(
    ladder: &Ladder,
    objects: &[PlateObject],
    shared: bool,
    tops: impl Fn(&PlateObject) -> &Vec<f64>,
) -> f64 {
    let mut all: Vec<(f64, usize)> = (objects.iter().enumerate())
        .flat_map(|(index, object)| tops(object).iter().map(move |top| (*top, index)))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut layers: Vec<(f64, std::collections::BTreeSet<usize>)> = Vec::new();
    let mut on: Vec<Vec<usize>> = Vec::new();
    for (top, index) in all {
        if layers.last().is_none_or(|(last, _)| top - last > EPSILON) {
            layers.push((top, Default::default()));
            on.push(Vec::new());
        }
        if let (Some((_, filaments)), Some(on)) = (layers.last_mut(), on.last_mut()) {
            filaments.extend(&objects[index].filaments);
            on.push(index);
        }
    }
    if shared {
        layers = shared_layers(ladder, layers, on);
    }
    layers.retain(|(_, filaments)| !filaments.is_empty());
    let stands = ladder.stands(&layers.iter().map(|(z, _)| (*z, true)).collect::<Vec<_>>());
    let (mut worst, mut load, mut height, mut below) = (0.0f64, 0usize, 0.0, 0.0);
    for (index, ((z, filaments), stand)) in layers.iter().zip(stands).enumerate() {
        // One change for each filament, and one fewer where the layer
        // before is sure to end on one of them.
        let carried = index == 0 || layers[index - 1].1.is_subset(filaments);
        let changes = filaments.len() - usize::from(carried);
        if stand == Stand::Own {
            if height > EPSILON {
                worst = worst.max(load as f64 / height);
            }
            (load, height, below) = (0, z - below, *z);
        }
        load += changes;
    }
    if height > EPSILON {
        worst = worst.max(load as f64 / height);
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(least: f64, most: f64, finest: f64) -> Ladder {
        Ladder {
            least,
            most,
            finest,
            objects: Vec::new(),
        }
    }

    fn joins(ladder: &Ladder, tops: &[f64]) -> Vec<bool> {
        let layers: Vec<(f64, bool)> = tops.iter().map(|z| (*z, true)).collect();
        (ladder.stands(&layers).iter())
            .map(|stand| *stand == Stand::Joins)
            .collect()
    }

    #[test]
    fn a_gap_is_closed_with_no_more_layers_than_it_takes() {
        let ladder = rule(0.08, 0.32, 0.0);
        let closed = |layers: &[(f64, bool)]| {
            let mut layers = layers.to_vec();
            ladder.close_gaps(&mut layers, |_| true);
            layers.iter().map(|(_, on)| *on).collect::<Vec<_>>()
        };
        // Over a raft of two layers a gap of 0.1 and a layer of 0.1 are one
        // layer of the tower, 0.2 and 0.2 are not, and a gap of 0.6 needs
        // both its layers.
        let raft = [(0.25, true), (0.55, true)];
        let over = |rest: &[(f64, bool)]| closed(&[&raft[..], rest].concat())[2..].to_vec();
        assert_eq!(over(&[(0.65, false), (0.75, true)]), [false, true]);
        assert_eq!(over(&[(0.75, false), (0.95, true)]), [true, true]);
        assert_eq!(
            over(&[(0.85, false), (1.15, false), (1.35, true)]),
            [true, true, true]
        );
        // Where the upper layer in the gap prints in a pass begun lower,
        // the lower one has it alone.
        let mut shared = [(0.2, true), (0.4, false), (0.45, false), (0.6, true)];
        ladder.close_gaps(&mut shared, |index| index != 2);
        assert_eq!(shared.map(|(_, on)| on), [true, true, false, true]);
        // Supports alone from the bed up: the tower stands on it all the
        // same, on every other layer of 0.15 mm.
        assert_eq!(
            closed(&[(0.2, false), (0.35, false), (0.5, false), (0.65, true)]),
            [true, false, true, true]
        );
    }

    /// The reference's own cases ("The tower join rule: floor, threshold
    /// and cap", "The tower ladder returns each layer's tower layer").
    #[test]
    fn a_layer_too_near_the_tower_s_last_joins_it() {
        let ladder = rule(0.07, 0.3, 0.12);
        assert_eq!(
            joins(&ladder, &[0.2, 0.32, 0.40, 0.44]),
            [false, false, true, false]
        );
        assert_eq!(joins(&ladder, &[0.2, 0.25, 0.9]), [false, true, false]);
        assert_eq!(joins(&ladder, &[0.2, 0.28, 0.56]), [false; 3]);
        assert_eq!(joins(&ladder, &[0.01]), [false]);
        assert_eq!(
            joins(&ladder, &[0.20, 0.32, 0.40, 0.44, 0.56, 0.60, 0.68]),
            [false, false, true, false, false, true, false]
        );
        // One layer height for all: only what is too thin to print.
        let plain = rule(0.07, 0.3, 0.0);
        assert_eq!(
            joins(&plain, &[0.2, 0.4, 0.48, 0.52]),
            [false, false, false, true]
        );
        // No object prints a layer there: again only that.
        let local = Ladder {
            objects: vec![ObjectTops {
                bottom: 0.0,
                tops: vec![0.2],
            }],
            ..ladder
        };
        assert_eq!(joins(&local, &[0.2, 0.28]), [false, false]);
    }

    /// "The local tower threshold is the thinnest layer printing at a Z".
    #[test]
    fn the_threshold_follows_the_finest_layer_there() {
        let of = |tops: &[f64]| ObjectTops {
            bottom: 0.0,
            tops: tops.to_vec(),
        };
        let ladder = Ladder {
            objects: vec![of(&[0.2, 0.32, 0.44]), of(&[0.2, 0.4])],
            ..rule(0.07, 0.3, 0.12)
        };
        for (z, height) in [
            (0.1, 0.2),
            (0.32, 0.12),
            (0.40, 0.12),
            (0.44, 0.12),
            (0.5, 0.0),
            (0.0, 0.0),
        ] {
            assert!((ladder.threshold(z) - height).abs() < 1e-9, "at {z}");
        }
    }

    #[test]
    fn the_limits_are_the_nozzles_strictest() {
        let ladder = Ladder::new(&[0.4, 0.4], &[0.08, 0.1], &[0.32, 0.28], 0.12, 0.2);
        assert_eq!((ladder.least, ladder.most), (0.08, 0.28));
        // None set for a nozzle, and an object coarser than they allow.
        let ladder = Ladder::new(&[0.4], &[], &[0.0], 0.12, 0.35);
        assert_eq!((ladder.least, ladder.most), (0.07, 0.35));
        assert!((Ladder::new(&[0.4], &[], &[0.0], 0.1, 0.2).most - 0.3).abs() < 1e-9);
    }

    #[test]
    fn a_plate_of_two_heights_reserves_for_the_changes_that_join() {
        let tops = |height: f64| -> Vec<f64> {
            (0..40)
                .map(|index| 0.2 + f64::from(index) * height)
                .collect()
        };
        let object = |height: f64| PlateObject {
            tops: tops(height),
            planned: tops(height),
            at_finest: tops(0.12),
            filaments: vec![0, 1],
        };
        let ladder = rule(0.07, 0.3, 0.12);
        // Two layers in one of 0.12 mm, a change in each, over one.
        let factor = purge_factor(&ladder, &[object(0.12), object(0.2)], false);
        assert!((factor - 2.0).abs() < 1e-9, "{factor}");
        // Whole multiples of the finest join nothing.
        assert_eq!(
            purge_factor(&ladder, &[object(0.12), object(0.24)], false),
            1.0
        );
    }

    /// Layers of 0.12 mm and of 0.15 mm, at 0.32 and 0.35, in one pass: it
    /// makes one change where its layers made one each.
    #[test]
    fn a_shared_pass_counts_as_one_layer() {
        let object = |tops: &[f64]| PlateObject {
            tops: tops.to_vec(),
            planned: tops.to_vec(),
            at_finest: vec![0.2, 0.32],
            filaments: vec![0, 1],
        };
        let objects = [object(&[0.2, 0.32]), object(&[0.2, 0.35])];
        let ladder = rule(0.07, 0.3, 0.12);
        assert!((purge_factor(&ladder, &objects, false) - 2.0).abs() < 1e-9);
        assert!((purge_factor(&ladder, &objects, true) - 1.0).abs() < 1e-9);
    }

    /// Three layers of the print on two of the tower's: the third's change
    /// goes beside the second's, at its height, and the tower is as deep
    /// as two changes need.
    #[test]
    fn a_layer_that_joins_is_purged_at_the_height_below() {
        let settings = TowerSettings {
            enabled: true,
            x: 100.0,
            y: 50.0,
            width: 30.0,
            ..TowerSettings::default()
        };
        let change = |old: usize, filament: usize| Change {
            ram: None,
            volume: 45.0,
            filament,
            old: Some(old),
        };
        let changes = [
            vec![change(0, 1)],
            vec![change(1, 0)],
            vec![change(0, 1)],
            vec![change(1, 0)],
        ];
        let tops = [0.2, 0.32, 0.4, 0.44];
        let stands = rule(0.07, 0.3, 0.12).stands(&tops.map(|top| (top, true)));
        let tower = plan_standing(&changes, &tops, &stands, &settings).unwrap();
        let heights: Vec<Option<f64>> = tower.layers.iter().map(|layer| layer.z).collect();
        assert_eq!(heights, [None, None, Some(0.32), None]);
        assert!(tower.layers.iter().all(|layer| layer.changes.len() == 1));
        // The wall once for each layer of the tower.
        let walls: Vec<bool> = (tower.layers.iter())
            .map(|layer| !layer.finish.is_empty())
            .collect();
        assert_eq!(walls.iter().filter(|wall| **wall).count(), 3);
        // As the tower for the same changes on layers of their own.
        let merged = [
            changes[0].clone(),
            [changes[1].clone(), changes[2].clone()].concat(),
            changes[3].clone(),
        ];
        let alone = plan_changes(&merged, &[0.2, 0.12, 0.12], &settings).unwrap();
        let laid = |tower: &Tower| -> usize {
            (tower.layers.iter())
                .flat_map(|layer| &layer.changes)
                .map(|block| block.lines.len())
                .sum()
        };
        assert!(laid(&alone) > 0);
        assert_eq!(laid(&tower), laid(&alone));
    }
}
