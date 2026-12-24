//! Slowing a layer down so it has time to cool, and choosing its fan speed.
//!
//! After the reference's CoolingBuffer.cpp: a layer that would finish sooner
//! than `slow_down_layer_time` has its fastest lines slowed first, level by
//! level, until it takes that long or every line is down to the slowest
//! speed allowed. Each filament has its own time and its own slowest speed,
//! and only its own lines are slowed for it, or those of a filament that
//! asks for longer still.
//!
//! A contoured line goes as fast as it is tall ([`Line::scaled`]): a common
//! top speed would undo that, so those are slowed by as much as the fastest
//! line of the rest is.

/// What to do to a filament's extrusion speeds on a layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slowdown {
    /// No line goes faster than this, in mm/s.
    pub cap: f64,
    /// Then every line takes this many times as long.
    pub stretch: f64,
    /// The speed `cap` is held against for [`Line::scaled`] ones, that of
    /// the fastest line of the rest; zero where there are no such lines.
    pub top: f64,
    /// What those are never taken below.
    pub floor: f64,
}

impl Slowdown {
    pub const NONE: Self = Self {
        cap: f64::INFINITY,
        stretch: 1.0,
        top: 0.0,
        floor: 0.0,
    };

    pub fn apply(self, speed: f64) -> f64 {
        speed.min(self.cap) / self.stretch
    }

    /// The same for a line that is to stay as much slower than the others
    /// as it is ([`Line::scaled`]; CoolingBuffer.cpp
    /// `zaa_proportional_factor`, ContourZ.hpp `contour_z_cooled_feedrate`).
    pub fn apply_scaled(self, speed: f64) -> f64 {
        let slowed = if self.cap < self.top {
            speed.min((speed * self.cap / self.top).max(self.floor))
        } else {
            speed
        };
        slowed / self.stretch
    }

    /// What becomes of `line`'s speed.
    pub fn of(self, line: &Line) -> f64 {
        if line.scaled {
            self.apply_scaled(line.speed)
        } else {
            self.apply(line.speed)
        }
    }

    /// `cap` on top of what is asked already, `top` and `floor` for the
    /// lines slowed in proportion.
    fn capped(&mut self, cap: f64, top: f64, floor: f64) {
        self.cap = self.cap.min(cap * self.stretch);
        (self.top, self.floor) = (top, floor);
    }
}

/// How far a filament's lines may be slowed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cooled {
    /// Seconds its layers should take (`slow_down_layer_time`).
    pub layer_time: f64,
    /// In mm/s, zero for no floor (`slow_down_min_speed`).
    pub min_speed: f64,
}

/// A line that may be slowed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// In mm.
    pub length: f64,
    /// In mm/s.
    pub speed: f64,
    pub filament: usize,
    /// Its speed says how tall it is (`zaa_speed_scaling`): it is slowed in
    /// proportion to the others, not down to the same speed.
    pub scaled: bool,
}

/// How a layer spends its time.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timing {
    pub lines: Vec<Line>,
    /// Seconds spent travelling, lifting and retracting once the first line
    /// has started; what comes before it is not counted, as in the reference.
    pub fixed: f64,
}

impl Timing {
    pub fn seconds(&self) -> f64 {
        self.seconds_after(&[])
    }

    /// How long the layer takes once slowed, each filament by its own; one
    /// that is not named is left as it is.
    pub fn seconds_after(&self, slowdowns: &[Slowdown]) -> f64 {
        self.fixed
            + self
                .lines
                .iter()
                .map(|line| {
                    let slowdown = slowdowns.get(line.filament).unwrap_or(&Slowdown::NONE);
                    line.length / slowdown.of(line)
                })
                .sum::<f64>()
    }

    /// The filaments whose lines may be slowed, the one asking for the
    /// shortest time first. A filament without such a line has no say: the
    /// reference counts one that only retracts before the layer's first
    /// change of filament, and slows the others for it.
    pub fn cooled(&self, asked: &[Option<Cooled>]) -> Vec<(usize, Cooled)> {
        let mut cooled: Vec<(usize, Cooled)> = asked
            .iter()
            .enumerate()
            .filter_map(|(filament, asked)| Some((filament, (*asked)?)))
            .filter(|(filament, _)| {
                (self.lines.iter()).any(|line| line.filament == *filament && line.length > 0.0)
            })
            .collect();
        cooled.sort_by(|a, b| a.1.layer_time.total_cmp(&b.1.layer_time));
        cooled
    }

