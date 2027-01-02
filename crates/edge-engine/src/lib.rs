//! The slicing pipeline behind one call, for whatever drives it: the
//! command line, the desktop app, a test.
//!
//! [`open`] reads a model, [`prepare`] settles what it is sliced with,
//! [`slice`] does the work and [`Sliced::gcode`] writes the result. A
//! [`Model`] is a file held in memory to be changed first: what stands on
//! its plates moved, added, taken away. For
//! looking at, [`Opened::scene`] gives the file's objects as meshes and
//! [`read_toolpath`] the moves of a finished G-code file. [`followed`]
//! says, for a set of settings, which of them the engine reads. Nothing
//! here prints or touches a window; a [`Watcher`] is told how far the
//! work has got and may stop it.

mod arrange_to_slice;
mod bambu_mixes;
mod bambu_tower;
mod bed_edge;
mod bed_marks;
mod bed_slabs;
mod beside;
mod brick;
mod brim_ground;
mod brim_groups;
mod brim_widths;
mod by_colour;
mod by_flow;
mod by_object;
pub mod calib;
mod clearances;
mod clock;
pub mod compare;
mod conflicts;
mod connected;
mod contour;
mod copies;
mod covers;
pub mod curved;
pub mod drawn;
mod empty_layers;
mod excluded;
pub mod export;
mod far_apart;
mod features;
pub mod flexi;
pub mod flush;
mod flush_into_objects;
mod flush_into_support;
mod followed;
mod gcode_pictures;
mod grouping;
mod heatless_bed;
mod held;
mod holes;
mod hollow;
mod idle_modifiers;
mod interface_temperature;
mod interlocking;
mod job;
pub mod lay_on_face;
mod layer_codes;
mod layer_heights;
mod layering;
mod light_walls;
mod load;
pub mod mass;
mod missing_filaments;
mod mix_bias;
mod mix_indent;
mod mixed;
mod mixed_heights;
mod older_project;
mod open_outlines;
pub use excluded::is_valid_excluded;
pub use mixed::kinds as filament_kinds;
mod amf;
mod gltf;
mod model;
mod names;
mod neighbours;
mod nozzle_edits;
mod nozzle_features;
mod nozzle_process;
mod nozzle_set;
mod nozzle_split;
mod nozzle_values;
mod object_temperature;
mod object_towers;
mod object_values;
mod octrees;
mod order;
pub mod orient;
mod overhang_faces;
mod overhangs;
mod owners;
mod pace;
mod paint;
mod picture;
mod pipeline;
mod planned_towers;
mod plate_tower;
mod plate_warnings;
mod presets;
mod preview;
mod prime_into_model;
mod priming;
mod print_mode;
mod printable;
mod project_fill;
pub mod pushfit;
mod rack;
mod reach;
mod reach_skirts;
pub use reach::has_reach_zones;
mod refusal;
mod regions;
mod reserved;
mod resin_wells;
mod scene;
pub mod seam_paint;
mod sequential;
mod shared_pass;
mod short_layers;
mod shrinkage;
mod side_pins;
mod skirt_nozzles;
mod slabs;
pub mod sliced_file;
mod sole_part;
mod spiral;
pub mod standing;
mod step;
mod step_export;
mod sublayers;
mod support_bridges;
mod support_filaments;
mod support_matching;
mod support_nozzles;
pub mod tac;
mod tac_data;
mod tool_space;
mod toolpath;
mod toolpath_obj;
pub mod tops;
mod unfollowed;
mod unknown_names;
mod warnings;

use std::{error::Error, fmt};

