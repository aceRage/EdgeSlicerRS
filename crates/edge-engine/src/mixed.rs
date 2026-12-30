//! Mixed filaments in a print ([`edge_config::mixed`]): two or more loaded
//! filaments laid in turns, a whole layer at a time, that look like one.
//!
//! What prints in a mixed filament is worked out as one region, with the
//! nozzle of the first filament it is made of, and each layer's lines are
//! given to the loaded filament whose turn it is once they are made
//! ([`crate::features::part_out`]). The tool order, the flushing, the prime
//! tower, the times and the amounts then come of them as of any filament's.
//!
//! What is painted in one is given over sooner, patch by patch: a patch
//! counts its layers from where it begins (PrintObjectSlice.cpp
//! `apply_mm_segmentation`, `mixed_filament_region_collapse`).

use std::collections::BTreeMap;

use edge_clip::ClipError;
use edge_config::mixed::{Mixed, Place, Turns as Taking, Way};
use edge_config::{ConfigError, Settings};
use edge_geom::{ExPolygon, unscaled};
use edge_paint::Share;

use crate::features::Features;

/// The highest number a filament of the plate has, a mixed one's included.
pub(crate) fn numbers(plate: &Settings) -> usize {
    let loaded = crate::regions::filaments_in(plate);
    Mixed::read(plate).map_or(loaded, |mixed| mixed.count().max(loaded))
}

/// The filaments of `features` as [`Features::used`] has them, with the part's
/// own where one of them is laid by a picture: what the picture leaves bare is
/// in that ([`crate::picture`]).
pub(crate) fn used_in(plate: &Settings, features: &Features) -> Vec<usize> {
    let mut used = features.used();
    let mixed = Mixed::read(plate).unwrap_or_default();
    let by_picture =
        |number: &usize| (mixed.row(*number)).is_some_and(|row| row.turns == Taking::Picture);
    if used.iter().any(by_picture) && !used.contains(&features.given()) {
        used.push(features.given());
        used.sort_unstable();
    }
    used
}

/// The loaded filaments that `filaments` are laid in, each once, lowest first.
pub(crate) fn loaded_of(
    plate: &Settings,
    filaments: impl IntoIterator<Item = usize>,
) -> Vec<usize> {
    made_of(&Mixed::read(plate).unwrap_or_default(), filaments)
}

/// [`loaded_of`], for a plate whose mixed filaments have been read: reading
/// them goes through all of its settings.
pub(crate) fn made_of(mixed: &Mixed, filaments: impl IntoIterator<Item = usize>) -> Vec<usize> {
    let mut loaded: Vec<usize> = (filaments.into_iter())
        .flat_map(|filament| mixed.made_of(filament))
        .collect();
    loaded.sort_unstable();
    loaded.dedup();
    loaded
}

/// The layers each solid part of an object is cut on, first and last, for a
/// gradient that starts over in every part (`MixedFilament::gradient_per_part`;
/// PrintObjectSlice.cpp `build_local_z_plan`, "Per-part gradient").
#[derive(Clone, Debug, Default)]
pub(crate) struct Runs(Vec<(usize, usize)>);

impl Runs {
    /// Of parts that reach from one height to another each, on layers cut at
    /// `planes`, as far as the gradient is `on` them.
    fn new(
        parts: impl IntoIterator<Item = (f64, f64)>,
        planes: &[f64],
        on: impl Fn(usize) -> bool,
    ) -> Self {
        const NEAR: f64 = 1e-4;
        let runs = parts.into_iter().filter_map(|(low, high)| {
            let mut own = (planes.iter().enumerate())
                .filter(|(_, at)| **at >= low - NEAR && **at <= high + NEAR)
                .map(|(layer, _)| layer)
                .filter(|layer| on(*layer));
            let first = own.next()?;
            Some((first, own.last().unwrap_or(first)))
        });
        Self(runs.collect())
    }

    /// The layers the gradient goes over at `layer`: those of the part with the
    /// fewest that is there, `whole` where there is none.
    pub(crate) fn at(&self, layer: usize, whole: (usize, usize)) -> (usize, usize) {
        (self.0.iter())
            .filter(|(first, last)| (*first..=*last).contains(&layer))
            .min_by_key(|(first, last)| last - first)
            .copied()
            .unwrap_or(whole)
    }
}

/// The layers objects are cut into, and how far up each of their parts goes.
pub(crate) struct Cut<'a> {
    pub(crate) planes: &'a [f64],
    pub(crate) heights: &'a [f64],
    /// The object of each solid part, with its bottom and its top.
    pub(crate) parts: Vec<(Option<usize>, f64, f64)>,
}

