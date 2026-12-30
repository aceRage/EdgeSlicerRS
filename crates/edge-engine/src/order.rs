//! The order tools are taken in on each layer, as the reference has it
//! (ToolOrdering.cpp).
//!
//! On the first layer, the tool whose smallest piece is largest goes
//! first, so that the pieces most likely to come loose are laid last, on a
//! bed the others have already been across; a plate may set its own order
//! instead (`first_layer_print_sequence`). On every later layer the tool
//! in hand goes first and the rest follow in the order that wastes least
//! on the prime tower, but where the order is set ([`Fixed`]). On a
//! printer with a nozzle for each filament every change costs the same, so
//! every order ties, and which one comes out is a matter of how the
//! reference's solver breaks ties. That is ported as it stands, with the
//! order it is handed the tools in, because the tower is one layer taller
//! or shorter by it.

use std::collections::{BTreeSet, HashMap};

use edge_clip::{ClipError, Join, offset};
use edge_config::{ConfigError, Settings};
use edge_geom::{ExPolygon, scaled};
use edge_group::LayerSequence;

/// The first layer's order: `pieces` gives, for each tool on it in
/// ascending order, the area of its smallest piece. Largest first; of two
/// the same, the lower number first (`generate_first_layer_tool_order`).
/// The areas are compared exactly, as the reference compares them: the
/// pieces are cut as the reference cuts them, in their object's frame
/// with its single-precision corners (`edge_mesh::slicing`), so copies of
/// one object tie to the unit, and parts that are the same in the file
/// but stand at different places in their object come out as the
/// reference has them (on m2b_three the block at the right end is larger
/// by 0.00016 mm² than the one at the left, both there and here).
/// `sequence` is the plate's own order, as filament numbers from 1, and
/// `number` gives a tool's filament number; it is followed when it names
/// every tool on the layer (`apply_first_layer_order`).
pub(crate) fn first_layer(
    pieces: &[(usize, f64)],
    sequence: &[u32],
    number: impl Fn(usize) -> u32,
) -> Vec<usize> {
    let mut order: Vec<usize> = Vec::with_capacity(pieces.len());
    for (tool, area) in pieces {
        let smaller = |other: &usize| {
            pieces
                .iter()
                .find(|(tool, _)| tool == other)
                .is_some_and(|(_, theirs)| theirs < area)
        };
        let at = order.iter().position(smaller).unwrap_or(order.len());
        order.insert(at, *tool);
    }
    let place = |tool: &usize| sequence.iter().position(|named| *named == number(*tool));
    if sequence.len() >= order.len() && order.iter().all(|tool| place(tool).is_some()) {
        order.sort_by_key(place);
    }
    order
}

/// The area of the smallest of a tool's `pieces` on the first layer, in mm²;
/// infinite without any. Not counted is what is too slight for a line
/// `line` wide (`generate_first_layer_tool_order`), and, where paint too
/// narrow to be laid was given to what is beside it (`shared_anew`,
/// `edge_paint::refit`), scraps with no room for a wall round them: the
/// reference does not have them, and there is next to nothing to come loose.
pub(crate) fn smallest_piece<'a>(
    pieces: impl Iterator<Item = &'a ExPolygon>,
    line: f64,
    shared_anew: bool,
) -> Result<f64, ClipError> {
    let mut smallest = f64::INFINITY;
    for piece in pieces {
        let area = piece.contour.signed_area_mm2().abs();
        if shared_anew && area < (2.0 * line).powi(2) {
            continue;
        }
        let shrunk = offset(
            std::slice::from_ref(piece),
            -scaled(0.2 * line),
            Join::MITER,
        )?;
        if !shrunk.is_empty() {
            smallest = smallest.min(area);
        }
    }
    Ok(smallest)
}

/// The shortest way through all of `tools` starting from `start`, when
/// going from tool `a` to tool `b` costs `cost(a, b)`: the reference's
/// `solve_extruder_order`, kept step for step so that ties fall as its
/// do (`edge_group::solve_order`, which the filament grouping shares).
/// `start` need not be among the tools; it is then where the way begins
/// and is left out of the answer.
pub(crate) fn solve(
    cost: impl Fn(usize, usize) -> f32,
    tools: &[usize],
    start: Option<usize>,
) -> Vec<usize> {
    edge_group::solve_order(cost, tools, start).0
}

/// The lists the solver is handed for the layers above the first: the
/// reference first brings to the front of each layer's list the tool the
/// list before it ended with (`reorder_extruders`), but for a layer that
/// keeps its order (`kept`, by its place, the first layer being 0).
pub(crate) fn handed(
    first: &[usize],
    later: &[Vec<usize>],
    kept: &BTreeSet<usize>,
) -> Vec<Vec<usize>> {
    let mut handed: Vec<Vec<usize>> = Vec::with_capacity(later.len());
    let mut ended = first.last().copied();
    for (index, tools) in later.iter().enumerate() {
        let mut list = tools.clone();
        if !kept.contains(&(index + 1))
            && let Some(at) = ended.and_then(|ended| list.iter().position(|tool| *tool == ended))
            && at > 0
        {
            list[..=at].rotate_right(1);
        }
        ended = list.last().copied().or(ended);
        handed.push(list);
    }
    handed
}

