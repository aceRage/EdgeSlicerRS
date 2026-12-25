//! A held button turned into dabs (AirbrushSession.cpp `DabEmitter`):
//! evenly spaced along a drag, and at a steady rate while the pointer
//! holds still, so that holding builds the colour up.

use super::{V3, add, length, normal_of, scale, sub};

/// A drag's dabs are this much of the radius apart (`AIRBRUSH_DAB_SPACING`).
const SPACING: f32 = 0.25;
/// Dabs a second while held still (`AIRBRUSH_DAB_RATE_HZ`).
const RATE: f64 = 15.0;
/// The most dabs a stall is made up with (`max_dwell_burst`).
const BURST: f64 = 4.0;
/// A jump longer than this many radii is not filled in (`max_gap_radii`).
const GAP: f32 = 6.0;

/// Where the pointer is on the surface, and the way back to the viewer
/// (`SurfaceHit`), in the part's coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hit {
    pub at: V3,
    pub facing: V3,
}

/// A press being held. Times are seconds of any clock that only goes on.
#[derive(Clone, Debug)]
pub struct Dabs {
    pointer: Hit,
    /// How far the pointer went since the last dab of the drag.
    carry: f32,
    last: f64,
}

impl Dabs {
    /// The press: one dab where it landed.
    pub fn press(hit: Hit, t: f64) -> (Dabs, Vec<Hit>) {
        let held = Dabs {
            pointer: hit,
            carry: 0.0,
            last: t,
        };
        (held, vec![hit])
    }

    /// The pointer moved.
    pub fn moved(&mut self, hit: Hit, t: f64, radius: f32) -> Vec<Hit> {
        let mut out = Vec::new();
        let step = (SPACING * radius).max(1e-3);
        let way = sub(hit.at, self.pointer.at);
        let far = length(way);
        if far > GAP * radius.max(1e-3) {
            // Over a gap, or off the model and back: nothing between.
            out.push(hit);
            self.carry = 0.0;
            self.last = t;
        } else if far > 0.0 {
            let mut at = step - self.carry;
            let mut last = None;
            while at <= far + 1e-6 {
                let f = (at / far).clamp(0.0, 1.0);
                let facing = add(scale(self.pointer.facing, 1.0 - f), scale(hit.facing, f));
                out.push(Hit {
                    at: add(self.pointer.at, scale(way, f)),
                    facing: normal_of(facing).unwrap_or(hit.facing),
                });
                last = Some(at);
                at += step;
            }
            match last {
                Some(last) => {
                    self.carry = far - last;
                    self.last = t;
                }
                None => self.carry += far,
            }
        }
        self.pointer = hit;
        out
    }

    /// Time went by with the button held.
    pub fn held(&mut self, t: f64) -> Vec<Hit> {
        let due = ((t - self.last) * RATE + 1e-9).floor();
        if due < 1.0 {
            return Vec::new();
        }
        // In step with the clock; what a stall owes past the burst is let go.
        self.last += due / RATE;
        self.carry = 0.0;
        vec![self.pointer; due.min(BURST) as usize]
    }
}
