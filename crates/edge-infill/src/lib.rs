//! What goes inside the walls: which parts of each layer are top, bottom,
//! bridge, solid backing or sparse, and the lines that fill them.
//!
//! Classification follows the reference's
//! `PrintObject::detect_surfaces_type` and the core of
//! `discover_horizontal_shells`. Fill lines are parallel lines, placed,
//! joined and anchored as the reference's `FillRectilinear` and
//! `Fill::connect_infill` do it.
//! Bridges over infill are run out to the sparse lines that carry them and
//! turned to cross them, as `PrintObject::bridge_over_infill` does.

mod air;
mod anchored;
pub mod band;
mod bounce;
mod bridges;
mod combine;
mod concentric;
mod connect;
mod counterbore;
mod curves;
mod cxx_sort;
mod fill;
mod graded;
mod growth;
mod hooks;
mod internal_bridges;
mod ironing;
mod lightning;
mod line;
pub mod lines;
mod locked_zag;
mod marching;
mod narrow;
mod octree;
mod rectilinear;
mod reinforce;
mod settings;
mod side_by_side;
mod smooth;
mod solid;
mod spiral_inset;
mod support_base;
mod support_dense;
mod surfaces;
mod turning;
mod turns;
mod wave;

pub use air::{AirBridges, AirPattern};
pub use combine::{Combined, Endings, combination_plan, combine_infill};
pub use concentric::{Follow, LoopOrder, Loops};
pub use counterbore::bridge_counterbores;
pub use curves::Curve;
pub use fill::{
    Closed, FillError, FillParams, Frame, GapFillTarget, SolidLines, SurfaceCentre, append_parts,
    fill, fill_from, fill_layer, fill_under_tops, fill_within,
};
pub use graded::{Graded, GradedFields, GradedLayer, GradedMode, GradedObject, Gradient};
pub use growth::{Growth, GrowthDirection};
pub use internal_bridges::{
    BridgeDirection, BridgeTurn, InternalBridgeFilter, OverInfill, WorthBridging,
    bridge_over_infill_by, second_internal_bridges, with_the_model, worth_bridging,
};
pub use ironing::{
    FlowRamp, IronedLayer, IronedSurface, Ironing, IroningPattern, IroningSettings, IroningType,
    exposed, iron, iron_ramped, ironing_areas,
};
pub use lightning::{
    Lightning, LightningHow, LightningLayer, LightningObject, branches_under, sparse_under_bridges,
};
pub use locked_zag::{Band, Locked};
pub use narrow::NarrowFill;
pub use octree::{OctreeLayer, OctreeObject, OctreeSpacing, Octrees, Triangle, flat_triangles};
pub use reinforce::{Column, Reinforcement, reinforced, split_reinforced};
pub use settings::{
    ExtraBridgeLayer, InfillSettings, Pattern, extra_solid_layer, steady_direction,
};
pub use solid::{solid_lines, solid_loops};
pub use support_base::{support_lines, swept_lines};
pub use support_dense::{
    DensePattern, iron_support, support_cells, support_pattern, support_waves,
};
pub use surfaces::{
    Anchoring, Beneath, Ensure, Faces, ObjectOf, OverSupport, Shells, Spacings, Surface,
    SurfaceKind, Walled, WallsAround, anchor, classify, classify_over, inside_walls, internal,
    make_solid, shell_depths, shell_faces,
};
pub use turns::{TurnTemplate, TurnedObject, Turns};