impl Cut<'_> {
    /// The runs of the parts of the object `home`, of all where none is named.
    pub(crate) fn runs(&self, home: Option<usize>, on: impl Fn(usize) -> bool) -> Runs {
        let own = (self.parts.iter())
            .filter(|(object, _, _)| home.is_none() || *object == home)
            .map(|(_, low, high)| (*low, *high));
        Runs::new(own, self.planes, on)
    }
}

/// The mixes whose nozzle lays several layers as one beside a finer one
/// (`crate::slabs`): those layers are one turn, by number and by object.
///
/// Not as the reference, which counts the turns layer by layer. What is
/// painted in a mix of two then has the same filament on top of every two
/// layers and is all in that one, without a word; a part in a mix it takes for
/// the first nozzle's, so that a 0.6 mm nozzle lays every layer of 0.08 mm by
/// itself (AdaptiveLayerMerge.cpp `adaptive_layer_height_range_for_nozzle`
/// calls that the failure it is).
#[derive(Clone, Debug, Default)]
pub(crate) struct Together(BTreeMap<(usize, Option<usize>), Vec<Place>>);

impl Together {
    /// Mix `number` on `object`, laid as `laying` has it in layers as high as
    /// `heights`, each printed at `tops`.
    pub(crate) fn add(
        &mut self,
        (number, object): (usize, Option<usize>),
        laying: &crate::nozzle_process::Laying,
        tops: &[f64],
        heights: &[f64],
    ) {
        if laying.size < 2 {
            return;
        }
        // The first layer is one of its own, unless it is too thin for the
        // nozzle.
        let bed = crate::slabs::bed_slab_top(heights, laying.nozzle, laying.range.max);
        let bands = crate::slabs::ladder(heights, laying.size, laying.range, bed, None);
        let mut places: Vec<Place> = Vec::with_capacity(heights.len());
        let mut turn = 0;
        while places.len() < heights.len() {
            let first = places.len();
            let last = (bands.iter())
                .find(|band| band.bottom == first)
                .map_or(first, |band| band.top.min(heights.len() - 1));
            let place = Place {
                layer: turn,
                print_z: tops[last],
                height: heights[first..=last].iter().sum(),
            };
            places.resize(last + 1, place);
            turn += 1;
        }
        self.0.entry((number, object)).or_insert(places);
    }

    /// Takes over those of objects with layers of their own: `own` says which
    /// of them each of the plate's layers is, if any.
    pub(crate) fn join(&mut self, theirs: &Self, own: &[Option<usize>]) {
        for (mix, places) in &theirs.0 {
            let on = |layer: &Option<usize>| {
                (layer.and_then(|layer| places.get(layer)).copied()).unwrap_or(Place {
                    layer: 0,
                    print_z: 0.0,
                    height: 0.0,
                })
            };
            let joined = own.iter().map(on).collect();
            self.0.entry(*mix).or_insert(joined);
        }
    }

    /// Where `layer` is for mix `number` on `object`, if it isn't a turn by
    /// itself.
    pub(crate) fn place(
        &self,
        number: usize,
        object: Option<usize>,
        layer: usize,
    ) -> Option<Place> {
        self.0.get(&(number, object))?.get(layer).copied()
    }
}

/// Which loaded filament each line of an object's layers is laid in.
pub(crate) struct Turns<'a> {
    mixed: &'a Mixed,
    places: Vec<Place>,
    together: &'a Together,
    /// The filaments of a gradient's layers, by its number and the object.
    gradients: BTreeMap<(usize, Option<usize>), Vec<usize>>,
}

impl<'a> Turns<'a> {
    /// For layers as high as `heights`, each printed at `tops`, but for those
    /// laid `together`.
    pub(crate) fn new(
        mixed: &'a Mixed,
        together: &'a Together,
        tops: &[f64],
        heights: &[f64],
    ) -> Self {
        let places = (tops.iter().zip(heights).enumerate())
            .map(|(layer, (print_z, height))| Place {
                layer,
                print_z: *print_z,
                height: *height,
            })
            .collect();
        Self {
            mixed,
            places,
            together,
            gradients: BTreeMap::new(),
        }
    }

    fn place(&self, filament: usize, object: Option<usize>, layer: usize) -> Place {
        (self.together.place(filament, object, layer)).unwrap_or(self.places[layer])
    }

