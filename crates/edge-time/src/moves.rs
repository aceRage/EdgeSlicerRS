//! A stretch of G-code read once, to be timed at one set of speeds after
//! another: what slowing a layer down to cool has to do.

use crate::reader::{self, Set};
use crate::{Limits, Model, Planner, marlin::Marlin};

/// What a line of the file has the planner do.
#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A move by so much of x, y, z and e, in mm, at so many mm/s.
    Go([f64; 4], f64),
    /// A stop, with a wait of so many seconds.
    Rest(f64),
    Set(Set),
}

/// A stretch of G-code as the reference's estimator plans it
/// ([`Model::Reference`]).
///
/// An arc stays the straight moves it was cut into at the speed it was
/// read at, whatever speed it is timed at.
#[derive(Clone, Debug)]
pub struct Moves {
    limits: Limits,
    /// Each with the line it comes from.
    did: Vec<(usize, What)>,
}

struct Recorder<'a>(&'a mut Vec<(usize, What)>);

impl Planner for Recorder<'_> {
    fn go(&mut self, line: usize, delta: [f64; 4], feed: f64) {
        self.0.push((line, What::Go(delta, feed)));
    }

    fn rest(&mut self, line: usize, extra: f64) {
        self.0.push((line, What::Rest(extra)));
    }

    fn set(&mut self, what: Set) {
        let line = self.0.last().map_or(0, |(line, _)| *line);
        self.0.push((line, What::Set(what)));
    }

    fn finish(self, _lines: usize) -> Vec<f64> {
        Vec::new()
    }
}

/// How far a move goes: across x, y and z, or else along the filament.
fn length(delta: &[f64; 4]) -> f64 {
    let across = delta[..3].iter().map(|d| d * d).sum::<f64>();
    if across > 0.0 {
        across.sqrt()
    } else {
        delta[3].abs()
    }
}

impl Moves {
    pub fn read(gcode: &str, limits: &Limits) -> Self {
        let mut did = Vec::new();
        reader::read(gcode, limits, Model::Reference, Recorder(&mut did));
        Self {
            limits: *limits,
            did,
        }
    }

    /// Leaves out the moves and waits of the lines `left_out` picks; what
    /// they set stays set.
    pub fn leave_out(&mut self, left_out: impl Fn(usize) -> bool) {
        self.did
            .retain(|(line, what)| matches!(what, What::Set(_)) || !left_out(*line));
    }

    /// Runs the moves of the lines `again` picks a second time at the end.
    pub fn repeat(&mut self, again: impl Fn(usize) -> bool) {
        let more: Vec<_> = (self.did.iter())
            .filter(|(line, what)| matches!(what, What::Go(..)) && again(*line))
            .copied()
            .collect();
        self.did.extend(more);
    }

    /// Each move as its line, length in mm and speed in mm/s.
    pub fn lengths(&self) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        self.did.iter().filter_map(|(line, what)| match what {
            What::Go(delta, feed) => Some((*line, length(delta), *feed)),
            _ => None,
        })
    }

    /// Seconds spent waiting on the lines `counted` picks.
    pub fn waits(&self, counted: impl Fn(usize) -> bool) -> f64 {
        (self.did.iter())
            .map(|(line, what)| match what {
                What::Rest(seconds) if counted(*line) => *seconds,
                _ => 0.0,
            })
            .sum()
    }

    /// How long it all takes with each move at the speed `speed` gives for
    /// its line and its own speed, from rest to rest.
    pub fn seconds(&self, speed: impl Fn(usize, f64) -> f64) -> f64 {
        let mut planner = Marlin::new(&self.limits);
        for (line, what) in &self.did {
            match *what {
                // All on one line: only the sum is wanted.
                What::Go(delta, feed) => planner.go(0, delta, speed(*line, feed)),
                What::Rest(seconds) => planner.rest(0, seconds),
                What::Set(what) => planner.set(what),
            }
        }
        planner.finish(1).iter().sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = "SET_VELOCITY_LIMIT ACCEL=1000 SQUARE_CORNER_VELOCITY=5\n\
        G1 X10 Y0 F6000\nG1 X20 Y0 E1 F3000\nG1 X20 Y10 E1\nG4 P500\n\
        G1 X10 Y10 E1\nG2 X10 Y0 I0 J-5 E2\n";

    #[test]
    fn read_once_it_takes_as_long_as_the_file() {
        let limits = Limits {
            flavor: crate::Flavor::Klipper,
            ..Limits::default()
        };
        let moves = Moves::read(&format!("M83\n{SQUARE}"), &limits);
        let file = crate::estimate(&format!("M83\n{SQUARE}"), &limits, Model::Reference);
        assert!((moves.seconds(|_, feed| feed) - file.seconds).abs() < 1e-9);
        assert_eq!(moves.waits(|_| true), 0.5);
        // 10 mm of travel, 30 in straight lines and half a turn of 5 mm.
        let along: f64 = moves.lengths().map(|(_, length, _)| length).sum();
        assert!((along - 55.0).abs() < 0.8, "{along}");
        // Slowed, as the file written slower.
        let slow = SQUARE.replace("F3000", "F1200");
        let slow = crate::estimate(&format!("M83\n{slow}"), &limits, Model::Reference);
        let slowed = moves.seconds(|_, feed| if feed == 50.0 { 20.0 } else { feed });
        assert!((slowed - slow.seconds).abs() < 1e-9);
    }

    #[test]
    fn lines_left_out_take_no_time_and_keep_what_they_set() {
        let limits = Limits::default();
        let text = "M204 S500\nG1 X30 F6000\nG4 S2\nG1 X60\n";
        let mut moves = Moves::read(text, &limits);
        moves.leave_out(|line| line < 3);
        let alone = crate::estimate("M204 S500\nG1 X30 F6000\n", &limits, Model::Reference);
        assert!((moves.seconds(|_, feed| feed) - alone.seconds).abs() < 1e-9);
        moves.repeat(|line| line == 3);
        let twice = crate::estimate("M204 S500\nG1 X60 F6000\n", &limits, Model::Reference);
        let seconds = moves.seconds(|_, feed| feed);
        assert!(seconds > alone.seconds && (seconds - twice.seconds).abs() < 0.2);
    }
}
