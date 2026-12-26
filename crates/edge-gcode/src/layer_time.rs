//! Layer time speed smoothing: no layer much longer or shorter than the one
//! beside it (`layer_time_speed_smoothing` and its companions), as a jump in
//! layer time shows as a band on glossy filament. After the reference's
//! LayerTimeSpeedSmoothing.cpp, which works out how long each layer should
//! take, and LayerTimeSpeedSmoothingFilter.cpp, which rewrites the speeds.
//!
//! It runs on the finished text of the layers, once they are slowed to cool,
//! and holds a whole print (or a whole copy, object by object) until its last
//! layer: a short layer bounds the ones beside it, and they the next, as far
//! as it goes. Only speeds change; the fans stay as the cooling set them,
//! and the printer's own G-code (a tool change, a layer change) is left at
//! the speeds it was written with.

use crate::LaidLayer;
use crate::absolute::{TEMPLATE_END, TEMPLATE_START};
use crate::flow_table::FlowTable;
use edge_extrusion::Role;

/// Which layers give way, and what of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerTimeMode {
    /// Long layers are sped up, their outer walls left alone.
    SpeedUpExcludeOuter,
    /// Long layers are sped up.
    SpeedUpAll,
    /// Short layers are slowed down; their outer walls too, or not
    /// (`layer_time_speed_slowdown_scope`).
    SlowDown { outer: bool },
}

/// What the process profile asks for, each limit as a share: 25 % is 0.25.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerTimes {
    pub mode: LayerTimeMode,
    /// `layer_time_speed_max_variation`: how much shorter than a layer the
    /// one beside it may be.
    pub variation: f64,
    /// `layer_time_speed_max_speedup`: by how much a line may be sped up.
    pub speedup: f64,
    /// `layer_time_speed_max_slowdown`: by how much a layer may be made
    /// longer.
    pub slowdown: f64,
    /// `layer_time_speed_max_time_increase`: by how much the print may be.
    pub increase: f64,
}

impl LayerTimes {
    fn speeds_up(&self) -> bool {
        !matches!(self.mode, LayerTimeMode::SlowDown { .. })
    }

    /// The most a line's speed is multiplied by, or the least.
    fn most(&self) -> f64 {
        if self.speeds_up() {
            1.0 + self.speedup.max(0.0)
        } else {
            1.0 / (1.0 + self.slowdown.max(0.0))
        }
    }
}

/// Before the lines of an object with a volumetric limit of its own, and
/// after them without a number; left out of the file (ObjectFilamentOverrides.hpp `MAX_VOLUMETRIC_SPEED_TAG`).
pub(crate) const OBJECT_FLOW: &str = ";_OBJECT_FLOW:";

/// The mark for a limit in mm³/s, or for the filament's.
pub(crate) fn flow_mark(flow: Option<f64>) -> String {
    let flow = flow.map(|flow| flow.to_string()).unwrap_or_default();
    format!("{OBJECT_FLOW}{flow}\n")
}

fn marked_flow(mark: &[u8]) -> Option<f64> {
    std::str::from_utf8(mark).ok()?.trim().parse().ok()
}

/// What a filament has to say about how fast its lines may go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Limits {
    /// The filament's cross-section in mm².
    pub area: f64,
    /// `filament_max_volumetric_speed` in mm³/s; zero for no limit.
    pub volumetric: f64,
    /// The same by layer height (`filament_adaptive_flow_table`).
    pub table: FlowTable,
    /// `filament_max_print_speed` in mm/s; endless where nothing is set.
    pub fastest: f64,
    /// `slow_down_min_speed` in mm/s; zero for none.
    pub slowest: f64,
}

/// A change in a layer's time below this, in seconds, is none.
const SAME: f64 = 1e-4;
/// How closely a layer's time is met, in seconds.
const MET: f64 = 1e-7;
/// A factor this near 1 changes nothing.
const NO_FACTOR: f64 = 1e-4;

