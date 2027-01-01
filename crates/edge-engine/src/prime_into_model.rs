//! A tool changer's tools primed in the model, without a prime tower
//! (`toolchange_prime_in_model`, the Snapmaker U1's; PrimeIntoModel.cpp,
//! aceRage/EdgeSlicer#1823): with "Flush into objects' infill" on, a tool
//! just picked up first prints sparse infill its layer prints anyway, until
//! `prime_volume` is through its nozzle, and its walls and all else after
//! that. No line is added. With `flush_into_support` the body of supports is
//! taken too.
//!
//! With `exclude_object` a tool primes only in the copy it starts its
//! visible lines in anyway, so that one left out at the printer takes the
//! prime along with the walls and leaves every other tool as it was.

use std::collections::BTreeSet;

use edge_config::Settings;
use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::ExPolygon;
use edge_perimeter::Perimeters;

use crate::Failure;
use crate::flush_into_objects::{Pieces, goes_before};
use crate::flush_into_support::Taken;

/// What the plate primes its tools by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct State {
    /// How much goes through a nozzle first, in mm³ (`prime_volume`).
    need: f64,
    /// Whether the change G-code primes a tool at its first use
    /// (`primes_first_use`).
    first_use_primed: bool,
    /// Whether a tool primes only in the copy it starts in.
    own_copy_only: bool,
    refused: Option<&'static str>,
}

impl State {
    /// None where the printer does not do so or nobody asked for it.
    /// `filaments` are the plate's, from 1, `tower` whether it has one
    /// (`prime_into_model_state`).
    pub(crate) fn of(
        settings: &Settings,
        own: &[crate::OwnObject],
        filaments: &[usize],
        tower: bool,
    ) -> Result<Option<Self>, Failure> {
        let on = |key: &str| -> Result<bool, Failure> { Ok(settings.flag(key)? == Some(true)) };
        let need = settings.float("prime_volume")?.unwrap_or(45.0);
        let filaments: BTreeSet<usize> = filaments.iter().copied().collect();
        // Tools of their own: with one nozzle for several filaments a change
        // has another colour to flush, not only to prime.
        let tools = (settings.texts("nozzle_diameter")).map_or(1, <[String]>::len);
        if !on("toolchange_prime_in_model")?
            || on("single_extruder_multi_material")?
            || need <= 0.0
            || tower
            || filaments.len() < 2
            || filaments.iter().any(|filament| *filament > tools)
            || crate::object_towers::requested(settings, filaments.len())?
        {
            return Ok(None);
        }
        let asks = |text: Option<&str>| matches!(text, Some("1" | "true"));
        let plate = settings.text("flush_into_infill");
        let asked = asks(plate)
            || own.iter().any(|own| {
                (own.settings.iter())
                    .any(|(key, value)| key == "flush_into_infill" && asks(Some(value)))
            });
        if !asked {
            return Ok(None);
        }
        let refused = if crate::sequential::by_object(settings) {
            Some(
                "Tool changes are not primed in the infill when printing by object. Print by \
                 layer, or turn on the prime tower.",
            )
        } else if on("spiral_mode")? {
            Some(
                "Tool changes are not primed in the infill in spiral vase mode, which prints \
                 none.",
            )
        } else if settings.text("timelapse_type") == Some("1") {
            Some(
                "Tool changes are not primed in the infill with a smooth timelapse, which needs \
                 the prime tower.",
            )
        } else {
            None
        };
        Ok(Some(Self {
            need,
            first_use_primed: (settings.text("change_filament_gcode"))
                .is_some_and(|change| change.contains("SM_PRINT_PREEXTRUDE_FILAMENT")),
            own_copy_only: on("exclude_object")?,
            refused,
        }))
    }

    /// Why it is not done, where it was asked for.
    pub(crate) fn refused(&self) -> Option<&'static str> {
        self.refused
    }

    pub(crate) fn active(&self) -> bool {
        self.refused.is_none()
    }
}

/// What the rule of which filaments may print parts of each other goes by
/// (`filaments_prime_each_other`).
struct Kinds {
    /// Soluble or a support material.
    apart: Vec<bool>,
    material: Vec<String>,
    nozzle: Vec<f64>,
    heat: Vec<f64>,
    range: Vec<(f64, f64)>,
    flow: Vec<f64>,
}

