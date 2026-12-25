//! B-spline curves and surfaces, rational or not, over any row of knots
//! that does not fall (de Boor's recurrence, "The NURBS Book" A2.2, A2.3).

use crate::math::P3;

/// The highest degree read; Open CASCADE's own limit is 25.
pub const HIGHEST: usize = 25;

/// A row of knots of one direction.
#[derive(Clone, Debug)]
pub struct Knots {
    pub degree: usize,
    /// Every knot as often as it counts.
    row: Vec<f64>,
}

/// The basis functions that are not zero at a place, with their slopes.
struct Basis {
    first: usize,
    value: [f64; HIGHEST + 1],
    slope: [f64; HIGHEST + 1],
}

impl Knots {
    /// `count` is that of the control points.
    pub fn new(degree: usize, row: Vec<f64>, count: usize) -> Result<Self, String> {
        if degree == 0 || degree > HIGHEST {
            return Err(format!("a spline of degree {degree}"));
        }
        if count < degree + 1 {
            return Err(format!("{count} control points for degree {degree}"));
        }
        if row.len() != count + degree + 1 {
            return Err(format!(
                "{} knots for {count} control points of degree {degree}",
                row.len()
            ));
        }
        if row.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err("knots that fall".into());
        }
        let knots = Self { degree, row };
        let (from, to) = knots.domain();
        if to <= from {
            return Err("knots without a span".into());
        }
        Ok(knots)
    }

    pub fn domain(&self) -> (f64, f64) {
        (
            self.row[self.degree],
            self.row[self.row.len() - 1 - self.degree],
        )
    }

    /// The different knots of the domain, ends included.
    pub fn breaks(&self) -> Vec<f64> {
        let (from, to) = self.domain();
        let mut found: Vec<f64> = (self.row.iter().copied())
            .filter(|&knot| knot >= from && knot <= to)
            .collect();
        let near = (to - from) * 1e-12;
        found.dedup_by(|next, held| *next - *held <= near);
        found
    }

    /// The knots inside the domain where the curve may have a corner.
    pub fn corners(&self) -> Vec<f64> {
        let (from, to) = self.domain();
        self.breaks()
            .into_iter()
            .filter(|&knot| knot > from && knot < to)
            .filter(|knot| self.row.iter().filter(|other| *other == knot).count() >= self.degree)
            .collect()
    }

    fn basis(&self, at: f64) -> Basis {
        let degree = self.degree;
        let count = self.row.len() - degree - 1;
        let (from, to) = self.domain();
        let at = at.clamp(from, to);
        // The last span that starts at or before `at` and is not empty.
        let span =
            (self.row[..=count].partition_point(|&knot| knot <= at)).clamp(degree + 1, count) - 1;
        let span = (degree..=span)
            .rev()
            .find(|&k| self.row[k + 1] > self.row[k])
            .unwrap_or(span);
        let mut value = [0.0; HIGHEST + 1];
        let mut lower = [0.0; HIGHEST + 1];
        value[0] = 1.0;
        for order in 1..=degree {
            if order == degree {
                lower = value;
            }
            let mut saved = 0.0;
            for (k, value) in value[..order].iter_mut().enumerate() {
                let right = self.row[span + k + 1];
                let left = self.row[span + 1 + k - order];
                let part = *value / (right - left);
                *value = saved + (right - at) * part;
                saved = (at - left) * part;
            }
            value[order] = saved;
        }
        let mut slope = [0.0; HIGHEST + 1];
        let first = span - degree;
        for (k, slope) in slope.iter_mut().enumerate().take(degree + 1) {
            let part = |k: usize, lower: f64| {
                let wide = self.row[first + k + degree] - self.row[first + k];
                if wide > 0.0 { lower / wide } else { 0.0 }
            };
            let before = if k > 0 { part(k, lower[k - 1]) } else { 0.0 };
            let after = if k < degree {
                part(k + 1, lower[k])
            } else {
                0.0
            };
            *slope = degree as f64 * (before - after);
        }
        Basis {
            first,
            value,
            slope,
        }
    }
}

/// A point with its weight multiplied in, and the weight.
pub type Weighted = [f64; 4];

pub fn weighted(point: P3, weight: f64) -> Weighted {
    [
        point[0] * weight,
        point[1] * weight,
        point[2] * weight,
        weight,
    ]
}

