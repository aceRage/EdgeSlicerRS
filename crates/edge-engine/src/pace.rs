//! How a finished G-code file's moves are really made: how long each layer
//! takes, how fast each move is, and at what acceleration, jerk and pressure
//! advance. It is what Preview colours a print by in the views that go by
//! the printer's own planning, and the times its legend gives (GCodeViewer.cpp,
//! libvgcode Layers.cpp and ViewerImpl.cpp).

use edge_config::Settings;
use edge_time::{Limits, Stretch};

use crate::toolpath::{Feature, Move, MoveKind, Toolpath};

/// The accelerations a stretch of moves is made at, in mm/s²: a print's
/// move at one or another of them by its kind (GCodeProcessor.cpp
/// `store_move_vertex`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Accelerated {
    /// The first of the moves, as an index into [`Toolpath::moves`]; they
    /// go on to the next stretch's.
    pub first: usize,
    /// Of lines laid and of wipes.
    pub printing: f64,
    /// Of filament pulled back and given back.
    pub retracting: f64,
    pub travel: f64,
}

/// How one move is made: it starts at `entry`, speeds up to `cruise` and
/// slows down to `exit`, in mm/s. The reference cuts a move in up to three
/// for this (GCodeProcessor.cpp `actual_speed_moves`).
///
/// A mark, which goes nowhere, has the speed the nozzle passes it at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Made {
    pub entry: f32,
    pub cruise: f32,
    pub exit: f32,
    /// How much of the move is behind when `cruise` is reached and when it
    /// is left, from 0 to 1.
    pub reached: f32,
    pub slowing: f32,
    /// In mm/s.
    pub jerk: f32,
    pub pressure_advance: f32,
}

/// What some of a print's moves come to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spent {
    pub seconds: f64,
    /// How far the nozzle goes, in mm.
    pub distance: f64,
}

