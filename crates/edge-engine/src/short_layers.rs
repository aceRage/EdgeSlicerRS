//! More sparse infill on short layers, for consistent layer time
//! (`consistent_layer_time_infill_lines_max`,
//! `consistent_layer_time_infill_density_max`; ConsistentLayerTimeInfill.cpp,
//! PrintObject.cpp `infill`): what a layer lacks of the time all the layers
//! are to take is spent on fill instead of on the prime tower's loops or a
//! wait.
//!
//! It is settled while the fill is laid, before how long a layer takes is
//! known, from a guess of it. First each line of the sparse fill is laid as
//! several side by side: the pattern lies as many times further apart, so the
//! layer's density grows with the lines and their middles stay where every
//! other layer has them. Then, for the patterns whose lines cross the layer
//! beneath, the density itself. No layer is given more than it is short of:
//! the guess reads short, so what is added counts twice, and what was laid is
//! guessed again and taken back in steps where it comes out too long.

use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_extrusion::{ExtrusionPath, Role};
use edge_gcode::{Beneath, PrintSettings};
use edge_geom::{Point2, UNITS_PER_MM};
use edge_infill::{FillParams, InfillSettings, Pattern};
use edge_perimeter::Perimeters;

/// What is known of a layer before it is given more fill.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Taken {
    /// Whether it is one brought to the time all of them are to take.
    pub controlled: bool,
    /// How long it is guessed to take with its own fill, and how much of
    /// that its sparse fill, in seconds.
    pub layer: f64,
    pub sparse: f64,
}

/// What the plan goes by. Densities are shares: 15 % is 0.15.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Room {
    pub target: f64,
    pub tolerance: f64,
    /// How long the prime tower that is there for its loops takes a layer.
    pub reserve: f64,
    /// `fill_multiline`, and the most lines allowed.
    pub lines: usize,
    pub most_lines: usize,
    /// `sparse_infill_density`, and the most allowed; not over it for none.
    pub density: f64,
    pub most_density: f64,
    /// How many times what is added counts.
    pub margin: f64,
}

/// The most the density changes from one layer to the next, the densest the
/// lines may lie together, and how many layers a raise has to last.
const DENSITY_STEP: f64 = 0.05;
const DENSEST: f64 = 0.9;
const LEAST_RUN: usize = 3;

/// What a layer's sparse fill is laid with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Choice {
    pub lines: usize,
    pub density: f64,
}

impl Choice {
    /// Has `params`, a layer's, laid with this in place of `own`'s: with the
    /// lines there are as many times more of them, so the pattern lies no
    /// closer (`consistent_layer_time_infill_override`).
    pub(crate) fn put_in(self, params: &mut FillParams, own: &InfillSettings) {
        params.side_by_side = self.lines;
        params.density = self.density * self.lines as f64 / own.side_by_side.max(1) as f64;
    }
}

impl Room {
    /// What a layer's guessed time is kept under
    /// (`consistent_layer_time_infill_aim`).
    fn aim(&self) -> f64 {
        self.target - self.reserve.max(0.0) - 0.5 * self.tolerance.max(0.0)
    }

    /// How many times the layer's own fill `choice` lays.
    fn scale(&self, choice: Choice) -> f64 {
        choice.lines as f64 / self.lines as f64 * choice.density / self.density
    }

    pub(crate) fn own(&self) -> Choice {
        Choice {
            lines: self.lines,
            density: self.density,
        }
    }

    pub(crate) fn raises(&self, choice: Choice) -> bool {
        choice.lines != self.lines || choice.density > self.density + 1e-6
    }

    /// How long a layer is guessed to take with `choice`.
    pub(crate) fn time(&self, taken: Taken, choice: Choice) -> f64 {
        taken.layer + taken.sparse * (self.scale(choice) - 1.0)
    }

