//! The plate's layers shared out copy by copy, for printing object by
//! object (`print_sequence` "by object"; GCode.cpp `_do_export`, the loop
//! over `print_object_instances_ordering`, and `process_layers` for one
//! instance): each copy's layers in turn, every entry holding only what
//! of the plate's layer is that copy's, as the writer shares a layer out
//! among the copies it labels (`edge_gcode::CopyShares`).
//!
//! On each of a copy's layers its filaments go in the order the reference
//! works out for one object alone, which starts from the tool the last one
//! ended with (ToolOrdering.cpp `reorder_extruders`; [`turns_of`]), or in the
//! order set for that layer of the copy ([`Fixed`]). The skirt goes with the first
//! copy, which the reference prints it with (GCode.cpp
//! `m_skirt_group_done`). A copy's support and brim go with its first
//! filament on the layer, whichever filament began the plate's layer; a
//! brim in a filament chosen for it (`brim_filament_id`) with that
//! filament's turn (GCode.cpp `generate_object_brim`). On nozzles of two
//! sizes skirt and brim go with the filament they were cut for
//! ([`begins_with`]; `crate::skirt_nozzles`).

use std::collections::BTreeMap;
use std::ops::Range;

use edge_contour::LayerProfiles;
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Role};
use edge_gcode::{CopyShares, Layer, ObjectLabel, ObjectRun};
use edge_geom::Point2;

use crate::Failure;
use crate::object_towers::{CopyTurns, ObjectTower};
use crate::order::Fixed;

/// One entry of a copy's layer: what of a plate entry is the copy's.
#[derive(Default)]
struct Kept {
    /// The plate's entry it is taken from.
    entry: usize,
    /// What it lays on the copy's own prime tower: which of the towers, and
    /// which of its entries.
    tower: Option<(usize, usize)>,
    around: Vec<ExtrusionLoop>,
    support: Vec<ExtrusionPath>,
    support_own: Vec<Option<usize>>,
    /// Whose the support lines are: the copy's own, all of them.
    support_of: Vec<Option<usize>>,
    loops: Vec<ExtrusionLoop>,
    islands: Vec<Range<usize>>,
    paths: Vec<ExtrusionPath>,
    profiles: LayerProfiles,
}

/// The plate's layers shared out copy by copy.
pub(crate) struct Split {
    kept: Vec<Kept>,
    /// Each copy's entries, in the order the copies are printed.
    pub runs: Vec<ObjectRun>,
    /// For each entry, whether its copy has support on its layer.
    pub support: Vec<bool>,
}

/// Whether a filament, from 0, does for a support line that may be laid
/// in any, given by its entry and its place there; None for a line that is
/// asked to be laid in one.
pub(crate) type Suits<'a> = &'a dyn Fn(usize, usize, usize) -> Option<bool>;

/// The copy a skirt goes round, if it goes round one alone.
fn skirt_of(copies: &[ObjectLabel], skirt: &ExtrusionLoop) -> Option<usize> {
    if skirt.role != Role::Skirt {
        return None;
    }
    let points = &skirt.polygon.points;
    // A skirt is convex and turns to the left.
    let within = |at: &Point2| {
        (points.iter().zip(points.iter().cycle().skip(1))).all(|(a, b)| {
            i128::from(b.x - a.x) * i128::from(at.y - a.y)
                >= i128::from(b.y - a.y) * i128::from(at.x - a.x)
        })
    };
    let mut inside = (0..copies.len()).filter(|copy| {
        let hull = &copies[*copy].hull;
        !hull.is_empty() && hull.iter().all(within)
    });
    inside.next().filter(|_| inside.next().is_none())
}

/// The order a copy's turns go in on its layer `at`, by their places in
/// `tools`, the plate's: as set for that layer, else the filament `held`
/// first.
fn in_turn(tools: &[usize], at: usize, held: Option<usize>, fixed: &Fixed) -> Vec<usize> {
    let mut turns: Vec<usize> = (0..tools.len()).collect();
    if let Some(order) = fixed.order(at, tools, |tool| tool as u32 + 1) {
        turns.sort_by_key(|turn| order.iter().position(|tool| *tool == tools[*turn]));
    } else if let Some(first) = tools.iter().position(|own| Some(*own) == held) {
        turns.rotate_left(first);
    }
    turns
}