    /// Takes a gradient over the layers of `object`, which has `count` of them,
    /// or over those of each of its parts, `runs`, where the row asks for that.
    /// The reference has no eye for it in whole layers, though its window says
    /// that the gradient starts over in every part.
    pub(crate) fn over(
        &mut self,
        filament: usize,
        object: Option<usize>,
        count: usize,
        runs: &Runs,
    ) {
        // Turn by turn, which most often are layers.
        let turn_of: Vec<Place> = (0..count.min(self.places.len()))
            .map(|layer| self.place(filament, object, layer))
            .collect();
        let mut heights: Vec<f64> = Vec::new();
        for place in &turn_of {
            if place.layer == heights.len() {
                heights.push(place.height);
            }
        }
        let count = heights.len();
        let Some(mut layers) = self.mixed.over_layers(filament, &heights) else {
            return;
        };
        if self.mixed.row(filament).is_some_and(|row| row.each_part) {
            let whole = (0, count.saturating_sub(1));
            let mut own: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
            let last = turn_of.len().saturating_sub(1);
            let turn = |layer: usize| turn_of.get(layer).map_or(0, |place| place.layer);
            for (at, laid) in layers.iter_mut().enumerate() {
                let Some(layer) = turn_of.iter().position(|place| place.layer == at) else {
                    continue;
                };
                let (first, end) = runs.at(layer, (0, last));
                let run = (turn(first), turn(end));
                if run == whole {
                    continue;
                }
                let part = own.entry(run).or_insert_with(|| {
                    let heights = heights.get(run.0..=run.1).unwrap_or_default();
                    (self.mixed.over_layers(filament, heights)).unwrap_or_default()
                });
                if let Some(filament) = part.get(at - run.0) {
                    *laid = *filament;
                }
            }
        }
        let layers = turn_of.iter().map(|place| layers[place.layer]).collect();
        self.gradients.insert((filament, object), layers);
    }

    /// Said where the layers are too thick for a pair laid by height
    /// (`mixed_filament_gradient_mode`) to come near the mix asked for: the
    /// reference prints it so without a word.
    pub(crate) fn lopsided(&self, filament: usize) -> Option<String> {
        let (asked, laid) = self.mixed.second_by_height(filament, &self.places)?;
        ((asked - laid).abs() > 0.15).then(|| {
            format!(
                "{}: mixed_filament_gradient_mode lays it by height, and with layers this thick {:.0}% of them are in its second filament where {:.0}% are asked for",
                called(self.mixed, filament),
                laid * 100.0,
                asked * 100.0
            )
        })
    }

    pub(crate) fn mixes(&self, filament: usize) -> bool {
        self.mixed.row(filament).is_some()
    }

    fn gradient(&self, filament: usize, object: Option<usize>, layer: usize) -> Option<usize> {
        let layers = self.gradients.get(&(filament, object))?;
        layers.get(layer).or(layers.last()).copied()
    }

    /// The filament of what is not a wall, or of a wall that names a filament
    /// of its own.
    pub(crate) fn at(&self, filament: usize, object: Option<usize>, layer: usize) -> usize {
        self.gradient(filament, object, layer)
            .unwrap_or_else(|| (self.mixed).at(filament, self.place(filament, object, layer)))
    }

    /// The filaments, from 0, that `wall` and `sparse` stand for on each layer
    /// for what goes by the turns of a layer's filaments: both go with the
    /// `innermost` wall (`resolve_grouped_or_mixed_1based`). None where neither
    /// is a mix.
    pub(crate) fn both(
        &self,
        wall: usize,
        sparse: usize,
        object: Option<usize>,
        innermost: usize,
    ) -> Option<Vec<(usize, usize)>> {
        let at = |filament: usize, layer: usize| {
            self.at_wall(filament, object, layer, innermost)
                .saturating_sub(1)
        };
        (self.mixes(wall) || self.mixes(sparse)).then(|| {
            (0..self.places.len())
                .map(|layer| (at(wall, layer), at(sparse, layer)))
                .collect()
        })
    }

    /// The filament of the wall `depth` walls in, or of a fill, which goes with
    /// the innermost wall.
    pub(crate) fn at_wall(
        &self,
        filament: usize,
        object: Option<usize>,
        layer: usize,
        depth: usize,
    ) -> usize {
        self.gradient(filament, object, layer).unwrap_or_else(|| {
            (self.mixed).at_wall(filament, self.place(filament, object, layer), depth)
        })
    }
}

