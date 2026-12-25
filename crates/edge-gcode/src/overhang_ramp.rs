//! Where along an outer wall the acceleration near overhangs applies
//! (`overhang_ramp_acceleration`): lengths and speeds alone, no G-code
//! (GCode/OverhangRamp.cpp), and how the writer cuts them into a wall
//! (GCode.cpp `plan_overhang_ramp`).
//!
//! A wall is written twice for it: read, move by move, with nothing of it
//! kept, and then with the lower acceleration where the zones found lie.
//! Its line, speeds and flow stay as they are. Not looked at: the speed
//! curved tops are held to, under which no wall counts as slowed there.

use std::io;

use edge_extrusion::{Flow, Role};
use edge_geom::{Point2, unscaled};

use crate::{Motion, Writer, arc, distance};

/// The lowest acceleration the setting asks for, in mm/s²: 30 entered for
/// 30 % would make a print several times longer.
pub(crate) const LEAST_ACCELERATION: f64 = 500.0;
/// A wall that prints at least this much slower than its own speed, in
/// mm/s, is a slowed stretch.
const LEAST_SLOWDOWN: f64 = 10.0;
/// A change of speed of more than this, in mm/s, is a speed step.
const LEAST_STEP: f64 = 1.0;
/// How much longer than the speed change itself a zone is made.
const MARGIN: f64 = 1.25;
/// What a zone holds at least on either side of a speed step, in mm.
const PAD: f64 = 1.0;
/// Two zones nearer to each other than this, in mm, are one.
const LEAST_GAP: f64 = 5.0;
/// The turn at a move shorter than this, in mm, is not read as a corner.
pub(crate) const LEAST_CORNER_MOVE: f64 = 0.05;
/// libslic3r's `EPSILON`.
const EPSILON: f64 = 1e-4;

/// One move of a wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Move {
    /// In mm.
    pub(crate) length: f64,
    /// What it prints at, in mm/s.
    pub(crate) speed: f64,
    /// The wall's own speed there.
    pub(crate) wall_speed: f64,
    /// The highest speed the printer takes the corner at where the move
    /// starts.
    pub(crate) corner_speed: f64,
}

/// From where to where along the wall, in mm.
pub(crate) type Zone = (f64, f64);

fn is_slowed(one: &Move) -> bool {
    one.wall_speed - one.speed >= LEAST_SLOWDOWN - 1e-3
}

/// The highest speed at which a printer goes from one direction into the
/// other, both of length 1. `jerk` is the speed it takes a corner of 90
/// degrees at (jerk, or Klipper's square corner velocity). The faster of
/// the two rules firmwares have, so that a corner is not called harder
/// than it is.
pub(crate) fn corner_speed(from: [f64; 2], to: [f64; 2], jerk: f64) -> f64 {
    // Twice the sine of half the turn.
    let change = (to[0] - from[0]).hypot(to[1] - from[1]);
    if change < 1e-6 {
        return f64::INFINITY;
    }
    let by_jerk = 2f64.sqrt() / change;
    let cos_half = (1.0 - 0.25 * change * change).max(0.0).sqrt();
    let by_deviation = ((2f64.sqrt() - 1.0) * cos_half / (1.0 - cos_half).max(1e-12)).sqrt();
    jerk * by_jerk.max(by_deviation)
}

/// The part of a zone on the fast side of a speed step: what the head needs
/// from the squared speed `squared`, which it has at the step, to the speed
/// of the moves there, with the margin. Those are `first` and the moves
/// after it, or before it where `back`. It ends at the first corner that is
/// taken no faster than the head is at the step.
fn lead(
    moves: &[Move],
    closed: bool,
    (first, back): (usize, bool),
    mut squared: f64,
    acceleration: f64,
) -> f64 {
    let count = moves.len();
    let at_step = squared.sqrt() + EPSILON;
    let mut walked = 0.0;
    let mut found: Option<f64> = None;
    for step in 0..count {
        if found.is_some_and(|lead| walked >= lead) {
            break;
        }
        let at = if back {
            match first.checked_sub(step) {
                Some(at) => at,
                None if closed => first + count - step,
                None => break,
            }
        } else if first + step < count {
            first + step
        } else if closed {
            first + step - count
        } else {
            break;
        };
        // The corner the head comes to before this move.
        let corner = if back { (at + 1) % count } else { at };
        if moves[corner].corner_speed <= at_step {
            return walked;
        }
        let one = &moves[at];
        if found.is_none() {
            let need = (one.speed * one.speed - squared) / (2.0 * acceleration);
            if need <= one.length {
                found = Some((MARGIN * (walked + need.max(0.0))).max(PAD));
            }
            squared += 2.0 * acceleration * one.length;
        }
        walked += one.length;
    }
    found.unwrap_or_else(|| (MARGIN * walked).max(PAD))
}

