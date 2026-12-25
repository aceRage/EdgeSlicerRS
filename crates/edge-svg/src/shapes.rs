//! Curves to outlines (NSVGUtils.cpp `create_shape_with_ids`): each
//! element's fill, and its stroke as the ground its pen covers.

use edge_clip::{StrokeCap, StrokeJoin};
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};

use crate::SvgError;
use crate::image::{Image, LineCap, LineJoin, Paint, Shape};

/// `NSVGLineParams::max_level`: a curve becomes at most 2^9 lines.
const MAX_LEVEL: u32 = 10;
/// `NSVGLineParams::max_heal_iteration`.
const MAX_HEAL: u32 = 10;
/// UntrustedInput.hpp `SVG_MAX_FLAT_POINTS`: points of all shapes together
/// once curves are lines, and here the points its strokes come to as well.
const MAX_FLAT_POINTS: usize = 2_000_000;
/// The most places the lines of one element, or of all shapes, may cross.
const MAX_CROSSINGS: usize = 1_000_000;

/// The most pairs of an element's lines that its pen may bring together.
const MAX_NEAR: usize = 5_000_000;

/// The outline of one fill or one stroke (`ExPolygonsWithId`).
#[derive(Clone, Debug, PartialEq)]
pub struct PathShape {
    /// Twice the element's place in the file, one more for its stroke.
    pub id: usize,
    /// Y up, in [`SCALE`](crate::SCALE) units.
    pub shape: Vec<ExPolygon>,
    pub healed: bool,
}

/// How far a line may stray from the curve it is drawn for, for a part
/// scaled by `scale` in its scene: 0.1 mm there, squared, in units
/// (GLGizmoSVG.cpp `get_tesselation_tolerance`).
pub fn tolerance(scale: f64) -> f64 {
    let scale = if scale.is_finite() && scale > 1e-6 {
        scale
    } else {
        1.0
    };
    let units = 0.1 * UNITS_PER_MM / scale;
    units * units
}

pub fn count_points(shapes: &[PathShape]) -> usize {
    shapes
        .iter()
        .flat_map(|one| &one.shape)
        .flat_map(ExPolygon::rings)
        .map(|ring| ring.points.len())
        .sum()
}

/// The shapes of a drawing, the middle of the box round them at the
/// origin. Elements not shown, and those with neither fill nor stroke,
/// give none.
pub fn shapes(image: &Image, tolerance: f64) -> Result<Vec<PathShape>, SvgError> {
    let mut result = drawn(image, tolerance)?;
    centre(&mut result);
    Ok(result)
}

/// The same where the file has them.
pub(crate) fn drawn(image: &Image, tolerance: f64) -> Result<Vec<PathShape>, SvgError> {
    let mut result = Vec::new();
    let mut total = 0usize;
    for (at, shape) in image.shapes.iter().enumerate() {
        let filled = shape.fill != Paint::None;
        let stroked = is_stroked(shape);
        if !shape.visible || !(filled || stroked) {
            continue;
        }
        let lines = Lines::of(shape, tolerance, &mut total)?;
        if filled {
            let rings: Vec<Polygon> = lines
                .closed
                .iter()
                .chain(&lines.open)
                .filter(|line| line.len() > 2)
                .map(|line| Polygon {
                    points: line.clone(),
                })
                .collect();
            if !edge_text::crossings_within(
                rings.iter().map(|ring| ring.points.as_slice()),
                MAX_CROSSINGS,
            ) {
                return Err(SvgError::TooComplex);
            }
            let (healed, clean) = edge_text::heal_polygons(&rings, shape.even_odd, MAX_HEAL)?;
            result.push(PathShape {
                id: 2 * at,
                shape: healed,
                healed: clean,
            });
        }
        if stroked {
            let drawn = lines.stroke(shape, tolerance, &mut total)?;
            let rings: Vec<Polygon> = drawn.iter().flat_map(ExPolygon::rings).cloned().collect();
            let (healed, clean) = edge_text::heal_polygons(&rings, false, MAX_HEAL)?;
            result.push(PathShape {
                id: 2 * at + 1,
                shape: healed,
                healed: clean,
            });
        }
    }
    result.retain(|one| !one.shape.is_empty());
    // They are united in the end.
    let rings = result
        .iter()
        .flat_map(|one| &one.shape)
        .flat_map(ExPolygon::rings)
        .map(|ring| ring.points.as_slice());
    if !edge_text::crossings_within(rings, MAX_CROSSINGS) {
        return Err(SvgError::TooComplex);
    }
    Ok(result)
}

/// Whether an element's stroke is drawn: painted, and with a width.
pub(crate) fn is_stroked(shape: &Shape) -> bool {
    shape.stroke != Paint::None && shape.stroke_width > 1e-5
}

fn centre(shapes: &mut [PathShape]) {
    if let Some((low, high)) = edge_text::extents(shapes.iter().flat_map(|one| &one.shape)) {
        let by = Point2 {
            x: -(low.x + high.x) / 2,
            y: -(low.y + high.y) / 2,
        };
        for one in shapes {
            edge_text::translate(&mut one.shape, by);
        }
    }
}