/// The layer each patch of paint in a mixed filament begins on, by layer and
/// colour: the first that holds none of the same colour under it
/// (PrintObjectSlice.cpp, `mixed_zone_component_local_layer_index`).
pub(crate) struct Begins(Vec<BTreeMap<u8, Vec<(ExPolygon, usize)>>>);

impl Begins {
    /// Of `layers` as they are painted: before what is too narrow to be laid
    /// in the colour goes to those beside it ([`edge_paint::refit`]), so that a
    /// patch whose first layer is a narrow one, or that has one halfway, keeps
    /// its turns.
    pub(crate) fn new(
        mixed: &Mixed,
        together: &Together,
        layers: &[Vec<Share>],
    ) -> Result<Self, ClipError> {
        let mut all: Vec<BTreeMap<u8, Vec<(ExPolygon, usize)>>> = Vec::with_capacity(layers.len());
        for (layer, shares) in layers.iter().enumerate() {
            let below = all.last();
            let mut here: BTreeMap<u8, Vec<(ExPolygon, usize)>> = BTreeMap::new();
            for (colour, area) in shares {
                let number = usize::from(*colour);
                if mixed.row(number).is_none() {
                    continue;
                }
                let own = turn_of(together, number, layer);
                // What rounding leaves of paint that ends at a layer lays
                // nothing, and is not where the patch begins.
                for patch in area.iter().filter(|patch| !is_sliver(patch)) {
                    let under = below.and_then(|below| below.get(colour));
                    let start = earliest(under, patch, own)?;
                    here.entry(*colour)
                        .or_default()
                        .push((patch.clone(), start));
                }
            }
            all.push(here);
        }
        Ok(Self(all))
    }

    /// Where `patch` of `colour` on `layer`, whose own turn is `own`, begins.
    fn of(
        &self,
        layer: usize,
        colour: u8,
        patch: &ExPolygon,
        own: usize,
    ) -> Result<usize, ClipError> {
        earliest(
            self.0.get(layer).and_then(|here| here.get(&colour)),
            patch,
            own,
        )
    }
}

/// The turn `layer` is for mix `number`, of paint.
fn turn_of(together: &Together, number: usize, layer: usize) -> usize {
    (together.place(number, None, layer)).map_or(layer, |place| place.layer)
}

/// The earliest beginning of those `patch` lies on, `own` where that is none.
fn earliest(
    those: Option<&Vec<(ExPolygon, usize)>>,
    patch: &ExPolygon,
    own: usize,
) -> Result<usize, ClipError> {
    let mut start = own;
    for (other, began) in those.into_iter().flatten() {
        if *began < start && overlap(other, patch)? {
            start = *began;
        }
    }
    Ok(start)
}

/// Gives what is painted in a mixed filament over to the loaded filament of
/// each layer. A patch counts its layers from where it `begins`. A pattern
/// with a group for each wall and a gradient are left for [`Turns`], which know
/// the walls and the object's height, and what is laid in `thinner` layers for
/// [`crate::sublayers`]. Layers laid `together` (of no object here) count as
/// one. The patches of each layer whose surface `insets` move in are given back.
#[allow(clippy::too_many_arguments)]
pub(crate) fn give_over(
    mixed: &Mixed,
    together: &Together,
    thinner: &crate::sublayers::Asked,
    insets: &crate::mix_bias::Insets,
    begins: &Begins,
    layers: &mut [Vec<Share>],
    tops: &[f64],
    heights: &[f64],
) -> Result<Vec<Vec<crate::mix_bias::Moved>>, ClipError> {
    let mut moved = vec![Vec::new(); layers.len()];
    for (layer, shares) in layers.iter_mut().enumerate() {
        if !shares
            .iter()
            .any(|(colour, _)| mixed.row(usize::from(*colour)).is_some())
        {
            continue;
        }
        let mut given: BTreeMap<u8, Vec<ExPolygon>> = BTreeMap::new();
        let mut order: Vec<u8> = Vec::new();
        for (colour, area) in std::mem::take(shares) {
            let number = usize::from(colour);
            let whole = mixed.row(number).is_none()
                || mixed.is_grouped(number)
                || mixed.is_gradient(number)
                || thinner.paint(number);
            for patch in area {
                let into = if whole {
                    colour
                } else {
                    let place = together.place(number, None, layer).unwrap_or(Place {
                        layer,
                        print_z: tops[layer],
                        height: heights[layer],
                    });
                    let start = begins.of(layer, colour, &patch, place.layer)?;
                    let place = Place {
                        layer: place.layer - start,
                        ..place
                    };
                    let filament = mixed.at(number, place);
                    if let Some(by) = insets.by(number, filament) {
                        moved[layer].push((patch.clone(), by));
                    }
                    u8::try_from(filament).unwrap_or(colour)
                };
                if !order.contains(&into) {
                    order.push(into);
                }
                given.entry(into).or_default().push(patch);
            }
        }
        for colour in order {
            let area = given.remove(&colour).unwrap_or_default();
            shares.push((colour, edge_clip::union_ex(&area)?));
        }
    }
    Ok(moved)
}

