//! Consistent layer time: every layer brought to one time, so that glossy
//! filament looks alike all the way up (`consistent_layer_time` and its
//! companions; ConsistentLayerTime.cpp, CoolingBuffer.cpp
//! `consistent_layer_time`).
//!
//! A layer too long or too short is retimed by its inner walls, its sparse
//! and internal solid infill and its support alone: outer walls keep their
//! speed, and so does everything slowed for an overhang. What a short layer
//! still lacks is waited out at its end, the head parked. The part fan goes
//! by the target, so that it is the same on every layer too.
//!
//! The target is set, or worked out from what the layers can reach: then
//! the print is laid twice, once to see how long its layers take.
//!
//! This file decides the times; `clock.rs` times a layer at a factor and
//! `lib.rs` lays it.

use crate::layer_time::{LayerTimeMode, LayerTimes, solve as slow_down};
use edge_extrusion::Role;

/// Where a layer still short of the target waits
/// (`consistent_layer_time_wait`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    Off,
    /// Over the prime tower; away from the print where there is none.
    PrimeTower,
    /// Away from the print, at the bed's edge.
    Away,
}

/// What the process profile asks for, each limit as a share: 25 % is 0.25.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConsistentLayerTime {
    /// Whether the print goes object by object: short layers only wait then.
    pub by_object: bool,
    /// `consistent_layer_time_target` in seconds; none for the automatic
    /// one (0).
    pub target: Option<f64>,
    /// `consistent_layer_time_tolerance`, in seconds.
    pub tolerance: f64,
    /// `consistent_layer_time_start_layer`: the first layer retimed,
    /// counted from 1.
    pub start_layer: usize,
    /// `consistent_layer_time_max_speedup`, `_max_slowdown`: how much faster
    /// or slower the inner lines may go.
    pub speedup: f64,
    pub slowdown: f64,
    /// `consistent_layer_time_auto_percentile`: how many of the layers the
    /// automatic target is to be in reach of.
    pub share: f64,
    /// `consistent_layer_time_max_time_increase`: how much longer the
    /// automatic target may make the print.
    pub increase: f64,
    pub wait: Wait,
    /// `consistent_layer_time_wait_retract`: how much more filament is
    /// pulled back for the wait, in mm.
    pub wait_retract: f64,
    /// `consistent_layer_time_tower_min_speed`: the slowest the loops on the
    /// prime tower go for the time they take, in mm/s, and the fastest the
    /// head goes to and fro over it in a wait.
    pub tower_min_speed: f64,
}

/// How far the nozzle cools in a long wait before the prime tower's loops
/// (`consistent_layer_time_dip`), in degrees and seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaitDip {
    pub low: f64,
    pub print: f64,
    /// How long before the wait's end it is heated again.
    pub lead: f64,
    /// The shortest wait it is done in.
    pub least: f64,
}

impl WaitDip {
    /// `dip` degrees off `print`, but not below `floor`, the coolest the
    /// filament is said to print at: a nozzle that comes back slower than
    /// its rate says must still extrude. It waits at least `least` seconds,
    /// and long enough to cool and heat at the printer's `rates`, in degrees
    /// a second; none where those are not known (GCode.cpp
    /// `consistent_layer_time_dip`).
    pub(crate) fn of(
        print: f64,
        dip: f64,
        floor: f64,
        least: f64,
        [cooling, heating]: [f64; 2],
    ) -> Option<Self> {
        let known = |rate: f64| rate.is_finite() && rate > 0.0;
        let low = (print - dip).max(floor.max(0.0));
        let degrees = print - low;
        let does = dip > 0.0 && print > 0.0 && degrees > 0.0 && known(cooling) && known(heating);
        does.then(|| Self {
            low,
            print,
            lead: degrees / heating,
            least: least.max(degrees / cooling + degrees / heating),
        })
    }
}

/// How far a line's speed may be moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Reach {
    /// The filament's hottest flow (`filament_max_volumetric_speed`) at
    /// this line's cross-section, in mm/s; never below the line's own speed.
    pub fastest: f64,
    /// `slow_down_min_speed`.
    pub slowest: f64,
}

impl Reach {
    /// The slowest a line goes where the filament names no minimum.
    const CRAWL: f64 = 0.1;

    /// How far a line laid at `speed` may be moved, `volume` its
    /// cross-section in mm², `melts` the filament's limit in mm³/s, 0 for
    /// none, and `fastest` that in mm/s. None for a line already at its slowest, which is left
    /// alone, as the cooling leaves it.
    pub fn of(speed: f64, volume: f64, [melts, fastest]: [f64; 2], slowest: f64) -> Option<Self> {
        if speed <= 0.0 || (slowest > 0.0 && speed <= slowest + 1e-3) {
            return None;
        }
        Some(Self {
            fastest: if melts > 0.0 && volume > 0.0 {
                (melts / volume).min(fastest).max(speed)
            } else {
                fastest.max(speed)
            },
            slowest: if slowest > 0.0 { slowest } else { Self::CRAWL },
        })
    }

