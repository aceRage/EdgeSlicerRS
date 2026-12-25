//! The brim shared out among the filaments by the wall each stretch of it
//! lies nearest (`brim_filament_source` "nearest_wall"), so that a brim
//! matches what it touches on a print in several filaments.
//!
//! After the reference's BrimFilament.cpp and WallSampleIndex.cpp (the
//! "chameleon brim"): the first layer's walls are sampled every 0.8 mm,
//! each brim line is sampled as finely and each sample goes to the
//! filament its three nearest wall samples weigh for most, by the inverse
//! square of their distance; runs shorter than 2 mm join the run before,
//! and a line is cut into four runs at most.
//!
//! Two differences, on purpose. A line whose samples all go to one
//! filament stays a loop, laid from wherever is nearest as any brim loop
//! is; the reference keeps it a loop only when that filament is its
//! object's own and otherwise lays it as an open line from its first
//! point, which is only how its code happens to fall out. And the brim
//! here is one for the plate, not one per object, so an object with no
//! wall of its own on the first layer (its first layer all support) does
//! not keep its brim in its own filament: its brim goes, like the rest,
//! to the nearest wall there is.

use std::collections::{BTreeMap, HashMap};

use edge_extrusion::{ExtrusionLoop, ExtrusionPath};
use edge_geom::{Coord, Point2, scaled, unscaled};

/// How the reference's vote is weighed (BrimFilament.hpp `BrimVoteParams`
/// as the brim uses it).
const NEAREST: usize = 3;
const TIE_SCORE: f64 = 0.30;
const TIE_DISTANCE_MM: f64 = 0.3;
const SAMPLE_MM: f64 = 0.8;
const CELL_MM: f64 = 2.0;

/// How a line is cut where the filament it is given changes along it.
#[derive(Clone, Copy, Debug)]
pub struct Cutting {
    /// A shorter run, in mm, goes with the one before it.
    pub shortest: f64,
    /// A line is cut into so many runs at most.
    pub most: usize,
    /// Whether the last run of a closed line and its first are one where
    /// they are in one filament.
    pub round: bool,
}

const BRIM: Cutting = Cutting {
    shortest: 2.0,
    most: 4,
    round: false,
};

#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Point2,
    filament: usize,
    object: usize,
}

/// The first layer's walls, sampled along their length for the vote.
#[derive(Debug, Default)]
pub struct WallSamples {
    cells: HashMap<(i64, i64), Vec<Sample>>,
    count: usize,
    /// Each object's first-layer area, which settles a tie between two
    /// filaments for the one whose nearest wall is on the larger object.
    areas: Vec<f64>,
}

fn cell_of(at: Point2) -> (i64, i64) {
    let cell = scaled(CELL_MM) as f64;
    (
        (at.x as f64 / cell).floor() as i64,
        (at.y as f64 / cell).floor() as i64,
    )
}

/// `points` with a point added every `SAMPLE_MM` along each of its edges,
/// every one of its own points kept (WallSampleIndex.cpp `add_polyline`,
/// BrimFilament.cpp `build_chain`).
fn resampled(points: &[Point2]) -> Vec<Point2> {
    let mut chain = Vec::with_capacity(points.len());
    let step = scaled(SAMPLE_MM) as f64;
    for pair in points.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        chain.push(from);
        let (dx, dy) = ((to.x - from.x) as f64, (to.y - from.y) as f64);
        let length = dx.hypot(dy);
        let mut along = step;
        while along < length {
            let share = along / length;
            chain.push(Point2 {
                x: (from.x as f64 + dx * share).round() as Coord,
                y: (from.y as f64 + dy * share).round() as Coord,
            });
            along += step;
        }
    }
    if let Some(last) = points.last() {
        chain.push(*last);
    }
    chain
}

impl WallSamples {
    /// With the first-layer area of each object, by its number.
    pub fn new(areas: Vec<f64>) -> Self {
        Self {
            areas,
            ..Self::default()
        }
    }

    /// A wall of `object`'s, closed, laid in `filament`.
    pub fn add_wall(&mut self, points: &[Point2], filament: usize, object: usize) {
        let Some(first) = points.first() else {
            return;
        };
        let mut closed = points.to_vec();
        closed.push(*first);
        self.add_line(&closed, filament, object);
    }