/// Every layer's order. `first` is the first layer's, already settled;
/// `later[i]` is the tools on layer `i + 1` in ascending order, empty for
/// a layer with nothing on it, which keeps the tool in hand. `fixed` gives
/// the order of a layer (from 0) whose order is set ([`Fixed::order`]).
/// The layers `kept` keep theirs as listed, before anything set
/// ([`outermost_first`]), but for what [`from_hand`] turns.
///
/// Of several orders that cost the same on a layer the reference takes the one
/// its solver meets first, whatever comes above; here that is taken unless the
/// layers above cost more from the tool it ends with than from another's
/// ([`Ahead`]). No layer costs more by it. On a plate of the U1 with a mix
/// beside two parts in a third filament one such tie, low down and met again
/// from there on, was 414 changes for 331.
pub(crate) fn layers(
    first: Vec<usize>,
    later: &[Vec<usize>],
    kept: &BTreeSet<usize>,
    fixed: impl Fn(usize, &[usize]) -> Option<Vec<usize>>,
    cost: impl Fn(usize, usize) -> f32,
) -> Vec<Vec<usize>> {
    let handed = handed(&first, later, kept);
    let set = |layer: usize, tools: &[usize]| match kept.contains(&layer) {
        true => Some(tools.to_vec()),
        false => fixed(layer, tools),
    };
    let first = set(0, &first).unwrap_or(first);
    let ahead = Ahead::new(&first, later, kept, set, &cost);
    // Then the solver, layer by layer from the tool in hand; a set of
    // tools met again from the same tool gets the answer it got before
    // (`reorder_extruders_for_minimum_flush_volume`).
    let mut known: HashMap<(Vec<usize>, Option<usize>), Vec<usize>> = HashMap::new();
    let mut in_hand = first.last().copied();
    let mut orders = Vec::with_capacity(later.len() + 1);
    orders.push(first);
    for (index, (tools, list)) in later.iter().zip(handed).enumerate() {
        if tools.is_empty() {
            orders.push(Vec::new());
            continue;
        }
        if let Some(order) = set(index + 1, tools) {
            in_hand = order.last().copied().or(in_hand);
            orders.push(order);
            continue;
        }
        let order = known
            .entry((tools.clone(), in_hand))
            .or_insert_with(|| solve(&cost, &list, in_hand))
            .clone();
        let order = match (&ahead, in_hand) {
            (Some(ahead), Some(held)) => ahead.choose(index, tools, held, order, &cost),
            _ => order,
        };
        in_hand = order.last().copied().or(in_hand);
        orders.push(order);
    }
    let set =
        |layer: usize| (layer.checked_sub(1)).is_none_or(|at| fixed(layer, &later[at]).is_some());
    from_hand(&mut orders, kept, set);
    orders
}

/// The most tools on a layer for which the layers above are looked at: the
/// work doubles with each.
const MOST_AHEAD: usize = 10;

/// What the layers above cost from each tool, each going through its tools as
/// cheaply as it can by itself.
struct Ahead {
    /// By layer above the first and tool in hand as it begins, with one entry
    /// more for the end.
    rest: Vec<Vec<f64>>,
}

impl Ahead {
    /// None where a layer keeps its order, as that is turned to the tool in
    /// hand afterwards ([`from_hand`]), or has more than [`MOST_AHEAD`].
    fn new(
        first: &[usize],
        later: &[Vec<usize>],
        kept: &BTreeSet<usize>,
        set: impl Fn(usize, &[usize]) -> Option<Vec<usize>>,
        cost: impl Fn(usize, usize) -> f32,
    ) -> Option<Self> {
        if !kept.is_empty() || later.iter().any(|tools| tools.len() > MOST_AHEAD) {
            return None;
        }
        let used: BTreeSet<usize> = first
            .iter()
            .chain(later.iter().flatten())
            .copied()
            .collect();
        let mut rest = vec![vec![0.0; used.last()? + 1]; later.len() + 1];
        // For each set of tools and the one in hand, the cost and the ends.
        let mut known: HashMap<_, (f64, Vec<usize>)> = HashMap::new();
        for (index, tools) in later.iter().enumerate().rev() {
            let order = set(index + 1, tools);
            let (below, above) = rest.split_at_mut(index + 1);
            let (own, above) = (&mut below[index], &above[0]);
            for &held in &used {
                own[held] = if tools.is_empty() {
                    above[held]
                } else if let Some(order) = &order {
                    let (last, spent) = order.iter().fold((held, 0.0), |(at, spent), next| {
                        let more = if at == *next { 0.0 } else { cost(at, *next) };
                        (*next, spent + f64::from(more))
                    });
                    spent + above[last]
                } else {
                    let (spent, ends) = known.entry((tools, held)).or_insert_with(|| {
                        let (orders, spent) = edge_group::cheapest_ends(&cost, tools, held);
                        let ends = orders.iter().filter_map(|order| order.last().copied());
                        (f64::from(spent), ends.collect())
                    });
                    *spent + (ends.iter().map(|end| above[*end])).fold(f64::INFINITY, f64::min)
                };
            }
        }
        Some(Self { rest })
    }

    /// `order` of layer `index` above the first, begun with `held`, or another
    /// as cheap from which the layers above cost less.
    fn choose(
        &self,
        index: usize,
        tools: &[usize],
        held: usize,
        order: Vec<usize>,
        cost: impl Fn(usize, usize) -> f32,
    ) -> Vec<usize> {
        let above = &self.rest[index + 1];
        let from = |order: &[usize]| order.last().map_or(f64::INFINITY, |end| above[*end]);
        let (own, least) = (
            from(&order),
            above.iter().copied().fold(f64::INFINITY, f64::min),
        );
        if own <= least {
            return order;
        }
        let (others, _) = edge_group::cheapest_ends(cost, tools, held);
        let best = others.into_iter().reduce(|best, other| {
            if from(&other) < from(&best) {
                other
            } else {
                best
            }
        });
        // By more than rounding.
        best.filter(|best| from(best) < own - 1e-3).unwrap_or(order)
    }
}

