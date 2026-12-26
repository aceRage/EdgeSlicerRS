//! The layer's fans, set once its time is known: every filament's own
//! speeds from the change to it on, what is laid over air, support
//! interfaces and ironing at theirs, and the part fan raised ahead of an
//! overhang.
//!
//! Ported from the reference's CoolingBuffer.cpp (`apply_layer_cooldown`),
//! which reads the layer's text again for the marks the writer left in it
//! as this does. The part fan's early start (`pre_start_fan_time`) is taken
//! to the line; the reference takes it to the path, and so raises the fan
//! earlier than asked ahead of a long one.

use crate::{
    FAN_AS_LAYER, FAN_IRONING, FAN_OVER_AIR, FAN_OVER_FILL, PrintSettings, RESUME_FAN_MARK, cooling,
};

/// The fan speeds of a filament on a layer, as `M106 S` takes them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Speeds {
    pub(crate) layer: u8,
    /// For bridges and overhangs, where that is more than the layer's.
    pub(crate) over_air: Option<u8>,
    /// For bridges over sparse fill: their own (`internal_bridge_fan_speed`),
    /// more than the layer's or less, or else what bridges get.
    pub(crate) over_fill: Option<u8>,
    /// Each auxiliary fan's `P` and speed.
    pub(crate) auxiliary: Vec<(u8, u8)>,
    /// How many seconds ahead of an overhang its speed is set.
    pub(crate) early: f64,
    /// The least the part fan runs at (`cooling::floored`).
    pub(crate) floor: u8,
    /// [`PrintSettings::tool_part_fans`].
    pub(crate) tool_fans: Vec<(String, bool)>,
}

impl Speeds {
    /// Those of a filament's settings on this layer of this many seconds.
    pub(crate) fn of(s: &PrintSettings, layer: usize, seconds: f64) -> Self {
        let fan = cooling::Fan {
            min_speed: s.fan_min_speed,
            max_speed: s.fan_max_speed,
            cooling_layer_time: s.fan_cooling_layer_time,
            slow_down_layer_time: s.slow_down_layer_time,
            off_layers: s.close_fan_the_first_x_layers,
            full_speed_layer: s.full_fan_speed_layer,
            keep_running: s.reduce_fan_stop_start_freq,
            first_speed: s.initial_layer_fan_speed,
        };
        let speed = cooling::pwm(fan.percent(layer, seconds));
        // CoolingBuffer.cpp `overhang_fan_control`.
        let over_air = (s.overhang_fan)
            .and_then(|wanted| fan.overhang_percent(layer, wanted.speed))
            .map(cooling::pwm)
            .filter(|over_air| *over_air > speed);
        Self {
            layer: speed,
            over_air,
            // `internal_bridge_fan_control`: as it is, off the ramp.
            over_fill: match s.internal_bridge_fan_speed {
                Some(own) => fan.by_role(layer).then(|| cooling::pwm(own)),
                None => over_air,
            },
            auxiliary: (s.auxiliary_fans.iter())
                .map(|fan| (fan.index, cooling::auxiliary_pwm(fan.percent(layer))))
                .collect(),
            early: s.pre_start_fan_time,
            floor: s.part_fan_floor,
            tool_fans: s.tool_part_fans.clone(),
        }
    }
}

/// The speeds last written, none for a fan whose speed is not known.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Running {
    part: Option<u8>,
    auxiliary: Vec<(u8, u8)>,
}

/// How often the head comes to objects with auxiliary fan speeds of their
/// own, and how long it stays (CoolingBuffer.cpp `m_obj_aux_visits`,
/// `m_obj_aux_visit_time`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FanVisits {
    count: usize,
    seconds: f64,
    /// Whose cooling the last line was laid with.
    last: Option<usize>,
}

impl FanVisits {
    /// How long a visit is, in seconds; none without any.
    pub fn average(&self) -> Option<f64> {
        (self.count > 0).then(|| self.seconds / self.count as f64)
    }