/// The point and the slope of what is divided by its weight.
fn divided(value: Weighted, slope: Weighted) -> (P3, P3) {
    let point = [0, 1, 2].map(|c| value[c] / value[3]);
    (
        point,
        [0, 1, 2].map(|c| (slope[c] - slope[3] * point[c]) / value[3]),
    )
}

#[derive(Clone, Debug)]
pub struct SplineCurve {
    pub knots: Knots,
    points: Vec<Weighted>,
}

impl SplineCurve {
    pub fn new(degree: usize, row: Vec<f64>, points: Vec<Weighted>) -> Result<Self, String> {
        let knots = Knots::new(degree, row, points.len())?;
        checked(&points)?;
        Ok(Self { knots, points })
    }

    pub fn at(&self, t: f64) -> (P3, P3) {
        let basis = self.knots.basis(t);
        let mut value = [0.0; 4];
        let mut slope = [0.0; 4];
        for k in 0..=self.knots.degree {
            let point = &self.points[basis.first + k];
            for c in 0..4 {
                value[c] += basis.value[k] * point[c];
                slope[c] += basis.slope[k] * point[c];
            }
        }
        divided(value, slope)
    }
}

#[derive(Clone, Debug)]
pub struct SplineSurface {
    pub u: Knots,
    pub v: Knots,
    /// By `u`, then `v`.
    points: Vec<Weighted>,
    across: usize,
}

impl SplineSurface {
    pub fn new(
        [degree_u, degree_v]: [usize; 2],
        [row_u, row_v]: [Vec<f64>; 2],
        [count_u, count_v]: [usize; 2],
        points: Vec<Weighted>,
    ) -> Result<Self, String> {
        if points.len() != count_u * count_v {
            return Err("a net of control points with rows of different lengths".into());
        }
        checked(&points)?;
        Ok(Self {
            u: Knots::new(degree_u, row_u, count_u)?,
            v: Knots::new(degree_v, row_v, count_v)?,
            points,
            across: count_v,
        })
    }

    /// The point and its slopes along `u` and `v`.
    pub fn at(&self, u: f64, v: f64) -> (P3, P3, P3) {
        let along = self.u.basis(u);
        let over = self.v.basis(v);
        let mut value = [0.0; 4];
        let mut slope_u = [0.0; 4];
        let mut slope_v = [0.0; 4];
        for i in 0..=self.u.degree {
            let start = (along.first + i) * self.across + over.first;
            let mut row = [0.0; 4];
            let mut row_v = [0.0; 4];
            for (j, point) in self.points[start..=start + self.v.degree]
                .iter()
                .enumerate()
            {
                for c in 0..4 {
                    row[c] += over.value[j] * point[c];
                    row_v[c] += over.slope[j] * point[c];
                }
            }
            for c in 0..4 {
                value[c] += along.value[i] * row[c];
                slope_u[c] += along.slope[i] * row[c];
                slope_v[c] += along.value[i] * row_v[c];
            }
        }
        let (point, by_u) = divided(value, slope_u);
        let (_, by_v) = divided(value, slope_v);
        (point, by_u, by_v)
    }
}

fn checked(points: &[Weighted]) -> Result<(), String> {
    if points
        .iter()
        .any(|point| point.iter().any(|c| !c.is_finite()) || point[3] <= 0.0)
    {
        return Err("a control point with a weight that is not over zero".into());
    }
    Ok(())
}

/// A row of knots from the different ones and how often each counts.
pub fn repeated(knots: &[f64], times: &[usize]) -> Result<Vec<f64>, String> {
    if knots.len() != times.len() {
        return Err(format!(
            "{} knots with {} multiplicities",
            knots.len(),
            times.len()
        ));
    }
    if times.iter().any(|&often| often > HIGHEST + 1) {
        return Err("a knot that counts too often".into());
    }
    Ok(knots
        .iter()
        .zip(times)
        .flat_map(|(&knot, &often)| std::iter::repeat_n(knot, often))
        .collect())
}

