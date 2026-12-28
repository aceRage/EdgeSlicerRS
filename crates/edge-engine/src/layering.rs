//! Each object's own layers: its own `layer_height`, its height ranges'
//! layer heights, or its variable layer height profile
//! (`edge_slice::layering`, a port of Slicing.cpp), and the objects of a
//! plate put together in groups that are sliced at the same heights.
//!
//! The reference slices every object by itself at its own heights and
//! prints the layers of all of them in order of their tops, layers whose
//! tops are within `EPSILON` of one another together
//! (GCode.cpp `collect_layers_to_print`). Here the objects whose layers
//! are the same are sliced as one, as every object on a plate always was:
//! the objects that set nothing of their own heights are one group, cut
//! at the plate's heights as before, and each other set of objects whose
//! layers agree is a group of its own. `crate::pipeline` slices each
//! group and lays their layers together by their tops.
//!
//! What an object sets of the settings a slice reads for the object as a
//! whole (its supports, how its outline is cut and made up for, how it is
//! bridged inside: `crate::regions::object_wide`) makes its group too:
//! objects are sliced together where those agree as well, and each group
//! is sliced by its own.
//!
//! What the reference refuses of objects of their own heights is refused
//! here with its words (Print.cpp `Print::validate`).

use std::{collections::BTreeMap, sync::Arc};

use edge_config::{Settings, Value};
use edge_slice::layering::{self, HeightRange, SlicingParams, Span};

use edge_extrusion::Landing;
use edge_geom::ExPolygon;
use edge_perimeter::Perimeters;

use crate::Failure;
use crate::pipeline::ObjectStage;
use crate::regions::{Scope, scope};

/// libslic3r.h `EPSILON`.
const EPSILON: f64 = 1e-4;

/// How the objects of a plate are sliced.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layering {
    /// For each object on the plate (by its place), the group it is in:
    /// 0 for the plate's own heights.
    pub(crate) group_of: Vec<usize>,
    /// Each group from the second on (the first is the plate's own).
    pub(crate) groups: Vec<Group>,
    /// Whether any object has layers of its own (a range or a profile,
    /// or its own `layer_height`).
    pub(crate) any_own: bool,
    /// Set where objects whose layers differ share a prime tower.
    pub(crate) mixed: Option<Mixed>,
    /// What stands in the way of a prime tower for these objects, should
    /// the plate come to have one: in one filament it has none, and with
    /// supports in another only slicing says whether there are any
    /// (Print.cpp `wipe_tower_certain_before_slicing`).
    pub(crate) tower_refused: Option<&'static str>,
}

/// Objects sliced together, apart from the plate's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Group {
    /// Its layers, where they are not the plate's: bottom and top of
    /// each, measured from the bottom of the model.
    pub(crate) layers: Option<Vec<Span>>,
    /// Its objects' layer height.
    pub(crate) layer_height: f64,
    /// What its objects set, over the plate's settings, that is read for
    /// an object as a whole (`crate::regions::object_wide`).
    pub(crate) overrides: BTreeMap<String, String>,
    /// How high its objects are, where that decides how their fill turns
    /// ([`turned_by_height`]) and the plate's are not all as high.
    pub(crate) turned: Option<f64>,
    /// The plate's settings with `overrides` laid over them.
    pub(crate) settings: Arc<Settings>,
}

impl Layering {
    /// Whether every object is sliced by the plate's heights and
    /// settings.
    pub(crate) fn plain(&self) -> bool {
        self.groups.is_empty()
    }
}

/// What the plate gives an object's layers.
pub(crate) struct PlateLayers<'a> {
    pub(crate) settings: &'a Settings,
    /// The plate's layer height and first layer height, as the slice
    /// takes them (the command line's where it gives them).
    pub(crate) layer_height: f64,
    pub(crate) first_layer_height: f64,
    /// Each object's height, by its place.
    pub(crate) heights: &'a [f64],
    /// What each filament's nozzle prints with over the plate's settings
    /// (`crate::nozzle_process::filament_overrides`), and the filaments of
    /// each object's walls, by its place.
    pub(crate) nozzles: &'a [BTreeMap<String, String>],
    pub(crate) walls: &'a [Vec<usize>],
    /// The width of support lines from each filament's nozzle, where the
    /// plate prints from nozzles of one size: those of two are laid by
    /// `crate::support_nozzles`.
    pub(crate) support_widths: &'a [String],
    /// How thick layers are to be where a mixed filament is painted.
    pub(crate) mixed: &'a crate::mixed_heights::Heights,
    /// What is laid as a thinner layer of each filament of its mix.
    pub(crate) thinned: &'a crate::sublayers::Thinned,
}

/// The plate's settings with an object's own laid over them: what its
/// layers are settled by (the reference's `PrintObjectConfig`).
pub(crate) fn object_settings(plate: &Settings, own: &[(String, String)]) -> Settings {
    let mut settings = plate.clone();
    for (key, value) in own {
        if scope(key) != Scope::Plate {
            settings.insert(key.clone(), Value::One(value.clone()));
        }
    }
    settings
}

/// The same with the width of its supports' lines from the nozzle they print
/// from ([`crate::regions::support_width`]), and its layer height.
pub(crate) fn with_own(
    plate: &Settings,
    support_widths: &[String],
    own: Option<&crate::OwnObject>,
    layer_height: f64,
) -> (Settings, f64) {
    let set = own.map_or(&[][..], |own| own.settings.as_slice());
    let mut settings = object_settings(plate, set);
    let mut widths = BTreeMap::new();
    crate::regions::support_width(plate, support_widths, own, &mut widths);
    for (key, width) in widths {
        settings.insert(key, Value::One(width));
    }
    let theirs = set.iter().find(|(key, _)| key == "layer_height");
    let theirs = theirs.and_then(|(_, value)| value.trim().parse().ok());
    (settings, theirs.unwrap_or(layer_height))
}

/// A height range: bottom and top in the object's own heights, and what
/// it sets.
type RangeOf<'a> = (f64, f64, &'a [(String, String)]);

/// One object's layering as the reference has it.
struct Object {
    params: SlicingParams,
    /// Its profile: the one its file has where it fits, else the one its
    /// height ranges give (PrintObject.cpp `update_layer_height_profile`).
    profile: Vec<f64>,
    /// Its height ranges with their layer heights, in its own heights.
    ranges: Vec<HeightRange>,
    precise_z: bool,
    /// Whether it has height ranges or a profile (Model.hpp
    /// `has_custom_layering`).
    custom: bool,
    raft_layers: i64,
    /// The height of the first layer on the bed, its own or its raft's.
    first_print: f64,
    /// Supports that the organic tree generator lays.
    organic: bool,
    /// Whether its layers go by the mixed filaments painted on it.
    by_mixes: bool,
}

fn read_object(
    plate: &PlateLayers<'_>,
    own: Option<&crate::OwnObject>,
    place: usize,
    height: f64,
) -> Result<Object, Failure> {
    let settings = match own {
        Some(own) => object_settings(plate.settings, &own.settings),
        None => plate.settings.clone(),
    };
    let filaments: Vec<usize> = own
        .map(|own| {
            let mut used: Vec<usize> = (own.volumes.iter())
                .filter(|volume| volume.kind == crate::PartKind::Normal)
                .flat_map(|volume| {
                    let features = crate::features::Features::of_part(
                        plate.settings,
                        (own.filament, &own.settings),
                        (volume.filament, &volume.settings),
                    )
                    .within(crate::mixed::numbers(plate.settings));
                    crate::mixed::used_in(plate.settings, &features)
                })
                .collect();
            used.sort_unstable();
            used.dedup();
            used
        })
        .unwrap_or_default();
    let ranges: Vec<RangeOf<'_>> = own
        .map(|own| {
            (own.ranges.iter())
                .map(|range| (range.min_z, range.max_z, range.settings.as_slice()))
                .collect()
        })
        .unwrap_or_default();
    let custom =
        own.is_some_and(|own| !own.ranges.is_empty() || own.layer_height_profile.is_some());
    let mut object = object_of(
        &settings,
        own.map_or(&[][..], |own| own.settings.as_slice()),
        plate.layer_height,
        plate.first_layer_height,
        &filaments,
        &ranges,
        own.and_then(|own| own.layer_height_profile.as_deref()),
        height,
        custom,
    )?;
    let sets = |range: &&RangeOf<'_>| range.2.iter().any(|(key, _)| key == "layer_height");
    let set: Vec<HeightRange> = (object.ranges.iter())
        .filter(|own| {
            (ranges.iter().filter(sets)).any(|range| (range.0, range.1) == (own.low, own.high))
        })
        .copied()
        .collect();
    let usual = object.params.layer_height;
    if let Some(by_mixes) = plate.mixed.ranges(place, &set, height, usual) {
        for range in &by_mixes {
            check_range(&settings, &filaments, range)?;
        }
        object.profile = layering::profile_from_ranges(&object.params, &by_mixes);
        object.by_mixes = true;
    }
    Ok(object)
}

/// Refuses a height range whose layers are higher than every nozzle the
/// object prints from is wide, as the plate's and the object's own layer
/// height are. The reference checks those two alone and stops while slicing
/// ("Invalid spacing supplied to Flow::with_spacing()").
fn check_range(
    settings: &Settings,
    filaments: &[usize],
    range: &HeightRange,
) -> Result<(), Failure> {
    let mut found = None;
    for filament in filaments {
        match crate::nozzle_set::check_height(settings, &[*filament], range.layer_height, false) {
            Ok(()) => return Ok(()),
            Err(failure) => found = Some(failure),
        }
    }
    match found {
        Some(failure) => {
            Err(format!("Height range {} to {} mm: {failure}", range.low, range.high).into())
        }
        None => Ok(()),
    }
}

