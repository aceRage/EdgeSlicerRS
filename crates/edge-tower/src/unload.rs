//! A filament put away over the prime tower, and the next one taken up, on a
//! printer of one nozzle that rams (`enable_filament_ramming`): WipeTower2.cpp
//! `toolchange_Unload` and `toolchange_Load`.

use edge_config::{ConfigError, Settings};
use edge_extrusion::{ExtrusionPath, Flow, Role, SwapMove};
use edge_geom::Point2;

use crate::WT_EPSILON;

/// How long each figure of `filament_ramming_parameters` lasts, in seconds.
pub(crate) const RAM_STEP: f64 = 0.25;
/// Between two rows of a ram, in mm a second.
const TURN_SPEED: f64 = 120.0;
/// Drawn back first, whatever the tube's length, in mm.
const FIRST_DRAW: f64 = 15.0;
/// No faster than this while filament goes up and down the tube, in mm a
/// second, unless a stamp comes back.
const RIDE_LIMIT: f64 = 50.0;

/// What swapping filaments over the tower takes of the printer and of each
/// filament.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swapping {
    /// From the nozzle to the middle of the cooling tube, and its length
    /// (`cooling_tube_retraction`, `cooling_tube_length`).
    pub tube: (f64, f64),
    /// How far up a filament is parked (`parking_pos_retraction`), and how
    /// much more than that is loaded (`extra_loading_move`).
    pub parking: f64,
    pub extra: f64,
    /// Prusa's MK4 with an MMU, named by `printer_notes`: it rams colder,
    /// and its filament sensor is not to be watched meanwhile.
    pub mmu3: bool,
    pub travel_speed: f64,
    /// By filament, in the settings' order.
    pub filaments: Vec<Swapped>,
}

/// How one filament is put away and taken up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swapped {
    /// How fast it is rammed, in mm³ a second, a quarter of a second each,
    /// and how far apart the rows are, in ramming lines
    /// (`filament_ramming_parameters`).
    pub ram: Vec<f64>,
    pub row_step: f64,
    /// `filament_unloading_speed_start`, `filament_unloading_speed`.
    pub unloading: (f64, f64),
    /// `filament_loading_speed_start`, `filament_loading_speed`.
    pub loading: (f64, f64),
    /// `filament_toolchange_delay`.
    pub delay: f64,
    /// `filament_cooling_moves`, and the speeds of the first and the last.
    pub cooling_moves: usize,
    pub cooling: (f64, f64),
    /// `filament_stamping_distance`, `filament_stamping_loading_speed`.
    pub stamping: (f64, f64),
}

impl Swapped {
    /// What it lays being rammed, in mm³.
    pub(crate) fn volume(&self) -> f64 {
        RAM_STEP * self.ram.iter().sum::<f64>()
    }
}

/// Where a filament is put away: the ram's box in the tower's own frame, and
/// what it lays.
pub(crate) struct Site<'a> {
    /// The ends of its rows, and the middle of the first.
    pub(crate) left: f64,
    pub(crate) right: f64,
    pub(crate) y: f64,
    /// A line's width, and a ramming line's flow.
    pub(crate) line: f64,
    pub(crate) flow: Flow,
    /// Between two rows, and without `wipe_tower_extra_spacing`.
    pub(crate) pitch: f64,
    pub(crate) spacing: f64,
    /// Laid first with this flow for the ram to end on, in mm; 0 for none.
    pub(crate) lead: f64,
    pub(crate) lead_flow: Flow,
    pub(crate) at: &'a dyn Fn(f64, f64) -> Point2,
}

/// A filament put away.
pub(crate) struct Unloaded {
    pub(crate) lines: Vec<ExtrusionPath>,
    pub(crate) moves: Vec<SwapMove>,
    /// Where the ram ended, the new rows' middle there, and whether the next
    /// row goes to the right.
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) rightward: bool,
}

