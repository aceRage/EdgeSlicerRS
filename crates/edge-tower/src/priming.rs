//! Every filament of the print pushed out along the front of the bed
//! before the first layer (`single_extruder_multi_material_priming`), each
//! on lines of its own (WipeTower2.cpp `prime`).

use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::Point2;

use crate::{PI, Rammed, TowerError, TowerSettings, WT_EPSILON, Wipe, next_feed, unload};
use edge_extrusion::Flow;

/// The widest a filament's lines are, in mm.
const WIDEST: f64 = 60.0;
/// What every filament but the last lays, in mm³.
const VOLUME: f64 = 20.0;
/// How deep the lines may go into the bed, in mm.
const DEEPEST: f64 = 100.0;

/// One filament primed.
#[derive(Clone, Debug)]
pub struct Primed {
    /// The filament, counting from 0.
    pub filament: usize,
    /// How it is laid, from where its lines start.
    pub wipe: Wipe,
    /// How it is rammed and put away after, where it is; none for the
    /// last, which stays in the nozzle.
    pub ram: Option<Rammed>,
}

/// Where the first filament's lines start on a bed of these corners, for
/// `count` filaments `width` mm wide each: at the front left corner, or on
/// a round bed on the chord at its front that they fit on.
fn corner(bed: &[[f64; 2]], count: usize, width: f64, line: f64) -> (f64, f64) {
    let edge = |axis: usize, most: bool| {
        let all = bed.iter().map(|corner| corner[axis]);
        if most {
            all.fold(f64::NEG_INFINITY, f64::max)
        } else {
            all.fold(f64::INFINITY, f64::min)
        }
    };
    let (left, front) = (edge(0, false), edge(1, false));
    let (right, back) = (edge(0, true), edge(1, true));
    let across = right - left;
    let middle = ((left + right) / 2.0, (front + back) / 2.0);
    let square = |value: f64| value * value;
    // As the reference tells a round bed: more corners than four, each
    // about as far from the middle.
    let round = bed.len() != 4
        && bed.iter().all(|corner| {
            let off = square(corner[0] - middle.0) + square(corner[1] - middle.1);
            (off - square(across / 2.0)).abs() <= square(across / 10.0)
        });
    if round {
        // Round the bed's own middle, which the reference takes to be the
        // origin.
        let half = count as f64 * width / 2.0;
        let deep = (square(across / 2.0) - square(1.05 * half)).max(0.0).sqrt();
        return (middle.0 - half, middle.1 - deep);
    }
    // A bed of any other shape is taken by the origin, as there.
    let (left, front) = if bed.len() == 4 {
        (left, front)
    } else {
        (0.0, 0.0)
    };
    (left + 0.02 * across, front + 0.01 + line / 2.0)
}