/// A copy's turns on each of its layers where some are laid in thinner ones,
/// from the lowest up ([`crate::sublayers::turns`]), by the first of the
/// plate's entries there. `on` gives how low an entry lies and its filament,
/// where the copy has something of it, and `held` is the filament in hand.
fn from_the_lowest(
    layers: &[Range<usize>],
    held: Option<usize>,
    fixed: &Fixed,
    on: &dyn Fn(usize) -> Option<(i64, usize)>,
) -> BTreeMap<usize, Vec<(i64, usize)>> {
    let mut starts = Vec::new();
    let mut steps: Vec<Vec<crate::sublayers::Step>> = Vec::new();
    for range in layers {
        let mut own: BTreeMap<std::cmp::Reverse<i64>, Vec<usize>> = BTreeMap::new();
        for (level, filament) in range.clone().filter_map(on) {
            let step = own.entry(std::cmp::Reverse(level)).or_default();
            if !step.contains(&filament) {
                step.push(filament);
            }
        }
        if !own.is_empty() {
            starts.push(range.start);
            steps.push((own.into_iter().map(|(level, own)| (level.0, own))).collect());
        }
    }
    let first: Vec<usize> = (steps.first().and_then(|own| own.last()))
        .map(|(_, tools)| {
            (in_turn(tools, 0, held, fixed).into_iter())
                .map(|turn| tools[turn])
                .collect()
        })
        .unwrap_or_default();
    let set = |at: usize, on: &[usize]| fixed.order(at, on, |tool| tool as u32 + 1);
    let turns = crate::sublayers::turns(&first, &steps, set, |tools, laid| {
        let mut list = tools.to_vec();
        if let Some(at) = tools.iter().position(|tool| Some(tool) == laid.last()) {
            list.rotate_left(at);
        }
        list
    });
    starts.into_iter().zip(turns).collect()
}

/// What prints on one layer of a copy: filaments, from 0, in the plate's
/// order; one of them, with `any`, where there is only support that any
/// of them may lay.
#[derive(Clone, Debug, Default)]
pub(crate) struct Turns {
    pub(crate) tools: Vec<usize>,
    pub(crate) any: bool,
    /// Whether they keep that order but for starting with the filament in
    /// hand ([`crate::order::outermost_first`]).
    pub(crate) kept: bool,
}

/// What the order of a copy's filaments is worked out from, filaments from
/// 0: the number each goes by in the project, and what going from one to
/// another costs.
pub(crate) struct Costs<'a> {
    pub(crate) number: &'a dyn Fn(usize) -> u32,
    pub(crate) change: &'a dyn Fn(usize, usize) -> f32,
}