    /// A choice for every layer of an object, one after the other
    /// (`plan_consistent_layer_time_infill`): the lines change by one at most
    /// from a layer to the next, the density by [`DENSITY_STEP`], and a raise
    /// of a layer or two between lower ones is left out. Each of those only
    /// lowers a choice, so none comes out over the aim.
    pub(crate) fn plan(&self, layers: &[Taken]) -> Vec<Choice> {
        let mut all = vec![self.own(); layers.len()];
        if self.target <= 0.0 || self.density <= 0.0 {
            return all;
        }
        let aim = self.aim();
        let densest = DENSEST.max(self.density);
        let short = |taken: &Taken| taken.controlled && taken.sparse > 1e-6 && taken.layer < aim;

        let room_for = (self.lines as f64 * densest / self.density + 1e-9).floor() as usize;
        let most = (self.most_lines.min(room_for).min(5)).max(self.lines);
        let mut lines: Vec<f64> = (layers.iter())
            .map(|taken| {
                let fits = |lines: &usize| {
                    let choice = Choice {
                        lines: *lines,
                        ..self.own()
                    };
                    taken.layer + self.margin * (self.time(*taken, choice) - taken.layer) <= aim
                };
                let most = short(taken)
                    .then(|| (self.lines + 1..=most).rev().find(fits))
                    .flatten();
                most.unwrap_or(self.lines) as f64
            })
            .collect();
        level(&mut lines, 1.0);
        without_blips(&mut lines, 0.0);

        let mut density: Vec<f64> = (layers.iter().zip(&lines))
            .map(|(taken, lines)| {
                if self.most_density <= self.density + 1e-6 || !short(taken) {
                    return self.density;
                }
                let scale = lines / self.lines as f64;
                let needed = self.density * ((aim - taken.layer) / self.margin + taken.sparse)
                    / (taken.sparse * scale);
                let most = needed.min(self.most_density).min(densest / scale);
                whole_percent(most).max(self.density)
            })
            .collect();
        level(&mut density, DENSITY_STEP);
        without_blips(&mut density, 1e-6);

        for ((choice, lines), density) in all.iter_mut().zip(lines).zip(density) {
            *choice = Choice {
                lines: lines as usize,
                density,
            };
        }
        all
    }

    /// The lower choice for a layer of `before` seconds with its own fill
    /// that comes out at `now` with `choice`, or none where that holds
    /// (`consistent_layer_time_infill_step_down`): the density first, down to
    /// its own, then the lines.
    pub(crate) fn lowered(&self, before: f64, now: f64, choice: Choice) -> Option<Choice> {
        let aim = self.aim();
        if self.density <= 0.0 || before + self.margin * (now - before) <= aim + 1e-9 {
            return None;
        }
        let room = aim - before;
        let more = self.scale(choice) - 1.0;
        // What as much again as its own fill takes, as measured.
        let rate = if more > 1e-9 {
            (now - before).max(0.0) / more
        } else {
            0.0
        };
        let fits = |choice: Choice| {
            room > 0.0 && self.margin * rate * (self.scale(choice) - 1.0) <= room + 1e-9
        };
        let mut lower = choice;
        if choice.density > self.density + 1e-6 {
            let scale = choice.lines as f64 / self.lines as f64;
            let most = if rate > 0.0 && room > 0.0 {
                whole_percent(self.density * (room / (self.margin * rate) + 1.0) / scale)
            } else {
                self.density
            };
            lower.density = most.min(choice.density - 0.01).max(self.density);
            if fits(lower) {
                return Some(lower);
            }
            lower.density = self.density;
        }
        while lower.lines > self.lines && !fits(lower) {
            lower.lines -= 1;
        }
        (lower.lines != choice.lines || (lower.density - choice.density).abs() > 1e-9)
            .then_some(lower)
    }
}

fn whole_percent(share: f64) -> f64 {
    (share * 100.0 + 1e-9).floor() / 100.0
}

/// Lowers values until neighbours differ by `step` at most
/// (`limit_changes`).
fn level(values: &mut [f64], step: f64) {
    for at in 1..values.len() {
        values[at] = values[at].min(values[at - 1] + step);
    }
    for at in (1..values.len()).rev() {
        values[at - 1] = values[at - 1].min(values[at] + step);
    }
}