/// Turns each layer round to start with the tool in hand where it has it, as
/// the reference prints it and plans its tower (ToolOrdering.cpp
/// `LayerTools::nominal_extruder_order`), its order round the circle staying
/// what it was; not a layer whose order is `set`. Only from the first layer
/// that keeps its order (`kept`) on: the solver begins with the tool in hand
/// itself, but takes a kept layer to end with the last one listed.
pub(crate) fn from_hand(
    orders: &mut [Vec<usize>],
    kept: &BTreeSet<usize>,
    set: impl Fn(usize) -> bool,
) {
    let Some(from) = kept.first().copied() else {
        return;
    };
    let mut in_hand: Option<usize> = None;
    for (layer, order) in orders.iter_mut().enumerate() {
        if layer >= from
            && (kept.contains(&layer) || !set(layer))
            && let Some(at) = in_hand.and_then(|held| order.iter().position(|tool| *tool == held))
        {
            order.rotate_left(at);
        }
        in_hand = order.last().copied().or(in_hand);
    }
}

/// Puts what `list` has of the filaments `met`, where a layer keeps their
/// order ([`outermost_first`]), first and as they were met; what is laid
/// besides, a brim in a filament of its own, comes after. Says whether it
/// does keep it.
pub(crate) fn keep(list: &mut Vec<usize>, met: Option<Vec<usize>>) -> bool {
    let Some(mut met) = met else {
        return false;
    };
    met.retain(|tool| list.contains(tool));
    list.retain(|tool| !met.contains(tool));
    list.splice(0..0, met);
    true
}

/// Something laid on a layer, as [`outermost_first`] reads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Piece {
    pub(crate) tool: usize,
    pub(crate) object: usize,
    pub(crate) laid: Laid,
}

/// What a [`Piece`] is, in the order the reference goes through an object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Laid {
    /// A support in a filament chosen for it, its dense layers second.
    Support { dense: bool },
    /// A region's, by the region's place.
    Region(usize, Part),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Part {
    /// A wall with turns of its own, by how many are outside it.
    OwnTurns(usize),
    Wall,
    /// An outer wall in another filament.
    OuterWall,
    Solid,
    Sparse,
    Top,
    Bottom,
    Ironing,
}

/// The order of a layer's tools where a mix with a pattern for each wall
/// ("12,21") names two of them or more: as they are met, object by object,
/// its supports, then region by region the walls from the outermost in and the
/// fills, so that such a region's outermost wall goes first (ToolOrdering.cpp
/// `collect_extruders`, `preserve_extruder_order`). The reference lists every
/// filament the pattern has on the layer, also for a part too thin for that
/// many walls, and changes to one that prints nothing; here only what is laid
/// is listed.
pub(crate) fn outermost_first(mut pieces: Vec<Piece>) -> Vec<usize> {
    pieces.sort_by_key(|piece| (piece.object, piece.laid));
    let mut order: Vec<usize> = Vec::new();
    for piece in &pieces {
        if !order.contains(&piece.tool) {
            order.push(piece.tool);
        }
    }
    order
}

/// Every layer's order on a printer of two extruders whose filaments the
/// grouping has placed (the H2D, H2C, X2D), as filaments from 0, by the
/// routine Bambu Studio orders such a printer with (the reference's
/// `ToolOrdering::order_layers_by_nozzle` since aceRage/EdgeSlicer#1169):
///
/// - an extruder with a nozzle rack (`rack`: `extruder_max_nozzle_count`
///   above one on some extruder, the H2C): nozzle by nozzle,
///   `reorder_filaments_for_multi_nozzle_extruder` (pinned
///   GCode/ToolOrderUtils.cpp l.1553-1710, `edge_group::reorder_for_nozzles`,
///   the routine the grouping scores its maps with): each nozzle's
///   filaments from the filament that nozzle last held, by its extruder's
///   matrix, without looking ahead; one extruder's nozzles after the
///   other's, the nozzle used last first;
/// - otherwise (the H2D, X2D): extruder by extruder,
///   `reorder_filaments_for_minimum_flush_volume` (l.1127-1306,
///   `edge_group::reorder_for_extruders`): each extruder's filaments from
///   the filament it last printed, looking one layer ahead where the
///   extruder prints five filaments or fewer on this layer and the next.
///
/// Either way the extruder printed last goes first on the next layer. On
/// the H2D and X2D the grouping still scores its maps by the per-nozzle
/// routine (FilamentGroup.cpp l.157), so the map is chosen by one routine
/// and printed by the other: on purpose, as Bambu Studio does.
/// `flush` is each extruder's matrix, multiplier applied, as the grouping
/// reads it. `lists` is each layer's filaments as the solver is handed
/// them (the first layer in its settled order, the others as `handed`
/// turns them; ties fall by it); the first layer keeps its order, a layer
/// `asked` gives one for has that (as filament numbers from 1), and the
/// routines go on from them. Nothing is loaded before it, as the reference
/// has it (an empty `NozzleStatusRecorder` / `nozzle_status`).
///
/// As there, none (the chain orders
/// the plate) where a filament is numbered 32 or more (the routines key
/// their caches on a bit per filament), has no nozzle or lies outside its
/// extruder's matrix, where there are not two matrices, or where a layer
/// does not come back as the same filaments.
pub(crate) fn by_nozzle(
    grouping: &edge_group::GroupResult,
    flush: &[edge_group::FlushMatrix],
    lists: &[Vec<u32>],
    rack: bool,
    asked: impl Fn(usize) -> Option<Vec<i64>>,
) -> Option<Vec<Vec<u32>>> {
    if flush.len() != 2 || lists.is_empty() {
        return None;
    }
    let used: Vec<u32> = (lists.iter().flatten().copied())
        .collect::<std::collections::BTreeSet<u32>>()
        .into_iter()
        .collect();
    for filament in &used {
        let nozzle = grouping.nozzle_for(i64::from(*filament))?;
        let matrix = usize::try_from(nozzle.extruder_id)
            .ok()
            .and_then(|extruder| flush.get(extruder))?;
        if *filament >= 32 || *filament as usize >= matrix.len() {
            return None;
        }
    }
    // The first layer is fixed: its order is the bed's (`first_layer`)
    // or the plate's own, and the reference hands the routine the same
    // (`order_layers_by_nozzle`'s `fixed`), as it does the plate's orders
    // for its other layers. Cyclic tool changes fix every layer, so the
    // caller does not come here with them.
    let first: Vec<i64> = lists[0].iter().map(|f| i64::from(*f) + 1).collect();
    let fixed = |layer: usize| {
        asked(layer).or_else(|| (layer == 0 && !first.is_empty()).then(|| first.clone()))
    };
    let (_, sequences) = if rack {
        edge_group::reorder_for_nozzles(&used, grouping, lists, flush, &fixed)
    } else {
        let extruders: Vec<i32> = (used.iter())
            .map(|f| {
                grouping
                    .nozzle_for(i64::from(*f))
                    .map_or(-1, |n| n.extruder_id)
            })
            .collect();
        edge_group::reorder_for_extruders(&used, &extruders, lists, flush, &fixed)
    };
    if sequences.len() != lists.len() {
        return None;
    }
    for (got, asked) in sequences.iter().zip(lists) {
        let (mut got, mut asked) = (got.clone(), asked.clone());
        got.sort_unstable();
        asked.sort_unstable();
        if got != asked {
            return None;
        }
    }
    Some(sequences)
}

