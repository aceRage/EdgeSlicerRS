//! Flushing into objects and infill (`flush_into_objects`,
//! `flush_into_infill`): the plastic a filament change flushes goes into
//! walls and fill of the layer it is made on, laid first in the new
//! filament (ToolOrdering.cpp `WipingExtrusions`). What may take a flush
//! asks for no filament of its own (`ToolOrdering::collect_extruders`): a
//! layer is printed in those the rest of it needs, and what of an object
//! nothing was flushed into goes in one of them.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::{ConfigError, Settings};
use edge_contour::LayerProfiles;
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Role};
use edge_geom::{Point2, Polygon};
use edge_perimeter::Perimeters;

use crate::pipeline::owner_of;
use crate::regions::Regions;

/// What an object takes flushes with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Takes {
    /// All its walls and fill (`flush_into_objects`).
    pub(crate) all: bool,
    /// Its sparse infill (`flush_into_infill`).
    pub(crate) infill: bool,
}

impl Takes {
    fn read(plate: &Settings, own: &[(String, String)]) -> Result<Self, ConfigError> {
        let flag = |key: &str| -> Result<bool, ConfigError> {
            let own = own.iter().find(|(name, _)| name == key);
            let mut settings = Settings::default();
            if let Some(value) = own.map(|own| own.1.as_str()).or_else(|| plate.text(key)) {
                settings.insert(key, edge_config::Value::One(value.to_owned()));
            }
            Ok(settings.flag(key)? == Some(true))
        };
        Ok(Self {
            all: flag("flush_into_objects")?,
            infill: flag("flush_into_infill")?,
        })
    }
}

/// What the order of walls and fill goes by in a region, its filaments
/// from 0.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Order {
    pub(crate) infill_first: bool,
    pub(crate) wall: usize,
    pub(crate) sparse: usize,
    /// Those of each layer where one of the two is a mix
    /// (`LayerTools::wall_filament`, `sparse_infill_filament`).
    pub(crate) mixed: Vec<(usize, usize)>,
}

impl Order {
    /// The filaments of the walls and the sparse infill on `layer`.
    pub(crate) fn at(&self, layer: usize) -> (usize, usize) {
        (self.mixed.get(layer).copied()).unwrap_or((self.wall, self.sparse))
    }
}

/// Walls or fill of a layer laid as one (the reference's collection of
/// extrusions): the walls of an island, or the fill of an area.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    /// Whose it is, by the copies of the plate.
    pub(crate) copy: usize,
    /// The region it is of, whole.
    pub(crate) region: usize,
    /// Where it is kept: the filament slot, its loops there and its paths.
    pub(crate) slot: usize,
    pub(crate) island: Option<usize>,
    pub(crate) paths: Vec<usize>,
    /// The filament it asks for, from 0.
    pub(crate) filament: usize,
    pub(crate) walls: bool,
    pub(crate) volume: f64,
    /// Whether a flush may go into it (`is_overriddable`).
    pub(crate) may: bool,
    /// The filament, from 0, it is laid in for a flush, ahead of the rest
    /// of that filament's.
    pub(crate) laid: Option<usize>,
}

/// A piece laid in another filament, or ahead of the rest of its own.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Moved {
    pub(crate) layer: usize,
    pub(crate) slot: usize,
    pub(crate) island: Option<usize>,
    pub(crate) paths: Vec<usize>,
    /// From 0.
    pub(crate) filament: usize,
    /// Whether it goes ahead of the rest of that filament's.
    pub(crate) first: bool,
}

/// The pieces of a plate where an object takes flushes.
pub(crate) struct Pieces {
    pub(crate) layers: Vec<Vec<Piece>>,
    pub(crate) orders: BTreeMap<usize, Order>,
    /// By copy.
    pub(crate) takes: Vec<Takes>,
    /// Which slots print on a layer for what takes no flush.
    needed: BTreeSet<(usize, usize)>,
}

fn is_wall(role: Role) -> bool {
    matches!(
        role,
        Role::ExternalPerimeter
            | Role::Perimeter
            | Role::OverhangPerimeter
            | Role::OverSupportPerimeter
    )
}