    /// Counts those of a layer, of which each line takes `times`. `own` has
    /// the speeds an object sets, by whose cooling it is. One goes on until
    /// something is laid with others: ours sets them back where a copy's
    /// block ends, the reference with the next thing laid.
    pub(crate) fn count<'a>(
        &mut self,
        text: &[u8],
        times: &[f64],
        tools: Tools<'_>,
        own: &dyn Fn(usize) -> Option<Vec<&'a str>>,
    ) {
        let mut at = tools.cooled().fans;
        let mut now = own(at);
        let lines = text.split_inclusive(|byte| *byte == b'\n');
        for (line, seconds) in lines.zip(times) {
            if let Some(cooling) = tools.cooling(line) {
                at = cooling.fans;
                now = own(at);
            }
            if lays(line) && self.last != Some(at) {
                let before = self.last.replace(at).and_then(own);
                self.count += usize::from(now.is_some() && now != before);
            }
            if now.is_some() {
                self.seconds += seconds;
            }
        }
    }
}

/// The layer's filaments: the one it starts with, how many there are, and
/// what the command that takes one up starts with.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tools<'a> {
    pub(crate) first: usize,
    pub(crate) count: usize,
    pub(crate) prefix: &'a str,
    /// What the layer starts with where it is not that filament as it is:
    /// an object's own cooling still in force.
    pub(crate) cooling: Option<Cooling>,
}

/// Whose settings an object with cooling of its own is cooled by: its place
/// after the filaments', where fans and slowing down are listed. One that
/// sets nothing of either has its filament's there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cooling {
    pub(crate) fans: usize,
    pub(crate) slows: usize,
}

/// Before the lines of an object with cooling of its own, and after them;
/// taken out as the fans are settled (GCode.cpp `;_OBJ_FAN`,
/// ObjectFilamentOverrides.cpp `fan_tag`).
const OBJECT_COOLING: &str = ";_OBJECT_COOLING:";

impl Cooling {
    /// A filament's own.
    pub(crate) fn of(tool: usize) -> Self {
        Self {
            fans: tool,
            slows: tool,
        }
    }

    pub(crate) fn mark(self) -> String {
        format!("{OBJECT_COOLING}{},{}\n", self.fans, self.slows)
    }
}

impl Tools<'_> {
    /// The filament a line takes up, if it does.
    pub(crate) fn taken_up(&self, line: &[u8]) -> Option<usize> {
        let rest = line
            .trim_ascii_start()
            .strip_prefix(self.prefix.as_bytes())?;
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        let tool = std::str::from_utf8(&rest[..digits]).ok()?.parse().ok()?;
        (tool < self.count).then_some(tool)
    }

    /// Whose cooling the layer starts with.
    pub(crate) fn cooled(&self) -> Cooling {
        self.cooling.unwrap_or(Cooling::of(self.first))
    }

    /// Whose cooling goes on from a line, if it changes that.
    pub(crate) fn cooling(&self, line: &[u8]) -> Option<Cooling> {
        if let Some(tool) = self.taken_up(line) {
            return Some(Cooling::of(tool));
        }
        let mark = line.strip_prefix(OBJECT_COOLING.as_bytes())?;
        let (fans, slows) = std::str::from_utf8(mark).ok()?.trim_end().split_once(',')?;
        Some(Cooling {
            fans: fans.parse().ok()?,
            slows: slows.parse().ok()?,
        })
    }
}

/// Whether the part fan is told something at this line of its own accord.
fn tells_the_fan(line: &[u8]) -> bool {
    line == FAN_OVER_AIR
        || line == FAN_OVER_FILL
        || line == FAN_AS_LAYER
        || line.starts_with(FAN_IRONING)
        || line.starts_with(RESUME_FAN_MARK)
}

/// Whether a line of G-code lays plastic on its way.
fn lays(line: &[u8]) -> bool {
    let words = || line.split(|byte| byte.is_ascii_whitespace());
    let moves = matches!(words().next(), Some(b"G0" | b"G1" | b"G2" | b"G3"));
    moves
        && words().any(|word| matches!(word.first(), Some(b'X' | b'Y')))
        && words().any(|word| {
            (word.strip_prefix(b"E")).is_some_and(|by| !by.is_empty() && !by.starts_with(b"-"))
        })
}

fn part(out: &mut Vec<u8>, speed: u8, floor: u8) {
    let speed = cooling::floored(speed, floor);
    out.extend_from_slice(format!("M106 S{speed}\n").as_bytes());
}

