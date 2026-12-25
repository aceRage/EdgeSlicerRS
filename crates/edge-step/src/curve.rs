//! Curves of a STEP file, by their parameter as ISO 10303-42 gives it, and
//! how one is cut into straight pieces.

use std::f64::consts::TAU;
use std::sync::Arc;

use crate::math::{Frame, P3, add, angle, cross, distance, dot, length, plus, sub, times, unit};
use crate::spline::SplineCurve;
use crate::surface::Surface;
use crate::{Fineness, StepError};

/// The most pieces one edge is cut into.
const MOST_PIECES: usize = 200_000;

#[derive(Clone, Debug)]
pub enum Curve {
    Line {
        origin: P3,
        along: P3,
    },
    Circle {
        frame: Frame,
        radius: f64,
    },
    Ellipse {
        frame: Frame,
        half: [f64; 2],
    },
    Parabola {
        frame: Frame,
        focal: f64,
    },
    Hyperbola {
        frame: Frame,
        half: [f64; 2],
    },
    Polyline(Vec<P3>),
    Spline(SplineCurve),
    /// The part of a curve between two of its parameters, run from 0 to 1
    /// and backwards when they fall.
    Part {
        curve: Arc<Curve>,
        from: f64,
        to: f64,
    },
    /// One after the other, each a unit long.
    Chain(Vec<Curve>),
    /// Beside a curve, square to it and to a direction.
    Offset {
        curve: Arc<Curve>,
        by: f64,
        reference: P3,
    },
    /// Drawn in the parameter plane of a surface.
    Upon {
        surface: Arc<Surface>,
        curve: Arc<Curve>,
    },
}

impl Curve {
    /// The point and the slope at a parameter; past the ends of a closed
    /// curve it runs on around.
    pub fn at(&self, t: f64) -> (P3, P3) {
        match self {
            Curve::Line { origin, along } => (plus(*origin, *along, t), *along),
            Curve::Circle { frame, radius } => {
                let (sin, cos) = t.sin_cos();
                (
                    frame.point(radius * cos, radius * sin, 0.0),
                    frame.direction(-radius * sin, radius * cos, 0.0),
                )
            }
            Curve::Ellipse {
                frame,
                half: [a, b],
            } => {
                let (sin, cos) = t.sin_cos();
                (
                    frame.point(a * cos, b * sin, 0.0),
                    frame.direction(-a * sin, b * cos, 0.0),
                )
            }
            Curve::Parabola { frame, focal } => (
                frame.point(focal * t * t, 2.0 * focal * t, 0.0),
                frame.direction(2.0 * focal * t, 2.0 * focal, 0.0),
            ),
            Curve::Hyperbola {
                frame,
                half: [a, b],
            } => (
                frame.point(a * t.cosh(), b * t.sinh(), 0.0),
                frame.direction(a * t.sinh(), b * t.cosh(), 0.0),
            ),
            Curve::Polyline(points) => {
                let last = points.len() - 2;
                let t = self.around(t);
                let leg = (t.max(0.0) as usize).min(last);
                let along = sub(points[leg + 1], points[leg]);
                (plus(points[leg], along, t - leg as f64), along)
            }
            Curve::Spline(spline) => spline.at(self.around(t)),
            Curve::Part { curve, from, to } => {
                let (point, slope) = curve.at(from + (to - from) * self.around(t));
                (point, times(slope, to - from))
            }
            Curve::Chain(parts) => {
                let t = self.around(t);
                let part = (t.max(0.0) as usize).min(parts.len() - 1);
                parts[part].at(t - part as f64)
            }
            Curve::Offset {
                curve,
                by,
                reference,
            } => {
                let beside = |t: f64| {
                    let (point, slope) = curve.at(t);
                    match unit(cross(slope, *reference)) {
                        Some(side) => plus(point, side, *by),
                        None => point,
                    }
                };
                let step = self.span_width() * 1e-6;
                (
                    beside(t),
                    times(sub(beside(t + step), beside(t - step)), 0.5 / step),
                )
            }
            Curve::Upon { surface, curve } => {
                let (place, slope) = curve.at(t);
                let (point, by_u, by_v) = surface.at(place[0], place[1]);
                (point, add(times(by_u, slope[0]), times(by_v, slope[1])))
            }
        }
    }