/// The zones of a wall. A speed step of a slowed stretch (into it, inside
/// it or out of it) has one: on the fast side the length the printer needs
/// at `acceleration` to change between the speeds, with a margin, on the
/// slow side the pad. A zone ends at a corner the printer takes no faster
/// than the head is at the step. They come sorted, apart from each other
/// and inside the wall. Where the moves go round a loop (`closed`) a zone
/// runs on across its first point, and is then two. An edge within a
/// quarter of the line's `width` of the end of a move is put there.
pub(crate) fn zones(all: &[Move], closed: bool, acceleration: f64, width: f64) -> Vec<Zone> {
    // Moves of no length have no speed.
    let moves: Vec<Move> = (all.iter().copied())
        .filter(|one| one.length > EPSILON)
        .collect();
    let count = moves.len();
    if !(acceleration > 0.0 && moves.iter().any(is_slowed)) {
        return Vec::new();
    }
    let mut ends = vec![0.0; count + 1];
    for (at, one) in moves.iter().enumerate() {
        ends[at + 1] = ends[at] + one.length;
    }
    let total = ends[count];

    // The squared speed the head can have where it leaves a move, and
    // (backwards) where it enters one: a short, faster move after a slow
    // stretch is not printed at its full speed. Twice round a loop.
    let (mut leaving, mut entering) = (vec![0.0; count], vec![0.0; count]);
    for step in 0..(if closed { 2 * count } else { count }) {
        let pass = |squared: &mut [f64], at: usize, from: usize| {
            let own = moves[at].speed * moves[at].speed;
            squared[at] = if step == 0 {
                own
            } else {
                own.min(squared[from] + 2.0 * acceleration * moves[at].length)
            };
        };
        let (at, back) = (step % count, count - 1 - step % count);
        pass(&mut leaving, at, (at + count - 1) % count);
        pass(&mut entering, back, (back + 1) % count);
    }

    let snap = 0.25 * width;
    let to_move_end = |place: f64| {
        let next = ends.partition_point(|end| *end < place);
        let Some(&after) = ends.get(next) else {
            return total;
        };
        let nearest = match next.checked_sub(1) {
            Some(before) if place - ends[before] < after - place => ends[before],
            _ => after,
        };
        if (nearest - place).abs() <= snap {
            nearest
        } else {
            place
        }
    };
    let mut found: Vec<Zone> = Vec::new();
    let mut add = |start: f64, end: f64| {
        let zone = (to_move_end(start.max(0.0)), to_move_end(end.min(total)));
        if zone.1 > zone.0 {
            found.push(zone);
        }
    };
    // The speed steps: at the start of each move but the first of an open
    // wall.
    for at in usize::from(!closed)..count {
        let before = (at + count - 1) % count;
        let change = moves[at].speed - moves[before].speed;
        if change.abs() <= LEAST_STEP || !(is_slowed(&moves[at]) || is_slowed(&moves[before])) {
            continue;
        }
        let faster = change > 0.0;
        let lead = if faster {
            lead(&moves, closed, (at, false), leaving[before], acceleration)
        } else {
            lead(&moves, closed, (before, true), entering[at], acceleration)
        };
        if lead <= 0.0 {
            // The step is at such a corner.
            continue;
        }
        let start = ends[at] - if faster { PAD } else { lead };
        let end = ends[at] + if faster { lead } else { PAD };
        if closed && end - start >= total {
            return vec![(0.0, total)];
        }
        add(start, end);
        if closed && start < 0.0 {
            add(start + total, total);
        }
        if closed && end > total {
            add(0.0, end - total);
        }
    }

    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut merged: Vec<Zone> = Vec::new();
    for zone in found {
        match merged.last_mut() {
            Some(last) if zone.0 - last.1 < LEAST_GAP => last.1 = last.1.max(zone.1),
            _ => merged.push(zone),
        }
    }
    // The same across the first point of a loop.
    if closed
        && let (Some(first), Some(last)) = (merged.first().copied(), merged.last().copied())
        && first.0 + (total - last.1) < LEAST_GAP
    {
        merged[0].0 = 0.0;
        if let Some(last) = merged.last_mut() {
            last.1 = total;
        }
    }
    merged
}