fn auxiliary(out: &mut Vec<u8>, (index, speed): (u8, u8)) {
    out.extend_from_slice(format!("M106 P{index} S{speed}\n").as_bytes());
}

/// Hands the part fan's speed to the fan of the tool just taken up and
/// stops the other tools' (CoolingBuffer.cpp `tool_part_fan_gcode`). Klipper
/// takes a share of one here.
fn by_tool(out: &mut Vec<u8>, fans: &[(String, bool)], speed: u8, floor: u8) {
    let percent = (f64::from(cooling::floored(speed, floor)) / 2.55).round();
    for (name, own) in fans {
        let share = if *own { percent / 100.0 } else { 0.0 };
        out.extend_from_slice(format!("SET_FAN_SPEED FAN={name} SPEED={share}\n").as_bytes());
    }
}

/// The lines ahead of which the fan is raised for an overhang that starts
/// later: `early` seconds before it at the most, in the same filament and
/// not before the last thing the fan was told.
fn raised_early(
    lines: &[&[u8]],
    times: &[f64],
    tools: Tools<'_>,
    speeds: &dyn Fn(usize) -> Speeds,
) -> Vec<usize> {
    let mut found = Vec::new();
    let mut tool = tools.cooled().fans;
    let mut early = speeds(tool).early;
    // Not while a bridge over fill has the fan (`role_fan_active`).
    let mut over_fill = false;
    // Since when nothing told the fan, and the time to each line since.
    let mut since = 0;
    let mut elapsed = vec![0.0];
    for (index, line) in lines.iter().enumerate() {
        if *line == FAN_OVER_AIR && early > 0.0 && !over_fill {
            let now = elapsed[index - since];
            let ahead = elapsed.partition_point(|at| now - at > early);
            if since + ahead < index {
                found.push(since + ahead);
            }
        }
        let taken_up = (tools.cooling(line).map(|own| own.fans)).filter(|taken| *taken != tool);
        if let Some(taken) = taken_up {
            tool = taken;
            early = speeds(tool).early;
        }
        if taken_up.is_some() || tells_the_fan(line) {
            since = index + 1;
            over_fill = *line == FAN_OVER_FILL;
            elapsed.clear();
            elapsed.push(0.0);
        } else {
            let at = elapsed.last().copied().unwrap_or(0.0);
            elapsed.push(at + times.get(index).copied().unwrap_or(0.0));
        }
    }
    found
}