/// The filaments of `order` primed one after another on a first layer
/// `height` mm thick, on a bed of the corners `bed`. The last of them is
/// the one the print starts with. They lie on the bed, so they are laid as
/// the tower's first layer is, at that layer's speed and in rows that touch:
/// the reference means to and does not, since no layer is planned yet when
/// it asks which it is on (`is_first_layer`).
///
/// Of nozzles of several sizes each lays lines and rows of its own width,
/// as in the tower's blocks (WipeTower2.cpp `tool_line_width`), and half
/// of its own line in from the bed's edge, where the reference takes half
/// the smallest's.
pub fn priming(
    settings: &TowerSettings,
    order: &[usize],
    height: f64,
    bed: &[[f64; 2]],
) -> Result<Vec<Primed>, TowerError> {
    if order.len() < 2 || bed.len() < 3 {
        return Ok(Vec::new());
    }
    let across = {
        let all = || bed.iter().map(|corner| corner[0]);
        all().fold(f64::NEG_INFINITY, f64::max) - all().fold(f64::INFINITY, f64::min)
    };
    let width = (0.9 * across / order.len() as f64).min(WIDEST);
    let per_mm = |width: f64| height * (width - height * (1.0 - PI / 4.0));
    let at = Point2::from_mm;
    let start = |filament: usize| corner(bed, order.len(), width, settings.line_of(filament));
    let mut primed = Vec::with_capacity(order.len());
    for (index, &filament) in order.iter().enumerate() {
        let line = settings.line_of(filament);
        let flow = Flow::new(line, height, settings.nozzle_of(filament))?;
        let wipe_flow = flow.with_spacing(flow.spacing * settings.extra_flow)?;
        let step = line * settings.row_step(true);
        let row = line * settings.extra_flow;
        let (first, front) = start(filament);
        let left = first + index as f64 * width;
        let right = left + width;
        let last = index + 1 == order.len();
        let mut wipe = Wipe::new(at(left, front), wipe_flow);
        if let Some(swapping) = &settings.swapping {
            wipe.load = swapping.load(filament, (left, right), line, (left, front), &at);
        }
        let volume = match index.checked_sub(1) {
            Some(before) if last => settings.wipe_volume(order[before], filament),
            _ => VOLUME,
        };
        let mut owed = volume / per_mm(line) / settings.extra_flow;
        let (mut x, mut y, mut rightward) = (left, front, true);
        let target = settings.wipe_target(true);
        let mut feed = 0.33 * target;
        for row_index in 0.. {
            if row_index != 0 {
                feed = next_feed(feed, target);
            }
            let speed = f64::from(feed) / 60.0;
            let end = if rightward {
                right - line / 2.0
            } else {
                left + line / 2.0
            };
            owed -= (end - x).abs();
            x = end;
            wipe.lay(at(x, y), speed);
            if y + 1e-4 > front + DEEPEST - 0.5 * row || owed < 1e-3 {
                break;
            }
            y += step;
            wipe.lay(at(x, y), speed);
            rightward = !rightward;
        }
        let ram = (settings.ramming.get(filament).copied().flatten()).filter(|_| !last);
        let ram = match ram {
            Some(ram) => {
                // Behind the lines it has just laid; the nozzle then waits
                // where the next one's start.
                let wide = line * settings.ram_ratio(Some(filament));
                let spacing = wide * settings.ram_step(Some(filament));
                let site = unload::Site {
                    left: left + line,
                    right: right - line,
                    y: y + line + spacing * settings.extra_spacing / 2.0,
                    line,
                    flow: Flow::new(wide, height, settings.nozzle_of(filament))?,
                    pitch: spacing * settings.extra_spacing,
                    spacing,
                    lead: 0.0,
                    lead_flow: flow,
                    at: &at,
                };
                let (lines, moves) = match &settings.swapping {
                    Some(swapping) => {
                        let out = swapping.unload(filament, &site);
                        (out.lines, out.moves)
                    }
                    None => (rammed(&site, ram.volume / per_mm(wide)), Vec::new()),
                };
                Some(Rammed {
                    lines,
                    speed: ram.flow / per_mm(wide),
                    moves,
                    park: at(right, start(order[index + 1]).1),
                })
            }
            None => None,
        };
        primed.push(Primed {
            filament,
            wipe,
            ram,
        });
    }
    Ok(primed)
}

