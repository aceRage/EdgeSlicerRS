//! The Type 1 tower's planner (WipeTower.cpp at the pin): which block
//! each tool change purges into, how deep each block and each layer is,
//! where every purge starts and the wall is left open for it, and where
//! the tower stands.
//!
//! Ported: `plan_toolchange` / `replan_toolchange` with the ramming of a
//! change onto another nozzle (`nozzle_change_length`, `_depth`),
//! `plan_tower_new`, `calc_block_infill_gap`, `generate_wipe_tower_blocks`,
//! the stability table (`min_depth_per_height`), `update_all_layer_depth`,
//! `set_nozzle_last_layer_id`, `layer_y_shifts`, `get_all_wall_skip_points`,
//! `set_rib_offset`, `get_auto_brim_by_height`, and the footprint estimates
//! (`estimate_tower_blocks_depth` and its company). On two nozzles of
//! different sizes each filament plans its purge and ramming at its own
//! nozzle's width (`tool_line_width`, Edge's per-nozzle P2) over a
//! structure of the finest. The tower keeps one layer per print layer
//! unless it is laid in slabs ([`super::merge`], [`Settings::slabs`]):
//! then a block belongs to one nozzle size as well as one material, and may
//! have several lanes.
//!
//! Refused rather than planned some other way: a printer whose rack
//! hotends count as extruders (the H3C, for its idle cooling), more than
//! two nozzles, and Edge's own tower interfaces (`mark_interfaces`, which
//! Bambu's interface switch leaves idle).

use std::collections::BTreeMap;
use std::f32::consts::PI;

use edge_clip::{ClipError, Join};
use edge_geom::{ExPolygon, scaled, unscaled};

use super::merge::{Merged, Tower};
use super::settings::{Settings, WIDTH_TO_NOZZLE, Wall};

/// libslic3r's `EPSILON` and the tower's own `WT_EPSILON`.
const EPSILON: f32 = 1e-4;
const WT_EPSILON: f32 = 1e-3;

/// What can stop the planner.
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    /// Something the reference plans that is not done here yet.
    #[error("Bambu's prime tower: {0}")]
    Unsupported(String),
    /// A tower no row fits across: the reference plans no change into it
    /// and so lays no tower, while the printer still changes filament.
    #[error(
        "Bambu's prime tower: {width} mm wide leaves no room inside its wall for a purge line \
         {line} mm wide"
    )]
    TooNarrow { width: f32, line: f32 },
    #[error(transparent)]
    Clip(#[from] ClipError),
}

/// What the plate's nozzle grouping says of a change between filaments on
/// two nozzles (WipeTower.hpp `NozzleChangePlan`): the outgoing filament
/// rams on the tower before the swap (Bambu Studio's `is_need_ramming`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NozzleChange {
    /// The two are on different extruders: `filament_change_length`
    /// rams, else (another hotend of one extruder) `_nc`.
    pub extruder_change: bool,
    /// The two nozzles, and the outgoing filament's extruder, by number.
    pub old_nozzle: i32,
    pub new_nozzle: i32,
    pub old_extruder: usize,
}

impl NozzleChange {
    /// The line round what the filament put away lays or does before the
    /// change of nozzle, which the pre-heating of the file reads.
    pub(crate) fn marker(&self, start: bool, old: usize, new: usize) -> String {
        format!(
            "; NOZZLE_CHANGE_{} OF{old} NF{new} ON{} NN{}\n",
            if start { "START" } else { "END" },
            self.old_nozzle,
            self.new_nozzle
        )
    }
}

/// One tool change asked of the tower.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChangeIn {
    pub old: usize,
    pub new: usize,
    /// What the change G-code flushes, in mm³ (Print.cpp `volume_to_purge`):
    /// carried for the G-code, not laid on the tower.
    pub purge_volume: f32,
    /// What of the change's flush the tower takes instead, in mm³, over
    /// what it primes (`plan_toolchange_flush`): 0 for none of it.
    pub tower_flush: f32,
    /// Onto another nozzle: the ramming before it.
    pub nozzle_change: Option<NozzleChange>,
}

/// One layer the tower stands on, with its changes in the order made.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerIn {
    /// Its top and how thick it is (`wipe_tower_print_z`,
    /// `wipe_tower_layer_height`).
    pub z: f32,
    pub height: f32,
    pub changes: Vec<ChangeIn>,
    /// The filament in hand as the tower is come to, where it was changed
    /// since its last change away from the tower
    /// (`set_last_layer_start_tool`).
    pub in_hand: Option<usize>,
}

/// A tool change as planned (`WipeTowerInfo::ToolChange`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Change {
    pub old: usize,
    pub new: usize,
    /// What the new filament lays on the tower, in mm³, and as a length of
    /// row (`wipe_volume`, `wipe_length`).
    pub wipe_volume: f32,
    pub wipe_length: f32,
    pub purge_volume: f32,
    /// Of `wipe_volume` as asked for, what is flushed and what primes
    /// (`tower_flush_volume`, `tower_prime_volume`).
    pub tower_flush: f32,
    pub tower_prime: f32,
    /// The depth its purge takes in its block, and the ramming in its
    /// own (`required_depth`, which holds both).
    pub required_depth: f32,
    /// Onto another nozzle: the ramming of the outgoing filament, as a
    /// length of ramming line and the depth it takes in its block
    /// (`nozzle_change_length`, `nozzle_change_depth`).
    pub nozzle_change: Option<NozzleChange>,
    pub nozzle_change_length: f32,
    pub nozzle_change_depth: f32,
    /// Where its purge starts on the outer wall, in the tower's frame
    /// (`start_point`; set with the wall gap).
    pub start_point: (f32, f32),
    /// The corner of its block its purge starts at (`entry_phase`): 0 and 1
    /// left bottom and right top, 2 and 3 right bottom and left top; the
    /// layer's number, or its block's visits in turn (`plan_entry_phases`).
    pub phase: usize,
    /// It is an interface, which Edge's own options act on, and its purge
    /// runs in from outside the tower (`is_interface`, `run_in`).
    pub is_interface: bool,
    pub run_in: bool,
}

/// A layer as planned (`WipeTowerInfo`).
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub z: f32,
    pub height: f32,
    /// What it and every layer above need of the tower's depth.
    pub depth: f32,
    /// How far apart its rows are, as a share of the block gap.
    pub extra_spacing: f32,
    pub changes: Vec<Change>,
    /// The filament in hand as the tower is come to, where it was changed
    /// since its last change away from the tower (`local_z_start_tool`).
    pub in_hand: Option<usize>,
    /// It is laid with a layer above it, as one (`combined_away`).
    pub combined_away: bool,
}

impl Layer {
    /// The filament in hand as the tower is come to on the layer, where the
    /// layer says (`layer_start_tool`).
    pub(super) fn begins_with(&self) -> Option<usize> {
        (self.changes.first().map(|change| change.old)).or(self.in_hand)
    }

    /// The one in hand as the tower is left (`layer_end_tool`).
    pub(super) fn ends_with(&self) -> Option<usize> {
        (self.changes.last().map(|change| change.new)).or(self.in_hand)
    }
}

/// How a block is laid on a layer (`WipeTowerLayerType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerType {
    Normal,
    /// The first layer where the category starts or stops being purged:
    /// solid and slow.
    Contact,
    /// A layer below such a change: solid.
    Solid,
    /// The layer above a contact layer: solid and slow.
    ContactUp,
}

impl LayerType {
    /// Which of two a slab over both is laid as: the higher.
    pub(super) fn rank(self) -> u8 {
        match self {
            Self::Contact => 3,
            Self::ContactUp => 2,
            Self::Solid => 1,
            Self::Normal => 0,
        }
    }
}

/// The purges of one adhesiveness category, in a band of the tower
/// (`WipeTowerBlock`).
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: usize,
    /// Its category; with a tower in slabs the nozzle's size and the lane
    /// besides ([`Merged::key`]).
    pub key: i32,
    pub layer_depths: Vec<f32>,
    pub layer_types: Vec<LayerType>,
    pub layer_heights: Vec<f32>,
    /// The layers it is left empty on, for a slab above, and who fills it
    /// where that is planned (`layer_reserved`, `layer_fill_filament`).
    pub reserved: Vec<bool>,
    pub fillers: Vec<Option<usize>>,
    pub depth: f32,
    pub start_depth: f32,
}

/// The ribs once planned (`m_rib_width`, `m_rib_length`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ribs {
    pub width: f32,
    pub length: f32,
    pub extra: f32,
    pub fillet: bool,
}

/// A box in the tower's frame (`box_coordinates`): left, bottom, right,
/// top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub left: f32,
    pub bottom: f32,
    pub right: f32,
    pub top: f32,
}

impl Box2 {
    pub(crate) fn new(left: f32, bottom: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            bottom,
            right: left + width,
            top: bottom + height,
        }
    }

    fn expand(&self, by: f32) -> Self {
        Self {
            left: self.left - by,
            bottom: self.bottom - by,
            right: self.right + by,
            top: self.top + by,
        }
    }
}

/// The tower as planned.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub layers: Vec<Layer>,
    pub blocks: Vec<Block>,
    /// The tower's width (squared with ribs) and depth
    /// (`m_wipe_tower_width`, `m_wipe_tower_depth`), its height
    /// (`m_wipe_tower_height`, the last layer's top), and its line width.
    pub width: f32,
    pub depth: f32,
    pub height: f32,
    pub line_width: f32,
    /// What the stability minimum stretches the rows by (`m_extra_spacing`
    /// after planning).
    pub extra_spacing: f32,
    /// The block row gap of each category (`m_block_infill_gap_width`
    /// first: purge rows; second: ramming rows).
    pub gaps: BTreeMap<i32, (f32, f32)>,
    /// The brim width set or worked out from the height ("auto").
    pub brim_width: f32,
    pub ribs: Option<Ribs>,
    /// The tower's first layer (`m_first_layer_idx`), and the filament in
    /// hand before its first change (`m_current_tool`).
    pub first_layer: usize,
    pub start_tool: usize,
    /// How far up each layer's frame is laid (`layer_y_shifts`).
    pub y_shifts: Vec<f32>,
    /// Where each layer's wall is left open (`m_wall_skip_points`).
    pub skip_points: Vec<Vec<(f32, f32)>>,
    /// Where an interface's run-in crosses each layer's wall and the brim
    /// round it (`m_interface_gaps`).
    pub run_in_gaps: Vec<Vec<(f32, f32)>>,
    /// The room the run-ins need round the tower, in the place of a brim
    /// that is narrower (`m_run_in_reserve`).
    pub run_in_room: f32,
    /// With ribs: how far the tower's frame is moved so that the box round
    /// its first layer's wall starts at the place set, and that box's size
    /// (`m_rib_offset`, `m_rib_footprint`).
    pub rib_offset: (f32, f32),
    pub rib_footprint: (f32, f32),
    /// Whether the layers with no tool change are left out.
    pub skip_sparse: bool,
    /// Every layer's wall is as deep as the tower
    /// (`keeps_outer_walls_unshrunk`).
    pub unshrunk: bool,
    /// The place set (`m_wipe_tower_pos`).
    pub origin: (f32, f32),
    /// The widest ramming line of the filaments
    /// (`m_nozzle_change_perimeter_width`).
    pub nozzle_change_width: f32,
    /// On a printer of more than one nozzle, each extruder's last tower
    /// layer with a change to or from one of its filaments
    /// (`m_last_layer_id`, `set_nozzle_last_layer_id`).
    pub last_layers: Vec<Option<usize>>,
    /// Each extruder's printable height, 0 for no limit
    /// (`extruder_printable_height`).
    pub printable_height: Vec<f64>,
    /// Each filament's extruder.
    pub extruders: Vec<usize>,
    /// What is laid in slabs.
    pub merged: Merged,
    /// How wide each layer's wall and brim are laid: the structure's width,
    /// in slabs that of the nozzle that lays them (`m_brim_line_width`).
    pub wall_widths: Vec<f32>,
}

/// The least depth a tower `height` mm tall should have to stand
/// (WipeTower.cpp `get_limit_depth_by_height` with `min_depth_per_height`,
/// Bambu Studio 2.9.1's table): 5 mm up to 5 mm tall, then linearly to 20
/// at 100, 40 at 250 and 60 at 350, and 60 above.
pub fn limit_depth(height: f32) -> f32 {
    const TABLE: [(f32, f32); 4] = [(5.0, 5.0), (100.0, 20.0), (250.0, 40.0), (350.0, 60.0)];
    for (index, &(at, depth)) in TABLE.iter().enumerate() {
        if at >= height {
            return depth;
        }
        let Some(&(next_at, next_depth)) = TABLE.get(index + 1) else {
            return depth;
        };
        if next_at > height {
            return depth + (height - at) / (next_at - at) * (next_depth - depth);
        }
    }
    TABLE[TABLE.len() - 1].1
}

/// The brim "auto" gives a tower so tall (`get_auto_brim_by_height`).
pub fn auto_brim(height: f32) -> f32 {
    if height < 100.0 {
        height / 100.0 * 8.0
    } else {
        8.0
    }
}

fn align_round(value: f32, base: f32) -> f32 {
    (value / base).round() * base
}

fn align_ceil(value: f32, base: f32) -> f32 {
    (value / base).ceil() * base
}

fn align_floor(value: f32, base: f32) -> f32 {
    (value / base).floor() * base
}

/// How long a line `width` wide on a layer `height` thick lays `volume`
/// mm³ (`volume_to_length`), and the other way (`length_to_volume`).
fn volume_to_length(volume: f32, width: f32, height: f32) -> f32 {
    (volume / (height * (width - height * (1.0 - PI / 4.0)))).max(0.0)
}

fn length_to_volume(length: f32, width: f32, height: f32) -> f32 {
    (length * (height * (width - height * (1.0 - PI / 4.0)))).max(0.0)
}

/// The width of the lines a nozzle-change ram lays
/// (`nozzle_change_perimeter_width`).
pub(crate) fn nozzle_change_width(nozzle: f32) -> f32 {
    const TABLE: [(f32, f32); 4] = [(0.2, 0.5), (0.4, 1.0), (0.6, 1.2), (0.8, 1.4)];
    TABLE
        .iter()
        .find(|(diameter, _)| *diameter == nozzle)
        .map_or(2.0 * nozzle * WIDTH_TO_NOZZLE, |(_, width)| *width)
}

/// One filament's share of a tower layer, as the footprint estimate takes
/// it (WipeTower.hpp `PurgeEstimate`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PurgeEstimate {
    pub prime_volume: f32,
    pub category: i32,
    /// mm of filament rammed when it leaves its nozzle; 0 for none.
    pub filament_change_length: f32,
    pub filament_diameter: f32,
    /// On a plate of nozzles of more than one size: its nozzle, its line
    /// width and its slab; 0 for the tower's.
    pub nozzle_diameter: f32,
    pub line_width: f32,
    pub slab_height: f32,
}