impl Kinds {
    fn of(settings: &Settings) -> Result<Self, Failure> {
        let count = crate::regions::filaments_in(settings).max(1);
        let list = |key: &str, other: f64| -> Result<Vec<f64>, Failure> {
            let own = settings.floats(key)?.unwrap_or_default();
            Ok((0..count)
                .map(|at| (own.get(at).or(own.first()).copied().flatten()).unwrap_or(other))
                .collect())
        };
        let marked = |key: &str, at: usize| {
            (settings.texts(key).and_then(|own| own.get(at))).is_some_and(|own| own.trim() == "1")
        };
        let (low, high) = (
            list("nozzle_temperature_range_low", 0.0)?,
            list("nozzle_temperature_range_high", 0.0)?,
        );
        Ok(Self {
            apart: (0..count)
                .map(|at| marked("filament_soluble", at) || marked("filament_is_support", at))
                .collect(),
            material: (0..count)
                .map(|at| {
                    let own = settings.texts("filament_type").unwrap_or_default();
                    own.get(at).or(own.first()).cloned().unwrap_or_default()
                })
                .collect(),
            nozzle: list("nozzle_diameter", 0.4)?,
            heat: list("nozzle_temperature", 0.0)?,
            range: low.into_iter().zip(high).collect(),
            flow: list("filament_flow_ratio", 1.0)?,
        })
    }

    fn apart(&self, filament: usize) -> bool {
        self.apart.get(filament).copied().unwrap_or(false)
    }

    /// Whether filaments `a` and `b`, from 0, may print parts of each other:
    /// one material, each one's temperature inside the recommended range of
    /// both, and nozzles of one size.
    fn prime_each_other(&self, a: usize, b: usize) -> bool {
        if self.apart(a) || self.apart(b) {
            return false;
        }
        let both = [a, b];
        a == b
            || (self.material[a] == self.material[b]
                && (self.nozzle[a] - self.nozzle[b]).abs() <= 1e-4
                && both.iter().all(|printing| {
                    both.iter().all(|other| {
                        let (low, high) = self.range[*other];
                        // A range that is not set limits nothing.
                        low <= 0.0 || high < low || (low..=high).contains(&self.heat[*printing])
                    })
                }))
    }
}

/// The order parts are taken in: the first three keep the walls ahead of
/// the fill.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Support,
    /// The tool's own fill behind walls printed already, or ahead of them
    /// where fill goes first.
    Own,
    /// Another tool's, behind walls printed already.
    Other,
    /// The tool's own ahead of its own walls.
    BeforeWalls,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    kind: Kind,
    volume: f64,
}

/// Which of `parts` give `need` mm³: by kind, and of a kind the smallest
/// that is enough, else the largest. Where all of them are too little, no
/// other tool's fill takes the colour (`choose_priming_parts`).
fn chosen(parts: &[Part], need: f64) -> Vec<usize> {
    const EPSILON: f64 = 1e-4;
    let enough = parts.iter().map(|part| part.volume).sum::<f64>() > need - EPSILON;
    let mut out: Vec<usize> = Vec::new();
    let mut left = need;
    for kind in [Kind::Support, Kind::Own, Kind::Other, Kind::BeforeWalls] {
        if kind == Kind::Other && !enough {
            continue;
        }
        let mut open: Vec<usize> = (0..parts.len())
            .filter(|at| parts[*at].kind == kind && parts[*at].volume > 0.0)
            .collect();
        open.sort_by(|a, b| parts[*a].volume.total_cmp(&parts[*b].volume));
        while left > EPSILON && !open.is_empty() {
            let at = (open.iter())
                .position(|at| parts[*at].volume > left - EPSILON)
                .unwrap_or(open.len() - 1);
            let part = open.remove(at);
            left -= parts[part].volume;
            out.push(part);
        }
    }
    // The last may have brought enough by itself: no small patch in another
    // tool's fill beside it.
    out.retain(|at| {
        let needless = parts[*at].kind == Kind::Other && left + parts[*at].volume < EPSILON;
        if needless {
            left += parts[*at].volume;
        }
        !needless
    });
    out
}

/// What a filament prints of a copy on a layer, nothing flushed yet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Share {
    Nothing,
    Something,
    OuterWalls,
}

/// The body of an object's supports on a layer, where it may take a prime.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Body {
    pub(crate) object: usize,
    /// In mm³, all copies' together.
    pub(crate) volume: f64,
    /// The filament, from 0, that lays it, and the one it keeps off.
    pub(crate) laid: usize,
    pub(crate) keeps_off: Option<usize>,
}

