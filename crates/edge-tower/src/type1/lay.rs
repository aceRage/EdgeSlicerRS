//! How the Type 1 tower is laid, layer by layer (WipeTower.cpp `generate`,
//! one nozzle): the outer wall and brim (`finish_layer_new`,
//! `print_outer_wall`), each tool change's purge (`tool_change_new`,
//! `get_next_pos`, `toolchange_wipe_new`), the rest of each block
//! (`finish_block`, `finish_block_solid`, `grid_fill`), the thick bridge
//! flow over a sparse layer (`get_floating_area`,
//! `need_thick_bridge_flow`), and how the parts of one visit are joined
//! (`merge_tcr`). In slabs ([`super::merge`]) each of these is as high as
//! its own slab, and as wide as its nozzle lays (`m_multi_diameter_print`).
//! Written as the reference's writer writes it
//! ([`super::writer`]), in the tower's frame.

use std::f32::consts::PI;

use edge_clip::Join;
use edge_gcode::Cools;
use edge_geom::{ExPolygon, Polygon};

use super::gaps::{GapPoint, cut_wall_gaps};
use super::merge::{LANE, Slabs, Tower};
use super::plan::{
    Block, Box2, Change, LayerType, Plan, PlanError, nozzle_change_width, valid_last_layer,
    wall_filament, wall_filament_on,
};
use super::scrape::{self, Walls};
use super::settings::{Settings, WIDTH_TO_NOZZLE};
use super::writer::{V2, Writer, fixed, scaled};
use crate::interface;
use edge_extrusion::tower_marks::{
    LAST_LOOP, PACE_END, PACE_START, SCRAPE_LOW, SCRAPE_TOP, SCRAPED,
};

const EPSILON: f32 = 1e-4;
const WT_EPSILON: f32 = 1e-3;
/// The furthest apart the lines across unused depth are (`m_bridging`).
const BRIDGING: f32 = 10.0;
/// How fast a contact change and a contact block are laid, in mm/min
/// (`m_contact_speed`).
const CONTACT_SPEED: f32 = 20.0 * 60.0;

/// What the tower lays in one visit (`ToolChangeResult`), in the tower's
/// frame with the rib offset applied.
#[derive(Clone, Debug, Default)]
pub struct Visit {
    pub gcode: String,
    pub start_pos: V2,
    pub end_pos: V2,
    pub initial_tool: usize,
    pub new_tool: usize,
    pub print_z: f32,
    pub layer_height: f32,
    pub is_tool_change: bool,
    /// Where the purge of a tool change starts (`tool_change_start_pos`).
    pub tool_change_start_pos: V2,
    pub wipe_path: Vec<V2>,
    /// The filament its lines take, in mm for each mm.
    pub flow: f32,
    /// What the change G-code flushes, in mm³.
    pub purge_volume: f32,
    /// The change G-code may cool the nozzle before the tower: the tower
    /// heats it back up (`reheats_after_cooling`).
    pub reheats_after_cooling: bool,
    pub is_contact: bool,
    pub is_finish_first: bool,
    /// Onto another nozzle: the outgoing filament's ramming, laid before
    /// the change (`nozzle_change_result`).
    pub nozzle_change: Option<NozzleVisit>,
    /// The nozzle scrapes on the tower's side before the purge
    /// (`side_scrape`): how high that goes, in place of [`SCRAPE_LOW`] and
    /// [`SCRAPE_TOP`] in its lines. The filament is pushed on again after it,
    /// at [`SCRAPED`].
    pub scrape: Option<super::ScrapeHeight>,
    /// The nozzle comes down outside the wall and lays a thin line in to
    /// where the purge starts (`entry_run_in`).
    pub run_in: Option<RunIn>,
    /// The filament pushed out standing still that counts as used, in mm.
    pub primed: f32,
}

/// The way in from outside the tower after a change of nozzle, in the
/// tower's frame, and the filament laid on it, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunIn {
    pub start: V2,
    pub end: V2,
    pub e: f32,
}

/// The ramming of the filament put away before a change onto another
/// nozzle (`NozzleChangeResult`), in the tower's frame with the rib
/// offset applied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleVisit {
    pub gcode: String,
    pub start_pos: V2,
    pub end_pos: V2,
    pub wipe_path: Vec<V2>,
    /// The two nozzles are on different extruders.
    pub extruder_change: bool,
    /// It rams nothing and only cools the nozzle, on a printer whose rack
    /// hotends count as extruders.
    pub cools: Option<Cools>,
}

/// `is_valid_gcode`: a line that is neither empty nor a comment.
fn has_moves(gcode: &str) -> bool {
    gcode.split('\n').any(|line| {
        let line = line.trim_matches(' ');
        !line.is_empty() && !line.starts_with(';')
    })
}

impl Visit {
    /// Whether anything is laid.
    fn lays(&self) -> bool {
        self.gcode.lines().any(|line| {
            let code = line.split(';').next().unwrap_or("");
            matches!(code.split(' ').next(), Some("G1" | "G2" | "G3"))
                && code.contains(" E")
                && !code.contains(" E-")
        })
    }
}

#[derive(Clone, Debug)]
struct BlockState {
    cur_depth: f32,
    finish_depth: Vec<f32>,
    last_filament_change: Option<usize>,
    /// The filament last rammed in it on the layer
    /// (`last_nozzle_change_id`).
    last_nozzle_change: Option<usize>,
}

/// How wide and high a part of the tower is laid, and the filament that
/// takes.
#[derive(Clone, Copy)]
struct Line {
    pw: f32,
    height: f32,
    flow: f32,
    /// The wall and the sparse fill of a slab are no wider than their nozzle
    /// lays well, on the lines' places (`capped_wall_grid_width`): that width
    /// and its flow.
    capped: Option<(f32, f32)>,
}

impl Line {
    /// Its lines as narrow as that, until [`Self::widen`].
    fn narrow(&self, writer: &mut Writer) {
        if let Some((width, flow)) = self.capped {
            writer.set_flow(flow).change_line_width(width);
        }
    }

    fn widen(&self, writer: &mut Writer) {
        if self.capped.is_some() {
            writer.set_flow(self.flow).change_line_width(self.pw);
        }
    }
}

struct Layer<'a> {
    plan: &'a Plan,
    settings: &'a Settings,
    blocks: Vec<BlockState>,
    current_tool: usize,
    left_to_right: bool,
    /// The corner the change being laid starts its purge at
    /// (`entry_phase`): [`super::plan::Change::phase`].
    phase: usize,
    tool_changes: usize,
    layer_changes: usize,
    /// The layer being laid, its top, thickness and flow.
    index: usize,
    z: f32,
    height: f32,
    flow: f32,
    y_shift: f32,
    cur_block: Option<usize>,
    max_e_speed: Vec<f32>,
    /// What a scrape on the tower's side goes by.
    walls: Walls,
}

/// The rectangle through two corners (`generate_rectange_polygon`).
fn box_polygon(area: &Box2) -> Polygon {
    Polygon {
        points: vec![
            scaled((area.left, area.bottom)),
            scaled((area.right, area.bottom)),
            scaled((area.right, area.top)),
            scaled((area.left, area.top)),
        ],
    }
}