    /// Between which parameters it runs; nothing for one without ends.
    pub fn domain(&self) -> Option<(f64, f64)> {
        match self {
            Curve::Line { .. } | Curve::Parabola { .. } | Curve::Hyperbola { .. } => None,
            Curve::Circle { .. } | Curve::Ellipse { .. } => Some((0.0, TAU)),
            Curve::Polyline(points) => Some((0.0, (points.len() - 1) as f64)),
            Curve::Spline(spline) => Some(spline.knots.domain()),
            Curve::Part { .. } => Some((0.0, 1.0)),
            Curve::Chain(parts) => Some((0.0, parts.len() as f64)),
            Curve::Offset { curve, .. } | Curve::Upon { curve, .. } => curve.domain(),
        }
    }

    fn span_width(&self) -> f64 {
        self.domain().map_or(1.0, |(from, to)| to - from)
    }

    /// After how much it comes back to where it started.
    pub fn period(&self) -> Option<f64> {
        match self {
            Curve::Line { .. } | Curve::Parabola { .. } | Curve::Hyperbola { .. } => None,
            Curve::Circle { .. } | Curve::Ellipse { .. } => Some(TAU),
            Curve::Offset { curve, .. } => curve.period(),
            Curve::Upon { curve, .. } => {
                let (from, to) = curve.domain()?;
                (distance(self.at(from).0, self.at(to).0) < 1e-6).then_some(to - from)
            }
            _ => {
                let (from, to) = self.domain()?;
                let ends = |t: f64| match self {
                    // Without going around, which asks for the period.
                    Curve::Spline(spline) => spline.at(t).0,
                    Curve::Polyline(points) if t == from => points[0],
                    Curve::Polyline(points) => points[points.len() - 1],
                    Curve::Part {
                        curve,
                        from: first,
                        to: last,
                    } => curve.at(if t == from { *first } else { *last }).0,
                    Curve::Chain(parts) if t == from => parts[0].at(0.0).0,
                    Curve::Chain(parts) => parts[parts.len() - 1].at(1.0).0,
                    _ => self.at(t).0,
                };
                (distance(ends(from), ends(to)) < 1e-6).then_some(to - from)
            }
        }
    }

    fn around(&self, t: f64) -> f64 {
        let Some((from, to)) = self.domain() else {
            return t;
        };
        if t >= from && t <= to {
            return t;
        }
        match self.period() {
            Some(period) => from + (t - from).rem_euclid(period),
            None => t.clamp(from, to),
        }
    }

    /// Parameters between which it is smooth, ends included, over one run
    /// of its domain; and which of them may be corners.
    fn breaks(&self) -> Vec<(f64, bool)> {
        match self {
            Curve::Spline(spline) => {
                let corners = spline.knots.corners();
                (spline.knots.breaks().into_iter())
                    .map(|knot| (knot, corners.contains(&knot)))
                    .collect()
            }
            Curve::Polyline(points) => (0..points.len()).map(|at| (at as f64, true)).collect(),
            Curve::Part { curve, from, to } => {
                let mut found = vec![(0.0, true), (1.0, true)];
                if to != from {
                    found.extend(
                        curve
                            .breaks_between(*from, *to)
                            .into_iter()
                            .map(|(t, corner)| ((t - from) / (to - from), corner)),
                    );
                }
                found.retain(|(t, _)| (0.0..=1.0).contains(t));
                found.sort_by(|a, b| a.0.total_cmp(&b.0));
                found.dedup_by(|a, b| a.0 == b.0);
                found
            }
            Curve::Chain(parts) => (parts.iter().enumerate())
                .flat_map(|(at, part)| {
                    (part.breaks().into_iter()).map(move |(t, corner)| (t + at as f64, corner))
                })
                .collect(),
            Curve::Offset { curve, .. } | Curve::Upon { curve, .. } => curve.breaks(),
            _ => match self.domain() {
                Some((from, to)) => (0..=8)
                    .map(|k| (from + (to - from) * f64::from(k) / 8.0, false))
                    .collect(),
                None => vec![],
            },
        }
    }

