use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

use edge_3mf::Body;
use edge_adhesion::{AdhesionSettings, BrimKind, Footing};
use edge_config::{ConfigError, FloatOrPercent, Settings, Value};
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Landing, Role};
use edge_gcode::{PrintSettings, Summary};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled, unscaled};
use edge_infill::{InfillSettings, Surface};
use edge_mesh::Mesh;
use edge_perimeter::{Perimeters, WallSettings};
use edge_slice::LayerRegions;
use edge_support::SupportSettings;
use edge_tower::{Tower, TowerSettings};
use rayon::prelude::*;

use crate::features::Features;
use crate::prime_into_model::State as PrimeState;
use crate::regions::Whose;
use crate::warnings::Warning;
use crate::{Failure, Job, Stage, Watcher};

/// How long each stage took.
#[derive(Clone, Copy, Debug, Default)]
pub struct Timings {
    /// Every stage before the walls: cutting, paint and the compensations.
    pub slice: Duration,
    /// Of `slice`, cutting the meshes into layers and making overhangs
    /// printable; and sharing the layers out by painted colour.
    pub cut: Duration,
    pub paint: Duration,
    pub perimeters: Duration,
    pub supports: Duration,
    pub surfaces: Duration,
    pub fill: Duration,
    /// Tool order, prime tower, skirt and brim.
    pub around: Duration,
    /// Looking for paths that cross.
    pub conflicts: Duration,
    /// Waiting at the end for the seams' measure, made beside the rest.
    pub seams_wait: Duration,
}

/// Every layer's order of tools, and on a printer of two nozzles the
/// nozzle of each filament it goes by.
struct Settled {
    nozzles: Option<edge_gcode::NozzleMap>,
    grouped: Option<crate::grouping::Grouped>,
    orders: Vec<Vec<usize>>,
}

/// The objects on the plate as seams are placed by them: each one's
/// bounds across the bed and their middle; its surface and its printed
/// parts by themselves, for where they meet (a bare model's surface is its
/// one body); and the height the print stands on.
struct Seams {
    frames: Vec<(Point2, Point2, Point2)>,
    parts: Vec<edge_3mf::InstanceParts>,
    /// What each object sets of its seams for itself.
    own: Vec<OwnSeams>,
    bare: Option<edge_3mf::Surface>,
    /// How far each object's raft lifts it, in mm.
    lifts: Vec<f64>,
    floor: f64,
}

/// What an object sets of its seams for itself: where they go, whether to
/// where its parts meet, whether off overhangs, and whether a wall behind
/// another starts on round from it.
#[derive(Clone, Copy, Default)]
struct OwnSeams {
    seam: Option<edge_gcode::Seam>,
    part_joints: Option<bool>,
    off_overhangs: Option<bool>,
    staggered: Option<bool>,
}

impl Seams {
    /// The middle of the object a piece of a layer is of, which the
    /// reference holds its coordinates about: the object it is within the
    /// bounds of, or nearest to.
    fn middle_of(&self, region: &ExPolygon) -> Point2 {
        let Some(at) = region.contour.points.first() else {
            return Point2 { x: 0, y: 0 };
        };
        let off = |&&(min, max, _): &&(Point2, Point2, Point2)| {
            let across =
                |low: i64, at: i64, high: i64| i128::from((low - at).max(at - high).max(0));
            let (x, y) = (across(min.x, at.x, max.x), across(min.y, at.y, max.y));
            let area = i128::from(max.x - min.x) * i128::from(max.y - min.y);
            (x * x + y * y, area)
        };
        (self.frames.iter().min_by_key(off)).map_or(Point2 { x: 0, y: 0 }, |frame| frame.2)
    }

    /// Hands `then` the scene the seams are placed in, with each
    /// physical layer's outline and what was measured of the objects.
    fn scene<R>(
        &self,
        outlines: &[&[ExPolygon]],
        part_joints: bool,
        measured: Option<&edge_gcode::SeamMeasures>,
        then: impl FnOnce(&edge_gcode::SeamScene<'_>) -> R,
    ) -> R {
        let surface = |object: usize| {
            (self.parts.get(object).map(|object| &object.surface)).or(self.bare.as_ref())
        };
        fn triangles(mesh: &Mesh) -> edge_gcode::SeamPart<'_> {
            edge_gcode::SeamPart {
                vertices: &mesh.vertices,
                triangles: &mesh.triangles,
            }
        }
        // Each object's parts, for where they meet.
        let parts: Vec<Vec<edge_gcode::SeamPart<'_>>> = (0..self.frames.len())
            .map(|object| {
                (self.parts.get(object).into_iter())
                    .flat_map(|object| &object.parts)
                    .map(triangles)
                    .collect()
            })
            .collect();
        // And those that say where its seams go.
        let helpers: Vec<Vec<edge_gcode::SeamHelper<'_>>> = (0..self.frames.len())
            .map(|object| {
                (self.parts.get(object).into_iter())
                    .flat_map(|object| &object.helpers)
                    .map(|(asked, mesh)| edge_gcode::SeamHelper {
                        kind: match asked {
                            edge_3mf::PreciseSeam::Center => edge_gcode::PreciseSeam::Center,
                            edge_3mf::PreciseSeam::Left => edge_gcode::PreciseSeam::Left,
                            edge_3mf::PreciseSeam::Right => edge_gcode::PreciseSeam::Right,
                            edge_3mf::PreciseSeam::Enforced => edge_gcode::PreciseSeam::Enforced,
                            edge_3mf::PreciseSeam::Blocked => edge_gcode::PreciseSeam::Blocked,
                            edge_3mf::PreciseSeam::Neutral => edge_gcode::PreciseSeam::Neutral,
                        },
                        mesh,
                    })
                    .collect()
            })
            .collect();
        let own = |object: usize| self.own.get(object).copied().unwrap_or_default();
        let objects: Vec<edge_gcode::SeamObject<'_>> = (self.frames.iter().enumerate())
            .map(|(object, &(min, max, centre))| (object, (min, max, centre), own(object)))
            .map(|(object, (min, max, centre), own)| edge_gcode::SeamObject {
                min,
                max,
                centre,
                lift: self.lifts.get(object).copied().unwrap_or(0.0),
                mesh: surface(object).map(|surface| edge_gcode::SeamMesh {
                    parts: triangles(&surface.parts),
                    cut: triangles(&surface.cut),
                    place: surface.to_cutting,
                }),
                parts: &parts[object],
                alone: self.parts.get(object).is_some_and(|object| object.alone),
                enforcers: (self.parts.get(object)).map_or(&[], |object| &object.enforcers),
                blockers: (self.parts.get(object)).map_or(&[], |object| &object.blockers),
                helpers: &helpers[object],
                seam: own.seam,
                part_joints: own.part_joints,
                off_overhangs: own.off_overhangs,
                staggered: own.staggered,
            })
            .collect();
        then(&edge_gcode::SeamScene {
            outlines,
            objects: &objects,
            floor: self.floor,
            part_joints,
            measured,
        })
    }
}

/// One tool's turn on a layer.
pub(crate) struct Entry {
    /// Where in its layer it lies, for a layer thinner than that
    /// (`crate::sublayers`).
    pub(crate) rise: Option<crate::sublayers::Rise>,
    pub(crate) layer: usize,
    /// Which of the filaments in use, counting from 0.
    pub(crate) filament: usize,
    /// Whether it lays only the supports the change to it is flushed into,
    /// and a turn in the same filament the rest of the layer after it.
    pub(crate) flushes: bool,
    /// Whether it lays the walls and infill a change is flushed into, the
    /// rest of the filament's coming after it.
    pub(crate) ahead: bool,
    /// What it lays on the prime tower.
    pub(crate) lines: Vec<ExtrusionPath>,
    /// What the tool before it lays there first of all.
    pub(crate) before: Vec<ExtrusionPath>,
    /// Whether `before`, and what of `lines` is not a change's own, go at
    /// the first layer's speed.
    pub(crate) first_speed: (bool, bool),
    /// What the tool before it lays there first, when its filament is
    /// rammed before it is put away.
    pub(crate) ram: Option<edge_tower::Rammed>,
    /// Its way in through the tower's wall.
    pub(crate) enter: Vec<Point2>,
    /// The row of the tower the tool before it may cool over.
    pub(crate) cool: Option<[Point2; 2]>,
    /// How it lays its block, move by move, after a tool change: the
    /// first `laid` of `lines`.
    pub(crate) wipe: Option<edge_tower::Wipe>,
    /// On Bambu's tower, the visits this turn starts with.
    pub(crate) visits: Vec<edge_gcode::TowerVisit>,
    pub(crate) laid: usize,
}

impl Entry {
    /// The turn of a filament in use, by its place among them, that lays
    /// nothing on a prime tower.
    pub(crate) fn bare(layer: usize, filament: usize) -> Self {
        Self {
            rise: None,
            layer,
            filament,
            flushes: false,
            ahead: false,
            lines: Vec::new(),
            before: Vec::new(),
            first_speed: (false, false),
            ram: None,
            enter: Vec::new(),
            cool: None,
            wipe: None,
            laid: 0,
            visits: Vec::new(),
        }
    }

    /// `layer`, this turn as the writer takes it, with what it lays on the
    /// prime tower, whose left and right on the layer are `sides`; `banded`
    /// says whether the tower keeps a band to each kind of material.
    pub(crate) fn on_tower<'a>(
        &'a self,
        sides: Option<[f64; 2]>,
        banded: bool,
        layer: edge_gcode::Layer<'a>,
    ) -> edge_gcode::Layer<'a> {
        edge_gcode::Layer {
            ram: self.ram.as_ref().map(|ram| edge_gcode::Ram {
                lines: &ram.lines,
                speed: ram.speed,
                moves: &ram.moves,
                park: ram.park,
            }),
            enter: &self.enter,
            before: (!self.before.is_empty()).then_some(edge_gcode::TowerBefore {
                lines: &self.before,
                first_speed: self.first_speed.0,
                own_way: banded
                    && (self.before.iter()).any(|line| line.part == ExtrusionPath::TOWER_WALL),
            }),
            wipe: self.wipe.as_ref().map(|wipe| edge_gcode::TowerWipe {
                cool: self.cool,
                start: wipe.start,
                load: &wipe.load,
                strokes: &wipe.strokes,
                flow: wipe.flow,
                wipe_path: &wipe.wipe_path,
                sides,
            }),
            tower: &self.lines[self.laid..],
            tower_first: self.first_speed.1,
            visits: &self.visits,
            ..layer
        }
    }
}

/// A model sliced: every layer's walls, fill, supports and what goes
/// round them, ready to be written as G-code or drawn.
pub struct Sliced {
    pub bodies: Vec<Body>,
    /// The least and greatest corners of the model as loaded, in mm.
    pub bounds: ([f32; 3], [f32; 3]),
    /// Printing object by object: the copies in the order they are
    /// printed, by their place among the plate's labels
    /// (`crate::sequential`); none for a plate printed layer by layer.
    pub(crate) sequence: Option<Vec<usize>>,
    /// The settings sliced with, complete.
    pub settings: Settings,
    /// [`crate::Job::tools`].
    pub tools: Option<Vec<usize>>,
    /// Whether a mixed filament is laid in layers thinner than the print's
    /// (`crate::sublayers`).
    pub(crate) thin_passes: bool,
    pub layer_height: f64,
    pub first_layer_height: f64,
    /// Each layer's own height and top: the two above, but for the last
    /// layers where `precise_z_height` tuned them.
    heights: crate::layer_heights::LayerHeights,
    pub print: PrintSettings,
    pub walls: WallSettings,
    pub infill: InfillSettings,
    pub support: SupportSettings,
    pub adhesion: AdhesionSettings,
    pub tower_settings: TowerSettings,
    /// Where the prime tower was moved to, on which plate, if it was.
    pub(crate) tower_moved_to: Option<(usize, f64, f64)>,
    /// The prime tower took what the changes flush, on a printer whose
    /// firmware flushes by the volumes in the file's settings too: they are
    /// written as zeros (Print.cpp `exports_zeroed_flush_volumes`).
    pub(crate) flushes_zeroed: bool,
    /// The filaments' own temperatures, where supports print at another
    /// ([`crate::interface_temperature`]): what the file's settings name.
    pub(crate) own_temperatures: std::collections::BTreeMap<String, String>,
    /// What objects change the nozzle's temperature by.
    pub(crate) object_temperature: crate::object_temperature::Applied,
    /// One tool for everything, or a copy (`crate::print_mode`).
    pub(crate) in_mode: Option<crate::print_mode::InMode>,
    /// The slabs a larger nozzle lays on the bed.
    pub(crate) beds: crate::bed_slabs::Beds,
    /// What the filaments' flows changed in the settings, once the grouping
    /// had put them on nozzles that differ (`crate::by_flow`): it goes over
    /// the settings of a region or an object too.
    flow_settings: Option<Settings>,
    /// The way of grouping the project asks for, where the settings say
    /// "Manual" because the grouping is done ([`slice`]).
    map_mode: Option<String>,
    /// Where on the bed a bare model was put, when it was.
    pub centred: Option<(f64, f64)>,
    /// Elephant foot compensation in mm, and the layers it is spread over.
    pub elephant_foot: f64,
    pub elephant_layers: usize,
    pub layers: Vec<LayerRegions>,
    /// The first layers' outlines as modelled, before they were shrunk
    /// against elephant foot.
    modelled: Vec<Vec<ExPolygon>>,
    /// What lies under each layer's objects where objects of their own
    /// heights are laid together (`ObjectStage::below`).
    pub(crate) below: Option<Vec<Vec<ExPolygon>>>,
    /// What lies under each layer as one outline, where objects touch or
    /// overlap, which have an outline each; empty where none do.
    under_touching: Vec<Vec<ExPolygon>>,
    /// What of each layer comes to lie on support material; empty where
    /// nothing is laid any differently for it (`over_support_surfaces`).
    landings: Vec<Landing>,
    /// What lies under the slabs of each slot, by layer
    /// (`crate::slabs::OfPlate::ground`); empty without slabs.
    ground: Vec<Vec<Option<Vec<ExPolygon>>>>,
    /// The objects on the plate, as seams are placed by them: each one's
    /// bounds across the bed and their middle; its surface, with where
    /// in it the triangles of what is cut out of it start (none for a
    /// bare model, whose surface is its one body's); and the height the
    /// print stands on.
    seams: Arc<Seams>,
    /// How visible each object's surface is and where its parts meet.
    measured: Option<edge_gcode::SeamMeasures>,
    /// The filaments in use, by number from 1.
    pub used: Vec<usize>,
    /// The filament each region prints in, by number from 1: what walls,
    /// surfaces and fill are kept by (`crate::regions`). Without regions
    /// of their own settings, `used` itself.
    pub(crate) slots: Vec<usize>,
    /// Each of those regions' key, and the regions with settings of
    /// their own.
    pub(crate) keys: Vec<usize>,
    pub(crate) regions: crate::regions::Regions,
    /// Each filament's share of every layer; empty with one filament,
    /// whose share is the layer itself.
    shares: Vec<Vec<Vec<ExPolygon>>>,
    /// Walls, surfaces and fill, by filament in `used`, then by layer.
    pub walls_by: Vec<Vec<Perimeters>>,
    pub surfaces_by: Vec<Vec<Vec<Surface>>>,
    pub fills_by: Vec<Vec<Vec<ExtrusionPath>>>,
    /// Where on each layer a move to a fill line needs no retraction.
    pub shelter: Vec<Vec<ExPolygon>>,
    /// What more sparse fill each layer was given for its time; empty where
    /// none was asked for (`crate::short_layers`).
    pub given: Vec<Option<edge_gcode::GivenFill>>,
    /// What the lines contoured in height are laid by, by filament in
    /// `used` and layer as the walls and fill are; empty without Z
    /// contouring. And whether a contoured move is slowed for its height.
    contours: Vec<Vec<edge_contour::LayerProfiles>>,
    /// The curved tops among them, and what was accepted of the head they
    /// are laid with (`crate::tops`).
    curved_blocks: Vec<crate::tops::apply::Block>,
    /// Whether an object is laid with Z contouring.
    contoured: bool,
    accepted: crate::tops::limits::Accepted,
    pub supports: Vec<Vec<ExtrusionPath>>,
    /// Where on each layer a move to a line of a support's body needs no
    /// retraction.
    pub support_islands: Vec<Vec<ExPolygon>>,
    /// What of each layer hangs over the one below, held up by supports or by
    /// nothing: the "Supported overhangs" and "Unsupported overhangs" of the
    /// reference's Preview (`support_overhang_overlay`). For looking at alone.
    pub hanging: Vec<edge_support::Hanging>,
    /// The group of objects each support line is of, and the settings
    /// each group is sliced by where they are not the plate's
    /// (`crate::layering::Layering::groups`, from 1).
    pub(crate) support_group: Vec<Vec<usize>>,
    /// The copy each support line holds up, by its place among the labels.
    pub(crate) support_copy: Vec<Vec<usize>>,
    pub(crate) group_settings: Vec<Arc<Settings>>,
    support_tools: crate::support_filaments::Tools,
    /// The turn, an index into `entries`, each support line is laid in;
    /// empty where all of a layer's go with the turn that starts it.
    support_turn: Vec<Vec<usize>>,
    /// The groups of objects that stand on a raft.
    pub(crate) rafts: Vec<OverRaft>,
    /// The layers of its objects, where they are not simply the plate's.
    pub(crate) own_layers: Vec<edge_gcode::OwnLayers>,
    /// Whether any object on the plate asks for supports (PrintApply.cpp
    /// `m_support_used`).
    pub(crate) support_used: bool,
    /// Skirt and brim, by layer; the skirt's loops come first.
    pub around: Vec<Vec<ExtrusionLoop>>,
    pub skirt_loops: usize,
    /// The entry that lays each layer's skirt, by layer, where it is not
    /// the one that starts the layer (nozzles of two sizes); empty where
    /// it always is.
    pub(crate) skirt_turn: Vec<Option<usize>>,
    /// The skirts each entry lays, where each copy has one of its own, with
    /// the first entry of the layer that prints any of what the skirt goes
    /// round; empty with one skirt round everything.
    pub(crate) own_skirts: Vec<Vec<ExtrusionLoop>>,
    /// The brims laid with a slab and not on the first layer, by entry;
    /// empty without any.
    pub(crate) own_brims: Vec<Vec<ExtrusionLoop>>,
    /// By label, what each copy's object sets in its filament's place
    /// (`edge_config::object_own`), and the speed of its skirt; empty where
    /// none sets anything.
    pub(crate) objects_own: Vec<Vec<(String, String)>>,
    /// Whether each was cut for the nozzle of its turn, on nozzles of two
    /// sizes.
    pub(crate) skirts_apart: bool,
    /// What is left of the skirts cut to what a nozzle reaches, by turn.
    pub(crate) cut_skirts: Vec<Vec<ExtrusionPath>>,
    /// The brim shared out among the filaments by the wall it lies
    /// nearest (`brim_filament_source` "nearest_wall"), each piece with
    /// its filament by number from 1; None where each brim goes to the
    /// tool that starts the first layer.
    pub(crate) brim_shares: Option<Vec<(usize, edge_adhesion::BrimPiece)>>,
    /// The filament chosen for each object's brim (`brim_filament_id`), where
    /// it has a brim and one is chosen.
    brims_in: Vec<Option<usize>>,
    /// The filaments printing on each layer, in order, as indices into `used`.
    pub orders: Vec<Vec<usize>>,
    /// Tool changes on each layer.
    pub changes: Vec<usize>,
    pub tower: Tower,
    /// Whether the plate asks for a prime tower to each copy, printed object
    /// by object, and those there are, in the order they are printed
    /// (`crate::object_towers`).
    pub(crate) own_towers: bool,
    pub(crate) object_towers: Vec<crate::object_towers::ObjectTower>,
    /// The turns of each copy, in the order they are printed one after
    /// another.
    pub(crate) copy_turns: Vec<crate::object_towers::CopyTurns>,
    /// What the profile asks of the order of tools that is not followed.
    pub(crate) order_notes: Vec<String>,
    /// What the profile asks of painted colours that is not followed.
    pub(crate) paint_notes: Vec<String>,
    /// (layer, index into `used`, what that tool prints on the tower when
    /// its turn comes), in the order printed.
    pub(crate) entries: Vec<Entry>,
    /// The layers printed in one pass together.
    pub(crate) passes: crate::shared_pass::Passes,
    /// Things settled before slicing that the person should know of.
    pub remarks: Vec<String>,
    /// What of the print to look at before it is printed.
    pub warnings: Vec<Warning>,
    /// The lowest place where two things' lines cross, if any do. Such a
    /// plate is not fit to print; whoever slices says so, or refuses it.
    pub conflict: Option<crate::conflicts::Conflict>,
    /// Objects with layers nothing is laid on between those that print.
    /// They are not fit to print; whoever slices says so, or refuses them.
    pub empty_layers: Vec<crate::EmptyLayers>,
    /// Objects that are not whole: their mesh has a hole too wide to
    /// close, and what is behind it is not printed.
    pub open_outlines: Vec<crate::OpenOutlines>,
    /// The calibration sliced for, which the G-code changes from layer
    /// to layer.
    pub calibration: Option<crate::calib::CalibParams>,
    pub timings: Timings,
    /// The G-code the person set at layers, by the layer's top, and what
    /// of what was set there is not done (`crate::layer_codes`).
    pub(crate) codes: Vec<edge_gcode::AtLayer>,
    pub(crate) code_notes: Vec<String>,
    /// What the printer's templates are told of the plate as a whole.
    pub(crate) plate_facts: edge_gcode::Plate,
}

/// The object a point belongs to, for laying its sparse pattern, as
/// [`owner_of`] tells it; None where there are no objects.
fn frame_of(
    objects: &[(Point2, Point2, Point2)],
    turns: &[f64],
    point: Option<Point2>,
) -> Option<edge_infill::Frame> {
    let point = point?;
    let at = owner_of(objects, point);
    let &(low, high, middle) = objects.get(at)?;
    Some(edge_infill::Frame {
        origin: middle,
        bounds: Some((low, high)),
        turned: turns.get(at).copied().unwrap_or(0.0),
        body: None,
    })
}

/// Where each layer's sparse fill is made denser below top shells
/// (`under_top_infill_layers`), object by object, as each is set and has
/// its own highest top. `spacing` is a region's sparse line spacing on a
/// layer. Empty layers where nothing asks for it.
fn reinforced_layers(
    surfaces: &[Vec<Vec<edge_infill::Surface>>],
    settings: &[&edge_infill::InfillSettings],
    objects: &[(Point2, Point2, Point2)],
    outlines: &[&[ExPolygon]],
    spacing: &dyn Fn(usize, usize) -> Result<f64, Failure>,
) -> Result<Vec<Vec<ExPolygon>>, Failure> {
    use edge_infill::SurfaceKind::{InternalSolid, Sparse, Top};
    let mut masks = vec![Vec::new(); outlines.len()];
    if settings.iter().all(|own| own.reinforcement.is_none()) {
        return Ok(masks);
    }
    // Each object by its bounds; anything in none of them together.
    let object_of = |surface: &edge_infill::Surface| {
        frame_of(objects, &[], surface.area.contour.points.first().copied())
            .map(|frame| (frame.origin, frame.bounds))
    };
    let mut found = Vec::new();
    for surface in surfaces.iter().flatten().flatten() {
        let object = object_of(surface);
        if !found.contains(&object) {
            found.push(object);
        }
    }
    for object in found {
        let mut how = None;
        let mut columns = vec![edge_infill::Column::default(); outlines.len()];
        for (slot, layers) in surfaces.iter().enumerate() {
            let own = settings[slot];
            let density = own.sparse_infill_density_percent / 100.0;
            let shelled = own.top_shell_layers > 0 && own.top_surface_density > 0.0;
            for (index, layer) in layers.iter().enumerate() {
                let column = &mut columns[index];
                let mut any = false;
                for surface in layer.iter().filter(|surface| object_of(surface) == object) {
                    any = true;
                    let area = || surface.area.clone();
                    match surface.kind {
                        Top if shelled => column.tops.push(area()),
                        InternalSolid => column.solid.push(area()),
                        Sparse if own.can_reinforce && density > 0.0 => {
                            column.sparse.push(area());
                            if (own.reinforcement).is_some_and(|how| density >= how.density) {
                                column.dense.push(area());
                            }
                        }
                        _ => {}
                    }
                }
                if any {
                    // One for all its regions: a part cannot set it.
                    how = how.or(own.reinforcement);
                    column.outline = Some(outlines[index]);
                    if own.can_reinforce && density > 0.0 {
                        column.spacing = column.spacing.max(spacing(slot, index)?);
                    }
                }
            }
        }
        if let Some(how) = how {
            let own = edge_infill::reinforced(&columns, &how)?;
            for (mask, own) in masks.iter_mut().zip(own) {
                mask.extend(own);
            }
        }
    }
    Ok(masks)
}

/// An object's first layer as the brim sees it: its number, its
/// footprint, how tall it stands, and the first layer as printed where its
/// brim follows that (`edge_adhesion::Footing`).
type Footprint = (usize, Vec<ExPolygon>, f64, Option<Vec<ExPolygon>>);

/// Where an object with nothing on the bed is taken to be: a kilometre off,
/// so that nothing is ever nearest to it.
const NOWHERE: Point2 = Point2 {
    x: 1_000_000_000_000,
    y: 1_000_000_000_000,
};

/// The bounds of each object's first layer, for [`owner_of`].
fn footprint_bounds(footprints: &[Footprint]) -> Vec<(Point2, Point2, Point2)> {
    footprints
        .iter()
        .map(|(_, footprint, ..)| {
            let points = footprint.iter().flat_map(|island| &island.contour.points);
            let (mut low, mut high) = (
                Point2 {
                    x: Coord::MAX,
                    y: Coord::MAX,
                },
                Point2 {
                    x: Coord::MIN,
                    y: Coord::MIN,
                },
            );
            for point in points {
                (low.x, low.y) = (low.x.min(point.x), low.y.min(point.y));
                (high.x, high.y) = (high.x.max(point.x), high.y.max(point.y));
            }
            if low.x > high.x {
                return (NOWHERE, NOWHERE, NOWHERE);
            }
            (low, high, low)
        })
        .collect()
}

/// The brim shared out among the filaments by the first layer's walls
/// (`edge_adhesion::share_brim`): each region's walls in its filament
/// (`used`, by number from 1), each wall's object the one of `footprints`
/// whose bounds hold its first point, else the nearest, for the
/// reference's tie between two filaments by object area.
fn nearest_wall_brim(
    brim: &[ExtrusionLoop],
    footprints: &[Footprint],
    walls_by: &[Vec<Perimeters>],
    used: &[usize],
) -> Option<Vec<(usize, edge_adhesion::BrimPiece)>> {
    let bounds = footprint_bounds(footprints);
    let areas = footprints
        .iter()
        .map(|(_, footprint, ..)| footprint.iter().map(ExPolygon::area_mm2).sum())
        .collect();
    let mut samples = edge_adhesion::WallSamples::new(areas);
    for (walls, filament) in walls_by.iter().zip(used) {
        let Some(first) = walls.first() else {
            continue;
        };
        for wall in &first.loops {
            let Some(start) = wall.polygon.points.first() else {
                continue;
            };
            let object = if bounds.is_empty() {
                0
            } else {
                owner_of(&bounds, *start)
            };
            samples.add_wall(&wall.polygon.points, *filament, object);
        }
    }
    edge_adhesion::share_brim(brim, &samples)
}

/// How far `point` lies outside an object's bounds, squared.
fn outside((low, high, _): &(Point2, Point2, Point2), point: Point2) -> i128 {
    let dx = (low.x - point.x).max(point.x - high.x).max(0);
    let dy = (low.y - point.y).max(point.y - high.y).max(0);
    i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy)
}

/// Which of `objects` a loop of brim is laid for: the one it is never as
/// far from as from the others. Where it starts may lie nearer a
/// neighbour. By their bounds, and by their outlines where the loop lies
/// within the bounds of one: it may go round another that stands in that
/// one's hole.
fn laid_round(
    objects: &[(Point2, Point2, Point2)],
    footprints: &[&[ExPolygon]],
    line: &ExtrusionLoop,
) -> usize {
    let points = &line.polygon.points;
    let farthest = |at: usize| {
        let by_bounds = points.iter().map(|point| outside(&objects[at], *point));
        by_bounds.max()
    };
    if objects.len() < 2 || (0..objects.len()).all(|at| farthest(at) != Some(0)) {
        return (0..objects.len())
            .min_by_key(|at| farthest(*at))
            .unwrap_or(0);
    }
    let mut nearest = (i128::MAX, 0);
    for (at, footprint) in footprints.iter().enumerate() {
        // No outline is nearer than its bounds.
        if farthest(at).is_none_or(|far| far >= nearest.0) {
            continue;
        }
        let far = points.iter().map(|point| {
            let on = edge_adhesion::nearest_on(footprint, *point);
            let (dx, dy) = (i128::from(on.x - point.x), i128::from(on.y - point.y));
            dx * dx + dy * dy
        });
        let far = far.max().unwrap_or(0);
        if far < nearest.0 {
            nearest = (far, at);
        }
    }
    nearest.1
}

/// Which of `objects` (bounds and middle) an island starting at `point`
/// belongs to: of those whose bounds hold it, the one with the smallest
/// bounds, so an object stood inside another's outline is told from it;
/// else the one whose bounds are nearest. An outline may lie some nanometres
/// out of its object's bounds, or as far as it was grown.
pub(crate) fn owner_of(objects: &[(Point2, Point2, Point2)], point: Point2) -> usize {
    let area = |(low, high, _): &(Point2, Point2, Point2)| {
        i128::from(high.x - low.x) * i128::from(high.y - low.y)
    };
    // Squared, a micron.
    let near = i128::from(scaled(0.001)).pow(2);
    let off = |at: usize| Some(outside(&objects[at], point)).filter(|off| *off > near);
    (0..objects.len())
        .min_by_key(|&at| (off(at), area(&objects[at])))
        .unwrap_or(0)
}

/// The islands of each layer by the object each belongs to, out of whose
/// bounds they may be `grown`.
fn islands_by_object(
    layers: &[&[ExPolygon]],
    objects: &[(Point2, Point2, Point2)],
    grown: Coord,
) -> Vec<Vec<Vec<ExPolygon>>> {
    let mut by = vec![vec![Vec::new(); layers.len()]; objects.len()];
    for (index, layer) in layers.iter().enumerate() {
        for island in layer.iter() {
            if !island.contour.points.is_empty() {
                let owner = crate::owners::of_island(objects, island, grown);
                by[owner][index].push(island.clone());
            }
        }
    }
    by
}

/// Whether the boxes of any two objects touch, as seen from above, grown by
/// `reach` mm.
fn touch(objects: &[Mesh], reach: f32) -> bool {
    let mut boxes: Vec<_> = objects.iter().filter_map(Mesh::bounds).collect();
    for (low, high) in &mut boxes {
        for axis in 0..2 {
            low[axis] -= reach;
            high[axis] += reach;
        }
    }
    boxes.sort_by(|(a, _), (b, _)| a[0].total_cmp(&b[0]));
    (boxes.iter().enumerate()).any(|(at, (low, high))| {
        (boxes[at + 1..].iter())
            .take_while(|(other, _)| other[0] <= high[0])
            .any(|(other_low, other_high)| other_low[1] <= high[1] && low[1] <= other_high[1])
    })
}

/// The last layer of each object: a plate is sliced as one, and a layer
/// that is some object's last may be an inner one of a taller object.
struct Ends {
    objects: Vec<(Point2, Point2, Point2)>,
    /// How far out of them an island may lie.
    grown: Coord,
    last: Vec<usize>,
    count: usize,
}

impl Ends {
    /// Of a print of `count` layers, where `layers_of` says how many the
    /// object at a place has, given the top its mesh has. A bare model is
    /// one object, and ends with the print.
    fn new(
        objects: &[Mesh],
        grown: Coord,
        count: usize,
        layers_of: impl Fn(usize, f32) -> usize,
    ) -> Self {
        let mut ends = Self {
            objects: Vec::with_capacity(objects.len()),
            grown,
            last: Vec::with_capacity(objects.len()),
            count,
        };
        for (at, (lo, hi)) in (objects.iter().enumerate())
            .filter_map(|(at, object)| object.bounds().map(|bounds| (at, bounds)))
        {
            let (low, high) = (
                Point2::from_mm(lo[0].into(), lo[1].into()),
                Point2::from_mm(hi[0].into(), hi[1].into()),
            );
            ends.objects.push((low, high, low));
            ends.last.push(layers_of(at, hi[2]).saturating_sub(1));
        }
        ends
    }

    /// The last layers of the objects that are not the tallest.
    fn below_the_plates(&self) -> Vec<usize> {
        let mut lasts = self.last.clone();
        lasts.retain(|last| last + 1 < self.count);
        lasts.sort_unstable();
        lasts.dedup();
        lasts
    }

    /// Whether `layer` is the last of an object that is not the tallest.
    fn some_end_below(&self, layer: usize) -> bool {
        layer + 1 < self.count && self.last.contains(&layer)
    }

    /// Whether `layer` is the last of the object standing at a point.
    fn at(&self, point: Point2, layer: usize) -> bool {
        match self.last.is_empty() {
            true => layer + 1 == self.count,
            false => self.last[owner_of(&self.objects, point)] == layer,
        }
    }

    /// The islands of a layer in runs of those whose object ends there and
    /// those whose goes on.
    fn runs<'a>(
        &self,
        islands: &'a [ExPolygon],
        layer: usize,
    ) -> impl Iterator<Item = (bool, &'a [ExPolygon])> {
        // By the whole of an island: a corner of an object that touches
        // another may be in the other's bounds as well.
        let ends = |island: &ExPolygon| match self.last.is_empty() {
            true => layer + 1 == self.count,
            false => {
                self.last[crate::owners::of_island(&self.objects, island, self.grown)] == layer
            }
        };
        let runs: Vec<(bool, &'a [ExPolygon])> = if self.some_end_below(layer) {
            (islands.chunk_by(|a, b| ends(a) == ends(b)))
                .map(|run| (run.first().is_some_and(ends), run))
                .collect()
        } else {
            vec![(layer + 1 == self.count, islands)]
        };
        runs.into_iter()
    }
}

/// Which of what hangs over air on each layer comes to lie on support
/// material (PrintObject.cpp `over_support_settings`,
/// `build_over_support_below`); none of it without a gap over the supports,
/// where the part is laid on them as on another part of itself. It goes by
/// what the settings say the supports hold up, before any is made.
fn landings_of(
    settings: &Settings,
    support: &SupportSettings,
    annotations: &edge_support::Annotations,
    count: usize,
) -> Result<Vec<Landing>, Failure> {
    if !support.enabled || support.top_z_distance <= 0.0 {
        return Ok(Vec::new());
    }
    // Every overhang is held up by supports that find them for themselves,
    // but for bridges where those are left out: all of them with normal
    // supports (`bridge_no_support`), the short ones with trees
    // (`max_bridge_length`, [`edge_infill::OverSupport::bridgeable`]).
    let all = support.auto
        && match support.style {
            edge_support::Style::Normal => !settings.flag("bridge_no_support")?.unwrap_or(false),
            edge_support::Style::Tree | edge_support::Style::OlderTree(_) => {
                support.interface_top_layers > 0 && !support.critical_regions_only
            }
        };
    let of = |areas: &[Vec<ExPolygon>], index: usize| areas.get(index).cloned().unwrap_or_default();
    (0..count)
        .map(|index| {
            // Grown a little (`slice_support_annotations`), as painted ones
            // come as thin strips.
            let mut blocked = of(&annotations.blockers, index);
            if !blocked.is_empty() {
                blocked = edge_clip::offset(&blocked, scaled(0.1), edge_clip::Join::MITER)?;
            }
            let asked = of(&annotations.enforcers, index);
            Ok(if index == 0 {
                Landing::Nowhere
            } else if all && blocked.is_empty() {
                Landing::Everywhere
            } else if all {
                Landing::Off(blocked)
            } else if asked.is_empty() {
                Landing::Nowhere
            } else {
                Landing::On(if blocked.is_empty() {
                    asked
                } else {
                    edge_clip::difference(&asked, &blocked)?
                })
            })
        })
        .collect()
}

/// How long a bridge the supports leave to itself, in mm, 0 for none: trees
/// that find what to hold up for themselves leave out the short ones, and
/// where they are laid by hand all that is asked for is held up
/// (PrintObject.cpp `over_support_settings`, `bridgeable` for `stTreeAuto`).
/// The walls over support go by the same (`bridges_left_out` in
/// `edge-gcode`).
fn bridges_left_out(settings: &Settings, support: &SupportSettings) -> Result<f64, Failure> {
    if support.style != edge_support::Style::Tree || !support.auto {
        return Ok(0.0);
    }
    Ok(settings
        .float("max_bridge_length")?
        .unwrap_or(10.0)
        .max(0.0))
}

/// The supports of a plate, each object's made by itself.
struct ObjectSupports {
    made: edge_support::Supports,
    /// The object each line of the supports is of, and each of what is laid
    /// beside them.
    lines_of: Vec<Vec<usize>>,
    added_of: Vec<Vec<usize>>,
    /// What came of what is laid beside each object's.
    beside: Vec<(usize, edge_support::Beside)>,
}

/// Supports for each object by itself, laid about its own middle, as the
/// reference makes them for each object alone (PrintObject.cpp
/// `generate_support_material`, with the object's layers about its
/// `center_offset`; TreeSupport.cpp and TreeSupport3D.cpp work in that
/// frame), each with its own of `annotations`. Each island of every layer goes
/// with the object it is a part of, told by `apart` where objects stand within
/// one another's bounds and by [`owner_of`] elsewhere. With one object or none,
/// the plate is one, about `middle` when there is no object. On a raft the
/// layers under the objects come first (`edge_support::generate_with`).
/// `nozzles` are each object's, where the plate is printed from two sizes.
#[allow(clippy::too_many_arguments)]
fn supports_by_object(
    outlines: &[&[ExPolygon]],
    objects: &[(Point2, Point2, Point2)],
    sizes: &[Point2],
    middle: Point2,
    first_layer_height: f64,
    layer_height: f64,
    support: &SupportSettings,
    annotations: &[edge_support::Annotations],
    bridges: &[Vec<ExPolygon>],
    groups: Vec<Vec<edge_support::PartGroup>>,
    raft: Option<&edge_support::Raft>,
    nozzles: &[edge_support::Nozzles],
    apart: &crate::conflicts::Apart,
) -> Result<ObjectSupports, edge_support::SupportError> {
    // By its bounds where it is not known.
    let size = |at: usize| {
        let bounds = |(low, high, _): &(Point2, Point2, Point2)| Point2 {
            x: high.x - low.x,
            y: high.y - low.y,
        };
        (sizes.get(at).copied()).or_else(|| objects.get(at).map(bounds))
    };
    if objects.len() < 2 || (!support.lays() && raft.is_none()) {
        let centre = objects.first().map_or(middle, |object| object.2);
        let annotations = &edge_support::Annotations {
            bridges: bridges.to_vec(),
            groups: groups.into_iter().next().unwrap_or_default(),
            size: size(0),
            ..annotations.first().cloned().unwrap_or_default()
        };
        let made = edge_support::generate_with(
            outlines,
            centre,
            first_layer_height,
            layer_height,
            support,
            annotations,
            raft,
            nozzles.first(),
        )?;
        let all_the_first = |layers: &[Vec<ExtrusionPath>]| {
            (layers.iter().map(|lines| vec![0; lines.len()])).collect::<Vec<Vec<usize>>>()
        };
        return Ok(ObjectSupports {
            lines_of: all_the_first(&made.lines),
            added_of: all_the_first(&made.added),
            beside: vec![(0, made.beside.clone())],
            made,
        });
    }
    let split = |layers: &[&[ExPolygon]]| split_by_object(layers, objects, apart);
    let own_outlines = split(outlines)?;
    let own_bridges = split(&borrowed(bridges))?;
    let under = raft.map_or(0, edge_support::Raft::count);
    let none = || vec![Vec::new(); under + outlines.len()];
    let mut supports = edge_support::Supports {
        lines: none(),
        islands: vec![Vec::new(); under + outlines.len()],
        added: none(),
        hanging: vec![Default::default(); under + outlines.len()],
        ..edge_support::Supports::default()
    };
    let mut lines_of = vec![Vec::new(); supports.lines.len()];
    let mut added_of = lines_of.clone();
    let mut beside = Vec::new();
    let mut groups = groups.into_iter();
    for (at, object) in objects.iter().enumerate() {
        let groups = groups.next().unwrap_or_default();
        // An object with nothing on any layer has nothing to hold up.
        if own_outlines[at].iter().all(Vec::is_empty) {
            continue;
        }
        let own_annotations = edge_support::Annotations {
            bridges: own_bridges[at].clone(),
            groups,
            size: size(at),
            ..annotations.get(at).cloned().unwrap_or_default()
        };
        let made = edge_support::generate_with(
            &borrowed(&own_outlines[at]),
            object.2,
            first_layer_height,
            layer_height,
            support,
            &own_annotations,
            raft,
            nozzles.get(at),
        )?;
        let layers = supports.lines.iter_mut().zip(&mut lines_of);
        for ((layer, of), paths) in layers.zip(made.lines) {
            of.extend(std::iter::repeat_n(at, paths.len()));
            layer.extend(paths);
        }
        let layers = supports.added.iter_mut().zip(&mut added_of);
        for ((layer, of), paths) in layers.zip(made.added) {
            of.extend(std::iter::repeat_n(at, paths.len()));
            layer.extend(paths);
        }
        beside.push((at, made.beside));
        for (layer, islands) in supports.islands.iter_mut().zip(made.islands) {
            unite(layer, islands)?;
        }
        for (layer, own) in supports.hanging.iter_mut().zip(made.hanging) {
            layer.held.extend(own.held);
            layer.loose.extend(own.loose);
        }
    }
    Ok(ObjectSupports {
        made: supports,
        lines_of,
        added_of,
        beside,
    })
}

/// Each object's own of `layers`: its islands, told by `apart` where
/// objects stand within one another's bounds and by [`owner_of`] elsewhere.
fn split_by_object(
    layers: &[&[ExPolygon]],
    objects: &[(Point2, Point2, Point2)],
    apart: &crate::conflicts::Apart,
) -> Result<Vec<Vec<Vec<ExPolygon>>>, edge_clip::ClipError> {
    let mut by: Vec<Vec<Vec<ExPolygon>>> = vec![vec![Vec::new(); layers.len()]; objects.len()];
    for (index, layer) in layers.iter().enumerate() {
        for island in layer.iter() {
            if let Some(&first) = island.contour.points.first() {
                let owner = apart.owner(island, index)?;
                let owner = owner.unwrap_or_else(|| owner_of(objects, first));
                by[owner][index].push(island.clone());
            }
        }
    }
    Ok(by)
}

fn borrowed(layers: &[Vec<ExPolygon>]) -> Vec<&[ExPolygon]> {
    layers.iter().map(Vec::as_slice).collect()
}

/// Plans what is to stand beside each object's supports before those are
/// made, where walls under overhangs are to be among it: what they hold
/// needs no support, and so does not lie on any (PrintObject.cpp
/// `slice_support_annotations`). It is told to `annotations`; the objects
/// are given as to [`supports_by_object`].
#[allow(clippy::too_many_arguments)]
fn plan_beside(
    outlines: &[&[ExPolygon]],
    objects: &[(Point2, Point2, Point2)],
    middle: Point2,
    first_layer_height: f64,
    layer_height: f64,
    support: &SupportSettings,
    annotations: &mut crate::regions::Annotated,
    apart: &crate::conflicts::Apart,
) -> Result<(), edge_support::SupportError> {
    let split;
    let each: Vec<(Vec<&[ExPolygon]>, Point2)> = if objects.len() < 2 {
        let centre = objects.first().map_or(middle, |object| object.2);
        vec![(outlines.to_vec(), centre)]
    } else {
        split = split_by_object(outlines, objects, apart)?;
        (split.iter().zip(objects))
            .map(|(own, object)| (borrowed(own), object.2))
            .collect()
    };
    for ((own, centre), told) in each.into_iter().zip(&mut annotations.by_object) {
        let planned = edge_support::plan_beside(
            &own,
            centre,
            first_layer_height,
            layer_height,
            support,
            told,
        )?;
        let blockers = &mut annotations.over_parts.blockers;
        blockers.resize(outlines.len(), Vec::new());
        for (blockers, held) in blockers.iter_mut().zip(planned.held_on_plate(centre)) {
            blockers.extend(held);
        }
        told.planned = Some(Arc::new(planned));
    }
    Ok(())
}

/// Adds one object's support islands to a layer's. Where those of two
/// objects overlap they are made one, as they are asked about together.
pub(crate) fn unite(
    layer: &mut Vec<ExPolygon>,
    islands: Vec<ExPolygon>,
) -> Result<(), edge_clip::ClipError> {
    let apart = layer.is_empty() || islands.is_empty();
    layer.extend(islands);
    if !apart {
        *layer = edge_clip::union_ex(layer)?;
    }
    Ok(())
}

/// A layer's outlines moved out by `contour` and its holes made larger
/// by `hole`, in scaled units, either of which may be negative
/// (PrintObjectSlice.cpp `_shrink_contour_holes`). A hole is grown by
/// itself, as a solid piece, and taken out of the outline grown.
pub(crate) fn shrink_contour_holes(
    contour: i64,
    hole: i64,
    regions: &[ExPolygon],
) -> Result<Vec<ExPolygon>, edge_clip::ClipError> {
    use edge_clip::Join;
    let mut made = Vec::new();
    for region in regions {
        let mut holes = Vec::new();
        for ring in &region.holes {
            let mut solid = ring.clone();
            solid.points.reverse();
            let solid = ExPolygon {
                contour: solid,
                holes: Vec::new(),
            };
            if hole != 0 {
                holes.extend(edge_clip::offset(&[solid], hole, Join::MITER)?);
            } else {
                holes.push(solid);
            }
        }
        let outline = ExPolygon {
            contour: region.contour.clone(),
            holes: Vec::new(),
        };
        let contours = if contour != 0 {
            let grown = edge_clip::offset(&[outline], contour, Join::MITER)?;
            if grown.is_empty() {
                continue;
            }
            grown
        } else {
            vec![outline]
        };
        made.extend(edge_clip::difference(
            &edge_clip::union_ex(&contours)?,
            &edge_clip::union_ex(&holes)?,
        )?);
    }
    edge_clip::union_ex(&made)
}

/// Applies the XY size compensation to one object's layer: its regions, and
/// each filament's share of them. What two shares would both reach is that
/// of the one first in `order`, or first on the layer where that names
/// neither.
fn compensate_size(
    layer: &mut edge_slice::LayerRegions,
    contour: i64,
    hole: i64,
    order: &[usize],
) -> Result<(), edge_clip::ClipError> {
    use edge_clip::Join;
    let (grow, shrink) = (contour.max(hole), contour.min(hole));
    let rank = |key: &usize| order.iter().position(|of| of == key).unwrap_or(usize::MAX);
    if layer.by_filament.len() <= 1 {
        if grow > 0 {
            layer.regions = shrink_contour_holes(contour.max(0), hole.max(0), &layer.regions)?;
        }
        if shrink < 0 {
            layer.regions = shrink_contour_holes(contour.min(0), hole.min(0), &layer.regions)?;
        }
        if let Some((_, own)) = layer.by_filament.first_mut() {
            own.clone_from(&layer.regions);
        }
        return Ok(());
    }
    if grow > 0 {
        layer.regions = shrink_contour_holes(contour.max(0), hole.max(0), &layer.regions)?;
        let mut taken: Vec<ExPolygon> = Vec::new();
        let last = layer.by_filament.len() - 1;
        let mut shares: Vec<_> = layer.by_filament.iter_mut().collect();
        shares.sort_by_key(|(key, _)| rank(key));
        for (at, (_, own)) in shares.into_iter().enumerate() {
            let mut reached = edge_clip::intersection(
                &edge_clip::offset(own, grow, Join::MITER)?,
                &layer.regions,
            )?;
            if at > 0 {
                reached = edge_clip::difference(&reached, &taken)?;
            }
            if at < last {
                taken.extend(reached.iter().cloned());
            }
            *own = reached;
        }
    }
    if shrink < 0 {
        let before = std::mem::take(&mut layer.regions);
        layer.regions = shrink_contour_holes(contour.min(0), hole.min(0), &before)?;
        // A hole made smaller is filled by the shares round it; the seams
        // between them stay where they are beside it. The reference only
        // trims the shares here, and so leaves the holes of an object of
        // several regions as they were.
        let mut free = match hole < 0 {
            true => edge_clip::difference(&layer.regions, &before)?,
            false => Vec::new(),
        };
        let mut shares: Vec<_> = layer.by_filament.iter_mut().collect();
        shares.sort_by_key(|(key, _)| rank(key));
        for (_, own) in shares {
            if !free.is_empty() {
                let reach = edge_clip::offset(own, -hole + 1, Join::MITER)?;
                own.extend(edge_clip::intersection(&reach, &free)?);
                *own = edge_clip::union_ex(own)?;
                free = edge_clip::difference(&free, own)?;
            }
            *own = edge_clip::intersection(own, &layer.regions)?;
        }
    }
    Ok(())
}

/// What each of `regions` has inside `within`, region by region, so that
/// they stay in their order.
fn kept_inside(
    regions: &[ExPolygon],
    within: &[ExPolygon],
) -> Result<Vec<ExPolygon>, edge_clip::ClipError> {
    let bounds = |region: &ExPolygon| {
        let points = &region.contour.points;
        let low = |axis: fn(&Point2) -> i64| points.iter().map(axis).min().unwrap_or(0);
        let high = |axis: fn(&Point2) -> i64| points.iter().map(axis).max().unwrap_or(0);
        (low(|p| p.x), low(|p| p.y), high(|p| p.x), high(|p| p.y))
    };
    let boxes: Vec<_> = within.iter().map(bounds).collect();
    let mut kept = Vec::with_capacity(regions.len());
    for region in regions {
        let (left, bottom, right, top) = bounds(region);
        // Only what could reach the region is handed to the clipper.
        let near: Vec<ExPolygon> = within
            .iter()
            .zip(&boxes)
            .filter(|(_, b)| b.0 <= right && b.2 >= left && b.1 <= top && b.3 >= bottom)
            .map(|(piece, _)| piece.clone())
            .collect();
        kept.extend(edge_clip::intersection(
            std::slice::from_ref(region),
            &near,
        )?);
    }
    Ok(kept)
}

/// The G-code for a sliced model.
pub struct Gcode {
    pub text: Vec<u8>,
    pub summary: Summary,
    /// What only the file itself tells; [`Sliced::warnings`] has the rest.
    pub warnings: Vec<Warning>,
    /// How long each part of writing it took.
    pub timings: edge_gcode::WriteTimings,
}

fn step(watch: &dyn Watcher, stage: Stage) -> Result<(), Failure> {
    if watch.cancelled() {
        return Err(Box::new(crate::Cancelled));
    }
    watch.stage(stage);
    Ok(())
}

/// The reference's refusal of `preload_all_filaments` without a prime
/// tower (Print.cpp `validate`).
pub(crate) const PRELOAD_WITHOUT_TOWER: &str = "\"Preload all filaments\" requires the prime tower: every filament is loaded and purged into it on the first layer. Enable the prime tower, or turn \"Preload all filaments\" off.";

/// The reference's refusal of `ooze_prevention` where nothing follows it
/// (Print.cpp `validate`): on a Bambu Lab printer, and on one nozzle with a
/// prime tower.
pub(crate) const OOZE_PREVENTION_UNSUPPORTED: &str = "Ooze prevention is not supported on this printer (single-extruder multi-material or Bambu Lab). Turn off Process > Multimaterial > Ooze prevention > Enable.";

/// The reference's refusal of a prime tower that is there for the time its
/// loops take under objects of different layer heights (Print.cpp
/// `mixed_layering_tower_exclusion`).
const TIMED_TOWER_OF_MIXED_LAYERS: &str = "The prime tower cannot yet print objects with different layer heights with the consistent layer time tower. Turn \"Use the prime tower\" off, or give all objects the same layer height.";

/// Slices a model: layers, walls, supports, fill, tool order, prime tower,
/// skirt and brim. `watch` is told as each stage starts and may stop the
/// work between stages.
///
/// Where the nozzles have processes of their own and only the grouping
/// settles which nozzle a filament prints from (an automatic filament map),
/// the plate is sliced twice: with the plate's process for all, which shares
/// the filaments out, and then each filament with its nozzle's process. The
/// reference slices once and gives a filament the process of the nozzle of
/// its own number, whichever prints it (PrintConfig.cpp
/// `physical_extruder_for_filament`).
pub fn slice(mut job: Job, watch: &dyn Watcher) -> Result<Sliced, Failure> {
    let Some(again) = job.again.take() else {
        return slice_once(job, watch);
    };
    let (is_project, trial, bake) = (job.is_project, job.trial, job.bake.take());
    let reads = job.settings.reads().cloned();
    job.sharing = true;
    let shared = slice_once(job, watch)?;
    let map = match &shared.plate_facts.nozzles {
        Some(map) => map.extruders.clone(),
        // Nothing was grouped: each by its own number.
        None => (1..=crate::grouping::filament_count(&shared.settings) as u32)
            .map(|filament| filament.min(2))
            .collect(),
    };
    drop(shared);
    let (mut job, mode) = again.on_nozzles(&map)?;
    job.is_project = is_project;
    job.trial = trial;
    job.bake = bake;
    if let Some(reads) = &reads {
        job.settings.noted_by(reads);
    }
    let mut sliced = slice_once(job, watch)?;
    sliced.map_mode = Some(mode);
    Ok(sliced)
}

/// [`slice`], once.
fn slice_once(job: Job, watch: &dyn Watcher) -> Result<Sliced, Failure> {
    match run(job, watch, Until::Sliced)? {
        Ran::Sliced(sliced) => Ok(*sliced),
        _ => unreachable!("only asked for on its own"),
    }
}

/// [`crate::plate_tower::plate_tower`].
pub(crate) fn tower_before_slicing(
    mut job: Job,
) -> Result<Option<crate::plate_tower::PlateTower>, Failure> {
    // What else the plate would be refused for is not asked here: it may be
    // put right with the tower in sight.
    job.trial = true;
    match run(job, &crate::Unwatched, Until::Tower)? {
        Ran::Tower(tower) => Ok(tower.map(|tower| *tower)),
        _ => unreachable!("stopped before it slices"),
    }
}

/// [`crate::model::arrangement::kept_off`].
pub(crate) fn kept_off_before_slicing(
    mut job: Job,
) -> Result<crate::model::arrangement::KeptOff, Failure> {
    job.trial = true;
    match run(job, &crate::Unwatched, Until::Reach)? {
        Ran::KeptOff(found) => Ok(*found),
        _ => unreachable!("stopped before it slices"),
    }
}

/// How far [`run`] goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Until {
    /// To where everything the prime tower is reckoned by is settled, before
    /// anything is cut.
    Tower,
    /// As far, for which nozzle each filament is to be kept off.
    Reach,
    Sliced,
}

/// What [`run`] came to.
enum Ran {
    Sliced(Box<Sliced>),
    Tower(Option<Box<crate::plate_tower::PlateTower>>),
    KeptOff(Box<crate::model::arrangement::KeptOff>),
}

/// Slices the plate of `job`, as far as `until`.
fn run(job: Job, watch: &dyn Watcher, until: Until) -> Result<Ran, Failure> {
    let Job {
        mut loaded,
        is_project,
        placed,
        mut settings,
        layer_height: (layer_height, _),
        first_layer_height: (mut first_layer_height, _),
        closing_radius: (closing_radius, _),
        wall_loops,
        bed_type: _,
        mut remarks,
        calibration,
        curved_tops: accepted,
        tools: put_on_tools,
        high_flow,
        trial,
        sharing,
        again: _,
        bake,
    } = job;
    let names = crate::Names::new(put_on_tools.as_deref());
    let mut in_mode = crate::print_mode::apply(&mut settings, &mut loaded, calibration.is_some())?;
    if let Some(in_mode) = &mut in_mode {
        remarks.append(&mut in_mode.notes);
    }
    let (mut bodies, mut objects, plate) = (loaded.bodies, loaded.objects, loaded.plate);
    let instance_labels = loaded.labels;
    let plate_name = loaded.plate_name;
    let mut brim_ears = loaded.brim_ears;
    let mut object_middles = loaded.middles;
    let object_turns = loaded.turns;
    let object_sizes = loaded.sizes;
    let mut seam_parts = loaded.parts;
    let first_alike: Vec<usize> = seam_parts.iter().map(|parts| parts.first).collect();
    let mut painted = loaded.painted;
    let mut fuzzy_painted = loaded.fuzzy_painted;
    let first_layer_sequence = loaded.first_layer_sequence;
    let custom_gcode = loaded.custom_gcode;
    let picture_files = loaded.pictures;
    let mut own = loaded.own;
    for object in &mut own {
        object.ranges = crate::layering::clear_of_each_other(std::mem::take(&mut object.ranges));
    }
    // "Override paint" means something over colour painted alone: on an
    // object without any it would only part the walls at a modifier's
    // outline (PrintApply.cpp `modifier_region_config`). And it is a
    // modifier's that names a filament, which is what holds over the paint:
    // one without keeps what it lies on, and a part, an object or a height
    // range never has it (PrintObject.cpp `region_config_from_model_volume`).
    for object in &mut own {
        let colours = (painted.iter()).any(|painted| painted.object == Some(object.object));
        for volume in &mut object.volumes {
            let holds = volume.kind == edge_3mf::PartKind::Modifier
                && crate::features::names_filament(volume.filament, &volume.settings);
            if !(colours && holds) {
                volume.settings.retain(|(key, _)| key != "override_paint");
            }
        }
        (object.ranges.iter_mut().map(|range| &mut range.settings))
            .chain([&mut object.settings])
            .for_each(|settings| settings.retain(|(key, _)| key != "override_paint"));
    }
    let (mut min, mut max) = loaded.bounds;
    let on_bed = loaded.on_bed;
    crate::refusal::check_flavor(&settings)?;
    crate::refusal::check_values(&settings, &own, layer_height, first_layer_height)?;

    // Everything is made larger by what its plastic shrinks, before anything
    // is measured or cut.
    let (stretch, unused) = crate::shrinkage::stretch(&settings, || {
        let mut used: Vec<usize> = (printing(&settings, &own, &bodies, &painted).into_iter())
            .flat_map(|one| one.filaments)
            .collect();
        used.extend(
            (custom_gcode.iter().flat_map(|own| &own.items))
                .filter(|item| item.kind == edge_3mf::CustomKind::ToolChange)
                .filter_map(|item| usize::try_from(item.extruder).ok())
                .filter(|filament| *filament > 0),
        );
        used
    })?;
    remarks.extend(unused);
    let stretched_about = [0, 1].map(|c| (f64::from(min[c]) + f64::from(max[c])) / 2.0);
    if let Some(stretch) = &stretch {
        crate::load::Standing {
            bodies: &mut bodies,
            painted: &mut painted,
            fuzzy_painted: &mut fuzzy_painted,
            objects: &mut objects,
            middles: &mut object_middles,
            brim_ears: &mut brim_ears,
            parts: &mut seam_parts,
            own: &mut own,
        }
        .stretch(stretch, stretched_about);
        let all = (bodies.iter()).filter_map(|body| body.solid.bounds());
        if let Some(bounds) = all.reduce(|(lo, hi), (low, high)| {
            (
                std::array::from_fn(|c| lo[c].min(low[c])),
                std::array::from_fn(|c| hi[c].max(high[c])),
            )
        }) {
            (min, max) = bounds;
        }
    }
    // The bed: what lies under it is cut away, and what stands over it
    // stands that much higher. What arithmetic leaves between the lowest
    // corner and the bed is neither.
    if on_bed && f64::from(min[2]).abs() > -crate::load::SINKING {
        min[2] = 0.0;
    }

    // Nozzles of two sizes: a first layer only the larger prints on the bed
    // is sized for it, here, so that slicing, brim, skirt, the prime tower
    // and the G-code all read one height (PrintApply.cpp).
    let mut raised_first_layer = false;
    let stated_first_layer_height = first_layer_height;
    let mut thin_first_layer = false;
    // What is said of a tower that every nozzle lays at the layer height,
    // unless it turns out to be laid in slabs.
    let mut thin_tower: Option<String> = None;
    if calibration.is_none() && crate::nozzle_process::mixed(&settings)?.is_some() {
        let printing = printing(&settings, &own, &bodies, &painted);
        let rafts = (own.iter().flat_map(|object| &object.settings))
            .any(|(key, value)| key == "raft_layers" && value.trim() != "0")
            || settings.integer("raft_layers")?.unwrap_or(0) > 0;
        let first =
            crate::nozzle_process::first_layer(&settings, &printing, first_layer_height, rafts)?;
        if let Some(height) = first.raised {
            raised_first_layer = true;
            first_layer_height = height;
            settings.insert(
                "initial_layer_print_height",
                edge_config::Value::One(format!("{}", (height * 100.0).round() / 100.0)),
            );
        }
        remarks.extend(first.note);
        thin_first_layer = first.thin;
        let used: Vec<usize> = (printing.into_iter())
            .flat_map(|one| one.filaments)
            .collect();
        remarks.extend(crate::nozzle_process::layer_height_notes(
            &settings,
            &used,
            layer_height,
            names,
        )?);
        if settings.flag("enable_prime_tower")? == Some(true) {
            thin_tower =
                crate::nozzle_process::thin_tower_note(&settings, &used, layer_height, names)?;
        }
    }

    // What only supports print is printed at the temperature set for their
    // dense layers (`crate::interface_temperature`).
    let supported = each_with_own(objects.len(), &own, &instance_labels);
    let model: std::collections::BTreeSet<usize> = (bodies.iter())
        .flat_map(|body| body_filaments(&settings, &own, body))
        .chain(crate::mixed::loaded_of(
            &settings,
            (painted.iter())
                .flat_map(|object| &object.facets)
                .map(|facet| usize::from(facet.filament))
                .collect::<std::collections::BTreeSet<_>>(),
        ))
        .collect();
    let interface = crate::interface_temperature::apply(&mut settings, &supported, &model, names)?;
    let mut own_temperatures = interface.own;
    remarks.extend(interface.notes);

    let read = |settings: &Settings| -> Result<PrintSettings, Failure> {
        let mut print = PrintSettings::from_settings(settings)?;
        print.bed = (print.bed)
            .map(|bed| crate::print_mode::bed_of(settings, bed))
            .transpose()?;
        Ok(print)
    };
    let mut print = read(&settings)?;
    // What vase mode refuses (`crate::spiral`): the copies on the plate
    // and the filaments the object prints in, colours painted on it
    // among them.
    let vase = crate::spiral::on(&settings)?;
    if vase {
        let copies = instance_labels.len().max(objects.len()).max(1);
        // Counted object by object: printed by object, each copy is a vase
        // of its own and may have a filament of its own.
        let materials = (0..objects.len().max(1))
            .map(|at| {
                let its = |object: Option<usize>| object.is_none_or(|object| object == at);
                let bodies = bodies.iter().filter(|body| its(body.object));
                let painted = painted.iter().filter(|painted| its(painted.object));
                object_filaments(&settings, &own, bodies, painted).len()
            })
            .max()
            .unwrap_or(1);
        crate::spiral::refuse(&settings, copies, materials)?;
    }
    let changed_to = (custom_gcode.iter().flat_map(|own| &own.items))
        .filter(|item| item.kind == edge_3mf::CustomKind::ToolChange)
        .filter_map(|item| usize::try_from(item.extruder).ok())
        .filter(|filament| *filament > 0);
    let printed: std::collections::BTreeSet<usize> = (printing(&settings, &own, &bodies, &painted)
        .into_iter())
    .flat_map(|one| one.filaments)
    .chain(changed_to)
    .collect();
    crate::layering::settle_support_heights(&mut settings, printed.len(), instance_labels.len())?;
    let on_plate = || {
        let mut used: Vec<usize> = (printing(&settings, &own, &bodies, &painted).iter())
            .flat_map(|one| one.filaments.iter().copied())
            .collect();
        used.sort_unstable();
        used.dedup();
        crate::nozzle_process::OnPlate {
            used,
            walls: wall_filaments(&settings, &own, &bodies, &painted),
        }
    };
    // How far each object is lifted by a raft of its own or the plate's; a
    // bare model is one object.
    let lifts: Vec<f64> = (0..objects.len().max(1))
        .map(|at| {
            let own = own.iter().find(|own| own.object == at);
            crate::layering::lift_of(&settings, &on_plate, own, layer_height, first_layer_height)
        })
        .collect::<Result<_, _>>()?;
    // Printing object by object: whether the copies clear one another and
    // the order they are printed in (`crate::sequential`), by their place
    // among the copies as the file labels them (object by object in the
    // project's order, each one's copies in theirs); and where each copy's
    // own prime tower goes, where the plate asks for them
    // (`crate::object_towers`).
    let mut copies_at: Vec<usize> = (0..instance_labels.len().min(objects.len())).collect();
    copies_at.sort_by_key(|at| (instance_labels[*at].object, instance_labels[*at].copy));
    let across = stretch.as_ref().map_or(1.0, |stretch| stretch.across);
    let mut own_towers: Option<crate::object_towers::Plan> = None;
    let mut no_own_towers: Option<&'static str> = None;
    // What they were planned by, to do it again beside supports.
    let mut planned_by = None;
    let mut by_the_gantry: Vec<(usize, Warning)> = Vec::new();
    let sequence = {
        let copies = as_copies(
            &copies_at,
            &instance_labels,
            &objects,
            &lifts,
            &object_middles,
            across,
        );
        let used = on_plate().used;
        if copies.len() > 1 && crate::object_towers::requested(&settings, used.len())? {
            let mut plan = crate::object_towers::Plan::default();
            match crate::object_towers::hindered(&settings)? {
                Some(why) => no_own_towers = Some(why),
                None => {
                    let tower = crate::object_towers::settings_for(&settings, plate, &used)?;
                    let wishes: Vec<crate::object_towers::Wish> = (copies_at.iter())
                        .map(|at| tower_wish(&settings, &own, &bodies, &painted, *at, layer_height))
                        .collect();
                    plan = crate::object_towers::plan(
                        &settings,
                        &tower,
                        &copies,
                        &wishes,
                        first_layer_height,
                    )?;
                    planned_by = Some((settings.clone(), tower, wishes));
                }
            }
            own_towers = Some(plan);
        }
        let towers =
            (own_towers.as_ref()).map_or_else(Vec::new, |plan| plan.outlines(copies.len()));
        // One copy is printed the same either way. (A copy in the way of
        // another, or on ground kept clear, says nothing of the tower.)
        let order = match until != Until::Sliced {
            true => None,
            false => {
                crate::sequential::validate(&settings, &copies, &towers, calibration.is_some())?
                    .filter(|order| order.len() > 1)
            }
        };
        if let Some(order) = &order {
            for copy in crate::sequential::beside_the_gantry(&settings, &copies, &towers, order)? {
                let object = instance_labels[copies_at[copy]].object;
                let warning = Warning::BesideTheGantry {
                    name: copies[copy].name.to_owned(),
                };
                if !by_the_gantry.contains(&(object, warning.clone())) {
                    by_the_gantry.push((object, warning));
                }
            }
        }
        order
    };
    // Several copies printed object by object have no prime tower of the
    // plate's, and the file's settings say so; those of the copies' own are
    // told apart from here on.
    if sequence.is_some() && crate::sequential::tower_off(&mut settings)? {
        print = read(&settings)?;
    }
    // What its objects change the nozzle's temperature by
    // (`crate::object_temperature`), told now that it is known how the
    // copies are printed. Calibration plates take none.
    let valued = match calibration.is_some() {
        true => Vec::new(),
        false => {
            let places: Vec<usize> = (0..supported.len()).collect();
            crate::object_values::valued(&settings, &supported, |at| {
                filaments_of_one(&settings, &own, (&places, at), &bodies, &painted)
            })?
        }
    };
    let turns = (
        sequence.is_some(),
        settings.flag("consistent_layer_time")? == Some(true),
    );
    let mut object_temperature = crate::object_temperature::apply(
        &mut settings,
        &mut own_temperatures,
        &valued,
        turns,
        &interface.filaments,
        names,
    )?;
    if object_temperature.changes_the_plate() {
        print = read(&settings)?;
    }
    // Every filament loaded at the start goes through the prime tower, and
    // a plate without one is refused (Print.cpp `validate`), counting a
    // tower turned off for printing object by object. Not as the
    // reference where one filament alone is used: the reference turns the
    // tower off for it (PrintConfig.cpp `normalize_fdm_2`) and then refuses
    // the plate for want of the tower the profile asks for, though there
    // is nothing to load; here such a plate is sliced.
    if settings.flag("preload_all_filaments")? == Some(true)
        && settings.flag("enable_prime_tower")? != Some(true)
        && own_towers.is_none()
    {
        return Err(PRELOAD_WITHOUT_TOWER.into());
    }
    // A bare model has no place on the bed of its own: it goes in the
    // middle, as the reference's arranger leaves a single part. One that
    // was put somewhere by hand stays there.
    let mut centred = None;
    let mut bare_surface = None;
    if let (false, Some([min_x, min_y, max_x, max_y])) = (is_project || placed, print.bed) {
        let x = (min_x + max_x) / 2.0 - f64::from(min[0] + max[0]) / 2.0;
        let y = (min_y + max_y) / 2.0 - f64::from(min[1] + max[1]) / 2.0;
        if let [body] = &bodies[..] {
            bare_surface = Some(edge_3mf::Surface::lone(&body.solid, [x, y, 0.0]));
        }
        // Cut as the reference cuts a model of one part that it moved
        // there, as a project saved from it is cut.
        let cuts: Vec<Option<edge_mesh::SlicingMesh>> = (bodies.iter())
            .map(|body| match &body.cut {
                Some(_) => None,
                None => Some(edge_3mf::lone_cut(&body.solid, [x, y, 0.0])),
            })
            .collect();
        crate::load::Standing {
            bodies: &mut bodies,
            painted: &mut painted,
            fuzzy_painted: &mut fuzzy_painted,
            objects: &mut objects,
            middles: &mut object_middles,
            brim_ears: &mut brim_ears,
            parts: &mut seam_parts,
            own: &mut own,
        }
        .shift(x, y);
        for (body, cut) in bodies.iter_mut().zip(cuts) {
            if cut.is_some() {
                body.cut = cut;
            }
        }
        centred = Some(((min_x + max_x) / 2.0, (min_y + max_y) / 2.0));
    }
    // Laid out from the middle of what is being printed, where it stands
    // now (a bare model has been moved to the middle of the bed).
    let extent =
        bodies
            .iter()
            .filter_map(|body| body.solid.bounds())
            .reduce(|(lo, hi), (min, max)| {
                (
                    std::array::from_fn(|i| lo[i].min(min[i])),
                    std::array::from_fn(|i| hi[i].max(max[i])),
                )
            });
    let middle = extent.map_or(Point2::from_mm(0.0, 0.0), |(lo, hi)| {
        Point2::from_mm(
            f64::from(lo[0] + hi[0]) / 2.0,
            f64::from(lo[1] + hi[1]) / 2.0,
        )
    });
    // Each object's bounds across the bed and its middle, for laying its
    // sparse pattern, ironing, seams and supports about. The middle is the
    // reference's instance shift (`Loaded::middles`); an object without
    // one is laid about the middle of its bounds. A bare model is one
    // object, with the one middle.
    let middles: Vec<(Point2, Point2, Point2)> = (objects.iter().enumerate())
        .filter_map(|(at, mesh)| Some((at, mesh.bounds()?)))
        .map(|(at, (lo, hi))| {
            (
                Point2::from_mm(lo[0].into(), lo[1].into()),
                Point2::from_mm(hi[0].into(), hi[1].into()),
                object_middles.get(at).map_or_else(
                    || {
                        Point2::from_mm(
                            f64::from(lo[0] + hi[0]) / 2.0,
                            f64::from(lo[1] + hi[1]) / 2.0,
                        )
                    },
                    |&[x, y]| Point2 { x, y },
                ),
            )
        })
        .collect();
    // How far each reaches across the bed, as the reference reckons it.
    let sizes: Vec<Point2> = (objects.iter().enumerate())
        .filter(|(_, mesh)| mesh.bounds().is_some())
        .filter_map(|(at, _)| object_sizes.get(at))
        .map(|&[x, y]| Point2 { x, y })
        .collect();
    // How far each is turned from how it is modelled.
    let turned_by: Vec<f64> = (objects.iter().enumerate())
        .filter(|(_, mesh)| mesh.bounds().is_some())
        .map(|(at, _)| object_turns.get(at).copied().unwrap_or(0.0))
        .collect();
    // The same of each object for its seams, which the reference
    // reckons from the middle of each object's bounds; a bare model is
    // one object.
    let seam_frames: Vec<(Point2, Point2, Point2)> = if middles.is_empty() {
        let (lo, hi) = extent.unwrap_or((min, max));
        let cut = (bodies.first()).filter(|_| bodies.len() == 1);
        vec![(
            Point2::from_mm(lo[0].into(), lo[1].into()),
            Point2::from_mm(hi[0].into(), hi[1].into()),
            (cut.and_then(|body| body.cut.as_ref())).map_or(middle, |cut| Point2 {
                x: cut.shift[0],
                y: cut.shift[1],
            }),
        )]
    } else {
        middles.clone()
    };
    // What seams are hidden by is each object's whole surface; a bare
    // model's is its one body.
    let bare = (objects.is_empty() && bodies.len() == 1).then(|| {
        bare_surface.unwrap_or_else(|| edge_3mf::Surface::lone(&bodies[0].solid, [0.0; 3]))
    });
    // An object's own seams (SeamPlacer.cpp `init` and `place_seam` read
    // them from the object's config).
    let mut own_seams = vec![OwnSeams::default(); objects.len()];
    for object in &own {
        let set = |key: &str| {
            (object.settings.iter().rev())
                .find(|(own, _)| own == key)
                .map(|(_, value)| value.trim())
        };
        let flag = |key: &str| set(key).map(|value| matches!(value, "1" | "true"));
        if let Some(theirs) = own_seams.get_mut(object.object) {
            *theirs = OwnSeams {
                seam: match set("seam_position") {
                    Some(name) => Some(edge_gcode::Seam::named(name).ok_or_else(|| {
                        format!(
                            "seam_position \"{name}\", set on object \"{}\": not a seam position",
                            object.name
                        )
                    })?),
                    None => None,
                },
                part_joints: flag("seam_prefer_part_joints"),
                off_overhangs: flag("seam_placement_away_from_overhangs"),
                staggered: flag("staggered_inner_seams"),
            };
        }
    }
    let seams = Arc::new(Seams {
        frames: seam_frames,
        parts: seam_parts,
        own: own_seams,
        bare,
        lifts: lifts.clone(),
        floor: min[2].into(),
    });
    let middle_of = |region: &ExPolygon| seams.middle_of(region);
    // How visible each object's surface is and where its parts meet go
    // by the meshes alone: they are measured beside the slicing and
    // waited for at the end. On one thread there is nothing beside it,
    // and they are measured with the seams, as the G-code is written.
    let (setup, part_joints) = (
        print.seam,
        settings.flag("seam_prefer_part_joints")?.unwrap_or(true),
    );
    let measuring = (rayon::current_num_threads() > 1 && until == Until::Sliced).then(|| {
        let seams = Arc::clone(&seams);
        // On threads of its own, half as many as slicing has, so that
        // neither waits on the other's work queued ahead of its own.
        let threads = rayon::current_num_threads() / 2;
        std::thread::spawn(move || {
            let measure = || {
                seams.scene(&[], part_joints, None, |scene| {
                    edge_gcode::measure_seams(scene, setup)
                })
            };
            match rayon::ThreadPoolBuilder::new().num_threads(threads).build() {
                Ok(pool) => pool.install(measure),
                Err(_) => measure(),
            }
        })
    });
    let mut walls = WallSettings::from_settings(&settings)?;
    if let Some(count) = wall_loops {
        walls.wall_loops = count;
    }

    // Each object's own layers (`crate::layering`): the objects that set
    // nothing of their heights are sliced together at the plate's, as
    // they always were, and each group of objects with layers of their
    // own by itself; their layers are then laid together by their tops.
    let object_heights: Vec<f64> = objects
        .iter()
        .enumerate()
        .map(|(object, mesh)| {
            mesh.bounds().map_or(0.0, |(_, high)| {
                let parts = bodies.iter().filter(|body| body.object == Some(object));
                top_of(parts, high[2]) - f64::from(min[2])
            })
        })
        .collect();
    // A larger nozzle that takes several layers together does so object by
    // object (`crate::slabs`). Asked over everything that prints, so the
    // finest of these may be finer than the finest that lays walls.
    let on_plate = {
        let mut used: Vec<usize> = (printing(&settings, &own, &bodies, &painted).iter())
            .flat_map(|one| one.filaments.iter().copied())
            .collect();
        used.sort_unstable();
        used.dedup();
        crate::nozzle_process::OnPlate {
            used,
            walls: wall_filaments(&settings, &own, &bodies, &painted),
        }
    };
    // A filament only changed to on the way prints too.
    let changed_to = (custom_gcode.iter().flat_map(|own| &own.items))
        .filter(|item| item.kind == edge_3mf::CustomKind::ToolChange)
        .filter_map(|item| usize::try_from(item.extruder).ok());
    if !trial {
        let printing = on_plate.used.iter().copied().chain(changed_to);
        crate::refusal::check_tools(&settings, printing.clone(), names)?;
        crate::refusal::check_flow_ratios(&settings, printing, names)?;
    }
    let two_nozzles = crate::nozzle_process::two_sizes(&settings, &on_plate.used)?;
    let rack_of_two_sizes = two_nozzles && settings.hotends_as_extruders()?;
    let nozzles = crate::nozzle_process::filament_overrides(&settings)?.unwrap_or_default();
    let support_widths = match two_nozzles {
        true => None,
        false => settings.texts("nozzle_support_line_width"),
    };
    let walls_in: Vec<Vec<usize>> = (0..objects.len())
        .map(|place| {
            (bodies.iter())
                .filter(|body| body.object.unwrap_or(0) == place)
                .map(|body| body_features(&settings, &own, body).wall)
                .collect()
        })
        .collect();
    let by_mixes = crate::mixed_heights::Heights::of(&settings, &painted)?;
    let mixed = crate::mixed::read(&settings)?;
    let mixed_used = mixed_in_use(&mixed, &settings, &own, &bodies, &painted);
    // Mixes laid as a thinner layer of each filament in every layer.
    let mut thinner = crate::sublayers::Asked::of(&settings, &mixed, &mixed_used)?;
    let all_heights: Vec<f64> = (own.iter().flat_map(|own| &own.settings))
        .filter(|(key, _)| key == "layer_height")
        .filter_map(|(_, height)| height.trim().parse().ok())
        .chain([layer_height])
        .collect();
    let by_slab = thinner.leave_out(&settings, &mixed, &on_plate, &all_heights)?;
    let thinned = crate::sublayers::Thinned::new(&thinner, &mixed, &painted);
    let plate_layers = crate::layering::PlateLayers {
        settings: &settings,
        layer_height,
        first_layer_height,
        heights: &object_heights,
        nozzles: &nozzles,
        walls: &walls_in,
        support_widths: support_widths.unwrap_or_default(),
        mixed: &by_mixes,
        thinned: &thinned,
    };
    // Whether the printer is high enough, before anything is cut. A bare
    // model is one object.
    let bare_height = [f64::from(max[2] - min[2])];
    let named = each_with_own(objects.len(), &own, &instance_labels);
    if !trial {
        crate::layering::check_heights(
            &crate::layering::PlateLayers {
                heights: match object_heights.is_empty() {
                    true => &bare_height,
                    false => &object_heights,
                },
                ..plate_layers
            },
            &own,
            &lifts,
            stretch.as_ref().map_or(1.0, |stretch| stretch.up),
            |place| (named.get(place)).map_or_else(String::new, |(name, _)| name.clone()),
        )?;
    }
    // The general width and the supports', each object's against the finest
    // nozzle that prints any of it; those of its regions once it is cut.
    let nozzle_of = |filament: usize| {
        let nozzles = crate::nozzle_process::nozzles_of(&settings, &[filament]).ok()?;
        nozzles.first().map(|(_, diameter)| *diameter)
    };
    let looked_at = if trial { 0 } else { objects.len().max(1) };
    for place in 0..looked_at {
        let all_own = &own;
        let own = own.iter().find(|own| own.object == place);
        let (theirs, height) = crate::layering::with_own(
            &settings,
            settings
                .texts("nozzle_support_line_width")
                .unwrap_or_default(),
            own,
            layer_height,
        );
        let mut used: Vec<usize> = (bodies.iter())
            .filter(|body| body.object.unwrap_or(0) == place)
            .flat_map(|body| body_filaments(&settings, all_own, body))
            .chain(support_filaments(&settings, own))
            .collect();
        let whichever = has_supports(&settings, own)
            && (theirs.integer("support_filament")?.unwrap_or(0) <= 0
                || theirs.integer("support_interface_filament")?.unwrap_or(0) <= 0);
        // A layer too high for a nozzle is said before its lines are.
        crate::nozzle_set::check_height(&settings, &used, height, false)?;
        if whichever || crate::layering::has_tower(&settings)? {
            used.extend(&on_plate.used);
        }
        let sizes: Vec<(usize, f64)> = (used.into_iter())
            .filter_map(|filament| Some((filament, nozzle_of(filament)?)))
            .collect();
        let coarsest = sizes.iter().map(|own| own.1).fold(0.0, f64::max);
        let finest =
            (sizes.into_iter()).reduce(|least, own| if own.1 < least.1 { own } else { least });
        if let Some(finest) = finest {
            crate::refusal::check_object(&theirs, height, finest, coarsest, nozzle_of)?;
        }
    }
    let mut layering = crate::layering::settle(&plate_layers, &own)?;
    if let Some(mixed) = &mut layering.mixed {
        let painted: Vec<usize> = (painted.iter())
            .flat_map(|object| &object.facets)
            .map(|facet| usize::from(facet.filament))
            .collect();
        let painted = crate::mixed::loaded_of(&settings, painted);
        for (place, object) in mixed.objects.iter_mut().enumerate() {
            let of_it = |body: &&Body| body.object.unwrap_or(0) == place;
            let mut used: Vec<usize> = (bodies.iter().filter(of_it))
                .flat_map(|body| body_filaments(&settings, &own, body))
                // Which object the paint is on is not kept: each may have it.
                .chain(painted.iter().copied())
                .chain(support_filaments(
                    &settings,
                    own.iter().find(|own| own.object == place),
                ))
                .filter(|filament| *filament > 0)
                .map(|filament| filament - 1)
                .collect();
            used.sort_unstable();
            used.dedup();
            object.filaments = used;
        }
    }
    if until != Until::Sliced {
        // Copies printed one after another have none but their own.
        let one_by_one = copies_at.len() > 1 && crate::sequential::by_object(&settings);
        if one_by_one && until == Until::Tower {
            return Ok(Ran::Tower(None));
        }
        let filaments = crate::plate_tower::filaments(&settings, &printed)?;
        let plate_of = crate::plate_tower::Plate {
            settings: &settings,
            bed: print.bed,
            bambu: print.bambu,
            filaments: &filaments,
            layer_height,
            first_layer_height,
            stated_first_layer_height,
            height: f64::from(max[2] - min[2]),
            mixed: layering.mixed.as_ref(),
            by_layer: true,
            codes: (custom_gcode.iter()).any(|info| !info.items.is_empty()),
            objects: &objects,
            bodies: &bodies,
            own: &own,
            labels: &instance_labels,
        };
        let tower = match one_by_one {
            true => None,
            false => plate_of.tower(plate)?,
        };
        if until == Until::Tower {
            return Ok(Ran::Tower(tower.map(Box::new)));
        }
        let outlines: Vec<_> = (bodies.iter())
            .filter_map(|body| crate::model::arrangement::outline(body, min[2]))
            .collect();
        // What else is printed in an object's outline: its features and
        // supports in filaments of their own, and its paint.
        let mut also: Vec<crate::model::arrangement::Outline> = Vec::new();
        for (body, outline) in bodies.iter().zip(&outlines) {
            let place = body.object.unwrap_or(0);
            let own_of = own.iter().find(|own| own.object == place);
            let others = (body_filaments(&settings, &own, body).into_iter())
                .chain(support_filaments(&settings, own_of));
            also.extend(others.filter(|other| *other > 0).map(|other| {
                let (_, points, top, object) = outline.clone();
                (other as u32 - 1, points, top, object)
            }));
        }
        for object in &painted {
            for facet in object.facets.iter().filter(|facet| facet.filament > 0) {
                let points = facet.corners.map(|at| [f64::from(at[0]), f64::from(at[1])]);
                let top = facet
                    .corners
                    .iter()
                    .fold(f32::MIN, |top, at| top.max(at[2]));
                let loaded = crate::mixed::loaded_of(&settings, [usize::from(facet.filament)]);
                also.extend(loaded.into_iter().filter(|own| *own > 0).map(|own| {
                    let top = f64::from(top - min[2]);
                    (
                        own as u32 - 1,
                        points.to_vec(),
                        top,
                        object.object.unwrap_or(0),
                    )
                }));
            }
        }
        // What may stick out of it.
        let mut supported = Vec::new();
        for outline in &outlines {
            let own_of = own.iter().find(|own| own.object == outline.3);
            let value = |key: &str| {
                (own_of.and_then(|own| own.settings.iter().find(|(name, _)| name == key)))
                    .map(|(_, value)| value.as_str())
                    .or_else(|| settings.text(key))
            };
            let beside = crate::beside::any(&settings, own_of);
            if let Some(out) = crate::model::arrangement::supports_come(outline.2, &value, beside) {
                supported.push((outline.clone(), out));
            }
        }
        let found = crate::model::arrangement::Printing {
            settings: &settings,
            filaments,
            bodies: outlines,
            also,
            supported,
            tower: tower.map(|tower| tower.bounds()),
        };
        return Ok(Ran::KeptOff(Box::new(found.kept_off()?)));
    }
    // An object's own supports are refused in vase mode as the plate's.
    if vase {
        for group in &layering.groups {
            crate::spiral::refuse(&group.settings, 1, 1)?;
        }
    }
    let support_used = {
        let plate = settings.flag("enable_support")? == Some(true);
        let mut any = plate && (layering.group_of.is_empty() || layering.group_of.contains(&0));
        for group in &layering.groups {
            any |= group.settings.flag("enable_support")? == Some(true);
        }
        any
    };
    let all_bodies = bodies.len();
    let mut regions = crate::regions::Regions::default();
    regions.set_mixed(mixed.clone());
    if !mixed_used.is_empty() {
        layering.with_a_mixed_filament(&settings)?;
    }
    // A tower the objects' own filaments are sure to give; what supports in
    // another may, once they are there (below).
    if let Some(refused) = layering.tower_refused {
        let filaments = object_filaments(&settings, &own, bodies.iter(), painted.iter()).len();
        if crate::layering::tower_is_certain(&settings, filaments)? {
            return Err(refused.into());
        }
    }
    let nozzle_sizes = crate::nozzle_process::filament_sizes(&settings)?;
    crate::mixed::refuse_types(&settings, &mixed, &mixed_used)?;
    let two_sized = crate::mixed::TwoSizes::of(&settings, &mixed, &mixed_used, |filament| {
        nozzle_sizes
            .as_ref()?
            .get(filament.checked_sub(1)?)
            .copied()
    })?;
    let widths = settings.floats("nozzle_diameter")?.unwrap_or_default();
    let insets = crate::mix_bias::Insets::of(&settings, &mixed, &mixed_used, |filament| {
        let own = (nozzle_sizes.as_ref()).and_then(|sizes| sizes.get(filament - 1).copied());
        own.or(widths.first().copied().flatten()).unwrap_or(0.4)
    })?;
    let mixed_painted: Vec<usize> = (painted.iter().flat_map(|object| &object.facets))
        .map(|facet| usize::from(facet.filament))
        .filter(|filament| mixed_used.contains(filament))
        .collect();
    // Nozzles of two sizes: each filament's regions print with its
    // nozzle's process (`crate::nozzle_process`).
    // Only where one of them prints: a nozzle of another size nothing on the
    // plate prints from changes nothing.
    let by_nozzle =
        Some(nozzles).filter(|nozzle| prints_otherwise(nozzle, &settings, &own, &bodies, &painted));
    if let Some(nozzle) = by_nozzle {
        regions.set_nozzles(nozzle);
    }
    // Supports in a filament chosen for them are laid at its nozzle's width
    // there (`crate::support_nozzles`), and ones matched to what they touch
    // must be ones its nozzle lays.
    let support_asked = two_nozzles
        && (0..own.len().max(1)).any(|at| {
            let own = own.get(at);
            crate::support_matching::asked(&settings, own)
                || !support_filaments(&settings, own).is_empty()
        });
    let spans: Vec<crate::support_nozzles::Span> = (bodies.iter())
        .flat_map(|body| {
            let heights = || {
                body.solid
                    .vertices
                    .iter()
                    .map(|vertex| f64::from(vertex[2]))
            };
            let from = heights().fold(f64::INFINITY, f64::min);
            let to = heights().fold(f64::NEG_INFINITY, f64::max);
            (body_filaments(&settings, &own, body).into_iter())
                .map(move |filament| crate::support_nozzles::Span { filament, from, to })
        })
        .collect();
    let uneven_mixes = with_uneven_mixes(
        &settings,
        &each_with_own(objects.len(), &own, &instance_labels),
        &own,
        &bodies,
        &painted,
        &thinner,
    );
    remarks.extend(crate::mixed::notes(
        &settings,
        &mixed,
        &mixed_used,
        &mixed_painted,
        &thinner,
        &by_slab,
    )?);
    // A gradient goes over each object's own height, and so do those.
    if !thinner.is_empty() || mixed_used.iter().any(|number| mixed.is_gradient(*number)) {
        regions.set_apart();
    }
    regions.set_split(thinner.rows().clone());
    let (pictures, picture_notes) =
        crate::picture::Pictures::read(&settings, &mixed, &mixed_used, &picture_files);
    regions.set_pictures(pictures.numbers(), &mixed_painted);
    remarks.extend(picture_notes);
    if two_nozzles {
        if support_asked {
            regions.set_apart();
        }
        // By each layer height there is: an object's own may be merged where
        // the plate's is not.
        let heights = std::iter::once(layer_height)
            .chain(layering.groups.iter().map(|group| group.layer_height));
        for height in heights {
            if crate::nozzle_process::merging(&settings, &on_plate, &on_plate.used, height)?
                .is_some()
            {
                regions.set_apart();
                break;
            }
        }
    }
    let mut own_set: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    let plate_filaments = object_filaments(&settings, &own, bodies.iter(), painted.iter());
    // The objects whose walls begin on the bed from a nozzle that lays the
    // first layer as it is: beside them a larger one lays a slab there, in
    // whatever groups they are sliced (`crate::slabs::of_plate`).
    let first_laid_by: BTreeSet<usize> = match crate::nozzle_process::mixed(&settings)? {
        Some(tools) if !tools.one_size => {
            let place_of = |body: &Body| {
                (body.part.and_then(|(at, _)| own.get(at)))
                    .map(|own| own.object)
                    .or(body.object)
                    .unwrap_or(0)
            };
            let low = |body: &Body| body.solid.bounds().map(|(low, _)| f64::from(low[2]));
            let mut bases: BTreeMap<usize, f64> = BTreeMap::new();
            for body in &bodies {
                if let Some(low) = low(body) {
                    let base = bases.entry(place_of(body)).or_insert(low);
                    *base = base.min(low);
                }
            }
            let count = crate::regions::filaments_in(&settings);
            (bodies.iter())
                .filter(|body| {
                    let wall = body_features(&settings, &own, body).wall;
                    let least = crate::slabs::Range::of(tools.size_of(wall)).min;
                    let above = low(body).map(|low| low - bases[&place_of(body)]);
                    (1..=count).contains(&wall)
                        && least <= first_layer_height + 1e-4
                        && above.is_some_and(|above| above < first_layer_height - 1e-4)
                })
                .map(place_of)
                .collect()
        }
        _ => BTreeSet::new(),
    };
    // How many objects the plate has that are not copies of one another, and
    // how often the one sliced next stands there: what more fill for short
    // layers goes by (`crate::short_layers`).
    let alike_on_plate = std::cell::Cell::new({
        let mut first = first_alike.clone();
        first.sort_unstable();
        first.dedup();
        (first.len().max(1), 1)
    });
    #[allow(clippy::too_many_arguments)]
    let object_stage = |bodies: &[Body],
                        painted: &[edge_3mf::Painted],
                        fuzzy_painted: &[edge_3mf::Painted],
                        objects: &[Mesh],
                        places: &[usize],
                        own_settings: Option<&Settings>,
                        own_layers: Option<&[edge_slice::layering::Span]>,
                        layer_height: f64,
                        regions: &mut crate::regions::Regions,
                        own_set: &mut std::collections::BTreeMap<
        String,
        std::collections::BTreeSet<String>,
    >|
     -> Result<ObjectStage, Failure> {
        step(watch, Stage::Layers)?;
        let started = Instant::now();
        // The plate's settings, and what this group is sliced by as a
        // whole: the same, or its objects' own over them.
        let plate_settings = &settings;
        let settings: &Settings = own_settings.unwrap_or(&settings);
        let closing_radius = match own_settings {
            Some(own)
                if own.get("slice_closing_radius")
                    != plate_settings.get("slice_closing_radius") =>
            {
                own.float("slice_closing_radius")?.unwrap_or(closing_radius)
            }
            _ => closing_radius,
        };
        // PrintObjectSlice.cpp `slice_volumes_inner`: of the whole object.
        let mode = settings.text("slicing_mode").unwrap_or("regular");
        let making = edge_slice::Making {
            closing_radius: scaled(closing_radius),
            mode: edge_slice::SlicingMode::from_name(mode)
                .ok_or_else(|| format!("slicing_mode {mode:?} is not known"))?,
            smaller_carves: (plate_settings.flag("enable_order_independent_overlap_carving")?)
                .unwrap_or(false),
        };
        let middles: Vec<(Point2, Point2, Point2)> = (places.iter())
            .filter_map(|place| middles.get(*place).copied())
            .collect();
        let sizes: Vec<Point2> = (places.iter())
            .filter_map(|place| sizes.get(*place).copied())
            .collect();
        let turned_by: Vec<f64> = (places.iter())
            .filter_map(|place| turned_by.get(*place).copied())
            .collect();
        // How far the object standing at a point is turned.
        let turned_at =
            |at: Point2| frame_of(&middles, &turned_by, Some(at)).map_or(0.0, |frame| frame.turned);
        // The raft these objects stand on. They are sliced as they would be
        // on the bed, but for their first layer, one like the others, and
        // put over the raft's layers at the end.
        let mut support = SupportSettings::from_settings(settings)?;
        if !two_nozzles {
            crate::support_nozzles::first_width(settings, &mut support);
        }
        crate::regions::check_branches(settings, &support, layer_height)?;
        let filaments: Vec<usize> = bodies.iter().map(|body| body.filament).collect();
        let raft = crate::layering::raft_of(
            settings,
            &support,
            layer_height,
            first_layer_height,
            &filaments,
            crate::support_nozzles::highest_raft_layer(settings, &on_plate, layer_height)?,
        )?;
        let lift = raft.as_ref().map_or(0.0, edge_support::Raft::top);
        // What fill takes turns by counts the raft's layers too (`Layer::id`),
        // so the first lines on the raft cross its last.
        let number = |index: usize| index + support.raft_layers;
        let (bed_layer_height, first_layer_height) = match &raft {
            Some(_) => (first_layer_height, layer_height),
            None => (first_layer_height, first_layer_height),
        };
        // The top of what this group prints: the plate's, for the plate as
        // one.
        let group_top: f32 = bodies
            .iter()
            .filter_map(|body| body.solid.bounds())
            .map(|(_, high)| high[2])
            .fold(min[2], f32::max);
        let top = top_of(
            bodies,
            if bodies.len() == all_bodies {
                max[2]
            } else {
                group_top
            },
        );
        // The printer's least layer height plays its part in where the
        // reference stops (`edge_slice::layer_planes_for`).
        let least = crate::layer_heights::limits(settings, layer_height, &filaments)?.0;
        let planes_to = |top: f64| {
            let low = min[2].into();
            edge_slice::layer_planes_for(low, top, first_layer_height, layer_height, least)
        };
        let mut planes = match own_layers {
            None => planes_to(top),
            // An object of its own heights is cut through the middle of
            // each of its layers (PrintObject.cpp `slice_z`).
            Some(spans) => spans
                .iter()
                .map(|(low, high)| f64::from(min[2]) + 0.5 * (low + high))
                .collect(),
        };
        // How thick each layer is. With `precise_z_height` the last five are
        // tuned, and cut where they then lie, so that the print ends at the
        // top of the part; `crate::layer_heights` has the rest.
        let (heights, mut quality_notes) = match own_layers {
            None => crate::layer_heights::settle(
                settings,
                &mut planes,
                &crate::layer_heights::Stack {
                    span: (min[2].into(), top),
                    first_layer_height,
                    layer_height,
                    filaments: &filaments,
                },
            )?,
            // Tuned for `precise_z_height` already, object by object
            // (`crate::layering`).
            Some(spans) => (
                crate::layer_heights::LayerHeights::spans(first_layer_height, layer_height, spans),
                crate::layer_heights::note_of_own(
                    settings,
                    spans,
                    top - f64::from(min[2]),
                    layer_height,
                    &filaments,
                )?
                .into_iter()
                .collect(),
            ),
        };
        // With Z contouring every layer but the first is sliced `zaa_min_z`
        // above its bottom (`crate::contour`).
        let zaa = edge_contour::ZaaSettings::read(settings)?;
        let layer_middles = planes.clone();
        if let Some(contouring) = &zaa.zaa {
            crate::contour::plane(contouring, &mut planes, &heights, min[2].into())?;
        }
        // How many of the layers an object ending at `own` has: the first
        // whose middle is not below its top is not made (Slicing.cpp
        // `generate_object_layers`), though a taller object beside it has
        // that layer. With "Precise Z height" the layers are not all as high
        // as set, so it goes by their middles as they are.
        let evenly = settings.flag("precise_z_height")? != Some(true);
        let layers_to = |own: f64| {
            let count = match own_layers {
                _ if own >= top => planes.len(),
                None if evenly => planes_to(own).len(),
                None => layer_middles.partition_point(|middle| *middle < own),
                Some(spans) => (spans.iter())
                    .take_while(|(low, high)| f64::from(min[2]) + low + 0.5 * (high - low) < own)
                    .count(),
            };
            // The first layer is always made.
            count.clamp(1, planes.len().max(1))
        };
        let ended = ended_by(bodies, layers_to, &planes);
        let bodies = ended.as_deref().unwrap_or(bodies);
        // The same for what is painted, which is cut by itself.
        let ends_at = |painted: &edge_3mf::Painted| {
            (bodies.iter())
                .find(|body| painted.object.is_some() && body.object == painted.object)
                .and_then(|body| body.cut.as_ref()?.ends_at)
        };
        let mut hollow = None;
        quality_notes.extend(zaa.notes);
        // Each body's region: its filament's, or one of its own where its
        // object or the part sets something (`crate::regions`).
        let body_keys: Vec<usize> = bodies
            .iter()
            .map(|body| match body.part {
                Some((object, volume)) => {
                    let (object, volume) = (&own[object], &own[object].volumes[volume]);
                    let (filament, overrides) = crate::regions::part_overrides(
                        plate_settings,
                        regions,
                        object,
                        volume,
                        own_set,
                    );
                    let on = body.part.map(|part| crate::regions::OnPart {
                        part,
                        base: body_features(plate_settings, &own, body).given(),
                    });
                    regions.key_for(plate_settings, filament, &overrides, body.object, on)
                }
                None if body.given => regions.key_in(
                    plate_settings,
                    body.filament,
                    &Default::default(),
                    body.object,
                ),
                // Given no filament, it prints in the plate's.
                None => {
                    let features = Features::of_plate(plate_settings)
                        .within(crate::mixed::numbers(plate_settings));
                    let mut overrides = Default::default();
                    features.store(&mut overrides);
                    regions.key_in(plate_settings, features.wall, &overrides, body.object)
                }
            })
            .collect();
        for (body, key) in bodies.iter().zip(&body_keys) {
            regions.met(*key, Whose::of(body));
        }
        // Which bodies are painted, by the painted object they are of.
        let painted_bodies: Vec<Vec<usize>> = (painted.iter())
            .map(|object| crate::paint::painted_bodies(object, bodies))
            .collect();
        for &at in painted_bodies.iter().flatten() {
            if let Some((object, _)) = bodies[at].part {
                regions.met_painted(body_keys[at], object);
            }
        }
        // What was settled of how the parts are made and laid.
        let mut laying_remarks: Vec<String> = Vec::new();
        let hollowed = crate::hollow::hollow(
            bodies,
            |at| (regions.own(body_keys[at])).map_or(plate_settings, |region| &*region.settings),
            &own,
            &instance_labels,
            &planes,
            making,
            &|| watch.cancelled(),
        )?;
        let (bodies, painted, fuzzy_painted) = match hollowed {
            Some((bodies, notes)) => {
                laying_remarks.extend(notes);
                let carved = [painted, fuzzy_painted].map(|all| crate::hollow::carve(all, &bodies));
                let (bodies, [painted, fuzzy_painted]) = &*hollow.insert((bodies, carved));
                (&**bodies, &**painted, &**fuzzy_painted)
            }
            None => (bodies, painted, fuzzy_painted),
        };
        let borrowed: Vec<edge_slice::Body<'_>> = bodies
            .iter()
            .zip(&body_keys)
            .map(|(body, key)| edge_slice::Body {
                solid: &body.solid,
                negative: body.negative.as_ref(),
                filament: *key,
                cut: body.cuts(),
            })
            .collect();
        let holes = crate::holes::HoleSettings::from_settings(settings)?;
        // In vase mode each part is cut above its bottom to its largest
        // outline alone (`crate::spiral`), by its region's bottom layers.
        let largest_from: Vec<Option<usize>> = if vase {
            (body_keys.iter())
                .map(|key| {
                    let own = regions
                        .own(*key)
                        .map_or(settings, |region| &region.settings);
                    crate::spiral::bottom_layers(own, planes.len(), |index| {
                        heights.bottom_of(index)
                    })
                    .map(Some)
                })
                .collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
        // Each object is closed by itself, as the reference slices each
        // object apart: two objects closer than twice the closing radius
        // stay two.
        // Then simplified by 0.0025 mm, unless the slicing resolution is
        // finer than a micron (PrintObjectSlice.cpp `slice_volumes`: "safe
        // enough to simplify the data to speed slicing up").
        let body_objects: Vec<Option<usize>> = bodies.iter().map(|body| body.object).collect();
        let resolution = settings.float("resolution")?.unwrap_or(0.012);
        let simplify = if resolution <= 0.001 {
            0
        } else {
            scaled(0.0025)
        };
        let mut layers = edge_slice::slice_regions_by_object(
            &borrowed,
            &body_objects,
            &planes,
            making,
            &largest_from,
            simplify,
        )?;
        // What is done to the outlines from here on is done to each object's
        // own where objects touch or overlap (`crate::owners`), or come to
        // as they are made larger, or are so near that the first layers'
        // closing would join them.
        let (contour, hole) = (
            scaled(settings.float("xy_contour_compensation")?.unwrap_or(0.0)),
            scaled(settings.float("xy_hole_compensation")?.unwrap_or(0.0)),
        );
        let resized = contour != 0 || hole != 0;
        let elephant_foot = match raft {
            Some(_) => 0.0,
            None => settings.float("elefant_foot_compensation")?.unwrap_or(0.0),
        };
        let elephant_layers = if elephant_foot > 0.0 {
            usize::try_from(
                settings
                    .integer("elefant_foot_compensation_layers")?
                    .unwrap_or(1),
            )
            .unwrap_or(0)
        } else {
            0
        }
        .min(layers.len());
        let mut cutting = crate::conflicts::Cutting {
            places: places.to_vec(),
            planes: planes.clone(),
            making,
            simplify,
            largest_from: largest_from.clone(),
            contour,
            hole,
            as_cut: Vec::new(),
            elephant_foot,
            elephant_layers,
            under: 0,
        };
        let grown = contour.max(0);
        let closed = scaled(closing_radius * 1.5);
        let single = body_keys.first().copied().unwrap_or(1);
        // Whether anything is done that would unite two: beams between the
        // materials of an object, slopes under its overhangs, ...
        let asks = |key: &str| -> Result<bool, Failure> {
            let of = |settings: &Settings| settings.flag(key).map(|on| on == Some(true));
            let mut on = of(settings)?;
            for key in &body_keys {
                on |= regions
                    .own(*key)
                    .map_or(Ok(false), |own| of(&own.settings))?;
            }
            Ok(on)
        };
        let joins = asks("make_overhang_printable")? || asks("interlocking_beam")?;
        let laid_over = (own.iter()).any(|object| {
            !object.ranges.is_empty()
                || (object.volumes.iter()).any(|part| part.kind == crate::PartKind::Modifier)
        });
        let owners = match middles.len() > 1
            && (resized
                || joins
                || laid_over
                || !insets.is_empty()
                || !painted.is_empty()
                || !fuzzy_painted.is_empty()
                || elephant_layers > 0 && body_keys.iter().any(|key| *key != single))
        {
            true => Some(crate::owners::Owners::new(
                &cutting,
                bodies,
                &middles,
                places,
                grown + closed,
            )?),
            false => None,
        };
        let crowded = owners.as_ref().filter(|owners| owners.crowded());
        // Height ranges and modifiers lay their settings over what of an
        // object's parts they take (`crate::regions`).
        let laid = crate::regions::lay_over_parts(
            &mut layers,
            &planes,
            making,
            &own,
            bodies,
            &body_keys,
            regions,
            plate_settings,
            own_set,
            crowded,
        )?;

        let open = layers.iter().any(|layer| layer.open_chains > 0);

        // Overhangs are made printable by growing the layers under them
        // (`make_overhang_printable`), before anything else is done to the
        // layers as cut; `crate::printable` has the rest.
        let mut printable = crate::printable::Printable::from_settings(settings)?;
        let growing: std::collections::BTreeMap<usize, bool> = (layers.iter())
            .flat_map(|layer| layer.by_filament.iter().map(|(key, _)| *key))
            .chain(body_keys.iter().copied())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|key| {
                let theirs = (regions.own(key)).map_or(plate_settings, |own| &*own.settings);
                Ok((key, crate::printable::Printable::asked(theirs)?))
            })
            .collect::<Result<_, Failure>>()?;
        quality_notes.extend(printable.apply(
            &mut layers,
            &heights,
            !painted.is_empty(),
            body_keys.first().copied().unwrap_or(1),
            &|key| growing.get(&key) == Some(&true),
            crowded,
        )?);
        let cut_time = started.elapsed();
        let painting = Instant::now();

        // Colours painted onto a part move what they cover from the filament
        // the part is made of to the one painted. Each painted object is
        // shared out by itself, from its own outline, cut part by part
        // (`crate::paint::outlines`).
        let mut paint_notes = Vec::new();
        let mut shared_anew = false;
        // Read whether or not anything is painted: how deep paint goes is a
        // setting a print follows, with paint or without.
        let wall_params = walls.params(layer_height, false)?;
        let asked = crate::paint::settings(
            settings,
            (&wall_params.outer, &wall_params.inner),
            &[],
            wall_params.arachne.is_none(),
            !painted.is_empty(),
        )?;
        // Each filament's share a shell of its own (`interface_shells`, and a
        // bounded paint depth with `paint_depth_solid_interfaces`;
        // PrintObject.cpp `detect_surfaces_type`, `discover_vertical_shells`,
        // and the tops PerimeterGenerator.cpp finds). The reference does it
        // object by object, for a painted object; here the plate is sliced as
        // one, and a bounded depth on a painted object makes every filament's
        // share on the plate its own shell.
        let mut interfaces = asked.shells_apart || settings.flag("interface_shells")? == Some(true);
        // Each painted object's own outline, layer by layer.
        let mut painted_outlines: Vec<Vec<Vec<ExPolygon>>> = Vec::new();
        // What of each is painted in a mix and is to be moved in, by layer.
        let mut moved_patches: Vec<Vec<Vec<crate::mix_bias::Moved>>> = Vec::new();
        // And which those objects are: their size is not compensated.
        let mut as_cut: Vec<Option<usize>> = Vec::new();
        // And which regions what is painted lies over, by object.
        let mut painted_over: Vec<(Option<usize>, crate::resin_wells::PaintedOver)> = Vec::new();
        if !painted.is_empty() {
            paint_notes.clone_from(&asked.notes);
            let z: Vec<[f64; 2]> = (0..planes.len())
                .map(|index| {
                    let top = heights.top_of(index);
                    [top - heights.height_of(index), top]
                })
                .collect();
            let base = body_keys.first().copied().unwrap_or(1);
            // What a colour paints of an object with settings or feature
            // filaments of its own is a region of its own: that of what it
            // is painted over, in the painted filament (PrintApply.cpp, "add
            // painting regions"). By object: the region it is cut from, and
            // where each colour goes from each region.
            let mut weighed = Vec::with_capacity(painted.len());
            for (object, on) in painted.iter().zip(&painted_bodies) {
                let its = |body: &&Body| object.object.is_some() && body.object == object.object;
                let first = bodies.iter().position(|body| its(&body)).unwrap_or(0);
                let from = body_keys.get(first).copied().unwrap_or(base);
                // Whether the sparse infill has a filament chosen for it,
                // part by part; what modifiers and height ranges make of a
                // part goes by the object's first.
                let own_sparse = |body: &Body| match body.part {
                    Some((object, volume)) => {
                        let (object, volume) = (&own[object], &own[object].volumes[volume]);
                        Features::own_sparse(
                            plate_settings,
                            (object.filament, &object.settings),
                            (volume.filament, &volume.settings),
                        )
                    }
                    None => {
                        let given = body.given.then_some(body.filament);
                        Features::own_sparse(plate_settings, (given, &[]), (None, &[]))
                    }
                };
                let of_first = bodies.get(first).is_some_and(own_sparse);
                let mut under: std::collections::BTreeMap<usize, bool> = match bodies
                    .get(first)
                    .and_then(|body| body.part)
                {
                    Some((place, _)) => regions.met_by(place).map(|key| (key, of_first)).collect(),
                    None => Default::default(),
                };
                under.insert(from, of_first);
                for (body, key) in bodies.iter().zip(&body_keys).rev() {
                    if its(&body) {
                        under.insert(*key, own_sparse(body));
                    }
                }
                // How far its paint goes is asked of its first part's
                // settings, and of the walls of all it has.
                let its_own = if under.keys().any(|key| regions.own(*key).is_some()) {
                    let (theirs, params) = walls_of(regions, plate_settings, from, layer_height)?;
                    let others = (under.keys().filter(|key| **key != from))
                        .map(|key| {
                            let (own, params) =
                                walls_of(regions, plate_settings, *key, layer_height)?;
                            Ok((own, params.outer, params.inner))
                        })
                        .collect::<Result<Vec<_>, Failure>>()?;
                    Some(crate::paint::settings(
                        theirs,
                        (&params.outer, &params.inner),
                        &others,
                        params.arachne.is_none(),
                        true,
                    )?)
                } else {
                    None
                };
                let asks = its_own.as_ref().unwrap_or(&asked);
                interfaces |= asks.shells_apart;
                for note in &asks.notes {
                    if !paint_notes.contains(note) {
                        paint_notes.push(note.clone());
                    }
                }
                // A mixed filament's patches are given over to those it is made
                // of (`crate::mixed::give_over`).
                let colours: std::collections::BTreeSet<usize> = (object.facets.iter())
                    .map(|facet| usize::from(facet.filament))
                    .filter(|colour| *colour > 0)
                    .flat_map(|colour| mixed.made_of(colour).into_iter().chain([colour]))
                    .collect();
                let (top, bottom) = crate::paint::shells(under.keys().map(|key| {
                    (regions.own(*key)).map_or(plate_settings, |region| &*region.settings)
                }))?;
                let mut paint = edge_paint::PaintSettings {
                    top,
                    bottom,
                    bed: on_bed.then_some(min[2].into()),
                    ..asks.paint.clone()
                };
                let keeps_fill = !asks.fills;
                let by_nozzle = regions.by_nozzle();
                // How wide each colour has to be for its walls, the part's
                // own as 0.
                let mut least: std::collections::BTreeMap<usize, edge_paint::Least> =
                    Default::default();
                let under_keys: std::collections::BTreeSet<usize> = under.keys().copied().collect();
                // The regions each colour is laid in.
                let mut laid_in: std::collections::BTreeMap<
                    usize,
                    std::collections::BTreeSet<usize>,
                > = Default::default();
                // The colours that print as what they are laid over does.
                let mut same = colours.clone();
                let mut becomes = crate::paint::Becomes::new();
                let mut over = crate::resin_wells::PaintedOver::new();
                let place = (bodies.get(first))
                    .and_then(|body| body.part)
                    .map(|(place, _)| place);
                // Whose paint it is, with settings of its own or without: one
                // beside it in the same filament has no region for it.
                let whose =
                    (bodies.get(first).filter(|body| its(body))).map(crate::regions::Whose::of);
                for (under, own_sparse) in under {
                    // A part without paint keeps what it has.
                    let takes = on.iter().any(|&at| body_keys[at] == under)
                        || place.is_some_and(|place| regions.takes_paint(under, place));
                    if !takes && !on.is_empty() {
                        becomes.extend(colours.iter().map(|&colour| ((under, colour), under)));
                        continue;
                    }
                    for &colour in &colours {
                        let key = regions.painted(
                            under,
                            plate_settings,
                            colour,
                            own_sparse || keeps_fill,
                            whose,
                        );
                        if key != colour {
                            becomes.insert((under, colour), key);
                        }
                        if key != under {
                            same.remove(&colour);
                            over.insert(key, under);
                        }
                        laid_in.entry(colour).or_default().insert(key);
                    }
                }
                painted_over.push((object.object, over));
                // A colour from a nozzle of another size, or with settings
                // of its own, is laid with that nozzle's walls: what of it
                // is too small to print, and how far it keeps from the
                // outline, go by them, and the depth by the widest of all
                // (`compute_layer_color_stat`,
                // `multi_material_segmentation_by_painting`).
                if by_nozzle {
                    let lines_in = |keys: &std::collections::BTreeSet<usize>| {
                        let walls = (keys.iter())
                            .map(|key| walls_of(regions, plate_settings, *key, layer_height))
                            .collect::<Result<Vec<_>, _>>()?;
                        let lines = crate::paint::lines(
                            (walls.iter()).map(|(theirs, params)| (*theirs, &params.outer)),
                        )?;
                        Ok::<_, Failure>(lines)
                    };
                    let (theirs, params) = walls_of(regions, plate_settings, from, layer_height)?;
                    let all: std::collections::BTreeSet<usize> = (laid_in.values().flatten())
                        .chain(&under_keys)
                        .copied()
                        .collect();
                    let others = (all.iter().filter(|key| **key != from))
                        .map(|key| {
                            let (own, params) =
                                walls_of(regions, plate_settings, *key, layer_height)?;
                            Ok((own, params.outer, params.inner))
                        })
                        .collect::<Result<Vec<_>, Failure>>()?;
                    let of_all = crate::paint::settings(
                        theirs,
                        (&params.outer, &params.inner),
                        &others,
                        params.arachne.is_none(),
                        true,
                    )?;
                    // What is not painted keeps as far from the outline as
                    // the widest wall that may stand there needs.
                    let own = lines_in(&under_keys)?;
                    paint = edge_paint::PaintSettings {
                        top,
                        bottom,
                        lines: edge_paint::Lines {
                            small: own.small,
                            gaps_filled: own.gaps_filled,
                            ..of_all.paint.lines
                        },
                        colours: (laid_in.iter())
                            .map(|(colour, keys)| {
                                // What a colour is carried through a shell
                                // keeps from the outline is for the part's
                                // own wall, which may need more.
                                let lines = lines_in(keys)?;
                                let keeps = lines.keeps.max(own.keeps);
                                Ok((*colour, edge_paint::Lines { keeps, ..lines }))
                            })
                            .collect::<Result<_, Failure>>()?,
                        ..of_all.paint
                    };
                }
                for (colour, keys) in laid_in.iter().chain([(&0, &under_keys)]) {
                    let narrowest = (keys.iter())
                        .map(|key| walls_of(regions, plate_settings, *key, layer_height))
                        .map(|walls| Ok(crate::paint::narrowest(&walls?.1)?))
                        .collect::<Result<Vec<_>, Failure>>()?;
                    let widest = (narrowest.into_iter().flatten()).max_by_key(|least| least.width);
                    if let Some(narrowest) = widest {
                        least.insert(*colour, narrowest);
                    }
                }
                weighed.push((from, becomes, paint, least, same, laid_in));
            }
            let patch_by_patch = !mixed.is_empty()
                && settings.flag("mixed_filament_region_collapse")? != Some(false);
            let (tops, thick): (Vec<f64>, Vec<f64>) = (0..planes.len())
                .map(|index| (lift + heights.top_of(index), heights.height_of(index)))
                .unzip();
            // The paint of a wider nozzle goes several layers at a time where
            // it can't lay each alone. Where it can, each is a turn, as in the
            // reference, and the nozzle takes those together that come out in
            // one filament.
            let mut together = crate::mixed::Together::default();
            for number in &mixed_used {
                let made_of: Vec<usize> = mixed.made_of(*number).into_iter().take(1).collect();
                let laid =
                    crate::nozzle_process::merging(settings, &on_plate, &made_of, layer_height)?;
                if let Some(laying) = laid.as_ref().and_then(|own| own.first())
                    && laying.too_thin(layer_height)
                {
                    together.add((*number, None), laying, &tops, &thick);
                }
            }
            let indented = crate::mix_indent::asked(settings)?;
            // Worked out side by side, then applied in the order given.
            let shares = painted
                .par_iter()
                .zip(&weighed)
                .map(|(object, (from, _, paint, least, same, laid_in))| {
                    let own = crate::paint::outlines(
                        object,
                        ends_at(object),
                        &planes,
                        making,
                        simplify,
                        *from,
                    )
                    .map_err(|e| e.to_string())?;
                    let outlines: Vec<&[ExPolygon]> = own.iter().map(Vec::as_slice).collect();
                    let facets: Vec<edge_paint::Facet> = object
                        .facets
                        .iter()
                        .map(|facet| edge_paint::Facet {
                            corners: facet.corners,
                            filament: facet.filament,
                        })
                        .collect();
                    let mut used: Vec<usize> = facets
                        .iter()
                        .map(|facet| usize::from(facet.filament))
                        .filter(|filament| *filament > 0)
                        .collect();
                    used.push(regions.filament(*from));
                    used.sort_unstable();
                    used.dedup();
                    let paint = edge_paint::PaintSettings {
                        run_scale: crate::paint::run_scale(settings, used)
                            .map_err(|e| e.to_string())?,
                        ..paint.clone()
                    };
                    let mut shares = edge_paint::segment(&outlines, &planes, &z, &facets, &paint)
                        .map_err(|e| e.to_string())?;
                    // The parts that print as a colour does by themselves.
                    let beside = |layer: usize, colour: usize| {
                        let (layer, keys) = (&layers[layer], laid_in.get(&colour));
                        let keys = |key: &usize| keys.is_some_and(|keys| keys.contains(key));
                        if layer.by_filament.is_empty() {
                            return if keys(&base) {
                                layer.regions.clone()
                            } else {
                                Vec::new()
                            };
                        }
                        (layer.by_filament.iter().filter(|(key, _)| keys(key)))
                            .flat_map(|(_, area)| area.iter().cloned())
                            .collect()
                    };
                    // A mix counts its layers from where it is painted.
                    let begins = (patch_by_patch)
                        .then(|| crate::mixed::Begins::new(&mixed, &together, &shares))
                        .transpose()
                        .map_err(|e| e.to_string())?;
                    // What is too narrow is given to its neighbours before a
                    // mix is given over, so on all its layers alike.
                    let refitted = !least.is_empty()
                        && edge_paint::refit(&outlines, &mut shares, least, same, &beside)
                            .map_err(|e| e.to_string())?;
                    if let Some(by) = indented {
                        crate::mix_indent::apply(&mixed, by, &outlines, &mut shares)
                            .map_err(|e| e.to_string())?;
                    }
                    for (layer, shares) in
                        shares.iter().enumerate().filter(|_| !two_sized.is_empty())
                    {
                        for (colour, _) in shares
                            .iter()
                            .filter(|(_, area)| !area.iter().all(crate::mixed::is_sliver))
                        {
                            two_sized.check(&mixed, usize::from(*colour), layer, thick[layer])?;
                        }
                    }
                    let mut moved = Vec::new();
                    if let Some(begins) = begins {
                        moved = crate::mixed::give_over(
                            &mixed,
                            &together,
                            &thinner,
                            &insets,
                            &begins,
                            &mut shares,
                            &tops,
                            &thick,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                    Ok(((shares, refitted), (own, moved)))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let (shares, outlines): (Vec<_>, Vec<_>) = shares.into_iter().unzip();
            (painted_outlines, moved_patches) = outlines.into_iter().unzip();
            as_cut.extend(painted.iter().map(|object| object.object));
            let (shares, refitted): (Vec<_>, Vec<_>) = shares.into_iter().unzip();
            shared_anew |= refitted.contains(&true);
            paint_notes.extend(
                (painted.iter().zip(refitted))
                    .filter(|(_, refitted)| *refitted)
                    .map(|(object, _)| crate::paint::refitted(&object.name)),
            );
            layers
                .par_iter_mut()
                .enumerate()
                .try_for_each(|(index, layer)| {
                    let shares: Vec<_> = (shares.iter().zip(&weighed))
                        .map(|(object, (_, becomes, ..))| (object[index].as_slice(), becomes))
                        .collect();
                    let Some(owners) = crowded else {
                        return crate::paint::apply(layer, &shares, base);
                    };
                    let mut own = owners.split(layer, index)?;
                    for (object, share) in painted.iter().zip(shares) {
                        let at = object
                            .object
                            .and_then(|place| owners.at(place))
                            .unwrap_or(0);
                        crate::paint::apply(&mut own[at], &[share], base)?;
                    }
                    crate::owners::together(layer, own, base)
                })?;
        }

        // The surface of a mix with a bias is moved in where the one of its
        // filaments is laid (`crate::mix_bias`).
        if !insets.is_empty() {
            let (tops, thick): (Vec<f64>, Vec<f64>) = (0..planes.len())
                .map(|index| (lift + heights.top_of(index), heights.height_of(index)))
                .unzip();
            let mut shown: BTreeSet<(usize, usize)> = BTreeSet::new();
            for layer in &layers {
                let one = [(single, layer.regions.clone())];
                let own = match layer.by_filament.is_empty() {
                    true => &one[..],
                    false => &layer.by_filament[..],
                };
                for (key, _) in own.iter().filter(|(_, area)| !area.is_empty()) {
                    if let Some(number) = insets.shown(&thinner, &mixed, regions, *key) {
                        shown.insert((*key, number));
                    }
                }
            }
            let mut together = crate::mixed::Together::default();
            for (key, number) in &shown {
                let made_of: Vec<usize> = mixed.made_of(*number).into_iter().take(1).collect();
                let laid =
                    crate::nozzle_process::merging(settings, &on_plate, &made_of, layer_height)?;
                if let Some(laying) = laid.as_ref().and_then(|own| own.first())
                    && laying.too_thin(layer_height)
                {
                    together.add((*number, regions.home(*key)), laying, &tops, &thick);
                }
            }
            let mut turns = crate::mixed::Turns::new(&mixed, &together, &tops, &thick);
            let cut = crate::mixed::Cut {
                planes: &planes,
                heights: &thick,
                parts: solid_parts(bodies),
            };
            for (key, number) in shown
                .iter()
                .filter(|(_, number)| mixed.is_gradient(*number))
            {
                // Over all the object has, as where its lines are given out.
                let home = regions.home(*key);
                let has = |layer: &edge_slice::LayerRegions| match layer.by_filament.is_empty() {
                    true => !layer.regions.is_empty() && regions.home(single) == home,
                    false => (layer.by_filament.iter())
                        .any(|(key, area)| regions.home(*key) == home && !area.is_empty()),
                };
                let count = layers.iter().rposition(has).map_or(0, |last| last + 1);
                turns.over(*number, home, count, &cut.runs(home, |layer| layer < count));
            }
            let by = |layer: usize, key: usize| {
                let number = insets.shown(&thinner, &mixed, regions, key)?;
                insets.by(number, turns.at_wall(number, regions.home(key), layer, 0))
            };
            let patches = |object: usize, layer: usize| {
                (moved_patches.get(object))
                    .and_then(|own: &Vec<Vec<crate::mix_bias::Moved>>| own.get(layer))
                    .map_or(&[][..], Vec::as_slice)
            };
            let stayed = (layers.par_iter_mut().enumerate())
                .map(|(index, layer)| {
                    let Some(owners) = crowded else {
                        let all: Vec<_> = (0..moved_patches.len())
                            .flat_map(|object| patches(object, index).iter().cloned())
                            .collect();
                        return insets.move_in(layer, &all, |key| by(index, key), single);
                    };
                    let mut own = owners.split(layer, index)?;
                    let mut stayed = 0;
                    for (at, own) in own.iter_mut().enumerate() {
                        let all: Vec<_> = (painted.iter().enumerate())
                            .filter(|(_, object)| {
                                let place = object.object.and_then(|place| owners.at(place));
                                place.unwrap_or(0) == at
                            })
                            .flat_map(|(object, _)| patches(object, index).iter().cloned())
                            .collect();
                        stayed += insets.move_in(own, &all, |key| by(index, key), single)?;
                    }
                    crate::owners::together(layer, own, single)?;
                    Ok(stayed)
                })
                .collect::<Result<Vec<usize>, edge_clip::ClipError>>()?;
            paint_notes.extend(crate::mix_bias::stayed(stayed.into_iter().sum()));
        }

        // Where fuzzy skin is painted on, layer by layer: a band along the
        // painted sides as wide as the widest outer wall of the object
        // (MultiMaterialSegmentation.cpp
        // `fuzzy_skin_segmentation_by_painting`). It is not made regions of
        // its own, as the reference makes it, since only the walls ask
        // where it is: they are laid round all of it either way.
        let mut fuzzy_paint: Vec<Vec<ExPolygon>> = Vec::new();
        // Whether it makes a layer one of several regions there, which it
        // does where it changes anything (PrintObjectSlice.cpp
        // `apply_fuzzy_skin_segmentation`).
        let mut fuzzy_regions = false;
        // And in which objects.
        let mut fuzzy_objects: Vec<Option<usize>> = Vec::new();
        for object in fuzzy_painted {
            let mut band = 0.0f64;
            let mut changes = false;
            let of_it = |body: &&Body| object.object.is_none() || body.object == object.object;
            for (body, key) in bodies.iter().zip(&body_keys) {
                if !of_it(&body) {
                    continue;
                }
                let own = match regions.own(*key) {
                    Some(region) => WallSettings::from_settings(&region.settings)?,
                    None => walls,
                };
                band = band.max(own.params(layer_height, false)?.outer.width);
                changes |= !matches!(
                    own.fuzzy.kind,
                    edge_fuzzy::FuzzyType::All | edge_fuzzy::FuzzyType::Disabled
                );
            }
            // In whichever filament: only the outline is asked for.
            let own = crate::paint::outlines(object, ends_at(object), &planes, making, simplify, 1)
                .map_err(|e| e.to_string())?;
            let facets: Vec<edge_paint::Facet> = (object.facets.iter())
                .map(|facet| edge_paint::Facet {
                    corners: facet.corners,
                    filament: facet.filament,
                })
                .collect();
            let shares = {
                let outlines: Vec<&[ExPolygon]> = own.iter().map(Vec::as_slice).collect();
                edge_paint::segment_sides(&outlines, &planes, &facets, band as f32)
                    .map_err(|e| e.to_string())?
            };
            if shares.iter().all(Vec::is_empty) {
                continue;
            }
            if changes {
                fuzzy_regions = true;
                painted_outlines.push(own);
                as_cut.push(object.object);
                fuzzy_objects.push(object.object);
            }
            fuzzy_paint.resize(planes.len(), Vec::new());
            for (all, own) in fuzzy_paint.iter_mut().zip(shares) {
                all.extend(own);
            }
        }

        let paint_time = painting.elapsed();

        // Beams that key an object's materials into each other, paint among
        // them (`crate::interlocking`).
        if let Some(beams) = crate::interlocking::asked(settings)? {
            let of = |place: Option<usize>| {
                let its = |body: &Body| {
                    (body.object).or_else(|| body.part.map(|(at, _)| own[at].object)) == place
                };
                (bodies.iter().zip(&body_keys))
                    .filter(|(body, _)| place.is_none() || its(body))
                    .map(|(_, key)| *key)
                    .collect()
            };
            let objects: Vec<crate::interlocking::Object> = match middles.is_empty() {
                true => vec![crate::interlocking::Object {
                    middle,
                    keys: of(None),
                }],
                false => (places.iter())
                    .zip(&middles)
                    .map(|(place, (_, _, middle))| crate::interlocking::Object {
                        middle: *middle,
                        keys: of(Some(*place)),
                    })
                    .collect(),
            };
            let lay = |layers: &mut [edge_slice::LayerRegions],
                       objects: &[crate::interlocking::Object],
                       owner: &(dyn Fn(Point2) -> usize + Sync)| {
                crate::interlocking::lay(layers, &beams, objects, owner, regions, plate_settings)
            };
            match crowded {
                Some(owners) => owners.each(&mut layers, single, |at, layers| {
                    lay(layers, &objects[at..=at], &|_| 0)
                })?,
                None => lay(&mut layers, &objects, &|point| owner_of(&middles, point))?,
            }
        }

        // Outlines and holes are made larger or smaller by what the profile
        // sets, to make up for a printer that prints them off size
        // (`xy_contour_compensation`, `xy_hole_compensation`;
        // PrintObjectSlice.cpp, the "make_slices in parallel" part of
        // `PrintObject::slice_volumes`). Growing is done first and shrinking
        // after. On a layer in several filaments the layer is grown as a
        // whole and each filament takes what its own share grown reaches of
        // it, the first to come keeping what two would both reach (that of
        // the object's first part: regions are numbered as they are met,
        // PrintApply.cpp `generate_print_object_regions`); shrinking trims
        // every share to the layer shrunk.
        //
        // Each object by itself, as there: objects that touch, or that
        // growing has touch or overlap, keep an outline each.
        //
        // As the reference has it, none of it is done to an object with
        // colour or fuzzy skin painted on: they cannot be combined. A note
        // says so.
        let as_cut: Vec<usize> = match as_cut.contains(&None) {
            true => places.to_vec(),
            false => as_cut.into_iter().flatten().collect(),
        };
        let mut size_notes = Vec::new();
        if resized {
            // The regions of each object's parts, in the order of the parts.
            let orders: Vec<Vec<usize>> = (0..middles.len().max(1))
                .map(|at| {
                    (bodies.iter().zip(&body_keys))
                        .filter(|(body, _)| {
                            middles.len() < 2 || body.object.as_ref() == places.get(at)
                        })
                        .map(|(_, key)| *key)
                        .collect()
                })
                .collect();
            let painted_on = |at: usize| match middles.len() < 2 {
                true => !as_cut.is_empty(),
                false => (places.get(at)).is_some_and(|place| as_cut.contains(place)),
            };
            (layers.par_iter_mut().enumerate())
                .try_for_each(|(index, layer)| {
                    let Some(owners) = &owners else {
                        return match painted_on(0) {
                            true => Ok(()),
                            false => compensate_size(layer, contour, hole, &orders[0]),
                        };
                    };
                    let mut own = owners.split(layer, index)?;
                    for (at, own) in own.iter_mut().enumerate() {
                        if !own.regions.is_empty() && !painted_on(at) {
                            compensate_size(own, contour, hole, &orders[at])?;
                        }
                    }
                    crate::owners::together(layer, own, single)
                })
                .map_err(|e| e.to_string())?;
            if !painted_outlines.is_empty() {
                for (what, is) in [
                    ("colour", !painted.is_empty()),
                    ("fuzzy skin", fuzzy_regions),
                ] {
                    if is {
                        size_notes.push(format!(
                            "xy_contour_compensation, xy_hole_compensation: not used on an object with {what} painted on it"
                        ));
                    }
                }
            }
        }

        // Which of the objects are in several regions.
        let in_several: Vec<bool> = (0..middles.len().max(1))
            .map(|at| {
                (bodies.iter())
                    .find(|body| middles.len() < 2 || body.object.as_ref() == places.get(at))
                    .is_some_and(|body| regions.several(Whose::of(body)))
            })
            .collect();

        // The first layers are printed slightly smaller than modelled, tapering
        // to nothing over `elefant_foot_compensation_layers`. The modelled
        // outlines are kept: neighbouring layers are still compared with them.
        //
        // As the reference does it (PrintObjectSlice.cpp, the "make_slices in
        // parallel" part of `PrintObject::slice_volumes`): the external wall of
        // the layer in hand sets how narrow a part may be left; a layer in one
        // material is shrunk as it is; a layer in several is closed
        // first by one and a half times the closing radius, so that the seams
        // between its materials are not taken for outline, that is shrunk, and
        // each material keeps what it has inside the result. What was shrunk,
        // closed or not, is what the layer counts as modelled.
        //
        // The reference decides between the two for each object by its count
        // of regions, as is done here where objects touch: closed together
        // they would not be shrunk where they meet. Where none do, a layer on
        // which more than one filament has a share is treated as the second
        // kind, whichever object the shares are in.
        // A part on a raft is left as modelled.
        let mut modelled: Vec<Vec<ExPolygon>> = Vec::with_capacity(elephant_layers);
        // How narrow goes by the outer wall of the first region of each
        // object (`m_regions.front()->flow`): one printed from a wider
        // nozzle keeps more.
        let foot_walls: Vec<WallSettings> = (0..middles.len().max(1))
            .map(|at| {
                let first = (bodies.iter())
                    .position(|body| middles.len() < 2 || body.object.as_ref() == places.get(at));
                let key = first.and_then(|first| body_keys.get(first));
                match key.and_then(|key| regions.own(*key)) {
                    Some(region) => Ok(WallSettings::from_settings(&region.settings)?),
                    None => Ok(walls),
                }
            })
            .collect::<Result<_, Failure>>()?;
        let foot_lines = |index: usize| -> Result<Vec<i64>, Failure> {
            (foot_walls.iter())
                .map(|own| {
                    let outer = own.params(heights.height_of(index), index == 0)?.outer;
                    Ok(scaled(outer.width + outer.spacing))
                })
                .collect()
        };
        let mut by_object = crowded;
        for index in 0..elephant_layers.min(layers.len()) {
            if foot_lines(index)?.windows(2).any(|pair| pair[0] != pair[1]) {
                by_object = owners.as_ref();
            }
        }
        for (index, layer) in layers.iter_mut().take(elephant_layers).enumerate() {
            let lines = foot_lines(index)?;
            let amount = elephant_foot * (1.0 - index as f64 / elephant_layers as f64);
            let compensate = |regions: &[ExPolygon], line: i64| {
                edge_slice::compensate_elephant_foot(regions, line, scaled(amount), middle_of)
            };
            // Regions stay in the order they were in: islands are printed in
            // an order worked out from it. The reference unites what was
            // shrunk again, which here would only shuffle regions that
            // cannot have come to overlap. What the layer was comes back.
            // Several are closed from what each of them has (`Layer::merged`).
            let foot = |regions: &mut Vec<ExPolygon>,
                        shares: &[(usize, Vec<ExPolygon>)],
                        several: bool,
                        line: i64| {
                let (whole, shrunk) = if several {
                    let shares: Vec<ExPolygon> = shares
                        .iter()
                        .flat_map(|(_, own)| own.iter().cloned())
                        .collect();
                    let parts = if shares.is_empty() {
                        &*regions
                    } else {
                        &shares
                    };
                    let whole = edge_clip::closing(parts, closed, edge_clip::Join::MITER)?;
                    let shrunk = kept_inside(regions, &compensate(&whole, line)?)?;
                    (whole, shrunk)
                } else {
                    let shrunk = compensate(regions, line)?;
                    (std::mem::take(regions), shrunk)
                };
                *regions = shrunk;
                Ok::<_, edge_clip::ClipError>(whole)
            };
            let fuzzy = fuzzy_regions && fuzzy_paint.get(index).is_some_and(|own| !own.is_empty());
            let Some(owners) = by_object else {
                let several = match in_several.as_slice() {
                    [only] => *only || fuzzy,
                    _ => layer.by_filament.len() > 1 || fuzzy,
                };
                modelled.push(foot(
                    &mut layer.regions,
                    &layer.by_filament,
                    several,
                    lines[0],
                )?);
                continue;
            };
            let mut own = owners.split(layer, index)?;
            let mut wholes = Vec::new();
            for (((own, place), several), line) in
                (own.iter_mut().zip(places)).zip(&in_several).zip(&lines)
            {
                let several = *several || fuzzy && as_cut.contains(place);
                wholes.extend(foot(&mut own.regions, &own.by_filament, several, *line)?);
                for (_, share) in &mut own.by_filament {
                    *share = edge_clip::intersection(share, &own.regions)?;
                }
            }
            crate::owners::together(layer, own, single)?;
            modelled.push(edge_slice::apart(wholes)?);
        }
        let trimmed = by_object.is_some();
        cutting.as_cut.clone_from(&as_cut);
        let first_layer = FirstLayerMade {
            group: 0,
            on_raft: raft.is_some(),
            printable,
            planes: planes.clone(),
            heights: heights.clone(),
            making,
            resized: (contour, hole),
            as_cut,
            shrunk: if elephant_layers > 0 {
                let of = |at: usize| places.get(at).copied().unwrap_or(0);
                let lines = foot_lines(0)?.into_iter().enumerate();
                Some((
                    lines.map(|(at, line)| (of(at), line)).collect(),
                    scaled(elephant_foot),
                ))
            } else {
                None
            },
            elephant_foot,
            elephant_layers,
        };
        let slice_time = started.elapsed();

        // What the plate prints in, and the filament changes set at its
        // layers: from a change up every layer is printed in the filament it
        // names, as the reference overrides the extruder of every region of a
        // layer (ToolOrdering.cpp `collect_extruders`, `extruder_override`).
        let object_filaments: Vec<usize> = {
            let mut own: Vec<usize> = layers
                .iter()
                .flat_map(|layer| {
                    layer.by_filament.iter().flat_map(|(key, _)| {
                        crate::mixed::used_in(plate_settings, &regions.laid(*key))
                    })
                })
                .collect();
            if own.is_empty() {
                own = body_keys
                    .iter()
                    .take(1)
                    .flat_map(|key| crate::mixed::used_in(plate_settings, &regions.laid(*key)))
                    .collect();
            }
            crate::mixed::loaded_of(settings, own)
        };
        // Whether they are done goes by the whole plate and not by the
        // objects of these layers alone (Print.cpp `object_extruders`).
        let in_all = match plate_filaments.len() {
            0 | 1 => &object_filaments,
            _ => &plate_filaments,
        };
        let (switches, code_notes) = crate::layer_codes::switches(
            custom_gcode.as_ref(),
            settings,
            in_all,
            sequence.is_some(),
            names,
        );
        // By layer, what each region is where they are changed.
        let mut turned: Vec<std::collections::BTreeMap<usize, usize>> = Vec::new();
        if let ([own], false) = (object_filaments.as_slice(), switches.is_empty()) {
            let tops: Vec<f64> = (0..layers.len())
                .map(|index| lift + heights.top_of(index))
                .collect();
            let by_layer = crate::layer_codes::filament_by_layer(&switches, *own, &tops);
            if by_layer.iter().any(|filament| filament != own) && !regions.any() {
                turned = (by_layer.iter())
                    .map(|filament| [(*own, *filament)].into())
                    .collect();
                for (layer, filament) in layers.iter_mut().zip(by_layer) {
                    layer.by_filament = vec![(filament, layer.regions.clone())];
                    layer.cut_by_filament = vec![(filament, layer.regions.clone())];
                }
            } else if by_layer.iter().any(|filament| filament != own) {
                // Every region of the layer goes over to the filament named,
                // each keeping its own settings.
                let single = body_keys.first().copied().unwrap_or(*own);
                for (layer, filament) in layers.iter_mut().zip(by_layer) {
                    let mut now = std::collections::BTreeMap::new();
                    for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
                        if shares.is_empty() {
                            *shares = vec![(single, layer.regions.clone())];
                        }
                        for (key, _) in shares.iter_mut() {
                            let was = *key;
                            *key = regions.in_filament(was, plate_settings, filament);
                            now.insert(was, *key);
                        }
                        shares.sort_by_key(|(key, _)| *key);
                    }
                    turned.push(now);
                }
            }
        }

        // A mix of filaments on nozzles of two sizes goes over to the one whose
        // turn each layer is, and that one's nozzle lays it as it lays any.
        if !two_sized.is_empty() {
            let (tops, thick): (Vec<f64>, Vec<f64>) = (0..layers.len())
                .map(|index| (lift + heights.top_of(index), heights.height_of(index)))
                .unzip();
            let together = crate::mixed::Together::default();
            let turns = crate::mixed::Turns::new(&mixed, &together, &tops, &thick);
            let single = body_keys.first().copied().unwrap_or(1);
            let in_one = |regions: &crate::regions::Regions, key: usize| -> Vec<usize> {
                let laid = regions.laid(key);
                (laid.used().iter().copied())
                    .filter(|own| two_sized.has(*own))
                    .collect()
            };
            // The border's wall of a painted part goes by the region under the
            // paint (`crate::resin_wells`), which is another on each layer.
            for (painted, under) in painted_over.iter().flat_map(|(_, over)| over) {
                let set = regions
                    .own(*under)
                    .map_or(plate_settings, |own| &own.settings);
                let two = [*painted, *under].map(|key| in_one(regions, key).first().copied());
                if let Some(number) = two.into_iter().flatten().next()
                    && crate::resin_wells::Mode::of(set)? == crate::resin_wells::Mode::Border
                {
                    return Err(format!(
                        "{} is laid from nozzles of two sizes, and is on a painted part with \
                         resin wells that have a border: take the paint off, turn the border off, \
                         or put its filaments on nozzles of one size; no G-code was written",
                        crate::mixed::called(&mixed, number)
                    )
                    .into());
                }
            }
            if layers.iter().all(|layer| layer.by_filament.is_empty())
                && !in_one(regions, single).is_empty()
            {
                for layer in &mut layers {
                    layer.by_filament = vec![(single, layer.regions.clone())];
                    layer.cut_by_filament = vec![(single, layer.regions.clone())];
                }
            }
            for (index, layer) in layers.iter_mut().enumerate() {
                for (key, area) in &layer.by_filament {
                    for number in in_one(regions, *key).iter().filter(|_| !area.is_empty()) {
                        two_sized.check(&mixed, *number, index, thick[index])?;
                    }
                }
                for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
                    for (key, _) in shares.iter_mut() {
                        if in_one(regions, *key).is_empty() {
                            continue;
                        }
                        let home = regions.home(*key);
                        let set = regions
                            .own(*key)
                            .map_or(plate_settings, |own| &own.settings);
                        if set.flag("infill_combination")? == Some(true)
                            && two_sized.has(regions.laid(*key).sparse)
                        {
                            let said = "infill_combination: the sparse infill of a mix of \
                                        filaments on nozzles of two sizes is laid layer by layer, \
                                        each from its own nozzle, not several layers together";
                            if !laying_remarks.iter().any(|own| own == said) {
                                laying_remarks.push(said.to_owned());
                            }
                        }
                        *key =
                            regions.turned(*key, plate_settings, |own| match two_sized.has(own) {
                                true => turns.at(own, home, index),
                                false => own,
                            });
                    }
                    shares.sort_by_key(|(key, _)| *key);
                }
            }
        }

        // The filaments in use, and each one's share of every layer. With one
        // filament its share is the layer itself.
        //
        // Each of these is a region (`crate::regions`): `keys` holds each
        // one's key and `used` the filament it prints in, so a filament may
        // come more than once in `used` where it prints regions with settings
        // of their own. Without any, a region is a filament and its key the
        // filament's number.
        let mut keys: Vec<usize> = layers
            .iter()
            .flat_map(|layer| layer.by_filament.iter().map(|(key, _)| *key))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        // The wall of a border round resin wells is laid in the part's own
        // filament, though all of the part be painted over.
        let bordered = |key: &usize| {
            let settings = regions
                .own(*key)
                .map_or(plate_settings, |own| &*own.settings);
            crate::resin_wells::Mode::of(settings)
        };
        let mut hidden = Vec::new();
        for (_, over) in &painted_over {
            for key in crate::resin_wells::hidden(&keys, over) {
                if bordered(&key)? == crate::resin_wells::Mode::Border {
                    keys.push(key);
                    hidden.push(key);
                }
            }
        }
        keys.sort_unstable();
        let mut shares: Vec<Vec<Vec<ExPolygon>>> = if keys.is_empty() {
            keys = vec![body_keys.first().copied().unwrap_or(1)];
            Vec::new()
        } else {
            keys.iter()
                .map(|filament| {
                    layers
                        .par_iter()
                        .enumerate()
                        .map(|(index, layer)| {
                            let own = layer
                                .by_filament
                                .iter()
                                .find(|(of, _)| of == filament)
                                .map_or(&[][..], |(_, regions)| regions.as_slice());
                            // The first layers are shrunk as a whole; each
                            // share keeps what is left of it, object by
                            // object already where they touch.
                            if index < elephant_layers && !trimmed {
                                edge_clip::intersection(own, &layer.regions)
                                    .map_err(|e| e.to_string())
                            } else {
                                Ok(own.to_vec())
                            }
                        })
                        .collect::<Result<Vec<_>, String>>()
                })
                .collect::<Result<_, String>>()?
        };
        let mut used: Vec<usize> = keys.iter().map(|key| regions.filament(*key)).collect();
        // Nozzles of two sizes where the larger one lays several layers as
        // one (`crate::slabs`), and what is not done with that yet.
        let mut printed: Vec<(usize, Vec<usize>)> = (keys.iter().zip(&used))
            .map(|(key, walls)| (*walls, regions.features(*key).lines().to_vec()))
            .collect();
        // A mix is on the nozzle of the filaments it is made of.
        let of_nozzles: Vec<crate::nozzle_process::Printed> = (keys.iter().zip(&printed))
            .map(|(key, (walls, lines))| {
                let wall = regions.features(*key).wall;
                crate::nozzle_process::Printed {
                    walls: *walls,
                    all: crate::mixed::made_of(&mixed, lines.iter().copied()),
                    by_layer: regions.before_turns(*key) != *key
                        || mixed.row(wall).is_some()
                            && !(thinner.shared(wall)
                                && thinner.region(&mixed, regions, *key, wall)),
                }
            })
            .collect();
        let merging = crate::nozzle_process::merging_regions(
            settings,
            &on_plate,
            &of_nozzles,
            layer_height,
            names,
        )?;
        laying_remarks.extend(merging.notes);
        let mut layings = merging.layings;
        if let Some(layings) = &layings {
            let not_done = |what: &str| {
                crate::nozzle_process::not_with_slabs(layings, &used, layer_height, what, names)
            };
            if zaa.zaa.is_some() {
                return Err(not_done("Z contouring"));
            }
        }
        // No layer is higher than a nozzle that prints it.
        crate::nozzle_set::check_height(settings, &used, bed_layer_height, true)?;
        crate::nozzle_set::check_height(settings, &used, layer_height, false)?;
        // Nor is a line narrower than it is high, or far too wide for its
        // nozzle.
        for key in keys.iter().filter(|_| !trial) {
            let own = regions.own(*key).map(|region| &*region.settings);
            let lines = regions.laid(*key).lines();
            crate::refusal::check_region(own.unwrap_or(settings), layer_height, |feature| {
                lines[feature as usize]
            })?;
        }
        // The settings of the stages worked out region by region: the
        // plate's for a filament's own region.
        let smallest_nozzle = (settings.floats("nozzle_diameter")?)
            .and_then(|nozzles| nozzles.into_iter().flatten().reduce(f64::min));
        let filament_nozzles = crate::nozzle_process::filament_sizes(settings)?;
        let walls_override = |mut own: crate::regions::StageSettings| {
            // Ironing goes by filament, and on nozzles of two sizes the
            // filament's own entry is not its nozzle's.
            if let Some(sizes) = &filament_nozzles {
                own.ironing.nozzle_diameters.clone_from(sizes);
            }
            // A region's own settings hold only the nozzle it prints from.
            if let Some(smallest) = smallest_nozzle {
                own.walls.set_smallest_nozzle(smallest);
                own.infill.smallest_nozzle = smallest;
            }
            if let Some(count) = wall_loops {
                own.walls.wall_loops = count;
            }
            if raft.is_some() {
                // None of the layers is squeezed onto the bed.
                own.walls.raft_layers = support.raft_layers;
                own.infill.elephant_foot_density = 1.0;
            }
            own
        };
        let plate_stages = walls_override(crate::regions::StageSettings {
            walls,
            infill: InfillSettings::from_settings(settings)?,
            ironing: edge_infill::IroningSettings::from_settings(settings)?,
        });
        let mut stages: Vec<crate::regions::StageSettings> = keys
            .iter()
            .zip(&used)
            .map(|(key, filament)| match regions.own(*key) {
                Some(region) => crate::regions::StageSettings::read(&region.settings, *filament)
                    .map(walls_override),
                None => Ok(plate_stages.clone()),
            })
            .collect::<Result<_, _>>()?;
        // Round outlines and holes are resized by what the filament prints
        // them off by, and round holes that run up through the part are made
        // polygons of few sides (`enable_circle_compensation`,
        // `hole_to_polyhole`): after the compensations above and in that
        // order, as in the reference. `crate::holes` has the rest.
        let polyholes = keys
            .iter()
            .map(|key| match regions.own(*key) {
                Some(own) => crate::holes::HoleSettings::from_settings(&own.settings)
                    .map(|theirs| theirs.polyholes),
                None => Ok(holes.polyholes),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut circle_marks =
            crate::holes::apply(&holes, &mut layers, &mut shares, &used, &polyholes)?;

        // Resin wells are made last of all that changes the outlines
        // (PrintObjectSlice.cpp, `make_resin_wells`). Objects nested in one
        // another's bounds are told apart where one of them has any.
        let mut asked_wells =
            crate::resin_wells::plate::asked(plate_settings, regions, &keys, &stages)?;
        let asks = (asked_wells.iter()).any(|own| own.mode != crate::resin_wells::Mode::Off);
        let mut apart = owners.map(crate::owners::Owners::into_apart);
        if apart.is_none() && middles.len() > 1 && asks {
            let made = crate::conflicts::Apart::new(&cutting, bodies, &middles, grown)?;
            apart = Some(made);
        }
        // The walls of an object's last layer are laid as such, whatever
        // stands higher beside it (PerimeterGenerator.cpp, no
        // `upper_slices`): how many layers those of a layer are told of.
        let ends = Ends::new(objects, grown, planes.len(), |at, seen| {
            let of = |body: &&Body| body.object.is_some() && body.object.as_ref() == places.get(at);
            layers_to(top_of(bodies.iter().filter(of), seen))
        });
        // Which of the objects a piece of a layer is of.
        let owner_on = |piece: &ExPolygon, layer: usize| -> Result<usize, edge_clip::ClipError> {
            if middles.len() < 2 {
                return Ok(0);
            }
            let nested = match &apart {
                Some(apart) => apart.owner(piece, layer)?,
                None => None,
            };
            Ok(nested.unwrap_or_else(|| crate::resin_wells::plate::owner_of(&middles, piece)))
        };
        // The outline of an object in several regions is what they are united
        // to with a safety offset, which is not taken back (Layer.cpp
        // `Layer::make_slices`, `union_safety_offset_ex`): it lies ten units
        // outside its walls' own, on every layer but those shrunk for the
        // elephant's foot, whose outline is the one they had before. Hardly
        // any thickness, but the layers of a part are compared by it and the
        // branches of tree supports stand by it.
        //
        // Where two regions meet on a straight edge each has a corner, a few
        // units off it as those are rounded. The reference's clipping library
        // leaves out corners on a line; here they are taken out again, or a
        // tree's tips are set out along the edge from another place.
        const EVEN: edge_geom::Coord = 20;
        if in_several.contains(&true) && !shares.is_empty() {
            (layers.par_iter_mut().enumerate())
                .skip(elephant_layers)
                .try_for_each(|(index, layer)| {
                    let mut own = vec![Vec::new(); in_several.len()];
                    for piece in shares.iter().flat_map(|share| &share[index]) {
                        let at = owner_on(piece, index)?;
                        if in_several[at] {
                            own[at].push(piece.clone());
                        }
                    }
                    if own.iter().all(Vec::is_empty) {
                        return Ok(());
                    }
                    let mut whole = Vec::new();
                    for piece in std::mem::take(&mut layer.regions) {
                        if !in_several[owner_on(&piece, index)?] {
                            whole.push(piece);
                        }
                    }
                    for own in own.iter().filter(|own| !own.is_empty()) {
                        whole.extend(edge_clip::offset(
                            own,
                            crate::neighbours::SAFETY,
                            edge_clip::Join::MITER,
                        )?);
                    }
                    layer.regions = edge_clip::simplify(&whole, EVEN)?;
                    Ok::<_, edge_clip::ClipError>(())
                })?;
        }
        let mut wells = crate::resin_wells::plate::make(
            &crate::resin_wells::plate::Group {
                plate: plate_settings,
                own: &own,
                regions,
                keys: &keys,
                stages: &stages,
                bodies,
                body_keys: &body_keys,
                places,
                owner: &|piece, layer| Ok(owner_on(piece, layer)?),
                counts: match ends.last.is_empty() {
                    true => vec![layers.len()],
                    false => ends.last.iter().map(|last| last + 1).collect(),
                },
                planes: &planes,
                heights: &heights,
                turned: &turned,
                painted: &painted_over,
                vase,
            },
            &asked_wells,
            &mut crate::resin_wells::plate::Layers {
                whole: &mut layers,
                shares: &mut shares,
                modelled: &mut modelled,
                marks: &mut circle_marks,
            },
        )?;
        // A part painted all over that got no wall is no region.
        let bare_slots: Vec<usize> = (shares.iter().enumerate())
            .filter(|(slot, own)| hidden.contains(&keys[*slot]) && own.iter().all(Vec::is_empty))
            .map(|(slot, _)| slot)
            .collect();
        if !bare_slots.is_empty() {
            for slot in bare_slots.iter().rev() {
                keys.remove(*slot);
                used.remove(*slot);
                printed.remove(*slot);
                stages.remove(*slot);
                shares.remove(*slot);
                asked_wells.remove(*slot);
                if let Some(layings) = &mut layings {
                    layings.remove(*slot);
                }
            }
            circle_marks.without(&bare_slots);
            wells.without(&bare_slots);
        }

        // The part's outlines as modelled: what supports, brim and skirt stand
        // off, and what neighbouring layers are compared by, so a first layer
        // shrunk against elephant foot does not count as an overhang above it.
        let outlines: Vec<&[ExPolygon]> = (0..layers.len())
            .map(|index| {
                modelled
                    .get(index)
                    .map_or(layers[index].regions.as_slice(), Vec::as_slice)
            })
            .collect();

        // A bridge that is a region of its own takes a strip of the regions
        // beside it to hold on to, and has no walls along them
        // (`crate::neighbours`). `cut` is what each region was before, where
        // any gave one. Not on a plate that prints from nozzles of two
        // sizes, as in the reference (Layer.cpp
        // `bridges_anchor_in_neighbours`).
        let holds = shares.len() > 1 && !two_nozzles;
        let outer_wall = |region: usize, index: usize| -> Result<Coord, String> {
            (stages[region].walls)
                .params_at(heights.height_of(index), index, layers.len())
                .map(|params| params.outer.scaled_width())
                .map_err(|e| e.to_string())
        };
        let cut = match holds {
            true => crate::neighbours::anchor_all(&shares, &outlines, &outer_wall)?
                .map(|anchored| std::mem::replace(&mut shares, anchored)),
            false => None,
        };
        if let Some(layings) = layings.as_ref().filter(|_| raft.is_none()) {
            let all: Vec<f64> = (0..layers.len()).map(|at| heights.height_of(at)).collect();
            crate::slabs::give_ground(
                layings,
                &|slot| regions.home(keys[slot]),
                &all,
                &mut shares,
                (first_laid_by.iter()).any(|place| !places.contains(place)),
            )?;
        }
        let share = |filament: usize, layer: usize| -> &[ExPolygon] {
            match shares.get(filament) {
                Some(own) => &own[layer],
                None => &layers[layer].regions,
            }
        };
        let slabs = match &layings {
            Some(layings) => {
                for (slot, laying) in layings.iter().enumerate() {
                    let own = &stages[slot];
                    if laying.size > 1 && (own.ironing.enabled() || own.walls.counterbore.is_some())
                    {
                        let what = match own.ironing.enabled() {
                            true => "ironing",
                            false => "bridging counterbore holes",
                        };
                        return Err(crate::nozzle_process::not_with_slabs(
                            layings,
                            &used,
                            layer_height,
                            what,
                            names,
                        ));
                    }
                }
                let all: Vec<f64> = (0..layers.len()).map(|at| heights.height_of(at)).collect();
                // The nozzle chosen for the supports, which begin with a
                // slab too where the first layer is too thin for it.
                let held_up: Vec<f64> = match crate::nozzle_process::mixed(settings)? {
                    Some(tools) if support.enabled && support.filament > 0 => {
                        vec![tools.size_of(support.filament)]
                    }
                    _ => Vec::new(),
                };
                crate::slabs::of_plate(
                    layings,
                    &|slot| regions.home(keys[slot]),
                    &all,
                    &outlines,
                    &share,
                    raft.is_none().then_some(&held_up),
                    (first_laid_by.iter()).any(|place| !places.contains(place)),
                )?
            }
            None => crate::slabs::OfPlate::default(),
        };
        let mut beds = crate::bed_slabs::Beds::of(
            settings,
            &printed,
            &|slot| !share(slot, 0).is_empty(),
            &|slot| slabs.bed(slot).map(|top| heights.top_of(top)),
            heights.height_of(0),
        )?;
        for (slot, layer) in &slabs.left_out {
            beds.leave_out(printed[*slot].0, heights.top_of(*layer));
        }
        step(watch, Stage::Walls)?;
        let started = Instant::now();
        // With each layer's walls, what of it is left to be bridged without
        // any: the roof of a hole that narrows from the layer below
        // (`counterbore_hole_bridging`), which `edge_perimeter`'s
        // `counterbore` has the rest of. Every filament's layers side by
        // side: a plate of few layers and many filaments has too few layers
        // alone to keep every thread busy.
        //
        // Regions whose walls are alike have them laid round all of them at
        // once (`crate::regions::wall_groups`): the first of them in each
        // group lays them, by the settings of the one with the densest
        // sparse fill on the layer, and each keeps what of the area inside
        // them is its own.
        //
        // One in a slab on a layer has its own walls alone there, and the
        // others go on with theirs (Layer.cpp `make_perimeters`).
        let groups = crate::regions::wall_groups(&keys, &used, regions, plate_settings, &|slot| {
            asked_wells[slot].loops
        });
        let regions_ref: &crate::regions::Regions = regions;
        let members = |slot: usize, index: usize| -> Vec<usize> {
            if slabs.at(slot, index).is_some() {
                return vec![slot];
            }
            (0..used.len())
                .filter(|other| groups[*other] == groups[slot] && slabs.at(*other, index).is_none())
                .collect()
        };
        // Layer.cpp `make_perimeters`: "Use the region with highest infill
        // rate".
        let densest_of = |several: &[usize]| {
            several.iter().copied().fold(several[0], |best, member| {
                if stages[member].infill.sparse_infill_density_percent
                    > stages[best].infill.sparse_infill_density_percent
                {
                    member
                } else {
                    best
                }
            })
        };
        // Where on a layer which fuzzy skin is, for walls laid round some of
        // the regions: each region's own, and what is painted on in place of
        // it (PrintApply.cpp, `fuzzy_skin_painted_regions`). None where they
        // agree and nothing is painted.
        let fuzzy_within = |slots: &[usize],
                            index: usize|
         -> Result<Vec<edge_fuzzy::Region>, String> {
            let paint = fuzzy_paint.get(index).map_or(&[][..], Vec::as_slice);
            let config = |slot: usize| stages[slot].walls.fuzzy_config(index);
            if paint.is_empty() && slots.windows(2).all(|two| config(two[0]) == config(two[1])) {
                return Ok(Vec::new());
            }
            let mut found: Vec<edge_fuzzy::Region> = Vec::new();
            let mut add = |config: edge_fuzzy::FuzzyConfig, area: Vec<ExPolygon>| match found
                .iter_mut()
                .find(|own| own.config == config)
            {
                _ if area.is_empty() => {}
                Some(own) => own.area.extend(area),
                None => found.push(edge_fuzzy::Region { config, area }),
            };
            let mut on = Vec::new();
            for &slot in slots {
                let (config, own) = (config(slot), share(slot, index));
                let painted = edge_fuzzy::FuzzyConfig {
                    kind: edge_fuzzy::FuzzyType::All,
                    ..config
                };
                if paint.is_empty()
                    || config.kind == edge_fuzzy::FuzzyType::Disabled
                    || config == painted
                {
                    add(config, own.to_vec());
                    continue;
                }
                on.push((
                    painted,
                    edge_clip::intersection(own, paint).map_err(|e| e.to_string())?,
                ));
                let rest = edge_clip::difference(own, paint).map_err(|e| e.to_string())?;
                // Five times `SCALED_EPSILON`.
                let rest = edge_clip::opening(&rest, 500, edge_clip::Join::MITER)
                    .map_err(|e| e.to_string())?;
                add(config, rest);
            }
            for (config, area) in on {
                add(config, area);
            }
            if let [one] = found.as_mut_slice() {
                // All over.
                one.area.clear();
                return Ok(found);
            }
            for own in &mut found {
                own.area =
                    edge_clip::offset(&own.area, crate::neighbours::SAFETY, edge_clip::Join::MITER)
                        .map_err(|e| e.to_string())?;
            }
            Ok(found)
        };
        let count = layers.len();
        let layers_for = |index: usize, last: bool| match last {
            true => index + 1,
            false => layers.len(),
        };
        // What of the outlines these walls will not show as they are, by
        // object (`crate::warnings`).
        let look = |walls: &WallSettings,
                    area: &[ExPolygon],
                    params: &edge_perimeter::Params,
                    index: usize,
                    layers: usize|
         -> Result<Vec<(usize, edge_perimeter::Thin)>, String> {
            let mut found = Vec::new();
            for island in area {
                let thin = walls
                    .thin_in(std::slice::from_ref(island), params, index, layers)
                    .map_err(|e| e.to_string())?;
                let first = island.contour.points.first();
                let owner = match (middles.is_empty(), first) {
                    (false, Some(first)) => owner_of(&middles, *first),
                    _ => 0,
                };
                found.extend(thin.into_iter().map(|thin| (owner, thin)));
            }
            Ok(found)
        };
        // The islands along a layer's resin wells are laid first, with the
        // walls those get, then the rest (LayerRegion.cpp `make_perimeters`).
        let beside_wells =
            |index: usize| -> Result<Option<edge_clip::Nearby>, edge_clip::ClipError> {
                let wells = wells.on(index).filter(|own| !own.wells.is_empty());
                wells.map(crate::resin_wells::Wells::beside).transpose()
            };
        let told = crate::resin_wells::told_apart;
        #[expect(clippy::type_complexity, reason = "one use, taken apart below")]
        let walled: Vec<(
            Perimeters,
            Vec<ExPolygon>,
            Vec<(usize, edge_perimeter::Thin)>,
        )> = (0..used.len() * count)
            .into_par_iter()
            .map(|at| {
                let (filament, index) = (at / count, at % count);
                let group = members(filament, index);
                if group[0] != filament {
                    return Ok((Perimeters::default(), Vec::new(), Vec::new()));
                }
                if let Some(laid) = slabs
                    .at(filament, index)
                    .filter(|laid| !laid.slabs.is_empty())
                {
                    // Each slab's walls as high as its layers together, over
                    // what is under the lowest of them (Layer.cpp
                    // `make_merged_perimeters`).
                    let (mut all, mut thin) = (Perimeters::default(), Vec::new());
                    let fuzzy_areas = fuzzy_within(&[filament], index)?;
                    let fuzzy_configs: Vec<_> = fuzzy_areas.iter().map(|own| own.config).collect();
                    let own_walls = &stages[filament].walls;
                    let beside_wells = beside_wells(index).map_err(|e| e.to_string())?;
                    let well_walls = (beside_wells.as_ref())
                        .map(|_| asked_wells[filament].walls_along(own_walls));
                    for slab in &laid.slabs {
                        // One on the bed in the first layer's outline.
                        let whole = match slab.bottom {
                            0 => slab.area.clone(),
                            _ => edge_clip::intersection(share(filament, index), &slab.area)
                                .map_err(|e| e.to_string())?,
                        };
                        let runs: Vec<_> = (ends.runs(&whole, index))
                            .map(|(last, area)| Ok((last, told(&beside_wells, area)?)))
                            .collect::<Result<_, edge_clip::ClipError>>()
                            .map_err(|e| e.to_string())?;
                        for (last, along, area) in runs
                            .into_iter()
                            .flat_map(|(last, told)| told.map(|(along, area)| (last, along, area)))
                        {
                            let area = &*area;
                            if area.is_empty() {
                                continue;
                            }
                            let walls = match (&well_walls, along) {
                                (Some(walls), true) => walls,
                                _ => own_walls,
                            };
                            // One on the bed is the part's first layer, only
                            // thicker (LayerRegion.cpp `make_perimeters`).
                            let (number, of) = match (slab.bottom, last) {
                                (0, true) => (0, 1),
                                (0, false) => (0, layers.len()),
                                _ => (index, layers_for(index, last)),
                            };
                            let mut params = walls
                                .params_at(slab.height, number, of)
                                .map_err(|e| e.to_string())?;
                            walls.roughen(&mut params, number, &fuzzy_configs);
                            if let Some(fuzzy) = &mut params.fuzzy {
                                fuzzy.slice_z =
                                    heights.top_of(index) - heights.height_of(index) / 2.0;
                            }
                            // A wall over air is all that fills the slab's
                            // height there: laid as high as the others, never as
                            // the round thread of a thick bridge (LayerRegion.cpp
                            // `make_perimeters`, `overhang_flow`).
                            if slab.bottom < index
                                && let Some(over_air) = &mut params.over_air
                            {
                                over_air.flow = params.inner.bridging(walls.bridge_flow, false);
                            }
                            let lower = match slab.bottom.checked_sub(1) {
                                Some(below) => {
                                    let carried = (slabs.carried(below, outlines[below]))
                                        .map_err(|e| e.to_string())?;
                                    let held = edge_perimeter::printable_slices(
                                        &carried,
                                        walls.unprintable(vase),
                                    )
                                    .map_err(|e| e.to_string())?;
                                    Some(held.unwrap_or(carried))
                                }
                                None => None,
                            };
                            let upper = match interfaces && index + 1 < layers.len() {
                                true => share(filament, index + 1),
                                false => outlines.get(index + 1).copied().unwrap_or(&[]),
                            };
                            let around = Some(edge_perimeter::Around {
                                upper,
                                lower: lower.as_deref(),
                                fuzzy: &fuzzy_areas,
                            });
                            thin.extend(look(
                                walls,
                                area,
                                &params,
                                index,
                                layers_for(index, last),
                            )?);
                            let mut made =
                                edge_perimeter::classic_about(area, &params, around, middle_of)
                                    .map_err(|e| e.to_string())?;
                            circle_marks
                                .flag(filament, index, &whole, &params, &mut made)
                                .map_err(|e| e.to_string())?;
                            all.append(made);
                        }
                    }
                    return Ok((all, Vec::new(), thin));
                }
                let present: Vec<usize> = (group.iter().copied())
                    .filter(|member| !share(*member, index).is_empty())
                    .collect();
                let beside_one_another;
                let (lays, regions) = match present.as_slice() {
                    [] => (filament, share(filament, index)),
                    [one] => (*one, share(*one, index)),
                    several => {
                        beside_one_another = (several.iter())
                            .flat_map(|member| share(*member, index).iter().cloned())
                            .collect::<Vec<_>>();
                        (densest_of(several), beside_one_another.as_slice())
                    }
                };
                // What of the other regions the walls are laid round too, and
                // then taken off: those a bridge hangs from, and the strips
                // this one gave.
                let mut lent = Vec::new();
                if holds && let (Some(first), Some(below)) = (present.first(), index.checked_sub(1))
                {
                    let walls = &stages[*first].walls;
                    let params = walls
                        .params_at(heights.height_of(index), index, layers.len())
                        .map_err(|e| e.to_string())?;
                    let others: Vec<ExPolygon> = (0..used.len())
                        .filter(|slot| !group.contains(slot))
                        .flat_map(|slot| share(slot, index).iter().cloned())
                        .collect();
                    let depth = crate::neighbours::Walls {
                        loops: walls.wall_loops,
                        outer: params.outer.scaled_width(),
                        spacing: params.inner.scaled_spacing(),
                    };
                    lent = crate::neighbours::along_bridges(
                        regions,
                        &others,
                        depth,
                        outlines[index],
                        outlines[below],
                    )
                    .map_err(|e| e.to_string())?;
                    for member in &present {
                        let was = cut.as_ref().map(|cut| cut[*member][index].as_slice());
                        if let Some(was) = was.filter(|was| *was != share(*member, index)) {
                            // One given to a region of this group keeps the
                            // walls they share.
                            lent.extend(
                                edge_clip::difference(was, regions).map_err(|e| e.to_string())?,
                            );
                        }
                    }
                    lent = edge_clip::union_ex(&lent).map_err(|e| e.to_string())?;
                }
                let united;
                let regions = if present.len() < 2 && lent.is_empty() {
                    regions
                } else {
                    let mut own: Vec<&[ExPolygon]> =
                        present.iter().map(|member| share(*member, index)).collect();
                    own.push(&lent);
                    united = crate::neighbours::as_one(&own, &|piece| owner_on(piece, index))
                        .map_err(|e| e.to_string())?;
                    united.as_slice()
                };
                let height = heights.height_of(index);
                let walls = &stages[lays].walls;
                let fuzzy_areas = fuzzy_within(&present, index)?;
                let fuzzy_configs: Vec<_> = fuzzy_areas.iter().map(|own| own.config).collect();
                let mut made = Perimeters::default();
                let (mut bridged, mut thin) = (Vec::new(), Vec::new());
                let own_walls = walls;
                let beside_wells = beside_wells(index).map_err(|e| e.to_string())?;
                let well_walls =
                    (beside_wells.as_ref()).map(|_| asked_wells[lays].walls_along(own_walls));
                let runs: Vec<_> = (ends.runs(regions, index))
                    .map(|(last, regions)| Ok((last, told(&beside_wells, regions)?)))
                    .collect::<Result<_, edge_clip::ClipError>>()
                    .map_err(|e| e.to_string())?;
                let runs = (runs.into_iter())
                    .flat_map(|(last, told)| told.map(|(along, regions)| (last, along, regions)));
                for (last, along, regions) in runs {
                    let regions = &*regions;
                    if regions.is_empty() && beside_wells.is_some() {
                        continue;
                    }
                    let walls = match (&well_walls, along) {
                        (Some(walls), true) => walls,
                        _ => own_walls,
                    };
                    let mut params = walls
                        .params_at(height, index, layers_for(index, last))
                        .map_err(|e| e.to_string())?;
                    // A vase's layers above its bottom: one classic wall round
                    // the largest piece, with no extra walls over air
                    // (LayerRegion.cpp `make_perimeters`, `spiral_mode`).
                    if vase {
                        let own = regions_ref
                            .own(keys[lays])
                            .map_or(settings, |region| &region.settings);
                        let bottom = crate::spiral::bottom_layers(own, layers.len(), |index| {
                            heights.bottom_of(index)
                        })
                        .map_err(|e| e.to_string())?;
                        if index >= bottom {
                            params.spiral = true;
                            params.arachne = None;
                            params.thin_walls = walls.finds_thin_walls();
                            params.over_air = None;
                        }
                    }
                    walls.roughen(&mut params, index, &fuzzy_configs);
                    if let Some(fuzzy) = &mut params.fuzzy {
                        // The middle of the layer, where it was sliced;
                        // with Z contouring, where that was instead.
                        fuzzy.slice_z = match zaa.zaa {
                            Some(_) => planes[index] - f64::from(min[2]),
                            None => heights.top_of(index) - height / 2.0,
                        };
                    }
                    // A top surface is told from the part as a whole, on
                    // the layer above and the one below.
                    let own_above;
                    let upper = if interfaces && index + 1 < layers.len() {
                        // What of the same share lies on the layer above.
                        let above: Vec<ExPolygon> = (group.iter())
                            .flat_map(|slot| share(*slot, index + 1).iter().cloned())
                            .collect();
                        own_above = edge_clip::union_ex(&above).map_err(|e| e.to_string())?;
                        own_above.as_slice()
                    } else {
                        outlines.get(index + 1).copied().unwrap_or(&[])
                    };
                    // "less what the lower layer could not print"
                    // (LayerRegion.cpp `make_perimeters`).
                    let lower = index.checked_sub(1).map(|below| outlines[below]);
                    let held = match lower {
                        Some(lower) => {
                            edge_perimeter::printable_slices(lower, walls.unprintable(vase))
                                .map_err(|e| e.to_string())?
                        }
                        None => None,
                    };
                    let lower = held.as_deref().or(lower);
                    let around = Some(edge_perimeter::Around {
                        upper,
                        lower,
                        fuzzy: &fuzzy_areas,
                    });
                    let bores = match (&walls.counterbore, lower) {
                        (Some(bore), Some(lower)) => Some(
                            edge_perimeter::split_counterbores(
                                regions, lower, &params, bore, &turned_at,
                            )
                            .map_err(|e| e.to_string())?,
                        ),
                        _ => None,
                    };
                    let walled = match bores {
                        Some(split) => {
                            bridged.extend(split.bridged);
                            Cow::Owned(split.walled)
                        }
                        None => Cow::Borrowed(regions),
                    };
                    thin.extend(look(
                        walls,
                        &walled,
                        &params,
                        index,
                        layers_for(index, last),
                    )?);
                    let mut own =
                        edge_perimeter::classic_about(&walled, &params, around, middle_of)
                            .map_err(|e| e.to_string())?;
                    // The walls round a compensated circle are told apart,
                    // by the regions as they were cut.
                    for member in &group {
                        circle_marks
                            .flag(*member, index, share(*member, index), &params, &mut own)
                            .map_err(|e| e.to_string())?;
                    }
                    made.append(own);
                }
                if lent.is_empty() {
                    return Ok((made, bridged, thin));
                }
                let sequence = edge_perimeter::WallSequence::named(
                    (regions_ref.own(keys[lays]))
                        .map_or(settings, |region| &region.settings)
                        .text("wall_sequence"),
                );
                made.remove_over(&lent, sequence)
                    .map_err(|e| e.to_string())?;
                // The fill there is the other regions'. Of a group each keeps
                // its own below.
                if group.len() < 2 {
                    let own = share(filament, index);
                    let within = |area: &[ExPolygon]| {
                        edge_clip::intersection(area, own).map_err(|e| e.to_string())
                    };
                    made.infill = within(&made.infill)?;
                    made.infill_no_overlap = within(&made.infill_no_overlap)?;
                }
                let bridged = edge_clip::difference(&bridged, &lent).map_err(|e| e.to_string())?;
                Ok((made, bridged, thin))
            })
            .collect::<Result<_, String>>()?;
        let mut walled = walled;
        for (at, (made, _, thin)) in walled.iter_mut().enumerate() {
            // What a slab above has in it lays nothing here. Its walls were
            // worked out all the same: what is inside them says what of the
            // slab is solid.
            if (slabs.at(at / count, at % count)).is_some_and(|laid| laid.slabs.is_empty()) {
                *made = Perimeters {
                    infill: std::mem::take(&mut made.infill),
                    infill_no_overlap: std::mem::take(&mut made.infill_no_overlap),
                    ..Perimeters::default()
                };
                thin.clear();
            }
        }
        let mut thin_of = vec![vec![Vec::new(); count]; middles.len().max(1)];
        for (at, (_, _, thin)) in walled.iter_mut().enumerate() {
            for (owner, thin) in std::mem::take(thin) {
                thin_of[owner][at % count].push(thin);
            }
        }
        let (mut walls_by, mut bored_by): (Vec<Vec<Perimeters>>, Vec<Vec<Vec<ExPolygon>>>) = (
            Vec::with_capacity(used.len()),
            Vec::with_capacity(used.len()),
        );
        let mut walled = walled.into_iter();
        for _ in 0..used.len() {
            let (walls, bored): (Vec<Perimeters>, Vec<Vec<ExPolygon>>) = (walled
                .by_ref()
                .take(count)
                .map(|(walls, bored, _)| (walls, bored)))
            .unzip();
            walls_by.push(walls);
            bored_by.push(bored);
        }
        // Walls along a resin well are closed (`Layer::borders_resin_well`).
        if wells.any() {
            for layers in &mut walls_by {
                (layers.par_iter_mut().enumerate())
                    .try_for_each(|(index, walls)| {
                        let Some(wells) = wells.on(index).filter(|own| !own.band.is_empty()) else {
                            return Ok(());
                        };
                        let band = edge_clip::Nearby::new(&wells.band);
                        for wall in &mut walls.loops {
                            wall.no_seam_gap = band.crossed_by(&wall.polygon.points, true)?;
                        }
                        Ok(())
                    })
                    .map_err(|error: edge_clip::ClipError| error.to_string())?;
            }
        }
        // Each region of a group keeps what of the area inside the walls is
        // its own (Layer.cpp `split_fill_surfaces_by_region`).
        for leader in (0..used.len()).filter(|slot| groups[*slot] == *slot) {
            if groups.iter().filter(|own| **own == leader).count() < 2 {
                continue;
            }
            type Inside = (Vec<ExPolygon>, Vec<ExPolygon>);
            let split: Vec<Vec<(usize, Inside)>> = (0..count)
                .into_par_iter()
                .map(|index| {
                    let group = (0..used.len())
                        .find(|slot| groups[*slot] == leader && slabs.at(*slot, index).is_none())
                        .map_or_else(Vec::new, |first| members(first, index));
                    if group.len() < 2 {
                        return Ok(Vec::new());
                    }
                    let laid = &walls_by[group[0]][index];
                    (group.iter())
                        .map(|member| {
                            let own = share(*member, index);
                            Ok((
                                *member,
                                (
                                    edge_clip::intersection(&laid.infill, own)?,
                                    edge_clip::intersection(&laid.infill_no_overlap, own)?,
                                ),
                            ))
                        })
                        .collect::<Result<Vec<_>, edge_clip::ClipError>>()
                })
                .collect::<Result<_, _>>()?;
            for (index, parts) in split.into_iter().enumerate() {
                for (member, (infill, no_overlap)) in parts {
                    let own = &mut walls_by[member][index];
                    own.infill = infill;
                    own.infill_no_overlap = no_overlap;
                }
            }
        }
        let mut walls_with = std::collections::BTreeMap::new();
        // The walls themselves are the region's by whose settings they were
        // laid, so that its speeds and seams are theirs too
        // (`layerm_config->perimeters`).
        for first in
            (0..used.len()).filter(|slot| groups.iter().filter(|own| *own == slot).count() > 1)
        {
            let mut moves = Vec::new();
            for index in 0..count {
                let group: Vec<usize> = (0..used.len())
                    .filter(|slot| groups[*slot] == first && slabs.at(*slot, index).is_none())
                    .collect();
                let present: Vec<usize> = (group.iter().copied())
                    .filter(|member| !share(*member, index).is_empty())
                    .collect();
                if !present.is_empty() {
                    moves.push((index, group[0], densest_of(&present)));
                }
            }
            for (index, first, lays) in moves.into_iter().filter(|(_, a, b)| a != b) {
                walls_with.insert((groups[first], index), lays);
                let from = &mut walls_by[first][index];
                let kept = Perimeters {
                    infill: std::mem::take(&mut from.infill),
                    infill_no_overlap: std::mem::take(&mut from.infill_no_overlap),
                    ..Perimeters::default()
                };
                let laid = std::mem::replace(from, kept);
                let to = &mut walls_by[lays][index];
                *to = Perimeters {
                    infill: std::mem::take(&mut to.infill),
                    infill_no_overlap: std::mem::take(&mut to.infill_no_overlap),
                    ..laid
                };
            }
        }
        let perimeter_time = started.elapsed();

        let started = Instant::now();
        // Support enforcers and blockers, and supports painted on.
        let mut annotations = if support.lays()
            && own.iter().any(|object| {
                !object.support_paint.is_empty()
                    || !object.support_marks.is_empty()
                    || (object.volumes.iter()).any(|volume| {
                        matches!(
                            volume.kind,
                            edge_3mf::PartKind::SupportEnforcer
                                | edge_3mf::PartKind::SupportBlocker
                        )
                    })
            }) {
            let anchors = support.anchors.is_some();
            crate::regions::support_annotations(&own, places, bodies, &planes, making, anchors)?
        } else {
            crate::regions::Annotated::default()
        };
        annotations
            .by_object
            .resize_with(places.len().max(1), Default::default);
        // How wide the outer walls of each region of one object are, those of
        // its first body first: its supports keep off them.
        let of_one = |key: usize, place: usize| match regions_ref.home(key) {
            Some(home) => home == place,
            None => {
                let own = own.iter().position(|own| own.object == place);
                regions_ref.holds(key, own.map_or(Whose::Plain(Some(place)), Whose::Own))
            }
        };
        let walls_of_one = |place: Option<usize>| -> Result<Vec<f64>, Failure> {
            let first = (bodies.iter().zip(&body_keys))
                .find(|(body, _)| place.is_none() || body.object == place)
                .map(|(_, key)| *key);
            let mut slots: Vec<usize> = (0..keys.len())
                .filter(|slot| place.is_none_or(|place| of_one(keys[*slot], place)))
                .collect();
            slots.sort_by_key(|slot| Some(regions_ref.before_turns(keys[*slot])) != first);
            (slots.into_iter())
                .map(|slot| Ok(stages[slot].walls.params(layer_height, false)?.outer.width))
                .collect()
        };
        for (at, annotations) in annotations.by_object.iter_mut().enumerate() {
            annotations.printed_in =
                filaments_of_one(settings, &own, (places, at), bodies, painted);
            annotations.walls = walls_of_one(places.get(at).copied())?;
            if support.brim_fins.is_some() {
                let object = places.get(at).copied().unwrap_or(0);
                annotations.ears = (brim_ears.get(object).into_iter().flatten())
                    .map(|ear| ([unscaled(ear.at.x), unscaled(ear.at.y)], ear.radius))
                    .collect();
            }
            // A part with thinner or thicker layers in it hangs over by those.
            let several =
                (1..layers.len()).any(|at| (heights.height_of(at) - layer_height).abs() > 1e-6);
            if several || support.stands_beside() || support.anchors.is_some() {
                annotations.heights = (0..layers.len()).map(|at| heights.height_of(at)).collect();
            }
            if support.anchors.is_some() {
                annotations.lifted = crate::beside::hangs(match places {
                    [] | [_] => own.first(),
                    _ => own.iter().find(|own| places[at] == own.object),
                });
            }
        }
        if support.enabled
            && support.style.is_tree()
            && own.iter().any(crate::regions::paints_a_wall)
        {
            quality_notes.push(
                "supports painted on: where an upright wall is painted, no branch is grown to it"
                    .to_owned(),
            );
        }
        let support_groups = if support.enabled {
            crate::regions::support_groups(
                settings, &support, &own, places, bodies, &planes, making,
            )?
        } else {
            Vec::new()
        };
        // What each layer in a mix that is laid in thinner ones is made of.
        let sublayers = {
            let whole: Vec<&[ExPolygon]> = (layers.iter())
                .map(|layer| layer.regions.as_slice())
                .collect();
            let thick: Vec<f64> = (0..layers.len()).map(|at| heights.height_of(at)).collect();
            let cut = crate::mixed::Cut {
                planes: &planes,
                heights: &thick,
                parts: solid_parts(bodies),
            };
            crate::sublayers::Sublayers::new(
                &thinner,
                &mixed,
                regions_ref,
                &crate::sublayers::Slots {
                    keys: &keys,
                    shares: &shares,
                    outlines: &whole,
                    slabs: &slabs,
                },
                &cut,
            )?
        };
        let nozzles = if two_nozzles && (support.enabled || raft.is_some()) {
            let all: Vec<f64> = (0..layers.len()).map(|at| heights.height_of(at)).collect();
            let printed: Vec<crate::support_nozzles::Printed<'_>> = (0..used.len())
                .map(|slot| crate::support_nozzles::Printed {
                    of: (places.iter().copied())
                        .filter(|place| of_one(keys[slot], *place))
                        .collect(),
                    // Those a mix is made of say on which nozzle it is.
                    filaments: crate::mixed::made_of(
                        &mixed,
                        crate::mixed::used_in(plate_settings, &regions_ref.features(keys[slot])),
                    ),
                    laid: (0..layers.len())
                        .map(|layer| sublayers.of_slab(regions_ref, keys[slot], layer))
                        .collect(),
                    areas: (0..layers.len()).map(|layer| share(slot, layer)).collect(),
                })
                .collect();
            crate::support_nozzles::Plate {
                settings,
                on_plate: &on_plate,
                spans: &spans,
                layer_height,
                asked: support_asked,
                on_bed: raft.is_none(),
            }
            .of_objects(plate_settings, &support, places, &printed, &slabs, &all)?
        } else {
            Vec::new()
        };
        // As in the reference (SupportMergePlan.cpp
        // `merge_support_layers_multi_diameter`, `support_groups_active`).
        let unfolded = nozzles.iter().enumerate().any(|(at, own)| {
            let used = own.own.iter().flatten().chain(&own.body).chain(&own.dense);
            support_groups
                .get(at)
                .is_some_and(|groups| groups.len() > 1)
                && used.into_iter().any(|at| own.all[*at].bands.is_some())
        });
        if unfolded {
            quality_notes.push(
                "support settings of a single part: the supports of its object are laid layer by \
                 layer by the nozzle that lays each one, not several at a time by the larger"
                    .to_owned(),
            );
        }
        // Parts that name a filament for their own dense layers.
        let names_its_own: Vec<bool> = (0..objects.len().max(1))
            .map(|at| {
                (support_groups.get(at).into_iter().flatten().skip(1)).any(|group| {
                    ![0, support.interface_filament].contains(&group.settings.interface_filament)
                })
            })
            .collect();
        // Organic trees are laid out for layers of one height, in the
        // reference too, which refuses them on a height profile but not on
        // height ranges: the gaps above and below them are counted in
        // layers of the object's layer height.
        let varying =
            (1..layers.len()).any(|index| (heights.height_of(index) - layer_height).abs() > 1e-9);
        let organic = support.style == edge_support::Style::Tree;
        if own_layers.is_some() && support.enabled && organic && varying {
            quality_notes.push(
                "enable_support: on an object of varying layer heights, the gaps above and below \
                 organic trees are counted in layers of its layer_height, as in the reference"
                    .to_owned(),
            );
        }
        if let Some(how) = bake {
            let centre = middles.first().map_or(middle, |object| object.2);
            let (made, beside) = match (&raft, annotations.by_object.first()) {
                (None, Some(told)) => edge_support::bake(
                    &outlines,
                    centre,
                    [bed_layer_height, layer_height],
                    &support,
                    told,
                    how,
                )?,
                _ => (
                    Err("objects printed on a raft are not supported"),
                    edge_support::Beside::default(),
                ),
            };
            return Err(Box::new(crate::model::baked::ForBake {
                made,
                beside,
                middle: [centre.x, centre.y].map(edge_geom::unscaled),
                heights: (0..layers.len())
                    .map(|index| heights.height_of(index))
                    .collect(),
                stretch,
                bare: stretched_about,
            }));
        }
        if support.walls.is_some() && raft.is_none() {
            let apart = match &mut apart {
                Some(apart) => apart,
                none => none.insert(crate::conflicts::Apart::new(
                    &cutting, bodies, &middles, grown,
                )?),
            };
            plan_beside(
                &outlines,
                &middles,
                middle,
                bed_layer_height,
                layer_height,
                &support,
                &mut annotations,
                apart,
            )?;
        }
        // What comes to lie on them, where that is laid as walls and bottoms
        // rather than as bridges.
        let landings = if (stages.iter()).any(|own| own.infill.over_support_surfaces) {
            landings_of(settings, &support, &annotations.over_parts, layers.len())?
        } else {
            Vec::new()
        };
        let bridgeable = bridges_left_out(settings, &support)?;
        // Which of a filament's or a region's faces do: one that asks for it.
        let over_support_of: Vec<Option<edge_infill::OverSupport<'_>>> = (stages.iter())
            .map(|own| {
                if landings.is_empty() || !own.infill.over_support_surfaces {
                    return Ok(None);
                }
                Ok(Some(edge_infill::OverSupport {
                    layers: &landings,
                    bridgeable: scaled(bridgeable),
                    walls: own.infill.wall_band(layer_height)?,
                }))
            })
            .collect::<Result<_, edge_extrusion::FlowError>>()?;
        let support_time = started.elapsed();

        // What is top, bottom and bridge comes before the supports, which
        // may leave the bridges out.
        let started = Instant::now();
        let infill = plate_stages.infill.clone();
        let mut classify_time = Duration::ZERO;
        let mut surfaces_by = Vec::with_capacity(used.len());
        let mut fills_by: Vec<Vec<Vec<ExtrusionPath>>> = Vec::with_capacity(used.len());
        let classifying = Instant::now();
        // Each layer's area inside the walls, over every filament. Where
        // filaments meet inside a part, the walls between them are not the
        // part's shell.
        let inside_by: Vec<Vec<&[ExPolygon]>> = walls_by
            .iter()
            .map(|perimeters| {
                perimeters
                    .iter()
                    .map(|layer| layer.infill.as_slice())
                    .collect()
            })
            .collect();
        // The one region of its object is told apart from nothing: the
        // reference counts regions object by object.
        let mates = |slot: usize| -> Vec<usize> {
            (0..used.len())
                .filter(|other| {
                    *other == slot || regions_ref.share_an_object(keys[slot], keys[*other])
                })
                .collect()
        };
        // Round an object of several regions goes one set of walls, as deep
        // as the deepest of its regions' and spaced as the closest: of all it
        // has, on the layer or not, as the reference has every region on every
        // layer (PrintObject.cpp `discover_vertical_shells`). One set as deep
        // as the walls that are there reaches into thin places where they are
        // not, and the shell over a slope would be left open there. An object
        // of one region has none, whatever stands beside it, and with a shell
        // for each share no object has. Fuzzy skin painted on makes a region
        // of its own as well, in the same filament. The first layers count as modelled,
        // not as shrunk against elephant foot (PrintObjectSlice.cpp gives
        // their `lslices` back): the layer above the shrunk ones would have a
        // solid ring over what they lost.
        let on_bed = |index: usize| index == 0 && raft.is_none();
        let by_object = !interfaces && (used.len() > 1 || !fuzzy_objects.is_empty());
        let mates_of: Vec<Vec<usize>> = (0..used.len()).map(mates).collect();
        let mut walled = Vec::new();
        if by_object {
            let own_around: Vec<Vec<Option<edge_infill::WallsAround>>> = (stages.iter())
                .map(|own| {
                    (0..layers.len())
                        .map(|index| {
                            (own.infill).walls_around(heights.height_of(index), on_bed(index))
                        })
                        .collect()
                })
                .collect::<Result<_, _>>()?;
            let apart = regions_ref.are_apart();
            // Kept apart, each has its shares to itself on every other layer.
            let whole = match apart {
                true => modelled.len().min(outlines.len()),
                false => outlines.len(),
            };
            let mut by = match middles.len() > 1 {
                true => islands_by_object(&outlines[..whole], &middles, grown),
                false => Vec::new(),
            };
            for at in 0..middles.len().max(1) {
                let place = places.get(at).copied();
                let object = place
                    .and_then(|place| own.iter().position(|own| own.object == place))
                    .map_or(Whose::Plain(place), Whose::Own);
                let slots: Vec<usize> = (0..used.len())
                    .filter(|slot| middles.len() < 2 || regions_ref.holds(keys[*slot], object))
                    .collect();
                // Each layer's by its own height, as walls lie closer in a
                // thicker one.
                let deepest: Option<Vec<edge_infill::WallsAround>> = (0..layers.len())
                    .map(|index| {
                        (slots.iter())
                            .filter_map(|slot| own_around[*slot][index])
                            .reduce(|a, b| edge_infill::WallsAround {
                                depth: a.depth.max(b.depth),
                                spacing: a.spacing.min(b.spacing),
                            })
                    })
                    .collect();
                let fuzzy = (fuzzy_objects.iter())
                    .any(|of| of.is_none() || of.as_ref() == places.get(at) || places.len() < 2);
                // A mix that changes nozzles by the layer is one region still.
                let regions: BTreeSet<usize> = (slots.iter())
                    .map(|slot| regions_ref.before_turns(keys[*slot]))
                    .collect();
                let Some(deepest) = deepest.filter(|_| regions.len() > 1 || fuzzy) else {
                    continue;
                };
                let islands: Vec<Vec<ExPolygon>> = match by.get_mut(at) {
                    Some(own) => {
                        let mut own = std::mem::take(own);
                        own.extend((whole..layers.len()).map(|index| {
                            (slots.iter())
                                .flat_map(|slot| share(*slot, index).iter().cloned())
                                .collect()
                        }));
                        own
                    }
                    None => outlines.iter().map(|layer| layer.to_vec()).collect(),
                };
                walled.push((slots, deepest, islands));
            }
        }
        let inside_round = |inside_by: &[Vec<&[ExPolygon]>], mates: Option<&[usize]>| {
            let round: Vec<edge_infill::Walled<'_>> = (walled.iter())
                .filter(|(slots, _, _)| {
                    mates.is_none_or(|mates| match mates.len() {
                        // Alone in its object: painted fuzzy, or without a
                        // set of its own.
                        1 => slots.as_slice() == mates,
                        _ => slots.iter().any(|slot| mates.contains(slot)),
                    })
                })
                .map(|(_, walls, islands)| edge_infill::Walled { walls, islands })
                .collect();
            edge_infill::inside_walls(inside_by, layers.len(), &round)
        };
        let inside_all: std::collections::BTreeMap<&[usize], _> = if by_object {
            (mates_of.iter().map(Vec::as_slice))
                .filter(|mates| mates.len() > 1)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(|mates| Ok((mates, inside_round(&inside_by, Some(mates))?)))
                .collect::<Result<_, edge_clip::ClipError>>()?
        } else {
            // Each share a shell of its own: no one set of walls round it all.
            [(&[][..], inside_round(&inside_by, None)?)].into()
        };
        let mut anchored_by = Vec::with_capacity(used.len());
        let mut shelter: Vec<Vec<ExPolygon>> = vec![Vec::new(); layers.len()];
        // A shell is as thick as `top_shell_thickness` and
        // `bottom_shell_thickness` ask, measured in the layers as they lie.
        let thick = heights.all();
        let held_up = support.holds_bottoms_up(settings)?;
        let shells_of: Vec<edge_infill::Shells> = (stages.iter())
            .map(|own| {
                let shells = own.infill.shells(layer_height)?;
                let [top_growth, bottom_growth] =
                    own.infill
                        .growth(first_layer_height, layer_height, raft.is_none())?;
                let (first_solid_width, first_outer_width) =
                    (own.infill).first_shell_widths(first_layer_height, raft.is_none())?;
                Ok::<_, edge_extrusion::FlowError>(edge_infill::Shells {
                    interface: interfaces,
                    held_up,
                    first_solid_width,
                    first_outer_width,
                    top_growth,
                    bottom_growth,
                    ..shells
                })
            })
            .collect::<Result<_, _>>()?;
        // Lines lie further apart in a thin layer than in a thick one, so
        // what is measured in them is measured layer by layer.
        let spacings_of: Vec<Vec<edge_infill::Spacings>> = (stages.iter())
            .map(|own| {
                (0..layers.len())
                    .map(|index| (own.infill).spacings(heights.height_of(index), on_bed(index)))
                    .collect()
            })
            .collect::<Result<_, _>>()?;
        let anchoring_of: Vec<Vec<edge_infill::Anchoring>> = (stages.iter())
            .map(|own| {
                (0..layers.len())
                    .map(|index| {
                        let mut anchoring =
                            (own.infill).anchoring(heights.height_of(index), on_bed(index))?;
                        // Nothing small is made solid in a vase
                        // (`process_external_surfaces`, `spiral_mode`).
                        if vase {
                            anchoring.minimum_sparse_area = 0.0;
                        }
                        Ok(anchoring)
                    })
                    .collect()
            })
            .collect::<Result<_, Failure>>()?;
        // The faces of all regions of an object make the shells of each,
        // unless each is a shell of its own.
        let faces_of: Vec<Vec<edge_infill::Faces>> = (0..used.len())
            .into_par_iter()
            .map(|slot| {
                if interfaces || mates_of[slot].len() < 2 {
                    return Ok(Vec::new());
                }
                let slices: Vec<&[ExPolygon]> =
                    (0..layers.len()).map(|index| share(slot, index)).collect();
                let over_support = over_support_of[slot].as_ref();
                edge_infill::shell_faces(
                    &slices,
                    &outlines,
                    &shells_of[slot],
                    over_support,
                    &spacings_of[slot],
                )
            })
            .collect::<Result<_, edge_clip::ClipError>>()?;
        // Filament by filament side by side, each over its layers.
        type Classified = (Vec<Vec<ExPolygon>>, Vec<Vec<Surface>>);
        let classified: Vec<Classified> = inside_by
            .par_iter()
            .enumerate()
            .map(|(filament, inside_walls)| -> Result<Classified, String> {
                let (shells, anchoring) = (&shells_of[filament], &anchoring_of[filament]);
                let over_support = &over_support_of[filament];
                let slices: Vec<&[ExPolygon]> = (0..layers.len())
                    .map(|index| share(filament, index))
                    .collect();
                let mates = mates_of[filament].as_slice();
                let own_inside = if mates.len() == 1 && (used.len() > 1 || by_object) {
                    Some(
                        inside_round(std::slice::from_ref(inside_walls), Some(mates))
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    None
                };
                let sheltered =
                    edge_infill::internal(&slices, &outlines, shells, over_support.as_ref())
                        .map_err(|e| e.to_string())?;
                let beside: Vec<&[edge_infill::Faces]> = (mates.iter())
                    .filter(|slot| **slot != filament)
                    .map(|slot| faces_of[*slot].as_slice())
                    .filter(|faces| !faces.is_empty())
                    .collect();
                // Whatever the filament, a surface is a top or a bottom by
                // what the whole part has above and below it.
                let mut surfaces = edge_infill::classify_over(
                    &slices,
                    &outlines,
                    inside_walls,
                    match &own_inside {
                        Some(own) => own,
                        None => &inside_all[if by_object { mates } else { &[] }],
                    },
                    &thick,
                    shells,
                    over_support.as_ref(),
                    &beside,
                    (middles.len() > 1).then_some(&|at| owner_of(&middles, at)),
                    &spacings_of[filament],
                )
                .map_err(|e| e.to_string())?;
                // A vase is solid only in its bottom layers, the last of
                // them a top, so it is laid as one; above, nothing is
                // solid (PrintObject.cpp `detect_surfaces_type`,
                // `discover_vertical_shells`, `spiral_mode`).
                if vase {
                    let own = regions_ref
                        .own(keys[filament])
                        .map_or(settings, |region| &region.settings);
                    let bottom = crate::spiral::bottom_layers(own, surfaces.len(), |index| {
                        heights.bottom_of(index)
                    })
                    .map_err(|e| e.to_string())?;
                    for (index, layer) in surfaces.iter_mut().enumerate() {
                        let kind = if index >= bottom {
                            edge_infill::SurfaceKind::Sparse
                        } else if bottom > 1 && index == bottom - 1 {
                            edge_infill::SurfaceKind::Top
                        } else {
                            continue;
                        };
                        for surface in layer.iter_mut() {
                            surface.kind = kind;
                            surface.angle = None;
                        }
                    }
                }
                // Sparse fill made solid on the layers `extra_solid_infills`
                // lists, before tops and bottoms reach into the fill beside
                // them (PrintObject.cpp `discover_horizontal_shells`, which
                // the reference runs ahead of `process_external_surfaces`).
                let extra = &stages[filament].infill.extra_solid_infills;
                if !extra.is_empty() {
                    for (index, layer) in surfaces.iter_mut().enumerate() {
                        if edge_infill::extra_solid_layer(extra, index) {
                            edge_infill::make_solid(layer).map_err(|e| e.to_string())?;
                        }
                    }
                }
                // Bridges, bottoms and tops reach into the fill beside them,
                // and each bridge is turned to run from support to support.
                let inside = (mates.len() == 1).then_some(inside_walls.as_slice());
                // What of the other regions is carried holds a bridge as well,
                // when it is turned (LayerRegion.cpp `other_regions_anchors`).
                let carried: Vec<Vec<ExPolygon>> = (surfaces.par_iter().enumerate())
                    .map(|(index, layer)| {
                        let bridged = (layer.iter())
                            .any(|surface| surface.kind == edge_infill::SurfaceKind::Bridge);
                        if !holds || index == 0 || !bridged {
                            return Ok(Vec::new());
                        }
                        let others: Vec<ExPolygon> = (0..used.len())
                            .filter(|slot| *slot != filament)
                            .flat_map(|slot| share(slot, index).iter().cloned())
                            .collect();
                        edge_clip::intersection(&others, outlines[index - 1])
                    })
                    .collect::<Result<_, edge_clip::ClipError>>()
                    .map_err(|e| e.to_string())?;
                let mut anchored =
                    edge_infill::anchor(&surfaces, inside, &carried, anchoring, &turned_at)
                        .map_err(|e| e.to_string())?;
                // What the walls left to be bridged over a hole that narrows
                // is a bridge as it stands, walls between it and the rest.
                if let Some(bore) = &stages[filament].walls.counterbore {
                    let fixed = |at: Point2| {
                        let with = stages[filament].infill.align_to_model;
                        Some(bore.fixed_angle? + if with { turned_at(at) } else { 0.0 })
                    };
                    for (index, bridged) in bored_by[filament].iter().enumerate().skip(1) {
                        if !bridged.is_empty() {
                            edge_infill::bridge_counterbores(
                                &mut anchored[index],
                                bridged,
                                outlines[index - 1],
                                shells.opening,
                                &fixed,
                                bore.added_angle,
                            )
                            .map_err(|e| e.to_string())?;
                        }
                    }
                }
                Ok((sheltered, anchored))
            })
            .collect::<Result<_, String>>()?;
        for (sheltered, anchored) in classified {
            // Each filament's pieces are kept apart, as the reference keeps
            // its regions': a move from one into another is not sheltered.
            for (all, own) in shelter.iter_mut().zip(sheltered) {
                all.extend(own);
            }
            anchored_by.push(anchored);
        }
        // The floors of resin wells, solid whatever the shells are
        // (PrintObject.cpp `prepare_infill`, `solidify_resin_well_floors`).
        wells.solidify(
            &|slot| crate::resin_wells::TopShell::of(&stages[slot].infill),
            &mut anchored_by,
            &heights,
        )?;
        // What each layer gives the next to rest on, whatever the filament.
        let beneath: Vec<edge_infill::Beneath> = (0..layers.len())
            .into_par_iter()
            .map(|index| {
                edge_infill::Beneath::gather(anchored_by.iter().zip(&walls_by).map(
                    |(surfaces, perimeters)| {
                        (
                            surfaces[index].as_slice(),
                            perimeters[index].infill.as_slice(),
                        )
                    },
                ))
            })
            .collect();
        classify_time += classifying.elapsed();
        // The supports themselves, once it is known what bridges.
        step(watch, Stage::Supports)?;
        let supporting = Instant::now();
        let mut bridges = Vec::new();
        if let Some(rule) = crate::support_bridges::LeftOut::new(settings, &support)? {
            let regions: Vec<crate::support_bridges::Region<'_>> = (walls_by.iter())
                .zip(&anchored_by)
                .zip(&stages)
                .map(|((walls, surfaces), own)| crate::support_bridges::Region {
                    walls,
                    surfaces,
                    settings: &own.walls,
                    all_sparse: (own.infill.locked.as_ref()).is_some_and(|locked| locked.all),
                })
                .collect();
            bridges =
                crate::support_bridges::left_out(rule, &regions, &outlines, &slabs, |index| {
                    heights.height_of(index)
                })?;
        }
        let apart = match apart {
            Some(apart) => apart,
            None if support.lays() || raft.is_some() => {
                crate::conflicts::Apart::new(&cutting, bodies, &middles, grown)?
            }
            None => Default::default(),
        };
        let ObjectSupports {
            made:
                edge_support::Supports {
                    lines: mut supports,
                    islands: support_islands,
                    added,
                    hanging,
                    ..
                },
            lines_of: mut support_lines_of,
            added_of,
            beside,
        } = supports_by_object(
            &outlines,
            &middles,
            &sizes,
            middle,
            bed_layer_height,
            layer_height,
            &support,
            &annotations.by_object,
            &bridges,
            support_groups,
            raft.as_ref(),
            &nozzles,
            &apart,
        )?;
        let named = |at: usize| {
            let place = places.get(at).copied().unwrap_or(0);
            (instance_labels.get(place)).map_or((place, String::new()), |label| {
                (label.object, label.name.clone())
            })
        };
        // The ground brim fins take: what else stands there is known once
        // the plate is whole.
        let mut brim_feet: Vec<crate::beside::BrimFeet> = Vec::new();
        for (at, beside) in &beside {
            if let Some(fins) = &beside.brim_fins
                && !fins.foot.is_empty()
            {
                let ground = outlines.first().copied().unwrap_or_default();
                let own = match middles.len() < 2 {
                    true => ground.to_vec(),
                    false => split_by_object(&[ground], &middles, &apart)?
                        .swap_remove(*at)
                        .concat(),
                };
                brim_feet.push(crate::beside::BrimFeet {
                    object: named(*at),
                    foot: fins.foot.clone(),
                    own,
                });
            }
        }
        // What to look at before printing, by object, in the heights its
        // layers have over a raft.
        let warnings = {
            let under = raft.as_ref().map_or(0, edge_support::Raft::count);
            let over = match &raft {
                Some(raft) => heights.clone().over(raft.heights()),
                None => heights.clone(),
            };
            let top = |index: usize| over.top_of(under + index);
            let mut warnings = Vec::new();
            for (index, object) in own.iter().enumerate() {
                let Some(at) = places.iter().position(|place| *place == object.object) else {
                    continue;
                };
                let (number, name) = named(at);
                // Whether a part is painted in other filaments: a side
                // that is lies within the part's bounds.
                let coloured = |part: usize| {
                    let Some((low, high)) = bodies[part].solid.bounds() else {
                        return false;
                    };
                    let within = |corner: &[f32; 3]| {
                        (0..3).all(|axis| {
                            (low[axis] - 1e-3..=high[axis] + 1e-3).contains(&corner[axis])
                        })
                    };
                    (painted.iter())
                        .filter(|one| one.object == Some(object.object))
                        .flat_map(|one| &one.facets)
                        .any(|facet| facet.filament > 0 && facet.corners.iter().all(within))
                };
                let idle = crate::idle_modifiers::modifiers(&own, index, &name, &laid, &coloured);
                warnings.extend(idle.into_iter().map(|warning| (number, warning)));
            }
            // An object that floats prints on supports alone
            // (PrintObject.cpp `floating_gap`).
            for at in 0..middles.len().max(1) {
                let bounds = objects.get(at).and_then(Mesh::bounds);
                let low = bounds.map_or(min[2], |(low, _)| low[2]);
                if f64::from(low) < crate::idle_modifiers::FLOATS {
                    continue;
                }
                let first = outlines.iter().position(|layer| {
                    (layer.iter()).any(|island| {
                        middles.len() < 2 || crate::owners::of_island(&middles, island, grown) == at
                    })
                });
                if let Some(first) = first.filter(|first| *first > 0) {
                    let (number, name) = named(at);
                    let gap = over.bottom_of(under + first);
                    warnings.push((number, Warning::Floats { name, gap }));
                }
            }
            let by_object = settings.text("print_sequence") == Some("by object");
            let types = settings.texts("filament_type").unwrap_or_default();
            let kind = |filament: usize| {
                let kind = types.get(filament.checked_sub(1)?).or(types.first())?;
                Some(kind.as_str())
            };
            for (at, beside) in &beside {
                // Of the support filament, where one is chosen, and of what
                // the walls of the object's first part are printed in.
                let part = (bodies.iter())
                    .find(|body| places.len() < 2 || body.object == places.get(*at).copied())
                    .map(|body| body_features(settings, &own, body).wall);
                let types = kind(support.filament).zip(part.and_then(kind));
                for what in crate::BesideNotice::of(beside, support.enabled, by_object, types) {
                    let (object, name) = named(*at);
                    warnings.push((object, Warning::Beside { name, what }));
                }
            }
            for (at, summary) in wells.summaries() {
                let (object, name) = named(at);
                let wells = *summary;
                warnings.push((object, Warning::ResinWells { name, wells }));
            }
            for (at, layers) in thin_of.iter().enumerate() {
                let (object, name) = named(at);
                let notice = crate::warnings::thin(&name, layers, &top)?;
                warnings.extend(notice.map(|notice| (object, Warning::Thin(notice))));
            }
            let inside = crate::warnings::support_inside(
                &supports[under..],
                &support_lines_of[under..],
                &outlines,
                middles.len().max(1),
                &|point| match middles.is_empty() {
                    true => 0,
                    false => owner_of(&middles, point),
                },
            )?;
            for (at, layers) in inside.iter().enumerate() {
                if let Some(first) = layers.first() {
                    let (object, name) = named(at);
                    let (layers, from) = (layers.len(), top(*first));
                    warnings.push((object, Warning::SupportInside { name, layers, from }));
                }
            }
            // Without supports, whether it should have them.
            if !support.enabled && !trial {
                let width = support.line_width.resolve(support.nozzle_diameter);
                let height_of = |index: usize| heights.height_of(index);
                let split;
                let each: Vec<Vec<&[ExPolygon]>> = if middles.len() < 2 {
                    vec![outlines.iter().map(|layer| &layer[..]).collect()]
                } else {
                    split = islands_by_object(&outlines, &middles, grown);
                    (split.iter())
                        .map(|layers| layers.iter().map(Vec::as_slice).collect())
                        .collect()
                };
                for (at, slices) in each.iter().enumerate() {
                    // Walls that hold all that hangs over answer that.
                    let planned = annotations.by_object.get(at);
                    if (planned.and_then(|own| own.planned.as_ref()))
                        .is_some_and(|planned| planned.holds_all())
                    {
                        continue;
                    }
                    let angle = support.threshold_angle;
                    if let Some(why) = edge_support::needed(slices, &height_of, width, angle)? {
                        let (object, name) = named(at);
                        warnings.push((object, Warning::NeedsSupport { name, why }));
                    }
                }
            }
            warnings
        };
        // What stands beside the supports meets the part on purpose, and is
        // one with them from here on.
        for ((layer, of), (lines, theirs)) in
            (supports.iter_mut().zip(&mut support_lines_of)).zip(added.into_iter().zip(added_of))
        {
            layer.extend(lines);
            of.extend(theirs);
        }
        let support_owner: Vec<Vec<usize>> = (support_lines_of.iter())
            .map(|lines| {
                let place = |at: &usize| places.get(*at).copied().unwrap_or(0);
                lines.iter().map(place).collect()
            })
            .collect();
        let support_woven = crate::support_filaments::woven(&supports);
        let support_leans = crate::support_filaments::leaning(
            &supports,
            nozzles.first().map_or(&[][..], |own| own.all.as_slice()),
        );
        let mut support_filament = crate::support_filaments::taken(
            &mut supports,
            crate::regions::filaments_in(settings),
            crate::support_filaments::weaves_with(
                settings,
                (bodies.iter()).flat_map(|body| body_filaments(settings, &own, body)),
                names,
            )?,
        );
        let given_to = |place: Option<&usize>| -> BTreeSet<usize> {
            // An object with nothing of its own set has no part to be found
            // by, only its place.
            let theirs = |body: &&Body| {
                let of = (body.part.and_then(|(at, _)| own.get(at)))
                    .map(|of| of.object)
                    .or(body.object);
                place.is_none() || of.is_none_or(|of| Some(&of) == place)
            };
            (bodies.iter().filter(theirs))
                .map(|body| body_features(settings, &own, body).given())
                .collect()
        };
        let holds_up = support_lines_of.clone();
        let matching = crate::support_matching::Matching::new(
            settings,
            raft.as_ref().map_or(0, edge_support::Raft::count),
            (names_its_own.into_iter().enumerate())
                .map(|(at, stands_down)| crate::support_matching::Candidate {
                    bounds: (middles.get(at).copied()).unwrap_or((middle, middle, middle)),
                    given: given_to(places.get(at)),
                    stands_down,
                    nozzles: (nozzles.get(at)).map_or_else(Vec::new, |own| own.all.clone()),
                })
                .collect(),
            support_lines_of,
        )?
        .filter(|_| support.enabled || raft.is_some());
        if raft.is_none() && !nozzles.is_empty() {
            beds.add_supports(&supports, &support_filament, &|index| heights.top_of(index));
        }
        // Matching goes by the filament each line was made for.
        if matching.is_some() {
            crate::support_filaments::ask_for_own(&mut support_filament, &support_leans);
        }
        // Those laid nozzle by nozzle have their layers' heights already.
        if nozzles.is_empty() {
            heights.fit(&mut supports[raft.as_ref().map_or(0, edge_support::Raft::count)..])?;
        }
        let supporting = supporting.elapsed();
        let support_time = support_time + supporting;
        step(watch, Stage::Fill)?;
        let classifying = Instant::now();
        let tops: Vec<f64> = (0..layers.len())
            .map(|index| heights.top_of(index))
            .collect();
        // Each region by its own settings, and by the nozzle it prints from.
        let over_infill = (stages.iter())
            .zip(&spacings_of)
            .map(|(stage, spacings)| {
                let mut over = stage.infill.over_infill(layer_height)?;
                over.spacings = spacings.iter().map(|own| own.solid).collect();
                Ok::<_, edge_extrusion::FlowError>(over)
            })
            .collect::<Result<Vec<_>, _>>()?;
        // How templates turn each region's fill from layer to layer. Objects
        // of different heights are not sliced together where a template goes
        // by height (`crate::layering`).
        let spans: Vec<(f64, f64)> = (0..layers.len())
            .map(|index| {
                let bottom = heights.bottom_of(index);
                (bottom, bottom + heights.height_of(index))
            })
            .collect();
        let bridge_turns: Vec<edge_infill::BridgeTurn> = (over_infill.iter())
            .map(|own| (own.direction, own.set_angle))
            .collect();
        // In whole nanometres, as the reference has it (`object->height()`):
        // half of 9.4 mm in single precision ends a layer early.
        let stands = (f64::from(group_top - min[2]) * 1e6).round() / 1e6;
        let fill_turns: Vec<edge_infill::Turns> = (stages.iter())
            .map(|stage| (stage.infill).turns(&spans, layer_height, stands))
            .collect();
        // A template goes by the layer's number, and the fill under a slab
        // is not that of the layer before it.
        if let Some(layings) = &layings
            && (layings.iter().any(|laying| laying.size > 1))
            && (fill_turns.iter()).any(|turns| turns.sparse.is_some() || turns.solid.is_some())
        {
            return Err(crate::nozzle_process::not_with_slabs(
                layings,
                &used,
                layer_height,
                "a rotation template for the fill",
                names,
            ));
        }
        // How bridges over infill run, region by region; what is not turned
        // by the region's own fill beneath is by its `internal_bridge_angle`.
        let bridge_turn = |slot: usize, index: usize, at: Point2| -> edge_infill::BridgeTurn {
            let own = &bridge_turns[slot];
            let own = match &fill_turns[slot].sparse {
                Some(sparse) => {
                    let beneath = sparse[index - 1].to_degrees();
                    (stages[slot].infill.bridged_across(beneath), own.1)
                }
                None => *own,
            };
            if !stages[slot].infill.align_to_model {
                return own;
            }
            edge_infill::with_the_model(own, turned_at(at))
        };
        let hows: Vec<_> = (stages.iter().map(|stage| stage.infill.lightning_how())).collect();
        // What each region's solid fill's filament fills, where that is not
        // one for them all.
        let solids: Vec<usize> = (keys.iter())
            .map(|key| regions.features(*key).solid)
            .collect();
        let mut filled = std::collections::BTreeMap::new();
        if solids.iter().any(|solid| *solid != solids[0]) {
            for solid in &solids {
                filled.entry(*solid).or_insert_with(|| {
                    let mut on: Vec<Vec<ExPolygon>> = vec![Vec::new(); layers.len()];
                    for (walls, _) in (walls_by.iter().zip(&solids)).filter(|(_, of)| *of == solid)
                    {
                        for (all, walls) in on.iter_mut().zip(walls) {
                            all.extend(walls.infill.iter().cloned());
                        }
                    }
                    std::sync::Arc::new(on)
                });
            }
        }
        let ground: Vec<_> = (solids.iter())
            .filter_map(|solid| filled.get(solid).cloned())
            .collect();
        let worth = edge_infill::worth_bridging(&anchored_by, &beneath, &over_infill)?
            .with_lightning(hows.iter().map(Option::is_some).collect())
            .with_ground(ground);
        let place = |point: Option<Point2>| {
            frame_of(&middles, &turned_by, point).unwrap_or(edge_infill::Frame {
                origin: middle,
                bounds: None,
                turned: 0.0,
                body: None,
            })
        };
        // A bare model is one object, all its bodies together.
        let bare = objects.is_empty().then(|| {
            let mut whole = Mesh::default();
            for body in bodies {
                whole.append(&body.solid, &edge_mesh::Transform::IDENTITY);
            }
            whole
        });
        let octrees = crate::octrees::plant(
            &stages.iter().map(|stage| &stage.infill).collect::<Vec<_>>(),
            &(middles.iter().zip(objects))
                .map(|(&(low, high, origin), mesh)| {
                    let bounds = Some((low, high));
                    let turned = 0.0;
                    (
                        edge_infill::Frame {
                            origin,
                            bounds,
                            turned,
                            body: None,
                        },
                        mesh,
                    )
                })
                .chain(bare.as_ref().map(|mesh| (place(None), mesh)))
                .collect::<Vec<_>>(),
            &crate::octrees::Layers {
                surfaces: &anchored_by,
                worth: &worth,
                outlines: &outlines,
                tops: &tops,
                floor: min[2].into(),
            },
            &|point| place(Some(point)),
        )?;
        let lightning = crate::octrees::branch(
            &hows,
            &(middles.iter())
                .map(|&(low, high, origin)| edge_infill::Frame {
                    origin,
                    bounds: Some((low, high)),
                    turned: 0.0,
                    body: None,
                })
                .chain(objects.is_empty().then(|| place(None)))
                .collect::<Vec<_>>(),
            &anchored_by,
            &worth,
            &(0..layers.len())
                .map(|index| heights.height_of(index))
                .collect::<Vec<_>>(),
            &|point| place(Some(point)),
        )?;
        // The patterns lie by the height over the bed, on a raft too.
        let lifted: Vec<f64> = tops.iter().map(|top| lift + top).collect();
        let graded = crate::octrees::grade(
            &stages.iter().map(|stage| &stage.infill).collect::<Vec<_>>(),
            &(middles.iter())
                .map(|&(low, high, origin)| edge_infill::Frame {
                    origin,
                    bounds: Some((low, high)),
                    turned: 0.0,
                    body: None,
                })
                .chain(objects.is_empty().then(|| place(None)))
                .collect::<Vec<_>>(),
            &crate::octrees::Layers {
                surfaces: &anchored_by,
                worth: &worth,
                outlines: &outlines,
                tops: &lifted,
                floor: min[2].into(),
            },
            &(0..layers.len())
                .map(|index| heights.height_of(index))
                .collect::<Vec<_>>(),
            &|point| place(Some(point)),
        );
        // What laying a layer's fill needs. A sparse pattern is laid
        // through the middle of the object it fills, as in the reference.
        // What is laid full under resin wells.
        let closed_by: Vec<Option<std::sync::Arc<edge_infill::Closed>>> = (0..layers.len())
            .map_while(|index| wells.on(index))
            .map(|wells| {
                (!wells.floors.is_empty() || !wells.solid.is_empty()).then(|| {
                    std::sync::Arc::new(edge_infill::Closed {
                        floors: wells.floors.clone(),
                        solid: wells.solid.clone(),
                    })
                })
            })
            .collect();
        let params_of = |filament: usize,
                         index: usize,
                         height: f64,
                         on_bed: bool|
         -> Result<edge_infill::FillParams, Failure> {
            let mut params = (stages[filament].infill)
                .params(height, on_bed || (index == 0 && raft.is_none()))?;
            // Sparse lines are laid apart as on a layer of the
            // object's own height, on the first layer too, whatever its
            // lines' width (Fill.cpp `group_fills`).
            if index == 0 || (height - layer_height).abs() > 1e-9 {
                stages[filament]
                    .infill
                    .space_sparse(&mut params, layer_height)?;
            }
            fill_turns[filament].turn(&mut params, index);
            params.origin = middle;
            if index > 0 && params.air.asks_below() {
                params.air.below = Some(std::sync::Arc::new(outlines[index - 1].to_vec()));
            }
            params.closed = (closed_by.get(index)).and_then(|closed| closed.clone());
            params.z = lift + heights.top_of(index);
            // The trees stand on the object's foot, on a raft as on
            // the bed.
            if let (Some(trees), Some(spacing)) =
                (&octrees, stages[filament].infill.octree_spacing())
            {
                params.octree = Some(edge_infill::OctreeLayer {
                    trees: std::sync::Arc::clone(trees),
                    spacing,
                    layer: index,
                    z: heights.top_of(index),
                });
            }
            if let (Some(fields), Some(how)) = (&graded, stages[filament].infill.graded) {
                params.graded = Some(edge_infill::GradedLayer {
                    fields: std::sync::Arc::clone(fields),
                    how,
                    middle: params.z - 0.5 * heights.height_of(index),
                });
            }
            // Branches are of the object's own layers, on a raft too.
            if let (Some(trees), Some(how)) = (&lightning, hows[filament]) {
                params.lightning = Some(edge_infill::LightningLayer {
                    trees: std::sync::Arc::clone(trees),
                    how,
                    layer: index,
                });
            }
            Ok(params)
        };
        // Where fill is laid about each body of an object by itself.
        let connected = if stages.iter().any(|stage| stage.infill.goes_by_body()) {
            let object_of = |point: Point2| {
                let frame = frame_of(&middles, &[], Some(point))?;
                (middles.iter()).position(|&(low, high, middle)| {
                    middle == frame.origin && frame.bounds == Some((low, high))
                })
            };
            let pieces = |object: Option<usize>| match object {
                Some(object) => objects
                    .get(object)
                    .is_some_and(edge_mesh::split::is_splittable),
                None => bare.as_ref().is_some_and(edge_mesh::split::is_splittable),
            };
            Some(crate::connected::Bodies::of(
                &outlines, &object_of, &pieces,
            )?)
        } else {
            None
        };
        let frame_on = |index: usize| {
            let (place, connected) = (&place, &connected);
            move |surface: &edge_infill::Surface| edge_infill::Frame {
                body: (connected.as_ref()).and_then(|bodies| bodies.body(index, &surface.area)),
                ..place(surface.area.contour.points.first().copied())
            }
        };
        // Solid over sparse fill is laid as a bridge across it, run out to
        // the sparse lines beneath that carry it: those lines are laid for
        // this as they will be laid, from each layer's sparse surfaces as
        // they stand. Which is worth bridging is
        // `dont_filter_internal_bridges`' to say; and the sparse fill under
        // a bridge's edge, where that edge runs along the walls, is made
        // solid to carry it.
        // Where the sparse fill is made denser below top shells
        // (`under_top_infill_layers`): the lines a bridge is run out to are
        // those that are then laid.
        let reinforced = reinforced_layers(
            &anchored_by,
            &stages.iter().map(|stage| &stage.infill).collect::<Vec<_>>(),
            &middles,
            &outlines,
            &|slot, index| {
                Ok(if index == 0 {
                    params_of(slot, 0, heights.height_of(0), false)?.sparse_spacing
                } else {
                    (stages[slot].infill)
                        .sparse_flow(heights.height_of(index))?
                        .spacing
                })
            },
        )?;
        // The ground of the solid band behind light walls, on a plate whose
        // changes purge into the sparse fill (`crate::light_walls`).
        let light_depths: Vec<f64> = {
            let tower = crate::layering::has_tower(plate_settings)?;
            let protects = sequence.is_none()
                && match tower {
                    true => {
                        crate::light_walls::flushes(plate_settings, plate, on_plate.used.len())?
                    }
                    // Without one a tool changer may prime in the fill.
                    false => PrimeState::of(plate_settings, &own, &on_plate.used, false)?
                        .is_some_and(|state| state.active()),
                };
            let colours = crate::light_walls::Colours::of(plate_settings, &mixed);
            (keys.iter().zip(&stages))
                .map(|(key, stage)| {
                    let set =
                        (regions.own(*key)).map_or(plate_settings, |region| &*region.settings);
                    if !protects {
                        return Ok(0.0);
                    }
                    crate::light_walls::depth(
                        set,
                        &regions.laid(*key),
                        stage.walls.wall_loops,
                        stage.infill.sparse_infill_density_percent,
                        &colours,
                    )
                })
                .collect::<Result<_, _>>()?
        };
        let band_on_bed = |index: usize| index == 0 && raft.is_none();
        let light_grounds =
            crate::light_walls::grounds(&light_depths, &walls_by, &|slot, index| {
                let height = heights.height_of(index);
                let params = (stages[slot].infill).params(height, band_on_bed(index))?;
                Ok(params.sparse.scaled_width())
            })?;
        // Takes a region's band out of sparse fill of it laid `height` high.
        let cut_band = |slot: usize,
                        index: usize,
                        (height, on_bed): (f64, bool),
                        surfaces: &mut Vec<edge_infill::Surface>|
         -> Result<Vec<ExPolygon>, Failure> {
            let Some(ground) = light_grounds.get(slot).map(|layers| &layers[index]) else {
                return Ok(Vec::new());
            };
            if ground.is_empty() {
                return Ok(Vec::new());
            }
            let sparse = stages[slot].infill.params(height, on_bed)?.sparse;
            let wall = (stages[slot].infill).band_flow(heights.height_of(index), on_bed)?;
            let reach = 0.5 * (wall.spacing + sparse.spacing);
            let overlap = reach * stages[slot].walls.infill_wall_overlap_percent / 100.0;
            let (width, overlap) = (sparse.scaled_width(), edge_geom::scaled(overlap));
            Ok(edge_infill::band::split(surfaces, ground, width, overlap)?)
        };
        // Its lines, in the walls' width and as high as the fill it is cut
        // from.
        let band_lines = |slot: usize,
                          index: usize,
                          (height, on_bed): (f64, bool),
                          band: &[ExPolygon]|
         -> Result<Vec<ExtrusionPath>, Failure> {
            if band.is_empty() {
                return Ok(Vec::new());
            }
            let own = &stages[slot].infill;
            Ok(edge_infill::band::lines(
                band,
                &walls_by[slot][index].infill_no_overlap,
                &own.band_flow(height, on_bed)?,
                &own.band_loops(),
                &|point| place(Some(point)).origin,
            )?)
        };
        let sparse_lines = |index: usize| -> Result<Vec<Vec<Point2>>, Failure> {
            let mut lines = Vec::new();
            let height = heights.height_of(index);
            let kind = edge_infill::SurfaceKind::Sparse;
            // A bridge ends on the band behind light walls as well as on the
            // fill it is cut from.
            let mut sparse_by: Vec<Vec<edge_infill::Surface>> = (anchored_by.iter())
                .map(|layers| {
                    (layers[index].iter())
                        .filter(|surface| surface.kind == kind)
                        .cloned()
                        .collect()
                })
                .collect();
            let laid = (height, band_on_bed(index));
            for (slot, sparse) in sparse_by.iter_mut().enumerate() {
                let band = cut_band(slot, index, laid, sparse)?;
                let own = band_lines(slot, index, laid, &band)?;
                lines.extend(own.into_iter().map(|path| path.points));
            }
            let sparse_of = |slot: usize| sparse_by[slot].clone();
            let settings_of = |slot: usize| {
                (regions.own(keys[slot])).map_or(plate_settings, |region| &*region.settings)
            };
            // Regions whose sparse fill is laid alike have it as one, as it
            // is printed (`generate_sparse_infill_polylines_for_anchoring`
            // goes by `group_fills` too).
            let mut left: Vec<usize> = (0..anchored_by.len()).collect();
            while let Some(filament) = left.first().copied() {
                let own_params = params_of(filament, index, height, false)?;
                let mut alike = vec![filament];
                if regions.any() && !slabs.takes_part(filament) {
                    let (own, set) = (keys[filament], settings_of(filament));
                    for other in left.iter().copied().skip(1) {
                        let theirs = keys[other];
                        if !slabs.takes_part(other)
                            && regions.turn_alike(theirs, own)
                            && regions.laid(theirs).fill_of(kind) == regions.laid(own).fill_of(kind)
                            && crate::regions::fill_written_alike(settings_of(other), set, kind)
                            && params_of(other, index, height, false)?.alike(&own_params, kind)
                        {
                            alike.push(other);
                        }
                    }
                }
                left.retain(|slot| !alike.contains(slot));
                let sparse: Vec<Vec<edge_infill::Surface>> = (alike.into_iter().map(sparse_of))
                    .filter(|own| !own.is_empty())
                    .collect();
                let sparse = match sparse.as_slice() {
                    [] => continue,
                    [one] => one.clone(),
                    several => {
                        crate::regions::merge_surfaces(
                            several.iter().map(Vec::as_slice),
                            std::iter::empty(),
                        )?
                        .0
                    }
                };
                let params = own_params.bearing();
                lines.extend(
                    edge_infill::fill_layer(
                        &sparse,
                        &[],
                        &reinforced[index],
                        number(index),
                        &params,
                        &frame_on(index),
                        &[],
                    )?
                    .into_iter()
                    .map(|path| path.points),
                );
            }
            Ok(lines)
        };
        let bridged_by = edge_infill::bridge_over_infill_by(
            &anchored_by,
            &beneath,
            &tops,
            &over_infill,
            &bridge_turn,
            &worth,
            &sparse_lines,
        )?;
        // A second layer of bridge over those, where the profile asks
        // (`enable_extra_bridge_layer`); over a bridge over air it is made
        // when surfaces are told apart.
        let mut bridged_by = if infill.extra_bridge_layer.internal() {
            edge_infill::second_internal_bridges(&bridged_by, &infill.params(layer_height, false)?)?
        } else {
            bridged_by
        };
        // Sparse fill, or the solid fill of a part solid throughout, laid
        // once every few layers, thick, where the profile asks
        // (`infill_combination`), after bridges over infill are laid
        // as the reference combines it after `bridge_over_infill`.
        let layer_heights: Vec<f64> = (0..layers.len()).map(|i| heights.height_of(i)).collect();
        // The fill of slabs, taken out of the layers in them.
        let thick_by: Vec<Vec<Vec<crate::slabs::Fill>>> = (bridged_by.iter_mut().enumerate())
            .map(|(slot, surfaces)| slabs.fold_fill(slot, surfaces))
            .collect::<Result<_, _>>()?;
        let mut combined_by: Vec<Vec<Option<edge_infill::Combined>>> =
            Vec::with_capacity(bridged_by.len());
        for (slot, surfaces) in bridged_by.iter_mut().enumerate() {
            let own = &stages[slot].infill;
            // Slabs have their sparse fill thick already (`combine_infill`).
            combined_by.push(match own.combination.filter(|_| !slabs.takes_part(slot)) {
                Some(most) => {
                    let plan = edge_infill::combination_plan(&layer_heights, most, raft.is_none());
                    // Solid fill is not made denser under a top.
                    let (kind, denser) = match own.combines_solid {
                        Some(_) => (edge_infill::SurfaceKind::InternalSolid, &[][..]),
                        None => (edge_infill::SurfaceKind::Sparse, reinforced.as_slice()),
                    };
                    edge_infill::combine_infill(
                        surfaces,
                        kind,
                        &layer_heights,
                        &plan,
                        Some(edge_infill::Endings {
                            lasts: &ends.below_the_plates(),
                            ends: &|point, layer| ends.at(point, layer),
                            most,
                            on_bed: raft.is_none(),
                        }),
                        denser,
                        match own.combines_solid {
                            Some(_) => &[],
                            None => light_grounds.get(slot).map_or(&[], Vec::as_slice),
                        },
                        own.combination_clearance(layer_height)?,
                    )?
                }
                None => vec![None; surfaces.len()],
            });
        }
        // The bands behind light walls, out of what is laid on its own layer.
        let bands_by: Vec<Vec<Vec<ExPolygon>>> = if light_grounds.is_empty() {
            Vec::new()
        } else {
            (bridged_by.par_iter_mut().enumerate())
                .map(|(slot, layers)| {
                    (layers.par_iter_mut().enumerate())
                        .map(|(index, surfaces)| {
                            let laid = (heights.height_of(index), band_on_bed(index));
                            cut_band(slot, index, laid, surfaces)
                        })
                        .collect::<Result<_, _>>()
                })
                .collect::<Result<_, _>>()?
        };
        classify_time += classifying.elapsed();
        // Every filament's layers side by side, as the walls are.
        //
        // Regions in one filament whose fill is laid alike on a layer are
        // filled as one, as the reference fills together the surfaces of a
        // layer of an object that share their fill's parameters (Fill.cpp
        // `group_fills`): where surfaces of theirs meet, the first of those
        // lays the lines over them all, each kind of surface united across
        // them; what meets no other region's, its own; and in place of either
        // the region that has their walls, where its fill is alike. Laid by
        // the first of all, an object's fill would come before its walls.
        //
        // `more` is what the layer's sparse fill is laid with in place of its
        // own lines and density (`crate::short_layers`).
        let count = layers.len();
        let lay_at = |at: usize,
                      more: Option<crate::short_layers::Choice>|
         -> Result<Vec<ExtrusionPath>, String> {
            let (filament, index) = (at / count, at % count);
            let own_height = heights.height_of(index);
            let own_params = |slot: usize| -> Result<edge_infill::FillParams, String> {
                let mut params =
                    params_of(slot, index, own_height, false).map_err(|e| e.to_string())?;
                if let Some(more) = more {
                    more.put_in(&mut params, &stages[slot].infill);
                }
                Ok(params)
            };
            let params = own_params(filament)?;
            // What this region lays of the surfaces of those it is laid
            // alike with, each kind united, and what is inside all of
            // their walls; none where another lays them.
            type Shared = (Vec<edge_infill::Surface>, Vec<ExPolygon>);
            let shared = |alike: &[usize],
                          theirs: &[Cow<'_, [edge_infill::Surface]>]|
             -> Result<Option<Shared>, String> {
                let at = alike.iter().position(|slot| *slot == filament);
                let mine = crate::regions::fills_that_meet(
                    &theirs.iter().map(|own| &**own).collect::<Vec<_>>(),
                    // The region its walls are laid with, where that lays
                    // fill alike.
                    &(alike.iter().enumerate())
                        .map(|(at, slot)| {
                            let first = groups[*slot];
                            let with = *walls_with.get(&(first, index)).unwrap_or(&first);
                            let walls = alike.iter().position(|own| *own == with);
                            walls.unwrap_or(at)
                        })
                        .collect::<Vec<_>>(),
                    at.unwrap_or(0),
                )
                .map_err(|e| e.to_string())?;
                if mine.iter().all(Vec::is_empty) {
                    return Ok(None);
                }
                crate::regions::merge_surfaces(
                    mine.iter().map(Vec::as_slice),
                    (alike.iter().zip(&mine))
                        .filter(|(_, surfaces)| !surfaces.is_empty())
                        .map(|(slot, _)| walls_by[*slot][index].infill_no_overlap.as_slice()),
                )
                .map(Some)
                .map_err(|e| e.to_string())
            };
            // The sparse fill this layer lays for the layers under it
            // too: laid as the layer's own is, turned by the group's
            // count of layers (FillBase.cpp `_infill_direction`,
            // `layer_id / thickness_layers`), each line as high as the
            // layers together.
            // Regions laid alike lay it as one too, those that lay it for
            // as many layers.
            let combined = |alike: &dyn Fn(edge_infill::SurfaceKind) -> Vec<usize>|
                 -> Result<Vec<ExtrusionPath>, String> {
                    if slabs.takes_part(filament) {
                        // As high as the slab's layers together, bridges
                        // too, and turned by the count of slabs (FillBase.cpp
                        // `_infill_direction`). Not as the reference: it
                        // gives a bridge that is not thick (`thick_bridges`)
                        // the flow of one layer (LayerRegion.cpp
                        // `bridging_flow` reads the layer's height, where
                        // `flow` is given the slab's), with the nozzle at the
                        // slab's top. A 0.8 mm nozzle's bridge under a slab
                        // from 6.2 to 6.6 mm, lines 0.82 mm wide: there
                        // 0.152 mm3 per mm at 0.777 mm apart, 0.196 mm of the
                        // 0.4 mm open; here 0.288 at 0.734, 0.392 mm, as its
                        // own walls round that bridge, and as it lays the
                        // same bridge itself with 0.4 mm layers.
                        let mut paths = Vec::new();
                        for fill in &thick_by[filament][index] {
                            // A locked zigzag in place of the solid ones
                            // is one with the sparse fill beside it.
                            let all = (stages[filament].infill.locked.as_ref())
                                .is_some_and(|locked| locked.all);
                            let laid = (fill.height, fill.on_bed);
                            let mut surfaces = fill.surfaces.clone();
                            let band = cut_band(filament, index, laid, &mut surfaces)
                                .map_err(|e| e.to_string())?;
                            let (sparse, solid): (Vec<_>, Vec<_>) = (surfaces.into_iter())
                                .partition(|surface| {
                                    all || surface.kind == edge_infill::SurfaceKind::Sparse
                                });
                            let lay = |surfaces: &[edge_infill::Surface], height: f64| {
                                let params = params_of(filament, index, height, fill.on_bed)
                                    .map_err(|e| e.to_string())?;
                                edge_infill::fill_layer(
                                    surfaces,
                                    &[],
                                    &[],
                                    number(index) / fill.layers,
                                    &params,
                                    &frame_on(index),
                                    &walls_by[filament][index].infill_no_overlap,
                                )
                                .map_err(|e| e.to_string())
                            };
                            edge_infill::append_parts(&mut paths, lay(&solid, fill.height)?);
                            // Sparse lines stand where they would at the
                            // object's layer height, and are as high as the
                            // slab.
                            let mut own = lay(&sparse, layer_height)?;
                            for path in &mut own {
                                if path.role == edge_extrusion::Role::SparseInfill {
                                    path.flow = (stages[filament].infill)
                                        .sparse_flow_as(path.flow, fill.height)
                                        .map_err(|e| e.to_string())?;
                                }
                            }
                            edge_infill::append_parts(&mut paths, own);
                            let band = band_lines(filament, index, laid, &band)
                                .map_err(|e| e.to_string())?;
                            edge_infill::append_parts(&mut paths, band);
                        }
                        return Ok(paths);
                    }
                    let Some(combined) = &combined_by[filament][index] else {
                        return Ok(Vec::new());
                    };
                    let of_kind = |kind| -> Result<Shared, String> {
                        let of = |slot: usize| -> Vec<edge_infill::Surface> {
                            (combined_by[slot][index].iter())
                                .flat_map(|own| &own.areas)
                                .map(|area| edge_infill::Surface {
                                    kind,
                                    area: area.clone(),
                                    angle: None,
                                })
                                .collect()
                        };
                        let solid = stages[filament].infill.combines_solid.is_some();
                        let mut alike = alike(kind);
                        alike.retain(|slot| {
                            (combined_by[*slot][index].as_ref()).is_some_and(|own| {
                                own.layers == combined.layers
                                    && own.thickness == combined.thickness
                                    && stages[*slot].infill.combines_solid.is_some() == solid
                            })
                        });
                        if alike.len() < 2 {
                            let walls = &walls_by[filament][index];
                            return Ok((of(filament), walls.infill_no_overlap.clone()));
                        }
                        let theirs: Vec<Cow<'_, [edge_infill::Surface]>> =
                            alike.iter().map(|slot| Cow::Owned(of(*slot))).collect();
                        Ok(shared(&alike, &theirs)?.unwrap_or_default())
                    };
                    if stages[filament].infill.combines_solid.is_some() {
                        // Solid lines lie as far apart as their height
                        // has it.
                        let params = params_of(filament, index, combined.thickness, false)
                            .map_err(|e| e.to_string())?;
                        let (surfaces, no_overlap) =
                            of_kind(edge_infill::SurfaceKind::InternalSolid)?;
                        return edge_infill::fill_layer(
                            &surfaces,
                            &[],
                            &[],
                            number(index) / combined.layers,
                            &params,
                            &frame_on(index),
                            &no_overlap,
                        )
                        .map_err(|e| e.to_string());
                    }
                    let (surfaces, _) = of_kind(edge_infill::SurfaceKind::Sparse)?;
                    let mut paths = edge_infill::fill_within(
                        &surfaces,
                        number(index) / combined.layers,
                        &params,
                        &frame_on(index),
                        &[],
                    )
                    .map_err(|e| e.to_string())?;
                    for path in &mut paths {
                        if path.role == edge_extrusion::Role::SparseInfill {
                            // Loops are laid as wide as they lie apart when
                            // full (Fill.cpp `use_arachne`), whatever their
                            // height, so that the fill is as dense as set.
                            let thick = (stages[filament].infill)
                                .sparse_flow_as(path.flow, combined.thickness)
                                .map_err(|e| e.to_string())?;
                            path.flow = match stages[filament].infill.pattern {
                                edge_infill::Pattern::Concentric => thick
                                    .with_spacing(path.flow.spacing)
                                    .map_err(|e| e.to_string())?,
                                _ => thick,
                            };
                        }
                    }
                    Ok(paths)
                };
            // The regions that lay each kind of surface alike, kinds laid
            // with the same regions together: by the kind, as a modifier
            // that sets the sparse fill alone leaves the solid fill over
            // it in one piece. Those with the same picture on their solid
            // fill, whose walls are laid as one, have that filled as one
            // whatever each is painted in.
            type Kinds = Vec<edge_infill::SurfaceKind>;
            let mut together: Vec<(Vec<usize>, Kinds)> = Vec::new();
            if regions.any() {
                let settings_of = |slot: usize| {
                    regions
                        .own(keys[slot])
                        .map_or(plate_settings, |region| &*region.settings)
                };
                // Asked of the whole layer, so that all agree on who is
                // laid with whom.
                let mut kinds: Kinds = Vec::new();
                for surface in bridged_by.iter().flat_map(|layers| &layers[index]) {
                    if !kinds.contains(&surface.kind) {
                        kinds.push(surface.kind);
                    }
                }
                let landed = kinds.contains(&edge_infill::SurfaceKind::OverSupport);
                // And what is laid for several layers.
                for (slot, own) in combined_by.iter().enumerate() {
                    let kind = match stages[slot].infill.combines_solid {
                        Some(_) => edge_infill::SurfaceKind::InternalSolid,
                        None => edge_infill::SurfaceKind::Sparse,
                    };
                    if own[index].is_some() && !kinds.contains(&kind) {
                        kinds.push(kind);
                    }
                }
                let mut alike_in: Vec<Vec<usize>> = vec![vec![filament]; kinds.len()];
                for other in 0..bridged_by.len() {
                    if other == filament || slabs.takes_part(other) || slabs.takes_part(filament) {
                        continue;
                    }
                    let (own, theirs) = (keys[filament], keys[other]);
                    let pictured = groups[other] == groups[filament]
                        && (stages[filament].infill.locked.as_ref())
                            .is_none_or(|locked| !locked.all)
                        && regions.one_picture_on_solid(theirs, own);
                    let turned = regions.turn_alike(theirs, own);
                    if !pictured && !turned {
                        continue;
                    }
                    let set = (settings_of(other), settings_of(filament));
                    let other_params = own_params(other)?;
                    for (kind, alike) in kinds.iter().zip(&mut alike_in) {
                        let sparse = *kind == edge_infill::SurfaceKind::Sparse;
                        let named = turned
                            && regions.laid(theirs).fill_of(*kind)
                                == regions.laid(own).fill_of(*kind)
                            || pictured && !sparse;
                        if named
                            && other_params.alike(&params, *kind)
                            && crate::regions::fill_written_alike(set.0, set.1, *kind)
                            && (!landed || crate::regions::landed_alike(set.0, set.1))
                        {
                            alike.push(other);
                        }
                    }
                }
                for (kind, mut alike) in kinds.into_iter().zip(alike_in) {
                    alike.sort_unstable();
                    match (together.iter_mut()).find(|(with, _)| *with == alike) {
                        Some((_, kinds)) => kinds.push(kind),
                        None => together.push((alike, vec![kind])),
                    }
                }
            }
            // The top surfaces of the layer above, in every filament,
            // where the solid fill under them is laid apart
            // (`undertop_surface_pattern`).
            let upper_tops: Vec<ExPolygon> = if params.under_top.is_some() {
                bridged_by
                    .iter()
                    .filter_map(|layers| layers.get(index + 1))
                    .flatten()
                    .filter(|surface| surface.kind == edge_infill::SurfaceKind::Top)
                    .map(|surface| surface.area.clone())
                    .collect()
            } else {
                Vec::new()
            };
            let lay = |alike: &[usize], with: &dyn Fn(edge_infill::SurfaceKind) -> bool| {
                let own = |slot: usize| -> Cow<'_, [edge_infill::Surface]> {
                    let all = &bridged_by[slot][index];
                    if all.iter().all(|surface| with(surface.kind)) {
                        return Cow::Borrowed(all);
                    }
                    (all.iter().filter(|surface| with(surface.kind)))
                        .cloned()
                        .collect()
                };
                let fill = |surfaces: &[edge_infill::Surface], no_overlap: &[ExPolygon]| {
                    edge_infill::fill_layer(
                        surfaces,
                        &upper_tops,
                        &reinforced[index],
                        number(index),
                        &params,
                        &frame_on(index),
                        no_overlap,
                    )
                    .map_err(|e| e.to_string())
                };
                if alike.len() == 1 {
                    // What is inside this filament's walls on the layer,
                    // for the fill's own gap fill.
                    return fill(&own(filament), &walls_by[filament][index].infill_no_overlap);
                }
                let theirs: Vec<Cow<'_, [edge_infill::Surface]>> =
                    alike.iter().map(|slot| own(*slot)).collect();
                let Some((merged, no_overlap)) = shared(alike, &theirs)? else {
                    return Ok(Vec::new());
                };
                fill(&merged, &no_overlap)
            };
            let mut paths = if together.len() < 2 {
                let alone = vec![filament];
                lay(together.first().map_or(&alone, |(alike, _)| alike), &|_| {
                    true
                })?
            } else {
                let mut paths = Vec::new();
                // Sparse fill last, where it is laid by itself.
                let sparse = [edge_infill::SurfaceKind::Sparse];
                together.sort_by_key(|(_, kinds)| *kinds == sparse);
                for (alike, kinds) in &together {
                    let own = lay(alike, &|kind| kinds.contains(&kind))?;
                    edge_infill::append_parts(&mut paths, own);
                }
                paths
            };
            let alike = |kind: edge_infill::SurfaceKind| {
                (together.iter())
                    .find(|(_, kinds)| kinds.contains(&kind))
                    .map_or_else(|| vec![filament], |(alike, _)| alike.clone())
            };
            edge_infill::append_parts(&mut paths, combined(&alike)?);
            if let Some(band) = bands_by.get(filament).map(|layers| &layers[index]) {
                let laid = (own_height, band_on_bed(index));
                let band = band_lines(filament, index, laid, band).map_err(|e| e.to_string())?;
                edge_infill::append_parts(&mut paths, band);
            }
            Ok(paths)
        };
        let mut filled: Vec<Vec<ExtrusionPath>> = (0..bridged_by.len() * count)
            .into_par_iter()
            .map(|at| lay_at(at, None))
            .collect::<Result<_, String>>()?;
        // Short layers get more sparse fill where the profile asks.
        let mut given: Vec<Option<edge_gcode::GivenFill>> = Vec::new();
        {
            let settings_of = |slot: usize| {
                (regions.own(keys[slot])).map_or(plate_settings, |region| &*region.settings)
            };
            let own: Vec<_> = (0..keys.len())
                .map(|slot| (settings_of(slot), &stages[slot].infill))
                .collect();
            let mut printing: Vec<usize> = (used.iter().copied())
                .chain(support_filament.iter().flatten().copied())
                .filter(|filament| *filament > 0)
                .collect();
            printing.sort_unstable();
            printing.dedup();
            let (objects_there, copies) = alike_on_plate.get();
            match crate::short_layers::asked(plate_settings, &own, &printing, objects_there)? {
                crate::short_layers::Asked::Nothing => {}
                crate::short_layers::Asked::Not(why) => quality_notes.push(why),
                crate::short_layers::Asked::More { mut room, from } => {
                    let tower = TowerSettings::from_settings(plate_settings, plate)?;
                    let prints = (0..keys.len())
                        .map(|slot| PrintSettings::for_filament(settings_of(slot), used[slot] - 1))
                        .collect::<Result<Vec<_>, _>>()?;
                    if let Some(loops) = tower.time_loops.filter(|_| tower.enabled) {
                        let filaments: Vec<usize> =
                            printing.iter().map(|filament| filament - 1).collect();
                        let ground = edge_tower::Ground {
                            bed: print.bed.unwrap_or_default(),
                            nozzles: crate::nozzle_process::rack_sizes(plate_settings, &filaments)?,
                            filaments,
                            layer_height,
                            first_layer_height,
                            height: f64::from(max[2] - min[2]),
                            purge_factor: 1.0,
                        };
                        if let Some(size) =
                            edge_tower::estimated_size(plate_settings, &tower, &ground)?
                        {
                            let speed = prints.first().map_or(0.0, |own| own.outer_wall_speed);
                            room.reserve = crate::short_layers::tower_visit(
                                [size.width, size.depth],
                                loops,
                                speed,
                            );
                        }
                    }
                    let guesses: Vec<_> = (0..keys.len())
                        .map(|slot| {
                            let filament = used[slot] - 1;
                            let print = &prints[slot];
                            crate::short_layers::Guess::new(settings_of(slot), print, filament)
                        })
                        .collect();
                    let beneath: Vec<Option<edge_gcode::Beneath>> = (0..count)
                        .map(|index| {
                            Some(edge_gcode::Beneath::new(outlines[index.checked_sub(1)?]))
                        })
                        .collect();
                    // Region by region, the walls and then the fill; as often
                    // as the object stands there.
                    let time = |filled: &[Vec<ExtrusionPath>], index: usize| {
                        let mut clock = crate::short_layers::Clock::default();
                        for (slot, guess) in guesses.iter().enumerate() {
                            guess.walls(
                                &mut clock,
                                &walls_by[slot][index],
                                beneath[index].as_ref(),
                            );
                            guess.lines(&mut clock, &filled[slot * count + index]);
                        }
                        [clock.layer, clock.sparse].map(|time| time * copies as f64)
                    };
                    let taken: Vec<_> = (0..count)
                        .map(|index| {
                            let [layer, sparse] = time(&filled, index);
                            crate::short_layers::Taken {
                                controlled: number(index) + 1 >= from,
                                layer,
                                sparse,
                            }
                        })
                        .collect();
                    let chosen = room.choose(&taken, |again| {
                        let laid: Vec<(usize, Vec<ExtrusionPath>)> = (again.par_iter())
                            .flat_map_iter(|(index, choice)| {
                                (0..keys.len()).map(move |slot| (slot * count + index, *choice))
                            })
                            .map(|(at, choice)| Ok((at, lay_at(at, Some(choice))?)))
                            .collect::<Result<_, String>>()?;
                        for (at, lines) in laid {
                            filled[at] = lines;
                        }
                        let layer = |(index, _): &(usize, _)| time(&filled, *index)[0];
                        Ok::<_, String>(again.iter().map(layer).collect())
                    })?;
                    given = (chosen.into_iter())
                        .map(|chosen| {
                            let own = room.own();
                            let crate::short_layers::Chosen { choice, time } = chosen;
                            time.map(|time| edge_gcode::GivenFill {
                                lines: (choice.lines != own.lines).then_some(choice.lines),
                                density: (choice.density > own.density + 1e-6)
                                    .then_some(choice.density),
                                time,
                            })
                        })
                        .collect();
                }
            }
        }
        let mut filled = filled.into_iter();
        for (surfaces, perimeters) in bridged_by.into_iter().zip(&walls_by) {
            let mut fills: Vec<Vec<ExtrusionPath>> = filled.by_ref().take(count).collect();
            // The lines that fill gaps between walls go with the fill, and
            // before it: the reference lays them with the walls.
            for (layer, walls) in fills.iter_mut().zip(perimeters) {
                layer.splice(0..0, walls.gap_fill.iter().cloned());
                // So do walls over fill that hangs over air; the writer
                // takes those ahead of the loops.
                layer.splice(0..0, walls.over_air.iter().cloned());
            }
            surfaces_by.push(surfaces);
            fills_by.push(fills);
        }
        // Ironing: the surfaces `ironing_type` names are gone over again
        // once everything else in their island is down (Fill.cpp
        // `Layer::make_ironing`, which the reference runs after all the fill
        // is made). Each filament irons its own share of a layer, as the
        // reference irons a region with that region's solid fill filament,
        // "to not contaminate the print with another material leaking from
        // the nozzle".
        // A region irons by its own settings.
        // The filament of each ironing line, by slot and by layer.
        let mut ironed_in: Vec<Vec<Vec<usize>>> = vec![Vec::new(); keys.len()];
        if stages.iter().any(|own| own.ironing.enabled()) {
            // The ironing flow calibration's least and most flow.
            let ramp_flows = calibration
                .as_ref()
                .filter(|params| params.mode == crate::calib::CalibMode::IroningFlow)
                .map(|params| (params.start, params.end));
            for (filament, fills) in fills_by.iter_mut().enumerate() {
                let ironing = &stages[filament].ironing;
                if !ironing.enabled() {
                    continue;
                }
                // Ironing goes with the surface it irons, or has a filament
                // of its own: once for each (Fill.cpp `make_ironing`,
                // `filament_surfaces`), as that filament irons.
                let features = regions.laid(keys[filament]);
                let mut turns: Vec<(usize, Vec<edge_infill::IronedSurface>)> = Vec::new();
                for surface in ironing.surfaces() {
                    let laid_in = features.ironing(surface);
                    match turns.iter_mut().find(|(own, _)| *own == laid_in) {
                        Some((_, surfaces)) => surfaces.push(surface),
                        None => turns.push((laid_in, vec![surface])),
                    }
                }
                let slices: Vec<&[ExPolygon]> = (0..layers.len())
                    .map(|index| share(filament, index))
                    .collect();
                let faces = edge_infill::exposed(&slices, &outlines, &shells_of[filament])?;
                let surfaces = &surfaces_by[filament];
                ironed_in[filament] = vec![Vec::new(); layers.len()];
                for (laid_in, over) in turns {
                    let own = ironing.for_filament(laid_in, layer_height);
                    let ironed = (0..layers.len())
                        .into_par_iter()
                        .map(|index| {
                            let solid = fill_turns[filament].solid.as_ref();
                            let own = own.turned_with(solid.map(|solid| solid[index]));
                            let ends_here = |point: Point2| ends.at(point, index);
                            let object_of = |piece: &ExPolygon| {
                                crate::owners::of_island(&middles, piece, grown)
                            };
                            let landed = match &over_support_of[filament] {
                                Some(over) if index > 0 => {
                                    over.split(index, &faces[index].1)
                                        .map_err(|e| e.to_string())?
                                        .0
                                }
                                _ => Vec::new(),
                            };
                            let areas = edge_infill::ironing_areas(
                                &edge_infill::IronedLayer {
                                    slices: slices[index],
                                    faces: &faces[index],
                                    on_bed: index == 0,
                                    landed: &landed,
                                    surfaces: &surfaces[index],
                                    thick: (combined_by[filament][index].as_ref()).map(|own| {
                                        let solid = stages[filament].infill.combines_solid;
                                        let kind = match solid {
                                            Some(_) => edge_infill::SurfaceKind::InternalSolid,
                                            None => edge_infill::SurfaceKind::Sparse,
                                        };
                                        (kind, own.areas.as_slice())
                                    }),
                                    laid_above: (combined_by[filament].iter().enumerate())
                                        .skip(index + 1)
                                        .filter_map(|(top, own)| {
                                            (own.as_ref()).filter(|own| index + own.layers > top)
                                        })
                                        .flat_map(|own| &own.areas)
                                        .collect(),
                                    // As modelled: the reference keeps a layer
                                    // shrunk against elephant foot its outline
                                    // from before (PrintObjectSlice.cpp,
                                    // "Store the uncompensated value there"),
                                    // and ironing is kept back from that.
                                    outline: outlines[index],
                                    ends_here: &ends_here,
                                    object_of: (middles.len() > 1).then_some(&object_of),
                                    well_floors: (wells.on(index))
                                        .map_or(&[], |wells| &wells.floors),
                                },
                                &own,
                                &over,
                            )
                            .map_err(|e| e.to_string())?;
                            let origin_of = |area: &ExPolygon| {
                                frame_of(&middles, &turned_by, area.contour.points.first().copied())
                                    .map_or((middle, 0.0), |frame| {
                                        let with = stages[filament].infill.align_to_model;
                                        (frame.origin, if with { frame.turned } else { 0.0 })
                                    })
                            };
                            // Numbered on from the layer's surfaces.
                            let first_part = surfaces[index].len() as u32 + 1;
                            // The ironing flow calibration: the flow ramped
                            // from 5 mm inside the left of the object to 5 mm
                            // inside its right (Fill.cpp `make_ironing`), at its
                            // own layer height. The reference takes each
                            // object's own box; here the object of the layer's
                            // first area, the test's project holding one.
                            let ramp = ramp_flows.and_then(|(start, end)| {
                                let at = areas.first()?.contour.points.first().copied()?;
                                let (low, high, _) =
                                    *ends.objects.get(owner_of(&ends.objects, at))?;
                                Some(edge_infill::FlowRamp {
                                    start,
                                    end,
                                    x_start: low.x + scaled(5.0),
                                    x_end: high.x - scaled(5.0),
                                    layer_height,
                                })
                            });
                            match ramp {
                                Some(ramp) => edge_infill::iron_ramped(
                                    &areas,
                                    number(index),
                                    &own,
                                    &origin_of,
                                    first_part,
                                    &ramp,
                                ),
                                None => edge_infill::iron(
                                    &areas,
                                    number(index),
                                    &own,
                                    &origin_of,
                                    first_part,
                                ),
                            }
                            .map_err(|e| e.to_string())
                        })
                        .collect::<Result<Vec<Vec<ExtrusionPath>>, String>>()?;
                    for (index, lines) in ironed.into_iter().enumerate() {
                        ironed_in[filament]
                            .get_mut(index)
                            .expect("a layer")
                            .extend(std::iter::repeat_n(laid_in, lines.len()));
                        fills[index].extend(lines);
                    }
                }
            }
        }
        // What is not in the filament of its region's walls is taken out
        // into slots of its own (`crate::features`), and what is in a mixed
        // filament goes to the one whose turn each layer is (`crate::mixed`).
        let (tops, thick): (Vec<f64>, Vec<f64>) = (0..layers.len())
            .map(|index| (lift + heights.top_of(index), heights.height_of(index)))
            .unzip();
        let mut together = crate::mixed::Together::default();
        for (key, laying) in keys.iter().zip(layings.iter().flatten()) {
            let laid = regions.laid(*key);
            for number in laid.used().iter().filter(|own| mixed.row(**own).is_some()) {
                together.add((*number, regions.home(*key)), laying, &tops, &thick);
            }
        }
        let mut turns = crate::mixed::Turns::new(&mixed, &together, &tops, &thick);
        let cut = crate::mixed::Cut {
            planes: &planes,
            heights: &thick,
            parts: solid_parts(bodies),
        };
        size_notes.extend((mixed_used.iter()).filter_map(|number| turns.lopsided(*number)));
        for number in mixed_used
            .iter()
            .filter(|number| mixed.is_gradient(**number))
        {
            let homes: BTreeSet<Option<usize>> =
                keys.iter().map(|key| regions.home(*key)).collect();
            for home in homes {
                // As many layers as the object has anything on.
                let count = (keys.iter().zip(&shares))
                    .filter(|(key, _)| regions.home(**key) == home)
                    .filter_map(|(_, layers)| layers.iter().rposition(|share| !share.is_empty()))
                    .max()
                    .map_or(layers.len(), |last| last + 1);
                turns.over(*number, home, count, &cut.runs(home, |layer| layer < count));
            }
        }
        size_notes.extend(sublayers.notes.iter().cloned());
        let mut pictured = crate::features::Pictured {
            regions: Default::default(),
            groups: groups.clone(),
            tops: (0..layers.len())
                .map(|index| f64::from(min[2]) + heights.top_of(index))
                .collect(),
        };
        for (key, stage) in keys.iter().zip(&stages) {
            let on = regions.pictured(*key).and_then(|on| {
                let part = own.get(on.part.0)?.volumes.get(on.part.1)?;
                pictures.on(&regions.laid(*key), part)
            });
            let Some(mut on) = on else {
                continue;
            };
            on.spacing = (0..layers.len())
                .map(|index| {
                    let walls = stage.walls.params(heights.height_of(index), index == 0)?;
                    Ok(walls.outer.width as f32)
                })
                .collect::<Result<_, Failure>>()?;
            pictured.regions.insert(*key, on);
        }
        // Walls are cut from their seams on: those are planned here, on the
        // walls still whole, and every wall keeps the one it has.
        if (pictured.regions.values()).any(|on| on.has_walls() || on.has_stripes()) {
            let filaments = used.iter().copied().max().unwrap_or(1);
            let prints: Vec<PrintSettings> = (0..filaments)
                .map(|filament| {
                    let nozzle =
                        (nozzle_sizes.as_ref()).and_then(|sizes| sizes.get(filament).copied());
                    let mut own = print.clone();
                    own.nozzle_diameter = nozzle.unwrap_or(own.nozzle_diameter);
                    own.plate.by_object = Vec::new();
                    own
                })
                .collect();
            let there: Vec<(usize, usize)> = (0..layers.len())
                .flat_map(|index| (0..used.len()).map(move |slot| (index, slot)))
                .filter(|&(index, slot)| {
                    !walls_by[slot][index].loops.is_empty() || !fills_by[slot][index].is_empty()
                })
                .collect();
            let plan: Vec<edge_gcode::Layer<'_>> = (there.iter())
                .map(|&(index, slot)| edge_gcode::Layer {
                    filament: used[slot] - 1,
                    loops: &walls_by[slot][index].loops,
                    paths: &fills_by[slot][index],
                    below: match index {
                        0 => &[],
                        _ => &layers[index - 1].regions,
                    },
                    ..edge_gcode::Layer::empty(tops[index], thick[index])
                })
                .collect();
            let mut outlines: Vec<usize> = there.iter().map(|(index, _)| *index).collect();
            outlines.dedup();
            let outlines: Vec<&[ExPolygon]> = (outlines.into_iter())
                .map(|index| layers[index].regions.as_slice())
                .collect();
            let starts = seams.scene(&outlines, part_joints, None, |scene| {
                edge_gcode::wall_starts(&plan, scene, &prints)
            })?;
            drop(plan);
            for ((index, slot), starts) in there.into_iter().zip(starts) {
                for (wall, start) in walls_by[slot][index].loops.iter_mut().zip(starts) {
                    wall.starts = start;
                }
            }
        }
        // What a region in a mix has its walls and its sparse infill in, for
        // what is flushed into it.
        let mixes: BTreeMap<usize, Vec<(usize, usize)>> = (keys.iter().zip(&stages))
            .filter_map(|(key, stage)| {
                let own = regions.features(*key);
                let innermost = stage.walls.wall_loops.saturating_sub(1);
                let both = turns.both(own.wall, own.sparse, regions.home(*key), innermost)?;
                Some((*key, both))
            })
            .collect();
        let rises = crate::features::part_out(
            &mut crate::features::Slots {
                keys: &mut keys,
                used: &mut used,
                shares: &mut shares,
                stages: &mut stages,
                walls_by: &mut walls_by,
                surfaces_by: &mut surfaces_by,
                fills_by: &mut fills_by,
                ironed: &ironed_in,
            },
            regions,
            &layers,
            &turns,
            &sublayers,
            &thick,
            &pictured,
        );
        // Not in an object with resin wells, whose walls and floors stay in
        // their layer, nor is that contoured (PrintObject.cpp
        // `need_z_contouring`, LayerRegion.cpp `generate_perimeters`).
        let at_of = |body: &Body| -> usize {
            (body.object)
                .and_then(|object| places.iter().position(|place| *place == object))
                .unwrap_or(0)
        };
        // Every other wall half a layer up, by each region's own setting.
        crate::brick::raise(
            &(keys.iter())
                .map(|key| (regions.own(*key)).map_or(plate_settings, |own| &*own.settings))
                .collect::<Vec<_>>(),
            bodies,
            &planes,
            &|body: &Body| wells.has(at_of(body)),
            &mut walls_by,
        )?;
        // Z contouring: every layer's walls, top surfaces and ironing laid
        // at the height of the model's surface under them.
        let contours = match &zaa.zaa {
            // Each region's by its own settings: a part may be laid flat
            // beside one that is contoured.
            Some(_) => crate::contour::apply(
                &(keys.iter())
                    .map(|key| {
                        let theirs =
                            (regions.own(*key)).map_or(plate_settings, |own| &*own.settings);
                        edge_contour::ZaaSettings::read(theirs).map(|asked| asked.zaa)
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                bodies.iter().filter(|body| !wells.has(at_of(body))),
                &planes,
                &heights,
                min[2].into(),
                &mut walls_by,
                &mut fills_by,
            ),
            None => Vec::new(),
        };
        let contoured = zaa.zaa.is_some() && bodies.iter().any(|body| !wells.has(at_of(body)));
        // Curved tops: last of all, over what is then there, supports too
        // (Print.cpp `process` runs the step after them).
        let mut contours = contours;
        let mut curved_block = None;
        if settings.flag("curved_tops_enabled")? == Some(true) && !wells.has(0) {
            let theirs = |at: usize| -> &Settings {
                (keys.get(at).and_then(|key| regions.own(*key)))
                    .map_or(plate_settings, |own| &*own.settings)
            };
            let of = own
                .iter()
                .find(|of| places.first().is_none_or(|place| of.object == *place));
            let on = |key: &str| plate_settings.flag(key).map(|on| on == Some(true));
            let whole = |key: &str| plate_settings.integer(key).map(|v| v.unwrap_or(0));
            let smooth = plate_settings.text("timelapse_type") == Some("1");
            let guards = crate::tops::guards::Print {
                layers: layers.len(),
                not_alone: instance_labels.len().max(objects.len()) > 1 || places.len() > 1,
                by_object: plate_settings.text("print_sequence") == Some("by object"),
                z_contouring: !contours.is_empty(),
                spiral: vase,
                raft: raft.is_some(),
                variable_layer_height: own_layers.is_some()
                    && of.is_some_and(|of| {
                        of.layer_height_profile.is_some() || !of.ranges.is_empty()
                    }),
                several_filaments: on_plate.used.len() > 1,
                smooth_tower: smooth && on("enable_prime_tower")?,
                local_z: on("dithering_local_z_mode")?,
                sub_layers: !mixed_used.is_empty(),
                several_nozzle_sizes: two_nozzles,
                tall_skirt: whole("skirt_loops")? > 0
                    && (whole("skirt_height")? > 1
                        || (plate_settings.text("draft_shield"))
                            .is_some_and(|shield| shield != "disabled")),
            };
            let mut mesh = Mesh::default();
            for body in bodies {
                mesh.append(&body.solid, &edge_mesh::Transform::IDENTITY);
            }
            for vertex in &mut mesh.vertices {
                vertex[2] -= min[2];
            }
            // One region has all of each layer.
            let alone;
            let shares: &[Vec<Vec<ExPolygon>>] = if shares.is_empty() {
                alone = [outlines.iter().map(|outline| outline.to_vec()).collect()];
                &alone
            } else {
                &shares
            };
            let printed = crate::tops::apply::Printed {
                settings,
                accepted: &accepted,
                guards,
                name: &(places.first().and_then(|place| instance_labels.get(*place)))
                    .map_or_else(|| "The object".to_owned(), |label| label.name.clone()),
                mesh,
                carved: (bodies.iter())
                    .filter_map(|body| body.negative.as_ref()?.bounds())
                    .map(|(low, high)| (low, [high[0], high[1], high[2] - min[2]]))
                    .collect(),
                height: layer_height,
                lift,
                nozzle: (plate_settings.floats("nozzle_diameter")?)
                    .iter()
                    .flatten()
                    .flatten()
                    .fold(f64::INFINITY, |least, wide| least.min(*wide)),
                tops: (0..layers.len())
                    .map(|index| heights.top_of(index))
                    .collect(),
                outlines: outlines.to_vec(),
                regions: (stages.iter().enumerate())
                    .map(|(at, stage)| {
                        let fill = stage.infill.params(layer_height, false)?;
                        Ok(crate::tops::apply::Region {
                            wall: stage.walls.params(layer_height, false)?.outer,
                            top: fill.top,
                            solid: (0..layers.len())
                                .map(|index| {
                                    (stage.infill.params(heights.height_of(index), false))
                                        .map(|fill| fill.solid)
                                })
                                .collect::<Result<_, _>>()?,
                            shells: stage.infill.top_shell_layers,
                            thickness: stage.infill.top_shell_thickness,
                            ironed: (theirs(at).text("ironing_type"))
                                .is_some_and(|which| which != "no ironing"),
                        })
                    })
                    .collect::<Result<_, Failure>>()?,
                shares,
                surfaces: &surfaces_by,
                supports: &supports,
                islands: &support_islands,
            };
            let laid = crate::tops::apply::apply(
                &printed,
                &mut crate::tops::apply::Lines {
                    walls: &mut walls_by,
                    fills: &mut fills_by,
                    profiles: &mut contours,
                },
            )?;
            laying_remarks.extend(laid.notes);
            curved_block = laid.block;
        }
        let infill_time = started.elapsed() - supporting;

        let bodies_of = |at: usize| -> Vec<usize> {
            (0..bodies.len())
                .filter(|body| {
                    let body = &bodies[*body];
                    let of = (body.part.and_then(|(at, _)| own.get(at)))
                        .map(|of| of.object)
                        .or(body.object);
                    of.is_none_or(|of| Some(&of) == places.get(at))
                })
                .collect()
        };
        // Whose mesh it is that is open: looked for only if one is.
        let mut open_in = Vec::new();
        // A plate that lists no objects is one.
        let listed = places.len().max(1);
        for at in 0..if open { listed } else { 0 } {
            let slice = |mesh: &Mesh, cut: Option<&edge_mesh::SlicingMesh>| match cut {
                Some(cut) => edge_slice::slice_cut(cut, &planes),
                None => edge_slice::slice(mesh, &planes),
            };
            let mut cuts = Vec::new();
            let theirs = match places.is_empty() {
                true => (0..bodies.len()).collect(),
                false => bodies_of(at),
            };
            for body in theirs.into_iter().map(|body| borrowed[body]) {
                cuts.push(slice(body.solid, body.cut.map(|(cut, _)| cut)));
                cuts.extend(
                    body.negative
                        .map(|negative| slice(negative, body.cut.and_then(|(_, cut)| cut))),
                );
            }
            open_in.extend(crate::open_outlines::Found::of(at, false, &cuts, &heights));
            let modifiers: Vec<_> = (own.iter())
                .filter(|of| places.get(at).is_none_or(|place| of.object == *place))
                .flat_map(|of| &of.volumes)
                .filter(|volume| volume.kind == edge_3mf::PartKind::Modifier)
                .map(|volume| slice(&volume.mesh, volume.cut.as_ref()))
                .collect();
            open_in.extend(crate::open_outlines::Found::of(
                at, true, &modifiers, &heights,
            ));
        }

        let raised;
        let found = crate::empty_layers::Group {
            heights: match &raft {
                Some(raft) => {
                    raised = heights.over(raft.heights());
                    &raised
                }
                None => &heights,
            },
            count: layers.len(),
            under: raft.as_ref().map_or(0, edge_support::Raft::count),
            raft_gap: raft.as_ref().map_or(0.0, |raft| raft.gap.iter().sum()),
            walls_by: &walls_by,
            fills_by: &fills_by,
            slabs: &slabs,
            supports: &supports,
            holds_up: &holds_up,
            stages: &stages,
            layer_height,
            top_distance: support.top_z_distance,
            bottom_distance: support.bottom_z_distance,
        }
        .check(
            &middles,
            places,
            |at| {
                let theirs = bodies_of(at);
                let cut = edge_slice::slice_regions_by_object(
                    &theirs.iter().map(|at| borrowed[*at]).collect::<Vec<_>>(),
                    &theirs
                        .iter()
                        .map(|at| body_objects[*at])
                        .collect::<Vec<_>>(),
                    &planes,
                    making,
                    &theirs
                        .iter()
                        .filter_map(|at| largest_from.get(*at).copied())
                        .collect::<Vec<_>>(),
                    simplify,
                )?;
                Ok(cut.into_iter().map(|layer| layer.regions).collect())
            },
            |at| {
                let first = bodies_of(at).first().map(|body| body_keys[*body]);
                (keys.iter())
                    .position(|key| Some(regions.before_turns(*key)) == first)
                    .unwrap_or(0)
            },
        )?;

        // A curved block reaches down into the layers it emptied.
        let mut found = found;
        if curved_block.is_some() {
            let over = heights.top_of(layers.len() - 1) + lift;
            found
                .iter_mut()
                .for_each(|one| one.gaps.retain(|(_, top)| *top < over - 1e-4));
            found.retain(|one| one.first.is_some() || !one.gaps.is_empty());
        }
        let ground = slabs.ground(&outlines)?;
        let stage = ObjectStage {
            curved_blocks: curved_block.into_iter().collect(),
            contoured,
            found,
            open: open_in,
            planes,
            heights,
            first_layers: vec![first_layer],
            rafts: Vec::new(),
            own_layers: Vec::new(),
            brim_feet,
            layers,
            modelled,
            keys,
            used,
            shares,
            stages,
            plate_stages,
            walls_by,
            surfaces_by,
            fills_by,
            given,
            rises,
            mixes,
            shelter,
            contours,
            support_group: Vec::new(),
            support_filament,
            support_leans,
            support_woven,
            support_owner,
            cutting,
            matching,
            support_islands,
            hanging,
            supports,
            support,
            infill,
            object_filaments,
            quality_notes,
            size_notes,
            together,
            laying_remarks,
            beds,
            shared_anew,
            paint_notes,
            code_notes,
            warnings,
            times: [
                slice_time,
                cut_time,
                paint_time,
                perimeter_time,
                support_time,
                classify_time,
                infill_time,
            ],
            body_keys,
            below: None,
            landings,
            ground,
        };
        Ok(match &raft {
            Some(raft) => stage.over(raft),
            None => stage,
        })
    };
    let mut matching_notes;
    let crossed;
    let reach;
    let mut conflict_time;
    let empty_layers;
    let open_outlines;
    let ObjectStage {
        found: _,
        open: _,
        planes: _,
        heights,
        first_layers,
        rafts,
        own_layers,
        brim_feet,
        layers,
        modelled,
        mut keys,
        mut used,
        mut shares,
        mut stages,
        plate_stages,
        mut walls_by,
        mut surfaces_by,
        mut fills_by,
        given,
        rises,
        mixes,
        shelter,
        mut contours,
        curved_blocks,
        contoured,
        supports,
        support_islands,
        hanging,
        support_group,
        mut support_filament,
        mut support_leans,
        support_woven,
        support_owner,
        cutting: _,
        matching: _,
        support,
        infill,
        object_filaments,
        mut quality_notes,
        size_notes,
        together,
        laying_remarks,
        beds,
        shared_anew,
        paint_notes,
        mut code_notes,
        mut warnings,
        times:
            [
                slice_time,
                cut_time,
                paint_time,
                perimeter_time,
                support_time,
                classify_time,
                infill_time,
            ],
        body_keys,
        below,
        landings,
        mut ground,
    } = {
        // Copies of an object are sliced once. Not where objects have regions
        // each of its own, nor where something is worked out for the plate's
        // objects together.
        let together = |key: &str| -> Result<bool, ConfigError> {
            let set = own.iter().flat_map(|own| {
                (own.settings.iter())
                    .chain(own.volumes.iter().flat_map(|part| &part.settings))
                    .chain(own.ranges.iter().flat_map(|range| &range.settings))
            });
            Ok(settings.flag(key)? == Some(true) || set.into_iter().any(|(own, _)| own == key))
        };
        let sets = match layering.plain()
            && !regions.are_apart()
            && middles.len() == objects.len()
            && bodies.iter().all(|body| body.object.is_some())
            && (painted.iter().chain(&fuzzy_painted)).all(|painted| painted.object.is_some())
            && !together("make_overhang_printable")?
            && !together("support_filament_matching")?
        {
            true => {
                let middles: Vec<Point2> = middles.iter().map(|(_, _, middle)| *middle).collect();
                crate::copies::sets(&first_alike, &middles, &brim_ears, &own, &bodies)
            }
            false => Vec::new(),
        };
        let shared = sets.iter().any(|set| !set.copies.is_empty());
        let mut stages = if shared {
            let label = |place: usize| {
                (instance_labels.get(place)).map_or((place, String::new()), |label| {
                    (label.object, label.name.clone())
                })
            };
            let mut stages = Vec::with_capacity(sets.len());
            for set in &sets {
                let mine =
                    |object: Option<usize>| object.is_some_and(|at| set.places.contains(&at));
                let of = |painted: &[edge_3mf::Painted]| -> Vec<edge_3mf::Painted> {
                    (painted.iter().filter(|one| mine(one.object)).cloned()).collect()
                };
                let theirs: Vec<Body> =
                    (bodies.iter().filter(|body| mine(body.object)).cloned()).collect();
                let meshes: Vec<Mesh> = set.places.iter().map(|at| objects[*at].clone()).collect();
                alike_on_plate.set((sets.len(), 1 + set.copies.len()));
                let mut stage = object_stage(
                    &theirs,
                    &of(&painted),
                    &of(&fuzzy_painted),
                    &meshes,
                    &set.places,
                    None,
                    None,
                    layer_height,
                    &mut regions,
                    &mut own_set,
                )?
                .with_copies(&set.copies, &bodies, &label);
                if sets.len() > 1 {
                    stage.support_group = stage
                        .supports
                        .iter()
                        .map(|lines| vec![0; lines.len()])
                        .collect();
                }
                stages.push(stage);
            }
            stages
        } else if layering.plain() {
            vec![object_stage(
                &bodies,
                &painted,
                &fuzzy_painted,
                &objects,
                &(0..objects.len()).collect::<Vec<_>>(),
                None,
                None,
                layer_height,
                &mut regions,
                &mut own_set,
            )?]
        } else {
            crate::layering::slice_groups(
                &layering,
                &bodies,
                &own,
                [&painted, &fuzzy_painted],
                &objects,
                |group, bodies, [painted, fuzzy_painted], objects, places| {
                    let own = group.checked_sub(1).map(|at| &layering.groups[at]);
                    let (layers, height) = match own {
                        None => (None, layer_height),
                        Some(own) => (own.layers.as_deref(), own.layer_height),
                    };
                    object_stage(
                        bodies,
                        painted,
                        fuzzy_painted,
                        objects,
                        places,
                        own.map(|own| &*own.settings),
                        layers,
                        height,
                        &mut regions,
                        &mut own_set,
                    )
                },
            )?
        };
        let found: Vec<_> = stages
            .iter()
            .flat_map(|stage| &stage.found)
            .cloned()
            .collect();
        let name = |place: usize| -> String {
            (instance_labels.get(place))
                .map_or_else(|| "The object".into(), |label| label.name.clone())
        };
        // Each once for all copies of an object.
        let mut open: Vec<crate::OpenOutlines> = Vec::new();
        for one in stages.iter().flat_map(|stage| &stage.open) {
            let one = one.clone().named(name(one.place));
            if !open.contains(&one) {
                open.push(one);
            }
        }
        if let Some(mut refusal) = crate::empty_layers::refusal(&found, name) {
            // An open mesh is the likely reason.
            for one in &open {
                refusal = format!("{refusal}\n{one}");
            }
            return Err(refusal.into());
        }
        // That a trial's block has no room for a well says nothing of a model.
        let wells = (stages.iter().flat_map(|stage| &stage.warnings)).filter_map(|(_, warning)| {
            match warning {
                Warning::ResinWells { wells, .. } => Some(wells),
                _ => None,
            }
        });
        if let (Some(refusal), false) = (crate::resin_wells::check(wells), trial) {
            return Err(refusal.into());
        }
        open_outlines = open;
        let mut said: Vec<crate::EmptyLayers> = Vec::new();
        for one in found {
            let one = crate::EmptyLayers {
                object: name(one.place),
                gaps: one.gaps,
            };
            // Once for all copies of an object.
            if !said.contains(&one) {
                said.push(one);
            }
        }
        empty_layers = said;
        let checking = Instant::now();
        crossed = crate::conflicts::between(&stages, &bodies, &objects)?;
        conflict_time = checking.elapsed();
        matching_notes =
            crate::support_matching::apply(&mut stages, &regions, sequence.is_some(), names)?;
        // How far the size compensation has any object out of its bounds.
        reach = (stages.iter())
            .map(|stage| stage.cutting.contour.max(0))
            .max()
            .map_or(0.0, |grown| edge_geom::unscaled(grown) as f32);
        let several = stages.len() > 1;
        let stage = crate::layering::lay_together(stages);
        match shared && several {
            true => crate::copies::as_one(stage),
            false => stage,
        }
    };
    quality_notes.append(&mut matching_notes);
    // The objects' outlines as modelled, layer by layer.
    let outlines: Vec<&[ExPolygon]> = (0..layers.len())
        .map(|index| {
            modelled
                .get(index)
                .map_or(layers[index].regions.as_slice(), Vec::as_slice)
        })
        .collect();
    // A wall that runs along another object, or in it, hangs over neither:
    // what lies under a layer is one outline, however many objects it is.
    let mut below = below;
    let mut under_touching = Vec::new();
    if touch(&objects, reach) {
        let united = |layer: &[ExPolygon]| edge_clip::union_ex(layer);
        if let Some(below) = &mut below {
            for layer in below {
                *layer = united(layer)?;
            }
        } else {
            under_touching = std::iter::once(Ok(Vec::new()))
                .chain(
                    (outlines.par_iter())
                        .map(|layer| united(layer))
                        .collect::<Vec<_>>(),
                )
                .take(outlines.len())
                .collect::<Result<_, _>>()?;
        }
    }
    // The filament of each object's brim, where one is chosen for it. One
    // that prints nothing else on the first layer has a turn there all the
    // same (ToolOrdering.cpp `collect_extruders`), and a slot with no lines
    // for it.
    let brims_in: Vec<Option<usize>> = {
        let brim = AdhesionSettings::from_settings(&settings)?;
        (0..objects.len().max(1))
            .map(|at| {
                // No brim round a raft (Brim.cpp, Print.hpp `has_brim`).
                if lifts[at] > 0.0 {
                    return Ok(None);
                }
                let object = own.iter().find(|own| own.object == at);
                let theirs = object
                    .and_then(|object| crate::regions::object_brim(&settings, object))
                    .map(|theirs| AdhesionSettings::from_settings(&theirs))
                    .transpose()?;
                let brim = theirs.as_ref().unwrap_or(&brim);
                // Nor by hand where nobody put any (Print.hpp `has_brim`).
                if brim.brim == BrimKind::Painted && brim_ears.get(at).is_none_or(Vec::is_empty) {
                    return Ok(None);
                }
                Ok(crate::features::brim_filament(&settings, object, brim))
            })
            .collect::<Result<_, Failure>>()?
    };
    let leant_on =
        (support_leans.iter().flatten()).filter_map(|own| own.as_ref().map(|own| own.own));
    let supports_in: BTreeSet<usize> = (support_filament.iter().flatten().copied())
        .chain(leant_on)
        .filter(|filament| *filament != 0)
        .collect();
    let several = (used.iter().copied())
        .chain(brims_in.iter().copied().flatten())
        .chain(supports_in.iter().copied())
        .collect::<BTreeSet<usize>>()
        .len()
        > 1;
    let mut lineless = |filament: usize| {
        if used.contains(&filament) {
            return;
        }
        if shares.is_empty() {
            shares.push(layers.iter().map(|layer| layer.regions.clone()).collect());
        }
        keys.push(filament);
        used.push(filament);
        shares.push(vec![Vec::new(); layers.len()]);
        stages.push(plate_stages.clone());
        walls_by.push(vec![Perimeters::default(); layers.len()]);
        surfaces_by.push(vec![Vec::new(); layers.len()]);
        fills_by.push(vec![Vec::new(); layers.len()]);
    };
    for filament in brims_in.iter().copied().flatten() {
        lineless(filament);
    }
    // So has a filament only supports are laid in.
    for filament in supports_in {
        lineless(filament);
    }
    // And the one the prime tower is to be of, whatever else it prints
    // (`wipe_tower_filament`), where the plate has a tower for changes
    // (Print.cpp `Print::extruders`). A number past the filaments is none
    // (PrintConfig.cpp `normalize_fdm`).
    let tower_filament = (settings.integer("wipe_tower_filament")?)
        .and_then(|filament| usize::try_from(filament).ok())
        .filter(|filament| (1..=crate::grouping::filament_count(&settings)).contains(filament));
    let tower_filament = match settings.flag("enable_prime_tower")? {
        Some(true) if several && sequence.is_none() => tower_filament,
        _ => None,
    };
    if let Some(filament) = tower_filament {
        lineless(filament);
    }
    // And one whose lines may all be in thinner layers, for what it lays on the
    // layer's own height.
    if !rises.is_empty() {
        for filament in used.iter().copied().collect::<BTreeSet<_>>() {
            keys.push(filament);
            used.push(filament);
            shares.push(vec![Vec::new(); layers.len()]);
            stages.push(plate_stages.clone());
            walls_by.push(vec![Perimeters::default(); layers.len()]);
            surfaces_by.push(vec![Vec::new(); layers.len()]);
            fills_by.push(vec![Vec::new(); layers.len()]);
        }
    }
    // What each of two nozzles reaches, where they do not reach the same.
    let reach = match groups_onto_nozzles(&settings) {
        true => crate::reach::Reach::of(&settings)?,
        false => None,
    };
    // Walls and fill that changes may be flushed into, printing layer by
    // layer beside the plate's tower; they ask for no filament themselves.
    // With no tower nothing is flushed, so everything keeps its own
    // (ToolOrdering.cpp `m_flush_into_extrusions`).
    let dissolves = |filament: usize| {
        (settings.texts("filament_soluble"))
            .and_then(|own| own.get(filament))
            .is_some_and(|own| own.trim() == "1")
    };
    let with_tower = crate::layering::has_tower(&settings)?;
    let mut prime_state = PrimeState::of(&settings, &own, &used, with_tower)?;
    if let Some(why) = prime_state.and_then(|state| state.refused()) {
        warnings.push((0, Warning::NotPrimed(why)));
    }
    prime_state = prime_state.filter(|state| state.active() && sequence.is_none());
    let gather = |fill_only: bool| {
        crate::flush_into_objects::Pieces::gather(
            &settings,
            &own,
            &regions,
            &keys,
            &used,
            &walls_by,
            &fills_by,
            &middles,
            &dissolves,
            &|layer, loops, paths| {
                (reach.as_ref())
                    .is_none_or(|reach| reach.all_lay(loops, paths, heights.top_of(layer)))
            },
            &|slot, layer| {
                (rises.get(&slot).and_then(|own| own.get(layer))).is_some_and(Option::is_some)
            },
            &mixes,
            fill_only,
        )
    };
    let mut pieces = match sequence.is_none() && with_tower {
        false => None,
        true => gather(false)?,
    };
    // What the tools of a tool changer are primed in without one.
    let mut primes = match prime_state {
        Some(_) => gather(true)?,
        None => None,
    };
    // The filaments `all` in the order the first layer takes them by their
    // pieces there, below.
    let ranking = |all: &[usize]| -> Result<Vec<usize>, Failure> {
        let starts: Vec<(&OverRaft, usize)> = (rafts.iter())
            .filter_map(|raft| {
                let first = *raft.tops.first()?;
                let at = (0..layers.len())
                    .find(|index| (heights.top_of(*index) - first).abs() < 1e-6)?;
                Some((raft, at))
            })
            .collect();
        let nozzle = settings
            .floats("nozzle_diameter")?
            .and_then(|nozzles| nozzles.first().copied().flatten())
            .unwrap_or(0.4);
        // One copy after another the first of them says, by its own pieces
        // alone; those after it start with the filament in hand
        // (`generate_first_layer_tool_order` of an object, which leaves out
        // what is too slight for a line of any layer, not of the first).
        let begins = (sequence.as_ref().and_then(|order| order.first()))
            .and_then(|label| copies_at.get(*label).copied())
            .filter(|_| middles.len() > 1);
        let of_it = |region: &&ExPolygon| match (begins, region.contour.points.first()) {
            (Some(begins), Some(at)) => owner_of(&middles, *at) == begins,
            _ => true,
        };
        let line = match settings.float_or_percent(match begins {
            Some(_) => "line_width",
            None => "initial_layer_line_width",
        })? {
            Some(FloatOrPercent::Value(width)) => width,
            Some(FloatOrPercent::Percent(percent)) => percent / 100.0 * nozzle,
            None => 0.0,
        };
        // Of two the same the project's lower number goes first, whatever
        // tools they are on.
        let mut all = all.to_vec();
        all.sort_by_key(|filament| names.of(*filament));
        let mut pieces = Vec::with_capacity(all.len());
        for filament in &all {
            let kept = (0..used.len())
                .filter(|slot| used[*slot] == *filament && regions.whole(keys[*slot]))
                .flat_map(|slot| {
                    let key = keys[slot];
                    let raised = (starts.iter())
                        .filter(move |(raft, _)| raft.keys.contains(&key))
                        .map(|(_, at)| *at);
                    std::iter::once(0).chain(raised).map(move |at| (slot, at))
                })
                .flat_map(|(slot, at)| match shares.get(slot) {
                    Some(own) => own[at].as_slice(),
                    None => layers[at].regions.as_slice(),
                })
                .filter(of_it);
            let smallest = crate::order::smallest_piece(kept, line, shared_anew)?;
            pieces.push((*filament, smallest));
        }
        // By what each prints the walls of; a tool that prints none there
        // has no piece, and comes after those that do, the lowest first
        // (`reorder_extruders`).
        pieces.retain(|(_, smallest)| smallest.is_finite());
        Ok(crate::order::first_layer(
            &pieces,
            &first_layer_sequence,
            |filament| filament as u32,
        ))
    };
    // Supports no filament is asked for, on nozzles of two sizes: in
    // another where what is laid beside them is in one that lays them too.
    // One copy after another each keeps its own.
    if sequence.is_some() {
        crate::support_filaments::ask_for_own(&mut support_filament, &support_leans);
    }
    crate::support_filaments::settle_leaning(
        &mut support_filament,
        &support_leans,
        &used,
        &|index| {
            let brims = (brims_in.iter().copied().flatten()).filter(|_| index == 0);
            (0..used.len())
                .filter(|slot| match &pieces {
                    Some(pieces) => pieces.needs(index, *slot),
                    None => {
                        !walls_by[*slot][index].loops.is_empty()
                            || !fills_by[*slot][index].is_empty()
                    }
                })
                .map(|slot| used[slot])
                .chain(brims)
                .collect()
        },
    );
    // The tools: each filament in use once, in order, and the tool each
    // region is printed with.
    let mut tools = used.clone();
    tools.sort_unstable();
    tools.dedup();
    let mut first_of_all = None;
    if let Some(pieces) = &pieces {
        // A first layer nothing asks for a filament on is laid in the one
        // that would go first there.
        let asked = (0..used.len()).any(|slot| pieces.needs(0, slot))
            || brims_in.iter().any(Option::is_some)
            || (support_filament.first())
                .is_some_and(|lines| lines.iter().any(|filament| *filament != 0));
        if !asked {
            let lowest = tools.iter().min_by_key(|filament| names.of(**filament));
            first_of_all = ranking(&tools)?.first().or(lowest).copied();
        }
        tools.retain(|filament| {
            first_of_all == Some(*filament)
                || tower_filament == Some(*filament)
                || brims_in.contains(&Some(*filament))
                || support_filament
                    .iter()
                    .any(|lines| lines.contains(filament))
                || (0..used.len()).any(|slot| {
                    used[slot] == *filament
                        && (0..layers.len()).any(|index| pieces.needs(index, slot))
                })
        });
    }
    let mut tool_of: Vec<usize> = (used.iter())
        .map(|filament| tools.binary_search(filament).unwrap_or(usize::MAX))
        .collect();
    step(watch, Stage::Around)?;
    let started = Instant::now();
    // Which filaments print on each layer, and in what order
    // (ToolOrdering.cpp). The first layer takes them by the size of
    // the smallest piece each prints, smaller first; every later layer
    // starts with the tool already in hand and takes the rest from the
    // highest down.
    //
    // The order is worked out for tools, each filament in use once; each
    // tool then prints its regions one after another, in the order of
    // their keys.
    let on_layer = |filament: usize, index: usize| {
        !walls_by[filament][index].loops.is_empty() || !fills_by[filament][index].is_empty()
    };
    // Whether a layer needs the filament for it.
    let asks: BTreeSet<(usize, usize)> = (0..used.len())
        .flat_map(|slot| (0..layers.len()).map(move |index| (slot, index)))
        .filter(|(slot, index)| match &pieces {
            Some(pieces) => pieces.needs(*index, *slot),
            None => on_layer(*slot, *index),
        })
        .collect();
    // The tower's layers are the plate's and every filament purges into it.
    if settings.flag("enable_prime_tower")? == Some(true) && tools.len() > 1 {
        crate::nozzle_set::check_height(&settings, &tools, first_layer_height, true)?;
        crate::nozzle_set::check_height(&settings, &tools, layer_height, false)?;
    }
    let (tower_view, mut tower_settings) = crate::plate_tower::laid_by(&settings, &tools, plate)?;
    let tower_on = crate::plate_tower::is_on(&tower_settings, tools.len());
    if let Some(refused) = layering.tower_refused.filter(|_| tower_on) {
        return Err(refused.into());
    }
    if !trial {
        crate::refusal::check_extrusion_reset(&settings, tower_on, print.bambu)?;
    }
    warnings.extend(by_the_gantry);
    warnings.extend(crate::plate_warnings::of_plate(
        &settings,
        &each_with_own(objects.len(), &own, &instance_labels),
        &tools,
        tower_on,
        names,
    ));
    let untried = crate::rack::untried(&settings, &tools, print.bambu);
    warnings.extend(untried.into_iter().map(|warning| (0, warning)));
    warnings.extend(uneven_mixes);
    warnings.extend(interface.warnings.into_iter().map(|warning| (0, warning)));
    warnings.extend(
        (crate::reserved::warnings(&settings, print.bambu).into_iter()).map(|warning| (0, warning)),
    );
    if settings.flag("ooze_prevention")? == Some(true)
        && (print.bambu || (print.single_nozzle && tower_on))
    {
        return Err(OOZE_PREVENTION_UNSUPPORTED.into());
    }
    let heatless = crate::heatless_bed::filaments(&settings, &tools, print.bambu, plate, names)?;
    if print.bambu && !heatless.is_empty() {
        let said = heatless.join("\n");
        return Err(format!("{said}\n{}", crate::heatless_bed::WHAT_TO_DO).into());
    }
    remarks.extend(heatless);
    let mixed_tower = layering.mixed.as_ref().filter(|mixed| mixed.tower);
    // Print.cpp `mixed_layering_tower_exclusion`.
    if mixed_tower.is_some() && tower_settings.time_loops.is_some() {
        return Err(TIMED_TOWER_OF_MIXED_LAYERS.into());
    }
    let codes_at: Vec<f64> = (custom_gcode.iter())
        .flat_map(|info| &info.items)
        .map(|item| item.print_z)
        .collect();
    let tower_plate = crate::plate_tower::Plate {
        settings: &settings,
        bed: print.bed,
        bambu: print.bambu,
        filaments: &tools,
        layer_height,
        first_layer_height,
        stated_first_layer_height,
        height: f64::from(max[2] - min[2]),
        mixed: layering.mixed.as_ref(),
        by_layer: sequence.is_none(),
        codes: !codes_at.is_empty(),
        objects: &objects,
        bodies: &bodies,
        own: &own,
        labels: &instance_labels,
    };
    let reckoned = tower_plate.reckon(&tower_settings)?;
    let tower_ground = tower_plate.ground(reckoned.finest_layer, reckoned.purge_factor)?;
    let mut tower_moved: Option<String> = None;
    let mut tower_moved_to = None;
    // How far beside it the nozzle goes down to scrape on its side.
    let scrape_reach = match tower_on {
        true => edge_tower::type1::scrape_reach(&settings)?,
        false => 0.0,
    };
    // A tower whose saved place no longer fits it is moved onto the bed.
    if tower_on && let Some(moved) = tower_plate.moved(&tower_settings, &reckoned)? {
        tower_moved = Some(format!(
            "wipe_tower_x, wipe_tower_y: the prime tower no longer fits at {:.3} x {:.3} and is \
                 moved to {:.3} x {:.3}{}, {}",
            tower_settings.x,
            tower_settings.y,
            moved.x,
            moved.y,
            if moved.onto_objects {
                ", onto an object, as no free space is left"
            } else {
                ""
            },
            if scrape_reach > 0.0 {
                "with room for the nozzle to scrape on its side"
            } else if edge_tower::BedEdge::of(&settings).is_some() {
                "with room for the skirt on a bed that is no box"
            } else {
                "as the reference moves it"
            }
        ));
        tower_settings.x = moved.x;
        tower_settings.y = moved.y;
        tower_moved_to = Some((plate, moved.x, moved.y));
    }
    let ladder = reckoned.ladder.clone();
    // Nor may it stand on ground the printer keeps clear.
    if print.bed.is_some() && tower_on && tower_plate.on_excluded(&tower_settings, &tower_ground)? {
        return Err(
            "Prime Tower is too close to exclusion area, and collisions will be caused.".into(),
        );
    }
    // A tower that leaves out the layers with no tool change stands lower
    // than the print, and the nozzle goes down to it: the plate is refused
    // where the toolhead would then meet an object, first by the tower's
    // estimated size and each object's whole height, as the reference
    // refuses it before slicing (Print.cpp
    // `compacted_wipe_tower_clearance_valid`), and once the tower is
    // planned by what it lays (below).
    let clearance = (tower_settings.skip_sparse && tools.len() > 1)
        .then(|| edge_tower::Clearance::from_settings(&settings))
        .transpose()?;
    // Each object's outline on the bed and height, for what the toolhead
    // clears round the tower.
    let object_outlines = || -> Vec<edge_tower::Object> {
        let meshes: Vec<&Mesh> = if objects.is_empty() {
            bodies.iter().map(|body| &body.solid).collect()
        } else {
            objects.iter().collect()
        };
        (meshes.iter().enumerate())
            .filter_map(|(at, mesh)| {
                let (_, high) = mesh.bounds()?;
                Some(edge_tower::Object {
                    hull: edge_geom::convex_hull(
                        (mesh.vertices.iter())
                            .map(|v| Point2::from_mm(f64::from(v[0]), f64::from(v[1]))),
                    ),
                    top: f64::from(high[2] - min[2]) + lifts.get(at).copied().unwrap_or(0.0),
                })
            })
            .collect()
    };
    let clearance_objects: Vec<edge_tower::Object> = if clearance.is_some() {
        object_outlines()
    } else {
        Vec::new()
    };
    if scrape_reach > 0.0
        && let Some(size) = edge_tower::estimated_size(&settings, &tower_settings, &tower_ground)?
    {
        let place = (tower_settings.x, tower_settings.y);
        let one_region = |contour: Polygon| ExPolygon {
            contour,
            holes: Vec::new(),
        };
        let around = one_region(size.outline(place, scrape_reach));
        let near: Vec<ExPolygon> = (object_outlines().into_iter())
            .filter(|object| object.hull.points.len() >= 3)
            .map(|object| one_region(object.hull))
            .collect();
        if !edge_clip::intersection(&near, &[around])?.is_empty() {
            remarks.push(format!(
                "Prime Tower is too close to others, and collisions may be caused: \
                 prime_tower_side_scrape takes the nozzle down {scrape_reach:.1} mm out from it"
            ));
        }
    }
    if let Some(clearance) = &clearance
        && let Some(size) = edge_tower::estimated_size(&settings, &tower_settings, &tower_ground)?
        && !edge_tower::estimate_clears(
            clearance,
            (tower_settings.x, tower_settings.y),
            size,
            &clearance_objects,
        )?
    {
        return Err(edge_tower::CLEARANCE_ERROR.into());
    }
    // Not where the map is what this slice is for.
    let by_plate_map =
        !sharing && crate::sequential::by_object(&settings) && (sequence.is_some() || !tower_on);
    crate::rack::hotends_followed(&settings, &tools)?;
    // Of two such nozzles, the filaments that lay something where one does
    // not reach, kept off it (`crate::reach`), and the supports there left
    // to those: on a map that is given, to the filaments of the other.
    let mut support_leans_before = None;
    // What dissolves holds up a part only where nothing else can.
    let (last, laying): (Vec<usize>, Vec<usize>) =
        (tools.iter().copied()).partition(|filament| dissolves(filament - 1));
    let mut barred = crate::reach::Barred::default();
    if let Some(reach) = &reach {
        let laid = (0..used.len()).flat_map(|slot| {
            let (walls, fills) = (&walls_by[slot], &fills_by[slot]);
            (0..layers.len()).map({
                let (used, heights) = (&used, &heights);
                move |index| crate::reach::Laid {
                    filament: used[slot] - 1,
                    top: heights.top_of(index),
                    loops: &walls[index].loops,
                    paths: &fills[index],
                }
            })
        });
        barred.lines = reach.barred(laid);
        let given = by_plate_map || !crate::rack::automatic(&settings);
        let mut off: Vec<BTreeSet<usize>> = (barred.lines.iter().enumerate())
            .map(|(nozzle, own)| match given {
                true => {
                    let map = settings.texts("filament_map").unwrap_or_default();
                    let elsewhere = |filament: &usize| {
                        (map.get(filament - 1)
                            .and_then(|on| on.trim().parse::<usize>().ok()))
                        .is_some_and(|on| on != nozzle + 1)
                    };
                    tools.iter().copied().filter(elsewhere).collect()
                }
                false => own.iter().map(|filament| *filament as usize + 1).collect(),
            })
            .collect();
        // On a map still to be made each is given to one filament that then
        // has to reach it; once it is made, any whose nozzle does will do.
        support_leans_before = (!given).then(|| support_leans.clone());
        crate::support_filaments::settle_reach(
            &mut support_filament,
            &mut support_leans,
            &supports,
            &support_owner,
            &mut off,
            &laying,
            &last,
            !given,
            &|nozzle, layer, line| reach.lays(nozzle, line, heights.top_of(layer)),
            &|index| {
                (0..used.len())
                    .filter(|slot| asks.contains(&(*slot, index)))
                    .map(|slot| used[slot])
                    .chain((brims_in.iter().copied().flatten()).filter(|_| index == 0))
                    .collect()
            },
        );
        let held = (supports.iter().enumerate()).flat_map(|(index, lines)| {
            let (heights, support_filament) = (&heights, &support_filament);
            (lines.iter().enumerate()).filter_map(move |(at, line)| {
                Some(crate::reach::Laid {
                    filament: support_filament[index][at].checked_sub(1)?,
                    top: heights.top_of(index),
                    loops: &[],
                    paths: std::slice::from_ref(line),
                })
            })
        });
        for (set, more) in barred.lines.iter_mut().zip(reach.barred(held)) {
            set.extend(more);
        }
        if !given {
            for (set, more) in barred.lines.iter_mut().zip(&off) {
                set.extend(more.iter().map(|filament| *filament as i32 - 1));
            }
        }
    }
    // By the project's own numbers, as the reference lists them
    // (ToolOrdering.cpp `sort_remove_duplicates`): where filaments are put on
    // other tools than their own it names the tools only as it writes, so the
    // order stays the one the plate would have with each on its own.
    let by_number = |tool: &usize| names.of(tools[*tool]);
    let tools_on = |index: usize| -> Vec<usize> {
        let mut on: Vec<usize> = (0..tools.len())
            .filter(|tool| {
                let lays_brim = index == 0 && brims_in.contains(&Some(tools[*tool]));
                lays_brim
                    || (support_filament.get(index))
                        .is_some_and(|lines| lines.contains(&tools[*tool]))
                    || (0..used.len()).any(|filament| {
                        tool_of[filament] == *tool && asks.contains(&(filament, index))
                    })
            })
            .collect();
        on.sort_by_key(by_number);
        on
    };
    // On the bed, each tool is judged by its smallest piece, pieces too
    // slight to print a line of not counted. A piece is measured as the
    // reference keeps it for this (`raw_slices`, backed up in
    // PrintObjectSlice.cpp `PrintObject::slice` once `slice_volumes` is
    // done): its region's share of the layer after XY size and elephant
    // foot compensation, circle compensation and polyholes. Elephant foot
    // compensation shrinks a share along the outline of the part only, so
    // of blocks side by side the ones at the ends come out smaller. An
    // object on a raft counts with the layer it stands on it with, which is
    // its first as well (`object->get_layer(0)`).
    let mut on_bed = if layers.is_empty() {
        Vec::new()
    } else {
        tools_on(0)
    };
    let mut ranked = Vec::new();
    if on_bed.len() > 1 || (!rafts.is_empty() && tools.len() > 1) {
        ranked = (ranking(&tools)?.iter())
            .filter_map(|filament| tools.binary_search(filament).ok())
            .collect();
        let without = (on_bed.iter().copied()).filter(|tool| !ranked.contains(tool));
        on_bed = (ranked.iter().copied())
            .filter(|tool| on_bed.contains(tool))
            .chain(without)
            .collect();
    }
    // What the first copy starts with where nothing of it ends with the first
    // layer (`crate::by_object::turns_of`), from 0.
    let copy_begins = match sequence.is_some() && !layers.is_empty() && tools.len() > 1 {
        true => ranking(&tools)?.first().map(|filament| filament - 1),
        false => None,
    };
    if on_bed.is_empty()
        && let Some(tool) = first_of_all.and_then(|filament| tools.binary_search(&filament).ok())
    {
        on_bed.push(tool);
    }
    let mut later: Vec<Vec<usize>> = (1..layers.len()).map(tools_on).collect();
    // The layers whose filaments keep the order they are met in, for the sake
    // of a mix whose walls have turns of their own
    // (`crate::order::outermost_first`): of the layers given, which print as
    // one, all that is laid there or what is of one object.
    let mixed = crate::mixed::read(&settings)?;
    let own_turns: Vec<Option<usize>> = (keys.iter())
        .map(|key| regions.laid(regions.root(*key)).wall)
        .map(|wall| mixed.is_grouped(wall).then_some(wall))
        .collect();
    // Whether the walls of a region name two filaments or more on a layer.
    let named = |slot: usize, layer: usize| -> bool {
        // A thin part has walls that are no loops.
        let walled = || {
            !walls_by[slot][layer].loops.is_empty()
                || (fills_by[slot][layer].iter())
                    .any(|path| crate::features::open_wall(path.role).is_some())
        };
        let Some(number) = own_turns[slot].filter(|_| walled()) else {
            return false;
        };
        let home = regions.home(keys[slot]);
        let turn = (together.place(number, home, layer)).map_or(layer, |place| place.layer);
        let place = edge_config::mixed::Place {
            layer: turn,
            print_z: 0.0,
            height: 0.0,
        };
        let groups = mixed.row(number).map_or(0, |row| row.pattern.len());
        let walls: BTreeSet<usize> = (0..groups)
            .map(|depth| mixed.at_wall(number, place, depth))
            .collect();
        walls.len() > 1
    };
    let met = |of: std::ops::Range<usize>, object: Option<usize>| -> Option<Vec<usize>> {
        let lays = |slot: usize, index: usize| asks.contains(&(slot, index));
        if !(0..used.len())
            .any(|slot| (of.clone()).any(|index| lays(slot, index) && named(slot, index)))
        {
            return None;
        }
        let whose = |at: Option<&Point2>| match at {
            Some(at) if !middles.is_empty() => owner_of(&middles, *at),
            _ => 0,
        };
        let mut found: Vec<crate::order::Piece> = Vec::new();
        for index in of.clone() {
            for slot in (0..used.len()).filter(|slot| asks.contains(&(*slot, index))) {
                use crate::order::{Laid, Part, Piece};
                let root = regions.root(keys[slot]);
                // An object's regions are met in the order of its parts, what
                // is painted or changed in them after (PrintApply.cpp
                // `generate_print_object_regions`).
                let of_part = regions.before_turns(root);
                let region =
                    (body_keys.iter().position(|key| *key == of_part)).unwrap_or_else(|| {
                        let at = keys.iter().position(|key| *key == root);
                        body_keys.len() + at.unwrap_or(slot)
                    });
                let features = regions.laid(root);
                let piece = |at, part| Piece {
                    tool: tool_of[slot],
                    object: whose(at),
                    laid: Laid::Region(region, part),
                };
                found.extend(walls_by[slot][index].loops.iter().map(|wall| {
                    let part = match own_turns[slot].is_some() {
                        true => Part::OwnTurns(wall.depth),
                        false if wall.depth == 0 && features.outer_wall() != features.wall => {
                            Part::OuterWall
                        }
                        false => Part::Wall,
                    };
                    piece(wall.polygon.points.first(), part)
                }));
                found.extend(fills_by[slot][index].iter().map(|path| {
                    let open = crate::features::open_wall(path.role);
                    let part = match path.role {
                        _ if own_turns[slot].is_some() && open.is_some() => {
                            Part::OwnTurns(open.unwrap_or(0))
                        }
                        Role::SolidInfill | Role::BridgeInfill | Role::InternalBridge => {
                            Part::Solid
                        }
                        Role::SparseInfill => Part::Sparse,
                        Role::TopSolidInfill => Part::Top,
                        Role::BottomSurface | Role::BottomOverSupport => Part::Bottom,
                        Role::Ironing => Part::Ironing,
                        _ => Part::Wall,
                    };
                    piece(path.points.first(), part)
                }));
            }
            // Supports any filament will do for have no say.
            let lines = support_filament.get(index).into_iter().flatten();
            for (line, filament) in lines.enumerate() {
                let owner = (support_owner.get(index)).and_then(|own| own.get(line));
                let object = owner.copied().unwrap_or(0).min(middles.len().max(1) - 1);
                let named =
                    support_filaments(&settings, own.iter().find(|own| own.object == object));
                let (Some(place), Ok(tool)) = (
                    named.iter().position(|own| own == filament),
                    tools.binary_search(filament),
                ) else {
                    continue;
                };
                found.push(crate::order::Piece {
                    tool,
                    object,
                    laid: crate::order::Laid::Support { dense: place > 0 },
                });
            }
        }
        found.retain(|piece| object.is_none_or(|object| piece.object == object));
        Some(crate::order::outermost_first(found))
    };
    // A raft under everything is laid in the tool that would go first on
    // the bed (ToolOrdering.cpp `reorder_extruders`: "all extruders are
    // zero"). Of the objects' tools: one that only lays supports has no say.
    let mut to_first = 0;
    if !rafts.is_empty()
        && let Some((first, tool)) = (1..layers.len()).find_map(|index| {
            (0..tools.len())
                .filter(|tool| {
                    (0..used.len())
                        .any(|slot| tool_of[slot] == *tool && asks.contains(&(slot, index)))
                })
                .min_by_key(by_number)
                .map(|tool| (index - 1, tool))
        })
    {
        if on_bed.is_empty() {
            // Of a mix with turns for each wall, the outermost's.
            let begins = ranked.first().copied().unwrap_or(tool);
            let of_mix = (0..used.len())
                .filter(|slot| tool_of[*slot] == begins && asks.contains(&(*slot, first + 1)))
                .all(|slot| own_turns[slot].is_some());
            let met = met(first + 1..first + 2, None).filter(|_| of_mix);
            on_bed.push(met.and_then(|met| met.first().copied()).unwrap_or(begins));
        }
        to_first = first + 1;
        // Supports that ask for none go on in the tool in hand.
        let mut held = on_bed.last().copied().unwrap_or(tool);
        for (under, lines) in later[..first].iter_mut().zip(&supports[1..]) {
            match under.last() {
                Some(last) => held = *last,
                None if lines.is_empty() => {}
                None => under.push(held),
            }
        }
    }
    let mut kept: BTreeSet<usize> = BTreeSet::new();
    for (index, list) in std::iter::once(&mut on_bed).chain(&mut later).enumerate() {
        if crate::order::keep(list, met(index..index + 1, None)) {
            kept.insert(index);
        }
    }
    // The same of each object by itself, as filaments from 0, printed one
    // after another.
    let kept_by_object: Vec<(usize, Vec<Option<Vec<usize>>>)> = (kept.iter())
        .filter(|_| sequence.is_some())
        .map(|index| {
            let own = (0..middles.len().max(1)).map(|object| {
                let met = met(*index..*index + 1, Some(object))?;
                Some(met.iter().map(|tool| tools[*tool] - 1).collect())
            });
            (*index, own.collect())
        })
        .collect();
    let filament_count = crate::grouping::filament_count(&settings);
    let cyclic = settings.text("toolchange_ordering") == Some("cyclic");
    // The orders the plate sets for its layers itself.
    let fixed = crate::order::Fixed::from_settings(
        &settings,
        (settings.texts("filament_diameter")).map_or(tools.len(), <[String]>::len),
        names,
    )?;
    let adhesion = AdhesionSettings::from_settings(&settings)?;
    // The brim is worked out object by object: each one's first layer and
    // how tall it stands. A bare model is the one object.
    let meshes: Vec<&Mesh> = if objects.is_empty() {
        bodies.iter().map(|body| &body.solid).collect()
    } else {
        objects.iter().collect()
    };
    // And as the reference cuts them, where they are placed so.
    let mesh_cuts: Vec<Option<edge_mesh::SlicingMesh>> = if objects.is_empty() {
        bodies.iter().map(|body| body.cut.clone()).collect()
    } else {
        object_cuts(&bodies, objects.len())
    };
    // An object's own brim, where it sets one.
    let own_brims: Vec<Option<AdhesionSettings>> = (0..meshes.len())
        .map(|object| {
            let Some(object) = own.iter().find(|own| own.object == object) else {
                return Ok(None);
            };
            match crate::regions::object_brim(&settings, object) {
                Some(theirs) => AdhesionSettings::from_settings(&theirs).map(Some),
                None => Ok(None),
            }
        })
        .collect::<Result<_, _>>()?;
    let any_brim = adhesion.brim != BrimKind::None
        || (own_brims.iter().flatten()).any(|theirs| theirs.brim != BrimKind::None);
    // How each object's first layer was made: its group's way.
    let made_of = |object: usize| -> &FirstLayerMade {
        let group = layering.group_of.get(object).copied().unwrap_or(0);
        (first_layers.iter().find(|made| made.group == group)).unwrap_or(&first_layers[0])
    };
    let (elephant_foot, elephant_layers) = (first_layers.iter())
        .map(|made| (made.elephant_foot, made.elephant_layers))
        .reduce(|a, b| if b.1 > a.1 { b } else { a })
        .unwrap_or((0.0, 0));
    // An object's parts; a bare model's body is the object.
    let objects_own: Vec<usize> = own.iter().map(|own| own.object).collect();
    let parts_of = |object: usize| -> Vec<&Body> {
        if objects.is_empty() {
            return vec![&bodies[object]];
        }
        let of = |body: &&Body| {
            let listed = body.part.and_then(|(at, _)| objects_own.get(at).copied());
            listed.or(body.object) == Some(object)
        };
        bodies.iter().filter(of).collect()
    };
    #[expect(
        clippy::type_complexity,
        reason = "one use, named field by field below"
    )]
    let footprints: Vec<(usize, Vec<ExPolygon>, f64, Option<Vec<ExPolygon>>)> = if !any_brim {
        Vec::new()
    } else {
        let alone = meshes.len() == 1 && bodies.iter().all(|body| body.negative.is_none());
        // Object by object side by side, kept in their order.
        meshes
            .par_iter()
            .enumerate()
            .filter_map(|(object, mesh)| {
                let made = made_of(object);
                if made.on_raft {
                    return None;
                }
                let (low, high) = mesh.bounds()?;
                // Whole, or by its parts where something is carved out of
                // one: that is not on the bed.
                let parts = parts_of(object);
                let body: Vec<edge_slice::Body<'_>> =
                    if parts.iter().any(|part| part.negative.is_some()) {
                        (parts.into_iter())
                            .map(|part| edge_slice::Body {
                                solid: &part.solid,
                                negative: part.negative.as_ref(),
                                filament: 1,
                                cut: part.cuts(),
                            })
                            .collect()
                    } else {
                        vec![edge_slice::Body {
                            solid: mesh,
                            negative: None,
                            filament: 1,
                            cut: mesh_cuts[object].as_ref().map(|cut| (cut, None)),
                        }]
                    };
                // The object's own first layer, grown as the plate's was
                // where overhangs were made printable down to the bed.
                let first = made.printable.first_layer(
                    &body,
                    alone,
                    &made.planes,
                    made.making,
                    &made.heights,
                );
                // Grown or shrunk by the size compensation, or the brim
                // would stand off the part, or run into it.
                let first = first.and_then(|regions| {
                    let mut layer = edge_slice::LayerRegions {
                        z: made.planes[0],
                        regions,
                        by_filament: Vec::new(),
                        cut_by_filament: Vec::new(),
                        open_chains: 0,
                    };
                    if !made.as_cut.contains(&object) {
                        compensate_size(&mut layer, made.resized.0, made.resized.1, &[])?;
                    }
                    Ok(layer.regions)
                });
                // And as printed, where its brim follows that
                // (`brim_use_efc_outline`; Brim.cpp `use_brim_efc_outline`:
                // only where the first layer is shrunk at all).
                let follows = (own_brims.get(object).and_then(Option::as_ref))
                    .unwrap_or(&adhesion)
                    .efc_outline;
                Some(first.and_then(|first| {
                    let shrunk = match &made.shrunk {
                        Some((widths, amount)) if follows => {
                            let own = widths.iter().find(|(place, _)| *place == object);
                            let width = own.or(widths.first()).map_or(0, |(_, width)| *width);
                            Some(edge_slice::compensate_elephant_foot(
                                &first, width, *amount, middle_of,
                            )?)
                        }
                        _ => None,
                    };
                    // All of it, what is sunk below the bed too, as in
                    // the reference.
                    Ok((object, first, f64::from(high[2] - low[2]), shrunk))
                }))
            })
            .collect::<Result<_, _>>()?
    };
    let materials: Vec<Vec<String>> = (footprints.iter())
        .map(|(object, ..)| on_the_bed(&bodies, *object, first_layer_height, &settings))
        .collect();
    let types = settings.texts("filament_type").unwrap_or_default();
    let groups: Vec<Vec<edge_adhesion::Group>> = (footprints.par_iter())
        .map(|(object, footprint, ..)| {
            let own = own_brims.get(*object).and_then(Option::as_ref);
            let parts = parts_of(*object);
            let made = made_of(*object);
            let added = made.printable.adds_to_the_bed();
            if own.unwrap_or(&adhesion).brim != BrimKind::Auto || (parts.len() < 2 && !added) {
                return Ok(Vec::new());
            }
            let (planes, making) = (&made.planes, made.making);
            crate::brim_groups::groups(&parts, footprint, planes, making, added, |part| {
                stands(part, first_layer_height)
                    .then(|| types.get(part.filament.saturating_sub(1)).cloned())
                    .flatten()
            })
        })
        .collect::<Result<_, _>>()?;
    let footings: Vec<Footing<'_>> = footprints
        .iter()
        .zip(materials.iter().zip(&groups))
        .map(
            |((object, footprint, height, shrunk), (materials, groups))| Footing {
                footprint,
                materials,
                groups,
                height: *height,
                own: own_brims.get(*object).and_then(Option::as_ref),
                outline: shrunk.as_deref(),
                ears: brim_ears.get(*object).map_or(&[], Vec::as_slice),
            },
        )
        .collect();
    if let Some(reach) = &reach
        && any_brim
    {
        // Where each copy's brim will lie, the tower's ground and what two
        // nozzles lay otherwise not known yet, and who may lay it
        // (BrimSkirtReach.cpp `brim_reach_demands`).
        let mut taken = crate::brim_ground::under_supports(
            &beds.supports_on(&supports, &|index| heights.top_of(index)),
            support_islands.first().map_or(&[], Vec::as_slice),
        )?;
        taken.extend(crate::brim_ground::off_the_bed(&settings)?);
        let brim = edge_adhesion::brim(&footings, &taken, &adhesion, first_layer_height)?;
        let bounds = footprint_bounds(&footprints);
        let grounds: Vec<&[ExPolygon]> = (footprints.iter().map(|own| own.1.as_slice())).collect();
        let mut starts: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); footprints.len()];
        for slot in (0..used.len()).filter(|_| !bounds.is_empty()) {
            let walls = walls_by[slot].first().into_iter();
            let fills = fills_by[slot].first().into_iter().flatten();
            for start in (walls.flat_map(|walls| &walls.loops))
                .filter_map(|wall| wall.polygon.points.first())
                .chain(fills.filter_map(|path| path.points.first()))
            {
                starts[owner_of(&bounds, *start)].insert(used[slot]);
            }
        }
        let first_layer: BTreeSet<usize> = (0..used.len())
            .filter(|slot| asks.contains(&(*slot, 0)))
            .map(|slot| used[slot])
            .chain(brims_in.iter().copied().flatten())
            .chain((support_filament.first().into_iter().flatten().copied()).filter(|own| *own > 0))
            .collect();
        let mut reached: Vec<Option<Vec<bool>>> = vec![None; footprints.len()];
        // How far each one's brim goes, and how far apart two are not
        // filled as one with `combine_brims`.
        let mut boxes: Vec<Option<[i64; 4]>> = vec![None; footprints.len()];
        let apart = match brim.first() {
            Some(line) => scaled(2.0 * line.flow.spacing),
            None => 0,
        };
        for line in &brim {
            let at = laid_round(&bounds, &grounds, line);
            if let Some(all) = boxes.get_mut(at) {
                for p in &line.polygon.points {
                    let [x0, y0, x1, y1] = all.unwrap_or([p.x, p.y, p.x, p.y]);
                    *all = Some([x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)]);
                }
            }
            let Some(own) = reached.get_mut(at) else {
                continue;
            };
            let own = own.get_or_insert_with(|| vec![true; reach.nozzles()]);
            for (extruder, whole) in own.iter_mut().enumerate() {
                *whole &= reach.comes_to(extruder, &line.polygon.points);
            }
        }
        for (at, reached_by) in reached.into_iter().enumerate() {
            let Some(reached_by) = reached_by.filter(|own| own.contains(&false)) else {
                continue;
            };
            let object = footprints[at].0;
            let from_nought = |own: &BTreeSet<usize>| -> BTreeSet<i32> {
                own.iter().map(|filament| *filament as i32 - 1).collect()
            };
            if let Some(chosen) = brims_in.get(object).copied().flatten() {
                let own = from_nought(&BTreeSet::from([chosen]));
                barred.demands.push(crate::reach::Demand {
                    reached_by,
                    may_lay: own.clone(),
                    own,
                });
                continue;
            }
            // The object's own filaments, and with any of these whichever
            // the layer starts with: support any filament will do for,
            // flushing into what the object prints, a brim filled as one with
            // a neighbour's. Not a brim that goes by the nearest wall, which
            // the reference counts here too: the wall is the object's own, so
            // that any other filament is no help (two objects at the two edges
            // of an H2D had both brims cut, where the map the other way round
            // reaches all of them).
            let theirs = (own.iter().find(|own| own.object == object))
                .and_then(|own| crate::regions::object_brim(&settings, own));
            let theirs = theirs.as_ref().unwrap_or(&settings);
            let flag = |key: &str| Ok::<_, Failure>(theirs.flag(key)? == Some(true));
            let owners = support_owner.first().map_or(&[][..], Vec::as_slice);
            let held: BTreeSet<usize> = (support_filament.first().into_iter().flatten())
                .enumerate()
                .filter(|(line, _)| owners.get(*line).is_none_or(|own| *own == object))
                .map(|(_, filament)| *filament)
                .collect();
            let near = |other: usize| {
                let (low, high, _) = bounds[other];
                let [x0, y0, x1, y1] = boxes[other].unwrap_or([low.x, low.y, high.x, high.y]);
                boxes[at].is_some_and(|own| {
                    own[0] <= x1 + apart
                        && x0 <= own[2] + apart
                        && own[1] <= y1 + apart
                        && y0 <= own[3] + apart
                })
            };
            let any = adhesion.combine && (0..bounds.len()).any(|other| other != at && near(other))
                || starts[at].is_empty()
                || flag("flush_into_objects")?
                || flag("flush_into_infill")?
                || held.contains(&0)
                || !held.is_empty() && flag("flush_into_support")?;
            let mut may_lay = starts[at].clone();
            may_lay.extend(held.iter().filter(|own| **own > 0));
            if any {
                may_lay.extend(&first_layer);
            }
            barred.demands.push(crate::reach::Demand {
                reached_by,
                own: from_nought(&starts[at]),
                may_lay: from_nought(&may_lay),
            });
        }
    }
    // The tools each object prints its own layers with, one object after
    // another in the order of `sequence`, each once however many copies it
    // has, as a slice of that object alone would be ordered.
    let lists_by_object = |sequence: &[usize]| -> Vec<Vec<usize>> {
        let mut seen = BTreeSet::new();
        let mut lists = Vec::new();
        for label in sequence {
            let place = copies_at.get(*label).copied().unwrap_or(*label);
            let object = (instance_labels.get(place)).map_or(place, |label| label.object);
            if !seen.insert(object) {
                continue;
            }
            let of_it = |at: &Point2| middles.is_empty() || owner_of(&middles, *at) == place;
            let own: Vec<(Vec<usize>, bool)> = (0..layers.len())
                .map(|index| {
                    let lines = |slot: &usize| {
                        let walls = walls_by[*slot].get(index).into_iter();
                        let walls = walls.flat_map(|walls| &walls.loops);
                        let fills = fills_by[*slot].get(index).into_iter().flatten();
                        (walls.filter_map(|wall| wall.polygon.points.first()))
                            .chain(fills.filter_map(|path| path.points.first()))
                            .any(of_it)
                    };
                    let mut on: Vec<usize> = (0..used.len())
                        .filter(|slot| tool_of[*slot] != usize::MAX)
                        .filter(lines)
                        .map(|slot| tool_of[slot])
                        .collect();
                    let owners = support_owner.get(index).map_or(&[][..], Vec::as_slice);
                    let held = support_filament.get(index).map_or(&[][..], Vec::as_slice);
                    let held = held.iter().zip(owners).filter(|(_, own)| **own == place);
                    on.extend(held.filter_map(|(own, _)| tools.binary_search(own).ok()));
                    on.sort_unstable();
                    on.dedup();
                    // A layer of a mix with turns for each wall keeps the
                    // order it is met in, here as where it is printed.
                    let met = (kept_by_object.iter())
                        .find(|(layer, _)| *layer == index)
                        .and_then(|(_, own)| own.get(place)?.as_ref())
                        .map(|own| {
                            (own.iter())
                                .filter_map(|filament| tools.binary_search(&(filament + 1)).ok())
                                .collect()
                        });
                    let kept = crate::order::keep(&mut on, met);
                    (on, kept)
                })
                .filter(|(on, _)| !on.is_empty())
                .collect();
            let kept: BTreeSet<usize> = (own.iter().enumerate())
                .filter(|(_, (_, kept))| *kept)
                .map(|(at, _)| at)
                .collect();
            let own: Vec<Vec<usize>> = own.into_iter().map(|(on, _)| on).collect();
            if let Some((first, later)) = own.split_first() {
                lists.push(first.clone());
                lists.extend(crate::order::handed(first, later, &kept));
            }
        }
        lists
    };
    // The nozzle of each filament and every layer's order: as the layers
    // stand, and again with each pass's as one at its lowest, the others
    // then left without a list, or an order, of their own (the reference
    // builds its `ToolOrdering` anew from the groups).
    let settle = |on_bed: &[usize],
                  later: &[Vec<usize>],
                  kept: &BTreeSet<usize>,
                  passes: Option<&crate::shared_pass::Passes>|
     -> Result<Settled, Failure> {
        let begins = |index: usize| passes.is_none_or(|passes| passes.anchor(index) == index);
        let count = later.len() + 1;
        let later: Vec<Vec<usize>> = (later.iter().enumerate())
            .filter(|(index, _)| begins(index + 1))
            .map(|(_, tools)| tools.clone())
            .collect();
        let kept: BTreeSet<usize> = ((0..count).filter(|index| begins(*index)).enumerate())
            .filter(|(_, index)| kept.contains(index))
            .map(|(place, _)| place)
            .collect();
        // What a change costs: on a printer with a nozzle for each filament
        // every change costs the tower the same; on one of one nozzle that
        // flushes in the tower, and on a Bambu Lab printer, what it flushes.
        // What the solver will be handed, kept for the filament grouping.
        let grouping_lists = groups_onto_nozzles(&settings).then(|| {
            let mut lists = vec![on_bed.to_vec()];
            if settings.text("toolchange_ordering") == Some("cyclic") {
                // Cyclic tool changes turn no list (`reorder_extruders`).
                lists.extend(later.iter().cloned());
            } else {
                lists.extend(crate::order::handed(on_bed, &later, &kept));
            }
            lists
        });
        // On a printer of two nozzles of different kinds (the H2D), which
        // nozzle each filament prints from (ToolOrdering.cpp
        // `reorder_extruders_for_minimum_flush_volume`): worked out from the
        // lists the solver was handed, before it puts them in order (each
        // layer's order reads it, below). Printing object by object with
        // several copies, or with no tower, the plate's own `filament_map` is
        // taken whatever the mode (GCode.cpp `_do_export`,
        // `group_by_plate_map`): nothing is worked out, nor anything
        // unprintable; one copy with the tower is grouped as by layer.
        let mut nozzles: Option<edge_gcode::NozzleMap> = None;
        let mut grouped_for_watch: Option<crate::grouping::Grouped> = None;
        if let Some(lists) = grouping_lists
            && (settings.texts("nozzle_diameter").map_or(0, <[String]>::len) == 2
                || settings.hotends_as_extruders()?)
        {
            let filaments = |tools_of: &[usize]| -> Vec<u32> {
                tools_of
                    .iter()
                    .map(|tool| (tools[*tool] - 1) as u32)
                    .collect()
            };
            let tower = if tower_on && !by_plate_map && sequence.is_none() {
                let ground = tower_ground.clone();
                edge_tower::estimated_size(&settings, &tower_settings, &ground)?
                    .map(|size| size.bounds((tower_settings.x, tower_settings.y)))
            } else {
                None
            };
            // Each body's filament and outline, for the reach of a map the
            // print goes by as it is (`grouping::group`).
            let reach: Vec<(u32, Vec<[f64; 2]>, f64, usize)> =
                if by_plate_map || !crate::rack::automatic(&settings) {
                    (bodies.iter())
                        .filter_map(|body| crate::model::arrangement::outline(body, min[2]))
                        .collect()
                } else {
                    Vec::new()
                };
            // Where a rack's hotends count as extruders one object after
            // another is grouped in the plate's own mode, over the layers of
            // each object in the order they print, an object with copies
            // once (ToolOrdering.cpp `group_print_by_object_hotends`). So is
            // a map that is made before the nozzles' own walls are laid
            // (FilamentMapDecision.cpp `plan_filament_use`).
            let each_object = (sharing || by_plate_map && settings.hotends_as_extruders()?)
                .then_some(sequence.as_ref());
            let lists = match each_object.flatten() {
                Some(sequence) => {
                    let lists = lists_by_object(sequence);
                    lists.iter().map(|list| filaments(list)).collect()
                }
                None => lists.iter().map(|list| filaments(list)).collect(),
            };
            let grouped = crate::grouping::group(
                &settings,
                lists,
                &barred,
                tower,
                by_plate_map && each_object.is_none(),
                &reach,
                &crate::grouping::Printing {
                    objects: object_filaments.clone(),
                    supports: (0..own.len().max(1))
                        .flat_map(|at| support_filaments(&settings, own.get(at)))
                        .collect(),
                },
            )?;
            nozzles = grouped
                .grouping
                .as_ref()
                .map(|grouping| crate::grouping::nozzle_map(&settings, grouping));
            grouped_for_watch = Some(grouped);
        }
        // On two nozzles a project may carry a flush matrix to each (2 × n × n
        // values, as Bambu Studio writes an H2D project): a change is priced
        // at the matrix of the nozzle the new filament prints from, as the
        // reference does (`flush_matrix_for_changes`).
        //
        // Where the grouping placed the filaments on two extruders and the
        // order goes by the matrix (a Bambu tower, on or off, or purging in
        // the tower on one nozzle), the layers are instead ordered by the
        // routine Bambu Studio orders the printer with (`crate::order::by_nozzle`):
        // extruder by extruder, looking one layer ahead, on the H2D and X2D
        // (ToolOrderUtils.cpp `reorder_filaments_for_minimum_flush_volume`);
        // nozzle by nozzle, as the grouping scores its maps, where an extruder
        // has a nozzle rack (the H2C, `reorder_filaments_for_multi_nozzle_extruder`).
        // As the reference orders them since aceRage/EdgeSlicer#1169.
        // The chain stays for every other plate: one extruder, a toolchanger
        // (the U1: no grouping), cyclic tool changes (every layer fixed, so
        // the order is the cyclic one either way), and every plate printed
        // object by object, one object or several, whatever the matrix (the
        // reference's own by-object G-code takes each object's
        // `ToolOrdering(const PrintObject&)`, GCode.cpp l.4139, and PR 1169
        // keeps the chain for the tower and the export alike).
        let nozzle_orders = match &grouped_for_watch {
            Some(grouped)
                if tower_settings.order_by_flush
                    && !cyclic
                    && !crate::sequential::by_object(&settings) =>
            {
                (grouped.grouping.as_ref()).and_then(|grouping| {
                    crate::order::by_nozzle(
                        &grouping.result,
                        &grouped.input.flush,
                        &grouped.input.layer_filaments,
                        grouped.machine.multi_nozzle,
                        |layer| {
                            let on = &grouped.input.layer_filaments[layer];
                            let on: Vec<usize> = (on.iter())
                                .filter_map(|own| tools.binary_search(&(*own as usize + 1)).ok())
                                .collect();
                            let order = match kept.contains(&layer) {
                                true => on,
                                false => fixed.order(layer, &on, |tool| tools[tool] as u32)?,
                            };
                            Some(order.iter().map(|tool| tools[*tool] as i64).collect())
                        },
                    )
                })
            }
            _ => None,
        };
        let orders: Vec<Vec<usize>> = match &nozzle_orders {
            Some(sequences) => {
                let mut orders: Vec<Vec<usize>> = (sequences.iter())
                    .map(|layer| {
                        (layer.iter())
                            .filter_map(|filament| {
                                tools.binary_search(&(*filament as usize + 1)).ok()
                            })
                            .collect()
                    })
                    .collect();
                // The routine's own layers stay as it planned them.
                crate::order::from_hand(&mut orders, &kept, |_| true);
                orders
            }
            None => crate::order::layers(
                on_bed.to_vec(),
                &later,
                &kept,
                // The orders set for layers: a plate's own for ranges of them,
                // and cyclic tool changes (ToolOrdering.cpp
                // `reorder_extruders_for_minimum_flush_volume`,
                // `get_custom_seq`). The first layer otherwise keeps the order
                // it was given for the bed.
                |layer, on| fixed.order(layer, on, |tool| tools[tool] as u32),
                |from, to| {
                    let (old, new) = (tools[from] - 1, tools[to] - 1);
                    match &nozzles {
                        Some(map) => tower_settings.change_cost_on(
                            old,
                            new,
                            map.extruder(new),
                            filament_count,
                        ),
                        None => tower_settings.change_cost(old, new),
                    }
                },
            ),
        };
        // Back among all the layers.
        let mut settled = orders.into_iter();
        let mut orders: Vec<Vec<usize>> = (0..count)
            .map(|index| match begins(index) {
                true => settled.next().unwrap_or_default(),
                false => Vec::new(),
            })
            .collect();
        // A layer with nothing of the part on it still has its place, for
        // the tool in hand; in the gap over a raft, where the tower alone
        // stands, for the one the layer over it starts with
        // (`fill_wipe_tower_partitions`).
        let mut in_hand: Option<usize> = None;
        for index in 0..orders.len() {
            if !begins(index) {
                continue;
            }
            if orders[index].is_empty() {
                let over = (index < to_first)
                    .then(|| (orders[index..].iter()).find_map(|order| order.first()))
                    .flatten();
                let tool = over.copied().or(in_hand).unwrap_or(0);
                orders[index].push(tool);
            }
            in_hand = orders[index].last().copied();
        }
        Ok(Settled {
            nozzles,
            grouped: grouped_for_watch,
            orders,
        })
    };
    let mut pass_note: Option<String> = None;
    let mut settled = settle(&on_bed, &later, &kept, None)?;
    // The filament the tower is of prints on every layer up to the last with
    // a change, and the layers are put in order again with it
    // (ToolOrdering.cpp `insert_wipe_tower_extruder`). The first keeps its
    // order by the size of its pieces and has the filament last; the
    // reference loses that order there and goes by the numbers.
    if let Some(tool) = tower_filament.and_then(|filament| tools.binary_search(&filament).ok()) {
        let mut held = None;
        let mut last = None;
        for (index, order) in settled.orders.iter().enumerate() {
            for tool in order {
                if held.is_some_and(|held| held != *tool) {
                    last = Some(index);
                }
                held = Some(*tool);
            }
        }
        if let Some(last) = last {
            for order in std::iter::once(&mut on_bed)
                .chain(&mut later)
                .take(last + 1)
            {
                if !order.contains(&tool) {
                    order.push(tool);
                }
            }
            // Last on a layer that keeps its order: the reference puts such a
            // layer by the numbers too, which undoes what it kept it for.
            for (index, order) in later.iter_mut().enumerate() {
                if !kept.contains(&(index + 1)) {
                    order.sort_by_key(by_number);
                }
            }
            settled = settle(&on_bed, &later, &kept, None)?;
        }
    }
    let mut passes = crate::shared_pass::Passes::alone(layers.len());
    if let Some(mixed) = layering.mixed.as_ref().filter(|_| reckoned.may_share) {
        let tower =
            (reckoned.apart).map(|size| size.outline((tower_settings.x, tower_settings.y), 0.0));
        let tops: Vec<f64> = (0..layers.len())
            .map(|index| heights.top_of(index))
            .collect();
        let filaments: Vec<usize> = used.iter().map(|filament| filament - 1).collect();
        let (sharing, sharers) = sharing_layers(
            mixed,
            &layering.group_of,
            &tops,
            &objects,
            &Printed {
                layers: &layers,
                walls: &walls_by,
                fills: &fills_by,
                filaments: &filaments,
                supports: &supports,
                support_group: &support_group,
                support_filament: &support_filament,
            },
        );
        let every: Vec<Vec<usize>> = std::iter::once(on_bed.clone())
            .chain(later.iter().cloned())
            .collect();
        let planned = crate::shared_pass::plan(
            &settings,
            &ladder,
            &sharing,
            &sharers,
            tower.as_ref(),
            &codes_at,
            &every,
        )?;
        passes.crowded = planned.crowded;
        if planned.sharing() > 0 {
            // Kept only where the print then makes fewer changes (Print.cpp,
            // `plan.with`, `plan.without`).
            let mut merged = planned.merged(&every);
            let in_passes: BTreeSet<usize> = (merged.iter_mut().enumerate())
                .filter(|(index, _)| planned.anchor(*index) == *index)
                .filter_map(|(index, list)| {
                    crate::order::keep(list, met(planned.members(index), None)).then_some(index)
                })
                .collect();
            let (first, above) = merged.split_first().unwrap_or((&on_bed, &[]));
            let first = if in_passes.contains(&0) {
                first
            } else {
                &on_bed
            };
            let together = settle(first, above, &in_passes, Some(&planned))?;
            let (without, with) = (
                crate::shared_pass::changes(&settled.orders),
                crate::shared_pass::changes(&together.orders),
            );
            if with < without {
                pass_note = Some(format!(
                    "The objects have different layer heights. Where their layers are less than \
                     the finest layer height apart, they print in one pass per filament and share \
                     their tool changes: {} of {} layers share, and the plate makes {with} tool \
                     changes instead of {without}.",
                    planned.sharing(),
                    layers.len()
                ));
                (settled, passes, kept) = (together, planned, in_passes);
            }
        }
    }
    let Settled {
        nozzles,
        grouped,
        mut orders,
    } = settled;
    if (grouped.as_ref().and_then(|own| own.grouping.as_ref()))
        .is_some_and(|own| crate::rack::two_sizes_on_one_rack(&settings, &own.result))
    {
        warnings.push((0, crate::warnings::Warning::TwoSizesOnOneRack));
    }
    // Where a slot lies in a layer, and where each turn of a layer does
    // (`crate::sublayers`): none of the second where nothing is laid in
    // thinner layers.
    let level_of = |slot: usize, layer: usize| {
        let rise = rises.get(&slot).and_then(|layers| layers.get(layer));
        crate::sublayers::level(rise.copied().flatten())
    };
    let mut levels: Vec<Vec<i64>> = Vec::new();
    if !rises.is_empty() {
        let split = (0..layers.len())
            .filter(|layer| rises.values().any(|own| own[*layer].is_some()))
            .count();
        remarks.extend(crate::sublayers::cost(&settings, &mixed, &thinner, split)?);
        let steps: Vec<Vec<crate::sublayers::Step>> = (orders.iter().enumerate())
            .map(|(layer, order)| {
                let mut under: std::collections::BTreeMap<i64, BTreeSet<usize>> =
                    Default::default();
                for slot in (0..used.len()).filter(|slot| asks.contains(&(*slot, layer))) {
                    under
                        .entry(level_of(slot, layer))
                        .or_default()
                        .insert(tool_of[slot]);
                }
                let own = under.entry(0).or_default();
                own.extend(
                    (support_filament.get(layer).into_iter().flatten())
                        .filter_map(|filament| tools.binary_search(filament).ok()),
                );
                if own.is_empty() {
                    own.extend(order.first());
                }
                (under.into_iter().rev())
                    .map(|(level, tools)| (level, tools.into_iter().collect()))
                    .collect()
            })
            .collect();
        let first = orders.first().cloned().unwrap_or_default();
        let set = |layer: usize, tools_of: &[usize]| match kept.contains(&layer) {
            true => {
                let mut own = orders[layer].clone();
                own.retain(|tool| tools_of.contains(tool));
                Some(own)
            }
            false => fixed.order(layer, tools_of, |tool| tools[tool] as u32),
        };
        let extruders = (grouped.as_ref())
            .and_then(|grouped| grouped.grouping.as_ref())
            .map(|grouping| grouping.result.extruder_map(true));
        let extruder = |tool: usize| -> usize {
            (extruders.as_ref())
                .and_then(|map| map.get(tools[tool] - 1))
                .map_or(0, |own| *own as usize)
        };
        let turns = crate::sublayers::turns(&first, &steps, set, |tools_of, laid| {
            crate::sublayers::by_nozzle(tools_of, laid, extruder, |tools_of, held| {
                let mut list = tools_of.to_vec();
                if let Some(at) = held.and_then(|held| list.iter().position(|tool| *tool == held)) {
                    list[..=at].rotate_right(1);
                }
                crate::order::solve(
                    |from, to| tower_settings.change_cost(tools[from] - 1, tools[to] - 1),
                    &list,
                    held,
                )
            })
        });
        (levels, orders) = (turns.into_iter())
            .map(|turns| turns.into_iter().unzip::<i64, usize, Vec<_>, Vec<_>>())
            .unzip();
    }
    let level_at = |layer: usize, turn: usize| -> i64 {
        (levels.get(layer))
            .and_then(|levels| levels.get(turn))
            .copied()
            .unwrap_or(0)
    };
    if let Some(mut grouped) = grouped {
        let filaments = |order: &[usize]| -> Vec<u32> {
            order.iter().map(|tool| (tools[*tool] - 1) as u32).collect()
        };
        crate::grouping::set_orders(
            &settings,
            &mut grouped,
            (orders.iter().enumerate())
                .filter(|(index, _)| passes.anchor(*index) == *index)
                .map(|(_, order)| filaments(order))
                .collect(),
        )?;
        watch.grouped(&grouped);
    }
    // On a printer that groups filaments onto nozzles of different kinds
    // (PrintConfig.cpp `support_different_extruders`: the H2S, P2S, H2D,
    // H2C, X2D), the filaments the first layer does not print are loaded and
    // purged into the tower ahead of it, those of an extruder together and
    // those of the one it starts on last (ToolOrdering.cpp
    // `apply_preload_all_filaments`; `watch` has been told of it above). On
    // every other printer the reference does nothing with the setting.
    if settings.flag("preload_all_filaments")? == Some(true)
        && tower_on
        && sequence.is_none()
        && groups_onto_nozzles(&settings)
        && let Some(first) = orders.first_mut()
    {
        let filament = |tool: &usize| (tools[*tool] - 1) as u32;
        let own: Vec<u32> = first.iter().map(filament).collect();
        let used: Vec<u32> = (0..tools.len()).map(|tool| filament(&tool)).collect();
        *first = edge_group::preload_first_layer_tool_order(&own, &used, |new| {
            nozzles.as_ref().map_or(0, |map| map.extruder(new as usize)) as i32
        })
        .into_iter()
        .filter_map(|new| used.iter().position(|own| *own == new))
        .collect();
    }
    // Each filament at the flow of the nozzle it landed on, from here on
    // (`crate::by_flow`): the prime tower and the G-code read it.
    let landed = (high_flow.as_ref().zip(nozzles.as_ref())).and_then(|(high_flow, map)| {
        let mut own = settings.clone();
        crate::by_flow::put_back(&mut own, &own_temperatures);
        let (changed, notes) = high_flow.landed(&own, map)?;
        own.overlay(&changed);
        Some((own, changed, notes))
    });
    let supported = each_with_own(objects.len(), &own, &instance_labels);
    let mut flow_settings = None;
    let settings = match landed {
        Some((mut own, mut changed, notes)) => {
            remarks.extend(notes);
            own_temperatures =
                crate::interface_temperature::apply(&mut own, &supported, &model, names)?.own;
            let notes = std::mem::take(&mut object_temperature.notes);
            object_temperature = crate::object_temperature::apply(
                &mut own,
                &mut own_temperatures,
                &valued,
                turns,
                &interface.filaments,
                names,
            )?;
            object_temperature.notes = notes;
            for key in own_temperatures.keys() {
                if let Some(value) = own.get(key) {
                    changed.insert(key.as_str(), value.clone());
                }
            }
            print = read(&own)?;
            let (x, y) = (tower_settings.x, tower_settings.y);
            tower_settings = TowerSettings::from_settings(&own, plate)?;
            (tower_settings.x, tower_settings.y) = (x, y);
            if tools.len() > 1 {
                tower_settings.several();
            }
            flow_settings = Some(changed);
            own
        }
        None => settings,
    };
    let tower_view = match flow_settings {
        Some(_) => crate::nozzle_process::tower_view(&settings, &tools)?,
        None => tower_view,
    };
    let tower_source: &Settings = tower_view.as_ref().unwrap_or(&settings);
    // What the profile asks of the order and is not followed.
    let mut order_notes: Vec<String> = Vec::new();
    let plate_pattern = (plate_stages.infill.unsupported_pattern.as_ref())
        .map(|pattern| format!("sparse_infill_pattern \"{pattern}\": grid is used in its place"));
    order_notes.extend(size_notes);
    remarks.extend(laying_remarks);
    if thin_first_layer {
        let on_bed = (support_filament.first().into_iter().flatten())
            .copied()
            .collect();
        remarks.extend(beds.notes(&settings, &on_bed, first_layer_height, names)?);
    }
    remarks.extend(beds.left_out_notes(&settings, names)?);
    order_notes.extend(tower_moved);
    order_notes.extend(quality_notes);
    order_notes.extend(crate::unfollowed::notes(&settings));
    order_notes.extend(crate::unfollowed::even_notes(&settings, &tools));
    order_notes.extend(crate::object_values::notes(
        &valued,
        (print.even).is_some_and(|even| !even.by_object && tools.len() == 1),
        names,
    )?);
    order_notes.append(&mut object_temperature.notes);
    // The plate's own word counts where an object sets nothing itself.
    let plain = (own.len() < objects.len().max(1)).then_some(&[][..]);
    order_notes.extend(crate::unfollowed::stabilizer_notes(
        &settings,
        (plain.into_iter()).chain(own.iter().map(|object| &object.settings[..])),
    ));
    order_notes.extend(edge_config::bambu::without_counterpart(
        &settings,
        tools.len(),
    ));
    // What another filament than the first asks for and is not done; the
    // first's notes are the plate's own (`Sliced::notes`).
    for filament in tools.iter().filter(|filament| **filament > 1) {
        for note in PrintSettings::for_filament(&settings, filament - 1)?.unsupported {
            if !print.unsupported.contains(&note) && !order_notes.contains(&note) {
                order_notes.push(note);
            }
        }
    }
    order_notes.extend(crate::spiral::object_notes(
        &settings,
        own.iter().map(|object| {
            let set = (object.settings.iter())
                .chain(
                    object
                        .volumes
                        .iter()
                        .flat_map(|volume| volume.settings.iter()),
                )
                .chain(object.ranges.iter().flat_map(|range| range.settings.iter()))
                .collect();
            (object.name.as_str(), set)
        }),
    )?);
    regions.note_nozzles(&settings, &keys, &mut own_set);
    order_notes.extend(crate::regions::unfollowed(&own_set));
    // What a region's own settings ask of its walls and fill that is not
    // done, said once.
    for (key, own) in keys.iter().zip(&stages) {
        if regions.own(*key).is_none() {
            continue;
        }
        let pattern = (own.infill.unsupported_pattern.as_ref()).map(|pattern| {
            format!("sparse_infill_pattern \"{pattern}\": grid is used in its place")
        });
        let said = (own.infill.unsupported.iter().cloned()).chain(pattern);
        for note in said {
            let plate_says = order_notes.contains(&note)
                || plate_stages.infill.unsupported.contains(&note)
                || Some(&note) == plate_pattern.as_ref();
            if !plate_says {
                order_notes.push(note);
            }
        }
    }
    // A smooth timelapse is photographed before the head wipes on the prime
    // tower, which stands on every layer for it, in one filament as well
    // (Print.cpp `has_wipe_tower`, ToolOrdering.cpp
    // `fill_wipe_tower_partitions`): but not in vase mode, whose outline goes
    // up without a stop, nor where the printer has no G-code to take one.
    if tower_settings.enabled
        && !tower_on
        && matches!(settings.unnoted("timelapse_type"), Some(Value::One(kind)) if kind == "1")
    {
        order_notes.push(
            "timelapse_type \"1\": no prime tower is printed for the photos of a print in one filament \
             in vase mode, or by a printer without time_lapse_gcode"
                .to_owned(),
        );
    }
    let printed: Vec<usize> = tools.iter().map(|tool| tool - 1).collect();
    order_notes.extend(edge_gcode::tower_cool::notes(
        &settings, &printed, tower_on,
    )?);
    if tools.len() > 1
        && let Some(kind) = settings.text("toolchange_ordering")
        && kind != "default"
        && kind != "cyclic"
    {
        order_notes.push(format!(
            "toolchange_ordering \"{kind}\": not an order this engine knows; tools are taken in \
             the default one, that wastes least"
        ));
    }
    // Layers all of which is laid with a slab further up, on every object:
    // the file has no such layer, and the tower stands on none (GCode.cpp
    // `collect_layers_to_print`, `is_adaptive_merged_out`).
    let mut in_slabs: Vec<bool> = (0..layers.len())
        .map(|index| {
            !ground.is_empty()
                && !layers[index].regions.is_empty()
                && !(0..used.len()).any(|slot| on_layer(slot, index))
                && supports.get(index).is_none_or(Vec::is_empty)
        })
        .collect();
    // Unless a nozzle would then lay the tower's next layer higher than it
    // can: the one in hand, or one that is changed to on that layer (a finer
    // one's part that begins further up). That one goes on with the tower on
    // each of them. The reference means to put the tower on the first such
    // layer where the finest nozzle could not lay the two as one, but writes
    // nothing there (ToolOrdering.cpp `fill_wipe_tower_partitions`: the
    // layer has no filament), so the tower's next layer hangs over a gap.
    if tower_on && in_slabs.contains(&true) {
        let mut last: Option<usize> = None;
        let mut held: Option<usize> = None;
        for index in 0..in_slabs.len() {
            let order = orders.get(index).map_or(&[][..], Vec::as_slice);
            if in_slabs[index] {
                continue;
            }
            if let Some(below) = last.filter(|below| below + 1 < index) {
                let gap = heights.top_of(index) - heights.top_of(below);
                for tool in held.iter().chain(order) {
                    if gap > crate::nozzle_process::highest_layer(&settings, tools[*tool])? + 1e-6 {
                        in_slabs[below + 1..index].fill(false);
                    }
                }
            }
            held = order.last().copied().or(held);
            last = Some(index);
        }
    }
    // Tool changes on each layer: every switch, counting one at the
    // start of a layer that begins with a tool not in hand.
    let mut changes = vec![0usize; layers.len()];
    // And for each, how the filament put away is rammed on the tower and
    // what the new one lays down there.
    let mut rams: Vec<Vec<edge_tower::Change>> = vec![Vec::new(); layers.len()];
    // Whether each is made with the layer's own top still to lay
    // (`crate::sublayers`): nothing of the layer's whole height may be laid
    // then, so that nothing is flushed into it.
    let mut early: Vec<Vec<bool>> = vec![Vec::new(); layers.len()];
    // And whether it is made for one of the thinner layers, the last of them,
    // whose top is the layer's, too.
    let mut for_thinner: Vec<Vec<bool>> = vec![Vec::new(); layers.len()];
    let lays_thinner = |layer: usize, tool: usize, level: i64| {
        rises.iter().any(|(slot, own)| {
            tool_of[*slot] == tool
                && asks.contains(&(*slot, layer))
                && (own.get(layer).copied().flatten())
                    .is_some_and(|rise| crate::sublayers::level(Some(rise)) == level)
        })
    };
    let mut held = orders.first().and_then(|order| order.first().copied());
    for (index, order) in orders.iter().enumerate() {
        for (turn, filament) in order.iter().enumerate() {
            if Some(*filament) != held {
                changes[index] += 1;
                let level = level_at(index, turn);
                early[index].push(level != 0);
                for_thinner[index].push(lays_thinner(index, *filament, level));
                rams[index].push(edge_tower::Change {
                    ram: held.and_then(|old| {
                        tower_settings
                            .ramming
                            .get(tools[old] - 1)
                            .copied()
                            .flatten()
                    }),
                    // On two nozzles from the matrix of the nozzle the new
                    // filament prints from, where the project carries one
                    // to each.
                    volume: match held {
                        Some(old) => {
                            let new = tools[*filament] - 1;
                            let nozzle = nozzles.as_ref().map_or(0, |map| map.extruder(new));
                            tower_settings.wipe_volume_on(tools[old] - 1, new, nozzle)
                        }
                        None => tower_settings.prime_volume,
                    },
                    filament: tools[*filament] - 1,
                    old: held.map(|old| tools[old] - 1),
                });
                held = Some(*filament);
            }
        }
    }
    // What of the changes goes into supports instead, those that name no
    // filament laid in the one flushed into them.
    let group_settings: Vec<Arc<Settings>> = (layering.groups.iter())
        .map(|group| Arc::clone(&group.settings))
        .collect();
    if let (Some(reach), Some(map), Some(mut leans)) = (&reach, &nozzles, support_leans_before) {
        let mut off: Vec<BTreeSet<usize>> = (0..reach.nozzles())
            .map(|nozzle| {
                (tools.iter().copied())
                    .filter(|filament| map.extruder(filament - 1) != nozzle)
                    .collect()
            })
            .collect();
        crate::support_filaments::settle_reach(
            &mut support_filament.clone(),
            &mut leans,
            &supports,
            &support_owner,
            &mut off,
            &laying,
            &last,
            false,
            &|nozzle, layer, line| reach.lays(nozzle, line, heights.top_of(layer)),
            &|index| orders[index].iter().map(|tool| tools[*tool]).collect(),
        );
        for (layer, asked) in support_filament.iter().enumerate() {
            for (at, _) in asked.iter().enumerate().filter(|(_, own)| **own == 0) {
                support_leans[layer][at] = leans[layer][at].take();
            }
        }
    }
    let mut support_tools = crate::support_filaments::Tools::new(
        &supports,
        (support_group.clone(), support_owner.clone()),
        support_filament.clone(),
        support_leans.clone(),
        &settings,
        &group_settings,
    )?;
    // The filaments, from 0, that lay what is as thick as its layer.
    let on_top = |layer: usize| -> Vec<usize> {
        (orders[layer].iter().enumerate())
            .filter(|(turn, _)| level_at(layer, *turn) == 0)
            .map(|(_, tool)| tools[*tool] - 1)
            .collect()
    };
    let mut flushes = crate::flush_into_support::plan(
        &settings,
        &tower_settings,
        nozzles.as_ref(),
        &passes,
        &heights,
        &rafts,
        &own,
        &crate::flush_into_support::print_objects(&objects, &instance_labels),
        &middles,
        &supports,
        &support_group,
        &support_filament,
        &support_leans,
        &support_woven,
        &layering.group_of,
        &mut rams,
        &early,
        orders
            .iter()
            .flatten()
            .next()
            .map(|tool| tools[*tool] - 1)
            .filter(|_| sequence.is_none()),
        pieces.as_mut(),
        &on_top,
    )?;
    let support_order = |layer: usize| -> Vec<usize> {
        (on_top(passes.anchor(layer)).into_iter())
            .map(|filament| filament + 1)
            .collect()
    };
    if let (Some(state), Some(primes)) = (&prime_state, &mut primes) {
        support_tools.settle(&supports, &support_order, &|_, _| Default::default());
        let alike = crate::flush_into_support::print_objects(&objects, &instance_labels);
        let whose: Vec<Vec<usize>> = (supports.iter().enumerate())
            .map(|(layer, lines)| {
                let owners = support_owner.get(layer);
                (0..lines.len())
                    .map(|line| owners.and_then(|own| own.get(line)).copied().unwrap_or(0))
                    .collect()
            })
            .collect();
        let object_of = |copy: usize| alike.get(copy).copied().unwrap_or(0);
        let bodies =
            crate::prime_into_model::bodies(&settings, &own, &alike, &supports, &|layer, line| {
                let group = (support_group.get(layer).and_then(|own| own.get(line))).copied();
                let lean = (support_leans.get(layer).and_then(|own| own.get(line)))
                    .is_some_and(Option::is_some);
                let woven = (support_woven.get(layer).and_then(|own| own.get(line)))
                    .is_some_and(|woven| *woven);
                let may = support_filament[layer][line] == 0
                    && !lean
                    && !woven
                    && crate::flush_into_support::over_raft(
                        &rafts,
                        &heights,
                        layer,
                        group.unwrap_or(0),
                    );
                (whose[layer][line], support_tools.laid_in(layer, line), may)
            })?;
        let props: Vec<Vec<(usize, usize)>> = (whose.iter().enumerate())
            .map(|(layer, own)| {
                let all: BTreeSet<(usize, usize)> = (own.iter().enumerate())
                    .map(|(line, copy)| (*copy, support_tools.laid_in(layer, line)))
                    .filter(|(_, filament)| *filament > 0)
                    .map(|(copy, filament)| (copy, filament - 1))
                    .collect();
                all.into_iter().collect()
            })
            .collect();
        // The copies as they print, in the project's order where asked.
        let visits: Vec<usize> = match settings.text("print_order") {
            Some("as_obj_list") => copies_at.clone(),
            _ => {
                let points: Vec<[f64; 2]> = (copies_at.iter())
                    .map(|at| {
                        (object_middles.get(*at)).map_or([0.0; 2], |own| own.map(|c| c as f64))
                    })
                    .collect();
                (edge_extrusion::chain_points(&points, None).into_iter())
                    .map(|at| copies_at[at])
                    .collect()
            }
        };
        let visits = match visits.is_empty() {
            true => (0..objects.len().max(1)).collect(),
            false => visits,
        };
        let own_heat: Vec<bool> = (0..alike.len().max(1))
            .map(|copy| {
                let theirs = own.iter().find(|own| own.object == copy);
                theirs
                    .and_then(|own| {
                        (own.settings.iter()).find(|(key, _)| key == "obj_nozzle_temperature_delta")
                    })
                    .and_then(|(_, value)| value.trim().parse::<f64>().ok())
                    .is_some_and(|delta| delta != 0.0)
            })
            .collect();
        let mut of_region = BTreeMap::new();
        for key in primes.orders.keys() {
            let set = regions
                .own(*key)
                .map_or(&settings, |region| &*region.settings);
            let shells = ["top_shell_layers", "bottom_shell_layers"]
                .iter()
                .map(|key| Ok(set.integer(key)?.unwrap_or(1) > 0))
                .collect::<Result<Vec<bool>, Failure>>()?;
            of_region.insert(
                *key,
                (
                    regions.features(*key).outer_wall().saturating_sub(1),
                    set.float("print_flow_ratio")?.unwrap_or(1.0),
                    shells.iter().all(|some| *some),
                ),
            );
        }
        let primed = crate::prime_into_model::plan(
            state,
            &crate::prime_into_model::Plate {
                settings: &settings,
                used: &used,
                walls_by: &walls_by,
                fills_by: &fills_by,
                outlines: &|layer| &layers[layer].regions,
                region: &|key| of_region[&key],
                // Thinner layers, and layers of several heights in one pass,
                // change tools on their own.
                order: &|layer| {
                    let apart = passes.members(passes.anchor(layer)).len() > 1
                        || (rises
                            .values()
                            .any(|own| own.get(layer).is_some_and(Option::is_some)));
                    if apart { Vec::new() } else { on_top(layer) }
                },
                mixes: &|layer| mixes.values().any(|own| layer < own.len()),
                bodies: &bodies,
                props: &props,
                visits: &visits,
                alike: &alike,
                own_heat: &own_heat,
            },
            primes,
        )?;
        if primed.missed > 0 {
            warnings.push((
                0,
                Warning::ShortPrimes {
                    changes: primed.changes,
                    missed: primed.missed,
                    excluded: primed.excluded,
                },
            ));
        }
        let whose = (whose.into_iter())
            .map(|own| own.into_iter().map(object_of).collect())
            .collect();
        flushes = crate::flush_into_support::Flushes::primed(primed.taken, whose);
    }
    support_tools.settle(&supports, &support_order, &|layer, line| {
        flushes.taken(passes.anchor(layer), layer, line)
    });
    // On Bambu's tower a filament changed to for a thinner layer is not
    // primed: the printer's change G-code flushes it (GCode.cpp
    // `emit_local_z_unplanned_toolchange`), and the layer's visit to the tower
    // comes after (Print.cpp `_make_wipe_tower`, `set_last_layer_start_tool`).
    // One that is flushed into the print is made on the tower all the same:
    // that tells the G-code what is left to flush.
    let aside: Vec<Vec<bool>> = (for_thinner.into_iter().enumerate())
        .map(|(layer, own)| {
            let left = flushes.left.get(layer);
            (own.into_iter().enumerate())
                .map(|(nth, thinner)| {
                    thinner
                        && tower_settings.bambu_tower
                        && tower_settings.enabled
                        && left.is_none_or(|left| left.get(nth).copied().flatten().is_none())
                })
                .collect()
        })
        .collect();
    // The changes made on the tower, and the filament in hand as it is come
    // to where others were made before.
    let mut in_hand: Vec<Option<usize>> = vec![None; layers.len()];
    for (layer, own) in aside
        .iter()
        .enumerate()
        .filter(|(_, own)| own.contains(&true))
    {
        let mut each = own.iter();
        rams[layer].retain(|_| each.next() != Some(&true));
        in_hand[layer] = match rams[layer].first() {
            Some(change) => change.old,
            None => (orders[layer].iter().enumerate())
                .find(|(turn, _)| level_at(layer, *turn) == 0)
                .map(|(_, tool)| tools[*tool] - 1),
        };
    }
    // Bambu's tower (WipeTower.cpp) is planned and laid by edge-tower's
    // `type1` and written as its visits; the other by `plan_changes`.
    let mut bambu_visits: Vec<Vec<edge_gcode::TowerVisit>> = Vec::new();
    let mut flushes_zeroed = false;
    // The tower as it is laid: of the nozzle size the filaments print from
    // (`tower_view`), where it stands.
    let laid_settings = match &tower_view {
        Some(view) => {
            let mut own = TowerSettings::from_settings(view, plate)?;
            (own.x, own.y) = (tower_settings.x, tower_settings.y);
            own.filament_nozzles = crate::nozzle_process::tower_nozzles(&settings)?;
            if tools.len() > 1 {
                own.several();
            }
            own
        }
        None => tower_settings.clone(),
    };
    tower_settings = laid_settings;
    // Its speeds are the ones the first filament's nozzle prints with
    // (WipeTower2.cpp's constructor, `initial_tool`; Bambu's reads its own).
    if tower_settings.enabled
        && !tower_settings.bambu_tower
        && let Some(first) = orders.first().and_then(|order| order.first())
    {
        let own = edge_config::variants::process_for(tower_source, tools[*first] - 1);
        let started = TowerSettings::from_settings(&own, plate)?;
        tower_settings.first_layer_speed = started.first_layer_speed;
        tower_settings.infill_speed = started.infill_speed;
    }
    let bambus = tower_settings.bambu_tower && tower_settings.enabled;
    let tops: Vec<f64> = (0..layers.len())
        .map(|index| heights.top_of(index))
        .collect();
    // The layers the tower is on: those of an object or of a raft up to
    // the last change, any other that changes filament, and what more it
    // takes for none of its layers to be too thick (ToolOrdering.cpp
    // `fill_wipe_tower_partitions`).
    let under = rafts.iter().map(|raft| raft.layers).max().unwrap_or(0);
    let last = rams.iter().rposition(|changes| !changes.is_empty());
    // Bambu's stands under every photo of a smooth timelapse, to the top,
    // the other in a print in one filament, and either is on every layer
    // whose time its loops are to fill.
    let timed = tower_on && tower_settings.time_loops.is_some();
    let photographed = (bambus || tower_settings.smooth && last.is_none())
        && settings.text("timelapse_type") == Some("1");
    if tower_settings.smooth && !bambus && last.is_some_and(|last| last + 1 < layers.len()) {
        order_notes.push(
            "timelapse_type \"1\": the prime tower ends at the last change of filament; the photos \
             above it are taken with none to wipe on"
                .to_owned(),
        );
    }
    let last = if timed || photographed {
        (last.is_some() || tower_on).then(|| layers.len() - 1)
    } else {
        last
    };
    // Of the layers printed in one pass only the lowest, where their changes
    // are made, has one.
    let mut on: Vec<(f64, bool)> = (tops.iter().enumerate())
        .map(|(index, top)| {
            // An object is there where it has walls or fill (`has_object`):
            // a tip too fine for a line has neither, and a layer of tower
            // for it would only make the next one thin, and with it the
            // whole tower deep.
            let lays = !ground.is_empty() || (0..used.len()).any(|slot| on_layer(slot, index));
            let printed = index < under
                || !(layers[index].regions.is_empty() || in_slabs[index]) && lays
                || !rams[index].is_empty();
            let begins = passes.anchor(index) == index;
            (*top, Some(index) <= last && begins && printed)
        })
        .collect();
    let up_to = last.map_or(0, |last| last + 1);
    ladder.close_gaps(&mut on[..up_to], |index| {
        passes.anchor(index) == index && !in_slabs[index]
    });
    let stands = ladder.stands(&on);
    if mixed_tower.is_some() {
        // Print.cpp `mixed_layering_extra_tool_changes`,
        // `warn_mixed_layering`.
        let extra: usize = (rams.iter().zip(&stands))
            .filter(|(_, stand)| **stand == edge_tower::Stand::Joins)
            .map(|(changes, _)| changes.len())
            .sum();
        if passes.sharing() > 0 {
            let mut left = match extra {
                0 => String::new(),
                1 => " 1 tool change could not be shared.".to_owned(),
                _ => format!(" {extra} tool changes could not be shared."),
            };
            if extra > 0 && passes.crowded {
                left.push_str(
                    " Some objects stand too close to each other or to the prime tower to \
                     share them.",
                );
            }
            if let Some(note) = pass_note.as_mut() {
                note.push_str(&left);
            }
        } else if extra > 0 {
            let all: usize = rams.iter().map(Vec::len).sum();
            let apart = match passes.crowded {
                true => format!(
                    " Objects at least {} mm apart from each other and from the prime tower \
                     would share them.",
                    crate::shared_pass::clearance(&settings)?
                ),
                false => String::new(),
            };
            order_notes.push(format!(
                "The objects have different layer heights, so they cannot share their tool \
                 changes. This plate needs {extra} extra tool changes ({all} in all), which \
                 add purging and make the prime tower larger.{apart}"
            ));
        }
    }
    // A tower that came out larger than its estimate, and hangs over the bed
    // for it, is planned again where it fits (`edge_tower::relocate_laid`).
    // Not where passes are shared, which were settled by its distance from
    // the objects.
    let may_go = print.bed.filter(|_| tower_on && passes.sharing() == 0);
    let refit = |tower: &edge_tower::Tower,
                 at: &TowerSettings|
     -> Result<Option<edge_tower::Moved>, Failure> {
        let Some(bed) = may_go else {
            return Ok(None);
        };
        let meshes: Vec<&Mesh> = if objects.is_empty() {
            bodies.iter().map(|body| &body.solid).collect()
        } else {
            objects.iter().collect()
        };
        let obstacles = || {
            let mut obstacles = tower_obstacles(&settings, &meshes, &own)?;
            // The supports stand by now.
            for path in supports.first().into_iter().flatten() {
                let hull = edge_geom::convex_hull(path.points.iter().copied());
                let grown = edge_clip::offset(
                    &[ExPolygon {
                        contour: hull,
                        holes: Vec::new(),
                    }],
                    scaled(1.0),
                    edge_clip::Join::MITER,
                )?;
                obstacles.extend(grown.into_iter().map(|region| region.contour));
            }
            Ok(obstacles)
        };
        let skirt = crate::model::arrange::skirt_reach(&settings);
        // Not onto an object: the print is refused then, as off the bed.
        let moved = edge_tower::relocate_laid(&settings, at, tower, bed, skirt, obstacles)?
            .filter(|moved| !moved.onto_objects);
        // Nor onto ground the printer keeps clear.
        if let (Some(moved), Some([a, b, c, d])) = (moved, tower.footprint) {
            let (x, y) = (moved.x - at.x, moved.y - at.y);
            let corners = [(a, b), (c, b), (c, d), (a, d)];
            let points = corners.map(|(right, back)| Point2::from_mm(right + x, back + y));
            if crate::excluded::meets(
                &settings,
                Polygon {
                    points: points.to_vec(),
                },
            )? {
                return Ok(None);
            }
        }
        Ok(moved)
    };
    let refitted;
    let mut tower = if bambus {
        let start = (orders.first())
            .and_then(|order| order.first())
            .map_or(0, |filament| tools[*filament] - 1);
        // Flushed into the tower, what of each change is not flushed into
        // the print, less what the printer pushes out to tell the new
        // filament has come (Print.cpp `_make_wipe_tower`: `grab_length` at
        // 2.4 mm³ a mm).
        let into_tower: Option<Vec<Vec<f32>>> = tower_settings.flush_into_tower.then(|| {
            let grab = (settings.floats("grab_length").ok().flatten())
                .and_then(|all| all.first().copied().flatten())
                .unwrap_or(0.0) as f32;
            (rams.iter().enumerate())
                .map(|(pass, changes)| {
                    let made = |nth: &usize| {
                        !(aside.get(pass).and_then(|own| own.get(*nth))).is_some_and(|own| *own)
                    };
                    let place: Vec<usize> = (0..).filter(made).take(changes.len()).collect();
                    (changes.iter())
                        .filter_map(|change| {
                            let whole = tower_settings.flushed_on(change.old?, change.filament, 0);
                            Some(whole.unwrap_or(0.0))
                        })
                        .enumerate()
                        .map(|(nth, whole)| {
                            let left = (flushes.left.get(pass))
                                .and_then(|left| left.get(place[nth]).copied().flatten())
                                .map_or(whole, |left| left as f32);
                            (left - grab * 2.4).max(0.0)
                        })
                        .collect()
                })
                .collect()
        });
        // A nozzle that lays a slab on the bed, or a first layer sized for
        // it, has the tower laid in slabs too, as has a printer whose one
        // extruder prints from rack nozzles of two sizes (Print.cpp
        // `slab_tower`).
        let laying = match raised_first_layer || !beds.slabs.is_empty() || rack_of_two_sizes {
            true => {
                let all: Vec<usize> = (1..=tower_settings.filaments).collect();
                crate::nozzle_process::layings(&settings, &on_plate, &all, layer_height)?
            }
            false => None,
        };
        let slabs = match &laying {
            Some(laying) => {
                if crate::bambu_tower::merges(&settings) {
                    thin_tower = None;
                }
                crate::bambu_tower::check_slabs(&settings, laying, &tools, layer_height, names)?;
                let beside = layers
                    .first()
                    .is_some_and(|first| !first.regions.is_empty())
                    || supports.first().is_some_and(|first| !first.is_empty())
                    || under > 0;
                Some(crate::bambu_tower::slabs(
                    laying,
                    layer_height,
                    beside && in_slabs.first() != Some(&true),
                ))
            }
            None => None,
        };
        let lay = |at: &TowerSettings| {
            crate::bambu_tower::plan(
                tower_source,
                plate,
                at,
                &rams,
                &in_hand,
                &tops,
                &stands,
                start,
                nozzles.as_ref(),
                into_tower.as_deref(),
                slabs.clone(),
            )
        };
        let mut laid = lay(&tower_settings)?;
        refitted = refit(&laid.tower, &tower_settings)?;
        if let Some(moved) = refitted {
            (tower_settings.x, tower_settings.y) = (moved.x, moved.y);
            laid = lay(&tower_settings)?;
        }
        flushes_zeroed = into_tower.is_some()
            && (settings.text("printer_model"))
                .is_some_and(edge_tower::flush_into_tower_experimental);
        if into_tower.is_some() {
            order_notes.extend(large_flush_tower(&laid.tower, &print.bed_outline));
        }
        bambu_visits = laid.visits;
        for ((visits, left), aside) in (bambu_visits.iter_mut().zip(&flushes.left)).zip(&aside) {
            let changing = visits.iter_mut().filter(|visit| visit.tool_change);
            let left = (left.iter().zip(aside)).filter(|(_, aside)| !**aside);
            for (visit, (left, _)) in changing.zip(left) {
                visit.flush = *left;
            }
        }
        laid.tower
    } else {
        let lay = |at: &TowerSettings| {
            if (stands[..up_to].iter()).all(|stand| *stand == edge_tower::Stand::Own)
                && mixed_tower.is_none()
            {
                edge_tower::plan_changes(&rams, &heights.all(), at)
            } else {
                edge_tower::plan_standing(&rams, &tops, &stands, at)
            }
        };
        let mut laid = lay(&tower_settings)?;
        refitted = refit(&laid, &tower_settings)?;
        if let Some(moved) = refitted {
            (tower_settings.x, tower_settings.y) = (moved.x, moved.y);
            laid = lay(&tower_settings)?;
        }
        laid
    };
    if let Some(moved) = refitted {
        order_notes.push(format!(
            "wipe_tower_x, wipe_tower_y: the prime tower came out larger than was reckoned and \
             no longer fits where it was; it is moved to {:.3} x {:.3}",
            moved.x, moved.y,
        ));
        tower_moved_to = Some((plate, moved.x, moved.y));
    }
    order_notes.extend(thin_tower);
    order_notes.extend(pass_note);
    // Every filament primed along the front of the bed before the first
    // layer, in their numbers' order but for the one the print starts with,
    // which comes last (ToolOrdering.cpp `initialize_layers`,
    // `prime_multi_material`); not on Bambu's tower, nor on a copy's own.
    if tower.footprint.is_some()
        && !bambus
        && sequence.is_none()
        && settings.flag("single_extruder_multi_material_priming")? == Some(true)
        && let Some(starts) = orders.iter().flatten().next()
    {
        let starts = tools[*starts] - 1;
        let used: std::collections::BTreeSet<usize> = (orders.iter().flatten())
            .map(|tool| tools[*tool] - 1)
            .filter(|tool| *tool != starts)
            .collect();
        let order: Vec<usize> = used.into_iter().chain([starts]).collect();
        let bed = print.bed_outline.clone();
        tower.primed = edge_tower::priming(&tower_settings, &order, heights.all()[0], &bed)?;
    }
    // And by what the tower lays, layer by layer (Print.cpp
    // `validate_compacted_wipe_tower_clearance`).
    if let Some(clearance) = &clearance {
        let tops: Vec<f64> = (0..layers.len())
            .map(|index| heights.top_of(index))
            .collect();
        if !edge_tower::tower_clears(clearance, &tower, &tops, &clearance_objects)? {
            return Err(edge_tower::CLEARANCE_ERROR.into());
        }
    }
    // The last filament's final purge goes down onto the tower to ram it
    // only where the print leaves the toolhead room there; otherwise it is
    // unloaded where the nozzle is, at the print's height (Print.cpp
    // `select_final_purge_variant`, `final_purge_drop_clearance_ok`).
    if let Some(index) = tower.layers.iter().position(|layer| {
        layer
            .final_purge
            .as_ref()
            .is_some_and(|purge| purge.ram.is_some())
    }) {
        let purge = tower.layers[index]
            .final_purge
            .as_ref()
            .map(|purge| purge.height);
        let below = tower.layers[index]
            .z
            .unwrap_or_else(|| heights.top_of(index));
        let purge_z = below + purge.unwrap_or(0.0);
        let clears = {
            let clearance = edge_tower::Clearance::from_settings(&settings)?;
            let objects = if clearance_objects.is_empty() {
                object_outlines()
            } else {
                clearance_objects.clone()
            };
            edge_tower::purge_drop_clears(&clearance, &tower, purge_z, &objects)?
        };
        if !clears && let Some(purge) = tower.layers[index].final_purge.as_mut() {
            purge.ram = None;
        }
    }
    // What was flushed into walls and fill prints as a region of its own,
    // in the filament flushed out of the way, ahead of the rest of it; what
    // is left without its filament after the rest of the layer's last.
    // Which of them a slot is.
    let mut goes: Vec<std::cmp::Ordering> = vec![std::cmp::Ordering::Equal; used.len()];
    let moved = (pieces.as_ref().or(primes.as_ref())).map_or_else(Vec::new, |pieces| {
        pieces.moved(&|layer| on_top(passes.anchor(layer)))
    });
    if !moved.is_empty() {
        if shares.is_empty() {
            shares.push(layers.iter().map(|layer| layer.regions.clone()).collect());
        }
        let mut sets: BTreeMap<_, BTreeMap<usize, Vec<_>>> = BTreeMap::new();
        for own in &moved {
            (sets
                .entry((!own.first, own.slot, own.filament))
                .or_default())
            .entry(own.layer)
            .or_default()
            .push(own);
        }
        for ((after, slot, filament), by_layer) in sets {
            goes.push(match after {
                true => std::cmp::Ordering::Greater,
                false => std::cmp::Ordering::Less,
            });
            keys.push(keys[slot]);
            used.push(filament + 1);
            tool_of.push(tools.binary_search(&(filament + 1)).unwrap_or(0));
            shares.push(vec![Vec::new(); layers.len()]);
            stages.push(stages[slot].clone());
            surfaces_by.push(vec![Vec::new(); layers.len()]);
            if let Some(under) = ground.get(slot).cloned() {
                ground.push(under);
            }
            let mut walls = vec![Perimeters::default(); layers.len()];
            let mut fills: Vec<Vec<ExtrusionPath>> = vec![Vec::new(); layers.len()];
            let mut profiles = vec![edge_contour::LayerProfiles::default(); layers.len()];
            for (layer, own) in by_layer {
                let from = contours.get(slot).map(|own| &own[layer]);
                (walls[layer], fills[layer], profiles[layer]) = crate::flush_into_objects::split(
                    &walls_by[slot][layer],
                    &fills_by[slot][layer],
                    from,
                    &own,
                    true,
                );
            }
            walls_by.push(walls);
            fills_by.push(fills);
            if !contours.is_empty() {
                contours.push(profiles);
            }
        }
        let mut gone: BTreeMap<(usize, usize), Vec<_>> = BTreeMap::new();
        for own in &moved {
            gone.entry((own.slot, own.layer)).or_default().push(own);
        }
        for ((slot, layer), own) in gone {
            let (walls, fills, profiles) = crate::flush_into_objects::split(
                &walls_by[slot][layer],
                &fills_by[slot][layer],
                contours.get(slot).map(|own| &own[layer]),
                &own,
                false,
            );
            (walls_by[slot][layer], fills_by[slot][layer]) = (walls, fills);
            if let Some(own) = contours.get_mut(slot) {
                own[layer] = profiles;
            }
        }
    }
    let prints_on = |slot: usize, index: usize| {
        !walls_by[slot][index].loops.is_empty() || !fills_by[slot][index].is_empty()
    };
    let tool_orders = orders;
    let orders: Vec<Vec<usize>> = (0..tool_orders.len())
        .map(|index| {
            // A pass's tools, on each of its layers they print on.
            let alone = passes.members(passes.anchor(index)).len() == 1;
            let order = &tool_orders[passes.anchor(index)];
            let mut turns: Vec<usize> = (order.iter().enumerate())
                .flat_map(|(turn, tool)| {
                    let level = level_at(index, turn);
                    let mut mine: Vec<usize> = (0..used.len())
                        .filter(|slot| tool_of[*slot] == *tool)
                        .filter(|slot| level_of(*slot, index) == level)
                        .collect();
                    mine.sort_by_key(|slot| goes[*slot]);
                    let mut printing: Vec<usize> = (mine.iter().copied())
                        .filter(|filament| index < layers.len() && prints_on(*filament, index))
                        .collect();
                    // One that lays only supports there has its turn too, as
                    // has one that lays them after what is flushed into.
                    let lays_supports = support_tools.lays(index, tools[*tool], false);
                    if lays_supports
                        && !printing.is_empty()
                        && printing.iter().all(|slot| goes[*slot].is_lt())
                    {
                        printing.extend(mine.iter().find(|slot| goes[**slot].is_ge()));
                    }
                    if printing.is_empty() && !alone && !lays_supports {
                        Vec::new()
                    } else if printing.is_empty() {
                        mine.into_iter().take(1).collect()
                    } else {
                        printing
                    }
                })
                .collect();
            // Supports with nothing else on their layer of a pass.
            if turns.is_empty() && supports.get(index).is_some_and(|lines| !lines.is_empty()) {
                turns.extend(
                    (order.first()).and_then(|tool| tool_of.iter().position(|own| own == tool)),
                );
            }
            turns
        })
        .collect();

    let layer_by_layer = sequence.is_none();
    // The objects' places in the order the file labels their copies in.
    let mut labelled: Vec<usize> = (0..own_brims.len()).collect();
    if instance_labels.len() == labelled.len() {
        labelled.sort_by_key(|at| (instance_labels[*at].object, instance_labels[*at].copy));
    }
    let support_copy: Vec<Vec<usize>> = (support_owner.iter())
        .map(|lines| {
            let label = |place: &usize| labelled.iter().position(|own| own == place).unwrap_or(0);
            lines.iter().map(label).collect()
        })
        .collect();
    let by_nozzle = regions.by_nozzle();
    let owner = |at: Point2| match middles.is_empty() {
        true => 0,
        false => owner_of(&middles, at),
    };
    // Whose a support line is, told and not guessed from where it lies: one
    // may start nearer to another object than to its own.
    let held_up = |index: usize, line: usize| -> usize {
        let told = support_owner.get(index).and_then(|lines| lines.get(line));
        told.copied().unwrap_or(0).min(middles.len().max(1) - 1)
    };
    // The filaments that print something of a layer, in their order there,
    // and which objects each prints on. Of supports only those asked for in
    // a filament, printing object by object: any of the copy's own turns
    // lays the others.
    let prints_there = |index: usize| -> Vec<(usize, BTreeSet<usize>)> {
        let order = orders.get(index).map_or(&[][..], Vec::as_slice);
        // The support's: the turn that lays each line, and whose it is.
        let held: BTreeSet<(usize, usize)> =
            (supports.get(index).into_iter().flatten().enumerate())
                .filter(|(at, line)| {
                    layer_by_layer || (support_tools.suits(index, *at, line.role, 1)).is_none()
                })
                .map(|(at, _)| {
                    let filament = support_tools.laid_in(index, at);
                    let turn = order.iter().position(|slot| used[*slot] == filament);
                    (turn.unwrap_or(0), held_up(index, at))
                })
                .collect();
        (order.iter().enumerate())
            .map(|(turn, slot)| {
                let walls = walls_by[*slot].get(index).into_iter();
                let walls = walls.flat_map(|walls| &walls.loops);
                let fills = fills_by[*slot].get(index).into_iter().flatten();
                let mut on: BTreeSet<usize> = (walls)
                    .filter_map(|wall| wall.polygon.points.first())
                    .chain(fills.filter_map(|path| path.points.first()))
                    .map(|start| owner(*start))
                    .collect();
                on.extend((held.iter()).filter(|own| own.0 == turn).map(|own| own.1));
                (used[*slot], on)
            })
            .collect()
    };
    let with_towers = (own_towers.as_ref())
        .is_some_and(|plan| plan.towers.iter().any(|tower| tower.at.is_some()));
    // Printing object by object, what prints on each object's own layers, by
    // the plate's: on one of nothing but supports any that begins it.
    let printed_on: Vec<Vec<crate::by_object::Turns>> = match sequence.is_some() {
        true => {
            let mut on: Vec<Vec<crate::by_object::Turns>> =
                vec![vec![Default::default(); layers.len()]; middles.len().max(1)];
            for (index, turns) in (0..layers.len()).map(prints_there).enumerate() {
                for (filament, objects) in &turns {
                    // A brim in a filament chosen for it has its turn too.
                    let brims = (brims_in.iter().enumerate())
                        .filter(|(_, own)| with_towers && index == 0 && **own == Some(*filament))
                        .map(|(object, _)| object)
                        .filter(|object| !objects.contains(object) && *object < on.len());
                    let brims: Vec<usize> = brims.collect();
                    for object in objects.iter().chain(&brims) {
                        on[*object][index].tools.push(filament - 1);
                    }
                }
                for line in 0..supports.get(index).map_or(0, Vec::len) {
                    let own: &mut crate::by_object::Turns = &mut on[held_up(index, line)][index];
                    if own.tools.is_empty() {
                        own.any = true;
                        own.tools = turns.iter().map(|(filament, _)| filament - 1).collect();
                    }
                }
            }
            for (index, met) in kept_by_object {
                for (own, met) in on.iter_mut().zip(met) {
                    let own = &mut own[index];
                    own.kept = !own.any && crate::order::keep(&mut own.tools, met);
                }
            }
            on
        }
        false => Vec::new(),
    };
    // A tower that would stand in its copy's supports is placed anew, clear
    // of them, and the copies are put in order again.
    let mut sequence = sequence;
    if let (Some(plan), Some((asked, tower, mut wishes))) = (&mut own_towers, planned_by) {
        let place_of: Vec<Option<usize>> = (0..labelled.len())
            .map(|place| labelled.iter().position(|own| *own == place))
            .collect();
        let mut held: Vec<Vec<Vec<Point2>>> = vec![Vec::new(); wishes.len()];
        for line in supports.iter().flatten() {
            let copy = (line.points.first())
                .and_then(|at| place_of.get(owner(*at)).copied().flatten())
                .and_then(|copy| held.get_mut(copy));
            if let Some(own) = copy {
                own.push(line.points.clone());
            }
        }
        // Nor is it where it was planned if the model was moved to the middle
        // of the bed since.
        if plan.in_supports(&held, &mut wishes)? || centred.is_some() {
            let copies = as_copies(
                &copies_at,
                &instance_labels,
                &objects,
                &lifts,
                &object_middles,
                across,
            );
            *plan =
                crate::object_towers::plan(&asked, &tower, &copies, &wishes, first_layer_height)?;
            let towers = plan.outlines(copies.len());
            sequence = crate::sequential::validate(&asked, &copies, &towers, false)?
                .filter(|order| order.len() > 1);
        }
    }
    // The turns of each copy, in the order they are printed: they go by what
    // the one before ended with (`crate::by_object`).
    let places: Vec<usize> = (sequence.iter().flatten())
        .map(|label| labelled.get(*label).copied().unwrap_or(*label))
        .collect();
    let copy_turns: Vec<crate::object_towers::CopyTurns> = match printed_on.is_empty() {
        true => Vec::new(),
        false => {
            let copies: Vec<&[crate::by_object::Turns]> = (places.iter())
                .map(|place| printed_on.get(*place).map_or(&[][..], Vec::as_slice))
                .collect();
            let fixed = crate::order::Fixed::from_settings(
                &settings,
                (settings.texts("filament_diameter")).map_or(0, <[String]>::len),
                names,
            )?;
            // On the first layer of its tower a filament that washes out goes
            // first where there is one, so that it is not wiped on the bed
            // (ToolOrdering.cpp `ToolOrdering::reorder_extruders`).
            let soluble = settings.texts("filament_soluble").unwrap_or_default();
            let washes = |copy: usize, order: &[usize]| {
                let label = sequence.as_ref()?.get(copy)?;
                let mut towers = own_towers.iter().flat_map(|plan| &plan.towers);
                towers.find(|tower| tower.copy == *label && tower.at.is_some())?;
                let washes = |filament: &usize| {
                    (soluble.get(*filament)).is_some_and(|own| matches!(own.trim(), "1" | "true"))
                };
                order.iter().copied().find(washes)
            };
            let costs = crate::by_object::Costs {
                number: &|filament| names.of(filament + 1) as u32,
                change: &|old, new| match &nozzles {
                    Some(map) => {
                        tower_settings.change_cost_on(old, new, map.extruder(new), filament_count)
                    }
                    None => tower_settings.change_cost(old, new),
                },
            };
            crate::by_object::turns_of(&copies, &fixed, copy_begins, &washes, &costs)
        }
    };
    // The filament each object begins with there: its brim is cut for it.
    let begin_with: BTreeMap<usize, usize> = (places.iter().zip(&copy_turns))
        .filter(|_| by_nozzle)
        .filter_map(|(place, turns)| Some((*place, turns.first()?.1.first()? + 1)))
        .collect();
    // Each copy's own prime tower, as it is laid.
    let mut object_towers: Vec<crate::object_towers::ObjectTower> = Vec::new();
    let copy_named = |copy: usize| {
        (labelled.get(copy))
            .and_then(|place| instance_labels.get(*place))
            .map_or(String::new(), |label| label.name.clone())
    };
    let without = |copy: usize, why: crate::object_towers::Trouble| {
        let name = copy_named(copy);
        (0, crate::warnings::Warning::OwnTower { name, why })
    };
    if let Some(plan) = &own_towers {
        let said = plan.warnings.iter().cloned();
        warnings.extend(said.map(|(copy, why)| without(copy, why)));
        // Nor does the reference, which does not say so.
        if settings.flag("preload_all_filaments")? == Some(true) && groups_onto_nozzles(&settings) {
            order_notes.push(
                "preload_all_filaments: not done with a prime tower for each object; each \
                 filament is loaded where it is first printed"
                    .to_owned(),
            );
        }
    }
    let hindered = no_own_towers.map(crate::warnings::Warning::NoOwnTowers);
    warnings.extend(hindered.map(|warning| (0, warning)));
    if let Some(plan) = own_towers.as_ref().filter(|_| with_towers) {
        if !rises.is_empty() {
            let why = crate::object_towers::SUBLAYERS;
            warnings.push((0, crate::warnings::Warning::NoOwnTowers(why)));
        } else if raised_first_layer
            || !beds.slabs.is_empty()
            || rack_of_two_sizes
            || in_slabs.contains(&true)
        {
            order_notes.push(
                "prime_tower_per_object: not done yet beside what a larger nozzle lays in slabs \
                 of several layers; the objects print without prime towers"
                    .to_owned(),
            );
        } else {
            let mut towered = settings.clone();
            towered.insert("enable_prime_tower", edge_config::Value::One("1".into()));
            crate::nozzle_set::check_height(&towered, &tools, first_layer_height, true)?;
            crate::nozzle_set::check_height(&towered, &tools, layer_height, false)?;
            let view = crate::nozzle_process::tower_view(&towered, &tools)?;
            let source = view.as_ref().unwrap_or(&towered);
            let mut laid_by = TowerSettings::from_settings(source, plate)?;
            if view.is_some() {
                laid_by.filament_nozzles = crate::nozzle_process::tower_nozzles(&towered)?;
            }
            laid_by.several();
            crate::object_towers::settle(&mut laid_by, &mut order_notes);
            let ladder = tower_ladder(&settings, None)?;
            let laying = crate::object_towers::Laying {
                source,
                plate,
                tower: &laid_by,
                nozzles: nozzles.as_ref(),
                tops: &tops,
                ladder: &ladder,
                slot: &|filament| {
                    (used.iter())
                        .position(|own| *own == filament + 1)
                        .unwrap_or(0)
                },
            };
            for (label, turns) in sequence.iter().flatten().zip(copy_turns.iter().cloned()) {
                let placed = plan.towers.iter().find(|tower| tower.copy == *label);
                let Some((placed, at)) = placed.and_then(|own| Some((own, own.at?))) else {
                    continue;
                };
                let own = match crate::object_towers::lay(&laying, *label, at, turns) {
                    Ok(Some(own)) => own,
                    Ok(None) => continue,
                    Err(why) => {
                        let why = crate::object_towers::Trouble::NotLaid(why.to_string());
                        warnings.push(without(*label, why));
                        continue;
                    }
                };
                if let Some((ground, _)) = own.ground()
                    && !plan.takes(placed, &ground)?
                {
                    warnings.push(without(*label, crate::object_towers::Trouble::Larger));
                    continue;
                }
                let name = copy_named(*label);
                object_towers.push(crate::object_towers::ObjectTower { name, ..own });
            }
        }
    }

    // Skirt and brim, per layer, in the order they are printed.
    // The prime tower's ground, brim included: no brim is laid on it,
    // and the skirt goes round it.
    let square = |[min_x, min_y, max_x, max_y]: [f64; 4]| {
        [
            (min_x, min_y),
            (max_x, min_y),
            (max_x, max_y),
            (min_x, max_y),
        ]
        .map(|(x, y)| Point2::from_mm(x, y))
        .to_vec()
    };
    let outline = tower.outline.as_ref();
    let tower_ground: Vec<ExPolygon> = (tower.footprint.into_iter())
        .map(|ground| ExPolygon {
            contour: match outline {
                Some(outline) => outline.ground.clone(),
                None => Polygon {
                    points: square(ground),
                },
            },
            holes: Vec::new(),
        })
        .collect();
    let mut tower_corners = match outline {
        Some(outline) => outline.corners.points.clone(),
        None => match &tower.corners {
            Some(corners) => corners.points.clone(),
            None => tower.footprint.map_or(Vec::new(), square),
        },
    };
    // Nor where a purge runs in from outside it, also above the first layer,
    // where a skirt as tall as the print would stand in its way.
    tower_corners.extend(tower.run_ins.iter().flat_map(|side| &side.points));
    // Nor on the first layer of supports and rafts, nor off the bed.
    let mut taken = tower_ground.clone();
    // The copies' own towers likewise, each by itself.
    let mut own_corners: Vec<Vec<Point2>> = Vec::new();
    for own in &object_towers {
        let run_ins = &own.tower.run_ins;
        if let Some((ground, mut corners)) = own.ground() {
            corners
                .points
                .extend(run_ins.iter().flat_map(|side| &side.points));
            own_corners.push(corners.points);
            taken.extend(
                ([ground].into_iter().chain(run_ins.iter().cloned())).map(|contour| ExPolygon {
                    contour,
                    holes: Vec::new(),
                }),
            );
        }
    }
    taken.extend(tower.run_ins.iter().map(|side| ExPolygon {
        contour: side.clone(),
        holes: Vec::new(),
    }));
    if any_brim {
        taken.extend(crate::brim_ground::under_supports(
            &beds.supports_on(&supports, &|index| heights.top_of(index)),
            support_islands.first().map_or(&[], Vec::as_slice),
        )?);
        taken.extend(crate::brim_ground::off_the_bed(&settings)?);
    }
    if !brim_feet.is_empty() {
        let ground = outlines.first().copied().unwrap_or_default();
        let off = crate::brim_ground::off_the_bed(&settings)?;
        let reached = crate::beside::brim_fins_reach(&brim_feet, ground, &off, &tower_ground)?;
        warnings.extend(reached);
    }
    // Each object's brim goes with the first filament that prints the
    // object on the first layer (GCode.cpp `process_layer`, on the first
    // visit to it), or with the one chosen for it, in that one's turn,
    // whole, and are not shared out by the walls
    // (GCode.cpp `generate_object_brim`). A line is the object's it goes
    // round. Not as the reference where brims of objects with different
    // filaments run together: it lays each object's own over the other's,
    // and here the ground is shared.
    let bounds = footprint_bounds(&footprints);
    let starts = (orders.first()).and_then(|order| Some(used[*order.first()?]));
    // The filament of the first turn that prints each of `footprints`, its
    // supports with the turn that lays them.
    let first_in: Vec<Option<usize>> = {
        let mut first_in = vec![None; footprints.len()];
        let order = orders.first().map_or(&[][..], Vec::as_slice);
        // The turn each object's supports begin in.
        let mut held: BTreeMap<usize, usize> = BTreeMap::new();
        for line in 0..supports.first().map_or(0, Vec::len) {
            let filament = support_tools.laid_in(0, line);
            let turn = order.iter().position(|slot| used[*slot] == filament);
            let first = held.entry(held_up(0, line)).or_insert(usize::MAX);
            *first = (*first).min(turn.unwrap_or(0));
        }
        for (turn, slot) in order.iter().enumerate() {
            for (first, (object, ..)) in first_in.iter_mut().zip(&footprints) {
                if held.get(object) == Some(&turn) {
                    first.get_or_insert(used[*slot]);
                }
            }
            let walls = walls_by[*slot].first().into_iter();
            let walls = walls.flat_map(|walls| &walls.loops);
            let fills = fills_by[*slot].first().into_iter().flatten();
            let starts = (walls.filter_map(|wall| wall.polygon.points.first()))
                .chain(fills.filter_map(|path| path.points.first()));
            for start in starts.filter(|_| !bounds.is_empty()) {
                first_in[owner_of(&bounds, *start)].get_or_insert(used[*slot]);
            }
        }
        for (at, (object, ..)) in footprints.iter().enumerate() {
            if let Some(first) = begin_with.get(object) {
                first_in[at] = Some(*first);
            }
        }
        first_in
    };
    // Object by object, one that begins with a slab has nothing on the
    // plate's first layer, by its place: the layer the slab is laid on, and
    // how high that is over the bed. What goes round it is laid there, by the
    // same nozzle and as high. Not as the reference, which leaves such a
    // brim out or lays it, and the skirt, as high as the plate's first layer
    // and as wide as another nozzle's lines (GCode.cpp `process_layer`,
    // Print.cpp `brim_flow`, `skirt_flow`), so 0.25 mm wide and 0.1 high
    // from a 0.8 mm nozzle.
    let slab_begins: BTreeMap<usize, (usize, f64)> = (printed_on.iter().enumerate())
        .filter(|_| !beds.slabs.is_empty())
        .filter_map(|(place, own)| {
            let layer = own.iter().position(|turns| !turns.tools.is_empty())?;
            (layer > 0).then(|| (place, (layer, heights.top_of(layer))))
        })
        .collect();
    // Of `footprints`, how high the first line round each is.
    let mut brim_high: Vec<f64> = vec![first_layer_height; footprints.len()];
    // Nozzles of two sizes: each object's brim is cut for the filament that
    // lays it, the skirt for the one that lays that (`crate::brim_widths`).
    let two_sizes = by_nozzle && crate::nozzle_process::two_sizes(&settings, &tools)?;
    let widths = crate::brim_widths::Widths::of(&settings)?;
    let mut brim_lines: Vec<edge_extrusion::Flow> = Vec::new();
    // Who lays each one's, where that says how wide its lines are.
    let mut brim_by: Vec<usize> = Vec::new();
    if by_nozzle && !footings.is_empty() {
        let laid_by: Vec<usize> = (footprints.iter().zip(&first_in))
            .map(|((object, ..), first)| {
                (brims_in.get(*object).copied().flatten())
                    .or(*first)
                    .or(starts)
                    .unwrap_or(1)
            })
            .collect();
        for (at, filament) in laid_by.iter().enumerate() {
            // One in a filament chosen for it that is not on the slab goes
            // with that on the first layer.
            let object = footprints[at].0;
            if let Some((_, high)) = slab_begins.get(&object)
                && begin_with.get(&object) == Some(filament)
            {
                brim_high[at] = *high;
            }
            let own = widths.laid_by(&settings, *filament)?;
            brim_lines.push(own.brim_flow(brim_high[at])?);
        }
        brim_by = laid_by;
    }
    let fill_brim = |taken: &[ExPolygon]| -> Result<Vec<ExtrusionLoop>, Failure> {
        Ok(match brim_by.is_empty() {
            false => crate::brim_widths::brim(
                &footings, &brim_by, taken, &settings, &widths, &brim_high,
            )?,
            true => edge_adhesion::brim(&footings, taken, &adhesion, first_layer_height)?,
        })
    };
    let brim = fill_brim(&taken)?;
    let has_skirt = !layers.is_empty() && adhesion.has_skirt(0);
    let filament_sizes = crate::nozzle_process::filament_sizes(&settings)?;
    let size_of = |filament: usize| {
        (filament_sizes.as_ref()).and_then(|sizes| sizes.get(filament.wrapping_sub(1)).copied())
    };
    // As many of the plate's layers, or object by object of each one's own,
    // where a larger nozzle's are slabs (GCode.cpp `m_skirt_done`).
    let skirt_layers = adhesion.skirt_layers(layers.len());
    let skirt_on = match has_skirt {
        true if two_sizes && sequence.is_some() && !adhesion.shield => {
            let to = |own: &Vec<crate::by_object::Turns>| {
                (own.iter().enumerate())
                    .filter(|(_, turns)| !turns.tools.is_empty())
                    .nth(skirt_layers.saturating_sub(1))
                    .map_or(layers.len(), |(index, _)| index + 1)
            };
            printed_on.iter().map(to).max().unwrap_or(skirt_layers)
        }
        true => skirt_layers.min(layers.len()),
        false => 0,
    };
    // The skirt as `filament` lays it.
    let skirt_of = |filament: usize| -> Result<AdhesionSettings, Failure> {
        Ok(match by_nozzle {
            true => widths.laid_by(&settings, filament)?,
            false => adhesion.clone(),
        }
        .skirt_in(&settings, filament)?)
    };
    let skirt_like = skirt_of(starts.unwrap_or(1))?;
    // Which of `footprints` a line of brim goes round.
    let goes_round = |line: &ExtrusionLoop| -> usize {
        // Of nozzles of two sizes, among the objects it was cut for.
        let own: Vec<usize> = (0..bounds.len())
            .filter(|at| brim_lines.get(*at).is_none_or(|flow| *flow == line.flow))
            .collect();
        let among: Vec<_> = own.iter().map(|at| bounds[*at]).collect();
        let grounds: Vec<&[ExPolygon]> =
            (own.iter().map(|at| footprints[*at].1.as_slice())).collect();
        (own.get(laid_round(&among, &grounds, line)).copied()).unwrap_or(0)
    };
    // The filament it is laid in, and whether that was chosen.
    let laid_in = |line: &ExtrusionLoop| -> (Option<usize>, bool) {
        let at = goes_round(line);
        let object = footprints.get(at).map_or(0, |(object, ..)| *object);
        match brims_in.get(object).copied().flatten() {
            Some(chosen) => (Some(chosen), true),
            None => (first_in.get(at).copied().flatten(), false),
        }
    };
    // The brims that stick out of what the nozzle that lays them reaches are
    // filled anew as far as it does (GCode.cpp `brim_within_reach`); a
    // skirt still goes round where they were. Those shared out by the nearest
    // wall are cut line by line, below.
    // So are those of a printer with a head for each filament
    // (Print.cpp `fixed_tool_areas`).
    let heads = match (&reach, &nozzles) {
        (None, None) => crate::reach::Reach::of_heads(&settings)?,
        _ => None,
    };
    let to_reach: Option<(crate::reach::Reach, edge_gcode::NozzleMap)> = match (&reach, &nozzles) {
        (Some(reach), Some(map)) => Some((reach.clone(), map.clone())),
        _ => heads.clone().map(|reach| {
            let filaments = crate::grouping::filament_count(&settings) as u32;
            let head = (in_mode.as_ref()).map(|own| own.mode.head() as u32);
            let map = edge_gcode::NozzleMap {
                extruders: (0..filaments)
                    .map(|filament| head.unwrap_or(filament) + 1)
                    .collect(),
                ..edge_gcode::NozzleMap::default()
            };
            (reach, map)
        }),
    };
    let uncut = brim.clone();
    let mut cut_objects: BTreeSet<usize> = BTreeSet::new();
    let mut cut_nozzles: BTreeSet<usize> = BTreeSet::new();
    let by_wall = settings.text("brim_filament_source") == Some("nearest_wall")
        && tools.len() > 1
        && layer_by_layer;
    let mut brim = brim;
    if let Some((reach, map)) = &to_reach {
        let mut short: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for line in &brim {
            let (filament, chosen) = laid_in(line);
            let extruder = map.extruder(filament.or(starts).unwrap_or(1) - 1);
            if (chosen || !by_wall) && !reach.comes_to(extruder, &line.polygon.points) {
                short.entry(extruder).or_default().insert(goes_round(line));
            }
        }
        for (extruder, short) in short {
            let mut off = taken.clone();
            off.extend(reach.beyond(extruder)?);
            let within = fill_brim(&off)?;
            brim.retain(|line| !short.contains(&goes_round(line)));
            brim.extend((within.into_iter()).filter(|line| short.contains(&goes_round(line))));
            cut_objects.extend(short.iter().filter_map(|at| Some(footprints.get(*at)?.0)));
            cut_nozzles.insert(extruder);
        }
    }
    // Those laid with a slab: the layer, the filament and the loop.
    let mut slab_brims: Vec<(usize, usize, ExtrusionLoop)> = Vec::new();
    if !slab_begins.is_empty() {
        brim.retain(|line| {
            let at = goes_round(line);
            let begins = footprints.get(at).and_then(|own| slab_begins.get(&own.0));
            match (begins, brim_by.get(at)) {
                (Some((layer, high)), Some(filament)) if brim_high[at] == *high => {
                    slab_brims.push((*layer, *filament, line.clone()));
                    false
                }
                _ => true,
            }
        });
    }
    let (chosen, left): (Vec<ExtrusionLoop>, Vec<ExtrusionLoop>) =
        (brim.iter().cloned()).partition(|line| laid_in(line).1);
    // The rest is shared out among the filaments by the wall it lies nearest
    // (`brim_filament_source` "nearest_wall"; Print.cpp l.6183): only
    // with more than one filament printing and layer by layer, as there.
    let nearest = by_wall && !left.is_empty();
    let brim_shares = nearest
        .then(|| nearest_wall_brim(&left, &footprints, &walls_by, &used))
        .flatten();
    // Where an object prints from nozzles that lay lines of two widths, the
    // brim is cut once for each, and every filament takes its share of the
    // one that is as wide as it lays (`crate::brim_widths::nearest_wall`).
    let brim_shares = match brim_shares {
        Some(shares) if by_nozzle => {
            let kinds = crate::brim_widths::kinds(
                shares.iter().map(|(filament, _)| *filament),
                &settings,
                &widths,
                first_layer_height,
            )?;
            let own = |flow: edge_extrusion::Flow, filament: usize| {
                (kinds.iter()).any(|kind| kind.flow == flow && kind.filaments.contains(&filament))
            };
            let fits = (shares.iter()).all(|(filament, piece)| own(piece.flow(), *filament));
            Some(match fits {
                true => shares,
                false => {
                    let mut all = Vec::new();
                    for kind in &kinds {
                        let laid_by: Vec<usize> = (footprints.iter())
                            .map(|(object, ..)| {
                                let chosen = brims_in.get(*object).copied().flatten();
                                chosen.unwrap_or(kind.filaments[0])
                            })
                            .collect();
                        let lines = crate::brim_widths::brim(
                            &footings, &laid_by, &taken, &settings, &widths, &brim_high,
                        )?;
                        let grounds: Vec<&[ExPolygon]> =
                            footprints.iter().map(|own| own.1.as_slice()).collect();
                        let left: Vec<ExtrusionLoop> = (lines.into_iter())
                            .filter(|line| {
                                let at = laid_round(&bounds, &grounds, line);
                                let object = footprints.get(at).map_or(0, |(object, ..)| *object);
                                line.flow == kind.flow
                                    && brims_in.get(object).copied().flatten().is_none()
                            })
                            .collect();
                        let shares = nearest_wall_brim(&left, &footprints, &walls_by, &used);
                        all.extend(
                            (shares.into_iter().flatten())
                                .filter(|(filament, _)| kind.filaments.contains(filament)),
                        );
                    }
                    all
                }
            })
        }
        shares => shares,
    };
    // Printing object by object, only a chosen filament parts a brim from
    // its copy's first turn (`crate::by_object`).
    let brim_shares = if (layer_by_layer || by_nozzle || !chosen.is_empty())
        && (brim.iter()).any(|line| laid_in(line).0.is_some_and(|own| Some(own) != starts))
        && (brim_shares.is_none() || !chosen.is_empty())
    {
        let whole = |line: ExtrusionLoop| {
            let filament = laid_in(&line).0.or(starts).unwrap_or(1);
            (filament, edge_adhesion::BrimPiece::Whole(line))
        };
        let mut shares = brim_shares.unwrap_or_else(|| left.iter().cloned().map(whole).collect());
        shares.extend(chosen.into_iter().map(whole));
        Some(shares)
    } else {
        brim_shares
    };
    let brim_shares = match (&to_reach, brim_shares) {
        (Some((reach, map)), Some(shares)) if by_wall => {
            let mut within = Vec::with_capacity(shares.len());
            for (filament, piece) in shares {
                let extruder = map.extruder(filament - 1);
                let (mut points, role, flow, at) = match &piece {
                    edge_adhesion::BrimPiece::Whole(line) => {
                        let points = line.polygon.points.clone();
                        (points, line.role, line.flow, Some(goes_round(line)))
                    }
                    edge_adhesion::BrimPiece::Stretch(line) => {
                        (line.points.clone(), line.role, line.flow, None)
                    }
                };
                if reach.comes_to(extruder, &points) {
                    within.push((filament, piece));
                    continue;
                }
                if at.is_some() {
                    points.extend(points.first().copied());
                }
                let object = at.or_else(|| {
                    let start = points.first()?;
                    (!bounds.is_empty()).then(|| owner_of(&bounds, *start))
                });
                cut_objects.extend(object.and_then(|at| Some(footprints.get(at)?.0)));
                cut_nozzles.insert(extruder);
                let left = reach.cut(extruder, &points, flow.spacing);
                within.extend(left.into_iter().map(|points| {
                    let line = ExtrusionPath {
                        points,
                        role,
                        flow,
                        in_turn: false,
                        part: 0,
                    };
                    (filament, edge_adhesion::BrimPiece::Stretch(line))
                }));
            }
            Some(within)
        }
        (_, shares) => shares,
    };
    if !cut_nozzles.is_empty() {
        // In the plate's order, each name once.
        let mut names: Vec<String> = Vec::new();
        for label in (0..labelled.len()).filter(|at| cut_objects.contains(&labelled[*at])) {
            let name = copy_named(label);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let at = crate::warnings::Edge::of(&cut_nozzles, heads.is_some());
        warnings.push((0, crate::warnings::Warning::BrimCut { names, at }));
    }
    // The first layer of each object, on the bed or on its raft
    // (Print.cpp `first_layer_islands`).
    let mut islands: Vec<ExPolygon> = outlines.first().map_or(Vec::new(), |own| own.to_vec());
    for raft in &rafts {
        let first = (0..layers.len()).find(|index| {
            raft.tops
                .first()
                .is_some_and(|top| (heights.top_of(*index) - top).abs() < 1.5e-4)
        });
        islands.extend(
            first
                .into_iter()
                .flat_map(|at| outlines[at].iter().cloned()),
        );
    }
    let beside = &outlines[..layers.len().min(skirt_layers.max(skirt_on).max(1))];
    let supports_beside: Vec<&[ExtrusionPath]> = supports
        .iter()
        .take(beside.len())
        .map(Vec::as_slice)
        .collect();
    // What each skirt goes round: everything together with the tower, or
    // each copy with those its skirt would meet.
    let first_height = heights.height_of(0);
    type Round = (Vec<usize>, Vec<Point2>);
    let rounds_of = |per_object: bool| -> Result<Vec<Round>, Failure> {
        if per_object {
            let (mut islands, mut held) = (
                vec![Vec::new(); middles.len().max(1)],
                vec![Vec::new(); middles.len().max(1)],
            );
            for island in beside.iter().copied().flatten() {
                if let Some(start) = island.contour.points.first() {
                    islands[owner_of(&middles, *start)].push(island.clone());
                }
            }
            for (index, lines) in supports_beside.iter().enumerate() {
                for (at, line) in lines.iter().enumerate() {
                    held[held_up(index, at)].push(line.clone());
                }
            }
            let grounds: Vec<&[ExPolygon]> =
                (footprints.iter().map(|own| own.1.as_slice())).collect();
            let mut brims = vec![Vec::new(); islands.len()];
            for line in &uncut {
                let at = laid_round(&bounds, &grounds, line);
                let object = footprints.get(at).map_or(0, |(object, ..)| *object);
                brims[object.min(islands.len() - 1)].push(line.clone());
            }
            let copies = (islands.iter().zip(&brims).zip(&held))
                .map(|((islands, brim), held)| edge_adhesion::occupied(&[islands], brim, &[held]))
                .collect::<Result<Vec<_>, _>>()?;
            let tower: Vec<Vec<Point2>> = std::iter::once(tower_corners.clone())
                .chain(own_corners.iter().cloned())
                .collect();
            let kinds = match two_sizes {
                true => {
                    (tools.iter().map(|filament| skirt_of(*filament))).collect::<Result<_, _>>()?
                }
                false => vec![skirt_like.clone()],
            };
            Ok(edge_adhesion::skirt_groups(
                &copies,
                &tower,
                &kinds,
                first_height,
            )?)
        } else {
            let mut all = edge_adhesion::occupied(beside, &uncut, &supports_beside)?;
            all.extend(&tower_corners);
            all.extend(own_corners.iter().flatten());
            Ok(vec![(Vec::new(), all)])
        }
    };
    let mut skirt_per_object = adhesion.skirt_per_object;
    let mut rounds = rounds_of(skirt_per_object)?;
    // Object by object, a skirt round several copies would stand in the way
    // of all but the first of them (Print.cpp `process`).
    if sequence.is_some() && has_skirt && rounds.iter().any(|(copies, _)| copies.len() > 1) {
        return Err(
            "Per-object skirts cannot fit between the objects in By object print sequence.\n\n\
             Move the objects farther apart, reduce brim/skirt size, switch Skirt type to \
             Combined, or switch Print sequence to By layer."
                .into(),
        );
    }
    // A skirt starts where the object says that it goes round, the first of
    // them where there are more: of a skirt round everything the first on the
    // plate (GCode.cpp `process_layer`, `layer.object()`), or the first
    // printed, object by object.
    let begins_at = |copies: &[usize]| -> Option<f64> {
        let place = |label: usize| labelled.get(label).copied();
        let first = match (&sequence, copies) {
            (Some(sequence), []) => sequence.first().and_then(|first| place(*first)),
            (_, copies) => {
                (labelled.iter().copied()).find(|place| copies.is_empty() || copies.contains(place))
            }
        };
        (own_brims.get(first.unwrap_or(0))?.as_ref()).map(|own| own.skirt_start_angle)
    };
    // The filaments that print what a skirt goes round, `copies` or all, on
    // each of its layers.
    let printed: Vec<_> = match has_skirt && (two_sizes || to_reach.is_some()) {
        true => (0..skirt_on)
            .map(|index| match in_slabs.get(index) {
                Some(true) => Vec::new(),
                _ => prints_there(index),
            })
            .collect(),
        false => Vec::new(),
    };
    let beside_of = |copies: &[usize]| -> Vec<crate::skirt_nozzles::Beside> {
        // Object by object, one round everything is the first copy's.
        let begun = sequence.as_ref().and_then(|sequence| match copies.first() {
            Some(copy) => Some(*copy),
            None => labelled.get(*sequence.first()?).copied(),
        });
        let goes_round = |on: &BTreeSet<usize>| match (begun, copies) {
            (Some(copy), _) => on.contains(&copy),
            (None, copies) => copies.is_empty() || copies.iter().any(|copy| on.contains(copy)),
        };
        let mut beside: Vec<crate::skirt_nozzles::Beside> = (printed.iter().enumerate())
            .map(|(index, turns)| crate::skirt_nozzles::Beside {
                filaments: match begun.filter(|_| !printed_on.is_empty()) {
                    Some(copy) => (printed_on.get(copy).and_then(|own| own.get(index)))
                        .map_or(Vec::new(), |turns| {
                            turns.tools.iter().map(|tool| tool + 1).collect()
                        }),
                    None => (turns.iter())
                        .filter(|(_, on)| goes_round(on))
                        .map(|(filament, _)| *filament)
                        .collect(),
                },
                top: heights.top_of(index),
            })
            .collect();
        if begun.is_some() && !adhesion.shield {
            let own = beside
                .iter_mut()
                .filter(|layer| !layer.filaments.is_empty());
            own.skip(skirt_layers)
                .for_each(|layer| layer.filaments.clear());
        }
        // The turn it begins with goes first.
        if let (Some(layer), Some(first)) = (
            (beside.iter_mut()).find(|layer| !layer.filaments.is_empty()),
            begun.and_then(|copy| begin_with.get(&copy)),
        ) && let Some(at) = layer.filaments.iter().position(|own| own == first)
        {
            layer.filaments.rotate_left(at);
        }
        beside
    };
    // Whether a filament's nozzle reaches what is laid of a skirt on a layer.
    let lays_skirt = |skirt: &[ExtrusionLoop], layer: usize, filament: usize| -> bool {
        let Some((reach, map)) = &to_reach else {
            return true;
        };
        let from = match layer > 0 && adhesion.single_loop_above_first {
            true => skirt.len().saturating_sub(1),
            false => 0,
        };
        let extruder = map.extruder(filament - 1);
        (skirt[from..].iter()).all(|line| reach.comes_to(extruder, &line.polygon.points))
    };
    // Who lays each skirt where some nozzle does not reach all of one
    // (`crate::reach_skirts`), by skirt; else none.
    let out_of_reach = |rounds: &[Round]| -> Result<Vec<crate::reach_skirts::LaidBy>, Failure> {
        let (Some((reach, map)), true) = (&to_reach, has_skirt) else {
            return Ok(Vec::new());
        };
        let mut all_reach = true;
        let laid: Vec<crate::reach_skirts::LaidBy> = (rounds.iter())
            .map(|(copies, points)| {
                let skirt =
                    edge_adhesion::skirt(points.iter().copied(), &skirt_like, first_height)?;
                all_reach &= (skirt.iter()).all(|line| match heads.is_some() {
                    // Of heads, those that print.
                    true => (tools.iter()).all(|filament| {
                        reach.comes_to(map.extruder(filament - 1), &line.polygon.points)
                    }),
                    false => reach.all_come_to(&line.polygon.points),
                });
                let turns: Vec<Vec<usize>> = (beside_of(copies).into_iter())
                    .map(|layer| layer.filaments)
                    .collect();
                Ok(crate::reach_skirts::laid_by(&turns, &|layer, filament| {
                    lays_skirt(&skirt, layer, filament)
                }))
            })
            .collect::<Result<_, Failure>>()?;
        Ok(if all_reach { Vec::new() } else { laid })
    };
    let mut reach_by = out_of_reach(&rounds)?;
    // No nozzle may reach round the whole plate: each object's own filament
    // then lays one round it, but not object by object (Print.cpp
    // `_make_skirt`).
    if !skirt_per_object && sequence.is_none() && reach_by.iter().any(|by| !by.reached) {
        let apart = rounds_of(true)?;
        if apart.len() > 1 {
            rounds = apart;
            skirt_per_object = true;
            reach_by = out_of_reach(&rounds)?;
            warnings.push((0, crate::warnings::Warning::SkirtPerObject));
        }
    }
    let rounds = rounds;
    // From nozzles of two sizes, the filament that lays each skirt on each
    // of its layers (`crate::skirt_nozzles`), by skirt; else none.
    let skirts_by: Vec<Vec<Option<usize>>> = if two_sizes && has_skirt {
        let highest = (tools.iter())
            .map(|filament| {
                let most = crate::nozzle_process::highest_layer(&settings, *filament)?;
                Ok((*filament, most))
            })
            .collect::<Result<BTreeMap<usize, f64>, Failure>>()?;
        let nozzles = crate::skirt_nozzles::Nozzles {
            size: &|filament| size_of(filament).unwrap_or_default(),
            highest: &|filament| highest.get(&filament).copied().unwrap_or(f64::MAX),
        };
        (rounds.iter())
            .map(|(copies, points)| {
                let mut beside = beside_of(copies);
                if !reach_by.is_empty() {
                    // Of those whose nozzle reaches it, where there are any.
                    let skirt =
                        edge_adhesion::skirt(points.iter().copied(), &skirt_like, first_height)?;
                    for (layer, own) in beside.iter_mut().enumerate() {
                        let lays = |filament: &usize| lays_skirt(&skirt, layer, *filament);
                        if own.filaments.iter().any(lays) {
                            own.filaments.retain(lays);
                        }
                    }
                }
                crate::skirt_nozzles::laid_by(&beside, &nozzles).map_err(|(layer, rise)| {
                    let high = match adhesion.shield {
                        true => "draft_shield",
                        false => "skirt_height",
                    };
                    format!(
                        "nozzles of two sizes: the skirt is {skirt_on} layers high ({high}), and \
                         no nozzle that prints on layer {} can lay it the {rise:.2} mm high it is \
                         there; no G-code was written",
                        layer + 1,
                    )
                    .into()
                })
            })
            .collect::<Result<_, Failure>>()?
    } else {
        reach_by.into_iter().map(|by| by.filaments).collect()
    };
    // Each skirt as its first layer is laid: how, and its loops.
    let skirts_like: Vec<AdhesionSettings> = (rounds.iter().enumerate())
        .map(|(at, (copies, _))| {
            let by = (skirts_by.get(at)).and_then(|by| by.iter().copied().flatten().next());
            let like = match by {
                Some(filament) => skirt_of(filament)?,
                None => skirt_like.clone(),
            };
            Ok(AdhesionSettings {
                skirt_start_angle: begins_at(copies).unwrap_or(like.skirt_start_angle),
                ..like
            })
        })
        .collect::<Result<_, Failure>>()?;
    // As high as the first layer it is laid on: the slab's, where what is
    // printed with it begins with one.
    let skirt_high = |at: usize| -> f64 {
        (skirts_by.get(at).filter(|_| !slab_begins.is_empty()))
            .and_then(|by| by.iter().position(Option::is_some))
            .filter(|layer| *layer > 0)
            .map_or(first_height, |layer| heights.top_of(layer))
    };
    let skirts: Vec<Vec<ExtrusionLoop>> = (rounds.iter().zip(&skirts_like).enumerate())
        .map(|(at, ((_, points), like))| match has_skirt {
            true => edge_adhesion::skirt(points.iter().copied(), like, skirt_high(at)),
            false => Ok(Vec::new()),
        })
        .collect::<Result<_, _>>()?;
    let reached: Vec<(&[Point2], f64)> = (rounds.iter().zip(&skirts).zip(&skirts_like))
        .map(|(((_, points), skirt), like)| {
            let spacing = like.skirt_flow(first_layer_height)?.spacing;
            let reach = like.skirt_distance + skirt.len() as f64 * spacing;
            Ok((points.as_slice(), reach))
        })
        .collect::<Result<_, Failure>>()?;
    let mut plate_facts = plate_facts(
        PlateInput {
            rounds: &reached,
            first: &islands,
            brim: &brim,
            tower: &(tower_corners.iter().chain(own_corners.iter().flatten()))
                .copied()
                .collect::<Vec<_>>(),
            objects: &middles,
        },
        &skirt_like,
        &settings,
    )?;
    // Each copy as the file labels it for cancelling: a bare model is
    // one copy, of everything there is to slice.
    let whole;
    let meshes: Vec<&Mesh> = if objects.is_empty() {
        whole = bodies.iter().fold(Mesh::default(), |mut all, body| {
            all.append(&body.solid, &edge_mesh::Transform::IDENTITY);
            all
        });
        vec![&whole]
    } else {
        objects.iter().collect()
    };
    plate_facts.labels = object_labels(
        &meshes,
        &instance_labels,
        &object_middles,
        &lifts,
        &settings,
    )?;
    plate_facts.brim_flow = brim_flows(&labelled, &own, &settings)?;
    let objects_own = own_values(&labelled, &own);
    plate_facts.outer_first = outer_walls_first(&labelled, &own, &settings)?;
    plate_facts.tower_at = Some(Point2::from_mm(tower_settings.x, tower_settings.y));
    plate_facts.nozzles = nozzles;
    plate_facts.named = Some((plate + 1, plate_name));
    // From the top of the skirt so far, which over a raft or between objects
    // of other layer heights is not how thick the layer is (GCode.cpp
    // l.8437, `m_skirt_done`).
    let skirt_on_layer = |skirt: &[ExtrusionLoop], index: usize, below: usize| {
        let (thick, rise) = (
            heights.height_of(index),
            heights.top_of(index) - heights.top_of(below),
        );
        let height = if (thick - rise).abs() < 1e-6 {
            thick
        } else {
            rise
        };
        // Those of a nozzle's own lines are as wide as it lays.
        let like = match skirt.first() {
            Some(line) => AdhesionSettings {
                nozzle_diameter: line.flow.nozzle_diameter,
                ..skirt_like.clone()
            },
            None => skirt_like.clone(),
        };
        edge_adhesion::skirt_above(skirt, &like, height)
    };
    let mut around: Vec<Vec<ExtrusionLoop>> = vec![Vec::new(); layers.len()];
    if has_skirt && !skirt_per_object && skirts_by.is_empty() {
        for (index, lines) in around.iter_mut().enumerate().skip(1) {
            if adhesion.has_skirt(index) {
                *lines = skirt_on_layer(&skirts[0], index, index - 1)?;
            }
        }
    }
    if has_skirt {
        around[0] = skirts.concat();
    }
    let mut skirt_loops = around.first().map_or(0, Vec::len);
    if let Some(first) = around.first_mut() {
        first.extend(brim);
    }

    // What each tool prints on the tower when its turn comes: its own
    // block after a change, and once a layer the tower's wall and fill,
    // by the tool the tower says, or by the one in hand when none arrives.
    let mut entries: Vec<Entry> = Vec::new();
    let mut held = (orders.first())
        .and_then(|order| order.first())
        .map(|filament| tool_of[*filament]);
    for index in 0..orders.len() {
        // Each tool's turn on the layer; in a pass, on each layer of the pass
        // in turn, the lowest first.
        // The supports a change is flushed into go before the rest of its
        // tool's, of every layer of the pass (GCode.cpp `process_layer`,
        // `print_wipe_extrusions`).
        let mut turns: Vec<(usize, usize, bool, i64)> = Vec::new();
        if in_slabs.get(index) == Some(&true) {
            continue;
        }
        for (at, tool) in tool_orders[passes.anchor(index)].iter().enumerate() {
            let Some(slot) = tool_of.iter().position(|own| own == tool) else {
                continue;
            };
            let level = level_at(index, at);
            let flushed = |layer: usize| {
                // As supports are, at the layer's own height.
                level == 0 && support_tools.lays(layer, tools[*tool], true)
            };
            turns.extend(
                (passes.members(index))
                    .filter(|layer| flushed(*layer))
                    .map(|layer| (layer, slot, true, level)),
            );
            for layer in passes.members(index) {
                turns.extend(
                    (orders[layer].iter())
                        .filter(|filament| tool_of[**filament] == *tool)
                        .filter(|filament| level_of(**filament, layer) == level)
                        // Not a turn that has only those to lay.
                        .filter(|filament| {
                            !flushed(layer)
                                || prints_on(**filament, layer)
                                || support_tools.lays(layer, tools[*tool], false)
                        })
                        .map(|filament| (layer, *filament, false, level)),
                );
            }
        }
        if turns.is_empty() {
            continue;
        }
        let mut parts = crate::object_towers::Parts::of(
            &tower.layers[index],
            (!bambu_visits.is_empty()).then(|| bambu_visits[index].as_slice()),
            !rams[index].is_empty(),
        );
        // The layer's visit to the tower that changes nothing waits for what
        // is laid under the layer's top, and for the change it comes before.
        let top = (turns.iter().map(|(_, _, _, level)| *level)).min();
        let mut made = aside[index].iter();
        for (layer, filament, flushes, level) in &turns {
            let switched = Some(tool_of[*filament]) != held;
            let on_tower = switched && made.next() != Some(&true);
            // Under a smooth timelapse the nozzle, just back from its photo,
            // is wiped there before it lays anything of the part, whatever
            // changes on the layer (GCode.cpp `WipeTowerIntegration::tool_change`,
            // `m_is_first_print`).
            let ready = on_tower || (rams[index].is_empty() || photographed) && Some(*level) == top;
            let part = parts.turn(on_tower, ready);
            held = Some(tool_of[*filament]);
            entries.push(Entry {
                // What a change is flushed into is as thick as the layer.
                rise: (rises.get(filament).filter(|_| !*flushes))
                    .and_then(|layers| layers.get(*layer).copied())
                    .flatten(),
                layer: *layer,
                filament: *filament,
                flushes: *flushes,
                ahead: !*flushes && goes[*filament].is_lt() && prints_on(*filament, *layer),
                lines: part.lines,
                before: part.before,
                first_speed: part.first_speed,
                ram: part.ram,
                enter: part.enter,
                cool: part.cool,
                wipe: part.wipe,
                laid: part.laid,
                visits: part.visits,
            });
        }
    }

    // A copy's own tower may be on a layer, over the gap of a raft, or have a
    // filament's turn there, that lays nothing else.
    for (layer, filament) in (object_towers.iter())
        .flat_map(|own| &own.turns)
        .flat_map(|(layer, order)| order.iter().map(|filament| (*layer, *filament)))
    {
        let slot = (used.iter())
            .position(|own| *own == filament + 1)
            .unwrap_or(0);
        let of = |entry: &Entry| entry.layer == layer && used[entry.filament] == used[slot];
        if entries.iter().any(of) {
            continue;
        }
        let at = entries.partition_point(|entry| entry.layer <= layer);
        entries.insert(at, Entry::bare(layer, slot));
    }

    // The turn the skirt is laid in where it is not each layer's first.
    let own_height = |entry: &Entry| crate::sublayers::level(entry.rise) == 0;
    let skirt_turn: Vec<Option<usize>> = match rises.is_empty() {
        // The first that is as high as the layer.
        false => (0..layers.len())
            .map(|layer| {
                (entries.iter()).position(|entry| entry.layer == layer && own_height(entry))
            })
            .collect(),
        true => Vec::new(),
    };

    // The turn each support line is laid in.
    let support_turn = support_tools.turns(
        &supports,
        &(entries.iter())
            .map(|entry| {
                let first = entry.flushes || entry.ahead;
                (entry.layer, used[entry.filament], first)
            })
            .collect::<Vec<_>>(),
        &(entries.iter()).map(own_height).collect::<Vec<_>>(),
        sequence.is_some(),
    );

    // A skirt round each copy goes with the first turn of every layer that
    // prints something of what it goes round, in that turn's filament
    // (GCode.cpp `generate_object_skirt_group`), as long as there is any.
    // From nozzles of two sizes with the turn of the filament that lays it.
    let mut own_skirts: Vec<Vec<ExtrusionLoop>> = Vec::new();
    // What is left of one where the nozzle that lays it does not reach all.
    let mut cut_skirts: Vec<Vec<ExtrusionPath>> = Vec::new();
    if !skirts_by.is_empty() {
        own_skirts.resize(entries.len(), Vec::new());
        cut_skirts.resize(entries.len(), Vec::new());
        let mut cut_nozzles: BTreeSet<usize> = BTreeSet::new();
        for (at, by) in skirts_by.iter().enumerate() {
            let (skirt, like) = (&skirts[at], &skirts_like[at]);
            let main = by.iter().copied().flatten().next();
            let mut last: Option<usize> = None;
            // The nozzles it was cut for so far: what stands on it lies on
            // what is there (GCode.cpp `m_skirt_group_cut`).
            let mut cut_for: BTreeSet<usize> = BTreeSet::new();
            for (layer, filament) in by.iter().enumerate() {
                let Some(filament) = *filament else { continue };
                let turn = (entries.iter()).position(|entry| {
                    entry.layer == layer
                        && !entry.flushes
                        && used[entry.filament] == filament
                        && own_height(entry)
                });
                let Some(turn) = turn else {
                    return Err(format!(
                        "the filament that lays the skirt has no turn on \
                         layer {}; no G-code was written",
                        layer + 1
                    )
                    .into());
                };
                let lines = match last {
                    None => skirt.clone(),
                    Some(below) if main.map(size_of) == Some(size_of(filament)) => {
                        skirt_on_layer(skirt, layer, below)?
                    }
                    Some(below) => {
                        let own = crate::skirt_nozzles::over(
                            like,
                            skirt.len(),
                            &skirt_of(filament)?,
                            skirt_high(at),
                        )?;
                        let lines = edge_adhesion::skirt(
                            rounds[at].1.iter().copied(),
                            &own,
                            skirt_high(at),
                        )?;
                        skirt_on_layer(&lines, layer, below)?
                    }
                };
                last = Some(layer);
                if let Some((reach, map)) = &to_reach {
                    let extruder = map.extruder(filament - 1);
                    let short =
                        |line: &ExtrusionLoop| !reach.comes_to(extruder, &line.polygon.points);
                    if lines.iter().any(short) {
                        cut_for.insert(extruder);
                        cut_nozzles.insert(extruder);
                    }
                    if !cut_for.is_empty() {
                        for line in &lines {
                            let mut loop_ = line.polygon.points.clone();
                            loop_.extend(loop_.first().copied());
                            let mut left = vec![loop_];
                            for extruder in &cut_for {
                                left = (left.iter())
                                    .flat_map(|own| reach.cut(*extruder, own, line.flow.width))
                                    .collect();
                            }
                            cut_skirts[turn].extend(left.into_iter().map(|points| ExtrusionPath {
                                points,
                                role: line.role,
                                flow: line.flow,
                                in_turn: false,
                                part: 0,
                            }));
                        }
                        continue;
                    }
                }
                if layer > 0 {
                    around[layer].extend(lines.iter().cloned());
                }
                own_skirts[turn].extend(lines);
            }
        }
        if !cut_nozzles.is_empty() {
            // The first layer's as they are laid.
            let whole: Vec<ExtrusionLoop> = (own_skirts.iter().zip(&entries))
                .filter(|(_, entry)| entry.layer == 0)
                .flat_map(|(own, _)| own.iter().cloned())
                .collect();
            let count = whole.len();
            around[0].splice(..skirt_loops, whole);
            skirt_loops = count;
            let at = match &in_mode {
                Some(own) if own.mode.copies() => crate::warnings::Edge::Copy,
                _ => crate::warnings::Edge::of(&cut_nozzles, heads.is_some()),
            };
            warnings.push((0, crate::warnings::Warning::SkirtCut { at }));
        }
    } else if has_skirt && skirt_per_object {
        own_skirts.resize(entries.len(), Vec::new());
        let mut last: Vec<Option<usize>> = vec![None; rounds.len()];
        let mut begun = vec![false; layers.len()];
        for (turn, entry) in entries.iter().enumerate() {
            // Where some of a layer is laid in thinner ones, with the first turn
            // as high as the layer, whatever turn prints what it goes round.
            if !rises.is_empty() && !own_height(entry) {
                continue;
            }
            let starts = !std::mem::replace(&mut begun[entry.layer], true);
            if !adhesion.has_skirt(entry.layer) || (!rises.is_empty() && !starts) {
                continue;
            }
            let slots = match rises.is_empty() {
                true => entry.filament..entry.filament + 1,
                false => 0..used.len(),
            };
            let walls = (walls_by[slots.clone()].iter()).filter_map(|own| own.get(entry.layer));
            let fills = (fills_by[slots].iter()).filter_map(|own| own.get(entry.layer));
            // Support goes with the turn that starts the layer, or its own.
            let turns = support_turn.get(entry.layer);
            let held = (supports.get(entry.layer).into_iter().flatten().enumerate())
                .filter(|(at, _)| {
                    let mine = turns.map_or(starts, |turns| turns.get(*at) == Some(&turn));
                    mine || !rises.is_empty()
                })
                .map(|(at, _)| held_up(entry.layer, at));
            let mut prints = vec![false; middles.len().max(1)];
            held.for_each(|object| prints[object] = true);
            for start in (walls.flat_map(|walls| &walls.loops))
                .filter_map(|wall| wall.polygon.points.first())
                .chain(fills.flatten().filter_map(|path| path.points.first()))
            {
                prints[owner_of(&middles, *start)] = true;
            }
            for (at, (copies, _)) in rounds.iter().enumerate() {
                if last[at] == Some(entry.layer) || !copies.iter().any(|copy| prints[*copy]) {
                    continue;
                }
                let lines = match last[at] {
                    // The first of a skirt is laid as thick as the first layer.
                    None => skirts[at].clone(),
                    Some(below) => skirt_on_layer(&skirts[at], entry.layer, below)?,
                };
                last[at] = Some(entry.layer);
                if entry.layer > 0 {
                    around[entry.layer].extend(lines.iter().cloned());
                }
                own_skirts[turn].extend(lines);
            }
        }
    }

    // The brims laid with a slab, in the turn that lays it.
    let mut own_brims: Vec<Vec<ExtrusionLoop>> = Vec::new();
    for (layer, filament, line) in slab_brims {
        let turn = (entries.iter()).position(|entry| {
            entry.layer == layer && !entry.flushes && used[entry.filament] == filament
        });
        let Some(turn) = turn else {
            return Err(format!(
                "the filament that lays a brim has no turn on layer {}; no G-code was written",
                layer + 1
            )
            .into());
        };
        own_brims.resize(entries.len(), Vec::new());
        own_brims[turn].push(line.clone());
        around[layer].push(line);
    }

    // What is written at each printed layer, from the items set there.
    let mut printed: Vec<(f64, Vec<usize>)> = Vec::new();
    for entry in &entries {
        let top = heights.top_of(passes.members(passes.anchor(entry.layer)).end - 1);
        if printed.last().is_none_or(|(z, _)| *z != top) {
            printed.push((top, Vec::new()));
        }
        if let Some((_, filaments)) = printed.last_mut() {
            filaments.push(used[entry.filament] - 1);
        }
    }
    let (codes, assign_notes) = crate::layer_codes::assign(
        custom_gcode.as_ref(),
        &settings,
        &printed,
        &object_filaments,
        names,
    )?;
    code_notes.extend(assign_notes);
    // Printing object by object the reference writes none of the G-code
    // set at layers (GCode.cpp `process_layer`: only where
    // `single_object_instance_idx` is none), and neither does this.
    let codes = if sequence.is_some() && !codes.is_empty() {
        code_notes.push(
            "the G-code set at layers (pauses, custom G-code, filament changes) is not \
             written when printing object by object, as the reference leaves it out"
                .to_owned(),
        );
        Vec::new()
    } else {
        codes
    };

    // Whether anything printed is laid through something else
    // (`crate::conflicts`).
    let checking = Instant::now();
    let conflict = {
        let walls = stages.iter().map(|stage| &stage.walls).collect();
        let plate = crate::conflicts::Plate {
            layers: &layers,
            supports: &supports,
            heights: &heights,
            walls,
        };
        let mut on_tower = crate::conflicts::with_tower(&entries, &plate)?;
        for own in &object_towers {
            if let Some(met) = crate::conflicts::with_tower(&own.entries, &plate)?
                && on_tower.is_none_or(|(layer, _)| met.0 < layer)
            {
                on_tower = Some(met);
            }
        }
        let name = |place: usize| -> String {
            (instance_labels.get(place)).map_or_else(String::new, |label| label.name.clone())
        };
        // The tower comes first where both are on one layer.
        let tower_top = on_tower.map(|(layer, _)| heights.top_of(layer));
        match (crossed, on_tower) {
            (Some(crossed), _) if tower_top.is_none_or(|top| crossed.top < top - 1e-4) => {
                Some(crate::conflicts::Conflict {
                    first: name(crossed.places.0),
                    second: name(crossed.places.1),
                    layer: 1
                        + (0..layers.len())
                            .take_while(|index| heights.top_of(*index) < crossed.top - 1e-3)
                            .count(),
                    height: crossed.top,
                })
            }
            (_, Some((layer, at))) => Some(crate::conflicts::Conflict {
                first: "WipeTower".into(),
                second: name(match middles.is_empty() {
                    true => 0,
                    false => owner_of(&middles, at),
                }),
                layer: layer + 1,
                height: heights.top_of(layer),
            }),
            _ => None,
        }
    };
    conflict_time += checking.elapsed();

    let around_time = started.elapsed();
    let waiting = Instant::now();
    let measured = measuring.map(|measuring| {
        measuring
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    });
    let seams_wait = waiting.elapsed();
    Ok(Ran::Sliced(Box::new(Sliced {
        bodies,
        bounds: (min, max),
        sequence,
        settings,
        tools: put_on_tools,
        thin_passes: !rises.is_empty(),
        layer_height,
        first_layer_height,
        heights,
        print,
        walls,
        infill,
        support_used,
        rafts,
        own_layers,
        support_group,
        support_copy,
        group_settings,
        support_tools,
        support_turn,
        support,
        adhesion,
        tower_settings,
        own_towers: own_towers.is_some(),
        object_towers,
        copy_turns,
        centred,
        elephant_foot,
        elephant_layers,
        layers,
        modelled,
        below,
        under_touching,
        landings,
        ground,
        seams,
        measured,
        used: tools,
        slots: used,
        keys,
        regions,
        shares,
        walls_by,
        surfaces_by,
        fills_by,
        shelter,
        given,
        contours,
        curved_blocks,
        contoured,
        accepted,
        supports,
        support_islands,
        hanging,
        around,
        skirt_loops,
        skirt_turn,
        own_skirts,
        own_brims,
        cut_skirts,
        objects_own,
        skirts_apart: !skirts_by.is_empty(),
        brim_shares,
        brims_in,
        orders,
        changes,
        tower,
        order_notes,
        paint_notes,
        entries,
        passes,
        remarks,
        warnings: crate::warnings::once_each(warnings),
        conflict,
        empty_layers,
        open_outlines,
        calibration,
        timings: Timings {
            slice: slice_time,
            cut: cut_time,
            paint: paint_time,
            perimeters: perimeter_time,
            supports: support_time,
            surfaces: classify_time,
            fill: infill_time - classify_time,
            around: around_time,
            conflicts: conflict_time,
            seams_wait,
        },
        codes,
        code_notes,
        plate_facts,
        tower_moved_to,
        flushes_zeroed,
        own_temperatures,
        object_temperature,
        in_mode,
        beds,
        map_mode: None,
        flow_settings,
    })))
}

/// What the prime tower keeps clear of on the bed: each object's outline with
/// its brim and a millimetre round it (`PartPlate::wipe_tower_obstacles`).
pub(crate) fn tower_obstacles(
    settings: &Settings,
    meshes: &[&Mesh],
    own: &[crate::OwnObject],
) -> Result<Vec<Polygon>, edge_clip::ClipError> {
    let mut obstacles = Vec::with_capacity(meshes.len());
    for (index, mesh) in meshes.iter().enumerate() {
        let hull = edge_geom::convex_hull(
            (mesh.vertices.iter()).map(|v| Point2::from_mm(f64::from(v[0]), f64::from(v[1]))),
        );
        if hull.points.len() < 3 {
            continue;
        }
        // Its brim, by its own settings where it has them, and a
        // millimetre (`PartPlate::wipe_tower_obstacles`).
        let theirs = (own.iter())
            .find(|own| own.object == index)
            .and_then(|object| crate::regions::object_brim(settings, object));
        let brim_of = theirs.as_ref().unwrap_or(settings);
        let brim = if brim_of.text("brim_type") == Some("no_brim") {
            0.0
        } else {
            brim_of.float("brim_width").ok().flatten().unwrap_or(0.0)
        };
        let grown = edge_clip::offset(
            &[ExPolygon {
                contour: hull,
                holes: Vec::new(),
            }],
            scaled(brim + 1.0),
            edge_clip::Join::MITER,
        )?;
        obstacles.extend(grown.into_iter().map(|region| region.contour));
    }
    Ok(obstacles)
}

/// What is said of a prime tower that takes what the changes flush and
/// covers more than a fifth of the bed (Print.cpp
/// `warn_if_tower_flush_large`).
fn large_flush_tower(tower: &edge_tower::Tower, bed: &[[f64; 2]]) -> Option<String> {
    let [left, front, right, back] = tower.footprint?;
    let (width, depth) = (right - left, back - front);
    let bed = (bed.iter().zip(bed.iter().cycle().skip(1)))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
        .abs()
        / 2.0;
    let share = width * depth / bed;
    (bed > 0.0 && share > 0.2).then(|| {
        format!(
            "The prime tower covers {:.0}% of the bed ({width:.0} x {depth:.0} mm) because \
             \"Flush into prime tower\" puts every filament change's flush on it. Lower the flush \
             multiplier or the flushing volumes, use fewer colours per layer, or turn the option \
             off.",
            share * 100.0
        )
    })
}

/// How the first layer of a group of objects was made, for the brim to go
/// round what each of them has on the bed.
pub(crate) struct FirstLayerMade {
    /// The group, as `crate::layering::Layering::group_of` numbers it.
    pub(crate) group: usize,
    /// Whether it lies on a raft, where it has no brim.
    pub(crate) on_raft: bool,
    pub(crate) printable: crate::printable::Printable,
    pub(crate) planes: Vec<f64>,
    pub(crate) heights: crate::layer_heights::LayerHeights,
    pub(crate) making: edge_slice::Making,
    /// What its outlines and its holes were grown by
    /// (`xy_contour_compensation`, `xy_hole_compensation`), but for the
    /// painted objects, which stay as cut.
    pub(crate) resized: (i64, i64),
    pub(crate) as_cut: Vec<usize>,
    /// The outer wall's width and spacing, for each object by its place on
    /// the plate, and the amount it was shrunk by against elephant foot,
    /// where it was.
    pub(crate) shrunk: Option<(Vec<(usize, i64)>, i64)>,
    pub(crate) elephant_foot: f64,
    pub(crate) elephant_layers: usize,
}

/// A group of objects that stand on a raft.
#[derive(Clone, Debug)]
pub(crate) struct OverRaft {
    /// The group, as `crate::layering::Layering::group_of` numbers it.
    pub(crate) group: usize,
    /// The regions of its objects.
    pub(crate) keys: Vec<usize>,
    /// The tops of its objects' own layers, in mm over the bed.
    pub(crate) tops: Arc<[f64]>,
    /// How many layers the raft has, those in the gap over it left out.
    pub(crate) layers: usize,
}

/// What slicing a group of objects at their layers gives: everything
/// up to the order of tools, the prime tower, skirt and brim, which are
/// worked out for the plate as a whole (`crate::layering::slice_groups`
/// lays the groups' layers together).
pub(crate) struct ObjectStage {
    /// The objects with nothing on some layer.
    pub(crate) found: Vec<crate::empty_layers::Found>,
    /// The objects with a mesh open too wide.
    pub(crate) open: Vec<crate::open_outlines::Found>,
    /// What is laid in thinner layers, by slot (`crate::sublayers`).
    pub(crate) rises: crate::sublayers::Rises,
    /// The filaments, from 0, of the walls and the sparse infill of a region
    /// in a mix on each layer.
    pub(crate) mixes: BTreeMap<usize, Vec<(usize, usize)>>,
    pub(crate) planes: Vec<f64>,
    pub(crate) heights: crate::layer_heights::LayerHeights,
    /// How each group's first layer was made.
    pub(crate) first_layers: Vec<FirstLayerMade>,
    /// The groups that stand on a raft.
    pub(crate) rafts: Vec<OverRaft>,
    /// The layers of its objects, where they are not simply the plate's.
    pub(crate) own_layers: Vec<edge_gcode::OwnLayers>,
    /// The ground the brim fins of its objects take.
    pub(crate) brim_feet: Vec<crate::beside::BrimFeet>,
    pub(crate) layers: Vec<edge_slice::LayerRegions>,
    pub(crate) modelled: Vec<Vec<ExPolygon>>,
    pub(crate) keys: Vec<usize>,
    pub(crate) used: Vec<usize>,
    pub(crate) shares: Vec<Vec<Vec<ExPolygon>>>,
    pub(crate) stages: Vec<crate::regions::StageSettings>,
    pub(crate) plate_stages: crate::regions::StageSettings,
    pub(crate) walls_by: Vec<Vec<Perimeters>>,
    pub(crate) surfaces_by: Vec<Vec<Vec<Surface>>>,
    pub(crate) fills_by: Vec<Vec<Vec<ExtrusionPath>>>,
    /// What more fill its short layers were given; empty where none is
    /// asked for (`crate::short_layers`).
    pub(crate) given: Vec<Option<edge_gcode::GivenFill>>,
    pub(crate) shelter: Vec<Vec<ExPolygon>>,
    pub(crate) contours: Vec<Vec<edge_contour::LayerProfiles>>,
    /// The curved tops laid, for the check of the finished file.
    pub(crate) curved_blocks: Vec<crate::tops::apply::Block>,
    /// Whether an object is laid with Z contouring.
    pub(crate) contoured: bool,
    pub(crate) supports: Vec<Vec<ExtrusionPath>>,
    pub(crate) support_islands: Vec<Vec<ExPolygon>>,
    pub(crate) hanging: Vec<edge_support::Hanging>,
    /// The group (`crate::layering::Layering::groups`, from 1; 0 the
    /// plate's) each support line is of. Empty where there is one.
    pub(crate) support_group: Vec<Vec<usize>>,
    /// The filament each support line is asked to be laid in, from 1, and
    /// 0 where any will do.
    pub(crate) support_filament: Vec<Vec<usize>>,
    /// The object each support line holds up, by its place on the plate.
    pub(crate) support_owner: Vec<Vec<usize>>,
    /// How the objects were cut.
    pub(crate) cutting: crate::conflicts::Cutting,
    /// What lays those any will do for, on nozzles of two sizes.
    pub(crate) support_leans: Vec<Vec<Option<crate::support_filaments::Lean>>>,
    /// Which support lines are the body's stripes in woven layers.
    pub(crate) support_woven: Vec<Vec<bool>>,
    /// What `support_filament_matching` goes by, until it is done.
    pub(crate) matching: Option<crate::support_matching::Matching>,
    pub(crate) support: SupportSettings,
    pub(crate) infill: InfillSettings,
    pub(crate) object_filaments: Vec<usize>,
    pub(crate) quality_notes: Vec<String>,
    pub(crate) size_notes: Vec<String>,
    /// The mixes that go several layers at a time.
    pub(crate) together: crate::mixed::Together,
    /// What was settled of how parts are hollowed, of how high those from
    /// two nozzles are laid, and of the curved tops.
    pub(crate) laying_remarks: Vec<String>,
    /// What a nozzle the first layer is too thin for lays on the bed.
    pub(crate) beds: crate::bed_slabs::Beds,
    /// Whether paint too narrow to be laid went to what is beside it.
    pub(crate) shared_anew: bool,
    pub(crate) paint_notes: Vec<String>,
    pub(crate) code_notes: Vec<String>,
    /// What to look at before printing, with the object in the project
    /// each is about.
    pub(crate) warnings: Vec<(usize, Warning)>,
    /// Slicing, cutting, painting, walls, supports, telling surfaces
    /// apart, and fill with them.
    pub(crate) times: [Duration; 7],
    pub(crate) body_keys: Vec<usize>,
    /// Where groups of objects of their own heights are laid together:
    /// what lies under each layer's objects, each on its own layer below.
    /// None where the layer below is what lies under them.
    pub(crate) below: Option<Vec<Vec<ExPolygon>>>,
    /// What of each layer comes to lie on support material; empty where
    /// nothing is laid any differently for it (`over_support_surfaces`).
    pub(crate) landings: Vec<Landing>,
    /// What lies under the slabs of each slot, by layer; empty without any.
    pub(crate) ground: Vec<Vec<Option<Vec<ExPolygon>>>>,
}

impl ObjectStage {
    /// The objects put over the layers of `raft`, whose lines, and those
    /// of the gap over it, are in `supports` already.
    fn over(mut self, raft: &edge_support::Raft) -> Self {
        fn raised<T: Clone + Default>(layers: &mut Vec<T>, under: usize) {
            if !layers.is_empty() {
                layers.splice(0..0, vec![T::default(); under]);
            }
        }
        let under = raft.count();
        self.cutting.under = under;
        let own = self.heights.all().len();
        self.heights = self.heights.over(raft.heights());
        self.rafts = vec![OverRaft {
            group: 0,
            keys: self.keys.clone(),
            tops: (under..under + own)
                .map(|index| self.heights.top_of(index))
                .collect(),
            layers: raft.layers.len(),
        }];
        self.own_layers = vec![edge_gcode::OwnLayers {
            raft: raft.layers.len(),
            tops: Arc::clone(&self.rafts[0].tops),
        }];
        let bottom = self.planes.first().copied().unwrap_or(0.0);
        self.planes.splice(0..0, vec![bottom; under]);
        let empty = edge_slice::LayerRegions {
            z: bottom,
            regions: Vec::new(),
            by_filament: Vec::new(),
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        self.layers.splice(0..0, vec![empty; under]);
        raised(&mut self.modelled, under);
        for layers in &mut self.shares {
            raised(layers, under);
        }
        for layers in &mut self.walls_by {
            raised(layers, under);
        }
        for layers in &mut self.surfaces_by {
            raised(layers, under);
        }
        for layers in &mut self.fills_by {
            raised(layers, under);
        }
        raised(&mut self.given, under);
        for layers in &mut self.contours {
            raised(layers, under);
        }
        for layers in self.rises.values_mut() {
            raised(layers, under);
        }
        raised(&mut self.shelter, under);
        raised(&mut self.landings, under);
        for layers in &mut self.ground {
            raised(layers, under);
        }
        self
    }
}

/// What [`plate_facts`] works from.
struct PlateInput<'a> {
    /// What each skirt goes round, and how far from it the last loop ends.
    rounds: &'a [(&'a [Point2], f64)],
    /// The first layer's islands, as modelled.
    first: &'a [ExPolygon],
    brim: &'a [ExtrusionLoop],
    /// The prime tower's corners on the first layer, brim included.
    tower: &'a [Point2],
    /// Each object's bounds across the bed, and its middle.
    objects: &'a [(Point2, Point2, Point2)],
}

/// The plate's first-layer hull, the middle of its objects' first layers
/// and whether it reaches into the printer's head-wrap detection zone, as
/// the reference works them out for the start G-code (GCode.cpp
/// `_do_export`; Print.cpp `_make_skirt`, `finalize_first_layer_convex_hull`).
///
/// The skirt's hull is there whenever `skirt_height` is above 0, loops or
/// none: the hull of everything the skirt goes round (the outlines up to
/// its height, support, the brim's ground and, the skirt being one round
/// everything, the tower) grown to the skirt's last loop, half a line out.
/// To it the first layer's islands, the brim's ground and the tower's
/// corners are added. The brim's ground is taken as the hull of its lines
/// grown by half a line.
fn plate_facts(
    input: PlateInput<'_>,
    adhesion: &AdhesionSettings,
    settings: &Settings,
) -> Result<edge_gcode::Plate, Failure> {
    let round = edge_clip::Join::Round {
        tolerance: scaled(0.1),
    };
    let hull_of = |points: Vec<Point2>| -> Option<ExPolygon> {
        let contour = edge_geom::convex_hull(points);
        (contour.points.len() >= 3).then(|| ExPolygon {
            contour,
            holes: Vec::new(),
        })
    };
    let grown = |hull: Option<ExPolygon>, by: f64| -> Result<Vec<Point2>, Failure> {
        let Some(hull) = hull else {
            return Ok(Vec::new());
        };
        Ok(edge_clip::offset(&[hull], scaled(by), round)?
            .into_iter()
            .flat_map(|region| region.contour.points)
            .collect())
    };
    let brim_ground = match input.brim.first() {
        Some(line) => grown(
            hull_of(
                input
                    .brim
                    .iter()
                    .flat_map(|line| line.polygon.points.clone())
                    .collect(),
            ),
            line.flow.spacing / 2.0,
        )?,
        None => Vec::new(),
    };
    let contours = |layers: &[&[ExPolygon]]| -> Vec<Point2> {
        layers
            .iter()
            .flat_map(|layer| layer.iter())
            .flat_map(|island| island.contour.points.iter().copied())
            .collect()
    };
    let mut points = Vec::new();
    if adhesion.skirt_height > 0 || adhesion.has_skirt(0) {
        for (round, reach) in input.rounds {
            points.extend(grown(hull_of(round.to_vec()), *reach)?);
        }
    }
    let first = contours(&[input.first]);
    points.extend(first.iter().copied());
    points.extend(brim_ground.iter().copied());
    points.extend(input.tower.iter().copied());
    let hull = hull_of(points);
    let box_of = |points: &mut dyn Iterator<Item = &Point2>| {
        points.fold(None, |box_: Option<[f64; 4]>, point| {
            let (x, y) = (unscaled(point.x), unscaled(point.y));
            let [a, b, c, d] = box_.unwrap_or([x, y, x, y]);
            Some([a.min(x), b.min(y), c.max(x), d.max(y)])
        })
    };
    let first_layer_box = hull
        .as_ref()
        .and_then(|hull| box_of(&mut hull.contour.points.iter()));
    let first_layer_centre = box_of(&mut first.iter().chain(&brim_ground))
        .map(|[a, b, c, d]| [(a + c) / 2.0, (b + d) / 2.0]);
    // An object's box, or the first layer's hull, with an edge in the zone
    // (the reference's `intersection_pl` of their outlines with it).
    let zone: Vec<Point2> = settings
        .texts("head_wrap_detect_zone")
        .unwrap_or(&[])
        .iter()
        .filter_map(|corner| {
            let (x, y) = corner.trim().split_once('x')?;
            Some(Point2::from_mm(
                x.trim().parse().ok()?,
                y.trim().parse().ok()?,
            ))
        })
        .collect();
    let in_head_wrap_detect_zone = zone.len() >= 3 && {
        let zone = [ExPolygon {
            contour: Polygon { points: zone },
            holes: Vec::new(),
        }];
        let closed = |corners: Vec<Point2>| {
            let mut line = corners.clone();
            line.extend(corners.first().copied());
            line
        };
        let mut outlines: Vec<Vec<Point2>> = (input.objects.iter())
            .map(|(lo, hi, _)| {
                closed(vec![
                    *lo,
                    Point2 { x: hi.x, y: lo.y },
                    *hi,
                    Point2 { x: lo.x, y: hi.y },
                ])
            })
            .collect();
        if let Some(hull) = &hull {
            outlines.push(closed(hull.contour.points.clone()));
        }
        !edge_clip::clip_lines(&outlines, &zone)?.is_empty()
    };
    Ok(edge_gcode::Plate {
        labels: Vec::new(),
        own_towers: false,
        brim_flow: Vec::new(),
        outer_first: Vec::new(),
        tower_at: None,
        by_object: Vec::new(),
        nozzles: None,
        named: None,
        first_layer_box,
        first_layer_centre,
        in_head_wrap_detect_zone,
        objects: (input.objects.iter())
            .map(|(lo, hi, _)| {
                [
                    unscaled(lo.x),
                    unscaled(lo.y),
                    unscaled(hi.x),
                    unscaled(hi.y),
                ]
            })
            .collect(),
    })
}

/// Each copy on the plate as the file labels it for cancelling (GCode.cpp
/// `assign_object_and_instance_ids`, `PrintInstance::get_convex_hull_2d`):
/// numbered object by object in the project's order, each one's copies in
/// theirs, as the reference's print numbers them; its outline the convex
/// hull of its mesh across the bed, thinned by `exclude_object_tolerance`
/// and rounded to 0.1 mm; its middle that of its box. `meshes` and
/// `labels` go together, copy by copy; with no labels nothing is
/// labelled.
fn object_labels(
    meshes: &[&Mesh],
    labels: &[crate::InstanceLabel],
    middles: &[[i64; 2]],
    lifts: &[f64],
    settings: &Settings,
) -> Result<Vec<edge_gcode::ObjectLabel>, Failure> {
    if labels.len() != meshes.len() {
        return Ok(Vec::new());
    }
    let tolerance = settings
        .float("exclude_object_tolerance")?
        .unwrap_or(0.5)
        .max(0.0);
    let mut order: Vec<usize> = (0..labels.len()).collect();
    order.sort_by_key(|at| (labels[*at].object, labels[*at].copy));
    let mut out: Vec<edge_gcode::ObjectLabel> = Vec::with_capacity(order.len());
    let (mut object, mut last, mut copy) = (0, None, 0);
    for (unique, at) in order.into_iter().enumerate() {
        let label = &labels[at];
        match last {
            Some(previous) if previous == label.object => copy += 1,
            Some(_) => {
                object += 1;
                copy = 0;
            }
            None => {}
        }
        last = Some(label.object);
        let mesh = meshes[at];
        let centre = mesh.bounds().map_or([0.0; 2], |(lo, hi)| {
            [
                (f64::from(lo[0]) + f64::from(hi[0])) / 2.0,
                (f64::from(lo[1]) + f64::from(hi[1])) / 2.0,
            ]
        });
        let corners = mesh
            .vertices
            .iter()
            .map(|v| Point2::from_mm(f64::from(v[0]), f64::from(v[1])));
        out.push(edge_gcode::ObjectLabel {
            name: label.name.clone(),
            object,
            copy,
            unique,
            identify: label.identify,
            centre,
            // Copies in a row tie in the order they are printed in
            // (`chain_print_object_instances`), and a unit more or less, as
            // the corners round, turns the row round.
            shift: middles.get(at).map(|&[x, y]| Point2 { x, y }),
            hull: edge_gcode::label_outline(corners, tolerance),
            bounds: mesh.bounds().map_or([0.0; 6], |(lo, hi)| {
                let mut bounds = [lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]].map(f64::from);
                bounds[5] += lifts.get(at).copied().unwrap_or(0.0);
                bounds
            }),
        });
    }
    Ok(out)
}

/// How much of its brim each copy lays, by its label (`labelled`, the
/// objects' places in the labels' order), where an object sets a
/// `brim_flow_ratio` of its own; empty where none does.
fn brim_flows(
    labelled: &[usize],
    own: &[crate::OwnObject],
    settings: &Settings,
) -> Result<Vec<f64>, Failure> {
    let ratio = |settings: &Settings| -> Result<f64, Failure> {
        Ok(settings.float("brim_flow_ratio")?.unwrap_or(1.0))
    };
    let plate = ratio(settings)?;
    let flows = (labelled.iter())
        .map(|at| {
            (own.iter().find(|own| own.object == *at))
                .and_then(|own| crate::regions::object_brim(settings, own))
                .map_or(Ok(plate), |theirs| ratio(&theirs))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match flows.iter().all(|flow| *flow == plate) {
        true => Vec::new(),
        false => flows,
    })
}

/// What a skirt or a brim is laid at where the plate sets no speed for it,
/// an object's own at the object's (GCode.cpp `generate_skirt`, after
/// `m_config.apply(print_object.config())`).
const SKIRT_SPEED: &str = "support_speed";

/// By label as [`brim_flows`] has them, what each copy's object sets in the
/// place of its filament's settings, and how fast its own skirt goes
/// (`support_speed`); empty where none does.
fn own_values(labelled: &[usize], own: &[crate::OwnObject]) -> Vec<Vec<(String, String)>> {
    let of: Vec<Vec<(String, String)>> = (labelled.iter())
        .map(|at| {
            (own.iter().find(|own| own.object == *at)).map_or(Vec::new(), |own| {
                (own.settings.iter())
                    .filter(|(key, _)| edge_config::object_own::is_one(key) || key == SKIRT_SPEED)
                    .cloned()
                    .collect()
            })
        })
        .collect();
    match of.iter().all(Vec::is_empty) {
        true => Vec::new(),
        false => of,
    }
}

/// Which copies lay their outer walls first on the bed, by label as
/// [`brim_flows`] has them: those with a brim outside alone, so that the
/// nozzle goes on inward from it, whatever `wall_sequence` says
/// (PerimeterGenerator.cpp `brim_puts_outer_walls_first`). Empty where none
/// does.
fn outer_walls_first(
    labelled: &[usize],
    own: &[crate::OwnObject],
    settings: &Settings,
) -> Result<Vec<bool>, Failure> {
    let first = |settings: &Settings| -> Result<bool, Failure> {
        Ok(settings.text("brim_type") == Some("outer_only")
            && settings.float("brim_width")?.unwrap_or(0.0) > 0.0)
    };
    let plate = first(settings)?;
    let firsts = (labelled.iter())
        .map(|at| {
            (own.iter().find(|own| own.object == *at))
                .and_then(|own| crate::regions::object_brim(settings, own))
                .map_or(Ok(plate), |theirs| first(&theirs))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(match firsts.contains(&true) {
        true => firsts,
        false => Vec::new(),
    })
}

/// One object's first layer, as a sliced file's boxes give it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FirstLayer {
    /// Least x, y and greatest x, y, in mm.
    pub bbox: [f64; 4],
    /// The area it covers, in mm².
    pub area: f64,
}

impl Sliced {
    /// The head that prints `filament`, both from 0, on a printer with one
    /// for each: the one of its number, which is its tool's here
    /// ([`Self::tools`]); in a print mode the mode's.
    fn head_of(&self, filament: usize) -> usize {
        (self.in_mode.as_ref()).map_or(filament, |own| own.mode.head())
    }

    /// Each object on the plate as the project lists its printable copies
    /// (`edge_3mf::Project::instance_meshes`), cut through the middle of
    /// the first layer: its box and area there (PrintObject.cpp
    /// `get_first_layer_bbox`, of the layer as sliced); none for one that
    /// does not reach it. Empty for a bare model, which is one object.
    pub fn first_layer_objects(&self) -> Vec<Option<FirstLayer>> {
        // On a raft the object's first is a layer like the others.
        let z_of = |object: usize| {
            let raised = self.seams.lifts.get(object).is_some_and(|lift| *lift > 0.0);
            let first = if raised {
                self.layer_height
            } else {
                self.height_of(0)
            };
            self.seams.floor + first / 2.0
        };
        let box_of = |points: &[Point2]| {
            let mut bbox = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            for point in points {
                let (x, y) = (unscaled(point.x), unscaled(point.y));
                bbox = [
                    bbox[0].min(x),
                    bbox[1].min(y),
                    bbox[2].max(x),
                    bbox[3].max(y),
                ];
            }
            bbox
        };
        // The brim's loops on the first layer: an object with a brim is
        // boxed by its brim (`firstLayerObjectBrimBoundingBox`).
        let brims: Vec<[f64; 4]> = self
            .around
            .first()
            .into_iter()
            .flatten()
            .filter(|lap| lap.role == edge_extrusion::Role::Brim)
            .map(|lap| {
                // To the line's outer edge.
                let [a, b, c, d] = box_of(&lap.polygon.points);
                let half = lap.flow.width / 2.0;
                [a - half, b - half, c + half, d + half]
            })
            .collect();
        let overlaps = |a: &[f64; 4], b: &[f64; 4]| {
            a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
        };
        (self
            .seams
            .parts
            .par_iter()
            .zip(&self.seams.frames)
            .enumerate())
        .map(|(object, (parts, &(_, _, middle)))| {
            let mut solid = Mesh::default();
            let on_bed =
                edge_mesh::Transform::translation([unscaled(middle.x), unscaled(middle.y), 0.0]);
            let surface = &parts.surface;
            solid.append(&surface.parts, &surface.to_cutting.then(&on_bed));
            let layer = edge_slice::slice(&solid, &[z_of(object)]).pop()?;
            let area: f64 = layer.polygons.iter().map(Polygon::signed_area_mm2).sum();
            let points: Vec<Point2> = (layer.polygons.iter())
                .flat_map(|polygon| polygon.points.iter().copied())
                .collect();
            let mut bbox = box_of(&points);
            if bbox[0] > bbox[2] {
                return None;
            }
            let own = bbox;
            for brim in brims.iter().filter(|brim| overlaps(brim, &own)) {
                bbox = [
                    bbox[0].min(brim[0]),
                    bbox[1].min(brim[1]),
                    bbox[2].max(brim[2]),
                    bbox[3].max(brim[3]),
                ];
            }
            Some(FirstLayer { bbox, area })
        })
        .collect()
    }

    /// How thick layer `index` is, in mm.
    pub fn height_of(&self, index: usize) -> f64 {
        self.heights.height_of(index)
    }

    /// Each copy on the plate from above: its bounds and its middle.
    pub(crate) fn copies_from_above(&self) -> &[(Point2, Point2, Point2)] {
        &self.seams.frames
    }

    /// The top of layer `index` above the bed, in mm.
    pub fn top_of(&self, index: usize) -> f64 {
        self.heights.top_of(index)
    }

    /// How far a raft lifts an object, and how high over the bed its layers
    /// begin without one, in mm.
    pub(crate) fn stands(&self, object: usize) -> (f64, f64) {
        let lift = self.seams.lifts.get(object).copied().unwrap_or(0.0);
        (lift, self.seams.floor)
    }

    /// For each entry, whether it is the first on its layer.
    pub(crate) fn starts(&self) -> Vec<bool> {
        let mut begun = vec![false; self.layers.len()];
        (self.entries.iter())
            .map(|turn| !std::mem::replace(&mut begun[turn.layer], true))
            .collect()
    }

    /// The pass layer `index` is printed in with others, if it is.
    fn pass_of(&self, index: usize) -> Option<edge_gcode::Pass> {
        let anchor = self.passes.anchor(index);
        let members = self.passes.members(anchor);
        (members.len() > 1).then(|| {
            let top = self.top_of(members.end - 1);
            edge_gcode::Pass {
                anchor: self.top_of(anchor),
                top,
                height: top
                    - anchor
                        .checked_sub(1)
                        .map_or(0.0, |below| self.top_of(below)),
            }
        })
    }

    /// What the entries of the layers a brim is laid on with a slab
    /// ([`Self::own_brims`]) lay round the parts: the skirt, where it is
    /// theirs, and their own brims. `shared` is [`Self::shared_brim`]'s.
    fn with_brims(
        &self,
        shared: &[(Vec<ExtrusionLoop>, Vec<ExtrusionPath>)],
        lays_around: &dyn Fn(usize) -> bool,
    ) -> std::collections::BTreeMap<usize, Vec<ExtrusionLoop>> {
        let layers: BTreeSet<usize> = (self.own_brims.iter().zip(&self.entries))
            .filter(|(brims, _)| !brims.is_empty())
            .map(|(_, turn)| turn.layer)
            .collect();
        (self.own_brims.iter().zip(&self.entries).enumerate())
            .filter(|(_, (_, turn))| layers.contains(&turn.layer))
            .map(|(entry, (brims, turn))| {
                let mut lines: Vec<ExtrusionLoop> = match shared.get(entry) {
                    Some((around, _)) => around.clone(),
                    None if lays_around(entry) => (self.around[turn.layer].iter())
                        .filter(|line| line.role != Role::Brim)
                        .cloned()
                        .collect(),
                    None => Vec::new(),
                };
                lines.extend(brims.iter().cloned());
                (entry, lines)
            })
            .collect()
    }

    /// The first layer's entries' skirt and brim loops, and their
    /// support lines with the stretches of brim that go before them, where
    /// the brim is shared out by filament (`brim_shares`): each piece to
    /// the first entry on the first layer in its filament, laid after the
    /// tool change and before anything else there (GCode.cpp
    /// `process_layer`, the chameleon brim's block). A piece in a filament
    /// with no turn on the first layer goes to the tool that starts it.
    /// Empty where the brim is not shared out.
    /// Skirts round each copy are shared out as well, on every layer they
    /// are on.
    fn shared_brim(&self) -> Vec<(Vec<ExtrusionLoop>, Vec<ExtrusionPath>)> {
        let own_skirts = !self.own_skirts.is_empty();
        let skirt_at = self.skirt_turn.first().copied().flatten().unwrap_or(0);
        let whole: Vec<(usize, edge_adhesion::BrimPiece)>;
        let shares = match &self.brim_shares {
            Some(shares) => shares,
            // The skirt in a later turn than the brim's.
            None if skirt_at > 0 || own_skirts => {
                let brim = (self.around.first())
                    .map_or(&[][..], |lines| &lines[self.skirt_loops.min(lines.len())..]);
                let first = (self.entries.first()).map_or(1, |turn| self.slots[turn.filament]);
                whole = (brim.iter().cloned())
                    .map(|line| (first, edge_adhesion::BrimPiece::Whole(line)))
                    .collect();
                &whole
            }
            None => return Vec::new(),
        };
        let first: Vec<usize> = (self.entries.iter())
            .take_while(|turn| turn.layer == 0)
            .map(|turn| self.slots[turn.filament])
            .collect();
        let mut parts: Vec<(Vec<ExtrusionLoop>, Vec<ExtrusionPath>)> =
            vec![(Vec::new(), Vec::new()); first.len().max(self.own_skirts.len())];
        let Some((start, _)) = parts.get_mut(skirt_at) else {
            return Vec::new();
        };
        let skirt = self.around.first().map_or(&[][..], |around| {
            &around[..self.skirt_loops.min(around.len())]
        });
        if own_skirts {
            for ((lines, _), own) in parts.iter_mut().zip(&self.own_skirts) {
                lines.clone_from(own);
            }
            for ((_, open), cut) in parts.iter_mut().zip(&self.cut_skirts) {
                open.extend(cut.iter().cloned());
            }
        } else {
            start.extend(skirt.iter().cloned());
        }
        for (filament, piece) in shares {
            let at = first.iter().position(|own| own == filament).unwrap_or(0);
            match piece {
                edge_adhesion::BrimPiece::Whole(line) => parts[at].0.push(line.clone()),
                edge_adhesion::BrimPiece::Stretch(line) => parts[at].1.push(line.clone()),
            }
        }
        for (entry, (_, support)) in parts.iter_mut().enumerate() {
            support.extend(self.supports_in(entry).cloned());
        }
        parts
    }

    /// Which of its layer's support lines are laid in turn `entry`.
    fn support_lines_in(&self, entry: usize) -> impl Iterator<Item = usize> + '_ {
        let layer = self.entries[entry].layer;
        // Not always the one after another layer's: the turns of a shared
        // pass go from layer to layer and back (`crate::shared_pass`).
        let pass = self.passes.anchor(layer);
        let starts = (self.entries[..entry].iter().rev())
            .take_while(|turn| self.passes.anchor(turn.layer) == pass)
            .all(|turn| turn.layer != layer);
        let turns = self.support_turn.get(layer);
        (0..self.supports[layer].len()).filter(move |line| match turns {
            Some(turns) => turns[*line] == entry,
            None => starts,
        })
    }

    /// The support lines laid in turn `entry`.
    pub(crate) fn supports_in(&self, entry: usize) -> impl Iterator<Item = &ExtrusionPath> + '_ {
        let lines = &self.supports[self.entries[entry].layer];
        self.support_lines_in(entry).map(move |line| &lines[line])
    }

    /// The part's outline on each layer as modelled.
    pub fn outlines(&self) -> Vec<&[ExPolygon]> {
        (0..self.layers.len())
            .map(|index| {
                self.modelled
                    .get(index)
                    .map_or(self.layers[index].regions.as_slice(), Vec::as_slice)
            })
            .collect()
    }

    /// The part of layer `layer` printed in filament `filament`, an index
    /// into `used`.
    pub fn share(&self, filament: usize, layer: usize) -> &[ExPolygon] {
        match self.shares.get(filament) {
            Some(own) => &own[layer],
            None => &self.layers[layer].regions,
        }
    }

    /// Every filament's walls and fill on a layer taken together, by
    /// layer. One filament's are given as they are.
    pub fn combined(&self) -> (Cow<'_, [Perimeters]>, Cow<'_, [Vec<ExtrusionPath>]>) {
        if self.slots.len() <= 1 {
            return (
                Cow::Borrowed(&self.walls_by[0]),
                Cow::Borrowed(&self.fills_by[0]),
            );
        }
        let (perimeters, fills): (Vec<Perimeters>, Vec<Vec<ExtrusionPath>>) =
            (0..self.layers.len())
                .map(|index| {
                    let mut all = Perimeters::default();
                    let mut fill = Vec::new();
                    for filament in 0..self.slots.len() {
                        let own = &self.walls_by[filament][index];
                        let from = all.loops.len();
                        all.islands.extend(
                            own.islands
                                .iter()
                                .map(|island| island.start + from..island.end + from),
                        );
                        all.loops.extend(own.loops.iter().cloned());
                        all.infill.extend(own.infill.iter().cloned());
                        all.infill_no_overlap
                            .extend(own.infill_no_overlap.iter().cloned());
                        fill.extend(self.fills_by[filament][index].iter().cloned());
                    }
                    (all, fill)
                })
                .unzip();
        (Cow::Owned(perimeters), Cow::Owned(fills))
    }

    /// Whether lines of one layer differ in height, so that each says its
    /// own: objects of their own layer heights, slabs, or a prime tower whose
    /// layers without a change are laid as one (GCode.cpp
    /// `tower_height_tag`).
    fn states_heights(&self) -> bool {
        self.below.is_some()
            || !self.ground.is_empty()
            || !self.tower_settings.combined_most.is_empty()
    }

    /// Whether some lines are laid thinner or thicker than their layer while
    /// the layers are the print's own: a mixed filament's passes, or infill
    /// laid for several layers at once (`infill_combination`).
    fn lays_other_heights(&self) -> bool {
        let thicker = |(layer, paths): (usize, &Vec<ExtrusionPath>)| {
            let height = self.height_of(layer);
            paths.iter().any(|path| {
                matches!(
                    path.role,
                    edge_extrusion::Role::SparseInfill | edge_extrusion::Role::SolidInfill
                ) && path.flow.height > height + 1e-4
            })
        };
        self.thin_passes
            || (self.fills_by.iter()).any(|layers| layers.iter().enumerate().any(thicker))
    }

    /// The prime towers that stand each beside a copy, printed object by
    /// object, in the order they are printed.
    pub fn own_towers(&self) -> Vec<crate::object_towers::OwnTower> {
        (self.object_towers.iter())
            .filter_map(|own| {
                let laid = own.tower.layers.iter();
                Some(crate::object_towers::OwnTower {
                    name: own.name.clone(),
                    ground: own.tower.footprint?,
                    layers: (laid.clone())
                        .filter(|layer| !layer.finish.is_empty() || !layer.changes.is_empty())
                        .count(),
                    changes: laid.map(|layer| layer.changes.len()).sum(),
                })
            })
            .collect()
    }

    /// What the settings asked for that is not done, each with what is
    /// done instead.
    pub fn notes(&self) -> impl Iterator<Item = &String> {
        self.print
            .unsupported
            .iter()
            .chain(&self.adhesion.unsupported)
            .chain(&self.support.unsupported)
            .chain(&self.infill.unsupported)
            .chain(&self.order_notes)
            .chain(&self.paint_notes)
            .chain(&self.code_notes)
            // What the tower does not do matters only where there is one.
            .chain(
                self.tower_settings
                    .unsupported
                    .iter()
                    .filter(|_| self.tower.footprint.is_some()),
            )
    }

    /// Every note of what is not done, with the fill pattern that had to
    /// be replaced first: all there is to say of the settings this print
    /// was sliced with that it does not follow.
    pub fn gaps(&self) -> Vec<String> {
        let pattern = self.infill.unsupported_pattern.as_ref().map(|pattern| {
            format!("sparse_infill_pattern \"{pattern}\": grid is used in its place")
        });
        pattern.into_iter().chain(self.notes().cloned()).collect()
    }

    /// The filaments in use that the printer has no tool for.
    /// A printer of one nozzle that takes every filament in turn
    /// (`single_extruder_multi_material`) has a tool number for each of
    /// them, and none is listed; nor on one whose nozzles the filaments
    /// were shared out over (a Bambu Lab printer of two, or with a rack).
    pub fn without_a_tool(&self) -> impl Iterator<Item = usize> + '_ {
        self.used
            .iter()
            .copied()
            .filter(|filament| !self.print.single_nozzle && *filament > self.print.tools)
            .filter(|_| self.plate_facts.nozzles.is_none())
    }

    /// The settings with the nozzle the grouping put each filament on, where
    /// the process's values go by it (`process_extruder_values`, or read by
    /// tool and nozzle size, `edge_config::variants::reads_by_tool`): on an
    /// automatic map the project's own says nothing of this plate. With the
    /// flows of those nozzles, where they differ.
    fn with_settled_map<'a>(&self, settings: &'a Settings) -> Cow<'a, Settings> {
        let mut settings = Cow::Borrowed(settings);
        if let Some(flows) = &self.flow_settings {
            settings.to_mut().overlay(flows);
        }
        let split = settings.flag("process_extruder_values").ok().flatten() == Some(true)
            || edge_config::variants::reads_by_tool(&settings);
        match &self.plate_facts.nozzles {
            Some(map) if split => {
                let extruders = map.extruders.iter().map(u32::to_string).collect();
                (settings.to_mut()).insert("filament_map", Value::Many(extruders));
            }
            _ => {}
        }
        settings
    }

    /// How thin a part of the layer below each slot's walls take not to have
    /// been printed (`edge_perimeter::WallSettings::unprintable`); None where
    /// overhanging walls are not told apart. `smallest` is the printer's
    /// smallest nozzle.
    fn unprintable(&self, smallest: Option<f64>) -> Result<Vec<Option<f64>>, Failure> {
        let vase = crate::spiral::on(&self.settings)?;
        let of = |settings: &Settings| -> Result<Option<f64>, Failure> {
            let mut walls = WallSettings::from_settings(settings)?;
            if let Some(smallest) = smallest {
                walls.set_smallest_nozzle(smallest);
            }
            Ok((walls.detect_overhang_wall).then(|| walls.unprintable(vase)))
        };
        let plate = of(&self.settings)?;
        (self.keys.iter())
            .map(|key| match self.regions.own(*key) {
                Some(region) => of(&region.settings),
                None => Ok(plate),
            })
            .collect()
    }

    /// How much plastic a second the slowest of each layer's outer walls
    /// takes at its set speed, in mm³/s; none for a layer without a wall
    /// (Print.cpp `consistent_layer_time_conditioning`).
    fn outer_rates(
        &self,
        prints: &[PrintSettings],
        region_prints: &[PrintSettings],
        region_of: &[Option<usize>],
    ) -> Result<Vec<Option<f64>>, Failure> {
        let mut rates: Vec<Option<f64>> = vec![None; self.layers.len()];
        for (slot, key) in self.keys.iter().enumerate() {
            let own = match self.regions.own(*key) {
                Some(region) => Some(WallSettings::from_settings(&region.settings)?),
                None => None,
            };
            let walls = own.as_ref().unwrap_or(&self.walls);
            let print = (region_of[slot].and_then(|at| region_prints.get(at)))
                .or_else(|| prints.get(self.slots[slot] - 1));
            let speed = print.map_or(0.0, |print| print.outer_wall_speed);
            for (index, rate) in rates.iter_mut().enumerate() {
                if speed <= 0.0 || self.walls_by[slot][index].loops.is_empty() {
                    continue;
                }
                let flow = walls.params(self.height_of(index), index == 0)?.outer;
                let takes = flow.mm3_per_mm() * speed;
                *rate = Some(rate.map_or(takes, |rate| rate.min(takes)));
            }
        }
        Ok(rates)
    }

    /// The preview pictures the settings ask for in the G-code, to be put
    /// there with [`crate::with_pictures`] by whoever can draw them. None
    /// for a Bambu Lab printer, whose file has its settings in their place
    /// (GCode.cpp `_do_export`) and its pictures beside it in the
    /// `.gcode.3mf`.
    pub fn pictures_wanted(&self) -> Result<Vec<crate::PictureWanted>, String> {
        if self.print.bambu {
            return Ok(Vec::new());
        }
        crate::pictures_wanted(&self.settings)
    }

    /// The print as G-code, with `produced_at` as the time in its first
    /// line. Nothing is returned for a print that would leave the bed.
    pub fn gcode(&self, produced_at: &str) -> Result<Gcode, Failure> {
        self.gcode_with(produced_at, true)
    }

    /// The same, with what the filament and the printer's time cost left
    /// out unless `prices` (Print.cpp `set_gcode_filament_prices`).
    pub fn gcode_with(&self, produced_at: &str, prices: bool) -> Result<Gcode, Failure> {
        // Whole or not at all: a file cut short by an error must never be
        // left where it could be sent to a printer.
        let mut text = Vec::new();
        let (summary, timings) = self.laid_out(produced_at, prices, |laid| {
            self.seams.scene(
                laid.printed,
                laid.part_joints,
                self.measured.as_ref(),
                |scene| {
                    Ok(edge_gcode::write_timed(
                        &mut text,
                        laid.plan,
                        laid.slices,
                        scene,
                        laid.contours,
                        &self.codes,
                        laid.prints,
                        laid.region_prints,
                        laid.spiral,
                    )?)
                },
            )
        })?;
        let names = crate::Names::new(self.tools.as_deref());
        let softened = crate::plate_warnings::softened(&self.settings, &self.used, &text, names);
        let vibrates = summary.vibrates.patterns().next().is_some();
        // Never a file in which the head would meet what is printed.
        let headroom = crate::tops::check::check(
            &text,
            &self.settings,
            &self.curved_blocks,
            &self.accepted,
            self.contoured,
            &|| false,
        )?;
        Ok(Gcode {
            warnings: (softened.into_iter())
                .chain(headroom)
                .chain(vibrates.then_some(crate::warnings::Warning::Vibrates(summary.vibrates)))
                .chain(crate::warnings::Warning::short_fan_visits(
                    summary.fan_visits,
                ))
                .chain(
                    (summary.seam_troubles.any())
                        .then_some(crate::warnings::Warning::PreciseSeam(summary.seam_troubles)),
                )
                .collect(),
            text,
            summary,
            timings,
        })
    }

    /// Hands `then` everything the file is written from.
    fn laid_out<R>(
        &self,
        produced_at: &str,
        prices: bool,
        then: impl FnOnce(&Laid<'_, '_>) -> Result<R, Failure>,
    ) -> Result<R, Failure> {
        // A list of pictures that can't be read stops the file, as in the
        // reference.
        self.pictures_wanted()?;
        // The layers over a raft, for what is laid by the settings of an
        // object that stands on one.
        let over_raft = |which: &dyn Fn(&OverRaft) -> bool| {
            (self.rafts.iter())
                .filter(|raft| which(raft))
                .map(|raft| Arc::clone(&raft.tops))
                .collect::<Vec<_>>()
        };
        // One set of settings for each filament up to the highest in use.
        let highest = self.used.iter().copied().max().unwrap_or(1);
        // A filament the settings say nothing about cannot be printed:
        // there is no temperature to bring its nozzle to.
        if let Some(described) = self
            .settings
            .texts("nozzle_temperature")
            .map(<[String]>::len)
            && described < highest
        {
            let highest = crate::Names::new(self.tools.as_deref()).of(highest);
            return Err(format!(
                "the model prints in filament {highest}, but the settings describe only {described} \
                 filament(s); no G-code was written. Slice with a filament preset, which is then used \
                 for every filament, or give the project the filaments it is missing"
            )
            .into());
        }
        let smallest_nozzle = (self.settings.floats("nozzle_diameter")?)
            .and_then(|nozzles| nozzles.into_iter().flatten().reduce(f64::min));
        let reach = match &self.plate_facts.nozzles {
            Some(_) => crate::reach::Reach::of(&self.settings)?,
            None => None,
        };
        // Of a printer with a head for each filament, what each reaches.
        let heads = match reach {
            None => crate::reach::Reach::of_heads(&self.settings)?,
            Some(_) => None,
        };
        let print_of = |settings: &Settings, filament: usize| -> Result<PrintSettings, Failure> {
            // Of nozzles of two sizes, the one the filament is on; a
            // region's own settings hold its inner walls' alone.
            let nozzle = crate::nozzle_process::filament_sizes(&self.settings)?
                .and_then(|sizes| sizes.get(filament).copied());
            let settled = self.with_settled_map(settings);
            let mut print = PrintSettings::for_filament_from(&settled, filament, nozzle)?;
            print.fine_detail = PrintSettings::fine_detail_of(&settled, smallest_nozzle)?;
            print.first_phase = self.beds.slabs.get(&(filament + 1)).copied().unwrap_or(0.0);
            // What lifts and ways round are held to is what the nozzle reaches.
            if let (Some(reach), Some(map), Some(bed)) =
                (&reach, &self.plate_facts.nozzles, print.bed)
            {
                print.bed = Some(reach.bed_of(map.extruder(filament), bed));
            }
            if let (Some(reach), Some(bed)) = (&heads, print.bed) {
                print.bed = Some(reach.bed_of(self.head_of(filament), bed));
            }
            print.bed = (print.bed)
                .map(|bed| crate::print_mode::bed_of(&self.settings, bed))
                .transpose()?;
            Ok(print)
        };
        let line_heights = self.lays_other_heights();
        let mut prints: Vec<PrintSettings> = (0..highest)
            .map(|filament| print_of(&self.settings, filament))
            .collect::<Result<_, _>>()?;
        // The last filament unloaded over the tower once the print is done.
        let final_purge = (self.tower.layers.iter().enumerate()).find_map(|(index, layer)| {
            let purge = layer.final_purge.as_ref()?;
            let below = layer.z.unwrap_or_else(|| self.top_of(index));
            Some(edge_gcode::FinalPurge {
                start: purge.start,
                drop: purge.ram.as_ref().map(|ram| edge_gcode::PurgeDrop {
                    z: below + purge.height,
                    lines: ram.lines.clone(),
                    speed: ram.speed,
                    moves: ram.moves.clone(),
                    park: ram.park,
                }),
                still: purge.still.as_ref().and_then(|still| {
                    Some(edge_gcode::PutAway {
                        from: *still.lines.first()?.points.first()?,
                        moves: still.moves.clone(),
                        park: still.park,
                    })
                }),
            })
        });
        // A rack of mixed sizes: the file lists every nozzle, the rack's
        // one by one (`crate::rack::physical_nozzles`).
        let physical = crate::rack::physical_nozzles(&self.settings);
        for print in &mut prints {
            print.produced_at = Some(produced_at.to_owned());
            if !prices {
                print.without_prices();
            }
            if physical.is_some() {
                print.physical_nozzles.clone_from(&physical);
            }
            print.plate = self.plate_facts.clone();
            print.final_purge = final_purge.clone();
            print.tower_envelope = self.tower.envelope;
            print.tower_turned = (self.tower.outline.as_ref())
                .filter(|outline| outline.degrees != 0.0)
                .map(|outline| (outline.degrees.to_radians(), outline.middle));
            print.tower_footprint = self.tower.footprint;
            print.tower_mesh_bottom = self.tower.mesh_bottom;
            print.tower_body = self.tower.body.filter(|_| self.tower.timed);
            print.own_heights = self.states_heights();
            print.line_heights = line_heights;
            print.own_layers.clone_from(&self.own_layers);
            // And of an object that has but its layers for itself, which is
            // a group of its own though it is laid by the plate's settings.
            print.over_raft = over_raft(&|raft| {
                raft.group == 0 || (raft.keys.iter()).any(|key| self.regions.own(*key).is_none())
            });
            for (key, value) in &mut print.config {
                if let Some(own) = self.own_temperatures.get(key) {
                    value.clone_from(own);
                }
                if let Some(mode) = self
                    .map_mode
                    .as_ref()
                    .filter(|_| key == "filament_map_mode")
                {
                    value.clone_from(mode);
                }
            }
            // What names other filaments is still the project's.
            for (key, was) in (self.in_mode.iter()).flat_map(|own| &own.stated) {
                match (was, print.config.iter_mut().find(|(own, _)| own == key)) {
                    (Some(was), Some((_, value))) => value.clone_from(was),
                    (None, Some(_)) => print.config.retain(|(own, _)| own != key),
                    (_, None) => {}
                }
            }
            if let Some((plate, x, y)) = self.tower_moved_to {
                state_tower_place(&mut print.config, plate, x, y);
            }
            if self.own_towers {
                // Turned off within for the plate's own alone.
                for (_, value) in
                    (print.config.iter_mut()).filter(|(key, _)| key == "enable_prime_tower")
                {
                    *value = "1".to_owned();
                }
            }
            if self.flushes_zeroed {
                for (_, value) in (print.config.iter_mut())
                    .filter(|(key, _)| edge_3mf::FLUSH_VOLUMES.contains(&key.as_str()))
                {
                    *value = vec!["0"; value.split(',').count()].join(",");
                }
            }
        }
        if let Some(params) = &self.calibration {
            let mut calibration = params.for_writer(&self.settings, self.print.bambu)?;
            if let (edge_gcode::CalibrationKind::PressureAdvancePattern(_), Some(first)) =
                (&calibration.kind, prints.first())
            {
                let pen = edge_gcode::Pen::of(first, &calibration);
                calibration.kind = edge_gcode::CalibrationKind::PressureAdvancePattern(
                    params.pattern_layers(&self.settings, &pen)?,
                );
            }
            // "PA Line" prints no object: the start G-code's first layer
            // is the test's (GCode.cpp `_do_export`, Orca #14440).
            let first_layer_box = match &calibration.kind {
                edge_gcode::CalibrationKind::PressureAdvanceLine(test) => {
                    Some(test.first_layer_box())
                }
                _ => None,
            };
            for print in &mut prints {
                print.calibration = Some(calibration.clone());
                if let Some(first) = first_layer_box {
                    print.plate.first_layer_box = Some(first);
                }
            }
        }
        let skirts = self.settings.text("skirt_type") == Some("perobject");
        // What an object prints with in `filament`, from 0: its own values
        // in the place of the filament's (`edge_config::object_own`). Those
        // of the plate are each object's too, but not the tower's, the
        // filament changes' or the skirt's round everything.
        let print_of_object = |settings: &Settings, filament: usize| -> Result<_, Failure> {
            use edge_config::object_own::{applied, chosen, cooling, is_for, travels};
            // Calibration plates take none.
            if self.calibration.is_some() {
                return print_of(settings, filament);
            }
            let mut print = print_of(&applied(settings, filament), filament)?;
            if is_for(settings, filament) {
                let own = chosen(settings);
                print.object_own = !own.is_empty();
                print.object_travels = travels(settings);
                let [fans, slows] = cooling(settings);
                print.object_cooling =
                    (!fans.is_empty() || !slows.is_empty()).then_some(edge_gcode::ObjectCooling {
                        filament,
                        fans,
                        slows,
                    });
                // One value, whatever is laid (GCode.cpp `_extrude`).
                if own.iter().any(|(key, _)| &**key == "obj_pressure_advance") {
                    print.object_advance = print.pressure_advance;
                    print.adaptive_advance = None;
                }
                if own
                    .iter()
                    .any(|(key, _)| &**key == "obj_filament_max_volumetric_speed")
                {
                    print.object_flow = Some(print.filament_max_volumetric_speed);
                }
                print.object_nozzle = self.object_temperature.inside(settings, filament);
                print.object_own |= print.object_nozzle.is_some();
            }
            Ok(print)
        };
        let plate_sets = !edge_config::object_own::chosen(&self.settings).is_empty()
            || edge_config::object_own::degrees(&self.settings) != 0;
        // A region with settings of its own lays its walls and fill by
        // them; each such region's place among these, by region.
        let mut region_prints: Vec<PrintSettings> = Vec::new();
        let mut region_of: Vec<Option<usize>> = Vec::with_capacity(self.keys.len());
        for (key, filament) in self.keys.iter().zip(&self.slots) {
            let own = (self.regions.own(*key)).map(|region| &*region.settings);
            region_of.push(match own.or(plate_sets.then_some(&self.settings)) {
                Some(settings) => {
                    let mut print = print_of_object(settings, filament - 1)?;
                    print.produced_at = Some(produced_at.to_owned());
                    print.own_heights = self.states_heights();
                    print.line_heights = line_heights;
                    print.own_layers.clone_from(&self.own_layers);
                    print.over_raft = over_raft(&|raft| raft.keys.contains(key));
                    print.calibration = prints.first().and_then(|first| first.calibration.clone());
                    region_prints.push(print);
                    Some(region_prints.len() - 1)
                }
                None => None,
            });
        }
        let outlines = self.outlines();
        let shared = self.shared_brim();
        // What each entry's support lines are laid with, where an object
        // sets speeds of its own for them: its settings, as the filament
        // that lays them prints them. The stretches of a shared brim, laid
        // ahead of the first layer's, are the filament's own.
        let starts = self.starts();
        let mut support_own: Vec<Vec<Option<usize>>> = vec![Vec::new(); self.entries.len()];
        let mut support_of: Vec<Vec<Option<usize>>> = vec![Vec::new(); self.entries.len()];
        let mut prints_of: std::collections::BTreeMap<(usize, usize), usize> = Default::default();
        for (entry, turn) in self.entries.iter().enumerate() {
            let Some(groups) = self.support_group.get(turn.layer) else {
                continue;
            };
            let groups: Vec<usize> = self
                .support_lines_in(entry)
                .map(|line| groups[line])
                .collect();
            if groups.is_empty() {
                continue;
            }
            let filament = self.slots[turn.filament];
            let ahead = (shared.get(entry))
                .map_or(0, |(_, lines)| lines.len().saturating_sub(groups.len()));
            support_own[entry].resize(ahead, None);
            support_of[entry].resize(ahead, None);
            let copies = self.support_copy.get(turn.layer);
            support_of[entry]
                .extend((self.support_lines_in(entry)).map(|line| copies?.get(line).copied()));
            for group in &groups {
                let settings = (group.checked_sub(1))
                    .and_then(|at| self.group_settings.get(at))
                    .map(|own| &**own);
                let own = match settings.or(plate_sets.then_some(&self.settings)) {
                    None => None,
                    Some(settings) => Some(match prints_of.get(&(*group, filament)) {
                        Some(at) => *at,
                        None => {
                            let mut print = print_of_object(settings, filament - 1)?;
                            print.produced_at = Some(produced_at.to_owned());
                            print.own_heights = self.states_heights();
                            print.line_heights = line_heights;
                            print.own_layers.clone_from(&self.own_layers);
                            print.over_raft = over_raft(&|raft| raft.group == *group);
                            print.calibration =
                                prints.first().and_then(|first| first.calibration.clone());
                            region_prints.push(print);
                            prints_of.insert((*group, filament), region_prints.len() - 1);
                            region_prints.len() - 1
                        }
                    }),
                };
                support_own[entry].push(own);
            }
        }
        // Where supports have a filament of their own, each turn's.
        let supports: Vec<Vec<ExtrusionPath>> = if self.support_turn.is_empty() {
            Vec::new()
        } else {
            (0..self.entries.len())
                .map(|entry| self.supports_in(entry).cloned().collect())
                .collect()
        };
        // And what lies round it on the bed (GCode.cpp
        // `ObjectOverrideVisit`), by filament.
        let copies = match (self.objects_own.is_empty(), plate_sets) {
            (true, true) => prints.first().map_or(0, |first| first.plate.labels.len()),
            _ => self.objects_own.len(),
        };
        for filament in (self.slots.iter().copied()).collect::<std::collections::BTreeSet<_>>() {
            // Copies that set the same go together.
            let theirs = |copy: usize| self.objects_own.get(copy).map_or(&[][..], |own| &own[..]);
            let mut rounds: Vec<Vec<usize>> = Vec::new();
            for copy in 0..copies {
                match rounds
                    .iter_mut()
                    .find(|with| theirs(with[0]) == theirs(copy))
                {
                    Some(with) => with.push(copy),
                    None => rounds.push(vec![copy]),
                }
            }
            for copies in rounds {
                let mut settings = self.settings.clone();
                for (key, value) in theirs(copies[0]) {
                    settings.insert(key, edge_config::Value::One(value.clone()));
                }
                let mut print = print_of_object(&settings, filament - 1)?;
                let paced = theirs(copies[0]).iter().any(|(key, _)| key == SKIRT_SPEED);
                if !print.object_own && !paced {
                    continue;
                }
                print.produced_at = Some(produced_at.to_owned());
                print.own_heights = self.states_heights();
                print.line_heights = line_heights;
                print.own_layers.clone_from(&self.own_layers);
                print.calibration = prints.first().and_then(|first| first.calibration.clone());
                print.object_round = Some(edge_gcode::ObjectRound {
                    filament: filament - 1,
                    copies,
                    skirts,
                });
                region_prints.push(print);
            }
        }
        // What the outer walls of a layer take a second at the least, for the
        // tower that is there for the time its loops take.
        let rates = if self.tower.timed {
            self.outer_rates(&prints, &region_prints, &region_of)?
        } else {
            Vec::new()
        };
        let least = rates.iter().copied().flatten().reduce(f64::min);
        // Layer tops, measured from the bottom of the model as the bed.
        // Skirt, brim and supports go to whichever tool starts the layer,
        // but for a brim shared out by filament (`shared_brim`) and
        // supports in one of their own.
        // A layer with thinner ones in it is crossed over its top, as layers
        // printed in one pass are.
        let mut split = vec![false; self.layers.len()];
        for turn in &self.entries {
            split[turn.layer] |= turn.rise.is_some();
        }
        // What a lift left to the slicer goes round and up for.
        let hanging: Vec<Vec<ExPolygon>> = match edge_gcode::hanging::wanted(&prints) {
            true => {
                let nozzle = prints.first().map_or(0.4, |own| own.nozzle_diameter);
                let width = (self.settings.float_or_percent("line_width")?)
                    .map_or(nozzle, |width| width.resolve(nozzle));
                (0..self.layers.len())
                    .into_par_iter()
                    .map(|index| {
                        let below = match &self.below {
                            Some(below) => below[index].as_slice(),
                            None if index > 0 => outlines[index - 1],
                            None => &[],
                        };
                        // What lies on the bed or on a raft hangs over
                        // nothing. The reference leaves as many of the
                        // object's layers out as its raft has, though it
                        // does not count the raft's among them.
                        if index == 0 || below.is_empty() {
                            return Ok(Vec::new());
                        }
                        edge_gcode::hanging::of(outlines[index], below, width)
                    })
                    .collect::<Result<_, edge_clip::ClipError>>()?
            }
            false => Vec::new(),
        };
        // What lies under each entry, and what of it holds its walls up.
        let beneath: Vec<&[ExPolygon]> = (self.entries.iter())
            .map(|turn| {
                let (index, filament) = (turn.layer, turn.filament);
                match (&self.below, self.ground.get(filament)) {
                    (_, Some(ground)) if ground[index].is_some() => {
                        ground[index].as_deref().unwrap_or(&[])
                    }
                    (Some(below), _) => &below[index],
                    (None, _) if !self.under_touching.is_empty() => &self.under_touching[index],
                    (None, _) if index > 0 => outlines[index - 1],
                    (None, _) => &[],
                }
            })
            .collect();
        let held = crate::held::Held::of(
            &(self.entries.iter().zip(&beneath))
                .map(|(turn, beneath)| (turn.filament, *beneath))
                .collect::<Vec<_>>(),
            &self.unprintable(smallest_nozzle)?,
        )?;
        // A layer over one with nothing on it, as where a part starts on its
        // supports: the reference has a layer beneath there, with no outline
        // that holds a wall up (PerimeterGenerator.cpp `lower_slices`), and
        // lays every wall as one over air. The first layer has none beneath,
        // on the bed or on a raft.
        let starts_in_air = |entry: usize| {
            let turn = &self.entries[entry];
            turn.layer > 0
                && beneath[entry].is_empty()
                && self.below.is_none()
                && self.under_touching.is_empty()
                && (self.ground.get(turn.filament))
                    .is_none_or(|ground| ground[turn.layer].is_none())
        };
        let lays_around = |entry: usize| {
            let layer = self.entries[entry].layer;
            match self.skirt_turn.get(layer).copied().flatten() {
                Some(turn) => turn == entry,
                None => starts[entry],
            }
        };
        let with_brims = self.with_brims(&shared, &lays_around);
        let base: Vec<edge_gcode::Layer<'_>> = self
            .entries
            .iter()
            .enumerate()
            .map(|(entry, turn)| {
                let (index, filament) = (turn.layer, &turn.filament);
                let starts = starts[entry];
                let anchor = self.passes.anchor(index);
                let own = &self.walls_by[*filament][index];
                let (z, height) = match turn.rise {
                    Some(rise) => (self.top_of(index) - rise.under, rise.height),
                    None => (self.top_of(index), self.height_of(index)),
                };
                let layer = edge_gcode::Layer {
                    ram: None,
                    enter: &[],
                    before: None,
                    wipe: None,
                    tower: &[],
                    tower_first: false,
                    visits: &[],
                    z,
                    height,
                    filament: self.slots[*filament] - 1,
                    tower_z: self.tower.layers.get(anchor).and_then(|layer| layer.z),
                    time_tower: (self.tower.timed
                        && !(turn.visits.is_empty() && turn.lines.is_empty()))
                    .then(|| (rates.get(index).copied().flatten().or(least)).unwrap_or(0.0)),
                    around: match shared.get(entry) {
                        _ if with_brims.contains_key(&entry) => &with_brims[&entry],
                        Some((around, _)) => around,
                        None if lays_around(entry) => &self.around[index],
                        None => &[],
                    },
                    support: match shared.get(entry) {
                        Some((_, support)) => support,
                        None if !supports.is_empty() => &supports[entry],
                        None if starts => &self.supports[index],
                        None => &[],
                    },
                    support_own: &support_own[entry],
                    support_of: &support_of[entry],
                    support_islands: &self.support_islands[index],
                    // The supports too: of every copy they go before what
                    // else any copy has in the filament.
                    ahead: turn.ahead || turn.flushes,
                    loops: if turn.flushes { &[] } else { &own.loops },
                    islands: if turn.flushes { &[] } else { &own.islands },
                    paths: match turn.flushes {
                        true => &[],
                        false => &self.fills_by[*filament][index],
                    },
                    shelter: &self.shelter[index],
                    // Of the layer once, as it starts.
                    given: (self.given.get(index).copied().flatten()).filter(|_| starts),
                    below: beneath[entry],
                    held_by: match starts_in_air(entry) {
                        true => Some(&[]),
                        false => held.under(entry),
                    },
                    slabs: (self.ground.get(*filament))
                        .is_some_and(|ground| ground[index].is_some()),
                    hanging: hanging.get(index).map_or(&[], Vec::as_slice),
                    outline: outlines[index],
                    landing: self.landings.get(index),
                    region: region_of[*filament],
                    pass: match split[index] {
                        true => Some(edge_gcode::Pass {
                            anchor: self.top_of(index),
                            top: self.top_of(index),
                            height: self.height_of(index),
                        }),
                        false => self.pass_of(index),
                    },
                };
                let sides = (self.tower.layers.get(anchor))
                    .and_then(|layer| layer.sides(self.tower_settings.turned));
                turn.on_tower(sides, self.tower.banded, layer)
            })
            .collect();
        // Each entry's contoured lines, where there are any.
        let none = edge_contour::LayerProfiles::default();
        let base_profiles: Vec<&edge_contour::LayerProfiles> = (self.entries.iter())
            .filter(|_| !self.contours.is_empty())
            .map(|turn| {
                (self.contours.get(turn.filament))
                    .filter(|_| !turn.flushes)
                    .and_then(|layers| layers.get(turn.layer))
                    .unwrap_or(&none)
            })
            .collect();
        // Printing object by object, the plate's entries shared out copy
        // by copy, each copy's in turn (`crate::by_object`).
        let labels = &self.plate_facts.labels;
        let split = match &self.sequence {
            Some(_) if labels.is_empty() => {
                return Err(
                    "print_sequence \"by object\": the copies on the plate are not known apart; \
                     no G-code was written"
                        .into(),
                );
            }
            Some(order) => {
                let order: Vec<usize> = if order.len() == labels.len() {
                    order.clone()
                } else {
                    (0..labels.len()).collect()
                };
                let layer_of: Vec<usize> = self.entries.iter().map(|turn| turn.layer).collect();
                let levels: Vec<i64> = (self.entries.iter())
                    .filter(|_| self.thin_passes)
                    .map(|turn| crate::sublayers::level(turn.rise))
                    .collect();
                let lines_in: Vec<Vec<usize>> = (0..self.entries.len())
                    .map(|entry| self.support_lines_in(entry).collect())
                    .collect();
                // Whether a filament, from 0, does for a support line that
                // may be laid in any.
                let suits = |entry: usize, at: usize, filament: usize| -> Option<bool> {
                    let mine = &lines_in[entry];
                    let ahead = (shared.get(entry)).map_or(0, |own| own.1.len() - mine.len());
                    let line = *mine.get(at.checked_sub(ahead)?)?;
                    let layer = self.entries[entry].layer;
                    let role = self.supports[layer][line].role;
                    (self.support_tools).suits(layer, line, role, filament + 1)
                };
                Some(crate::by_object::Split::new(
                    &base,
                    &layer_of,
                    &levels,
                    &order,
                    labels,
                    &base_profiles,
                    (!self.support_turn.is_empty()).then_some(&suits),
                    &|copy| {
                        self.regions.by_nozzle()
                            || self.brims_in.get(copy).is_some_and(Option::is_some)
                    },
                    self.skirts_apart,
                    !self.adhesion.skirt_per_object,
                    &crate::order::Fixed::from_settings(
                        &self.settings,
                        (self.settings.texts("filament_diameter")).map_or(0, <[String]>::len),
                        crate::Names::new(self.tools.as_deref()),
                    )?,
                    &self.copy_turns,
                    &self.object_towers,
                )?)
            }
            None => None,
        };
        let from: Vec<usize> = match &split {
            Some(split) => split.from().collect(),
            None => (0..self.entries.len()).collect(),
        };
        let plan: Vec<edge_gcode::Layer<'_>> = match &split {
            Some(split) => split.plan(&base, &self.object_towers),
            None => base.clone(),
        };
        if let Some(split) = &split {
            let mut runs = split.runs.clone();
            for run in &mut runs {
                let own = self
                    .objects_own
                    .get(run.copy)
                    .map_or(&[][..], |own| &own[..]);
                let settings =
                    crate::regions::laid_over(&self.settings, own.iter().map(|(k, v)| (k, v)));
                run.nozzles = self.object_temperature.of_copy(&settings);
            }
            for print in &mut prints {
                print.plate.by_object = runs.clone();
                print.plate.own_towers = self.own_towers;
            }
        }
        // Where each entry starts a copy, printing object by object.
        let starts_run = |entry: usize| {
            split
                .as_ref()
                .is_some_and(|split| split.runs.iter().any(|run| run.entries.start == entry))
        };
        // Each entry's layer among its copy's, object by object; the
        // plate's otherwise.
        let mut own_layer: Vec<usize> = Vec::with_capacity(plan.len());
        for (entry, at) in from.iter().enumerate() {
            let layer = self.entries[*at].layer;
            own_layer.push(match split {
                None => layer,
                Some(_) if entry == 0 || starts_run(entry) => 0,
                Some(_) if self.entries[from[entry - 1]].layer == layer => own_layer[entry - 1],
                Some(_) => own_layer[entry - 1] + 1,
            });
        }
        // Which layers are laid as a spiral, in vase mode (`crate::spiral`).
        let spiral: Vec<bool> = if crate::spiral::on(&self.settings)? {
            let brim = (self.around.first())
                .is_some_and(|loops| loops.iter().any(|lp| lp.role == Role::Brim));
            let qualify = crate::spiral::Qualify::read(&self.settings, brim)?;
            (from.iter().enumerate())
                .zip(&plan)
                .map(|((entry, at), layer)| {
                    let turn = &self.entries[*at];
                    let own = (self.regions.own(self.keys[turn.filament]))
                        .map_or(&self.settings, |region| &region.settings);
                    let bottom = crate::spiral::bottom_layers(own, self.layers.len(), |index| {
                        self.heights.bottom_of(index)
                    })?;
                    let support = match &split {
                        Some(split) => split.support[entry],
                        None => !self.supports[turn.layer].is_empty(),
                    };
                    Ok(qualify.layer(
                        own_layer[entry],
                        bottom,
                        layer.loops.len(),
                        layer.paths.len(),
                        support,
                    ))
                })
                .collect::<Result<_, ConfigError>>()?
        } else {
            Vec::new()
        };
        // Nothing may be sent to a printer that would run it off its bed.
        if let Some([min_x, min_y, max_x, max_y]) = self.print.bed {
            // A skirt may touch what is kept free for a copy, as it may the
            // edge of a nozzle's reach; what else does is looked at below.
            let kept = match &self.in_mode {
                Some(own) if own.mode.copies() => PrintSettings::from_settings(&self.settings)?
                    .bed
                    .map(|[a, b, c, d]| {
                        [a < min_x, b < min_y, c > max_x, d > max_y].map(|inside| match inside {
                            true => crate::reach::AROUND_SLACK,
                            false => 0.0,
                        })
                    }),
                _ => None,
            };
            let slack = kept.unwrap_or_default();
            let points = plan.iter().flat_map(|layer| {
                let loops = layer.around.iter().chain(layer.loops);
                let ram = layer.ram.iter().flat_map(|ram| {
                    ram.lines
                        .iter()
                        .flat_map(|line| &line.points)
                        .chain([&ram.park])
                });
                loops
                    .flat_map(|line| &line.polygon.points)
                    .chain(
                        layer
                            .tower
                            .iter()
                            .chain(layer.support)
                            .chain(layer.paths)
                            .flat_map(|line| &line.points),
                    )
                    .chain(ram)
                    .chain(
                        (layer.before.iter())
                            .flat_map(|before| before.lines.iter().flat_map(|line| &line.points)),
                    )
                    .chain(layer.enter)
                    .chain(layer.wipe.iter().flat_map(|wipe| {
                        std::iter::once(&wipe.start).chain(wipe.strokes.iter().filter_map(
                            |stroke| match stroke {
                                edge_extrusion::TowerStroke::Lay(to, _)
                                | edge_extrusion::TowerStroke::Move(to, _)
                                | edge_extrusion::TowerStroke::Travel(to)
                                | edge_extrusion::TowerStroke::RunIn(to, ..) => Some(to),
                                _ => None,
                            },
                        ))
                    }))
            });
            // Round beds and those with a corner cut off have an edge inside
            // their box.
            let edge = crate::bed_edge::Edge::in_settings(&self.settings);
            let mut furthest = (0.0, [0.0; 2]);
            let mut reach: Option<[f64; 4]> = None;
            for point in points {
                let (x, y) = (unscaled(point.x), unscaled(point.y));
                if let Some(edge) = &edge {
                    let over = edge.beyond([x, y]);
                    if over > furthest.0 {
                        furthest = (over, [x, y]);
                    }
                }
                let [a, b, c, d] = reach.unwrap_or([x, y, x, y]);
                reach = Some([a.min(x), b.min(y), c.max(x), d.max(y)]);
            }
            if let Some([a, b, c, d]) = reach
                && (a < min_x - slack[0]
                    || b < min_y - slack[1]
                    || c > max_x + slack[2]
                    || d > max_y + slack[3])
            {
                let bed = match &self.in_mode {
                    Some(own) if own.mode.copies() => {
                        format!("the part of the bed {} mode leaves free", own.mode.name())
                    }
                    _ => "the bed".to_owned(),
                };
                return Err(format!(
                    "the print reaches from {a:.1} x {b:.1} to {c:.1} x {d:.1} mm, off {bed}, which runs \
                     from {min_x} x {min_y} to {max_x} x {max_y} mm; no G-code was written"
                )
                .into());
            }
            if let Some(off) = edge.and_then(|edge| edge.refusal(furthest)) {
                return Err(off.into());
            }
        }
        // Nor a nozzle where it does not reach.
        if let (Some(reach), Some(map)) = (&reach, &self.plate_facts.nozzles) {
            reach.check_plan(&plan, &|filament| map.extruder(filament))?;
            if let Some(tower) = self.tower.footprint {
                for layer in plan.iter().filter(|layer| !layer.visits.is_empty()) {
                    let on = map.extruder(layer.filament);
                    reach.check_tower(on, &[layer.filament as u32], tower)?;
                }
            }
            for (layer, tower) in own_grounds(split.as_ref(), &plan) {
                let on = map.extruder(layer.filament);
                reach.check_tower(on, &[layer.filament as u32], tower)?;
            }
        }
        if let Some(reach) = &heads {
            let head = |filament: usize| self.head_of(filament);
            reach.check_plan(&plan, &head)?;
            if let Some(tower) = self.tower.footprint {
                for layer in plan.iter().filter(|layer| !layer.tower.is_empty()) {
                    reach.check_tower(head(layer.filament), &[layer.filament as u32], tower)?;
                }
            }
            for (layer, tower) in own_grounds(split.as_ref(), &plan) {
                reach.check_tower(head(layer.filament), &[layer.filament as u32], tower)?;
            }
        }
        if split.is_none()
            && let Some(print) = plan.first().and_then(|layer| prints.get(layer.filament))
            && !self.tower.primed.is_empty()
        {
            let stops = matches!(
                self.settings.text("gcode_flavor").unwrap_or("marlin"),
                "marlin" | "marlin2"
            );
            let primed = crate::priming::placed(&self.tower.primed, print, &plan, stops)?;
            for print in &mut prints {
                print.priming = Some(primed.clone());
            }
        }
        // What travel is routed by where it is to go round the inside of
        // the walls (`reduce_crossing_wall`): each layer's outline, all
        // filaments together, its top surfaces, and how its walls are
        // spaced (AvoidCrossingPerimeters.cpp `get_boundary`,
        // `get_perimeter_spacing`, `get_external_perimeter_width`).
        let routed = self.print.reduce_crossing_wall;
        let tops: Vec<Vec<ExPolygon>> = (0..self.layers.len())
            .filter(|_| routed)
            .map(|index| {
                (self.surfaces_by.iter())
                    .flat_map(|surfaces| surfaces[self.passes.members(index)].iter().flatten())
                    .filter(|surface| surface.kind == edge_infill::SurfaceKind::Top)
                    .map(|surface| surface.area.clone())
                    .collect()
            })
            .collect();
        let mut slices = Vec::new();
        // A pass's layers together, for what goes by the file's layers.
        let together = self.passes.outlines(&outlines);
        let pass_outline = |layer: usize| match together.get(self.passes.anchor(layer)) {
            Some(all) if !all.is_empty() => all.as_slice(),
            _ => outlines[layer],
        };
        for turn in from.iter().map(|at| &self.entries[*at]).filter(|_| routed) {
            let index = turn.layer;
            let walls = self.walls.params(self.height_of(index), index == 0)?;
            slices.push(edge_gcode::Slices {
                outline: match self.passes.members(self.passes.anchor(index)).len() {
                    1 => &self.layers[index].regions,
                    _ => pass_outline(index),
                },
                tops: &tops[self.passes.anchor(index)],
                spacing: walls.inner.spacing,
                outer_width: walls.outer.width,
            });
        }
        // What seams are placed by beside the walls: each layer's
        // outline, as it is under the layer above, and the objects.
        let mut printed: Vec<&[ExPolygon]> = Vec::new();
        for (entry, at) in from.iter().enumerate() {
            let turn = &self.entries[*at];
            let anchor = |layer: usize| self.passes.anchor(layer);
            if entry == 0
                || anchor(self.entries[from[entry - 1]].layer) != anchor(turn.layer)
                || starts_run(entry)
            {
                printed.push(pass_outline(turn.layer));
            }
        }
        let profiles: Vec<&edge_contour::LayerProfiles> = match &split {
            Some(split) if !self.contours.is_empty() => split.profiles(),
            _ => base_profiles,
        };
        let contours = edge_gcode::Contours { layers: &profiles };
        let part_joints = (self.settings.flag("seam_prefer_part_joints")?).unwrap_or(true);
        then(&Laid {
            plan: &plan,
            slices: &slices,
            printed: &printed,
            part_joints,
            contours: &contours,
            prints: &prints,
            region_prints: &region_prints,
            spiral: &spiral,
        })
    }

    /// Where the seams of the outer walls of an object would go with
    /// another setup than it was sliced with: `object` is its place among
    /// the plate's labels ([`crate::Loaded::labels`]). What is painted on
    /// it counts where `painted` says so. The places are where the object
    /// stands on its plate, as its meshes have it ([`crate::Loaded`]).
    pub fn planned_seams(
        &self,
        object: usize,
        setup: edge_gcode::Seam,
        part_joints: bool,
        painted: bool,
    ) -> Result<Vec<Vec<edge_gcode::PlannedSeam>>, Failure> {
        let Some(&(_, _, centre)) = self.seams.frames.get(object) else {
            return Ok(Vec::new());
        };
        let mut layers = self.laid_out("", false, |laid| {
            self.seams
                .scene(laid.printed, laid.part_joints, None, |scene| {
                    let mut objects = scene.objects.to_vec();
                    objects[object].seam = Some(setup);
                    objects[object].part_joints = Some(part_joints);
                    if !painted {
                        objects[object].enforcers = &[];
                        objects[object].blockers = &[];
                    }
                    let scene = edge_gcode::SeamScene {
                        objects: &objects,
                        ..*scene
                    };
                    Ok(edge_gcode::planned_seams(
                        laid.plan,
                        &scene,
                        laid.contours,
                        laid.prints,
                        object,
                    )?)
                })
        })?;
        let middle = [unscaled(centre.x), unscaled(centre.y), self.seams.floor];
        for seam in layers.iter_mut().flatten() {
            for (at, by) in seam.position.iter_mut().zip(middle) {
                *at = (f64::from(*at) + by) as f32;
            }
        }
        Ok(layers)
    }
}

/// What a file is written from, all worked out ([`Sliced::laid_out`]).
struct Laid<'a, 'b> {
    plan: &'a [edge_gcode::Layer<'b>],
    slices: &'a [edge_gcode::Slices<'b>],
    /// Each layer's outline, as it is under the layer above.
    printed: &'a [&'a [ExPolygon]],
    part_joints: bool,
    contours: &'a edge_gcode::Contours<'b>,
    prints: &'a [PrintSettings],
    region_prints: &'a [PrintSettings],
    spiral: &'a [bool],
}

/// Each of the plate's objects by its name, with what it sets for itself; a
/// bare model is one.
fn each_with_own<'a>(
    count: usize,
    own: &'a [crate::OwnObject],
    labels: &[crate::load::InstanceLabel],
) -> Vec<(String, Option<&'a crate::OwnObject>)> {
    (0..count.max(1))
        .map(|at| {
            let own = own.iter().find(|own| own.object == at);
            let name = (own.map(|own| &own.name)).or_else(|| labels.get(at).map(|at| &at.name));
            (name.cloned().unwrap_or_default(), own)
        })
        .collect()
}

/// The settings of region `key`, and its walls as laid at `layer_height`.
fn walls_of<'a>(
    regions: &'a crate::regions::Regions,
    plate: &'a Settings,
    key: usize,
    layer_height: f64,
) -> Result<(&'a Settings, edge_perimeter::Params), Failure> {
    let theirs = (regions.own(key)).map_or(plate, |region| &*region.settings);
    let params = WallSettings::from_settings(theirs)?.params(layer_height, false)?;
    Ok((theirs, params))
}

/// The filaments, from 1, that the plate's objects print in, colours
/// painted on them among them, but not their supports' (Print.cpp
/// `object_extruders`).
fn object_filaments<'a>(
    plate: &Settings,
    own: &[crate::OwnObject],
    bodies: impl Iterator<Item = &'a Body>,
    painted: impl Iterator<Item = &'a edge_3mf::Painted>,
) -> Vec<usize> {
    let mut all: Vec<usize> = bodies
        .flat_map(|body| body_filaments(plate, own, body))
        .collect();
    all.extend(
        painted
            .flat_map(|object| &object.facets)
            .map(|facet| usize::from(facet.filament))
            .filter(|filament| *filament > 0),
    );
    all = crate::mixed::loaded_of(plate, all);
    all.sort_unstable();
    all.dedup();
    all
}

/// The same of the object at one of `places` alone, or of all there is where
/// there are not several.
fn filaments_of_one(
    settings: &Settings,
    own: &[crate::OwnObject],
    (places, at): (&[usize], usize),
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
) -> Vec<usize> {
    let its = |object: Option<usize>| places.len() < 2 || object == places.get(at).copied();
    object_filaments(
        settings,
        own,
        bodies.iter().filter(|body| its(body.object)),
        painted.iter().filter(|painted| its(painted.object)),
    )
}

/// The filaments, from 1, that a body's walls, fill and surfaces print in.
fn body_filaments(plate: &Settings, own: &[crate::OwnObject], body: &Body) -> Vec<usize> {
    crate::mixed::loaded_of(
        plate,
        crate::mixed::used_in(plate, &body_features(plate, own, body)),
    )
}

/// The filaments, from 1, that lay walls on a plate: not those of a part
/// that is set to have none (PrintObject.cpp `object_wall_filament_ids`,
/// which asks every region: a modifier's, a height range's and a painted
/// one's too).
pub(crate) fn wall_filaments(
    plate: &Settings,
    own: &[crate::OwnObject],
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
) -> Vec<usize> {
    let named = |settings: &[(String, String)], key: &str| -> Option<i64> {
        (settings.iter().rev())
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| value.trim().parse().ok())
    };
    let loops = |settings: &[(String, String)]| named(settings, "wall_loops").map(|own| own > 0);
    let on_plate = plate.integer("wall_loops").ok().flatten() != Some(0);
    let has_walls = |body: &Body| {
        (body.part)
            .and_then(|(object, volume)| {
                loops(&own[object].volumes[volume].settings)
                    .or_else(|| loops(&own[object].settings))
            })
            .unwrap_or(on_plate)
    };
    let mut all: Vec<usize> = (bodies.iter())
        .filter(|body| has_walls(body))
        .flat_map(|body| {
            let features = body_features(plate, own, body);
            [features.wall, features.outer_wall()]
        })
        .collect();
    // What of an object is in a modifier or a height range that names
    // filaments, where there is any of it.
    let mut inside = |settings: &[(String, String)], given: Option<usize>, held: bool| {
        if !loops(settings).unwrap_or(held) {
            return;
        }
        let number = |key: &str| named(settings, key).and_then(|own| usize::try_from(own).ok());
        let given = given.or_else(|| number("extruder"));
        let wall = number("wall_filament").filter(|filament| *filament > 0);
        all.extend(wall.or(given));
        all.extend(number("outer_wall_filament"));
    };
    for object in own {
        let theirs: Vec<_> = (bodies.iter())
            .filter(|body| body.object == Some(object.object))
            .filter_map(|body| Some((body, body.solid.bounds()?)))
            .collect();
        for volume in &object.volumes {
            if volume.kind != edge_3mf::PartKind::Modifier {
                continue;
            }
            let Some((low, high)) = volume.mesh.bounds() else {
                continue;
            };
            let within = (theirs.iter())
                .filter(|(_, (from, to))| (0..3).all(|at| low[at] < to[at] && from[at] < high[at]));
            let held: Vec<bool> = within.map(|(body, _)| has_walls(body)).collect();
            if !held.is_empty() {
                inside(&volume.settings, volume.filament, held.contains(&true));
            }
        }
        for range in &object.ranges {
            let within = (theirs.iter()).filter(|(_, (from, to))| {
                f64::from(from[2]) < range.max_z && range.min_z < f64::from(to[2])
            });
            let held: Vec<bool> = within.map(|(body, _)| has_walls(body)).collect();
            if !held.is_empty() {
                inside(&range.settings, None, held.contains(&true));
            }
        }
    }
    if bodies.iter().any(has_walls) {
        let colours = painted.iter().flat_map(|object| &object.facets);
        all.extend(colours.map(|facet| usize::from(facet.filament)));
    }
    all.retain(|filament| *filament > 0);
    crate::mixed::loaded_of(plate, all)
}

/// The objects with layers of varying height that print in a mix laid as a
/// thinner layer of each filament (Plater.cpp
/// `update_mixed_sublayer_variable_layer_height`): each name once.
fn with_uneven_mixes(
    plate: &Settings,
    objects: &[(String, Option<&crate::OwnObject>)],
    own: &[crate::OwnObject],
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
    thinner: &crate::sublayers::Asked,
) -> Vec<(usize, crate::warnings::Warning)> {
    let mut found: Vec<(usize, crate::warnings::Warning)> = Vec::new();
    for (at, (name, object)) in objects.iter().enumerate() {
        // Two heights are one height all the way up.
        let varies = object
            .and_then(|own| own.layer_height_profile.as_ref())
            .is_some_and(|profile| profile.len() > 4);
        if thinner.is_empty() || !varies {
            continue;
        }
        let its = |of: Option<usize>| of.is_none_or(|of| of == at);
        let parts = (bodies.iter().filter(|body| its(body.object)))
            .flat_map(|body| crate::mixed::used_in(plate, &body_features(plate, own, body)));
        let facets = (painted.iter().filter(|painted| its(painted.object)))
            .flat_map(|painted| &painted.facets)
            .map(|facet| usize::from(facet.filament));
        let warning = crate::warnings::Warning::UnevenMix { name: name.clone() };
        if parts.chain(facets).any(|number| thinner.shared(number))
            && !found.iter().any(|(_, other)| *other == warning)
        {
            found.push((at, warning));
        }
    }
    found
}

/// The object of each solid part, with its bottom and its top.
fn solid_parts(bodies: &[Body]) -> Vec<(Option<usize>, f64, f64)> {
    (bodies.iter())
        .filter_map(|body| Some((body.object, body.solid.bounds()?)))
        .map(|(object, (low, high))| (object, low[2].into(), high[2].into()))
        .collect()
}

/// The mixed filaments something on the plate is set to or painted in.
fn mixed_in_use(
    mixed: &edge_config::mixed::Mixed,
    plate: &Settings,
    own: &[crate::OwnObject],
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
) -> Vec<usize> {
    if mixed.is_empty() {
        return Vec::new();
    }
    // What a modifier or a height range names; the parts are among the bodies.
    let inner = own.iter().flat_map(|object| {
        let volumes = (object.volumes.iter())
            .filter(|volume| volume.kind == edge_3mf::PartKind::Modifier)
            .map(|volume| (volume.filament, &volume.settings));
        let ranges = object.ranges.iter().map(|range| (None, &range.settings));
        volumes.chain(ranges).flat_map(|(filament, settings)| {
            let named = (settings.iter())
                .filter(|(key, _)| {
                    key == "extruder" || crate::features::KEYS.contains(&key.as_str())
                })
                .map(|(_, value)| crate::features::number(value));
            filament.into_iter().chain(named).collect::<Vec<_>>()
        })
    });
    let facets = painted.iter().flat_map(|object| &object.facets);
    let mut used: Vec<usize> = (bodies.iter())
        .flat_map(|body| crate::mixed::used_in(plate, &body_features(plate, own, body)))
        .chain(inner)
        .chain(facets.map(|facet| usize::from(facet.filament)))
        .filter(|filament| mixed.row(*filament).is_some())
        .collect();
    used.sort_unstable();
    used.dedup();
    used
}

/// What a modifier or a height range prints in filaments of its own.
pub(crate) fn named_filaments(
    filament: Option<usize>,
    settings: &[(String, String)],
) -> Vec<usize> {
    const FEATURES: [&str; 7] = [
        "wall_filament",
        "outer_wall_filament",
        "sparse_infill_filament",
        "solid_infill_filament",
        "top_surface_filament",
        "bottom_surface_filament",
        "ironing_filament",
    ];
    let named = (settings.iter())
        .filter(|(key, _)| key == "extruder" || FEATURES.contains(&key.as_str()))
        .filter_map(|(_, value)| value.trim().parse().ok());
    (filament.into_iter().chain(named))
        .filter(|filament| *filament > 0)
        .collect()
}

/// The filaments anything on the plate prints in, or of it the object at the
/// place `only`. What only a modifier or a
/// height range prints in counts, and an object's own support filament,
/// which is refused on nozzles with processes of their own; of a mixed one
/// those it is made of.
fn all_filaments<'a>(
    plate: &Settings,
    own: &[crate::OwnObject],
    only: Option<usize>,
    bodies: impl Iterator<Item = &'a Body>,
    painted: impl Iterator<Item = &'a edge_3mf::Painted>,
) -> std::collections::BTreeSet<usize> {
    // A body names its object by the place in all of `own`.
    let of = || (own.iter()).filter(|own| only.is_none_or(|only| own.object == only));
    let painted = painted
        .flat_map(|object| &object.facets)
        .map(|facet| usize::from(facet.filament));
    let supports = of().flat_map(|own| support_filaments(plate, Some(own)));
    let within = of().flat_map(|own| {
        let modifiers = (own.volumes.iter())
            .filter(|volume| volume.kind == edge_3mf::PartKind::Modifier)
            .flat_map(|volume| named_filaments(volume.filament, &volume.settings));
        let ranges = (own.ranges.iter()).flat_map(|range| named_filaments(None, &range.settings));
        modifiers.chain(ranges)
    });
    let named = bodies
        .flat_map(|body| body_filaments(plate, own, body))
        .chain(painted)
        .chain(supports)
        .chain(within);
    crate::mixed::loaded_of(plate, named).into_iter().collect()
}

/// The copies at `places` among `objects`, as printing them one after another
/// looks at them; `across` is how much wider they were made for what shrinks.
pub(crate) fn as_copies<'a>(
    places: &[usize],
    labels: &'a [crate::load::InstanceLabel],
    objects: &'a [Mesh],
    lifts: &[f64],
    middles: &[[i64; 2]],
    across: f64,
) -> Vec<crate::sequential::Copy<'a>> {
    (places.iter())
        .map(|at| crate::sequential::Copy {
            name: &labels[*at].name,
            mesh: &objects[*at],
            lift: lifts[*at],
            grown: (
                across,
                crate::load::middle_of(middles, *at, &objects[*at]).unwrap_or_default(),
            ),
        })
        .collect()
}

/// The entries of `plan` that lay something on their copy's own prime tower,
/// and the ground it takes, by `split`, the plate shared out copy by copy.
fn own_grounds<'a>(
    split: Option<&crate::by_object::Split>,
    plan: &'a [edge_gcode::Layer<'a>],
) -> Vec<(&'a edge_gcode::Layer<'a>, [f64; 4])> {
    let runs = split.map_or(&[][..], |split| &split.runs);
    (runs.iter())
        .filter_map(|run| Some((run, run.tower.as_ref()?.footprint?)))
        .flat_map(|(run, ground)| {
            (plan.get(run.entries.clone()).into_iter().flatten()).map(move |layer| (layer, ground))
        })
        .filter(|(layer, _)| !layer.tower.is_empty() || !layer.visits.is_empty())
        .collect()
}

/// What the prime tower of the object at `place` depends on, as its model
/// and settings have it (Print.cpp `plan_object_towers`, `object_filaments`).
pub(crate) fn tower_wish(
    plate: &Settings,
    own: &[crate::OwnObject],
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
    place: usize,
    layer_height: f64,
) -> crate::object_towers::Wish {
    let theirs = own.iter().find(|own| own.object == place);
    let text = |key: &str| -> Option<&str> {
        (theirs.and_then(|own| own.settings.iter().find(|(name, _)| name == key)))
            .map(|(_, value)| value.as_str())
            .or_else(|| plate.text(key))
    };
    let number = |key: &str| text(key).and_then(|value| value.trim().parse::<f64>().ok());
    let brim = match text("brim_type") {
        Some("no_brim") => 0.0,
        _ => number("brim_width").unwrap_or(0.0).max(0.0),
    };
    let mut filaments = all_filaments(
        plate,
        own,
        Some(place),
        (bodies.iter()).filter(|body| body.object.unwrap_or(0) == place),
        (painted.iter()).filter(|painted| painted.object.unwrap_or(0) == place),
    );
    let supports = support_filaments(plate, theirs);
    filaments.extend(crate::mixed::loaded_of(plate, supports));
    // A brim in a filament of its own changes tools on the first layer too.
    if brim > 0.0
        && let Some(chosen) = number("brim_filament_id").filter(|id| *id >= 1.0)
    {
        filaments.insert(chosen as usize);
    }
    let count = crate::regions::filaments_in(plate);
    crate::object_towers::Wish {
        wanted: number("object_prime_tower") != Some(0.0),
        filaments: (filaments.into_iter())
            .filter(|filament| (1..=count).contains(filament))
            .map(|filament| filament - 1)
            .collect(),
        layer_height: number("layer_height").unwrap_or(layer_height),
        brim,
        reach: crate::object_towers::support_reach(&text),
        offset: ["prime_tower_offset_x", "prime_tower_offset_y"]
            .map(|key| number(key).unwrap_or(0.0)),
        propped: None,
    }
}

/// Whether anything on the plate prints from a nozzle whose process is not
/// the plate's: `nozzle` is what each filament's prints with instead.
fn prints_otherwise(
    nozzle: &[std::collections::BTreeMap<String, String>],
    plate: &Settings,
    own: &[crate::OwnObject],
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
) -> bool {
    (all_filaments(plate, own, None, bodies.iter(), painted.iter()).into_iter())
        .filter_map(|filament| nozzle.get(filament.checked_sub(1)?))
        .any(|own| !own.is_empty())
}

/// The filament of each of a body's features.
pub(crate) fn body_features(plate: &Settings, own: &[crate::OwnObject], body: &Body) -> Features {
    let features = match body.part {
        Some((object, volume)) => {
            let object = &own[object];
            let volume = &object.volumes[volume];
            Features::of_part(
                plate,
                (object.filament, &object.settings),
                (volume.filament, &volume.settings),
            )
        }
        None if body.given => Features::all_in(body.filament),
        None => Features::of_plate(plate),
    };
    features.within(crate::mixed::numbers(plate))
}

/// Everything of a plate that prints, with the height above its object's
/// bottom it starts at (AdaptiveLayerMerge.cpp
/// `mixed_plate_bed_first_layer`): parts, modifiers and height ranges with
/// filaments of their own, colour painted on, supports and rafts in a
/// filament chosen for them, which start on the bed, and the prime tower
/// where a filament is set for it. A sunk object is measured from the bed.
pub(crate) fn printing(
    plate: &Settings,
    own: &[crate::OwnObject],
    bodies: &[Body],
    painted: &[edge_3mf::Painted],
) -> Vec<crate::nozzle_process::Printing> {
    use crate::nozzle_process::Printing;
    let bottom = |mesh: &Mesh| mesh.bounds().map(|(low, _)| f64::from(low[2]));
    let base_of = |object: Option<usize>| -> f64 {
        (bodies.iter().filter(|body| body.object == object))
            .filter_map(|body| bottom(&body.solid))
            .reduce(f64::min)
            .unwrap_or(0.0)
            .max(0.0)
    };
    let mut all: Vec<Printing> = Vec::new();
    for body in bodies {
        if let Some(low) = bottom(&body.solid) {
            all.push(Printing {
                filaments: body_filaments(plate, own, body),
                from: low - base_of(body.object),
            });
        }
    }
    for object in own {
        let base = base_of(Some(object.object));
        for volume in &object.volumes {
            if volume.kind == edge_3mf::PartKind::Modifier
                && let Some(low) = bottom(&volume.mesh)
            {
                all.push(Printing {
                    filaments: named_filaments(volume.filament, &volume.settings),
                    from: low - base,
                });
            }
        }
        for range in &object.ranges {
            all.push(Printing {
                filaments: named_filaments(None, &range.settings),
                from: range.min_z - base,
            });
        }
    }
    for object in painted {
        let base = (object.parts.iter().filter_map(bottom))
            .reduce(f64::min)
            .unwrap_or(0.0)
            .max(0.0);
        for facet in object.facets.iter().filter(|facet| facet.filament > 0) {
            let low = facet.corners.iter().map(|corner| corner[2]);
            all.push(Printing {
                filaments: vec![usize::from(facet.filament)],
                from: f64::from(low.fold(f32::INFINITY, f32::min)) - base,
            });
        }
    }
    let mut objects: Vec<Option<usize>> = bodies.iter().map(|body| body.object).collect();
    objects.sort_unstable();
    objects.dedup();
    for object in objects {
        let set = own.iter().find(|own| Some(own.object) == object);
        all.push(Printing {
            filaments: support_filaments(plate, set),
            from: 0.0,
        });
    }
    let whole = |key: &str| (plate.text(key)).and_then(|text| text.trim().parse::<usize>().ok());
    if whole("enable_prime_tower") == Some(1)
        && let Some(filament) = whole("wipe_tower_filament").filter(|filament| *filament > 0)
    {
        all.push(Printing {
            filaments: vec![filament],
            from: 0.0,
        });
    }
    all.retain(|one| !one.filaments.is_empty());
    // One for each painted facet among them.
    let mixed = edge_config::mixed::Mixed::read(plate).unwrap_or_default();
    for one in &mut all {
        one.filaments = crate::mixed::made_of(&mixed, std::mem::take(&mut one.filaments));
    }
    all
}

/// The filaments, from 1, chosen for an object's supports or raft where it
/// has any, and for the dense layers its parts rest on (Print.cpp
/// `support_material_extruders`). One the print has not is the first
/// ([`crate::support_filaments::Tools`]).
pub(crate) fn support_filaments(plate: &Settings, own: Option<&crate::OwnObject>) -> Vec<usize> {
    let count = crate::regions::filaments_in(plate);
    let read = |value: &str| value.trim().parse::<usize>().unwrap_or(0);
    let named = |pairs: &[(String, String)], key: &str| -> Option<usize> {
        (pairs.iter().find(|(name, _)| name == key)).map(|(_, value)| read(value))
    };
    let number = |key: &str| -> usize {
        own.and_then(|own| named(&own.settings, key))
            .or_else(|| plate.text(key).map(read))
            .unwrap_or(0)
    };
    let laid = |filament: usize| if filament > count { 1 } else { filament };
    if (["enable_support", "enforce_support_layers", "raft_layers"].iter())
        .all(|key| number(key) == 0)
    {
        // What stands beside a part with no supports is laid in their body's.
        return Some(number("support_filament"))
            .filter(|filament| *filament > 0 && crate::beside::any(plate, own))
            .map(laid)
            .into_iter()
            .collect();
    }
    let parts = (own.into_iter().flat_map(|own| &own.volumes))
        .filter(|part| part.kind == edge_3mf::PartKind::Normal)
        .filter_map(|part| named(&part.settings, "support_interface_filament"));
    ["support_filament", "support_interface_filament"]
        .map(number)
        .into_iter()
        .chain(parts)
        .filter(|filament| *filament > 0)
        .map(laid)
        .collect()
}

/// Puts where the prime tower stands in the settings the file lists, as the
/// reference does (its `Print::apply` has the place it found): the plate's
/// own of the values `wipe_tower_x` and `wipe_tower_y` have.
fn state_tower_place(config: &mut [(String, String)], plate: usize, x: f64, y: f64) {
    for (key, value) in config {
        let at = match key.as_str() {
            "wipe_tower_x" => x,
            "wipe_tower_y" => y,
            _ => continue,
        };
        let mut places: Vec<String> = value.split(',').map(str::to_owned).collect();
        // A plate with no value of its own has the first's.
        let place = if plate < places.len() { plate } else { 0 };
        places[place] = format!("{}", (at * 1000.0).round() / 1000.0);
        *value = places.join(",");
    }
}

/// Whether an object has supports, or may have them where it is painted or
/// marked so (`uses_support_filament`).
pub(crate) fn has_supports(plate: &Settings, own: Option<&crate::OwnObject>) -> bool {
    let on = |key: &str| {
        (own.and_then(|own| own.settings.iter().find(|(name, _)| name == key)))
            .map(|(_, value)| value.as_str())
            .or_else(|| plate.text(key))
            .and_then(|value| value.trim().parse::<f64>().ok())
            .is_some_and(|value| value > 0.0)
    };
    on("enable_support")
        || on("enforce_support_layers")
        || on("raft_layers")
        || crate::beside::any(plate, own)
        || own.is_some_and(|own| !own.support_paint.is_empty())
}

/// The lines a print's objects are told apart by, layer by layer.
struct Printed<'a> {
    layers: &'a [edge_slice::LayerRegions],
    /// By slot, with the filament of each, from 0.
    walls: &'a [Vec<Perimeters>],
    fills: &'a [Vec<Vec<ExtrusionPath>>],
    filaments: &'a [usize],
    supports: &'a [Vec<ExtrusionPath>],
    support_group: &'a [Vec<usize>],
    /// The filament each support line is asked to be laid in, from 1, and 0
    /// for any.
    support_filament: &'a [Vec<usize>],
}

/// Which objects are on each layer, a support layer counting as its
/// object's, and each object's outline with its supports and the filaments
/// it prints in (`plan_shared_pass`). Objects are sliced together, so whose
/// a line is goes by the nearest of the objects on its layer.
fn sharing_layers(
    mixed: &crate::layering::Mixed,
    group_of: &[usize],
    tops: &[f64],
    objects: &[Mesh],
    printed: &Printed<'_>,
) -> (
    Vec<crate::shared_pass::SharingLayer>,
    Vec<crate::shared_pass::SharingObject>,
) {
    let boxes: Vec<[f64; 4]> = (objects.iter())
        .map(|mesh| {
            let (low, high) = mesh.bounds().unwrap_or_default();
            [low[0], low[1], high[0], high[1]].map(f64::from)
        })
        .collect();
    let nearest = |at: Point2, among: &mut dyn Iterator<Item = usize>| -> Option<usize> {
        let (x, y) = (unscaled(at.x), unscaled(at.y));
        let away = |object: usize| {
            let [left, front, right, back] = boxes[object];
            (left - x).max(x - right).max(0.0) + (front - y).max(y - back).max(0.0)
        };
        among.min_by(|a, b| away(*a).total_cmp(&away(*b)))
    };
    let mut outlines: Vec<Vec<Point2>> = vec![Vec::new(); objects.len()];
    let mut filaments: Vec<std::collections::BTreeSet<usize>> =
        vec![Default::default(); objects.len()];
    let layers = (tops.iter().enumerate())
        .map(|(index, top)| {
            let mut on: Vec<usize> = (mixed.objects.iter().enumerate())
                .filter(|(_, object)| {
                    let at = object.tops.partition_point(|z| *z < top - 1e-4);
                    (object.tops.get(at)).is_some_and(|z| crate::shared_pass::same_top(*z, *top))
                })
                .map(|(object, _)| object)
                .collect();
            let own = !on.is_empty();
            for region in &printed.layers[index].regions {
                if let Some(first) = region.contour.points.first()
                    && let Some(object) = nearest(*first, &mut on.iter().copied())
                {
                    outlines[object].extend(&region.contour.points);
                }
            }
            for (slot, filament) in printed.filaments.iter().enumerate() {
                let loops = &printed.walls[slot][index].loops;
                let paths = &printed.fills[slot][index];
                let starts = (loops.iter().filter_map(|line| line.polygon.points.first()))
                    .chain(paths.iter().filter_map(|line| line.points.first()));
                for first in starts {
                    if let Some(object) = nearest(*first, &mut on.iter().copied()) {
                        filaments[object].insert(*filament);
                    }
                }
            }
            let paths = printed.supports.get(index).into_iter().flatten();
            let groups = printed.support_group.get(index).into_iter().flatten();
            let asked = printed.support_filament.get(index).into_iter().flatten();
            for ((path, group), asked) in paths.zip(groups).zip(asked) {
                let mut theirs =
                    (0..objects.len()).filter(|object| group_of.get(*object) == Some(group));
                if let Some(first) = path.points.first()
                    && let Some(object) = nearest(*first, &mut theirs)
                {
                    outlines[object].extend(&path.points);
                    on.push(object);
                    filaments[object].extend(asked.checked_sub(1));
                }
            }
            on.sort_unstable();
            on.dedup();
            crate::shared_pass::SharingLayer {
                top: *top,
                objects: on,
                own,
            }
        })
        .collect();
    let objects = (outlines.into_iter().zip(filaments))
        .map(|(points, filaments)| crate::shared_pass::SharingObject {
            hull: edge_geom::convex_hull(points),
            filaments: filaments.into_iter().collect(),
        })
        .collect();
    (layers, objects)
}

/// The rule by which the print's layers make up the prime tower's: from the
/// printer's limits on a layer's height, and the heights of objects whose
/// layers differ (`mixed_layering_tower_params`).
pub(crate) fn tower_ladder(
    settings: &Settings,
    mixed: Option<&crate::layering::Mixed>,
) -> Result<edge_tower::Ladder, Failure> {
    let list = |key: &str| -> Result<Vec<f64>, Failure> {
        Ok((settings.floats(key)?.unwrap_or_default().into_iter())
            .map(|value| value.unwrap_or(0.0))
            .collect())
    };
    let (finest, coarsest) = mixed.map_or((0.0, 0.0), |mixed| (mixed.finest, mixed.coarsest));
    let mut ladder = edge_tower::Ladder::new(
        &list("nozzle_diameter")?,
        &list("min_layer_height")?,
        &list("max_layer_height")?,
        finest,
        coarsest,
    );
    if let Some(mixed) = mixed.filter(|mixed| mixed.local) {
        ladder.objects = (mixed.objects.iter())
            .map(|object| edge_tower::ObjectTops {
                bottom: 0.0,
                tops: object.tops.clone(),
            })
            .collect();
    }
    Ok(ladder)
}

/// Whether the printer is one the reference groups filaments onto
/// nozzles of different kinds for (PrintConfig.cpp
/// `support_different_extruders`): one or two extruders, whose
/// `extruder_variant_list` names more than one kind between them.
pub(crate) fn groups_onto_nozzles(settings: &Settings) -> bool {
    let extruders = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
    let kinds: std::collections::BTreeSet<&str> = (settings.texts("extruder_variant_list"))
        .unwrap_or_default()
        .iter()
        .take(extruders)
        .flat_map(|list| list.split(','))
        .filter(|kind| !kind.is_empty())
        .collect();
    extruders <= 2 && kinds.len() > 1
}

/// Whether the first layer, `height` mm thick, goes through a part.
fn stands(body: &Body, height: f64) -> bool {
    (body.solid.bounds()).is_some_and(|(low, _)| f64::from(low[2]) < height)
}

/// What each part of an object that stands on the bed is made of
/// (`filament_type`), in the parts' order: those the first layer, `height`
/// mm thick, goes through.
fn on_the_bed(bodies: &[Body], object: usize, height: f64, settings: &Settings) -> Vec<String> {
    let types = settings.texts("filament_type").unwrap_or_default();
    (bodies.iter())
        .filter(|body| body.object.is_none_or(|of| of == object))
        .filter(|body| stands(body, height))
        .filter_map(|body| types.get(body.filament.saturating_sub(1)).cloned())
        .collect()
}

/// The top of `bodies`, which their meshes have at `seen`, as the reference
/// reckons it where they are given as it cuts them
/// ([`edge_mesh::SlicingMesh::top`]). The two are within a hair of each
/// other, which decides whether a layer whose middle falls on the top is
/// made.
fn top_of<'a>(bodies: impl IntoIterator<Item = &'a Body>, seen: f32) -> f64 {
    let seen = f64::from(seen);
    (bodies.into_iter())
        .map(|body| body.cut.as_ref().and_then(edge_mesh::SlicingMesh::top))
        .reduce(|a, b| Some(a?.max(b?)))
        .flatten()
        .filter(|top| (top - seen).abs() < 1e-4)
        .unwrap_or(seen)
}

/// `bodies` with each object ended where its layers end (`layers_to` its
/// top), if any would be cut above it. A layer whose middle falls on an
/// object's top is not made (Slicing.cpp `generate_object_layers`), but a
/// taller object beside it has that layer, and a cut there finds the top
/// face: 0.2 mm layers and a part 1.5 mm high. With Z contouring the layers
/// are cut near their bottoms, so a part that ends in the lower half of one
/// would be cut in it as well.
fn ended_by(
    bodies: &[Body],
    layers_to: impl Fn(f64) -> usize,
    planes: &[f64],
) -> Option<Vec<Body>> {
    let ends: Vec<Option<f64>> = (bodies.iter())
        .map(|body| {
            let parts = || bodies.iter().filter(|other| other.object == body.object);
            let seen = (parts().filter_map(|part| part.solid.bounds()))
                .map(|(_, high)| high[2])
                .fold(f32::MIN, f32::max);
            let end = planes.get(layers_to(top_of(parts(), seen))).copied();
            // Over the mesh there is nothing to cut.
            end.filter(|end| *end < f64::from(seen) + 1e-4)
        })
        .collect();
    ends.iter().any(Option::is_some).then(|| {
        (bodies.iter().cloned().zip(ends))
            .map(|(mut body, end)| {
                if let Some(cut) = &mut body.cut {
                    cut.ends_at = end;
                }
                body
            })
            .collect()
    })
}

/// Each of `count` objects' printed parts together as the reference cuts
/// them ([`Body::cut`]), gathered by [`Body::object`]; none for an object
/// with a part not given so.
fn object_cuts(bodies: &[Body], count: usize) -> Vec<Option<edge_mesh::SlicingMesh>> {
    (0..count)
        .map(|object| {
            let mut parts = bodies.iter().filter(|body| body.object == Some(object));
            let mut whole = parts.next()?.cut.clone()?;
            for body in parts {
                whole.extend(body.cut.as_ref()?);
            }
            Some(whole)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use edge_geom::Polygon;

    use super::*;

    /// The corners round to single precision, half a unit or more off the
    /// place the project gives, and copies in a row are put in order by it.
    /// The label's own centre stays the middle of its box.
    #[test]
    fn a_label_says_where_the_project_has_its_copy() {
        let mesh = Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
            [193.0, 127.5, 0.0],
            [210.0, 144.5, 5.0],
        ));
        let label = crate::InstanceLabel {
            object: 0,
            copy: 0,
            name: "hour".into(),
            identify: 1,
        };
        let settings = Settings::default();
        let told = |middles: &[[i64; 2]]| {
            let labels = std::slice::from_ref(&label);
            let labels = object_labels(&[&mesh], labels, middles, &[0.0], &settings).unwrap();
            (labels[0].centre, labels[0].shift)
        };
        let place = Point2 {
            x: 203_000_001,
            y: 135_999_999,
        };
        assert_eq!(told(&[[place.x, place.y]]), ([201.5, 136.0], Some(place)));
        // A bare model has none.
        assert_eq!(told(&[]), ([201.5, 136.0], None));
    }

    /// An automatic brim goes by what each object is made of where it
    /// stands on the bed, not by the first filament.
    /// The reference leaves them as they were (PrintObjectSlice.cpp: a
    /// negative value only trims there).
    #[test]
    fn a_hole_between_two_regions_is_made_smaller() {
        let square = |left: f64, right: f64, half: f64| {
            let corners = [(left, -half), (right, -half), (right, half), (left, half)];
            let points = corners.map(|(x, y)| Point2::from_mm(x, y));
            ExPolygon {
                contour: Polygon {
                    points: points.to_vec(),
                },
                holes: Vec::new(),
            }
        };
        // A frame 20 mm across round a hole of 10, one region left of its
        // middle and one right of it.
        let hole = [square(-5.0, 5.0, 5.0)];
        let part =
            |left, right| edge_clip::difference(&[square(left, right, 10.0)], &hole).unwrap();
        let resized = |contour: f64, hole: f64| {
            let mut layer = edge_slice::LayerRegions {
                regions: part(-10.0, 10.0),
                by_filament: vec![(1, part(-10.0, 0.0)), (2, part(0.0, 10.0))],
                z: 0.0,
                cut_by_filament: Vec::new(),
                open_chains: 0,
            };
            compensate_size(&mut layer, scaled(contour), scaled(hole), &[1, 2]).unwrap();
            let area = |of: &[ExPolygon]| {
                let of: f64 = of.iter().map(ExPolygon::area_mm2).sum();
                (of * 100.0).round() / 100.0
            };
            let own = |at: usize| area(&layer.by_filament[at].1);
            (area(&layer.regions), own(0), own(1))
        };
        assert_eq!(resized(0.0, 0.0), (300.0, 150.0, 150.0));
        // The first has the two corners of 0.5 by 0.5 mm both reach.
        assert_eq!(resized(0.0, -0.5), (319.0, 160.0, 159.0));
        assert_eq!(resized(-0.5, -0.5), (280.0, 140.5, 139.5));
        assert_eq!(resized(-0.5, 0.0), (261.0, 130.5, 130.5));
    }

    #[test]
    fn an_object_is_made_of_what_its_parts_on_the_bed_are() {
        let plate = Settings::from_json(r#"{"filament_type": ["PLA", "PETG", "ABS"]}"#).unwrap();
        let part = |object, filament, low: f32| {
            let solid = edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                [0.0, 0.0, low],
                [10.0, 10.0, low + 5.0],
            ));
            let lone = crate::load::lone(std::path::Path::new("part.3mf"), solid).unwrap();
            let mut body = lone.bodies.into_iter().next().unwrap();
            (body.object, body.filament, body.given) = (Some(object), filament, true);
            body
        };
        let bodies = [part(0, 1, 0.0), part(1, 2, 0.0), part(1, 3, 5.0)];
        assert_eq!(on_the_bed(&bodies, 0, 0.2, &plate), ["PLA"]);
        assert_eq!(on_the_bed(&bodies, 1, 0.2, &plate), ["PETG"]);
        // And its supports are told what it itself is printed in.
        let of = |at| filaments_of_one(&plate, &[], (&[0, 1], at), &bodies, &[]);
        assert_eq!([of(0), of(1)], [vec![1], vec![2, 3]]);
        let all = filaments_of_one(&plate, &[], (&[0], 0), &bodies, &[]);
        assert_eq!(all, [1, 2, 3]);
    }

    /// A block from 1.6 to 7 mm up, centred on itself in single precision as
    /// the reference centres each part, ends a hair under 7 mm: at 0.3 mm on a first layer of
    /// 0.25 the 24th layer's middle is not in it. And where layers are cut
    /// near their bottoms, an object beside a taller one still ends with
    /// the last layer whose middle is in it.
    #[test]
    fn an_object_ends_where_the_reference_ends_it() {
        let body = |object, low: f32, high: f32| {
            let solid = edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                [0.0, 0.0, low],
                [10.0, 10.0, high],
            ));
            let cut = edge_3mf::lone_cut(&solid, [0.0; 3]);
            let lone = crate::load::lone(std::path::Path::new("part.3mf"), solid).unwrap();
            let mut body = lone.bodies.into_iter().next().unwrap();
            (body.object, body.cut) = (Some(object), Some(cut));
            body
        };
        let seven = [body(0, 0.0, 1.6), body(0, 1.6, 7.0)];
        let layers = |top| edge_slice::layer_planes_for(0.0, top, 0.25, 0.3, 0.08).len();
        assert_eq!(layers(top_of(&seven, 7.0)), 23);
        assert_eq!(layers(7.0), 24);

        let middles = [0.1, 0.3, 0.5, 0.7];
        let low = [0.1, 0.25, 0.45, 0.65];
        let two = |second: f32| [body(0, 0.0, 0.8), body(1, 0.0, second)];
        let layers_to = |top: f64| middles.partition_point(|middle| *middle < top);
        let cut = |bodies: &[Body], at: usize, planes: &[f64]| -> Vec<usize> {
            (edge_slice::slice_cut(bodies[at].cut.as_ref().unwrap(), planes).iter())
                .map(|layer| layer.polygons.len())
                .collect()
        };
        let ended = ended_by(&two(0.48), layers_to, &low).unwrap();
        assert_eq!(cut(&ended, 0, &low), [1, 1, 1, 1]);
        assert_eq!(cut(&ended, 1, &low), [1, 1, 0, 0]);
        // Cut through its middle, the layer over a top is met only where
        // its middle is the top.
        assert!(ended_by(&two(0.48), layers_to, &middles).is_none());
        let ended = ended_by(&two(0.5), layers_to, &middles).unwrap();
        assert_eq!(cut(&ended, 0, &middles), [1, 1, 1, 1]);
        assert_eq!(cut(&ended, 1, &middles), [1, 1, 0, 0]);
    }

    /// Support in a filament of an object's own is printed from that
    /// filament's nozzle, also where no part is.
    #[test]
    fn an_objects_support_filament_counts_among_the_nozzles_printed_from() {
        let plate = Settings::from_json(
            r#"{"filament_diameter": ["1.75", "1.75", "1.75"], "enable_support": "0"}"#,
        )
        .unwrap();
        let mesh =
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]));
        let bodies = (crate::load::lone(std::path::Path::new("cube.3mf"), mesh).unwrap()).bodies;
        let pairs = |all: &[(&str, &str)]| -> Vec<(String, String)> {
            (all.iter())
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect()
        };
        let mut own = crate::OwnObject {
            object: 0,
            name: String::new(),
            filament: None,
            settings: pairs(&[("support_filament", "3")]),
            volumes: vec![crate::OwnVolume {
                placed: None,
                kind: edge_3mf::PartKind::Normal,
                name: String::new(),
                filament: None,
                settings: pairs(&[("support_interface_filament", "2")]),
                mesh: Mesh::default(),
                cut: None,
            }],
            ranges: Vec::new(),
            support_paint: Vec::new(),
            support_paint_cut: Vec::new(),
            support_marks: Vec::new(),
            layer_height_profile: None,
            solid: Mesh::default(),
        };
        let larger = [("nozzle_diameter".to_owned(), "0.6".to_owned())];
        let nozzle = [[].into(), [].into(), larger.into()];
        let otherwise = |own: &crate::OwnObject| {
            prints_otherwise(&nozzle, &plate, std::slice::from_ref(own), &bodies, &[])
        };
        assert_eq!(support_filaments(&plate, Some(&own)), [0; 0]);
        assert!(!otherwise(&own));
        // Fill from the larger nozzle within a modifier or a range alone.
        let mut inside = own.clone();
        inside.volumes[0].kind = edge_3mf::PartKind::Modifier;
        inside.volumes[0].settings = pairs(&[("sparse_infill_filament", "3")]);
        assert!(otherwise(&inside));
        inside.volumes.clear();
        assert!(!otherwise(&inside));
        inside.ranges.push(edge_3mf::LayerRange {
            min_z: 1.0,
            max_z: 2.0,
            settings: pairs(&[("extruder", "3")]),
        });
        assert!(otherwise(&inside));
        own.settings.extend(pairs(&[("raft_layers", "3")]));
        assert_eq!(support_filaments(&plate, Some(&own)), [3, 2]);
        assert!(otherwise(&own));
        // One the print has not is its first.
        own.settings[0].1 = "7".to_owned();
        assert_eq!(support_filaments(&plate, Some(&own)), [1, 2]);
    }

    #[test]
    fn what_prints_is_measured_from_its_objects_bottom() {
        let block = |low: f32, high: f32| Mesh {
            vertices: vec![[0.0, 0.0, low], [9.0, 0.0, low], [0.0, 9.0, high]],
            triangles: vec![[0, 1, 2]],
        };
        let body = |filament: usize, object: usize, low: f32| Body {
            solid: block(low, low + 3.0),
            cut: None,
            negative: None,
            filament,
            given: true,
            of_object: None,
            part: None,
            object: Some(object),
            negative_cut: None,
        };
        // A part on another, both 1 mm up; an object sunk 2 mm in the bed
        // whose second part starts at 0.5 mm.
        let bodies = [
            body(1, 0, 1.0),
            body(2, 0, 4.0),
            body(1, 1, -2.0),
            body(3, 1, 0.5),
        ];
        let settings = |json: &str| Settings::from_json(json).unwrap();
        let plain = settings(r#"{"filament_diameter": ["1.75", "1.75", "1.75"]}"#);
        let found: Vec<(Vec<usize>, f64)> = (printing(&plain, &[], &bodies, &[]).into_iter())
            .map(|one| (one.filaments, one.from))
            .collect();
        assert_eq!(
            found,
            [
                (vec![1], 0.0),
                (vec![2], 3.0),
                (vec![1], -2.0),
                (vec![3], 0.5)
            ]
        );
        // The filament set for the tower prints from the bed, with a tower.
        for (on, count) in [("1", 5), ("0", 4)] {
            let tower = settings(&format!(
                r#"{{"filament_diameter": ["1.75", "1.75", "1.75"],
                    "enable_prime_tower": "{on}", "wipe_tower_filament": "2"}}"#
            ));
            assert_eq!(printing(&tower, &[], &bodies, &[]).len(), count);
        }
        // So do supports in filaments chosen for them, each object's, where
        // it has any.
        for (on, count) in [("1", 6), ("0", 4)] {
            let supported = settings(&format!(
                r#"{{"filament_diameter": ["1.75", "1.75", "1.75"],
                    "enable_support": "{on}", "support_filament": "0",
                    "support_interface_filament": "3"}}"#
            ));
            let found = printing(&supported, &[], &bodies, &[]);
            assert_eq!(found.len(), count);
            for one in &found[4..] {
                assert_eq!((&one.filaments, one.from), (&vec![3], 0.0));
            }
        }
    }

    #[test]
    fn the_first_layers_hull_reaches_out_to_the_skirt_with_or_without_loops() {
        // A 20 mm cube in the middle of a 256 mm bed, Bambu Lab's
        // settings: a skirt one layer high with no loops, 2 mm off. The
        // reference's start G-code is given 116 x 116 and 24 x 24 for it.
        let cube = [ExPolygon {
            contour: rect(118.0, 118.0, 138.0, 138.0),
            holes: Vec::new(),
        }];
        let settings = Settings::from_json(
            r#"{"skirt_loops": "0", "skirt_height": "1", "skirt_distance": "2",
                "head_wrap_detect_zone": ["226x224", "256x224", "256x256", "226x256"]}"#,
        )
        .unwrap();
        let adhesion = AdhesionSettings::from_settings(&settings).unwrap();
        let objects = [(
            Point2::from_mm(118.0, 118.0),
            Point2::from_mm(138.0, 138.0),
            Point2::from_mm(128.0, 128.0),
        )];
        let round = cube[0].contour.points.clone();
        let facts = plate_facts(
            PlateInput {
                rounds: &[(&round, 2.0)],
                first: &cube,
                brim: &[],
                tower: &[],
                objects: &objects,
            },
            &adhesion,
            &settings,
        )
        .unwrap();
        let [x0, y0, x1, y1] = facts.first_layer_box.unwrap();
        for (found, wanted) in [(x0, 116.0), (y0, 116.0), (x1, 140.0), (y1, 140.0)] {
            assert!((found - wanted).abs() < 0.01, "{:?}", facts.first_layer_box);
        }
        assert_eq!(facts.first_layer_centre, Some([128.0, 128.0]));
        assert!(!facts.in_head_wrap_detect_zone);
        // A tower in the zone's corner reaches into it.
        let tower = [
            (230.0, 230.0),
            (250.0, 230.0),
            (250.0, 250.0),
            (230.0, 250.0),
        ]
        .map(|(x, y)| Point2::from_mm(x, y));
        let with_tower: Vec<Point2> = round.iter().chain(&tower).copied().collect();
        let facts = plate_facts(
            PlateInput {
                rounds: &[(&with_tower, 2.0)],
                first: &cube,
                brim: &[],
                tower: &tower,
                objects: &objects,
            },
            &adhesion,
            &settings,
        )
        .unwrap();
        assert!(facts.in_head_wrap_detect_zone);
        // The middle leaves the tower out.
        assert_eq!(facts.first_layer_centre, Some([128.0, 128.0]));
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Polygon {
        Polygon {
            points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        }
    }

    /// A 20 mm square with a 10 mm square hole in it.
    fn frame() -> ExPolygon {
        let mut hole = rect(5.0, 5.0, 15.0, 15.0);
        hole.points.reverse();
        ExPolygon {
            contour: rect(0.0, 0.0, 20.0, 20.0),
            holes: vec![hole],
        }
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        regions.iter().map(ExPolygon::area_mm2).sum()
    }

    #[test]
    fn outlines_and_holes_are_resized_each_by_its_own_amount() {
        let sized = |contour: f64, hole: f64| {
            area(&shrink_contour_holes(scaled(contour), scaled(hole), &[frame()]).unwrap())
        };
        assert!((sized(0.0, 0.0) - 300.0).abs() < 1e-6);
        // The outline out by 0.1 mm a side; the hole larger by 0.2 mm a side.
        assert!((sized(0.1, 0.0) - (20.2 * 20.2 - 100.0)).abs() < 1e-3);
        assert!((sized(0.0, 0.2) - (400.0 - 10.4 * 10.4)).abs() < 1e-3);
        // And smaller, both.
        assert!((sized(-0.1, -0.2) - (19.8 * 19.8 - 9.6 * 9.6)).abs() < 1e-3);
        // An outline shrunk to nothing takes its region with it.
        let speck = ExPolygon {
            contour: rect(0.0, 0.0, 0.1, 0.1),
            holes: Vec::new(),
        };
        assert!(
            shrink_contour_holes(scaled(-0.1), 0, &[speck])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_layer_in_two_filaments_is_resized_as_a_whole() {
        // Two halves of a 20 mm square, one in each filament.
        let half = |x0: f64, x1: f64| ExPolygon {
            contour: rect(x0, 0.0, x1, 20.0),
            holes: Vec::new(),
        };
        let layer = || edge_slice::LayerRegions {
            z: 0.1,
            regions: vec![half(0.0, 20.0)],
            by_filament: vec![(1, vec![half(0.0, 10.0)]), (2, vec![half(10.0, 20.0)])],
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        // Grown: the whole is out by 0.1 mm, the shares still tile it,
        // and the seam between them has not moved in the first one's
        // favour by more than it reached.
        let mut grown = layer();
        compensate_size(&mut grown, scaled(0.1), 0, &[]).unwrap();
        assert!((area(&grown.regions) - 20.2 * 20.2).abs() < 1e-3);
        let shares: f64 = grown.by_filament.iter().map(|(_, own)| area(own)).sum();
        assert!((shares - area(&grown.regions)).abs() < 1e-3);
        assert!(area(&grown.by_filament[0].1) > area(&grown.by_filament[1].1));
        // What both reach is that of the part that comes first.
        let mut turned = layer();
        compensate_size(&mut turned, scaled(0.1), 0, &[2, 1]).unwrap();
        for (share, wide) in turned.by_filament.iter().zip([10.0, 10.2]) {
            assert!((area(&share.1) - wide * 20.2).abs() < 1e-3);
        }
        // Shrunk: every share is trimmed to the layer shrunk.
        let mut shrunk = layer();
        compensate_size(&mut shrunk, scaled(-0.1), 0, &[]).unwrap();
        assert!((area(&shrunk.regions) - 19.8 * 19.8).abs() < 1e-3);
        for (_, own) in &shrunk.by_filament {
            assert!((area(own) - 9.9 * 19.8).abs() < 1e-3);
        }
    }

    /// A shelf: a 4 mm post under a 16 mm cap, standing at `(x, y)`.
    fn shelf(x: f64, y: f64) -> Vec<Vec<ExPolygon>> {
        let island = |half: f64| ExPolygon {
            contour: rect(x - half, y - half, x + half, y + half),
            holes: Vec::new(),
        };
        (0..30)
            .map(|layer| vec![island(if layer < 20 { 2.0 } else { 8.0 })])
            .collect()
    }

    #[test]
    fn a_point_some_nanometres_out_of_its_object_is_still_its_own() {
        let within = |low: f64, high: f64| {
            let middle = 0.5 * (low + high);
            (
                Point2::from_mm(low, low),
                Point2::from_mm(high, high),
                Point2::from_mm(middle, middle),
            )
        };
        // A small one in the hole of a large one.
        let objects = [within(0.0, 100.0), within(40.0, 60.0)];
        let at = |x: i64| Point2 { x, y: 50_000_000 };
        assert_eq!(owner_of(&objects, at(39_999_997)), 1);
        assert_eq!(owner_of(&objects, at(39_000_000)), 0);
        // Out of both.
        for x in [100_000_002, 100_200_000] {
            let frame = frame_of(&objects, &[0.0, 0.5], Some(at(x))).unwrap();
            assert_eq!((frame.origin, frame.turned), (objects[0].2, 0.0));
        }
    }

    #[test]
    fn supports_are_laid_about_each_objects_own_middle() {
        let support = SupportSettings {
            enabled: true,
            ..SupportSettings::default()
        };
        let frame = |x: f64, y: f64, middle: Point2| {
            (
                Point2::from_mm(x - 8.0, y - 8.0),
                Point2::from_mm(x + 8.0, y + 8.0),
                middle,
            )
        };
        // Two shelves, the second off the first by an amount the base's
        // spacing does not divide, each with its own middle.
        let (a, b) = (shelf(50.0, 50.0), shelf(91.3, 57.77));
        let plate: Vec<Vec<ExPolygon>> = a
            .iter()
            .zip(&b)
            .map(|(a, b)| a.iter().chain(b).cloned().collect())
            .collect();
        let outlines: Vec<&[ExPolygon]> = plate.iter().map(Vec::as_slice).collect();
        let objects = [
            frame(50.0, 50.0, Point2::from_mm(50.0, 50.0)),
            frame(91.3, 57.77, Point2::from_mm(91.3, 57.77)),
        ];
        assert_eq!(owner_of(&objects, Point2::from_mm(91.0, 60.0)), 1);
        // Just outside every box, the nearest takes it.
        assert_eq!(owner_of(&objects, Point2::from_mm(41.9, 50.0)), 0);
        let made = supports_by_object(
            &outlines,
            &objects,
            &[],
            Point2::from_mm(0.0, 0.0),
            0.2,
            0.2,
            &support,
            &[],
            &[],
            Vec::new(),
            None,
            &[],
            &Default::default(),
        )
        .unwrap()
        .made
        .lines;
        // Each shelf's supports are the same, moved with it.
        let (dx, dy) = (
            objects[1].2.x - objects[0].2.x,
            objects[1].2.y - objects[0].2.y,
        );
        let mut held = 0;
        for layer in &made {
            let mut first: Vec<Vec<(i64, i64)>> = Vec::new();
            let mut second: Vec<Vec<(i64, i64)>> = Vec::new();
            for path in layer {
                let at = path.points[0];
                if at.x < Point2::from_mm(70.0, 0.0).x {
                    first.push(path.points.iter().map(|p| (p.x, p.y)).collect());
                } else {
                    second.push((path.points.iter()).map(|p| (p.x - dx, p.y - dy)).collect());
                }
            }
            held += first.len();
            first.sort();
            second.sort();
            assert_eq!(first, second);
        }
        assert!(held > 0, "the shelves needed supports");
    }

    #[test]
    fn only_trees_that_find_their_own_overhangs_leave_short_bridges_out() {
        for (kind, length) in [
            ("tree(auto)", 8.0),
            ("tree(manual)", 0.0),
            ("normal(auto)", 0.0),
            ("normal(manual)", 0.0),
        ] {
            let settings = Settings::from_json(&format!(
                r#"{{"enable_support": "1", "support_type": "{kind}", "max_bridge_length": "8"}}"#
            ))
            .unwrap();
            let support = SupportSettings::from_settings(&settings).unwrap();
            assert_eq!(
                bridges_left_out(&settings, &support).unwrap(),
                length,
                "{kind}"
            );
            // As the walls have it.
            let walls = edge_gcode::PrintSettings::for_filament(&settings, 0).unwrap();
            assert_eq!(walls.bridges_left_out, length, "{kind}");
        }
    }

    #[test]
    fn overhangs_land_where_the_settings_put_supports() {
        let square = |low: f64, high: f64| {
            vec![ExPolygon {
                contour: Polygon {
                    points: [(low, low), (high, low), (high, high), (low, high)]
                        .map(|(x, y)| Point2::from_mm(x, y))
                        .to_vec(),
                },
                holes: Vec::new(),
            }]
        };
        let of = |json: &str, enforced: bool, blocked: bool| {
            let settings = Settings::from_json(json).unwrap();
            let support = SupportSettings::from_settings(&settings).unwrap();
            let layers = |given: bool, low: f64| {
                if given {
                    vec![Vec::new(), square(low, 10.0), Vec::new()]
                } else {
                    Vec::new()
                }
            };
            let annotations = edge_support::Annotations {
                enforcers: layers(enforced, 0.0),
                blockers: layers(blocked, 5.0),
                ..Default::default()
            };
            landings_of(&settings, &support, &annotations, 3).unwrap()
        };
        use Landing::{Everywhere, Nowhere};
        let normal = r#"{"enable_support": "1", "support_type": "normal(auto)"}"#;
        // The first layer is on the bed.
        assert_eq!(of(normal, false, false), [Nowhere, Everywhere, Everywhere]);
        // A blocker, grown by 0.1 mm, on its own layer only.
        let found = of(normal, true, true);
        assert_eq!(found[2], Everywhere);
        let Landing::Off(areas) = &found[1] else {
            panic!("{found:?}");
        };
        assert!((areas[0].area_mm2() - 5.2 * 5.2).abs() < 1e-3);
        // By hand, only where a part asks for it.
        let manual = r#"{"enable_support": "1", "support_type": "normal(manual)"}"#;
        assert_eq!(of(manual, false, true), [Nowhere, Nowhere, Nowhere]);
        let found = of(manual, true, true);
        assert_eq!(found[2], Nowhere);
        let Landing::On(areas) = &found[1] else {
            panic!("{found:?}");
        };
        assert!((areas[0].area_mm2() - (100.0 - 5.1 * 5.1)).abs() < 1e-3);
        // Nowhere without supports, without a gap over them, and where they
        // leave every bridge out.
        for json in [
            r#"{"enable_support": "0", "support_type": "normal(auto)"}"#,
            r#"{"enable_support": "1", "support_type": "normal(auto)", "support_top_z_distance": "0"}"#,
            r#"{"enable_support": "1", "support_type": "normal(auto)", "bridge_no_support": "1"}"#,
            r#"{"enable_support": "1", "support_type": "tree(auto)", "support_critical_regions_only": "1"}"#,
        ] {
            assert!(
                of(json, false, false).iter().all(|on| *on == Nowhere),
                "{json}"
            );
        }
    }

    /// A block in a frame's hole: the brim round the block is the block's,
    /// though all of it is within the frame's bounds, and the lines along
    /// the frame's hole and round it are the frame's.
    #[test]
    fn a_line_of_brim_in_a_frames_hole_is_told_by_the_outlines() {
        let square = |low: f64, high: f64| Polygon {
            points: [(low, low), (high, low), (high, high), (low, high)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        };
        let mut hole = square(8.0, 52.0);
        hole.points.reverse();
        let island = |contour, holes| vec![ExPolygon { contour, holes }];
        let footprints: Vec<Footprint> = vec![
            (0, island(square(0.0, 60.0), vec![hole]), 5.0, None),
            (1, island(square(22.0, 38.0), Vec::new()), 5.0, None),
        ];
        let bounds = footprint_bounds(&footprints);
        let grounds: Vec<&[ExPolygon]> = (footprints.iter().map(|own| own.1.as_slice())).collect();
        let round = |low: f64, high: f64| {
            let line = ExtrusionLoop {
                starts: None,
                widths: Vec::new(),
                clockwise: false,
                circle_compensation: false,
                no_seam_gap: false,
                polygon: square(low, high),
                role: edge_extrusion::Role::Brim,
                is_hole: false,
                depth: 0,
                flow: edge_extrusion::Flow::new(0.5, 0.2, 0.4).unwrap(),
                brick: Default::default(),
            };
            laid_round(&bounds, &grounds, &line)
        };
        assert_eq!((round(21.0, 39.0), round(18.0, 42.0)), (1, 1));
        assert_eq!((round(9.0, 51.0), round(-1.0, 61.0)), (0, 0));
    }
}