/// The plate as it is before any tool is primed.
pub(crate) struct Plate<'a> {
    pub(crate) settings: &'a Settings,
    /// Each slot's filament from 1, walls and fill.
    pub(crate) used: &'a [usize],
    pub(crate) walls_by: &'a [Vec<Perimeters>],
    pub(crate) fills_by: &'a [Vec<Vec<ExtrusionPath>>],
    /// The plate's outlines by layer.
    pub(crate) outlines: &'a dyn Fn(usize) -> &'a [ExPolygon],
    /// A region's outer walls' filament, from 0, its flow
    /// (`print_flow_ratio`) and whether it has shells above and below.
    pub(crate) region: &'a dyn Fn(usize) -> (usize, f64, bool),
    /// The filaments of a layer, from 0, in their turn; empty where the
    /// layer's are not told apart here (thinner layers in it, several
    /// heights in one pass).
    pub(crate) order: &'a dyn Fn(usize) -> Vec<usize>,
    /// Whether a layer holds lines of mixed filaments.
    pub(crate) mixes: &'a dyn Fn(usize) -> bool,
    /// The bodies of supports that may be primed in, by layer, and which
    /// copies' supports are laid in what, from 0.
    pub(crate) bodies: &'a [Vec<Body>],
    pub(crate) props: &'a [Vec<(usize, usize)>],
    /// The copies in the order they print in, which are one object, and
    /// which have a nozzle temperature of their own.
    pub(crate) visits: &'a [usize],
    pub(crate) alike: &'a [usize],
    pub(crate) own_heat: &'a [bool],
}

impl Plate<'_> {
    fn share(&self, pieces: &Pieces, layer: usize, copy: usize, filament: usize) -> Share {
        let mut share = match self.props[layer].contains(&(copy, filament)) {
            true => Share::Something,
            false => Share::Nothing,
        };
        for piece in &pieces.layers[layer] {
            if (piece.copy, piece.filament) != (copy, filament) {
                continue;
            }
            share = Share::Something;
            let walls = &self.walls_by[piece.slot][layer];
            let loops = (piece.island.and_then(|own| walls.islands.get(own)))
                .map_or(&[][..], |own| &walls.loops[own.clone()]);
            let fills = &self.fills_by[piece.slot][layer];
            let outer = |role: Role| role == Role::ExternalPerimeter;
            if loops.iter().any(|own| own.depth == 0)
                || (piece.walls && piece.paths.iter().any(|at| outer(fills[*at].role)))
            {
                return Share::OuterWalls;
            }
        }
        share
    }

    /// The copy `filament` starts in, where it prints outer walls there
    /// (`own_first_copy`).
    fn first_copy(&self, pieces: &Pieces, layer: usize, filament: usize) -> Option<usize> {
        if (self.mixes)(layer) {
            return None;
        }
        (self.visits.iter())
            .map(|copy| (*copy, self.share(pieces, layer, *copy, filament)))
            .find(|(_, share)| *share != Share::Nothing)
            .filter(|(_, share)| *share == Share::OuterWalls)
            .map(|(copy, _)| copy)
    }
}

/// What the tools are primed in besides the fill, and how it went.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Primed {
    /// What each object's supports take, by layer.
    pub(crate) taken: Vec<Vec<Taken>>,
    /// The changes that want priming, those without enough, and how many of
    /// them for `exclude_object`.
    pub(crate) changes: usize,
    pub(crate) missed: usize,
    pub(crate) excluded: usize,
}