/// Lowers raises of fewer than [`LEAST_RUN`] layers that stand over both
/// their neighbours to the higher of them (`drop_short_raises`).
fn without_blips(values: &mut [f64], alike: f64) {
    for _ in 0..64 {
        let mut changed = false;
        let mut from = 0;
        while from < values.len() {
            let own = values[from];
            let run = (values[from..].iter())
                .take_while(|value| (*value - own).abs() <= alike)
                .count();
            let to = from + run;
            let left = from.checked_sub(1).map(|at| values[at]);
            let right = values.get(to).copied();
            if let (Some(left), Some(right)) = (left, right)
                && run < LEAST_RUN
                && own > left.max(right) + alike
            {
                values[from..to].fill(left.max(right));
                changed = true;
            }
            from = to;
        }
        if !changed {
            break;
        }
    }
}

/// How long moves are guessed to take: each from a stop to a stop, as the
/// layer's own moves are not known yet (`Predictor`).
pub(crate) struct Guess<'a> {
    /// The settings of the region the lines are of, and the same read.
    settings: &'a Settings,
    print: &'a PrintSettings,
    filament: usize,
    /// `machine_max_acceleration_extruding`, 0 for no limit.
    most_acceleration: f64,
}

/// Where the head is and what has gone by, in seconds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Clock {
    at: Option<Point2>,
    pub layer: f64,
    pub sparse: f64,
}

/// `length` mm from a stop to a stop.
fn stretch(length: f64, speed: f64, acceleration: f64) -> f64 {
    if length <= 0.0 || speed <= 0.0 {
        return 0.0;
    }
    if acceleration <= 0.0 {
        return length / speed;
    }
    if length >= speed * speed / acceleration {
        length / speed + speed / acceleration
    } else {
        2.0 * (length / acceleration).sqrt()
    }
}

/// Along a line, stopping at its ends and at every corner of more than 45
/// degrees.
fn along(points: &[Point2], speed: f64, acceleration: f64) -> f64 {
    let way = |pair: &[Point2]| {
        [
            (pair[1].x - pair[0].x) as f64,
            (pair[1].y - pair[0].y) as f64,
        ]
    };
    let long = |[x, y]: [f64; 2]| x.hypot(y);
    let (mut time, mut run) = (0.0, 0.0);
    let mut before: Option<[f64; 2]> = None;
    for pair in points.windows(2) {
        let next = way(pair);
        if let Some(before) = before {
            let lengths = long(before) * long(next);
            let dot = before[0] * next[0] + before[1] * next[1];
            // The reference's own figure: a turn of just 45° is no corner.
            #[allow(clippy::approx_constant)]
            let corner = lengths > 0.0 && dot / lengths < 0.7071;
            if corner {
                time += stretch(run, speed, acceleration);
                run = 0.0;
            }
        }
        run += long(next) / UNITS_PER_MM;
        before = Some(next);
    }
    time + stretch(run, speed, acceleration)
}

impl<'a> Guess<'a> {
    pub(crate) fn new(settings: &'a Settings, print: &'a PrintSettings, filament: usize) -> Self {
        let most = settings.floats("machine_max_acceleration_extruding");
        Self {
            settings,
            print,
            filament,
            most_acceleration: (most.ok().flatten())
                .and_then(|most| most.first().copied().flatten())
                .unwrap_or(0.0),
        }
    }

    fn acceleration(&self, own: f64, otherwise: f64) -> f64 {
        let own = if own > 0.0 { own } else { otherwise };
        match self.most_acceleration {
            most if most > 0.0 => own.min(most),
            _ => own,
        }
    }