impl Swapping {
    /// The printer's and the filaments' settings, for `count` filaments.
    pub(crate) fn from_settings(settings: &Settings, count: usize) -> Result<Self, ConfigError> {
        // Some printers give a speed for each nozzle; the first is this one's.
        let one = |key: &str, or: f64| -> Result<f64, ConfigError> {
            let all = settings.floats(key)?.unwrap_or_default();
            Ok(all.first().copied().flatten().unwrap_or(or))
        };
        let list = |key: &str, or: f64| -> Result<Vec<f64>, ConfigError> {
            let all = settings.floats(key)?.unwrap_or_default();
            Ok((0..count)
                .map(|filament| {
                    // A list too short gives its first (`get_at`).
                    (all.get(filament).or(all.first()).copied().flatten()).unwrap_or(or)
                })
                .collect())
        };
        let (unload_start, unload) = (
            list("filament_unloading_speed_start", 100.0)?,
            list("filament_unloading_speed", 90.0)?,
        );
        let (load_start, load) = (
            list("filament_loading_speed_start", 3.0)?,
            list("filament_loading_speed", 28.0)?,
        );
        let delay = list("filament_toolchange_delay", 0.0)?;
        let moves = list("filament_cooling_moves", 4.0)?;
        let (initial, last) = (
            list("filament_cooling_initial_speed", 2.2)?,
            list("filament_cooling_final_speed", 3.4)?,
        );
        let (stamp, stamp_speed) = (
            list("filament_stamping_distance", 0.0)?,
            list("filament_stamping_loading_speed", 0.0)?,
        );
        let filaments = (0..count)
            .map(|filament| {
                let (row_step, ram) = ram_figures(settings, filament)?;
                Ok(Swapped {
                    ram,
                    row_step,
                    unloading: (unload_start[filament], unload[filament]),
                    loading: (load_start[filament], load[filament]),
                    delay: delay[filament],
                    cooling_moves: moves[filament].max(0.0) as usize,
                    cooling: (initial[filament], last[filament]),
                    stamping: (stamp[filament], stamp_speed[filament]),
                })
            })
            .collect::<Result<_, ConfigError>>()?;
        let notes = (settings.text("printer_notes").unwrap_or("")).to_ascii_uppercase();
        Ok(Self {
            tube: (
                one("cooling_tube_retraction", 91.5)?,
                one("cooling_tube_length", 5.0)?,
            ),
            parking: one("parking_pos_retraction", 92.0)?,
            extra: one("extra_loading_move", -2.0)?,
            mmu3: notes.contains("PRINTER_MODEL_MK4") && notes.contains("MMU"),
            travel_speed: one("travel_speed", 120.0)?,
            filaments,
        })
    }

    fn filament(&self, filament: usize) -> Option<&Swapped> {
        self.filaments.get(filament).or(self.filaments.first())
    }

    /// The same with nothing pushed out before a filament is put away.
    pub(crate) fn without_rams(&self) -> Self {
        let mut own = self.clone();
        for filament in &mut own.filaments {
            filament.ram.clear();
        }
        own
    }