/// Whether an area is no wider than a hundredth of a millimetre on the whole.
pub(crate) fn is_sliver(area: &ExPolygon) -> bool {
    const WIDTH: f64 = 0.01;
    let points = &area.contour.points;
    let around: f64 = (points.iter())
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| unscaled(a.x - b.x).hypot(unscaled(a.y - b.y)))
        .sum();
    2.0 * area.area_mm2() < WIDTH * around
}

fn overlap(a: &ExPolygon, b: &ExPolygon) -> Result<bool, ClipError> {
    let (Some(one), Some(other)) = (reach(a), reach(b)) else {
        return Ok(false);
    };
    if one.1.0 < other.0.0 || other.1.0 < one.0.0 || one.1.1 < other.0.1 || other.1.1 < one.0.1 {
        return Ok(false);
    }
    let shared = edge_clip::intersection(std::slice::from_ref(a), std::slice::from_ref(b))?;
    Ok(!shared.is_empty())
}

/// The corners of the box around an area.
fn reach(area: &ExPolygon) -> Option<((i64, i64), (i64, i64))> {
    let mut points = area.contour.points.iter();
    let first = points.next()?;
    let start = ((first.x, first.y), (first.x, first.y));
    Some(points.fold(start, |(low, high), at| {
        (
            (low.0.min(at.x), low.1.min(at.y)),
            (high.0.max(at.x), high.1.max(at.y)),
        )
    }))
}

/// How a mixed filament is named in what is said of it.
pub(crate) fn called(mixed: &Mixed, number: usize) -> String {
    let made: Vec<String> = (mixed.made_of(number).iter())
        .map(usize::to_string)
        .collect();
    format!("mixed filament {number} (of {})", made.join(", "))
}