    /// `speed` times `factor`, as far as it may go.
    pub fn at(self, speed: f64, factor: f64) -> f64 {
        if factor > 1.0 {
            (speed * factor).min(self.fastest)
        } else if factor < 1.0 {
            (speed * factor).max(self.slowest)
        } else {
            speed
        }
    }
}

/// Whether a line of this kind may be retimed (CoolingBuffer.cpp
/// `consistent_layer_time_role`). Never an outer wall, an overhang, a
/// bridge, a top or bottom surface, a gap filled, ironing, what a support
/// carries the part on, a skirt, a brim or the prime tower.
pub(crate) fn inner(role: Role) -> bool {
    matches!(
        role,
        Role::Perimeter | Role::SparseInfill | Role::SolidInfill | Role::Support
    )
}

/// How a layer ends up beside its target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    /// Longer than it even at the fastest: left as it was.
    Long,
    /// Shorter than it even at the slowest.
    Short,
}

impl Status {
    pub fn of(time: f64, target: f64, tolerance: f64) -> Self {
        let tolerance = tolerance.max(0.0);
        if target > 0.0 && time > target + tolerance {
            Self::Long
        } else if target > 0.0 && time < target - tolerance {
            Self::Short
        } else {
            Self::Ok
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Long => "long",
            Self::Short => "short",
        }
    }
}

/// What a layer is to be brought to (`ConsistentLayerTimeParams`).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wanted {
    pub target: f64,
    pub tolerance: f64,
    pub speedup: f64,
    pub slowdown: f64,
    /// The filament's minimum layer time where nothing but these lines can
    /// reach it; 0 for none. A layer below it is slowed past `slowdown`.
    pub floor: f64,
    /// Below this factor every line is at its slowest.
    pub least: f64,
    /// The slowest the loops on the prime tower may go, in mm/s.
    pub loops: f64,
}

/// What a layer is brought to (`ConsistentLayerTimeResult`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Settled {
    /// For the inner lines: over 1 faster, under 1 slower.
    pub factor: f64,
    pub time: f64,
    pub status: Status,
    /// Slowed further than `slowdown` for the filament's minimum.
    pub floored: bool,
    /// The wait in `time`; none where waiting is off.
    pub wait: Option<f64>,
    /// Whether the head parks for it.
    pub parks: bool,
    /// What the loops on the prime tower are held to, in mm/s, where they
    /// are slowed.
    pub pace: Option<f64>,
    /// How long the head goes to and fro over the prime tower for the wait,
    /// where it does not stand.
    pub shuttles: Option<f64>,
}

impl Settled {
    /// A layer left as it was laid.
    pub fn left(raw: f64, wanted: &Wanted) -> Self {
        Self {
            factor: 1.0,
            time: raw,
            status: Status::of(raw, wanted.target, wanted.tolerance),
            floored: false,
            wait: None,
            parks: false,
            pace: None,
            shuttles: None,
        }
    }
}

/// A factor tried, and the time it gave.
#[derive(Clone, Copy)]
struct Tried {
    factor: f64,
    time: f64,
}

/// How many times a layer is timed over at most, after the first.
const TRIES: usize = 8;

/// A factor whose time is within `band`, between `slow`, which is longer
/// than `aim`, and `fast`, which is shorter: false position on 1 / factor,
/// in which a layer's time is all but straight, an end that stays put twice
/// running given half its weight (Illinois). Out of tries, an end that is
/// within the band, else `slow` where `rather_long`, else the nearer
/// (`bracket_solve`).
fn between(
    mut slow: Tried,
    mut fast: Tried,
    aim: f64,
    band: (f64, f64),
    rather_long: bool,
    tries: &mut usize,
    time_at: &mut dyn FnMut(f64) -> f64,
) -> Tried {
    let within = |tried: &Tried| (band.0..=band.1).contains(&tried.time);
    let (mut slow_weight, mut fast_weight) = (1.0, 1.0);
    let mut was_long = None;
    while *tries > 0 {
        let (a, b) = (1.0 / slow.factor, 1.0 / fast.factor);
        let over = (slow.time - aim) * slow_weight;
        let under = (fast.time - aim) * fast_weight;
        let (low, high) = (a.min(b), a.max(b));
        if high - low <= 1e-9 {
            break;
        }
        let at = if over - under > 1e-12 {
            a + (b - a) * over / (over - under)
        } else {
            0.5 * (a + b)
        };
        // Strictly between the ends, so that every try brings them closer.
        let margin = 0.01 * (high - low);
        let factor = 1.0 / at.clamp(low + margin, high - margin);
        *tries -= 1;
        let tried = Tried {
            factor,
            time: time_at(factor),
        };
        if within(&tried) {
            return tried;
        }
        let long = tried.time > aim;
        if long {
            (slow, slow_weight) = (tried, 1.0);
            if was_long == Some(true) {
                fast_weight *= 0.5;
            }
        } else {
            (fast, fast_weight) = (tried, 1.0);
            if was_long == Some(false) {
                slow_weight *= 0.5;
            }
        }
        was_long = Some(long);
    }
    let nearer = (slow.time - aim).abs() <= (fast.time - aim).abs();
    if within(&slow) || (!within(&fast) && (rather_long || nearer)) {
        slow
    } else {
        fast
    }
}