impl Default for PurgeEstimate {
    fn default() -> Self {
        Self {
            prime_volume: 0.0,
            category: 0,
            filament_change_length: 0.0,
            filament_diameter: 1.75,
            nozzle_diameter: 0.0,
            line_width: 0.0,
            slab_height: 0.0,
        }
    }
}

/// The depth of the Type 1 purge stack at `width` before the tower is
/// sliced (`estimate_tower_blocks_depth`): whole lines at the block gap,
/// one block per category as deep as its worst layer, behind one line
/// width. With `max_height` at or above 0, a rectangle tower that tall,
/// whose blocks with ramming may lay their purge rows at the ramming
/// pitch.
#[allow(clippy::too_many_arguments)]
pub fn estimate_tower_blocks_depth(
    purges: &[PurgeEstimate],
    width: f32,
    layer_height: f32,
    nozzle_diameter: f32,
    extra_spacing: f32,
    tower_line_width: f32,
    max_height: f32,
) -> f32 {
    if purges.is_empty() || layer_height < EPSILON || nozzle_diameter < EPSILON {
        return 0.0;
    }
    let pw = if tower_line_width > 0.0 {
        tower_line_width
    } else {
        nozzle_diameter * WIDTH_TO_NOZZLE
    };
    let ncpw = nozzle_change_width(nozzle_diameter);
    let line_width = width - 2.0 * pw;
    if line_width <= EPSILON {
        return 0.0;
    }
    let line_area = |w: f32| layer_height * (w - layer_height * (1.0 - PI / 4.0));
    let extra_width = (extra_spacing - 1.0) * pw;
    let gap = pw + extra_width;
    let nc_gap = ncpw + extra_width;
    let key_of = |p: &PurgeEstimate| {
        if p.nozzle_diameter > 0.0 {
            (p.category << 10) | (((p.nozzle_diameter / 0.05 + 0.5) as i32) << 4)
        } else {
            p.category
        }
    };
    let pw_of = |p: &PurgeEstimate| if p.line_width > 0.0 { p.line_width } else { pw };
    let ncpw_of = |p: &PurgeEstimate| {
        if p.nozzle_diameter > 0.0 {
            nozzle_change_width(p.nozzle_diameter)
        } else {
            ncpw
        }
    };
    let area_of = |p: &PurgeEstimate, w: f32| {
        let h = if p.slab_height > 0.0 {
            p.slab_height
        } else {
            layer_height
        };
        h * (w - h * (1.0 - PI / 4.0))
    };
    let per_purge = purges.iter().any(|p| p.nozzle_diameter > 0.0);
    #[derive(Default)]
    struct Stack {
        depth: f32,
        min_purge: f32,
        filaments: usize,
        ramming: bool,
    }
    // A layer purges into at most (filaments - 1) targets, so a category
    // holding every filament never sees its smallest purge in its worst
    // layer.
    let stack = |purge_gap: &dyn Fn(i32) -> f32,
                 ramming_gap: &dyn Fn(i32) -> f32,
                 blocks: &mut BTreeMap<i32, Stack>| {
        for purge in purges {
            let key = key_of(purge);
            let block = blocks.entry(key).or_default();
            let purge_depth = if per_purge {
                (purge.prime_volume / area_of(purge, pw_of(purge)) / line_width).ceil()
                    * (purge_gap(key) + pw_of(purge) - pw)
            } else {
                (purge.prime_volume / line_area(pw) / line_width).ceil() * purge_gap(purge.category)
            };
            block.min_purge = if block.filaments == 0 {
                purge_depth
            } else {
                block.min_purge.min(purge_depth)
            };
            block.depth += purge_depth;
            block.filaments += 1;
            if purge.filament_change_length > EPSILON {
                let filament_area = PI * purge.filament_diameter * purge.filament_diameter / 4.0;
                if per_purge {
                    let own = ncpw_of(purge);
                    let length = purge.filament_change_length * filament_area / area_of(purge, own);
                    block.depth += (length / (width - own - pw_of(purge))).ceil()
                        * (ramming_gap(key) + own - ncpw);
                } else {
                    let length = purge.filament_change_length * filament_area / line_area(ncpw);
                    block.depth +=
                        (length / (width - ncpw - pw)).ceil() * ramming_gap(purge.category);
                }
                block.ramming = true;
            }
        }
        blocks
            .values()
            .map(|block| {
                if block.filaments == purges.len() {
                    block.depth - block.min_purge
                } else {
                    block.depth
                }
            })
            .sum::<f32>()
    };
    let mut raw_blocks = BTreeMap::new();
    let raw_depth = stack(&|_| pw, &|_| ncpw, &mut raw_blocks);
    let mut aligned = Vec::new();
    if max_height >= 0.0 {
        let height_to_depth = limit_depth(max_height);
        let height_to_spacing = if raw_depth > height_to_depth || raw_depth < EPSILON {
            1.0
        } else {
            height_to_depth / raw_depth
        };
        for (category, block) in &raw_blocks {
            if block.ramming && nc_gap * height_to_spacing >= 2.0 * ncpw {
                aligned.push(*category);
            }
        }
    }
    let mut blocks = BTreeMap::new();
    pw + stack(
        &|category| {
            if aligned.contains(&category) {
                nc_gap
            } else {
                gap
            }
        },
        &|_| nc_gap,
        &mut blocks,
    )
}

/// The side of the square round a ribbed tower's first layer, brim left
/// out (`rib_footprint_side`, Type 1's table).
pub fn rib_footprint_side(
    width: f32,
    depth: f32,
    rib_width: f32,
    extra_rib_length: f32,
    max_height: f32,
) -> f32 {
    if width < EPSILON || depth < EPSILON {
        return 0.0;
    }
    let diagonal = (width * width + depth * depth).sqrt();
    let mut rib_length = diagonal;
    let min_depth = limit_depth(max_height);
    if depth + EPSILON < min_depth {
        rib_length = rib_length.max(min_depth * 2f32.sqrt());
    }
    rib_length = diagonal.max(rib_length + extra_rib_length);
    let rib_w = rib_width.min(width.min(depth) / 2.0);
    let per_side = ((rib_length - diagonal) / 2.0 + rib_w / 2.0) / 2f32.sqrt();
    width.max(depth) + 2.0 * per_side
}

/// A ribbed tower squared from the depth at the width set, then re-planned
/// at the square's width (`estimate_rib_tower_bbox_side`).
#[allow(clippy::too_many_arguments)]
pub fn estimate_rib_tower_bbox_side(
    purges: &[PurgeEstimate],
    width: f32,
    layer_height: f32,
    nozzle_diameter: f32,
    extra_spacing: f32,
    rib_width: f32,
    extra_rib_length: f32,
    max_height: f32,
    line_width: f32,
) -> f32 {
    if purges.is_empty() || width < EPSILON || layer_height < EPSILON || nozzle_diameter < EPSILON {
        return 0.0;
    }
    let pw = if line_width > 0.0 {
        line_width
    } else {
        nozzle_diameter * WIDTH_TO_NOZZLE
    };
    let depth_at = |width: f32| {
        estimate_tower_blocks_depth(
            purges,
            width,
            layer_height,
            nozzle_diameter,
            extra_spacing,
            line_width,
            -1.0,
        )
    };
    let square = align_ceil((depth_at(width) * width).sqrt(), pw);
    rib_footprint_side(
        square,
        depth_at(square),
        rib_width,
        extra_rib_length,
        max_height,
    )
}

/// The brim the tower lays, as wide as it comes out in whole loops with
/// half a spacing of line added (`estimate_brim_real_width`, Type 1).
pub fn estimate_brim_real_width(
    brim_width: f32,
    nozzle_diameter: f32,
    first_layer_height: f32,
    line_width: f32,
) -> f32 {
    if brim_width <= 0.0 {
        return brim_width;
    }
    let spacing = (if line_width > 0.0 {
        line_width
    } else {
        nozzle_diameter * WIDTH_TO_NOZZLE
    }) - first_layer_height * (1.0 - PI / 4.0);
    if spacing <= EPSILON {
        return brim_width;
    }
    let loops = ((brim_width + spacing / 2.0) / spacing) as i32;
    loops as f32 * spacing + spacing / 2.0
}

/// The planner's working state: WipeTower's members it uses.
struct Planner<'a> {
    settings: &'a Settings,
    plan: Vec<Layer>,
    line: f32,
    width: f32,
    depth: f32,
    height: f32,
    extra_spacing: f32,
    gaps: BTreeMap<i32, (f32, f32)>,
    blocks: Vec<Block>,
    first_layer: Option<usize>,
    current_tool: usize,
    rib_length: f32,
    merged: Merged,
}

