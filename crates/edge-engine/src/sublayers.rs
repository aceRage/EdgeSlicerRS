//! A layer in a mixed filament laid as one thinner layer for each filament the
//! mix is made of (`enable_mixed_color_sublayer`; MixedSublayer.cpp, the Ratio
//! passes of PrintObjectSlice.cpp `build_local_z_plan`), or as several that go
//! through them in turn (`dithering_local_z_mode`, its Subdivide passes).
//!
//! Every line is laid once in each filament, at that filament's own height in
//! the layer and with its share of the plastic, so that the filaments lie
//! over each other within the layer. How thick each is comes from
//! [`edge_config::mixed::share_out`]; here it is settled what is laid so and
//! where the layers' thinner ones come in the order of the plate.
//!
//! Split in turns ([`edge_config::mixed::Mixed::split_up`]), only the walls are
//! thinner, and the fill is laid whole in the filament whose turn the layer is,
//! unless `dithering_local_z_infill` has it split too. The first layer is
//! always whole: there the reference splits it as well, and lays the first
//! lines on the bed as thin as 0.04 mm.
//!
//! What is laid so is as in the reference: what is painted in the mix, a part
//! in a gradient (not where that is split in turns), and any part in a mix where
//! `dithering_local_z_whole_objects` is on. Not so: within a layer nothing is
//! laid lower than what is there already (the reference takes the passes of
//! two mixes in the order that changes filament least, whatever their
//! heights), and the tool goes on from the last pass, where with a prime tower
//! the reference first goes back to the tool it had planned.
//!
//! What a wider nozzle lays several layers of together ([`crate::slabs`]) has
//! its passes in the slab, on the layer that is laid on ([`Banded`];
//! PrintObjectSlice.cpp `adapt_local_z_ratio_plan_to_merge_bands`). That is for
//! mixes laid by their shares: one that goes through its filaments in turn is
//! not laid in slabs, unless the layers are too thin for its nozzle
//! ([`Asked::leave_out`]).

use std::collections::{BTreeMap, BTreeSet};

use edge_config::Settings;
use edge_config::mixed::{Mixed, Owed, Part, Pass, Splitting, Turn, Way, share_band, share_out};
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Role};
use edge_geom::{ExPolygon, Point2};

use crate::Failure;
use crate::features::Features;
use crate::mixed::{Cut, Runs};
use crate::regions::Regions;
use crate::slabs::OfPlate;

const EPSILON: f64 = 1e-4;

/// How a layer shows more than this of what is laid in a mix, in mm², for its
/// filaments to go in the order Bambu Studio has them.
const SHOWS: f64 = 1.0;

/// Where in its layer something thinner than the layer is laid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rise {
    /// How far its top is under the layer's, in mm: down to the top of the
    /// layer below, where it is of a slab ([`Banded`]).
    pub(crate) under: f64,
    /// How thick it is, in mm.
    pub(crate) height: f64,
}

/// Each slot's layers that are laid thinner, by slot and by layer; a slot that
/// has none isn't there.
pub(crate) type Rises = BTreeMap<usize, Vec<Option<Rise>>>;

/// Which mixed filaments are to be laid in thinner layers.
#[derive(Clone, Debug, Default)]
pub(crate) struct Asked {
    /// Their numbers.
    rows: BTreeSet<usize>,
    /// How those that go through their filaments in turn are split.
    in_turn: BTreeMap<usize, Splitting>,
    /// Whether the fill of those is split too.
    fill: bool,
    /// Whether whole parts are, and not just what is painted.
    whole: bool,
    /// The thinnest layer of each loaded filament, from the first, in mm.
    thinnest: Vec<f64>,
}

impl Asked {
    /// What the plate asks of the mixes in `used`.
    pub(crate) fn of(settings: &Settings, mixed: &Mixed, used: &[usize]) -> Result<Self, Failure> {
        let on = |key: &str| Ok::<_, Failure>(settings.flag(key)?.unwrap_or(false));
        let shared = on("enable_mixed_color_sublayer")?;
        let split = on("dithering_local_z_mode")?;
        let mut rows: BTreeSet<usize> = (used.iter().copied())
            .filter(|number| mixed.way(*number, shared, split) == Way::Shared)
            .filter(|number| !mixed.shares(*number, None).is_empty() || mixed.is_gradient(*number))
            .collect();
        let bound = |key: &str, usual: f64| Ok::<_, Failure>(settings.float(key)?.unwrap_or(usual));
        let splitting = Splitting {
            least: bound("mixed_filament_height_lower_bound", 0.04)?,
            most: bound("mixed_filament_height_upper_bound", 0.16)?,
            asked: [
                bound("mixed_color_layer_height_a", 0.0)?,
                bound("mixed_color_layer_height_b", 0.0)?,
            ],
            direct: on("dithering_local_z_direct_multicolor")?,
        };
        let in_turn: BTreeMap<usize, Splitting> = (used.iter().copied())
            .filter(|number| mixed.way(*number, shared, split) == Way::Split)
            .filter(|number| {
                mixed
                    .row(*number)
                    .is_some_and(edge_config::mixed::Row::splits)
            })
            .map(|number| (number, splitting))
            .collect();
        rows.extend(in_turn.keys());
        if rows.is_empty() {
            return Ok(Self::default());
        }
        let lower = splitting.least.max(0.01);
        let thinnest = (1..=mixed.loaded())
            .map(|filament| {
                crate::nozzle_process::lowest_layer(settings, filament)
                    .map(|lowest| lowest.max(lower))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            rows,
            in_turn,
            fill: on("dithering_local_z_infill")?,
            whole: on("dithering_local_z_whole_objects")?,
            thinnest,
        })
    }