    /// The breaks strictly between two parameters, rising.
    fn breaks_between(&self, a: f64, b: f64) -> Vec<(f64, bool)> {
        let (low, high) = (a.min(b), a.max(b));
        let near = (high - low) * 1e-9;
        let inside = |t: f64| t > low + near && t < high - near;
        let own = self.breaks();
        let mut found: Vec<(f64, bool)> = match (self.period(), self.domain()) {
            (Some(period), Some((from, _))) if period > 0.0 => {
                let first = ((low - from) / period).floor() as i64;
                let last = ((high - from) / period).ceil() as i64;
                (first..=last.min(first + 3))
                    .flat_map(|turn| {
                        own.iter()
                            .map(move |&(t, corner)| (t + turn as f64 * period, corner))
                    })
                    .collect()
            }
            _ => own,
        };
        found.retain(|&(t, _)| inside(t));
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        found.dedup_by(|next, held| {
            let same = next.0 - held.0 <= near;
            held.1 |= same && next.1;
            same
        });
        found
    }

    /// The parameter whose point lies nearest to `point`, and how far off.
    pub fn locate(&self, point: P3) -> (f64, f64) {
        match self {
            Curve::Line { origin, along } => {
                let t = dot(sub(point, *origin), *along) / dot(*along, *along);
                (t, distance(self.at(t).0, point))
            }
            Curve::Circle { frame, .. } => {
                let [x, y, _] = frame.local(point);
                let t = y.atan2(x).rem_euclid(TAU);
                (t, distance(self.at(t).0, point))
            }
            _ => {
                let (t, off) = self.nearest(|at, slope| (sub(at, point), slope));
                (t, off)
            }
        }
    }

    /// The parameter at which what `residual` makes of the point and slope
    /// is smallest, and how small.
    pub fn nearest(&self, residual: impl Fn(P3, P3) -> (P3, P3)) -> (f64, f64) {
        let off = |t: f64| {
            let (point, slope) = self.at(t);
            residual(point, slope)
        };
        let seeds: Vec<f64> = match self.domain() {
            Some(_) => {
                let breaks = self.breaks();
                // Enough places for the bends of the highest degrees, fewer
                // each where there are many spans.
                let each = (256 / breaks.len().max(1)).clamp(4, 32);
                let mut seeds: Vec<f64> = breaks
                    .windows(2)
                    .flat_map(|pair| {
                        let (from, to) = (pair[0].0, pair[1].0);
                        (0..each).map(move |k| from + (to - from) * k as f64 / each as f64)
                    })
                    .collect();
                seeds.extend(breaks.last().map(|&(t, _)| t));
                seeds
            }
            None => match self {
                Curve::Hyperbola { .. } => (-40..=40).map(|k| f64::from(k) * 0.25).collect(),
                _ => (-60..=60)
                    .map(|k: i32| f64::from(k.signum()) * (1.3f64.powi(k.abs()) - 1.0) * 0.01)
                    .collect(),
            },
        };
        let far: Vec<f64> = seeds.iter().map(|&t| length(off(t).0)).collect();
        let mut lows: Vec<usize> = (0..seeds.len())
            .filter(|&k| {
                (k == 0 || far[k] <= far[k - 1]) && (k + 1 == far.len() || far[k] <= far[k + 1])
            })
            .collect();
        lows.sort_by(|&a, &b| far[a].total_cmp(&far[b]).then(a.cmp(&b)));
        let (low, high) = match (self.period(), self.domain()) {
            (None, Some(domain)) => domain,
            _ => (f64::NEG_INFINITY, f64::INFINITY),
        };
        let mut best = (0.0, f64::INFINITY);
        for &k in lows.iter().take(6) {
            let mut t = seeds[k];
            let (mut r, mut slope) = off(t);
            let mut now = length(r);
            for _ in 0..60 {
                let steep = dot(slope, slope);
                if steep <= 0.0 {
                    break;
                }
                let mut step = -dot(r, slope) / steep;
                let mut better = None;
                for _ in 0..12 {
                    let next = (t + step).clamp(low, high);
                    let (r, slope) = off(next);
                    if length(r) <= now {
                        better = Some((next, r, slope));
                        break;
                    }
                    step *= 0.5;
                }
                let Some((next, next_r, next_slope)) = better else {
                    break;
                };
                let moved = (next - t).abs();
                (t, r, slope, now) = (next, next_r, next_slope, length(next_r));
                if moved <= 1e-14 * (1.0 + t.abs()) {
                    break;
                }
            }
            if now < best.1 {
                best = (t, now);
            }
        }
        if let (Some(period), Some((from, _))) = (self.period(), self.domain()) {
            best.0 = from + (best.0 - from).rem_euclid(period);
        }
        best
    }