/// Brings neighbouring times within `variation` of each other by moving each
/// only one way, no further than `bound`: down where `down`, else up
/// (`shorten_long_layers`, `lengthen_short_layers`).
fn within(times: &[f64], bound: &[f64], variation: f64, first: usize, down: bool) -> Vec<f64> {
    let mut out = times.to_vec();
    let ratio = 1.0 - variation.clamp(0.0, 1.0);
    if first + 1 >= times.len() || ratio <= 0.0 {
        return out;
    }
    let give = |out: &mut Vec<f64>, at: usize, beside: usize| {
        let (wanted, gives) = if down {
            let wanted = (out[beside] / ratio).max(bound[at]);
            (wanted, out[at] > wanted + SAME)
        } else {
            let wanted = (out[beside] * ratio).min(bound[at]);
            (wanted, wanted > out[at] + SAME)
        };
        if gives {
            out[at] = wanted;
        }
        gives
    };
    for _ in 0..64 {
        let mut moved = false;
        for at in first + 1..out.len() {
            moved |= give(&mut out, at, at - 1);
        }
        for at in (first + 1..out.len()).rev() {
            moved |= give(&mut out, at - 1, at);
        }
        if !moved {
            break;
        }
    }
    out
}

/// How long each layer should take. The layers before `first` stay as they
/// are, and so do the `frozen` ones where layers are slowed.
pub(crate) fn solve(times: &[f64], asked: &LayerTimes, first: usize, frozen: &[bool]) -> Vec<f64> {
    if times.len() < 2 {
        return times.to_vec();
    }
    let bound = |change: &dyn Fn(f64) -> f64| -> Vec<f64> {
        (times.iter().enumerate())
            .map(|(at, time)| match at < first {
                true => *time,
                false => change(*time),
            })
            .collect()
    };
    if asked.speeds_up() {
        let floor = bound(&|time| time / asked.most());
        return within(times, &floor, asked.variation, first, true);
    }
    let mut cap = bound(&|time| time / asked.most());
    for (at, cap) in cap.iter_mut().enumerate() {
        if frozen[at] {
            *cap = times[at];
        }
    }
    let total = |times: &[f64]| times.iter().skip(first).sum::<f64>();
    let base = total(times);
    let budget = asked.increase.max(0.0) * base + SAME;
    let solved = within(times, &cap, asked.variation, first, false);
    if total(&solved) - base <= budget {
        return solved;
    }
    // Too much longer altogether: the least variation that fits instead.
    let (mut low, mut high) = (asked.variation.clamp(0.0, 1.0), 1.0);
    let mut best = times.to_vec();
    for _ in 0..32 {
        if high - low <= 1e-4 {
            break;
        }
        let middle = 0.5 * (low + high);
        let candidate = within(times, &cap, middle, first, false);
        if total(&candidate) - base <= budget {
            high = middle;
            best = candidate;
        } else {
            low = middle;
        }
    }
    best
}

/// A line of the text, as far as its time goes.
#[derive(Clone, Copy, Debug)]
struct Line {
    /// Where the text ends, its line end left out; it starts after the one
    /// before.
    end: usize,
    /// A move, how far in mm, and its speed in mm/min.
    moves: bool,
    length: f64,
    speed: f64,
    /// Its share in the volume, in mm³/mm.
    section: f64,
    /// The height it is said to be laid at, in mm.
    height: f64,
    /// Whether its speed is there to change.
    ours: bool,
    says_speed: bool,
    filament: usize,
    /// The object's own volumetric limit in place of the filament's.
    flow: Option<f64>,
    seconds: f64,
}

/// What carries over from one line to the next.
#[derive(Clone, Debug)]
struct Reader {
    at: [f64; 3],
    speed: f64,
    tool: usize,
    height: f64,
    /// Which lines of this kind may change, and whether the text is a wipe
    /// or the printer's own.
    kind: bool,
    wipe: bool,
    template: bool,
    flow: Option<f64>,
}

/// A layer held back.
struct Held {
    /// Its place in the print, and in its copy.
    index: usize,
    own: usize,
    text: Vec<u8>,
    /// Whether the cooling has slowed it.
    slowed: bool,
    /// Whether its time is counted with the next layer's (`LaidLayer`).
    joins: bool,
}

/// A layer retimed: its place in the print, its text, and how much longer it
/// takes.
pub(crate) struct Retimed {
    pub index: usize,
    pub text: Vec<u8>,
    pub longer: f64,
}