    /// `filament` rammed out at `site`, drawn up the tube, cooled there and
    /// parked (`toolchange_Unload`).
    pub(crate) fn unload(&self, filament: usize, site: &Site<'_>) -> Unloaded {
        let own = self.filament(filament).cloned().unwrap_or_default();
        let (left, right) = (site.left, site.right);
        let (mut x, mut y, mut rightward) = (left, site.y, true);
        let (mut lines, mut moves) = (Vec::new(), Vec::new());
        let mut row = vec![(site.at)(x, y)];
        let row_of = |points: Vec<Point2>| ExtrusionPath {
            points,
            role: Role::PrimeTower,
            flow: site.flow,
            in_turn: false,
            part: 0,
        };
        let area = site.flow.mm3_per_mm();
        if self.mmu3 {
            moves.push(SwapMove::Cool(20.0));
        } else {
            moves.push(SwapMove::Advance(true));
        }
        let mut room = right - left;
        if site.lead > 0.0 {
            // As fast as the ram begins: the reference lays it at whatever
            // speed the filament was last pushed down at.
            let speed = own.ram.first().map_or(TURN_SPEED, |flow| flow / area);
            x += site.lead;
            room -= site.lead;
            row.push((site.at)(x, y));
            lines.push(ExtrusionPath {
                flow: site.lead_flow,
                ..row_of(std::mem::replace(&mut row, vec![(site.at)(x, y)]))
            });
            moves.push(SwapMove::Lay((site.at)(x, y), site.lead_flow, speed));
        }
        if self.mmu3 {
            moves.extend([SwapMove::Watch(false), SwapMove::Wait(1.5)]);
        }
        for flow in own.ram.iter().filter(|flow| **flow > 0.0) {
            let speed = flow / area;
            let mut left_over = speed * RAM_STEP;
            while left_over > WT_EPSILON {
                let stretch = left_over.min(room);
                x += if rightward { stretch } else { -stretch };
                row.push((site.at)(x, y));
                moves.push(SwapMove::Lay((site.at)(x, y), site.flow, speed));
                left_over -= stretch;
                room -= stretch;
                if room < WT_EPSILON {
                    lines.push(row_of(std::mem::take(&mut row)));
                    y += site.pitch;
                    rightward = !rightward;
                    room = right - left;
                    row.push((site.at)(x, y));
                    moves.push(SwapMove::Go((site.at)(x, y), Some(TURN_SPEED)));
                }
            }
        }
        if row.len() >= 2 {
            lines.push(row_of(row));
        }
        if lines.is_empty() {
            // Nothing to ram, but put away from here all the same.
            lines.push(row_of(vec![(site.at)(x, y); 2]));
        }
        self.draw_up(&own, &mut moves);
        self.cool(&own, site, (x, y), &mut moves);
        // Parked from the end of the cooling tube.
        if own.delay > 0.0 {
            moves.push(SwapMove::Wait(own.delay));
        }
        let (middle, length) = self.tube;
        push(
            &mut moves,
            length / 2.0 - self.parking + middle,
            2000.0 / 60.0,
        );
        moves.push(SwapMove::Advance(false));
        y += (site.spacing - site.line) / 2.0;
        Unloaded {
            lines,
            moves,
            x,
            y,
            rightward,
        }
    }

    /// Out of the nozzle into the cooling tube, slower and slower.
    fn draw_up(&self, own: &Swapped, moves: &mut Vec<SwapMove>) {
        let (middle, length) = self.tube;
        if middle == 0.0 && length == 0.0 {
            return;
        }
        let rest = middle + length / 2.0 - FIRST_DRAW;
        push(moves, -FIRST_DRAW, own.unloading.0);
        for (share, speed) in [(0.7, 1.0), (0.2, 0.5), (0.1, 0.3)] {
            push(moves, -share * rest, speed * own.unloading.1);
        }
    }

    /// Up and down the cooling tube, stamped on the melt in between, with
    /// the new filament's temperature set.
    fn cool(&self, own: &Swapped, site: &Site<'_>, (x, y): (f64, f64), moves: &mut Vec<SwapMove>) {
        let (_, length) = self.tube;
        let count = own.cooling_moves;
        let cools = count > 0 && length != 0.0;
        // Rammed cold, the printer heats up only for the last move.
        if !(self.mmu3 && cools) {
            moves.push(SwapMove::Heat(self.mmu3));
        }
        if !cools {
            return;
        }
        if self.mmu3 {
            moves.push(SwapMove::Advance(true));
        }
        let mut ride = Ride {
            moves,
            at: site.at,
            x,
            y: y + site.pitch,
        };
        ride.go(x);
        let far = if site.right - x > x - site.left {
            site.right
        } else {
            site.left
        };
        let (first, last) = own.cooling;
        let faster = (last - first) / (2.0 * count as f64 - 1.0);
        let (stamp, stamp_speed) = own.stamping;
        for turn in 0..count {
            // The reference divides by a stamp's speed of 0.
            if turn > 0 && stamp != 0.0 && stamp_speed > 0.0 {
                // No farther than 20 mm from the nozzle.
                let near = (x + 20.0 * (far - x).signum()).clamp(site.left, site.right);
                let whole = stamp + length / 2.0;
                if whole > 5.0 {
                    let from = ride.x;
                    ride.load(near, whole - 5.0, stamp_speed, 200.0);
                    ride.load(from, 5.0, stamp_speed, self.travel_speed);
                    ride.go(from);
                } else {
                    ride.there_and_back(near, whole, stamp_speed, self.travel_speed);
                }
                push(ride.moves, -whole, own.unloading.1);
            }
            if turn + 1 == count && self.mmu3 {
                ride.moves.push(SwapMove::Heat(true));
            }
            let speed = first + faster * 2.0 * turn as f64;
            ride.load(far, length, speed, RIDE_LIMIT);
            ride.load(x, -length, speed + faster, RIDE_LIMIT);
        }
    }