    /// Speed and acceleration of a line (`Predictor::timing`).
    fn pace(&self, role: Role, flow: &edge_extrusion::Flow, small: bool) -> [f64; 2] {
        let s = self.print;
        let otherwise = self.acceleration(s.default_acceleration, 1000.0);
        let (outer, inner) = (s.outer_wall_speed, s.inner_wall_speed);
        let (mut speed, acceleration) = match role {
            Role::ExternalPerimeter => (outer, s.outer_wall_acceleration),
            Role::Perimeter | Role::OverSupportPerimeter => (inner, s.inner_wall_acceleration),
            Role::OverhangPerimeter | Role::BridgeInfill | Role::InternalBridge => {
                (outer.min(s.bridge_speed), 0.0)
            }
            Role::SparseInfill => (s.sparse_infill_speed, 0.0),
            Role::SolidInfill | Role::BottomSurface | Role::BottomOverSupport => {
                (s.internal_solid_infill_speed, 0.0)
            }
            Role::TopSolidInfill => (s.top_surface_speed, 0.0),
            Role::GapFill => (s.gap_infill_speed, 0.0),
            _ => (inner, 0.0),
        };
        if small {
            speed = match s.small_perimeter_speed {
                edge_config::FloatOrPercent::Value(0.0) => 0.5 * outer,
                own => own.resolve(outer),
            };
        }
        if speed.is_nan() || speed <= 0.0 {
            speed = if inner > 0.0 { inner } else { 50.0 };
        }
        let area = flow.mm3_per_mm();
        if s.filament_max_volumetric_speed > 0.0 && area > 0.0 {
            speed = speed.min(s.filament_max_volumetric_speed / area);
        }
        let own = edge_gcode::own_speed_limit(self.settings, self.filament, area, flow.height);
        [speed.min(own), self.acceleration(acceleration, otherwise)]
    }

    fn go(&self, clock: &mut Clock, to: Point2) {
        let s = self.print;
        let Some(at) = clock.at.replace(to) else {
            return;
        };
        let far = ((to.x - at.x) as f64).hypot((to.y - at.y) as f64) / UNITS_PER_MM;
        if far <= 1e-3 {
            return;
        }
        let otherwise = self.acceleration(s.default_acceleration, 1000.0);
        clock.layer += stretch(
            far,
            s.travel_speed.max(1.0),
            self.acceleration(s.travel_acceleration, otherwise),
        );
        if far > s.retraction_minimum_travel
            && s.retraction_length > 0.0
            && s.retraction_speed > 0.0
        {
            let back = match s.deretraction_speed {
                speed if speed > 0.0 => speed,
                _ => s.retraction_speed,
            };
            clock.layer += s.retraction_length / s.retraction_speed + s.retraction_length / back;
        }
    }

    /// The walls of a layer's region, one after the other, `beneath` what
    /// they stand on: what hangs over air is laid as slowly as a bridge.
    pub(crate) fn walls(&self, clock: &mut Clock, walls: &Perimeters, beneath: Option<&Beneath>) {
        let s = self.print;
        for wall in &walls.loops {
            let Some(first) = wall.polygon.points.first().copied() else {
                continue;
            };
            let small = wall.length_mm() <= s.small_perimeter_threshold * std::f64::consts::TAU;
            let round: Vec<Point2> = (wall.polygon.points.iter().copied())
                .chain([first])
                .collect();
            self.go(clock, first);
            let stretches = match beneath.filter(|_| s.detect_overhang_wall) {
                Some(beneath) => beneath.cut(&round, s.nozzle_diameter),
                None => vec![(round, false)],
            };
            for (points, over_air) in stretches {
                let role = if over_air {
                    Role::OverhangPerimeter
                } else {
                    wall.role
                };
                let [speed, acceleration] = self.pace(role, &wall.flow, small && !over_air);
                clock.layer += along(&points, speed, acceleration);
            }
        }
        self.lines(clock, &walls.over_air);
        self.lines(clock, &walls.gap_fill);
    }