pub(crate) struct LayerTimer {
    asked: LayerTimes,
    filaments: Vec<Limits>,
    /// The time the cooling gives a layer, which none is sped up past.
    cooling: f64,
    /// How many layers at the start are left alone, the first one at least.
    skipped: usize,
    /// In mm/min.
    travel_speed: f64,
    /// The tool in use where the layers held begin.
    tool: usize,
    /// An object's own volumetric limit in force there.
    flow: Option<f64>,
    held: Vec<Held>,
}

impl LayerTimer {
    pub(crate) fn new(
        asked: LayerTimes,
        filaments: Vec<Limits>,
        cooling: f64,
        slow_down_layers: usize,
        travel_speed: f64,
    ) -> Self {
        Self {
            asked,
            filaments,
            cooling,
            skipped: slow_down_layers.max(1),
            travel_speed: travel_speed * 60.0,
            tool: 0,
            flow: None,
            held: Vec::new(),
        }
    }

    /// Takes in which tool the next layers start with, picked in text that
    /// does not come this way: the start of the file, or what goes between
    /// two copies.
    ///
    /// Not as the reference, which takes it for the first
    /// (LayerTimeSpeedSmoothingFilter.cpp `ParseState`, `extruder = 0`), so
    /// that until the first change on a layer every line goes by the first
    /// filament's limits, and may be sped up past its own.
    /// `before` is what is written there.
    pub(crate) fn starts_with(&mut self, tool: usize, before: &[u8]) {
        self.tool = tool;
        let mut marked = (before.rsplit(|byte| *byte == b'\n'))
            .filter_map(|line| line.strip_prefix(OBJECT_FLOW.as_bytes()));
        if let Some(flow) = marked.next() {
            self.flow = marked_flow(flow);
        }
    }

    pub(crate) fn hold(&mut self, layer: LaidLayer, text: Vec<u8>) {
        self.held.push(Held {
            index: layer.index,
            own: layer.own,
            text,
            slowed: layer.slowed,
            joins: layer.joins,
        });
    }

    fn filament(&self, tool: usize) -> &Limits {
        let first = self.filaments.first();
        (self.filaments.get(tool).or(first)).expect("a print has a filament")
    }

    fn reader(&self) -> Reader {
        Reader {
            at: [0.0; 3],
            speed: self.travel_speed,
            tool: self.tool,
            height: 0.0,
            kind: true,
            wipe: false,
            template: false,
            flow: self.flow,
        }
    }

    /// Everything held back, retimed (`flush`).
    pub(crate) fn rest(&mut self) -> Vec<Retimed> {
        let held = std::mem::take(&mut self.held);
        let mut reader = self.reader();
        let layers: Vec<Vec<Line>> = (held.iter())
            .map(|layer| self.read(&mut reader, &layer.text))
            .collect();
        self.flow = reader.flow;
        // Those that count as one: each with nothing of an object on it, and
        // the next that has.
        let mut groups: Vec<std::ops::Range<usize>> = Vec::new();
        let mut start = 0;
        for (at, layer) in held.iter().enumerate() {
            if !layer.joins || at + 1 == held.len() {
                groups.push(start..at + 1);
                start = at + 1;
            }
        }
        let times: Vec<f64> = (groups.iter())
            .map(|group| {
                (layers[group.clone()]
                    .iter()
                    .flatten()
                    .map(|line| line.seconds))
                .sum()
            })
            .collect();
        let frozen: Vec<bool> = (groups.iter())
            .map(|group| held[group.clone()].iter().any(|layer| layer.slowed))
            .collect();
        let first = (groups.iter())
            .position(|group| held[group.end - 1].own >= self.skipped)
            .unwrap_or(groups.len());
        let solved = solve(&times, &self.asked, first, &frozen);
        let mut said = self.travel_speed;
        let mut out = Vec::with_capacity(held.len());
        for (at, group) in groups.into_iter().enumerate() {
            let target = self.cooled(solved[at], times[at], frozen[at]);
            let factor = if (target - times[at]).abs() > MET {
                self.factor(&layers[group.clone()].concat(), target)
            } else {
                1.0
            };
            let taken: Vec<f64> = (layers[group.clone()].iter())
                .map(|lines| self.seconds(lines, factor))
                .collect();
            let mut text = format!(
                "; LAYER_TIME_SPEED_SMOOTH mode={} factor={factor:.3} t_raw={:.2} t_out={:.2} t_target={target:.2}\n",
                match self.asked.mode {
                    LayerTimeMode::SpeedUpExcludeOuter => "speed_up_exclude_outer",
                    LayerTimeMode::SpeedUpAll => "speed_up_all",
                    LayerTimeMode::SlowDown { .. } => "slow_down",
                },
                times[at],
                taken.iter().sum::<f64>(),
            )
            .into_bytes();
            for (at, taken) in group.zip(taken) {
                let (layer, lines) = (&held[at], &layers[at]);
                self.write(&mut text, &layer.text, lines, factor, &mut said);
                out.push(Retimed {
                    index: layer.index,
                    text: std::mem::take(&mut text),
                    longer: taken - lines.iter().map(|line| line.seconds).sum::<f64>(),
                });
            }
        }
        out
    }