/// The factor for a layer that takes `raw` seconds as laid, `time_at` its
/// time at another (`solve_consistent_layer_time`).
pub(crate) fn settle(raw: f64, wanted: &Wanted, time_at: &mut dyn FnMut(f64) -> f64) -> Settled {
    let target = wanted.target;
    let tolerance = wanted.tolerance.max(0.0);
    // Aimed at a quarter of the tolerance, so that the file's time, in which
    // a layer's moves join its neighbours', is still within the whole.
    let near = (0.25 * tolerance).max(0.05);
    let floor = wanted.floor.max(0.0);
    let mut tries = TRIES;
    let as_laid = Tried {
        factor: 1.0,
        time: raw,
    };
    let mut found = as_laid;
    if target > 0.0 && raw > target + tolerance {
        let factor = 1.0 + wanted.speedup.max(0.0);
        if factor > 1.0 + 1e-9 {
            tries -= 1;
            let fastest = Tried {
                factor,
                time: time_at(factor),
            };
            let band = ((target - near).max(floor.min(target)), target + near);
            // One that cannot reach the target is left as it is: sped up it
            // would look different, and still be too long.
            if fastest.time <= target + tolerance {
                found = if fastest.time >= band.0 {
                    fastest
                } else {
                    let aim = 0.5 * (band.0 + band.1);
                    between(as_laid, fastest, aim, band, false, &mut tries, time_at)
                };
            }
        }
    } else if target > 0.0 && raw < target - tolerance {
        let factor = 1.0 / (1.0 + wanted.slowdown.max(0.0));
        let mut slowest = as_laid;
        if factor < 1.0 - 1e-9 {
            tries -= 1;
            slowest = Tried {
                factor,
                time: time_at(factor),
            };
        }
        if slowest.time > target + near {
            let band = (target - near, target + near);
            found = between(slowest, as_laid, target, band, false, &mut tries, time_at);
        } else if slowest.time >= target - near || slowest.time > raw + 1e-6 {
            found = slowest;
        }
    }
    let mut floored = false;
    if floor > 0.0 && found.time < floor - 1e-6 && tries > 0 && wanted.least < found.factor {
        tries -= 1;
        let deepest = Tried {
            factor: wanted.least,
            time: time_at(wanted.least),
        };
        if deepest.time > found.time + 1e-6 {
            floored = true;
            found = if deepest.time <= floor + near {
                deepest
            } else {
                let aim = floor + 0.5 * near;
                let band = (floor, floor + near);
                between(deepest, found, aim, band, true, &mut tries, time_at)
            };
        }
    }
    Settled {
        factor: found.factor,
        time: found.time,
        status: Status::of(found.time, target, tolerance),
        floored,
        wait: None,
        parks: false,
        pace: None,
        shuttles: None,
    }
}

/// The share of their speed that the loops on the prime tower are to go at
/// for a layer that takes `now` seconds with them at their full speed, down
/// to `least`, and the time it then takes; `time_at` is its time at a share.
/// None where it is long enough, or they cannot make it any longer. Never
/// under the filament's minimum layer time `floor` where the target is above
/// it (`solve_consistent_layer_time_pace`).
pub(crate) fn settle_pace(
    now: f64,
    least: f64,
    wanted: &Wanted,
    floor: f64,
    time_at: &mut dyn FnMut(f64) -> f64,
) -> Option<(f64, f64)> {
    let target = wanted.target;
    let near = (0.25 * wanted.tolerance.max(0.0)).max(0.05);
    let band = (
        (target - near).max(floor.max(0.0).min(target)),
        target + near,
    );
    let least = least.clamp(1e-3, 1.0);
    if target <= 0.0 || now >= band.0 || least > 1.0 - 1e-9 {
        return None;
    }
    let slowest = Tried {
        factor: least,
        time: time_at(least),
    };
    if slowest.time <= now + 1e-6 {
        return None;
    }
    let found = if slowest.time <= band.1 {
        slowest
    } else {
        let full = Tried {
            factor: 1.0,
            time: now,
        };
        let mut tries = TRIES - 1;
        let aim = 0.5 * (band.0 + band.1);
        between(slowest, full, aim, band, true, &mut tries, time_at)
    };
    Some((found.factor, found.time))
}

/// The line put before a layer's G-code, which the reference's preview
/// reads (`consistent_layer_time_comment`).
pub(crate) fn comment(raw: f64, target: f64, settled: &Settled) -> String {
    let mut text = format!(
        "; CONSISTENT_LAYER_TIME t_raw={raw:.2} t_out={:.2} target={target:.2} speed={:.3} status={}",
        settled.time,
        settled.factor,
        settled.status.name()
    );
    if settled.floored {
        text.push_str(" cooling_floor=1");
    }
    if let Some(pace) = settled.pace {
        text.push_str(&format!(" pace={pace:.1}"));
    }
    if let Some(wait) = settled.wait {
        text.push_str(&format!(" wait={wait:.2}"));
    }
    text.push('\n');
    text
}