    pub(crate) fn rows(&self) -> &BTreeSet<usize> {
        &self.rows
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether what is painted in filament `number` is laid so.
    pub(crate) fn paint(&self, number: usize) -> bool {
        self.rows.contains(&number)
    }

    /// Whether mix `number` is laid by the share each filament has of it.
    pub(crate) fn shared(&self, number: usize) -> bool {
        self.rows.contains(&number) && !self.in_turn.contains_key(&number)
    }

    /// Takes out the mixes that go through their filaments in turn on a nozzle
    /// that is wider than another of the plate and takes several layers
    /// together because each alone is too thin for it: whole slabs take turns
    /// there. The reference splits each of those layers all the same, into
    /// lines far under the least height of the nozzle. Gives the numbers of
    /// those left out; `heights` are the layer heights of the plate's objects.
    pub(crate) fn leave_out(
        &mut self,
        settings: &Settings,
        mixed: &Mixed,
        plate: &crate::nozzle_process::OnPlate,
        heights: &[f64],
    ) -> Result<BTreeSet<usize>, Failure> {
        let mut out = BTreeSet::new();
        if self.in_turn.is_empty() || !crate::nozzle_process::two_sizes(settings, &plate.used)? {
            return Ok(out);
        }
        for number in self.in_turn.keys() {
            let made_of = mixed.made_of(*number);
            for height in heights {
                let laid = crate::nozzle_process::merging(settings, plate, &made_of, *height)?;
                let too_thin = (laid.iter().flatten())
                    .any(|laying| laying.size > 1 && laying.too_thin(*height));
                if too_thin {
                    out.insert(*number);
                }
            }
        }
        for number in &out {
            self.rows.remove(number);
            self.in_turn.remove(number);
        }
        Ok(out)
    }

    fn thinnest(&self, filament: usize) -> f64 {
        (filament.checked_sub(1))
            .and_then(|at| self.thinnest.get(at))
            .copied()
            .unwrap_or(0.0)
    }

    /// Whether region `key` is laid so where it is in filament `number`: its
    /// walls and its solid fill are in it, unless it is painted
    /// (`region_walls_only_on_mixed_row`).
    pub(crate) fn region(
        &self,
        mixed: &Mixed,
        regions: &Regions,
        key: usize,
        number: usize,
    ) -> bool {
        if !self.rows.contains(&number) {
            return false;
        }
        if regions.is_painted(key) {
            return regions.mix(key) == Some(number);
        }
        self.lays(mixed, number, &regions.laid(key))
    }

    /// Whether what is printed in `features` and not painted is laid so in
    /// filament `number`.
    fn lays(&self, mixed: &Mixed, number: usize, features: &Features) -> bool {
        let gradient = mixed.is_gradient(number) && !self.in_turn.contains_key(&number);
        self.rows.contains(&number)
            && (self.whole || gradient)
            && features.wall == number
            && features.fill()[1] == number
    }
}

/// The objects of a plate that have thinner layers. They are not contoured
/// in height (PrintObject.cpp `need_z_contouring`: the two would share out
/// one layer's height twice).
#[derive(Clone, Debug, Default)]
pub(crate) struct Thinned {
    asked: Asked,
    mixed: Mixed,
    /// The places of those a mix that is laid so is painted on.
    painted: BTreeSet<usize>,
}

impl Thinned {
    pub(crate) fn new(asked: &Asked, mixed: &Mixed, painted: &[edge_3mf::Painted]) -> Self {
        let on = |object: &&edge_3mf::Painted| {
            (object.facets.iter()).any(|facet| asked.paint(usize::from(facet.filament)))
        };
        Self {
            asked: asked.clone(),
            mixed: mixed.clone(),
            painted: (painted.iter().filter(on))
                .map(|object| object.object.unwrap_or(0))
                .collect(),
        }
    }

    /// Whether paint on the object at `place` is laid so.
    pub(crate) fn painted(&self, place: usize) -> bool {
        self.painted.contains(&place)
    }