    /// The slowdown of each filament of `asked` that brings the layer up to
    /// `scale` times the seconds it asks for, as far as its slowest speed
    /// allows (CoolingBuffer.cpp `calculate_layer_slowdown`): first all of
    /// them together up to the shortest time, then all but that one up to
    /// the next.
    ///
    /// The reference forgets what a slowed filament's travels and waits
    /// take when it comes to the next time (`slow_down_to_feedrate` leaves
    /// `time_non_adjustable` out of `time_total`), and slows too much; here
    /// the layer is always timed whole.
    pub fn slowdowns(&self, asked: &[Option<Cooled>], scale: f64) -> Vec<Slowdown> {
        let mut slowdowns = vec![Slowdown::NONE; asked.len()];
        let cooled = self.cooled(asked);
        for (at, (_, first)) in cooled.iter().enumerate() {
            // The reference aims a hair past the limit so rounding cannot
            // leave the layer just short of it.
            let target = first.layer_time * scale * 1.001;
            let total = self.seconds_after(&slowdowns);
            if total <= target {
                self.slow(&cooled[at..], target - total, &mut slowdowns);
            }
        }
        slowdowns
    }

    /// Makes the layer `stretch` seconds longer by slowing the lines of
    /// `cooled` (CoolingBuffer.cpp `extruder_range_slow_down_non_proportional`):
    /// the fastest first, whosever they are; lines at one speed are slowed
    /// together, each level down to the next until the time is made up. A
    /// filament drops out at its slowest speed.
    fn slow(&self, cooled: &[(usize, Cooled)], mut stretch: f64, slowdowns: &mut [Slowdown]) {
        // Lines already at or under the floor cannot be slowed.
        let floor = |filament: usize| {
            (cooled.iter())
                .find(|(own, _)| *own == filament)
                .map(|(_, cooled)| cooled.min_speed)
        };
        let tops = self.tops(&floor, slowdowns.len());
        // Lines slowed in proportion stand here as lines at the speed of the
        // fastest of the rest that take as long, and fall out at the level
        // that has them at the slowest speed allowed.
        let mut fallen: Vec<Line> = Vec::new();
        let mut lines: Vec<Line> = Vec::new();
        for line in self.lines.iter().filter(|line| line.length > 0.0) {
            let slowdown = (slowdowns.get(line.filament)).map_or(Slowdown::NONE, |own| *own);
            let now = slowdown.of(line);
            let Some(floor) = floor(line.filament).filter(|floor| now > *floor) else {
                continue;
            };
            if !line.scaled {
                lines.push(Line {
                    speed: now,
                    ..*line
                });
                continue;
            }
            let top = tops[line.filament];
            let share = top / line.speed;
            let like = Line {
                length: line.length * share,
                speed: top.min(slowdown.cap) / slowdown.stretch,
                ..*line
            };
            lines.push(like);
            fallen.push(Line {
                speed: floor * share,
                ..like
            });
        }
        // Stable, so that the sums come out the same whatever the count.
        lines.sort_by(|a, b| b.speed.total_cmp(&a.speed));
        fallen.sort_by(|a, b| b.speed.total_cmp(&a.speed));
        let Some(first) = lines.first() else {
            return;
        };
        // The highest floor first, and those that share one together.
        let mut floors: Vec<(usize, f64)> = (cooled.iter())
            .map(|(filament, cooled)| (*filament, cooled.min_speed.max(0.0)))
            .collect();
        floors.sort_by(|a, b| b.1.total_cmp(&a.1));

        // How much of each filament is at `level`, the speed its fastest
        // lines are down to.
        let mut lengths = vec![0.0; slowdowns.len()];
        let mut level = first.speed;
        let (mut next, mut out) = (0, 0);
        loop {
            while let Some(line) = lines.get(next).filter(|line| line.speed >= level) {
                lengths[line.filament] += line.length;
                next += 1;
            }
            while let Some(line) = fallen.get(out).filter(|line| line.speed >= level) {
                lengths[line.filament] = (lengths[line.filament] - line.length).max(0.0);
                out += 1;
            }
            let below = [lines.get(next), fallen.get(out)]
                .into_iter()
                .flatten()
                .fold(0.0, |below: f64, line| below.max(line.speed));
            let mut from = 0;
            while let Some(&(_, floor)) = floors.get(from) {
                let group = &floors[from..];
                if floor <= 0.0 {
                    // No floor: every line that is left stretches alike.
                    let adjustable: f64 = (self.lines.iter())
                        .filter(|line| line.length > 0.0 && line.speed > 0.0)
                        .filter(|line| group.iter().any(|(own, _)| *own == line.filament))
                        .map(|line| line.length / slowdowns[line.filament].of(line))
                        .sum();
                    for (filament, _) in group {
                        slowdowns[*filament].stretch *= (adjustable + stretch) / adjustable;
                    }
                    return;
                }
                let limit = below.max(floor);
                let length: f64 = group.iter().map(|(own, _)| lengths[*own]).sum();
                if limit < level && length > 0.0 {
                    let gained = length / limit - length / level;
                    let done = gained >= stretch;
                    let cap = if done {
                        length / (length / level + stretch)
                    } else {
                        limit
                    };
                    for (filament, floor) in group {
                        slowdowns[*filament].capped(cap, tops[*filament], *floor);
                    }
                    if done {
                        return;
                    }
                    stretch -= gained;
                }
                level = level.min(limit);
                from += group.iter().take_while(|(_, own)| *own >= floor).count();
            }
            // Those whose floor this is are done.
            for (filament, floor) in &floors {
                if *floor >= level {
                    lengths[*filament] = 0.0;
                }
            }
            if next == lines.len() && out == fallen.len() {
                return;
            }
            level = below;
        }
    }