impl Planner<'_> {
    fn category(&self, filament: usize) -> i32 {
        self.settings.category(filament)
    }

    /// The width `filament` lays its purge at (`tool_line_width`).
    fn tool_width(&self, filament: usize) -> f32 {
        self.settings.tool_line_width(filament)
    }

    /// The row gap of a filament's block (`get_block_gap_width`, purge
    /// rows): a block not planned yet lays its rows a line apart; a
    /// filament of another nozzle size moves the block's gap by its own
    /// width's difference from the structure's (Edge's per-nozzle P2).
    fn gap_width(&self, filament: usize) -> f32 {
        let own = self.tool_width(filament);
        self.gaps
            .get(&self.settings.group_key(filament))
            .map_or(own, |gap| gap.0 + (own - self.line))
    }

    /// The width of the ramming lines of `filament`'s nozzle
    /// (`nozzle_change_width`).
    fn nc_width(&self, filament: usize) -> f32 {
        nozzle_change_width(self.settings.nozzle_of(filament))
    }

    /// The widest ramming line (`m_nozzle_change_perimeter_width`).
    fn ncpw(&self) -> f32 {
        (0..self.settings.filaments.len().max(1))
            .map(|filament| self.nc_width(filament))
            .fold(0.0, f32::max)
    }

    /// The row gap of a filament's ramming in its block
    /// (`get_block_gap_width` for a nozzle change).
    fn ramming_gap(&self, filament: usize) -> f32 {
        let own = self.nc_width(filament);
        self.gaps
            .get(&self.settings.group_key(filament))
            .map_or(own, |gap| gap.1 + (own - self.ncpw()))
    }

    /// `nozzle_change_length`: how long a ramming line lays the outgoing
    /// filament's `filament_change_length`.
    fn nozzle_change_length(&self, old: usize, extruder_change: bool, height: f32) -> f32 {
        let Some(own) = self.settings.filaments.get(old) else {
            return 0.0;
        };
        if height <= 0.0 {
            return 0.0;
        }
        let length = if extruder_change {
            own.change_length.0
        } else {
            own.change_length.1
        };
        let width = self.nc_width(old);
        let e_flow = f64::from(height * (width - height * (1.0 - PI / 4.0)) / own.area);
        if e_flow > 0.0 {
            (f64::from(length) / e_flow) as f32
        } else {
            0.0
        }
    }

    /// `replan_toolchange`: whole rows of the new filament's prime at its
    /// block's gap, and onto another nozzle whole ramming lines of the
    /// outgoing filament at its block's ramming gap.
    fn replan(&self, change: &mut Change, index: usize, height: f32) {
        let across = self.width - 2.0 * self.line;
        if across <= EPSILON {
            return;
        }
        // The purge and the ramming are each as high as their own slab.
        let slab = |filament| self.merged.height(self.settings, filament, index, height);
        change.wipe_length = volume_to_length(
            change.wipe_volume,
            self.tool_width(change.new),
            slab(change.new),
        );
        let mut depth = (change.wipe_length / across).ceil() * self.gap_width(change.new);
        change.nozzle_change_length = 0.0;
        change.nozzle_change_depth = 0.0;
        if let Some(nozzle) = change.nozzle_change {
            change.nozzle_change_length =
                self.nozzle_change_length(change.old, nozzle.extruder_change, slab(change.old));
            // The ramming box spans the tower between the outgoing
            // filament's purge lines on both sides.
            let box_width = self.width - (self.nc_width(change.old) + self.tool_width(change.old));
            if change.nozzle_change_length > 0.0 && box_width > EPSILON {
                change.nozzle_change_depth =
                    (change.nozzle_change_length / box_width).ceil() * self.ramming_gap(change.old);
            }
            depth += change.nozzle_change_depth;
        }
        change.required_depth = depth;
    }

    /// Folds each run of layers with no tool change into its last, whose
    /// height becomes the run's, as thick as the nozzle of the filament in
    /// hand lays a layer (`combine_sparse_wipe_tower_layers`,
    /// `combine_sparse_wipe_tower_plan`). A layer with a change purges at
    /// its own height, and the tower's first has the brim: neither is
    /// folded, nor takes a run.
    fn combine_sparse(&mut self) {
        let Some(first) = self.first_layer else {
            return;
        };
        let mut in_hand = self.current_tool;
        let mut pending = 0.0f32;
        for index in 0..self.plan.len() {
            in_hand = self.plan[index].ends_with().unwrap_or(in_hand);
            if !self.plan[index].changes.is_empty() || index <= first {
                pending = 0.0;
                continue;
            }
            let merged = pending + self.plan[index].height;
            let most = self.settings.max_layer_height(in_hand);
            let taken = self.plan.get(index + 1).is_some_and(|next| {
                next.changes.is_empty() && merged + next.height <= most + EPSILON
            });
            if taken {
                self.plan[index].combined_away = true;
                pending = merged;
            } else {
                self.plan[index].height = merged;
                pending = 0.0;
            }
        }
    }

    fn replan_all(&mut self) {
        let mut plan = std::mem::take(&mut self.plan);
        for (index, layer) in plan.iter_mut().enumerate() {
            for change in &mut layer.changes {
                self.replan(change, index, layer.height);
            }
        }
        self.plan = plan;
    }

    /// `calc_block_infill_gap`: each block's purge row gap
    /// (`prime_tower_infill_gap`), and that of its ramming lines. A block
    /// that rams lays its purge rows at the ramming gap too once that gap,
    /// stretched to the stability minimum, gets wide, so both stay on one
    /// grid; a reverse travel after the ramming needs room
    /// (`m_tpu_fixed_spacing`). Then every change is re-planned at its
    /// block's gaps.
    fn calc_block_infill_gap(&mut self) {
        #[derive(Clone, Copy, Default)]
        struct Info {
            ramming: bool,
            reverse_travel: bool,
            depth: f32,
        }
        /// `m_tpu_fixed_spacing`.
        const TPU_FIXED_SPACING: f32 = 2.0;
        let reverse_travel = |tool: usize, extruder_change: bool| {
            self.settings.filaments.get(tool).is_some_and(|own| {
                if extruder_change {
                    own.ramming_travel_time.0 > EPSILON && own.change_length.0 > EPSILON
                } else {
                    own.ramming_travel_time.1 > EPSILON && own.change_length.1 > EPSILON
                }
            })
        };
        // The categories the layers purge and ram into, top down, each as
        // deep as on its deepest layer from there up.
        let mut info: BTreeMap<i32, Info> = BTreeMap::new();
        let mut high: BTreeMap<i32, Info> = BTreeMap::new();
        for index in (0..self.plan.len()).rev() {
            for change in &self.plan[index].changes {
                if let Some(nozzle) = change.nozzle_change {
                    let old = info.entry(self.settings.group_key(change.old)).or_default();
                    old.ramming = true;
                    if reverse_travel(change.old, nozzle.extruder_change) {
                        old.reverse_travel = true;
                    }
                    old.depth += change.nozzle_change_depth;
                }
                info.entry(self.settings.group_key(change.new))
                    .or_default()
                    .depth += change.required_depth - change.nozzle_change_depth;
            }
            for (category, block) in &mut info {
                if let Some(above) = high.get(category)
                    && above.depth > block.depth
                {
                    block.depth = above.depth;
                }
            }
            high = info.clone();
            for block in info.values_mut() {
                block.depth = 0.0;
            }
            if index == 0 {
                info = high.clone();
            }
        }
        let max_depth: f32 = info.values().map(|block| block.depth).sum();
        let height_to_depth = limit_depth(self.height);
        let height_to_spacing = if max_depth > height_to_depth || max_depth < EPSILON {
            1.0
        } else {
            height_to_depth / max_depth
        };
        let ribs = matches!(self.settings.wall, Wall::Ribs { .. });
        let ncpw = self.ncpw();
        let extra_width = (self.extra_spacing - 1.0) * self.line;
        // A ramming gap past this aligns the block's purge rows to it.
        let tolerance = 2.0 * ncpw;
        let line = self.line;
        self.gaps = info
            .iter()
            .map(|(category, block)| {
                let gap = if !block.ramming {
                    let gap = extra_width + line;
                    (gap, gap)
                } else {
                    let ramming = if block.reverse_travel {
                        ncpw + ((TPU_FIXED_SPACING - 1.0) * line).max(extra_width)
                    } else {
                        ncpw + extra_width
                    };
                    let mut line_gap = ramming;
                    if !ribs {
                        line_gap *= height_to_spacing;
                    }
                    if line_gap < tolerance {
                        (line + extra_width, ramming)
                    } else {
                        (ramming, ramming)
                    }
                };
                (*category, gap)
            })
            .collect();
        self.replan_all();
        self.extra_spacing = 1.0;
    }

    /// `generate_wipe_tower_blocks`: one block per category, as deep on a
    /// layer as on any above it; with `types`, how each block is laid on
    /// each layer.
    fn generate_blocks(&mut self, types: bool) {
        let count = self.plan.len();
        // 1. Each layer's depth per category, in the order they come.
        let key = |filament, layer| self.merged.key(self.settings, filament, layer);
        let layer_depths: Vec<Vec<(i32, f32)>> = self
            .plan
            .iter()
            .enumerate()
            .map(|(index, layer)| {
                let mut depths: Vec<(i32, f32)> = Vec::new();
                let mut add = |category: i32, depth: f32| match depths
                    .iter_mut()
                    .find(|(at, _)| *at == category)
                {
                    Some((_, sum)) => *sum += depth,
                    None => depths.push((category, depth)),
                };
                for change in &layer.changes {
                    // The ramming goes to the outgoing filament's block.
                    if change.nozzle_change.is_none() {
                        add(key(change.new, index), change.required_depth);
                    } else {
                        add(key(change.old, index), change.nozzle_change_depth);
                        add(
                            key(change.new, index),
                            change.required_depth - change.nozzle_change_depth,
                        );
                    }
                }
                // The lanes of one block side by side.
                if self.settings.slabs.is_some() {
                    depths.sort_by_key(|(at, _)| *at);
                }
                depths
            })
            .collect();
        let depth_of = |layer: usize, category: i32| {
            layer_depths[layer]
                .iter()
                .find(|(at, _)| *at == category)
                .map_or(0.0, |(_, depth)| *depth)
        };
        // 2. The blocks, in the order their categories first come.
        self.blocks.clear();
        for (layer, depths) in layer_depths.iter().enumerate() {
            for &(key, depth) in depths {
                let at = match self.blocks.iter().position(|b| b.key == key) {
                    Some(at) => at,
                    None => {
                        self.blocks.push(Block {
                            id: self.blocks.len(),
                            key,
                            layer_depths: vec![0.0; count],
                            layer_types: vec![LayerType::Normal; count],
                            layer_heights: vec![0.0; count],
                            reserved: vec![false; count],
                            fillers: vec![None; count],
                            depth: 0.0,
                            start_depth: 0.0,
                        });
                        self.blocks.len() - 1
                    }
                };
                let block = &mut self.blocks[at];
                block.depth = block.depth.max(depth);
                block.layer_depths[layer] = depth;
            }
        }
        // 3. A block is as deep on a layer as on any layer above it.
        for layer in (0..count).rev() {
            self.plan[layer].depth = 0.0;
            for block in &mut self.blocks {
                if layer + 1 < count {
                    block.layer_depths[layer] =
                        block.layer_depths[layer].max(block.layer_depths[layer + 1]);
                }
                self.plan[layer].depth += block.layer_depths[layer];
            }
        }
        // `prime_tower_enable_framework`: every layer keeps the first's.
        if self.settings.framework {
            for layer in 1..count {
                self.plan[layer].depth = 0.0;
                for block in &mut self.blocks {
                    block.layer_depths[layer] = block.layer_depths[0];
                    self.plan[layer].depth += block.layer_depths[layer];
                }
            }
        }
        if types {
            // 4. The categories each layer purges: a layer without changes
            // is laid by the filament in hand.
            let mut loaded = self.current_tool;
            let used: Vec<Vec<i32>> = self
                .plan
                .iter()
                .map(|layer| {
                    let mut used = Vec::new();
                    loaded = layer.begins_with().unwrap_or(loaded);
                    if layer.changes.is_empty() {
                        used.push(self.category(loaded));
                    }
                    for change in &layer.changes {
                        used.push(self.category(change.old));
                        used.push(self.category(change.new));
                    }
                    loaded = layer.ends_with().unwrap_or(loaded);
                    used
                })
                .collect();
            // Of nozzles of two sizes the blocks each layer purges into, by
            // which what is under a purge is solid where every nozzle lays
            // every layer (`layers_used_keys`): a block of the material that
            // begins further up has nothing under it but the grid otherwise.
            let mut loaded = self.current_tool;
            let used_blocks: Vec<Vec<i32>> = (self.plan.iter())
                .map(|layer| {
                    loaded = layer.begins_with().unwrap_or(loaded);
                    let mut used = Vec::new();
                    if layer.changes.is_empty() {
                        used.push(self.settings.group_key(loaded));
                    }
                    for change in &layer.changes {
                        used.push(self.settings.group_key(change.old));
                        used.push(self.settings.group_key(change.new));
                    }
                    loaded = layer.ends_with().unwrap_or(loaded);
                    used
                })
                .collect();
            // In slabs a material stays on the tower as long as its blocks
            // do: a layer it lays nothing on is no change of material.
            let merging = self.settings.merging().is_some();
            let mut used: Vec<Vec<i32>> = used;
            if merging {
                for layer in 1..count {
                    let mut kept = used[layer - 1].clone();
                    if !self.plan[layer].changes.is_empty() {
                        kept.retain(|category| {
                            (self.blocks.iter()).any(|block| {
                                self.settings.key_category(block.key) == *category
                                    && block.layer_depths[layer] > 2.0 * self.line
                            })
                        });
                    }
                    used[layer].extend(kept);
                }
            }
            const SOLID_BELOW: usize = 4;
            for block in &mut self.blocks {
                let category = self.settings.key_category(block.key);
                let has = |layer: usize| used[layer].contains(&category);
                let visited = |layer: usize| match merging {
                    true => has(layer),
                    false => used_blocks[layer].contains(&block.key),
                };
                for layer in 0..count {
                    // Solid: not filled by purges here, and the category
                    // changes within the next layers.
                    if depth_of(layer, block.key) < block.layer_depths[layer] - self.line {
                        let here = visited(layer);
                        for ahead in (1..=SOLID_BELOW).rev() {
                            if layer + ahead < count && here != visited(layer + ahead) {
                                block.layer_types[layer] = LayerType::Solid;
                                break;
                            }
                        }
                    }
                    if layer > 0 {
                        if has(layer) != has(layer - 1) {
                            block.layer_types[layer] = LayerType::Contact;
                        }
                        if block.layer_types[layer - 1] == LayerType::Contact
                            && block.layer_types[layer] != LayerType::Contact
                        {
                            block.layer_types[layer] = LayerType::ContactUp;
                        }
                    }
                }
            }
        }
        // Each block lays what the whole tower does, or a slab of its own; a
        // layer left out and the trench under a slab leave it empty.
        for block in &mut self.blocks {
            for (layer, own) in self.plan.iter().enumerate() {
                let purge = self
                    .merged
                    .purges
                    .get(layer)
                    .and_then(|own| own.get(&block.key));
                block.layer_heights[layer] =
                    (purge.copied()).unwrap_or_else(|| self.merged.layer_height(layer, own.height));
                block.reserved[layer] = self.merged.is_skipped(layer)
                    || (self.merged.reserved.get(layer))
                        .is_some_and(|own| own.contains(&block.key));
            }
        }
    }

    /// `update_all_layer_depth`: the blocks stretched to the stability
    /// minimum and stacked from one line width in.
    fn update_all_layer_depth(&mut self, idle_depth: f32) {
        self.depth = 0.0;
        let start_offset = self.line;
        let mut start = start_offset;
        for block in &mut self.blocks {
            block.depth *= self.extra_spacing;
            block.start_depth = start;
            start += block.depth;
            self.depth += block.depth;
            for depth in &mut block.layer_depths {
                *depth *= self.extra_spacing;
            }
        }
        for layer in &mut self.plan {
            layer.depth *= self.extra_spacing;
        }
        if self.depth > 0.0 {
            self.depth += start_offset;
        }
        // A smooth timelapse lays the tower whole on every layer, and so do
        // loops for the time they take, and a nozzle that goes down beside
        // it needs every wall under the one above
        // (`keeps_outer_walls_unshrunk`).
        if self.settings.smooth_timelapse
            || self.settings.time_loops.is_some()
            || self.settings.side_scrape.is_some()
        {
            if self.depth.abs() < EPSILON {
                self.depth = idle_depth;
            }
            for layer in &mut self.plan {
                layer.depth = self.depth;
            }
        }
    }

    /// `layer_y_shifts`: a single block narrows with the layers above, and
    /// is laid in the middle of the tower, to the row spacing.
    fn y_shifts(&self) -> Vec<f32> {
        let mut shift = 0.0;
        self.plan
            .iter()
            .map(|layer| {
                if self.blocks.len() == 1
                    && layer.depth >= self.line
                    && layer.depth < self.depth - self.line
                {
                    shift = align_round(
                        (self.depth - layer.depth) / 2.0,
                        self.extra_spacing * self.line,
                    );
                }
                shift
            })
            .collect()
    }

    /// `set_nozzle_last_layer_id`: on a printer of more than one nozzle,
    /// each extruder's last layer with a change to or from one of its
    /// filaments.
    fn last_layers(&self) -> Vec<Option<usize>> {
        let extruders = self.settings.nozzle_diameters.len().max(1);
        let mut last = vec![None; extruders];
        if self.settings.nozzles < 2 {
            return last;
        }
        for (index, layer) in self.plan.iter().enumerate() {
            for change in &layer.changes {
                for tool in [change.old, change.new] {
                    let extruder = self.settings.filaments.get(tool).map_or(0, |f| f.extruder);
                    if let Some(slot) = last.get_mut(extruder) {
                        *slot = Some(index);
                    }
                }
            }
        }
        last
    }

    fn tower<'a>(&'a self, slabs: &'a super::merge::Slabs, first: usize) -> Tower<'a> {
        Tower {
            settings: self.settings,
            slabs,
            layers: &self.plan,
            first,
            start_tool: self.current_tool,
        }
    }

    /// The slabs of what fills the blocks, and of the wall.
    fn merge_blocks(&mut self, slabs: &super::merge::Slabs, last_layers: &[Option<usize>]) {
        let mut merged = std::mem::take(&mut self.merged);
        let mut blocks = std::mem::take(&mut self.blocks);
        let tower = self.tower(slabs, self.first_layer.unwrap_or(0));
        let last = |tool: usize, layer: usize| {
            self.valid_last_layer(last_layers, tool, layer, self.plan[layer].z)
        };
        tower.fill(&mut merged, &mut blocks, self.line, &last);
        let wall = wall_filament(self.settings, &self.plan, self.current_tool, &merged);
        tower.wall(&mut merged, wall);
        self.merged = merged;
        self.blocks = blocks;
    }

    /// `plan_entry_phases`: with `wipe_tower_stagger_toolchange_start` the
    /// purges into a block take its four corners in turn, one a visit,
    /// all changes into it on a layer from the same. Going by the layer's
    /// number, a filament that comes back every fourth layer starts at one
    /// corner every time, and its starts pile up there.
    fn stagger_entries(&mut self) {
        const ORDER: [usize; 4] = [0, 2, 3, 1];
        let mut visits: BTreeMap<i32, usize> = BTreeMap::new();
        let settings = self.settings;
        for (index, layer) in self.plan.iter_mut().enumerate() {
            let mut on_layer: BTreeMap<i32, usize> = BTreeMap::new();
            for change in &mut layer.changes {
                let key = self.merged.key(settings, change.new, index);
                change.phase = *on_layer.entry(key).or_insert_with(|| {
                    let visit = visits.entry(key).or_default();
                    *visit += 1;
                    ORDER[(*visit - 1) % 4]
                });
            }
        }
    }

    /// `mark_interfaces`: which changes are interfaces, none on the tower's
    /// first layer, and which of them run in from outside. Answers the room
    /// they need round the tower.
    fn mark_interfaces(&mut self) -> f32 {
        let own = &self.settings.interfaces;
        if !own.any() {
            return 0.0;
        }
        let mut filaments: Vec<usize> = Vec::new();
        for (index, layer) in self.plan.iter_mut().enumerate() {
            for change in &mut layer.changes {
                filaments.extend([change.old, change.new]);
                change.is_interface =
                    self.first_layer != Some(index) && own.between(change.old, change.new);
                change.run_in = change.is_interface && own.distance(change.new).is_some();
            }
        }
        own.reserve(&filaments, f64::from(self.line)) as f32
    }

    /// `reserve_entry_run_in`: the room the run-ins after a change of nozzle
    /// need round the tower.
    fn entry_room(&self) -> f32 {
        if !self.settings.entry_run_in {
            return 0.0;
        }
        let longest = (self.plan.iter().flat_map(|layer| &layer.changes))
            .filter(|change| self.settings.changes_nozzle(change))
            .filter_map(|change| self.settings.filaments.get(change.new))
            .map(|own| own.run_in_distance)
            .fold(0.0, f32::max);
        if longest > EPSILON {
            longest + self.line / 2.0
        } else {
            0.0
        }
    }

    /// Where the interfaces' run-ins cross the walls: each at its purge's
    /// start, on its layer and those below it, at one place on the bed
    /// (`get_wall_skip_points`, `m_interface_gaps`). Not moved with the wall
    /// where one above draws that, as the purges' own gaps are.
    fn run_in_gaps(&self, y_shifts: &[f32]) -> Vec<Vec<(f32, f32)>> {
        let mut gaps = vec![Vec::new(); self.plan.len()];
        for (index, layer) in self.plan.iter().enumerate() {
            if self.merged.is_skipped(index) {
                continue;
            }
            for change in layer.changes.iter().filter(|change| change.run_in) {
                let (x, y) = change.start_point;
                for lower in (0..=index).rev().take(crate::interface::GAP_LAYERS) {
                    gaps[lower].push((x, y + y_shifts[index] - y_shifts[lower]));
                }
            }
        }
        gaps
    }

    /// `get_all_wall_skip_points` / `get_wall_skip_points`: each purge
    /// starts on the outer wall, by layer at the left front, the right
    /// back, the right front or the left back of its rows (after the
    /// outgoing filament's ramming where that is in the same block), and
    /// the wall is left open there. With Bambu's interface features a
    /// contact purge, and a contact block no change fills, start outside
    /// the tower: their gap is cut on the three layers below as well.
    fn wall_skip_points(
        &mut self,
        last_layers: &[Option<usize>],
        y_shifts: &[f32],
    ) -> Vec<Vec<(f32, f32)>> {
        let mut points: Vec<Vec<(f32, f32)>> = vec![Vec::new(); self.plan.len()];
        if !self.settings.wall_gap {
            return points;
        }
        let features = self.settings.interface_features;
        /// `TowerInterface::GAP_LAYERS`.
        const GAP_LAYERS: usize = 4;
        let add_below = |points: &mut Vec<Vec<(f32, f32)>>, index: usize, at: (f32, f32)| {
            for below in 1..GAP_LAYERS.min(index + 1) {
                let lower = index - below;
                let p = (at.0, at.1 + y_shifts[index] - y_shifts[lower]);
                let near = |q: &(f32, f32)| {
                    let (dx, dy) = (p.0 - q.0, p.1 - q.1);
                    dx * dx + dy * dy < 1e-6
                };
                if !points[lower].iter().any(near) {
                    points[lower].push(p);
                }
            }
        };
        for index in 0..self.plan.len() {
            if self.merged.is_skipped(index) {
                continue;
            }
            let z = self.plan[index].z;
            let extra = self.plan[index].extra_spacing;
            let mut reached: Vec<(i32, f32)> = Vec::new();
            let depth_of = |reached: &[(i32, f32)], category: i32| {
                reached.iter().position(|(c, _)| *c == category)
            };
            let mut changes = std::mem::take(&mut self.plan[index].changes);
            for change in &mut changes {
                let mut nozzle_change_depth = change.nozzle_change_depth;
                let wipe_depth = change.required_depth - nozzle_change_depth;
                if !self.valid_last_layer(last_layers, change.old, index, z) {
                    nozzle_change_depth = 0.0;
                }
                let new_category = self.merged.key(self.settings, change.new, index);
                let old_category = self.merged.key(self.settings, change.old, index);
                let Some(block) = self.blocks.iter().find(|b| b.key == new_category) else {
                    continue;
                };
                let contact = block.layer_types[index] == LayerType::Contact;
                let at = match depth_of(&reached, new_category) {
                    Some(at) => at,
                    None => {
                        reached.push((new_category, block.start_depth));
                        reached.len() - 1
                    }
                };
                let mut process = reached[at].1;
                if change.nozzle_change.is_some() {
                    if new_category == old_category {
                        process += nozzle_change_depth;
                    } else {
                        let old_at = match depth_of(&reached, old_category) {
                            Some(old_at) => old_at,
                            None => {
                                let Some(old_block) =
                                    self.blocks.iter().find(|b| b.key == old_category)
                                else {
                                    continue;
                                };
                                reached.push((old_category, old_block.start_depth));
                                reached.len() - 1
                            }
                        };
                        reached[old_at].1 += nozzle_change_depth;
                    }
                }
                let gap = self.gap_width(change.new);
                let last_row = process + wipe_depth - extra * gap;
                let point = match change.phase {
                    0 => (0.0, process),
                    1 => (self.width, last_row),
                    2 => (self.width, process),
                    _ => (0.0, last_row),
                };
                change.start_point = point;
                points[index].push(point);
                let at = depth_of(&reached, new_category).unwrap_or(at);
                reached[at].1 = process + wipe_depth;
                if features && contact {
                    add_below(&mut points, index, point);
                }
            }
            self.plan[index].changes = changes;
            // A contact block the changes leave untouched is filled solid
            // from outside the tower (`finish_block_solid`): a gap where
            // its first row crosses the wall.
            if features {
                for block in &self.blocks {
                    let depth =
                        depth_of(&reached, block.key).map_or(block.start_depth, |at| reached[at].1);
                    if depth + EPSILON >= block.start_depth + block.layer_depths[index] - self.line
                    {
                        continue;
                    }
                    if block.layer_types[index] != LayerType::Contact
                        || (depth - block.start_depth).abs() >= EPSILON
                    {
                        continue;
                    }
                    let dy = block.layer_depths[index] - self.line;
                    let rows = ((dy + 0.25 * self.line) / self.line + 1.0) as i32;
                    let grid = self.line * (rows - 1) as f32;
                    let point = match index % 4 {
                        0 => (0.0, depth),
                        1 => (self.width, depth + grid),
                        2 => (self.width, depth),
                        _ => (0.0, depth + grid),
                    };
                    points[index].push(point);
                    add_below(&mut points, index, point);
                }
            }
        }
        points
    }

    /// `is_valid_last_layer`: whether `tool`'s extruder can still lay on
    /// layer `index`, which is not its last above its printable height.
    fn valid_last_layer(
        &self,
        last_layers: &[Option<usize>],
        tool: usize,
        index: usize,
        z: f32,
    ) -> bool {
        valid_last_layer(self.settings, last_layers, tool, index, z)
    }
}