/// One object's layering from its settings (the plate's with its own
/// laid over them), its own settings as written (for its `layer_height`),
/// the filaments its parts print in, its height ranges in its own
/// heights, the profile its file has, and its height.
#[allow(clippy::too_many_arguments)]
fn object_of(
    settings: &Settings,
    own: &[(String, String)],
    plate_layer_height: f64,
    plate_first_layer_height: f64,
    filaments: &[usize],
    ranges: &[RangeOf<'_>],
    file_profile: Option<&[f64]>,
    height: f64,
    custom: bool,
) -> Result<Object, Failure> {
    let layer_height = match own.iter().find(|(k, _)| k == "layer_height") {
        Some((_, value)) => value
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("layer_height \"{value}\": not a number"))?,
        None => plate_layer_height,
    };
    let raft_layers = settings.integer("raft_layers")?.unwrap_or(0);
    // On a raft the first layer is one like the others (Slicing.cpp:
    // `first_object_layer_height = layer_height`).
    let on_raft = raft_layers > 0;
    let first_print = if plate_first_layer_height <= 0.0 {
        layer_height
    } else {
        plate_first_layer_height
    };
    let first = if on_raft { layer_height } else { first_print };
    let (min, max) = crate::layer_heights::limits(settings, layer_height, filaments)?;
    let params = SlicingParams {
        layer_height,
        first_layer_height: first,
        on_raft,
        min_layer_height: min,
        max_layer_height: max,
        height,
    };
    let mut ranges: Vec<HeightRange> = ranges
        .iter()
        .map(|(low, high, set)| HeightRange {
            low: *low,
            high: *high,
            layer_height: match set.iter().find(|(k, _)| k == "layer_height") {
                Some((_, value)) => value.trim().parse::<f64>().unwrap_or(layer_height),
                None => layer_height,
            },
        })
        .collect();
    // A `std::map` keyed by the range's ends.
    ranges.sort_by(|a, b| {
        (a.low, a.high)
            .partial_cmp(&(b.low, b.high))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let profile = match file_profile {
        Some(profile) if layering::profile_fits(&params, profile) => profile.to_vec(),
        _ => {
            for range in ranges.iter().filter(|range| range.low < height) {
                check_range(settings, filaments, range)?;
            }
            layering::profile_from_ranges(&params, &ranges)
        }
    };
    let supported = settings.flag("enable_support")? == Some(true)
        || on_raft
        || settings.integer("enforce_support_layers")?.unwrap_or(0) > 0;
    let tree = settings
        .text("support_type")
        .is_some_and(|kind| kind.starts_with("tree"));
    let organic = supported
        && tree
        && matches!(
            settings.text("support_style"),
            None | Some("default") | Some("organic")
        );
    Ok(Object {
        params,
        profile,
        ranges,
        precise_z: settings.flag("precise_z_height")? == Some(true),
        custom,
        raft_layers,
        first_print,
        organic,
        by_mixes: false,
    })
}

/// An object's layers as the desktop app's "Variable layer height" tool
/// shows and edits them (GLCanvas3D.cpp `LayersEditing`), in the object's
/// own heights.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectLayers {
    pub layer_height: f64,
    pub first_layer_height: f64,
    /// The least and greatest height a layer may have (Slicing.cpp
    /// `SlicingParameters`).
    pub min_layer_height: f64,
    pub max_layer_height: f64,
    /// The object's height.
    pub height: f64,
    /// The profile in force: its own where it has one that fits, else the
    /// one its height ranges give.
    pub profile: Vec<f64>,
    /// Whether it has a profile of its own.
    pub own_profile: bool,
    /// Each layer's bottom and top.
    pub layers: Vec<[f64; 2]>,
    /// Its height ranges: bottom, top and layer height.
    pub ranges: Vec<[f64; 3]>,
}

/// A change the "Variable layer height" tool makes to an object's profile.
#[derive(Clone, Debug, PartialEq)]
pub enum ProfileEdit {
    /// "Reset": the profile taken away.
    Reset,
    /// "Adaptive", for "Quality / Speed" from 0 to 1.
    Adaptive { quality: f32 },
    /// "Smooth", with "Radius" and "Keep min".
    Smooth { radius: u32, keep_min: bool },
    /// Strokes of the mouse over the bar, each at a height with what it
    /// does, `band_width` mm wide and by `strength` mm a stroke.
    Strokes {
        band_width: f64,
        strength: f64,
        strokes: Vec<(f64, layering::EditAction)>,
    },
}

/// What [`crate::Model::object_layers`] works from: an object's own
/// settings, ranges, profile, filaments and printed mesh (its first copy's,
/// its bottom at 0).
pub(crate) struct ModelLayering {
    object: Object,
    own_profile: bool,
    mesh: edge_mesh::Mesh,
}

impl crate::Model {
    fn model_layering(
        &self,
        settings: &Settings,
        object: u64,
        with_ranges: bool,
    ) -> Result<ModelLayering, Failure> {
        let at = self.object_at(object)?;
        let held = &self.objects()[at];
        let transform = held
            .copies()
            .first()
            .map_or(edge_mesh::Transform::IDENTITY, |copy| copy.transform());
        let mut mesh = held.shape().printed_mesh(&transform);
        let (low, high) = mesh.bounds().ok_or("the object has nothing printed")?;
        // Heights are from the bed; a file's bare model stands on it.
        let floor = if self.bare() { low[2] } else { 0.0 };
        for vertex in &mut mesh.vertices {
            vertex[2] -= floor;
        }
        // Its layers end where the slice ends them.
        let seen = f64::from(high[2]);
        let top = held.cut_top().filter(|top| (top - seen).abs() < 1e-4);
        let height = top.unwrap_or(seen) - f64::from(floor);
        let own = held.settings();
        let mut ranges = held.layer_ranges();
        ranges.retain(|_| with_ranges);
        let ranges: Vec<RangeOf<'_>> = ranges
            .iter()
            .map(|range| (range.min_z, range.max_z, range.settings.as_slice()))
            .collect();
        let file = held.layer_height_profile();
        let plate_layer = settings.float("layer_height")?.unwrap_or(0.2);
        let first = settings
            .float("initial_layer_print_height")?
            .unwrap_or(plate_layer);
        let object = object_of(
            &object_settings(settings, &own),
            &own,
            plate_layer,
            first,
            &held.shape().filaments(),
            &ranges,
            file.as_deref(),
            height,
            true,
        )?;
        let own_profile = file
            .as_deref()
            .is_some_and(|profile| layering::profile_fits(&object.params, profile));
        Ok(ModelLayering {
            object,
            own_profile,
            mesh,
        })
    }

    /// An object's layers under `settings` (the project's, as it would be
    /// sliced with): its layer height, the limits of its layer heights, its
    /// profile and the layers it lays.
    pub fn object_layers(&self, settings: &Settings, object: u64) -> Result<ObjectLayers, Failure> {
        let ModelLayering {
            object,
            own_profile,
            ..
        } = self.model_layering(settings, object, true)?;
        let params = object.params;
        Ok(ObjectLayers {
            layer_height: params.layer_height,
            first_layer_height: params.first_layer_height,
            min_layer_height: params.min_layer_height,
            max_layer_height: params.max_layer_height,
            height: params.height,
            layers: layering::object_layers(&params, &object.profile, object.precise_z)
                .into_iter()
                .map(|(low, high)| [low, high])
                .collect(),
            ranges: object
                .ranges
                .iter()
                .map(|range| [range.low, range.high, range.layer_height])
                .collect(),
            profile: object.profile,
            own_profile,
        })
    }

    /// The layers an object is laid in without its height ranges: what the
    /// edges of a "Color Pattern..." are moved to (GUI_ObjectHeightPattern.cpp
    /// `hpo_geometry`).
    pub fn pattern_grid(
        &self,
        settings: &Settings,
        object: u64,
    ) -> Result<crate::PatternGrid, Failure> {
        let ModelLayering { object, .. } = self.model_layering(settings, object, false)?;
        let layers = layering::object_layers(&object.params, &object.profile, object.precise_z);
        Ok(crate::PatternGrid {
            layer_height: object.params.layer_height,
            tops: layers.into_iter().map(|(_, top)| top).collect(),
            height: object.params.height,
        })
    }

    /// Changes an object's profile as the "Variable layer height" tool
    /// does (GLCanvas3D.cpp `reset_layer_height_profile`,
    /// `adaptive_layer_height_profile`, `smooth_layer_height_profile`,
    /// `LayersEditing::adjust_layer_height_profile`). False where nothing
    /// changed.
    pub fn edit_layer_profile(
        &mut self,
        bed: Option<&crate::Bed>,
        settings: &Settings,
        object: u64,
        edit: &ProfileEdit,
    ) -> Result<bool, Failure> {
        let ModelLayering {
            object: held,
            own_profile,
            mesh,
        } = self.model_layering(settings, object, true)?;
        let params = held.params;
        let profile = match edit {
            ProfileEdit::Reset => {
                if !own_profile {
                    return Ok(false);
                }
                None
            }
            ProfileEdit::Adaptive { quality } => Some(layering::adaptive_profile(
                &params,
                &layering::Adaptive::new(&mesh),
                quality.clamp(0.0, 1.0),
                &held.ranges,
            )),
            ProfileEdit::Smooth { radius, keep_min } => Some(layering::smooth_profile(
                &held.profile,
                &params,
                (*radius).clamp(1, 10),
                *keep_min,
            )),
            ProfileEdit::Strokes {
                band_width,
                strength,
                strokes,
            } => {
                let mut profile = held.profile.clone();
                for (z, action) in strokes {
                    layering::adjust_profile(
                        &params,
                        &held.ranges,
                        &mut profile,
                        *z,
                        *strength,
                        *band_width,
                        *action,
                    );
                }
                Some(profile)
            }
        };
        if profile.as_ref() == Some(&held.profile) && own_profile {
            return Ok(false);
        }
        self.set_layer_height_profile(bed, object, profile)?;
        Ok(true)
    }
}

/// Whether two lists of layers agree as far as the shorter goes, each
/// height within half of `EPSILON` (the reference's own test of two
/// objects' layers, Print.cpp).
fn agree(a: &[Span], b: &[Span]) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (x.0 - y.0).abs() <= 0.5 * EPSILON && (x.1 - y.1).abs() <= 0.5 * EPSILON)
}