    /// `filament` pushed down from where it was parked, the nozzle going
    /// from `x` to the far side and back so that nothing gathers in one
    /// place (`toolchange_Load`). `left` and `right` are the tower's sides.
    pub(crate) fn load(
        &self,
        filament: usize,
        (left, right): (f64, f64),
        line: f64,
        (x, y): (f64, f64),
        at: &dyn Fn(f64, f64) -> Point2,
    ) -> Vec<SwapMove> {
        let mut moves = Vec::new();
        if self.mmu3 {
            moves.push(SwapMove::Watch(true));
        }
        let Some(own) =
            (self.filament(filament)).filter(|_| self.parking != 0.0 || self.extra != 0.0)
        else {
            return moves;
        };
        let (left, right) = (left + 0.75 * line, right - 0.75 * line);
        let far = if x - left < right - x { right } else { left };
        let whole = self.parking + self.extra;
        push(&mut moves, 0.2 * whole, own.loading.0);
        let mut ride = Ride {
            moves: &mut moves,
            at,
            x,
            y,
        };
        ride.load(far, 0.7 * whole, own.loading.1, RIDE_LIMIT);
        ride.load(x, 0.1 * whole, 0.1 * own.loading.1, RIDE_LIMIT);
        ride.go(x);
        moves
    }
}

/// `filament` mm at `speed`; nothing for none.
fn push(moves: &mut Vec<SwapMove>, filament: f64, speed: f64) {
    if filament != 0.0 {
        moves.push(SwapMove::Push(filament, speed));
    }
}

/// The nozzle going along a row while filament goes up and down the tube.
struct Ride<'a> {
    moves: &'a mut Vec<SwapMove>,
    at: &'a dyn Fn(f64, f64) -> Point2,
    x: f64,
    y: f64,
}

impl Ride<'_> {
    /// To `x` on the row, where the nozzle is not there yet.
    fn go(&mut self, x: f64) {
        let to = (self.at)(x, self.y);
        let there = self.moves.iter().rev().find_map(|step| match step {
            SwapMove::Lay(at, ..) | SwapMove::Go(at, _) | SwapMove::Ride(at, ..) => Some(*at),
            _ => None,
        });
        if there != Some(to) {
            self.moves.push(SwapMove::Go(to, None));
        }
        self.x = x;
    }

    /// `load_move_x_advanced`: `filament` mm at `speed` on the way to
    /// `far`, or as far as gets there no faster than `most`.
    fn load(&mut self, far: f64, filament: f64, speed: f64, most: f64) {
        let seconds = (filament / speed).abs();
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let whole = (far - self.x).abs();
        let (reach, along) = if whole / seconds > most {
            (most * seconds, most)
        } else {
            (whole, whole / seconds)
        };
        self.x += if far > self.x { reach } else { -reach };
        let to = (self.at)(self.x, self.y);
        self.moves.push(if reach > WT_EPSILON {
            SwapMove::Ride(to, filament, along)
        } else {
            SwapMove::Push(filament, speed.abs())
        });
    }

    /// `load_move_x_advanced_there_and_back`: `filament` mm at `speed`, the
    /// nozzle at `along`, as many times to `far` and back as that takes.
    fn there_and_back(&mut self, far: f64, filament: f64, speed: f64, along: f64) {
        let from = self.x;
        let reach = (far - from).abs();
        let way = along * (filament / speed).abs();
        if reach <= WT_EPSILON || way <= WT_EPSILON {
            push(self.moves, filament, speed);
            return;
        }
        let times = (way / (2.0 * reach) + 1.0).floor();
        let turn = from + (far - from).signum() * way / (2.0 * times);
        for _ in 0..times as usize {
            for x in [turn, from] {
                let to = (self.at)(x, self.y);
                self.moves
                    .push(SwapMove::Ride(to, filament / (2.0 * times), along));
            }
        }
    }
}