/// `is_valid_last_layer`: whether `tool`'s extruder can still lay on
/// layer `index` (topped at `z`): not where that is the extruder's last
/// tower layer and above its `extruder_printable_height` (0: no limit).
pub(crate) fn valid_last_layer(
    settings: &Settings,
    last_layers: &[Option<usize>],
    tool: usize,
    index: usize,
    z: f32,
) -> bool {
    if settings.nozzles < 2 {
        return true;
    }
    let extruder = settings.filaments.get(tool).map_or(0, |f| f.extruder);
    let Some(&height) = settings.printable_height.get(extruder) else {
        return true;
    };
    if extruder >= last_layers.len() || height.is_nan() || height <= 0.0 {
        return true;
    }
    !(last_layers[extruder] == Some(index) && f64::from(z) > height)
}

/// Plans the tower for `layers`, the layers it stands on from the print's
/// first up to its last tool change, with `start_tool` the filament the
/// print starts with (WipeTower.cpp `plan_toolchange` for each, then
/// `generate` up to the layers' laying: `plan_tower_new`, `set_rib_offset`).
pub fn plan(settings: &Settings, layers: &[LayerIn], start_tool: usize) -> Result<Plan, PlanError> {
    // What is not done yet is all about how filament is changed: a tower
    // that only wipes the nozzle, for the photos of a print in one filament,
    // needs none of it.
    let changes = layers.iter().any(|layer| !layer.changes.is_empty());
    // Rack hotends count as extruders on a printer of one extruder (H3C, P3C).
    let racks = settings.hotend_as_extruder && settings.nozzles > 1;
    // A toolchanger that is not Bambu's changes filament by another
    // toolhead: nothing is rammed, and each primes at its own nozzle's width.
    if changes && (racks || settings.bambu && settings.nozzles > 2) {
        let what = if racks {
            "a printer of several extruders whose rack hotends count as extruders".to_owned()
        } else {
            format!("a printer of {} nozzles", settings.nozzles)
        };
        // A Bambu Lab printer always gets this tower (Print.cpp
        // `wipe_tower_type`); another gets it only where Type 1 is chosen.
        let instead = if settings.bambu {
            "turn the prime tower off (Prime tower: Enable) to slice this print"
        } else {
            "choose the Type 2 tower instead (Wipe tower type: Type 2)"
        };
        return Err(PlanError::Unsupported(format!(
            "the Type 1 tower is not supported on {what} yet; {instead}"
        )));
    }
    let line = settings.line_width;
    let mut planner = Planner {
        settings,
        plan: Vec::new(),
        line,
        width: settings.width,
        depth: 0.0,
        height: 0.0,
        extra_spacing: settings.infill_gap,
        gaps: BTreeMap::new(),
        blocks: Vec::new(),
        first_layer: None,
        current_tool: start_tool,
        rib_length: 0.0,
        merged: Merged::default(),
    };
    // `plan_toolchange`.
    for layer in layers {
        if planner
            .plan
            .last()
            .is_none_or(|last| last.z + WT_EPSILON < layer.z)
        {
            planner.plan.push(Layer {
                z: layer.z,
                height: layer.height,
                depth: 0.0,
                extra_spacing: 1.0,
                changes: Vec::new(),
                in_hand: layer.in_hand,
                combined_away: false,
            });
        }
        let index = planner.plan.len() - 1;
        if planner.first_layer.is_none() && (!settings.skip_sparse || !layer.changes.is_empty()) {
            planner.first_layer = Some(index);
        }
        for asked in &layer.changes {
            if asked.old == asked.new {
                continue;
            }
            if planner.width - 2.0 * line <= EPSILON {
                return Err(PlanError::TooNarrow {
                    width: planner.width,
                    line,
                });
            }
            // Onto another hotend of one extruder the new filament primes
            // `filament_prime_volume_nc` (Print.cpp `_make_wipe_tower`).
            let hotend_change = asked
                .nozzle_change
                .is_some_and(|nozzle| !nozzle.extruder_change);
            let prime = settings.prime_volume(asked.new, hotend_change);
            let mut change = Change {
                old: asked.old,
                new: asked.new,
                wipe_volume: prime + asked.tower_flush,
                wipe_length: 0.0,
                purge_volume: asked.purge_volume,
                tower_flush: asked.tower_flush,
                tower_prime: prime,
                required_depth: 0.0,
                nozzle_change: asked.nozzle_change,
                nozzle_change_length: 0.0,
                nozzle_change_depth: 0.0,
                start_point: (0.0, 0.0),
                phase: index % 4,
                is_interface: false,
                run_in: false,
            };
            planner.replan(&mut change, index, layer.height);
            planner.plan[index].changes.push(change);
        }
    }
    if planner.plan.is_empty() {
        return Ok(Plan {
            layers: Vec::new(),
            blocks: Vec::new(),
            width: planner.width,
            depth: 0.0,
            height: 0.0,
            line_width: line,
            extra_spacing: 1.0,
            gaps: BTreeMap::new(),
            brim_width: settings.brim_width.max(0.0),
            ribs: None,
            first_layer: 0,
            start_tool,
            y_shifts: Vec::new(),
            skip_points: Vec::new(),
            run_in_gaps: Vec::new(),
            run_in_room: 0.0,
            rib_offset: (0.0, 0.0),
            rib_footprint: (0.0, 0.0),
            skip_sparse: settings.skip_sparse,
            unshrunk: settings.side_scrape.is_some(),
            origin: (settings.x, settings.y),
            nozzle_change_width: planner.ncpw(),
            last_layers: Vec::new(),
            printable_height: settings.printable_height.clone(),
            extruders: settings.filaments.iter().map(|f| f.extruder).collect(),
            merged: Merged::default(),
            wall_widths: Vec::new(),
        });
    }
    // `generate`: the filament in hand is the first change's old one, unless
    // one was changed to away from the tower before it.
    let begins = (planner.plan.iter())
        .find(|layer| layer.in_hand.is_some() || !layer.changes.is_empty())
        .filter(|layer| layer.in_hand.is_none());
    if let Some(first) = begins.and_then(|layer| layer.changes.first()) {
        planner.current_tool = first.old;
    }
    // In slabs the ladder has the layers with no change laid together.
    if settings.combine_sparse && settings.merging().is_none() {
        planner.combine_sparse();
    }
    let run_in_room = planner.mark_interfaces().max(planner.entry_room());
    // The tower is as tall as its last layer.
    planner.height = planner.plan.last().map_or(0.0, |layer| layer.z);

    // `plan_tower_new`.
    let brim_width = if settings.brim_width < 0.0 {
        auto_brim(planner.height)
    } else {
        settings.brim_width
    };
    if let Some(slabs) = settings.merging() {
        let first = planner.first_layer.unwrap_or(0);
        let tower = planner.tower(slabs, first);
        let mut merged = tower.ladder();
        tower.purges(&mut merged);
        for (layer, skipped) in planner.plan.iter_mut().zip(&merged.skipped) {
            layer.combined_away |= skipped;
        }
        planner.merged = merged;
    }
    planner.calc_block_infill_gap();
    let mut ribs = match settings.wall {
        Wall::Ribs {
            width,
            extra,
            fillet,
        } => Some(Ribs {
            width,
            length: 0.0,
            extra,
            fillet,
        }),
        Wall::Box => None,
    };
    if ribs.is_some() {
        // A ribbed tower is square, with the purge area it would have had
        // at the width set.
        planner.generate_blocks(false);
        let most = line + planner.blocks.iter().map(|b| b.depth).sum::<f32>();
        let square = align_ceil((most * planner.width * planner.extra_spacing).sqrt(), line);
        if !planner.blocks.is_empty() && square - 2.0 * line > EPSILON {
            planner.width = square;
            planner.replan_all();
        }
    }
    planner.generate_blocks(true);
    let mut most: f32 = planner.blocks.iter().map(|b| b.depth).sum();
    let least = limit_depth(planner.height);
    if (settings.smooth_timelapse || settings.time_loops.is_some()) && most < EPSILON {
        most = least;
        // An idle ribbed tower is a square of the least depth.
        if ribs.is_some() {
            planner.width = most;
        }
    }
    if most > EPSILON && most + EPSILON < least {
        // Ribs reach the stability minimum by growing longer, a box by
        // spreading its rows.
        match &mut ribs {
            Some(_) => planner.rib_length = planner.rib_length.max(least * 2f32.sqrt()),
            None => planner.extra_spacing = (least / most).max(planner.extra_spacing),
        }
    }
    // In slabs the tower may begin on a layer above.
    let first_layer = (planner.first_layer.unwrap_or(0)..planner.plan.len())
        .find(|layer| !planner.merged.is_skipped(*layer))
        .unwrap_or(0);
    let merged = &planner.merged;
    let spacing = planner.extra_spacing;
    let across = planner.width - 2.0 * line;
    for (index, layer) in planner.plan.iter_mut().enumerate() {
        if index == first_layer {
            // The first layer is laid solid: its rows fill the depth kept
            // for them.
            layer.extra_spacing = 1.0;
            for change in &mut layer.changes {
                let new_pw = settings.tool_line_width(change.new);
                let nc_width = nozzle_change_width(settings.nozzle_of(change.old));
                let wipe_depth = (change.required_depth - change.nozzle_change_depth) * spacing;
                let nc_depth = change.nozzle_change_depth * spacing;
                let nc_lines = ((nc_depth + WT_EPSILON) / nc_width) as i32;
                change.required_depth = wipe_depth + nc_depth;
                change.wipe_length = wipe_depth / new_pw * across;
                let height = merged.height(settings, change.new, index, layer.height);
                change.wipe_volume = length_to_volume(change.wipe_length, new_pw, height);
                change.nozzle_change_length = nc_lines as f32
                    * (planner.width - (nc_width + settings.tool_line_width(change.old)));
                change.nozzle_change_depth = nc_depth;
            }
        } else {
            layer.extra_spacing = spacing;
            for change in &mut layer.changes {
                change.required_depth *= spacing;
                change.nozzle_change_depth *= spacing;
                change.wipe_length = volume_to_length(
                    change.wipe_volume,
                    settings.tool_line_width(change.new),
                    merged.height(settings, change.new, index, layer.height),
                );
            }
        }
    }
    planner.update_all_layer_depth(most);
    let last_layers = planner.last_layers();
    let y_shifts = planner.y_shifts();
    if let Some(slabs) = settings.merging() {
        planner.merge_blocks(slabs, &last_layers);
    }
    if settings.stagger || planner.merged.active {
        planner.stagger_entries();
    }
    let mut skip_points = planner.wall_skip_points(&last_layers, &y_shifts);
    let run_in_gaps = planner.run_in_gaps(&y_shifts);
    // A gap goes with the wall it is in, where one above draws that.
    for layer in (0..skip_points.len()).filter(|layer| planner.merged.wall_is_reserved(*layer)) {
        let drawn = (layer + 1..skip_points.len()).find(|above| {
            !planner.merged.is_skipped(*above) && !planner.merged.wall_is_reserved(*above)
        });
        for (x, y) in std::mem::take(&mut skip_points[layer]) {
            let Some(drawn) = drawn else { break };
            let moved = (x, y + y_shifts[layer] - y_shifts[drawn]);
            let near = |p: &(f32, f32)| (p.0 - moved.0).powi(2) + (p.1 - moved.1).powi(2) < 1e-6;
            if !skip_points[drawn].iter().any(near) {
                skip_points[drawn].push(moved);
            }
        }
    }
    let wall_widths = match settings.slabs {
        None => vec![line; planner.plan.len()],
        Some(_) => {
            let merged = &planner.merged;
            let wall = wall_filament(settings, &planner.plan, planner.current_tool, merged);
            let mut in_hand = planner.current_tool;
            (planner.plan.iter().enumerate())
                .map(|(at, layer)| {
                    let last = |filament: usize| {
                        planner.valid_last_layer(&last_layers, filament, at, layer.z)
                    };
                    let own = wall_filament_on(settings, merged, layer, at, wall, &last);
                    let width =
                        settings.tool_line_width(own.or(layer.begins_with()).unwrap_or(in_hand));
                    in_hand = layer.ends_with().unwrap_or(in_hand);
                    width
                })
                .collect()
        }
    };
    if let Some(ribs) = &mut ribs {
        let (w, d) = (planner.width, planner.depth);
        let diagonal = (d * d + w * w).sqrt();
        planner.rib_length = planner.rib_length.max(diagonal) + ribs.extra;
        planner.rib_length = diagonal.max(planner.rib_length);
        ribs.length = planner.rib_length;
        ribs.width = ribs.width.min(d.min(w) / 2.0);
    }
    let nozzle_change_width = planner.ncpw();
    let mut plan = Plan {
        layers: planner.plan,
        blocks: planner.blocks,
        width: planner.width,
        depth: planner.depth,
        height: planner.height,
        line_width: line,
        extra_spacing: planner.extra_spacing,
        gaps: planner.gaps,
        brim_width,
        ribs,
        first_layer,
        start_tool: planner.current_tool,
        y_shifts,
        skip_points,
        run_in_gaps,
        run_in_room,
        rib_offset: (0.0, 0.0),
        rib_footprint: (0.0, 0.0),
        skip_sparse: settings.skip_sparse,
        unshrunk: settings.side_scrape.is_some(),
        origin: (settings.x, settings.y),
        nozzle_change_width,
        last_layers,
        printable_height: settings.printable_height.clone(),
        extruders: settings.filaments.iter().map(|f| f.extruder).collect(),
        merged: planner.merged,
        wall_widths,
    };
    plan.set_rib_offset()?;
    Ok(plan)
}