impl Layer<'_> {
    fn pw(&self) -> f32 {
        self.plan.line_width
    }

    fn width(&self) -> f32 {
        self.plan.width
    }

    fn depth(&self) -> f32 {
        self.plan.depth
    }

    /// `extrusion_flow`: the tower line's cross-section over filament 1's.
    fn flow_at(&self, height: f32) -> f32 {
        let area = self.settings.filaments.first().map_or(1.0, |f| f.area);
        height * (self.pw() - height * (1.0 - PI / 4.0)) / area
    }

    /// The width `tool` lays its purge at (`tool_line_width`).
    fn tool_pw(&self, tool: usize) -> f32 {
        self.settings.tool_line_width(tool)
    }

    /// `tool_extrusion_flow`: the flow of `tool`'s own width at `height`,
    /// exactly `flow` (the structure's at that height) where that width is
    /// the structure's.
    fn tool_flow_at(&self, tool: usize, height: f32, flow: f32) -> f32 {
        let width = self.tool_pw(tool);
        if width == self.pw() {
            return flow;
        }
        let area = self.settings.filaments.first().map_or(1.0, |f| f.area);
        height * (width - height * (1.0 - PI / 4.0)) / area
    }

    /// Each nozzle lays at its own width (`m_multi_diameter_print`).
    fn by_nozzle(&self) -> bool {
        self.settings.slabs.is_some()
    }

    /// What `tool` prints of the tower at `height`: at the structure's
    /// width, in slabs at its own.
    fn line(&self, tool: usize, height: f32) -> Line {
        let flow = self.flow_at(height);
        if !self.by_nozzle() {
            return Line {
                pw: self.pw(),
                height,
                flow,
                capped: None,
            };
        }
        let area = self.settings.filaments.first().map_or(1.0, |f| f.area);
        let pw = self.tool_pw(tool);
        let most = self.settings.nozzle_of(tool) * WIDTH_TO_NOZZLE;
        let capped = (most > 0.0 && most + WT_EPSILON < pw)
            .then(|| (most, height * (most - height * (1.0 - PI / 4.0)) / area));
        Line {
            pw,
            height,
            flow: self.tool_flow_at(tool, height, flow),
            capped,
        }
    }

    /// How high `filament` lays on this layer (`slab_height_for`).
    fn slab(&self, filament: usize) -> f32 {
        (self.plan.merged).height(self.settings, filament, self.index, self.height)
    }

    fn is_first_layer(&self) -> bool {
        self.on_bed(self.height)
    }

    /// Whether what is laid `height` high stands on the bed
    /// (`is_first_layer_for_slab`).
    fn on_bed(&self, height: f32) -> bool {
        self.plan.on_bed(self.index, height)
    }

    /// The block a filament lays into, on this layer (`get_block_key`).
    fn key(&self, filament: usize) -> i32 {
        self.plan.merged.key(self.settings, filament, self.index)
    }

    fn block_of(&self, filament: usize) -> Option<usize> {
        let key = self.key(filament);
        self.plan.blocks.iter().position(|b| b.key == key)
    }

    /// `calc_tower_feedrate` at the flow what goes so fast is laid with, one
    /// nozzle.
    fn tower_feedrate(&self, tool: usize, first_layer: bool, flow: f32) -> f32 {
        let max = self.settings.max_speed;
        if first_layer {
            return (self.settings.first_layer_speed * 60.0).min(max);
        }
        let e = self.max_e_speed.get(tool).copied().unwrap_or(f32::MAX);
        // Without a flow limit only the tower's own speed is left; what the
        // machine's axes can do is none to purge at (WipeTower.cpp,
        // aceRage/EdgeSlicer#1800).
        if e == f32::MAX {
            return match self.settings.hotend_as_extruder {
                true => max.min(self.settings.machine_max_speed),
                false => max,
            };
        }
        if self.settings.hotend_as_extruder {
            return (60.0 * e / flow * self.settings.feedrate_factor(tool))
                .min(self.settings.machine_max_speed);
        }
        (60.0 * e / flow).min(max)
    }

    /// The same for what is printed of the tower and not purged, which goes
    /// no faster than `tool` is printed (`print_feedrate`).
    fn print_feedrate(&self, tool: usize, first_layer: bool, flow: f32) -> f32 {
        self.printed(tool, self.tower_feedrate(tool, first_layer, flow))
    }

    /// `feedrate` held to that (`cap_print_feedrate`).
    fn printed(&self, tool: usize, feedrate: f32) -> f32 {
        let own = self.settings.filaments.get(tool);
        feedrate.min(own.map_or(f32::MAX, |own| own.fastest))
    }

    /// How fast each filament is fed at most on a layer of this height
    /// (`max_e_speed_at`).
    fn most_fed(&self, height: f32) -> Vec<f32> {
        let area = self.settings.filaments.first().map_or(1.0, |f| f.area);
        (self.max_e_speed.iter())
            .zip(&self.settings.filaments)
            .map(|(most, own)| {
                let table = own.flow_table.at(f64::from(height));
                table.map_or(*most, |flow| most.min(flow as f32 / area))
            })
            .collect()
    }

    fn writer(&self, height: f32, flow: f32, tool: usize) -> Writer {
        self.writer_of(self.pw(), height, flow, tool)
    }

    fn writer_of(&self, width: f32, height: f32, flow: f32, tool: usize) -> Writer {
        Writer::new(
            height,
            width,
            flow,
            tool,
            self.plan.rib_offset,
            self.settings.arc_fitting,
            self.y_shift,
            self.most_fed(height),
        )
    }

    fn laid(&self, layer: usize) -> bool {
        layer < self.plan.layers.len()
            && (!self.plan.skip_sparse || !self.plan.layers[layer].changes.is_empty())
    }

    /// `get_floating_area`: the part of the current block the layer below
    /// left sparse.
    fn floating_area(&self) -> Option<(f32, f32)> {
        if self.plan.merged.active {
            // On what the block itself was last laid with.
            let block = self.cur_block?;
            let planned = &self.plan.blocks[block];
            let below = (0..self.index).rev().find(|layer| {
                !self.plan.merged.is_skipped(*layer)
                    && (self.plan.merged.purges[*layer].contains_key(&planned.key)
                        || !planned.reserved[*layer]
                            && planned.layer_depths[*layer] > 2.0 * self.pw())
            })?;
            let end = planned.start_depth + planned.layer_depths[self.index] - self.pw();
            return Some((self.blocks[block].finish_depth[below], end));
        }
        if self.index <= 1 {
            return None;
        }
        let block = self.cur_block?;
        let mut below = self.index - 1;
        while below > 0 && !self.laid(below) {
            below -= 1;
        }
        if below <= self.plan.first_layer || !self.laid(below) {
            return None;
        }
        let planned = &self.plan.blocks[block];
        let end = planned.start_depth + planned.depth - self.pw();
        let start = self.blocks[block].finish_depth[below];
        Some((start, end))
    }

    /// `need_thick_bridge_flow`: a line at `y` over the open part of the
    /// layer below is laid as thick as a 0.2 mm layer's.
    fn needs_bridge_flow(&self, y: f32, height: f32) -> bool {
        if height >= 0.2 {
            return false;
        }
        self.floating_area()
            .is_some_and(|(start, end)| y > start && y < end)
    }

    /// `next_layer_purges_into`: or rams, on the way to another nozzle.
    fn next_layer_purges_into(&self, key: i32) -> bool {
        let next = self.index + 1;
        if self.plan.blocks.len() < 2 || next >= self.plan.layers.len() {
            return false;
        }
        let is = |filament: usize| self.plan.merged.key(self.settings, filament, next) == key;
        self.plan.layers[next].changes.iter().any(|change| {
            let rams =
                change.nozzle_change.is_some() && f64::from(change.nozzle_change_depth) > 1e-4;
            is(change.new) || (rams && is(change.old))
        })
    }

    /// `block_row_pitch`: in slabs the block's own nozzle's.
    fn block_row_pitch(&self, key: i32) -> f32 {
        let group = if self.by_nozzle() { key & !LANE } else { key };
        let mut gap = self.plan.gaps.get(&group).map_or(self.pw(), |gap| gap.0);
        if self.by_nozzle()
            && let Some(own) = (0..self.settings.filaments.len())
                .find(|filament| self.settings.group_key(*filament) == group)
        {
            gap += self.tool_pw(own) - self.pw();
        }
        self.plan.layers[self.index].extra_spacing * gap
    }

    /// `grid_fill`: rows on the block's purge lattice, strictly inside.
    fn grid_fill(&self, writer: &mut Writer, fill: &Box2, origin: f32, row: f32, f: f32) {
        let row = if row < self.pw() - WT_EPSILON {
            self.pw()
        } else {
            row
        };
        let mut y = origin + ((fill.bottom - origin) / row - 1e-4).ceil() * row;
        if y < fill.bottom + WT_EPSILON {
            y += row;
        }
        let (xl, xr) = (fill.left, fill.right);
        let mut left_to_right = (writer.x() - xl).abs() <= (writer.x() - xr).abs();
        while y < fill.top - WT_EPSILON {
            writer.travel((if left_to_right { xl } else { xr }, y), 0.0);
            writer.extrude((if left_to_right { xr } else { xl }, y), f);
            left_to_right = !left_to_right;
            y += row;
        }
    }

    /// Whether the next layer has a change to or from a soluble filament,
    /// or this is the first layer: the fill is solid then.
    fn solid_infill(&self, first_layer: bool) -> bool {
        let soluble = |f: usize| self.settings.filaments.get(f).is_some_and(|f| f.is_soluble);
        let next = self.plan.layers.get(self.index + 1).is_some_and(|next| {
            next.changes
                .iter()
                .any(|change| soluble(change.new) || soluble(change.old))
        });
        next || first_layer
    }

    /// The rectangle round a fill box (`rectangle_fill_box` with the wipe
    /// path), and its wipe.
    fn fill_rectangle(
        &self,
        writer: &mut Writer,
        fill: &Box2,
        line: &Line,
        tool: usize,
        f: f32,
        wipe: &mut Vec<V2>,
    ) {
        let width = fill.right - fill.left;
        let height = fill.top - fill.bottom;
        if height > line.pw - 1e-3 {
            // In slabs this is of the slab's own height and width, where the
            // reference goes by the layer's and the structure's.
            let bridge = self
                .needs_bridge_flow(fill.bottom, line.height)
                .then(|| self.line(tool, 0.2).flow);
            writer.rectangle_fill_box((fill.left, fill.bottom), width, height, f, bridge);
            let corners = [
                (fill.left, fill.bottom),
                (fill.right, fill.bottom),
                (fill.right, fill.top),
                (fill.left, fill.top),
            ];
            let at = writer.pos();
            let target = if at == corners[0] {
                corners[1]
            } else if at == corners[1] {
                corners[2]
            } else if at == corners[2] {
                corners[3]
            } else {
                corners[0]
            };
            wipe.push(at);
            wipe.push(target);
        } else if height > 1e-3 {
            let (ld, rd) = ((fill.left, fill.bottom), (fill.right, fill.bottom));
            let d = |p: V2| {
                let (dx, dy) = (writer.x() - p.0, writer.y() - p.1);
                dx * dx + dy * dy
            };
            let from_left = d(ld) <= d(rd);
            writer.travel(if from_left { ld } else { rd }, 0.0);
            writer.extrude(if from_left { rd } else { ld }, f);
            wipe.push(writer.pos());
            wipe.push(if from_left { ld } else { rd });
        }
    }

    /// The fill of a box: solid on the first layer or under a soluble
    /// filament, rows on the purge grid where the next layer purges into
    /// the block, else sparse lines `BRIDGING` apart with an inverse U.
    #[allow(clippy::too_many_arguments)]
    fn fill(
        &self,
        writer: &mut Writer,
        fill: &Box2,
        line: &Line,
        f: f32,
        first_layer: bool,
        grid: Option<(f32, f32)>,
        wipe: &mut Vec<V2>,
    ) {
        let pw = line.pw;
        let dy = fill.top - fill.bottom - pw;
        let mut left = fill.left + 2.0 * pw;
        let mut right = fill.right - 2.0 * pw;
        if dy <= pw {
            return;
        }
        writer.travel((fill.left + pw * 2.0, fill.bottom), 0.0);
        writer.append(";--------------------\n; CP EMPTY GRID START\n");
        writer.comment_with_value(" layer #", self.layer_changes + 1);
        let solid = self.solid_infill(first_layer);
        if let Some((origin, row)) = grid.filter(|_| !solid) {
            // Another nozzle than the block's own lays its rows no wider than
            // they are apart.
            let narrow = self.by_nozzle() && row + WT_EPSILON < pw;
            if narrow {
                let width = row.max(self.pw());
                let area = self.settings.filaments.first().map_or(1.0, |f| f.area);
                let flow = line.height * (width - line.height * (1.0 - PI / 4.0)) / area;
                writer.set_flow(flow).change_line_width(width);
            }
            self.grid_fill(writer, fill, origin, row, f);
            if narrow {
                writer.set_flow(line.flow).change_line_width(pw);
            }
        } else if solid {
            let mut sparse_factor = 1.5f32;
            if first_layer {
                left -= pw;
                right += pw;
                sparse_factor = 1.0;
            }
            let mut y = fill.bottom + pw;
            let n = (dy / (pw * sparse_factor)) as i32;
            let spacing = (dy - pw) / (n - 1) as f32;
            for i in 0..n {
                let x = writer.x();
                writer.extrude((x, y), f);
                writer.extrude((if i % 2 == 1 { left } else { right }, y), 0.0);
                y += spacing;
            }
            let x = writer.x();
            writer.extrude((x, fill.top), 0.0);
        } else {
            line.narrow(writer);
            writer.extrude((fill.left + pw * 2.0, fill.top), f);
            let n = 1 + ((right - left) / BRIDGING) as i32;
            let dx = (right - left) / n as f32;
            for i in 1..=n {
                let x = left + dx * i as f32;
                let y = writer.y();
                writer.travel((x, y), 0.0);
                writer.extrude((x, if i % 2 == 1 { fill.bottom } else { fill.top }), 0.0);
            }
            line.widen(writer);
            wipe.clear();
            wipe.push(writer.pos());
            wipe.push((
                left + dx * n as f32,
                if n % 2 == 1 { fill.top } else { fill.bottom },
            ));
        }
        writer.append("; CP EMPTY GRID END\n;------------------\n\n\n\n\n\n\n");
    }

    /// The layer's outer wall polygon round `area` (`print_outer_wall`
    /// without laying it).
    fn wall_polygon(&self, area: &Box2) -> Result<Polygon, PlanError> {
        Ok(match &self.plan.ribs {
            Some(ribs) => {
                let ring = self.plan.rib_wall(ribs, area, self.y_shift, self.z)?;
                Polygon {
                    points: ring
                        .iter()
                        .map(|(x, y)| edge_geom::Point2::from_mm(*x, *y))
                        .collect(),
                }
            }
            None => box_polygon(area),
        })
    }

    fn gaps(&self, points: &[V2]) -> Vec<GapPoint> {
        (points.iter())
            .map(|p| GapPoint {
                pos: *p,
                is_left: p.0 < self.width() / 2.0,
            })
            .collect()
    }

    /// `print_outer_wall`: the wall, left open where purges come in.
    fn print_outer_wall(
        &self,
        writer: &mut Writer,
        area: &Box2,
        f: f32,
        extrude: bool,
    ) -> Result<Polygon, PlanError> {
        let wall = self.wall_polygon(area)?;
        if !extrude {
            return Ok(wall);
        }
        let mut gaps = self.gaps(&self.plan.skip_points[self.index]);
        for gap in self.gaps(&self.plan.run_in_gaps[self.index]) {
            let near = |own: &GapPoint| {
                let (x, y) = (own.pos.0 - gap.pos.0, own.pos.1 - gap.pos.1);
                x * x + y * y < 1e-6
            };
            if !gaps.iter().any(near) {
                gaps.push(gap);
            }
        }
        let ribbed = self.plan.ribs.is_some();
        if gaps.is_empty() {
            if ribbed {
                writer.polygon(&wall, f, false);
            } else {
                writer.rectangle(
                    (area.left, area.bottom),
                    area.right - area.left,
                    area.top - area.bottom,
                    f,
                );
            }
        } else {
            let own =
                &self.settings.filaments[self.current_tool.min(self.settings.filaments.len() - 1)];
            let pieces = cut_wall_gaps(&wall, &gaps, 2.5 * self.pw());
            writer.gap_wall(
                &pieces,
                f,
                own.retract_length,
                own.retract_speed * 60.0,
                ribbed,
            );
        }
        Ok(wall)
    }

    /// `finish_layer_new`, one nozzle: the outer wall and brim, and on a
    /// layer with no change the fill of every block.
    fn finish_layer(
        &mut self,
        extrude_perimeter: bool,
        extrude_fill: bool,
        extrude_fill_wall: bool,
    ) -> Result<Visit, PlanError> {
        let old_tool = self.current_tool;
        let own = self.line(old_tool, self.height);
        let pw = own.pw;
        let mut writer = self.writer_of(pw, self.height, own.flow, old_tool);
        writer.append("; WIPE_TOWER_START\n");
        let first_layer = self.is_first_layer();
        let feedrate = self.print_feedrate(old_tool, first_layer, own.flow);
        let planned = &self.plan.layers[self.index];
        let mut wipe = Vec::new();
        let multi_block = self.plan.blocks.len() > 1 && (extrude_fill_wall || extrude_fill);
        let mut fills: Vec<(Box2, Option<(i32, f32)>)> = Vec::new();
        if multi_block {
            // A block left for a slab above is not filled.
            for block in (self.plan.blocks.iter()).filter(|block| !block.reserved[self.index]) {
                let height = block.layer_depths[self.index] - 2.0 * pw;
                if height <= WT_EPSILON {
                    continue;
                }
                fills.push((
                    Box2::new(pw, block.start_depth + pw, self.width() - 2.0 * pw, height),
                    Some((block.key, block.start_depth)),
                ));
            }
        }
        let left_empty = self.plan.merged.active
            && match &self.plan.blocks[..] {
                [block] => block.reserved[self.index],
                _ => multi_block,
            };
        if fills.is_empty() && !left_empty {
            let depth = if self.plan.blocks.len() == 1 {
                planned.depth - 2.0 * pw
            } else {
                self.depth() - 2.0 * pw
            };
            fills.push((Box2::new(pw, pw, self.width() - 2.0 * pw, depth), None));
        }
        let first = fills.first().map(|(first, _)| *first);
        writer.set_initial_position(
            match first {
                Some(first) if self.left_to_right => (first.right, first.top),
                Some(first) => (first.left, first.top),
                None => (pw, pw),
            },
            self.width(),
            self.depth(),
        );
        let solid = self.solid_infill(first_layer);
        for (index, (fill, block)) in fills.iter().enumerate() {
            let grid = block
                .filter(|(key, _)| !solid && self.next_layer_purges_into(*key))
                .map(|(key, origin)| (origin, self.block_row_pitch(key)));
            if index > 0 {
                writer.travel(
                    if self.left_to_right {
                        (fill.right, fill.top)
                    } else {
                        (fill.left, fill.top)
                    },
                    0.0,
                );
            }
            if extrude_fill_wall && fill.top - fill.bottom > WT_EPSILON {
                if !first_layer {
                    own.narrow(&mut writer);
                }
                self.fill_rectangle(&mut writer, fill, &own, old_tool, feedrate, &mut wipe);
                if !first_layer {
                    own.widen(&mut writer);
                }
            }
            if extrude_fill {
                self.fill(
                    &mut writer,
                    fill,
                    &own,
                    feedrate,
                    first_layer,
                    grid,
                    &mut wipe,
                );
            }
        }
        // The wall: a single block narrows with the layer.
        let depth = if self.plan.blocks.len() == 1 && !self.plan.unshrunk {
            planned.depth + self.pw()
        } else {
            self.depth()
        };
        let mut area = self
            .plan
            .align_perimeter(Box2::new(0.0, 0.0, self.width(), depth), self.y_shift);
        // In slabs the wall is as high as its own, and one that goes down to
        // the bed is laid as the first layer is.
        let wall_height = match self.by_nozzle() {
            true => self.plan.wall_height(self.index),
            false => self.height,
        };
        let wall = self.line(old_tool, wall_height);
        let on_bed = self.on_bed(wall_height);
        let feedrate = self.print_feedrate(old_tool, on_bed, wall.flow);
        writer.set_flow(wall.flow);
        if extrude_perimeter && (wall_height - self.height).abs() > WT_EPSILON {
            writer.height_tag(wall_height);
        }
        let narrow = wall.capped.filter(|_| extrude_perimeter && !on_bed);
        if narrow.is_some() {
            wall.narrow(&mut writer);
        }
        let mut outer = self.print_outer_wall(&mut writer, &area, feedrate, extrude_perimeter)?;
        if narrow.is_some() {
            wall.widen(&mut writer);
        }
        if extrude_perimeter {
            self.walls.record(self.z, self.y_shift, &outer);
            // What the scrape pushes against holds to the bed everywhere.
            if on_bed && self.settings.side_scrape.is_some() {
                let bands: Vec<(f32, f32)> = if self.plan.blocks.len() > 1 {
                    (self.plan.blocks.iter())
                        .map(|block| {
                            let depth = block.layer_depths[self.index];
                            (block.start_depth, block.start_depth + depth - self.pw())
                        })
                        .collect()
                } else {
                    fills
                        .iter()
                        .map(|(fill, _)| (fill.bottom, fill.top))
                        .collect()
                };
                self.fill_voids(&mut writer, &outer, &bands, &wall, feedrate)?;
            }
        }
        let whole = pw - wall_height * (1.0 - PI / 4.0);
        // The first loop stays against a wall narrower than the loops.
        let nearer = narrow.map_or(0.0, |(width, _)| 0.5 * (pw - width));
        let spacings = |nth: i32| if nth == 0 { whole - nearer } else { whole };
        let loops = self.plan.brim_loops(self.index);
        // The loops above the first layer are open where a run-in crosses
        // them (`print_loop`).
        let run_ins = self.gaps(&self.plan.run_in_gaps[self.index]);
        let open = 2.5 * self.pw();
        if loops > 0 && self.plan.ribs.is_some() {
            for spacing in (0..loops).map(spacings) {
                // Grown as ClipperLib grows it for the reference
                // (`clipper_one_offset`), else as Clipper2 does.
                // `scaled(spacing)`: a single over the scaling factor,
                // truncated, handed on as the offset.
                let delta = (spacing / 1e-6f32) as i64 as f64;
                let next = match crate::clipper_one_offset(&outer.points, delta, 3.0) {
                    Some(points) => Polygon { points },
                    None => {
                        let grown = edge_clip::offset(
                            &[ExPolygon {
                                contour: without_short_edges(&outer, spacing),
                                holes: Vec::new(),
                            }],
                            edge_geom::scaled(f64::from(spacing)),
                            Join::MITER,
                        )?;
                        let Some(next) = grown.into_iter().next() else {
                            break;
                        };
                        next.contour
                    }
                };
                outer = next;
                if run_ins.is_empty() {
                    writer.polygon(&outer, feedrate, true);
                } else {
                    writer.wall_pieces(&cut_wall_gaps(&outer, &run_ins, open), feedrate);
                }
                self.walls.record(self.z, self.y_shift, &outer);
            }
        } else if loops > 0 {
            for spacing in (0..loops).map(spacings) {
                area = Box2 {
                    left: area.left - spacing,
                    bottom: area.bottom - spacing,
                    right: area.right + spacing,
                    top: area.top + spacing,
                };
                if run_ins.is_empty() {
                    writer.rectangle(
                        (area.left, area.bottom),
                        area.right - area.left,
                        area.top - area.bottom,
                        feedrate,
                    );
                } else {
                    let pieces = cut_wall_gaps(&box_polygon(&area), &run_ins, open);
                    writer.wall_pieces(&pieces, feedrate);
                }
                self.walls.record(self.z, self.y_shift, &box_polygon(&area));
            }
        }
        if self.plan.ribs.is_some() && (extrude_perimeter || loops > 0) {
            let reach = self.settings.filaments
                [self.current_tool.min(self.settings.filaments.len() - 1)]
            .wipe_distance;
            writer.add_wipe_path(&outer, f64::from(reach));
        } else {
            let corners = [
                (area.left, area.bottom),
                (area.right, area.bottom),
                (area.right, area.top),
                (area.left, area.top),
            ];
            let at = writer.pos();
            let mut target = if at == corners[0] {
                corners[1]
            } else if at == corners[1] {
                corners[2]
            } else if at == corners[2] {
                corners[3]
            } else {
                corners[0]
            };
            if wipe.len() == 2 && wipe[0] == at {
                target = wipe[1];
            }
            writer.add_wipe_point(at).add_wipe_point(target);
        }
        writer.append("; WIPE_TOWER_END\n");
        Ok(Visit {
            layer_height: wall_height,
            ..self.visit(writer, old_tool, true, false, 0.0, false)
        })
    }

    /// `fill_first_layer_voids`: loops, one in another, in what the first
    /// layer's wall goes round and no purge fills.
    fn fill_voids(
        &self,
        writer: &mut Writer,
        wall: &Polygon,
        bands: &[(f32, f32)],
        line: &Line,
        f: f32,
    ) -> Result<(), PlanError> {
        let pw = self.pw();
        // As far apart as its own lines go, where the reference in slabs
        // still goes by the structure's.
        let step = line.pw - line.height * (1.0 - PI / 4.0);
        if step <= EPSILON {
            return Ok(());
        }
        // The purges, with their lines' room about them.
        let purged: Vec<ExPolygon> = (bands.iter())
            .filter(|(from, to)| to - from > WT_EPSILON)
            .map(|(from, to)| ExPolygon {
                contour: box_polygon(&Box2 {
                    left: pw - step,
                    bottom: from - step,
                    right: self.width() - pw + step,
                    top: to + step,
                }),
                holes: Vec::new(),
            })
            .collect();
        let inward = -edge_geom::scaled(f64::from(step));
        let whole = ExPolygon {
            contour: wall.clone(),
            holes: Vec::new(),
        };
        let mut voids =
            edge_clip::difference(&edge_clip::offset(&[whole], inward, Join::MITER)?, &purged)?;
        // Less than a line is wide is but a blob.
        let least = f64::from(step) * f64::from(step);
        let drop_small = |regions: &mut Vec<ExPolygon>| {
            let area = |ring: &Polygon| ring.signed_area_mm2().abs();
            regions.retain_mut(|region| {
                region.holes.retain(|hole| area(hole) >= least);
                let holes: f64 = region.holes.iter().map(area).sum();
                area(&region.contour) - holes >= least
            });
        };
        drop_small(&mut voids);
        for _ in 0..200 {
            if voids.is_empty() {
                break;
            }
            for region in &voids {
                writer.polygon(&region.contour, f, false);
                for hole in &region.holes {
                    writer.polygon(hole, f, false);
                }
            }
            voids = edge_clip::offset(&voids, inward, Join::MITER)?;
            drop_small(&mut voids);
        }
        Ok(())
    }

    /// `toolchange_side_scrape`: down beside the tower, up a slope to its
    /// wall, on along that and to the purge's start.
    fn side_scrape(&mut self, writer: &mut Writer, purge: V2) -> Option<scrape::Way> {
        let settings = self.settings.side_scrape.as_ref()?;
        if self.is_first_layer() {
            return None;
        }
        let tower = self.scrape_tower();
        let way = self.walls.scrape(settings, &tower, purge)?;
        let f = settings.speed;
        writer.append(";--------------------\n; CP TOOLCHANGE SIDE SCRAPE\n");
        writer.travel(way.start, f);
        writer.travel_to_height(way.start, SCRAPE_LOW, f);
        writer.travel_to_height(way.at_wall, SCRAPE_TOP, f);
        for to in &way.along {
            writer.travel(*to, f);
        }
        writer.travel(purge, f);
        writer.append(";--------------------\n");
        writer.append(SCRAPED);
        Some(way)
    }

    /// The tower as laid so far, for what goes on beside its wall.
    fn scrape_tower(&self) -> scrape::Tower {
        let (floor, above_base) = self.plan.scrape_floor();
        scrape::Tower {
            width: self.width(),
            depth: self.depth(),
            line: self.pw(),
            z: self.z,
            height: self.height,
            y_shift: self.y_shift,
            floor,
            above_base,
            slabs: self.plan.merged.active,
            planned: self.plan.merged.active || self.settings.stagger,
        }
    }

    /// `only_generate_out_wall`: a smooth timelapse's wall, the tower
    /// laid whole on every layer, by the filament in hand.
    fn only_wall(&mut self, paced: bool) -> Result<Visit, PlanError> {
        let old_tool = self.current_tool;
        let pw = self.pw();
        let mut writer = self.writer(self.height, self.flow, self.current_tool);
        let feedrate = self.print_feedrate(self.current_tool, self.is_first_layer(), self.flow);
        let planned = &self.plan.layers[self.index];
        let used: f32 = planned.changes.iter().map(|c| c.required_depth).sum();
        let fill_y = used + pw;
        let fill = Box2::new(pw, fill_y, self.width() - 2.0 * pw, planned.depth - fill_y);
        writer.set_initial_position(
            if self.left_to_right {
                (fill.right, fill.top)
            } else {
                (fill.left, fill.top)
            },
            self.width(),
            self.depth(),
        );
        writer.append("; WIPE_TOWER_START\n");
        let area = self.plan.align_perimeter(
            Box2::new(0.0, 0.0, self.width(), self.depth()),
            self.y_shift,
        );
        // Followed by loops for the time they take, it is slowed with them.
        if paced {
            writer.append(PACE_START).restate_feedrate();
        }
        let wall = self.print_outer_wall(&mut writer, &area, feedrate, true)?;
        self.walls.record(self.z, self.y_shift, &wall);
        if paced {
            writer.append(PACE_END).restate_feedrate();
        }
        if self.plan.ribs.is_some() {
            let reach = self.settings.filaments
                [self.current_tool.min(self.settings.filaments.len() - 1)]
            .wipe_distance;
            writer.add_wipe_path(&wall, f64::from(reach));
        } else {
            let corners = [
                (area.left, area.bottom),
                (area.right, area.bottom),
                (area.right, area.top),
                (area.left, area.top),
            ];
            let at = writer.pos();
            let target = if at == corners[0] {
                corners[1]
            } else if at == corners[1] {
                corners[2]
            } else if at == corners[2] {
                corners[3]
            } else {
                corners[0]
            };
            writer.add_wipe_point(at).add_wipe_point(target);
        }
        writer.append("; WIPE_TOWER_END\n");
        Ok(self.visit(writer, old_tool, true, false, 0.0, false))
    }

    /// The tower's wall at its full depth, and the loops inside it for the
    /// time they take (`time_tower_wall`, `time_tower_loops`); none where
    /// there are none to lay.
    fn time_loops(&self) -> Result<(Box2, Polygon, Vec<Polygon>), PlanError> {
        let area = self.plan.align_perimeter(
            Box2::new(0.0, 0.0, self.width(), self.depth()),
            self.y_shift,
        );
        let wall = self.wall_polygon(&area)?;
        let loops = match self.settings.time_loops {
            Some(count) => {
                let region = ExPolygon {
                    contour: wall.clone(),
                    holes: Vec::new(),
                };
                crate::time_loops(&region, count, f64::from(self.pw()))?
            }
            None => Vec::new(),
        };
        Ok((area, wall, loops))
    }

    /// A layer of the tower for the time its loops take
    /// (`time_tower_visit`): its wall, where that is not laid already
    /// (`with_wall`), and the loops, all slowed as the layer's time asks but
    /// the last, which goes at what the part's outer walls take. The writer
    /// of the print sets both speeds, between the marks.
    fn time_visit(&mut self, with_wall: bool) -> Result<Visit, PlanError> {
        let old_tool = self.current_tool;
        let pw = self.pw();
        let mut writer = self.writer(self.height, self.flow, self.current_tool);
        let feedrate = self.print_feedrate(self.current_tool, self.is_first_layer(), self.flow);
        let depth = self.plan.layers[self.index].depth;
        let fill = Box2::new(pw, pw, self.width() - 2.0 * pw, depth - pw);
        writer.set_initial_position(
            if self.left_to_right {
                (fill.right, fill.top)
            } else {
                (fill.left, fill.top)
            },
            self.width(),
            self.depth(),
        );
        writer.append("; WIPE_TOWER_START\n");
        let (area, wall, loops) = self.time_loops()?;
        let mut last = None;
        if let Some((end, slowed)) = loops.split_last() {
            if with_wall || !slowed.is_empty() {
                writer.append(PACE_START).restate_feedrate();
                if with_wall {
                    self.print_outer_wall(&mut writer, &area, feedrate, true)?;
                }
                for inside in slowed {
                    writer.polygon(inside, feedrate, false);
                }
                writer.append(PACE_END).restate_feedrate();
            }
            writer.append(LAST_LOOP).restate_feedrate();
            writer.polygon(end, feedrate, false);
            last = Some(end);
        } else if with_wall {
            // No loop fits: the wall is the last.
            writer.append(LAST_LOOP).restate_feedrate();
            self.print_outer_wall(&mut writer, &area, feedrate, true)?;
            last = Some(&wall);
        }
        if let Some(last) = last {
            let reach = self.settings.filaments
                [self.current_tool.min(self.settings.filaments.len() - 1)]
            .wipe_distance;
            writer.add_wipe_path(last, f64::from(reach));
        }
        writer.append("; WIPE_TOWER_END\n");
        Ok(self.visit(writer, old_tool, true, false, 0.0, false))
    }

    /// `construct_tcr`.
    fn visit(
        &self,
        writer: Writer,
        old_tool: usize,
        is_finish: bool,
        is_tool_change: bool,
        purge_volume: f32,
        is_contact: bool,
    ) -> Visit {
        let start_pos = writer.start_rotated();
        Visit {
            start_pos,
            end_pos: writer.pos_rotated(),
            initial_tool: old_tool,
            new_tool: self.current_tool,
            print_z: self.z,
            layer_height: self.height,
            is_tool_change,
            tool_change_start_pos: if is_tool_change {
                start_pos
            } else {
                (0.0, 0.0)
            },
            wipe_path: writer.wipe_path.clone(),
            flow: self.flow,
            purge_volume,
            reheats_after_cooling: false,
            is_contact,
            is_finish_first: is_finish,
            nozzle_change: None,
            scrape: None,
            run_in: None,
            primed: writer.primed,
            gcode: writer.gcode,
        }
    }

    /// `wipe_line_spacing`: the tool's own width on a solid or first
    /// layer, else its block's gap moved by its width's difference from the
    /// structure's (`get_block_gap_width`).
    fn row_spacing(&self, tool: usize, solid: bool) -> f32 {
        let own = self.tool_pw(tool);
        if solid || self.is_first_layer() {
            return own;
        }
        let gap = self
            .plan
            .gaps
            .get(&self.settings.group_key(tool))
            .map_or(own, |gap| gap.0 + (own - self.pw()));
        self.plan.layers[self.index].extra_spacing * gap
    }

    /// `get_next_pos`: the purge's first row, at a corner that goes round
    /// with the layers, or with the block's visits
    /// (`wipe_tower_stagger_toolchange_start`).
    fn next_pos(&self, cleaning: &Box2, wipe_length: f32, tool: usize, solid: bool) -> V2 {
        let (xl, xr) = (cleaning.left, cleaning.right);
        let dy = self.row_spacing(tool, solid);
        let depth = cleaning.top - cleaning.bottom;
        let mut y_offset = (depth - dy).max(0.0);
        if !solid && xr > xl {
            let lines = 1.max((wipe_length / (xr - xl)).ceil() as i32);
            y_offset = ((lines - 1) as f32 * dy).min(y_offset);
        }
        match self.phase {
            0 => (cleaning.left, cleaning.bottom),
            1 => (cleaning.right, cleaning.bottom + y_offset),
            2 => (cleaning.right, cleaning.bottom),
            _ => (cleaning.left, cleaning.bottom + y_offset),
        }
    }

    /// The ramming gap of `filament`'s block (`get_block_gap_width` for a
    /// nozzle change).
    fn ramming_gap(&self, filament: usize) -> f32 {
        let own = nozzle_change_width(self.settings.nozzle_of(filament));
        self.plan
            .gaps
            .get(&self.settings.group_key(filament))
            .map_or(own, |gap| gap.1 + (own - self.plan.nozzle_change_width))
    }

    /// `is_valid_last_layer` on the layer being laid.
    fn valid_last_layer(&self, tool: usize) -> bool {
        valid_last_layer(
            self.settings,
            &self.plan.last_layers,
            tool,
            self.index,
            self.z,
        )
    }

    /// The nozzle a temperature line names for `filament`: its extruder, or
    /// where rack hotends count as extruders the filament. On a toolchanger
    /// that is not Bambu's the tool that prints it, as every other line
    /// there does; the reference names the first toolhead for all of them,
    /// which stands beside the bed then (WipeTower.cpp `reheat_extruder`).
    fn heated(&self, filament: usize) -> String {
        let own = self.settings;
        match own.hotend_as_extruder {
            true => format!("I{filament}"),
            false if !own.bambu && own.nozzles > 1 => format!("T{filament}"),
            false => format!("T{}", own.physical_extruder(filament)),
        }
    }

    /// `heater_off_nozzle_change` and `idle_travel_cooling` (Bambu Studio
    /// 2.9.1's): the hotend put away rams nothing. Its heater is turned off
    /// by the printer or the pre-heating of the file (the marks alone say so
    /// here), or it cools while the head goes over the rows the next
    /// filament is about to purge, as slowly as the cooling takes.
    ///
    /// Not as the reference: the cooling rate is the extruder's. It looks
    /// the list of the extruders up by the hotend's number, and takes 2 °C
    /// a second for every hotend but the first.
    fn cooling(&mut self, old: usize, new: usize, planned: &Change) -> NozzleVisit {
        let (Some(nozzle), Some(own)) = (planned.nozzle_change, self.settings.filaments.get(old))
        else {
            return NozzleVisit::default();
        };
        let extruder_change = nozzle.extruder_change;
        if !own.idle_travel_cooling {
            return NozzleVisit {
                gcode: nozzle.marker(true, old, new) + &nozzle.marker(false, old, new),
                extruder_change,
                cools: Some(Cools::HeaterOff),
                ..NozzleVisit::default()
            };
        }
        let dy = self.row_spacing(new, false);
        let left = self.tool_pw(new);
        let right = self.width() - left;
        let row = right - left;
        let wipe_depth = planned.required_depth - planned.nozzle_change_depth;
        if row <= EPSILON {
            return NozzleVisit::default();
        }
        let deep = if dy > EPSILON {
            (wipe_depth / dy).floor() as i32
        } else {
            0
        };
        let long = ((planned.wipe_length / row).ceil() as i32).max(1);
        let rows = long.min(deep.max(1));
        let target = if extruder_change {
            own.precool_target.0
        } else {
            own.precool_target.1
        };
        let mut speed = self.settings.travel_speed * 60.0;
        if target > 0 && own.temperature > target {
            let rate = (self
                .settings
                .cooling_rates
                .get(nozzle.old_extruder)
                .copied())
            .filter(|rate| *rate >= EPSILON)
            .unwrap_or(2.0);
            let seconds = (own.temperature - target) as f32 / rate;
            speed = speed.min(rows as f32 * row / seconds * 60.0);
        }
        let mut writer = self.writer(self.height, self.flow, old);
        writer.append(&nozzle.marker(true, old, new));
        // The corner goes round with the layers.
        let (at_left, at_bottom) = match self.index % 4 {
            0 => (true, true),
            1 => (false, false),
            2 => (false, true),
            _ => (true, false),
        };
        let bottom = (self.block_of(new)).map_or(self.pw(), |block| self.blocks[block].cur_depth);
        let start = (
            if at_left { left } else { right },
            if at_bottom {
                bottom
            } else {
                bottom + (rows - 1) as f32 * dy
            },
        );
        writer.set_initial_position(start, self.width(), self.depth());
        writer.append(&format!(
            "M400\nM104 {} S{target} N0 C ;Wipe tower idle travel {}\nM632 S{new} D\n",
            self.heated(old),
            if target > 0 {
                "pre cooling"
            } else {
                "heater off"
            }
        ));
        let mut to_right = at_left;
        for row in 0..rows {
            let y = writer.y();
            writer.travel((if to_right { right } else { left }, y), speed);
            if row < rows - 1 {
                let (x, y) = (writer.x(), writer.y());
                writer.travel((x, y + if at_bottom { dy } else { -dy }), 0.0);
            }
            to_right = !to_right;
        }
        writer.append("M633\n");
        writer.append(&nozzle.marker(false, old, new));
        NozzleVisit {
            start_pos: writer.start_rotated(),
            end_pos: writer.pos_rotated(),
            extruder_change,
            cools: Some(Cools::Travelling),
            gcode: writer.gcode,
            ..NozzleVisit::default()
        }
    }

    /// `ramming` (Bambu Studio 2.9.1's): before a change onto another
    /// nozzle the outgoing filament rams its `filament_change_length` on
    /// the tower, in its own category's block, ahead of what purges there
    /// next; on a contact layer solid and at most 40 mm/s.
    fn ramming(&mut self, old: usize, new: usize, planned: &Change, solid: bool) -> NozzleVisit {
        let Some(nozzle) = planned.nozzle_change else {
            return NozzleVisit::default();
        };
        let extruder_change = nozzle.extruder_change;
        let Some(own) = self.settings.filaments.get(old).cloned() else {
            return NozzleVisit::default();
        };
        let Some(block) = self.block_of(old) else {
            return NozzleVisit::default();
        };
        self.cur_block = Some(block);
        // The ramming box follows the outgoing filament's nozzle.
        let pw = self.tool_pw(old);
        let nc_width = nozzle_change_width(self.settings.nozzle_of(old));
        let x_offset = pw + (nc_width - pw) / 2.0;
        let box_width = self.width() - 2.0 * x_offset;
        let mut line_count = if box_width > EPSILON {
            (planned.nozzle_change_length / box_width).ceil() as i32
        } else {
            0
        };
        let nc_depth = planned.nozzle_change_depth;
        let area = self.settings.filaments.first().map_or(1.0, |f| f.area);
        let flow_for = |height: f32| height * (nc_width - height * (1.0 - PI / 4.0)) / area;
        let height = self.slab(old);
        let nz_flow = flow_for(height);
        let mut writer = Writer::new(
            height,
            nc_width,
            nz_flow,
            old,
            self.plan.rib_offset,
            false,
            self.y_shift,
            self.most_fed(height),
        );
        let first_layer = self.on_bed(height);
        let mut dy = if first_layer {
            nc_width
        } else {
            self.plan.layers[self.index].extra_spacing * self.ramming_gap(old)
        };
        let cleaning = Box2::new(
            x_offset,
            self.blocks[block].cur_depth + (nc_width - pw) / 2.0,
            box_width,
            nc_depth,
        );
        writer.set_initial_position((cleaning.left, cleaning.bottom), self.width(), self.depth());
        let marker = |start: bool| nozzle.marker(start, old, new);
        // A hotend change on one extruder tells the firmware, and cools.
        let m632 = format!("M632 S{new} M N\n");
        writer.append(&marker(true));
        if !extruder_change {
            writer.append(&m632);
            if own.precool_target.1 != 0 {
                writer.append(&format!(
                    "M400\nM104 T{} S{} N0 C ;Wipe tower nozzle change pre cooling\nM106 S255\n",
                    self.settings.physical_extruder(old),
                    own.precool_target.1
                ));
            }
            writer.append("M633\n");
        }
        if line_count > 0 {
            let max_e_ramming = if extruder_change {
                own.ramming_speed.0
            } else {
                own.ramming_speed.1
            };
            // A filament without a flow limit rams at the tower's speed.
            let limited = max_e_ramming > 0.0;
            let mut speed = match limited {
                true => 60.0 * max_e_ramming / nz_flow,
                false => self.settings.max_speed,
            };
            if solid {
                speed = speed.min(40.0 * 60.0);
            }
            let mut bridge_speed = match limited {
                true => (60.0 * max_e_ramming / flow_for(0.2)).min(speed),
                false => speed,
            };
            let (xl, xr) = (cleaning.left, cleaning.right);
            if solid {
                dy = nc_width;
                line_count = (EPSILON
                    + (cleaning.top - cleaning.bottom + (nc_width - pw) / 2.0) / nc_width)
                    .floor() as i32;
            }
            self.left_to_right = true;
            let mut need_change_flow = false;
            // An extruder change stretches the ramming over the time the
            // nozzle takes to cool to its pre-cooling temperature.
            let ramming_length = line_count as f32 * (xr - xl);
            let seconds = |t: &[f32]| t.get(nozzle.old_extruder).copied().unwrap_or(0.0);
            let (precool, precool_first) = if extruder_change {
                (
                    seconds(&own.precool_seconds.0),
                    seconds(&own.precool_seconds_first.0),
                )
            } else {
                (
                    seconds(&own.precool_seconds.1),
                    seconds(&own.precool_seconds_first.1),
                )
            };
            let mut per_cooling = speed;
            // PVA on a rack hotend is cut long, which does not wait for the
            // temperature (`command_only_active`).
            let at_once = self.settings.hotend_as_extruder && own.material == "PVA";
            if extruder_change && !at_once {
                if first_layer && precool_first > EPSILON {
                    per_cooling = ramming_length / precool_first * 60.0;
                } else if precool > EPSILON {
                    per_cooling = ramming_length / precool * 60.0;
                }
            }
            speed = speed.min(per_cooling);
            // On the first layer the rows go onto the plate: at most the
            // first layer's speed (Edge's, review S2).
            if first_layer {
                speed = speed.min(self.settings.first_layer_speed * 60.0);
            }
            bridge_speed = bridge_speed.min(per_cooling).min(speed);
            writer.set_e_speed_limit(max_e_ramming);
            for i in 0.. {
                if self.needs_bridge_flow(writer.y(), height) {
                    writer.set_flow(flow_for(0.2));
                    writer.height_tag(0.2);
                    need_change_flow = true;
                }
                let y = writer.y();
                let f = if need_change_flow {
                    bridge_speed
                } else {
                    speed
                };
                writer.extrude((if self.left_to_right { xr } else { xl }, y), f);
                if i == line_count - 1 {
                    break;
                }
                if writer.y() + dy - cleaning.top + (nc_width + pw) / 2.0 > EPSILON {
                    break;
                }
                if need_change_flow {
                    writer.set_flow(nz_flow);
                    writer.height_tag(height);
                    need_change_flow = false;
                }
                let (x, y) = (writer.x(), writer.y());
                writer.extrude((x, y + dy), speed);
                self.left_to_right = !self.left_to_right;
            }
            if need_change_flow {
                writer.height_tag(height);
            }
            writer.set_flow(nz_flow);
            writer.set_e_speed_limit(0.0);
            self.blocks[block].cur_depth += nc_depth;
            self.blocks[block].last_nozzle_change = Some(old);
            if !extruder_change {
                writer.append(&m632);
            }
            let (travel_time, length) = if extruder_change {
                (own.ramming_travel_time.0, own.change_length.0)
            } else {
                (own.ramming_travel_time.1, own.change_length.1)
            };
            if travel_time > EPSILON && length > EPSILON {
                // Back over the ramming lines for the travel time
                // (against oozing).
                let mut left_to_right = !self.left_to_right;
                speed *= 2.0;
                let mut to_go = travel_time * speed / 60.0;
                let along = line_count as f32 * (xr - xl - 2.0 * pw);
                if along < to_go {
                    speed *= along / to_go;
                }
                let (x, y) = (writer.x(), writer.y());
                writer.travel((x, y + dy / 2.0), 0.0);
                for i in 0.. {
                    to_go -= xr - xl - 2.0 * pw;
                    let short = if to_go < 0.0 { -to_go } else { 0.0 };
                    let y = writer.y();
                    if left_to_right {
                        writer.travel((xr - pw - short, y), speed);
                    } else {
                        writer.travel((xl + pw + short, y), speed);
                    }
                    if to_go < EPSILON || i == line_count - 1 {
                        break;
                    }
                    let (x, y) = (writer.x(), writer.y());
                    writer.travel((x, y - dy), 0.0);
                    left_to_right = !left_to_right;
                }
            } else {
                // Wipe back along the last ramming line.
                let at = writer.pos();
                writer.add_wipe_point(at).add_wipe_point((
                    if self.left_to_right {
                        0.0
                    } else {
                        self.width()
                    },
                    at.1,
                ));
            }
            if !extruder_change {
                writer.append("M633\n");
            }
        }
        writer.append(&marker(false));
        NozzleVisit {
            start_pos: writer.start_rotated(),
            end_pos: writer.pos_rotated(),
            wipe_path: writer.wipe_path.clone(),
            extruder_change,
            cools: None,
            gcode: writer.gcode,
        }
    }

    /// `contact_run_in_start`: with Bambu's interface features a contact
    /// purge starts outside the tower, `filament_tower_interface_pre_extrusion_dist`
    /// away from its middle along x, no further than the bed both nozzles
    /// reach (`TowerInterface::clamp_to_bed`).
    fn contact_run_in_start(&self, start: V2, tool: usize) -> V2 {
        let distance = self
            .settings
            .filaments
            .get(tool)
            .map_or(0.0, |f| f.run_in_distance);
        let left = start.0 < self.width() / 2.0;
        let dir = if left { -1.0f32 } else { 1.0 };
        (
            start.0 + dir * self.out_on_bed(start, dir, distance),
            start.1,
        )
    }

    /// How much of `distance` out from `start` along x stays on the bed
    /// every nozzle reaches (`TowerInterface::clamp_to_bed`).
    fn out_on_bed(&self, start: V2, dir: f32, distance: f32) -> f32 {
        let shift = (
            self.plan.rib_offset.0,
            self.y_shift + self.plan.rib_offset.1,
        );
        let origin = self.plan.origin;
        let to_bed = |p: V2| -> (f64, f64) {
            (
                f64::from(p.0 + shift.0 + origin.0),
                f64::from(p.1 + shift.1 + origin.1),
            )
        };
        match self.settings.shared_bed {
            Some(bed) if distance > 0.0 => {
                let b0 = to_bed(start);
                let next = to_bed((start.0 + dir, start.1));
                let step = (next.0 - b0.0, next.1 - b0.1);
                let mut t = f64::from(distance);
                let mut outside = false;
                for (b, s, low, high) in [
                    (b0.0, step.0, bed[0], bed[2]),
                    (b0.1, step.1, bed[1], bed[3]),
                ] {
                    if b < low - 1e-4 || b > high + 1e-4 {
                        outside = true;
                        break;
                    }
                    if s > 1e-4 {
                        t = t.min((high - b) / s);
                    } else if s < -1e-4 {
                        t = t.min((low - b) / s);
                    }
                }
                if outside { 0.0 } else { t.max(0.0) as f32 }
            }
            _ => distance.max(0.0),
        }
    }

    /// `entry_run_in_start`: the filament's whole run-in away from the
    /// purge's start, out through the wall's gap; where that does not clear
    /// the wall, as far out of it as nothing else stands. None on a bed with
    /// no room.
    fn entry_run_in_start(&self, start: V2, tool: usize) -> Option<V2> {
        const LEAST: f32 = 0.3;
        let length = self.settings.filaments.get(tool)?.run_in_distance;
        if length < LEAST {
            return None;
        }
        let left = start.0 < self.width() / 2.0;
        let dir = if left { -1.0f32 } else { 1.0 };
        let side = if left { 0.0 } else { self.width() };
        let along = start.1 + self.y_shift;
        let wall = (self.walls)
            .reach(&self.scrape_tower(), true, !left, along)
            .unwrap_or(side);
        let wall = match left {
            true if wall > start.0 => start.0.min(0.0),
            false if wall < start.0 => start.0.max(self.width()),
            _ => wall,
        };
        let to_wall = (start.0 - wall).abs();
        let distance = if length >= to_wall + self.pw() {
            length
        } else {
            let scrape = self.settings.side_scrape.as_ref();
            to_wall
                + 2.0 * self.settings.nozzle_diameter
                + scrape.map_or(0.0, scrape::SideScrape::reach)
                + self.plan.brim_width.max(0.0)
        };
        let out = self.out_on_bed(start, dir, distance);
        (out >= LEAST).then_some((start.0 + dir * out, start.1))
    }

    /// The nozzle heated for the interface, and pushed out more, outside the
    /// tower where it runs in (`interface_before_wipe`).
    fn interface_before_wipe(&self, writer: &mut Writer, planned: &Change) {
        let own = &self.settings.interfaces;
        writer.append("; tower interface\n");
        if let Some((to, usual)) = self.interface_heat(planned.new) {
            self.set_heat(writer, planned.new, to, true, "tower interface temperature");
            // Only from a hotter one: heating up is waited for after the purge
            // (aceRage/EdgeSlicer#1806).
            if own.cooldown && to > usual {
                let why = "tower interface cool down during tower";
                self.set_heat(writer, planned.new, usual, false, why);
            }
        }
        let Some(filament) = self.settings.filaments.get(planned.new) else {
            return;
        };
        let prime = |writer: &mut Writer| {
            if own.extra_prime {
                let length = filament.extra_prime_length + interface::EXTRA_PRIME as f32;
                writer.prime(length, interface::PRIME_SPEED as f32 * 60.0);
            }
        };
        let start = writer.pos();
        let cross = planned.start_point;
        let left = cross.0 < self.width() / 2.0;
        let dir = if left { -1.0f32 } else { 1.0 };
        let out = match planned.run_in {
            true => self.out_on_bed(cross, dir, filament.run_in_distance),
            false => 0.0,
        };
        if out <= EPSILON {
            return prime(writer);
        }
        // Out through the gap at the purge's start and back in the same way:
        // nothing is dragged over the wall.
        let pw = self.pw();
        let inside = (if left { pw } else { self.width() - pw }, cross.1);
        writer.append("; tower interface run-in\n");
        writer.travel(inside, self.settings.travel_speed * 60.0);
        writer.travel((cross.0 + dir * out, cross.1), 0.0);
        prime(writer);
        let speed = 0.33 * self.settings.max_speed;
        writer.extrude(inside, speed).extrude(start, speed);
    }

    /// Back to the usual temperature after the purge, waited for where that
    /// is the hotter (`interface_after_wipe`): also where it was asked for
    /// before the purge, which the reference trusts to have been long enough.
    fn interface_after_wipe(&self, writer: &mut Writer, tool: usize) {
        if let Some((from, usual)) = self.interface_heat(tool)
            && (usual > from || !self.settings.interfaces.cooldown)
        {
            let why = "tower interface done, normal temperature";
            self.set_heat(writer, tool, usual, usual > from, why);
        }
    }

    /// What the interface is laid at and the usual temperature, where they
    /// differ.
    fn interface_heat(&self, tool: usize) -> Option<(i32, i32)> {
        let own = self.settings.filaments.get(tool)?;
        let (to, usual) = (own.interface_temperature, own.temperature);
        (self.settings.interfaces.heat && to != usual).then_some((to, usual))
    }

    /// A line that sets the temperature of `tool`'s nozzle: named by the
    /// filament where rack hotends count as extruders, else as the
    /// printer's other lines do (`GCodeWriter::set_temperature`).
    fn set_heat(&self, writer: &mut Writer, tool: usize, to: i32, wait: bool, why: &str) {
        let own = self.settings;
        let word = if wait { "M109" } else { "M104" };
        if own.hotend_as_extruder {
            // A heater cooling down waits for the moves before it.
            let cools = (own.filaments.get(tool)).is_some_and(|f| f.interface_temperature > to);
            let (before, after) = match (wait, cools) {
                (true, _) => ("", ""),
                (false, true) => ("M400\n", " C"),
                (false, false) => ("", " W"),
            };
            writer.append(&format!("{before}{word} I{tool} S{to} N0{after} ;{why}\n"));
        } else {
            let named = match own.nozzles > 1 {
                true => format!(" {}", self.heated(tool)),
                false => String::new(),
            };
            writer.append(&format!("{word} S{to}{named} ; {why}\n"));
        }
    }

    /// `tool_change_new`: onto another nozzle the outgoing filament's
    /// ramming first, then the new filament's purge in its category's
    /// block, from the corner the layer picks. `nth` of the layer's changes:
    /// where layers of the print of different heights are one of the
    /// tower's, it may load a filament more than once. Not as the
    /// reference, which looks a change up by the filament it loads and
    /// finds the first: a later one is then flushed, and rammed or not, as
    /// that one was, whatever filament and nozzle it comes from.
    fn tool_change(
        &mut self,
        nth: usize,
        solid: bool,
        solid_nozzle_change: bool,
    ) -> Result<Visit, PlanError> {
        let old_tool = self.current_tool;
        let planned = self.plan.layers[self.index].changes[nth];
        let new_tool = planned.new;
        self.phase = planned.phase;
        let wipe_length = planned.wipe_length;
        let wipe_depth = planned.required_depth - planned.nozzle_change_depth;
        let purge_volume = planned.purge_volume;
        // The ramming, unless the outgoing filament's extruder is past its
        // printable height on its last layer.
        let rams = planned.nozzle_change.is_some()
            && old_tool < self.settings.filaments.len()
            && self.valid_last_layer(old_tool);
        // Where rack hotends count as extruders, a filament that rams nothing
        // only cools, above the first layer.
        let own = self.settings.filaments.get(old_tool);
        let rammed = (planned.nozzle_change.zip(own)).map_or(0.0, |(nozzle, own)| {
            if nozzle.extruder_change {
                own.change_length.0
            } else {
                own.change_length.1
            }
        });
        let cools = self.settings.hotend_as_extruder && rammed <= EPSILON && !self.is_first_layer();
        let nozzle_change = rams.then(|| match cools {
            true => self.cooling(old_tool, new_tool, &planned),
            false => self.ramming(old_tool, new_tool, &planned, solid_nozzle_change),
        });
        let block = self.block_of(new_tool).ok_or_else(|| {
            PlanError::Unsupported(format!("no block planned for filament {}", new_tool + 1))
        })?;
        self.cur_block = Some(block);
        let pw = self.pw();
        let cleaning = Box2::new(
            pw,
            self.blocks[block].cur_depth,
            self.width() - 2.0 * pw,
            wipe_depth,
        );
        // The purge is as high as its block's slab, and all of it goes by
        // that.
        let slab = self.slab(new_tool);
        let first_layer = self.on_bed(slab);
        let layers_flow = self.flow;
        if self.plan.merged.active {
            self.flow = self.tool_flow_at(new_tool, slab, self.flow_at(slab));
        }
        let mut writer = self.writer(slab, self.flow, self.current_tool);
        let material = |tool: usize| {
            self.settings
                .filaments
                .get(tool)
                .map_or_else(|| "(NONE)".to_owned(), |f| f.material.clone())
        };
        writer.append(";--------------------\n; CP TOOLCHANGE START\n");
        writer.comment_with_value(" toolchange #", self.tool_changes + 1);
        writer.append(&format!(
            "; material : {} -> {}\n;--------------------\n",
            material(self.current_tool),
            material(new_tool)
        ));
        if self.settings.speed_backup {
            writer.append("M220 B\n");
        }
        if self.settings.speed_reset {
            writer.append("M220 S100\n");
        }
        let mut initial = self.next_pos(&cleaning, wipe_length, new_tool, solid);
        // With Bambu's interface features a contact purge starts outside
        // the tower and runs in through the wall gap.
        if self.settings.interface_features && solid {
            initial = self.contact_run_in_start(initial, new_tool);
        }
        writer.set_initial_position(initial, self.width(), self.depth());
        writer.append("; WIPE_TOWER_START\n");
        // `toolchange_Change`: the change itself is the printer's G-code.
        writer.append(
            "[filament_end_gcode]\n[restore_layer_z_before_toolchange]\n[change_filament_gcode]\n\
             [deretraction_from_wipe_tower_generator]\n",
        );
        writer.set_tool(new_tool);
        writer.append("[filament_start_gcode]\n");
        writer.append("G4 S0\n");
        self.current_tool = new_tool;
        // From outside onto another nozzle's purge, not at an interface nor
        // a contact, which come in their own ways. After a scrape, which
        // then ends there.
        let run_in = (self.settings.entry_run_in
            && !first_layer
            && !solid
            && !planned.is_interface
            && self.settings.changes_nozzle(&planned))
        .then(|| self.entry_run_in_start(initial, new_tool))
        .flatten();
        let scraped = self.side_scrape(&mut writer, run_in.unwrap_or(initial));
        writer.stand_at(initial);
        let reheats = !first_layer && !planned.is_interface && !solid;
        if planned.is_interface {
            self.interface_before_wipe(&mut writer, &planned);
        }
        let fed_before = writer.fed;
        let after_nozzle_change = nozzle_change
            .as_ref()
            .is_some_and(|nc| !nc.gcode.is_empty());
        self.wipe(
            &mut writer,
            &cleaning,
            wipe_length,
            solid,
            reheats,
            after_nozzle_change,
        );
        // The rows end with the change's block: what of the flush they did
        // not take is flushed by the change's G-code after all.
        let area = (self.settings.filaments.get(new_tool)).map_or(1.0, |f| f.area);
        let purge_volume = purge_volume
            + chute_remainder(
                planned.tower_prime,
                planned.tower_flush,
                (writer.fed - fed_before) * area,
            );
        if planned.is_interface {
            self.interface_after_wipe(&mut writer, new_tool);
        }
        writer.append("; WIPE_TOWER_END\n");
        if self.settings.speed_backup {
            writer.append("M220 R\n");
        }
        self.tool_changes += 1;
        self.blocks[block].cur_depth += wipe_depth;
        self.blocks[block].last_filament_change = Some(new_tool);
        writer.feedrate(self.settings.travel_speed * 60.0);
        writer.append("G4 S0\nG92 E0\n; CP TOOLCHANGE END\n;------------------\n\n\n");
        // The nozzle is taken to where the scrape starts, which ends where
        // the purge does.
        let scrape_start = scraped.as_ref().map(|way| writer.rotate(way.start));
        // A thin line: half what the purge itself lays.
        let run_in = run_in.map(|from| RunIn {
            start: writer.rotate(from),
            end: writer.rotate(initial),
            e: 0.5 * (initial.0 - from.0).hypot(initial.1 - from.1) * self.flow,
        });
        let mut visit = self.visit(writer, old_tool, false, true, purge_volume, solid);
        if let (Some(way), Some(start)) = (scraped, scrape_start) {
            visit.start_pos = start;
            visit.tool_change_start_pos = start;
            visit.scrape = Some(way.height);
        }
        visit.run_in = run_in;
        visit.reheats_after_cooling = reheats;
        visit.nozzle_change = nozzle_change;
        visit.layer_height = slab;
        self.flow = layers_flow;
        Ok(visit)
    }

    /// The built-in speed ramp of the purge rows, row `row` (from 0): the
    /// map holds its fifth step for every row after, as Bambu Studio's does.
    fn ramp(target: f32, row: usize) -> f32 {
        let steps = [
            0.33 * target,
            0.375 * target,
            0.458 * target,
            0.875 * target,
            target.min(0.875 * target + 50.0),
        ];
        steps[row.min(steps.len() - 1)]
    }

    /// `toolchange_wipe_new`: the purge, row by row.
    fn wipe(
        &mut self,
        writer: &mut Writer,
        cleaning: &Box2,
        wipe_length: f32,
        solid: bool,
        reheat: bool,
        after_nozzle_change: bool,
    ) {
        let tool = self.current_tool;
        let own = self.settings.filaments[tool.min(self.settings.filaments.len() - 1)].clone();
        // The purge at the loaded tool's own width and flow; the box, the
        // wall overlap and the flat ironing stay on the structure width.
        let pw = self.pw();
        let tool_pw = self.tool_pw(tool);
        let tool_width = tool_pw != pw;
        let height = self.slab(tool);
        let tool_flow = self.tool_flow_at(tool, height, self.flow_at(height));
        let first_layer = self.on_bed(height);
        writer.set_flow(
            tool_flow
                * if first_layer {
                    self.settings.first_layer_flow_ratio
                } else {
                    1.0
                },
        );
        writer.append("; CP TOOLCHANGE WIPE\n");
        // After a nozzle change the ramming's own width was the last one
        // announced.
        if first_layer {
            writer.change_line_width(self.settings.first_layer_flow_ratio * tool_pw);
        } else if tool_width || after_nozzle_change {
            writer.change_line_width(tool_pw);
        }
        // Its slab's height, too.
        if after_nozzle_change && self.plan.merged.active {
            writer.height_tag(height);
        }
        let retract_length = own.retract_length;
        let retract_speed = own.retract_speed * 60.0;
        let (xl, xr) = (cleaning.left, cleaning.right);
        let line_ironing = self.settings.line_ironing && !solid;
        let flat_ironing = self.settings.flat_ironing && line_ironing;
        let mut x_to_wipe = if solid { f32::MAX } else { wipe_length };
        let dy = self.row_spacing(tool, solid);
        let mut target = if first_layer {
            (self.settings.first_layer_speed * 60.0).min(self.settings.max_speed)
        } else {
            self.tower_feedrate(tool, false, self.flow)
        };
        if solid {
            target = CONTACT_SPEED;
        }
        let curve: Option<Vec<f32>> = (!own.speed_factor_curve.is_empty()).then(|| {
            let mut map: Vec<f32> = own.speed_factor_curve.iter().map(|v| v * target).collect();
            while map.len() < 5 {
                map.push(*map.last().unwrap_or(&target));
            }
            map
        });
        let mut wipe_speed = 0.0f32;
        self.left_to_right = (self.phase + 3) % 4 >= 2;
        let from_up = self.phase % 2 == 1;
        for i in 0usize.. {
            wipe_speed = match &curve {
                Some(map) => map.get(i).copied().unwrap_or(wipe_speed),
                None => Self::ramp(target, i),
            };
            let bridge = self.needs_bridge_flow(writer.y(), height);
            if bridge {
                writer.set_flow(self.tool_flow_at(tool, 0.2, self.flow_at(0.2)));
                writer.height_tag(0.2);
            }
            if i == 0 && reheat && own.cooling_before_tower > EPSILON {
                writer.append(&format!(
                    "M104 {} S{} N0 W ;Wipe tower reheat before wipe\n",
                    self.heated(tool),
                    own.temperature
                ));
            }
            if i == 0 && self.settings.wall_gap {
                let mut ironing = 3.0f32;
                let edge = if self.left_to_right { xr } else { xl };
                let sign = if self.left_to_right { 1.0 } else { -1.0 };
                if line_ironing {
                    let dx = edge - writer.x();
                    if dx.abs() < ironing {
                        ironing = dx.abs();
                    }
                    let (x, y) = (writer.x(), writer.y());
                    writer.extrude((x + sign * ironing, y), wipe_speed);
                    writer.retract(retract_length, retract_speed);
                    let (x, y) = (writer.x(), writer.y());
                    writer.travel((x - sign * 1.5 * ironing, y), 600.0);
                    if flat_ironing {
                        let (x, y) = (writer.x(), writer.y());
                        writer.travel((x + sign * 0.5 * ironing, y), 240.0);
                        let back = (writer.x() + sign * ironing, writer.y());
                        let at = writer.pos();
                        writer.spiral_flat_ironing(
                            at,
                            own.iron_area,
                            pw,
                            self.settings.ironing_speed,
                        );
                        writer.travel(back, wipe_speed);
                    } else {
                        let (x, y) = (writer.x(), writer.y());
                        writer.travel((x + sign * 1.5 * ironing, y), 240.0);
                    }
                    writer.retract(-retract_length, retract_speed);
                }
                let y = writer.y();
                writer.extrude((edge, y), wipe_speed);
            } else {
                let y = writer.y();
                writer.extrude((if self.left_to_right { xr } else { xl }, y), wipe_speed);
            }
            if bridge {
                writer.set_flow(tool_flow);
                writer.height_tag(height);
            }
            if !from_up && writer.y() + dy - EPSILON > cleaning.top - pw {
                break;
            }
            if from_up && writer.y() - dy + EPSILON < cleaning.bottom {
                break;
            }
            x_to_wipe -= xr - xl;
            if x_to_wipe < WT_EPSILON {
                break;
            }
            let (x, y) = (writer.x(), writer.y());
            writer.extrude((x, y + if from_up { -dy } else { dy }), 0.0);
            self.left_to_right = !self.left_to_right;
        }
        let (x, y) = (writer.x(), writer.y());
        writer.add_wipe_point((x, y)).add_wipe_point((
            if !self.left_to_right {
                self.width()
            } else {
                0.0
            },
            y,
        ));
        if self.plan.layers[self.index]
            .changes
            .last()
            .is_some_and(|last| last.new != self.current_tool)
        {
            self.left_to_right = !self.left_to_right;
        }
        writer.set_flow(self.flow);
        if first_layer || tool_width || after_nozzle_change {
            writer.change_line_width(pw);
        }
    }

    /// `finish_block`: the rest of a block no change filled, as sparse fill
    /// with its rectangle.
    fn finish_block(&mut self, block: usize, filament: usize) -> Result<Visit, PlanError> {
        let planned = &self.plan.blocks[block];
        let line = self.line(filament, self.block_height(planned));
        let pw = line.pw;
        let mut writer = self.writer_of(pw, line.height, line.flow, filament);
        writer.append("; WIPE_TOWER_START\n");
        let first_layer = self.on_bed(line.height);
        let feedrate = self.print_feedrate(filament, first_layer, line.flow);
        let cur = self.blocks[block].cur_depth;
        let fill = Box2::new(
            pw,
            cur,
            self.width() - 2.0 * pw,
            planned.start_depth + planned.layer_depths[self.index] - cur - pw,
        );
        writer.set_initial_position(
            if self.left_to_right {
                (fill.right, fill.top)
            } else {
                (fill.left, fill.top)
            },
            self.width(),
            self.depth(),
        );
        let mut wipe = Vec::new();
        if fill.top - fill.bottom > WT_EPSILON {
            if !first_layer {
                line.narrow(&mut writer);
            }
            self.fill_rectangle(&mut writer, &fill, &line, filament, feedrate, &mut wipe);
            if !first_layer {
                line.widen(&mut writer);
            }
        }
        let grid = self
            .next_layer_purges_into(planned.key)
            .then(|| (fill.bottom, self.block_row_pitch(planned.key)));
        self.fill(
            &mut writer,
            &fill,
            &line,
            feedrate,
            first_layer,
            grid,
            &mut wipe,
        );
        let area = self.plan.align_perimeter(
            Box2::new(
                0.0,
                0.0,
                self.width(),
                self.plan.layers[self.index].depth + self.pw(),
            ),
            self.y_shift,
        );
        let corners = [
            (area.left, area.bottom),
            (area.right, area.bottom),
            (area.right, area.top),
            (area.left, area.top),
        ];
        let at = writer.pos();
        let mut target = if at == corners[0] {
            corners[1]
        } else if at == corners[1] {
            corners[2]
        } else if at == corners[2] {
            corners[3]
        } else {
            corners[0]
        };
        if wipe.len() == 2 && wipe[0] == at {
            target = wipe[1];
        }
        writer.add_wipe_point(at).add_wipe_point(target);
        writer.append("; WIPE_TOWER_END\n");
        Ok(self.block_visit(writer, filament, line.height))
    }

    /// How high a block is filled on this layer.
    fn block_height(&self, block: &Block) -> f32 {
        if self.by_nozzle() {
            block.layer_heights[self.index]
        } else {
            self.height
        }
    }

    /// `construct_block_tcr`.
    fn block_visit(&self, writer: Writer, filament: usize, height: f32) -> Visit {
        Visit {
            start_pos: writer.start_rotated(),
            end_pos: writer.pos_rotated(),
            initial_tool: filament,
            new_tool: filament,
            print_z: self.z,
            layer_height: height,
            wipe_path: writer.wipe_path.clone(),
            is_finish_first: true,
            gcode: writer.gcode,
            ..Visit::default()
        }
    }

    /// `finish_block_solid`: the rest of a block on a contact or solid
    /// layer, solid from the corner the layer picks; a block over a sparse
    /// layer at the bridge flow of a 0.2 mm layer (not on the layer above
    /// the first, which stands on the solid first layer), but not in slabs,
    /// which are as high as they are.
    fn finish_block_solid(
        &mut self,
        block: usize,
        filament: usize,
        kind: LayerType,
    ) -> Result<Visit, PlanError> {
        let planned = &self.plan.blocks[block];
        let slab = self.block_height(planned);
        let mut line = self.line(filament, slab);
        let thick = self.line(filament, 0.2);
        if !self.plan.merged.active
            && self.index > 1
            && planned.layer_types[self.index - 1] == LayerType::Normal
            && line.flow < thick.flow
        {
            line = thick;
        }
        let pw = line.pw;
        let mut writer = self.writer_of(pw, line.height, line.flow, filament);
        writer.append("; WIPE_TOWER_START\n");
        // By the layer's own flow, but in slabs.
        let flow = if self.by_nozzle() {
            line.flow
        } else {
            self.flow
        };
        let mut feedrate = self.print_feedrate(filament, self.on_bed(slab), flow);
        if matches!(kind, LayerType::Contact | LayerType::ContactUp) {
            feedrate = self.printed(filament, CONTACT_SPEED);
        }
        let cur = self.blocks[block].cur_depth;
        let fill = Box2::new(
            pw,
            cur,
            self.width() - 2.0 * pw,
            planned.start_depth + planned.layer_depths[self.index] - cur - pw,
        );
        let dy = fill.top - fill.bottom;
        let n = ((dy + 0.25 * pw) / pw + 1.0) as i32;
        let spacing = pw;
        let grid_depth = spacing * (n - 1) as f32;
        let (initial, up_to_down) = match self.index % 4 {
            0 => {
                self.left_to_right = true;
                ((fill.left, fill.bottom), false)
            }
            1 => {
                self.left_to_right = false;
                ((fill.right, fill.bottom + grid_depth), true)
            }
            2 => {
                self.left_to_right = false;
                ((fill.right, fill.bottom), false)
            }
            _ => {
                self.left_to_right = true;
                ((fill.left, grid_depth + fill.bottom), true)
            }
        };
        let (left, right) = (fill.left, fill.right);
        writer.append(";--------------------\n; CP EMPTY GRID START\n");
        writer.comment_with_value(" layer #", self.layer_changes + 1);
        // With Bambu's interface features a contact block no change purged
        // into here starts outside the tower, waits for the interface
        // temperature where that differs, and primes
        // `filament_tower_interface_pre_extrusion_length` and 2 mm more
        // before its first row runs in through the wall gap.
        let own = self.settings.filaments[filament.min(self.settings.filaments.len() - 1)].clone();
        let heated = self.heated(filament);
        let is_contact = self.settings.interface_features && kind == LayerType::Contact;
        let interface_temp = is_contact && own.interface_temperature != own.temperature;
        let mut initial = initial;
        if is_contact && (cur - planned.start_depth).abs() < EPSILON {
            initial = self.contact_run_in_start(initial, filament);
            if interface_temp {
                writer.append(&format!(
                    "M109 {heated} S{} N0 ;Wipe tower interface layer enter\n",
                    own.interface_temperature
                ));
            }
            writer.retract(-own.extra_prime_length - 2.0, 100.0);
        }
        let heating = own.temperature > own.interface_temperature;
        let back = |writer: &mut Writer, comment: &str| {
            writer.append(&format!(
                "{}M104 {heated} S{} N0 {} ;{comment}\n",
                if heating { "" } else { "M400\n" },
                own.temperature,
                if heating { "W" } else { "C" }
            ));
        };
        if interface_temp && self.settings.interface_cooldown {
            back(&mut writer, "Wipe tower interface cool down during tower");
        }
        writer.set_initial_position(initial, self.width(), self.depth());
        for i in 0..n {
            let y = writer.y();
            writer.extrude((if self.left_to_right { right } else { left }, y), feedrate);
            if i == n - 1 {
                let at = writer.pos();
                writer
                    .add_wipe_point(at)
                    .add_wipe_point((if self.left_to_right { left } else { right }, at.1));
                break;
            }
            self.left_to_right = !self.left_to_right;
            let (x, y) = (writer.x(), writer.y());
            writer.extrude(
                (x, y + spacing * if up_to_down { -1.0 } else { 1.0 }),
                feedrate,
            );
        }
        if interface_temp && !self.settings.interface_cooldown {
            back(&mut writer, "Wipe tower interface layer leave restore");
        }
        writer.append("; CP EMPTY GRID END\n;------------------\n\n\n\n\n\n\n");
        writer.append("; WIPE_TOWER_END\n");
        Ok(self.block_visit(writer, filament, line.height))
    }

    /// The filament that fills a block up on this layer
    /// (`get_block_fill_filament`): the one planned, or one of the block's
    /// material whose nozzle lays that high.
    fn block_filler(&self, slabs: &Slabs, block: &Block) -> Option<usize> {
        let height = block.layer_heights[self.index];
        let changes = &self.plan.layers[self.index].changes;
        let of = |category: i32| {
            (changes.iter())
                .flat_map(|change| [change.new, change.old])
                .find(|own| self.settings.category(*own) == category && slabs.lays(*own, height))
        };
        if let Some(planned) = block.fillers[self.index] {
            return Some(planned)
                .filter(|own| slabs.lays(*own, height))
                .or_else(|| of(self.settings.category(planned)))
                .or(Some(planned));
        }
        let tower = Tower {
            settings: self.settings,
            slabs,
            layers: &self.plan.layers,
            first: self.plan.first_layer,
            start_tool: self.plan.start_tool,
        };
        let last = |tool: usize, layer: usize| {
            let z = self.plan.layers[layer].z;
            valid_last_layer(self.settings, &self.plan.last_layers, tool, layer, z)
        };
        let own = tower.filler(&self.plan.merged, self.index, block.key, &last)?;
        if slabs.lays(own, height) {
            return Some(own);
        }
        of(self.settings.key_category(block.key)).or(Some(own))
    }

    /// Fills block `at` up on a layer of a tower in slabs, by a filament of
    /// its material that comes there where one does (`merged_finish_block`).
    fn fill_block(
        &mut self,
        slabs: &Slabs,
        at: usize,
        wall: usize,
        visits: &mut [Visit],
        finish: &mut Option<Visit>,
    ) -> Result<(), PlanError> {
        let index = self.index;
        let block = &self.plan.blocks[at];
        if block.reserved[index] {
            self.blocks[at].finish_depth[index] = block.start_depth;
            return Ok(());
        }
        let end = block.start_depth + block.layer_depths[index];
        let active = self.plan.merged.active;
        let cur = self.blocks[at].cur_depth;
        self.blocks[at].finish_depth[index] = match active {
            true => cur.min(end),
            false => block.start_depth + block.depth,
        };
        if cur + EPSILON >= end - self.pw() {
            return Ok(());
        }
        let kind = block.layer_types[index];
        let mut solid = kind != LayerType::Normal;
        let height = block.layer_heights[index];
        let own = |filament: usize| {
            self.settings.category(filament) == self.settings.key_category(block.key)
        };
        let news = || visits.iter().map(|visit| visit.new_tool);
        // It goes with a visit whose filament lays it: after its purge, or
        // before it is put away.
        let purged = self.blocks[at].last_filament_change.is_some();
        let carried = |filament: usize| {
            news().any(|new| new == filament)
                || (!purged || own(filament))
                    && visits.iter().any(|visit| visit.initial_tool == filament)
                || (finish.as_ref()).is_some_and(|finish| finish.new_tool == filament)
        };
        let mut filament = (self.block_filler(slabs, block))
            .or_else(|| news().find(|new| slabs.lays(*new, height)))
            .unwrap_or(wall);
        if !carried(filament) {
            filament = (news().find(|new| slabs.lays(*new, height) && own(*new)))
                .or_else(|| Some(wall).filter(|wall| carried(*wall) && own(*wall)))
                .or_else(|| news().next_back().filter(|new| own(*new)))
                .unwrap_or_else(|| {
                    // By another material it is laid dense, for what stands
                    // on it.
                    solid = true;
                    (news().find(|new| slabs.lays(*new, height)))
                        .or_else(|| Some(wall).filter(|wall| carried(*wall)))
                        .or_else(|| news().next_back())
                        .unwrap_or(wall)
                });
        }
        if !self.valid_last_layer(filament) {
            return Ok(());
        }
        let own = own(filament);
        let part = if solid {
            self.finish_block_solid(at, filament, kind)?
        } else {
            self.finish_block(at, filament)?
        };
        self.blocks[at].finish_depth[index] = match (active, solid) {
            (true, solid) if solid || self.on_bed(height) => end,
            (true, _) => cur.min(end),
            (false, true) => block.start_depth + block.depth,
            (false, false) => cur,
        };
        if let Some(to) = visits.iter().position(|visit| visit.new_tool == filament) {
            visits[to] = self.merge(&visits[to], &part);
        } else if (!purged || own)
            && let Some(to) = visits
                .iter()
                .position(|visit| visit.initial_tool == filament)
        {
            visits[to] = self.merge(&part, &visits[to]);
        } else if let Some(base) = finish.take() {
            *finish = Some(self.merge(&base, &part));
        }
        Ok(())
    }

    /// `merge_tcr`: one visit made of two parts, with the travel between.
    fn merge(&self, first: &Visit, second: &Visit) -> Visit {
        let mut out = first.clone();
        let (dx, dy) = (
            first.end_pos.0 - second.start_pos.0,
            first.end_pos.1 - second.start_pos.1,
        );
        if (dx * dx + dy * dy).sqrt() > EPSILON {
            let in_gcode = second.is_tool_change
                && (second.start_pos.0 - second.tool_change_start_pos.0).abs() < EPSILON
                && (second.start_pos.1 - second.tool_change_start_pos.1).abs() < EPSILON;
            if !in_gcode {
                out.gcode += &format!(
                    "G1 X{} Y{} F{}\n",
                    fixed(f64::from(second.start_pos.0), 3),
                    fixed(f64::from(second.start_pos.1), 3),
                    fixed(f64::from(self.settings.max_speed), 6)
                );
            }
        }
        out.gcode += &second.gcode;
        out.end_pos = second.end_pos;
        out.wipe_path = second.wipe_path.clone();
        out.initial_tool = first.initial_tool;
        out.new_tool = second.new_tool;
        out.is_contact = first.is_contact || second.is_contact;
        out.scrape = first.scrape.or(second.scrape);
        out.run_in = first.run_in.or(second.run_in);
        out.primed = first.primed + second.primed;
        // The nozzle change travels with whichever part carries one.
        out.nozzle_change = first
            .nozzle_change
            .clone()
            .or_else(|| second.nozzle_change.clone());
        if first.is_tool_change {
            out.is_tool_change = true;
            out.tool_change_start_pos = first.tool_change_start_pos;
        } else if second.is_tool_change {
            out.is_tool_change = true;
            out.tool_change_start_pos = second.tool_change_start_pos;
            out.reheats_after_cooling = second.reheats_after_cooling;
        } else {
            out.is_tool_change = false;
        }
        out.purge_volume += second.purge_volume;
        out
    }
}

