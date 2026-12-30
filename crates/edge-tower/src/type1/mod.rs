//! The reference's Type 1 tower as rewritten at the pin (WipeTower.cpp,
//! Bambu Studio 2.9.1's block planner by way of Orca), for Bambu Lab
//! printers of one nozzle (A1, A1 mini, P1S, X1C) and of two nozzles of one
//! size, one to each extruder (the H2D) or with a nozzle rack (the H2C):
//! there a change onto another nozzle rams the outgoing filament on the
//! tower first (between two nozzles of one rack inside `M632` / `M633`,
//! by the `_nc` lengths), and Bambu's tower interface features act on its
//! contact layers. Where the two are of different sizes it may be laid in
//! slabs, each nozzle's as high as it lays best ([`Slabs`]).
//!
//! What the tower reads ([`Settings`]), its planner ([`plan()`]): blocks,
//! depths, where it stands; and how it is laid ([`lay()`]), as the
//! reference's tower writes its G-code.
//!
//! Where rack hotends count as extruders (the H3C and P3C), a filament put
//! away that rams nothing stays where it is, its heater left to the printer or
//! the pre-heating of the file, or cools on the way over the tower
//! ([`Cools`]), a temperature line names the filament and not the
//! extruder (`I2` for `T0`), and every visit's end is laid slower ([`Tail`]).
//!
//! Refused: a rack's hotends counted as extruders, and Edge's own tower
//! interface options.

mod gaps;
mod lay;
mod merge;
mod plan;
mod scrape;
mod settings;
mod tail;
mod writer;

pub use edge_gcode::Cools;
pub use lay::{NozzleVisit, RunIn, Visit, lay};
pub use merge::{Ladder, Merged, Slabs};
pub use plan::{
    Block, Box2, Change, ChangeIn, Layer, LayerIn, LayerType, NozzleChange, Plan, PlanError,
    PurgeEstimate, Ribs, auto_brim, estimate_brim_real_width, estimate_rib_tower_bbox_side,
    estimate_tower_blocks_depth, limit_depth, plan, rib_footprint_side,
};
pub use scrape::{ScrapeHeight, SideScrape};
pub(crate) use settings::rack_line_width;
pub use settings::{
    Filament, PrimeVolumeMode, Settings, Wall, adhesiveness_category, interface_features_supported,
    run_in_room, scrape_reach,
};
pub use tail::Tail;