    /// Cuts the curve between two parameters (falling ones run it backwards)
    /// so that no piece is further than `fine.linear` from the curve and the
    /// curve turns by no more than `fine.angular` along it. That is what the
    /// two deflections say of an edge in Open CASCADE
    /// (`GCPnts_TangentialDeflection`), and an arc is cut into as many
    /// pieces as there; another curve is cut by how much it bends. Both ends
    /// are among the parameters given back.
    pub fn cut(&self, a: f64, b: f64, fine: Fineness) -> Result<Vec<f64>, StepError> {
        let too_many = || StepError::TooFine;
        match self {
            Curve::Line { .. } => return Ok(vec![a, b]),
            Curve::Circle { radius, .. } => {
                let pieces = ((b - a).abs() / fine.turn(*radius) - 1e-9).ceil().max(1.0);
                if pieces > MOST_PIECES as f64 {
                    return Err(too_many());
                }
                let pieces = pieces as usize;
                return Ok((0..=pieces)
                    .map(|k| match k {
                        0 => a,
                        _ if k == pieces => b,
                        _ => a + (b - a) * k as f64 / pieces as f64,
                    })
                    .collect());
            }
            _ => {}
        }
        let mut found = vec![a];
        let mut run: Vec<f64> = vec![a];
        let mut between = self.breaks_between(a, b);
        if a > b {
            between.reverse();
        }
        between.push((b, true));
        for (t, corner) in between {
            run.push(t);
            if corner {
                self.cut_run(&run, fine, &mut found)?;
                if found.len() > MOST_PIECES {
                    return Err(too_many());
                }
                run = vec![t];
            }
        }
        Ok(found)
    }