fn within(outline: &Polygon, point: Point2) -> bool {
    let mut inside = false;
    let points = &outline.points;
    for (at, a) in points.iter().enumerate() {
        let b = points[(at + 1) % points.len()];
        if (a.y > point.y) != (b.y > point.y) {
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            if (point.x as f64) < ax + (point.y as f64 - ay) / (by - ay) * (bx - ax) {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether every nozzle reaches these loops and lines of a layer.
type Anywhere<'a> = dyn Fn(usize, &[ExtrusionLoop], &[&ExtrusionPath]) -> bool + 'a;

/// Whether what a slot has on a layer is laid thinner than the layer.
type Thinner<'a> = dyn Fn(usize, usize) -> bool + 'a;

impl Pieces {
    /// None where no object takes flushes. `soluble` is which filaments,
    /// from 0, dissolve; `boxes` where each copy is; `anywhere` whether every
    /// nozzle reaches some loops and lines of a layer: what one does not
    /// reach keeps its own filament. (The reference flushes into it
    /// whatever nozzle the change is to.) What is `thinner` than its layer
    /// takes none either: it is one of a mix's filaments over the other.
    /// `mixed` is what regions in a mix have their walls and sparse infill in
    /// on each layer, from 0. `fill_only` is for what a tool is primed in
    /// (`crate::prime_into_model`): sparse infill, whatever takes all.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn gather(
        settings: &Settings,
        own: &[crate::OwnObject],
        regions: &Regions,
        keys: &[usize],
        used: &[usize],
        walls_by: &[Vec<Perimeters>],
        fills_by: &[Vec<Vec<ExtrusionPath>>],
        boxes: &[(Point2, Point2, Point2)],
        soluble: &dyn Fn(usize) -> bool,
        anywhere: &Anywhere<'_>,
        thinner: &Thinner<'_>,
        mixed: &BTreeMap<usize, Vec<(usize, usize)>>,
        fill_only: bool,
    ) -> Result<Option<Self>, ConfigError> {
        let takes = (0..boxes.len().max(1))
            .map(|copy| {
                let own = own.iter().find(|own| own.object == copy);
                let takes = Takes::read(settings, own.map_or(&[][..], |own| &own.settings))?;
                Ok(Takes {
                    all: takes.all && !fill_only,
                    ..takes
                })
            })
            .collect::<Result<Vec<Takes>, _>>()?;
        if takes.iter().all(|takes| !takes.all && !takes.infill) {
            return Ok(None);
        }
        let whole = |key: usize| {
            (regions.own(key))
                .and_then(|region| region.part_of)
                .unwrap_or(key)
        };
        let mut orders = BTreeMap::new();
        for key in keys.iter().map(|key| whole(*key)) {
            let features = regions.features(key);
            let own = regions.own(key).map(|region| &*region.settings);
            orders.insert(
                key,
                Order {
                    infill_first: own.unwrap_or(settings).flag("is_infill_first")? == Some(true),
                    wall: features.wall.saturating_sub(1),
                    sparse: features.sparse.saturating_sub(1),
                    mixed: mixed.get(&key).cloned().unwrap_or_default(),
                },
            );
        }
        let owner = |point: Point2| match boxes.len() {
            0 | 1 => 0,
            _ => owner_of(boxes, point),
        };
        let layers: Vec<Vec<Piece>> = (0..walls_by.first().map_or(0, Vec::len))
            .map(|layer| {
                let mut pieces = Vec::new();
                for (slot, key) in keys.iter().enumerate() {
                    let new = |copy: usize, walls: bool| Piece {
                        copy,
                        region: whole(*key),
                        slot,
                        island: None,
                        paths: Vec::new(),
                        filament: used[slot] - 1,
                        walls,
                        volume: 0.0,
                        may: false,
                        laid: None,
                    };
                    let walls = &walls_by[slot][layer];
                    let from = pieces.len();
                    for (island, loops) in walls.islands.iter().enumerate() {
                        let loops = &walls.loops[loops.clone()];
                        let Some(at) = loops.first().and_then(|own| own.polygon.points.first())
                        else {
                            continue;
                        };
                        pieces.push(Piece {
                            island: Some(island),
                            volume: loops.iter().map(|own| own.volume_mm3()).sum(),
                            ..new(owner(*at), true)
                        });
                    }
                    let islands = pieces.len();
                    // The fill of each area, by its number and whose it is.
                    let mut areas: BTreeMap<(u32, usize), usize> = BTreeMap::new();
                    // Whether all of a piece is sparse infill.
                    let mut sparse: BTreeSet<usize> = BTreeSet::new();
                    // The bands behind light walls, which hide what is
                    // flushed and take none of it.
                    let mut bands: BTreeSet<usize> = BTreeSet::new();
                    for (line, path) in fills_by[slot][layer].iter().enumerate() {
                        let Some(at) = path.points.first() else {
                            continue;
                        };
                        let copy = owner(*at);
                        let mut place = pieces.len();
                        if is_wall(path.role) {
                            // A wall that is no loop goes with its island's.
                            let around = (pieces[from..islands].iter()).position(|piece| {
                                piece.copy == copy
                                    && (piece.island.and_then(|own| walls.islands.get(own)))
                                        .is_some_and(|own| {
                                            within(&walls.loops[own.start].polygon, *at)
                                        })
                            });
                            place = around.map_or(place, |at| from + at);
                        } else if path.part != 0 {
                            place = *areas.entry((path.part, copy)).or_insert(place);
                        }
                        if place == pieces.len() {
                            pieces.push(new(copy, is_wall(path.role)));
                            sparse.insert(place);
                        }
                        if path.role != Role::SparseInfill {
                            sparse.remove(&place);
                        }
                        if path.is_band() {
                            bands.insert(place);
                        }
                        pieces[place].paths.push(line);
                        pieces[place].volume += path.volume_mm3();
                    }
                    for (at, piece) in pieces.iter_mut().enumerate().skip(from) {
                        let takes = takes[piece.copy];
                        piece.may = !soluble(piece.filament)
                            && !thinner(slot, layer)
                            && !bands.contains(&at)
                            && (takes.all || (takes.infill && sparse.contains(&at)));
                        if piece.may {
                            let loops = (piece.island.and_then(|own| walls.islands.get(own)))
                                .map_or(&[][..], |own| &walls.loops[own.clone()]);
                            let lines = &fills_by[slot][layer];
                            let paths: Vec<_> = piece.paths.iter().map(|at| &lines[*at]).collect();
                            piece.may = anywhere(layer, loops, &paths);
                        }
                    }
                }
                // Region by region, as they are kept.
                pieces.sort_by_key(|piece| piece.region);
                pieces
            })
            .collect();
        // A region asks for its walls' filaments where one of them takes no
        // flush, and for all its fill's where an area of it takes none.
        let mut needed = BTreeSet::new();
        for (layer, pieces) in layers.iter().enumerate() {
            for piece in pieces {
                let asked = pieces.iter().any(|other| {
                    !other.may
                        && (other.copy, other.region, other.walls)
                            == (piece.copy, piece.region, piece.walls)
                        && (!piece.walls || other.slot == piece.slot)
                });
                if asked {
                    needed.insert((layer, piece.slot));
                }
            }
        }
        Ok(Some(Self {
            layers,
            orders,
            takes,
            needed,
        }))
    }

    /// Whether what takes no flush prints from `slot` on the layer.
    pub(crate) fn needs(&self, layer: usize, slot: usize) -> bool {
        self.needed.contains(&(layer, slot))
    }

    /// Flushes `left` of a change to filament `new` into `copy` on
    /// `layers`, whose filaments go in `order`; `done` once everything of
    /// the objects that take all flushes had its first turn. Whether
    /// nothing is left.
    pub(crate) fn flush(
        &mut self,
        layers: &[usize],
        copy: usize,
        done: bool,
        order: &[usize],
        new: usize,
        left: &mut f32,
    ) -> bool {
        let Some(takes) = self.takes.get(copy).copied() else {
            return false;
        };
        if !takes.all && !takes.infill {
            return false;
        }
        for layer in layers {
            let Some(pieces) = self.layers.get_mut(*layer) else {
                continue;
            };
            let regions: BTreeSet<usize> = (pieces.iter())
                .filter(|piece| piece.copy == copy)
                .map(|piece| piece.region)
                .collect();
            for region in regions {
                let at = &self.orders[&region];
                let wall = at.at(*layer).0;
                for walls in [false, true] {
                    let turn = match (walls, takes.all) {
                        (false, true) => at.infill_first != done,
                        // Fill alone waits for the walls round it.
                        (false, false) => at.infill_first || goes_before(order, wall, new),
                        (true, all) => all && at.infill_first == done,
                    };
                    if !turn {
                        continue;
                    }
                    for piece in pieces.iter_mut().filter(|piece| {
                        (piece.copy, piece.region, piece.walls) == (copy, region, walls)
                            && piece.may
                            && piece.laid.is_none()
                            && piece.volume > 0.0
                    }) {
                        piece.laid = Some(new);
                        *left -= piece.volume as f32;
                        if *left <= 0.0 {
                            *left = 0.0;
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// What no change of `layers` was flushed into and would otherwise go
    /// down before what it is to follow (`ensure_perimeters_infills_order`).
    /// `keeps_out` is which filaments are soluble or a support material.
    pub(crate) fn settle(
        &mut self,
        layers: &[usize],
        order: &[usize],
        keeps_out: &dyn Fn(usize) -> bool,
    ) {
        let mut others = order.iter().copied().filter(|own| !keeps_out(*own));
        let Some(first) = others.next() else {
            return;
        };
        let last = others.next_back().unwrap_or(first);
        for layer in layers {
            for piece in self.layers.get_mut(*layer).into_iter().flatten() {
                if !piece.may || piece.laid.is_some() {
                    continue;
                }
                let at = &self.orders[&piece.region];
                let (wall, sparse) = at.at(*layer);
                piece.laid = match piece.walls {
                    true => Some(if at.infill_first { last } else { first }),
                    false if at.infill_first => Some(first),
                    // The reference has the second condition within the first
                    // one's brackets, so that it asks for filament 1, or 0,
                    // whichever is last.
                    false => {
                        (goes_before(order, wall, last) || !order.contains(&sparse)).then_some(last)
                    }
                };
            }
        }
    }

    /// What is laid elsewhere than it asks for: flushed into, or, where
    /// its filament is not on the layer, with the last one that is.
    pub(crate) fn moved(&self, order: &dyn Fn(usize) -> Vec<usize>) -> Vec<Moved> {
        let mut moved = Vec::new();
        for (layer, pieces) in self.layers.iter().enumerate() {
            if pieces.is_empty() {
                continue;
            }
            let order = order(layer);
            // What may take no flush is laid where it asks to be.
            for piece in pieces.iter().filter(|piece| piece.may) {
                let filament = match piece.laid {
                    Some(filament) => filament,
                    None if order.contains(&piece.filament) => continue,
                    None => match order.last() {
                        Some(last) => *last,
                        None => continue,
                    },
                };
                moved.push(Moved {
                    layer,
                    slot: piece.slot,
                    island: piece.island,
                    paths: piece.paths.clone(),
                    filament,
                    first: piece.laid.is_some(),
                });
            }
        }
        moved
    }
}

/// The turns the plate's copies have at a change, `alike` saying which are
/// one object: those of objects that take all flushes, `all`, first by
/// themselves, then every one, with true, for what is to follow that and for
/// the infill of the others.
pub(crate) fn turns(alike: &[usize], all: &dyn Fn(usize) -> bool) -> Vec<(usize, bool)> {
    let mut copies: Vec<usize> = (0..alike.len()).collect();
    // An object's copies one after another.
    copies.sort_by_key(|copy| (!all(alike[*copy]), alike[*copy], *copy));
    (copies.iter())
        .filter(|copy| all(alike[**copy]))
        .map(|copy| (*copy, false))
        .chain(copies.iter().map(|copy| (*copy, true)))
        .collect()
}

/// Whether filament `a` prints before `b` where a layer's go in `order`
/// (`LayerTools::is_extruder_order`).
pub(crate) fn goes_before(order: &[usize], a: usize, b: usize) -> bool {
    a != b
        && order.iter().position(|own| *own == a).is_some_and(|at| {
            (order.iter())
                .position(|own| *own == b)
                .is_none_or(|b| at < b)
        })
}

/// A layer's walls and fill, with what lines contoured on it go by, of
/// which only what is `moved` or, without `those`, only the rest.
pub(crate) fn split(
    walls: &Perimeters,
    fills: &[ExtrusionPath],
    profiles: Option<&LayerProfiles>,
    moved: &[&Moved],
    those: bool,
) -> (Perimeters, Vec<ExtrusionPath>, LayerProfiles) {
    let islands: BTreeSet<usize> = moved.iter().filter_map(|own| own.island).collect();
    let lines: BTreeSet<usize> = moved.iter().flat_map(|own| own.paths.clone()).collect();
    // What walls and fill were worked out with stays where it was.
    let mut kept = match those {
        true => Perimeters::default(),
        false => Perimeters {
            loops: Vec::new(),
            islands: Vec::new(),
            ..walls.clone()
        },
    };
    let mut loops_at = Vec::new();
    for (island, own) in walls.islands.iter().enumerate() {
        if islands.contains(&island) == those {
            let from = kept.loops.len();
            kept.loops.extend(walls.loops[own.clone()].iter().cloned());
            kept.islands.push(from..kept.loops.len());
            loops_at.extend(own.clone());
        }
    }
    let lines_at: Vec<usize> = (0..fills.len())
        .filter(|at| lines.contains(at) == those)
        .collect();
    let at = |from: &[Option<_>], places: &[usize]| -> Vec<Option<_>> {
        (places.iter())
            .filter_map(|place| from.get(*place).cloned())
            .collect()
    };
    let profiles = profiles.map_or_else(LayerProfiles::default, |own| LayerProfiles {
        loops: at(&own.loops, &loops_at),
        paths: at(&own.paths, &lines_at),
    });
    let fills = lines_at.iter().map(|at| fills[*at].clone()).collect();
    (kept, fills, profiles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regions::tests::two_cubes;

    fn piece(copy: usize, walls: bool, volume: f64) -> Piece {
        Piece {
            copy,
            region: copy,
            slot: copy,
            island: walls.then_some(0),
            paths: Vec::new(),
            filament: copy,
            walls,
            volume,
            may: true,
            laid: None,
        }
    }

    /// Walls of 20 mm³ and fill of 30 for each of two objects in filaments
    /// of their own.
    fn two(takes: [Takes; 2], infill_first: bool) -> Pieces {
        let mut pieces = Vec::new();
        for (copy, takes) in takes.iter().enumerate() {
            pieces.push(Piece {
                may: takes.all,
                ..piece(copy, true, 20.0)
            });
            pieces.push(Piece {
                may: takes.all || takes.infill,
                ..piece(copy, false, 30.0)
            });
        }
        Pieces {
            layers: vec![pieces],
            orders: (0..2)
                .map(|region| {
                    let order = Order {
                        infill_first,
                        wall: region,
                        sparse: region,
                        mixed: Vec::new(),
                    };
                    (region, order)
                })
                .collect(),
            takes: takes.to_vec(),
            needed: BTreeSet::new(),
        }
    }

    const ALL: Takes = Takes {
        all: true,
        infill: false,
    };
    const INFILL: Takes = Takes {
        all: false,
        infill: true,
    };
    const NONE: Takes = Takes {
        all: false,
        infill: false,
    };

    fn laid(pieces: &Pieces) -> Vec<Option<usize>> {
        pieces.layers[0].iter().map(|piece| piece.laid).collect()
    }

    fn flushed(pieces: &mut Pieces, order: &[usize], new: usize, volume: f32) -> f32 {
        let mut left = volume;
        let takes = pieces.takes.clone();
        for (copy, done) in turns(&[0, 1], &|copy| takes[copy].all) {
            if pieces.flush(&[0], copy, done, order, new, &mut left) {
                break;
            }
        }
        left
    }

    #[test]
    fn objects_that_take_all_go_first_and_twice() {
        assert_eq!(
            turns(&[0, 1, 1, 0], &|object| object == 1),
            [
                (1, false),
                (2, false),
                (1, true),
                (2, true),
                (0, true),
                (3, true)
            ]
        );
    }

    #[test]
    fn a_flush_goes_into_walls_and_then_the_fill_in_them() {
        // The second object takes all, the first its infill: its walls are
        // in filament 0, laid before the change to 1.
        let mut pieces = two([INFILL, ALL], false);
        assert_eq!(flushed(&mut pieces, &[0, 1], 1, 100.0), 20.0);
        assert_eq!(laid(&pieces), [None, Some(1), Some(1), Some(1)]);
        // Only as much as there is to flush, the walls first.
        let mut pieces = two([INFILL, ALL], false);
        assert_eq!(flushed(&mut pieces, &[0, 1], 1, 15.0), 0.0);
        assert_eq!(laid(&pieces), [None, None, Some(1), None]);
        // With the fill laid first it is flushed into first.
        let mut pieces = two([INFILL, ALL], true);
        assert_eq!(flushed(&mut pieces, &[0, 1], 1, 15.0), 0.0);
        assert_eq!(laid(&pieces), [None, None, None, Some(1)]);
        // Infill whose walls are still to come takes nothing.
        let mut pieces = two([INFILL, NONE], false);
        assert_eq!(flushed(&mut pieces, &[1, 0], 0, 100.0), 100.0);
        assert_eq!(laid(&pieces), [None; 4]);
    }

    #[test]
    fn what_no_change_was_flushed_into_keeps_its_order() {
        let none = |_: usize| false;
        let mut pieces = two([INFILL, ALL], false);
        pieces.settle(&[0], &[0, 1], &none);
        // The first one's infill with the last filament, as its walls are
        // done by then; the walls that take all with the first, and the
        // fill, whose own filament is the last, as it is.
        assert_eq!(laid(&pieces), [None, Some(1), Some(0), None]);
        // Its filament is not on the layer: the last one's.
        let mut pieces = two([NONE, ALL], false);
        pieces.settle(&[0], &[0], &none);
        assert_eq!(laid(&pieces), [None, None, Some(0), Some(0)]);
        // Never one that dissolves.
        let mut pieces = two([INFILL, ALL], false);
        pieces.settle(&[0], &[0, 1], &|filament| filament == 1);
        assert_eq!(laid(&pieces), [None, None, Some(0), None]);
        // What is still in a filament the layer has not goes last of all.
        let moved = two([NONE, ALL], false).moved(&|_| vec![0]);
        assert_eq!(moved.len(), 2);
        assert!(moved.iter().all(|own| own.filament == 0 && !own.first));
    }

    /// The filaments that lay `role` between two places across the bed on a
    /// layer, and all of the layer's in their turn.
    fn laid_by(
        sliced: &crate::Sliced,
        layer: usize,
        low: f64,
        high: f64,
        sparse: bool,
    ) -> (Vec<usize>, Vec<usize>) {
        let inside = |points: &[Point2]| {
            points
                .iter()
                .all(|at| (low..=high).contains(&edge_geom::unscaled(at.x)))
        };
        let (mut laying, mut order) = (Vec::new(), Vec::new());
        for entry in sliced.entries.iter().filter(|entry| entry.layer == layer) {
            let filament = sliced.slots[entry.filament];
            if order.last() != Some(&filament) {
                order.push(filament);
            }
            let lays = match sparse {
                true => (sliced.fills_by[entry.filament][layer].iter())
                    .any(|path| path.role == Role::SparseInfill && inside(&path.points)),
                false => (sliced.walls_by[entry.filament][layer].loops.iter())
                    .any(|own| inside(&own.polygon.points)),
            };
            if lays {
                laying.push(filament);
            }
        }
        (laying, order)
    }

    const SECOND: [(&str, &str); 3] = [
        ("wall_filament", "2"),
        ("sparse_infill_filament", "2"),
        ("solid_infill_filament", "2"),
    ];
    const PROCESS: &str = r##"{"layer_height": "0.2", "initial_layer_print_height": "0.2",
        "enable_prime_tower": "0", "filament_colour": ["#FF0000", "#00FF00"], "filament_diameter": ["1.75", "1.75"], "skirt_loops": "0"}"##;

    #[test]
    fn an_object_that_takes_flushes_asks_for_no_filament() {
        let plain = two_cubes(&[], &SECOND, Vec::new(), Vec::new(), PROCESS);
        assert_eq!(laid_by(&plain, 20, 14.0, 26.0, false).0, [2]);
        let into = |process: &str| {
            let takes = [("flush_into_objects", "1")];
            two_cubes(&takes, &SECOND, Vec::new(), Vec::new(), process)
        };
        // Without a tower nothing is flushed, and each keeps its own.
        let without = into(PROCESS);
        assert_eq!(laid_by(&without, 20, 14.0, 26.0, false).0, [2]);
        assert_eq!(laid_by(&without, 20, -1.0, 11.0, false).0, [1]);
        // With one: nothing else needs the second filament.
        let into = into(&PROCESS.replace(
            r#""enable_prime_tower": "0""#,
            r#""enable_prime_tower": "1", "wipe_tower_x": "60", "wipe_tower_y": "60""#,
        ));
        for layer in 0..into.layers.len() {
            assert_eq!(laid_by(&into, layer, 14.0, 26.0, false), (vec![1], vec![1]));
            assert_eq!(laid_by(&into, layer, -1.0, 11.0, false).0, [1]);
        }
        assert!(!into.notes().any(|note| note.starts_with("flush_into")));
        // As much is printed.
        let volume = |sliced: &crate::Sliced| -> f64 {
            let (walls, fills) = sliced.combined();
            (walls.iter().flat_map(|own| &own.loops))
                .map(|own| own.volume_mm3())
                .chain(fills.iter().flatten().map(ExtrusionPath::volume_mm3))
                .sum()
        };
        assert!((volume(&plain) - volume(&into)).abs() < 1e-6);
    }

    #[test]
    fn infill_that_takes_flushes_goes_with_a_layers_last_filament() {
        let process = PROCESS.replace(
            r#""enable_prime_tower": "0""#,
            r#""enable_prime_tower": "1", "wipe_tower_x": "60", "wipe_tower_y": "60""#,
        );
        let said = |process: &str| {
            let sliced = two_cubes(&[], &SECOND, Vec::new(), Vec::new(), process);
            (18..24)
                .map(|layer| {
                    let (first, order) = laid_by(&sliced, layer, -1.0, 11.0, true);
                    let (second, _) = laid_by(&sliced, layer, 14.0, 26.0, true);
                    assert_eq!(order.len(), 2);
                    (first, second, order[1])
                })
                .collect::<Vec<_>>()
        };
        for (first, second, _) in said(&process) {
            assert_eq!((first, second), (vec![1], vec![2]));
        }
        let into = process.replacen('{', r#"{"flush_into_infill": "1", "#, 1);
        for (first, second, last) in said(&into) {
            assert_eq!((first, second), (vec![last], vec![last]));
        }
    }

    /// What a change is flushed into has a turn ahead of the rest its filament
    /// prints there, whichever cube is first on the plate (GCode.cpp
    /// `process_layer`, `print_wipe_extrusions`).
    #[test]
    fn what_a_change_is_flushed_into_has_a_turn_ahead() {
        let process = PROCESS.replace(
            r#""enable_prime_tower": "0""#,
            r#""enable_prime_tower": "1", "flush_into_infill": "1",
                "wipe_tower_x": "60", "wipe_tower_y": "60""#,
        );
        let sliced = two_cubes(&[], &SECOND, Vec::new(), Vec::new(), &process);
        for layer in 18..24 {
            let turns: Vec<_> = (sliced.entries.iter())
                .filter(|entry| entry.layer == layer)
                .map(|entry| {
                    let walls = sliced.walls_by[entry.filament][layer].loops.len();
                    (sliced.slots[entry.filament], entry.ahead, walls > 0)
                })
                .collect();
            let [
                (first, false, true),
                (second, true, false),
                (last, false, true),
            ] = turns[..]
            else {
                panic!("layer {layer}: {turns:?}");
            };
            assert!(first != second && second == last);
        }
    }

    /// Infill alone waits for the walls round it: in a mix those are in the
    /// filament whose turn the layer is.
    #[test]
    fn infill_in_a_mix_takes_the_flush_after_its_walls() {
        let process = PROCESS
            .replace(
                r##"["#FF0000", "#00FF00"]"##,
                r##"["#FF0000", "#00FF00", "#0000FF", "#FFFF00"], "flush_into_infill": "1",
                "mixed_filament_definitions": "3,4,1,1,50,0,1112""##,
            )
            .replace(
                r#""enable_prime_tower": "0""#,
                r#""enable_prime_tower": "1", "wipe_tower_x": "60", "wipe_tower_y": "60""#,
            )
            .replace(r#"["1.75", "1.75"]"#, r#"["1.75", "1.75", "1.75", "1.75"]"#);
        let mix = [
            ("wall_filament", "5"),
            ("sparse_infill_filament", "5"),
            ("outer_wall_filament", "2"),
        ];
        let sliced = two_cubes(&[], &mix, Vec::new(), Vec::new(), &process);
        for layer in 10..40 {
            let (infill, order) = laid_by(&sliced, layer, 14.0, 26.0, true);
            let turn = (order.iter().position(|own| *own >= 3)).expect("one of the mix");
            // The change that follows, or none where the mix is last.
            let next = order.get(turn + 1).unwrap_or(&order[turn]);
            assert_eq!(infill, [*next], "layer {layer}, {order:?}");
        }
    }
}