/// The filament that lays the wall of the layer `at`: `wall`, the tower's
/// ([`wall_filament`]), where it comes there, else one of its category, else
/// the first that comes; none on a layer with no change
/// (`get_wall_filament_for_layer`). `last` says whether a filament may still
/// lay there.
pub(super) fn wall_filament_on(
    settings: &Settings,
    merged: &Merged,
    layer: &Layer,
    at: usize,
    wall: Option<usize>,
    last: &dyn Fn(usize) -> bool,
) -> Option<usize> {
    let first = layer.changes.first()?;
    if let Some(own) = merged.wall_filament.get(at).copied().flatten() {
        return Some(own);
    }
    let Some(wall) = wall else {
        return Some(first.new);
    };
    let height = merged.layer_height(at, layer.height);
    let lays =
        |filament: usize| (settings.merging()).is_none_or(|slabs| slabs.lays(filament, height));
    let of_wall = |filament: usize| settings.category(filament) == settings.category(wall);
    let mut candidate = None;
    if last(first.old) {
        if first.old == wall {
            return Some(wall);
        }
        candidate = Some(first.old).filter(|old| of_wall(*old) && lays(*old));
    }
    for change in &layer.changes {
        if change.new == wall && lays(wall) {
            return Some(wall);
        }
        if candidate.is_none() && of_wall(change.new) && lays(change.new) {
            candidate = Some(change.new);
        }
    }
    let news = || layer.changes.iter().map(|change| change.new);
    candidate
        .or_else(|| news().find(|new| lays(*new)))
        .or_else(|| {
            news().reduce(|a, b| match settings.nozzle_of(b) < settings.nozzle_of(a) {
                true => b,
                false => a,
            })
        })
}

/// `get_wall_filament_for_all_layer`: the filament that lays the wall
/// where it can, one of the category used on the most layers.
pub(super) fn wall_filament(
    settings: &Settings,
    layers: &[Layer],
    start_tool: usize,
    merged: &Merged,
) -> Option<usize> {
    let mut categories: BTreeMap<i32, i32> = BTreeMap::new();
    let mut filaments: BTreeMap<usize, i32> = BTreeMap::new();
    let mut tool = start_tool;
    for layer in layers {
        tool = layer.begins_with().unwrap_or(tool);
        if layer.changes.is_empty() {
            *filaments.entry(tool).or_default() += 1;
            *categories.entry(settings.category(tool)).or_default() += 1;
            continue;
        }
        let mut used_tools = Vec::new();
        let mut used_categories = Vec::new();
        for (i, change) in layer.changes.iter().enumerate() {
            if i == 0 {
                *filaments.entry(change.old).or_default() += 1;
                *categories.entry(settings.category(change.old)).or_default() += 1;
                used_tools.push(change.old);
                used_categories.push(settings.category(change.old));
            }
            let category = settings.category(change.new);
            if !used_categories.contains(&category) {
                *categories.entry(category).or_default() += 1;
            }
            if !used_tools.contains(&change.new) {
                *filaments.entry(change.new).or_default() += 1;
            }
            used_tools.push(change.new);
            used_categories.push(category);
        }
        tool = layer.changes.last().map_or(tool, |c| c.new);
    }
    // In slabs only a filament whose nozzle lays all of the tower's own, if
    // one does.
    if let Some(slabs) = settings.merging().filter(|_| merged.active) {
        let lays = |filament: usize| {
            (layers.iter().enumerate()).all(|(at, layer)| {
                merged.is_skipped(at) || slabs.lays(filament, merged.layer_height(at, layer.height))
            })
        };
        if filaments.keys().any(|filament| lays(*filament)) {
            filaments.retain(|filament, _| lays(*filament));
            categories.clear();
            for (filament, count) in &filaments {
                *categories.entry(settings.category(*filament)).or_default() += count;
            }
        }
    }
    let mut selected = (None, 0);
    for (category, count) in &categories {
        if *count > selected.1 {
            selected = (Some(*category), *count);
        }
    }
    let mut best = (None, 0);
    for (filament, count) in &filaments {
        if Some(settings.category(*filament)) == selected.0 && *count > best.1 {
            best = (Some(*filament), *count);
        }
    }
    best.0
}

/// A closed outline in mm as a region to clip.
fn region(points: &[(f64, f64)]) -> ExPolygon {
    crate::region(points)
}

impl Plan {
    /// Whether the tower is laid on a layer at all: it is deep enough, and
    /// with the layers with no tool change left out, it has one
    /// (`generate`, `plan_layer_is_laid`).
    pub fn laid(&self, layer: usize) -> bool {
        self.layers.get(layer).is_some_and(|planned| {
            planned.depth >= self.line_width
                && !planned.combined_away
                && (!self.skip_sparse || !planned.changes.is_empty())
        })
    }

    /// The box the layer's outer wall goes round, in the tower's frame
    /// before the layer's y shift (`finish_layer_new`: a single block
    /// narrows with the layer, several keep the tower's depth;
    /// `align_perimeter`).
    pub fn wall_box(&self, layer: usize) -> Box2 {
        let depth = if self.blocks.len() == 1 && !self.unshrunk {
            self.layers[layer].depth + self.line_width
        } else {
            self.depth
        };
        self.align_perimeter(Box2::new(0.0, 0.0, self.width, depth), self.y_shifts[layer])
    }

    /// `align_perimeter`: the wall's front and back on the row grid.
    pub(crate) fn align_perimeter(&self, area: Box2, y_shift: f32) -> Box2 {
        let pw = self.line_width;
        let spacing = self.extra_spacing * pw;
        let up = (align_ceil(area.top - pw, spacing) + pw).min(self.depth);
        let down = (align_floor(area.bottom - pw, spacing) + pw).max(-y_shift);
        Box2 {
            bottom: down,
            top: up,
            ..area
        }
    }

    /// The ribbed wall round `area` on a layer whose top is `z`, in the
    /// tower's frame before the layer's y shift (`generate_rib_polygon`,
    /// `rib_wall_polygon`).
    pub(crate) fn rib_wall(
        &self,
        ribs: &Ribs,
        area: &Box2,
        y_shift: f32,
        z: f32,
    ) -> Result<Vec<(f64, f64)>, ClipError> {
        let ring = rib_polygon(
            ribs,
            area,
            (self.width, self.depth, self.height),
            y_shift,
            z,
        )?;
        Ok(ring
            .iter()
            .map(|p| (unscaled(p.x), unscaled(p.y)))
            .collect())
    }

    /// `set_rib_offset`: the box round the first deep enough layer's wall,
    /// whose corner the tower is moved to stand at.
    fn set_rib_offset(&mut self) -> Result<(), ClipError> {
        self.rib_offset = (0.0, 0.0);
        self.rib_footprint = (0.0, 0.0);
        let Some(ribs) = self.ribs else {
            return Ok(());
        };
        let Some(first) = self
            .layers
            .iter()
            .position(|layer| layer.depth >= self.line_width)
        else {
            return Ok(());
        };
        let shift = self.y_shifts[first];
        let area = self.wall_box(first);
        let wall = self.rib_wall(&ribs, &area, shift, self.layers[first].z)?;
        let [left, bottom, right, top] = bounds(wall.iter().map(|p| (p.0, p.1 + f64::from(shift))));
        self.rib_offset = (-left as f32, -bottom as f32);
        self.rib_footprint = ((right - left) as f32, (top - bottom) as f32);
        Ok(())
    }

    /// The lowest the nozzle may go beside the tower, and how far that is
    /// above the top of its first layer (`side_scrape_z_floor`): clear of
    /// the topmost layer that has a brim loop still.
    pub(crate) fn scrape_floor(&self) -> (f32, f32) {
        const CLEARANCE: f32 = 0.4;
        let mut above = 0.0;
        let mut top = self.first_layer;
        for (index, layer) in self.layers.iter().enumerate().skip(self.first_layer) {
            if layer.combined_away || self.skip_sparse && layer.changes.is_empty() {
                continue;
            }
            // One above draws its wall, and the loops with it.
            if self.merged.wall_is_reserved(index) {
                continue;
            }
            if self.brim_loops(index) <= 0 {
                break;
            }
            if index > self.first_layer {
                above += self.merged.layer_height(index, layer.height);
            }
            top = index;
        }
        let top = self.layers.get(top).map_or(0.0, |layer| layer.z);
        (top + CLEARANCE, above + CLEARANCE)
    }

    /// How many brim loops the layer lays round its wall
    /// (`brim_chamfer_loops_num`): the whole brim on the tower's first
    /// layer, then one fewer each layer laid, at most 3 mm, and none once
    /// the layer is less deep than the first.
    pub fn brim_loops(&self, layer: usize) -> i32 {
        if layer >= self.layers.len() || self.merged.wall_is_reserved(layer) {
            return 0;
        }
        let spacing = self.wall_spacing(layer);
        if spacing <= EPSILON {
            return 0;
        }
        let loops = ((self.brim_width + spacing / 2.0) / spacing) as i32;
        if layer == self.first_layer {
            return loops;
        }
        let mut lowest = 0;
        if self.merged.active {
            // A wall that goes down to the bed is what holds the tower.
            if self.on_bed(layer, self.wall_height(layer)) {
                return loops;
            }
            lowest = self.first_layer;
        }
        if self.layers[layer].depth != self.layers[lowest].depth {
            return 0;
        }
        let chamfer = (3.0 / spacing) as i32;
        let mut distance = layer as i32 - self.first_layer as i32;
        let mut at = self.first_layer + 1;
        while distance > 0 && at <= layer {
            let layer = &self.layers[at];
            if layer.combined_away || self.skip_sparse && layer.changes.is_empty() {
                distance -= 1;
            }
            at += 1;
        }
        if distance < 0 {
            0
        } else {
            loops.min(chamfer) - distance
        }
    }