/// What of a flush of `flush` mm³ meant for the tower, on top of the
/// `prime` it is primed with, is left for the change's G-code where the
/// tower laid `laid`: nothing below 1 mm³ (`chute_flush_remainder`).
fn chute_remainder(prime: f32, flush: f32, laid: f32) -> f32 {
    if flush <= 0.0 {
        return 0.0;
    }
    let missing = (prime + flush - laid).clamp(0.0, flush);
    if missing < 1.0 { 0.0 } else { missing }
}

/// The outline as the reference's offset takes it (clipper.cpp
/// `ClipperOffset::AddPath` with `ShortestEdgeLength`, ClipperUtils.cpp
/// `raw_offset`): corners closer than 0.005 of the offset to the last one
/// kept are dropped, so a corner of the box poking a unit or two out of a
/// rib's end grows no square of its own.
fn without_short_edges(outline: &Polygon, delta: f32) -> Polygon {
    let shortest = (f64::from(delta) * 1e6 * 0.005).abs();
    let shortest2 = shortest * shortest;
    let points = &outline.points;
    if points.is_empty() {
        return outline.clone();
    }
    let close = |a: edge_geom::Point2, b: edge_geom::Point2| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        dx * dx + dy * dy < shortest2
    };
    let mut high = points.len() - 1;
    while high > 0 && close(points[high], points[0]) {
        high -= 1;
    }
    let mut kept = vec![points[0]];
    for &p in &points[1..=high] {
        if !close(p, *kept.last().unwrap_or(&p)) {
            kept.push(p);
        }
    }
    Polygon { points: kept }
}