/// The orders a plate sets for its layers, which are not worked out
/// (ToolOrdering.cpp `make_cyclic_custom_seq`).
pub(crate) struct Fixed<'a> {
    /// What the filaments are called: those an order does not name go by
    /// the project's numbers, whatever tools they are on.
    names: crate::Names<'a>,
    /// For ranges of layers (`other_layers_print_sequence`).
    ranges: Vec<LayerSequence>,
    /// Cyclic tool changes: the order, and whether the first layer has it
    /// too (`toolchange_cyclic_first_layer`).
    cyclic: Option<(Vec<u32>, bool)>,
}

impl<'a> Fixed<'a> {
    /// Those of a project of `filaments` filaments, called `names`.
    pub(crate) fn from_settings(
        settings: &Settings,
        filaments: usize,
        names: crate::Names<'a>,
    ) -> Result<Self, ConfigError> {
        let values: Vec<i64> = (settings.floats("other_layers_print_sequence")?)
            .unwrap_or_default()
            .into_iter()
            .map(|number| number.unwrap_or(0.0) as i64)
            .collect();
        let ranges = edge_group::other_layers_sequences(
            settings
                .integer("other_layers_print_sequence_nums")?
                .unwrap_or(0),
            &values,
        );
        let cyclic = if settings.text("toolchange_ordering") == Some("cyclic") {
            let text = settings.text("toolchange_cyclic_order").unwrap_or("");
            Some((
                cyclic_sequence(text, &ranges, filaments),
                settings.flag("toolchange_cyclic_first_layer")? == Some(true),
            ))
        } else {
            None
        };
        Ok(Self {
            names,
            ranges,
            cyclic,
        })
    }

    /// The order set for the `tools` of layer `layer` (from 0), if one is:
    /// that of the last range that holds the layer, or else the cyclic one.
    /// A tool the order does not name goes after those it does, the lowest
    /// number first. The reference leaves such a tool out of the layer where a
    /// range does not name it, and lays what it prints there in another
    /// filament (`reorder_extruders_for_minimum_flush_volume`); that is not
    /// copied.
    pub(crate) fn order(
        &self,
        layer: usize,
        tools: &[usize],
        number: impl Fn(usize) -> u32,
    ) -> Option<Vec<usize>> {
        if tools.is_empty() {
            return None;
        }
        if let Some(sequence) = edge_group::custom_sequence(&self.ranges, layer) {
            let sequence: Vec<u32> = (sequence.iter())
                .filter_map(|number| u32::try_from(*number).ok())
                .collect();
            return Some(in_order(tools, &sequence, number, self.names));
        }
        match &self.cyclic {
            Some((sequence, first)) if layer > 0 || *first => {
                Some(in_order(tools, sequence, number, self.names))
            }
            _ => None,
        }
    }
}

/// The fixed order of cyclic tool changes (`toolchange_ordering`
/// "cyclic"), as filament numbers from 1: `toolchange_cyclic_order`'s
/// numbers ("3,2,1,4"), each kept once and only if it is one of the
/// project's `count` filaments; anything else in it is passed over
/// (ToolOrdering.cpp `parse_cyclic_order`). Where that leaves none, the
/// first range of the plate's own order for its other layers
/// (`other_layers_print_sequence`, read the same way) that names one
/// (`cyclic_order_from_customized_sequence`); empty for none at all.
fn cyclic_sequence(text: &str, other_layers: &[LayerSequence], count: usize) -> Vec<u32> {
    let mut sequence: Vec<u32> = Vec::new();
    let keep = |number: i64, into: &mut Vec<u32>| {
        if let Ok(number) = u32::try_from(number)
            && number >= 1
            && number as usize <= count
            && !into.contains(&number)
        {
            into.push(number);
        }
    };
    for token in text.split(',') {
        // `std::stoi`: leading space skipped, trailing space allowed,
        // anything else after the number and the token is dropped.
        let token = token.trim_start().trim_end_matches([' ', '\t', '\r', '\n']);
        if let Ok(number) = token.parse::<i32>() {
            keep(i64::from(number), &mut sequence);
        }
    }
    if sequence.is_empty() {
        for (_, range) in other_layers {
            for &number in range {
                keep(number, &mut sequence);
            }
            if !sequence.is_empty() {
                break;
            }
        }
    }
    sequence
}