    /// For each of `count` filaments, the speed its lines that are slowed in
    /// proportion go by: that of its fastest line of the others that may be
    /// slowed, or with none of those of its fastest line. Zero for a
    /// filament with no line slowed in proportion.
    fn tops(&self, floor: &impl Fn(usize) -> Option<f64>, count: usize) -> Vec<f64> {
        let mut tops = vec![(0.0_f64, 0.0_f64, false); count];
        for line in self.lines.iter().filter(|line| line.length > 0.0) {
            if floor(line.filament).is_some_and(|floor| line.speed > floor)
                && let Some((plain, scaled, any)) = tops.get_mut(line.filament)
            {
                let top = if line.scaled { &mut *scaled } else { plain };
                *top = top.max(line.speed);
                *any |= line.scaled;
            }
        }
        (tops.into_iter())
            .map(|(plain, scaled, any)| match any {
                true if plain > 0.0 => plain,
                true => scaled,
                false => 0.0,
            })
            .collect()
    }
}

/// The part cooling fan's settings, as percentages and seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fan {
    pub min_speed: f64,
    pub max_speed: f64,
    /// Layers at least this long get the minimum speed, or none at all.
    pub cooling_layer_time: f64,
    /// Layers this short or shorter get the maximum.
    pub slow_down_layer_time: f64,
    /// The fan stays off for this many layers at the start.
    pub off_layers: usize,
    /// The layer the fan reaches its full speed on, ramping up to it; zero
    /// for no ramp.
    pub full_speed_layer: usize,
    /// Keep the fan at its minimum on long layers instead of stopping it.
    pub keep_running: bool,
    /// The first layer's own speed (`initial_layer_fan_speed`), which the
    /// ramp then starts from; only where the fan is on from the first layer.
    pub first_speed: Option<f64>,
}

impl Fan {
    /// Fan speed in percent for the layer with this index that takes
    /// `seconds`, after CoolingBuffer::change_extruder_set_fan.
    pub fn percent(&self, layer: usize, seconds: f64) -> f64 {
        if layer < self.off_layers {
            return 0.0;
        }
        if let Some(first) = self.first_speed.filter(|_| layer == 0) {
            return first;
        }
        // The three times are single precision in the reference, and
        // the share is worked in it before it is widened. That is what
        // keeps the sum whole: a share of 24 bits times a speed is
        // exact in double precision, so equal speeds give that speed
        // back, where a share of 53 bits could leave the sum a hair
        // under and the floor a whole percent down (M106 S252 for a
        // layer between two at S255).
        let seconds = seconds as f32;
        let slow_down = self.slow_down_layer_time as f32;
        let cooling = self.cooling_layer_time as f32;
        let mut speed = if seconds < slow_down {
            self.max_speed
        } else if seconds < cooling {
            let share = f64::from((seconds - slow_down) / (cooling - slow_down));
            (share * self.min_speed + (1.0 - share) * self.max_speed).floor()
        } else if self.keep_running {
            self.min_speed
        } else {
            0.0
        };
        speed = self.ramped(layer, speed);
        speed.clamp(0.0, 100.0)
    }

