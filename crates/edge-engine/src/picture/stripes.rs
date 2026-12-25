//! Walls that show a picture by how wide they are (`wm`, "Layer stripes"):
//! each layer's walls stay whole, in the filament whose turn it is, and the
//! outer one is wider where the picture has more of that filament in it and
//! narrower where it has less. Seen from the side the layers mix
//! (ImageRowWalls.cpp `image_row_stripe_wall_entity`, ImageFill.cpp
//! `image_fill_stripe_width_factor`).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::{Point2, scaled};

use super::lay::{Run, Sample};
use super::paint::{Wanted, lab};
use super::params::Rgb;

/// So many steps from a wall's own width to its widest, and to its narrowest.
const STEPS: i32 = 8;
/// More mixes than this are not looked through.
const MOST: u128 = 200_000;

/// Every mix of a row's filaments, in even shares of a whole, with what it
/// looks like (ColorSolver.cpp, by sentientstardust, AGPL-3.0:
/// `build_color_solver_candidates`).
#[derive(Debug)]
pub(crate) struct Mixes {
    filaments: Vec<usize>,
    all: Vec<([f32; 3], Vec<f32>)>,
    /// How much of each filament a colour has, for those asked for before.
    known: Mutex<BTreeMap<[u8; 3], Arc<Vec<f32>>>>,
}