    /// Lines, one after the other.
    pub(crate) fn lines(&self, clock: &mut Clock, lines: &[ExtrusionPath]) {
        for line in lines {
            let (Some(first), Some(last)) = (line.points.first(), line.points.last()) else {
                continue;
            };
            self.go(clock, *first);
            let [speed, acceleration] = self.pace(line.role, &line.flow, false);
            let time = along(&line.points, speed, acceleration);
            clock.layer += time;
            if line.role == Role::SparseInfill {
                clock.sparse += time;
            }
            clock.at = Some(*last);
        }
    }
}

const LINES: &str = "consistent_layer_time_infill_lines_max";
const DENSITY: &str = "consistent_layer_time_infill_density_max";

/// What a print asks for, and what becomes of it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Asked {
    /// No more fill than the print's own.
    Nothing,
    /// More, but it cannot be had: what is said of it.
    Not(String),
    /// Short layers are given more, within this; the layers from this one
    /// on, counted from 1.
    More { room: Room, from: usize },
}

/// Why more lines, or a higher density, cannot be had with a region's
/// settings (`consistent_layer_time_infill_region_blocks`).
fn blocks(own: &InfillSettings) -> [bool; 2] {
    let lines = matches!(
        own.pattern,
        Pattern::Lines
            | Pattern::AlignedLines
            | Pattern::Grid
            | Pattern::Cubic
            | Pattern::Stars
            | Pattern::Honeycomb
            | Pattern::Gyroid
            | Pattern::TpmsD
            | Pattern::TpmsFk
            | Pattern::CrossHatch
    );
    // Lines laid closer cross the layer beneath elsewhere, which only these
    // take well.
    let density = matches!(own.pattern, Pattern::Lines | Pattern::Line);
    [lines, density]
}