    /// Whether what prints in `features` is laid so.
    pub(crate) fn lays(&self, features: &Features) -> bool {
        self.asked.lays(&self.mixed, features.wall, features)
    }
}

/// What of a slab is laid in passes: one of the pieces a layer that slabs end
/// on is made of.
struct Piece {
    /// How high it is.
    height: f64,
    area: Vec<ExPolygon>,
    /// None where it goes by whole turns: a slab on the bed, which is the
    /// first layer.
    passes: Option<Vec<Pass>>,
}

/// The pieces of the layers of one mix on one object that a slab of it ends on
/// or goes through; none for a layer that is laid as it is sliced.
type Banded = Vec<Option<Vec<Piece>>>;

/// How a line is laid: the passes, how high it is all in all, and the how
/// manieth of the pieces of its layer it is in.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Laid<'a> {
    pub(crate) passes: &'a [Pass],
    pub(crate) height: f64,
    pub(crate) piece: usize,
}

/// What each layer is laid in, none where it goes by whole turns.
type Plan = Vec<Option<Vec<Pass>>>;

/// The thinner layers of each mix, object by object.
pub(crate) struct Sublayers<'a> {
    asked: &'a Asked,
    mixed: &'a Mixed,
    /// By mix and by object.
    plans: BTreeMap<(usize, Option<usize>), Plan>,
    /// The same of what is laid in slabs.
    banded: BTreeMap<(usize, Option<usize>), Banded>,
    /// What is to be said of those.
    pub(crate) notes: Vec<String>,
}

/// The slots of a plate, for [`Sublayers::new`].
pub(crate) struct Slots<'a> {
    pub keys: &'a [usize],
    /// What each covers of the layers; the whole of each where there are none.
    pub shares: &'a [Vec<Vec<ExPolygon>>],
    /// The whole of each layer.
    pub outlines: &'a [&'a [ExPolygon]],
    /// What each lays several layers of together.
    pub slabs: &'a OfPlate,
}

impl<'a> Sublayers<'a> {
    /// Works them out for the slots of a plate, the layers as thick as `cut`
    /// says.
    pub(crate) fn new(
        asked: &'a Asked,
        mixed: &'a Mixed,
        regions: &Regions,
        of: &Slots<'_>,
        cut: &Cut<'_>,
    ) -> Result<Self, Failure> {
        let Slots {
            keys,
            shares,
            outlines,
            slabs,
        } = *of;
        let heights = cut.heights;
        let mut zones = Vec::new();
        for number in &asked.rows {
            let mut slots: BTreeMap<Option<usize>, Vec<usize>> = BTreeMap::new();
            for (slot, key) in keys.iter().enumerate() {
                if asked.region(mixed, regions, *key, *number) {
                    slots.entry(regions.home(*key)).or_default().push(slot);
                }
            }
            for (home, slots) in slots {
                let on = |layer: usize| -> Vec<ExPolygon> {
                    (slots.iter())
                        .flat_map(|slot| match shares.get(*slot) {
                            Some(own) => own[layer].as_slice(),
                            None => outlines[layer],
                        })
                        .cloned()
                        .collect()
                };
                let areas: Vec<Vec<ExPolygon>> = (0..heights.len()).map(on).collect();
                zones.push((*number, home, areas, slots));
            }
        }
        let mut plans = BTreeMap::new();
        let mut banded = BTreeMap::new();
        let mut notes = Vec::new();
        for (number, home, areas, slots) in &zones {
            let runs = match mixed.row(*number) {
                Some(row) if row.each_part => cut.runs(*home, |layer| !areas[layer].is_empty()),
                _ => Runs::default(),
            };
            let plan = match asked.in_turn.get(number) {
                Some(how) => {
                    let alone = |layer: usize| {
                        !(zones.iter()).any(|(other, its, areas, _)| {
                            other != number && its == home && !areas[layer].is_empty()
                        })
                    };
                    plan_in_turn(mixed, *number, how, areas, heights, &runs, alone)
                }
                None => {
                    let own = Shared::of(asked, mixed, *number, areas, outlines, &runs);
                    if let Some(own) = &own
                        && slots.iter().any(|slot| slabs.takes_part(*slot))
                    {
                        let mut told = Told::default();
                        banded.insert(
                            (*number, *home),
                            own.banded(slots, slabs, heights, &mut told)?,
                        );
                        notes.extend(told.notes(mixed, *number));
                    }
                    own.map(|own| own.plan(heights)).transpose()?
                }
            };
            if let Some(plan) = plan {
                plans.insert((*number, *home), plan);
            }
        }
        Ok(Self {
            asked,
            mixed,
            plans,
            banded,
            notes,
        })
    }

