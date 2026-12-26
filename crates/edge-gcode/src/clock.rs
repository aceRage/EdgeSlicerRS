//! How long a layer takes with acceleration, and how much it has to be
//! slowed for it, after the reference's CoolingBuffer.cpp
//! (`parse_layer_gcode`, `estimate_layer_time`, `slow_down_layer`).
//!
//! A layer's text is timed by the reference's own estimator, from the
//! motion limits its printer has been told so far, so that a small layer,
//! which spends most of its time getting up to speed, is not slowed for
//! time it already takes. Which speed to slow to is still worked out from
//! each line's length and speed ([`Timing::slowdown`]), aimed at a time
//! that is searched for until the layer as timed takes what it should.
//!
//! Without a printer profile nothing is known of its acceleration, and the
//! time at the lines' speeds is all there is.

use crate::cooling::{Cooled, Line, Slowdown, Timing};
use crate::even::{self, Probe, Reach, Settled, Status, Wanted};
use crate::fans::Tools;
use crate::pause;
use edge_extrusion::tower_marks::{PACE_END, PACE_START};
use edge_time::{Limits, Moves};

/// The lines round what a layer has only because its time is evened out: the
/// prime tower that is there for it, and the way over it. How long the layer
/// takes without that is what it is made longer from (CoolingBuffer.cpp,
/// `CLT_ONLY_START_TAG`); they are not left in the file.
pub(crate) const ONLY_START: &[u8] = b";_CONSISTENT_LAYER_TIME_ONLY_START\n";
pub(crate) const ONLY_END: &[u8] = b";_CONSISTENT_LAYER_TIME_ONLY_END\n";

/// The commands that set a limit the estimate follows.
const LIMITS: [&str; 7] = [
    "M201",
    "M203",
    "M204",
    "M205",
    "M221",
    "M566",
    "SET_VELOCITY_LIMIT",
];

/// What the printer has been told of how to move.
#[derive(Clone, Debug)]
pub(crate) struct Clock {
    limits: Option<Limits>,
    /// The last line of each kind that sets a limit, in the order they
    /// were given, with its kind: `M204 P T` say, its command and what it
    /// sets.
    told: Vec<(String, String)>,
}

/// Where the nozzle is as a layer starts.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Start {
    pub(crate) tool: usize,
    /// In mm, as the file has it.
    pub(crate) at: [f64; 3],
    /// The feed rate in force, in mm/min.
    pub(crate) feedrate: f64,
}

/// A layer's text as laid out, before anything is settled.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Laid<'a> {
    pub(crate) text: &'a [u8],
    /// Where each line starts that may be slowed, in order.
    pub(crate) free: &'a [usize],
    /// Which of `free` are slowed in proportion to the rest, in order
    /// ([`Line::scaled`]).
    pub(crate) scaled: &'a [usize],
    /// Where the timing starts. The whole layer is timed unless the
    /// filament changes before its first line: then what comes before
    /// that line is left out, so that the change cannot make a quick
    /// layer look long enough.
    pub(crate) from: usize,
    /// Its lines are run twice (the last layer of a spiral).
    pub(crate) twice: bool,
    pub(crate) tools: Tools<'a>,
}

/// What is asked of a layer's time.
#[derive(Clone, Debug)]
pub(crate) struct Asked {
    /// What each filament is to be slowed to, if it may be slowed at all
    /// (`slow_down_for_layer_cooling`).
    pub(crate) filaments: Vec<Option<Cooled>>,
    /// The longest time in seconds that decides anything. A layer well
    /// past it at its lines' speeds is not timed any closer:
    /// acceleration only makes it longer.
    pub(crate) longest: f64,
}

/// A layer's moves, ready to be timed at any slowdown.
impl Asked {
    /// The longest any filament asks for.
    pub(crate) fn longest_layer_time(&self) -> f64 {
        (self.filaments.iter().flatten()).fold(0.0, |longest, own| longest.max(own.layer_time))
    }
}

#[derive(Debug)]
struct Pace {
    moves: Moves,
    /// For each line of the text, whose it is if it may be slowed.
    free: Vec<Option<usize>>,
    /// And which of those that may be slowed it is.
    order: Vec<Option<usize>>,
    /// Whether it is one slowed in proportion to the rest.
    scaled: Vec<bool>,
    /// Which lines are of the prime tower's loops that are slowed for the
    /// layer's time (`consistent_layer_time_tower`).
    loops: Vec<bool>,
    /// The waits (`G4`) among the lines, in seconds. The reference
    /// reckons no other at the lines' speeds, a Bambu Lab printer's
    /// `M400 P` say, though its estimate counts them; where the search for
    /// a speed ends within its margin hangs on it.
    waits: f64,
}