pub use amf::is_amf;
pub use arrange_to_slice::{Arrange, ArrangedToSlice, ToSlice, open_to_slice};
pub use bed_edge::Edge as BedEdge;
pub use bed_marks::{BedMarks, bed_marks};
pub use beside::{BesideNotice, Reached};
pub use clearances::{Clearance, Clearances, Room};
pub use clock::timestamp;
pub use conflicts::Conflict;
pub use edge_3mf::plate_gcodes;
pub use edge_3mf::{Band, Gap, GapUse, HeightPattern, ImageRecipe, Source, SourceUnit};
pub use edge_3mf::{
    CustomGcode, CustomItem, CustomKind, CustomMode, CutRecipe, EmbossBend, InsidePreset,
    InsideUnread, LayerRange, Layout, MeshStat, PaintKind, PartKind, Pictures, PreciseSeam,
    RecipeDrawn, RecipeGroove, RecipeKind, RecipeSheet, TextConfiguration, TextVolume,
    TextureLayer, Textures, gcode_md5,
};
pub use edge_3mf::{DescriptorType, EmbossShape, HorizontalAlign, VerticalAlign, g17};
pub use edge_3mf::{
    InlineAnchor, InlineShape, InlineSource, MAX_INLINE_SHAPES, MAX_INLINE_USES, add_inline,
    inline_entry_name, inline_from_json, inline_to_json, is_inline_code,
};
pub use edge_3mf::{PRINT_HISTORY, PrintAction, PrintEntry, PrintHistory};
pub use edge_gcode::{PlannedSeam, Seam};
pub use edge_mesh::Transform;
/// Stops a mesh boolean under way (a curved cut's preview).
pub use edge_mesh::boolean::Cancel as BooleanCancel;
/// Why a part cannot go into a boolean ("Mesh boolean"'s reasons).
pub use edge_mesh::boolean::InputError as BooleanInputError;
pub use edge_mesh::boolean::Op as BooleanOp;
pub use edge_mesh::covering::Covering;
/// Painting a mesh's triangles, and finding which one a line of sight
/// meets, for the painting tools of whoever shows a model.
pub use edge_mesh::{Mesh, airbrush, raycast, remesh, selector, simplify, touching};
pub use edge_slice::layering::EditAction;
pub use edge_split as split;
pub use edge_support::Hanging;
/// Making what stands beside an object geometry of the model
/// ([`Model::bake`]): how, and what comes of it.
pub use edge_support::{BAKED_GAP, BAKED_WEB_INTO, BAKED_WIDE, Bake, Baking, Beside, RIB_GAP};
pub use empty_layers::EmptyLayers;
pub use far_apart::{FarApart, far_apart};
pub use followed::{Followed, followed, followed_in, settled, with_flows};
pub use gcode_pictures::{Drawing, PictureFormat, PictureWanted, pictures_wanted, with_pictures};
pub use gltf::is_gltf;
pub use grouping::Grouped;
pub use heatless_bed::{Unheated, unheated};
pub use idle_modifiers::Idle;
pub use job::{BedType, Chosen, Job, Overrides, Sourced, prepare, prepare_noted};
pub use layering::{ObjectLayers, ProfileEdit};
pub use load::{InstanceLabel, Loaded, Opened, OwnObject, OwnVolume, PlacedMesh, PlateInfo, open};
pub use model::SettingChange;
pub use model::TOWER_PLACE;
pub use model::arrangement::{KeptOff, kept_off, kept_off_with_supports};
pub use model::clipboard::Copied;
pub use model::edited;
pub use model::emboss;
pub use model::filament_nozzles::{NozzleChoice, kind_pins, rack_pins, set_nozzles};
pub use model::file_colours::{ColourGroups, Decoded, Looks, colours_of, covered, coverings_of};
pub use model::image_fill::{
    ImageFill, ImageFillNow, ImageFillPreview, ImageFilled, Picture, Projecting,
};
pub use model::import_mode::MadeFit;
pub use model::measure;
pub use model::printed::{block as settings_block, settings_in};
pub use model::sculpted;
pub use model::textured;
pub use model::{
    AlignTo, Aligned, Applied, ArrangeOptions, ArrangeScope, Arranged, AutoFitted, BakedInto, Bed,
    BooleanFailure, BrimEar, BrimEars, BuildVolume, CONNECTOR_HOLE_OVERLAP, CUT_THICKNESS_MAX,
    Changed, Connector, ConnectorKind, ConnectorShape, ConnectorStyle, CutDone, CutEdit,
    CutOptions, CutPieces, CutSection, CutStanding, CutThickness, DrawnCut, EAR_RADIUS, FILL_CAP,
    FIRST_LATER_LAYER, FaceHit, FaceUnder, FillLayout, FillOptions, FillPlan, FitVolume,
    FlushBasis, GAP_MOST, Groove, ImageObject, ImageObjectPart, LAST_LAYER, LONGEST_PLATE_NAME,
    LayerSequence, Look, MAX_FILAMENTS, MAX_PLATES, MeshErrors, Model, ModelCopy, ModelObject,
    ModelPlate, NEXT_COLOURS, Neighbours, NewPart, ObjectBoolean, OrientScope, Oriented,
    PRIMITIVES, PlateSettings, PlateStamp, Prepared, Reach, Reloaded, Remade, Saved, Saving, Shape,
    Side, SnapHeld, SplitArranged, SplitDone, SplitPart, SplitWatch, Sprayed, Standing, Stands,
    SurfaceUnder, connector_mesh, mix_step, open_edges, own_settings, primitive_size,
    printer_volume, project_settings, split_plan,
};
pub use model::{
    Expansion, HandEdit, PatternGrid, PatternHealth, PatternProblem, expand_pattern,
    pattern_changes, pattern_clashes, pattern_edits, pattern_owns, pattern_problem,
};
pub use names::Names;
pub use nozzle_edits::{NozzleEdits, is_nozzles_own, nozzle_id};
pub use nozzle_process::{
    NozzleOffer, NozzleProcess, NozzleProcesses, OwnProcess, ProcessReplacement, plate_nozzle,
    plate_replacement, rack_size_id,
};
pub use nozzle_set::flows_shared_out;
pub use nozzle_split::{
    link_nozzles, link_sizes, nozzle_sizes, nozzles_differ, nozzles_split, sizes_differ,
    split_by_size, split_nozzles, split_sizes,
};
pub use nozzle_values::{
    ForNozzles, NozzleValue, filament_nozzle_text, filament_nozzle_values, filament_value_for,
    filament_value_sizes, filament_values_set_for, goes_by_nozzle, is_filament_nozzle_key,
    is_filament_nozzle_value, set_filament_value_for,
};
pub use object_towers::{OwnTower, Trouble};
pub use older_project::{
    OwnCode, Replaced, changed_from_parent, own_code, vendor_versions, vendors_own,
};
pub use open_outlines::OpenOutlines;
pub use overhang_faces::{FacesOf, HELD, LOOSE, OverhangFaces};
pub use overhangs::{Overhangs, Overlay, Places};
pub use pace::{Accelerated, Made, Pace, Spent, pace};
pub use pipeline::{FirstLayer, Gcode, Sliced, Timings, slice};
pub use planned_towers::{PlannedTower, planned_towers};
pub use plate_tower::{PlateTower, Slab, plate_tower};
pub use presets::{Library, ModelPreset, PrinterModel, Shelf};
pub use preview::Stroke;
pub use print_mode::kept_for_a_copy;
pub use rack::{
    HeightLimits, RackPlace, has_thick_places, height_limits, rack_kinds, rack_place, rack_places,
    rack_text,
};
pub use refusal::{BadLine, BadReset, Refusal, TooHigh};
pub use regions::{Scope, Settable, counts_on_a_part, scope, settable, unfollowed_note};
pub use scene::{Mark, Placing, Scene, SceneObject, ScenePlate, plate_position};
pub use sequential::InTheWay;
pub use step::{Fineness, StepError, StepFile, is_step, open_step, step_opened};
pub use step_export::{StepOf, export_step};
pub use toolpath::{Feature, Fed, Move, MoveKind, Toolpath, ToolpathLayer, read_toolpath};
pub use toolpath_obj::{write_mtl, write_obj};
pub use unfollowed::is_not_followed;
pub use warnings::{Grip, Motion, ThinKind, ThinNotice, Warning};