    /// What a line at `point` of layer `layer` of region `key` is laid in where
    /// it is in filament `number`, from the bottom up; none where it goes by
    /// whole turns. The layer is `height` thick.
    pub(crate) fn at(
        &self,
        regions: &Regions,
        key: usize,
        number: usize,
        (layer, height): (usize, f64),
        point: Option<Point2>,
    ) -> Option<Laid<'_>> {
        if self.plans.is_empty() || !self.asked.region(self.mixed, regions, key, number) {
            return None;
        }
        let of = (number, regions.home(key));
        if let Some(Some(pieces)) = self.banded.get(&of).and_then(|own| own.get(layer)) {
            let holds = |piece: &Piece| {
                point.is_some_and(|point| {
                    (piece.area.iter()).any(|area| crate::support_bridges::holds(area, point))
                })
            };
            let at = match pieces.len() {
                1 => 0,
                // The highest first: the lowest may be what is beside them. A
                // line that begins on the very edge is of the highest too.
                _ => (pieces.iter().rposition(holds)).or(pieces.len().checked_sub(1))?,
            };
            let piece = &pieces[at];
            return Some(Laid {
                passes: piece.passes.as_deref()?,
                height: piece.height,
                piece: at,
            });
        }
        let plan = self.plans.get(&of)?;
        Some(Laid {
            passes: plan.get(layer)?.as_deref()?,
            height,
            piece: 0,
        })
    }

    /// The filaments the walls of region `key` are laid in on layer `layer`,
    /// lowest number first, or on the one the slab it is in is laid on; none
    /// where they are not laid in slabs of a mix.
    pub(crate) fn of_slab(&self, regions: &Regions, key: usize, layer: usize) -> Vec<usize> {
        let number = regions.laid(key).wall;
        let Some(own) = self.banded.get(&(number, regions.home(key))) else {
            return Vec::new();
        };
        if !self.asked.region(self.mixed, regions, key, number) {
            return Vec::new();
        }
        let laid = (own.iter().skip(layer))
            .map_while(Option::as_ref)
            .find(|pieces| !pieces.is_empty());
        let mut filaments: Vec<usize> = (laid.into_iter().flatten())
            .flat_map(|piece| piece.passes.iter().flatten())
            .map(|pass| pass.filament)
            .collect();
        filaments.sort_unstable();
        filaments.dedup();
        filaments
    }

    /// Whether fill in filament `number` is laid in the layers its walls are.
    pub(crate) fn fills(&self, number: usize) -> bool {
        self.asked.fill || !self.asked.in_turn.contains_key(&number)
    }
}

/// The first and the last layer something is on.
fn ends(areas: &[Vec<ExPolygon>]) -> Option<(usize, usize)> {
    let first = areas.iter().position(|own| !own.is_empty())?;
    let last = areas.iter().rposition(|own| !own.is_empty())?;
    Some((first, last))
}

/// How far up a gradient from layer `first` to layer `last` the middle of layer
/// `layer` is.
fn up(layer: usize, (first, last): (usize, usize)) -> f64 {
    (2.0 * (layer - first) as f64 + 1.0) / (2.0 * (last - first + 1) as f64)
}

/// The thinner layers of every layer of a mix whose filaments go in turn, none
/// where a layer is whole. `alone` says on which layers no other mix of its
/// object is laid in thinner ones.
fn plan_in_turn(
    mixed: &Mixed,
    number: usize,
    how: &Splitting,
    areas: &[Vec<ExPolygon>],
    heights: &[f64],
    runs: &Runs,
    alone: impl Fn(usize) -> bool,
) -> Option<Plan> {
    let (first, last) = ends(areas)?;
    let gradient = mixed.is_gradient(number);
    let mut turn = Turn::default();
    let mut plan: Plan = vec![None; heights.len()];
    for layer in first..=last {
        if areas[layer].is_empty() {
            turn = Turn::default();
            continue;
        }
        let up = gradient.then(|| up(layer, runs.at(layer, (first, last))));
        let passes = mixed.split_up(number, how, heights[layer], up, alone(layer), &mut turn);
        // The first one is only counted.
        if layer > 0 && passes.len() > 1 {
            plan[layer] = Some(passes);
        }
    }
    plan.iter().any(Option::is_some).then_some(plan)
}

/// One mix on one object, laid by the share each of its filaments has.
struct Shared<'a> {
    asked: &'a Asked,
    mixed: &'a Mixed,
    number: usize,
    /// Whether its filaments are always in the order of their numbers.
    in_order: bool,
    /// The first and the last layer it is on.
    ends: (usize, usize),
    areas: &'a [Vec<ExPolygon>],
    outlines: &'a [&'a [ExPolygon]],
    runs: &'a Runs,
}