/// Writes the fan commands of a layer's text: ahead of it and of a change
/// of filament what is new, after a change everything again, as its G-code
/// may have touched the fans, and in between where the writer left a mark.
/// What is over air at the end of the layer leaves the fan where it is: the
/// next layer says its own speed.
/// `times` are the seconds each line takes, needed for the early start.
pub(crate) fn settle(
    text: &[u8],
    times: &[f64],
    tools: Tools<'_>,
    running: &mut Running,
    speeds: &dyn Fn(usize) -> Speeds,
) -> Vec<u8> {
    let lines: Vec<&[u8]> = text.split_inclusive(|byte| *byte == b'\n').collect();
    let mut raised = if times.is_empty() {
        Vec::new()
    } else {
        raised_early(&lines, times, tools, speeds)
    }
    .into_iter()
    .peekable();
    // The reference goes back to the layer's speed at the next line laid
    // (GCode.cpp `_extrude`), and after the last there is none.
    let last_laid = lines.iter().rposition(|line| lays(line));
    let mut out = Vec::with_capacity(text.len() + 256);
    let mut tool = tools.cooled().fans;
    let mut now = speeds(tool);
    let mut change = |out: &mut Vec<u8>, now: &Speeds, told: Option<u8>| {
        if told != Some(now.layer) {
            part(out, now.layer, now.floor);
        }
        for fan in &now.auxiliary {
            if !running.auxiliary.contains(fan) {
                auxiliary(out, *fan);
            }
        }
        running.auxiliary.clone_from(&now.auxiliary);
    };
    let before = running.part;
    change(&mut out, &now, before);
    // What the fan was last told of these.
    let mut told = now.layer;
    // Raised for an overhang that has not begun yet.
    let mut waiting = false;
    // What is laid with a speed of its own, said ahead of the way there.
    let mut open = Open::Nothing;
    for (index, line) in lines.iter().enumerate() {
        if raised.next_if_eq(&index).is_some()
            && let Some(speed) = now.over_air
        {
            part(&mut out, speed, now.floor);
            told = speed;
            waiting = true;
        }
        if *line == FAN_OVER_AIR || *line == FAN_OVER_FILL || *line == FAN_AS_LAYER {
            let own = match *line {
                FAN_OVER_AIR => now.over_air,
                FAN_OVER_FILL => now.over_fill,
                _ => None,
            };
            open = match *line {
                FAN_OVER_AIR => Open::OverAir,
                FAN_OVER_FILL => Open::OverFill,
                _ => Open::Nothing,
            };
            let speed = own.unwrap_or(now.layer);
            // Said only where it is another (Orca #15158).
            let left_on = *line == FAN_AS_LAYER && last_laid.is_none_or(|last| last < index);
            if speed != told && !left_on {
                part(&mut out, speed, now.floor);
                told = speed;
            }
            waiting = false;
        } else if let Some(marked) = line.strip_prefix(FAN_IRONING) {
            // Nothing where ironing's speed is the layer's.
            let marked = String::from_utf8_lossy(marked);
            let mut words = marked.split_whitespace();
            let on = words.next() == Some("ON");
            let own: Option<u8> = words.next().and_then(|word| word.parse().ok());
            open = own.filter(|_| on).map_or(Open::Nothing, Open::At);
            if let Some(own) = own.filter(|own| *own != now.layer) {
                part(&mut out, if on { own } else { now.layer }, now.floor);
            }
        } else if line.starts_with(RESUME_FAN_MARK) {
            for fan in &now.auxiliary {
                auxiliary(&mut out, *fan);
            }
            part(&mut out, now.layer, now.floor);
            told = now.layer;
        } else if line.starts_with(OBJECT_COOLING.as_bytes()) {
            let own = tools.cooling(line).map(|own| own.fans);
            if let Some(own) = own.filter(|own| *own != tool) {
                tool = own;
                now = speeds(tool);
                // What is open goes on, by the object's speeds, unless its end
                // is on the way there.
                let next =
                    (lines[index + 1..].iter()).find(|line| lays(line) || tells_the_fan(line));
                let speed = match open {
                    _ if !next.is_some_and(|line| lays(line)) => None,
                    Open::Nothing => None,
                    Open::OverAir => now.over_air,
                    Open::OverFill => now.over_fill,
                    Open::At(speed) => Some(speed),
                };
                let layer = speed.map_or(told, |_| now.layer);
                change(&mut out, &now, Some(layer));
                if let Some(speed) = speed {
                    part(&mut out, speed, now.floor);
                }
                told = match (open, speed) {
                    (Open::OverAir | Open::OverFill, Some(speed)) => speed,
                    _ => now.layer,
                };
                waiting = false;
            }
        } else {
            let taken_up = tools.taken_up(line).filter(|taken| *taken != tool);
            if let Some(taken) = taken_up {
                tool = taken;
                now = speeds(tool);
                change(&mut out, &now, Some(told));
                told = now.layer;
            }
            out.extend_from_slice(line);
            if taken_up.is_some() {
                by_tool(&mut out, &now.tool_fans, now.layer, now.floor);
            }
            // A skipped object drops what was written inside it, and the
            // overhang to come would not say it again.
            if waiting
                && line.starts_with(b"M624")
                && let Some(speed) = now.over_air
            {
                part(&mut out, speed, now.floor);
            }
        }
    }
    running.part = Some(told);
    out
}

/// A kind of line with a fan speed of its own, while it is laid.
#[derive(Clone, Copy)]
enum Open {
    Nothing,
    OverAir,
    OverFill,
    /// Ironing and what lies on supports, at this speed.
    At(u8),
}

