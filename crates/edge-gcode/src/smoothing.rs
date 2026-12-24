//! Extrusion rate smoothing: no sudden change of how much plastic is asked
//! of the nozzle from one line to the next
//! (`max_volumetric_extrusion_rate_slope`), after the reference's
//! PressureEqualizer.cpp.
//!
//! Lines laid one after another, with gaps of at most 3 mm between them,
//! make a run. Going back from each line and forward again, a faster line is
//! slowed towards the end that meets a slower one, so that the volume laid a
//! second changes no quicker than asked; it is then written in pieces, each
//! at its own whole number of mm/s.
//!
//! It reads the layers' finished text, the lines it may slow marked by
//! [`mark`], and holds each layer until it has seen the next, as a run may go
//! on over the layer change. The reference smooths before its cooling slows
//! the layer and here it is done after: the ramps up from the slow lines are
//! the same, and a cap on every speed cuts them off at the same place. What
//! the smoothing costs is counted into the layer's time beforehand
//! ([`Smoother::ahead`]), so that a layer is not slowed for more than it
//! lacks.
//!
//! Not as the reference has it, on purpose:
//! - the last line of a run, and a run of only two, are left out there
//!   (`process_layer` stops one short, `adjust_volumetric_rate` returns
//!   under three): a wall that ends on its slow stretch is not slowed
//!   towards it;
//! - a line left as it was after one that was slowed has no speed of its own
//!   there, and so runs at the slowed one's last;
//! - the piece after a line slowed at both ends goes nowhere there (`E0`).

use edge_extrusion::Role;

/// What the process profile asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RateSmoothing {
    /// By how much the volume laid a second may change in one, in mm³/s²
    /// (`max_volumetric_extrusion_rate_slope`).
    pub slope: f64,
    /// The longest piece a line is cut into where its speed changes, in mm
    /// (`max_volumetric_extrusion_rate_slope_segment_length`).
    pub piece: f64,
    /// Only outer walls and overhangs are slowed
    /// (`extrusion_rate_smoothing_external_perimeter_only`).
    pub outer_only: bool,
}

/// The widest gap in mm a run goes on over.
const GAP: f64 = 3.0;
/// How many lines back from each a change is carried.
const LOOK_BACK: usize = 128;
/// A change of rate that is not worth cutting a line up for, in whole
/// mm³/min.
const TRIVIAL: f64 = 10.0;

const MARK: &str = " ;_RATE:";

/// The words after a line that is the smoothing's to slow: what it lays, in
/// which filament, and whether the cooling leaves its speed alone.
pub(crate) fn mark(role: Role, filament: usize, held: bool) -> String {
    format!("{MARK}{},{filament},{}", role as u8, u8::from(held))
}

#[derive(Clone, Debug)]
struct Line {
    /// The text without its mark or its line end.
    text: Vec<u8>,
    from: [f64; 3],
    to: [f64; 3],
    /// Whether it is a move, and one that lays plastic along it.
    moves: bool,
    lays: bool,
    /// Millimetres of filament.
    feed: f64,
    /// In mm/s, and the most its filament is printed at.
    speed: f64,
    fastest: f64,
    role: Option<u8>,
    /// Marked as one to slow, and as one the cooling leaves alone.
    marked: bool,
    held: bool,
    /// Volume a second in mm³: as asked, and where it starts and ends.
    rate: f64,
    start: f64,
    end: f64,
    changed: bool,
}