    /// Cuts a run without corners, given by the knots along it.
    fn cut_run(&self, run: &[f64], fine: Fineness, found: &mut Vec<f64>) -> Result<(), StepError> {
        const LOOKS: usize = 12;
        // How many pieces it takes up to each place looked at.
        let mut places = vec![(run[0], 0.0)];
        let mut taken = 0.0;
        // A slope at a corner is that of one side; just inside is the own.
        let inside = |t: f64, towards: f64| self.at(t + (towards - t) * 1e-7).1;
        let mut point = self.at(run[0]).0;
        let mut slope = inside(run[0], run[1]);
        for pair in run.windows(2) {
            for look in 1..=LOOKS {
                let t = if look == LOOKS {
                    pair[1]
                } else {
                    pair[0] + (pair[1] - pair[0]) * look as f64 / LOOKS as f64
                };
                let next = self.at(t).0;
                let next_slope = inside(t, pair[0]);
                let turn = angle(slope, next_slope);
                let long = distance(point, next);
                // A piece of length l over a bend of radius r is l²/8r off.
                taken += (turn / fine.angular).max((turn * long / (8.0 * fine.linear)).sqrt());
                places.push((t, taken));
                (point, slope) = (next, next_slope);
            }
        }
        if !taken.is_finite() || taken > MOST_PIECES as f64 {
            return Err(StepError::TooFine);
        }
        let pieces = (taken - 1e-6).ceil().max(1.0) as usize;
        let mut held = run[0];
        let mut at = 0;
        for piece in 1..=pieces {
            let next = if piece == pieces {
                run[run.len() - 1]
            } else {
                let wanted = taken * piece as f64 / pieces as f64;
                while places[at + 1].1 < wanted {
                    at += 1;
                }
                let ((from, low), (to, high)) = (places[at], places[at + 1]);
                from + (to - from) * ((wanted - low) / (high - low)).clamp(0.0, 1.0)
            };
            self.halve(held, next, fine, 0, found);
            held = next;
        }
        Ok(())
    }

    /// Adds the end of a piece, and its middle before it when the piece is
    /// still too far off.
    fn halve(&self, from: f64, to: f64, fine: Fineness, depth: usize, found: &mut Vec<f64>) {
        let (start, end) = (self.at(from).0, self.at(to).0);
        let first = self.at(from + (to - from) * 1e-7).1;
        let last = self.at(to + (from - to) * 1e-7).1;
        let off = |part: f64| {
            let (point, _) = self.at(from + (to - from) * part);
            off_segment(point, start, end)
        };
        let far = off(0.25).max(off(0.5)).max(off(0.75));
        let bent = length(first) > 0.0
            && length(last) > 0.0
            && angle(first, last) > 1.2 * fine.angular
            && distance(start, end) > fine.least();
        if depth < 10 && (far > 1.1 * fine.linear || bent) {
            let middle = 0.5 * (from + to);
            self.halve(from, middle, fine, depth + 1, found);
            self.halve(middle, to, fine, depth + 1, found);
        } else {
            found.push(to);
        }
    }
}

