//! Bambu's prime tower (the reference's Type 1, WipeTower.cpp) written into
//! the file: one visit of the tower, as its writer wrote it in the tower's
//! own frame (edge-tower `type1::lay`), moved to the tower's place and with
//! the change of filament made where its placeholders say (GCode.cpp
//! `WipeTowerIntegration::append_tcr`, `post_process_wipe_tower_moves`).

use std::fmt::Write as _;
use std::io::{self, Write};

use edge_geom::{Point2, unscaled};

use crate::{GcodeError, Layer, Lift, Value, Writer, distance};
use edge_extrusion::tower_marks::{
    LAST_LOOP, PACE_END, PACE_START, SCRAPE_LOW, SCRAPE_TOP, SCRAPED,
};

/// One visit of Bambu's tower (`ToolChangeResult`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TowerVisit {
    /// What the tower's writer wrote, in its frame: millimetres from the
    /// tower's corner, the rib offset and the layer's y shift applied.
    pub gcode: String,
    /// Where the tower's corner is on the bed, in mm (`m_wipe_tower_pos`).
    pub origin: [f64; 2],
    /// Where the visit starts, where its purge starts after the change,
    /// and where it ends, on the bed.
    pub start: Point2,
    pub change_start: Point2,
    pub end: Point2,
    /// Where the purge starts, in mm, worked in single precision as the
    /// reference's `tool_change_start_pos` is (for the H2C's heating point).
    pub change_start_mm: [f64; 2],
    /// Where the nozzle wipes leaving the tower, on the bed.
    pub wipe_path: Vec<Point2>,
    /// The filament its lines take, in mm for each mm: what its last loop
    /// is to be laid at goes by it (`Layer::time_tower`).
    pub flow: f64,
    /// The visit starts with the tower's own lines, not with the change
    /// (`is_finish_first`): the nozzle is taken to it first.
    pub finish_first: bool,
    /// It changes filament.
    pub tool_change: bool,
    /// What the change has left to flush, in mm³, where some of it goes
    /// into the print (`flush_into_support`). None for all of it.
    pub flush: Option<f64>,
    /// Where the tower takes the change's flush (`flush_into_prime_tower`):
    /// what it left of it for the change G-code, in mm³, as it is
    /// (`purge_volume`). None where the change G-code flushes.
    pub chute: Option<f64>,
    /// The change G-code may cool the nozzle before the purge, which then
    /// heats it back up (`reheats_after_cooling`).
    pub reheats_after_cooling: bool,
    /// The change is on a contact layer of its block (`is_contact`): with
    /// Bambu's interface features a prime tower interface.
    pub is_contact: bool,
    /// Onto another nozzle: the outgoing filament's ramming, laid before
    /// the change (`nozzle_change_result`).
    pub nozzle_change: Option<TowerRamming>,
    /// The nozzle scrapes on the tower's side before the purge, which starts
    /// where that ends (`side_scrape`): how far down it goes and what it
    /// comes up to, in mm above the bed. `change_start` is then where the
    /// scrape starts.
    pub scrape: Option<[f64; 2]>,
    /// After a change of nozzle the head comes down outside the wall and
    /// lays a thin line in to where the purge starts (`entry_run_in`).
    pub run_in: Option<TowerRunIn>,
    /// Where the change G-code takes the head beside the tower on its way
    /// back, in mm on the bed (`wipe_avoid_pos_x`: 3 mm right of the
    /// tower's first layer, else left of it, within X 100 to 250, else
    /// 110).
    pub wipe_avoid_x: f64,
}

/// A way in from outside the tower: where it starts on the bed, where it
/// ends in the frame of the tower's own lines, and the filament on it, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TowerRunIn {
    pub start: Point2,
    pub end: [f64; 2],
    pub filament: f64,
}

/// How fast that is laid, in mm/min (GCode.cpp `WT_RUN_IN_SPEED`).
const RUN_IN_SPEED: f64 = 600.0;