impl<'a> Shared<'a> {
    /// None where it has no layer.
    fn of(
        asked: &'a Asked,
        mixed: &'a Mixed,
        number: usize,
        areas: &'a [Vec<ExPolygon>],
        outlines: &'a [&'a [ExPolygon]],
        runs: &'a Runs,
    ) -> Option<Self> {
        Some(Self {
            asked,
            mixed,
            number,
            in_order: mixed.row(number)?.in_order,
            ends: ends(areas)?,
            areas,
            outlines,
            runs,
        })
    }

    /// What layer `layer` is to be made of.
    fn parts(&self, layer: usize) -> Vec<Part> {
        let gradient = self.mixed.is_gradient(self.number);
        let up = gradient.then(|| up(layer, self.runs.at(layer, self.ends)));
        (self.mixed.shares(self.number, up).into_iter())
            .map(|(filament, share)| Part {
                filament,
                share,
                thinnest: self.asked.thinnest(filament),
            })
            .collect()
    }

    /// Whether the filaments of layer `layer` go in the order Bambu Studio has,
    /// which puts the same one on top of every such layer: where it can be
    /// seen from above.
    fn ascending(&self, layer: usize) -> Result<bool, Failure> {
        if self.in_order {
            return Ok(true);
        }
        let over: &[ExPolygon] = self.outlines.get(layer + 1).copied().unwrap_or(&[]);
        let shows = edge_clip::difference(&self.areas[layer], over)
            .map_err(|error| Failure::from(error.to_string()))?;
        Ok(shows.iter().map(ExPolygon::area_mm2).sum::<f64>() > SHOWS)
    }

    /// Whether what is owed begins anew at `layer`.
    fn begins(&self, layer: usize) -> bool {
        layer == 1 || self.areas[layer - 1].is_empty()
    }

    /// The layers it is on but the first of all, which has to hold on to the
    /// bed and is never split.
    fn layers(&self) -> impl Iterator<Item = usize> + '_ {
        (self.ends.0.max(1)..=self.ends.1).filter(|layer| !self.areas[*layer].is_empty())
    }

    /// The passes of every layer, one alone where the layer is too thin to be
    /// split.
    ///
    /// It goes by this though none of its layers is thick enough to be split:
    /// each is then laid in the filament that is owed most, and a gradient runs
    /// from the first of these layers to the last, not over the whole object as
    /// one that has no plan does (`gradient_t_for_row`).
    fn plan(&self, heights: &[f64]) -> Result<Plan, Failure> {
        let mut owed = Owed::default();
        let mut plan: Plan = vec![None; heights.len()];
        for layer in self.layers() {
            if self.begins(layer) {
                owed = Owed::default();
            }
            let parts = self.parts(layer);
            let passes = share_out(&parts, heights[layer], self.ascending(layer)?, &mut owed);
            if !passes.is_empty() {
                plan[layer] = Some(passes);
            }
        }
        Ok(plan)
    }

    /// The pieces of the layers of `slots` that slabs end on or go through.
    /// What is owed is kept apart for each height, as there.
    fn banded(
        &self,
        slots: &[usize],
        slabs: &OfPlate,
        heights: &[f64],
        told: &mut Told,
    ) -> Result<Banded, Failure> {
        let mut owed: BTreeMap<i64, Owed> = BTreeMap::new();
        let mut banded: Banded = heights.iter().map(|_| None).collect();
        let of = |height: f64| (height / EPSILON).round() as i64;
        // A slab on the bed has the first layer in it.
        for (layer, own) in banded.iter_mut().enumerate() {
            if self.areas[layer].is_empty() {
                continue;
            }
            if layer < 2 || self.areas[layer - 1].is_empty() {
                owed.clear();
            }
            let laid = || slots.iter().filter_map(|slot| slabs.at(*slot, layer));
            let several = |slab: &crate::slabs::Slab| slab.bottom < slab.top;
            if !laid().any(|own| own.slabs.is_empty() || own.slabs.iter().any(several)) {
                continue;
            }
            // By height, and whether it lies on the bed.
            let mut pieces: BTreeMap<(i64, bool), Piece> = BTreeMap::new();
            for slab in laid().flat_map(|own| &own.slabs) {
                let on_bed = slab.bottom == 0;
                (pieces.entry((of(slab.height), on_bed)))
                    .or_insert_with(|| Piece {
                        height: slab.height,
                        area: Vec::new(),
                        passes: None,
                    })
                    .area
                    .extend(slab.area.iter().cloned());
            }
            // Beside them, what another region of it lays layer by layer: all
            // that is in none of them.
            if slots.iter().any(|slot| slabs.at(*slot, layer).is_none()) {
                (pieces.entry((of(heights[layer]), layer == 0))).or_insert_with(|| Piece {
                    height: heights[layer],
                    area: self.areas[layer].clone(),
                    passes: None,
                });
            }
            let parts = self.parts(layer);
            let ascending = self.ascending(layer)?;
            for ((height, on_bed), piece) in &mut pieces {
                if *on_bed {
                    continue;
                }
                let under = piece.height - heights[layer];
                let owed = owed.entry(*height).or_default();
                let band = share_band(&parts, piece.height, under, ascending, owed);
                if under > EPSILON {
                    told.whole += usize::from(parts.len() > 1 && band.passes.len() == 1);
                    told.turned += usize::from(band.turned && ascending);
                    told.split += usize::from(band.passes.len() > 1);
                }
                piece.passes = Some(band.passes).filter(|passes| !passes.is_empty());
            }
            *own = Some(pieces.into_values().collect());
        }
        Ok(banded)
    }
}

/// How many slabs of a mix are laid how (`MixedRatioMergeStats`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Told {
    split: usize,
    whole: usize,
    turned: usize,
}

impl Told {
    /// What PrintObject.cpp `make_perimeters` says of them.
    fn notes(self, mixed: &Mixed, number: usize) -> Vec<String> {
        let name = crate::mixed::called(mixed, number);
        let mut notes = Vec::new();
        if self.whole > 0 {
            notes.push(format!(
                "{name}: {} of the {} slabs its nozzle lays several layers of together are in one \
                 filament each: no thinner layer of the mix is thick enough to reach above the \
                 layers under the slab's top one",
                self.whole,
                self.whole + self.split
            ));
        }
        if self.turned > 0 {
            notes.push(format!(
                "{name}: on {} slabs of several layers its filaments could not be laid in the \
                 order of their numbers, so the colour on top may differ there: the first thinner \
                 layer has to reach above the layers under the slab's top one",
                self.turned
            ));
        }
        notes
    }
}