/// The layers an object has at the plate's layer height, tuned to its height
/// where `precise_z`.
fn plate_layers(plate: &PlateLayers<'_>, object: &Object, precise_z: bool) -> Vec<Span> {
    let params = SlicingParams {
        layer_height: plate.layer_height,
        ..object.params
    };
    let profile = layering::profile_from_ranges(&params, &[]);
    layering::object_layers(&params, &profile, precise_z)
}

/// Whether an object's layers, tuned to its height, are the lowest of the
/// highest object's, so that it may be cut with it.
fn tuned_alike(mine: &[Span], highest: &[Span], object: &Object) -> bool {
    let reached = highest.partition_point(|(low, high)| 0.5 * (low + high) < object.params.height);
    reached == mine.len() && agree(mine, highest)
}

/// Whether the fill of an object, or of a part or range of it, is turned by a
/// template that goes by the object's height
/// ([`edge_infill::TurnTemplate`]).
fn turned_by_height(plate: &Settings, own: Option<&crate::OwnObject>) -> bool {
    let parts = own.into_iter().flat_map(|own| {
        (own.settings.iter())
            .chain(own.volumes.iter().flat_map(|part| &part.settings))
            .chain(own.ranges.iter().flat_map(|range| &range.settings))
    });
    [
        "sparse_infill_rotate_template",
        "solid_infill_rotate_template",
    ]
    .into_iter()
    .any(|key| {
        (plate.text(key).into_iter())
            .chain(
                (parts.clone())
                    .filter(|(own, _)| own == key)
                    .map(|(_, value)| value.as_str()),
            )
            .filter_map(edge_infill::TurnTemplate::read)
            .any(|(template, _)| template.goes_by_height())
    })
}

/// Each object's layers and the groups they are sliced in, or what the
/// reference refuses of them.
pub(crate) fn settle(
    plate: &PlateLayers<'_>,
    own: &[crate::OwnObject],
) -> Result<Layering, Failure> {
    let count = plate.heights.len();
    let mut objects = Vec::with_capacity(count);
    for (place, height) in plate.heights.iter().enumerate() {
        let theirs = own.iter().find(|own| own.object == place);
        objects.push(read_object(plate, theirs, place, *height)?);
    }
    let uneven = refuse(plate.settings, &objects)?;
    let (mixed, refused) = mixed(plate.settings, &objects)?;
    let mut layering = Layering {
        mixed,
        tower_refused: refused.or(uneven),
        group_of: vec![0; count],
        ..Layering::default()
    };
    let plate_precise = plate.settings.flag("precise_z_height")? == Some(true);
    // With `precise_z_height` the last five layers are tuned to each
    // object's own height, so those as high as the highest alone go with
    // the plate's.
    let highest = (objects.iter().filter(|_| plate_precise))
        .max_by(|a, b| a.params.height.total_cmp(&b.params.height))
        .map(|object| plate_layers(plate, object, true));
    // Each object's height where it turns its fill, if they differ.
    let turned: Vec<Option<f64>> = (0..count)
        .map(|place| {
            let own = own.iter().find(|own| own.object == place);
            turned_by_height(plate.settings, own).then_some(plate.heights[place])
        })
        .collect();
    let differ = (plate.heights.iter()).any(|height| (height - plate.heights[0]).abs() > EPSILON);
    for (place, object) in objects.iter().enumerate() {
        let turned = turned[place].filter(|_| differ);
        let theirs = own.iter().find(|own| own.object == place);
        let mut overrides = theirs.map_or_else(BTreeMap::new, |own| {
            crate::regions::object_wide(plate.settings, own)
        });
        let walls = plate.walls.get(place).map_or(&[][..], Vec::as_slice);
        crate::regions::contouring(
            plate.settings,
            plate.nozzles,
            (place, theirs),
            walls,
            plate.thinned,
            &mut overrides,
        );
        let widths = plate.support_widths;
        crate::regions::support_width(plate.settings, widths, theirs, &mut overrides);
        if object.precise_z != plate_precise {
            let own = if object.precise_z { "1" } else { "0" };
            overrides.insert("precise_z_height".into(), own.into());
        }
        let as_the_plate = theirs.is_none() && !object.by_mixes && turned.is_none();
        if as_the_plate && overrides.is_empty() && highest.is_none() {
            continue;
        }
        let mine = layering::object_layers(&object.params, &object.profile, false);
        let plain = plate_layers(plate, object, false);
        let same = mine.len() == plain.len() && agree(&mine, &plain);
        let tuned_alike = (highest.as_ref())
            .is_none_or(|highest| tuned_alike(&plate_layers(plate, object, true), highest, object));
        let plain = same && object.precise_z == plate_precise && tuned_alike;
        if plain && overrides.is_empty() && turned.is_none() {
            continue;
        }
        layering.any_own |= !plain;
        let layers = (!plain)
            .then(|| layering::object_layers(&object.params, &object.profile, object.precise_z));
        // With a group whose layers agree with its own as far as both go.
        let found = (layering.groups.iter_mut().enumerate())
            .find(|(_, group)| {
                group.overrides == overrides
                    && group.turned == turned
                    && group.layer_height == object.params.layer_height
                    && match (&group.layers, &layers) {
                        (None, None) => true,
                        (Some(theirs), Some(mine)) => agree(theirs, mine),
                        _ => false,
                    }
            })
            .map(|(at, group)| {
                if layers.as_ref().map(Vec::len) > group.layers.as_ref().map(Vec::len) {
                    group.layers.clone_from(&layers);
                }
                at
            });
        let at = match found {
            Some(at) => at,
            None => {
                let settings = Arc::new(crate::regions::laid_over(plate.settings, &overrides));
                layering.groups.push(Group {
                    layers,
                    layer_height: object.params.layer_height,
                    overrides,
                    turned,
                    settings,
                });
                layering.groups.len() - 1
            }
        };
        layering.group_of[place] = at + 1;
    }
    Ok(layering)
}

/// Refuses an object higher than the printer prints ([`crate::refusal`]):
/// `lifts` is how high each one's raft is, `up` how much larger each is made
/// for what its plastic shrinks and `name` what it is called. A printer that
/// says nothing of its height has no limit.
pub(crate) fn check_heights(
    plate: &PlateLayers<'_>,
    own: &[crate::OwnObject],
    lifts: &[f64],
    up: f64,
    name: impl Fn(usize) -> String,
) -> Result<(), Failure> {
    let Some(limit) = plate.settings.float("printable_height")? else {
        return Ok(());
    };
    for (place, height) in plate.heights.iter().enumerate() {
        let theirs = own.iter().find(|own| own.object == place);
        let object = read_object(plate, theirs, place, *height)?;
        let layers = layering::object_layers(&object.params, &object.profile, object.precise_z);
        let lift = lifts.get(place).copied().unwrap_or(0.0);
        let bare = ((up - 1.0).abs() > f64::EPSILON).then(|| lift + height / up);
        crate::refusal::check_height(&name(place), &layers, lift, bare, limit)?;
    }
    Ok(())
}

/// Whether the plate has a prime tower, going by its settings (Print.cpp
/// `has_wipe_tower`). With one filament alone there is one for the time its
/// loops take too (`edge_tower::TowerSettings::time_loops`).
pub(crate) fn has_tower(settings: &Settings) -> Result<bool, Failure> {
    let timed = || edge_tower::TowerSettings::from_settings(settings, 0).map(|own| own.time_loops);
    Ok(settings.flag("enable_prime_tower")? == Some(true)
        && (settings.text("timelapse_type") == Some("1")
            || timed()?.is_some()
            || (settings.flag("spiral_mode")? != Some(true)
                && settings
                    .texts("filament_diameter")
                    .map_or(0, <[String]>::len)
                    > 1)))
}

/// Beside a prime tower support layers keep the part's heights whatever
/// `independent_support_layer_height` says (PrintConfig.cpp
/// `normalize_fdm_2`), and with it the gap over a raft comes in whole
/// layers. `used` is how many filaments the plate's `copies` copies print
/// in; printed one after another they have a tower only each for itself.
pub(crate) fn settle_support_heights(
    settings: &mut Settings,
    used: usize,
    copies: usize,
) -> Result<(), Failure> {
    const OWN: &str = "independent_support_layer_height";
    if settings.flag(OWN)? != Some(true) || !tower_is_certain(settings, used)? {
        return Ok(());
    }
    let one_by_one = copies > 1 && crate::sequential::by_object(settings);
    if !one_by_one || crate::object_towers::requested(settings, used)? {
        settings.insert(OWN, edge_config::Value::One("0".into()));
    }
    Ok(())
}