/// How a hotend put away with nothing to ram cools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cools {
    /// With no move, its heater left to the printer or the pre-heating of
    /// the file (`heater_off_only`).
    HeaterOff,
    /// On the way over the rows the next filament purges
    /// (`zero_flush_idle_cooling`).
    Travelling,
}

/// The ramming of the filament put away before a change onto another
/// nozzle (WipeTower.cpp `ramming`, `NozzleChangeResult`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TowerRamming {
    /// What the tower's writer wrote, in its frame.
    pub gcode: String,
    /// Where it starts and ends on the bed.
    pub start: Point2,
    pub end: Point2,
    /// Where the nozzle wipes after it, on the bed.
    pub wipe_path: Vec<Point2>,
    /// It rams nothing and only cools the hotend put away.
    pub cools: Option<Cools>,
}

/// A word's number in a G-code line.
fn word(line: &str, letter: char) -> Option<f64> {
    line.split_whitespace()
        .skip(1)
        .find_map(|w| w.strip_prefix(letter).and_then(|n| n.parse().ok()))
}

impl Writer<'_> {
    /// Writes one visit of Bambu's tower for `layer` (GCode.cpp
    /// `append_tcr`): to the tower first where it starts with its own
    /// lines, its lines moved to the tower's place, and at its
    /// placeholders the old filament's end G-code, the change (its
    /// retraction, the change G-code, to where the purge starts and the
    /// filament pushed back) and the new filament's start G-code.
    pub(crate) fn bambu_visit(
        &mut self,
        layer: &Layer<'_>,
        visit: &TowerVisit,
        index: usize,
        low: Option<f64>,
    ) -> Result<(), GcodeError> {
        let from = self.state.tool;
        let to = layer.filament;
        let changes = visit.tool_change && to != from;
        if visit.finish_first {
            if self.state.primed {
                self.straight_up(|writer| writer.retract(false))?;
            }
            self.tower_route(visit.start, self.state.position)?;
            self.travel(visit.start, false, None)?;
            if let Some(tower) = low {
                self.lower_to_tower(tower)?;
            }
            if self.state.primed {
                self.prime()?;
            }
        }
        for line in visit.gcode.lines() {
            if line == LAST_LOOP.trim_end() {
                let area = visit.flow * self.filament_area;
                let height = layer.height;
                self.state.last_loop =
                    (self.loop_rate).and_then(|rate| self.loop_speed(rate, area, height));
            }
            match line {
                "[filament_end_gcode]" => {
                    if changes && let Some(ramming) = &visit.nozzle_change {
                        self.bambu_ramming(ramming, visit.origin, index, low)?;
                    }
                    if changes && let Some(template) = &self.all[from].filament_end_gcode {
                        // Told which filament it ends (`append_tcr`).
                        self.variables
                            .set("filament_extruder_id", Value::Int(from as i64));
                        self.custom("filament_end_gcode", template)?;
                    }
                }
                "[restore_layer_z_before_toolchange]" => {
                    if changes {
                        self.leave_tower()?;
                    }
                }
                "[change_filament_gcode]" => {
                    if changes {
                        self.bambu_change(visit, to, index, layer.z, low)?;
                    }
                }
                "[deretraction_from_wipe_tower_generator]" => {
                    if changes && let Some(tower) = low {
                        self.lower_to_tower(tower)?;
                    }
                }
                "[filament_start_gcode]" => {
                    if changes {
                        self.announce(to, index == 0)?;
                    }
                }
                // The unretract waited for the scrape: nothing is to come
                // out on the way.
                _ if line == SCRAPED.trim_end() => {
                    if changes {
                        self.push_on(visit, to)?;
                        self.run_in(visit)?;
                    }
                }
                _ => match visit.scrape {
                    Some([low, top]) if line.contains(" Z[") => {
                        let at = |z: f64| format!("{:.3}", z + self.z_offset);
                        let line = line
                            .replace(SCRAPE_LOW, &at(low.min(top)))
                            .replace(SCRAPE_TOP, &at(top));
                        self.tower_text(&line, visit.origin)?;
                    }
                    _ => self.tower_text(line, visit.origin)?,
                },
            }
        }
        self.state.last_loop = None;
        self.state.tower_owes = 0.0;
        self.state.position = Some(visit.end);
        self.state.wipe_path = visit.wipe_path.clone();
        Ok(())
    }

    /// The speed of the tower's last loop, whose lines are `area` across,
    /// in mm/s: as much plastic a second as the part's outer walls take,
    /// `rate`, as far as the filament melts, and at least 1 mm/s
    /// nor than the filament is printed (WipeTower.cpp `time_tower_visit`). None for the tower's own speed,
    /// where no wall says.
    pub(crate) fn loop_speed(&self, rate: f64, area: f64, height: f64) -> Option<f64> {
        if rate <= 0.0 || area <= 0.0 {
            return None;
        }
        let most = self.settings.melted_at(height);
        let speed = (rate / area).max(1.0).min(self.settings.fastest);
        Some(if most > 0.0 {
            speed.min(most / area)
        } else {
            speed
        })
    }

    /// The outgoing filament's ramming before a change onto another nozzle
    /// (GCode.cpp `append_tcr`, from Bambu Studio 2.9.1): retracted at the
    /// model, to the ramming's start, pushed back, laid at the first
    /// layer's or the default acceleration, then the tool change's
    /// retraction with a wipe back along the last ramming line.
    fn bambu_ramming(
        &mut self,
        ramming: &TowerRamming,
        origin: [f64; 2],
        layer: usize,
        low: Option<f64>,
    ) -> Result<(), GcodeError> {
        if let Some(cools) = ramming.cools {
            return self.hotend_cools(cools, ramming, origin, low);
        }
        if self.state.primed {
            self.straight_up(|writer| writer.retract(false))?;
        }
        self.tower_route(ramming.start, self.state.position)?;
        self.travel(ramming.start, false, None)?;
        if let Some(tower) = low {
            self.lower_to_tower(tower)?;
        }
        if self.state.primed {
            self.prime()?;
        }
        // The ramming rows are print moves: Bambu Studio's tower writer
        // sets the acceleration round them (Edge, review S2/N5). Above the
        // first layer the tower's own is stated with its lines.
        let s = self.settings;
        if s.default_acceleration > 0.0 && self.own_acceleration().is_none() {
            let acceleration = if layer == 0 && s.initial_layer_acceleration > 0.0 {
                s.initial_layer_acceleration
            } else {
                s.default_acceleration
            };
            self.accelerate((acceleration + 0.5).floor())?;
        }
        for line in ramming.gcode.lines() {
            self.tower_text(line, origin)?;
        }
        self.state.position = Some(ramming.end);
        self.state.wipe_path = ramming.wipe_path.clone();
        self.retract_for_change(self.change_retraction())?;
        Ok(())
    }

    /// Pulls back with `GCode::retract`'s own lift, straight up, whatever
    /// the filament's: off the part, not along it. A lift asked for before,
    /// as at the layer's change, stays what it is (GCodeWriter.cpp `lift`).
    fn straight_up(&mut self, back: impl Fn(&mut Self) -> io::Result<()>) -> io::Result<()> {
        let asked = self.state.pending_lift.is_some();
        back(self)?;
        if !asked && self.state.pending_lift.is_some() {
            self.state.pending_lift = Some(Lift::Normal);
        }
        Ok(())
    }

    /// Pulls back before the nozzle leaves a labelled copy, with no change
    /// or for one: to Bambu's tower straight up.
    pub(crate) fn back_to_tower(
        &mut self,
        back: impl Fn(&mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        match self.settings.bambu_tower {
            true => self.straight_up(back),
            false => back(self),
        }
    }

    /// The hotend put away cools with the part fan at full, its filament
    /// pulled back at the model as far as the change asks and not laid
    /// again: where it stands, or on the way over the tower
    /// (`heater_off_only`, `zero_flush_idle_cooling`).
    fn hotend_cools(
        &mut self,
        cools: Cools,
        ramming: &TowerRamming,
        origin: [f64; 2],
        low: Option<f64>,
    ) -> Result<(), GcodeError> {
        self.straight_up(|writer| writer.retract_for_change(writer.change_retraction()))?;
        writeln!(self.out, "M106 S255")?;
        if cools == Cools::Travelling {
            self.tower_route(ramming.start, self.state.position)?;
            self.travel(ramming.start, false, None)?;
            if let Some(tower) = low {
                self.lower_to_tower(tower)?;
            }
        }
        for line in ramming.gcode.lines() {
            self.tower_text(line, origin)?;
        }
        if cools == Cools::Travelling {
            self.state.position = Some(ramming.end);
            self.state.wipe_path.clear();
        }
        Ok(())
    }

    /// The change of filament inside a visit (`append_tcr`, the
    /// `[change_filament_gcode]` placeholder): the filament pulled back by
    /// the change's length, the printer's change G-code, the head to
    /// where the purge starts and the filament pushed on again.
    fn bambu_change(
        &mut self,
        visit: &TowerVisit,
        to: usize,
        layer: usize,
        z: f64,
        low: Option<f64>,
    ) -> Result<(), GcodeError> {
        let from = self.state.tool;
        let s = self.settings;
        let length = self.change_retraction();
        if self.state.primed && length > 0.0 {
            self.retract_for_change(length)?;
            let more = length - self.state.retracted_length;
            if more > 0.0 {
                self.pull_back(more)?;
                self.state.retracted = true;
                self.state.retracted_length = length;
            }
            self.owe_change_extra();
        }
        self.out.extend_from_slice(crate::CHANGE_MARK);
        writeln!(self.out, "T{to} S{:.0}", self.temperature(to, layer == 0))?;
        let toolchange_z = low.unwrap_or(z);
        // The change G-code: no cooling before the tower on the first layer
        // or where the tower does not heat back up (`append_tcr`,
        // `bambu_flush_placeholders`), and the head after it where the
        // purge starts (`tool_change_start_pos`).
        const COOLING: &str = "filament_cooling_before_tower";
        let cooling = self.variables.list(COOLING).map(<[Value]>::to_vec);
        let reheats = layer > 0 && visit.reheats_after_cooling;
        let lowered =
            crate::bambu_vars::cooling_before_tower(&self.variables, self.all.len(), reheats);
        self.variables.set_list(COOLING, lowered);
        // The head keeps clear of the tower's wall on its way back where
        // the wall is left open (`wipe_avoid_perimeter`), beside the tower
        // (`wipe_avoid_pos_x`); and with Bambu's interface features a
        // change on a contact layer is a prime tower interface, which the
        // change G-code purges for (`append_tcr`).
        let interface = self.all[to].tower_interface;
        let mut kept = Vec::new();
        let mut set = |writer: &mut Self, name: &str, value: Value| {
            kept.push((name.to_owned(), writer.variables.value(name)));
            writer.variables.set(name, value);
        };
        // Not on a change between two nozzles of one extruder's rack, which
        // leaves the head where it was (`append_tcr`).
        let rack_change = s
            .plate
            .nozzles
            .as_ref()
            .is_some_and(|map| crate::two_nozzles::rack_change(map, from, to));
        set(
            self,
            "wipe_avoid_perimeter",
            Value::Bool(s.tower_wall_gap && !rack_change),
        );
        set(self, "wipe_avoid_pos_x", Value::Float(visit.wipe_avoid_x));
        // The point the nozzle heats at for this change: 2 mm out from
        // where the purge starts (GCode.cpp `append_tcr`), for this change
        // only.
        if let Some(boxes) =
            crate::bambu_vars::HeatingBoxes::new(&self.variables, self.settings.tower_mesh_bottom)
        {
            let [x, y] = boxes.at_change(visit.change_start_mm);
            set(self, "wipe_tower_center_pos_valid", Value::Bool(true));
            set(self, "wipe_tower_center_pos_x", Value::Float(x));
            set(self, "wipe_tower_center_pos_y", Value::Float(y));
        }
        if interface.features {
            set(
                self,
                "is_prime_tower_interface",
                Value::Bool(visit.is_contact),
            );
            set(
                self,
                "filament_tower_interface_purge_volume",
                Value::Float(interface.purge_volume),
            );
            set(
                self,
                "filament_tower_interface_print_temp",
                Value::Int(interface.print_temperature as i64),
            );
        }
        self.state.after_change = Some(visit.change_start);
        let swapped = self.swap(
            Some(from as i64),
            to,
            Some(layer),
            z,
            toolchange_z,
            Some(match visit.chute {
                Some(left) => crate::Flushing::Chute(left),
                None => crate::Flushing::All(visit.flush),
            }),
        );
        self.state.after_change = None;
        for (name, value) in kept.into_iter().rev() {
            match value {
                Some(value) => self.variables.set(&name, value),
                None => self.variables.remove(&name),
            }
        }
        match cooling {
            Some(list) => self.variables.set_list(COOLING, list),
            None => self.variables.remove(COOLING),
        }
        let swapped = swapped?;
        self.state.flushed.select(to, self.all);
        self.state.tool = to;
        self.state.tool_changes += 1;
        self.state.summary.tool_changes += 1;
        self.resume_fans();
        // Two nozzles, the farthest point the other nozzle's: the photo
        // just after the change from the photo nozzle onto it, from the
        // safe spot, before the travel to the tower (GCode.cpp
        // `append_tcr`, "case B"); after the tool command where the
        // template does not change the tool itself. Unless one was taken in
        // passing or here this layer (`inserted_this_layer`): a photo
        // placed before an earlier change does not count, so such a layer
        // gets two, as in Bambu Studio's `append_tcr`.
        let case_b = self.photos.as_ref().is_some_and(|photos| {
            let photo = photos.photo_extruder(self.current_run);
            photos.farthest
                && !photos.far_on_photo_head
                && !photos.inserted
                && photos.physical(photos.map.extruder(from)) == photos.physical(photo)
                && photos.physical(photos.map.extruder(to)) != photos.physical(photo)
        });
        if case_b && swapped.templated {
            self.nozzle_photo(z, Some(to), false)?;
            self.inserted_photo();
        }
        for line in [swapped.command.as_deref(), swapped.after]
            .into_iter()
            .flatten()
        {
            self.out.extend_from_slice(line.as_bytes());
        }
        if case_b && !swapped.templated {
            self.nozzle_photo(z, Some(to), false)?;
            self.inserted_photo();
        }
        // The filament to push on is the one in the new path, not the one
        // just put away in the old: the way to the tower pulls it back too,
        // where the change left it as it was (GCode.cpp `append_tcr`,
        // `retraction_per_path`).
        let by_path = self.state.paths.is_some();
        if by_path {
            self.park(from, to);
            self.state.wipe_path.clear();
        }
        // To where the purge starts, and the filament pushed back
        // ("Move to start pos", `unretract`).
        self.settings = &self.all[to];
        let outside = visit.run_in.filter(|_| visit.scrape.is_none());
        let start = outside.map_or(visit.change_start, |run_in| run_in.start);
        self.travel(start, false, None)?;
        if visit.scrape.is_some() {
            // Down only: the filament stays back until it has scraped, and
            // is then the new one's to push on (`append_tcr`).
            self.lower_to_lay()?;
            self.state.pending_lift = None;
        } else {
            self.push_on(visit, to)?;
            if outside.is_some() {
                // Down to a lower tower outside its wall too, so that the
                // line is laid on it.
                if let Some(tower) = low {
                    self.lower_to_tower(tower)?;
                }
                self.run_in(visit)?;
            }
        }
        // Where the change G-code does not tell the printer how far the
        // incoming filament is pulled back, the travel and the push back are
        // the outgoing one's, as such a change G-code has it, and the new
        // filament's is taken up after them.
        if !by_path && !s.single_nozzle {
            self.park(from, to);
        }
        Ok(())
    }

    /// The filament pushed on again at a purge's start, the nozzle down on
    /// the tower.
    fn push_on(&mut self, visit: &TowerVisit, to: usize) -> io::Result<()> {
        if !self.state.primed {
            // Down to the tower, where the change or the photo after it
            // left the head higher.
            return self.lower_to_lay();
        }
        // A contact change with the interface features pushes out
        // `filament_tower_interface_pre_extrusion_length` more at its start
        // outside the tower.
        let interface = self.all[to].tower_interface;
        if interface.features && visit.is_contact && interface.pre_extrusion_length > 0.0 {
            self.state.retracted = true;
            self.state.retracted_length += interface.pre_extrusion_length;
        }
        self.prime()
    }

    /// The thin line from outside the tower to where the purge starts, the
    /// filament pushed on (`run_in_line`).
    fn run_in(&mut self, visit: &TowerVisit) -> io::Result<()> {
        let Some(run_in) = visit.run_in else {
            return Ok(());
        };
        let [x, y] = run_in.end;
        let line = format!(
            "G1 X{x:.3} Y{y:.3} E{:.4} F{RUN_IN_SPEED:.0} ; tower entry run-in",
            run_in.filament
        );
        self.tower_text(&line, visit.origin)
    }

    /// The tower's own acceleration, where one is set
    /// (`prime_tower_acceleration`): not on the first layer, laid at the
    /// first layer's (WipeTower.hpp `writer_tower_acceleration`).
    fn own_acceleration(&self) -> Option<f64> {
        let own = self.settings.prime_tower_acceleration;
        (own > 0.0 && self.state.layer > 0).then_some(own)
    }

    /// One line of the tower's writer, moved to the tower's place
    /// (`post_process_wipe_tower_moves`), and what it does counted.
    fn tower_text(&mut self, line: &str, origin: [f64; 2]) -> io::Result<()> {
        let code = line.split(';').next().unwrap_or("").trim();
        let command = code.split_whitespace().next().unwrap_or("");
        if !matches!(command, "G1" | "G2" | "G3") {
            // The tower's writer marks its lines as Bambu Studio does; the
            // files of other printers have the common marks, and none waits
            // for its queue on Klipper (WipeTower.cpp `m_bbl_gcode_tags`,
            // `flush_planner_queue`).
            let mark = [
                ("; FEATURE: ", ";TYPE:"),
                ("; LINE_WIDTH: ", ";WIDTH:"),
                ("; LAYER_HEIGHT: ", ";HEIGHT:"),
            ]
            .into_iter()
            .filter(|_| !self.settings.bambu)
            .find_map(|(bambus, common)| Some((common, line.strip_prefix(bambus)?)));
            if self.settings.klipper && line == "G4 S0" {
                return Ok(());
            }
            if let Some(feature) = line.strip_prefix("; FEATURE: ") {
                self.state.role =
                    (feature == "Prime tower").then_some(edge_extrusion::Role::PrimeTower);
            } else if let Some(width) = line.strip_prefix("; LINE_WIDTH: ") {
                self.state.width = width.trim().parse().unwrap_or(0.0);
            } else if let Some(height) = line.strip_prefix("; LAYER_HEIGHT: ") {
                self.state.height_tag = height.trim().parse().unwrap_or(0.0);
                self.state.height_of_tower = true;
            } else if command == "G92" {
                // E is relative throughout.
            }
            match mark {
                Some((common, rest)) => writeln!(self.out, "{common}{rest}")?,
                None => writeln!(self.out, "{line}")?,
            }
            // The speed in force is not known until it is given.
            if line == PACE_START.trim_end() || line == PACE_END.trim_end() {
                self.state.feedrate = -self.state.feedrate.abs();
            }
            return Ok(());
        }
        let (x, y) = (word(code, 'X'), word(code, 'Y'));
        let (z, e, mut f) = (word(code, 'Z'), word(code, 'E'), word(code, 'F'));
        let at = self.state.position;
        let to = if x.is_some() || y.is_some() {
            let here = at.map_or((0.0, 0.0), |p| (unscaled(p.x), unscaled(p.y)));
            Some(Point2::from_mm(
                x.map_or(here.0, |x| x + origin[0]),
                y.map_or(here.1, |y| y + origin[1]),
            ))
        } else {
            None
        };
        // The tower's lines at its own acceleration and the ways between
        // them at the travel one (WipeTower.cpp `acceleration_for`). Told
        // through this writer, which knows what is in force: the
        // reference's tower does not see what the change G-code and the
        // way back from it have set, and lays the first line after a
        // change at the travel acceleration.
        if to.is_some()
            && let Some(own) = self.own_acceleration()
        {
            if e.is_some_and(|e| e != 0.0) {
                self.accelerate(own)?;
            } else {
                self.accelerate_travel((self.settings.travel_acceleration + 0.5).floor())?;
            }
        }
        let mut out = String::from(command);
        if let Some(to) = to {
            write!(out, " X{:.3} Y{:.3}", self.gcode_x(to), self.gcode_y(to)).ok();
        }
        for w in code.split_whitespace().skip(1) {
            if let (Some(speed), true) = (self.state.last_loop, w.starts_with('F')) {
                // The last of the loops, by the part's outer walls.
                let feedrate = (speed * 60.0).round();
                write!(out, " F{feedrate:.0}").ok();
                f = Some(feedrate);
            } else if !(w.starts_with('X') || w.starts_with('Y')) {
                out.push(' ');
                out.push_str(w);
            }
        }
        writeln!(self.out, "{out}")?;
        if let Some(f) = f {
            self.state.feedrate = f;
        }
        let speed = self.state.feedrate.abs() / 60.0;
        let length = match (at, to) {
            (Some(at), Some(to)) => distance(at, to),
            _ => 0.0,
        };
        // Up or down on the way, as a scrape on the tower's side goes.
        let length = match (z, self.state.height) {
            (Some(z), Some(from)) => length.hypot(z - from),
            _ => length,
        };
        if z.is_some() {
            self.state.height = z;
        }
        let seconds = if speed > 0.0 {
            if length > 0.0 {
                length / speed
            } else {
                e.unwrap_or(0.0).abs() / speed
            }
        } else {
            0.0
        };
        match e {
            Some(e) if e > 0.0 && length > 0.0 => {
                self.state.summary.seconds += seconds;
                let volume = e * self.filament_area;
                self.state.summary.filament_mm += e;
                self.state.summary.filament_mm3 += volume;
                if let Some(used) = self.state.used.get_mut(self.state.tool) {
                    used.0 += e;
                    used.1 += volume;
                }
                if let Some(apart) = self.state.apart.get_mut(self.state.tool) {
                    apart.0 += e;
                    apart.1 += volume;
                }
                self.state.primed = true;
            }
            _ => {
                if length > 0.0 {
                    self.state.summary.travel_mm += length;
                }
                let owed = self.state.tower_owes - e.unwrap_or(0.0);
                self.state.tower_owes = owed.max(0.0);
                if owed < -1e-6 {
                    let volume = -owed * self.filament_area;
                    self.state.summary.filament_mm -= owed;
                    self.state.summary.filament_mm3 += volume;
                    if let Some(used) = self.state.used.get_mut(self.state.tool) {
                        used.0 -= owed;
                        used.1 += volume;
                    }
                }
                self.spend(seconds);
            }
        }
        if let Some(to) = to {
            self.state.position = Some(to);
            self.state.left_at = None;
        }
        Ok(())
    }
}