    /// A speed in percent as the ramp up to the full-speed layer leaves
    /// it on this layer; the layer must not be one the fan is off for.
    fn ramped(&self, layer: usize, speed: f64) -> f64 {
        if layer + 1 >= self.full_speed_layer {
            speed
        } else if let Some(first) = self.first_speed {
            // From the first layer's speed to this one, in single
            // precision and cut off, as there.
            let (first, speed) = (first as f32, speed as f32);
            let share = layer as f32 / (self.full_speed_layer - 1) as f32;
            f64::from((first + share * (speed - first) + 0.5) as i32)
        } else {
            let factor = (layer + 1 - self.off_layers) as f64
                / (self.full_speed_layer - self.off_layers) as f64;
            (speed * factor + 0.5).floor()
        }
    }

    /// The speed in percent that bridges and overhangs get on this layer
    /// when the profile asks `wanted` for them; none while the fan is
    /// kept off, or has the first layer's own speed.
    pub fn overhang_percent(&self, layer: usize, wanted: f64) -> Option<f64> {
        (self.by_role(layer)).then(|| self.ramped(layer, wanted).clamp(0.0, 100.0))
    }

    /// Whether some kinds of line may have a speed of their own on this
    /// layer: not while the fan is kept off, nor where the whole first
    /// layer has one speed.
    pub fn by_role(&self, layer: usize) -> bool {
        layer >= self.off_layers && (layer > 0 || self.first_speed.is_none())
    }
}

/// One of the printer's auxiliary fans as a filament drives it, by the
/// height of the layer alone. Speeds are whole percentages, as the
/// reference has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AuxiliaryFan {
    /// The `P` of its `M106`: 2 for the standard fan, 10 for the optional.
    pub index: u8,
    pub speed: i32,
    /// Its speed on the first layers, and how many those are.
    pub first_speed: i32,
    pub first_layers: i32,
    /// The layer it reaches `speed` on, ramping up from `first_speed`; no
    /// ramp where that is no later than the first layers' end.
    pub full_speed_layer: i32,
}

impl AuxiliaryFan {
    /// Its speed in percent on this layer (PrintConfig.hpp
    /// `calc_aux_fan_speed`).
    pub fn percent(&self, layer: usize) -> f64 {
        let layer = i32::try_from(layer).unwrap_or(i32::MAX - 1);
        if layer < self.first_layers {
            return f64::from(self.first_speed);
        }
        if layer + 1 < self.full_speed_layer && self.full_speed_layer > self.first_layers {
            let factor = (layer + 1 - self.first_layers) as f32
                / (self.full_speed_layer - self.first_layers) as f32;
            let speed = self.first_speed as f32 * (1.0 - factor) + self.speed as f32 * factor;
            return f64::from((speed + 0.5) as i32).clamp(0.0, 100.0);
        }
        f64::from(self.speed)
    }
}

/// The value `M106 S` takes for a percentage, as GCodeWriter::set_fan computes it.
pub fn pwm(percent: f64) -> u8 {
    (255.5 * percent / 100.0) as u8
}

/// A part fan speed as `M106 S` takes it, raised to the printer's floor
/// where it is not off (GCodeWriter.cpp `set_fan`,
/// `part_cooling_fan_min_pwm`): `floor` is that floor as `pwm` gives it,
/// 0 for none. Speeds are whole percentages, which `pwm` keeps apart, so
/// comparing the values it gives is comparing the percentages.
pub fn floored(speed: u8, floor: u8) -> u8 {
    if speed > 0 && speed < floor {
        floor
    } else {
        speed
    }
}