/// Marks in `pieces` and gives in supports what each tool primes in
/// (`plan_prime_into_model`, `WipingExtrusions::mark_priming`).
pub(crate) fn plan(
    state: &State,
    plate: &Plate<'_>,
    pieces: &mut Pieces,
) -> Result<Primed, Failure> {
    let kinds = Kinds::of(plate.settings)?;
    let filaments: BTreeSet<usize> = plate.used.iter().map(|own| own - 1).collect();
    let layers = pieces.layers.len();
    let mut primed = Primed {
        taken: vec![vec![Taken::default(); plate.alike.len().max(1)]; layers],
        ..Primed::default()
    };
    // The start G-code primes the first one.
    let mut current = (0..layers).find_map(|layer| (plate.order)(layer).first().copied());
    let mut seen: BTreeSet<usize> = current.into_iter().collect();
    for layer in 0..layers {
        let order = (plate.order)(layer);
        if order.is_empty() {
            let there = pieces.layers[layer].iter().map(|piece| piece.filament);
            seen.extend(there);
            current = None;
            continue;
        }
        for (turn, new) in order.iter().copied().enumerate() {
            let first_use = seen.insert(new);
            let changes = turn > 0 || current.is_some_and(|own| own != new);
            if !changes || (first_use && state.first_use_primed) {
                continue;
            }
            primed.changes += 1;
            let (volume, lost) = prime(
                state,
                plate,
                &kinds,
                &filaments,
                pieces,
                &mut primed.taken[layer],
                (layer, &order, current, new),
            )?;
            let before = volume + ahead(plate, pieces, layer, new);
            if before < 0.99 * state.need && seen_on(plate, pieces, layer, new) {
                primed.missed += 1;
                primed.excluded += usize::from(lost);
            }
        }
        current = order.last().copied();
    }
    Ok(primed)
}

/// Whether anything `filament` prints on the layer is seen: one that prints
/// only what is hidden needs no prime (`prime_into_model_measure`).
fn seen_on(plate: &Plate<'_>, pieces: &Pieces, layer: usize, filament: usize) -> bool {
    (pieces.layers[layer].iter())
        .filter(|piece| piece.filament == filament)
        .any(|piece| {
            piece.walls
                || piece.paths.iter().any(|at| {
                    let role = plate.fills_by[piece.slot][layer][*at].role;
                    !matches!(role, Role::SparseInfill | Role::SolidInfill)
                })
        })
}

/// What else of `filament`'s is hidden and goes ahead of its walls on the
/// layer, in mm³: the fill of the first piece of the plate it prints, where
/// fill goes first.
fn ahead(plate: &Plate<'_>, pieces: &Pieces, layer: usize, filament: usize) -> f64 {
    let own = |piece: &&crate::flush_into_objects::Piece| {
        piece.filament == filament && piece.laid.is_none()
    };
    let first = (plate.visits.iter()).find_map(|copy| {
        (pieces.layers[layer].iter().filter(own)).find(|piece| piece.copy == *copy)
    });
    let Some(first) = first.filter(|first| pieces.orders[&first.region].infill_first) else {
        return 0.0;
    };
    let (_, flow, shells) = (plate.region)(first.region);
    (pieces.layers[layer].iter().filter(own))
        .filter(|piece| (piece.copy, piece.region) == (first.copy, first.region) && !piece.walls)
        .flat_map(|piece| {
            let fills = &plate.fills_by[piece.slot][layer];
            piece.paths.iter().map(|at| &fills[*at])
        })
        .filter(|path| match path.role {
            Role::SolidInfill => true,
            Role::SparseInfill => shells,
            _ => false,
        })
        .map(|path| path.volume_mm3() * flow)
        .sum()
}