/// An element's paths as lines (`LinesPath`).
struct Lines {
    closed: Vec<Vec<Point2>>,
    open: Vec<Vec<Point2>>,
}

impl Lines {
    /// `linearize_path`.
    fn of(shape: &Shape, tolerance: f64, total: &mut usize) -> Result<Lines, SvgError> {
        let mut lines = Lines {
            closed: Vec::new(),
            open: Vec::new(),
        };
        let unit = |v: f32| (f64::from(v) * UNITS_PER_MM).round() as Coord;
        for path in &shape.paths {
            let Some(first) = path.points.first() else {
                continue;
            };
            let mut points = vec![Point2 {
                x: unit(first[0]),
                y: unit(first[1]),
            }];
            for curve in path.points.windows(4).step_by(3) {
                if is_line(curve) {
                    points.push(Point2 {
                        x: unit(curve[3][0]),
                        y: unit(curve[3][1]),
                    });
                } else {
                    let scaled = |k: usize| curve[k].map(|v| v * UNITS_PER_MM as f32);
                    let ends = [scaled(0), scaled(1), scaled(2), scaled(3)];
                    flatten(&mut points, tolerance as f32, ends, MAX_LEVEL);
                }
                if *total + points.len() > MAX_FLAT_POINTS {
                    return Err(SvgError::TooComplex);
                }
            }
            *total += points.len();
            for p in &mut points {
                p.y = -p.y;
            }
            points.dedup();
            if path.closed {
                while points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
                lines.closed.push(points);
            } else {
                lines.open.push(points);
            }
        }
        Ok(lines)
    }

    /// `stroke_to_expolygons`. Not as the reference: a mitre stops at the
    /// file's `stroke-miterlimit`, where the reference multiplies the limit
    /// by a million, so that a sharp corner of any stroke runs out into a
    /// spike; and `bevel` is a bevel, where the reference squares it.
    fn stroke(
        &self,
        shape: &Shape,
        tolerance: f64,
        total: &mut usize,
    ) -> Result<Vec<ExPolygon>, SvgError> {
        let half = f64::from(shape.stroke_width) * UNITS_PER_MM / 2.0;
        // `NSVGLineParams`: the arcs' own, the third root.
        let arc = tolerance.cbrt();
        let round = shape.join == LineJoin::Round || shape.cap == LineCap::Round;
        // What a full turn of the pen's end comes to in points.
        let turn = if round {
            (std::f64::consts::PI / (1.0 - (arc / half).min(1.0)).acos()).ceil() as usize
        } else {
            4
        };
        let mut dashes = Vec::new();
        let mut spend = |points: usize| {
            *total = total.saturating_add(points);
            if *total > MAX_FLAT_POINTS {
                Err(SvgError::TooComplex)
            } else {
                Ok(())
            }
        };
        let (open, closed): (&[_], &[_]) = if shape.dashes.is_empty() {
            (&self.open, &self.closed)
        } else {
            let pattern = Dashes::of(shape);
            for line in &self.open {
                spend(pattern.count(line))?;
                pattern.cut(line, &mut dashes);
            }
            for ring in &self.closed {
                let mut line = ring.clone();
                line.extend(ring.first());
                spend(pattern.count(&line))?;
                pattern.cut(&line, &mut dashes);
            }
            for dash in &mut dashes {
                dash.dedup();
            }
            (&dashes, &[])
        };
        let points: usize = open.iter().chain(closed).map(Vec::len).sum();
        // Arcs only where the line turns; a curve's many points turn little.
        let ends = open.len().saturating_mul(turn);
        let bends: f64 = open.iter().chain(closed).map(|line| bend(line)).sum();
        let bends = (bends / std::f64::consts::TAU * turn as f64) as usize;
        spend(
            points
                .saturating_mul(2)
                .saturating_add(ends)
                .saturating_add(bends),
        )?;
        let drawn = open.iter().chain(closed).map(Vec::as_slice);
        if !edge_text::near_within(drawn, half.ceil() as Coord, MAX_NEAR) {
            return Err(SvgError::TooComplex);
        }
        let join = match shape.join {
            LineJoin::Miter => StrokeJoin::Miter {
                limit: f64::from(shape.miter_limit).max(1.0),
            },
            LineJoin::Round => StrokeJoin::Round,
            LineJoin::Bevel => StrokeJoin::Bevel,
        };
        let cap = match shape.cap {
            LineCap::Butt => StrokeCap::Butt,
            LineCap::Round => StrokeCap::Round,
            LineCap::Square => StrokeCap::Square,
        };
        Ok(edge_clip::stroke(
            open.iter().map(Vec::as_slice),
            closed.iter().map(Vec::as_slice),
            half,
            join,
            cap,
            arc,
        )?)
    }
}