/// What a line that sets a limit sets; none for any other line.
fn kind(line: &str) -> Option<String> {
    let code = line.split(';').next()?.trim();
    let mut words = code.split_ascii_whitespace();
    let command = words.next().filter(|word| LIMITS.contains(word))?;
    let mut names: Vec<&str> = words
        .filter_map(|word| {
            let end = word
                .find('=')
                .or_else(|| word.chars().next().map(char::len_utf8))?;
            word.get(..end)
        })
        .collect();
    names.sort_unstable();
    Some(format!("{command} {}", names.join(" ")))
}

impl Clock {
    pub(crate) fn new(limits: Option<Limits>) -> Self {
        Self {
            // What a printer takes over a filament change is not time the
            // layer has to cool in, as the reference sees it; nor is a
            // layer the end G-code, which `bambu` looks out for.
            limits: limits.map(|limits| Limits {
                tool_change_time: 0.0,
                load_time: 0.0,
                unload_time: 0.0,
                hotend_change_time: None,
                bambu: false,
                ..limits
            }),
            told: Vec::new(),
        }
    }

    /// Takes note of the limits set in `text`, now in the file.
    pub(crate) fn remember(&mut self, text: &[u8]) {
        if self.limits.is_none() {
            return;
        }
        for line in text.split(|byte| *byte == b'\n') {
            if !matches!(line.first(), Some(b'M' | b'S' | b' ' | b'\t')) {
                continue;
            }
            let line = String::from_utf8_lossy(line);
            if let Some(kind) = kind(&line) {
                self.told.retain(|(told, _)| *told != kind);
                self.told.push((kind, line.trim().to_owned()));
            }
        }
    }

    /// How long each line of a layer's text takes.
    pub(crate) fn lines(&self, start: Start, text: &[u8]) -> Vec<f64> {
        let mut before = self.before(start);
        let head = before.lines().count();
        before.push_str(&String::from_utf8_lossy(text));
        let limits = self.limits.unwrap_or_default();
        edge_time::estimate(&before, &limits, edge_time::Model::Reference)
            .by_line
            .split_off(head)
    }

    /// The G-code that has the estimator start where a layer does.
    fn before(&self, start: Start) -> String {
        let mut text = format!("T{}\nM83\n", start.tool);
        for (_, line) in &self.told {
            text.push_str(line);
            text.push('\n');
        }
        let [x, y, z] = start.at;
        text.push_str(&format!(
            "G92 X{x:.3} Y{y:.3} Z{z:.3} E0\nG1 F{}\n",
            start.feedrate
        ));
        text
    }

    /// The layer's moves, those of the pause laid out at its end counted
    /// in where `parks`, and what is there for the layers' one time alone
    /// ([`ONLY_START`]) where `whole`.
    fn pace(&self, start: Start, laid: &Laid<'_>, parks: bool, whole: bool) -> Pace {
        let mut text = self.before(start);
        let mut free = vec![None; text.lines().count()];
        let head = free.len();
        let mut order = vec![None; head];
        let mut scaled = vec![false; head];
        text.push_str(&String::from_utf8_lossy(laid.text));
        let mut left_out = vec![false; head];
        let mut waits = vec![false; head];
        let mut loops = vec![false; head];
        let (mut at, mut next, mut paused) = (0, 0, false);
        let (mut own_only, mut looped) = (false, false);
        let mut tool = laid.tools.cooled().slows;
        for line in laid.text.split_inclusive(|byte| *byte == b'\n') {
            paused |= line.starts_with(pause::START);
            own_only |= line == ONLY_START;
            looped |= line == PACE_START.as_bytes();
            looped &= line != PACE_END.as_bytes();
            loops.push(looped && crosses(line));
            left_out.push(paused && !parks || own_only && !whole || at < laid.from);
            own_only &= line != ONLY_END;
            paused &= !line.starts_with(pause::END);
            while laid.free.get(next).is_some_and(|start| *start < at) {
                next += 1;
            }
            tool = (laid.tools.cooling(line)).map_or(tool, |own| own.slows);
            let own = laid.free.get(next) == Some(&at);
            free.push(own.then_some(tool));
            order.push(own.then_some(next));
            scaled.push(own && laid.scaled.binary_search(&next).is_ok());
            waits.push(line.starts_with(b"G4 "));
            at += line.len();
        }
        let limits = self.limits.unwrap_or_default();
        let mut moves = Moves::read(&text, &limits);
        moves.leave_out(|line| left_out.get(line) == Some(&true));
        if laid.twice {
            moves.repeat(|line| free.get(line).is_some_and(Option::is_some));
        }
        let waits = moves.waits(|line| waits.get(line) == Some(&true));
        Pace {
            moves,
            free,
            order,
            scaled,
            loops,
            waits,
        }
    }