    /// The time asked of a layer, not to undo what the cooling did
    /// (`apply_cooling_floor_to_target`).
    fn cooled(&self, target: f64, time: f64, slowed: bool) -> f64 {
        if !self.asked.speeds_up() {
            return if slowed { time } else { target };
        }
        if target >= self.cooling - MET {
            target
        } else {
            time.min(self.cooling)
        }
    }

    /// The speed in mm/min a line gets (`scaled_feedrate`).
    fn scaled(&self, line: &Line, factor: f64) -> f64 {
        let limits = self.filament(line.filament);
        let mut speed = line.speed * factor;
        let volumetric = line.flow.unwrap_or(limits.volumetric);
        if volumetric > 0.0 && line.section > 0.0 {
            speed = speed.min(60.0 * volumetric / line.section);
        }
        // Neither of these slows a line laid faster than it.
        let table = (limits.table.at(line.height).filter(|_| line.section > 0.0))
            .map_or(f64::INFINITY, |flow| flow / line.section);
        speed = speed.min((60.0 * limits.fastest.min(table)).max(line.speed));
        if factor < 1.0 {
            speed = speed.max(limits.slowest * 60.0);
        }
        speed.max(1.0)
    }

    fn seconds(&self, lines: &[Line], factor: f64) -> f64 {
        let plain = (factor - 1.0).abs() <= NO_FACTOR;
        (lines.iter())
            .map(|line| match line.ours && !plain {
                true => line.length / (self.scaled(line, factor) / 60.0),
                false => line.seconds,
            })
            .sum()
    }

    /// The factor nearest 1 that brings the layer to `target` seconds, or
    /// the furthest allowed where none does: the lines that keep their speed
    /// keep their time as well (`solve_line_factor_for_target`).
    fn factor(&self, lines: &[Line], target: f64) -> f64 {
        let up = self.asked.speeds_up();
        let most = self.asked.most();
        let meets = |factor: f64| {
            let seconds = self.seconds(lines, factor);
            if up {
                seconds <= target + MET
            } else {
                seconds >= target - MET
            }
        };
        if (most - 1.0).abs() <= NO_FACTOR || !meets(most) {
            return most;
        }
        let (mut short, mut enough) = (1.0, most);
        for _ in 0..40 {
            if (enough - short).abs() <= 1e-7 {
                break;
            }
            let middle = 0.5 * (short + enough);
            if meets(middle) {
                enough = middle;
            } else {
                short = middle;
            }
        }
        enough
    }

    /// Whether lines of the kind called `name` may change their speed: never
    /// the prime tower's, and no overhang, bridge, ironing, top surface or
    /// support is sped up (`line_eligible`).
    fn changes(&self, name: &str) -> bool {
        let is = |roles: &[Role]| roles.iter().any(|role| crate::role_name(*role) == name);
        let outer = is(&[Role::ExternalPerimeter]);
        if is(&[Role::PrimeTower]) {
            return false;
        }
        let kept = is(&[
            Role::OverhangPerimeter,
            Role::BridgeInfill,
            Role::InternalBridge,
            Role::Ironing,
            Role::TopSolidInfill,
            Role::Support,
            Role::SupportInterface,
        ]);
        match self.asked.mode {
            LayerTimeMode::SpeedUpExcludeOuter => !kept && !outer,
            LayerTimeMode::SpeedUpAll => !kept,
            LayerTimeMode::SlowDown { outer: too } => too || !outer,
        }
    }