/// The raft that objects sliced by `settings` stand on, if any, their
/// layers `layer_height` thick and the plate's first `first_layer_height`;
/// `filaments` are those the objects print in, from 1, and `highest` the
/// highest layer the raft's nozzles lay
/// ([`crate::support_nozzles::highest_raft_layer`]).
pub(crate) fn raft_of(
    settings: &Settings,
    support: &edge_support::SupportSettings,
    layer_height: f64,
    first_layer_height: f64,
    filaments: &[usize],
    highest: f64,
) -> Result<Option<edge_support::Raft>, edge_config::ConfigError> {
    if support.raft_layers == 0 {
        return Ok(None);
    }
    let first = if first_layer_height <= 0.0 {
        layer_height
    } else {
        first_layer_height
    };
    let (_, max) = crate::layer_heights::limits(settings, layer_height, filaments)?;
    Ok(edge_support::Raft::plan(
        support,
        layer_height,
        first,
        max,
        highest,
    ))
}

/// How far an object is lifted off the bed by the raft it stands on, in
/// mm: 0 without one (`object_print_z_min`). `on_plate` is what prints
/// beside it.
pub(crate) fn lift_of(
    plate: &Settings,
    on_plate: &dyn Fn() -> crate::nozzle_process::OnPlate,
    own: Option<&crate::OwnObject>,
    layer_height: f64,
    first_layer_height: f64,
) -> Result<f64, Failure> {
    let set = own.map_or(&[][..], |own| own.settings.as_slice());
    if plate.integer("raft_layers")?.unwrap_or(0) <= 0
        && !set.iter().any(|(key, _)| key == "raft_layers")
    {
        return Ok(0.0);
    }
    let settings = object_settings(plate, set);
    let layer_height = match set.iter().find(|(key, _)| key == "layer_height") {
        Some((_, value)) => value.trim().parse().unwrap_or(layer_height),
        None => layer_height,
    };
    let support = edge_support::SupportSettings::from_settings(&settings)?;
    let highest = crate::support_nozzles::highest_raft_layer(&settings, &on_plate(), layer_height)?;
    let raft = raft_of(
        &settings,
        &support,
        layer_height,
        first_layer_height,
        &[],
        highest,
    )?;
    Ok(raft.map_or(0.0, |raft| raft.top()))
}

/// Whether a prime tower is sure to be printed for objects in `filaments`
/// filaments, supports aside (Print.cpp
/// `wipe_tower_certain_before_slicing`).
pub(crate) fn tower_is_certain(settings: &Settings, filaments: usize) -> Result<bool, Failure> {
    let idle = || edge_tower::TowerSettings::from_settings(settings, 0).map(|own| own.time_loops);
    Ok(has_tower(settings)?
        && (filaments > 1 || settings.text("timelapse_type") == Some("1") || idle()?.is_some()))
}

/// What the reference refuses before slicing of objects of their own
/// layers (Print.cpp `Print::validate`), and what of a prime tower over
/// them.
fn refuse(settings: &Settings, objects: &[Object]) -> Result<Option<&'static str>, Failure> {
    // "Custom layering is not allowed for tree supports as of now."
    for object in objects {
        if object.organic
            && object.custom
            && !layering::layers_fixed(&object.params, &object.profile)
        {
            return Err("Variable layer height is not supported with Organic supports.".into());
        }
    }
    let uneven = (objects.iter()).any(|object| object.raft_layers != objects[0].raft_layers);
    Ok((uneven && has_tower(settings)?).then_some(
        "The prime tower requires that all objects are printed over the same number of raft layers.",
    ))
}

/// Objects of different layers over one prime tower (Print.cpp
/// `wipe_tower_mixed_layering`): what the tower's layers and its size go
/// by.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Mixed {
    /// The finest and the coarsest object's layer height.
    pub(crate) finest: f64,
    pub(crate) coarsest: f64,
    /// Each object, in the plate's order; its filaments are for the
    /// pipeline to say.
    pub(crate) objects: Vec<edge_tower::PlateObject>,
    /// Whether an object's layers vary, so that the finest layer is looked
    /// for height by height.
    pub(crate) local: bool,
    /// Whether they are over a prime tower; without one they may still
    /// share their tool passes (`crate::shared_pass`).
    pub(crate) tower: bool,
}

/// Whether the objects' layers differ (MixedLayeringTower.cpp
/// `mixed_layering_differs`): by layer height, or where one has layers of
/// its own by their profiles, each against the tallest's as far as the
/// shorter goes.
fn differ(objects: &[Object]) -> bool {
    let first = &objects[0];
    if (objects.iter())
        .any(|object| (object.params.layer_height - first.params.layer_height).abs() > EPSILON)
    {
        return true;
    }
    if !objects.iter().any(|object| object.custom) {
        return false;
    }
    let end = |profile: &[f64]| profile[profile.len() - 2];
    let mut tallest = 0;
    for (index, object) in objects.iter().enumerate() {
        if end(&object.profile) > end(&objects[tallest].profile) {
            tallest = index;
        }
    }
    // A profile is pairs of a height above the bed and a layer height. Its
    // last height is the object's own top, which says nothing of its
    // layers: the reference compares that too, and takes a short and a
    // tall object of the same layers for different ones. They are where the
    // shorter's last five are tuned to its height (`precise_z_height`).
    let tuned = |object: &Object| {
        let layers = |tuned| layering::object_layers(&object.params, &object.profile, tuned);
        object.precise_z && !agree(&layers(true), &layers(false))
    };
    let eps = 0.5 * EPSILON;
    let tallest = &objects[tallest].profile;
    objects.iter().any(|object| {
        let top = object.profile.len() - 2;
        (object.profile.iter().zip(tallest).enumerate()).any(|(at, (own, other))| {
            if at == top {
                own - other > eps || other - own > eps && tuned(object)
            } else {
                (own - other).abs() > eps
            }
        })
    })
}

/// The objects whose layers differ over a prime tower, or what the
/// reference refuses of such a tower (Print.cpp
/// `mixed_layering_tower_exclusion`). Neither where they do not differ, and
/// without a tower where what is refused over one is so
/// (`shared_pass_layering_without_tower`).
fn mixed(
    settings: &Settings,
    objects: &[Object],
) -> Result<(Option<Mixed>, Option<&'static str>), Failure> {
    if objects.len() < 2 || !differ(objects) {
        return Ok((None, None));
    }
    let tower = has_tower(settings)?;
    if let Some(refused) = excluded(settings, objects, tower)? {
        return Ok((None, tower.then_some(refused)));
    }
    let first = objects[0].first_print;
    let heights = objects.iter().map(|object| object.params.layer_height);
    let finest = heights.clone().fold(f64::INFINITY, f64::min);
    let coarsest = heights.fold(0.0, f64::max);
    let mixed = Mixed {
        finest,
        coarsest,
        local: objects.iter().any(|object| object.custom),
        tower,
        objects: (objects.iter())
            .map(|object| edge_tower::PlateObject {
                tops: layering::object_layers(&object.params, &object.profile, object.precise_z)
                    .into_iter()
                    .map(|(_, top)| top)
                    .collect(),
                // Without a profile or ranges the reference's estimate knows
                // nothing of the last five.
                planned: layering::object_layers(
                    &object.params,
                    &object.profile,
                    object.precise_z && object.custom,
                )
                .into_iter()
                .map(|(_, top)| top)
                .collect(),
                // `mixed_layering_object_zs`: another layer while its
                // middle stays under the top.
                at_finest: std::iter::once(first)
                    .chain(
                        (1u32..30_000)
                            .take_while(|k| {
                                first + (f64::from(*k) - 0.5) * finest < object.params.height
                            })
                            .map(|k| first + f64::from(k) * finest),
                    )
                    .collect(),
                filaments: Vec::new(),
            })
            .collect(),
    };
    Ok((Some(mixed), None))
}

/// What stands in the way of objects of different layers sharing a prime
/// tower's layers, or their tool passes: with a `tower`, its own limits
/// too.
fn excluded(
    settings: &Settings,
    objects: &[Object],
    tower: bool,
) -> Result<Option<&'static str>, Failure> {
    let first = objects[0].first_print;
    if (objects.iter()).any(|object| (object.first_print - first).abs() > EPSILON) {
        return Ok(Some(
            "The prime tower can print objects with different layer heights only when they share \
             the first layer height. Set an initial layer height above 0, or give all objects the \
             same layer height.",
        ));
    }
    if objects.iter().any(|object| object.raft_layers > 0) {
        return Ok(Some(
            "The prime tower cannot yet print objects with different layer heights over a raft. \
             Remove the raft, or give all objects the same layer height.",
        ));
    }
    let nozzles: Vec<f64> = (settings.floats("nozzle_diameter")?.unwrap_or_default())
        .into_iter()
        .flatten()
        .collect();
    if nozzles.iter().any(|nozzle| *nozzle != nozzles[0])
        || crate::rack::physical_nozzles(settings).is_some()
    {
        return Ok(Some(
            "The prime tower cannot print objects with different layer heights on a printer with \
             nozzles of different sizes. Give all objects the same layer height.",
        ));
    }
    let on = |key: &str| -> Result<bool, Failure> { Ok(settings.flag(key)? == Some(true)) };
    let photographed = settings.text("timelapse_type") == Some("1");
    // A tower that is photographed keeps every layer.
    if tower && !photographed && on("wipe_tower_no_sparse_layers")? {
        return Ok(Some(
            "The prime tower cannot yet print objects with different layer heights with \
             \"No sparse layers\" on. Turn it off, or give all objects the same layer height.",
        ));
    }
    if photographed {
        return Ok(Some(
            "The prime tower cannot yet print objects with different layer heights with a smooth \
             timelapse. Use the traditional timelapse, or give all objects the same layer height.",
        ));
    }
    if tower && on("wipe_tower_sparse_layers_combination")? {
        return Ok(Some(
            "The prime tower cannot yet print objects with different layer heights with \
             \"Combine sparse layers\" on. Turn it off, or give all objects the same layer height.",
        ));
    }
    if on("dithering_local_z_mode")? {
        return Ok(Some(OVER_A_MIXED_FILAMENT));
    }
    if settings.text("print_sequence") == Some("by object") {
        return Ok(Some(
            "The prime tower cannot print objects with different layer heights by object. Print by \
             layer, or give all objects the same layer height.",
        ));
    }
    Ok(None)
}