    /// How high the wall drawn on a layer is (`wall_slab_height_at`).
    pub fn wall_height(&self, layer: usize) -> f32 {
        match self.merged.wall_height.get(layer) {
            Some(height) if *height > 0.0 => *height,
            _ => (self.merged).layer_height(layer, self.layers[layer].height),
        }
    }

    /// From one brim loop of a layer to the next.
    fn wall_spacing(&self, layer: usize) -> f32 {
        let width = self.wall_widths.get(layer).copied();
        width.unwrap_or(self.line_width) - self.wall_height(layer) * (1.0 - PI / 4.0)
    }

    /// Whether a slab of `height` whose top is a layer's stands on the bed
    /// (`is_first_layer_for_slab`).
    pub(crate) fn on_bed(&self, layer: usize, height: f32) -> bool {
        if layer == self.first_layer {
            return true;
        }
        let Some(first) = (self.layers.get(self.first_layer)).filter(|_| self.merged.active) else {
            return false;
        };
        let bed = first.z - self.merged.layer_height(self.first_layer, first.height);
        self.layers[layer].z - height <= bed + WT_EPSILON
    }

    /// How far the brim goes out as laid: whole loops and half a spacing
    /// or what the run-ins need, if more (`get_brim_width`).
    pub fn laid_brim(&self) -> f32 {
        self.brim_loops_width().max(self.run_in_room)
    }

    /// The brim's own loops (`m_wipe_tower_brim_width_real`).
    pub fn brim_loops_width(&self) -> f32 {
        let Some(on) = self.base_wall() else {
            return 0.0;
        };
        let (spacing, loops) = (self.wall_spacing(on), self.brim_loops(on));
        if loops > 0 {
            loops as f32 * spacing + spacing / 2.0
        } else {
            0.0
        }
    }

    /// The layer the wall that stands on the bed is drawn on: the tower's
    /// first, in slabs perhaps one above.
    pub fn base_wall(&self) -> Option<usize> {
        let first = self.first_layer.min(self.layers.len().checked_sub(1)?);
        (first..self.layers.len())
            .find(|layer| !self.merged.wall_is_reserved(*layer) && !self.merged.is_skipped(*layer))
    }

    /// The outermost line the layer lays, wall or brim, as the box round
    /// its middle on the bed (what a G-code reader sees of the layer).
    pub fn layer_extent(&self, layer: usize) -> Result<[f64; 4], ClipError> {
        let shift = self.y_shifts[layer];
        let area = self.wall_box(layer);
        let spacing = self.wall_spacing(layer);
        let loops = self.brim_loops(layer).max(0);
        let (dx, dy) = (
            f64::from(self.origin.0 + self.rib_offset.0),
            f64::from(self.origin.1 + self.rib_offset.1 + shift),
        );
        let local = match self.ribs {
            Some(ribs) => {
                let mut ring = self.rib_wall(&ribs, &area, shift, self.layers[layer].z)?;
                for _ in 0..loops {
                    let grown = edge_clip::offset(
                        &[region(&ring)],
                        scaled(f64::from(spacing)),
                        Join::MITER,
                    )?;
                    let Some(next) = grown.first() else { break };
                    ring = next
                        .contour
                        .points
                        .iter()
                        .map(|p| (unscaled(p.x), unscaled(p.y)))
                        .collect();
                }
                bounds(ring.iter().copied())
            }
            None => {
                let outer = area.expand(loops as f32 * spacing);
                [
                    f64::from(outer.left),
                    f64::from(outer.bottom),
                    f64::from(outer.right),
                    f64::from(outer.top),
                ]
            }
        };
        Ok([local[0] + dx, local[1] + dy, local[2] + dx, local[3] + dy])
    }

    /// The ground the reference's tower mesh stands on, which its
    /// timelapse picker keeps the photo's spot clear of (Print.cpp
    /// `_make_wipe_tower`, `WipeTowerData::construct_mesh`:
    /// `wipe_tower_mesh_data->bottom`): the first layer's ribbed wall
    /// moved to start at the tower's corner, or the tower's width and
    /// depth from it, grown by the brim as laid (whole loops and half a
    /// spacing) or what the run-ins need, if more. In the tower's frame from
    /// its set corner, in mm.
    pub fn mesh_bottom(&self) -> Result<Vec<(f64, f64)>, ClipError> {
        let first = self.first_layer.min(self.layers.len().saturating_sub(1));
        let brim = self.laid_brim();
        let ring: Vec<(f64, f64)> = match (self.ribs, self.layers.get(first)) {
            (Some(ribs), Some(layer)) => {
                let area = self.wall_box(first);
                let ring = self.rib_wall(&ribs, &area, self.y_shifts[first], layer.z)?;
                let [left, bottom, _, _] = bounds(ring.iter().copied());
                ring.iter().map(|(x, y)| (x - left, y - bottom)).collect()
            }
            _ => {
                let (width, depth) = (f64::from(self.width), f64::from(self.depth));
                vec![(0.0, 0.0), (width, 0.0), (width, depth), (0.0, depth)]
            }
        };
        if brim <= 0.0 {
            return Ok(ring);
        }
        let grown = edge_clip::offset(&[region(&ring)], scaled(f64::from(brim)), Join::MITER)?;
        Ok(match grown.first() {
            Some(next) => (next.contour.points.iter())
                .map(|p| (unscaled(p.x), unscaled(p.y)))
                .collect(),
            None => ring,
        })
    }

    /// The footprint the reference reports (`get_footprint_size`): the
    /// box round the first layer's ribbed wall, or the tower's width and
    /// depth.
    pub fn footprint(&self) -> (f32, f32) {
        if self.ribs.is_some() {
            self.rib_footprint
        } else {
            (self.width, self.depth)
        }
    }

    /// The layers laid, and the top of the last (with the layers with no
    /// tool change left out, as tall as the layers laid).
    pub fn laid_layers(&self) -> (usize, f32) {
        let mut count = 0;
        let mut top = 0.0f32;
        let mut stacked = 0.0f32;
        for (index, layer) in self.layers.iter().enumerate() {
            let laid = self.laid(index);
            if !self.skip_sparse || laid {
                stacked += layer.height;
            }
            if laid {
                count += 1;
                top = if self.skip_sparse { stacked } else { layer.z };
            }
        }
        (count, top)
    }
}

/// `coord_t(v / SCALING_FACTOR)` in single precision (`scaled<coord_t>`
/// of a float).
fn scaled_f32(v: f32) -> i64 {
    (v / 1e-6f32) as i64
}

/// `coord_t(scale_(v))`: in double precision, cut towards zero
/// (`Point::new_scale`).
fn new_scale(v: f32) -> i64 {
    (f64::from(v) / 1e-6) as i64
}

fn pt(x: i64, y: i64) -> edge_geom::Point2 {
    edge_geom::Point2 { x, y }
}

fn area_of(points: Vec<edge_geom::Point2>) -> ExPolygon {
    ExPolygon {
        contour: edge_geom::Polygon { points },
        holes: Vec::new(),
    }
}