/// Primes the tool of `new` at its change on a layer whose filaments go in
/// `order`, `loaded` in hand before: how much was found for it, in mm³, and
/// whether there was enough but for `exclude_object`.
fn prime(
    state: &State,
    plate: &Plate<'_>,
    kinds: &Kinds,
    filaments: &BTreeSet<usize>,
    pieces: &mut Pieces,
    taken: &mut [Taken],
    (layer, order, loaded, new): (usize, &[usize], Option<usize>, usize),
) -> Result<(f64, bool), Failure> {
    if kinds.apart(new) {
        return Ok((0.0, false));
    }
    let own_copy = match state.own_copy_only {
        true => Some(plate.first_copy(pieces, layer, new)),
        false => None,
    };
    // Whose part it is must keep the copies it prints in first and last on
    // the layer, which hold the moves round its tool changes.
    let keeps_its_ends = |copy: usize, donor: usize| -> bool {
        let walls = |copy: usize| plate.share(pieces, layer, copy, donor) == Share::OuterWalls;
        walls(copy)
            || (loaded == Some(donor)
                && order.first() == Some(&donor)
                && (plate.visits.iter().skip_while(|own| **own != copy).skip(1))
                    .any(|later| walls(*later)))
    };
    let allows = |copy: usize, donor: usize| -> bool {
        own_copy
            .is_none_or(|own| own == Some(copy) && (donor == new || keeps_its_ends(copy, donor)))
    };
    enum Receiver {
        Body(usize),
        Fill(usize),
    }
    let mut found: Vec<(Receiver, Part, bool)> = Vec::new();
    let flow = kinds.flow.get(new).copied().unwrap_or(1.0);
    for body in &plate.bodies[layer] {
        // Any filament of the plate may print the layers of this support
        // above and below.
        let fits = body.keeps_off != Some(new)
            && taken[body.object].body.is_none()
            && !plate.own_heat[body.object]
            && (filaments.iter()).all(|own| kinds.apart(*own) || kinds.prime_each_other(new, *own));
        if fits {
            let copies = plate
                .alike
                .iter()
                .filter(|own| **own == body.object)
                .count();
            let allowed = own_copy.is_none() || (copies == 1 && allows(body.object, body.laid));
            let part = Part {
                kind: Kind::Support,
                volume: body.volume * flow,
            };
            found.push((Receiver::Body(body.object), part, allowed));
        }
    }
    // Hidden only between a layer below and one above.
    if layer > 0 && layer + 1 < pieces.layers.len() {
        let here = (plate.outlines)(layer);
        let around =
            edge_clip::intersection((plate.outlines)(layer - 1), (plate.outlines)(layer + 1))?;
        let exposed = edge_clip::difference(here, &around)?;
        for (at, piece) in pieces.layers[layer].iter().enumerate() {
            if !piece.may || piece.laid.is_some() {
                continue;
            }
            let own = &pieces.orders[&piece.region];
            let (wall, _) = own.at(layer);
            let (outer, flow_of_it, shells) = (plate.region)(piece.region);
            let walls_done =
                goes_before(order, wall, new) && (outer == wall || goes_before(order, outer, new));
            let kind = if piece.filament == new {
                match own.infill_first || walls_done || wall != new {
                    true => Kind::Own,
                    false => Kind::BeforeWalls,
                }
            } else {
                // Only fill in the walls' filament: that tool still has the
                // walls to print, so it keeps its place on the layer. Not
                // where the fill is seen, nor with fill first.
                let walled = (pieces.layers[layer].iter()).any(|other| {
                    other.walls && (other.copy, other.region) == (piece.copy, piece.region)
                });
                if piece.filament != wall
                    || own.infill_first
                    || !walls_done
                    || !walled
                    || !shells
                    || plate.own_heat[piece.copy]
                    || !kinds.prime_each_other(new, piece.filament)
                {
                    continue;
                }
                Kind::Other
            };
            let fills = &plate.fills_by[piece.slot][layer];
            let lines: Vec<Vec<_>> =
                (piece.paths.iter().map(|at| fills[*at].points.clone())).collect();
            if !exposed.is_empty() && !edge_clip::clip_lines(&lines, &exposed)?.is_empty() {
                continue;
            }
            let part = Part {
                kind,
                volume: piece.volume * flow * flow_of_it,
            };
            found.push((Receiver::Fill(at), part, allows(piece.copy, piece.filament)));
        }
    }
    let volume = |parts: &[Part]| -> f64 {
        (chosen(parts, state.need).into_iter())
            .map(|at| parts[at].volume)
            .sum()
    };
    let enough = |parts: &[Part]| volume(parts) > state.need - 1e-4;
    let all: Vec<Part> = found.iter().map(|(_, part, _)| *part).collect();
    found.retain(|(.., allowed)| *allowed);
    let parts: Vec<Part> = found.iter().map(|(_, part, _)| *part).collect();
    let shown: BTreeSet<usize> = (found.iter().enumerate())
        .filter(|(_, (receiver, ..))| match receiver {
            Receiver::Body(_) => false,
            Receiver::Fill(at) => !(plate.region)(pieces.layers[layer][*at].region).2,
        })
        .map(|(at, _)| at)
        .collect();
    let lost = parts.len() < all.len() && enough(&all) && !enough(&parts);
    let mut planned = 0.0;
    for at in chosen(&parts, state.need) {
        match found[at].0 {
            Receiver::Body(object) => taken[object].body = Some(new),
            Receiver::Fill(piece) => pieces.layers[layer][piece].laid = Some(new),
        }
        // Without a shell above or below the fill is seen.
        if !shown.contains(&at) {
            planned += parts[at].volume;
        }
    }
    Ok((planned, lost))
}

/// A support line's copy, the filament from 1 that lays it, and whether it
/// may be laid in another.
type Propped<'a> = dyn Fn(usize, usize) -> (usize, usize, bool) + 'a;