/// A filament's `filament_ramming_parameters`: the line's width and the
/// rows' step in percent, then the speeds in mm³ a second, up to the bar
/// the shape of the app's curve follows. The step as a share, and the
/// speeds.
fn ram_figures(settings: &Settings, filament: usize) -> Result<(f64, Vec<f64>), ConfigError> {
    const KEY: &str = "filament_ramming_parameters";
    let all = (settings.texts(KEY))
        .filter(|all| !all.is_empty())
        .or_else(|| edge_config::reference_defaults().texts(KEY))
        .unwrap_or_default();
    let Some(own) = all.get(filament).or(all.first()) else {
        return Ok((1.0, Vec::new()));
    };
    let figures = (own.trim_matches('"').split('|').next().unwrap_or_default())
        .split_whitespace()
        .map(|figure| {
            figure.parse::<f64>().map_err(|_| ConfigError::BadValue {
                key: KEY.to_owned(),
                found: own.clone(),
                expected: "numbers",
            })
        })
        .collect::<Result<Vec<f64>, _>>()?;
    let step = figures.get(1).copied().unwrap_or(100.0) / 100.0;
    Ok((step, figures.into_iter().skip(2).collect()))
}

#[cfg(test)]
mod tests {
    use edge_geom::unscaled;

    use super::*;

    /// The moves as the reference writes them: x, filament and feedrate.
    fn written(moves: &[SwapMove]) -> Vec<String> {
        let x = |at: &Point2| format!("X{:.3}", unscaled(at.x));
        let feed = |speed: f64| format!("F{:.0}", speed * 60.0);
        moves
            .iter()
            .map(|step| match step {
                SwapMove::Lay(at, _, speed) => format!("lay {} {}", x(at), feed(*speed)),
                SwapMove::Go(at, _) => format!("go {} Y{:.3}", x(at), unscaled(at.y)),
                SwapMove::Ride(at, e, speed) => format!("{} E{e:.4} {}", x(at), feed(*speed)),
                SwapMove::Push(e, speed) => format!("E{e:.4} {}", feed(*speed)),
                other => format!("{other:?}"),
            })
            .collect()
    }

    /// One change of a Centauri Carbon plate with ramming on: the ram of
    /// the profile's filament ends at X40.444, its rows go from X17.776 to
    /// X44.776.
    fn unloaded(swapping: &Swapping) -> Unloaded {
        let flow = Flow::new(0.6, 0.2, 0.4).unwrap();
        let mut swapping = swapping.clone();
        swapping.filaments[0].ram = vec![(40.444 - 17.776) / RAM_STEP * flow.mm3_per_mm()];
        swapping.unload(
            0,
            &Site {
                left: 17.776,
                right: 44.776,
                y: 156.202,
                line: 0.5,
                flow,
                pitch: 0.6,
                spacing: 0.6,
                lead: 0.0,
                lead_flow: flow,
                at: &|x, y| Point2::from_mm(x, y),
            },
        )
    }

    /// With no ram the filament is put away from where the ram would have
    /// begun, and nothing is laid.
    #[test]
    fn a_filament_is_put_away_without_its_ram() {
        let mut one = defaults();
        assert!(!one.filaments[0].ram.is_empty());
        one = one.without_rams();
        let out = one.unload(
            0,
            &Site {
                left: 17.776,
                right: 44.776,
                y: 156.202,
                line: 0.5,
                flow: Flow::new(0.6, 0.2, 0.4).unwrap(),
                pitch: 0.6,
                spacing: 0.6,
                lead: 0.0,
                lead_flow: Flow::new(0.6, 0.2, 0.4).unwrap(),
                at: &|x, y| Point2::from_mm(x, y),
            },
        );
        let moves = written(&out.moves);
        assert!(moves.iter().all(|step| !step.starts_with("lay")));
        assert_eq!(
            moves[1..8],
            [
                "E-15.0000 F6000",
                "E-55.3000 F5400",
                "E-15.8000 F2700",
                "E-7.9000 F1620",
                "Heat(false)",
                "go X17.776 Y156.802",
                "X44.776 E5.0000 F713",
            ]
        );
        assert_eq!(out.lines[0].points[0], Point2::from_mm(17.776, 156.202));
    }

    fn defaults() -> Swapping {
        Swapping::from_settings(edge_config::reference_defaults(), 1).unwrap()
    }

