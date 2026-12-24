//! A part slowed as it grows taller (`enable_height_slowdown`), for a
//! printer that moves the part about: speed, acceleration and jerk are
//! held down from one height to another, and beyond it to the last values.
//!
//! Ported from the reference's GCode.cpp (`height_slowdown_role`,
//! `height_slowdown_limits`), which has it from Bambu Studio. What it holds
//! down is what an object is made of, walls, fill, gaps and ironing, and
//! the travel towards it; not the skirt, the brim, supports or the prime
//! tower.

use edge_extrusion::Role;

/// The process profile's height slowdown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightSlowdown {
    /// Where it starts and where it is whole, in mm
    /// (`slowdown_start_height`, `slowdown_end_height`).
    pub start: f64,
    pub end: f64,
    /// The top speed at either, in mm/s, and the top acceleration, in
    /// mm/s² (`slowdown_start_speed`, `slowdown_end_speed`,
    /// `slowdown_start_acc`, `slowdown_end_acc`).
    pub speeds: [f64; 2],
    pub accelerations: [f64; 2],
}

/// The most a line or the travel to it may do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Limit {
    /// In mm/s; the most jerk as well.
    pub(crate) speed: f64,
    pub(crate) acceleration: f64,
}

impl HeightSlowdown {
    /// What holds a line of `role` back on the layer whose top is at `z`.
    pub(crate) fn limit(&self, role: Role, z: f64) -> Option<Limit> {
        let of_the_object = match role {
            Role::ExternalPerimeter
            | Role::Perimeter
            | Role::OverhangPerimeter
            | Role::OverSupportPerimeter
            | Role::SparseInfill
            | Role::SolidInfill
            | Role::TopSolidInfill
            | Role::BottomSurface
            | Role::BottomOverSupport
            | Role::BridgeInfill
            | Role::InternalBridge
            | Role::GapFill
            | Role::Ironing => true,
            Role::Skirt
            | Role::Brim
            | Role::Support
            | Role::SupportInterface
            | Role::SupportIroning
            | Role::PrimeTower
            | Role::PrimeLine => false,
        };
        if !of_the_object || self.start >= self.end || z < self.start {
            return None;
        }
        let up = ((z - self.start) / (self.end - self.start)).min(1.0);
        let at = |[from, to]: [f64; 2]| from + (to - from) * up;
        Some(Limit {
            speed: at(self.speeds),
            acceleration: at(self.accelerations),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_comes_on_between_two_heights() {
        let slowdown = HeightSlowdown {
            start: 100.0,
            end: 200.0,
            speeds: [300.0, 100.0],
            accelerations: [8000.0, 2000.0],
        };
        let at = |z: f64| slowdown.limit(Role::Perimeter, z);
        assert_eq!(at(99.9), None);
        let limit = |speed, acceleration| {
            Some(Limit {
                speed,
                acceleration,
            })
        };
        assert_eq!(at(100.0), limit(300.0, 8000.0));
        assert_eq!(at(125.0), limit(250.0, 6500.0));
        assert_eq!(at(200.0), limit(100.0, 2000.0));
        assert_eq!(at(350.0), limit(100.0, 2000.0));
        // Not what is no part of the object.
        assert_eq!(slowdown.limit(Role::Support, 150.0), None);
        assert_eq!(slowdown.limit(Role::PrimeTower, 150.0), None);
        // Heights the wrong way round ask for nothing.
        let none = HeightSlowdown {
            start: 200.0,
            ..slowdown
        };
        assert_eq!(none.limit(Role::Perimeter, 350.0), None);
    }
}