/// Lays the planned tower (WipeTower.cpp `generate`, the layers' part):
/// for each layer, its visits in the order they are made.
pub fn lay(plan: &Plan, settings: &Settings) -> Result<Vec<Vec<Visit>>, PlanError> {
    // A smooth timelapse lays the tower's wall on every layer, on its own
    // before the layer's changes, and the changes lay none
    // (`only_generate_wall`).
    let only_wall = settings.smooth_timelapse;
    let area0 = settings.filaments.first().map_or(1.0, |f| f.area);
    let max_e_speed: Vec<f32> = settings
        .filaments
        .iter()
        .map(|f| {
            if f.max_volumetric_speed > 0.0 {
                f.max_volumetric_speed / area0
            } else {
                f32::MAX
            }
        })
        .collect();
    let count = plan.layers.len();
    let mut state = Layer {
        plan,
        settings,
        blocks: plan
            .blocks
            .iter()
            .map(|b| BlockState {
                cur_depth: b.start_depth,
                finish_depth: vec![0.0; count],
                last_filament_change: None,
                last_nozzle_change: None,
            })
            .collect(),
        current_tool: plan.start_tool,
        left_to_right: true,
        phase: 0,
        tool_changes: 0,
        layer_changes: 0,
        index: 0,
        z: 0.0,
        height: 0.0,
        flow: 0.0,
        y_shift: 0.0,
        cur_block: None,
        max_e_speed,
        walls: Walls::default(),
    };
    let wall = wall_filament(settings, &plan.layers, plan.start_tool, &plan.merged);
    // A smooth timelapse plans every layer, and a layer above the last
    // tool change (none in it or above it, `wipe_tower_partitions` 0) is
    // laid without its fill: only the wall goes up there (Print.cpp
    // `_make_wipe_tower`, `set_last_layer_extruder_fill(false)`).
    let last_change = plan
        .layers
        .iter()
        .rposition(|layer| !layer.changes.is_empty());
    let mut result = Vec::with_capacity(count);
    for index in 0..count {
        let layer = &plan.layers[index];
        for (block, planned) in state.blocks.iter_mut().zip(&plan.blocks) {
            block.cur_depth = planned.start_depth;
            block.last_filament_change = None;
            block.last_nozzle_change = None;
        }
        state.index = index;
        state.z = layer.z;
        // Changed since the tower's last change, away from the tower.
        state.current_tool = layer.begins_with().unwrap_or(state.current_tool);
        state.height = plan.merged.layer_height(index, layer.height);
        state.flow = state.flow_at(state.height);
        state.layer_changes += 1;
        // A layer left to the one above: each block is as it was below.
        if plan.merged.is_skipped(index) {
            for (block, planned) in state.blocks.iter_mut().zip(&plan.blocks) {
                block.finish_depth[index] = match index.checked_sub(1) {
                    Some(below) => block.finish_depth[below],
                    None => planned.start_depth + planned.depth,
                };
            }
            result.push(Vec::new());
            continue;
        }
        if layer.depth < plan.line_width {
            result.push(Vec::new());
            continue;
        }
        state.y_shift = plan.y_shifts[index];
        // The filament that lays the layer's wall, and whether one above
        // draws it.
        let last = |filament: usize| {
            valid_last_layer(settings, &plan.last_layers, filament, index, layer.z)
        };
        let mut wall_idx = wall_filament_on(settings, &plan.merged, layer, index, wall, &last);
        let walled = !only_wall && !plan.merged.wall_is_reserved(index);
        let mut finish: Option<Visit> = None;
        let mut timelapse_wall: Option<Visit> = None;
        if wall_idx.is_none() {
            let solid = plan
                .blocks
                .iter()
                .any(|b| b.layer_types[index] != LayerType::Normal);
            if solid {
                wall_idx = Some(state.current_tool);
            } else {
                // Above the first layer the loops for the time they take
                // stand in for the fill (`time_tower_here`).
                let paced = settings.time_loops.is_some()
                    && !state.is_first_layer()
                    && (!only_wall || !state.time_loops()?.2.is_empty());
                if only_wall {
                    timelapse_wall = Some(state.only_wall(paced)?);
                }
                let every_layer = only_wall || settings.time_loops.is_some();
                let extruder_fill = !every_layer || last_change.is_some_and(|last| index <= last);
                finish = Some(if paced {
                    state.time_visit(!only_wall)?
                } else {
                    state.finish_layer(walled, extruder_fill, true)?
                });
                // Only a dense fill is stood on: any other is bridged.
                let dense = plan.merged.active && extruder_fill && state.is_first_layer();
                for (block, planned) in state.blocks.iter_mut().zip(&plan.blocks) {
                    block.finish_depth[index] = match dense && !planned.reserved[index] {
                        true => planned.start_depth + planned.layer_depths[index],
                        false => planned.start_depth,
                    };
                }
            }
        }
        if wall_idx.is_some() && only_wall {
            timelapse_wall = Some(state.only_wall(false)?);
        }
        let mut visits: Vec<Visit> = Vec::new();
        let mut insert_at: Option<usize> = None;
        for (i, change) in layer.changes.iter().enumerate() {
            let wall_by_first = i == 0 && Some(change.old) == wall_idx;
            if wall_by_first {
                finish = Some(state.finish_layer(walled, false, false)?);
            }
            let contact = |filament: usize| {
                state
                    .block_of(filament)
                    .is_some_and(|b| plan.blocks[b].layer_types[index] == LayerType::Contact)
            };
            let (solid, solid_nozzle_change) = (contact(change.new), contact(change.old));
            // Changed between two of them, away from the tower.
            state.current_tool = change.old;
            visits.push(state.tool_change(i, solid, solid_nozzle_change)?);
            if !wall_by_first && Some(change.new) == wall_idx {
                finish = Some(state.finish_layer(walled, false, false)?);
                insert_at = Some(i);
            }
        }
        if let Some(wall_idx) = wall_idx {
            if layer.changes.is_empty() {
                finish = Some(state.finish_layer(walled, false, false)?);
            }
            for b in 0..plan.blocks.len() {
                if let Some(slabs) = settings.merging() {
                    state.fill_block(slabs, b, wall_idx, &mut visits, &mut finish)?;
                    continue;
                }
                let planned = &plan.blocks[b];
                state.blocks[b].finish_depth[index] = planned.start_depth + planned.depth;
                if state.blocks[b].cur_depth + EPSILON
                    >= planned.start_depth + planned.layer_depths[index] - plan.line_width
                {
                    continue;
                }
                let kind = planned.layer_types[index];
                let mut filament = state.blocks[b]
                    .last_filament_change
                    .or(state.blocks[b].last_nozzle_change);
                if let Some(first) = layer.changes.first()
                    && filament.is_none()
                    && state.block_of(first.old) == Some(b)
                {
                    filament = Some(first.old);
                }
                let filament = filament.unwrap_or(wall_idx);
                // Not by an extruder on its last layer above its
                // printable height.
                if !state.valid_last_layer(filament) {
                    continue;
                }
                let part = if kind != LayerType::Normal {
                    let part = state.finish_block_solid(b, filament, kind)?;
                    state.blocks[b].finish_depth[index] = planned.start_depth + planned.depth;
                    part
                } else {
                    let part = state.finish_block(b, filament)?;
                    state.blocks[b].finish_depth[index] = state.blocks[b].cur_depth;
                    part
                };
                let mut inserted = false;
                if let Some(at) = visits.iter().position(|v| v.new_tool == filament) {
                    visits[at] = state.merge(&visits[at], &part);
                    inserted = true;
                }
                if state.blocks[b].last_filament_change.is_none()
                    && !inserted
                    && let Some(at) = visits.iter().position(|v| v.initial_tool == filament)
                {
                    visits[at] = state.merge(&part, &visits[at]);
                    inserted = true;
                }
                if !inserted && !part.gcode.is_empty() {
                    let base = finish.take().unwrap_or_default();
                    finish = Some(state.merge(&base, &part));
                }
            }
        }
        let finish = finish.unwrap_or_default();
        if visits.is_empty() {
            // Its wall and all its blocks may be left to slabs above.
            if !plan.merged.active || only_wall || finish.lays() {
                visits.push(finish);
            }
        } else if has_moves(&finish.gcode) {
            match insert_at {
                None => visits[0] = state.merge(&finish, &visits[0]),
                Some(at) => visits[at] = state.merge(&visits[at], &finish),
            }
        }
        if let Some(wall) = timelapse_wall.filter(|wall| !wall.gcode.is_empty()) {
            visits.insert(0, wall);
        }
        // Loops for the time they take keep the outer wall's flow to the end.
        let paced = settings.time_loops.is_some();
        if let Some(tail) = settings.tail.filter(|_| !paced) {
            for visit in &mut visits {
                // Not what stands on the bed: the layer, or in slabs what the
                // visit's own nozzle lays, which may reach down to it.
                let height = match settings.slabs {
                    Some(_) => state.slab(visit.new_tool),
                    None => state.height,
                };
                if state.on_bed(height) {
                    continue;
                }
                let area = settings
                    .filaments
                    .get(visit.new_tool)
                    .map_or(0.0, |f| f.area);
                visit.gcode = super::tail::slowed(
                    &visit.gcode,
                    tail,
                    area,
                    visit.start_pos,
                    visit.tool_change_start_pos,
                );
            }
        }
        result.push(visits);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use edge_config::Settings as Config;

    use super::super::plan::{ChangeIn, LayerIn, plan};
    use super::*;

    fn settings(extra: &str) -> Settings {
        let json = format!(
            r#"{{"printer_model": "Bambu Lab A1", "prime_tower_width": "35",
                "filament_type": ["PLA", "PLA"], "filament_diameter": ["1.75", "1.75"],
                "filament_max_volumetric_speed": ["21", "21"], "initial_layer_speed": "50",
                "nozzle_temperature": ["220", "220"]{extra}}}"#
        );
        Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap()
    }

    fn layers(count: usize) -> Vec<LayerIn> {
        (0..count)
            .map(|index| LayerIn {
                z: 0.2 * (index + 1) as f32,
                height: 0.2,
                changes: vec![ChangeIn {
                    old: index % 2,
                    new: 1 - index % 2,
                    purge_volume: 100.0,
                    tower_flush: 0.0,
                    nozzle_change: None,
                }],
                in_hand: None,
            })
            .collect()
    }

    /// The purge rows' feeds of the first tool change on layer `layer`.
    fn row_feeds(visits: &[Vec<Visit>], layer: usize) -> Vec<i32> {
        let change = visits[layer].iter().find(|v| v.is_tool_change).unwrap();
        let wipe = change.gcode.split("; CP TOOLCHANGE WIPE").nth(1).unwrap();
        let wipe = wipe.split("; WIPE_TOWER_END").next().unwrap();
        let mut feeds: Vec<i32> = wipe
            .lines()
            .filter(|l| l.starts_with("G1 X") && l.contains(" E") && l.contains(" F"))
            .filter_map(|l| l.split(" F").nth(1).and_then(|f| f.parse().ok()))
            .collect();
        // (The ironing at the start runs at the first row's speed.)
        feeds.dedup();
        feeds
    }

    #[test]
    fn what_the_tower_did_not_take_of_a_flush_goes_down_the_chute() {
        // Nothing asked of it, all of it laid, 20 mm³ short, less than 1 mm³
        // short, and never more than the flush itself.
        assert_eq!(super::chute_remainder(45.0, 0.0, 0.0), 0.0);
        assert_eq!(super::chute_remainder(45.0, 90.0, 140.0), 0.0);
        assert_eq!(super::chute_remainder(45.0, 90.0, 115.0), 20.0);
        assert_eq!(super::chute_remainder(45.0, 90.0, 134.5), 0.0);
        assert_eq!(super::chute_remainder(45.0, 90.0, 10.0), 90.0);
        let s = settings("");
        let mut given = layers(6);
        for layer in &mut given {
            layer.changes[0].purge_volume = 0.0;
            layer.changes[0].tower_flush = 90.0;
        }
        let planned = plan(&s, &given, 0).unwrap();
        for visit in lay(&planned, &s).unwrap().iter().flatten() {
            assert_eq!(visit.purge_volume, 0.0);
        }
    }

    #[test]
    fn each_layer_lays_its_wall_and_the_change_its_purge() {
        let s = settings("");
        let planned = plan(&s, &layers(20), 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        assert_eq!(visits.len(), 20);
        for layer in &visits {
            assert_eq!(
                layer.len(),
                1,
                "one visit a layer: the wall merged into the change"
            );
            let visit = &layer[0];
            assert!(visit.is_tool_change);
            assert!(visit.gcode.contains("[change_filament_gcode]"));
            assert!(visit.gcode.contains("; CP TOOLCHANGE WIPE"));
        }
        // The first layer's brim: 7 rectangles round the wall, 4 lines each.
        let first = &visits[0][0].gcode;
        assert!(first.matches("\nG1 X").count() > 28);
        // What the purge lays above the first layer is its prime volume,
        // 45 mm³ (in whole rows: at least that).
        let area = std::f32::consts::PI * 0.875 * 0.875;
        let laid: f32 = visits[1][0]
            .gcode
            .split("; CP TOOLCHANGE WIPE")
            .nth(1)
            .unwrap()
            .split("; WIPE_TOWER_END")
            .next()
            .unwrap()
            .lines()
            .filter_map(|l| l.split(" E").nth(1))
            .filter_map(|e| e.split(' ').next().and_then(|e| e.parse::<f32>().ok()))
            .filter(|e| *e > 0.0)
            .sum();
        assert!(laid * area > 44.0 && laid * area < 52.0, "{}", laid * area);
    }

    #[test]
    fn a_rack_printer_backs_the_speed_override_up_around_each_change() {
        // WipeTower.cpp `speed_override_backup` / `_restore`: `M220 B`
        // before and `M220 R` after each change, on a printer with a
        // nozzle rack only (measured: work/tower/h2c, one pair a change).
        let rack = settings(r#", "extruder_max_nozzle_count": ["1", "6"]"#);
        let visits = lay(&plan(&rack, &layers(3), 0).unwrap(), &rack).unwrap();
        let change = visits[1].iter().find(|v| v.is_tool_change).unwrap();
        assert!(change.gcode.contains("M220 B\nM220 S100\n"));
        assert!(change.gcode.contains("; WIPE_TOWER_END\nM220 R\n"));
        let s = settings("");
        let visits = lay(&plan(&s, &layers(3), 0).unwrap(), &s).unwrap();
        assert!(visits.iter().flatten().all(|v| !v.gcode.contains("M220 B")));
    }

    /// Nothing puts the speed set on the printer's screen back but Marlin,
    /// so nowhere else is it set to 100%.
    #[test]
    fn the_speed_set_on_the_printer_is_left_alone_on_klipper() {
        for (flavor, resets) in [("marlin", true), ("marlin2", true), ("klipper", false)] {
            let s = settings(&format!(r#", "gcode_flavor": "{flavor}""#));
            let visits = lay(&plan(&s, &layers(3), 0).unwrap(), &s).unwrap();
            let change = visits[1].iter().find(|v| v.is_tool_change).unwrap();
            assert_eq!(change.gcode.contains("M220 S100\n"), resets, "{flavor}");
        }
    }

    #[test]
    fn the_nozzle_cooled_for_the_change_is_heated_back_up_above_the_first_layer() {
        // The change G-code cools the nozzle by `filament_cooling_before_tower`;
        // the purge's first row heats it back up, though not on the first
        // layer (WipeTower.cpp `toolchange_Wipe`, "Wipe tower reheat before
        // wipe").
        let s = settings(r#", "filament_cooling_before_tower": ["10", "10"]"#);
        let planned = plan(&s, &layers(3), 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        let reheats = |layer: usize| {
            let change = visits[layer].iter().find(|v| v.is_tool_change).unwrap();
            (
                change.reheats_after_cooling,
                change.gcode.matches("reheat before wipe").count(),
            )
        };
        assert_eq!(reheats(0), (false, 0));
        assert_eq!(reheats(1), (true, 1));
        assert!(
            visits[1]
                .iter()
                .any(|v| v.gcode.contains("M104 T0 S220 N0 W ;Wipe tower reheat"))
        );
        // Nothing to heat back up where the change does not cool.
        let s = settings("");
        let visits = lay(&plan(&s, &layers(3), 0).unwrap(), &s).unwrap();
        assert!(visits.iter().flatten().all(|v| !v.gcode.contains("reheat")));
    }

    #[test]
    fn the_rows_ramp_up_and_hold_the_fifth_step() {
        let s = settings("");
        let planned = plan(&s, &layers(20), 0).unwrap();
        // 21 mm³/s at 0.0914 mm³/mm is past the 90 mm/s cap: 5400 mm/min,
        // which the rows never reach (Bambu Studio's map).
        let feeds = row_feeds(&lay(&planned, &s).unwrap(), 1);
        assert_eq!(feeds, [1782, 2025, 2473, 4725, 4775]);
    }

    #[test]
    fn a_wall_is_cut_open_where_a_purge_comes_in() {
        let square = Polygon {
            points: [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]
                .map(|(x, y)| edge_geom::Point2::from_mm(x, y))
                .to_vec(),
        };
        let pieces = cut_wall_gaps(
            &square,
            &[GapPoint {
                pos: (0.0, 5.0),
                is_left: true,
            }],
            1.25,
        );
        let length: f64 = pieces
            .iter()
            .flat_map(|piece| piece.windows(2))
            .map(|w| {
                edge_geom::unscaled(w[1].x - w[0].x).hypot(edge_geom::unscaled(w[1].y - w[0].y))
            })
            .sum();
        assert!((length - 37.5).abs() < 1e-3, "{length}");
        let ends: Vec<_> = pieces
            .iter()
            .flat_map(|p| [p[0], p[p.len() - 1]])
            .map(|p| {
                (
                    (edge_geom::unscaled(p.x) * 100.0).round(),
                    (edge_geom::unscaled(p.y) * 100.0).round(),
                )
            })
            .collect();
        assert!(
            ends.contains(&(0.0, 375.0)) && ends.contains(&(0.0, 625.0)),
            "{ends:?}"
        );
    }

    #[test]
    fn a_category_that_starts_higher_up_is_laid_solid_and_slow_where_it_starts() {
        let s = Settings::from_settings(
            &Config::from_json(
                r#"{"printer_model": "Bambu Lab A1", "prime_tower_width": "35",
                    "filament_type": ["PLA", "PLA", "PETG"],
                    "filament_diameter": ["1.75", "1.75", "1.75"]}"#,
            )
            .unwrap(),
            0,
        )
        .unwrap();
        // PLA changes throughout; PETG comes in at layer 10.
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
                    vec![change(index % 2, 1 - index % 2)]
                } else {
                    vec![change(index % 2, 2), change(2, 1 - index % 2)]
                },
                in_hand: None,
            })
            .collect();
        let planned = plan(&s, &input, 0).unwrap();
        let petg = planned.blocks.iter().find(|b| b.key == 300).unwrap();
        assert_eq!(petg.layer_types[10], LayerType::Contact);
        let visits = lay(&planned, &s).unwrap();
        // Below it the PETG block is filled solid by a PLA ("Solid"), and the
        // contact layer's purge ramps up towards 20 mm/s (its held fifth
        // step is 1100 mm/min).
        assert!(
            visits[10]
                .iter()
                .any(|v| v.is_contact && v.gcode.contains(" F1100"))
        );
        assert!(
            visits[9]
                .iter()
                .any(|v| v.gcode.contains("CP EMPTY GRID START"))
        );
    }

    #[test]
    fn a_filament_changed_away_from_the_tower_lays_what_the_tower_has_on_the_layer() {
        // Three filaments; one change on the tower, onto the second, and the
        // third come to away from it on the layers above.
        let s = Settings::from_settings(
            &Config::from_json(
                r#"{"printer_model": "Bambu Lab A1", "prime_tower_width": "35",
                    "filament_type": ["PLA", "PLA", "PLA"],
                    "filament_diameter": ["1.75", "1.75", "1.75"]}"#,
            )
            .unwrap(),
            0,
        )
        .unwrap();
        let mut input: Vec<LayerIn> = (0..12)
            .map(|index| LayerIn {
                z: 0.2 * (index + 1) as f32,
                height: 0.2,
                changes: Vec::new(),
                in_hand: (index > 0).then_some(2),
            })
            .collect();
        let change = |old, new| ChangeIn {
            old,
            new,
            purge_volume: 0.0,
            tower_flush: 0.0,
            nozzle_change: None,
        };
        input[0].changes = vec![change(0, 1)];
        // One more, which starts from what is in hand.
        input[11].changes = vec![change(2, 0)];
        let planned = plan(&s, &input, 0).unwrap();
        // It is there on the most layers, so the wall is its.
        assert_eq!(
            wall_filament(&s, &planned.layers, planned.start_tool, &planned.merged),
            Some(2)
        );
        let tools: Vec<Vec<(usize, usize)>> = (lay(&planned, &s).unwrap().iter())
            .map(|visits| {
                visits
                    .iter()
                    .map(|v| (v.initial_tool, v.new_tool))
                    .collect()
            })
            .collect();
        assert!(tools[0].contains(&(0, 1)), "{tools:?}");
        for layer in &tools[1..11] {
            assert!(!layer.is_empty() && layer.iter().all(|of| *of == (2, 2)));
        }
        assert!(tools[11].contains(&(2, 0)), "{tools:?}");
    }

    #[test]
    fn a_filament_loaded_twice_on_a_layer_is_purged_for_what_each_change_leaves() {
        // Layers of the print of different heights on one of the tower's:
        // onto filament 1 from 2 on the other nozzle, back, and onto it
        // again on its own. The reference takes the first change's purge
        // and ramming for the last one's too.
        let s = Settings::from_settings(
            &Config::from_json(super::super::plan::tests::H2D_TWO).unwrap(),
            0,
        )
        .unwrap();
        let mut input = super::super::plan::tests::across(layers(4));
        let across = input[1].changes[0];
        let (old, new) = (across.old, across.new);
        input[1].changes = vec![
            across,
            ChangeIn {
                old: new,
                new: old,
                purge_volume: 30.0,
                tower_flush: 0.0,
                nozzle_change: None,
            },
            ChangeIn {
                old,
                new,
                purge_volume: 77.0,
                tower_flush: 0.0,
                nozzle_change: None,
            },
        ];
        input[2].changes[0].old = new;
        input[2].changes[0].new = old;
        let planned = plan(&s, &input, 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        let laid: Vec<(f32, bool)> = (visits[1].iter())
            .filter(|visit| visit.is_tool_change)
            .map(|visit| (visit.purge_volume, visit.nozzle_change.is_some()))
            .collect();
        assert_eq!(
            laid,
            [(across.purge_volume, true), (30.0, false), (77.0, false)]
        );
    }

    #[test]
    fn a_block_the_next_layer_rams_into_gets_rows_to_ram_onto() {
        // Its fill lies along the rows laid on it, as where the next layer
        // purges into it, not across them (`next_layer_purges_into`).
        let json = super::super::plan::tests::H2D_TWO.replace(
            r#""filament_type": ["PLA", "PLA"]"#,
            r#""filament_type": ["PLA", "PETG"]"#,
        );
        let s = Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap();
        let mut input = super::super::plan::tests::across(layers(12));
        // A layer above with twice the changes: those below have room left.
        let more = [input[8].changes[0], input[9].changes[0]];
        input[8].changes.splice(..0, more);
        let planned = plan(&s, &input, 0).unwrap();
        assert_eq!(planned.blocks.len(), 2);
        // Onto the PETG, and from it to the PLA next: rammed in the one's
        // block, purged in the other's.
        let visits = lay(&planned, &s).unwrap();
        let mut fills = 0;
        for visit in &visits[6] {
            for fill in visit.gcode.split("; CP EMPTY GRID START").skip(1) {
                let fill = fill.split("; CP EMPTY GRID END").next().unwrap();
                fills += 1;
                assert!(fill.contains(" E"), "{fill}");
                assert!(
                    (fill.lines())
                        .filter(|line| line.contains(" E"))
                        .all(|line| line.contains(" X") && !line.contains(" Y")),
                    "{fill}"
                );
            }
        }
        assert_eq!(fills, 2);
    }

    #[test]
    fn a_change_between_two_rack_nozzles_tells_the_printer_and_travels_back() {
        // The H2C's rack: both filaments on the right extruder, on two of
        // its nozzles. The outgoing one rams its `_nc` length inside
        // `M632 S<new> M N` / `M633`, then goes back over the ramming lines
        // for `filament_ramming_travel_time_nc` inside a second pair, with
        // no pre-cooling without `enable_pre_heating` (WipeTower.cpp
        // `ramming`; measured: work/tower/h2c2, h2c_two_22_pn).
        let s = Settings::from_settings(
            &Config::from_json(&super::super::plan::tests::H2D_TWO.replace(
                r#""nozzle_temperature""#,
                r#""filament_change_length_nc": ["4", "4"],
                   "filament_ramming_travel_time_nc": ["5", "5"],
                   "filament_pre_cooling_temperature_nc": ["180", "180"],
                   "nozzle_temperature""#,
            ))
            .unwrap(),
            0,
        )
        .unwrap();
        let mut input = super::super::plan::tests::across(layers(4));
        for layer in &mut input {
            for change in &mut layer.changes {
                let nozzle = change.nozzle_change.as_mut().unwrap();
                nozzle.extruder_change = false;
                nozzle.old_nozzle = change.old as i32 + 1;
                nozzle.new_nozzle = change.new as i32 + 1;
                nozzle.old_extruder = 1;
            }
        }
        let planned = plan(&s, &input, 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        let change = visits[1].iter().find(|v| v.is_tool_change).unwrap();
        let ramming = change.nozzle_change.as_ref().unwrap();
        assert!(!ramming.extruder_change);
        let g = &ramming.gcode;
        assert!(
            g.contains("; NOZZLE_CHANGE_START OF1 NF0 ON2 NN1\nM632 S0 M N\nM633\n"),
            "{g}"
        );
        assert_eq!(g.matches("M632 S0 M N\n").count(), 2, "{g}");
        assert_eq!(g.matches("M633\n").count(), 2, "{g}");
        assert!(!g.contains("M104"), "{g}");
        // The travel back: moves without E between the second pair.
        let back = &g[g.rfind("M632").unwrap()..g.rfind("M633").unwrap()];
        assert!(back.lines().skip(1).count() > 1, "{g}");
        assert!(back.lines().skip(1).all(|l| !l.contains(" E")), "{g}");
        assert!(
            g.ends_with("M633\n; NOZZLE_CHANGE_END OF1 NF0 ON2 NN1\n"),
            "{g}"
        );
        // No wipe back along the last line: the travel took its place.
        assert!(ramming.wipe_path.is_empty());
    }

    /// A toolchanger's own change G-code cools nothing before the tower, so
    /// nothing is heated again; where it does, it is the tool that primes.
    #[test]
    fn a_toolchanger_reheats_the_tool_that_was_cooled() {
        let reheats = |gcode: &str| -> Vec<String> {
            let more = format!(
                r#""change_filament_gcode": "{gcode}",
                "filament_cooling_before_tower": ["10", "10"], "nozzle_temperature""#
            );
            let four = super::super::plan::tests::H2D_TWO
                .replace("Bambu Lab H2D", "Snapmaker U1")
                .replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.4", "0.4", "0.4"]"#)
                .replace(
                    r#""filament_map": ["1", "2"]"#,
                    r#""filament_map": ["1", "1"]"#,
                )
                .replace(r#""nozzle_temperature""#, &more);
            let s = Settings::from_settings(&Config::from_json(&four).unwrap(), 0).unwrap();
            let planned = plan(&s, &layers(4), 0).unwrap();
            let visits = lay(&planned, &s).unwrap();
            (visits.iter().flatten())
                .flat_map(|visit| visit.gcode.lines())
                .filter(|line| line.contains("reheat before wipe"))
                .map(|line| line.split(" S").next().unwrap_or("").to_owned())
                .collect()
        };
        assert_eq!(reheats("T[next_extruder]"), Vec::<String>::new());
        let named = reheats("M104 S{filament_cooling_before_tower[0]}");
        assert!(named.contains(&"M104 T0".to_owned()), "{named:?}");
        assert!(named.contains(&"M104 T1".to_owned()), "{named:?}");
    }

    #[test]
    fn a_change_onto_the_other_nozzle_carries_the_ramming_and_reheats_its_own_nozzle() {
        let s = Settings::from_settings(
            &Config::from_json(&super::super::plan::tests::H2D_TWO.replace(
                r#""nozzle_temperature""#,
                r#""filament_cooling_before_tower": ["10", "10"], "nozzle_temperature""#,
            ))
            .unwrap(),
            0,
        )
        .unwrap();
        let planned = plan(&s, &super::super::plan::tests::across(layers(4)), 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        let change = visits[1].iter().find(|v| v.is_tool_change).unwrap();
        let ramming = change.nozzle_change.as_ref().unwrap();
        assert!(ramming.extruder_change);
        // The markers round one ramming line at the ramming width and
        // feed, onto the plate on the first layer at its speed.
        assert!(
            ramming
                .gcode
                .contains("; NOZZLE_CHANGE_START OF1 NF0 ON1 NN0\n")
        );
        assert!(ramming.gcode.contains("; LINE_WIDTH: 1.000000\n"));
        assert_eq!(ramming.gcode.matches(" E").count(), 1, "{}", ramming.gcode);
        assert!(
            ramming
                .gcode
                .ends_with("; NOZZLE_CHANGE_END OF1 NF0 ON1 NN0\n")
        );
        assert_eq!(ramming.wipe_path.len(), 2);
        // The purge announces its own width after it, and reheats the
        // nozzle filament 0 prints from: physical extruder 1.
        assert!(
            change
                .gcode
                .contains("; CP TOOLCHANGE WIPE\n; LINE_WIDTH: 0.500000\n")
        );
        assert!(
            change
                .gcode
                .contains("M104 T1 S220 N0 W ;Wipe tower reheat before wipe")
        );
        let first = visits[0].iter().find(|v| v.is_tool_change).unwrap();
        let rows: Vec<&str> = first
            .nozzle_change
            .as_ref()
            .unwrap()
            .gcode
            .lines()
            .filter(|l| l.contains(" E"))
            .collect();
        assert!(rows[0].ends_with(" F3000"), "{rows:?}");
    }

    /// In slabs (`set_multi_diameter_print`): each block's lines and the wall
    /// stand one on the other from the bed to the top, with no gap and no
    /// overlap, and each slab is one its nozzle lays.
    #[test]
    fn in_slabs_every_block_and_the_wall_are_laid_whole() {
        use super::super::merge::Ladder;
        let json =
            super::super::plan::tests::H2D_TWO.replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.8"]"#);
        let mut s = Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap();
        let ladder = |min, max, band| Ladder { min, max, band };
        let ladders = vec![ladder(0.08, 0.28, 1), ladder(0.16, 0.56, 2)];
        s.slabs = Some(Slabs {
            grid: 0.1,
            foundation: true,
            ladders: ladders.clone(),
        });
        // A change every `step` layers, and none on the others.
        for step in [2, 3, 4, 5] {
            let mut changes = super::super::plan::tests::across(layers(24));
            let mut in_hand = 0;
            for (at, layer) in changes.iter_mut().enumerate() {
                (layer.z, layer.height) = (0.1 * (at + 1) as f32, 0.1);
                // The larger nozzle comes on no layer under its slabs.
                if at % step == 0 && at > 0 {
                    (layer.changes[0].old, layer.changes[0].new) = (in_hand, 1 - in_hand);
                    in_hand = 1 - in_hand;
                } else {
                    layer.changes.clear();
                }
            }
            let planned = plan(&s, &changes, 0).unwrap();
            let merged = &planned.merged;
            assert!(merged.active, "{step}");
            let top = |at: usize| planned.layers[at].z;
            // The wall, drawn on the top layer of each of its slabs.
            let mut under = top(0);
            for at in 1..planned.layers.len() {
                if merged.is_skipped(at) || merged.wall_is_reserved(at) {
                    continue;
                }
                let height = merged.wall_height[at];
                let tool = merged.wall_filament[at].unwrap();
                assert!((top(at) - height - under).abs() < 1e-4, "{step}, {at}");
                let own = ladders[tool];
                assert!(height > own.min - 1e-3 && height < own.max + 1e-3);
                under = top(at);
            }
            let visits = lay(&planned, &s).unwrap();
            assert_eq!(visits.len(), planned.layers.len());
            for (at, visits) in visits.iter().enumerate() {
                assert!(visits.is_empty() || !merged.is_skipped(at));
                for purge in visits.iter().filter(|visit| visit.is_tool_change) {
                    let new = planned.layers[at].changes[0].new;
                    let own = ladders[new];
                    let height = purge.layer_height;
                    assert!(
                        height > own.min - 1e-3 && height < own.max + 1e-3,
                        "{step}: {height} at {at}"
                    );
                }
            }
        }
    }

    /// In slabs on a rack whose hotends count as extruders, the end of a
    /// visit is slowed by what its own nozzle lays: a slab of two layers that
    /// reaches down to the bed is not, though its layer is the second, and
    /// the next is (WipeTower.cpp `generate_new`).
    #[test]
    fn a_visits_end_is_slowed_but_on_a_slab_on_the_bed() {
        use super::super::merge::Ladder;
        let json =
            super::super::plan::tests::H2D_TWO.replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.8"]"#);
        let mut s = Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap();
        let ladder = |min, max, band| Ladder { min, max, band };
        s.slabs = Some(Slabs {
            grid: 0.2,
            foundation: false,
            ladders: vec![ladder(0.08, 0.28, 1), ladder(0.16, 0.56, 2)],
        });
        let mut changes = super::super::plan::tests::across(layers(8));
        for (at, layer) in changes.iter_mut().enumerate() {
            (layer.z, layer.height) = (0.2 * (at + 1) as f32, 0.2);
            // Each nozzle in turn on every second layer.
            if at % 2 == 0 {
                layer.changes.clear();
            } else {
                (layer.changes[0].old, layer.changes[0].new) = (at / 2 % 2, 1 - at / 2 % 2);
            }
        }
        let laid = |s: &Settings| {
            let planned = plan(s, &changes, 0).unwrap();
            let visits = lay(&planned, s).unwrap();
            let on_bed: Vec<Vec<bool>> = (visits.iter().enumerate())
                .map(|(at, visits)| {
                    let own = |visit: &Visit| {
                        let height = planned.merged.height(s, visit.new_tool, at, 0.2);
                        planned.on_bed(at, height)
                    };
                    visits.iter().map(own).collect()
                })
                .collect();
            (on_bed, visits)
        };
        let (on_bed, plain) = laid(&s);
        s.tail = Some(super::super::Tail {
            volume: 10.0,
            factor: 0.5,
        });
        let (_, slowed) = laid(&s);
        let mut told = [0, 0];
        for (at, beds) in on_bed.iter().enumerate() {
            for (nth, bed) in beds.iter().enumerate() {
                let same = plain[at][nth].gcode == slowed[at][nth].gcode;
                assert_eq!(same, *bed || !plain[at][nth].lays(), "{at} {nth}");
                told[usize::from(*bed && at > 0)] += 1;
            }
        }
        assert!(told[0] > 0 && told[1] > 0, "{told:?}");
    }

    /// A purge on a layer the nozzle has no height for, the second of 0.1 mm
    /// for a 0.8 mm nozzle, goes to the lane that is there and does not make
    /// the tower deeper by one of its own.
    #[test]
    fn a_purge_too_thin_for_its_nozzle_opens_no_lane() {
        use super::super::merge::Ladder;
        let json =
            super::super::plan::tests::H2D_TWO.replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.8"]"#);
        let mut s = Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap();
        let ladder = |min, max, band| Ladder { min, max, band };
        s.slabs = Some(Slabs {
            grid: 0.1,
            foundation: true,
            ladders: vec![ladder(0.08, 0.28, 1), ladder(0.16, 0.56, 2)],
        });
        let mut changes = super::super::plan::tests::across(layers(12));
        for (at, layer) in changes.iter_mut().enumerate() {
            (layer.z, layer.height) = (0.1 * (at + 1) as f32, 0.1);
            // To the larger nozzle on the second layer, back on the fourth.
            if at % 2 == 0 {
                layer.changes.clear();
            } else {
                (layer.changes[0].old, layer.changes[0].new) = (at / 2 % 2, 1 - at / 2 % 2);
            }
        }
        let planned = plan(&s, &changes, 0).unwrap();
        let lanes: Vec<i32> = (planned.merged.lanes.iter())
            .filter_map(|lanes| lanes.get(&1).copied())
            .collect();
        assert!(!lanes.is_empty());
        assert!(lanes.iter().all(|lane| *lane == 0), "{lanes:?}");
    }

    /// Nozzles of two sizes (0.4 + 0.6, filament 1 on the 0.6): the purge
    /// of filament 1 is laid and announced at 0.75 mm and the width goes
    /// back to the structure's 0.5 after it; the ramming of filament 1
    /// leaving lies between its own lines (WipeTower.cpp
    /// `toolchange_wipe_new`, `ramming`).
    #[test]
    fn on_nozzles_of_two_sizes_each_purge_is_laid_at_its_own_width() {
        let json =
            super::super::plan::tests::H2D_TWO.replace(r#"["0.4", "0.4"]"#, r#"["0.4", "0.6"]"#);
        let s = Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap();
        let planned = plan(&s, &super::super::plan::tests::across(layers(4)), 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        // Layer 2 changes from filament 0 to 1, layer 3 back.
        let changes: Vec<&Visit> = visits[2..4]
            .iter()
            .flat_map(|layer| layer.iter().filter(|v| v.is_tool_change))
            .collect();
        let wide = changes
            .iter()
            .find(|v| {
                v.gcode
                    .contains("; CP TOOLCHANGE WIPE\n; LINE_WIDTH: 0.750000\n")
            })
            .expect("a purge at the 0.6 nozzle's width");
        let start = wide.gcode.find("; CP TOOLCHANGE WIPE").unwrap();
        let end = start + wide.gcode[start..].find("; WIPE_TOWER_END").unwrap();
        let after = &wide.gcode[start..end];
        assert_eq!(
            after.matches("; LINE_WIDTH: 0.500000").count(),
            1,
            "{after}"
        );
        // The 0.4's purge keeps the structure width; after the ramming of
        // the 0.6 it announces it again.
        let narrow = changes
            .iter()
            .find(|v| {
                !v.gcode
                    .contains("; CP TOOLCHANGE WIPE\n; LINE_WIDTH: 0.750000")
            })
            .expect("a purge at the 0.4 nozzle's width");
        let ramming = narrow.nozzle_change.as_ref().unwrap();
        assert!(
            ramming.gcode.contains("; LINE_WIDTH: 1.200000\n"),
            "{}",
            ramming.gcode
        );
        assert!(
            narrow
                .gcode
                .contains("; CP TOOLCHANGE WIPE\n; LINE_WIDTH: 0.500000\n")
        );
    }

    #[test]
    fn with_bambus_interface_features_a_contact_purge_starts_outside_the_tower() {
        // Two nozzles, a PETG of its own block coming in at layer 10:
        // its purge there is a contact one, which with Bambu's interface
        // features starts `filament_tower_interface_pre_extrusion_dist`
        // (here 10 mm) outside the tower and runs in through a gap cut on
        // that layer and the three below (`contact_run_in_start`,
        // `get_wall_skip_points`).
        let read = |features: &str| {
            Settings::from_settings(
                &Config::from_json(&format!(
                    r#"{{"printer_model": "Bambu Lab H2D", "prime_tower_width": "35",
                        "nozzle_diameter": ["0.4", "0.4"], "filament_map": ["1", "1", "2"],
                        "filament_type": ["PLA", "PLA", "PETG"],
                        "filament_diameter": ["1.75", "1.75", "1.75"],
                        "enable_tower_interface_features": "{features}"}}"#
                ))
                .unwrap(),
                0,
            )
            .unwrap()
        };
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
                    vec![change(index % 2, 1 - index % 2)]
                } else {
                    vec![change(index % 2, 2), change(2, 1 - index % 2)]
                },
                in_hand: None,
            })
            .collect();
        let start = |features: &str| {
            let s = read(features);
            assert_eq!(s.interface_features, features == "1");
            let planned = plan(&s, &input, 0).unwrap();
            let visits = lay(&planned, &s).unwrap();
            let contact = visits[10]
                .iter()
                .find(|v| v.is_contact)
                .expect("a contact change on layer 10");
            (contact.tool_change_start_pos, planned.skip_points.clone())
        };
        let (off, gaps_off) = start("0");
        let (on, gaps_on) = start("1");
        // Layer 10 starts its purges on the right (10 % 4 == 2), 10 mm out.
        assert!((on.0 - (off.0 + 10.0)).abs() < 1e-3, "{off:?} {on:?}");
        assert_eq!(on.1, off.1);
        // And its gap is cut on the three layers below too.
        for below in 7..10 {
            assert_eq!(
                gaps_on[below].len(),
                gaps_off[below].len() + 1,
                "layer {below}"
            );
        }
    }

    /// Two kinds of filament in turn, layer by layer, on one nozzle.
    fn between_kinds(more: &str) -> (Settings, Plan, Vec<Vec<Visit>>) {
        let s = settings(&format!(
            r#", "filament_type": ["PLA", "PETG"], "wipe_tower_wall_type": "rectangle",
                "prime_tower_brim_width": "3",
                "filament_tower_interface_print_temp": ["-1", "260"],
                "nozzle_temperature_range_high": ["240", "270"],
                "filament_tower_interface_pre_extrusion_length": ["0", "4"]{more}"#
        ));
        let planned = plan(&s, &layers(12), 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        (s, planned, visits)
    }

    /// The same push, by Edge's prime and as a contact of Bambu's does it.
    #[test]
    fn a_push_at_a_contact_is_no_prime() {
        let writer = || Writer::new(0.2, 0.5, 0.04, 0, (0.0, 0.0), false, 0.0, vec![15.0]);
        let (mut edges, mut bambus) = (writer(), writer());
        edges.prime(2.0, 100.0);
        bambus.retract(-2.0, 100.0);
        assert!(edges.gcode.ends_with("G1 E2.0000 F100\n"));
        assert_eq!(edges.gcode, bambus.gcode);
        assert_eq!((edges.primed, bambus.primed), (2.0, 0.0));
    }

    /// What Edge's extra prime pushes out counts as used filament.
    #[test]
    fn the_extra_prime_counts_as_used() {
        let of = |more: &str| -> (f32, usize) {
            let (_, _, visits) = between_kinds(more);
            let visits = || visits.iter().flatten();
            let pushed = visits().map(|visit| {
                let pushes = |line: &&str| line.starts_with("G1 E") && line.ends_with(" F100");
                visit.gcode.lines().filter(pushes).count()
            });
            (visits().map(|visit| visit.primed).sum(), pushed.sum())
        };
        assert_eq!(of(""), (0.0, 0));
        // Eleven of 2 mm, and 4 mm more for each of the five onto PETG.
        let (primed, pushes) = of(r#", "wipe_tower_interface_extra_prime": "1""#);
        assert_eq!((primed, pushes), (42.0, 11));
    }

    const INTERFACES: &str = r#", "wipe_tower_interface_temp": "1",
        "wipe_tower_interface_run_in": "1", "wipe_tower_interface_extra_prime": "1""#;

    #[test]
    fn an_interface_is_heated_primed_and_run_into_from_outside() {
        let (s, planned, visits) = between_kinds(INTERFACES);
        let change = |layer: usize| visits[layer].iter().find(|v| v.is_tool_change).unwrap();
        // Not on the tower's first layer.
        assert!(!change(0).gcode.contains("tower interface"));
        let of = change(4);
        let order: Vec<usize> = [
            "; tower interface\n",
            "M109 S260 ; tower interface temperature\n",
            "; tower interface run-in\n",
            "G1 E6.0000 F100\n",
            "TOOLCHANGE WIPE",
            "M104 S220 ; tower interface done, normal temperature\n",
        ]
        .map(|what| {
            of.gcode
                .find(what)
                .unwrap_or_else(|| panic!("{what}: {}", of.gcode))
        })
        .to_vec();
        assert!(order.is_sorted(), "{order:?}");
        assert!(!of.reheats_after_cooling);
        // The hotter of the two is waited for after the purge as well.
        let (_, _, cooler) = between_kinds(&format!(
            r#"{INTERFACES}, "nozzle_temperature": ["250", "250"]"#
        ));
        let onto_pla = (cooler[5].iter()).find(|v| v.is_tool_change).unwrap();
        assert!(
            onto_pla
                .gcode
                .contains("M109 S240 ; tower interface temperature\n")
        );
        assert!(onto_pla.gcode.contains("M109 S250 ; tower interface done"));
        // The filament pushed out stands 10 mm out from the wall, and the
        // room is kept round the tower.
        let run_in = of.gcode.split("; tower interface run-in\n").nth(1).unwrap();
        let x = |line: &str| -> f32 {
            let word = line.split_whitespace().find_map(|w| w.strip_prefix('X'));
            word.unwrap().parse().unwrap()
        };
        let outside = x(run_in.lines().nth(1).unwrap());
        let cross = planned.layers[4].changes[0].start_point.0;
        assert!(
            ((outside - cross).abs() - 10.0).abs() < 0.01,
            "{outside} {cross}"
        );
        assert!(outside < 0.0 || outside > s.width);
        assert_eq!(planned.laid_brim(), 10.25);
        assert!(planned.brim_loops_width() < 4.0);
        // Its way crosses the wall of its layer and three below, and no line
        // of theirs, the brim's loops with them.
        for layer in 1..12 {
            assert!(!planned.run_in_gaps[layer].is_empty());
        }
        assert!((1..4).any(|layer| planned.brim_loops(layer) > 0));
        let (y, side) = (planned.layers[4].changes[0].start_point.1, cross);
        for (layer, laid) in visits.iter().enumerate().take(5).skip(1) {
            let wall = laid.iter().find(|v| v.is_finish_first).unwrap();
            let mut at = (f32::MAX, f32::MAX);
            for line in wall.gcode.lines().filter(|line| line.starts_with("G1 ")) {
                let word = |letter: char| {
                    (line.split_whitespace())
                        .find_map(|w| w.strip_prefix(letter))
                        .and_then(|v| v.parse::<f32>().ok())
                };
                let to = (word('X').unwrap_or(at.0), word('Y').unwrap_or(at.1));
                let beside = (to.0 - side).abs() < 4.0 && (to.0 - at.0).abs() < 0.01;
                if word('E').is_some() && beside {
                    let (low, high) = (at.1.min(to.1), at.1.max(to.1));
                    let shift = planned.y_shifts[layer] - planned.y_shifts[4];
                    let y = y - shift + planned.y_shifts[layer] + planned.rib_offset.1;
                    assert!(y <= low || y >= high, "layer {layer}: {line}");
                }
                at = to;
            }
        }
    }

    #[test]
    fn only_what_an_interface_option_asks_for_is_done() {
        let (_, _, plain) = between_kinds("");
        let gcode = |visits: &[Vec<Visit>]| -> String {
            visits.iter().flatten().map(|v| v.gcode.as_str()).collect()
        };
        assert!(!gcode(&plain).contains("tower interface"));
        // Bambu's own switch comes first where it acts, on two nozzles only.
        let (s, ..) = between_kinds(&format!(
            r#"{INTERFACES}, "enable_tower_interface_features": "1""#
        ));
        assert!(s.interfaces.any() && !s.interface_features);
        // Primed on the spot without the run-in, and nothing else changed.
        let (_, planned, primed) = between_kinds(r#", "wipe_tower_interface_extra_prime": "1""#);
        assert!(planned.run_in_gaps.iter().all(Vec::is_empty) && planned.run_in_room == 0.0);
        let text = gcode(&primed);
        assert!(text.contains("G1 E6.0000 F100\n") && text.contains("G1 E2.0000 F100\n"));
        assert!(!text.contains("M109") && !text.contains("run-in"));
        // Cooled down while the tower is laid.
        let (_, _, cooled) = between_kinds(
            r#", "wipe_tower_interface_temp": "1",
                "enable_tower_interface_cooldown_during_tower": "1""#,
        );
        let change = cooled[4].iter().find(|v| v.is_tool_change).unwrap();
        assert!(change.gcode.contains(
            "M109 S260 ; tower interface temperature\n\
             M104 S220 ; tower interface cool down during tower\n"
        ));
        assert!(!change.gcode.contains("tower interface done"));
        // By the nozzle: no interface runs in.
        let (s, planned, _) = between_kinds(
            r#", "wipe_tower_interface_run_in": "1",
                "wipe_tower_run_in_trigger": "nozzle_change""#,
        );
        assert!(s.entry_run_in && !s.interfaces.any() && planned.run_in_room == 0.0);
    }

    #[test]
    fn a_change_of_nozzle_runs_in_from_outside_the_wall() {
        let read = |more: &str| {
            let json = super::super::plan::tests::H2D_TWO.replace(
                r#""nozzle_temperature""#,
                &format!(r#"{more} "nozzle_temperature""#),
            );
            let s = Settings::from_settings(&Config::from_json(&json).unwrap(), 0).unwrap();
            let planned = plan(&s, &super::super::plan::tests::across(layers(12)), 0).unwrap();
            let visits = lay(&planned, &s).unwrap();
            (planned, visits)
        };
        const ON: &str = r#""wipe_tower_interface_run_in": "1",
            "wipe_tower_run_in_trigger": "nozzle_change","#;
        let (plain, without) = read("");
        let (planned, visits) = read(ON);
        assert_eq!(planned.laid_brim(), 10.25);
        assert_eq!(plain.skip_points, planned.skip_points);
        let change = |visits: &[Vec<Visit>], layer: usize| {
            visits[layer]
                .iter()
                .find(|v| v.is_tool_change)
                .unwrap()
                .clone()
        };
        assert!(change(&visits, 0).run_in.is_none());
        for layer in 1..12 {
            let (with, without) = (change(&visits, layer), change(&without, layer));
            let run_in = with.run_in.unwrap();
            // The purge itself is the same.
            assert_eq!(with.gcode, without.gcode);
            assert_eq!(run_in.end, with.tool_change_start_pos);
            assert_eq!(run_in.start.1, run_in.end.1);
            assert!(((run_in.start.0 - run_in.end.0).abs() - 10.0).abs() < 1e-3);
            assert!(run_in.start.0 < 0.0 || run_in.start.0 > planned.width);
            assert!((run_in.e - 5.0 * with.flow).abs() < 1e-3);
        }
        // Too short to clear the wall, it starts as far out of it as is kept
        // free: the brim, and two nozzles' width.
        let short =
            format!(r#"{ON} "filament_tower_interface_pre_extrusion_dist": ["0.4", "0.4"],"#);
        let (planned, visits) = read(&short);
        let run_in = change(&visits, 6).run_in.unwrap();
        let out = (run_in.start.0 - run_in.end.0).abs();
        assert!(
            out > planned.brim_width + 0.8 && out < planned.brim_width + 6.0,
            "{out}"
        );
        // After a scrape it starts where that ends.
        let (_, visits) = read(&format!(r#"{ON} "prime_tower_side_scrape": "1","#));
        let scraped = change(&visits, 11);
        let run_in = scraped.run_in.unwrap();
        assert!(scraped.scrape.is_some() && scraped.tool_change_start_pos != run_in.start);
        let before = scraped.gcode.split(SCRAPED).next().unwrap();
        let last = before
            .lines()
            .rfind(|line| line.starts_with("G1 X"))
            .unwrap();
        assert!(
            last.contains(&format!("X{}", fixed(f64::from(run_in.start.0), 3))),
            "{last}"
        );
    }

    #[test]
    fn a_smooth_timelapse_lays_the_wall_on_its_own_first() {
        let s = settings(r#", "timelapse_type": "1""#);
        let planned = plan(&s, &layers(4), 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        for layer in &visits {
            assert_eq!(layer.len(), 2, "the wall, then the change");
            assert!(!layer[0].is_tool_change && layer[1].is_tool_change);
            assert!(layer[0].gcode.contains("; WIPE_TOWER_START"));
        }
    }

    #[test]
    fn a_smooth_timelapse_lays_only_the_wall_above_the_last_change() {
        // Print.cpp `_make_wipe_tower`: a layer above the last tool change
        // has no fill (`set_last_layer_extruder_fill(false)`); one at or
        // below it keeps its fill.
        let s = settings(r#", "timelapse_type": "1""#);
        let mut input = layers(2);
        input.extend((2..5).map(|index| LayerIn {
            z: 0.2 * (index + 1) as f32,
            height: 0.2,
            changes: Vec::new(),
            in_hand: None,
        }));
        let planned = plan(&s, &input, 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        for (layer, visits) in visits.iter().enumerate().skip(2) {
            assert!(!visits.is_empty(), "layer {layer} lays its wall");
            let grid = visits
                .iter()
                .any(|v| v.gcode.contains("CP EMPTY GRID START"));
            assert!(!grid, "layer {layer} has no fill");
        }
    }

    #[test]
    fn a_scrape_goes_down_beside_a_tower_whose_wall_stays_as_deep() {
        let one = |filaments: &str| -> (Plan, Vec<Vec<Visit>>) {
            let s = settings(filaments);
            // Changes for a while, a pause, and one more.
            let mut input = layers(30);
            for layer in &mut input[20..29] {
                layer.changes.clear();
            }
            let planned = plan(&s, &input, 0).unwrap();
            let visits = lay(&planned, &s).unwrap();
            (planned, visits)
        };
        const ON: &str = r#", "prime_tower_side_scrape": "1", "prime_tower_brim_width": "1.5",
            "wipe_tower_wall_type": "rib""#;
        let (planned, visits) = one(ON);
        assert!((planned.layers.iter()).all(|layer| layer.depth == planned.depth));
        let scraped = |layer: usize| visits[layer].iter().find_map(|visit| visit.scrape);
        // Not in the way of the brim, a loop less a layer, nor on the bed.
        let brimmed = (0..30)
            .rev()
            .find(|at| planned.brim_loops(*at) > 0)
            .unwrap();
        assert!(brimmed > 0);
        let floor = planned.layers[brimmed].z + 0.4;
        for layer in 0..20 {
            let z = planned.layers[layer].z;
            match scraped(layer) {
                Some(height) => {
                    assert!(height.low >= floor - 1e-5 && height.low >= z - 1.5 - 1e-5);
                    assert!((height.depth - (z - height.low)).abs() < 1e-5);
                }
                None => assert!(z <= floor + 1e-4, "layer {layer} of {z}"),
            }
        }
        assert!(scraped(19).is_some() && scraped(29).is_some() && scraped(25).is_none());
        // The nozzle is taken to where the scrape starts, outside the wall,
        // and the filament pushed on where the purge starts.
        let change = (visits[19].iter()).find(|v| v.is_tool_change).unwrap();
        assert_eq!(change.start_pos, change.tool_change_start_pos);
        let area = planned.wall_box(19);
        let y = change.start_pos.1 - planned.rib_offset.1;
        assert!(y > area.top + 2.1 || y < area.bottom - 2.1, "{y}");
        let order: Vec<usize> = [
            "[filament_start_gcode]",
            "SIDE SCRAPE",
            SCRAPE_LOW,
            SCRAPE_TOP,
            SCRAPED,
            "TOOLCHANGE WIPE",
        ]
        .map(|what| change.gcode.find(what).unwrap())
        .to_vec();
        assert!(order.is_sorted(), "{order:?}");
        // Its first layer is laid solid, for the push to have hold.
        let first = |visits: &[Vec<Visit>]| -> usize {
            (visits[0].iter())
                .map(|v| v.gcode.matches(" E").count())
                .sum()
        };
        let (plain, without) =
            one(r#", "prime_tower_brim_width": "1.5", "wipe_tower_wall_type": "rib""#);
        assert!(first(&visits) > first(&without));
        assert!((plain.layers.iter()).any(|layer| layer.depth < plain.depth));
        assert!(without.iter().flatten().all(|visit| visit.scrape.is_none()));
    }

    #[test]
    fn a_tower_for_the_photos_alone_is_its_wall_on_every_layer() {
        // One filament: nothing is purged, and what is not done yet for
        // changes, here on four nozzles, does not stand in its way.
        let s = settings(
            r#", "timelapse_type": "1",
                "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"]"#,
        );
        let mut input = layers(4);
        assert!(plan(&s, &input, 0).is_err());
        for layer in &mut input {
            layer.changes.clear();
        }
        let planned = plan(&s, &input, 0).unwrap();
        let visits = lay(&planned, &s).unwrap();
        assert_eq!(visits.len(), 4);
        for (layer, visits) in visits.iter().enumerate() {
            assert!(!visits.is_empty(), "layer {layer} lays its wall");
            assert!(visits.iter().all(|visit| !visit.is_tool_change));
            let grid = (visits.iter()).any(|v| v.gcode.contains("CP EMPTY GRID START"));
            assert!(!grid, "layer {layer} has no fill");
        }
    }
}