/// `length` mm of a ram's line from side to side.
fn rammed(site: &unload::Site<'_>, mut length: f64) -> Vec<ExtrusionPath> {
    let mut lines = Vec::new();
    let (mut y, mut rightward) = (site.y, true);
    while length > WT_EPSILON {
        let stretch = length.min(site.right - site.left);
        let (from, to) = match rightward {
            true => (site.left, site.left + stretch),
            false => (site.right, site.right - stretch),
        };
        lines.push(ExtrusionPath {
            points: vec![(site.at)(from, y), (site.at)(to, y)],
            role: Role::PrimeTower,
            flow: site.flow,
            in_turn: false,
            part: 0,
        });
        length -= stretch;
        y += site.pitch;
        rightward = !rightward;
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Ramming, Swapped, Swapping};
    use edge_extrusion::{SwapMove, TowerStroke};
    use edge_geom::unscaled;

    fn mm(at: Point2) -> (f64, f64) {
        let round = |value: f64| (value * 1000.0).round() / 1000.0;
        (round(unscaled(at.x)), round(unscaled(at.y)))
    }

    fn ends(wipe: &Wipe) -> Vec<(f64, f64)> {
        (wipe.strokes.iter())
            .filter_map(|stroke| match stroke {
                TowerStroke::Lay(to, _) => Some(mm(*to)),
                _ => None,
            })
            .collect()
    }

    /// A Snapmaker U1's bed.
    const U1: [[f64; 2]; 4] = [[0.5, 1.0], [270.5, 1.0], [270.5, 271.0], [0.5, 271.0]];

    #[test]
    fn filaments_are_primed_side_by_side_as_the_reference_does() {
        // Its own file for three filaments on a U1, the first layer 0.25,
        // but for the rows, which are as close as a first layer's.
        let settings = TowerSettings {
            extra_spacing: 1.2,
            first_layer_speed: 50.0,
            ..TowerSettings::default()
        };
        let primed = priming(&settings, &[1, 2, 0], 0.25, &U1).unwrap();
        let starts: Vec<_> = (primed.iter())
            .map(|one| (one.filament, mm(one.wipe.start)))
            .collect();
        assert_eq!(
            starts,
            [(1, (5.9, 1.26)), (2, (65.9, 1.26)), (0, (125.9, 1.26))]
        );
        // To and fro in four rows, the last filament in seven, for the
        // whole of a change's purge.
        assert_eq!(
            ends(&primed[0].wipe),
            [
                (65.65, 1.26),
                (65.65, 1.76),
                (6.15, 1.76),
                (6.15, 2.26),
                (65.65, 2.26),
                (65.65, 2.76),
                (6.15, 2.76),
            ]
        );
        assert_eq!(ends(&primed[2].wipe).last(), Some(&(185.65, 4.26)));
        // No faster than the first layer.
        let speeds = (primed[2].wipe.strokes.iter()).filter_map(|stroke| match stroke {
            TowerStroke::Lay(_, speed) => Some(*speed),
            _ => None,
        });
        assert!(speeds.fold(0.0, f64::max) <= 50.0);
        assert!(primed.iter().all(|one| one.ram.is_none()));
        // One filament has nothing to be primed for.
        assert!(priming(&settings, &[0], 0.25, &U1).unwrap().is_empty());
    }

    /// A 0.2 mm nozzle beside a 0.4 on a U1: each lays lines of its own
    /// width, and as much plastic.
    #[test]
    fn each_nozzle_primes_at_its_own_width() {
        let ramming = Ramming {
            volume: 10.0,
            flow: 5.0,
        };
        let settings = TowerSettings {
            nozzle_diameter: 0.2,
            filament_nozzles: vec![0.4, 0.2],
            ramming: vec![Some(ramming); 2],
            ram_widths: vec![1.0; 2],
            prime_volume: VOLUME,
            ..TowerSettings::default()
        };
        for order in [[1, 0], [0, 1]] {
            let primed = priming(&settings, &order, 0.12, &U1).unwrap();
            for one in &primed {
                let wide = [0.5, 0.25][one.filament];
                assert!((one.wipe.flow.width - wide).abs() < 1e-9);
                assert_eq!(mm(one.wipe.start).1, 1.01 + wide / 2.0);
                let mut at = mm(one.wipe.start);
                let mut long = 0.0;
                for to in ends(&one.wipe) {
                    long += f64::hypot(to.0 - at.0, to.1 - at.1);
                    at = to;
                }
                // Whole rows, so up to one more than asked.
                let laid = long * one.wipe.flow.mm3_per_mm();
                assert!((19.9..23.0).contains(&laid), "{laid}");
            }
            let ram = primed[0].ram.as_ref().unwrap();
            assert!((ram.lines[0].flow.width - [0.5, 0.25][order[0]]).abs() < 1e-9);
            assert_eq!(mm(ram.park), mm(primed[1].wipe.start));
        }
    }

    #[test]
    fn many_filaments_share_the_beds_width() {
        let order: Vec<usize> = (0..8).collect();
        let primed = priming(&TowerSettings::default(), &order, 0.2, &U1).unwrap();
        let (x, _) = mm(primed[1].wipe.start);
        assert!((x - (5.9 + 0.9 * 270.0 / 8.0)).abs() < 2e-3, "{x}");
        let most = (primed.iter().flat_map(|one| ends(&one.wipe)))
            .map(|(x, _)| x)
            .fold(0.0, f64::max);
        assert!(most < 270.5, "{most}");
    }

    #[test]
    fn a_round_bed_has_them_on_a_chord_at_its_front() {
        for middle in [[0.0, 0.0], [100.0, 100.0]] {
            let bed: Vec<[f64; 2]> = (0..72)
                .map(|step| f64::from(step) * PI / 36.0)
                .map(|turn| {
                    [
                        middle[0] + 100.0 * turn.cos(),
                        middle[1] + 100.0 * turn.sin(),
                    ]
                })
                .collect();
            let primed = priming(&TowerSettings::default(), &[1, 0], 0.2, &bed).unwrap();
            for at in primed.iter().flat_map(|one| ends(&one.wipe)) {
                let off = f64::hypot(at.0 - middle[0], at.1 - middle[1]);
                assert!(off < 100.0, "{at:?}");
            }
            let (x, y) = mm(primed[0].wipe.start);
            assert_eq!(x, middle[0] - 60.0);
            assert!((y - (middle[1] - 6031.0_f64.sqrt())).abs() < 1e-2, "{y}");
        }
    }

    #[test]
    fn a_filament_is_rammed_behind_its_own_lines() {
        // As on an Artillery Sidewinder X4 Pro: the ram's first line starts
        // at 5.3 x 2.56, and the nozzle then goes to the next one's start.
        let bed = [[0.0, 0.0], [240.0, 0.0], [240.0, 250.0], [0.0, 250.0]];
        let own = Swapped {
            loading: (3.0, 28.0),
            ram: vec![6.6, 6.8],
            row_step: 1.0,
            ..Swapped::default()
        };
        let settings = TowerSettings {
            single_nozzle: true,
            ram_widths: vec![1.2, 1.2],
            ramming: vec![
                Some(Ramming {
                    volume: 3.35,
                    flow: 6.7
                });
                2
            ],
            swapping: Some(Swapping {
                parking: 92.0,
                extra: -2.0,
                travel_speed: 200.0,
                filaments: vec![own.clone(), own],
                ..Swapping::default()
            }),
            ..TowerSettings::default()
        };
        let primed = priming(&settings, &[1, 0], 0.2, &bed).unwrap();
        let ram = primed[0].ram.as_ref().unwrap();
        assert_eq!(mm(ram.lines[0].points[0]), (5.3, 2.56));
        assert_eq!(mm(ram.park), mm(primed[1].wipe.start));
        assert!(!ram.moves.is_empty());
        // The last one stays in the nozzle; both are pushed down first.
        assert!(primed[1].ram.is_none());
        for one in &primed {
            let pushed: f64 = (one.wipe.load.iter())
                .map(|step| match step {
                    SwapMove::Push(filament, _) | SwapMove::Ride(_, filament, _) => *filament,
                    _ => 0.0,
                })
                .sum();
            assert!((pushed - 90.0).abs() < 1e-6, "{pushed}");
        }
    }

    #[test]
    fn a_tool_of_its_own_is_rammed_from_side_to_side() {
        let settings = TowerSettings {
            ramming: vec![
                Some(Ramming {
                    volume: 30.0,
                    flow: 10.0
                });
                2
            ],
            ..TowerSettings::default()
        };
        let primed = priming(&settings, &[1, 0], 0.2, &U1).unwrap();
        let ram = primed[0].ram.as_ref().unwrap();
        let length: f64 = (ram.lines.iter())
            .map(|line| {
                f64::hypot(
                    unscaled(line.points[1].x - line.points[0].x),
                    unscaled(line.points[1].y - line.points[0].y),
                )
            })
            .sum();
        let laid = length * ram.lines[0].flow.mm3_per_mm();
        assert!((laid - 30.0).abs() < 1e-2, "{laid}");
        assert!(ram.lines.len() > 1 && ram.moves.is_empty());
    }
}
