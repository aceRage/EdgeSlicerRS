//! The plate's layers shared out copy by copy, for printing object by
//! object (`print_sequence` "by object"; GCode.cpp `_do_export`, the loop
//! over `print_object_instances_ordering`, and `process_layers` for one
//! instance): each copy's layers in turn, every entry holding only what
//! of the plate's layer is that copy's, as the writer shares a layer out
//! among the copies it labels (`edge_gcode::CopyShares`).
//!
//! On each of a copy's layers its filaments go in the plate's order, but
//! the one in use goes first, as the reference's tool order for one
//! object starts from the tool the last one ended with
//! (ToolOrdering.cpp `reorder_extruders`), or in the order set for that
//! layer of the copy ([`Fixed`]). The skirt goes with the first
//! copy, which the reference prints it with (GCode.cpp
//! `m_skirt_group_done`). A copy's support and brim go with its first
//! filament on the layer, whichever filament began the plate's layer; a
//! brim in a filament chosen for it (`brim_filament_id`) with that
//! filament's turn (GCode.cpp `generate_object_brim`). On nozzles of two
//! sizes skirt and brim go with the filament they were cut for
//! ([`begins_with`]; `crate::skirt_nozzles`).

use std::ops::Range;

use edge_contour::LayerProfiles;
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Role};
use edge_gcode::{CopyShares, Layer, ObjectLabel, ObjectRun};
use edge_geom::Point2;

use crate::order::Fixed;