/// What `print` asks for its `regions`, each with its settings for the fill,
/// laid in `filaments`, counted from 1, for so many `objects`
/// (`clt_print_block`, `consistent_layer_time_infill_notice`). None of the
/// mode's own notes is repeated: spiral vase mode, printing by object.
pub(crate) fn asked(
    print: &Settings,
    regions: &[(&Settings, &InfillSettings)],
    filaments: &[usize],
    objects: usize,
) -> Result<Asked, ConfigError> {
    let on = |of: &Settings, key: &str| Ok::<_, ConfigError>(of.flag(key)? == Some(true));
    let number =
        |key: &str, default: f64| Ok::<_, ConfigError>(print.float(key)?.unwrap_or(default));
    if !on(print, "consistent_layer_time")?
        || on(print, "spiral_mode")?
        || print.text("print_sequence") == Some("by object")
    {
        return Ok(Asked::Nothing);
    }
    let sparse: Vec<_> = (regions.iter())
        .filter(|(_, own)| own.sparse_infill_density_percent > 0.0)
        .collect();
    let most_lines = print.integer(LINES)?.unwrap_or(1).clamp(1, 5) as usize;
    let most_density = match print.float_or_percent(DENSITY)? {
        Some(FloatOrPercent::Percent(share) | FloatOrPercent::Value(share)) => share,
        None => 0.0,
    };
    let (lines, density) = match sparse.first() {
        Some((_, own)) => (own.side_by_side.max(1), own.sparse_infill_density_percent),
        None => (1, 0.0),
    };
    let wants = [most_lines > lines, most_density > density + 1e-6];
    if wants == [false, false] {
        return Ok(Asked::Nothing);
    }
    let said = |why: &str| {
        let [key, value] = match wants {
            [true, _] => [LINES.to_owned(), most_lines.to_string()],
            _ => [DENSITY.to_owned(), format!("{most_density}%")],
        };
        Ok(Asked::Not(format!(
            "{key} \"{value}\": short layers get no more sparse infill{why}"
        )))
    };
    if filaments.len() > 1 {
        return said(" with more filaments than one in the print");
    }
    let target = number("consistent_layer_time_target", 0.0)?;
    if target <= 0.0 {
        return said(" with the automatic target; set consistent_layer_time_target above 0");
    }
    if objects != 1 {
        return said(": they do only with one object on the plate, however often it stands there");
    }
    let Some((first, own)) = sparse.first() else {
        return said(": there is none");
    };
    let template = |of: &Settings| {
        (of.text("sparse_infill_rotate_template")
            .unwrap_or("")
            .trim())
        .to_owned()
    };
    let alike = |of: &Settings, theirs: &InfillSettings| {
        theirs.pattern == own.pattern
            && theirs.side_by_side == own.side_by_side
            && (theirs.sparse_infill_density_percent - density).abs() <= 1e-6
            && template(of) == template(first)
    };
    if !sparse.iter().all(|(of, theirs)| alike(of, theirs)) {
        return said(
            ": every part of the object needs the same pattern, density, lines and rotation \
             template",
        );
    }
    for (of, theirs) in &sparse {
        if on(of, "infill_combination")? {
            return said(" with infill_combination on");
        }
        if theirs.graded.is_some() {
            return said(" with adaptive_infill_mode on");
        }
    }
    if density >= 100.0 - 1e-6 {
        return said(": it is solid already");
    }
    let [takes_lines, takes_density] = blocks(own);
    let turned = !template(first).is_empty();
    let more = [
        wants[0] && takes_lines,
        wants[1] && takes_density && !turned,
    ];
    if more == [false, false] {
        let pattern = first.text("sparse_infill_pattern").unwrap_or("crosshatch");
        return said(&match (takes_lines, takes_density) {
            (true, _) => format!(
                ": \"{pattern}\"{} keeps one density on every layer; set {LINES} instead",
                if turned {
                    " with a rotation template"
                } else {
                    ""
                }
            ),
            (false, true) if !turned => {
                format!(": \"{pattern}\" takes no more lines; set {DENSITY} instead")
            }
            _ => format!(": \"{pattern}\" takes neither more lines nor a higher density"),
        });
    }
    // The visit of the prime tower that stands for its loops, which is still
    // to come, at the pace it has at least: its wall and loops as fast as an
    // outer wall, and a second there and back. Its size is put in once known.
    let start = number("consistent_layer_time_start_layer", 2.0)?.max(2.0) as usize;
    Ok(Asked::More {
        room: Room {
            target: target.max(crate::unfollowed::cooling_floor(print, filaments)),
            tolerance: number("consistent_layer_time_tolerance", 2.0)?,
            reserve: 0.0,
            lines,
            most_lines: if takes_lines {
                most_lines.max(lines)
            } else {
                lines
            },
            density: density / 100.0,
            most_density: if takes_density && !turned {
                most_density / 100.0
            } else {
                0.0
            },
            margin: 2.0,
        },
        from: start,
    })
}

/// How long the prime tower's visit is reckoned to take, `width` and `depth`
/// mm wide, with so many `loops` for the time they take, at `speed`.
pub(crate) fn tower_visit([width, depth]: [f64; 2], loops: usize, speed: f64) -> f64 {
    if depth <= 0.0 {
        return 0.0;
    }
    (loops + 1) as f64 * 2.0 * (width.max(0.0) + depth) / speed.max(1.0) + 1.0
}

/// What became of a layer: its choice, and how long it is guessed to take
/// with it, the tower's visit included; none for a layer that is not brought
/// to one time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Chosen {
    pub choice: Choice,
    pub time: Option<f64>,
}