    fn read(&self, reader: &mut Reader, text: &[u8]) -> Vec<Line> {
        let mut end = 0;
        text.split_inclusive(|byte| *byte == b'\n')
            .map(|raw| {
                let bare = raw.strip_suffix(b"\n").unwrap_or(raw);
                let line = self.read_line(reader, raw, bare, end + bare.len());
                end += raw.len();
                line
            })
            .collect()
    }

    fn read_line(&self, reader: &mut Reader, raw: &[u8], text: &[u8], end: usize) -> Line {
        let mut line = Line {
            end,
            moves: false,
            length: 0.0,
            speed: reader.speed,
            section: 0.0,
            height: reader.height,
            ours: false,
            says_speed: false,
            filament: reader.tool,
            flow: reader.flow,
            seconds: 0.0,
        };
        let number = |word: &[u8]| std::str::from_utf8(word).ok()?.parse::<f64>().ok();
        if raw == TEMPLATE_START || raw == TEMPLATE_END {
            reader.template = raw == TEMPLATE_START;
            return line;
        }
        if let Some(flow) = raw.strip_prefix(OBJECT_FLOW.as_bytes()) {
            reader.flow = marked_flow(flow);
            return line;
        }
        if text.first() == Some(&b';') {
            let said = String::from_utf8_lossy(&text[1..]);
            let said = said.trim();
            if let Some(name) = (said.strip_prefix("TYPE:")).or(said.strip_prefix("FEATURE:")) {
                reader.kind = self.changes(name.trim());
            } else if let Some(height) =
                (said.strip_prefix("HEIGHT:")).or(said.strip_prefix("LAYER_HEIGHT:"))
            {
                reader.height = height.trim().parse().unwrap_or(reader.height);
            } else if said.starts_with("WIPE_START") {
                reader.wipe = true;
            } else if said.starts_with("WIPE_END") {
                reader.wipe = false;
            }
            return line;
        }
        let code = text.split(|byte| *byte == b';').next().unwrap_or(text);
        let mut words = code
            .split(|byte| byte.is_ascii_whitespace())
            .filter(|word| !word.is_empty());
        let word = words.next().unwrap_or(b"");
        let turn = match word {
            b"G0" | b"G1" => None,
            b"G2" => Some(-1.0),
            b"G3" => Some(1.0),
            b"G4" => {
                for word in words {
                    match (word[0], number(&word[1..])) {
                        (b'S', Some(seconds)) => line.seconds = seconds,
                        (b'P', Some(thousandths)) => line.seconds = thousandths / 1000.0,
                        _ => {}
                    }
                }
                return line;
            }
            _ => {
                if word.first() == Some(&b'T')
                    && let Some(tool) = number(&word[1..])
                {
                    reader.tool = tool as usize;
                }
                return line;
            }
        };
        let from = reader.at;
        let (mut fed, mut centre) = (0.0, [0.0; 2]);
        for word in words {
            let Some(value) = number(&word[1..]) else {
                continue;
            };
            match word[0] {
                b'X' => reader.at[0] = value,
                b'Y' => reader.at[1] = value,
                b'Z' => reader.at[2] = value,
                b'I' => centre[0] = value,
                b'J' => centre[1] = value,
                b'E' => fed = value,
                b'F' if value > 0.0 => {
                    reader.speed = value;
                    line.says_speed = true;
                }
                _ => {}
            }
        }
        line.moves = true;
        line.speed = reader.speed;
        let [x, y, z] = [0, 1, 2].map(|axis| reader.at[axis] - from[axis]);
        let across = match turn {
            None => x.hypot(y),
            Some(way) => {
                // Round the centre from one end to the other, all the way
                // where they are the same.
                let start = (-centre[1]).atan2(-centre[0]);
                let stop = (y - centre[1]).atan2(x - centre[0]);
                let turned = (way * (stop - start)).rem_euclid(std::f64::consts::TAU);
                let turned = if turned < 1e-9 {
                    std::f64::consts::TAU
                } else {
                    turned
                };
                centre[0].hypot(centre[1]) * turned
            }
        };
        line.length = across.hypot(z);
        let way = if line.length > 0.0 {
            line.length
        } else {
            fed.abs()
        };
        line.seconds = way / (line.speed / 60.0);
        if fed > 0.0 && line.length > 0.0 {
            let limits = self.filament(line.filament);
            line.section = fed * limits.area / line.length;
            // One as slow as the cooling goes is there for a reason.
            let slowest = limits.slowest > 0.0 && line.speed / 60.0 <= limits.slowest + 1e-3;
            line.ours = reader.kind && !reader.wipe && !reader.template && !slowest;
        }
        line
    }