/// The knots of the forms that do not write them (ISO 10303-42,
/// `default_b_spline_knots` and `_knot_mult`).
pub fn default_knots(form: &str, degree: usize, count: usize) -> Result<Vec<f64>, String> {
    if degree == 0 || degree > HIGHEST || count < degree + 1 {
        return Err(format!("{count} control points for degree {degree}"));
    }
    match form {
        "UNIFORM" => Ok((0..count + degree + 1)
            .map(|k| k as f64 - degree as f64)
            .collect()),
        "QUASI_UNIFORM" => Ok((0..count + degree + 1)
            .map(|k| k.clamp(degree, count) as f64 - degree as f64)
            .collect()),
        "BEZIER" => {
            if !(count - 1).is_multiple_of(degree) {
                return Err(format!(
                    "a Bezier form of degree {degree} with {count} control points"
                ));
            }
            let spans = (count - 1) / degree;
            let mut row = vec![0.0];
            for knot in 0..=spans {
                row.extend(std::iter::repeat_n(knot as f64, degree));
            }
            row.push(spans as f64);
            Ok(row)
        }
        other => Err(format!("the knots `{other}`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{distance, length, sub};

    /// A quarter of the unit circle.
    fn quarter() -> SplineCurve {
        let half = 0.5f64.sqrt();
        SplineCurve::new(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![
                weighted([1.0, 0.0, 0.0], 1.0),
                weighted([1.0, 1.0, 0.0], half),
                weighted([0.0, 1.0, 0.0], 1.0),
            ],
        )
        .unwrap()
    }

    #[test]
    fn a_rational_arc_is_round() {
        let arc = quarter();
        for step in 0..=10 {
            let t = f64::from(step) / 10.0;
            let (point, slope) = arc.at(t);
            assert!((length(point) - 1.0).abs() < 1e-14);
            let near = |t: f64| arc.at(t).0;
            let (lo, hi) = ((t - 1e-6).max(0.0), (t + 1e-6).min(1.0));
            let by_steps = sub(near(hi), near(lo)).map(|c| c / (hi - lo));
            assert!(distance(slope, by_steps) < 1e-5, "{slope:?} {by_steps:?}");
        }
    }

    #[test]
    fn the_unwritten_knots_are_those_of_the_standard() {
        assert_eq!(
            default_knots("UNIFORM", 2, 4).unwrap(),
            [-2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0]
        );
        assert_eq!(
            default_knots("QUASI_UNIFORM", 2, 4).unwrap(),
            [0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0]
        );
        assert_eq!(
            default_knots("BEZIER", 2, 5).unwrap(),
            [0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 2.0]
        );
        assert!(default_knots("BEZIER", 3, 5).is_err());
    }

    #[test]
    fn a_uniform_spline_runs_from_its_first_whole_span() {
        // Three points of degree 2: the ends are the middles of the legs.
        let points = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]];
        let curve = SplineCurve::new(
            2,
            default_knots("UNIFORM", 2, 3).unwrap(),
            points.map(|p| weighted(p, 1.0)).to_vec(),
        )
        .unwrap();
        let (from, to) = curve.knots.domain();
        assert!(distance(curve.at(from).0, [1.0, 0.0, 0.0]) < 1e-14);
        assert!(distance(curve.at(to).0, [2.0, 1.0, 0.0]) < 1e-14);
    }

    #[test]
    fn a_surface_is_the_product_of_its_directions() {
        // z = u v over the unit square.
        let points = [
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
        ];
        let line = || vec![0.0, 0.0, 1.0, 1.0];
        let surface = SplineSurface::new(
            [1, 1],
            [line(), line()],
            [2, 2],
            points.map(|p| weighted(p, 1.0)).to_vec(),
        )
        .unwrap();
        let (point, by_u, by_v) = surface.at(0.25, 0.5);
        assert!(distance(point, [0.25, 0.5, 0.125]) < 1e-15);
        assert!(distance(by_u, [1.0, 0.0, 0.5]) < 1e-15);
        assert!(distance(by_v, [0.0, 1.0, 0.25]) < 1e-15);
    }

    #[test]
    fn what_is_no_spline_is_refused() {
        let point = |w| weighted([0.0; 3], w);
        let curve = |row: &[f64], points: &[Weighted]| {
            SplineCurve::new(1, row.to_vec(), points.to_vec()).map(|_| ())
        };
        let two = [point(1.0), point(1.0)];
        assert!(curve(&[0.0, 0.0, 1.0, 1.0], &two).is_ok());
        assert!(curve(&[0.0, 0.0, 1.0], &two).is_err());
        assert!(curve(&[0.0, 1.0, 0.5, 1.0], &two).is_err());
        assert!(curve(&[1.0, 1.0, 1.0, 1.0], &two).is_err());
        assert!(curve(&[0.0, 0.0, 1.0, 1.0], &[point(1.0), point(0.0)]).is_err());
        assert!(curve(&[0.0, 0.0, 1.0, 1.0], &[point(1.0), point(f64::NAN)]).is_err());
        assert!(repeated(&[0.0], &[usize::MAX]).is_err());
    }
}