    /// Brings a layer to one time by its inner lines, and by a wait at its
    /// end where one is laid out for it: its time as laid, and what it is
    /// brought to (CoolingBuffer.cpp `consistent_layer_time`). `reaches`
    /// says of each line of `laid.free` how far its speed may be moved.
    pub(crate) fn even(
        &self,
        start: Start,
        laid: &Laid<'_>,
        reaches: &[Option<Reach>],
        wanted: &Wanted,
        waits: bool,
    ) -> (f64, Settled) {
        let pace = self.pace(start, laid, false, true);
        let raw = self.at_factor(&pace, reaches, 1.0, None);
        // Below the factor every line is at its slowest at nothing changes.
        let least = (pace.reaches(reaches))
            .map(|(speed, reach)| reach.slowest / speed)
            .fold(None, |least: Option<f64>, own| {
                Some(least.map_or(own, |least| least.min(own)))
            });
        let least = least.filter(|_| raw > 0.0);
        let parks = waits && crate::find(laid.text, pause::START).is_some();
        // The loops on the prime tower, at the fastest of them.
        let full = pace.loops_at().filter(|_| raw > 0.0);
        // A layer that can wait, or has loops to slow, is not slowed any
        // further than asked itself.
        let slowed = |floor: f64, loops: Option<f64>| match least {
            Some(least) => {
                let wanted = Wanted {
                    floor,
                    least: least.clamp(0.02, 1.0),
                    ..*wanted
                };
                let mut time_at = |factor: f64| self.at_factor(&pace, reaches, factor, loops);
                let raw = loops.map_or(raw, |_| time_at(1.0));
                even::settle(raw, &wanted, &mut time_at)
            }
            // No line to retime.
            None => Settled::left(raw, wanted),
        };
        let holds = parks || full.is_some();
        let mut settled = slowed(if holds { 0.0 } else { wanted.floor }, None);
        // What it lacks then goes to the loops, down to their slowest.
        if let Some(full) = full {
            let factor = settled.factor;
            let mut time_at =
                |share: f64| self.at_factor(&pace, reaches, factor, Some(share * full));
            let slowest = wanted.loops / full;
            let found =
                even::settle_pace(settled.time, slowest, wanted, wanted.floor, &mut time_at);
            if let Some((share, time)) = found.filter(|(share, _)| *share < 1.0 - 1e-9) {
                settled.pace = Some(share * full);
                settled.time = time;
                settled.status = Status::of(time, wanted.target, wanted.tolerance);
            }
        }
        if waits {
            settled.wait = Some(0.0);
            self.wait(start, laid, reaches, wanted, &mut settled);
        }
        // Short of the filament's minimum by less than a park is worth, it
        // is slowed for the rest. The reference does so on the time tower
        // alone, and elsewhere leaves a layer up to 0.5 s under the minimum
        // it says it never goes under.
        if holds && !settled.parks && settled.time < wanted.floor - 1e-6 && least.is_some() {
            settled = Settled {
                pace: settled.pace,
                wait: settled.wait,
                ..slowed(wanted.floor, settled.pace)
            };
        }
        (raw, settled)
    }

    /// What a layer can be brought to, for the automatic target; `off` is
    /// how long it takes with none of it.
    pub(crate) fn probe(
        &self,
        start: Start,
        laid: &Laid<'_>,
        reaches: &[Option<Reach>],
        wanted: &Wanted,
        off: f64,
    ) -> Probe {
        let pace = self.pace(start, laid, false, true);
        let time_at = |factor: f64| self.at_factor(&pace, reaches, factor, None);
        let raw = time_at(1.0);
        Probe {
            controlled: true,
            raw,
            fastest: raw.min(time_at(1.0 + wanted.speedup.max(0.0))),
            slowest: if crate::find(laid.text, pause::START).is_some() {
                f64::INFINITY
            } else {
                let factor = 1.0 / (1.0 + wanted.slowdown.max(0.0));
                raw.max(self.at_factor(&pace, reaches, factor, Some(wanted.loops)))
            },
            on: 0.0,
            off,
        }
    }