/// What a layer can be brought to (`ConsistentLayerTimeProbe`), in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Probe {
    /// Whether it is retimed at all; what follows but for `off` is 0 if not.
    pub controlled: bool,
    pub raw: f64,
    pub fastest: f64,
    /// At its slowest; without end where it can wait.
    pub slowest: f64,
    /// A layer that is not retimed: how long it takes.
    pub on: f64,
    /// How long it would take with none of this.
    pub off: f64,
}

/// The automatic target (`ConsistentLayerTimeAutoPlan`).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Plan {
    pub target: f64,
    /// Each layer's own: the target, or less on a ramp; 0 where not
    /// retimed.
    pub targets: Vec<f64>,
    pub ramp: bool,
    /// Even the ramp makes the print longer than it may be.
    pub over_budget: bool,
}

/// How long a layer takes brought to `target`
/// (`consistent_layer_time_predict`).
fn predict(probe: &Probe, target: f64, tolerance: f64) -> f64 {
    if !probe.controlled {
        probe.on
    } else if probe.raw > target + tolerance {
        if probe.fastest > target + tolerance {
            probe.raw
        } else {
            probe.fastest.max(target)
        }
    } else if probe.raw >= target - tolerance {
        probe.raw
    } else {
        probe.slowest.max(probe.raw).min(target)
    }
}

/// The largest change from layer to layer on a ramp.
const RAMP: f64 = 0.02;

/// The automatic target: what the asked share of the layers can be sped up
/// to, never below `floor`, the filament's minimum layer time. Where that
/// makes the print longer than it may be, each layer has its own instead,
/// as low as it can reach and changing little from one to the next
/// (`plan_consistent_layer_time_auto`).
pub(crate) fn plan(probes: &[Probe], asked: &ConsistentLayerTime, floor: f64) -> Plan {
    let tolerance = asked.tolerance.max(0.0);
    let floor = floor.max(1.0);
    let mut fastest: Vec<f64> = (probes.iter())
        .filter(|probe| probe.controlled)
        .map(|probe| probe.fastest)
        .collect();
    fastest.sort_by(f64::total_cmp);
    let count = fastest.len();
    let target = if count == 0 {
        floor
    } else {
        let at = (asked.share.clamp(0.0, 1.0) * count as f64 - 1e-9).ceil();
        let at = (at as usize).clamp(1, count) - 1;
        // In tenths of a second, rounded up.
        (((fastest[at] - tolerance) * 10.0 - 1e-6).ceil() / 10.0).max(floor)
    };
    let mut targets: Vec<f64> = (probes.iter())
        .map(|probe| if probe.controlled { target } else { 0.0 })
        .collect();
    let base: f64 = probes.iter().map(|probe| probe.off).sum();
    let added = |targets: &[f64]| -> f64 {
        (probes.iter().zip(targets))
            .map(|(probe, target)| predict(probe, *target, tolerance) - probe.off)
            .sum()
    };
    let budget = asked.increase.max(0.0) * base + 1e-6;
    let mut longer = added(&targets);
    let mut ramp = false;
    if base > 0.0 && longer > budget && count > 0 {
        let lowest: Vec<f64> = (probes.iter())
            .filter(|probe| probe.controlled)
            .map(|probe| (probe.fastest - tolerance).min(target).max(floor))
            .collect();
        let gently = LayerTimes {
            mode: LayerTimeMode::SlowDown { outer: false },
            variation: RAMP,
            speedup: 0.0,
            slowdown: 1e9,
            increase: 1e12,
        };
        let solved = slow_down(&lowest, &gently, 0, &vec![false; count]);
        let mut solved = solved.into_iter();
        let own: Vec<f64> = (probes.iter())
            .map(|probe| match probe.controlled {
                true => solved
                    .next()
                    .map_or(target, |time| target.min((time * 100.0).round() / 100.0)),
                false => 0.0,
            })
            .collect();
        let so = added(&own);
        if so < longer {
            (targets, longer, ramp) = (own, so, true);
        }
    }
    Plan {
        target,
        targets,
        ramp,
        over_budget: base > 0.0 && longer > budget,
    }
}

/// How the layers came out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Added {
    /// How much longer they take together, and how long they would without
    /// any of this, in seconds.
    pub longer: f64,
    pub off: f64,
    /// How many are within the tolerance of their target, longer, and
    /// shorter.
    pub within: usize,
    pub long: usize,
    pub short: usize,
}

impl Added {
    pub fn count(&mut self, settled: &Settled, off: f64) {
        self.longer += settled.time - off;
        self.off += off;
        *match settled.status {
            Status::Ok => &mut self.within,
            Status::Long => &mut self.long,
            Status::Short => &mut self.short,
        } += 1;
    }
}

/// How a print whose layers were brought to one time came out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Evened {
    /// In seconds, as the rest.
    pub target: f64,
    /// Whether the target was worked out, whether it follows the layers down
    /// to save time, and whether it still takes longer than it may.
    pub automatic: bool,
    pub ramp: bool,
    pub over_budget: bool,
    /// How much longer the print takes for it.
    pub longer: f64,
    /// How many layers are within the tolerance, longer, and shorter.
    pub within: usize,
    pub long: usize,
    pub short: usize,
}