/// What the thinner layers cost on a printer whose filaments share a nozzle,
/// for each mix, where `layers` layers are laid so
/// (Print.cpp `validate_mixed_color_sublayer`; without the changes back to the
/// planned tool the reference has to count).
pub(crate) fn cost(
    settings: &Settings,
    mixed: &Mixed,
    asked: &Asked,
    layers: usize,
) -> Result<Vec<String>, Failure> {
    let one = (settings.texts("nozzle_diameter")).is_none_or(|own| own.len() == 1)
        || settings.flag("single_extruder_multi_material")? == Some(true);
    let mut said = Vec::new();
    if !one || layers == 0 {
        return Ok(said);
    }
    let matrix = settings.floats("flush_volumes_matrix")?.unwrap_or_default();
    let times = (settings.floats("flush_multiplier")?.unwrap_or_default())
        .first()
        .copied()
        .flatten()
        .unwrap_or(1.0);
    for number in asked
        .rows
        .iter()
        .filter(|own| !asked.in_turn.contains_key(own))
    {
        let parts = mixed.made_of(*number);
        let Some(row) = mixed.row(*number).filter(|_| parts.len() > 1) else {
            continue;
        };
        let per_layer = if row.in_order {
            parts.len()
        } else {
            parts.len() - 1
        };
        let pairs: Vec<f64> = (parts.iter())
            .flat_map(|from| parts.iter().map(move |to| (*from, *to)))
            .filter(|(from, to)| from != to)
            .filter_map(|(from, to)| {
                matrix
                    .get((from - 1) * mixed.loaded() + to - 1)
                    .copied()
                    .flatten()
            })
            .collect();
        let changes = per_layer * layers;
        let each = pairs.iter().sum::<f64>() / pairs.len().max(1) as f64 * times;
        said.push(format!(
            "Mixed filament {number} prints a sub-layer per filament on a single-nozzle printer: \
             up to about {changes} extra filament changes ({per_layer} per layer) and {:.0} mm3 \
             of flush. Expect a much longer print.",
            each * changes as f64
        ));
    }
    Ok(said)
}

/// A filament, and the how manieth of a layer's thinner ones in it.
pub(crate) type Nth = (usize, usize);

/// How far apart the numbers in [`Nth`] of a layer's pieces are: a filament has
/// far fewer passes in any. They are kept apart because slabs of two heights
/// may end on one layer.
const PIECE: usize = 1 << 16;

/// Where each of the passes of `laid` lies in its layer, or under it.
pub(crate) fn rises(laid: &Laid<'_>) -> impl Iterator<Item = (Nth, Rise)> {
    let (passes, first) = (laid.passes, laid.piece * PIECE);
    let all: f64 = passes.iter().map(|pass| pass.height).sum();
    let mut under = all;
    passes.iter().enumerate().map(move |(at, pass)| {
        under -= pass.height;
        let rise = Rise {
            under: if at + 1 == passes.len() { 0.0 } else { under },
            height: pass.height,
        };
        let before = passes[..at]
            .iter()
            .filter(|own| own.filament == pass.filament);
        ((pass.filament, first + before.count()), rise)
    })
}

/// A line as each pass lays it: `share` of it, or nothing. What is not of its
/// layer's thickness goes whole in the last one: ironing, which lays next to
/// nothing (as there), and fill of several layers taken together, which hangs
/// over the ones under it (the reference cuts it up among the passes too).
pub(crate) fn path_in(
    path: &ExtrusionPath,
    share: f64,
    is_last: bool,
    layer_height: f64,
) -> Option<ExtrusionPath> {
    let several = path.flow.height > layer_height * 1.01
        && (path.flow.width - path.flow.height).abs() > 1e-9
        && matches!(path.role, Role::SparseInfill | Role::SolidInfill);
    if path.role == Role::Ironing || several {
        return is_last.then(|| path.clone());
    }
    Some(ExtrusionPath {
        flow: path.flow.shared(share),
        ..path.clone()
    })
}

/// A wall as a pass that lays `share` of it has it.
pub(crate) fn loop_in(wall: &ExtrusionLoop, share: f64) -> ExtrusionLoop {
    ExtrusionLoop {
        flow: wall.flow.shared(share),
        ..wall.clone()
    }
}

/// What is laid at one height of a layer: how far under its top, in tenths of
/// a micron, and the tools it takes.
pub(crate) type Step = (i64, Vec<usize>);

/// How far under a layer's top something is laid, for [`Step`].
pub(crate) fn level(rise: Option<Rise>) -> i64 {
    rise.map_or(0, |rise| (rise.under / EPSILON).round() as i64)
}