    #[test]
    fn a_filament_is_put_away_as_the_reference_does() {
        let out = unloaded(&defaults());
        assert_eq!(
            written(&out.moves),
            [
                "Advance(true)",
                "lay X40.444 F5440",
                "E-15.0000 F6000",
                "E-55.3000 F5400",
                "E-15.8000 F2700",
                "E-7.9000 F1620",
                "Heat(false)",
                "go X40.444 Y156.802",
                "X17.776 E5.0000 F598",
                "X40.444 E-5.0000 F645",
                "X17.776 E5.0000 F692",
                "X40.444 E-5.0000 F738",
                "X17.776 E5.0000 F785",
                "X40.444 E-5.0000 F832",
                "X17.776 E5.0000 F878",
                "X40.444 E-5.0000 F925",
                "E2.0000 F2000",
                "Advance(false)",
            ]
        );
    }

    #[test]
    fn the_next_is_pushed_down_on_the_way_across_and_back() {
        let load = |swapping: &Swapping| {
            let from = (40.444, 156.752);
            let at = |x, y| Point2::from_mm(x, y);
            written(&swapping.load(0, (17.276, 45.276), 0.5, from, &at))
        };
        let mut own = defaults();
        (own.parking, own.extra) = (90.0, -2.0);
        assert_eq!(
            load(&own),
            [
                "E17.6000 F180",
                "X17.651 E61.6000 F622",
                "X40.444 E8.8000 F435"
            ]
        );
        // Parked in the nozzle, there is nothing to push down.
        (own.parking, own.extra) = (0.0, 0.0);
        assert!(load(&own).is_empty());
    }

    #[test]
    fn a_stamp_goes_down_before_every_cooling_move_but_the_first() {
        let mut own = defaults();
        let plain = unloaded(&own).moves.len();
        own.filaments[0].cooling_moves = 2;
        own.filaments[0].stamping = (45.0, 29.0);
        let moves = written(&unloaded(&own).moves);
        // 47.5 mm: 42.5 on the way out, 5 on the way back, and up again.
        assert!(
            moves.windows(3).any(|some| some
                == [
                    "X20.444 E42.5000 F819",
                    "X40.444 E5.0000 F6960",
                    "E-47.5000 F5400"
                ]),
            "{moves:#?}"
        );
        // A stamp at no speed is none.
        own.filaments[0].cooling_moves = 4;
        own.filaments[0].stamping = (45.0, 0.0);
        assert_eq!(unloaded(&own).moves.len(), plain);
    }

    #[test]
    fn a_mk4_with_an_mmu_rams_cold_and_is_heated_for_the_last_move() {
        let mut own = defaults();
        own.mmu3 = true;
        let moves = written(&unloaded(&own).moves);
        assert_eq!(moves[..3], ["Cool(20.0)", "Watch(false)", "Wait(1.5)"]);
        let heat = moves.iter().position(|step| step == "Heat(true)").unwrap();
        assert!(moves[heat + 1].starts_with("X17.776 E5.0000"), "{moves:#?}");
        assert!(moves[heat + 2].starts_with("X40.444 E-5.0000"));
        assert_eq!(moves.iter().filter(|step| step.contains("Heat")).count(), 1);
    }

    #[test]
    fn a_printer_s_speed_may_be_a_list() {
        let json = r#"{"travel_speed": ["300", "200"], "cooling_tube_length": "10"}"#;
        let own = Swapping::from_settings(&Settings::from_json(json).unwrap(), 1).unwrap();
        assert_eq!((own.travel_speed, own.tube.1), (300.0, 10.0));
    }

    #[test]
    fn a_ram_s_figures_stop_at_the_bar() {
        let read = |text: &str| {
            let json = format!(r#"{{"filament_ramming_parameters": ["{text}"]}}"#);
            ram_figures(&Settings::from_json(&json).unwrap(), 0)
        };
        assert_eq!(
            read("120 140 6.6 6.8| 0.05 6.6 0.45").unwrap(),
            (1.4, vec![6.6, 6.8])
        );
        assert!(read("120 100 fast").is_err());
        let own = Swapped {
            ram: vec![6.6, 6.8],
            ..Swapped::default()
        };
        assert!((own.volume() - 3.35).abs() < 1e-12);
    }
}