/// Why no prime tower stands beside objects of different layer heights where
/// a mixed filament prints any of them.
const OVER_A_MIXED_FILAMENT: &str = "The prime tower cannot yet print objects with different layer \
     heights when the plate uses a mixed filament (Local-Z or mixed color sublayers). Give all \
     objects the same layer height.";

impl Layering {
    /// Takes the layers apart again where a mixed filament prints any of the
    /// objects, which only the plate's filaments tell.
    pub(crate) fn with_a_mixed_filament(&mut self, settings: &Settings) -> Result<(), Failure> {
        if self.mixed.take().is_some() && has_tower(settings)? {
            self.tower_refused = Some(OVER_A_MIXED_FILAMENT);
        }
        Ok(())
    }
}

/// The group a body is sliced in.
fn group_of_body(layering: &Layering, own: &[crate::OwnObject], body: &edge_3mf::Body) -> usize {
    // An object with nothing of its own set has no part to be found by.
    (body.part)
        .and_then(|(at, _)| own.get(at))
        .map(|object| object.object)
        .or(body.object)
        .and_then(|place| layering.group_of.get(place))
        .copied()
        .unwrap_or(0)
}

/// Slices each group of objects at its own layers (`stage`, given the
/// group, its bodies, its painted objects, its objects' meshes and their
/// places on the plate) and
/// gives each group's, for [`lay_together`].
pub(crate) fn slice_groups(
    layering: &Layering,
    bodies: &[edge_3mf::Body],
    own: &[crate::OwnObject],
    painted: [&[edge_3mf::Painted]; 2],
    objects: &[edge_mesh::Mesh],
    mut stage: impl FnMut(
        usize,
        &[edge_3mf::Body],
        [&[edge_3mf::Painted]; 2],
        &[edge_mesh::Mesh],
        &[usize],
    ) -> Result<ObjectStage, Failure>,
) -> Result<Vec<ObjectStage>, Failure> {
    // A painted object's group: the object whose bounds are its parts'.
    let bounds_of = |meshes: &mut dyn Iterator<Item = &edge_mesh::Mesh>| {
        meshes
            .filter_map(edge_mesh::Mesh::bounds)
            .reduce(|(lo, hi), (low, high)| {
                (
                    std::array::from_fn(|i| lo[i].min(low[i])),
                    std::array::from_fn(|i| hi[i].max(high[i])),
                )
            })
    };
    let group_of_painted = |object: &edge_3mf::Painted| -> Result<usize, Failure> {
        let own = bounds_of(&mut object.parts.iter());
        let place = objects
            .iter()
            .position(|mesh| own.is_some() && mesh.bounds() == own)
            .ok_or("paint on an object that cannot be told among objects of their own layer heights: not done")?;
        Ok(layering.group_of.get(place).copied().unwrap_or(0))
    };
    let mut painted_group = [Vec::new(), Vec::new()];
    for (groups, painted) in painted_group.iter_mut().zip(painted) {
        for object in painted {
            groups.push(group_of_painted(object)?);
        }
    }
    let mut stages: Vec<ObjectStage> = Vec::new();
    for group in 0..=layering.groups.len() {
        let mine: Vec<edge_3mf::Body> = (bodies.iter())
            .filter(|body| group_of_body(layering, own, body) == group)
            .cloned()
            .collect();
        if mine.is_empty() {
            continue;
        }
        let mine_painted: [Vec<edge_3mf::Painted>; 2] = std::array::from_fn(|kind| {
            (painted[kind].iter().zip(&painted_group[kind]))
                .filter(|(_, at)| **at == group)
                .map(|(object, _)| object.clone())
                .collect()
        });
        let places: Vec<usize> = (0..objects.len())
            .filter(|place| layering.group_of.get(*place).copied().unwrap_or(0) == group)
            .collect();
        let mine_objects: Vec<edge_mesh::Mesh> = (places.iter())
            .map(|place| objects[*place].clone())
            .collect();
        let mut made = stage(
            group,
            &mine,
            [&mine_painted[0], &mine_painted[1]],
            &mine_objects,
            &places,
        )?;
        // Which group each support line is laid by, and each object's
        // first layer is made up for.
        made.support_group = (made.supports.iter())
            .map(|lines| vec![group; lines.len()])
            .collect();
        for first in &mut made.first_layers {
            first.group = group;
        }
        for raft in &mut made.rafts {
            raft.group = group;
        }
        stages.push(made);
    }
    Ok(stages)
}

/// Unites the islands of several layers' walls, each group's after the
/// last.
fn add_walls(into: &mut Perimeters, from: &Perimeters) {
    let offset = into.loops.len();
    into.loops.extend(from.loops.iter().cloned());
    into.islands.extend(
        from.islands
            .iter()
            .map(|range| range.start + offset..range.end + offset),
    );
    into.infill.extend(from.infill.iter().cloned());
    into.infill_no_overlap
        .extend(from.infill_no_overlap.iter().cloned());
    into.gap_fill.extend(from.gap_fill.iter().cloned());
    into.gaps_skipped += from.gaps_skipped;
    into.over_air.extend(from.over_air.iter().cloned());
}