    /// Writes a layer with its lines' speeds multiplied, and the speed of
    /// every other move said again where it would take on theirs
    /// (`apply_factor_to_lines`).
    fn write(&self, out: &mut Vec<u8>, text: &[u8], lines: &[Line], factor: f64, said: &mut f64) {
        let plain = (factor - 1.0).abs() <= NO_FACTOR;
        let mut start = 0;
        for line in lines {
            let raw = &text[start..line.end];
            start = line.end + 1;
            if line.moves {
                let speed = match line.ours && !plain {
                    true => self.scaled(line, factor).round().max(1.0),
                    false => line.speed,
                };
                if speed != line.speed || (speed != *said && !line.says_speed) {
                    say_speed(out, raw, speed);
                } else {
                    out.extend_from_slice(raw);
                }
                *said = speed;
            } else {
                out.extend_from_slice(raw);
            }
            out.push(b'\n');
        }
    }
}

/// Writes a move with `speed` in mm/min as its F word (`rewrite_f`), ahead of
/// a comment.
pub(crate) fn say_speed(out: &mut Vec<u8>, raw: &[u8], speed: f64) {
    let code = raw.iter().position(|byte| *byte == b';');
    let (code, comment) = raw.split_at(code.unwrap_or(raw.len()));
    let mut first = true;
    for word in code.split(|byte| *byte == b' ') {
        if word.is_empty() || word[0] == b'F' {
            continue;
        }
        if !std::mem::take(&mut first) {
            out.push(b' ');
        }
        out.extend_from_slice(word);
    }
    out.extend_from_slice(format!(" F{speed:.0}").as_bytes());
    if !comment.is_empty() {
        out.push(b' ');
        out.extend_from_slice(comment);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(mode: LayerTimeMode) -> LayerTimes {
        LayerTimes {
            mode,
            variation: 0.25,
            speedup: 1.0,
            slowdown: 2.0,
            increase: 0.2,
        }
    }

    fn near(times: &[f64], wanted: &[f64]) {
        let near = times.len() == wanted.len()
            && (times.iter().zip(wanted)).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(near, "{times:?} for {wanted:?}");
    }

    #[test]
    fn long_layers_come_down_to_their_neighbours() {
        let up = asked(LayerTimeMode::SpeedUpAll);
        // At most 1 / 0.75 of the layer beside it, and never under half.
        near(
            &solve(&[90.0, 30.0, 60.0, 60.0, 60.0], &up, 1, &[false; 5]),
            &[90.0, 30.0, 40.0, 53.333, 60.0],
        );
        near(
            &solve(&[90.0, 9.0, 60.0], &up, 1, &[false; 3]),
            &[90.0, 9.0, 30.0],
        );
    }

    #[test]
    fn short_layers_go_up_to_their_neighbours_as_far_as_the_print_may_grow() {
        let down = LayerTimes {
            increase: 5.0,
            ..asked(LayerTimeMode::SlowDown { outer: false })
        };
        near(
            &solve(&[10.0, 60.0, 30.0, 10.0, 60.0], &down, 1, &[false; 5]),
            &[10.0, 60.0, 45.0, 30.0, 60.0],
        );
        // A layer the cooling has slowed keeps its time.
        near(
            &solve(
                &[10.0, 60.0, 30.0, 60.0],
                &down,
                1,
                &[false, false, true, false],
            ),
            &[10.0, 60.0, 30.0, 60.0],
        );
        // 150 s may grow by 3: the layer of 30 to 33, a variation of 45 %.
        let tight = LayerTimes {
            increase: 0.02,
            ..down
        };
        let solved = solve(&[10.0, 60.0, 30.0, 60.0], &tight, 1, &[false; 4]);
        assert!(solved[2] > 32.98 && solved[2] <= 33.001, "{solved:?}");
    }

    fn timer(mode: LayerTimeMode, cooling: f64) -> LayerTimer {
        let filament = Limits {
            area: 1.0,
            volumetric: 20.0,
            table: FlowTable::default(),
            fastest: f64::INFINITY,
            slowest: 10.0,
        };
        LayerTimer::new(asked(mode), vec![filament], cooling, 0, 100.0)
    }

    fn laid(index: usize, slowed: bool) -> LaidLayer {
        LaidLayer {
            index,
            own: index,
            slowed,
            joins: false,
        }
    }

    #[test]
    fn a_layer_with_nothing_of_an_object_counts_with_the_next() {
        let mut timer = timer(LayerTimeMode::SlowDown { outer: true }, 2.0);
        // 3 s, and 1.5 s twice, which only together are as long.
        for (index, length) in [100.0, 100.0, 50.0, 50.0, 100.0].into_iter().enumerate() {
            let joins = index == 2;
            let laid = LaidLayer {
                joins,
                ..laid(index, false)
            };
            timer.hold(laid, layer(length));
        }
        let out = timer.rest();
        assert_eq!(out.len(), 5);
        assert!(out.iter().all(|layer| layer.longer.abs() < 1e-9));
        assert_eq!(out[3].text, layer(50.0));
    }

    /// A layer of an outer wall and an inner one, `length` mm each at 50
    /// and 100 mm/s.
    fn layer(length: f64) -> Vec<u8> {
        format!(
            "G1 X0 Y0 F6000\n;TYPE:Outer wall\nG1 X{length} E1 F3000\n;TYPE:Inner wall\n\
             G1 X0 E1 F6000\n;_TEMPLATE_START\nG1 X1 E1\nG1 X0\n;_TEMPLATE_END\nG1 X0 Y0.5 F6000\n"
        )
        .into_bytes()
    }

    #[test]
    fn only_the_lines_that_may_are_sped_up() {
        let mut timer = timer(LayerTimeMode::SpeedUpExcludeOuter, 2.0);
        // 3.025 s, 3.03 s and 30.03 s: the last is asked to take half as
        // long, which its outer wall does not leave it. Its inner wall goes
        // twice as fast, the most allowed.
        for (index, length) in [100.0, 100.0, 1000.0].into_iter().enumerate() {
            timer.hold(laid(index, false), layer(length));
        }
        let out = timer.rest();
        assert_eq!(out.len(), 3);
        assert!(out[1].text.ends_with(&layer(100.0)));
        let text = String::from_utf8(out[2].text.clone()).unwrap();
        assert_eq!(
            text,
            "; LAYER_TIME_SPEED_SMOOTH mode=speed_up_exclude_outer factor=2.000 t_raw=30.03 \
             t_out=25.03 t_target=15.02\n\
             G1 X0 Y0 F6000\n;TYPE:Outer wall\nG1 X1000 E1 F3000\n;TYPE:Inner wall\n\
             G1 X0 E1 F12000\n;_TEMPLATE_START\nG1 X1 E1 F6000\nG1 X0\n;_TEMPLATE_END\n\
             G1 X0 Y0.5 F6000\n"
        );
        assert!((out[2].longer + 5.0).abs() < 1e-9);
    }

    /// The inner wall above goes from 100 mm/s to 200 of its own.
    #[test]
    fn a_line_goes_no_faster_than_its_filament_is_printed() {
        // 0.001 mm² at 0.14 mm³/s between the rows; 0.05 of it would slow a
        // line that is not sped up at all, and does not.
        for (fastest, table, laid_at) in [
            (150.0, "", 9000),
            (f64::INFINITY, "0.1=0.1 0.3=0.18", 8400),
            (50.0, "", 6000),
            (f64::INFINITY, "0.2=0.05", 6000),
        ] {
            let mut timer = timer(LayerTimeMode::SpeedUpExcludeOuter, 2.0);
            timer.filaments[0].fastest = fastest;
            timer.filaments[0].table = FlowTable::read(table);
            for (index, length) in [100.0, 100.0, 1000.0].into_iter().enumerate() {
                let mut text = b";HEIGHT:0.2\n".to_vec();
                text.extend(layer(length));
                timer.hold(laid(index, false), text);
            }
            let text = String::from_utf8(timer.rest()[2].text.clone()).unwrap();
            let said = text.contains(&format!("G1 X0 E1 F{laid_at}\n"));
            assert!(
                said || (laid_at == 6000 && text.contains("G1 X0 E1 F6000")),
                "{text}"
            );
        }
    }

    /// The same with a limit of the object's, 0 for none, in the place of a
    /// filament's of 0.14 mm³/s; it holds until the filament's is said again,
    /// and where layers are let out in between.
    #[test]
    fn an_objects_own_limit_stands_for_its_filaments() {
        for (mark, laid_at) in [
            ("", 8400),
            (";_OBJECT_FLOW:0.12\n", 7200),
            (";_OBJECT_FLOW:0\n", 12000),
            (";_OBJECT_FLOW:0.12\n;_OBJECT_FLOW:\n", 8400),
        ] {
            for outside in [false, true] {
                let mut timer = timer(LayerTimeMode::SpeedUpExcludeOuter, 2.0);
                timer.filaments[0].volumetric = 0.14;
                if outside {
                    timer.starts_with(0, mark.as_bytes());
                }
                for (index, length) in [100.0, 100.0, 1000.0].into_iter().enumerate() {
                    let mut text = Vec::new();
                    if index == 0 && !outside {
                        text.extend(mark.as_bytes());
                    }
                    text.extend(layer(length));
                    timer.hold(laid(index, false), text);
                }
                let text = String::from_utf8(timer.rest()[2].text.clone()).unwrap();
                let wanted = format!("F{laid_at}\n");
                assert!(text.contains(&wanted), "{mark} {laid_at}: {text}");
            }
        }
    }

    #[test]
    fn a_layer_is_not_sped_up_past_the_time_it_has_to_cool() {
        // 1, 1 and 2 layer lengths: the last to 1 / 0.75 of the one before.
        let sped = |cooling: f64| {
            let mut timer = timer(LayerTimeMode::SpeedUpAll, cooling);
            for (index, length) in [100.0, 100.0, 200.0].into_iter().enumerate() {
                timer.hold(laid(index, false), layer(length));
            }
            timer.rest()[2].longer
        };
        assert!((sped(2.0) - (3.03 / 0.75 - 6.03)).abs() < 1e-6);
        assert!((sped(5.0) + 1.03).abs() < 1e-6);
        assert_eq!(sped(7.0), 0.0);
    }

    #[test]
    fn a_slowed_line_goes_no_slower_than_the_cooling_would() {
        let mut timer = timer(LayerTimeMode::SlowDown { outer: true }, 2.0);
        timer.filaments[0].slowest = 40.0;
        for (index, length) in [100.0, 900.0, 100.0, 900.0].into_iter().enumerate() {
            timer.hold(laid(index, index == 1), layer(length));
        }
        let text = String::from_utf8(timer.rest()[2].text.clone()).unwrap();
        assert!(text.contains("G1 X100 E1 F2400\n"), "{text}");
        assert!(text.contains("G1 X0 E1 F2400\n"), "{text}");
    }

    #[test]
    fn an_arc_takes_its_length() {
        let timer = timer(LayerTimeMode::SpeedUpAll, 2.0);
        let mut reader = timer.reader();
        let text =
            b"G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0 E1\nG2 X10 Y0 I0 J-10 E1\nG2 X10 Y0 I-10 J0 Z3";
        let lines = timer.read(&mut reader, text);
        let quarter = std::f64::consts::PI * 5.0;
        assert!((lines[1].length - quarter).abs() < 1e-9);
        assert!((lines[2].length - quarter).abs() < 1e-9);
        assert!((lines[3].length - (4.0 * quarter).hypot(3.0)).abs() < 1e-9);
    }
}