/// The turns of each of `copies`, in the order they are printed, as
/// [`Split::new`] will have them: its layers, by their places among the
/// plate's, with the filaments that print there in their order. The first
/// copy starts in the plate's order, which is settled by that copy's own
/// pieces, and each after it with the filament in hand; the layers above are
/// put in order as a plate's are, of what the copy itself prints on them
/// ([`crate::order::layers`]). Where the plate's first layer has nothing of
/// the first copy, all of it a slab's that ends higher up
/// (`crate::slabs`), it starts with `begins`, the filament that layer would
/// have started with (`ToolOrdering::reorder_extruders`: "All extruders are
/// zero"). `first` says which filament a copy starts with
/// if it has it on its first layer, given the copy and what prints there.
pub(crate) fn turns_of(
    copies: &[&[Turns]],
    fixed: &Fixed,
    begins: Option<usize>,
    first: &dyn Fn(usize, &[usize]) -> Option<usize>,
    costs: &Costs<'_>,
) -> Vec<CopyTurns> {
    let empty = |layers: &&[Turns]| layers.first().is_some_and(|layer| layer.tools.is_empty());
    let mut held: Option<usize> = begins.filter(|_| copies.first().is_some_and(empty));
    (copies.iter().enumerate())
        .map(|(copy, layers)| {
            let own: Vec<(usize, &Turns)> = (layers.iter().enumerate())
                .filter(|(_, layer)| !layer.tools.is_empty())
                .collect();
            let Some(((_, begins), later)) = own.split_first() else {
                return Vec::new();
            };
            // The filaments of a layer from the lowest up, `held` first; where
            // any will do, `held` alone if it is one of them.
            let listed = |Turns { tools, any, kept }: &Turns, held: Option<usize>| {
                let held = held.filter(|held| tools.contains(held));
                if *any {
                    return held.or(tools.first().copied()).into_iter().collect();
                }
                let mut list = tools.clone();
                if *kept {
                    return list;
                }
                list.sort_by_key(|tool| (Some(*tool) != held, (costs.number)(*tool)));
                list.dedup();
                list
            };
            let set = |at: usize, on: &[usize]| fixed.order(at, on, |tool| tool as u32 + 1);
            let mut order: Vec<usize> = match held {
                None if !begins.any => {
                    let mut order = begins.tools.clone();
                    order.dedup();
                    order
                }
                _ => listed(begins, held),
            };
            if let Some(at) = order
                .iter()
                .position(|own| begins.kept && Some(*own) == held)
            {
                order.rotate_left(at);
            }
            let goes_first = (!begins.any && !begins.kept && set(0, &order).is_none())
                .then(|| first(copy, &order))
                .flatten();
            if let Some(at) = order.iter().position(|own| Some(*own) == goes_first) {
                order.swap(0, at);
            }
            let mut ended = order.last().copied();
            let lists: Vec<Vec<usize>> = (later.iter())
                .map(|(_, turns)| {
                    let list = listed(turns, ended);
                    ended = list.last().copied().or(ended);
                    let mut from_lowest = list;
                    if !turns.kept {
                        from_lowest.sort_by_key(|tool| (costs.number)(*tool));
                    }
                    from_lowest
                })
                .collect();
            let kept = (own.iter().enumerate())
                .filter(|(_, (_, turns))| turns.kept)
                .map(|(place, _)| place)
                .collect();
            let orders = crate::order::layers(order, &lists, &kept, set, costs.change);
            held = orders.last().and_then(|order| order.last()).copied();
            (own.iter().zip(orders))
                .map(|((index, _), order)| (*index, order))
                .collect()
        })
        .collect()
}