/// One entry of a copy's layer: what of a plate entry is the copy's.
struct Kept {
    /// The plate's entry it is taken from.
    entry: usize,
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

/// What prints on one layer of a copy: filaments, from 0, in the plate's
/// order; one of them, with `any`, where there is only support that any
/// of them may lay.
#[derive(Clone, Debug, Default)]
pub(crate) struct Turns {
    pub(crate) tools: Vec<usize>,
    pub(crate) any: bool,
}

/// The filament each of `copies`, in the order they are printed, begins
/// with, as [`Split::new`] will have it; none on a layer a copy has not.
pub(crate) fn begins_with(copies: &[&[Turns]], fixed: &Fixed) -> Vec<Option<usize>> {
    let mut held = None;
    (copies.iter())
        .map(|layers| {
            let mut first = None;
            let own = layers.iter().filter(|layer| !layer.tools.is_empty());
            for (at, Turns { tools, any }) in own.enumerate() {
                if *any {
                    if !held.is_some_and(|held| tools.contains(&held)) {
                        held = tools.first().copied();
                    }
                    first = first.or(held);
                    continue;
                }
                let turns = in_turn(tools, at, held, fixed);
                first = first.or(turns.first().map(|turn| tools[*turn]));
                held = turns.last().map(|turn| tools[*turn]);
            }
            first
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
    /// lay, and `skirt_chosen` whether a skirt is. `fixed` has the orders set for layers, counted for each copy from
    /// its own first.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        base: &[Layer<'_>],
        layer_of: &[usize],
        order: &[usize],
        copies: &[ObjectLabel],
        profiles: &[&LayerProfiles],
        supports_apart: Option<Suits<'_>>,
        brim_chosen: &dyn Fn(usize) -> bool,
        skirt_chosen: bool,
        fixed: &Fixed,
    ) -> Self {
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
        let mut kept: Vec<Kept> = Vec::new();
        let mut runs = Vec::with_capacity(order.len());
        let mut support = Vec::new();
        let mut tool: Option<usize> = None;
        for (run, &copy) in order.iter().enumerate() {
            let start = kept.len();
            let mut own_layer = 0;
            for range in &layers {
                let mut on_layer: Vec<Kept> = Vec::new();
                let mut around = Vec::new();
                let mut lines = Vec::new();
                let mut lines_own = Vec::new();
                // The support lines any filament will do for.
                let mut any: Vec<(usize, usize)> = Vec::new();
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
                    for (at, line) in layer.support.iter().enumerate() {
                        if share.support[at] == copy {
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
                if on_layer.is_empty() {
                    if around.is_empty() && lines.is_empty() && any.is_empty() {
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
                        around: Vec::new(),
                        support: Vec::new(),
                        support_own: Vec::new(),
                        support_of: Vec::new(),
                        loops: Vec::new(),
                        islands: Vec::new(),
                        paths: Vec::new(),
                        profiles: LayerProfiles::default(),
                    });
                }
                let tools: Vec<usize> = (on_layer.iter())
                    .map(|own| base[own.entry].filament)
                    .collect();
                let turns = in_turn(&tools, own_layer, tool, fixed);
                let mut unordered: Vec<Option<Kept>> = on_layer.into_iter().map(Some).collect();
                let mut on_layer: Vec<Kept> = (turns.iter())
                    .filter_map(|turn| unordered[*turn].take())
                    .collect();
                own_layer += 1;
                on_layer[0].around.splice(0..0, around);
                match supports_apart {
                    None => {
                        on_layer[0].support = lines;
                        on_layer[0].support_own = lines_own;
                    }
                    Some(suits) => {
                        for (entry, at) in any {
                            let turn = (on_layer.iter())
                                .position(|kept| {
                                    suits(entry, at, base[kept.entry].filament) == Some(true)
                                })
                                .unwrap_or(0);
                            let layer = &base[entry];
                            on_layer[turn].support.push(layer.support[at].clone());
                            (on_layer[turn].support_own)
                                .push(layer.support_own.get(at).copied().flatten());
                        }
                    }
                }
                for own in &mut on_layer {
                    own.support_of = vec![Some(copy); own.support.len()];
                }
                let has_support = on_layer.iter().any(|kept| !kept.support.is_empty());
                tool = on_layer.last().map(|k| base[k.entry].filament);
                support.extend(std::iter::repeat_n(has_support, on_layer.len()));
                kept.extend(on_layer);
            }
            runs.push(ObjectRun {
                copy,
                entries: start..kept.len(),
            });
        }
        Self {
            kept,
            runs,
            support,
        }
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
    /// plate's it is taken from but for its lines.
    pub(crate) fn plan<'a>(&'a self, base: &[Layer<'a>]) -> Vec<Layer<'a>> {
        self.kept
            .iter()
            .map(|kept| Layer {
                around: &kept.around,
                support: &kept.support,
                support_own: &kept.support_own,
                support_of: &kept.support_of,
                loops: &kept.loops,
                islands: &kept.islands,
                paths: &kept.paths,
                ..base[kept.entry]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use edge_config::Settings;

    use super::*;

    /// Two filaments in the first copy and both in the second: the second
    /// begins with the one the first copy ended with.
    #[test]
    fn a_copy_begins_with_the_filament_in_hand() {
        let on = |tools: &[usize]| Turns {
            tools: tools.to_vec(),
            any: false,
        };
        let one = [on(&[0, 1]), on(&[0, 1]), on(&[])];
        let other = [on(&[0, 1]), on(&[1])];
        let none = Fixed::from_settings(&Settings::from_json("{}").unwrap(), 2).unwrap();
        // 0 1, 1 0, and then 0 1.
        assert_eq!(begins_with(&[&one, &other], &none), [Some(0), Some(0)]);
        // 0 1, and then 1 0.
        assert_eq!(begins_with(&[&one[..1], &other], &none), [Some(0), Some(1)]);
        // On a raft that any filament lays the one in hand goes on.
        let raft = Turns {
            tools: vec![0, 1],
            any: true,
        };
        let raised = [raft, on(&[1])];
        assert_eq!(
            begins_with(&[&one[..1], &raised], &none),
            [Some(0), Some(1)]
        );
        assert_eq!(begins_with(&[&raised, &one], &none), [Some(0), Some(1)]);
    }
}