/// The materials of filaments (from 1), each once: only filaments of one can be
/// mixed. A support filament is a material of its own (PrintConfig.cpp
/// `get_filament_type`).
pub fn kinds(settings: &Settings, filaments: &[usize]) -> Vec<String> {
    let of = |key: &str, filament: usize| -> Option<&str> {
        let items = settings.texts(key)?;
        (items.get(filament.checked_sub(1)?).or(items.first())).map(|item| item.trim())
    };
    let kind = |filament: usize| {
        let kind = of("filament_type", filament)
            .filter(|kind| !kind.is_empty())
            .unwrap_or("PLA");
        if of("filament_is_support", filament) != Some("1") {
            return kind.to_owned();
        }
        match (of("filament_ids", filament), kind) {
            (Some("GFS00"), _) => "PLA-S".to_owned(),
            (Some("GFS01"), _) => "PA-S".to_owned(),
            (_, "PLA" | "PA") => format!("{kind}-S"),
            _ => kind.to_owned(),
        }
    };
    let mut kinds: Vec<String> = filaments.iter().copied().map(kind).collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

/// Refuses a mixed filament that prints here and is made of different materials,
/// and rows of a filament that isn't loaded (MixedFilamentCliGates.cpp
/// `cli_check_mixed_filament_type_compatibility`,
/// `cli_check_mixed_filament_slots_have_filament`; PrintConfig.cpp
/// `get_filament_type`).
pub(crate) fn refuse_types(
    settings: &Settings,
    mixed: &Mixed,
    used: &[usize],
) -> Result<(), crate::Failure> {
    if let Some(row) = mixed.without_filament() {
        return Err(format!(
            "a mixed filament is made of filaments {} and {}, and the project has {}: load one for \
             each, or take the mixed filament out; no G-code was written",
            row.a,
            row.b,
            mixed.loaded()
        )
        .into());
    }
    for number in used {
        let kinds = kinds(settings, &mixed.made_of(*number));
        if kinds.len() > 1 {
            return Err(format!(
                "{} mixes {}: filaments of different types cannot be mixed; no G-code was written",
                called(mixed, *number),
                kinds.join(" and ")
            )
            .into());
        }
    }
    Ok(())
}

/// The mixes of a plate whose filaments are on nozzles of two sizes, by number.
///
/// Laid in whole layers in turns, each layer is one of its own nozzle's, as
/// wide as that lays any: what a mix is given over to
/// ([`give_over`], `crate::regions::Regions::turned`). That is all that is
/// done with them. The reference also lays the others: lines narrower than
/// their nozzle where each wall has an order of its own, ones thinner than it
/// can lay where layers are split or in a painted gradient, and nothing at all,
/// without a word, on painted layers that are too thin for the wider nozzle.
#[derive(Clone, Debug, Default)]
pub(crate) struct TwoSizes(BTreeMap<usize, Vec<Nozzle>>);

/// A nozzle of such a mix: how wide it is, and the least and the most it lays.
type Nozzle = (f64, [f64; 2]);

impl TwoSizes {
    /// Those of `used`, on nozzles as wide as `size_of` a filament says.
    /// Refuses one that is not laid in whole layers in turns.
    pub(crate) fn of(
        settings: &Settings,
        mixed: &Mixed,
        used: &[usize],
        size_of: impl Fn(usize) -> Option<f64>,
    ) -> Result<Self, crate::Failure> {
        let on = |key: &str| Ok::<_, ConfigError>(settings.flag(key)?.unwrap_or(false));
        let mut found = Self::default();
        for number in used {
            let Some(row) = mixed.row(*number) else {
                continue;
            };
            let mut nozzles: Vec<Nozzle> = Vec::new();
            for filament in mixed.made_of(*number) {
                let Some(size) = size_of(filament) else {
                    continue;
                };
                let lays = [
                    crate::nozzle_process::lowest_layer(settings, filament)?,
                    crate::nozzle_process::highest_layer(settings, filament)?,
                ];
                match nozzles.iter_mut().find(|own| (own.0 - size).abs() < 1e-4) {
                    Some((_, own)) => *own = [own[0].max(lays[0]), own[1].min(lays[1])],
                    None => nozzles.push((size, lays)),
                }
            }
            if nozzles.len() < 2 {
                continue;
            }
            nozzles.sort_by(|a, b| a.0.total_cmp(&b.0));
            let (shared, split) = (
                on("enable_mixed_color_sublayer")?,
                on("dithering_local_z_mode")?,
            );
            let otherwise = if mixed.is_grouped(*number) {
                Some((
                    "its walls have an order each",
                    "give it one pattern for all walls",
                ))
            } else if row.turns == edge_config::mixed::Turns::Picture {
                Some(("a picture says what is laid", "choose another mix"))
            } else if mixed.is_gradient(*number) || row.gradient && row.a != row.b {
                Some(("it is a gradient", "turn its gradient off"))
            } else if !row.splits() {
                None
            } else {
                match (mixed.way(*number, shared, split), row.way) {
                    (Way::Whole | Way::AsSet, _) => None,
                    (_, Way::Shared | Way::Split) => Some((
                        "its own method splits its layers",
                        "set that to whole layers in turns",
                    )),
                    (Way::Split, _) => Some((
                        "dithering_local_z_mode splits its layers",
                        "turn that off, or set the method of the mix to whole layers in turns",
                    )),
                    (Way::Shared, _) => Some((
                        "enable_mixed_color_sublayer puts each filament in every layer",
                        "turn that off, or set the method of the mix to whole layers in turns",
                    )),
                }
            };
            let otherwise = match otherwise {
                None if crate::mix_bias::asked(settings)? && row.bias() != 0.0 => Some((
                    "it has a bias (mixed_filament_component_bias_enabled)",
                    "set its bias to 0, or turn that off",
                )),
                otherwise => otherwise,
            };
            if let Some((what, instead)) = otherwise {
                return Err(format!(
                    "{}, which can only be laid in whole layers in turns, and {what}: {instead}, \
                     or put its filaments on nozzles of one size; no G-code was written",
                    from_nozzles(mixed, *number, &nozzles),
                )
                .into());
            }
            found.0.insert(*number, nozzles);
        }
        Ok(found)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn has(&self, number: usize) -> bool {
        self.0.contains_key(&number)
    }

    /// Refuses what is in mix `number` on layer `layer` (from 0), `height`
    /// thick, where one of its nozzles can't lay that.
    pub(crate) fn check(
        &self,
        mixed: &Mixed,
        number: usize,
        layer: usize,
        height: f64,
    ) -> Result<(), String> {
        const NEAR: f64 = 1e-4;
        let Some(nozzles) = self.0.get(&number) else {
            return Ok(());
        };
        let mm = |height: f64| (height * 1000.0).round() / 1000.0;
        let Some((size, [least, most])) =
            (nozzles.iter()).find(|(_, own)| height < own[0] - NEAR || height > own[1] + NEAR)
        else {
            return Ok(());
        };
        let from = nozzles.iter().map(|own| own.1[0]).fold(0.0, f64::max);
        let to = (nozzles.iter().map(|own| own.1[1])).fold(f64::INFINITY, f64::min);
        let which = match layer {
            0 => "initial_layer_print_height, the first layer's height,",
            _ => "every layer_height",
        };
        let instead = match from <= to + NEAR {
            true => format!(
                "set {which} where it is printed to between {} and {} mm, or ",
                mm(from),
                mm(to)
            ),
            false => String::new(),
        };
        Err(format!(
            "{}, each layer from one of them, and its layer {} is {} mm high, where the {size} mm \
             nozzle lays {} to {} mm: {instead}put its filaments on nozzles of one size; no \
             G-code was written",
            from_nozzles(mixed, number, nozzles),
            layer + 1,
            mm(height),
            mm(*least),
            mm(*most),
        ))
    }
}

/// That a mix is laid from nozzles of these sizes.
fn from_nozzles(mixed: &Mixed, number: usize, nozzles: &[Nozzle]) -> String {
    let sizes: Vec<String> = nozzles.iter().map(|own| own.0.to_string()).collect();
    format!(
        "{} is laid from nozzles of {} mm",
        called(mixed, number),
        sizes.join(" and ")
    )
}

/// What of the mixed filaments in `used` isn't laid as the reference lays it
/// yet, each said once with the setting that asks for it; `painted` are those
/// something is painted in.
pub(crate) fn notes(
    settings: &Settings,
    mixed: &Mixed,
    used: &[usize],
    painted: &[usize],
    thinner: &crate::sublayers::Asked,
    left_out: &std::collections::BTreeSet<usize>,
) -> Result<Vec<String>, ConfigError> {
    const WHOLE: &str = "that is not done yet, and whole layers are laid in turns";
    let on = |key: &str| Ok::<_, ConfigError>(settings.flag(key)?.unwrap_or(false));
    let shared = on("enable_mixed_color_sublayer")?;
    let split = on("dithering_local_z_mode")?;
    let parts = on("dithering_local_z_whole_objects")?;
    let bias = crate::mix_bias::asked(settings)?;
    let indented = crate::mix_indent::asked(settings)?.is_some();
    let mut notes = Vec::new();
    if !used.is_empty() && !mixed.dropped().is_empty() {
        notes.push(format!(
            "mixed_filament_definitions: {} of its rows can't be read or name filaments the project does not have, and are left out: mixed filaments after them have lower numbers",
            mixed.dropped().len()
        ));
    }
    for number in used {
        let Some(row) = mixed.row(*number) else {
            continue;
        };
        let name = called(mixed, *number);
        let on_paint = painted.contains(number);
        let gradient = mixed.is_gradient(*number);
        // What is painted in it, and a part in a gradient, is laid in
        // thinner layers; a part in it is only where the project asks for that.
        let whole = "a part in it is laid in whole layers in turns, as in the reference: \
                     dithering_local_z_whole_objects puts a thinner layer of each filament in \
                     every layer there too";
        let splits = match mixed.way(*number, shared, split) {
            Way::Shared if !row.splits() => None,
            Way::Shared if thinner.paint(*number) => {
                (!on_paint && !parts && !gradient).then_some((
                    "a thinner layer of each filament in every layer is for what is painted",
                    whole,
                ))
            }
            Way::Shared => Some((
                "it is to be laid as a thinner layer of each filament in every layer \
                 (enable_mixed_color_sublayer)",
                WHOLE,
            )),
            Way::Split if !row.splits() => None,
            Way::Split if thinner.paint(*number) => {
                (!on_paint && !parts && (row.way == Way::Split || split)).then_some((
                    "splitting its layers in turns is for what is painted",
                    whole,
                ))
            }
            Way::Split if row.way == Way::Split => {
                Some(("its row asks for split layers (sm2)", WHOLE))
            }
            Way::Split if split && (parts || on_paint) => {
                Some(("dithering_local_z_mode splits its layers", WHOLE))
            }
            Way::Split if gradient && on_paint => Some((
                "a gradient that is painted on is laid in split layers",
                WHOLE,
            )),
            Way::Split | Way::Whole | Way::AsSet => None,
        };
        if let Some((what, instead)) = splits {
            let with = match left_out.contains(number) {
                true => " on a wider nozzle that lays several layers together (nozzle_diameter)",
                false => "",
            };
            notes.push(format!("{name}: {what}{with}; {instead}"));
        }
        if bias && row.bias() != 0.0 {
            const STAYS: &str = "the surface stays where it is";
            // Where each layer holds all of its filaments.
            let whole_too = parts || gradient && thinner.shared(*number);
            let split = thinner.paint(*number) && (on_paint || whole_too);
            if let Some(why) = crate::mix_bias::hindered(settings, row)? {
                notes.push(format!(
                    "{name}: its bias (mixed_filament_component_bias_enabled) is not used {why}, \
                     as in the reference; {STAYS}"
                ));
            } else if split {
                notes.push(format!(
                    "{name}: its bias (mixed_filament_component_bias_enabled) is not used where \
                     each layer holds all of its filaments; {STAYS} there"
                ));
            }
        }
        if indented && !on_paint {
            notes.push(format!(
                "{name}: mixed_filament_surface_indentation is for what is painted, as in the \
                 reference: a part in it keeps its size"
            ));
        }
    }
    Ok(notes)
}

/// Reads the plate's mixed filaments.
pub(crate) fn read(plate: &Settings) -> Result<Mixed, ConfigError> {
    Mixed::read(plate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Point2, Polygon};

    /// A patch 20 mm long and as wide as said.
    fn patch(width: f64) -> ExPolygon {
        let corners = [(0.0, 0.0), (20.0, 0.0), (20.0, width), (0.0, width)];
        ExPolygon {
            contour: Polygon {
                points: corners.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
            },
            holes: Vec::new(),
        }
    }

    /// Paint that ends at a layer's height may reach into the layer under it by
    /// a few millionths of a millimetre, as on a part made larger for its
    /// shrinkage. The turns begin where there is something to lay.
    #[test]
    fn a_patch_does_not_begin_with_what_rounding_leaves() {
        let mixed = Mixed::parse("1,2,1,1,50,0", 2);
        let laid = |first: Option<f64>| -> Vec<u8> {
            let mut layers: Vec<Vec<Share>> = std::iter::once(first)
                .chain([Some(0.8); 3])
                .map(|width| {
                    width
                        .map(|width| (3, vec![patch(width)]))
                        .into_iter()
                        .collect()
                })
                .collect();
            let (tops, heights) = ([0.2, 0.4, 0.6, 0.8], [0.2; 4]);
            let thinner = crate::sublayers::Asked::default();
            let together = Together::default();
            let insets = crate::mix_bias::Insets::default();
            let begins = Begins::new(&mixed, &together, &layers).unwrap();
            give_over(
                &mixed,
                &together,
                &thinner,
                &insets,
                &begins,
                &mut layers,
                &tops,
                &heights,
            )
            .unwrap();
            (layers[1..].iter()).map(|shares| shares[0].0).collect()
        };
        assert_eq!(laid(None), [1, 2, 1]);
        assert_eq!(laid(Some(0.000_004)), [1, 2, 1]);
        assert_eq!(laid(Some(0.8)), [2, 1, 2]);
    }

    /// A layer whose paint is too narrow for its nozzle, and laid in the
    /// filament beside it, is still one of the patch's: its first here, which
    /// is counted, or one halfway up, after which the turns go on.
    #[test]
    fn a_patch_begins_where_it_is_painted_whether_or_not_it_is_laid() {
        let mixed = Mixed::parse("1,2,1,1,50,0", 2);
        let laid = |without: usize| -> Vec<Option<u8>> {
            let painted: Vec<Vec<Share>> = (0..5)
                .map(|layer| vec![(3, vec![patch(if layer == without { 0.3 } else { 2.0 })])])
                .collect();
            let (together, thinner) = (Together::default(), crate::sublayers::Asked::default());
            let begins = Begins::new(&mixed, &together, &painted).unwrap();
            let mut layers = painted;
            layers[without].clear();
            give_over(
                &mixed,
                &together,
                &thinner,
                &crate::mix_bias::Insets::default(),
                &begins,
                &mut layers,
                &[0.2, 0.4, 0.6, 0.8, 1.0],
                &[0.2; 5],
            )
            .unwrap();
            (layers.iter())
                .map(|shares| shares.first().map(|(filament, _)| *filament))
                .collect()
        };
        assert_eq!(laid(0), [None, Some(2), Some(1), Some(2), Some(1)]);
        assert_eq!(laid(2), [Some(1), Some(2), None, Some(2), Some(1)]);
    }
}
