//! Layers of different objects that lie less than the finest layer height
//! apart, printed in one pass of each filament (`mixed_layering_shared_pass`;
//! GCode.cpp `shared_pass_visit`, `shared_pass_lift`, `shared_pass_travel_to`).
//!
//! The pass is one layer of the file: one layer change, one visit to the
//! prime tower for each filament. In it every copy is printed at its own
//! layer's height, the lowest first, and the nozzle comes to each from over
//! all of them: straight up, across, straight down.

use std::io::{self, Write};

use edge_geom::Point2;
use rayon::prelude::*;

use crate::overhang::{Below, Ground};
use crate::{GcodeError, Layer, Writer, distance};

/// How far over the pass a tool goes to its first copy when it was changed
/// with no prime tower to go to, in mm (`SharedPassChangeClearance`): the
/// change may have left it no higher than the pass's top.
const CHANGE_CLEARANCE: f64 = 3.0;

/// The pass a layer is printed in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pass {
    /// The top of the lowest of its layers, which the prime tower goes by.
    pub anchor: f64,
    /// The top of the highest of them, which the file gives as the
    /// layer's.
    pub top: f64,
    /// From the top of the layer or pass before it to `top`.
    pub height: f64,
}

/// Where the writer is in a pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Visiting {
    /// The top of the pass, as the nozzle's height.
    top: f64,
    /// The height the nozzle crosses the pass at.
    safe: f64,
    /// The next travel is to another copy.
    pending: bool,
    /// A tool was changed with no tower to go to, and has not moved since.
    changed: bool,
}

impl Layer<'_> {
    /// The height that says which layer of the file an entry belongs to,
    /// and that the prime tower is at.
    pub(crate) fn level(&self) -> f64 {
        self.pass.map_or(self.z, |pass| pass.anchor)
    }

    /// The top and height of that layer as the file gives them.
    pub(crate) fn reported(&self) -> (f64, f64) {
        self.pass
            .map_or((self.z, self.height), |pass| (pass.top, pass.height))
    }
}

/// Where an outline is kept, to tell one from another.
fn address(outline: &[edge_geom::ExPolygon]) -> (usize, usize) {
    (outline.as_ptr().addr(), outline.len())
}