/// A layer's order where it is set: its `tools` (as the layer lists them,
/// ascending) in the order of `sequence`, those it does not name after
/// them, ascending by the project's own numbers, `names`; `number` gives a
/// tool's filament number (ToolOrdering.cpp `apply_cyclic_order`).
fn in_order(
    tools: &[usize],
    sequence: &[u32],
    number: impl Fn(usize) -> u32,
    names: crate::Names,
) -> Vec<usize> {
    let mut order = tools.to_vec();
    order.sort_by_key(|tool| names.of(number(*tool) as usize));
    order.sort_by_key(|tool| {
        sequence
            .iter()
            .position(|named| *named == number(*tool))
            .unwrap_or(sequence.len())
    });
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn same(_: usize, _: usize) -> f32 {
        45.0
    }

    /// No layer's order is set.
    fn unset(_: usize, _: &[usize]) -> Option<Vec<usize>> {
        None
    }

    fn grouping(map: Vec<i32>, used: Vec<u32>) -> edge_group::GroupResult {
        let nozzles = edge_group::nozzle_list(&[
            ("0.4".into(), edge_group::VolumeType::STANDARD, 0, 1),
            ("0.4".into(), edge_group::VolumeType::STANDARD, 1, 1),
        ]);
        edge_group::GroupResult::create(map, nozzles, used).unwrap()
    }

    /// The left nozzle's matrix of the C++ fix's case, on both nozzles.
    fn matrix() -> Vec<Vec<f32>> {
        vec![
            vec![0.0, 290.0, 650.0],
            vec![740.0, 0.0, 750.0],
            vec![650.0, 550.0, 0.0],
        ]
    }

    #[test]
    fn nozzle_by_nozzle_keeps_the_first_layer_and_turns_no_nozzle_back() {
        // 0 and 1 on the left, 2 on the right. The first layer starts on
        // the left and keeps its order; the next starts on the extruder the
        // first ended on and changes extruder once.
        let grouping = grouping(vec![0, 0, 1], vec![0, 1, 2]);
        let flush = vec![matrix(), matrix()];
        let lists = vec![vec![0, 1], vec![2, 0, 1], vec![0, 1, 2]];
        let orders = by_nozzle(&grouping, &flush, &lists, true, |_| None).unwrap();
        assert_eq!(orders[0], [0, 1]);
        assert_eq!(orders[1], [1, 0, 2]);
        // From 0 on the left and 2 on the right, ending on the right.
        assert_eq!(orders[2], [2, 0, 1]);
    }

    #[test]
    fn a_change_onto_the_other_nozzle_is_not_charged() {
        // 0 and 1 on the left, 2 on the right; the first layer leaves 1 on
        // the left and 2 on the right. The chain over the whole layer
        // charges 2 -> 0 and 2 -> 1 though the right nozzle keeps 2, and
        // takes 2, 0, 1 (10 + 500), which flushes 1 -> 0 -> 1 on the left:
        // 600. Nozzle by nozzle: 2, then 1, 0 on the left: 100.
        let matrix = vec![
            vec![0.0, 500.0, 300.0],
            vec![100.0, 0.0, 300.0],
            vec![10.0, 1000.0, 0.0],
        ];
        let grouping = grouping(vec![0, 0, 1], vec![0, 1, 2]);
        let lists = vec![vec![1, 2], vec![2, 0, 1]];
        let orders = by_nozzle(
            &grouping,
            &[matrix.clone(), matrix.clone()],
            &lists,
            false,
            |_| None,
        )
        .unwrap();
        assert_eq!(orders, [vec![1, 2], vec![2, 1, 0]]);
        let chain = layers(
            vec![1, 2],
            &[vec![0, 1, 2]],
            &BTreeSet::new(),
            unset,
            |a, b| matrix[a][b],
        );
        assert_eq!(chain[1], [2, 0, 1]);
    }

    #[test]
    fn the_h2d_looks_a_layer_ahead_and_the_rack_does_not() {
        // Every filament on the left. From 0 the layer 1, 2 flushes least
        // on its own (20 against 25), but 2, 1 leaves 1 in hand, from which
        // the next layer's 3 costs nothing.
        let matrix = vec![
            vec![0.0, 10.0, 15.0, 50.0],
            vec![50.0, 0.0, 10.0, 0.0],
            vec![50.0, 10.0, 0.0, 100.0],
            vec![50.0, 50.0, 50.0, 0.0],
        ];
        let grouping = grouping(vec![0; 4], vec![0, 1, 2, 3]);
        let flush = vec![matrix.clone(), matrix];
        let lists = vec![vec![0], vec![1, 2], vec![3]];
        let h2d = by_nozzle(&grouping, &flush, &lists, false, |_| None).unwrap();
        let rack = by_nozzle(&grouping, &flush, &lists, true, |_| None).unwrap();
        assert_eq!(h2d[1], [2, 1]);
        assert_eq!(rack[1], [1, 2]);
    }

    #[test]
    fn plates_the_routine_cannot_take_keep_the_chain() {
        let flush = vec![matrix(), matrix()];
        let lists = vec![vec![0, 1], vec![0, 1, 2]];
        // A filament with no nozzle.
        let unplaced = grouping(vec![0, 0], vec![0, 1]);
        assert!(by_nozzle(&unplaced, &flush, &lists, false, |_| None).is_none());
        // A filament outside its extruder's matrix.
        let placed = grouping(vec![0, 0, 1], vec![0, 1, 2]);
        let short = vec![matrix(), vec![vec![0.0; 2]; 2]];
        assert!(by_nozzle(&placed, &short, &lists, false, |_| None).is_none());
        // Not two matrices.
        assert!(by_nozzle(&placed, &flush[..1], &lists, true, |_| None).is_none());
        // A filament numbered 32 or more: the routine keys on a bit each.
        let mut map = vec![0; 33];
        map[32] = 1;
        let big = grouping(map, vec![0, 32]);
        let wide: Vec<Vec<f32>> = vec![vec![10.0; 33]; 33];
        let far = vec![vec![0], vec![32, 0]];
        assert!(by_nozzle(&big, &[wide.clone(), wide], &far, false, |_| None).is_none());
        assert!(by_nozzle(&placed, &flush, &[], true, |_| None).is_none());
    }

    #[test]
    fn a_scrap_of_paint_shared_out_anew_is_no_piece() {
        let block = |size: f64| ExPolygon {
            contour: edge_geom::Polygon {
                points: [(0.0, 0.0), (size, 0.0), (size, size), (0.0, size)]
                    .map(|(x, y)| edge_geom::Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        // 0.2 mm² beside 2.6 and 100, as on a painted hourglass.
        let pieces = [10.0, 0.45, 1.6].map(block);
        let smallest = |of: &[ExPolygon], anew| smallest_piece(of.iter(), 0.5, anew).unwrap();
        assert!((smallest(&pieces, false) - 0.2025).abs() < 1e-6);
        assert!((smallest(&pieces, true) - 2.56).abs() < 1e-6);
        // Too slight for a line either way; and with nothing left.
        assert!(smallest(&[block(0.19)], false).is_infinite());
        assert!(smallest(&pieces[1..2], true).is_infinite());
    }

    #[test]
    fn on_the_bed_the_tool_with_the_largest_smallest_piece_goes_first() {
        let own = |tool: usize| tool as u32 + 1;
        // Two blocks, the second the smaller: the first goes first.
        assert_eq!(first_layer(&[(0, 400.0), (1, 200.0)], &[], own), [0, 1]);
        // The first the smaller: the second goes first.
        assert_eq!(first_layer(&[(0, 200.0), (1, 400.0)], &[], own), [1, 0]);
        // Of two the same, the lower number; two that differ at all are
        // not the same.
        assert_eq!(
            first_layer(&[(0, 300.0), (1, 500.0), (2, 300.0), (3, 500.0)], &[], own),
            [1, 3, 0, 2]
        );
        assert_eq!(
            first_layer(&[(0, 615.833120), (1, 615.833186)], &[], own),
            [1, 0]
        );
        assert_eq!(first_layer(&[(0, 615.0), (1, 615.9)], &[], own), [1, 0]);
        // A plate's own order, in filament numbers, is followed when it
        // names every tool on the layer.
        let pieces = [(1, 600.0), (2, 190.0), (3, 620.0), (4, 610.0), (5, 615.0)];
        assert_eq!(
            first_layer(&pieces, &[1, 2, 6, 4, 5, 3, 7], own),
            [1, 5, 3, 4, 2]
        );
        // One that leaves a tool out, or is shorter than the layer, is not.
        assert_eq!(first_layer(&pieces, &[2, 6, 4, 5, 9], own), [3, 5, 4, 1, 2]);
        assert_eq!(first_layer(&pieces, &[0], own), [3, 5, 4, 1, 2]);
    }

    #[test]
    fn the_solver_breaks_ties_as_the_reference_s_does() {
        // With every change the same price, it starts from the tool in
        // hand, ends at the tool listed after it, and takes the rest from
        // the back of the list forward.
        assert_eq!(solve(same, &[1, 2, 3, 4, 5], Some(2)), [2, 5, 4, 3, 1]);
        assert_eq!(solve(same, &[1, 2, 3, 4, 5], Some(1)), [1, 5, 4, 3, 2]);
        assert_eq!(solve(same, &[5, 1, 2, 3, 4], Some(1)), [1, 4, 3, 2, 5]);
        assert_eq!(solve(same, &[4, 1, 2, 3, 5], Some(5)), [5, 4, 3, 2, 1]);
        // With no tool in hand it starts from the first listed.
        assert_eq!(solve(same, &[1, 2, 3], None), [1, 3, 2]);
        // A tool in hand that the layer does not use is where the way
        // starts, and is not in it.
        assert_eq!(solve(same, &[2], Some(5)), [2]);
        assert_eq!(solve(same, &[1, 2, 3], Some(7)), [3, 2, 1]);
        assert_eq!(solve(same, &[], Some(1)), Vec::<usize>::new());
        // Where prices differ the cheapest way wins: from 0, going to 2
        // first costs less than going to 1 first.
        let dear = |a: usize, b: usize| if (a, b) == (0, 1) { 100.0 } else { 10.0 };
        assert_eq!(solve(dear, &[0, 1, 2], Some(0)), [0, 2, 1]);
    }

    #[test]
    fn a_tie_falls_so_that_the_layers_above_change_least() {
        let none = BTreeSet::new();
        let changes = |orders: &[Vec<usize>]| {
            let all: Vec<usize> = orders.iter().flatten().copied().collect();
            all.windows(2).filter(|pair| pair[0] != pair[1]).count()
        };
        let same = |_: usize, _: usize| 100.0;
        let of = |later: &[Vec<usize>]| layers(vec![1], later, &none, |_, _| None, same);
        // Either way round costs the same: the solver's own way.
        let alone = of(&[vec![0, 2]]);
        assert_eq!(alone[1], solve(same, &[0, 2], Some(1)));
        // One more layer in either of the two begins with it in hand.
        for next in [0, 2] {
            assert_eq!(changes(&of(&[vec![0, 2], vec![next]])), 2);
        }
        // Also over layers that cost the same whichever is in hand: there and
        // back, and there again.
        for next in [0, 2] {
            for between in 1..6 {
                let mut later = vec![vec![0, 2]; between + 1];
                later.push(vec![next]);
                assert_eq!(changes(&of(&later)), between + 2);
            }
        }
        // A layer never costs more than its cheapest order for it: ending
        // with 0 is dearer by one, and stays undone.
        let dear = |from: usize, to: usize| match (from, to) {
            (2, 0) => 101.0,
            _ => 100.0,
        };
        let orders = layers(vec![1], &[vec![0, 2], vec![0]], &none, |_, _| None, dear);
        assert_eq!(orders, [vec![1], vec![0, 2], vec![0]]);
        // An order set for a layer above counts as it is set.
        let set = |layer: usize, _: &[usize]| (layer == 2).then(|| vec![2, 0]);
        let orders = layers(vec![1], &[vec![0, 2], vec![0, 2]], &none, set, same);
        assert_eq!(orders, [vec![1], vec![0, 2], vec![2, 0]]);
    }

    #[test]
    fn a_mix_with_turns_for_each_wall_has_its_outermost_first() {
        let of = |tool, object, laid| Piece { tool, object, laid };
        let own = |tool, depth| of(tool, 0, Laid::Region(0, Part::OwnTurns(depth)));
        let sparse = |tool| of(tool, 0, Laid::Region(0, Part::Sparse));
        // The walls from the outermost in, then the fill, however listed.
        let walls = [sparse(0), own(1, 1), own(2, 0)];
        assert_eq!(outermost_first(walls.to_vec()), [2, 1, 0]);
        // Object by object, a support in a filament of its own before both.
        let mut all = walls.to_vec();
        all.push(of(3, 1, Laid::Region(1, Part::Wall)));
        all.push(of(1, 0, Laid::Support { dense: true }));
        assert_eq!(outermost_first(all), [1, 2, 0, 3]);

        // Such a layer turns round to start with the tool in hand, whatever
        // that costs and whatever is set for it; so do the others above.
        let dear = |a: usize, b: usize| if (a, b) == (0, 1) { 100.0 } else { 10.0 };
        let later = [vec![2, 0, 1], vec![0, 1, 2], vec![1, 2, 0]];
        let kept = BTreeSet::from([1, 3]);
        let orders = layers(vec![0, 1], &later, &kept, unset, dear);
        assert_eq!(orders[1], [1, 2, 0]);
        assert_eq!(orders[3][0], *orders[2].last().unwrap());
        let turned: Vec<usize> = [1, 2, 0].iter().cycle().copied().take(5).collect();
        assert!(turned.windows(3).any(|own| own == orders[3]));
        let set = |layer: usize, _: &[usize]| (layer < 3).then(|| vec![0, 1, 2]);
        let orders = layers(vec![0, 1, 2], &later, &kept, set, same);
        assert_eq!(orders[1..3], [vec![2, 0, 1], vec![0, 1, 2]]);
    }

    #[test]
    fn cyclic_layers_keep_one_order() {
        // Numbers past the project's, repeated or not numbers at all are
        // passed over.
        assert_eq!(cyclic_sequence("7,3,x,2,9,3", &[], 7), [7, 3, 2]);
        assert_eq!(cyclic_sequence(" 2 , 1", &[], 2), [2, 1]);
        assert_eq!(cyclic_sequence("2x,0,-1,1.5", &[], 4), Vec::<u32>::new());
        // With none, the first range of the plate's own order that names
        // one.
        let other = edge_group::other_layers_sequences(2, &[2, 4, 9, 9, 5, 9, 3, 1]);
        assert_eq!(other, [((2, 4), vec![9, 9]), ((5, 9), vec![3, 1])]);
        assert_eq!(cyclic_sequence("", &other, 4), [3, 1]);
        assert_eq!(cyclic_sequence("2", &other, 4), [2]);
        // A count that does not divide them is no order.
        assert!(edge_group::other_layers_sequences(2, &[1, 2, 3, 4, 5]).is_empty());
        assert!(edge_group::other_layers_sequences(0, &[1, 2, 3]).is_empty());
        // The layer's tools in that order, the rest after, ascending.
        let own = |tool: usize| tool as u32 + 1;
        assert_eq!(
            in_order(&[1, 2, 3], &[7, 3, 2], own, crate::Names::default()),
            [2, 1, 3]
        );
        assert_eq!(
            in_order(&[0, 1, 2, 3], &[], own, crate::Names::default()),
            [0, 1, 2, 3]
        );
        assert_eq!(
            in_order(&[0, 3, 5], &[4], own, crate::Names::default()),
            [3, 0, 5]
        );
    }

    #[test]
    fn layers_come_out_as_in_the_reference_s_files() {
        // `mcbrim_test.3mf` plate 2: five tools up to layer 5, a sixth
        // from layer 6, one alone at the top. Tools are numbered as in
        // the G-code, from 0. All but one are as in the file.
        let five = vec![1, 2, 3, 4, 5];
        let six = vec![1, 2, 3, 4, 5, 6];
        let mut later = vec![five; 5];
        later.extend(vec![six; 5]);
        later.push(vec![2]);
        let orders = layers(vec![1, 5, 3, 4, 2], &later, &BTreeSet::new(), unset, same);
        let wanted: [&[usize]; 12] = [
            &[1, 5, 3, 4, 2],
            &[2, 5, 4, 3, 1],
            &[1, 4, 3, 2, 5],
            &[5, 4, 3, 2, 1],
            &[1, 4, 3, 2, 5],
            &[5, 4, 3, 2, 1],
            &[1, 6, 4, 3, 2, 5],
            &[5, 6, 4, 3, 2, 1],
            &[1, 6, 4, 3, 2, 5],
            &[5, 6, 4, 3, 2, 1],
            // With 2 last, for the layer over it: 5 is, in the file, one
            // change more.
            &[1, 6, 5, 4, 3, 2],
            &[2],
        ];
        assert_eq!(orders, wanted);
        // Plate 1 of the same project: three tools, then a fourth.
        let mut later = vec![vec![1, 2, 3]; 5];
        later.extend(vec![vec![1, 2, 3, 6]; 5]);
        let orders = layers(vec![1, 3, 2], &later, &BTreeSet::new(), unset, same);
        let wanted: [&[usize]; 11] = [
            &[1, 3, 2],
            &[2, 3, 1],
            &[1, 2, 3],
            &[3, 2, 1],
            &[1, 2, 3],
            &[3, 2, 1],
            &[1, 6, 2, 3],
            &[3, 6, 2, 1],
            &[1, 6, 2, 3],
            &[3, 6, 2, 1],
            &[1, 6, 2, 3],
        ];
        assert_eq!(orders, wanted);
        // A layer with nothing on it keeps the tool in hand, and the next
        // carries on from it.
        let orders = layers(
            vec![0, 1],
            &[vec![], vec![0, 1]],
            &BTreeSet::new(),
            unset,
            same,
        );
        assert_eq!(orders, [vec![0, 1], vec![], vec![1, 0]]);
    }

    #[test]
    fn two_nozzles_with_a_matrix_each_are_priced_at_the_new_filament_s() {
        // fx/m2c_four_pn_1212 (H2D, filaments 1 and 3 on the left nozzle,
        // 2 and 4 on the right, a 4 × 4 matrix to each): layers 1 to 5.
        let each: [f32; 32] = [
            0., 300., 120., 510., 90., 0., 260., 180., 450., 70., 0., 330., 200., 610., 140., 0.,
            0., 250., 410., 160., 330., 0., 95., 520., 60., 380., 0., 240., 470., 130., 210., 0.,
        ];
        let nozzle = [0, 1, 0, 1];
        let per_nozzle = |from: usize, to: usize| each[nozzle[to] * 16 + from * 4 + to];
        let later = vec![vec![0, 1, 2, 3]; 4];
        let wanted: [&[usize]; 5] = [
            &[1, 2, 0, 3],
            &[3, 1, 0, 2],
            &[2, 3, 1, 0],
            &[0, 2, 3, 1],
            &[1, 0, 3, 2],
        ];
        assert_eq!(
            layers(
                vec![1, 2, 0, 3],
                &later,
                &BTreeSet::new(),
                unset,
                per_nozzle
            ),
            wanted
        );
        // The reference reads the 32 values (as its command line leaves
        // them) as one 5 × 5 square, and its file has these orders.
        let theirs: [f32; 32] = [
            0., 300., 120., 510., 90., 0., 0., 180., 450., 70., 0., 330., 0., 610., 140., 0., 0.,
            250., 0., 160., 330., 0., 95., 520., 0., 380., 0., 240., 470., 130., 210., 0.,
        ];
        let square = |from: usize, to: usize| theirs[from * 5 + to];
        let wanted: [&[usize]; 5] = [
            &[1, 2, 0, 3],
            &[3, 1, 0, 2],
            &[2, 0, 3, 1],
            &[1, 3, 0, 2],
            &[2, 0, 3, 1],
        ];
        assert_eq!(
            layers(vec![1, 2, 0, 3], &later, &BTreeSet::new(), unset, square),
            wanted
        );
    }

    /// A plate's orders for ranges of layers: the last range that holds a
    /// layer counts, the cyclic order where none does, and the solver goes
    /// on from the tool a set layer ends with.
    #[test]
    fn a_range_of_layers_keeps_the_order_set_for_it() {
        let read = |json: &str| {
            Fixed::from_settings(
                &Settings::from_json(json).unwrap(),
                3,
                crate::Names::default(),
            )
        };
        let number = |tool: usize| tool as u32 + 1;
        // Layers 2 to 4: 3, 1, 2; from 4 on: 2, 3, and 1 not named.
        let ranges = r#""other_layers_print_sequence": ["2", "4", "3", "1", "2",
            "4", "2147483646", "2", "3", "9"], "other_layers_print_sequence_nums": "2""#;
        let fixed = read(&format!("{{{ranges}}}")).unwrap();
        let of = |fixed: &Fixed, layer: usize| fixed.order(layer, &[0, 1, 2], number);
        assert_eq!(of(&fixed, 0), None);
        assert_eq!(of(&fixed, 2), Some(vec![2, 0, 1]));
        assert_eq!(of(&fixed, 3), Some(vec![1, 2, 0]));
        assert_eq!(fixed.order(1, &[0, 1], number), Some(vec![0, 1]));
        assert_eq!(fixed.order(1, &[], number), None);
        let later = vec![vec![0, 1, 2]; 4];
        let first_two = read(
            r#"{"other_layers_print_sequence": ["2", "3", "3", "1", "2"],
                "other_layers_print_sequence_nums": "1"}"#,
        )
        .unwrap();
        let orders = layers(
            vec![0, 1, 2],
            &later,
            &BTreeSet::new(),
            |layer, tools| first_two.order(layer, tools, number),
            same,
        );
        assert_eq!(orders[1..3], [vec![2, 0, 1], vec![2, 0, 1]]);
        assert_eq!(orders[3][0], 1, "goes on from the tool in hand");
        // Cyclic changes hold where no range does.
        let both = read(&format!(
            r#"{{{ranges}, "toolchange_ordering": "cyclic", "toolchange_cyclic_order": "2,1",
                "toolchange_cyclic_first_layer": "1"}}"#
        ))
        .unwrap();
        assert_eq!(of(&both, 0), Some(vec![1, 0, 2]));
        assert_eq!(of(&both, 1), Some(vec![2, 0, 1]));
    }
}