impl Spent {
    fn add(&mut self, seconds: f64, distance: f64) {
        self.seconds += seconds;
        self.distance += distance;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pace {
    /// Seconds from the file's first line to its last.
    pub seconds: f64,
    /// Seconds each of [`Toolpath::layers`] takes, planned as the time of
    /// the whole print is: from its layer change to the next one's, the
    /// first from where the start G-code ends and the last to the end of
    /// the file.
    pub layers: Vec<f64>,
    pub accelerations: Vec<Accelerated>,
    /// One for each of [`Toolpath::moves`].
    pub made: Vec<Made>,
    /// By the number of a [`MoveKind`]. A wait counts with the move after
    /// it, as in the reference.
    pub kinds: [Spent; 8],
    /// Of the lines laid, by the number of their [`Feature`].
    pub features: [Spent; Feature::ALL.len()],
}

/// How a move from `from` to `to` mm along `stretches`, which follow one
/// another, is made. None where there are none.
fn made(stretches: &[Stretch], from: f32, to: f32) -> Option<Made> {
    if let [one] = stretches {
        // Nearly every move: the whole of the one there is.
        if from <= 0.0 && to >= one.distance && one.distance > 0.0 {
            return Some(Made {
                entry: one.entry,
                cruise: one.cruise,
                exit: one.exit,
                reached: (one.reached / one.distance).clamp(0.0, 1.0),
                slowing: (one.slowing / one.distance).clamp(0.0, 1.0),
                ..Made::default()
            });
        }
    }
    // Part of one, or of several: an arc, cut one way by the planner and
    // another for looking at. The square of the speed goes evenly.
    let even = |a: f32, b: f32, part: f32| (a * a + (b * b - a * a) * part).max(0.0).sqrt();
    let mut out: Option<Made> = None;
    let mut before = 0.0;
    for (at, one) in stretches.iter().enumerate() {
        let (start, end) = (before, before + one.distance);
        before = end;
        let last = at + 1 == stretches.len();
        if (end <= from && !last) || (start >= to && out.is_some()) {
            continue;
        }
        let speed = |along: f32| {
            let along = along.clamp(0.0, one.distance);
            if along < one.reached {
                even(one.entry, one.cruise, along / one.reached)
            } else if along > one.slowing {
                even(
                    one.cruise,
                    one.exit,
                    (along - one.slowing) / (one.distance - one.slowing),
                )
            } else {
                one.cruise
            }
        };
        let here = (from.max(start) - start, to.min(end) - start);
        // Where in this stretch, as far as the move goes, it is fastest.
        let fastest = (
            one.reached.clamp(here.0, here.1.max(here.0)),
            one.slowing.clamp(here.0, here.1.max(here.0)),
        );
        let part = |along: f32| ((start + along - from) / (to - from).max(1e-6)).clamp(0.0, 1.0);
        let made = out.get_or_insert(Made {
            entry: speed(here.0),
            ..Made::default()
        });
        let top = speed(fastest.0).max(speed(fastest.1));
        if top > made.cruise {
            made.cruise = top;
            made.reached = part(fastest.0);
        }
        if top >= made.cruise {
            made.slowing = part(fastest.1);
        }
        made.exit = speed(here.1);
    }
    out
}

/// How far the nozzle goes in a move, and along which axes; the last is the
/// filament's.
fn along(before: Option<&Move>, step: &Move) -> (f32, [bool; 4]) {
    let from = before.map_or(step.to, |before| before.to);
    let by: [f32; 3] = std::array::from_fn(|axis| step.to[axis] - from[axis]);
    let distance = by.iter().map(|d| d * d).sum::<f32>().sqrt();
    let feeds = !matches!(step.kind, MoveKind::Travel | MoveKind::Start);
    (distance, [by[0] != 0.0, by[1] != 0.0, by[2] != 0.0, feeds])
}

/// The pace of `gcode`, which `path` was read from. None for a printer
/// whose firmware is not known, or a file that is not text.
pub fn pace(gcode: &[u8], path: &Toolpath, settings: &Settings) -> Option<Pace> {
    settings.get("gcode_flavor")?;
    let limits = Limits::from_settings(settings).ok()?;
    let text = std::str::from_utf8(gcode).ok()?;

    let (estimate, stretches) = edge_time::estimate_speeds(text, &limits, limits.own_model());
    let by_line = &estimate.by_line;
    let start = |layer: usize| {
        (path.layers.get(layer)).map_or(by_line.len(), |layer| {
            (layer.line.max(1) as usize - 1).min(by_line.len())
        })
    };
    let layers = (0..path.layers.len())
        .map(|layer| {
            let (from, to) = (start(layer), start(layer + 1));
            by_line[from..to.max(from)].iter().sum()
        })
        .collect();

    let mut out = Pace {
        seconds: estimate.seconds,
        layers,
        made: Vec::with_capacity(path.moves.len()),
        ..Pace::default()
    };
    let set = edge_time::accelerations(text, &limits);
    // How far the settings, the planned moves and the lines' times are read.
    let (mut now, mut told, mut timed) = (0, 0, 0);
    let mut first = 0;
    while let Some(line) = path.lines.get(first) {
        // The moves and marks of one line of the file.
        let count = path.lines[first..]
            .iter()
            .take_while(|at| *at == line)
            .count();
        let line = *line as usize;
        while set.get(now + 1).is_some_and(|next| next.line <= line) {
            now += 1;
        }
        let Some(set) = set.get(now) else { break };
        let accelerated = Accelerated {
            first,
            printing: set.printing,
            retracting: set.retracting,
            travel: set.travel,
        };
        if (out.accelerations.last())
            .is_none_or(|last| Accelerated { first, ..*last } != accelerated)
        {
            out.accelerations.push(accelerated);
        }
        while (stretches.get(told)).is_some_and(|stretch| (stretch.line as usize) < line) {
            told += 1;
        }
        let planned = (stretches[told..].iter())
            .take_while(|stretch| stretch.line as usize == line)
            .count();
        let planned = &stretches[told..told + planned];
        let whole: f32 = planned.iter().map(|stretch| stretch.distance).sum();
        // With the waits since the line before.
        let until = line.min(by_line.len());
        let seconds: f64 = by_line[timed.min(until)..until].iter().sum();
        timed = until;

        let moves = &path.moves[first..first + count];
        let ways: Vec<(f32, [bool; 4])> = (first..first + count)
            .map(|at| {
                along(
                    at.checked_sub(1).map(|before| &path.moves[before]),
                    &path.moves[at],
                )
            })
            .collect();
        let goes = |step: &Move| {
            !matches!(
                step.kind,
                MoveKind::Start | MoveKind::Seam | MoveKind::ToolChange
            )
        };
        let going = moves.iter().filter(|step| goes(step)).count();
        let across: f32 = (moves.iter().zip(&ways))
            .filter(|(step, _)| goes(step))
            .map(|(_, (distance, _))| distance)
            .sum();
        let mut gone = 0.0;
        for (step, (distance, axes)) in moves.iter().zip(&ways) {
            let mark = !goes(step);
            // Its share of the line, by length; of a move of the filament
            // alone there is one to a line.
            let share = match () {
                () if mark => 0.0,
                () if across > 0.0 => distance / across,
                () => 1.0 / going as f32,
            };
            let from = gone;
            gone += share;
            let speeds = if mark {
                let passing = out.made.last().map_or(0.0, |before: &Made| before.exit);
                Made {
                    entry: passing,
                    cruise: passing,
                    exit: passing,
                    slowing: 1.0,
                    ..Made::default()
                }
            } else {
                made(planned, from * whole, gone * whole).unwrap_or(Made {
                    entry: step.feedrate,
                    cruise: step.feedrate,
                    exit: step.feedrate,
                    slowing: 1.0,
                    ..Made::default()
                })
            };
            let acceleration = match step.kind {
                MoveKind::Travel | MoveKind::Start => set.travel,
                MoveKind::Retract | MoveKind::Unretract => set.retracting,
                _ => set.printing,
            };
            out.made.push(Made {
                jerk: set.jerk(acceleration, *axes) as f32,
                pressure_advance: set.pressure_advance as f32,
                ..speeds
            });
            // A line that only names a place or a tool has its time too.
            let taken = match (going, step.kind) {
                (0, MoveKind::Start) => seconds,
                (0, MoveKind::ToolChange) => seconds,
                _ => seconds * f64::from(share),
            };
            let kind = match step.kind {
                MoveKind::Start => MoveKind::Travel,
                kind => kind,
            };
            let distance = if mark { 0.0 } else { f64::from(*distance) };
            out.kinds[kind as usize].add(taken, distance);
            if kind == MoveKind::Extrude {
                out.features[step.feature as usize].add(taken, distance);
            }
        }
        first += count;
    }
    // A file that sets nothing its moves are made at has none planned.
    out.made.resize(path.moves.len(), Made::default());
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_toolpath;

    /// With next to no jerk every line ends at a stop; none at all would be a
    /// profile that does not tell it.
    fn marlin() -> Settings {
        Settings::from_json(
            r#"{"gcode_flavor": "marlin2",
                "machine_max_acceleration_extruding": ["1000"],
                "machine_max_acceleration_travel": ["2000"],
                "machine_max_acceleration_retracting": ["1500"],
                "machine_max_jerk_x": ["0.000001"],
                "machine_max_jerk_y": ["0.000001"],
                "machine_max_jerk_e": ["0.000001"]}"#,
        )
        .unwrap()
    }

    /// Each stretch stops at its end (`M400` and a wait), so its time can
    /// be told by hand: a line of 100 mm at 100 mm/s and 1000 mm/s² takes
    /// 0.1 s to speed up, 0.1 s to stop and 0.9 s between, 1.1 s.
    const FILE: &[u8] = b"M83\n\
        ;TYPE:Custom\n\
        G1 X0 Y0 Z0.2 F6000\n\
        G4 S30\n\
        G1 X100 E5\n\
        ;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\n\
        ;TYPE:Outer wall\n;WIDTH:0.42\n\
        G4 S0\n\
        G1 X0 E5\n\
        G4 S2\n\
        ;LAYER_CHANGE\n;Z:0.4\n;HEIGHT:0.2\n\
        G4 S3\n\
        M204 P500\n\
        G1 X100 E5\n\
        G1 E-1 F1800\n\
        G4 S1\n";

    #[test]
    fn a_layer_takes_from_its_change_to_the_next() {
        let path = read_toolpath(FILE);
        let pace = pace(FILE, &path, &marlin()).unwrap();
        assert_eq!(pace.layers.len(), 2);
        // Not the 30 s and the line of the start G-code.
        assert!((pace.layers[0] - (1.1 + 2.0)).abs() < 1e-3, "{pace:?}");
        // 100 mm/s reached at 500 mm/s² takes 0.2 s and 10 mm at each
        // end: 1.2 s, and the waits before and after it; the retraction of
        // 1 mm at 30 mm/s and 1500 mm/s² takes 0.02 s at each end and 0.4
        // mm at speed.
        let second = 3.0 + 1.2 + (0.04 + 0.4 / 30.0) + 1.0;
        assert!((pace.layers[1] - second).abs() < 2e-3, "{pace:?}");
        // No firmware known, no times.
        assert_eq!(super::pace(FILE, &path, &Settings::default()), None);
    }

    #[test]
    fn a_move_has_the_acceleration_set_before_it() {
        let path = read_toolpath(FILE);
        let pace = pace(FILE, &path, &marlin()).unwrap();
        let of = |printing, first| Accelerated {
            first,
            printing,
            retracting: 1500.0,
            travel: 2000.0,
        };
        let first = (path.moves.iter())
            .position(|step| step.layer == 1)
            .unwrap();
        assert_eq!(pace.accelerations, [of(1000.0, 0), of(500.0, first)]);
    }

    #[test]
    fn a_move_is_as_fast_as_it_gets() {
        let path = read_toolpath(FILE);
        let pace = pace(FILE, &path, &marlin()).unwrap();
        assert_eq!(pace.made.len(), path.moves.len());
        let of = |wanted: MoveKind, layer: u32| {
            (path.moves.iter())
                .position(|step| step.kind == wanted && step.layer == layer)
                .map(|at| pace.made[at])
                .unwrap()
        };
        // 100 mm at 100 mm/s and 1000 mm/s²: 5 mm to get there and to stop.
        let wall = of(MoveKind::Extrude, 0);
        let near = |a: f32, b: f64| assert!((f64::from(a) - b).abs() < 1e-3, "{a} for {b}");
        for (value, wanted) in [
            (wall.entry, 0.0),
            (wall.cruise, 100.0),
            (wall.exit, 0.0),
            (wall.reached, 0.05),
            (wall.slowing, 0.95),
        ] {
            near(value, wanted);
        }
        // At 500 mm/s² twice as far.
        near(of(MoveKind::Extrude, 1).reached, 0.1);
        near(of(MoveKind::Retract, 1).cruise, 30.0);
    }

    #[test]
    fn the_time_goes_to_what_is_done_in_it() {
        let path = read_toolpath(FILE);
        let pace = pace(FILE, &path, &marlin()).unwrap();
        let near = |a: f64, b: f64| assert!((a - b).abs() < 2e-3, "{a} for {b}");
        // A wait goes to the move after it, as in the reference: the 30 s
        // and the line of the start G-code to "Custom", the 2 + 3 s between
        // the walls to the second.
        let walls = pace.features[Feature::OuterWall as usize];
        near(pace.features[Feature::Custom as usize].seconds, 30.0 + 1.1);
        near(walls.seconds, 1.1 + 2.0 + 3.0 + 1.2);
        near(walls.distance, 200.0);
        let retraction = pace.kinds[MoveKind::Retract as usize];
        near(retraction.seconds, 0.04 + 0.4 / 30.0);
        near(retraction.distance, 0.0);
        // All but the last wait, which no move comes after.
        let all: f64 = pace.kinds.iter().map(|spent| spent.seconds).sum();
        near(all, pace.seconds - 1.0);
        let lines = pace.kinds[MoveKind::Extrude as usize];
        near(lines.distance, 300.0);
        // What it feeds.
        let fed = &path.fed;
        assert_eq!(fed.lines[&(1, Feature::OuterWall)], 10.0);
        assert_eq!([fed.retracted, fed.unretracted], [1.0, 0.0]);
    }

    #[test]
    fn an_arc_cut_another_way_keeps_its_speeds() {
        // Half a turn of 10 mm across, which the planner cuts its own way:
        // it speeds up over the first of the short moves and slows down over
        // the last.
        let file = b"M83\nG1 X0 Y0 F6000\nG1 X1 E1\nG4 P1\nG1 X0 E1\nG4 P1\n\
            ;TYPE:Outer wall\n;WIDTH:0.4\n;HEIGHT:0.2\n\
            G2 X10 Y0 I5 J0 E2 F1200\nG4 P1\n";
        let path = read_toolpath(file);
        let pace = pace(file, &path, &marlin()).unwrap();
        let arc: Vec<Made> = (path.lines.iter().zip(&pace.made))
            .filter(|(line, _)| **line == 10)
            .map(|(_, made)| *made)
            .collect();
        assert!(arc.len() > 20, "{}", arc.len());
        assert!(arc[0].entry < 1e-3, "{:?}", arc[0]);
        assert!(arc[arc.len() - 1].exit < 0.5, "{:?}", arc[arc.len() - 1]);
        // Each goes on as fast as the one before it ended, and the middle
        // is at the 20 mm/s asked for or as fast as so tight a bend lets it.
        for pair in arc.windows(2) {
            assert!((pair[0].exit - pair[1].entry).abs() < 0.2, "{pair:?}");
        }
        let top = arc.iter().map(|made| made.cruise).fold(0.0, f32::max);
        assert!(top > 5.0 && top <= 20.001, "{top}");
        assert!(arc.iter().all(|made| made.reached <= made.slowing));
    }
}