impl Line {
    fn length(&self) -> f64 {
        (0..3)
            .map(|axis| (self.to[axis] - self.from[axis]).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    fn across(&self) -> f64 {
        (self.to[0] - self.from[0]).hypot(self.to[1] - self.from[1])
    }
}

/// A stretch of a line that was cut up: where it ends, as a share of the
/// line, and its speed in mm/s.
type Piece = (f64, f64);

/// A layer's text as the smoothing will leave it ([`Smoother::ahead`]).
pub(crate) struct Ahead {
    pub(crate) text: Vec<u8>,
    /// Where each line starts that may be slowed, and which of those of the
    /// layer as laid it is a piece of.
    pub(crate) free: Vec<usize>,
    pub(crate) whose: Vec<usize>,
    /// Where the timing starts.
    pub(crate) from: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct Smoother {
    asked: RateSmoothing,
    /// Each filament's cross-section in mm², and the fastest it is printed
    /// in mm/s.
    filaments: Vec<(f64, f64)>,
    at: [f64; 3],
    speed: f64,
    /// The speed last written.
    said: f64,
    role: Option<u8>,
    filament: usize,
    /// The layer held back.
    lines: Vec<Line>,
    /// How many seconds longer the lines let out take than they were
    /// written to.
    pub(crate) longer: f64,
}

impl Smoother {
    pub(crate) fn new(asked: RateSmoothing, filaments: Vec<(f64, f64)>) -> Self {
        Self {
            asked,
            filaments,
            at: [0.0; 3],
            speed: 0.0,
            said: 0.0,
            role: None,
            filament: 0,
            lines: Vec::new(),
            longer: 0.0,
        }
    }

    /// Takes in a layer and gives the one before it, smoothed.
    pub(crate) fn layer(&mut self, text: &[u8]) -> Vec<u8> {
        let before = self.lines.len();
        self.read(text);
        self.smooth();
        self.let_out(before)
    }

    /// The layer still held back.
    pub(crate) fn rest(&mut self) -> Vec<u8> {
        self.let_out(self.lines.len())
    }

    /// Goes by text written between two layers that is not smoothed;
    /// nothing may be held back.
    pub(crate) fn pass(&mut self, text: &[u8]) {
        self.read(text);
        self.lines.clear();
        self.said = self.speed;
    }

    /// A layer as it comes out by itself, before the cooling has slowed
    /// it: its text, where in that each line starts that the cooling is
    /// free to slow, and where what starts at `from` in `text` is now.
    pub(crate) fn ahead(&self, text: &[u8], from: usize) -> Ahead {
        let mut own = Self {
            lines: Vec::new(),
            filaments: self.filaments.clone(),
            ..*self
        };
        own.read(text);
        own.smooth();
        let lines = std::mem::take(&mut own.lines);
        let first = text[..from].iter().filter(|byte| **byte == b'\n').count();
        let mut out = Vec::new();
        let mut free = Vec::new();
        let mut whose = Vec::new();
        let mut marked = 0;
        let mut now = 0;
        for (number, line) in lines.iter().enumerate() {
            if number == first {
                now = out.len();
            }
            let head = out.len();
            own.write(line, &mut out);
            if line.marked && !line.held {
                free.push(head);
                let ends = (head..out.len() - 1).filter(|at| out[*at] == b'\n');
                free.extend(ends.map(|at| at + 1));
                whose.resize(free.len(), marked);
                marked += 1;
            }
        }
        Ahead {
            text: out,
            free,
            whose,
            from: now,
        }
    }

    fn read(&mut self, text: &[u8]) {
        for line in text.split_inclusive(|byte| *byte == b'\n') {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            self.read_line(line);
        }
    }

    fn read_line(&mut self, text: &[u8]) {
        // Only a move's end can carry a mark.
        let mut marked = false;
        let mut held = false;
        let mut text = text;
        if text.first() == Some(&b'G') {
            let mark = MARK.as_bytes();
            if let Some(at) = (text.windows(mark.len())).rposition(|part| part == mark) {
                let mut words = text[at + mark.len()..]
                    .split(|byte| *byte == b',')
                    .filter_map(|word| std::str::from_utf8(word).ok()?.parse::<usize>().ok());
                self.role = words.next().map(|role| role as u8);
                self.filament = words.next().unwrap_or(0);
                held = words.next() == Some(1);
                marked = true;
                text = &text[..at];
            }
        }
        let mut line = Line {
            text: text.to_vec(),
            from: self.at,
            to: self.at,
            moves: false,
            lays: false,
            feed: 0.0,
            speed: self.speed,
            fastest: f64::INFINITY,
            role: self.role,
            marked,
            held,
            rate: 0.0,
            start: 0.0,
            end: 0.0,
            changed: false,
        };
        let code = text.split(|byte| *byte == b';').next().unwrap_or(text);
        let mut words = code
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|word| !word.is_empty());
        let straight = match words.next() {
            Some(b"G0" | b"G1") => true,
            Some(b"G2" | b"G3") => false,
            _ => {
                self.lines.push(line);
                return;
            }
        };
        line.moves = true;
        for word in words {
            let Some(value) =
                (std::str::from_utf8(&word[1..]).ok()).and_then(|value| value.parse::<f64>().ok())
            else {
                continue;
            };
            match word[0] {
                b'X' => line.to[0] = value,
                b'Y' => line.to[1] = value,
                b'Z' => line.to[2] = value,
                b'E' => line.feed = value,
                b'F' => self.speed = value / 60.0,
                _ => {}
            }
        }
        line.speed = self.speed;
        self.at = line.to;
        line.lays = straight && line.feed > 0.0 && line.across() > 0.0;
        if line.lays {
            let whose = (self.filaments.get(self.filament)).or_else(|| self.filaments.first());
            let (area, fastest) = whose.copied().unwrap_or((0.0, f64::INFINITY));
            line.fastest = fastest;
            line.rate = area * line.speed * line.feed / line.length();
            (line.start, line.end) = (line.rate, line.rate);
        }
        self.lines.push(line);
    }

    /// Finds the runs and slows the lines of each (`process_layer`).
    fn smooth(&mut self) {
        let mut next = 0;
        while let Some(first) = (next..self.lines.len()).find(|at| self.lines[*at].lays) {
            let mut last = first;
            let mut gap = 0.0;
            for at in first + 1..self.lines.len() {
                if self.lines[at].lays {
                    last = at;
                    gap = 0.0;
                } else {
                    gap += self.lines[at].across();
                    if gap > GAP {
                        break;
                    }
                }
            }
            for at in first + 1..=last {
                if self.lines[at].lays {
                    self.slow_towards(first.max(at.saturating_sub(LOOK_BACK)), at);
                }
            }
            next = last + 1;
        }
    }

    /// Whether a line's speed is the smoothing's to change: not a bridge,
    /// nor ironing.
    fn slows(&self, line: &Line) -> bool {
        let is = |role: Role| line.role == Some(role as u8);
        line.marked
            && !is(Role::BridgeInfill)
            && !is(Role::Ironing)
            && (!self.asked.outer_only
                || is(Role::ExternalPerimeter)
                || is(Role::OverhangPerimeter))
    }

    /// Slows the lines from `first` to `last` for the rate `last` starts at,
    /// back from it, and then forward again (`adjust_volumetric_rate`). The
    /// reference keeps a limit for each kind of line, of which only the kind
    /// it sets out from ever has one.
    fn slow_towards(&mut self, first: usize, last: usize) {
        let ironing = Some(Role::Ironing as u8);
        let slope = self.asked.slope;
        let kind = self.lines[last].role;
        let limited = kind.is_some() && kind != ironing;
        let mut limit = self.lines[last].start;
        let mut at = last;
        while let Some(before) = (first..at).rev().find(|at| self.lines[*at].lays) {
            // Nothing slows ahead of ironing.
            let skipped = self.lines[at].role == ironing;
            let after = self.lines[at].start;
            at = before;
            if skipped || !limited {
                continue;
            }
            let slows = self.slows(&self.lines[at]);
            let line = &mut self.lines[at];
            let own = line.role == kind;
            let mut end = if own { limit.min(after) } else { limit };
            if !slows {
                end = line.end;
            } else if line.end > end {
                line.end = end;
                line.changed = true;
            } else if own {
                end = line.end;
            }
            if slows {
                let start =
                    (end * end + 2.0 * line.rate * line.length() * slope / line.speed).sqrt();
                if start < line.start {
                    line.start = start;
                    line.changed = true;
                }
            }
            if line.role != ironing {
                limit = line.start;
            }
        }

        let kind = self.lines[at].role;
        let limited = kind.is_some() && kind != ironing;
        let mut limit = self.lines[at].end;
        while let Some(after) = (at + 1..=last).find(|at| self.lines[*at].lays) {
            let skipped = self.lines[at].role == ironing;
            let before = self.lines[at].end;
            at = after;
            if skipped || !limited {
                continue;
            }
            let slows = self.slows(&self.lines[at]);
            let line = &mut self.lines[at];
            let own = line.role == kind;
            let mut start = if own { limit.min(before) } else { limit };
            if !slows {
                start = line.start;
            } else if line.start > start {
                line.start = start;
                line.changed = true;
            } else if own {
                start = line.start;
            }
            if slows {
                let end =
                    (start * start + 2.0 * line.rate * line.length() * slope / line.speed).sqrt();
                if end < line.end {
                    line.end = end;
                    line.changed = true;
                }
            }
            if line.role != ironing {
                limit = line.end;
            }
        }
    }

    /// The pieces a slowed line is written in (`output_gcode_line`).
    fn pieces(&self, line: &Line) -> Vec<Piece> {
        let longest = self.asked.piece;
        let slope = self.asked.slope;
        let length = line.length();
        let (rate, start, end) = (line.rate, line.start, line.end);
        // At least 1 mm/s, and whole ones, but for the most there is.
        let whole = |speed: f64| speed.round().max(1.0).min(line.fastest);
        let speed_at = |at: f64| line.speed * at / rate;
        let trivial = |change: f64| (change * 60.0).round() < TRIVIAL;
        let count = |length: f64| (length / longest).ceil().max(1.0) as usize;

        let most = (end - start).abs().max(rate - start).max(rate - end);
        if count(length) == 1 || trivial(most) {
            return vec![(
                1.0,
                whole(line.speed * (0.5 * (start + end) / rate).max(0.05)),
            )];
        }
        // `n` pieces of the stretch from one share of the line to another,
        // each at the speed halfway along it.
        let ramp = |(from, to): (f64, f64), (first, last): (f64, f64), n: usize| {
            (1..=n).map(move |at| {
                let share = at as f64 / n as f64;
                let middle = (at as f64 - 0.5) / n as f64;
                (
                    from + (to - from) * share,
                    whole(first + (last - first) * middle),
                )
            })
        };
        let (first, last) = (speed_at(start), speed_at(end));

        // Slower at both ends: up, along, and down again, keeping at least
        // one piece's worth at the top.
        if rate > start && rate > end {
            let volume = length * rate / line.speed;
            let sloped = volume - volume * longest / length;
            let needs = (2.0 * rate * rate - start * start - end * end) / 2.0 / slope;
            let top = if needs > sloped {
                ((2.0 * sloped * slope + start * start + end * end) / 2.0).sqrt()
            } else {
                rate
            };
            if top > start && top > end && !trivial((top - start).min(top - end)) {
                let fastest = speed_at(top);
                let up = (top - start) / slope * (fastest + first) / 2.0 / length;
                let down = 1.0 - (top - end) / slope * (fastest + last) / 2.0 / length;
                let mut pieces: Vec<Piece> =
                    ramp((0.0, up), (first, fastest), count(up * length)).collect();
                pieces.push((down, whole(fastest)));
                pieces.extend(ramp(
                    (down, 1.0),
                    (fastest, last),
                    count((1.0 - down) * length),
                ));
                return pieces;
            }
        }

        // One slope, over as much of the line as it takes, at its slow end;
        // the last piece goes at the speed the line ends at.
        let average = 0.5 * (first + last);
        let mut sloped = length;
        let time = (start - end).abs() / slope;
        if time < length / average && length - time * average >= 0.5 * longest {
            sloped = time * average;
        }
        let n = count(sloped);
        let steady = length - sloped;
        let mut pieces: Vec<Piece> = Vec::with_capacity(n + 1);
        let stretch = if steady > 0.0 && start >= end {
            pieces.push((steady / length, whole(first)));
            (steady / length, 1.0)
        } else {
            (0.0, sloped / length)
        };
        pieces.extend(ramp(stretch, (first, last), n).take(n - 1));
        pieces.push((1.0, whole(last)));
        pieces
    }

    /// Writes the first `count` lines held back.
    fn let_out(&mut self, count: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let lines: Vec<Line> = self.lines.drain(..count).collect();
        for line in &lines {
            self.write(line, &mut out);
        }
        out
    }

    /// Writes one line out, in its pieces where it was slowed.
    fn write(&mut self, line: &Line, out: &mut Vec<u8>) {
        if !line.changed {
            // After a slowed line the speed has to be said again.
            let code = line.text.split(|byte| *byte == b';').next();
            let says = code.is_some_and(|code| code.contains(&b'F'));
            if line.moves && !says && self.said != line.speed {
                crate::layer_time::say_speed(out, &line.text, line.speed * 60.0);
            } else {
                out.extend_from_slice(&line.text);
            }
            if line.moves {
                self.said = line.speed;
            }
            out.push(b'\n');
            return;
        }
        let says_z = line.to[2] != line.from[2]
            || line
                .text
                .split(|byte| *byte == b' ')
                .any(|word| word.first() == Some(&b'Z'));
        let mut from = 0.0;
        let mut fed = 0;
        let total = (line.feed * 1e5).round() as i64;
        for (until, speed) in self.pieces(line) {
            let at = |axis: usize| line.from[axis] + (line.to[axis] - line.from[axis]) * until;
            let mut text = format!("G1 X{:.3} Y{:.3}", at(0), at(1));
            if says_z {
                text.push_str(&format!(" Z{:.3}", at(2)));
            }
            // What is fed adds up to what the line asked for.
            let so_far = (line.feed * until * 1e5).round() as i64;
            let so_far = if until >= 1.0 { total } else { so_far };
            text.push_str(&format!(" E{:.5}", (so_far - fed) as f64 / 1e5));
            fed = so_far;
            if self.said != speed {
                text.push_str(&format!(" F{:.0}", speed * 60.0));
                self.said = speed;
            }
            text.push('\n');
            out.extend_from_slice(text.as_bytes());
            self.longer += (until - from) * line.length() / speed;
            from = until;
        }
        self.longer -= line.length() / line.speed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smoother(slope: f64, piece: f64, outer_only: bool) -> Smoother {
        Smoother::new(
            RateSmoothing {
                slope,
                piece,
                outer_only,
            },
            vec![(1.0, f64::INFINITY)],
        )
    }

    /// Lines along X of 0.1 mm of 1 mm² filament a millimetre, so that the
    /// rate in mm³/s is a tenth of the speed in mm/s.
    fn lines(speeds: &[(f64, f64, Role)]) -> String {
        let mut text = "G1 X0 Y0 F6000\n".to_owned();
        let mut x = 0.0;
        for (length, speed, role) in speeds {
            x += length;
            text.push_str(&format!(
                "G1 X{x:.3} Y0.000 E{:.5} F{:.0}{}\n",
                length * 0.1,
                speed * 60.0,
                mark(*role, 0, false)
            ));
        }
        text
    }

    fn smoothed(smoother: &mut Smoother, text: &str) -> String {
        assert!(smoother.layer(text.as_bytes()).is_empty());
        String::from_utf8(smoother.rest()).unwrap()
    }

    #[test]
    fn a_piece_rounded_up_stays_at_the_filaments_fastest() {
        let wall = Role::ExternalPerimeter;
        let text = lines(&[(0.5, 99.9, wall), (20.0, 99.4, wall)]);
        let slowed = |fastest: f64| {
            let mut own = smoother(100.0, 1.0, false);
            own.filaments[0].1 = fastest;
            let out = smoothed(&mut own, &text);
            out.lines().nth(1).unwrap().to_owned()
        };
        // 99.65 mm/s on average over the first line, which rounds to the 100
        // that are in force.
        let first = "G1 X0.500 Y0.000 E0.05000";
        assert_eq!(slowed(f64::INFINITY), first);
        assert_eq!(slowed(99.9), format!("{first} F5994"));
    }

    #[test]
    fn a_fast_line_slows_towards_a_slow_one() {
        let wall = Role::ExternalPerimeter;
        // 100 mm/s (10 mm³/s) down to 20 (2) at 100 mm³/s²: 0.08 s at 60 on
        // average, the last 4.8 mm, in five pieces of at most a millimetre.
        let text = lines(&[(20.0, 100.0, wall), (1.0, 20.0, wall)]);
        let out = smoothed(&mut smoother(100.0, 1.0, false), &text);
        assert_eq!(
            out,
            "G1 X0 Y0 F6000\n\
             G1 X15.200 Y0.000 E1.52000\n\
             G1 X16.160 Y0.000 E0.09600 F5520\n\
             G1 X17.120 Y0.000 E0.09600 F4560\n\
             G1 X18.080 Y0.000 E0.09600 F3600\n\
             G1 X19.040 Y0.000 E0.09600 F2640\n\
             G1 X20.000 Y0.000 E0.09600 F1200\n\
             G1 X21.000 Y0.000 E0.10000 F1200\n"
        );
        // And up from one, the line after it at its own speed again.
        let text = "G1 X0 Y0 F6000\n".to_owned()
            + &format!(
                "G1 X1 Y0 E0.1 F1200{0}\nG1 X21 Y0 E2 F6000{0}\nG1 X22 Y0 E0.1{0}\n",
                mark(wall, 0, false)
            );
        let out = smoothed(&mut smoother(100.0, 3.0, false), &text);
        assert_eq!(
            out,
            "G1 X0 Y0 F6000\n\
             G1 X1 Y0 E0.1 F1200\n\
             G1 X3.400 Y0.000 E0.24000 F2400\n\
             G1 X21.000 Y0.000 E1.76000 F6000\n\
             G1 X22 Y0 E0.1\n"
        );
    }

    #[test]
    fn a_line_between_two_slow_ones_goes_up_and_down() {
        let wall = Role::Perimeter;
        let text = lines(&[(1.0, 20.0, wall), (20.0, 100.0, wall), (1.0, 20.0, wall)]);
        let mut smoother = smoother(100.0, 5.0, false);
        let end = text.find("G1 X22").unwrap();
        let Ahead {
            text: ahead,
            free,
            whose,
            from: last,
        } = smoother.ahead(text.as_bytes(), end);
        let out = smoothed(&mut smoother, &text);
        assert_eq!(
            out,
            "G1 X0 Y0 F6000\n\
             G1 X1.000 Y0.000 E0.10000 F1200\n\
             G1 X5.800 Y0.000 E0.48000 F3600\n\
             G1 X16.200 Y0.000 E1.04000 F6000\n\
             G1 X21.000 Y0.000 E0.48000 F3600\n\
             G1 X22.000 Y0.000 E0.10000 F1200\n"
        );
        // 9.6 mm at 60 mm/s rather than at 100.
        assert!((smoother.longer - 9.6 * (1.0 / 60.0 - 1.0 / 100.0)).abs() < 1e-9);
        // Seen ahead, the layer is the same text, each piece of it the
        // cooling's to slow.
        assert_eq!(String::from_utf8_lossy(&ahead), out);
        assert_eq!(&out[last..], "G1 X22.000 Y0.000 E0.10000 F1200\n");
        assert_eq!(free.len(), 5);
        assert!(free.iter().all(|at| out[*at..].starts_with("G1 X")));
        assert_eq!((free[0], free[4]), (15, last));
        // The long line in three.
        assert_eq!(whose, [0, 1, 1, 1, 2]);
    }

    #[test]
    fn what_is_not_to_be_slowed_is_left_as_it_was() {
        // A bridge, ironing beside it, fill where only outer walls are
        // smoothed, and lines nobody marked.
        let left = |text: &str, outer_only: bool| {
            let out = smoothed(&mut smoother(10.0, 1.0, outer_only), text);
            let bare: Vec<&str> = (text.lines())
                .map(|line| line.split(" ;_").next().unwrap())
                .collect();
            assert_eq!(out.lines().collect::<Vec<_>>(), bare);
        };
        let slow = (5.0, 10.0, Role::ExternalPerimeter);
        left(&lines(&[(9.0, 80.0, Role::BridgeInfill), slow]), false);
        left(
            &lines(&[(9.0, 80.0, Role::SolidInfill), (5.0, 10.0, Role::Ironing)]),
            false,
        );
        left(&lines(&[(9.0, 80.0, Role::SolidInfill), slow]), true);
        left(
            "G1 X0 Y0 F600\nG1 X9 Y0 E1 F4800\nG1 X10 Y0 E0.1 F600\n",
            false,
        );
        // A travel of over 3 mm ends the run; one of 2 does not.
        let over = |gap: f64| {
            let mark = mark(Role::Perimeter, 0, false);
            format!(
                "G1 X0 Y0 F6000\nG1 X20 Y0 E2{mark}\nG1 X{0} Y0\nG1 X{1} Y0 E0.1 F600{mark}\n",
                20.0 + gap,
                21.0 + gap
            )
        };
        left(&over(3.5), false);
        let out = smoothed(&mut smoother(100.0, 5.0, false), &over(2.0));
        assert!(out.lines().count() > 4, "{out}");
        // The travel after it goes at the speed it was to go at.
        assert!(out.contains("G1 X22 Y0 F6000\n"), "{out}");
    }

    #[test]
    fn a_speed_said_again_goes_before_a_comment() {
        // A fast line slowed towards a slow one, with a move of the
        // printer's own G-code between them that says no speed: it goes at
        // the fast line's own, 100 mm/s.
        let kind = Role::SparseInfill;
        let text = lines(&[(20.0, 100.0, kind), (1.0, 20.0, kind)])
            .replace("\nG1 X21", "\nG1 X20 Y0 ; park it\nG1 X21");
        let out = smoothed(&mut smoother(100.0, 1.0, false), &text);
        assert!(out.contains("E0.09600 F1200\n"), "{out}");
        assert!(out.contains("\nG1 X20 Y0 F6000 ; park it\n"), "{out}");
    }

    #[test]
    fn a_run_goes_on_over_the_layer_change() {
        let mut smoother = smoother(100.0, 5.0, false);
        let mark = mark(Role::Perimeter, 0, false);
        let first = format!("G1 X0 Y0 Z0.2 F6000\nG1 X20 Y0 E2{mark}\n");
        assert!(smoother.layer(first.as_bytes()).is_empty());
        let before = smoother.layer(format!("G1 Z0.4\nG1 X21 Y0 E0.1 F1200{mark}\n").as_bytes());
        let before = String::from_utf8(before).unwrap();
        assert!(before.contains("G1 X15.200 Y0.000 E1.52000\n"), "{before}");
        assert_eq!(smoother.rest(), b"G1 Z0.4 F6000\nG1 X21 Y0 E0.1 F1200\n");
    }
}