    /// An open stretch of wall of `object`'s, laid in `filament`.
    pub fn add_line(&mut self, points: &[Point2], filament: usize, object: usize) {
        for at in resampled(points) {
            self.cells.entry(cell_of(at)).or_default().push(Sample {
                at,
                filament,
                object,
            });
            self.count += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The filament of the one sample nearest `at` and its distance
    /// squared, the lower filament of two as near.
    pub fn nearest_one(&self, at: Point2) -> Option<(usize, f64)> {
        let nearest = self.nearest(at, 1);
        nearest
            .first()
            .map(|(sample, distance)| (sample.filament, *distance))
    }

    /// The `most` samples nearest `at`, nearest first, ties by filament
    /// and then object (WallSampleIndex.cpp `knn`): rings of cells round
    /// `at`'s, until no cell further out can hold a nearer one.
    fn nearest(&self, at: Point2, most: usize) -> Vec<(Sample, f64)> {
        let mut found: Vec<(Sample, f64)> = Vec::new();
        if self.count == 0 {
            return found;
        }
        let cell = scaled(CELL_MM) as f64;
        let (cx, cy) = cell_of(at);
        let (px, py) = (at.x as f64, at.y as f64);
        let take = |x: i64, y: i64, found: &mut Vec<(Sample, f64)>| {
            if let Some(samples) = self.cells.get(&(x, y)) {
                for sample in samples {
                    let (dx, dy) = (sample.at.x as f64 - px, sample.at.y as f64 - py);
                    found.push((*sample, dx * dx + dy * dy));
                }
            }
        };
        let order = |a: &(Sample, f64), b: &(Sample, f64)| {
            a.1.total_cmp(&b.1)
                .then(a.0.filament.cmp(&b.0.filament))
                .then(a.0.object.cmp(&b.0.object))
        };
        take(cx, cy, &mut found);
        let wanted = most.min(self.count);
        let mut radius = 0;
        loop {
            if found.len() >= wanted {
                found.sort_by(order);
                let kth = found[wanted - 1].1;
                let (x0, x1) = ((cx - radius) as f64 * cell, (cx + radius + 1) as f64 * cell);
                let (y0, y1) = ((cy - radius) as f64 * cell, (cy + radius + 1) as f64 * cell);
                let next = (px - x0).min(x1 - px).min(py - y0).min(y1 - py);
                if found.len() >= self.count || next * next > kth {
                    break;
                }
            }
            radius += 1;
            for x in cx - radius..=cx + radius {
                take(x, cy - radius, &mut found);
                take(x, cy + radius, &mut found);
            }
            for y in cy - radius + 1..cy + radius {
                take(cx - radius, y, &mut found);
                take(cx + radius, y, &mut found);
            }
        }
        found.sort_by(order);
        found.truncate(most);
        found
    }

    /// The filament the brim at `at` is laid in (BrimFilament.cpp
    /// `brim_vote`): the most weight by the inverse square of distance,
    /// and where the two heaviest come near each other (within 30 % of
    /// weight, or their nearest walls within 0.3 mm of the same
    /// distance), the one whose nearest wall is on the larger object, and
    /// then the lower filament. None when there are no walls.
    pub fn vote(&self, at: Point2) -> Option<usize> {
        let nearest = self.nearest(at, NEAREST);
        let floor = {
            let hundredth = scaled(0.01) as f64;
            hundredth * hundredth
        };
        // By filament: weight, nearest distance squared, and the object
        // of the nearest.
        let mut by: BTreeMap<usize, (f64, f64, usize)> = BTreeMap::new();
        for (sample, distance) in &nearest {
            let entry = by
                .entry(sample.filament)
                .or_insert((0.0, f64::INFINITY, sample.object));
            entry.0 += 1.0 / distance.max(floor);
            if *distance < entry.1 {
                (entry.1, entry.2) = (*distance, sample.object);
            }
        }
        let mut heaviest: Option<(usize, (f64, f64, usize))> = None;
        for (filament, weighed) in &by {
            if heaviest.is_none_or(|(_, best)| weighed.0 > best.0) {
                heaviest = Some((*filament, *weighed));
            }
        }
        let (winner, won) = heaviest?;
        let mut next: Option<(usize, (f64, f64, usize))> = None;
        for (filament, weighed) in by.iter().filter(|(filament, _)| **filament != winner) {
            if next.is_none_or(|(_, best)| weighed.0 > best.0) {
                next = Some((*filament, *weighed));
            }
        }
        let Some((runner, ran)) = next else {
            return Some(winner);
        };
        let tie = ran.0 >= won.0 * (1.0 - TIE_SCORE)
            || (won.1.sqrt() - ran.1.sqrt()).abs() < scaled(TIE_DISTANCE_MM) as f64;
        if !tie {
            return Some(winner);
        }
        let area = |object: usize| self.areas.get(object).copied().unwrap_or(0.0);
        let (won_area, ran_area) = (area(won.2), area(ran.2));
        Some(if won_area > ran_area {
            winner
        } else if ran_area > won_area {
            runner
        } else {
            winner.min(runner)
        })
    }
}

/// One stretch of a brim line in one filament.
struct Run {
    filament: usize,
    points: Vec<Point2>,
}

fn length_mm(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            unscaled(1) * ((pair[1].x - pair[0].x) as f64).hypot((pair[1].y - pair[0].y) as f64)
        })
        .sum()
}