    /// Has a layer brought to `settled` wait for what it still lacks, where
    /// that is worth a park. The way there and back takes time of its own.
    fn wait(
        &self,
        start: Start,
        laid: &Laid<'_>,
        reaches: &[Option<Reach>],
        wanted: &Wanted,
        settled: &mut Settled,
    ) {
        const WORTH: f64 = pause::MIN_PAUSE_S as f64;
        let lacks = wanted.target - settled.time;
        let short = lacks > wanted.tolerance + 1e-6 || settled.time < wanted.floor - WORTH;
        if !short || lacks < WORTH - 1e-6 || crate::find(laid.text, pause::START).is_none() {
            return;
        }
        let parked = self.pace(start, laid, true, true);
        let moves = self.at_factor(&parked, reaches, settled.factor, settled.pace);
        let wait = (wanted.target - moves).max(0.0);
        // A park that takes the layer further past the target than it is
        // short of it is not made.
        let off = (moves + wait - wanted.target).abs();
        if off <= wanted.tolerance || off < lacks {
            settled.parks = true;
            settled.wait = Some(wait);
            settled.time = moves + wait;
            settled.status = Status::of(settled.time, wanted.target, wanted.tolerance);
            // Over the tower it may go to and fro for it, which is timed
            // with the layer once and put right by what that comes to.
            let shuttle = pause::Shuttle::read(laid.text);
            settled.shuttles = shuttle.and_then(|shuttle| {
                shuttle.wait(wait)?;
                let text = pause::with_wait(laid.text, &pause::waited(laid.text, true, wait))?;
                let with = Laid {
                    text: &text,
                    ..*laid
                };
                let pace = self.pace(start, &with, true, true);
                let over =
                    self.at_factor(&pace, reaches, settled.factor, settled.pace) - settled.time;
                let seconds = (wait - over).max(0.0);
                shuttle.wait(seconds).map(|_| seconds)
            });
        }
    }

    /// How long a layer takes with its inner lines at `factor`, and the
    /// loops on the prime tower held to `loops` mm/s.
    fn at_factor(
        &self,
        pace: &Pace,
        reaches: &[Option<Reach>],
        factor: f64,
        loops: Option<f64>,
    ) -> f64 {
        let speed = |line: usize, speed: f64| match (pace.reach(line, reaches), loops) {
            (Some(reach), _) if factor != 1.0 => (60.0 * reach.at(speed, factor)).round() / 60.0,
            (_, Some(most)) if pace.loops.get(line) == Some(&true) => {
                speed.min((60.0 * most).round() / 60.0)
            }
            _ => speed,
        };
        if self.limits.is_some() {
            pace.moves.seconds(speed)
        } else {
            (pace.moves.lengths())
                .map(|(line, length, own)| length / speed(line, own))
                .sum::<f64>()
                + pace.waits
        }
    }

    /// The slowdown each filament of a layer needs, and how long the layer
    /// takes with it (CoolingBuffer.cpp `slow_down_layer`).
    pub(crate) fn cool(
        &self,
        start: Start,
        laid: &Laid<'_>,
        asked: &Asked,
    ) -> (Vec<Slowdown>, f64) {
        self.cool_by(&self.pace(start, laid, false, true), asked)
    }

    /// How long the layer takes slowed like that with nothing in it that is
    /// there for the layers' one time alone.
    pub(crate) fn cooled_without(&self, start: Start, laid: &Laid<'_>, asked: &Asked) -> f64 {
        self.cool_by(&self.pace(start, laid, false, false), asked).1
    }