/// Each layer's turns, what lies lowest first: every step's tools, from the one
/// in hand, and where that leaves a choice ending with one the next step goes on
/// with. `steps` has every layer's from the bottom up, the last one the
/// layer's own top; a layer of that alone takes its tools as `solve` has them
/// after all that were laid before. The first layer keeps `first`.
pub(crate) fn turns(
    first: &[usize],
    steps: &[Vec<Step>],
    set: impl Fn(usize, &[usize]) -> Option<Vec<usize>>,
    solve: impl Fn(&[usize], &[usize]) -> Vec<usize>,
) -> Vec<Vec<(i64, usize)>> {
    let mut laid = first.to_vec();
    let mut all = vec![first.iter().map(|tool| (0, *tool)).collect::<Vec<_>>()];
    for (layer, own) in steps.iter().enumerate().skip(1) {
        let over = steps.get(layer + 1);
        // As it always is where nothing here or on the layer over it is split.
        let plain = own.len() < 2 && over.is_none_or(|over| over.len() < 2);
        let mut turns = Vec::new();
        for (at, (level, tools)) in own.iter().enumerate() {
            let next = (own.get(at + 1))
                .or(over.and_then(|over| over.first()))
                .map_or(&[][..], |(_, tools)| tools.as_slice());
            // As far as the heights leave it, in the order the plate sets.
            if let Some(order) = set(layer, tools) {
                laid.extend(&order);
                turns.extend(order.into_iter().map(|tool| (*level, tool)));
                continue;
            }
            let mut order = solve(tools, &laid);
            // The one in hand comes first, unless it is all there is.
            let begins = usize::from(!laid.is_empty() && order.first() == laid.last());
            if !plain
                && let Some(goes_on) =
                    (order.iter().skip(begins)).position(|tool| next.contains(tool))
            {
                let tool = order.remove(begins + goes_on);
                order.push(tool);
            }
            laid.extend(&order);
            turns.extend(order.into_iter().map(|tool| (*level, tool)));
        }
        all.push(turns);
    }
    all
}

