//! The accelerations a G-code file sets as it goes: what the reference's
//! preview colours its moves by in the "Acceleration" view
//! (GCodeProcessor.cpp `store_move_vertex`, `move.acceleration`).

use crate::reader::{self, Set};
use crate::{Limits, Model, Planner, marlin};

/// The accelerations in force from a line of the file on, in mm/s², each
/// as set and held to what the printer allows for such moves. What the
/// axes can do does not come into it, as in the reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accelerations {
    /// Counting from 1.
    pub line: usize,
    /// While laying a line, and wiping.
    pub printing: f64,
    /// While pulling filament back or giving it back.
    pub retracting: f64,
    pub travel: f64,
}

struct Watcher<'a> {
    limits: &'a Limits,
    now: Accelerations,
    found: &'a mut Vec<Accelerations>,
}

impl Planner for Watcher<'_> {
    fn go(&mut self, line: usize, _delta: [f64; 4], _feed: f64) {
        let now = Accelerations {
            line: line + 1,
            ..self.now
        };
        if self
            .found
            .last()
            .is_none_or(|last| Accelerations { line: 0, ..*last } != self.now)
        {
            self.found.push(now);
        }
    }

    fn rest(&mut self, _line: usize, _extra: f64) {}

    fn set(&mut self, what: Set) {
        let (limits, now) = (self.limits, &mut self.now);
        match what {
            Set::Acceleration(value) => now.printing = marlin::held(value, limits.max_extruding),
            Set::RetractAcceleration(value) => {
                now.retracting = marlin::held(value, limits.max_retracting);
            }
            Set::TravelAcceleration(value) => now.travel = marlin::held(value, limits.max_travel),
            _ => {}
        }
    }

    fn finish(self, _lines: usize) -> Vec<f64> {
        Vec::new()
    }
}

/// The accelerations a file's moves are made at: one entry for the first
/// move, and one for each move after it that is the first with others.
pub fn accelerations(gcode: &str, limits: &Limits) -> Vec<Accelerations> {
    let mut found = Vec::new();
    let [printing, travel, retracting] = marlin::at_first(limits);
    let watcher = Watcher {
        limits,
        now: Accelerations {
            line: 0,
            printing,
            retracting,
            travel,
        },
        found: &mut found,
    };
    // Read as the reference reads it, whatever the firmware: which file
    // sets what does not hang on the planner.
    reader::read(gcode, limits, Model::Reference, watcher);
    found
}