/// The wait short layers end with where the layers are not brought to one
/// time: with more filaments than one in the print, or object by object
/// (`consistent_layer_time_wait_only`). Each is laid and cooled as without
/// any of this, and what it lacks then of the target is waited.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Waits {
    /// The time set or the longest a filament of the print is slowed for,
    /// whichever is longer (`consistent_layer_time_wait_target`).
    pub target: f64,
    pub asked: ConsistentLayerTime,
}

impl Waits {
    /// None where nothing is waited for.
    pub fn of(layers: &[crate::Layer<'_>], settings: &[crate::PrintSettings]) -> Option<Self> {
        let first = layers.first()?.filament;
        let asked = settings.get(first)?.even?;
        let several = layers.iter().any(|layer| layer.filament != first);
        if asked.wait == Wait::Off || !(asked.by_object || several) {
            return None;
        }
        let floor = (settings.iter().enumerate())
            .filter(|(_, own)| own.slow_down_for_layer_cooling)
            .filter(|(filament, _)| layers.iter().any(|layer| layer.filament == *filament))
            .map(|(_, own)| own.slow_down_layer_time)
            .fold(0.0, f64::max);
        let target = asked.target.unwrap_or(0.0).max(floor);
        (target > 0.0).then_some(Self { target, asked })
    }

    /// Whether the layer that is the `own`-th of its copy, from 0, may wait.
    pub fn holds(&self, own: usize) -> bool {
        own + 1 >= self.asked.start_layer
    }

    /// How long a layer of `time` seconds waits (`short_layer_wait_gcode`):
    /// `target` is as the block says it, `floor` the longest the layer was
    /// slowed for. What is within the tolerance is left, but for a layer
    /// that did not come to that.
    pub fn missing(&self, target: f32, floor: f64, time: f64) -> Option<f64> {
        let least = crate::pause::MIN_PAUSE_S;
        let missing = target - (time as f32).max(0.0);
        let counts = missing >= self.asked.tolerance as f32 || (time as f32) < floor as f32 - least;
        (missing >= least && counts).then_some(f64::from(missing))
    }
}

/// The line after the layers (`consistent_layer_time_summary_comment`):
/// `target` where one was set, else as planned.
pub(crate) fn summary(added: Added, target: f64, plan: Option<&Plan>) -> String {
    let mode = match plan {
        None => "manual",
        Some(plan) if plan.ramp => "ramp",
        Some(_) => "auto",
    };
    let over = plan.is_some_and(|plan| plan.over_budget);
    format!(
        "; CONSISTENT_LAYER_TIME_SUMMARY time_added={:.1} time_off={:.1} target={target:.2} mode={mode}{}\n",
        added.longer,
        added.off,
        if over { " over_budget=1" } else { "" }
    )
}

/// The mode as a print goes by it, where it acts at all.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub asked: ConsistentLayerTime,
    /// The minimum layer time of the filament that prints, if it is slowed
    /// for it: no target is below it.
    pub floor: f64,
    /// The automatic target, once it is worked out.
    pub plan: Option<Plan>,
    /// What the layers can be brought to, while that is looked into.
    pub probes: Option<Vec<Probe>>,
    pub added: Added,
}

