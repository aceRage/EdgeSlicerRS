//! Filaments swapped over the prime tower on a printer of one nozzle that
//! rams (`enable_filament_ramming`), move by move as the tower lays it out
//! (WipeTower2.cpp `toolchange_Unload`, `toolchange_Load`; the layout is in
//! edge-tower's `unload.rs`).

use std::io::{self, Write as _};

use edge_extrusion::{Role, SwapMove};

use crate::{Motion, Writer, distance, sets_pressure_advance};

/// The extruder motor's current while a filament is swapped, and after
/// (`high_current_on_filament_swap`, `set_extruder_trimpot`).
const HIGH_CURRENT: u32 = 750;
const USUAL_CURRENT: u32 = 550;

impl Writer<'_> {
    /// The pressure advance a filament is rammed with: only where something
    /// will set the filament's own again, the profile's value, the filament's
    /// start or the printer's change G-code (WipeTower2.cpp
    /// `pressure_advance_reset`).
    pub(crate) fn ram_advance(&self) -> Option<f64> {
        let s = self.settings;
        let scripted = [&s.filament_start_gcode, &s.change_filament_gcode]
            .into_iter()
            .flatten()
            .any(|text| sets_pressure_advance(text));
        s.ram_advance
            .filter(|_| s.pressure_advance.is_some() || scripted)
    }

    /// The moves of one swap's half, `to` the filament taken up; none at the
    /// end of the print.
    pub(crate) fn swap_moves(
        &mut self,
        moves: &[SwapMove],
        to: Option<usize>,
        layer: usize,
    ) -> io::Result<()> {
        let s = self.settings;
        let from = self.state.tool;
        for step in moves {
            match *step {
                SwapMove::Lay(at, flow, speed) => {
                    let motion = Motion {
                        speed,
                        ..self.motion(Role::PrimeTower, &flow, self.state.first_layer)
                    };
                    self.extrude(at, Role::PrimeTower, &flow, motion)?;
                }
                SwapMove::Go(at, speed) => {
                    let length = self.state.position.map_or(0.0, |from| distance(from, at));
                    let speed = speed.unwrap_or(match self.state.feedrate.abs() {
                        0.0 => s.travel_speed,
                        feedrate => feedrate / 60.0,
                    });
                    self.go(at, None, speed, length)?;
                }
                SwapMove::Ride(at, filament, speed) => {
                    let length = self.state.position.map_or(0.0, |from| distance(from, at));
                    self.feed(speed);
                    let feed_word = self.feed_word();
                    let (x, y) = (self.gcode_x(at), self.gcode_y(at));
                    writeln!(self.out, "G1 X{x:.3} Y{y:.3} E{filament:.5}{feed_word}")?;
                    self.spend(length / speed);
                    self.state.position = Some(at);
                    self.state.left_at = None;
                }
                SwapMove::Push(filament, speed) => {
                    self.feed(speed);
                    let feed_word = self.feed_word();
                    writeln!(self.out, "G1 E{filament:.5}{feed_word}")?;
                    self.spend(filament.abs() / speed);
                }
                SwapMove::Advance(rammed) => {
                    if let Some(ram) = self.ram_advance() {
                        match (rammed, s.pressure_advance) {
                            (true, _) => self.pressure_advance(from, ram)?,
                            (false, Some(own)) => self.pressure_advance(from, own)?,
                            (false, None) => {}
                        }
                    }
                }
                SwapMove::Heat(always) => {
                    if always {
                        self.state.tower_temperature = None;
                    }
                    // Rammed cold for the last time, its own again.
                    if let Some(to) = to.or(always.then_some(from)) {
                        self.tower_temperature(to, layer)?;
                    }
                }
                SwapMove::Cool(less) => {
                    let own = self.temperature(from, layer == 0);
                    self.sync_planner()?;
                    writeln!(self.out, "M104 S{:.0}", own - less)?;
                }
                SwapMove::Watch(on) => {
                    self.sync_planner()?;
                    writeln!(self.out, "M591 {}", if on { "R" } else { "S0" })?;
                }
                SwapMove::Wait(seconds) => {
                    if s.klipper {
                        writeln!(self.out, "G4 P{:.0}", seconds * 1000.0)?;
                    } else {
                        writeln!(self.out, "G4 S{seconds:.3}")?;
                    }
                    self.spend(seconds);
                }
            }
        }
        Ok(())
    }

    /// The extruder motor's current raised for a swap over the tower, or set
    /// back; Klipper has no such command.
    pub(crate) fn swap_current(&mut self, raised: bool) -> io::Result<()> {
        let s = self.settings;
        if !s.swap_current || s.klipper {
            return Ok(());
        }
        let command = if s.reprap { "M906" } else { "M907" };
        let current = if raised { HIGH_CURRENT } else { USUAL_CURRENT };
        writeln!(self.out, "{command} E{current}")
    }
}