/// What the setting asks for on a printer (`overhang_ramp_acceleration`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asked {
    /// In mm/s².
    pub acceleration: f64,
    /// The speed the printer takes a corner of 90 degrees at, in mm/s, not
    /// lower than it is; 0 where it is not known.
    pub corner: f64,
}

/// One move of a wall as it was read.
pub(crate) struct Read {
    length: f64,
    /// Of length 1; none for a move too short to have one.
    direction: Option<[f64; 2]>,
    speed: f64,
    /// The speed of the wall it is of; none over air, where the wall it
    /// belongs to says it.
    own: Option<f64>,
    width: f64,
}

/// A wall's moves being read, or its zones being laid.
pub(crate) enum Ramp {
    Reading {
        moves: Vec<Read>,
        closed: bool,
    },
    Laying {
        zones: Vec<Zone>,
        acceleration: f64,
        /// How far along the wall the nozzle is, in mm.
        walked: f64,
        /// Whether the path being laid is in a zone all along, and where
        /// it ends: it keeps its arcs.
        whole: Option<(bool, f64)>,
        /// The acceleration of the last move, and what it would be outside
        /// the zones.
        last: Option<(f64, f64)>,
    },
}

/// The zones of a wall that was read.
fn of_wall(moves: &[Read], closed: bool, asked: Asked) -> Vec<Zone> {
    let mut all: Vec<Move> = Vec::with_capacity(moves.len());
    for (at, one) in moves.iter().enumerate() {
        // An overhang wall has a speed of its own: it is slow against the
        // outer wall it belongs to.
        let wall_speed = (one.own)
            .or_else(|| moves[..at].iter().rev().find_map(|other| other.own))
            .or_else(|| moves[at..].iter().find_map(|other| other.own));
        all.push(Move {
            length: one.length,
            speed: one.speed,
            wall_speed: wall_speed.unwrap_or(0.0),
            corner_speed: f64::INFINITY,
        });
    }
    // Each corner is between two moves with a direction, across the first
    // point of a loop too.
    if asked.corner > 0.0 {
        let mut from = (moves.iter().rev())
            .find_map(|one| one.direction)
            .filter(|_| closed);
        for (one, read) in all.iter_mut().zip(moves) {
            if let Some(to) = read.direction {
                if let Some(from) = from {
                    one.corner_speed = corner_speed(from, to, asked.corner);
                }
                from = Some(to);
            }
        }
    }
    let width = moves.iter().fold(0.0, |most: f64, one| most.max(one.width));
    zones(&all, closed, asked.acceleration, width)
}