/// Each group's layers laid together by their tops, layers whose tops are
/// within `EPSILON` of one another as one, at the middle of them
/// (GCode.cpp `collect_layers_to_print`).
pub(crate) fn lay_together(mut stages: Vec<ObjectStage>) -> ObjectStage {
    if stages.len() == 1 {
        return stages.pop().expect("one stage");
    }
    // Every layer of every group by its top, the lower first and, at one
    // top, in the order of the groups.
    let mut ordering: Vec<(f64, usize, usize)> = Vec::new();
    for (group, stage) in stages.iter().enumerate() {
        for index in 0..stage.layers.len() {
            ordering.push((stage.heights.top_of(index), group, index));
        }
    }
    ordering.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut plate: Vec<(f64, Vec<(usize, usize)>)> = Vec::new();
    let mut i = 0;
    while i < ordering.len() {
        let mut j = i + 1;
        let zmax = ordering[i].0 + EPSILON;
        while j < ordering.len() && ordering[j].0 <= zmax {
            j += 1;
        }
        let top = 0.5 * (ordering[i].0 + ordering[j - 1].0);
        let mut members: Vec<(usize, usize)> =
            ordering[i..j].iter().map(|&(_, g, x)| (g, x)).collect();
        members.sort_unstable();
        plate.push((top, members));
        i = j;
    }
    let count = plate.len();
    // The regions: every group's keys, each with its filament.
    let mut keys: Vec<usize> = stages
        .iter()
        .flat_map(|stage| stage.keys.iter().copied())
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let slot_in = |stage: &ObjectStage, key: usize| stage.keys.iter().position(|own| *own == key);
    let used: Vec<usize> = keys
        .iter()
        .map(|key| {
            stages
                .iter()
                .find_map(|stage| slot_in(stage, *key).map(|slot| stage.used[slot]))
                .unwrap_or(1)
        })
        .collect();
    let settings_of: Vec<crate::regions::StageSettings> = keys
        .iter()
        .map(|key| {
            stages
                .iter()
                .find_map(|stage| slot_in(stage, *key).map(|slot| stage.stages[slot].clone()))
                .expect("a key of some group")
        })
        .collect();
    // A group's share of a layer in a region: its layer itself where it
    // has one region.
    let share = |stage: &ObjectStage, slot: usize, index: usize| -> Vec<ExPolygon> {
        match stage.shares.get(slot) {
            Some(own) => own[index].clone(),
            None => stage.layers[index].regions.clone(),
        }
    };
    let one_region = keys.len() == 1;
    let mut layers = Vec::with_capacity(count);
    let mut modelled = Vec::with_capacity(count);
    let mut below = Vec::with_capacity(count);
    // Where the groups' overhangs lie on support, for each of its own layer:
    // all of a group's is all there is about its outline.
    let landed = stages.iter().any(|stage| !stage.landings.is_empty());
    let mut landings = Vec::new();
    let mut planes = Vec::with_capacity(count);
    let mut shelter = Vec::with_capacity(count);
    // What lies under each object's slabs, whose regions are of no other
    // object (`crate::regions::Regions::set_apart`).
    let slabs = stages.iter().any(|stage| !stage.ground.is_empty());
    let mut ground: Vec<Vec<Option<Vec<ExPolygon>>>> = Vec::new();
    if slabs {
        ground.resize_with(keys.len(), || Vec::with_capacity(count));
    }
    let mut supports = Vec::with_capacity(count);
    let mut support_islands = Vec::with_capacity(count);
    let mut hanging = Vec::with_capacity(count);
    let mut support_group = Vec::with_capacity(count);
    let mut support_owner = Vec::with_capacity(count);
    let mut support_filament = Vec::with_capacity(count);
    let mut support_leans = Vec::with_capacity(count);
    let mut support_woven = Vec::with_capacity(count);
    let mut shares: Vec<Vec<Vec<ExPolygon>>> = vec![Vec::with_capacity(count); keys.len()];
    let mut walls_by: Vec<Vec<Perimeters>> = vec![Vec::with_capacity(count); keys.len()];
    // Where in its layer what is laid thinner lies: each in a region of one
    // object, and so of one group.
    let mut rises = crate::sublayers::Rises::new();
    for (slot, key) in keys.iter().enumerate() {
        for (group, stage) in stages.iter().enumerate() {
            let Some(own) = slot_in(stage, *key).and_then(|own| stage.rises.get(&own)) else {
                continue;
            };
            let theirs = rises.entry(slot).or_insert_with(|| vec![None; count]);
            for (lies, (_, members)) in theirs.iter_mut().zip(&plate) {
                let mine = members.iter().find(|(of, _)| *of == group);
                *lies = lies.or(mine.and_then(|(_, index)| own.get(*index).copied().flatten()));
            }
        }
    }
    let mut together = crate::mixed::Together::default();
    for (group, stage) in stages.iter().enumerate() {
        let own = |(_, members): &(_, Vec<(usize, usize)>)| {
            (members.iter().find(|(of, _)| *of == group)).map(|(_, index)| *index)
        };
        together.join(&stage.together, &plate.iter().map(own).collect::<Vec<_>>());
    }
    // On a layer several groups have a region on, as the first of them has it.
    let mut mixes: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
    for key in stages.iter().flat_map(|stage| stage.mixes.keys()) {
        let on = plate.iter().map(|(_, members)| {
            (members.iter())
                .find_map(|(group, index)| stages[*group].mixes.get(key)?.get(*index).copied())
                .unwrap_or_default()
        });
        mixes.entry(*key).or_insert_with(|| on.collect());
    }
    let mut surfaces_by: Vec<Vec<Vec<edge_infill::Surface>>> =
        vec![Vec::with_capacity(count); keys.len()];
    let mut fills_by: Vec<Vec<Vec<edge_extrusion::ExtrusionPath>>> =
        vec![Vec::with_capacity(count); keys.len()];
    let contoured = stages.iter().any(|stage| !stage.contours.is_empty());
    let mut contours: Vec<Vec<edge_contour::LayerProfiles>> = if contoured {
        vec![Vec::with_capacity(count); keys.len()]
    } else {
        Vec::new()
    };
    let outline = |stage: &ObjectStage, index: usize| -> Vec<ExPolygon> {
        stage
            .modelled
            .get(index)
            .unwrap_or(&stage.layers[index].regions)
            .clone()
    };
    for (_, members) in &plate {
        let mut layer = edge_slice::LayerRegions {
            z: stages[members[0].0].planes[members[0].1],
            regions: Vec::new(),
            by_filament: Vec::new(),
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        let (mut model, mut under, mut shelters, mut support) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let mut on_support: Vec<ExPolygon> = Vec::new();
        let (mut support_by, mut support_of) = (Vec::new(), Vec::new());
        let mut islands_of = Vec::new();
        let mut hangs = edge_support::Hanging::default();
        let (mut support_in, mut leans, mut woven) = (Vec::new(), Vec::new(), Vec::new());
        for &(group, index) in members {
            let stage = &stages[group];
            let own = &stage.layers[index];
            match stage.landings.get(index) {
                None | Some(Landing::Nowhere) => {}
                Some(Landing::Everywhere) => on_support.extend(about(&own.regions)),
                Some(Landing::On(areas)) => on_support.extend(areas.iter().cloned()),
                Some(Landing::Off(areas)) => {
                    let all = about(&own.regions);
                    on_support.extend(edge_clip::difference(&all, areas).unwrap_or(all));
                }
            }
            layer.regions.extend(own.regions.iter().cloned());
            layer.open_chains += own.open_chains;
            let merge = |into: &mut Vec<(usize, Vec<ExPolygon>)>,
                         from: &[(usize, Vec<ExPolygon>)]| {
                let from: Vec<(usize, Vec<ExPolygon>)> =
                    if from.is_empty() && !own.regions.is_empty() {
                        vec![(stage.keys[0], own.regions.clone())]
                    } else {
                        from.to_vec()
                    };
                for (key, regions) in from {
                    match into.iter_mut().find(|(own, _)| *own == key) {
                        Some((_, into)) => into.extend(regions),
                        None => into.push((key, regions)),
                    }
                }
                into.sort_by_key(|(key, _)| *key);
            };
            merge(&mut layer.by_filament, &own.by_filament);
            merge(&mut layer.cut_by_filament, &own.cut_by_filament);
            model.extend(outline(stage, index));
            if index > 0 {
                under.extend(outline(stage, index - 1));
            }
            shelters.extend(stage.shelter[index].iter().cloned());
            support.extend(stage.supports[index].iter().cloned());
            support_by.extend(stage.support_group[index].iter().copied());
            support_of.extend(stage.support_owner[index].iter().copied());
            support_in.extend(stage.support_filament[index].iter().copied());
            leans.extend(stage.support_leans[index].iter().cloned());
            woven.extend(stage.support_woven[index].iter().copied());
            let own = &stage.hanging[index];
            hangs.held.extend(own.held.iter().cloned());
            hangs.loose.extend(own.loose.iter().cloned());
            // Without them moves only retract more.
            if crate::pipeline::unite(&mut islands_of, stage.support_islands[index].clone())
                .is_err()
            {
                islands_of.clear();
            }
        }
        if one_region {
            layer.by_filament.clear();
            layer.cut_by_filament.clear();
        }
        for (slot, key) in keys.iter().enumerate() {
            let (mut walls, mut surfaces, mut fills, mut share_of) =
                (Perimeters::default(), Vec::new(), Vec::new(), Vec::new());
            let mut profiles = edge_contour::LayerProfiles::default();
            let mut under_slabs = None;
            for &(group, index) in members {
                let stage = &stages[group];
                let Some(own) = slot_in(stage, *key) else {
                    continue;
                };
                if let Some(theirs) = stage.ground.get(own) {
                    under_slabs = under_slabs.or_else(|| theirs[index].clone());
                }
                share_of.extend(share(stage, own, index));
                let perimeters = &stage.walls_by[own][index];
                add_walls(&mut walls, perimeters);
                surfaces.extend(stage.surfaces_by[own][index].iter().cloned());
                let paths = &stage.fills_by[own][index];
                fills.extend(paths.iter().cloned());
                if contoured {
                    match stage.contours.get(own).and_then(|layers| layers.get(index)) {
                        Some(theirs) if !theirs.is_empty() => {
                            profiles.loops.extend(theirs.loops.iter().cloned());
                            profiles.paths.extend(theirs.paths.iter().cloned());
                        }
                        // Nothing of the layer's contoured: a place kept
                        // for each of its lines, so that those that come
                        // after are laid by their own.
                        _ => {
                            profiles.loops.extend(perimeters.loops.iter().map(|_| None));
                            profiles.paths.extend(paths.iter().map(|_| None));
                        }
                    }
                }
            }
            shares[slot].push(share_of);
            walls_by[slot].push(walls);
            surfaces_by[slot].push(surfaces);
            fills_by[slot].push(fills);
            if slabs {
                ground[slot].push(under_slabs);
            }
            if contoured {
                contours[slot].push(profiles);
            }
        }
        planes.push(layer.z);
        layers.push(layer);
        modelled.push(model);
        below.push(under);
        shelter.push(shelters);
        if landed {
            landings.push(if on_support.is_empty() {
                Landing::Nowhere
            } else {
                Landing::On(on_support)
            });
        }
        supports.push(support);
        support_group.push(support_by);
        support_owner.push(support_of);
        support_filament.push(support_in);
        support_leans.push(leans);
        support_woven.push(woven);
        support_islands.push(islands_of);
        hanging.push(hangs);
    }
    if one_region && stages.iter().all(|stage| stage.shares.is_empty()) {
        shares.clear();
    }
    let tops: Vec<f64> = plate.iter().map(|(top, _)| *top).collect();
    let notes = |pick: fn(&ObjectStage) -> &Vec<String>| -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for stage in &stages {
            for note in pick(stage) {
                if !all.contains(note) {
                    all.push(note.clone());
                }
            }
        }
        all
    };
    let quality_notes = notes(|stage| &stage.quality_notes);
    let curved_blocks = (stages.iter())
        .flat_map(|stage| stage.curved_blocks.clone())
        .collect();
    let warnings = (stages.iter())
        .flat_map(|stage| stage.warnings.iter().cloned())
        .collect();
    let brim_feet = (stages.iter())
        .flat_map(|stage| stage.brim_feet.iter().cloned())
        .collect();
    let size_notes = notes(|stage| &stage.size_notes);
    let laying_remarks = notes(|stage| &stage.laying_remarks);
    let mut beds = crate::bed_slabs::Beds::default();
    for stage in &stages {
        beds.merge(&stage.beds);
    }
    let paint_notes = notes(|stage| &stage.paint_notes);
    let code_notes = notes(|stage| &stage.code_notes);
    let mut object_filaments: Vec<usize> = (stages.iter())
        .flat_map(|stage| stage.object_filaments.iter().copied())
        .collect();
    object_filaments.sort_unstable();
    object_filaments.dedup();
    let mut times = [std::time::Duration::ZERO; 7];
    for stage in &stages {
        for (sum, own) in times.iter_mut().zip(stage.times) {
            *sum += own;
        }
    }
    let body_keys = stages
        .iter()
        .flat_map(|stage| stage.body_keys.iter().copied())
        .collect();
    let first_layers = (stages.iter_mut())
        .flat_map(|stage| std::mem::take(&mut stage.first_layers))
        .collect();
    let rafts = (stages.iter_mut())
        .flat_map(|stage| std::mem::take(&mut stage.rafts))
        .collect();
    // Groups cut at the same heights lie on the layers of the tallest,
    // each on the layer below; only heights of their own make layers of
    // the plate's.
    let tallest = (0..stages.len())
        .rev()
        .max_by_key(|at| stages[*at].layers.len())
        .unwrap_or(0);
    let alike = stages[tallest].layers.len() == count
        && stages.iter().all(|stage| {
            (0..stage.layers.len()).all(|index| {
                (stage.heights.top_of(index) - stages[tallest].heights.top_of(index)).abs()
                    <= 0.5 * EPSILON
                    && (stage.heights.height_of(index) - stages[tallest].heights.height_of(index))
                        .abs()
                        <= 0.5 * EPSILON
            })
        });
    let own_layers = if alike && stages.iter().all(|stage| stage.own_layers.is_empty()) {
        Vec::new()
    } else {
        (stages.iter_mut())
            .flat_map(|stage| match std::mem::take(&mut stage.own_layers) {
                own if own.is_empty() => vec![edge_gcode::OwnLayers {
                    raft: 0,
                    tops: (0..stage.layers.len())
                        .map(|index| stage.heights.top_of(index))
                        .collect(),
                }],
                own => own,
            })
            .collect()
    };
    // What is said of supports not done: each group's own.
    let mut unsupported: Vec<String> = Vec::new();
    for stage in &stages {
        for note in &stage.support.unsupported {
            if !unsupported.contains(note) {
                unsupported.push(note.clone());
            }
        }
    }
    let shared_heights = alike.then(|| stages[tallest].heights.clone());
    let mut first = stages.swap_remove(0);
    first.support.unsupported = unsupported;
    ObjectStage {
        found: Vec::new(),
        // Only an object alone on the plate is given more fill.
        given: Vec::new(),
        open: Vec::new(),
        rises,
        mixes,
        heights: shared_heights.unwrap_or_else(|| {
            crate::layer_heights::LayerHeights::tops(
                first.heights.height_of(0),
                first.heights.height_of(0),
                &tops,
            )
        }),
        planes,
        first_layers,
        rafts,
        own_layers,
        brim_feet,
        layers,
        modelled,
        keys,
        used,
        shares,
        stages: settings_of,
        plate_stages: first.plate_stages,
        walls_by,
        surfaces_by,
        fills_by,
        shelter,
        contours,
        supports,
        support_islands,
        hanging,
        support_group,
        support_filament,
        support_leans,
        support_woven,
        support_owner,
        cutting: Default::default(),
        matching: None,
        support: first.support,
        infill: first.infill,
        object_filaments,
        quality_notes,
        curved_blocks,
        contoured: stages.iter().any(|stage| stage.contoured),
        warnings,
        size_notes,
        together,
        laying_remarks,
        beds,
        shared_anew: stages.iter().any(|stage| stage.shared_anew),
        paint_notes,
        code_notes,
        times,
        body_keys,
        below: (!alike).then_some(below),
        landings,
        ground,
    }
}