impl Split {
    /// Shares out `base`, the plate's entries, `layer_of` giving each
    /// one's layer, among `copies` printed in `order`. `profiles` are the
    /// contoured lines of each entry, or none. With `supports_apart`
    /// the support lines of each entry are its filament's to lay, but for
    /// those any will do for, which go with a turn the copy has;
    /// otherwise all of a copy's go with its first turn on a layer.
    /// `brim_chosen` says whether a copy's brim is its entry's filament's to
    /// lay, and `skirt_chosen` whether a skirt is; `skirt_shared` says that
    /// there is one skirt round everything. `fixed` has the orders set for layers, counted for each copy from
    /// its own first. `turned` has the turns of each copy in the order they
    /// are printed ([`turns_of`]); one with one of `towers` has those its tower
    /// was laid for. `levels` has how far under its layer's top each entry is
    /// laid ([`crate::sublayers::level`]), or nothing where all are laid at it:
    /// a copy's turns on a layer then go from the lowest up.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        base: &[Layer<'_>],
        layer_of: &[usize],
        levels: &[i64],
        order: &[usize],
        copies: &[ObjectLabel],
        profiles: &[&LayerProfiles],
        supports_apart: Option<Suits<'_>>,
        brim_chosen: &dyn Fn(usize) -> bool,
        skirt_chosen: bool,
        skirt_shared: bool,
        fixed: &Fixed,
        turned: &[CopyTurns],
        towers: &[ObjectTower],
    ) -> Result<Self, Failure> {
        let shares: Vec<CopyShares> = base
            .iter()
            .map(|layer| CopyShares::of(layer, copies))
            .collect();
        // The plate's entries layer by layer.
        let mut layers: Vec<Range<usize>> = Vec::new();
        for (entry, layer) in layer_of.iter().enumerate() {
            match layers.last_mut() {
                Some(range) if layer_of[range.start] == *layer => range.end = entry + 1,
                _ => layers.push(entry..entry + 1),
            }
        }
        let level = |entry: usize| levels.get(entry).copied().unwrap_or(0);
        let mut kept: Vec<Kept> = Vec::new();
        let mut runs = Vec::with_capacity(order.len());
        let mut support = Vec::new();
        let mut tool: Option<usize> = None;
        for (run, &copy) in order.iter().enumerate() {
            let start = kept.len();
            let mut own_layer = 0;
            let own_tower = towers.iter().position(|tower| tower.copy == copy);
            let on = |turns: &'_ CopyTurns, layer: usize| -> Option<Vec<usize>> {
                let at = turns.binary_search_by_key(&layer, |turn| turn.0).ok()?;
                Some(turns[at].1.clone())
            };
            let planned = |layer: usize| on(&towers[own_tower?].turns, layer);
            let rising = match levels.is_empty() {
                true => BTreeMap::new(),
                false => from_the_lowest(&layers, tool, fixed, &|entry| {
                    let share = &shares[entry];
                    let own = |owners: &[usize]| owners.contains(&copy);
                    (own(&share.islands) || own(&share.paths))
                        .then(|| (level(entry), base[entry].filament))
                }),
            };
            for range in &layers {
                let mut on_layer: Vec<Kept> = Vec::new();
                let mut around = Vec::new();
                let mut lines = Vec::new();
                let mut lines_own = Vec::new();
                // The support lines any filament will do for.
                let mut any: Vec<(usize, usize)> = Vec::new();
                // What is left of a skirt cut to a nozzle's reach, by turn:
                // laid where its loops would be.
                let mut skirts: Vec<(usize, Vec<ExtrusionPath>)> = Vec::new();
                for entry in range.clone() {
                    let (layer, share) = (&base[entry], &shares[entry]);
                    let mut stays = Vec::new();
                    for (lp, owner) in layer.around.iter().zip(&share.around) {
                        let ours = match owner.or_else(|| skirt_of(copies, lp)) {
                            Some(owner) => owner == copy,
                            // The skirt round them all, and a brim of several copies,
                            // with the first copy.
                            None => run == 0,
                        };
                        let chosen = match lp.role {
                            Role::Brim => brim_chosen(copy),
                            _ => skirt_chosen,
                        };
                        if ours && chosen {
                            stays.push(lp.clone());
                        } else if ours {
                            around.push(lp.clone());
                        }
                    }
                    let (mut held_up, mut held_own) = (Vec::new(), Vec::new());
                    let cut = (layer.support.iter().zip(&share.support))
                        .filter(|(line, owner)| {
                            let ours = match skirt_shared {
                                true => run == 0,
                                false => **owner == copy,
                            };
                            line.role == Role::Skirt && ours
                        })
                        .map(|(line, _)| line.clone())
                        .collect::<Vec<_>>();
                    if !cut.is_empty() {
                        skirts.push((entry, cut));
                    }
                    for (at, line) in layer.support.iter().enumerate() {
                        if share.support[at] == copy && line.role != Role::Skirt {
                            if supports_apart
                                .is_some_and(|suits| suits(entry, at, layer.filament).is_some())
                            {
                                any.push((entry, at));
                                continue;
                            }
                            held_up.push(line.clone());
                            held_own.push(layer.support_own.get(at).copied().flatten());
                        }
                    }
                    if supports_apart.is_none() {
                        lines.append(&mut held_up);
                        lines_own.append(&mut held_own);
                    }
                    let mut loops = Vec::new();
                    let mut islands = Vec::new();
                    let mut profiled = LayerProfiles::default();
                    let profile = profiles.get(entry);
                    for (island, range) in layer.islands.iter().enumerate() {
                        if share.islands[island] != copy {
                            continue;
                        }
                        let from = loops.len();
                        loops.extend(layer.loops[range.clone()].iter().cloned());
                        islands.push(from..loops.len());
                        if let Some(profile) = profile {
                            for at in range.clone() {
                                profiled
                                    .loops
                                    .push(profile.loops.get(at).cloned().flatten());
                            }
                        }
                    }
                    let mut paths = Vec::new();
                    for (at, (path, owner)) in layer.paths.iter().zip(&share.paths).enumerate() {
                        if *owner != copy {
                            continue;
                        }
                        paths.push(path.clone());
                        if let Some(profile) = profile {
                            profiled
                                .paths
                                .push(profile.paths.get(at).cloned().flatten());
                        }
                    }
                    let lays = !loops.is_empty() || !paths.is_empty() || !held_up.is_empty();
                    if lays || !stays.is_empty() {
                        on_layer.push(Kept {
                            entry,
                            tower: None,
                            around: stays,
                            support: held_up,
                            support_own: held_own,
                            support_of: Vec::new(),
                            loops,
                            islands,
                            paths,
                            profiles: profiled,
                        });
                    }
                }
                let planned = planned(layer_of[range.start]);
                for filament in planned.iter().flatten() {
                    let of = |entry: &usize| base[*entry].filament == *filament;
                    if !on_layer.iter().any(|kept| of(&kept.entry))
                        && let Some(entry) = range.clone().find(of)
                    {
                        on_layer.push(Kept {
                            entry,
                            ..Kept::default()
                        });
                    }
                }
                if on_layer.is_empty() {
                    let bare = around.is_empty() && skirts.is_empty();
                    if bare && lines.is_empty() && any.is_empty() {
                        continue;
                    }
                    // Only support or a brim: with the tool in use where
                    // it prints on the layer, else whichever began it.
                    let entry = range
                        .clone()
                        .find(|entry| Some(base[*entry].filament) == tool)
                        .unwrap_or(range.start);
                    on_layer.push(Kept {
                        entry,
                        ..Kept::default()
                    });
                }
                let tools: Vec<usize> = (on_layer.iter())
                    .map(|own| base[own.entry].filament)
                    .collect();
                // `tools` in `order`, if those are the same filaments.
                let ordered = |order: &[usize]| -> Option<Vec<usize>> {
                    let mut turns: Vec<(usize, usize)> = (tools.iter().enumerate())
                        .map(|(turn, own)| {
                            Some((order.iter().position(|filament| filament == own)?, turn))
                        })
                        .collect::<Option<_>>()?;
                    turns.sort_unstable();
                    (order.iter().all(|filament| tools.contains(filament)))
                        .then(|| turns.into_iter().map(|(_, turn)| turn).collect())
                };
                let turns = match planned {
                    None if !levels.is_empty() => {
                        let asked = rising.get(&range.start);
                        let mut turns: Vec<usize> = (0..on_layer.len()).collect();
                        turns.sort_by_key(|turn| {
                            let entry = on_layer[*turn].entry;
                            let at = (level(entry), base[entry].filament);
                            let among = asked.and_then(|own| own.iter().position(|own| *own == at));
                            (std::cmp::Reverse(at.0), among, *turn)
                        });
                        turns
                    }
                    None => (turned.get(run))
                        .and_then(|own| on(own, layer_of[range.start]))
                        .and_then(|order| ordered(&order))
                        .unwrap_or_else(|| in_turn(&tools, own_layer, tool, fixed)),
                    Some(order) => ordered(&order).ok_or_else(|| {
                        format!(
                            "prime_tower_per_object: the prime tower of {} was not laid \
                             for the filaments of its layer {}; no G-code was written",
                            copies[copy].name,
                            own_layer + 1
                        )
                    })?,
                };
                let mut unordered: Vec<Option<Kept>> = on_layer.into_iter().map(Some).collect();
                let mut on_layer: Vec<Kept> = (turns.iter())
                    .filter_map(|turn| unordered[*turn].take())
                    .collect();
                own_layer += 1;
                if let Some(at) = own_tower {
                    let mut before = None;
                    for kept in &mut on_layer {
                        let filament = base[kept.entry].filament;
                        if before.replace(filament) != Some(filament) {
                            kept.tower = towers[at]
                                .turn(layer_of[range.start], filament)
                                .map(|entry| (at, entry));
                        }
                    }
                }
                // What is laid by no filament's turn of its own is as high as the
                // layer, and goes with the first turn that is.
                let has_any = !around.is_empty() || !lines.is_empty() || !any.is_empty();
                let mut top = on_layer.iter().position(|kept| level(kept.entry) == 0);
                if top.is_none()
                    && has_any
                    && let Some(entry) = range.clone().find(|entry| level(*entry) == 0)
                {
                    top = Some(on_layer.len());
                    on_layer.push(Kept {
                        entry,
                        ..Kept::default()
                    });
                }
                let top = top.unwrap_or(0);
                on_layer[top].around.splice(0..0, around);
                match supports_apart {
                    None => {
                        on_layer[top].support = lines;
                        on_layer[top].support_own = lines_own;
                    }
                    Some(suits) => {
                        for (entry, at) in any {
                            let turn = (on_layer.iter())
                                .position(|kept| {
                                    level(kept.entry) == 0
                                        && suits(entry, at, base[kept.entry].filament) == Some(true)
                                })
                                .unwrap_or(top);
                            let layer = &base[entry];
                            on_layer[turn].support.push(layer.support[at].clone());
                            (on_layer[turn].support_own)
                                .push(layer.support_own.get(at).copied().flatten());
                        }
                    }
                }
                for (entry, cut) in skirts {
                    let turn = on_layer.iter().position(|kept| kept.entry == entry);
                    let own = &mut on_layer[turn.unwrap_or(top)];
                    own.support_own
                        .splice(0..0, std::iter::repeat_n(None, cut.len()));
                    own.support.splice(0..0, cut);
                }
                for own in &mut on_layer {
                    own.support_of = vec![Some(copy); own.support.len()];
                }
                let has_support = (on_layer.iter().flat_map(|kept| &kept.support))
                    .any(|line| line.role != Role::Skirt);
                tool = on_layer.last().map(|k| base[k.entry].filament);
                support.extend(std::iter::repeat_n(has_support, on_layer.len()));
                kept.extend(on_layer);
            }
            runs.push(ObjectRun {
                copy,
                entries: start..kept.len(),
                tower: own_tower.map(|at| towers[at].stands()),
                nozzles: Vec::new(),
            });
        }
        Ok(Self {
            kept,
            runs,
            support,
        })
    }

    /// The plate's entry each of the copies' entries is taken from.
    pub(crate) fn from(&self) -> impl Iterator<Item = usize> + '_ {
        self.kept.iter().map(|kept| kept.entry)
    }

    /// The contoured lines of each of the copies' entries.
    pub(crate) fn profiles(&self) -> Vec<&LayerProfiles> {
        self.kept.iter().map(|kept| &kept.profiles).collect()
    }

    /// The copies' entries as the writer takes them, each like the
    /// plate's it is taken from but for its lines, and for what it lays on
    /// the copy's own of `towers`.
    pub(crate) fn plan<'a>(
        &'a self,
        base: &[Layer<'a>],
        towers: &'a [ObjectTower],
    ) -> Vec<Layer<'a>> {
        self.kept
            .iter()
            .map(|kept| {
                let own = Layer {
                    around: &kept.around,
                    support: &kept.support,
                    support_own: &kept.support_own,
                    support_of: &kept.support_of,
                    loops: &kept.loops,
                    islands: &kept.islands,
                    paths: &kept.paths,
                    ..base[kept.entry]
                };
                match kept.tower {
                    Some((tower, entry)) => towers[tower].onto(entry, own),
                    None => own,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use edge_config::Settings;

    use super::*;

    const ALIKE: Costs<'_> = Costs {
        number: &|filament| filament as u32,
        change: &|_, _| 1.0,
    };

    /// The filaments of a copy's layers go in the order that costs least from
    /// the one in hand, and not in turn from it on: from 2 to 0 is dear here.
    #[test]
    fn a_copy_takes_its_filaments_in_the_cheapest_order() {
        let all = || Turns {
            tools: vec![0, 1, 2],
            any: false,
            kept: false,
        };
        let none = Fixed::from_settings(
            &Settings::from_json("{}").unwrap(),
            3,
            crate::Names::default(),
        )
        .unwrap();
        let costs = Costs {
            change: &|old, new| if (old, new) == (2, 0) { 9.0 } else { 1.0 },
            ..ALIKE
        };
        let (one, other) = ([all(), all()], [all(), all()]);
        let turns = turns_of(&[&one, &other], &none, None, &|_, _| None, &costs);
        assert_eq!(turns[0], [(0, vec![0, 1, 2]), (1, vec![2, 1, 0])]);
        // The next copy begins with 0, the others from the lowest up.
        assert_eq!(turns[1], [(0, vec![0, 1, 2]), (1, vec![2, 1, 0])]);
    }

    /// Where the plate's first layer has nothing of the first copy, it starts
    /// with the filament that layer would have; else that one has no say.
    #[test]
    fn a_first_copy_that_begins_higher_up_starts_with_what_it_is_told() {
        let on = |tools: &[usize]| Turns {
            tools: tools.to_vec(),
            any: false,
            kept: false,
        };
        let none = Fixed::from_settings(
            &Settings::from_json("{}").unwrap(),
            3,
            crate::Names::default(),
        )
        .unwrap();
        let slab = [on(&[]), on(&[]), on(&[2, 0])];
        let turns = turns_of(&[&slab, &slab], &none, Some(0), &|_, _| None, &ALIKE);
        assert_eq!(turns, [[(2, vec![0, 2])], [(2, vec![2, 0])]]);
        let layer = [on(&[2, 0])];
        let turns = turns_of(&[&layer], &none, Some(0), &|_, _| None, &ALIKE);
        assert_eq!(turns, [[(0, vec![2, 0])]]);
    }

    /// A layer that keeps its order keeps it round the circle: each copy, and
    /// each layer, starts with the filament in hand.
    #[test]
    fn a_copy_keeps_an_order_that_is_kept() {
        let on = |tools: &[usize]| Turns {
            tools: tools.to_vec(),
            any: false,
            kept: true,
        };
        let none = Fixed::from_settings(
            &Settings::from_json("{}").unwrap(),
            3,
            crate::Names::default(),
        )
        .unwrap();
        let copy = [on(&[2, 0, 1]), on(&[0, 2, 1])];
        let turns = turns_of(&[&copy, &copy], &none, None, &|_, _| None, &ALIKE);
        assert_eq!(turns[0], [(0, vec![2, 0, 1]), (1, vec![1, 0, 2])]);
        assert_eq!(turns[1], [(0, vec![2, 0, 1]), (1, vec![1, 0, 2])]);
    }

    /// Two filaments in the first copy and both in the second: the second
    /// begins with the one the first copy ended with.
    #[test]
    fn a_copy_begins_with_the_filament_in_hand() {
        let on = |tools: &[usize]| Turns {
            tools: tools.to_vec(),
            any: false,
            kept: false,
        };
        let one = [on(&[0, 1]), on(&[0, 1]), on(&[])];
        let other = [on(&[0, 1]), on(&[1])];
        let none = Fixed::from_settings(
            &Settings::from_json("{}").unwrap(),
            2,
            crate::Names::default(),
        )
        .unwrap();
        let begins_with = |copies: &[&[Turns]], fixed: &Fixed| -> Vec<Option<usize>> {
            (turns_of(copies, fixed, None, &|_, _| None, &ALIKE).iter())
                .map(|turns| turns.first()?.1.first().copied())
                .collect()
        };
        // 0 1, 1 0, and then 0 1.
        assert_eq!(begins_with(&[&one, &other], &none), [Some(0), Some(0)]);
        // 0 1, and then 1 0.
        assert_eq!(begins_with(&[&one[..1], &other], &none), [Some(0), Some(1)]);
        // On a raft that any filament lays the one in hand goes on.
        let raft = Turns {
            tools: vec![0, 1],
            any: true,
            kept: false,
        };
        let raised = [raft, on(&[1])];
        assert_eq!(
            begins_with(&[&one[..1], &raised], &none),
            [Some(0), Some(1)]
        );
        assert_eq!(begins_with(&[&raised, &one], &none), [Some(0), Some(1)]);
    }
}