/// The same for the auxiliary fan, which the reference rounds differently.
pub fn auxiliary_pwm(percent: f64) -> u8 {
    (255.0 * percent / 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_auxiliary_fan_ramps_from_its_first_layers_speed() {
        let fan = AuxiliaryFan {
            index: 2,
            speed: 70,
            first_speed: 20,
            first_layers: 3,
            full_speed_layer: 8,
        };
        // Fifths of the way from 20 to 70 from the fourth layer on.
        let speeds: Vec<f64> = (0..9).map(|layer| fan.percent(layer)).collect();
        assert_eq!(
            speeds,
            [20.0, 20.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 70.0]
        );
        // No ramp that would end before the first layers do.
        let none = AuxiliaryFan {
            full_speed_layer: 3,
            ..fan
        };
        assert_eq!((none.percent(2), none.percent(3)), (20.0, 70.0));
    }

    fn line(filament: usize, length: f64, speed: f64) -> Line {
        Line {
            length,
            speed,
            filament,
            scaled: false,
        }
    }

    fn timing(fixed: f64, lines: &[Line]) -> Timing {
        Timing {
            lines: lines.to_vec(),
            fixed,
        }
    }

    fn cooled(layer_time: f64, min_speed: f64) -> Option<Cooled> {
        Some(Cooled {
            layer_time,
            min_speed,
        })
    }

    /// The cap of each filament, and the seconds the layer then takes.
    fn caps(timing: &Timing, asked: &[Option<Cooled>]) -> (Vec<f64>, f64) {
        let slowdowns = timing.slowdowns(asked, 1.0);
        assert!(slowdowns.iter().all(|slowdown| slowdown.stretch == 1.0));
        (
            slowdowns.iter().map(|slowdown| slowdown.cap).collect(),
            timing.seconds_after(&slowdowns),
        )
    }

    #[test]
    fn long_layers_are_left_alone() {
        let timing = timing(1.0, &[line(0, 100.0, 50.0), line(0, 300.0, 100.0)]);
        assert_eq!(timing.seconds(), 6.0);
        let asked = [cooled(5.0, 10.0)];
        assert_eq!(timing.slowdowns(&asked, 1.0), [Slowdown::NONE]);
        assert_eq!(Timing::default().slowdowns(&asked, 1.0), [Slowdown::NONE]);
    }

    #[test]
    fn the_fastest_lines_are_slowed_first() {
        // 2 s at 100 mm/s and 2 s at 50 mm/s. Needing 5 s, only the fast
        // lines give way: 200 mm in 3 s.
        let timing = timing(0.0, &[line(0, 100.0, 50.0), line(0, 200.0, 100.0)]);
        let (cap, seconds) = caps(&timing, &[cooled(5.0, 10.0)]);
        assert!((cap[0] - 200.0 / 3.005).abs() < 1e-9, "{cap:?}");
        assert!((seconds - 5.005).abs() < 1e-9);

        // Needing 10 s, both end up at one speed: 300 mm in 10 s.
        let (cap, seconds) = caps(&timing, &[cooled(10.0, 10.0)]);
        assert!((seconds - 10.01).abs() < 1e-9);
        assert!((cap[0] - 300.0 / 10.01).abs() < 1e-9);
    }

    #[test]
    fn time_spent_travelling_counts_but_cannot_be_stretched() {
        let timing = timing(3.0, &[line(0, 100.0, 100.0)]);
        let (_, seconds) = caps(&timing, &[cooled(8.0, 10.0)]);
        assert!((seconds - 8.008).abs() < 1e-9);
    }

    #[test]
    fn nothing_goes_below_the_slowest_speed_allowed() {
        let lines = [line(0, 10.0, 100.0), line(0, 10.0, 20.0), line(0, 5.0, 8.0)];
        // 60 s is out of reach: everything faster than the floor drops to it.
        let slowdowns = timing(0.0, &lines).slowdowns(&[cooled(60.0, 10.0)], 1.0);
        assert_eq!(slowdowns[0].cap, 10.0);
        // A line already slower than the floor keeps its speed.
        assert_eq!(slowdowns[0].apply(8.0), 8.0);
        // With every line under the floor there is nothing to do.
        let slow = timing(0.0, &[line(0, 5.0, 8.0)]);
        assert_eq!(slow.slowdowns(&[cooled(60.0, 10.0)], 1.0), [Slowdown::NONE]);
    }

    #[test]
    fn without_a_floor_every_line_stretches_alike() {
        let timing = timing(1.0, &[line(0, 100.0, 100.0), line(0, 100.0, 50.0)]);
        let slowdowns = timing.slowdowns(&[cooled(10.0, 0.0)], 1.0);
        assert_eq!(slowdowns[0].cap, f64::INFINITY);
        assert!((slowdowns[0].stretch - 9.01 / 3.0).abs() < 1e-9);
        assert!((timing.seconds_after(&slowdowns) - 10.01).abs() < 1e-9);
    }

    #[test]
    fn a_contoured_line_stays_as_much_slower_as_it_is() {
        let scaled = |length: f64, speed: f64| Line {
            scaled: true,
            ..line(0, length, speed)
        };
        // Three seconds to be six: the 100 mm/s go at 50, and what goes at
        // 50 for its height at 25, not at 50 like the rest.
        let layer = timing(0.0, &[line(0, 100.0, 100.0), scaled(100.0, 50.0)]);
        let slowdowns = layer.slowdowns(&[cooled(6.0 / 1.001, 10.0)], 1.0);
        assert!((slowdowns[0].apply(100.0) - 50.0).abs() < 1e-9);
        assert!((slowdowns[0].apply_scaled(50.0) - 25.0).abs() < 1e-9);
        assert!((layer.seconds_after(&slowdowns) - 6.0).abs() < 1e-9);
        // Never below the slowest speed allowed, and what it cannot give
        // the others do.
        let layer = timing(0.0, &[line(0, 100.0, 100.0), scaled(100.0, 20.0)]);
        let slowdowns = layer.slowdowns(&[cooled(10.0 / 1.001, 15.0)], 1.0);
        assert!((slowdowns[0].apply_scaled(20.0) - 15.0).abs() < 1e-9);
        assert!((slowdowns[0].apply(100.0) - 30.0).abs() < 1e-9);
        assert!((layer.seconds_after(&slowdowns) - 10.0).abs() < 1e-9);
        // With nothing else on the layer they go by the fastest of them.
        let layer = timing(0.0, &[scaled(100.0, 100.0), scaled(100.0, 50.0)]);
        let slowdowns = layer.slowdowns(&[cooled(6.0 / 1.001, 10.0)], 1.0);
        assert!((slowdowns[0].apply_scaled(100.0) - 50.0).abs() < 1e-9);
        assert!((slowdowns[0].apply_scaled(50.0) - 25.0).abs() < 1e-9);
        // Another filament's time comes after, on top of the first.
        let layer = timing(
            0.0,
            &[
                line(0, 100.0, 100.0),
                scaled(100.0, 50.0),
                line(1, 100.0, 100.0),
            ],
        );
        let asked = [cooled(12.0 / 1.001, 10.0), cooled(8.0 / 1.001, 10.0)];
        let slowdowns = layer.slowdowns(&asked, 1.0);
        assert!((layer.seconds_after(&slowdowns) - 12.0).abs() < 1e-9);
        let [plain, scaled] = [slowdowns[0].apply(100.0), slowdowns[0].apply_scaled(50.0)];
        assert!((plain - 2.0 * scaled).abs() < 1e-9 && slowdowns[1].apply(100.0) > plain);
    }

    #[test]
    fn a_filament_is_slowed_for_its_own_time_and_for_a_shorter_one() {
        // 2 s of each at 100 mm/s, and a second between.
        let timing = timing(1.0, &[line(0, 200.0, 100.0), line(1, 200.0, 100.0)]);
        // The first asks for 8 s: both take 3.5 s. The second asks for
        // 12 s, and makes up the rest by itself: 7.5 s.
        for asked in [
            [cooled(8.0, 10.0), cooled(12.0, 10.0)],
            [cooled(12.0, 10.0), cooled(8.0, 10.0)],
        ] {
            let (mut cap, seconds) = caps(&timing, &asked);
            cap.sort_by(f64::total_cmp);
            assert!((seconds - 12.012).abs() < 1e-9, "{seconds}");
            assert!((cap[1] - 400.0 / 7.008).abs() < 1e-9, "{cap:?}");
            assert!((cap[0] - 200.0 / (11.012 - 3.504)).abs() < 1e-9, "{cap:?}");
        }
        // One that is not to be slowed only takes its time.
        let (cap, seconds) = caps(&timing, &[None, cooled(8.0, 10.0)]);
        assert_eq!(cap[0], f64::INFINITY);
        assert!((cap[1] - 200.0 / 5.008).abs() < 1e-9);
        assert!((seconds - 8.008).abs() < 1e-9);
        // Nor does one with nothing that may be slowed ask for anything.
        let asked = [cooled(4.0, 10.0), cooled(4.0, 10.0), cooled(60.0, 10.0)];
        assert_eq!(timing.cooled(&asked).len(), 2);
        assert_eq!(timing.slowdowns(&asked, 1.0), [Slowdown::NONE; 3]);
    }

    #[test]
    fn a_filament_drops_out_at_its_own_slowest_speed() {
        // Both to 40 mm/s take 10 s; the second alone makes up the other
        // five, 200 mm in 10 s.
        let timing = timing(0.0, &[line(0, 200.0, 100.0), line(1, 200.0, 50.0)]);
        let asked = [cooled(15.0, 40.0), cooled(15.0, 10.0)];
        let (cap, seconds) = caps(&timing, &asked);
        assert_eq!(cap[0], 40.0);
        assert!((cap[1] - 200.0 / 10.015).abs() < 1e-9, "{cap:?}");
        assert!((seconds - 15.015).abs() < 1e-9);
        // Out of reach, each ends at its own.
        let asked = [cooled(60.0, 40.0), cooled(60.0, 10.0)];
        let (cap, seconds) = caps(&timing, &asked);
        assert_eq!((cap, seconds), (vec![40.0, 10.0], 25.0));
    }

    #[test]
    fn fan_speed_follows_layer_time() {
        let fan = Fan {
            min_speed: 60.0,
            max_speed: 100.0,
            cooling_layer_time: 100.0,
            slow_down_layer_time: 8.0,
            off_layers: 1,
            full_speed_layer: 0,
            keep_running: true,
            first_speed: None,
        };
        assert_eq!(fan.percent(0, 3.0), 0.0);
        assert_eq!(fan.percent(1, 3.0), 100.0);
        assert_eq!(fan.percent(1, 200.0), 60.0);
        // Halfway between the two times, halfway between the two speeds.
        assert_eq!(fan.percent(1, 54.0), 80.0);
        // In between, the reference rounds down.
        assert_eq!(fan.percent(1, 55.0), 79.0);
        let stopping = Fan {
            keep_running: false,
            ..fan
        };
        assert_eq!(stopping.percent(1, 200.0), 0.0);

        // With the two speeds the same, every layer time between the
        // two times gives that speed, never a percent under it.
        let level = Fan {
            min_speed: 100.0,
            ..fan
        };
        for step in 0..9200 {
            let seconds = 8.0 + f64::from(step) * 0.01 + 1e-7;
            assert_eq!(level.percent(1, seconds), 100.0, "at {seconds} s");
        }

        // Ramping up to full speed on the fifth layer.
        let ramp = Fan {
            full_speed_layer: 5,
            ..fan
        };
        assert_eq!(ramp.percent(1, 3.0), 25.0);
        assert_eq!(ramp.percent(3, 3.0), 75.0);
        assert_eq!(ramp.percent(4, 3.0), 100.0);

        // With a speed for the first layer the ramp goes from there: 30 to
        // 100 over four layers, 30 + 70/4 + 0.5 cut off to 48.
        let from_first = Fan {
            off_layers: 0,
            first_speed: Some(30.0),
            ..ramp
        };
        let speeds = [0, 1, 2, 3, 4, 5].map(|layer| from_first.percent(layer, 3.0));
        assert_eq!(speeds, [30.0, 48.0, 65.0, 83.0, 100.0, 100.0]);
        // Down as well, and bridges with it, but not on the first layer,
        // which has the one speed.
        let bridges = [0, 1, 4].map(|layer| from_first.overhang_percent(layer, 10.0));
        assert_eq!(bridges, [None, Some(25.0), Some(10.0)]);
        // No ramp, no change past the first layer.
        let flat = Fan {
            full_speed_layer: 0,
            ..from_first
        };
        assert_eq!([0, 1].map(|layer| flat.percent(layer, 3.0)), [30.0, 100.0]);

        assert_eq!((pwm(100.0), pwm(89.0), pwm(0.0)), (255, 227, 0));
        assert_eq!((auxiliary_pwm(50.0), auxiliary_pwm(100.0)), (127, 255));
        // A floor of 40 %: off stays off, anything under is raised.
        let floor = pwm(40.0);
        assert_eq!(
            (
                floored(0, floor),
                floored(pwm(15.0), floor),
                floored(pwm(60.0), floor)
            ),
            (0, 102, 153)
        );
        assert_eq!(floored(pwm(15.0), 0), 38);
    }
}