/// A box round a layer's outline with room for its walls: where all that
/// hangs over air on it lies.
fn about(regions: &[ExPolygon]) -> Vec<ExPolygon> {
    let points = || regions.iter().flat_map(|region| &region.contour.points);
    let room = edge_geom::scaled(1.0);
    let (Some(left), Some(right), Some(low), Some(high)) = (
        points().map(|point| point.x).min(),
        points().map(|point| point.x).max(),
        points().map(|point| point.y).min(),
        points().map(|point| point.y).max(),
    ) else {
        return Vec::new();
    };
    let corner = |x, y| edge_geom::Point2 { x, y };
    let (left, right, low, high) = (left - room, right + room, low - room, high + room);
    vec![ExPolygon {
        contour: edge_geom::Polygon {
            points: vec![
                corner(left, low),
                corner(right, low),
                corner(right, high),
                corner(left, high),
            ],
        },
        holes: Vec::new(),
    }]
}

/// An object's height ranges from the lowest up, cut clear of each other: of
/// two that overlap the one that starts first has what they share, and one
/// with nothing left is none (PrintApply.cpp `LayerRanges::assign`: "First
/// range trims the other ranges").
pub(crate) fn clear_of_each_other(
    mut ranges: Vec<edge_3mf::LayerRange>,
) -> Vec<edge_3mf::LayerRange> {
    const EPSILON: f64 = 1e-4;
    ranges.sort_by(|a, b| (a.min_z.total_cmp(&b.min_z)).then(a.max_z.total_cmp(&b.max_z)));
    let mut last = 0.0;
    ranges.retain_mut(|range| {
        if range.min_z > last + EPSILON {
            last = range.min_z;
        }
        range.min_z = last;
        let kept = range.max_z > last + EPSILON;
        if kept {
            last = range.max_z;
        }
        kept
    });
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_mesh::Mesh;

    /// A height range's layers may be as high as the nozzle is wide and no
    /// higher; of two nozzles the wider counts.
    #[test]
    fn a_ranges_layers_are_no_higher_than_the_nozzle() {
        let check = |nozzles: &str, filaments: &[usize], layer_height: f64| {
            let settings = Settings::from_json(&format!(
                r#"{{"nozzle_diameter": [{nozzles}], "filament_diameter": ["1.75", "1.75"]}}"#
            ))
            .unwrap();
            let range = HeightRange {
                low: 6.0,
                high: 14.4,
                layer_height,
            };
            check_range(&settings, filaments, &range).map_err(|failure| failure.to_string())
        };
        assert_eq!(
            check(r#""0.2""#, &[1], 0.24).unwrap_err(),
            "Height range 6 to 14.4 mm: The nozzle is 0.2 mm; layer height 0.24 mm is too high \
             (max 0.2 mm). Lower the layer height, or use a larger nozzle."
        );
        assert!(check(r#""0.2""#, &[1], 0.2).is_ok());
        assert!(check(r#""0.2", "0.4""#, &[1, 2], 0.24).is_ok());
        assert!(check(r#""0.2", "0.4""#, &[1], 0.24).is_err());
    }

    /// Two ranges that overlap are not laid one over the other: the lower has
    /// what they share.
    #[test]
    fn overlapping_height_ranges_are_cut_clear_of_each_other() {
        let spans = |ranges: &[(f64, f64)]| -> Vec<(f64, f64)> {
            let ranges = (ranges.iter()).map(|&(min_z, max_z)| edge_3mf::LayerRange {
                min_z,
                max_z,
                settings: Vec::new(),
            });
            (clear_of_each_other(ranges.collect()).iter())
                .map(|range| (range.min_z, range.max_z))
                .collect()
        };
        assert_eq!(
            spans(&[(4.0, 8.0), (1.0, 5.0), (2.0, 3.0)]),
            [(1.0, 5.0), (5.0, 8.0)]
        );
        // Of one and the same span the first alone is laid.
        assert_eq!(spans(&[(1.0, 5.0), (1.0, 5.0)]), [(1.0, 5.0)]);
        assert_eq!(spans(&[(5.0, 8.0), (1.0, 5.0)]), [(1.0, 5.0), (5.0, 8.0)]);
    }

    fn own(
        place: usize,
        settings: &[(&str, &str)],
        ranges: Vec<edge_3mf::LayerRange>,
    ) -> crate::OwnObject {
        crate::OwnObject {
            object: place,
            name: format!("object {place}"),
            filament: None,
            settings: settings
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            volumes: Vec::new(),
            ranges,
            support_paint: Vec::new(),
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
            layer_height_profile: None,
            solid: Mesh::default(),
        }
    }

    fn plate<'a>(settings: &'a Settings, heights: &'a [f64]) -> PlateLayers<'a> {
        PlateLayers {
            settings,
            layer_height: 0.2,
            first_layer_height: 0.2,
            heights,
            nozzles: &[],
            walls: &[],
            support_widths: &[],
            mixed: Box::leak(Box::default()),
            thinned: Box::leak(Box::default()),
        }
    }

    #[test]
    fn objects_that_set_nothing_of_their_heights_are_cut_at_the_plates() {
        let settings = Settings::from_json("{}").unwrap();
        let heights = [10.0, 5.0];
        let layering = settle(
            &plate(&settings, &heights),
            &[own(1, &[("wall_loops", "3")], Vec::new())],
        )
        .unwrap();
        assert!(layering.plain());
        // The plate's own layer height set again is no height of its own.
        let layering = settle(
            &plate(&settings, &heights),
            &[own(1, &[("layer_height", "0.2")], Vec::new())],
        )
        .unwrap();
        assert!(layering.plain());
    }

    #[test]
    fn an_object_of_its_own_height_is_a_group_of_its_own() {
        let settings = Settings::from_json("{}").unwrap();
        let heights = [10.0, 5.0, 4.0];
        let layering = settle(
            &plate(&settings, &heights),
            &[
                own(1, &[("layer_height", "0.12")], Vec::new()),
                own(2, &[("layer_height", "0.12")], Vec::new()),
            ],
        )
        .unwrap();
        assert_eq!(layering.group_of, vec![0, 1, 1]);
        assert_eq!(layering.groups.len(), 1);
        let layers = layering.groups[0].layers.as_ref().unwrap();
        // The first layer and then 0.12 mm layers to 5 mm.
        assert!((layers[0].1 - 0.2).abs() < 1e-9);
        assert!((layers[1].1 - 0.32).abs() < 1e-9);
        assert_eq!(layers.len(), 1 + ((5.0 - 0.2) / 0.12_f64).round() as usize);
    }

    #[test]
    fn with_a_precise_height_each_objects_last_layers_are_tuned_to_its_own() {
        let settings = |precise: &str| {
            Settings::from_json(&format!(
                r#"{{"precise_z_height": "{precise}", "min_layer_height": ["0.08"],
                    "max_layer_height": ["0.32"], "nozzle_diameter": ["0.4"]}}"#
            ))
            .unwrap()
        };
        // 4.05 mm and 4.0 mm are both 20 layers, and those of 4.0 mm end
        // where they should as they are.
        let heights = [10.05, 4.05, 4.05, 10.05, 4.0];
        let on = settings("1");
        let layering = settle(&plate(&on, &heights), &[]).unwrap();
        assert_eq!(layering.group_of, vec![0, 1, 1, 0, 0]);
        let layers = layering.groups[0].layers.as_ref().unwrap();
        assert_eq!(layers.len(), 20);
        assert!((layers[14].1 - 3.0).abs() < 1e-9);
        for (step, layer) in layers[15..].iter().enumerate() {
            assert!((layer.1 - 3.0 - 0.21 * (step + 1) as f64).abs() < 1e-9);
        }
        // Without a tower the tower's rule has nothing to say, and the
        // objects are of one layer height.
        assert_eq!((layering.mixed, layering.tower_refused), (None, None));

        // Off, all of them are cut at the plate's heights.
        let off = settings("0");
        assert!(settle(&plate(&off, &heights), &[]).unwrap().plain());
        // An object's own setting goes with its group.
        let one = own(1, &[("precise_z_height", "1")], Vec::new());
        let layering = settle(&plate(&off, &heights), &[one]).unwrap();
        assert_eq!(layering.group_of, vec![0, 1, 0, 0, 0]);
        let set = layering.groups[0].settings.flag("precise_z_height");
        assert_eq!(set.unwrap(), Some(true));
    }

    #[test]
    fn a_range_of_another_height_makes_the_objects_layers_its_own() {
        let settings = Settings::from_json("{}").unwrap();
        let heights = [10.0];
        let range = edge_3mf::LayerRange {
            min_z: 4.0,
            max_z: 6.0,
            settings: vec![("layer_height".into(), "0.1".into())],
        };
        let layering = settle(
            &plate(&settings, &heights),
            &[own(0, &[], vec![range.clone()])],
        )
        .unwrap();
        assert_eq!(layering.group_of, vec![1]);
        assert_eq!(layering.groups[0].layers.as_ref().unwrap().len(), 60);
        // A range at the plate's height is none of its own.
        let same = edge_3mf::LayerRange {
            settings: vec![("layer_height".into(), "0.2".into())],
            ..range
        };
        assert!(
            settle(&plate(&settings, &heights), &[own(0, &[], vec![same])])
                .unwrap()
                .plain()
        );
    }

    #[test]
    fn the_prime_tower_follows_the_finest_of_objects_of_different_heights() {
        let settings = Settings::from_json(
            r#"{"enable_prime_tower": "1", "filament_diameter": ["1.75", "1.75"]}"#,
        )
        .unwrap();
        let heights = [10.0, 5.0];
        let mixed = |own: &[_]| settle(&plate(&settings, &heights), own).unwrap().mixed;
        assert_eq!(mixed(&[]), None);
        let finer = mixed(&[own(1, &[("layer_height", "0.12")], Vec::new())]).unwrap();
        assert_eq!(
            (finer.finest, finer.coarsest, finer.local),
            (0.12, 0.2, false)
        );
        // 0.2 mm, then the 9.8 mm left in layers of 0.12 mm: 81.7 of them.
        assert_eq!(finer.objects[0].tops.len(), 50);
        assert_eq!(finer.objects[0].at_finest.len(), 83);
        // A range on one object of two of the same height.
        let range = edge_3mf::LayerRange {
            min_z: 1.0,
            max_z: 2.0,
            settings: vec![("layer_height".into(), "0.1".into())],
        };
        let local = mixed(&[own(1, &[], vec![range.clone()])]).unwrap();
        assert_eq!((local.finest, local.local), (0.2, true));
        // The same range on both: their layers do not differ.
        let both = [
            own(0, &[], vec![range.clone()]),
            own(1, &[], vec![range.clone()]),
        ];
        assert_eq!(mixed(&both), None);
        // They do where the shorter's last five are tuned to its height.
        let tuned = Settings::from_json(
            r#"{"enable_prime_tower": "1", "filament_diameter": ["1.75", "1.75"],
                "precise_z_height": "1"}"#,
        )
        .unwrap();
        let of = |short: f64| {
            let heights = [10.0, short];
            settle(&plate(&tuned, &heights), &both).unwrap().mixed
        };
        assert_eq!(of(5.0), None);
        assert!(of(5.05).is_some());
    }

    #[test]
    fn the_prime_tower_refuses_what_the_reference_does_of_different_heights() {
        let heights = [10.0, 5.0];
        let told = |extra: &str| {
            let settings = Settings::from_json(&format!(
                r#"{{"enable_prime_tower": "1", "filament_diameter": ["1.75", "1.75"]{extra}}}"#
            ))
            .unwrap();
            settle(
                &plate(&settings, &heights),
                &[own(1, &[("layer_height", "0.12")], Vec::new())],
            )
            .unwrap()
            .tower_refused
        };
        assert_eq!(told(""), None);
        for (extra, says) in [
            (
                r#", "nozzle_diameter": ["0.4", "0.6"]"#,
                "nozzles of different sizes",
            ),
            (
                r#", "wipe_tower_no_sparse_layers": "1""#,
                "No sparse layers",
            ),
            (r#", "timelapse_type": "1""#, "smooth timelapse"),
            (
                r#", "wipe_tower_sparse_layers_combination": "1""#,
                "Combine sparse layers",
            ),
            (r#", "dithering_local_z_mode": "1""#, "mixed filament"),
            (r#", "print_sequence": "by object""#, "by object"),
            (r#", "raft_layers": "2""#, "over a raft"),
        ] {
            let error = told(extra).unwrap();
            assert!(error.contains(says), "{extra}: {error}");
        }
        // A mixed filament in use, which the settings alone do not tell.
        let two = r#"{"enable_prime_tower": "1", "filament_diameter": ["1.75", "1.75"]}"#;
        for (json, refused) in [(two, true), ("{}", false)] {
            let settings = Settings::from_json(json).unwrap();
            let lower = [own(1, &[("layer_height", "0.12")], Vec::new())];
            let mut layering = settle(&plate(&settings, &heights), &lower).unwrap();
            assert!(layering.mixed.is_some());
            layering.with_a_mixed_filament(&settings).unwrap();
            assert!(layering.mixed.is_none());
            assert_eq!(layering.tower_refused.is_some(), refused);
        }
        // It counts where the tower is sure, and else once there is one.
        let certain = |extra: &str, filaments: usize| {
            let settings = Settings::from_json(&format!(
                r#"{{"enable_prime_tower": "1", "filament_diameter": ["1.75", "1.75"]{extra}}}"#
            ));
            tower_is_certain(&settings.unwrap(), filaments).unwrap()
        };
        assert!(certain("", 2) && !certain("", 1));
        assert!(certain(r#", "timelapse_type": "1""#, 1));
        assert!(certain(r#", "consistent_layer_time": "1""#, 1));
        assert!(!certain(r#", "spiral_mode": "1""#, 2));
        // One filament: no tower, nothing refused.
        let one = Settings::from_json(
            r#"{"enable_prime_tower": "1", "filament_diameter": ["1.75"], "raft_layers": "2"}"#,
        )
        .unwrap();
        let layering = settle(
            &plate(&one, &heights),
            &[own(1, &[("layer_height", "0.12")], Vec::new())],
        )
        .unwrap();
        assert_eq!((layering.mixed, layering.tower_refused), (None, None));
    }

    /// Beside a tower the gap over a raft is one of whole layers: 0.1 mm
    /// asked for is 0.2 under layers of 0.2.
    #[test]
    fn beside_a_prime_tower_a_raft_leaves_whole_layers_free() {
        let gap = |extra: &str, used, copies| {
            let mut settings = Settings::from_json(&format!(
                r#"{{"enable_prime_tower": "1", "filament_diameter": ["1.75", "1.75"],
                    "raft_layers": "2", "raft_contact_distance": "0.1",
                    "independent_support_layer_height": "1"{extra}}}"#
            ))
            .unwrap();
            settle_support_heights(&mut settings, used, copies).unwrap();
            let support = edge_support::SupportSettings::from_settings(&settings).unwrap();
            let raft = raft_of(&settings, &support, 0.2, 0.2, &[1, 2], 0.3).unwrap();
            (raft.unwrap().gap.iter().sum::<f64>() * 100.0).round() / 100.0
        };
        assert_eq!(gap("", 2, 2), 0.2);
        // No tower: one filament, none asked for, or copy after copy.
        assert_eq!(gap("", 1, 2), 0.1);
        assert_eq!(gap(r#", "enable_prime_tower": "0""#, 2, 2), 0.1);
        let one_by_one = r#", "print_sequence": "by object""#;
        assert_eq!(gap(one_by_one, 2, 2), 0.1);
        // A tower to each copy, and a single copy, which has the plate's.
        let each = r#", "print_sequence": "by object", "prime_tower_per_object": "1""#;
        assert_eq!(gap(each, 2, 2), 0.2);
        assert_eq!(gap(one_by_one, 2, 1), 0.2);
    }

    #[test]
    fn organic_supports_refuse_a_variable_layer_height() {
        let settings = Settings::from_json(
            r#"{"enable_support": "1", "support_type": "tree(auto)", "support_style": "default"}"#,
        )
        .unwrap();
        let heights = [10.0];
        let range = edge_3mf::LayerRange {
            min_z: 4.0,
            max_z: 6.0,
            settings: vec![("layer_height".into(), "0.1".into())],
        };
        let error = settle(&plate(&settings, &heights), &[own(0, &[], vec![range])]).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Variable layer height is not supported with Organic supports."
        );
    }
}