/// Runs shorter than the shortest kept go into the run before them, the
/// first into the one after (BrimFilament.cpp `absorb_short_runs`).
fn absorb_short(runs: &mut Vec<Run>, shortest: f64) {
    while runs.len() > 1 {
        let Some(short) = runs
            .iter()
            .position(|run| length_mm(&run.points) < shortest)
        else {
            return;
        };
        let taken = runs.remove(short);
        if short == 0 {
            runs[0].points.splice(0..0, taken.points);
        } else {
            runs[short - 1].points.extend(taken.points);
        }
    }
}

/// While there are too many runs, the shortest goes into the longer of
/// the runs either side of it, the one before where they are as long
/// (BrimFilament.cpp `guard_max_runs`).
fn at_most(runs: &mut Vec<Run>, most: usize) {
    join(runs);
    while runs.len() > most.max(1) {
        let lengths: Vec<f64> = runs.iter().map(|run| length_mm(&run.points)).collect();
        let mut short = 0;
        for (at, length) in lengths.iter().enumerate() {
            if *length < lengths[short] {
                short = at;
            }
        }
        let into_next = match (short > 0, short + 1 < runs.len()) {
            (true, true) => lengths[short + 1] > lengths[short - 1],
            (_, has_next) => has_next,
        };
        let taken = runs.remove(short);
        if into_next {
            runs[short].points.splice(0..0, taken.points);
        } else {
            runs[short - 1].points.extend(taken.points);
        }
        join(runs);
    }
}

/// Joins runs that follow one another in the same filament, as is left
/// where the one between them was taken in. The reference counts them apart
/// (`guard_max_runs`), so that on a long line there and back over a surface
/// whole stretches go to the filament at its end to come down to the most
/// there may be.
fn join(runs: &mut Vec<Run>) {
    runs.dedup_by(|next, run| {
        let same = next.filament == run.filament;
        if same {
            run.points.append(&mut next.points);
        }
        same
    });
}

/// A line, `closed` or open, cut where what `filament` says of its points
/// changes, the runs sharing their ends (BrimFilament.cpp
/// `split_polyline_core`): sampled every 0.8 mm, each run with the filament
/// it is laid in. None where `filament` cannot say.
pub fn cut_line(
    line: &[Point2],
    closed: bool,
    cutting: &Cutting,
    filament: impl Fn(Point2) -> Option<usize>,
) -> Option<Vec<(usize, Vec<Point2>)>> {
    let mut points = line.to_vec();
    if closed {
        points.push(*line.first()?);
    }
    if points.len() < 2 || length_mm(&points) <= 0.0 {
        return Some(vec![(filament(*line.first()?)?, line.to_vec())]);
    }
    let mut runs: Vec<Run> = Vec::new();
    for at in resampled(&points) {
        let filament = filament(at)?;
        match runs.last_mut() {
            Some(run) if run.filament == filament => run.points.push(at),
            _ => runs.push(Run {
                filament,
                points: vec![at],
            }),
        }
    }
    let over_the_seam = cutting.round
        && closed
        && runs.len() >= 2
        && runs.first().map(|run| run.filament) == runs.last().map(|run| run.filament);
    if over_the_seam && let Some(last) = runs.pop() {
        runs[0].points.splice(0..0, last.points);
    }
    absorb_short(&mut runs, cutting.shortest);
    at_most(&mut runs, cutting.most);
    for at in 1..runs.len() {
        let end = *runs[at - 1].points.last()?;
        runs[at].points.insert(0, end);
    }
    if over_the_seam {
        let end = match runs.as_slice() {
            [one] => *one.points.first()?,
            more => *more.last()?.points.last()?,
        };
        let one = runs.len() == 1;
        let first = &mut runs[0].points;
        if !one {
            first.insert(0, end);
        } else if first.last() != Some(&end) {
            first.push(end);
        }
    }
    Some(
        (runs.into_iter())
            .map(|run| (run.filament, run.points))
            .collect(),
    )
}