/// `tools` nozzle by nozzle, as a printer of two lays any layer
/// (`edge_group::reorder_for_extruders`): those of the nozzle in use first,
/// each nozzle's as `solve` has them from the filament it printed last, which
/// stays in it while the other prints.
pub(crate) fn by_nozzle(
    tools: &[usize],
    laid: &[usize],
    nozzle: impl Fn(usize) -> usize,
    solve: impl Fn(&[usize], Option<usize>) -> Vec<usize>,
) -> Vec<usize> {
    let mut on: BTreeMap<(bool, usize), Vec<usize>> = BTreeMap::new();
    let in_use = laid.last().map(|tool| nozzle(*tool));
    for tool in tools {
        let own = nozzle(*tool);
        on.entry((Some(own) != in_use, own))
            .or_default()
            .push(*tool);
    }
    (on.into_iter())
        .flat_map(|((_, own), tools)| {
            let last = laid.iter().rev().find(|tool| nozzle(**tool) == own);
            solve(&tools, last.copied())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::Point2;

    /// The mixes `row` has on a plate of 0.4 and 0.6 mm nozzles whose objects
    /// have layers of `heights`, and those of them that go by whole slabs.
    fn left_out(row: &str, set: &str, heights: &[f64]) -> (Vec<usize>, Vec<usize>) {
        let json = format!(
            r#"{{"filament_diameter": ["1.75", "1.75", "1.75", "1.75"],
                "nozzle_diameter": ["0.4", "0.4", "0.6", "0.6"],
                "min_layer_height": ["0.08", "0.08", "0.12", "0.12"],
                "max_layer_height": ["0.32", "0.32", "0.42", "0.42"],
                "{set}": "1", "mixed_filament_definitions": "{row}"}}"#
        );
        let settings = Settings::from_json(&json).unwrap();
        let mixed = Mixed::read(&settings).unwrap();
        let mut asked = Asked::of(&settings, &mixed, &[5, 6]).unwrap();
        let plate = crate::nozzle_process::OnPlate {
            used: vec![1, 2, 3, 4],
            walls: vec![1, 2, 3, 4],
        };
        let out = (asked.leave_out(&settings, &mixed, &plate, heights)).unwrap();
        (
            asked.rows().iter().copied().collect(),
            out.into_iter().collect(),
        )
    }

    /// Layers too thin for a wide nozzle, which it lays two at a time, are not
    /// split in turns; ones it can lay each on its own are, and so are those of
    /// the fine nozzles, and what is laid by shares, in its slabs.
    #[test]
    fn layers_too_thin_for_a_wide_nozzle_are_not_split_in_turns() {
        let turns = "dithering_local_z_mode";
        assert_eq!(left_out("3,4,1,50", turns, &[0.2]), (vec![5], vec![]));
        assert_eq!(left_out("3,4,1,50", turns, &[0.08]), (vec![], vec![5]));
        assert_eq!(left_out("3,4,1,50", turns, &[0.2, 0.08]).1, [5]);
        assert_eq!(left_out("1,2,1,50", turns, &[0.08]), (vec![5], vec![]));
        // Each mix for itself.
        let both = "3,4,1,50;1,2,1,50";
        assert_eq!(left_out(both, turns, &[0.08]), (vec![6], vec![5]));
        let shared = "enable_mixed_color_sublayer";
        assert_eq!(left_out(both, shared, &[0.08]), (vec![5, 6], vec![]));
    }

    fn turn(first: &[usize], steps: &[Vec<Step>]) -> Vec<Vec<(i64, usize)>> {
        turns(
            first,
            steps,
            |_, _| None,
            |tools, laid| {
                let mut order = tools.to_vec();
                if let Some(at) =
                    (laid.last()).and_then(|held| tools.iter().position(|tool| tool == held))
                {
                    order[..=at].rotate_right(1);
                }
                order
            },
        )
    }

    #[test]
    fn a_layers_lower_ones_come_first_and_a_tool_goes_on_in_the_next() {
        // Two filaments in turns under each other: one change a layer.
        let split = |low, high| vec![(1000, vec![low]), (0, vec![high])];
        let laid = turn(&[0], &[vec![(0, vec![0])], split(0, 1), split(1, 0)]);
        assert_eq!(
            laid,
            [
                vec![(0, 0)],
                vec![(1000, 0), (0, 1)],
                vec![(1000, 1), (0, 0)]
            ]
        );
        // Beside a part in tool 2: that goes with what ends at the layer's top,
        // and the layer ends with the one the next begins with.
        let split = |low, high| vec![(1000, vec![low]), (0, vec![high, 2])];
        let laid = turn(&[2], &[vec![(0, vec![2])], split(0, 1), split(1, 0)]);
        assert_eq!(laid[1], [(1000, 0), (0, 2), (0, 1)]);
        assert_eq!(laid[2], [(1000, 1), (0, 0), (0, 2)]);
    }

    /// Filaments 0 and 1 on one nozzle, 2 on the other: it comes last from the
    /// first and first from its own, and a nozzle goes on with what it holds.
    #[test]
    fn what_lies_at_one_height_goes_nozzle_by_nozzle() {
        let order = |laid: &[usize]| {
            by_nozzle(
                &[0, 1, 2],
                laid,
                |tool| tool / 2,
                |tools, last| {
                    let mut order = tools.to_vec();
                    order.sort_by_key(|tool| (Some(*tool) != last, *tool));
                    order
                },
            )
        };
        assert_eq!(order(&[]), [0, 1, 2]);
        assert_eq!(order(&[2, 1]), [1, 0, 2]);
        assert_eq!(order(&[0, 1, 2]), [2, 1, 0]);
    }

    /// The order a plate sets for its other layers holds among what lies at one
    /// height; what is lower still comes first.
    #[test]
    fn a_set_order_holds_at_each_height() {
        let steps = [
            vec![(0, vec![0])],
            vec![(1000, vec![1, 2]), (0, vec![0, 1, 2])],
        ];
        let falling = |layer: usize, tools: &[usize]| {
            (layer == 1).then(|| tools.iter().rev().copied().collect())
        };
        let laid = turns(&[0], &steps, falling, |tools, _| tools.to_vec());
        assert_eq!(laid[1], [(1000, 2), (1000, 1), (0, 2), (0, 1), (0, 0)]);
    }

    #[test]
    fn a_layers_passes_fill_it_from_the_bottom_up() {
        let pass = |filament, height| Pass { filament, height };
        let passes = [pass(2, 0.08), pass(1, 0.12)];
        let laid = Laid {
            passes: &passes,
            height: 0.2,
            piece: 0,
        };
        let lie: Vec<_> = rises(&laid).collect();
        assert_eq!([lie[0].0, lie[1].0], [(2, 0), (1, 0)]);
        assert!((lie[0].1.under - 0.12).abs() < 1e-12);
        assert_eq!(lie[1].1.under, 0.0);
        assert_eq!(level(Some(lie[0].1)), 1200);
        assert_eq!(level(None), 0);
    }

    #[test]
    fn fill_of_several_layers_and_ironing_are_laid_once() {
        let line = |role, height| ExtrusionPath {
            role,
            flow: edge_extrusion::Flow::new(0.45, height, 0.4).unwrap(),
            points: vec![Point2 { x: 0, y: 0 }, Point2 { x: 1_000_000, y: 0 }],
            in_turn: false,
            part: 0,
        };
        for (path, once) in [
            (line(Role::SparseInfill, 0.4), true),
            (line(Role::Ironing, 0.2), true),
            (line(Role::SparseInfill, 0.2), false),
            (line(Role::SolidInfill, 0.2), false),
        ] {
            let laid = [false, true]
                .map(|last| path_in(&path, 0.5, last, 0.2).map(|own| own.flow.mm3_per_mm()));
            let whole = path.flow.mm3_per_mm();
            let all: f64 = laid.iter().flatten().sum();
            assert!((all - whole).abs() < 1e-9, "{:?}", path.role);
            assert_eq!(laid[0].is_none(), once, "{:?}", path.role);
        }
    }
}