/// The ribbed wall of a layer whose top is `z`, round `area` (WipeTower.cpp
/// `generate_rib_polygon` and `rib_wall_polygon`), worked in the reference's
/// coordinate units and with its roundings, so that the outline has the
/// reference's corners.
fn rib_polygon(
    ribs: &Ribs,
    area: &Box2,
    (width, depth, height): (f32, f32, f32),
    y_shift: f32,
    z: f32,
) -> Result<Vec<edge_geom::Point2>, ClipError> {
    let half = scaled_f32(ribs.width) / 2;
    let lines = [
        (
            pt(new_scale(0.0), new_scale(0.0)),
            pt(new_scale(width), new_scale(depth)),
        ),
        (
            pt(new_scale(width), new_scale(0.0)),
            pt(new_scale(0.0), new_scale(depth)),
        ),
    ];
    let length = {
        let (a, b) = lines[0];
        ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
    };
    let over = (ribs.length - (length * 1e-6) as f32).max(0.0) / 2.0;
    let over = (height - z).abs() / height * over;
    let over = scaled_f32(over) as f32;
    let shift = scaled_f32(y_shift);
    let mut shapes = Vec::with_capacity(3);
    for (mut a, mut b) in lines {
        // `Line::extend`, then `translate(-y_shift)`.
        let (vx, vy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let norm = vx.hypot(vy);
        let ov = (
            (f64::from(over) * vx / norm) as i64,
            (f64::from(over) * vy / norm) as i64,
        );
        a = pt(a.x - ov.0, a.y - ov.1 - shift);
        b = pt(b.x + ov.0, b.y + ov.1 - shift);
        // `generate_rectange`.
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let l = (dx * dx + dy * dy).sqrt();
        let (ux, uy) = (dx / l, dy / l);
        let (ox, oy) = (-uy * half as f64, ux * half as f64);
        let round = |x: f64| x.round() as i64;
        shapes.push(area_of(vec![
            pt(round(a.x as f64 + ox), round(a.y as f64 + oy)),
            pt(round(a.x as f64 - ox), round(a.y as f64 - oy)),
            pt(round(b.x as f64 - ox), round(b.y as f64 - oy)),
            pt(round(b.x as f64 + ox), round(b.y as f64 + oy)),
        ]));
    }
    shapes.push(area_of(vec![
        pt(new_scale(area.left), new_scale(area.bottom)),
        pt(new_scale(area.right), new_scale(area.bottom)),
        pt(new_scale(area.right), new_scale(area.top)),
        pt(new_scale(area.left), new_scale(area.top)),
    ]));
    let first = |regions: Vec<ExPolygon>| {
        regions
            .into_iter()
            .next()
            .map(|r| r.contour.points)
            .unwrap_or_default()
    };
    // Crossings where ClipperLib, which the reference unites with, puts
    // them (see `clipper_one_crossings`).
    let mut ribbed = first(edge_clip::union_ex(&shapes)?);
    crate::clipper_one_crossings(&mut ribbed, &shapes);
    if !ribs.fillet {
        return Ok(ribbed);
    }
    // `generate_rectange_polygon`: the box again, scaled in single
    // precision.
    let plain = area_of(vec![
        pt(scaled_f32(area.left), scaled_f32(area.bottom)),
        pt(scaled_f32(area.right), scaled_f32(area.bottom)),
        pt(scaled_f32(area.right), scaled_f32(area.top)),
        pt(scaled_f32(area.left), scaled_f32(area.top)),
    ]);
    let (low, high) = (plain.contour.points[0], plain.contour.points[2]);
    let shapes = [area_of(rounding_polygon(&ribbed)), plain];
    let mut wall = first(edge_clip::union_ex(&shapes)?);
    crate::clipper_one_crossings(&mut wall, &shapes);
    crate::clipper_one_box_corner(&mut wall, low, high);
    Ok(wall)
}

/// WipeTower.cpp `rounding_polygon`: every corner turning between 30 and
/// 150 degrees replaced by an arc of 20 points tangent to both sides 2 mm
/// from it, or less on a short side.
fn rounding_polygon(points: &[edge_geom::Point2]) -> Vec<edge_geom::Point2> {
    const ROUNDING: f64 = 2.0;
    const PIECES: i32 = 20;
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let tolerance = (30.0f64 / 180.0 * std::f64::consts::PI).cos().abs();
    let mm = |p: edge_geom::Point2| (p.x as f64 * 1e-6, p.y as f64 * 1e-6);
    let to_units = |v: (f64, f64)| pt((v.0 / 1e-6) as i64, (v.1 / 1e-6) as i64);
    let mut out: Vec<edge_geom::Point2> = Vec::with_capacity(n * 2);
    for i in 0..n {
        let (a, b, c) = (
            mm(points[(i + n - 1) % n]),
            mm(points[i]),
            mm(points[(i + 1) % n]),
        );
        let ab_len = (a.0 - b.0).hypot(a.1 - b.1);
        let bc_len = (b.0 - c.0).hypot(b.1 - c.1);
        let ab = ((b.0 - a.0) / ab_len, (b.1 - a.1) / ab_len);
        let bc = ((c.0 - b.0) / bc_len, (c.1 - b.1) / bc_len);
        let cos = ((ab.0 * bc.0 + ab.1 * bc.1) as f32).clamp(-1.0, 1.0);
        let ccw = ab.0 * bc.1 - ab.1 * bc.0 > 0.0;
        if f64::from(cos.abs()) < tolerance {
            let reach = ROUNDING.min(ab_len / 2.1).min(bc_len / 2.1) as f32;
            let reach_d = f64::from(reach);
            let left = (b.0 - ab.0 * reach_d, b.1 - ab.1 * reach_d);
            let right = (b.0 + bc.0 * reach_d, b.1 + bc.1 * reach_d);
            let half_angle = cos.acos() / 2.0;
            let (dx, dy) = (right.0 - left.0, right.1 - left.1);
            let l = dx.hypot(dy);
            let mut dir = (-dy / l, dx / l);
            if !ccw {
                dir = (-dir.0, -dir.1);
            }
            // `dis`: a single over a single, as the pinned build works it.
            let away = f64::from(reach / half_angle.sin());
            let center = (b.0 + dir.0 * away, b.1 + dir.1 * away);
            let radius = (left.0 - center.0).hypot(left.1 - center.1);
            // `ArcSegment` on the scaled centre, radius and ends.
            let c_u = to_units(center);
            let r_u = (radius / 1e-6) as i64 as f64;
            let (l_u, r_end) = (to_units(left), to_units(right));
            let polar = |p: edge_geom::Point2| {
                let t = ((p.y - c_u.y) as f64).atan2((p.x - c_u.x) as f64);
                if t < 0.0 {
                    2.0 * std::f64::consts::PI + t
                } else {
                    t
                }
            };
            let (start, end) = (polar(l_u), polar(r_end));
            let mut angle = end - start;
            if angle < 0.0 && ccw {
                angle += 2.0 * std::f64::consts::PI;
            } else if angle > 0.0 && !ccw {
                angle -= 2.0 * std::f64::consts::PI;
            }
            for j in 0..PIECES {
                // The angle fused (fmadd) and taken to a single, wrapped
                // in double precision, as the pinned build works it.
                let mut cur = f64::from(j as f32 / PIECES as f32).mul_add(angle, start) as f32;
                let tau = 2.0 * std::f64::consts::PI;
                if f64::from(cur) > tau {
                    cur = (f64::from(cur) - tau) as f32;
                } else if cur < 0.0 {
                    cur = (f64::from(cur) + tau) as f32;
                }
                out.push(pt(
                    c_u.x + (r_u * f64::from(cur.cos())).round() as i64,
                    c_u.y + (r_u * f64::from(cur.sin())).round() as i64,
                ));
            }
            out.push(r_end);
        } else {
            out.push(points[i]);
        }
    }
    out.dedup();
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

fn bounds(points: impl Iterator<Item = (f64, f64)>) -> [f64; 4] {
    points.fold(
        [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
        |[a, b, c, d], (x, y)| [a.min(x), b.min(y), c.max(x), d.max(y)],
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use edge_config::Settings as Config;

    use super::*;

    #[test]
    fn the_ribs_are_united_and_rounded_as_the_reference_does_it() {
        // a1_two_rib's first layer: the ribs and the box as the reference
        // unites them (ClipperLib rounds the crossing at y = 5588293.6 up),
        // and the first points of its `rounding_polygon` (both read from
        // the pinned build).
        let rib = |points: [(i64, i64); 4]| area_of(points.map(|(x, y)| pt(x, y)).to_vec());
        let shapes = [
            rib([
                (-2793295, 2863128),
                (2793295, -2863128),
                (23293295, 17136872),
                (17706705, 22863128),
            ]),
            rib([
                (17706705, -2863128),
                (23293295, 2863128),
                (2793295, 22863128),
                (-2793295, 17136872),
            ]),
            rib([(0, 0), (20500000, 0), (20500000, 20000000), (0, 20000000)]),
        ];
        let mut union = shapes_union(&shapes);
        crate::clipper_one_crossings(&mut union, &shapes);
        assert!(union.contains(&pt(20500000, 5588294)), "{union:?}");
        assert!(union.contains(&pt(0, 5588294)), "{union:?}");
        let reference = [
            (23293295, 2863128),
            (20500000, 5588294),
            (20500000, 14411706),
            (23293295, 17136872),
            (17706705, 22863128),
            (14771999, 20000000),
            (5728001, 20000000),
            (2793295, 22863128),
            (-2793295, 17136872),
            (0, 14411706),
            (0, 5588294),
            (-2793295, 2863128),
            (2793295, -2863128),
            (5728001, 0),
            (14771999, 0),
            (17706705, -2863128),
        ]
        .map(|(x, y)| pt(x, y));
        let round: Vec<(i64, i64)> = rounding_polygon(&reference)
            .iter()
            .take(12)
            .map(|p| (p.x, p.y))
            .collect();
        assert_eq!(
            round,
            [
                (21995597, 1532987),
                (22093312, 1641349),
                (22182225, 1757044),
                (22261786, 1879358),
                (22331506, 2007537),
                (22390953, 2140792),
                (22439763, 2278299),
                (22477633, 2419213),
                (22504330, 2562663),
                (22519690, 2707766),
                (22523618, 2853626),
                (22516090, 2999344),
            ]
        );
    }

    fn shapes_union(shapes: &[ExPolygon]) -> Vec<edge_geom::Point2> {
        edge_clip::union_ex(shapes)
            .unwrap()
            .into_iter()
            .next()
            .map(|r| r.contour.points)
            .unwrap_or_default()
    }

    fn settings(json: &str) -> Settings {
        Settings::from_settings(&Config::from_json(json).unwrap(), 0).unwrap()
    }

    /// `count` layers 0.2 mm thick, each changing between the filaments
    /// in `order`, in turn, as the tool orders of a two-colour print do.
    fn layers(count: usize, order: &[usize]) -> Vec<LayerIn> {
        let mut tool = order[0];
        (0..count)
            .map(|index| {
                let mut changes = Vec::new();
                for &next in order
                    .iter()
                    .cycle()
                    .skip(index % order.len())
                    .take(order.len())
                {
                    if next != tool {
                        changes.push(ChangeIn {
                            old: tool,
                            new: next,
                            purge_volume: 100.0,
                            tower_flush: 0.0,
                            nozzle_change: None,
                        });
                        tool = next;
                    }
                }
                LayerIn {
                    z: 0.2 * (index + 1) as f32,
                    height: 0.2,
                    changes,
                    in_hand: None,
                }
            })
            .collect()
    }

    const TWO_PLA: &str = r#"{"printer_model": "Bambu Lab A1", "prime_tower_width": "35", "filament_type": ["PLA", "PLA"],
        "filament_diameter": ["1.75", "1.75"]}"#;

    #[test]
    fn the_stability_table_and_the_auto_brim() {
        for (height, depth) in [
            (1.0, 5.0),
            (5.0, 5.0),
            (52.5, 12.5),
            (100.0, 20.0),
            (175.0, 30.0),
            (300.0, 50.0),
            (350.0, 60.0),
            (400.0, 60.0),
        ] {
            assert!((limit_depth(height) - depth).abs() < 1e-4, "{height}");
        }
        assert_eq!(auto_brim(50.0), 4.0);
        assert_eq!(auto_brim(150.0), 8.0);
    }

    #[test]
    fn a_staggered_purge_goes_round_with_its_blocks_visits() {
        // A change on every fourth layer only: by the layer's number it
        // always starts at the same corner.
        let mut plate = layers(17, &[0, 1]);
        for (index, layer) in plate.iter_mut().enumerate() {
            layer.changes.truncate(1);
            if index % 4 != 0 {
                layer.changes.clear();
            }
        }
        let phases = |json: &str| -> Vec<usize> {
            let plan = super::plan(&settings(json), &plate, 0).unwrap();
            let changes = plan.layers.iter().flat_map(|layer| &layer.changes);
            changes.map(|change| change.phase).collect()
        };
        assert_eq!(phases(TWO_PLA), [0, 0, 0, 0, 0]);
        let staggered =
            TWO_PLA.replacen('{', r#"{"wipe_tower_stagger_toolchange_start": "1", "#, 1);
        assert_eq!(phases(&staggered), [0, 2, 3, 1, 0]);
        // The gap in the wall goes with the corner.
        let plan = super::plan(&settings(&staggered), &plate, 0).unwrap();
        assert_eq!(plan.skip_points[4][0].0, 35.0);
        assert_eq!(plan.skip_points[8][0].0, 0.0);
    }

    #[test]
    fn two_filaments_share_one_block_of_whole_rows() {
        let s = settings(TWO_PLA);
        let plan = super::plan(&s, &layers(20, &[0, 1]), 0).unwrap();
        // 45 mm³ at 0.2 mm is 492 mm of row, 15 rows across 34 mm, at 150% of
        // a 0.5 mm line apart.
        assert_eq!(plan.blocks.len(), 1);
        assert!((plan.blocks[0].depth - 11.25).abs() < 1e-4);
        assert!((plan.depth - 11.75).abs() < 1e-4, "{}", plan.depth);
        assert_eq!(plan.extra_spacing, 1.0);
        assert_eq!(plan.gaps[&100], (0.75, 0.75));
        // The first layer is solid: its rows fill the depth, so it lays
        // 22.5 rows' worth.
        let first = &plan.layers[0].changes[0];
        assert!((first.required_depth - 11.25).abs() < 1e-4);
        assert!(
            (first.wipe_length - 22.5 * 34.0).abs() < 1e-2,
            "{}",
            first.wipe_length
        );
        let second = &plan.layers[1].changes[0];
        assert!((second.wipe_volume - 45.0).abs() < 1e-4);
        // Purges start on the wall, round the tower a layer at a time.
        let starts: Vec<(f32, f32)> = (0..4).map(|layer| plan.skip_points[layer][0]).collect();
        assert_eq!(starts[0], (0.0, 0.5));
        assert_eq!(starts[2], (35.0, 0.5));
        assert!((starts[1].1 - (0.5 + 11.25 - 0.75)).abs() < 1e-4);
        assert_eq!(starts[3].0, 0.0);
        // The brim on the first layer, a loop fewer each layer up to 3 mm.
        assert_eq!(plan.brim_loops(0), 7);
        assert_eq!(plan.brim_loops(1), 5);
        assert_eq!(plan.brim_loops(6), 0);
        assert_eq!(plan.laid_layers(), (20, 4.0));
        // The box round the first layer: 7 loops of 0.457 mm round the wall.
        let [left, bottom, right, top] = plan.layer_extent(0).unwrap();
        assert!((left - 11.8).abs() < 1e-3 && (bottom - 216.8).abs() < 1e-3);
        assert!((right - 53.2).abs() < 1e-3 && (top - 234.95).abs() < 1e-3);
        // As the estimate before slicing has it.
        let purge = PurgeEstimate {
            prime_volume: 45.0,
            category: 100,
            ..PurgeEstimate::default()
        };
        let estimate = estimate_tower_blocks_depth(&[purge, purge], 35.0, 0.2, 0.4, 1.5, 0.0, 4.0);
        assert!((estimate - plan.depth).abs() < 1e-4, "{estimate}");
    }

    /// Changes on the layers of `at` only, of `count` 0.08 mm layers.
    fn few_changes(count: usize, at: &[usize]) -> Vec<LayerIn> {
        let mut tool = 0;
        (0..count)
            .map(|index| LayerIn {
                z: 0.08 * (index + 1) as f32,
                height: 0.08,
                changes: (at.contains(&index))
                    .then(|| {
                        tool = 1 - tool;
                        ChangeIn {
                            old: 1 - tool,
                            new: tool,
                            purge_volume: 100.0,
                            tower_flush: 0.0,
                            nozzle_change: None,
                        }
                    })
                    .into_iter()
                    .collect(),
                in_hand: None,
            })
            .collect()
    }

    #[test]
    fn layers_with_no_change_are_laid_as_one_up_to_the_nozzle_s_tallest() {
        let json = r#"{"printer_model": "Bambu Lab A1", "prime_tower_width": "35",
            "filament_type": ["PLA", "PLA"], "filament_diameter": ["1.75", "1.75"],
            "nozzle_diameter": ["0.4"], "max_layer_height": ["0.28"],
            "wipe_tower_sparse_layers_combination": "1"}"#;
        let given = few_changes(12, &[0, 6, 11]);
        let plan = super::plan(&settings(json), &given, 0).unwrap();
        // The first layer and those with a change stay as they are; three
        // layers of 0.08 mm go into 0.28 mm, and what is left of a run is
        // laid as it is: 1-3, 4-5, 7-9, 10.
        let laid: Vec<usize> = (0..12).filter(|index| plan.laid(*index)).collect();
        assert_eq!(laid, [0, 3, 5, 6, 9, 10, 11]);
        let heights: Vec<f32> = (laid.iter())
            .map(|index| (plan.layers[*index].height * 100.0).round() / 100.0)
            .collect();
        assert_eq!(heights, [0.08, 0.24, 0.16, 0.08, 0.24, 0.08, 0.08]);
        // Not where the setting is off, and leaving the layers out wins.
        let off = json.replace(r#"combination": "1""#, r#"combination": "0""#);
        let plan = super::plan(&settings(&off), &given, 0).unwrap();
        assert!((0..12).all(|index| plan.laid(index)));
    }

    #[test]
    fn a_change_s_flush_is_purged_on_the_tower_over_what_it_primes() {
        let s = settings(TWO_PLA);
        let mut given = layers(4, &[0, 1]);
        let without = super::plan(&s, &given, 0).unwrap();
        for change in given.iter_mut().flat_map(|layer| &mut layer.changes) {
            change.tower_flush = 90.0;
        }
        let with = super::plan(&s, &given, 0).unwrap();
        let volume = |plan: &super::Plan| plan.layers[1].changes[0].wipe_volume;
        assert!((volume(&without) - 45.0).abs() < 1e-4);
        assert!((volume(&with) - 135.0).abs() < 1e-4);
        // 135 mm³ at 0.2 mm is three times 45's length: 44 or 45 rows.
        assert!(with.depth > 2.8 * without.depth, "{}", with.depth);
    }

    #[test]
    fn a_ribbed_tower_is_squared_and_moved_to_its_wall() {
        let s = settings(
            r#"{"prime_tower_width": "35", "filament_type": ["PLA", "PLA"],
                "filament_diameter": ["1.75", "1.75"], "wipe_tower_wall_type": "rib"}"#,
        );
        let plan = super::plan(&s, &layers(20, &[0, 1]), 0).unwrap();
        // sqrt(11.75 x 35) up to a line: 20.5 wide, then 26 rows deep.
        assert_eq!(plan.width, 20.5);
        assert!((plan.depth - 20.0).abs() < 1e-4);
        let ribs = plan.ribs.unwrap();
        assert!((ribs.length - 20.5f32.hypot(20.0)).abs() < 1e-3);
        assert_eq!(ribs.width, 8.0);
        // Measured on the reference's G-code (a1_two_rib): the rows start
        // at 17.524, 222.554 with the tower set at 15, 220.
        assert!(
            (plan.rib_offset.0 - 2.024).abs() < 1e-3,
            "{:?}",
            plan.rib_offset
        );
        assert!(
            (plan.rib_offset.1 - 2.054).abs() < 1e-3,
            "{:?}",
            plan.rib_offset
        );
    }

    #[test]
    fn each_category_gets_a_block_and_a_short_tower_spreads_its_rows() {
        // PLA and PETG take blocks of their own, in the order they come.
        let s = settings(
            r#"{"prime_tower_width": "35", "filament_type": ["PLA", "PETG"],
                "filament_diameter": ["1.75", "1.75"]}"#,
        );
        let plan = super::plan(&s, &layers(20, &[0, 1]), 0).unwrap();
        let blocks: Vec<(i32, f32, f32)> = plan
            .blocks
            .iter()
            .map(|b| (b.key, b.start_depth, b.depth))
            .collect();
        assert_eq!(blocks, [(300, 0.5, 11.25), (100, 11.75, 11.25)]);
        assert!((plan.depth - 23.0).abs() < 1e-4);
        // Each layer changes from one to the other, so both are purged
        // throughout: no contact layers.
        assert!(
            plan.blocks
                .iter()
                .all(|b| b.layer_types.iter().all(|t| *t == LayerType::Normal))
        );

        // 5 mm³ a change on a 4 mm tower: under the 5 mm the table asks
        // for, so the rows are spread to it.
        let small = settings(
            r#"{"printer_model": "Bambu Lab A1", "prime_tower_width": "35",
                "filament_type": ["PLA", "PLA"], "filament_diameter": ["1.75", "1.75"],
                "filament_prime_volume": ["5", "5"]}"#,
        );
        let plan = super::plan(&small, &layers(20, &[0, 1]), 0).unwrap();
        // (5 mm³ is 55 mm of row: two rows, 1.5 mm.)
        assert!(
            (plan.extra_spacing - 5.0 / 1.5).abs() < 1e-3,
            "{}",
            plan.extra_spacing
        );
        assert!((plan.depth - 5.5).abs() < 1e-3);
        assert_eq!(plan.layers[0].extra_spacing, 1.0);
        assert!((plan.layers[1].extra_spacing - plan.extra_spacing).abs() < 1e-6);
    }

    #[test]
    fn a_category_that_stops_is_laid_solid_around_it_and_a_block_narrows() {
        let s = settings(TWO_PLA);
        // Changes on the first 10 layers only, then the tower stands on
        // without them up to layer 20: the single block keeps its depth
        // (a block is as deep as on any layer above).
        let mut input = layers(10, &[0, 1]);
        input.extend((10..20).map(|index| LayerIn {
            z: 0.2 * (index + 1) as f32,
            height: 0.2,
            changes: if index == 19 {
                vec![ChangeIn {
                    old: 1,
                    new: 0,
                    purge_volume: 0.0,
                    tower_flush: 0.0,
                    nozzle_change: None,
                }]
            } else {
                Vec::new()
            },
            in_hand: None,
        }));
        let plan = super::plan(&s, &input, 0).unwrap();
        assert!(plan.layers.iter().all(|l| (l.depth - 11.25).abs() < 1e-4));
        assert!(plan.y_shifts.iter().all(|shift| *shift == 0.0));

        // Two changes a layer below, one above: the block narrows and the
        // layers above sit in the middle of the tower.
        let change = |old, new| ChangeIn {
            old,
            new,
            purge_volume: 0.0,
            tower_flush: 0.0,
            nozzle_change: None,
        };
        let input: Vec<LayerIn> = (0..20)
            .map(|index| LayerIn {
                z: 0.2 * (index + 1) as f32,
                height: 0.2,
                changes: if index < 10 {
                    vec![change(0, 1), change(1, 0)]
                } else {
                    vec![change(0, 1), change(1, 0)][..1].to_vec()
                },
                in_hand: None,
            })
            .collect();
        let plan = super::plan(&s, &input, 0).unwrap();
        let depths: Vec<f32> = plan.layers.iter().map(|l| l.depth).collect();
        assert!((plan.layers[0].depth - 22.5).abs() < 1e-4, "{depths:?}");
        assert!((plan.layers[15].depth - 11.25).abs() < 1e-4);
        assert_eq!(plan.y_shifts[0], 0.0);
        // (23 - 11.25) / 2, to the 0.5 mm row spacing.
        assert_eq!(plan.y_shifts[15], 6.0);
        // No brim above once the layer is less deep than the first.
        assert_eq!(plan.brim_loops(12), 0);
    }

    #[test]
    fn what_is_not_planned_yet_is_refused() {
        // Rack hotends counted as extruders, on a printer of two of them.
        let rack =
            settings(r#"{"nozzle_diameter": ["0.4", "0.4"], "handle_hotend_as_extruder": "1"}"#);
        let refused = super::plan(&rack, &layers(2, &[0, 1]), 0).unwrap_err();
        assert!(matches!(refused, PlanError::Unsupported(_)));
        let said = refused.to_string();
        assert!(said.contains("rack hotends"), "{said}");
        assert!(said.contains("choose the Type 2 tower"), "{said}");
        // A Bambu Lab printer has no other tower to choose.
        let h3c = settings(
            r#"{"printer_model": "Bambu Lab H3C", "nozzle_diameter": ["0.4", "0.4"],
                "handle_hotend_as_extruder": "1"}"#,
        );
        let said = super::plan(&h3c, &layers(2, &[0, 1]), 0)
            .unwrap_err()
            .to_string();
        assert!(said.contains("turn the prime tower off"), "{said}");
        // More than two nozzles.
        let three = settings(
            r#"{"printer_model": "Bambu Lab H2D", "nozzle_diameter": ["0.4", "0.4", "0.4"]}"#,
        );
        assert!(matches!(
            super::plan(&three, &layers(2, &[0, 1]), 0),
            Err(PlanError::Unsupported(_))
        ));
        // As many toolheads as there are where they are not Bambu's.
        let u1 = settings(
            r#"{"printer_model": "Snapmaker U1", "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"]}"#,
        );
        assert!(super::plan(&u1, &layers(2, &[0, 1]), 0).is_ok());
        // Two of one size, or of two sizes, are planned.
        for nozzles in [r#"["0.4", "0.4"]"#, r#"["0.4", "0.6"]"#] {
            let h2d = settings(&format!(
                r#"{{"printer_model": "Bambu Lab H2D", "nozzle_diameter": {nozzles},
                    "filament_map": ["1", "2"]}}"#
            ));
            assert!(super::plan(&h2d, &layers(2, &[0, 1]), 0).is_ok());
        }
        let narrow = settings(r#"{"prime_tower_width": "1"}"#);
        assert!(matches!(
            super::plan(&narrow, &layers(2, &[0, 1]), 0),
            Err(PlanError::TooNarrow { .. })
        ));
    }

    /// Two PLAs on the two nozzles of an H2D, one each, as the H2D's
    /// presets have them (`filament_change_length` 4 mm).
    pub(crate) const H2D_TWO: &str = r#"{"printer_model": "Bambu Lab H2D", "prime_tower_width": "60",
        "nozzle_diameter": ["0.4", "0.4"], "filament_map": ["1", "2"],
        "physical_extruder_map": ["1", "0"], "filament_type": ["PLA", "PLA"],
        "filament_diameter": ["1.75", "1.75"], "filament_change_length": ["4", "4"],
        "filament_max_volumetric_speed": ["21", "21"], "nozzle_temperature": ["220", "220"],
        "filament_ramming_volumetric_speed": ["-1", "nil"], "initial_layer_speed": "50"}"#;

    /// Every change onto the other nozzle (`ChangeIn::nozzle_change`).
    pub(crate) fn across(mut layers: Vec<LayerIn>) -> Vec<LayerIn> {
        for layer in &mut layers {
            for change in &mut layer.changes {
                change.nozzle_change = Some(NozzleChange {
                    extruder_change: true,
                    old_nozzle: change.old as i32,
                    new_nozzle: change.new as i32,
                    old_extruder: change.old,
                });
            }
        }
        layers
    }

    #[test]
    fn a_change_onto_the_other_nozzle_rams_first_in_the_outgoing_filaments_block() {
        let s = settings(H2D_TWO);
        assert_eq!(s.filaments[1].extruder, 1);
        assert_eq!(s.physical_extruder(0), 1);
        // 21 mm³/s over 2.405 mm² of filament, for "-1" and "nil" both.
        assert!((s.filaments[0].ramming_speed.0 - 8.731).abs() < 1e-3);
        assert_eq!(
            s.filaments[1].ramming_speed.0,
            s.filaments[0].ramming_speed.0
        );
        let plan = super::plan(&s, &across(layers(20, &[0, 1])), 0).unwrap();
        // 4 mm of filament is one ramming line 1 mm wide across the 58.5 mm
        // between the purge lines; the rows of a block that rams are
        // 150% of the 0.5 mm line apart, its ramming lines 1.25 mm.
        assert_eq!(plan.blocks.len(), 1);
        assert_eq!(plan.nozzle_change_width, 1.0);
        assert_eq!(plan.gaps[&100], (0.75, 1.25));
        let change = &plan.layers[1].changes[0];
        assert!(
            (change.nozzle_change_length - 50.26).abs() < 0.01,
            "{change:?}"
        );
        assert!(
            (change.nozzle_change_depth - 1.25).abs() < 1e-4,
            "{change:?}"
        );
        // Measured on the reference's G-code (m2b_two_12): the tower is
        // 8.5 mm deep.
        assert!((plan.depth - 8.5).abs() < 1e-4, "{}", plan.depth);
        // The first layer keeps the ramming's depth, whole lines of it
        // (one), and the purge starts behind it on the wall: on the bed at
        // y 221.75 with the tower at 220 (m2b_two_12).
        let first = &plan.layers[0].changes[0];
        assert!((first.nozzle_change_depth - 1.25).abs() < 1e-4, "{first:?}");
        assert!(
            (first.nozzle_change_length - 58.5).abs() < 1e-4,
            "{first:?}"
        );
        assert!((plan.skip_points[0][0].1 - 1.75).abs() < 1e-4);
    }

    /// Where every nozzle lays every layer (a smooth timelapse), the layers
    /// under the first purge of the second size of nozzle are solid in its
    /// block, though its material is the other's (`layers_used_keys`).
    #[test]
    fn a_block_that_begins_higher_up_is_solid_under_its_first_purge() {
        use super::super::merge::{Ladder, Slabs};
        let mut s = settings(&H2D_TWO.replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.8"]"#));
        let ladder = |min, max, band| Ladder { min, max, band };
        s.slabs = Some(Slabs {
            grid: 0.2,
            foundation: false,
            ladders: vec![ladder(0.08, 0.28, 1), ladder(0.16, 0.56, 2)],
        });
        s.smooth_timelapse = true;
        assert!(s.merging().is_none());
        let mut input = across(layers(20, &[0, 1]));
        for layer in &mut input[..8] {
            layer.changes.clear();
        }
        let plan = super::plan(&s, &input, 0).unwrap();
        assert_eq!(plan.blocks.len(), 2);
        assert_eq!(s.category(0), s.category(1));
        let coarse = (plan.blocks.iter()).find(|block| block.key == s.group_key(1));
        let kinds = &coarse.unwrap().layer_types;
        assert!(kinds[..4].iter().all(|kind| *kind != LayerType::Solid));
        assert!(
            kinds[4..8].iter().all(|kind| *kind == LayerType::Solid),
            "{kinds:?}"
        );
    }

    /// Nozzles of two sizes (an H2D of 0.4 + 0.6, filament 2 on the 0.6):
    /// each filament purges and rams at its own nozzle's width over a
    /// structure of the finest (WipeTower.cpp `tool_line_width`,
    /// `replan_toolchange`, `get_block_gap_width`; Edge's per-nozzle P2).
    #[test]
    fn on_nozzles_of_two_sizes_each_filament_plans_at_its_own_width() {
        let s = settings(&H2D_TWO.replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.6"]"#));
        assert_eq!((s.line_width, s.tool_line_width(0)), (0.5, 0.5));
        assert_eq!(s.tool_line_width(1), 0.75);
        let plan = super::plan(&s, &across(layers(20, &[0, 1])), 0).unwrap();
        // The structure, and the widest ramming line (the 0.6's, 1.2 mm).
        assert_eq!((plan.line_width, plan.nozzle_change_width), (0.5, 1.2));
        let gaps = plan.gaps[&100];
        for change in &plan.layers[1].changes {
            let own = s.tool_line_width(change.new);
            // The prime laid at the new filament's width, in whole rows of
            // the block's gap moved by that width's difference.
            let length = volume_to_length(change.wipe_volume, own, 0.2);
            assert!((change.wipe_length - length).abs() < 1e-3, "{change:?}");
            let rows = (length / (60.0 - 1.0)).ceil();
            let wipe = change.required_depth - change.nozzle_change_depth;
            let gap = gaps.0 + (own - 0.5);
            assert!(
                (wipe - rows * gap * plan.extra_spacing).abs() < 1e-3,
                "{change:?}"
            );
            // The ramming box between the outgoing filament's own lines.
            let nc = nozzle_change_width(s.nozzle_of(change.old));
            let across = 60.0 - (nc + s.tool_line_width(change.old));
            let lines = (change.nozzle_change_length / across).ceil();
            let ramming_gap = gaps.1 + (nc - 1.2);
            assert!(
                (change.nozzle_change_depth - lines * ramming_gap * plan.extra_spacing).abs()
                    < 1e-3,
                "{change:?}"
            );
        }
        // The first layer is solid: its rows are each filament's own width.
        for change in &plan.layers[0].changes {
            let own = s.tool_line_width(change.new);
            let wipe = change.required_depth - change.nozzle_change_depth;
            assert!(
                (change.wipe_length - wipe / own * 59.0).abs() < 1e-2,
                "{change:?}"
            );
        }
        // `wipe_tower_filament` gives the structure its filament's width,
        // and `prime_tower_line_width` is every filament's.
        let forced = settings(
            &H2D_TWO
                .replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.6"]"#)
                .replace(
                    r#""initial_layer_speed""#,
                    r#""wipe_tower_filament": "2", "initial_layer_speed""#,
                ),
        );
        assert_eq!(forced.line_width, 0.75);
        let set = settings(
            &H2D_TWO
                .replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.6"]"#)
                .replace(
                    r#""initial_layer_speed""#,
                    r#""prime_tower_line_width": "0.6", "initial_layer_speed""#,
                ),
        );
        assert_eq!((set.line_width, set.tool_line_width(1)), (0.6, 0.6));
        // Filament 1 on the 0.6: the structure is still the finest nozzle's.
        let swapped = settings(
            &H2D_TWO
                .replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.6"]"#)
                .replace(
                    r#""filament_map": ["1", "2"]"#,
                    r#""filament_map": ["2", "1"]"#,
                ),
        );
        assert_eq!(
            (swapped.tool_line_width(0), swapped.line_width),
            (0.75, 0.5)
        );
    }

    #[test]
    fn with_sparse_layers_left_out_the_tower_starts_at_its_first_change() {
        let s = settings(
            r#"{"prime_tower_width": "35", "filament_type": ["PLA", "PLA"],
                "filament_diameter": ["1.75", "1.75"], "wipe_tower_no_sparse_layers": "1"}"#,
        );
        let mut input = layers(6, &[0, 1]);
        for layer in [0, 2, 3] {
            input[layer].changes.clear();
        }
        let plan = super::plan(&s, &input, 0).unwrap();
        assert_eq!(plan.first_layer, 1);
        assert!(!plan.laid(0) && plan.laid(1) && !plan.laid(2) && plan.laid(4));
        // Layers 1, 4 and 5 are laid, the tower 0.6 mm tall.
        let (count, top) = plan.laid_layers();
        assert_eq!(count, 3);
        assert!((top - 0.6).abs() < 1e-6);
        // The brim steps in a loop per layer laid.
        assert_eq!(plan.brim_loops(1), 7);
        assert_eq!(plan.brim_loops(4), 5);
    }

    #[test]
    fn footprint_estimates() {
        let pla = PurgeEstimate {
            prime_volume: 45.0,
            category: 100,
            ..PurgeEstimate::default()
        };
        // Four filaments in one category: three purges a layer at worst.
        let four = estimate_tower_blocks_depth(&[pla; 4], 35.0, 0.2, 0.4, 1.5, 0.0, 6.2);
        assert!((four - 34.25).abs() < 1e-4, "{four}");
        // With a support filament of its own block, every purge counts.
        let support = PurgeEstimate {
            category: 702,
            ..pla
        };
        let mixed =
            estimate_tower_blocks_depth(&[pla, pla, support, pla], 35.0, 0.2, 0.4, 1.5, 0.0, 6.2);
        assert!((mixed - 45.5).abs() < 1e-4, "{mixed}");
        // A ribbed tower of two: 20.5 wide, 20 deep, ribs 8 wide.
        let side =
            estimate_rib_tower_bbox_side(&[pla, pla], 35.0, 0.2, 0.4, 1.5, 8.0, 0.0, 4.0, 0.0);
        assert!(side > 20.5 && side < 30.0, "{side}");
        assert!((estimate_brim_real_width(3.0, 0.4, 0.2, 0.0) - 3.428).abs() < 1e-3);
    }
}