/// How far a line turns altogether, in radians.
fn bend(line: &[Point2]) -> f64 {
    line.windows(3)
        .map(|p| {
            let a = [(p[1].x - p[0].x) as f64, (p[1].y - p[0].y) as f64];
            let b = [(p[2].x - p[1].x) as f64, (p[2].y - p[1].y) as f64];
            (a[0] * b[1] - a[1] * b[0])
                .atan2(a[0] * b[0] + a[1] * b[1])
                .abs()
        })
        .sum()
}

/// Whether a curve is a straight line, its handles at its thirds
/// (`is_line`).
fn is_line(p: &[[f32; 2]]) -> bool {
    (0..2).all(|axis| {
        let third = (p[3][axis] - p[0][axis]) / 3.0;
        (p[1][axis] - (p[0][axis] + third)).abs() < 1e-4
            && (p[2][axis] - (p[3][axis] - third)).abs() < 1e-4
    })
}

/// `flatten_cubic_bez`, in single precision as there. At the last level
/// the end is still put down, where the reference leaves the piece out.
fn flatten(points: &mut Vec<Point2>, tolerance: f32, [p1, p2, p3, p4]: [[f32; 2]; 4], level: u32) {
    let minus = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let det = |a: [f32; 2], b: [f32; 2]| (a[0] * b[1] - a[1] * b[0]).abs();
    let chord = minus(p4, p1);
    let off = det(minus(p2, p4), chord) + det(minus(p3, p4), chord);
    let bent = off * off >= tolerance * (chord[0] * chord[0] + chord[1] * chord[1]);
    // A chord of no length says nothing of how far the handles reach.
    let loops = chord == [0.0; 2] && {
        let reach = |p: [f32; 2]| {
            let d = minus(p, p1);
            d[0] * d[0] + d[1] * d[1]
        };
        reach(p2).max(reach(p3)) >= tolerance
    };
    if level <= 1 || !(if chord == [0.0; 2] { loops } else { bent }) {
        points.push(Point2 {
            x: p4[0].round() as Coord,
            y: p4[1].round() as Coord,
        });
        return;
    }
    let mid = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    let (p12, p23, p34) = (mid(p1, p2), mid(p2, p3), mid(p3, p4));
    let (p123, p234) = (mid(p12, p23), mid(p23, p34));
    let p1234 = mid(p123, p234);
    flatten(points, tolerance, [p1, p12, p123, p1234], level - 1);
    flatten(points, tolerance, [p1234, p234, p34, p4], level - 1);
}

/// A dash pattern and where in it a line starts (`DashesParam`).
struct Dashes {
    lengths: Vec<f64>,
    /// The first one, what is left of it, and whether it is drawn.
    index: usize,
    left: f64,
    drawn: bool,
}

impl Dashes {
    fn of(shape: &Shape) -> Dashes {
        let lengths: Vec<f64> = shape
            .dashes
            .iter()
            .map(|dash| f64::from(*dash) * UNITS_PER_MM)
            .collect();
        let mut all: f64 = lengths.iter().sum();
        if lengths.len() % 2 == 1 {
            all *= 2.0;
        }
        let mut offset = (f64::from(shape.dash_offset) * UNITS_PER_MM).rem_euclid(all);
        let (mut index, mut drawn) = (0, true);
        while offset > lengths[index] {
            offset -= lengths[index];
            index = (index + 1) % lengths.len();
            drawn = !drawn;
        }
        Dashes {
            left: lengths[index] - offset,
            lengths,
            index,
            drawn,
        }
    }

    /// The most points the dashes of a line can have.
    fn count(&self, line: &[Point2]) -> usize {
        let long: f64 = line.windows(2).map(|p| distance(p[0], p[1])).sum();
        let mean = self.lengths.iter().sum::<f64>() / self.lengths.len() as f64;
        line.len()
            .saturating_add((long / mean * 2.0) as usize)
            .saturating_add(2 * self.lengths.len())
    }

    /// `to_dashes`.
    fn cut(&self, line: &[Point2], out: &mut Vec<Vec<Point2>>) {
        let (mut index, mut left, mut drawn) = (self.index, self.left, self.drawn);
        let mut dash: Vec<Point2> = Vec::new();
        for ends in line.windows(2) {
            let long = distance(ends[0], ends[1]);
            let at = |along: f64| {
                let share = along / long;
                Point2 {
                    x: ends[0].x + ((ends[1].x - ends[0].x) as f64 * share).round() as Coord,
                    y: ends[0].y + ((ends[1].y - ends[0].y) as f64 * share).round() as Coord,
                }
            };
            if drawn && dash.is_empty() {
                dash.push(ends[0]);
            }
            let mut done = 0.0;
            while left < long - done {
                done += left;
                if drawn {
                    dash.push(at(done));
                    out.push(std::mem::take(&mut dash));
                } else {
                    dash.push(at(done));
                }
                drawn = !drawn;
                index = (index + 1) % self.lengths.len();
                left = self.lengths[index];
            }
            left -= long - done;
            if drawn {
                dash.push(ends[1]);
            }
        }
        if drawn && !dash.is_empty() {
            out.push(dash);
        }
    }
}

fn distance(a: Point2, b: Point2) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    (dx * dx + dy * dy).sqrt()
}