impl Writer<'_> {
    /// A layer begins: whether it is a pass, and how high the nozzle
    /// crosses it, over its top by the highest lift of its filaments.
    pub(crate) fn begin_pass(&mut self, parts: &[Layer<'_>]) -> Result<(), GcodeError> {
        self.state.pass = None;
        let Some(pass) = parts[0].pass else {
            return Ok(());
        };
        if self.copies().is_empty() {
            return Err(GcodeError::Unsupported(
                "layers printed in one pass: the copies on the plate are not known apart".into(),
            ));
        }
        let hop = (parts.iter())
            .map(|part| self.all[part.filament].z_hop)
            .fold(0.0, f64::max);
        let top = pass.top + self.z_offset;
        self.state.pass = Some(Visiting {
            top,
            safe: top + hop,
            pending: false,
            changed: false,
        });
        Ok(())
    }

    pub(crate) fn in_pass(&self) -> bool {
        self.state.pass.is_some()
    }

    /// What is beneath a layer of a pass, each having its own.
    pub(crate) fn pass_beneath(&mut self, layer: &Layer<'_>) {
        if self.in_pass() {
            self.lies_on(layer);
        }
    }

    /// Takes in what is beneath a part of a layer where that is not what is
    /// beneath the one before: a slab of several layers lies on the layer
    /// under the lowest of them ([`Layer::below`]).
    pub(crate) fn part_beneath(&mut self, layer: &Layer<'_>) {
        if self.state.pass.is_none()
            && !self.state.first_layer
            && self.lain_on != (address(layer.below), layer.held_by.map(address))
        {
            self.lies_on(layer);
        }
    }

    /// Takes in the outline beneath a layer above the first, and where
    /// supports are.
    pub(crate) fn lies_on(&mut self, layer: &Layer<'_>) {
        (self.lain_on, self.held_by) = ((address(layer.below), None), None);
        self.below = match layer.held_by {
            // A part that starts on supports, or in the air: nothing on the
            // layer beneath, and all of it hangs.
            Some([]) if layer.below.is_empty() => Some(Below::nothing(self.reach_beneath())),
            _ => self.beneath(layer.below),
        };
        self.rests_on(layer);
        self.ground = (layer.landing)
            .filter(|_| self.below.is_some())
            .and_then(Ground::new);
    }

    /// Takes in what of the outline beneath holds a region's walls up, which
    /// regions of the same layer may have different.
    pub(crate) fn rests_on(&mut self, layer: &Layer<'_>) {
        let from = layer.held_by.map(address);
        if from == self.lain_on.1 && from.is_some() == self.held_by.is_some() {
            return;
        }
        self.lain_on.1 = from;
        let held = layer.held_by.filter(|_| self.below.is_some());
        self.held_by = held.map(|held| {
            let nothing = Below::nothing(self.reach_beneath());
            self.beneath(held).unwrap_or(nothing)
        });
    }

    /// Makes the outlines some layers lie on ready to be measured against,
    /// ahead of writing the layers and side by side: that is the same
    /// whatever is written before.
    pub(crate) fn lay_out_beneath(&mut self, layers: &[Layer<'_>]) {
        let mut outlines: Vec<_> = (layers.iter())
            .flat_map(|layer| std::iter::once(layer.below).chain(layer.held_by))
            .collect();
        outlines.sort_unstable_by_key(|outline| address(outline));
        outlines.dedup_by_key(|outline| address(outline));
        let reach = self.reach_beneath();
        self.laid_out = (outlines.into_par_iter())
            .filter_map(|outline| Some((address(outline), Below::new(outline, reach)?)))
            .collect();
    }

    /// What a layer's walls are measured against to find where they
    /// overhang.
    fn beneath(&mut self, below: &[edge_geom::ExPolygon]) -> Option<Below> {
        let reach = self.reach_beneath();
        // One copy after another, the next may have wider nozzles.
        (self.laid_out.remove(&address(below)))
            .filter(|ready| ready.reaches(reach))
            .or_else(|| Below::new(below, reach))
    }

    /// How far from the outline beneath distances are told apart, in mm.
    fn reach_beneath(&self) -> f64 {
        // What is asked of it most often is within a wall's width
        // of the outline beneath, and the corners of that outline
        // grown by half a nozzle reach three times as far as that:
        // by the widest nozzle a wall of this print may be laid
        // with, a region's own among them: a filament's own entry says
        // nothing of it on a printer that maps filaments to nozzles.
        let widest = (self.all.iter().chain(self.regions))
            .map(|filament| filament.nozzle_diameter)
            .fold(self.settings.nozzle_diameter, f64::max);
        (1.5 * widest).max(0.6)
    }

    /// What is printed next is another copy, its layer's top at `z`
    /// (`shared_pass_visit`).
    pub(crate) fn pass_visit(&mut self, z: f64) {
        if let Some(pass) = &mut self.state.pass {
            pass.pending = true;
            self.state.z = z + self.z_offset;
        }
    }

    /// A tool was changed on a plate without a prime tower.
    pub(crate) fn pass_changed(&mut self) {
        if let Some(pass) = &mut self.state.pass {
            pass.changed = true;
        }
    }

    /// Up over the pass from where the nozzle is, the filament pulled back
    /// (`shared_pass_lift`): before the prime tower, a tool change, a
    /// picture and the layer's end.
    pub(crate) fn pass_lift(&mut self) -> io::Result<()> {
        let Some(pass) = self.state.pass else {
            return Ok(());
        };
        self.retract(false)?;
        self.flush_labels()?;
        self.straight_to(pass.safe)?;
        self.pass_over(pass.safe);
        Ok(())
    }

    /// The nozzle is over the pass and stays there until the next visit.
    fn pass_over(&mut self, safe: f64) {
        self.state.pending_lift = None;
        self.state.wipe_path.clear();
        self.state.z = safe;
        if let Some(pass) = &mut self.state.pass {
            pass.pending = false;
        }
    }

    /// The prime tower is done with. The nozzle stays down on it: the next
    /// visit, or the next lift, takes it up. Whether there is a pass.
    pub(crate) fn pass_leaves_tower(&mut self) -> bool {
        let Some(pass) = self.state.pass else {
            return false;
        };
        if self.state.lowered.take().is_some() {
            self.state.z = pass.safe;
        }
        true
    }

    /// The first travel to a copy (`shared_pass_travel_to`): the filament
    /// pulled back where the nozzle is, then in the copy's own labels
    /// straight up over the pass, across, and straight down to its layer.
    /// Whether the travel was one.
    pub(crate) fn pass_travel(&mut self, to: Point2) -> io::Result<bool> {
        let Some(pass) = self.state.pass.filter(|pass| pass.pending) else {
            return Ok(false);
        };
        let s = self.settings;
        let target = self.arrival_height(to);
        let mut safe = pass.safe.max(target);
        if pass.changed {
            // Not down to the pass's top before going anywhere: at the
            // height the change left the head, or well clear.
            let clear = (self.state.changed_at)
                .unwrap_or(0.0)
                .max(pass.safe + CHANGE_CLEARANCE);
            let most = match s.printable_height {
                height if height > 0.0 => height + self.z_offset,
                _ => f64::INFINITY,
            };
            safe = safe.max(clear.min(most));
        }
        if let Some(pass) = &mut self.state.pass {
            (pass.pending, pass.changed) = (false, false);
        }
        // Slowed towards a line that is for its height, its acceleration too
        // (the reference holds only the speed down here).
        let limit = self.limit;
        let acceleration = if s.default_acceleration > 0.0 {
            limit.map_or(s.travel_acceleration, |limit| {
                s.travel_acceleration.min(limit.acceleration.round())
            })
        } else {
            0.0
        };
        let jerk = s.jerks.map_or(0.0, |jerks| {
            let limit = limit.filter(|_| !s.bambu);
            limit.map_or(jerks.travel, |limit| jerks.travel.min(limit.speed))
        });
        self.accelerate_and_jerk(true, acceleration, jerk)?;
        self.retract(false)?;
        self.flush_labels()?;
        self.state.pending_lift = None;
        self.state.wipe_path.clear();
        self.state.routing.passed();
        self.straight_to(safe)?;
        let length = self.state.position.map_or(0.0, |from| distance(from, to));
        if self.state.position != Some(to) {
            self.go(to, None, self.travel_speed(), length)?;
        }
        self.straight_to(target)?;
        Ok(true)
    }

    /// Straight up or down to `z`.
    pub(crate) fn straight_to(&mut self, z: f64) -> io::Result<()> {
        if self.state.height == Some(z) {
            return Ok(());
        }
        let speed = self.climb_speed();
        self.feed(speed);
        let feed_word = self.feed_word();
        writeln!(self.out, "G1 Z{z:.3}{feed_word}")?;
        if let Some(height) = self.state.height {
            self.spend((height - z).abs() / speed);
        }
        self.state.height = Some(z);
        Ok(())
    }

    /// A picture taken in the middle of a copy: from over the pass, and
    /// back to the copy as to another.
    pub(crate) fn pass_picture(&mut self, layer: &Layer<'_>) -> Result<(), GcodeError> {
        self.pass_lift()?;
        self.timelapse(layer.reported().0)?;
        self.pass_visit(layer.z);
        Ok(())
    }

    /// The last filament is unloaded at the pass's top, as after any other
    /// last layer, not at the height it was crossed at.
    pub(crate) fn pass_unloads(&mut self) {
        if let Some(pass) = self.state.pass {
            self.state.z = pass.top;
        }
    }
}