/// One piece of the brim and the filament that lays it.
#[derive(Clone, Debug)]
pub enum BrimPiece {
    /// A whole loop.
    Whole(ExtrusionLoop),
    /// A stretch of one, laid as an open line.
    Stretch(ExtrusionPath),
}

impl BrimPiece {
    /// How the line is laid.
    pub fn flow(&self) -> edge_extrusion::Flow {
        match self {
            Self::Whole(line) => line.flow,
            Self::Stretch(line) => line.flow,
        }
    }
}

/// The brim's loops shared out among the filaments by the nearest wall,
/// in their order, each with its filament. With no walls to go by, None.
pub fn share_brim(
    brim: &[ExtrusionLoop],
    samples: &WallSamples,
) -> Option<Vec<(usize, BrimPiece)>> {
    if samples.is_empty() {
        return None;
    }
    let mut pieces = Vec::with_capacity(brim.len());
    for line in brim {
        let vote = |at| samples.vote(at);
        let Some(runs) = cut_line(&line.polygon.points, true, &BRIM, vote) else {
            continue;
        };
        if let [(filament, _)] = runs.as_slice() {
            pieces.push((*filament, BrimPiece::Whole(line.clone())));
            continue;
        }
        for (filament, points) in runs {
            pieces.push((
                filament,
                BrimPiece::Stretch(ExtrusionPath {
                    points,
                    role: line.role,
                    flow: line.flow,
                    in_turn: false,
                    part: 0,
                }),
            ));
        }
    }
    Some(pieces)
}

#[cfg(test)]
mod tests {
    use edge_extrusion::{Flow, Role};
    use edge_geom::Polygon;

    use super::*;