/// Anything that stops the work, said in words fit to show a person.
pub type Failure = Box<dyn Error + Send + Sync>;

/// The stages of a slice, in the order they run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Cutting the model into layers.
    Layers,
    Walls,
    Supports,
    /// Telling surfaces apart and filling them.
    Fill,
    /// Tool order, prime tower, skirt and brim.
    Around,
}

impl Stage {
    pub const ALL: [Stage; 5] = [
        Stage::Layers,
        Stage::Walls,
        Stage::Supports,
        Stage::Fill,
        Stage::Around,
    ];

    /// What is being done, for a progress line.
    pub fn label(self) -> &'static str {
        match self {
            Stage::Layers => "Cutting layers",
            Stage::Walls => "Walls",
            Stage::Supports => "Supports",
            Stage::Fill => "Fill",
            Stage::Around => "Tool order, skirt and brim",
        }
    }
}

/// Follows a slice as it runs, and may call it off.
pub trait Watcher: Sync {
    /// A stage is starting.
    fn stage(&self, _stage: Stage) {}
    /// Whether to stop; asked before each stage.
    fn cancelled(&self) -> bool {
        false
    }
    /// On a printer of two nozzles of different kinds (the H2D), which
    /// nozzle each filament prints from and what that was worked out by,
    /// once the layers' tool order is known.
    fn grouped(&self, _grouped: &Grouped) {}
}

/// A watcher that neither listens nor stops anything.
pub struct Unwatched;

impl Watcher for Unwatched {}

/// The error a slice ends with when its watcher called it off.
#[derive(Debug)]
pub struct Cancelled;

impl fmt::Display for Cancelled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("slicing was cancelled")
    }
}

impl Error for Cancelled {}