/// The bodies of each layer's supports that a tool may be primed in, of the
/// objects that let changes into their supports: where all an object has of
/// supports there is body, none of it bound to a filament, and it is not on
/// the bed.
pub(crate) fn bodies(
    settings: &Settings,
    own: &[crate::OwnObject],
    alike: &[usize],
    supports: &[Vec<ExtrusionPath>],
    line_of: &Propped<'_>,
) -> Result<Vec<Vec<Body>>, Failure> {
    let objects = (0..alike.len().max(1))
        .map(|copy| {
            let own = own.iter().find(|own| own.object == copy);
            let own = own.map_or(&[][..], |own| &own.settings);
            crate::flush_into_support::Object::read(settings, own, false)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let flow = settings.float("print_flow_ratio")?.unwrap_or(1.0);
    Ok((supports.iter().enumerate())
        .map(|(layer, lines)| {
            // By object; none where some of it may not be.
            let mut bodies: std::collections::BTreeMap<usize, Option<Body>> = Default::default();
            for (line, path) in lines.iter().enumerate() {
                let (copy, laid, may) = line_of(layer, line);
                let object = alike.get(copy).copied().unwrap_or(0);
                let whole = may && layer > 0 && path.role == Role::Support && laid > 0;
                let body = bodies.entry(object).or_insert_with(|| {
                    Some(Body {
                        object,
                        volume: 0.0,
                        laid: laid.saturating_sub(1),
                        keeps_off: objects[object].keeps_off,
                    })
                });
                match body {
                    Some(body) if whole => body.volume += path.volume_mm3() * flow,
                    _ => *body = None,
                }
            }
            (bodies.into_values().flatten())
                .filter(|body| objects[body.object].body)
                .collect()
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(list: &[(Kind, f64)]) -> Vec<Part> {
        (list.iter())
            .map(|&(kind, volume)| Part { kind, volume })
            .collect()
    }

    #[test]
    fn the_smallest_part_that_is_enough_is_taken_by_kind() {
        use Kind::{BeforeWalls, Other, Own, Support};
        for (list, need, expected) in [
            // The smallest that is enough, else the largest and then again.
            (&[(Own, 50.0), (Own, 20.0), (Own, 30.0)][..], 25.0, &[2][..]),
            (&[(Own, 10.0), (Own, 20.0), (Own, 12.0)], 30.0, &[1, 0]),
            // Supports first, the tool's own ahead of its walls last.
            (
                &[(BeforeWalls, 50.0), (Own, 20.0), (Support, 20.0)],
                45.0,
                &[2, 1, 0],
            ),
            // Another tool's only where all together are enough.
            (&[(Other, 10.0), (Own, 10.0)], 25.0, &[1]),
            (&[(Other, 15.0), (Own, 10.0)], 25.0, &[1, 0]),
            // Nor where what comes after it is enough without it.
            (&[(Other, 5.0), (BeforeWalls, 30.0)], 25.0, &[1]),
            (&[], 25.0, &[]),
        ] {
            assert_eq!(chosen(&parts(list), need), expected, "{list:?}");
        }
    }

    const PLATE: &str = r##"{"layer_height": "0.2", "initial_layer_print_height": "0.2",
        "enable_prime_tower": "0", "skirt_loops": "0", "filament_colour": ["#FF0000", "#00FF00"],
        "filament_diameter": ["1.75", "1.75"], "nozzle_diameter": ["0.4", "0.4"],
        "filament_type": ["PLA", "PLA"], "nozzle_temperature": ["220", "220"],
        "nozzle_temperature_range_low": ["190", "190"],
        "nozzle_temperature_range_high": ["240", "240"],
        "single_extruder_multi_material": "0", "toolchange_prime_in_model": "1",
        "flush_into_infill": "1", "prime_volume": "1", "exclude_object": "0"}"##;

    fn with(more: &str) -> String {
        PLATE.replacen('{', &format!("{{{more}"), 1)
    }

    #[test]
    fn only_a_tool_changer_without_a_tower_that_is_asked_to_does() {
        let of = |more: &str, filaments: &[usize], tower: bool| {
            // The last of a key twice is taken.
            let mut set = Settings::from_json(PLATE).unwrap();
            set.overlay(&Settings::from_json(&format!("{{{more}}}")).unwrap());
            State::of(&set, &[], filaments, tower).unwrap()
        };
        let state = of("", &[1, 2], false).unwrap();
        assert!(state.active() && !state.own_copy_only && !state.first_use_primed);
        assert_eq!(state.need, 1.0);
        assert!(of("", &[1, 2], true).is_none() && of("", &[2], false).is_none());
        assert!(of("", &[1, 3], false).is_none());
        for off in [
            r#""toolchange_prime_in_model": "0""#,
            r#""single_extruder_multi_material": "1""#,
            r#""prime_volume": "0""#,
            r#""flush_into_infill": "0""#,
        ] {
            assert!(of(off, &[1, 2], false).is_none(), "{off}");
        }
        for (not, why) in [
            (r#""print_sequence": "by object""#, "by object"),
            (r#""spiral_mode": "1""#, "spiral vase"),
            (r#""timelapse_type": "1""#, "smooth timelapse"),
        ] {
            let state = of(not, &[1, 2], false).unwrap();
            assert!(!state.active() && state.refused().unwrap().contains(why));
        }
    }

    #[test]
    fn filaments_of_one_kind_print_parts_of_each_other() {
        let each = |more: &str| {
            let mut set = Settings::from_json(PLATE).unwrap();
            set.overlay(&Settings::from_json(&format!("{{{more}}}")).unwrap());
            Kinds::of(&set).unwrap().prime_each_other(0, 1)
        };
        assert!(each(r#""nozzle_temperature": ["220", "230"]"#));
        // A range that is not set limits nothing.
        assert!(each(
            r#""nozzle_temperature": ["220", "300"], "nozzle_temperature_range_low": ["0", "0"]"#
        ));
        for not in [
            r#""filament_type": ["PLA", "PETG"]"#,
            r#""filament_soluble": ["0", "1"]"#,
            r#""filament_is_support": ["1", "0"]"#,
            r#""nozzle_diameter": ["0.4", "0.6"]"#,
            r#""nozzle_temperature": ["220", "250"]"#,
        ] {
            assert!(!each(not), "{not}");
        }
    }

    /// The sparse fill of a layer in the turn it is laid: for each filament,
    /// from 1, whether it lays fill ahead of its first wall, and how much of
    /// each cube's fill it lays at all.
    fn laid(process: &str) -> Vec<(usize, bool, [f64; 2])> {
        const SECOND: [(&str, &str); 3] = [
            ("wall_filament", "2"),
            ("sparse_infill_filament", "2"),
            ("solid_infill_filament", "2"),
        ];
        let sliced =
            crate::regions::tests::two_cubes(&[], &SECOND, Vec::new(), Vec::new(), process);
        let mut out: Vec<(usize, bool, [f64; 2])> = Vec::new();
        for entry in sliced.entries.iter().filter(|entry| entry.layer == 20) {
            let filament = sliced.slots[entry.filament];
            let walls = &sliced.walls_by[entry.filament][20].loops;
            if out.last().is_none_or(|own| own.0 != filament) {
                out.push((filament, walls.is_empty(), [0.0; 2]));
            }
            let own = out.last_mut().unwrap();
            for path in &sliced.fills_by[entry.filament][20] {
                let Some(at) = path
                    .points
                    .first()
                    .filter(|_| path.role == Role::SparseInfill)
                else {
                    continue;
                };
                own.2[usize::from(edge_geom::unscaled(at.x) > 12.0)] += path.volume_mm3();
            }
        }
        out
    }

    #[test]
    fn a_tool_lays_fill_before_its_walls() {
        let plain = laid(&with(r#""a": "0", "#).replace(
            r#""toolchange_prime_in_model": "1""#,
            r#""toolchange_prime_in_model": "0""#,
        ));
        assert_eq!(plain.len(), 2);
        assert!(plain.iter().all(|own| !own.1), "{plain:?}");
        let primed = laid(PLATE);
        assert_eq!(primed.len(), 2);
        // The second of the layer is changed to: it lays fill first, and as
        // much is laid in all.
        assert!(!primed[0].1 && primed[1].1, "{primed:?}");
        let all =
            |laid: &[(usize, bool, [f64; 2])]| -> f64 { laid.iter().flat_map(|own| own.2).sum() };
        assert!((all(&plain) - all(&primed)).abs() < 1e-9);
        // With "Exclude objects" only in the cube it starts in.
        let own = laid(&PLATE.replace(r#""exclude_object": "0""#, r#""exclude_object": "1""#));
        let (second, mine) = (own[1].2, own[1].0 - 1);
        assert!(
            own[1].1 && second[mine] > 0.0 && second[1 - mine] == 0.0,
            "{own:?}"
        );
    }
}
