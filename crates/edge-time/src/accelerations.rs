//! What a G-code file sets of how its moves are made as it goes: what the
//! reference's preview colours them by in the "Acceleration", "Jerk" and
//! "Pressure Advance" views (GCodeProcessor.cpp `store_move_vertex`,
//! `move.acceleration`, `move.jerk`, `move.pressure_advance`).

use crate::reader::{self, Set};
use crate::{Flavor, Limits, Model, Planner, marlin};

/// What is in force from a line of the file on. The accelerations are in
/// mm/s², each as set and held to what the printer allows for such moves;
/// what the axes can do does not come into it, as in the reference.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accelerations {
    /// Counting from 1.
    pub line: usize,
    /// While laying a line, and wiping.
    pub printing: f64,
    /// While pulling filament back or giving it back.
    pub retracting: f64,
    pub travel: f64,
    pub pressure_advance: f64,
    /// The jerk of x, y, z and e in mm/s; for Klipper that of x and y is
    /// the square corner velocity.
    jerk: [f64; 4],
    /// The junction deviation in mm where corners are planned by it (Marlin
    /// 2), and the axes' top accelerations, which it goes by.
    junction_deviation: Option<f64>,
    max_acceleration: [f64; 4],
}

impl Accelerations {
    /// An axis's jerk at an acceleration: with a junction deviation what
    /// that comes to (`get_axis_max_jerk_with_jd`).
    fn axis_jerk(&self, axis: usize, acceleration: f64) -> f64 {
        let Some(deviation) = self.junction_deviation else {
            return self.jerk[axis];
        };
        let limit = self.max_acceleration[axis];
        let acceleration = if limit > 0.0 && (acceleration <= 0.0 || limit < acceleration) {
            limit
        } else {
            acceleration.max(0.0)
        };
        (deviation * acceleration * 2.5).sqrt()
    }

    /// The jerk of a move made at `acceleration` along the axes that are
    /// set (x, y, z, e), in mm/s: the filament's where only that moves, z's
    /// where the nozzle only goes up or down, else the lesser of x's and
    /// y's, of those it goes along.
    pub fn jerk(&self, acceleration: f64, along: [bool; 4]) -> f64 {
        let of = |axis| self.axis_jerk(axis, acceleration);
        match along {
            [true, false, ..] => of(0),
            [false, true, ..] => of(1),
            [false, false, true, _] => of(2),
            [false, false, false, true] => of(3),
            _ => of(0).min(of(1)),
        }
    }
}

struct Watcher<'a> {
    limits: Limits,
    now: Accelerations,
    found: &'a mut Vec<Accelerations>,
}

impl Watcher<'_> {
    /// Takes what the limits now say of corners.
    fn corners(&mut self) {
        let deviation = self.limits.junction_deviation;
        self.now.jerk = self.limits.jerk;
        self.now.junction_deviation =
            (self.limits.flavor == Flavor::Marlin2 && deviation > 0.0).then_some(deviation);
        self.now.max_acceleration = self.limits.max_acceleration;
    }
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
        let (limits, now) = (&mut self.limits, &mut self.now);
        match what {
            Set::Acceleration(value) => now.printing = marlin::held(value, limits.max_extruding),
            Set::RetractAcceleration(value) => {
                now.retracting = marlin::held(value, limits.max_retracting);
            }
            Set::TravelAcceleration(value) => now.travel = marlin::held(value, limits.max_travel),
            Set::PressureAdvance(value) => now.pressure_advance = value,
            Set::SquareCornerVelocity(value) => {
                limits.jerk[0] = value;
                limits.jerk[1] = value;
                self.corners();
            }
            Set::AxisJerk(axis, value) => {
                limits.jerk[axis] = value;
                self.corners();
            }
            Set::JunctionDeviation(value) => {
                limits.junction_deviation = value;
                self.corners();
            }
            Set::AxisMaxAcceleration(axis, value) => {
                limits.max_acceleration[axis] = value;
                self.corners();
            }
            _ => {}
        }
    }

    fn finish(self, _lines: usize) -> Vec<f64> {
        Vec::new()
    }
}

/// What a file's moves are made at: one entry for the first move, and one
/// for each move after it that is the first with others.
pub fn accelerations(gcode: &str, limits: &Limits) -> Vec<Accelerations> {
    let mut found = Vec::new();
    let [printing, travel, retracting] = marlin::at_first(limits);
    let mut watcher = Watcher {
        limits: *limits,
        now: Accelerations {
            line: 0,
            printing,
            retracting,
            travel,
            pressure_advance: 0.0,
            jerk: [0.0; 4],
            junction_deviation: None,
            max_acceleration: [0.0; 4],
        },
        found: &mut found,
    };
    watcher.corners();
    // Read as the reference reads it, whatever the firmware: which file
    // sets what does not hang on the planner.
    reader::read(gcode, limits, Model::Reference, watcher);
    found
}