/// How far a point is from the segment between two others.
pub fn off_segment(point: P3, a: P3, b: P3) -> f64 {
    let along = sub(b, a);
    let long = dot(along, along);
    let part = if long > 0.0 {
        (dot(sub(point, a), along) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    distance(point, plus(a, along, part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spline::weighted;

    const FINE: Fineness = Fineness {
        linear: 0.003,
        angular: 0.5,
    };

    fn circle(radius: f64) -> Curve {
        Curve::Circle {
            frame: Frame::HOME,
            radius,
        }
    }

    fn wave() -> Curve {
        let points: Vec<_> = (0..12)
            .map(|k| {
                weighted(
                    [
                        f64::from(k),
                        f64::from(k % 2) * 3.0,
                        f64::from(k * k) * 0.05,
                    ],
                    1.0,
                )
            })
            .collect();
        let row = crate::spline::default_knots("QUASI_UNIFORM", 3, 12).unwrap();
        Curve::Spline(SplineCurve::new(3, row, points).unwrap())
    }

    #[test]
    fn a_circle_is_cut_by_whichever_deflection_is_finer() {
        // 2 acos(1 - 0.003 / 10) = 0.04899: 129 pieces.
        assert_eq!(circle(10.0).cut(0.0, TAU, FINE).unwrap().len(), 130);
        // 0.5 rad around: 13 pieces.
        assert_eq!(circle(0.05).cut(0.0, TAU, FINE).unwrap().len(), 14);
        assert_eq!(circle(0.001).cut(0.0, TAU, FINE).unwrap().len(), 14);
    }

    #[test]
    fn a_spline_is_cut_within_the_deflections() {
        for curve in [
            wave(),
            Curve::Ellipse {
                frame: Frame::HOME,
                half: [20.0, 3.0],
            },
        ] {
            let (from, to) = curve.domain().unwrap();
            let cuts = curve.cut(from, to, FINE).unwrap();
            assert_eq!((cuts[0], cuts[cuts.len() - 1]), (from, to));
            for pair in cuts.windows(2) {
                assert!(pair[0] < pair[1]);
                let ends = [curve.at(pair[0]), curve.at(pair[1])];
                assert!(angle(ends[0].1, ends[1].1) <= 0.6);
                for k in 1..10 {
                    let t = pair[0] + (pair[1] - pair[0]) * f64::from(k) / 10.0;
                    assert!(off_segment(curve.at(t).0, ends[0].0, ends[1].0) < 0.0036);
                }
            }
            let mut back = curve.cut(to, from, FINE).unwrap();
            back.reverse();
            assert!(back.len().abs_diff(cuts.len()) <= 2);
        }
    }

    #[test]
    fn a_corner_is_a_cut() {
        let bent = Curve::Polyline(vec![[0.0; 3], [5.0, 0.0, 0.0], [5.0, 5.0, 0.0]]);
        assert_eq!(bent.cut(0.25, 2.0, FINE).unwrap(), [0.25, 1.0, 2.0]);
        assert_eq!(bent.cut(2.0, 0.0, FINE).unwrap(), [2.0, 1.0, 0.0]);
        // Degree 1 with its knots written, as many programs do.
        let points = [[0.0; 3], [5.0, 0.0, 0.0], [5.0, 5.0, 0.0]].map(|p| weighted(p, 1.0));
        let spline = Curve::Spline(
            SplineCurve::new(1, vec![0.0, 0.0, 0.5, 1.0, 1.0], points.to_vec()).unwrap(),
        );
        assert_eq!(spline.cut(0.0, 1.0, FINE).unwrap(), [0.0, 0.5, 1.0]);
    }

    #[test]
    fn a_point_is_found_again() {
        let part = Curve::Part {
            curve: Arc::new(circle(4.0)),
            from: 3.0,
            to: 1.0,
        };
        let chain = Curve::Chain(vec![
            Curve::Part {
                curve: Arc::new(wave()),
                from: 0.0,
                to: 9.0,
            },
            Curve::Polyline(vec![wave().at(9.0).0, [30.0, 0.0, 0.0]]),
        ]);
        for curve in [circle(4.0), wave(), part, chain] {
            let (from, to) = curve.domain().unwrap();
            for k in 0..=17 {
                let t = from + (to - from) * f64::from(k) / 17.0;
                let (found, off) = curve.locate(curve.at(t).0);
                assert!(off < 1e-9, "{off}");
                assert!(distance(curve.at(found).0, curve.at(t).0) < 1e-8);
            }
        }
        let parabola = Curve::Parabola {
            frame: Frame::HOME,
            focal: 2.0,
        };
        let (t, off) = parabola.locate(parabola.at(-1.75).0);
        assert!((t + 1.75).abs() < 1e-9 && off < 1e-9);
    }

    #[test]
    fn a_part_runs_backwards_and_around() {
        let part = Curve::Part {
            curve: Arc::new(circle(1.0)),
            from: 0.5 * TAU,
            to: 0.25 * TAU,
        };
        assert!(distance(part.at(0.0).0, [-1.0, 0.0, 0.0]) < 1e-15);
        assert!(distance(part.at(1.0).0, [0.0, 1.0, 0.0]) < 1e-15);
        assert!(part.period().is_none());
        let cuts = circle(1.0).cut(5.0, 8.0, FINE).unwrap();
        assert!(cuts.windows(2).all(|pair| pair[1] > pair[0]) && cuts.len() > 8);
    }
}
