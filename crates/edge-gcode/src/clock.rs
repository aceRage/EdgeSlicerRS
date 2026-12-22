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

use crate::cooling::{Slowdown, Timing};
use crate::pause;
use edge_time::{Limits, Moves};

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
    /// Where the timing starts. The whole layer is timed unless the
    /// filament changes before its first line: then what comes before
    /// that line is left out, so that the change cannot make a quick
    /// layer look long enough.
    pub(crate) from: usize,
    /// Its lines are run twice (the last layer of a spiral).
    pub(crate) twice: bool,
}

/// What is asked of a layer's time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    /// Seconds to slow it to (`slow_down_layer_time`), if it is to be
    /// slowed at all.
    pub(crate) layer_time: Option<f64>,
    /// In mm/s (`slow_down_min_speed`).
    pub(crate) min_speed: f64,
    /// The longest time in seconds that decides anything. A layer well
    /// past it at its lines' speeds is not timed any closer:
    /// acceleration only makes it longer.
    pub(crate) longest: f64,
}

/// A layer's moves, ready to be timed at any slowdown.
#[derive(Debug)]
struct Pace {
    moves: Moves,
    /// For each line of the text, whether it may be slowed.
    free: Vec<bool>,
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

    fn pace(&self, start: Start, laid: &Laid<'_>) -> Pace {
        let mut text = self.before(start);
        let mut free = vec![false; text.lines().count()];
        let head = free.len();
        text.push_str(&String::from_utf8_lossy(laid.text));
        let mut left_out = vec![false; head];
        let mut waits = vec![false; head];
        let (mut at, mut next, mut paused) = (0, 0, false);
        for line in laid.text.split_inclusive(|byte| *byte == b'\n') {
            paused |= line.starts_with(pause::START);
            left_out.push(paused || at < laid.from);
            paused &= !line.starts_with(pause::END);
            while laid.free.get(next).is_some_and(|start| *start < at) {
                next += 1;
            }
            free.push(laid.free.get(next) == Some(&at));
            waits.push(line.starts_with(b"G4 "));
            at += line.len();
        }
        let limits = self.limits.unwrap_or_default();
        let mut moves = Moves::read(&text, &limits);
        moves.leave_out(|line| left_out.get(line) == Some(&true));
        if laid.twice {
            moves.repeat(|line| free.get(line) == Some(&true));
        }
        let waits = moves.waits(|line| waits.get(line) == Some(&true));
        Pace { moves, free, waits }
    }

    /// The slowdown a layer needs, and how long it takes with it.
    pub(crate) fn cool(&self, start: Start, laid: &Laid<'_>, asked: &Asked) -> (Slowdown, f64) {
        let pace = self.pace(start, laid);
        let timing = pace.timing();
        let at_speeds = timing.seconds();
        if at_speeds > 1.1 * asked.longest {
            return (Slowdown::None, at_speeds);
        }
        // The slowdown for `scale` times the time asked for, reckoned at
        // the lines' speeds, and the time it then comes to so reckoned.
        let slow = |scale: f64| {
            let slowdown = (asked.layer_time).map_or(Slowdown::None, |layer_time| {
                timing.slowdown(layer_time * scale, asked.min_speed)
            });
            (slowdown, timing.seconds_after(slowdown))
        };
        let own = if self.limits.is_some() {
            pace.seconds(Slowdown::None)
        } else {
            0.0
        };
        if own <= 0.0 || at_speeds <= 0.0 {
            return slow(1.0);
        }
        // A hair past what is asked, so that rounding cannot leave the
        // layer just short of it.
        let target = asked.layer_time.unwrap_or(0.0) * 1.001;
        if own >= target {
            return (Slowdown::None, own);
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
        let mut slowed = (Slowdown::None, own);
        let (mut was_long, mut stayed) = (None, 0);
        for _ in 0..8 {
            let before = reckoned;
            let slowdown;
            (slowdown, reckoned) = slow(scale);
            let seconds = pace.seconds(slowdown);
            slowed = (slowdown, seconds);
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

impl Pace {
    /// The layer reckoned at its lines' speeds.
    fn timing(&self) -> Timing {
        let mut timing = Timing {
            lines: Vec::new(),
            fixed: self.waits,
        };
        for (line, length, speed) in self.moves.lengths() {
            if self.free[line] {
                match timing.lines.last_mut() {
                    Some(last) if last.1 == speed => last.0 += length,
                    _ => timing.lines.push((length, speed)),
                }
            } else {
                timing.fixed += length / speed;
            }
        }
        timing
    }

    /// Seconds it takes with acceleration, slowed, each speed the whole
    /// number of mm/min it is written as.
    fn seconds(&self, slowdown: Slowdown) -> f64 {
        self.moves.seconds(|line, speed| {
            if self.free[line] && slowdown.apply(speed) < speed {
                (60.0 * slowdown.apply(speed)).round() / 60.0
            } else {
                speed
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
            from: 0,
            twice: false,
        }
    }

    fn asked(layer_time: f64) -> Asked {
        Asked {
            layer_time: Some(layer_time),
            min_speed: 10.0,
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
        assert_eq!(slowdown, Slowdown::None);
        assert!((seconds - 3.0).abs() < 0.01, "{seconds}");
        // At its lines' speeds it takes two seconds and would be slowed.
        let (slowdown, seconds) = Clock::new(None).cool(HERE, &laid, &asked(2.8));
        assert!(matches!(slowdown, Slowdown::Cap(cap) if (cap - 200.0 / 2.8028).abs() < 1e-6));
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
                let Slowdown::Cap(cap) = slowdown else {
                    panic!("{slowdown:?}")
                };
                let by_hand = 10.0 * (20.0 / cap + cap / acceleration);
                assert!((by_hand - seconds).abs() < 0.02, "{by_hand} {seconds}");
            }
        }
        // Past what the slowest speed allows it stays short.
        let (text, free) = lines(10);
        let (slowdown, seconds) = clock(1000.0).cool(HERE, &laid(&text, &free), &asked(60.0));
        assert_eq!(slowdown, Slowdown::Cap(10.0));
        assert!((seconds - 20.1).abs() < 0.01, "{seconds}");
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
}