    fn cool_by(&self, pace: &Pace, asked: &Asked) -> (Vec<Slowdown>, f64) {
        let none = || vec![Slowdown::NONE; asked.filaments.len()];
        let timing = pace.timing();
        let at_speeds = timing.seconds();
        if at_speeds > 1.1 * asked.longest {
            return (none(), at_speeds);
        }
        // The slowdown for `scale` times the time asked for, reckoned at
        // the lines' speeds, and the time it then comes to so reckoned.
        let slow = |scale: f64| {
            let slowdowns = timing.slowdowns(&asked.filaments, scale);
            let seconds = timing.seconds_after(&slowdowns);
            (slowdowns, seconds)
        };
        let own = if self.limits.is_some() {
            pace.seconds(&none())
        } else {
            0.0
        };
        if own <= 0.0 || at_speeds <= 0.0 {
            return slow(1.0);
        }
        // A hair past what is asked, so that rounding cannot leave the
        // layer just short of it. The longest any of its filaments asks for.
        let target = (timing.cooled(&asked.filaments).last())
            .map_or(0.0, |(_, cooled)| cooled.layer_time * 1.001);
        if own >= target {
            return (none(), own);
        }

        // The reckoning at the lines' speeds comes out short of the time,
        // so what it is aimed at is scaled: up until a slowed layer
        // reaches the time, then by false position between the two. An end
        // that stays put twice running is given up for the middle, since
        // the time climbs steeply once the cap drops below the speeds the
        // moves really reach. Eight tries.
        let (mut low, mut low_time) = (at_speeds / target, own);
        let mut high: Option<(f64, f64)> = None;
        let mut scale = at_speeds / own;
        let mut reckoned = at_speeds;
        let mut slowed = (none(), own);
        let (mut was_long, mut stayed) = (None, 0);
        for _ in 0..8 {
            let before = reckoned;
            let slowdowns;
            (slowdowns, reckoned) = slow(scale);
            let seconds = pace.seconds(&slowdowns);
            slowed = (slowdowns, seconds);
            // A little longer than asked only cools the layer more.
            if (0.998 * target..=1.01 * target).contains(&seconds) {
                return slowed;
            }
            let long = seconds >= target;
            if long {
                high = Some((scale, seconds));
            } else {
                // Already as slow as is allowed.
                if high.is_none() && reckoned <= before * 1.0001 {
                    return slowed;
                }
                (low, low_time) = (scale, seconds);
            }
            stayed = if was_long == Some(long) {
                stayed + 1
            } else {
                0
            };
            was_long = Some(long);
            scale = if let Some((high, high_time)) = high {
                let gap = high - low;
                if stayed > 0 {
                    0.5 * (low + high)
                } else {
                    (low + (target - low_time) * gap / (high_time - low_time))
                        .clamp(low + 0.1 * gap, high - 0.1 * gap)
                }
            } else {
                // At one speed, a layer reckoned at t seconds spends about
                // k / t more getting up to speed. Where the moves never
                // reach their speed slowing hardly tells, and the time is
                // taken to go with the scale.
                let k = (seconds - reckoned) * reckoned;
                let under = target * target - 4.0 * k;
                let plain = scale * target / seconds;
                let at_one_speed = if under > 0.0 {
                    0.5 * (target + under.sqrt()) / target
                } else {
                    plain
                };
                at_one_speed.max(plain).min(1.2)
            };
        }
        // Rather longer than asked than shorter.
        match high {
            Some((scale, seconds)) if slowed.1 < target => (slow(scale).0, seconds),
            _ => slowed,
        }
    }
}

/// Whether a line goes anywhere across the bed.
fn crosses(line: &[u8]) -> bool {
    matches!(line, [b'G', b'1'..=b'3', b' ', ..])
        && (line.split(|byte| *byte == b' ')).any(|word| matches!(word.first(), Some(b'X' | b'Y')))
}

/// Has the loops on the prime tower in `text`, from `start` on, go at `most`
/// mm/s at most, each line that says its speed.
pub(crate) fn pace_loops(text: &mut Vec<u8>, start: usize, most: f64) {
    let most = (60.0 * most).round();
    let mut paced = Vec::with_capacity(text.len() - start);
    let mut looped = false;
    for line in text[start..].split_inclusive(|byte| *byte == b'\n') {
        looped |= line == PACE_START.as_bytes();
        looped &= line != PACE_END.as_bytes();
        let said = (looped && crosses(line))
            .then(|| std::str::from_utf8(line).ok())
            .flatten()
            .and_then(|line| {
                let code = line.split(';').next()?;
                let at = code.find(" F")? + 2;
                let end = code[at..]
                    .find(|c: char| c.is_ascii_whitespace())
                    .map_or(code.len(), |end| at + end);
                let own: f64 = code[at..end].parse().ok()?;
                (own > most).then(|| format!("{}{most:.0}{}", &line[..at], &line[end..]))
            });
        match said {
            Some(said) => paced.extend_from_slice(said.as_bytes()),
            None => paced.extend_from_slice(line),
        }
    }
    text.truncate(start);
    text.extend_from_slice(&paced);
}

/// Takes the lines round what is there for the layers' one time alone out
/// of `text`, from `start` on.
pub(crate) fn take_out_marks(text: &mut Vec<u8>, start: usize) {
    if crate::find(&text[start..], ONLY_START).is_none() {
        return;
    }
    let kept: Vec<u8> = text[start..]
        .split_inclusive(|byte| *byte == b'\n')
        .filter(|line| *line != ONLY_START && *line != ONLY_END)
        .flatten()
        .copied()
        .collect();
    text.truncate(start);
    text.extend_from_slice(&kept);
}