/// The text without the marks for a change's fans and an object's.
pub(crate) fn unmarked(text: &[u8]) -> Vec<u8> {
    (text.split_inclusive(|byte| *byte == b'\n'))
        .filter(|line| {
            !line.starts_with(RESUME_FAN_MARK) && !line.starts_with(OBJECT_COOLING.as_bytes())
        })
        .flatten()
        .copied()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speeds(tool: usize) -> Speeds {
        [
            Speeds {
                layer: 100,
                over_air: Some(255),
                over_fill: Some(255),
                auxiliary: vec![(2, 50), (10, 60)],
                early: 2.0,
                floor: 0,
                tool_fans: Vec::new(),
            },
            Speeds {
                layer: 30,
                over_air: None,
                over_fill: Some(20),
                auxiliary: vec![(2, 50), (10, 0)],
                early: 0.0,
                floor: 0,
                tool_fans: Vec::new(),
            },
        ][tool]
            .clone()
    }

    fn settled(text: &str, times: &[f64], running: &mut Running) -> Vec<String> {
        let tools = Tools {
            first: 0,
            count: 2,
            prefix: "T",
            cooling: None,
        };
        let out = settle(text.as_bytes(), times, tools, running, &speeds);
        let out = String::from_utf8(out).unwrap();
        out.lines().map(str::to_owned).collect()
    }

    #[test]
    fn each_filament_brings_its_own_speeds() {
        let mut running = Running::default();
        let text = "G1 X1\nT1\n;_RESUME_FAN_SPEED\nG1 X2\n;_FAN_OVER_AIR_ON\nG1 X3\nT255\n";
        assert_eq!(
            settled(text, &[], &mut running),
            [
                "M106 S100",
                "M106 P2 S50",
                "M106 P10 S60",
                "G1 X1",
                // Only what is new, ahead of the command.
                "M106 S30",
                "M106 P10 S0",
                "T1",
                // All of it after the change.
                "M106 P2 S50",
                "M106 P10 S0",
                "M106 S30",
                "G1 X2",
                // This one has no speed of its own for what is over air.
                "G1 X3",
                "T255",
            ]
        );
        // The next layer starts from the last filament's.
        assert_eq!(
            settled("G1 X4\n", &[], &mut running),
            ["M106 S100", "M106 P10 S60", "G1 X4"]
        );
        assert_eq!(settled("G1 X5\n", &[], &mut running), ["G1 X5"]);
    }

    #[test]
    fn each_tool_has_its_own_part_fan() {
        // Fans of three tools: the last two share one.
        let speeds = |tool: usize| Speeds {
            layer: [255, 89, 0][tool],
            over_air: None,
            over_fill: None,
            auxiliary: Vec::new(),
            early: 0.0,
            floor: 0,
            tool_fans: vec![("fan1".into(), tool > 0), ("fan0".into(), tool == 0)],
        };
        let tools = Tools {
            first: 0,
            count: 3,
            prefix: "T",
            cooling: None,
        };
        let text = b"G1 X1\nT1\nG1 X2\nT1\nT2\nT0\n";
        let out = settle(text, &[], tools, &mut Running::default(), &speeds);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "M106 S255\nG1 X1\n\
             M106 S89\nT1\n\
             SET_FAN_SPEED FAN=fan1 SPEED=0.35\nSET_FAN_SPEED FAN=fan0 SPEED=0\nG1 X2\nT1\n\
             M106 S0\nT2\n\
             SET_FAN_SPEED FAN=fan1 SPEED=0\nSET_FAN_SPEED FAN=fan0 SPEED=0\n\
             M106 S255\nT0\n\
             SET_FAN_SPEED FAN=fan1 SPEED=0\nSET_FAN_SPEED FAN=fan0 SPEED=1\n"
        );
    }

    #[test]
    fn the_fan_is_raised_ahead_of_an_overhang() {
        let mut running = Running {
            part: Some(100),
            auxiliary: vec![(2, 50), (10, 60)],
        };
        let text = "G1 X1 E1\nG1 X2 E1\nG1 X3 E1\nM624 A\nG1 X4 E1\n;_FAN_OVER_AIR_ON\nG1 X5 E1\n\
            ;_FAN_OVER_AIR_OFF\nG1 X6 E1\n;_FAN_OVER_AIR_ON\nG1 X7 E1\n\
            ;_FAN_OVER_AIR_OFF\nG1 X8 E1\n;_FAN_OVER_FILL_ON\nG1 X9 E1\n";
        // 1.5 s to go at X4, 2 at X3's start, 3 at X2's.
        let times = [
            5.0, 1.0, 0.5, 0.0, 1.5, 0.0, 5.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0,
        ];
        assert_eq!(
            settled(text, &times, &mut running),
            [
                "G1 X1 E1",
                "G1 X2 E1",
                "M106 S255",
                "G1 X3 E1",
                // Again after the start of an object that may be skipped.
                "M624 A",
                "M106 S255",
                "G1 X4 E1",
                "G1 X5 E1",
                "M106 S100",
                // No earlier than the end of the one before.
                "M106 S255",
                "G1 X6 E1",
                "G1 X7 E1",
                // Not ahead of a bridge over fill.
                "M106 S100",
                "G1 X8 E1",
                "M106 S255",
                "G1 X9 E1",
            ]
        );
    }

    /// GCode.cpp `ObjectOverrideVisit`: an object's own speeds from its mark
    /// on, for what is open there too, but not for a bridge of the object
    /// before that only ends on the way.
    #[test]
    fn an_object_brings_its_own_speeds() {
        let mut running = Running {
            part: Some(100),
            auxiliary: vec![(2, 50), (10, 60)],
        };
        let mark = |fans| Cooling { fans, slows: 0 }.mark();
        let text = format!(
            "G1 X1 E1\n;_FAN_OVER_FILL_ON\nG1 X2 E1\n{}G1 X3\n;_FAN_OVER_AIR_OFF\nG1 X4 E1\n\
             ;_FAN_OVER_FILL_ON\n{}G1 X5 E1\n",
            mark(1),
            mark(0),
        );
        assert_eq!(
            settled(&text, &[], &mut running),
            [
                "G1 X1 E1",
                "M106 S255",
                "G1 X2 E1",
                "M106 S30",
                "M106 P10 S0",
                "G1 X3",
                "G1 X4 E1",
                "M106 S20",
                "M106 P10 S60",
                "M106 S255",
                "G1 X5 E1",
            ]
        );
    }

    /// CoolingBuffer.cpp `internal_bridge_fan_control`: a speed of its own
    /// for bridges over sparse fill holds whether it is more than the
    /// layer's or less, and is not said again where it is the same.
    #[test]
    fn bridges_over_fill_have_their_own_speed() {
        let mut running = Running {
            part: Some(30),
            auxiliary: vec![(2, 50), (10, 0)],
        };
        let tools = Tools {
            first: 1,
            count: 2,
            prefix: "T",
            cooling: None,
        };
        let text = b";_FAN_OVER_FILL_ON\nG1 X1 E1\n;_FAN_OVER_AIR_ON\nG1 X2 E1\n\
            ;_FAN_OVER_FILL_ON\nG1 X3 E1\n;_FAN_OVER_AIR_OFF\nG1 X4 E1\n";
        let out = settle(text, &[], tools, &mut running, &speeds);
        assert_eq!(
            String::from_utf8(out).unwrap(),
            // Over air this filament has the layer's.
            "M106 S20\nG1 X1 E1\nM106 S30\nG1 X2 E1\nM106 S20\nG1 X3 E1\nM106 S30\nG1 X4 E1\n"
        );
    }

    /// GCode.cpp `_extrude` ends what is over air at the next line laid, so
    /// at the end of a layer nothing does: the next one says its own speed.
    #[test]
    fn a_layer_that_ends_over_air_leaves_the_fan_on() {
        let mut running = Running {
            part: Some(100),
            auxiliary: vec![(2, 50), (10, 60)],
        };
        let text = ";_FAN_OVER_AIR_ON\nG1 X1 E1\n;_FAN_OVER_AIR_OFF\nG1 X2 F600\nG1 X3 E-1\n";
        assert_eq!(
            settled(text, &[], &mut running),
            ["M106 S255", "G1 X1 E1", "G1 X2 F600", "G1 X3 E-1"]
        );
        assert_eq!(
            settled("G1 X4 E1\n", &[], &mut running),
            ["M106 S100", "G1 X4 E1"]
        );
    }
}