impl Room {
    /// Chooses for every layer of `taken`. `lay` lays the layers named anew
    /// with their choices and says how long each then takes; what comes out
    /// too long is lowered and laid again, three times at most
    /// (PrintObject.cpp `infill`).
    pub(crate) fn choose<E>(
        &self,
        taken: &[Taken],
        mut lay: impl FnMut(&[(usize, Choice)]) -> Result<Vec<f64>, E>,
    ) -> Result<Vec<Chosen>, E> {
        let mut all: Vec<Chosen> = (self.plan(taken).into_iter().zip(taken))
            .map(|(choice, taken)| Chosen {
                choice,
                time: (taken.controlled).then(|| self.time(*taken, choice) + self.reserve),
            })
            .collect();
        let mut again: Vec<(usize, Choice)> = (all.iter().enumerate())
            .filter(|(_, chosen)| self.raises(chosen.choice))
            .map(|(at, chosen)| (at, chosen.choice))
            .collect();
        for pass in 0..4 {
            if again.is_empty() {
                break;
            }
            let times = lay(&again)?;
            if pass == 3 {
                break;
            }
            let mut lower = Vec::new();
            for ((at, choice), now) in again.iter().zip(times) {
                let before = taken[*at].layer;
                let chosen = &mut all[*at];
                chosen.time = Some(now + self.reserve);
                if let Some(less) = self.lowered(before, now, *choice) {
                    let time = if self.raises(less) { now } else { before };
                    *chosen = Chosen {
                        choice: less,
                        time: Some(time + self.reserve),
                    };
                    lower.push((*at, less));
                }
            }
            again = lower;
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Room {
        Room {
            target: 20.0,
            tolerance: 2.0,
            reserve: 0.0,
            lines: 1,
            most_lines: 3,
            density: 0.15,
            most_density: 0.0,
            margin: 1.0,
        }
    }

    fn taken(layer: f64, sparse: f64) -> Taken {
        Taken {
            controlled: true,
            layer,
            sparse,
        }
    }

    fn lines(all: &[Choice]) -> Vec<usize> {
        all.iter().map(|choice| choice.lines).collect()
    }

    /// 9 s short of an aim of 19 s: two lines take 5 s more, three 10.
    #[test]
    fn a_layer_takes_the_most_lines_that_fit() {
        let room = room();
        assert_eq!(lines(&room.plan(&[taken(10.0, 5.0); 5])), [2; 5]);
        assert_eq!(lines(&room.plan(&[taken(10.0, 4.5); 5])), [3; 5]);
        assert_eq!(lines(&room.plan(&[taken(19.5, 1.0); 5])), [1; 5]);
        // What is added counts twice in a print.
        let careful = Room {
            margin: 2.0,
            ..room
        };
        assert_eq!(lines(&careful.plan(&[taken(10.0, 4.5); 5])), [2; 5]);
        // The tower's visit is taken off.
        let beside = Room {
            reserve: 5.0,
            ..room
        };
        assert_eq!(lines(&beside.plan(&[taken(10.0, 4.5); 5])), [1; 5]);
        // Never denser than nine tenths, whatever is allowed.
        let dense = Room {
            density: 0.4,
            ..room
        };
        assert_eq!(lines(&dense.plan(&[taken(1.0, 0.5); 5])), [2; 5]);
    }

    #[test]
    fn a_choice_changes_by_a_step_from_layer_to_layer() {
        let room = room();
        let mut layers = vec![taken(30.0, 5.0)];
        layers.extend([taken(10.0, 4.5); 6]);
        layers.push(Taken::default());
        assert_eq!(lines(&room.plan(&layers)), [1, 2, 3, 3, 3, 3, 2, 1]);
        // One layer alone is not worth it, nor are two.
        let mut layers = [taken(30.0, 5.0); 6];
        layers[2] = taken(10.0, 5.0);
        layers[3] = taken(10.0, 5.0);
        assert_eq!(lines(&room.plan(&layers)), [1; 6]);
        layers[4] = taken(10.0, 5.0);
        assert_eq!(lines(&room.plan(&layers)), [1, 1, 2, 2, 2, 1]);
    }

    #[test]
    fn the_density_takes_what_the_lines_leave() {
        let room = Room {
            most_lines: 1,
            most_density: 0.5,
            ..room()
        };
        let all = room.plan(&[taken(10.0, 5.0); 9]);
        // 0.15 x (9 + 5) / 5 = 42 %.
        assert!(
            all.iter().all(|c| (c.density - 0.42).abs() < 1e-9),
            "{all:?}"
        );
        let mut layers = vec![taken(30.0, 5.0)];
        layers.extend([taken(10.0, 5.0); 5]);
        let all: Vec<i64> = (room.plan(&layers).iter())
            .map(|choice| (choice.density * 100.0).round() as i64)
            .collect();
        assert_eq!(all, [15, 20, 25, 30, 35, 40]);
    }

    /// Two lines were guessed at 5 s more and take 12: over the aim, so
    /// they are laid as they were.
    #[test]
    fn what_comes_out_too_long_is_taken_back() {
        let room = room();
        let layers = [taken(10.0, 5.0); 4];
        let mut laid = Vec::new();
        let all = room
            .choose(&layers, |again| {
                laid.push(again.to_vec());
                Ok::<_, ()>(
                    (again.iter())
                        .map(|(_, choice)| 10.0 + 12.0 * (choice.lines - 1) as f64)
                        .collect(),
                )
            })
            .unwrap();
        assert_eq!(laid.len(), 2);
        assert!(laid[1].iter().all(|(_, choice)| *choice == room.own()));
        assert!(
            all.iter()
                .all(|own| own.choice == room.own() && own.time == Some(10.0))
        );
    }

    #[test]
    fn a_line_is_guessed_from_stop_to_stop() {
        // 100 mm at 100 mm/s and 1000 mm/s2: a tenth of a second to reach it.
        assert!((stretch(100.0, 100.0, 1000.0) - 1.1).abs() < 1e-9);
        // Too short to: up and down again.
        assert!((stretch(1.0, 100.0, 1000.0) - 2.0 * 0.001f64.sqrt()).abs() < 1e-9);
        let at = |x: f64, y: f64| Point2::from_mm(x, y);
        let corner = [at(0.0, 0.0), at(50.0, 0.0), at(50.0, 50.0)];
        let straight = [at(0.0, 0.0), at(50.0, 0.0), at(100.0, 0.0)];
        assert!((along(&corner, 100.0, 1000.0) - 1.2).abs() < 1e-9);
        assert!((along(&straight, 100.0, 1000.0) - 1.1).abs() < 1e-9);
    }

    #[test]
    fn what_stands_in_the_way_is_said() {
        let said = |more: &str, filaments: &[usize], objects: usize| {
            let json = format!(
                r#"{{"consistent_layer_time": "1", "consistent_layer_time_target": "20",
                    "consistent_layer_time_infill_lines_max": "3",
                    "sparse_infill_density": "15%"{more}}}"#
            );
            let settings = Settings::from_json(&json).unwrap();
            let own = InfillSettings::from_settings(&settings).unwrap();
            asked(&settings, &[(&settings, &own)], filaments, objects).unwrap()
        };
        let hatch = r#", "sparse_infill_pattern": "crosshatch""#;
        let Asked::More { room, from } = said(hatch, &[1], 1) else {
            panic!("{:?}", said(hatch, &[1], 1));
        };
        assert_eq!((room.most_lines, room.most_density, from), (3, 0.0, 2));

        let not = |more: &str, objects: usize| match said(more, &[1], objects) {
            Asked::Not(note) => note,
            other => panic!("{other:?}"),
        };
        assert!(not(hatch, 2).contains("only with one object"));
        let Asked::Not(note) = said(hatch, &[1, 2], 1) else {
            panic!("two filaments");
        };
        assert!(note.contains("more filaments than one"));
        let of = |pattern: &str| format!(r#", "sparse_infill_pattern": "{pattern}""#);
        assert!(not(&of("line"), 1).contains(DENSITY));
        assert!(not(&of("concentric"), 1).ends_with("neither more lines nor a higher density"));
        assert!(
            not(&format!(r#"{hatch}, "infill_combination": "1""#), 1)
                .contains("infill_combination")
        );
        assert!(not(r#", "sparse_infill_density": "100%""#, 1).contains("solid"));
        assert!(not(r#", "sparse_infill_density": "0%""#, 1).contains("none"));
    }
}