impl Writer<'_> {
    /// Lays an outer wall by `lay`, with the acceleration near overhangs
    /// where that is asked for and the wall has a stretch slowed for one.
    /// `closed` says it goes round a loop; one with a scarf does not, which
    /// lays the seam's stretch twice.
    pub(crate) fn ramped<T>(
        &mut self,
        closed: bool,
        lay: impl Fn(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        let asked = (self.settings.overhang_ramp).filter(|_| {
            self.ramp.is_none()
                && !self.state.first_layer
                && !self.first_over_raft(Role::ExternalPerimeter)
        });
        let Some(asked) = asked else {
            return lay(self);
        };
        let before = self.state.clone();
        let kept = (self.out.len(), self.free.len(), self.measured_used);
        self.ramp = Some(Ramp::Reading {
            moves: Vec::new(),
            closed,
        });
        let read = lay(self);
        let ramp = self.ramp.take();
        self.out.truncate(kept.0);
        self.free.truncate(kept.1);
        self.measured_used = kept.2;
        self.state = before;
        read?;
        let zones = match ramp {
            Some(Ramp::Reading { moves, closed }) => of_wall(&moves, closed, asked),
            _ => Vec::new(),
        };
        if zones.is_empty() {
            return lay(self);
        }
        self.ramp = Some(Ramp::Laying {
            zones,
            acceleration: asked.acceleration,
            walked: 0.0,
            whole: None,
            last: None,
        });
        let laid = lay(self);
        // The wall is done: what follows finds the acceleration the wall
        // leaves without the setting.
        if let Some(Ramp::Laying {
            last: Some((_, own)),
            ..
        }) = self.ramp.take()
        {
            self.accelerate_and_jerk(false, own, 0.0)?;
        }
        laid
    }

    /// Whether a path that may have arcs is laid straight from point to
    /// point, as it is where a zone begins or ends on its way. `long` is
    /// its length so.
    pub(crate) fn ramp_cuts(&mut self, long: f64) -> bool {
        match &mut self.ramp {
            None => false,
            Some(Ramp::Reading { .. }) => true,
            Some(Ramp::Laying {
                zones,
                walked,
                whole,
                ..
            }) => {
                let (from, to) = (*walked + EPSILON, *walked + long - EPSILON);
                let inside = |edge: f64| edge > from && edge < to;
                if zones.iter().any(|zone| inside(zone.0) || inside(zone.1)) {
                    return true;
                }
                let zone = (zones.iter()).any(|zone| zone.0 <= from && zone.1 > from);
                *whole = Some((zone, *walked + long));
                false
            }
        }
    }

    /// The end of a path [`Self::ramp_cuts`] left whole.
    pub(crate) fn ramp_goes_on(&mut self) {
        if let Some(Ramp::Laying { walked, whole, .. }) = &mut self.ramp
            && let Some((_, end)) = whole.take()
        {
            *walked = end;
        }
    }

    /// [`Writer::lay_move`] on a wall that is being read, or that has zones:
    /// a move is cut where one begins or ends.
    pub(crate) fn lay(
        &mut self,
        to: Point2,
        turn: Option<&arc::Arc>,
        role: Role,
        flow: &Flow,
        motion: Motion,
    ) -> io::Result<()> {
        if self.ramp.is_none() {
            return self.lay_move(to, turn, role, flow, motion);
        }
        let from = self.state.position.unwrap_or(to);
        let length = distance(from, to);
        let own = (role != Role::OverhangPerimeter)
            .then(|| self.motion(role, flow, self.state.first_layer).speed);
        let mut pieces: Vec<(Point2, bool, f64)> = Vec::new();
        match &mut self.ramp {
            None => {}
            Some(Ramp::Reading { moves, closed }) => {
                if length > 0.0 {
                    let along = |a: i64, b: i64| (unscaled(b) - unscaled(a)) / length;
                    moves.push(Read {
                        length,
                        direction: (length >= LEAST_CORNER_MOVE)
                            .then(|| [along(from.x, to.x), along(from.y, to.y)]),
                        speed: motion.speed,
                        own,
                        width: flow.width,
                    });
                }
                *closed &= self.state.slope.is_none();
                self.state.position = Some(to);
                return Ok(());
            }
            Some(Ramp::Laying {
                whole: Some((zone, _)),
                ..
            }) => pieces.push((to, *zone, 0.0)),
            Some(Ramp::Laying { zones, walked, .. }) => {
                let (start, end) = (*walked, *walked + length);
                let mut edges = (zones.iter())
                    .flat_map(|zone| [(zone.0, false), (zone.1, true)])
                    .skip_while(|(edge, _)| *edge <= start + EPSILON)
                    .peekable();
                // Up to its end a move is what it is before the next edge.
                while let Some((edge, zone)) = edges.next_if(|(edge, _)| *edge < end - EPSILON) {
                    let share = (edge - start) / length;
                    let on = |a: i64, b: i64| a + ((b - a) as f64 * share) as i64;
                    let cut = Point2 {
                        x: on(from.x, to.x),
                        y: on(from.y, to.y),
                    };
                    pieces.push((cut, zone, end - edge));
                }
                let zone = edges.peek().is_some_and(|(_, ends)| *ends);
                pieces.push((to, zone, 0.0));
                *walked = end;
            }
        }
        for (to, zone, ahead) in pieces {
            let mut slower = motion;
            if let Some(Ramp::Laying {
                acceleration, last, ..
            }) = &mut self.ramp
            {
                if zone {
                    slower.acceleration = slower.acceleration.min(*acceleration);
                }
                match last {
                    // A Bambu printer drops the G-code of a skipped object
                    // whole, and the acceleration written in it: a wall
                    // with a zone says which one it starts with.
                    None if self.settings.bambu => self.state.acceleration = 0.0,
                    Some(last) if last.0 != slower.acceleration => {
                        self.state.advance.ramped = true;
                    }
                    _ => {}
                }
                *last = Some((slower.acceleration, motion.acceleration));
            }
            // A move of a scarf is laid at the flow of its end: a piece cut
            // off it keeps it.
            if let Some(slope) = &mut self.state.slope {
                slope.ahead = ahead;
            }
            self.lay_move(to, turn, role, flow, slower)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANY: f64 = f64::INFINITY;

    /// Moves of a wall of 200 mm/s.
    fn wall(moves: &[(f64, f64, f64)]) -> Vec<Move> {
        (moves.iter())
            .map(|&(length, speed, corner_speed)| Move {
                length,
                speed,
                wall_speed: 200.0,
                corner_speed,
            })
            .collect()
    }

    fn near(found: &[Zone], wanted: &[Zone]) {
        assert!(
            found.len() == wanted.len()
                && (found.iter().zip(wanted))
                    .all(|(a, b)| (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6),
            "{found:?}, not {wanted:?}"
        );
    }

    #[test]
    fn a_zone_is_as_long_as_the_change_of_speed_takes() {
        // From 200 to 20 mm/s at 2000 mm/s²: 9.9 mm, and a quarter more.
        let long = 1.25 * (200.0 * 200.0 - 20.0 * 20.0) / 4000.0;
        let one = wall(&[(50.0, 200.0, ANY), (30.0, 20.0, ANY), (50.0, 200.0, ANY)]);
        near(
            &zones(&one, false, 2000.0, 0.4),
            &[(50.0 - long, 51.0), (79.0, 80.0 + long)],
        );
        // Round a loop, a slowed stretch over its first point.
        let two = wall(&[(5.0, 20.0, ANY), (90.0, 200.0, ANY), (5.0, 20.0, ANY)]);
        near(
            &zones(&two, true, 2000.0, 0.4),
            &[(4.0, 5.0 + long), (95.0 - long, 96.0)],
        );
        // Nothing where nothing is slowed.
        assert_eq!(zones(&wall(&[(50.0, 195.0, ANY)]), true, 2000.0, 0.4), []);
    }

    #[test]
    fn a_zone_ends_at_a_corner_no_faster_than_the_overhang() {
        let one = wall(&[
            (40.0, 200.0, ANY),
            (4.0, 200.0, 10.0),
            (30.0, 20.0, ANY),
            (50.0, 200.0, 10.0),
        ]);
        // Out of it there is the corner at once, into it 4 mm before.
        near(&zones(&one, false, 2000.0, 0.4), &[(40.0, 45.0)]);
    }

    #[test]
    fn a_corner_is_taken_the_faster_of_two_ways() {
        let right = corner_speed([1.0, 0.0], [0.0, 1.0], 9.0);
        assert!((right - 9.0).abs() < 1e-9, "{right}");
        assert_eq!(corner_speed([1.0, 0.0], [1.0, 0.0], 9.0), f64::INFINITY);
        assert!(corner_speed([1.0, 0.0], [0.98, 0.2], 9.0) > 40.0);
    }
}