    fn square(x: f64, y: f64, side: f64) -> Vec<Point2> {
        [(x, y), (x + side, y), (x + side, y + side), (x, y + side)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec()
    }

    fn brim_loop(points: Vec<Point2>) -> ExtrusionLoop {
        ExtrusionLoop {
            starts: None,
            polygon: Polygon { points },
            role: Role::Brim,
            is_hole: false,
            depth: 0,
            flow: Flow::new(0.5, 0.2, 0.4).unwrap(),
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            brick: Default::default(),
        }
    }

    #[test]
    fn the_nearest_walls_say_which_filament() {
        // Two parts side by side, one in each filament.
        let mut samples = WallSamples::new(vec![100.0, 100.0]);
        samples.add_wall(&square(0.0, 0.0, 10.0), 0, 0);
        samples.add_wall(&square(10.0, 0.0, 10.0), 1, 1);
        assert_eq!(samples.vote(Point2::from_mm(-1.0, 5.0)), Some(0));
        assert_eq!(samples.vote(Point2::from_mm(21.0, 5.0)), Some(1));
        // Midway, the two weigh the same: the lower filament.
        assert_eq!(samples.vote(Point2::from_mm(10.0, -1.0)), Some(0));
        // Or the larger object's, where they tie.
        let mut larger = WallSamples::new(vec![100.0, 200.0]);
        larger.add_wall(&square(0.0, 0.0, 10.0), 0, 0);
        larger.add_wall(&square(10.0, 0.0, 10.0), 1, 1);
        assert_eq!(larger.vote(Point2::from_mm(10.0, -1.0)), Some(1));
        assert_eq!(WallSamples::default().vote(Point2::from_mm(0.0, 0.0)), None);
    }

    #[test]
    fn a_brim_round_two_filaments_is_cut_between_them() {
        let mut samples = WallSamples::new(vec![100.0, 100.0]);
        samples.add_wall(&square(0.0, 0.0, 10.0), 0, 0);
        samples.add_wall(&square(10.0, 0.0, 10.0), 1, 1);
        // A brim loop round both, and one round a part of one filament
        // standing alone further off.
        let round_both = brim_loop(square(-0.5, -0.5, 21.0));
        let mut far = WallSamples::new(vec![100.0, 100.0]);
        far.add_wall(&square(0.0, 0.0, 10.0), 0, 0);
        let pieces = share_brim(std::slice::from_ref(&round_both), &samples).unwrap();
        let stretches: Vec<(usize, &ExtrusionPath)> = pieces
            .iter()
            .filter_map(|(filament, piece)| match piece {
                BrimPiece::Stretch(path) => Some((*filament, path)),
                BrimPiece::Whole(_) => None,
            })
            .collect();
        assert_eq!(stretches.len(), pieces.len());
        assert!((2..=BRIM.most).contains(&stretches.len()));
        // Each filament gets about half the loop's 84 mm, the stretches
        // meet end to end, and none is shorter than the shortest kept.
        let mut by = [0.0; 2];
        for (filament, path) in &stretches {
            by[*filament] += length_mm(&path.points);
            assert!(length_mm(&path.points) >= BRIM.shortest);
            assert_eq!(path.role, Role::Brim);
        }
        assert!(
            (by[0] - 42.0).abs() < 2.5 && (by[1] - 42.0).abs() < 2.5,
            "{by:?}"
        );
        for pair in stretches.windows(2) {
            assert_eq!(pair[0].1.points.last(), pair[1].1.points.first());
        }
        // All of a loop in one filament stays a whole loop.
        let alone = share_brim(&[round_both], &far).unwrap();
        assert!(matches!(alone.as_slice(), [(0, BrimPiece::Whole(_))]));
        assert!(share_brim(&[], &WallSamples::default()).is_none());
    }

    #[test]
    fn a_ring_is_cut_where_its_filaments_meet_and_not_at_its_seam() {
        // Filament 2 from x = 5 on; the ring starts in the middle of 1.
        let ring = square(0.0, 0.0, 10.0);
        let by_side = |at: Point2| Some(if at.x > scaled(5.0) { 2 } else { 1 });
        let cutting = |round| Cutting {
            shortest: 1.6,
            most: 8,
            round,
        };
        let cut = |round| cut_line(&ring, true, &cutting(round), by_side).unwrap();
        let filaments = |runs: &[(usize, Vec<Point2>)]| -> Vec<usize> {
            runs.iter().map(|run| run.0).collect()
        };
        assert_eq!(filaments(&cut(false)), [1, 2, 1]);
        let whole = cut(true);
        assert_eq!(filaments(&whole), [1, 2]);
        // End to end all the way round.
        assert_eq!(whole[0].1.first(), whole[1].1.last());
        assert_eq!(whole[0].1.last(), whole[1].1.first());
        let length: f64 = whole.iter().map(|run| length_mm(&run.1)).sum();
        assert!((length - 40.0).abs() < 1e-3);
        // An open line is not joined at its ends.
        let open = cut_line(&ring, false, &cutting(true), by_side).unwrap();
        assert_eq!(filaments(&open), [1, 2, 1]);
        assert!(cut_line(&ring, true, &cutting(true), |_| None).is_none());
    }

    #[test]
    fn short_runs_join_the_run_before_and_at_most_four_are_kept() {
        let line = |from: f64, to: f64| vec![Point2::from_mm(from, 0.0), Point2::from_mm(to, 0.0)];
        let mut runs: Vec<Run> = [(0, 0.0, 5.0), (1, 5.0, 6.0), (0, 6.0, 10.0)]
            .map(|(filament, from, to)| Run {
                filament,
                points: line(from, to),
            })
            .into();
        absorb_short(&mut runs, BRIM.shortest);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].points.len(), 4);
        let mut many: Vec<Run> = (0..6)
            .map(|at| Run {
                filament: at % 2,
                points: line(at as f64 * 3.0, at as f64 * 3.0 + 3.0 + at as f64 * 0.1),
            })
            .collect();
        at_most(&mut many, BRIM.most);
        assert!((2..=BRIM.most).contains(&many.len()));
        assert!((many.windows(2)).all(|two| two[0].filament != two[1].filament));
    }

    /// A line there and back over filament 1 that turns in filament 2, and
    /// begins with a stretch along it: the turns go to 1, not the lines
    /// between them to 2.
    #[test]
    fn a_line_there_and_back_goes_with_what_it_crosses() {
        let mut line = vec![Point2::from_mm(-2.0, 0.0), Point2::from_mm(-2.0, 52.0)];
        for at in 0..20 {
            let (x, up) = (f64::from(at), at % 2 == 1);
            let (from, to) = if up { (0.0, 52.0) } else { (52.0, 0.0) };
            line.extend([Point2::from_mm(x, from), Point2::from_mm(x, to)]);
        }
        let on = |at: Point2| {
            let crossed = (scaled(1.0)..=scaled(51.0)).contains(&at.y) && at.x > scaled(-1.0);
            Some(if crossed { 1 } else { 2 })
        };
        let cutting = Cutting {
            shortest: 1.6,
            most: 8,
            round: true,
        };
        let runs = cut_line(&line, false, &cutting, on).unwrap();
        let in_two: f64 = (runs.iter().filter(|run| run.0 == 2))
            .map(|run| length_mm(&run.1))
            .sum();
        assert!(
            runs.len() <= 8 && (53.0..70.0).contains(&in_two),
            "{in_two}"
        );
    }
}