impl Run {
    /// None where it does nothing: with more filaments than one in the
    /// print, whose changes no layer time here counts.
    pub fn of(layers: &[crate::Layer<'_>], settings: &[crate::PrintSettings]) -> Option<Self> {
        let filament = layers.first()?.filament;
        let own = settings.get(filament)?;
        let one = layers.iter().all(|layer| layer.filament == filament);
        Some(Self {
            asked: own.even.filter(|asked| one && !asked.by_object)?,
            floor: if own.slow_down_for_layer_cooling {
                own.slow_down_layer_time
            } else {
                0.0
            },
            plan: None,
            probes: None,
            added: Added::default(),
        })
    }

    /// With the target the layers looked into come to.
    pub fn planned(mut self) -> Self {
        let probes = self.probes.take().unwrap_or_default();
        self.plan = Some(plan(&probes, &self.asked, self.floor));
        self.added = Added::default();
        self
    }

    pub fn evened(&self) -> Evened {
        let plan = self.plan.as_ref();
        Evened {
            target: plan.map_or(self.target(0), |plan| plan.target),
            automatic: plan.is_some(),
            ramp: plan.is_some_and(|plan| plan.ramp),
            over_budget: plan.is_some_and(|plan| plan.over_budget),
            longer: self.added.longer,
            within: self.added.within,
            long: self.added.long,
            short: self.added.short,
        }
    }

    /// Whether the layer that is the `own`-th of the print, from 0, is
    /// brought to the target.
    pub fn controls(&self, own: usize) -> bool {
        own + 1 >= self.asked.start_layer
    }

    /// The target of the layer at `index` in the file; 0 while it is not
    /// known yet.
    pub fn target(&self, index: usize) -> f64 {
        match (self.asked.target, &self.plan) {
            (Some(target), _) => target.max(self.floor),
            (None, Some(plan)) => match plan.targets.get(index) {
                Some(own) if *own > 0.0 => *own,
                _ => plan.target,
            },
            (None, None) => 0.0,
        }
    }

    /// The line for the end of the layers.
    pub fn summary(&self) -> String {
        summary(self.added, self.evened().target, self.plan.as_ref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `short_layer_wait_gcode`: from half a second, and what is within the
    /// tolerance only where the layer missed what it was slowed for.
    #[test]
    fn a_short_layer_waits_for_more_than_the_tolerance() {
        let waits = Waits {
            target: 20.0,
            asked: ConsistentLayerTime {
                by_object: true,
                target: Some(20.0),
                tolerance: 2.0,
                start_layer: 2,
                speedup: 0.5,
                slowdown: 1.0,
                share: 0.9,
                increase: 1.0,
                wait: Wait::Away,
                wait_retract: 0.0,
                tower_min_speed: 10.0,
            },
        };
        let tolerance = waits.asked.tolerance;
        let missing = |floor: f64, time: f64| waits.missing(20.0, floor, time);
        assert_eq!(missing(0.0, 12.0), Some(8.0));
        assert_eq!(missing(0.0, 20.0 - tolerance), Some(tolerance));
        assert_eq!(missing(0.0, 20.0 - 0.9 * tolerance), None);
        assert!(missing(20.0, 20.0 - 0.9 * tolerance).is_some());
        assert_eq!(missing(20.0, 19.75), None);
        assert_eq!(missing(0.0, 25.0), None);
    }

    /// A layer of `fixed` seconds nothing changes and `free` seconds of
    /// inner lines, whose speed stops at `reach` times their own; the
    /// figures are the reference's (test_consistent_layer_time.cpp).
    fn layer(fixed: f64, free: f64, reach: (f64, f64)) -> impl Fn(f64) -> f64 {
        move |factor: f64| fixed + free / factor.clamp(reach.0, reach.1)
    }

    fn asked(target: f64) -> Wanted {
        Wanted {
            target,
            tolerance: 2.0,
            speedup: 0.5,
            slowdown: 1.0,
            floor: 0.0,
            least: 0.02,
            loops: 10.0,
        }
    }

    fn brought(time: impl Fn(f64) -> f64, wanted: &Wanted) -> (Settled, usize) {
        let mut tries = 0;
        let settled = settle(time(1.0), wanted, &mut |factor| {
            tries += 1;
            time(factor)
        });
        assert!((time(settled.factor) - settled.time).abs() < 1e-9);
        (settled, tries)
    }

    const FREE: (f64, f64) = (0.0, 1e9);

    #[test]
    fn the_nozzle_cools_no_further_than_the_filament_prints_at() {
        let dip = |dip, floor, least, rates| WaitDip::of(220.0, dip, floor, least, rates);
        let all = dip(20.0, 190.0, 5.0, [2.0, 4.0]).unwrap();
        assert_eq!(
            (all.low, all.print, all.lead, all.least),
            (200.0, 220.0, 5.0, 15.0)
        );
        assert_eq!(dip(20.0, 190.0, 30.0, [2.0, 4.0]).unwrap().least, 30.0);
        assert_eq!(dip(50.0, 190.0, 30.0, [2.0, 4.0]).unwrap().low, 190.0);
        assert_eq!(dip(20.0, 220.0, 30.0, [2.0, 4.0]), None);
        assert_eq!(dip(0.0, 190.0, 30.0, [2.0, 4.0]), None);
        assert_eq!(dip(20.0, 190.0, 30.0, [2.0, 0.0]), None);
    }

    #[test]
    fn a_layer_is_brought_to_the_target_or_left_alone() {
        // Within the tolerance, it is not even timed again.
        let (settled, tries) = brought(layer(10.0, 10.0, FREE), &asked(21.5));
        assert_eq!((settled.factor, tries), (1.0, 0));
        assert_eq!(settled.status, Status::Ok);
        // 30 s to 24: 20 / 14 of the speed.
        let (settled, tries) = brought(layer(10.0, 20.0, FREE), &asked(24.0));
        assert!((settled.time - 24.0).abs() <= 0.5, "{settled:?}");
        assert!(settled.factor > 1.0 && settled.factor <= 1.5 && tries <= 8);
        // Out of reach at half again the speed, or where the lines melt no
        // faster: left as it is.
        for layer in [
            layer(10.0, 20.0, FREE),
            layer(10.0, 20.0, (0.0, 1.05)),
            layer(30.0, 0.0, FREE),
        ] {
            let (settled, tries) = brought(layer, &asked(15.0));
            assert_eq!((settled.factor, settled.time, tries), (1.0, 30.0, 1));
            assert_eq!(settled.status, Status::Long);
        }
        // 10 s to 14: 5 / 9 of the speed; to 20 only half of it.
        let (settled, _) = brought(layer(5.0, 5.0, FREE), &asked(14.0));
        assert!((settled.time - 14.0).abs() <= 0.5 && settled.factor < 1.0);
        let (settled, _) = brought(layer(5.0, 5.0, FREE), &asked(20.0));
        assert_eq!((settled.factor, settled.time), (0.5, 15.0));
        assert_eq!(settled.status, Status::Short);
        assert!(!settled.floored);
    }

    #[test]
    fn the_filaments_minimum_is_kept_past_the_most_it_may_be_slowed() {
        let floor = |floor: f64, target: f64| Wanted {
            floor,
            ..asked(target)
        };
        // 6 s at half the speed, under the filament's 8.
        let (settled, _) = brought(layer(2.0, 2.0, (0.1, 1e9)), &floor(8.0, 20.0));
        assert!(settled.floored && settled.factor < 0.5, "{settled:?}");
        assert!(settled.time >= 8.0 && settled.time <= 8.5, "{settled:?}");
        // As slow as its lines go.
        let (settled, _) = brought(layer(2.0, 2.0, (0.4, 1e9)), &floor(8.0, 20.0));
        assert!(settled.floored);
        assert!((settled.time - 7.0).abs() < 1e-9, "{settled:?}");
        // Sped up, it does not go under it.
        let (settled, _) = brought(layer(2.0, 11.0, FREE), &floor(10.0, 10.0));
        assert_eq!(settled.status, Status::Ok);
        assert!(settled.time >= 10.0 && settled.time <= 10.5, "{settled:?}");
        // The search starts where every line is at its slowest.
        let wanted = Wanted {
            least: 0.12,
            loops: 10.0,
            tolerance: 2.0,
            ..floor(8.0, 8.0)
        };
        let (settled, _) = brought(layer(1.563, 0.967, (0.12, 1e9)), &wanted);
        assert!(settled.floored);
        assert_eq!(settled.status, Status::Ok);
        assert!(settled.time >= 8.0 && settled.time <= 8.5, "{settled:?}");
    }

    #[test]
    fn a_line_goes_no_faster_than_it_melts_nor_slower_than_it_may() {
        // 0.1 mm³ per mm at 12 mm³/s: 120 mm/s at most, 20 at least.
        let reach = Reach::of(100.0, 0.1, [12.0, f64::INFINITY], 20.0).unwrap();
        assert!((reach.at(100.0, 1.1) - 110.0).abs() < 1e-9);
        assert!((reach.at(100.0, 1.5) - 120.0).abs() < 1e-9);
        assert!((reach.at(100.0, 0.5) - 50.0).abs() < 1e-9);
        assert!((reach.at(100.0, 0.1) - 20.0).abs() < 1e-9);
        // Faster than the filament melts already: kept, not slowed for it.
        let reach = Reach::of(150.0, 0.1, [12.0, 90.0], 20.0).unwrap();
        assert!((reach.at(150.0, 1.5) - 150.0).abs() < 1e-9);
        // At its slowest already.
        assert_eq!(Reach::of(20.0, 0.1, [12.0, 90.0], 20.0), None);
        // Nor past the filament's fastest, where it melts endlessly too.
        for melts in [12.0, 0.0] {
            let reach = Reach::of(50.0, 0.1, [melts, 90.0], 20.0).unwrap();
            assert_eq!(reach.at(50.0, 3.0), 90.0);
        }
    }

    #[test]
    fn a_layer_says_what_was_done_to_it() {
        let settled = Settled {
            factor: 0.5,
            time: 8.0,
            status: Status::Ok,
            floored: false,
            wait: Some(0.0),
            parks: false,
            pace: None,
            shuttles: None,
        };
        assert_eq!(
            comment(9.0, 8.0, &settled),
            "; CONSISTENT_LAYER_TIME t_raw=9.00 t_out=8.00 target=8.00 speed=0.500 status=ok \
             wait=0.00\n"
        );
        assert_eq!(Status::of(5.9, 8.0, 2.0), Status::Short);
        assert_eq!(Status::of(6.0, 8.0, 2.0), Status::Ok);
        assert_eq!(Status::of(10.0, 8.0, 2.0), Status::Ok);
        assert_eq!(Status::of(10.1, 8.0, 2.0), Status::Long);
    }

    fn probe(raw: f64, fastest: f64, slowest: f64, off: f64) -> Probe {
        Probe {
            controlled: true,
            raw,
            fastest,
            slowest,
            on: 0.0,
            off,
        }
    }

    #[test]
    fn what_a_layer_comes_to_at_a_target_is_foreseen() {
        let at = |probe: Probe| predict(&probe, 15.0, 2.0);
        assert_eq!(at(probe(20.0, 12.0, 20.0, 0.0)), 15.0);
        assert_eq!(at(probe(20.0, 16.0, 20.0, 0.0)), 16.0);
        assert_eq!(at(probe(30.0, 17.5, 30.0, 0.0)), 30.0);
        assert_eq!(at(probe(14.0, 10.0, 14.0, 0.0)), 14.0);
        assert_eq!(at(probe(5.0, 4.0, f64::INFINITY, 0.0)), 15.0);
        assert_eq!(at(probe(5.0, 4.0, 9.0, 0.0)), 9.0);
        let first = Probe {
            on: 33.0,
            ..Probe::default()
        };
        assert_eq!(at(first), 33.0);
    }

    #[test]
    fn the_target_is_worked_out_from_what_the_layers_can_reach() {
        // A first layer, then ten whose fastest times fall from 10 s to 1.
        let mut probes = vec![Probe {
            on: 30.0,
            off: 30.0,
            ..Probe::default()
        }];
        probes.extend((1..=10).rev().map(|i| {
            let i = f64::from(i);
            probe(1.2 * i, i, 1.2 * i, 1.2 * i)
        }));
        let asked = ConsistentLayerTime {
            by_object: false,
            target: None,
            tolerance: 1.0,
            start_layer: 2,
            speedup: 0.5,
            slowdown: 1.0,
            share: 0.9,
            increase: 100.0,
            wait: Wait::Away,
            wait_retract: 0.0,
            tower_min_speed: 10.0,
        };
        // The ninth fastest takes 9 s: a second under it.
        let steady = plan(&probes, &asked, 0.0);
        assert!((steady.target - 8.0).abs() < 1e-9 && !steady.ramp);
        assert_eq!(steady.targets[0], 0.0);
        assert!(steady.targets[1..].iter().all(|own| *own == steady.target));
        let share = |share: f64| plan(&probes, &ConsistentLayerTime { share, ..asked }, 0.0).target;
        assert!((share(1.0) - 9.0).abs() < 1e-9);
        assert!((share(0.5) - 4.0).abs() < 1e-9);
        // Never under the filament's minimum, nor under a second.
        assert_eq!(plan(&probes, &asked, 12.0).target, 12.0);
        let wide = ConsistentLayerTime {
            tolerance: 30.0,
            ..asked
        };
        assert_eq!(plan(&probes, &wide, 0.0).target, 1.0);
        assert_eq!(plan(&probes[..1], &asked, 0.0).target, 1.0);
        // Rounded up to a tenth.
        let mut odd = probes.clone();
        odd[2].fastest = 9.33;
        assert!((plan(&odd, &asked, 0.0).target - 8.4).abs() < 1e-9);
        // Waiting, the short layers make the print longer than it may be:
        // the targets follow the layers down, 2 % a layer.
        for probe in &mut probes[1..] {
            probe.slowest = f64::INFINITY;
        }
        let tight = ConsistentLayerTime {
            increase: 0.05,
            ..asked
        };
        let ramp = plan(&probes, &tight, 0.0);
        assert!(ramp.ramp && ramp.over_budget);
        assert_eq!(ramp.target, plan(&probes, &asked, 0.0).target);
        for pair in ramp.targets[1..].windows(2) {
            let (high, low) = (pair[0].max(pair[1]), pair[0].min(pair[1]));
            assert!(low >= 0.98 * high - 0.011, "{:?}", ramp.targets);
            assert!(high <= ramp.target + 1e-9 && low >= 1.0);
        }
        assert!(ramp.targets[10] < ramp.target);
    }

    /// A layer with loops on the tower: `fixed` seconds and `loops` more at
    /// their full speed.
    fn paced(fixed: f64, loops: f64) -> impl FnMut(f64) -> f64 {
        move |share: f64| fixed + loops / share
    }

    /// The reference's own cases (test_consistent_layer_time.cpp, "the time
    /// tower ..."): a target of 8 s, 1 s either way.
    #[test]
    fn the_towers_loops_take_the_time_a_layer_lacks() {
        let wanted = Wanted {
            target: 8.0,
            tolerance: 1.0,
            speedup: 0.0,
            slowdown: 0.0,
            floor: 0.0,
            least: 1.0,
            loops: 10.0,
        };
        let pace = |fixed: f64, loops: f64, least: f64, floor: f64| {
            let mut time_at = paced(fixed, loops);
            let now = time_at(1.0);
            settle_pace(now, least, &wanted, floor, &mut time_at)
        };
        // 5 s, which a quarter of the speed makes 8.
        let (share, time) = pace(4.0, 1.0, 0.1, 0.0).unwrap();
        assert!((0.2..0.3).contains(&share), "{share}");
        assert!((time - 8.0).abs() <= 0.25, "{time}");
        // No slower than they may go: the wait has the rest.
        assert_eq!(pace(2.0, 1.0, 0.5, 0.0), Some((0.5, 4.0)));
        // Long enough as it is, and with no loops to slow.
        assert_eq!(pace(7.9, 1.0, 0.1, 0.0), None);
        assert_eq!(pace(5.0, 0.0, 0.1, 0.0), None);
        // Never under the filament's minimum: 7.8 s is short of 8.
        for fixed in [4.0, 5.5, 6.8] {
            let (_, time) = pace(fixed, 1.0, 0.1, 8.0).unwrap();
            assert!((8.0..=8.25).contains(&time), "{fixed}: {time}");
        }
        assert_eq!(pace(6.8, 1.0, 0.1, 6.0), None);
    }

    #[test]
    fn the_layers_line_says_how_fast_the_towers_loops_went() {
        let settled = Settled {
            factor: 0.5,
            time: 8.0,
            status: Status::Ok,
            floored: false,
            wait: Some(1.0),
            parks: true,
            pace: Some(12.5),
            shuttles: None,
        };
        assert_eq!(
            comment(2.5, 8.0, &settled),
            "; CONSISTENT_LAYER_TIME t_raw=2.50 t_out=8.00 target=8.00 speed=0.500 status=ok \
             pace=12.5 wait=1.00\n"
        );
    }
}
