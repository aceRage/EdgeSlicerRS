//! Every filament of the print primed along the front of the bed before
//! the first layer (`single_extruder_multi_material_priming`; GCode.cpp
//! `WipeTowerIntegration::prime`; the lines are edge-tower's `priming`).

use std::io::Write as _;

use edge_extrusion::{ExtrusionPath, Flow, SwapMove, TowerStroke};
use edge_geom::Point2;

use crate::{GcodeError, Layer, Ram, TowerWipe, Writer, fans};

/// The filaments primed, in turn, and what is done after.
#[derive(Clone, Debug, PartialEq)]
pub struct Priming {
    /// One for each filament, the one the print starts with last.
    pub lines: Vec<PrimedFilament>,
    /// On a printer that can stop for a person (Marlin): whether it waits
    /// for the lines to be taken off the bed, as the print comes over
    /// them, or for ten seconds. None on any other.
    pub stop: Option<bool>,
}

/// One filament's lines.
#[derive(Clone, Debug, PartialEq)]
pub struct PrimedFilament {
    /// Counting from 0.
    pub filament: usize,
    pub start: Point2,
    /// On a printer of one nozzle that rams, how it is pushed down first.
    pub load: Vec<SwapMove>,
    pub strokes: Vec<TowerStroke>,
    pub flow: Flow,
    /// How it is rammed and put away after.
    pub ram: Option<PrimedRam>,
}

/// [`Ram`] of a filament primed.
#[derive(Clone, Debug, PartialEq)]
pub struct PrimedRam {
    pub lines: Vec<ExtrusionPath>,
    pub speed: f64,
    pub moves: Vec<SwapMove>,
    pub park: Point2,
}

impl PrimedFilament {
    /// Every point the nozzle goes to, laying or not.
    pub fn points(&self) -> impl Iterator<Item = Point2> + '_ {
        let step = |step: &SwapMove| match step {
            SwapMove::Lay(to, ..) | SwapMove::Go(to, _) | SwapMove::Ride(to, ..) => Some(*to),
            _ => None,
        };
        let ram = self.ram.iter().flat_map(move |ram| {
            let lines = ram
                .lines
                .iter()
                .flat_map(|line| line.points.iter().copied());
            lines
                .chain(ram.moves.iter().filter_map(step))
                .chain([ram.park])
        });
        let strokes = self.strokes.iter().filter_map(|stroke| match stroke {
            TowerStroke::Lay(to, _) | TowerStroke::Move(to, _) => Some(*to),
            _ => None,
        });
        std::iter::once(self.start)
            .chain(self.load.iter().filter_map(step))
            .chain(strokes)
            .chain(ram)
    }
}

impl Writer<'_> {
    /// Primes them all at the height of the first layer, `layer`, the
    /// first of them in use already.
    ///
    /// Not as the reference with a nozzle to each filament: there the next
    /// tool lays its lines at whatever temperature the start G-code left
    /// it at, unless idle tools are not kept cooler or the change waits
    /// (`tool_change_temperature_wait`), so it is pushed through a cold
    /// nozzle. Here it is always waited for where its lines start.
    pub(crate) fn prime_filaments(&mut self, layer: &Layer<'_>) -> Result<(), GcodeError> {
        let Some(priming) = self.settings.priming.clone() else {
            return Ok(());
        };
        let head = self.out.len();
        let z = layer.level() + self.z_offset;
        self.state.first_layer = true;
        self.state.z = z;
        writeln!(self.out, ";HEIGHT:{}\n; CP PRIMING START", layer.height)?;
        self.speed_override(true);
        let mut before: Option<&PrimedFilament> = None;
        for line in &priming.lines {
            let ram = before.and_then(|before| before.ram.as_ref());
            if before.is_some() {
                self.state.waits_at_tower = !self.settings.single_nozzle;
                self.change_tool(
                    line.filament,
                    0,
                    z,
                    0,
                    Some(line.start),
                    &[],
                    ram.map(|ram| Ram {
                        lines: &ram.lines,
                        speed: ram.speed,
                        moves: &ram.moves,
                        park: ram.park,
                    }),
                    None,
                    None,
                    true,
                )?;
                if self.state.waits_at_tower {
                    self.travel(line.start, false, None)?;
                    self.wait_at_tower(line.start, None, 0, None)?;
                }
                self.state.waits_at_tower = false;
            }
            self.tower_wipe(
                TowerWipe {
                    cool: None,
                    start: line.start,
                    load: &line.load,
                    strokes: &line.strokes,
                    flow: line.flow,
                    wipe_path: &[],
                    sides: None,
                },
                None,
                ram.is_some(),
                false,
            )?;
            before = Some(line);
        }
        self.speed_override(false);
        writeln!(self.out, "; CP PRIMING END")?;
        if let Some(remove) = priming.stop {
            self.retract(false)?;
            // A beep, and the stop (GCode.cpp `_do_export`).
            self.out.extend_from_slice(b"M300 S800 P500\n");
            self.out.extend_from_slice(match remove {
                true => b"M1 Remove priming towers and click button.\n".as_slice(),
                false => b"M1 S10\n",
            });
        }
        // The first layer sets its own fans, whatever a change did to them.
        let primed = fans::unmarked(&self.out.split_off(head));
        self.out.extend_from_slice(&primed);
        self.state.fans = fans::Running::default();
        Ok(())
    }
}