impl Mixes {
    pub(crate) fn new(filaments: &[(usize, Rgb)]) -> Self {
        let count = filaments.len();
        let mut parts: u8 = match count {
            0..=4 => 40,
            5 => 24,
            6 => 20,
            _ => 12,
        };
        while parts > 4 && ways(count, parts) > MOST {
            parts /= 2;
        }
        let bytes: Vec<[u8; 3]> = (filaments.iter())
            .map(|(_, rgb)| rgb.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect();
        let mut all = Vec::new();
        let mut own = vec![0; count];
        shared_out(&mut own, 0, parts, &mut |own| {
            let mut of = own.iter().enumerate().filter(|(_, part)| **part > 0);
            let looks = match (of.next(), of.next()) {
                (Some((only, _)), None) => filaments[only].1,
                _ => {
                    let of: Vec<([u8; 3], usize)> = (bytes.iter().zip(own))
                        .map(|(colour, part)| (*colour, usize::from(*part)))
                        .collect();
                    edge_config::mixed::blended(&of).map(|part| f32::from(part) / 255.0)
                }
            };
            let shares = own.iter().map(|part| f32::from(*part) / f32::from(parts));
            all.push((lab(looks), shares.collect()));
        });
        Self {
            filaments: filaments.iter().map(|(own, _)| *own).collect(),
            all,
            known: Mutex::default(),
        }
    }

    /// How much of each filament makes a colour: of the two mixes nearest it,
    /// each the more the nearer it is.
    fn shares(&self, colour: Rgb) -> Vec<f32> {
        let wanted = Wanted::new(colour);
        let mut best: [Option<(f32, &Vec<f32>)>; 2] = [None, None];
        for (looks, shares) in &self.all {
            let off = wanted.off(*looks);
            if best[0].is_none_or(|(least, _)| off < least) {
                best = [Some((off, shares)), best[0]];
            } else if best[1].is_none_or(|(least, _)| off < least) {
                best[1] = Some((off, shares));
            }
        }
        match best {
            [Some((off, one)), Some((other, two))] if off > 1e-12 => {
                let near = [off, other].map(|off| 1.0 / off.max(1e-12));
                let sum = near[0] + near[1];
                (one.iter().zip(two))
                    .map(|(a, b)| ((a * near[0] + b * near[1]) / sum).clamp(0.0, 1.0))
                    .collect()
            }
            [Some((_, one)), _] => one.clone(),
            _ => Vec::new(),
        }
    }

    /// How much wider, in steps, a wall in `filament` is where the picture has
    /// a colour: as it is with an even share of it, widest with twice that, and
    /// narrowest with none. None for a filament that is not one of the row's.
    /// Colours are told apart in 32 steps a channel and taken in the middle of
    /// theirs, where the reference takes the first of each it comes to.
    pub(crate) fn step(&self, colour: Rgb, filament: usize) -> Option<i32> {
        let at = self.filaments.iter().position(|own| *own == filament)?;
        let key = colour.map(|part| (part.clamp(0.0, 1.0) * 31.0).round() as u8);
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        let shares = known
            .entry(key)
            .or_insert_with(|| Arc::new(self.shares(key.map(|part| f32::from(part) / 31.0))));
        let much = (shares.get(at)? * self.filaments.len() as f32 * 0.5).min(1.0);
        Some(((2.0 * much - 1.0) * STEPS as f32).round() as i32)
    }
}

/// In how many ways so many parts go to `count` filaments.
fn ways(count: usize, parts: u8) -> u128 {
    let others = count.saturating_sub(1) as u128;
    (1..=u128::from(parts)).fold(1u128, |ways, part| {
        (ways.saturating_mul(others + part)) / part
    })
}

/// Goes through them all, first those without the first filament.
fn shared_out(own: &mut [u8], at: usize, left: u8, found: &mut impl FnMut(&[u8])) {
    if at + 1 >= own.len() {
        if let Some(last) = own.last_mut() {
            *last = left;
            found(own);
        }
        return;
    }
    for part in 0..=left {
        own[at] = part;
        shared_out(own, at + 1, left - part, found);
    }
    own[at] = 0;
}

/// Where along a wall it is how much wider, in steps (as the filament of a
/// [`Run`], from [`STEPS`] below): stretches shorter than `shortest` go to the
/// neighbour nearer in width.
pub(crate) fn stretches(samples: &[Sample], steps: &[i32], shortest: f32) -> Vec<(Run, i32)> {
    let mut all: Vec<(Run, i32)> = Vec::new();
    let joined = |all: &mut Vec<(Run, i32)>| {
        all.dedup_by(|(next, step), (before, own)| {
            let same = step == own;
            if same {
                before.to = next.to;
            }
            same
        });
    };
    for (sample, step) in samples.iter().zip(steps) {
        let run = Run {
            from: sample.along,
            to: sample.along,
            filament: 0,
        };
        all.push((run, *step));
    }
    joined(&mut all);
    while all.len() > 1 {
        let mut worst: Option<(usize, f32)> = None;
        for (at, (run, _)) in all.iter().enumerate() {
            let long = run.to - run.from;
            if long < worst.map_or(shortest, |(_, least)| least) {
                worst = Some((at, long));
            }
        }
        let Some((worst, _)) = worst else {
            break;
        };
        let to = |other: usize| (all[other].1 - all[worst].1).abs();
        let into = match worst {
            0 => 1,
            _ if worst + 1 == all.len() || to(worst - 1) <= to(worst + 1) => worst - 1,
            _ => worst + 1,
        };
        let (gone, _) = all[worst];
        let kept = &mut all[into].0;
        kept.from = kept.from.min(gone.from);
        kept.to = kept.to.max(gone.to);
        all.remove(worst);
        joined(&mut all);
    }
    all
}

/// Lays the pieces of a wall so many steps wider each, a step being `depth` of
/// the width by [`STEPS`]: out from the inner edge, which stays where it is,
/// so that the wall behind it is met as before. Each begins where the one
/// before ends. Material is on the left of the lines.
pub(crate) fn widened(pieces: Vec<(i32, Vec<ExtrusionPath>)>, depth: f32) -> Vec<ExtrusionPath> {
    let mut laid: Vec<ExtrusionPath> = Vec::new();
    for (step, lines) in pieces {
        let wider = 1.0 + f64::from(depth) * f64::from(step) / f64::from(STEPS);
        for mut line in lines {
            let flow = (step != 0 && line.role == Role::ExternalPerimeter)
                .then(|| line.flow.with_width(line.flow.width * wider).ok())
                .flatten()
                .filter(|flow| flow.mm3_per_mm() > 1e-3 * flow.height);
            if let Some(flow) = flow {
                line.points = moved_out(&line.points, 0.5 * (flow.width - line.flow.width));
                line.flow = flow;
            }
            if let (Some(end), Some(begin)) = (
                laid.last().and_then(|before| before.points.last()),
                line.points.first_mut(),
            ) {
                *begin = *end;
            }
            line.in_turn = !laid.is_empty();
            laid.push(line);
        }
    }
    laid
}

/// A line moved so many mm to its right, each corner along the middle of the
/// ways its two sides face.
fn moved_out(points: &[Point2], by: f64) -> Vec<Point2> {
    let faces = |a: Point2, b: Point2| {
        let along = [b.x - a.x, b.y - a.y].map(|by| by as f64);
        let long = along[0].hypot(along[1]).max(1.0);
        [along[1] / long, -along[0] / long]
    };
    (0..points.len())
        .map(|at| {
            let mut way = [0.0; 2];
            for two in [
                at.checked_sub(1).map(|before| (before, at)),
                Some((at, at + 1)),
            ] {
                if let Some((Some(a), Some(b))) = two.map(|(a, b)| (points.get(a), points.get(b))) {
                    let own = faces(*a, *b);
                    way = [way[0] + own[0], way[1] + own[1]];
                }
            }
            let long = way[0].hypot(way[1]);
            if long < 1e-6 {
                return points[at];
            }
            Point2 {
                x: points[at].x + scaled(way[0] / long * by),
                y: points[at].y + scaled(way[1] / long * by),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use edge_extrusion::Flow;

    use super::*;

    const WHITE: Rgb = [1.0; 3];
    const RED: Rgb = [0.88, 0.13, 0.13];
    const BLUE: Rgb = [0.13, 0.13, 0.88];
    const YELLOW: Rgb = [0.94, 0.88, 0.0];

    fn four() -> Mixes {
        Mixes::new(&[(1, WHITE), (2, RED), (3, BLUE), (4, YELLOW)])
    }

    #[test]
    fn a_wall_is_widest_in_its_own_colour_and_narrowest_where_there_is_none() {
        let mixes = four();
        // Every way to share 40 parts among four.
        assert_eq!(mixes.all.len(), 12341);
        for (filament, colour) in [(1, WHITE), (2, RED), (3, BLUE), (4, YELLOW)] {
            for other in 1..=4 {
                // A step off for what 32 steps a channel make of the colour.
                let step = mixes.step(colour, other).unwrap();
                let right = match other == filament {
                    true => step == STEPS,
                    false => step <= 1 - STEPS,
                };
                assert!(right, "{filament} {other}: {step}");
            }
        }
        assert_eq!(mixes.step(RED, 5), None);
        // Half of each of two is as wide as it gets already, with four.
        let pink = [0.93, 0.5, 0.45];
        let steps: Vec<i32> = (1..=4).filter_map(|own| mixes.step(pink, own)).collect();
        assert!(steps[0] > 0 && steps[1] > 0 && steps[2] < 0, "{steps:?}");
    }

    #[test]
    fn many_filaments_are_not_mixed_too_finely() {
        let many: Vec<(usize, Rgb)> = (1..=16)
            .map(|own| (own, [own as f32 / 16.0, 0.5, 0.25]))
            .collect();
        let mixes = Mixes::new(&many);
        assert!(mixes.all.len() as u128 <= MOST);
        assert!(mixes.step([0.5, 0.5, 0.25], 8).is_some());
    }

    #[test]
    fn short_stretches_go_to_the_neighbour_nearer_in_width() {
        let row = |steps: &[i32]| {
            let samples: Vec<Sample> = (0..steps.len())
                .map(|at| Sample {
                    at: [at as f64, 0.0],
                    along: at as f32,
                    colour: None,
                })
                .collect();
            (stretches(&samples, steps, 1.5).into_iter())
                .map(|(run, step)| (run.from, run.to, step))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(&[2; 5]), [(0.0, 4.0, 2)]);
        assert_eq!(row(&[0, 0, 0, 5, 8, 8, 8]), [(0.0, 2.0, 0), (3.0, 6.0, 8)]);
        // One between two alike leaves them one.
        assert_eq!(row(&[4, 4, 4, -8, 4, 4, 4]), [(0.0, 6.0, 4)]);
    }

    #[test]
    fn a_wider_wall_keeps_its_inner_edge_and_stays_one_line() {
        let line = |from: f64, to: f64| ExtrusionPath {
            points: vec![Point2::from_mm(from, 0.0), Point2::from_mm(to, 0.0)],
            role: Role::ExternalPerimeter,
            flow: Flow::new(0.42, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        };
        // Material on the left: outwards is down.
        let laid = widened(
            vec![
                (STEPS, vec![line(0.0, 5.0)]),
                (0, vec![line(5.0, 10.0)]),
                (-STEPS, vec![line(10.0, 15.0)]),
            ],
            0.4,
        );
        let ends: Vec<[f64; 2]> = (laid.iter())
            .map(|line| edge_geom::unscaled(line.points[1].y))
            .zip(laid.iter().map(|line| line.flow.width))
            .map(|(y, width)| [y, width])
            .collect();
        for ([y, width], wanted) in ends.into_iter().zip([0.588, 0.42, 0.252]) {
            assert!((width - wanted).abs() < 1e-6, "{width}");
            assert!((y + width / 2.0 - 0.21).abs() < 1e-5, "{y} {width}");
        }
        for two in laid.windows(2) {
            assert_eq!(two[0].points.last(), two[1].points.first());
        }
        assert_eq!(
            laid.iter().map(|line| line.in_turn).collect::<Vec<_>>(),
            [false, true, true]
        );
    }
}