impl Pace {
    /// The fastest of the loops on the prime tower, in mm/s; none where
    /// there are none.
    fn loops_at(&self) -> Option<f64> {
        (self.moves.lengths())
            .filter(|(line, _, _)| self.loops.get(*line) == Some(&true))
            .map(|(_, _, speed)| speed)
            .reduce(f64::max)
    }

    /// How far the speed of a line of the text may be moved, `reaches` given
    /// for each that may be slowed.
    fn reach(&self, line: usize, reaches: &[Option<Reach>]) -> Option<Reach> {
        self.order
            .get(line)
            .copied()
            .flatten()
            .and_then(|own| *reaches.get(own)?)
    }

    /// The speed of each move that may be retimed, and how far.
    fn reaches<'a>(
        &'a self,
        reaches: &'a [Option<Reach>],
    ) -> impl Iterator<Item = (f64, Reach)> + 'a {
        (self.moves.lengths())
            .filter_map(|(line, _, speed)| Some((speed, self.reach(line, reaches)?)))
    }

    /// The layer reckoned at its lines' speeds.
    fn timing(&self) -> Timing {
        let mut timing = Timing {
            lines: Vec::new(),
            fixed: self.waits,
        };
        for (line, length, speed) in self.moves.lengths() {
            if let Some(filament) = self.free[line] {
                let line = Line {
                    length,
                    speed,
                    filament,
                    scaled: self.scaled[line],
                };
                match timing.lines.last_mut() {
                    Some(last) if (Line { length, ..*last }) == line => last.length += length,
                    _ => timing.lines.push(line),
                }
            } else {
                timing.fixed += length / speed;
            }
        }
        timing
    }

    /// Seconds it takes with acceleration, slowed, each speed the whole
    /// number of mm/min it is written as.
    fn seconds(&self, slowdowns: &[Slowdown]) -> f64 {
        self.moves.seconds(|line, speed| {
            let slowdown = self.free[line].and_then(|filament| slowdowns.get(filament));
            let slowed = slowdown.map(|slowdown| match self.scaled[line] {
                true => slowdown.apply_scaled(speed),
                false => slowdown.apply(speed),
            });
            match slowed {
                Some(slowed) if slowed < speed => (60.0 * slowed).round() / 60.0,
                _ => speed,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_time::Flavor;

    fn clock(acceleration: f64) -> Clock {
        let mut clock = Clock::new(Some(Limits {
            flavor: Flavor::Klipper,
            tool_change_time: 30.0,
            ..Limits::default()
        }));
        clock.remember(
            format!(
                "G28\nSET_VELOCITY_LIMIT ACCEL=9000 SQUARE_CORNER_VELOCITY=9\n\
                 SET_VELOCITY_LIMIT ACCEL=100 ; mine\n\
                 SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=0 ACCEL={acceleration}\n\
                 SET_VELOCITY_LIMIT ACCEL={acceleration}\n"
            )
            .as_bytes(),
        );
        clock
    }

    /// `count` lines there and back along X, 20 mm each at 100 mm/s, and
    /// where each starts.
    fn lines(count: usize) -> (String, Vec<usize>) {
        let mut text = "G1 X0 Y0 F6000\n".to_owned();
        let mut free = Vec::new();
        for index in 0..count {
            free.push(text.len());
            text.push_str(if index % 2 == 0 {
                "G1 X20 Y0 E1\n"
            } else {
                "G1 X0 Y0 E1\n"
            });
        }
        (text, free)
    }

    fn laid<'a>(text: &'a str, free: &'a [usize]) -> Laid<'a> {
        Laid {
            text: text.as_bytes(),
            free,
            scaled: &[],
            from: 0,
            twice: false,
            tools: Tools {
                first: 0,
                count: 2,
                prefix: "T",
                cooling: None,
            },
        }
    }

    fn asked(layer_time: f64) -> Asked {
        Asked {
            filaments: vec![Some(Cooled {
                layer_time,
                min_speed: 10.0,
            })],
            longest: layer_time,
        }
    }

    const HERE: Start = Start {
        tool: 0,
        at: [0.0; 3],
        feedrate: 6000.0,
    };

    #[test]
    fn a_kind_is_a_command_and_what_it_sets() {
        assert_eq!(kind("M204 P500 T900 ; x"), kind("M204 T1 P2"));
        assert_ne!(kind("M204 P500 T900"), kind("M204 S500"));
        assert_eq!(
            kind(" SET_VELOCITY_LIMIT ACCEL=5 VELOCITY=3").as_deref(),
            Some("SET_VELOCITY_LIMIT ACCEL VELOCITY")
        );
        assert_eq!(kind("M106 S255"), None);
        assert_eq!(kind("; M204 S1"), None);
        // The last of each kind, in the order they were last given.
        let told: Vec<_> = (clock(1000.0).told.into_iter())
            .map(|(_, line)| line)
            .collect();
        assert_eq!(
            told,
            [
                "SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=0 ACCEL=1000",
                "SET_VELOCITY_LIMIT ACCEL=1000"
            ]
        );
    }

    #[test]
    fn a_layer_long_enough_with_acceleration_is_not_slowed() {
        // Ten lines of 20 mm from rest to rest at 1000 mm/s²: 5 mm to reach
        // 100 mm/s, 5 to lose it and 10 between, 0.3 s each.
        let (text, free) = lines(10);
        let laid = laid(&text, &free);
        let (slowdown, seconds) = clock(1000.0).cool(HERE, &laid, &asked(2.8));
        assert_eq!(slowdown, [Slowdown::NONE]);
        assert!((seconds - 3.0).abs() < 0.01, "{seconds}");
        // At its lines' speeds it takes two seconds and would be slowed.
        let (slowdown, seconds) = Clock::new(None).cool(HERE, &laid, &asked(2.8));
        assert!((slowdown[0].cap - 200.0 / 2.8028).abs() < 1e-6);
        assert!((seconds - 2.8028).abs() < 1e-6);
    }

    #[test]
    fn a_slowed_layer_takes_as_long_as_asked() {
        for acceleration in [300.0, 1000.0, 10_000.0] {
            for wanted in [6.0, 8.0, 15.0] {
                let (text, free) = lines(10);
                let clock = clock(acceleration);
                let (slowdown, seconds) = clock.cool(HERE, &laid(&text, &free), &asked(wanted));
                assert!(
                    seconds >= 0.998 * wanted && seconds < 1.02 * wanted,
                    "{wanted} s at {acceleration}: {slowdown:?}, {seconds}"
                );
                // A line of 20 mm from rest to rest at `cap` takes
                // 20 / cap + cap / acceleration.
                let cap = slowdown[0].cap;
                let by_hand = 10.0 * (20.0 / cap + cap / acceleration);
                assert!((by_hand - seconds).abs() < 0.02, "{by_hand} {seconds}");
            }
        }
        // Past what the slowest speed allows it stays short.
        let (text, free) = lines(10);
        let (slowdown, seconds) = clock(1000.0).cool(HERE, &laid(&text, &free), &asked(60.0));
        assert_eq!(slowdown[0].cap, 10.0);
        assert!((seconds - 20.1).abs() < 0.01, "{seconds}");
    }

    #[test]
    fn each_filament_is_slowed_by_its_own_settings() {
        // Ten lines of 20 mm with each of two filaments, 0.3 s a line, and
        // two seconds to change.
        let (text, free) = lines(10);
        let change = "T1\nG4 S2\n";
        let second = text.len() + change.len();
        let mut both = free.clone();
        both.extend(free.iter().map(|at| at + second));
        let text = [text.as_str(), change, text.as_str()].concat();
        let laid = laid(&text, &both);
        let clock = clock(1000.0);
        let cooled = |layer_time, min_speed| {
            Some(Cooled {
                layer_time,
                min_speed,
            })
        };
        let slowed = |filaments: [Option<Cooled>; 2]| {
            let asked = Asked {
                filaments: filaments.to_vec(),
                longest: 60.0,
            };
            clock.cool(HERE, &laid, &asked)
        };
        // As written it takes eight seconds, which is all either asks for.
        let (slowdowns, seconds) = slowed([cooled(7.9, 10.0), cooled(7.0, 10.0)]);
        assert_eq!(slowdowns, [Slowdown::NONE; 2]);
        assert!((seconds - 8.0).abs() < 0.02, "{seconds}");
        // Only the second wants 14 s, so only it is slowed: 20 / v + v / a
        // is 0.9 s at 22.8 mm/s.
        for first in [None, cooled(5.0, 10.0)] {
            let (slowdowns, seconds) = slowed([first, cooled(14.0, 10.0)]);
            assert_eq!(slowdowns[0], Slowdown::NONE);
            assert!((slowdowns[1].cap - 22.8).abs() < 0.3, "{slowdowns:?}");
            assert!((13.97..14.15).contains(&seconds), "{seconds}");
        }
        // Nor is the first held to the second's slowest speed.
        let (slowdowns, _) = slowed([cooled(60.0, 20.0), cooled(60.0, 50.0)]);
        assert_eq!((slowdowns[0].cap, slowdowns[1].cap), (20.0, 50.0));
    }

    #[test]
    fn what_comes_before_a_changed_filaments_first_line_does_not_count() {
        let (lines, _) = lines(10);
        let head = "T1\nG1 X500 F600\nG4 S5\nG1 X0\n".to_owned();
        let text = head.clone() + &lines;
        let from = head.len();
        let clock = clock(1000.0);
        let whole = clock.cool(HERE, &laid(&text, &[]), &asked(2.0)).1;
        assert!((whole - (100.0 + 5.0 + 2.0)).abs() < 1e-9, "{whole}");
        let timed = Laid {
            from,
            ..laid(&text, &[])
        };
        let (_, seconds) = clock.cool(HERE, &timed, &asked(2.0));
        assert!((seconds - 3.0).abs() < 0.01, "{seconds}");
        // Nor does the pause laid out for a layer still short.
        let pause = ";_MIN_LAYER_TIME_PAUSE_START 9\nG1 X90 F600\nG1 X0\n\
                     ;_MIN_LAYER_TIME_PAUSE_END\n";
        let paused = lines.clone() + pause;
        let (_, seconds) = clock.cool(HERE, &laid(&paused, &[]), &asked(2.0));
        assert!((seconds - 3.0).abs() < 0.01, "{seconds}");
    }

    #[test]
    fn only_the_towers_loops_are_held_to_their_pace() {
        let mut text = b"G1 X1 F5400\n;CLT_PACE_START\nG1 X2 Y2 F1800\nG1 X3 E1 F5400 ; wall\n\
G1 E1 F1800\nG1 X4 E1\nG1 X5 E1 F300\n;CLT_PACE_END\nG1 X6 E1 F5400\n"
            .to_vec();
        pace_loops(&mut text, 12, 12.5);
        assert_eq!(
            String::from_utf8(text).unwrap(),
            "G1 X1 F5400\n;CLT_PACE_START\nG1 X2 Y2 F750\nG1 X3 E1 F750 ; wall\n\
G1 E1 F1800\nG1 X4 E1\nG1 X5 E1 F300\n;CLT_PACE_END\nG1 X6 E1 F5400\n"
        );
    }

    /// A layer with 100 mm of loops on the tower at 50 mm/s, 2 s, and as
    /// much beside them, reckoned at the lines' speeds.
    #[test]
    fn a_layers_loops_on_the_tower_are_slowed_before_it_waits() {
        let text = [
            b"G1 X100 Y0 E1 F3000\n".as_slice(),
            ONLY_START,
            b";CLT_PACE_START\nG1 X200 Y0 E1 F3000\n;CLT_PACE_END\n",
            ONLY_END,
        ]
        .concat();
        let laid = Laid {
            text: &text,
            free: &[],
            scaled: &[],
            from: 0,
            twice: false,
            tools: Tools {
                first: 0,
                count: 1,
                prefix: "T",
                cooling: None,
            },
        };
        let clock = Clock::new(None);
        let wanted = |target: f64, floor: f64| Wanted {
            target,
            tolerance: 0.4,
            speedup: 0.5,
            slowdown: 1.0,
            floor,
            least: 1.0,
            loops: 10.0,
        };
        let even =
            |target: f64| clock.even(Start::default(), &laid, &[], &wanted(target, 0.0), false);
        // 2 s and 100 mm at 20 mm/s.
        let (raw, settled) = even(7.0);
        assert!((raw - 4.0).abs() < 1e-6, "{raw}");
        assert!((settled.time - 7.0).abs() <= 0.1, "{settled:?}");
        assert!((settled.pace.unwrap() - 20.0).abs() < 0.5, "{settled:?}");
        // At 10 mm/s, the slowest, it takes 12 s of the 20.
        let (_, settled) = even(20.0);
        assert_eq!(settled.pace, Some(10.0));
        assert!((settled.time - 12.0).abs() < 1e-6);
        assert_eq!(settled.status, Status::Short);
        // Long enough: as it is.
        assert_eq!(even(4.0).1.pace, None);
        // Without what is there for its time alone.
        let asked = Asked {
            filaments: vec![None],
            longest: f64::INFINITY,
        };
        assert!((clock.cooled_without(Start::default(), &laid, &asked) - 2.0).abs() < 1e-6);
        assert!((clock.cool(Start::default(), &laid, &asked).1 - 4.0).abs() < 1e-6);
        let mut kept = text.clone();
        take_out_marks(&mut kept, 0);
        assert!(!String::from_utf8(kept).unwrap().contains("ONLY"));
    }
}
