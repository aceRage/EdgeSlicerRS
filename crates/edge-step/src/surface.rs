//! Surfaces of a STEP file, by their two parameters as ISO 10303-42 gives
//! them. The normal is the slope along `u` across that along `v`.

use std::f64::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use crate::curve::Curve;
use crate::math::{Frame, P2, P3, add, cross, distance, dot, length, plus, sub, times, unit};
use crate::spline::SplineSurface;

/// A row of the parameter plane that is one point in space: the ends of a
/// sphere's axis, the tip of a cone, the narrow end of a spline.
#[derive(Clone, Copy, Debug)]
pub struct Pole {
    /// Which parameter stands still along it.
    pub fixed: usize,
    pub at: f64,
    pub point: P3,
}

#[derive(Clone, Debug)]
pub enum Surface {
    Plane(Frame),
    Cylinder {
        frame: Frame,
        radius: f64,
    },
    /// `slope` is the tangent of half its opening.
    Cone {
        frame: Frame,
        radius: f64,
        slope: f64,
    },
    Sphere {
        frame: Frame,
        radius: f64,
    },
    Torus {
        frame: Frame,
        major: f64,
        minor: f64,
    },
    Extrusion {
        curve: Arc<Curve>,
        along: P3,
    },
    /// `u` turns about the frame's `z`, `v` runs along the curve.
    Revolution {
        curve: Arc<Curve>,
        frame: Frame,
    },
    Spline(Box<Net>),
    Offset {
        base: Arc<Surface>,
        by: f64,
    },
}

/// A spline surface with what is asked of it again and again.
#[derive(Clone, Debug)]
pub struct Net {
    surface: SplineSurface,
    periods: [Option<f64>; 2],
    poles: Vec<Pole>,
    /// Places over the whole of it, to start a search from.
    seeds: Vec<(P2, P3)>,
}

impl Net {
    pub fn new(surface: SplineSurface) -> Self {
        let domains = [surface.u.domain(), surface.v.domain()];
        let places = |knots: &crate::spline::Knots| {
            let breaks = knots.breaks();
            let each = (48 / breaks.len()).clamp(2, 12);
            let mut places: Vec<f64> = (breaks.windows(2))
                .flat_map(|pair| {
                    let (from, to) = (pair[0], pair[1]);
                    (0..each).map(move |k| from + (to - from) * k as f64 / each as f64)
                })
                .collect();
            places.push(breaks[breaks.len() - 1]);
            places
        };
        let (us, vs) = (places(&surface.u), places(&surface.v));
        let mut seeds = Vec::with_capacity(us.len() * vs.len());
        for &u in &us {
            seeds.extend(vs.iter().map(|&v| ([u, v], surface.at(u, v).0)));
        }
        let start = seeds[0].1;
        let size = (seeds.iter())
            .map(|(_, point)| distance(*point, start))
            .fold(0.0, f64::max);
        let near = 1e-6 * size + 1e-7;
        let point = |fixed: usize, at: f64, free: f64| {
            if fixed == 0 {
                surface.at(at, free).0
            } else {
                surface.at(free, at).0
            }
        };
        let along = |fixed: usize| {
            let (from, to) = domains[1 - fixed];
            (0..=16).map(move |k| from + (to - from) * f64::from(k) / 16.0)
        };
        let mut poles = Vec::new();
        let mut periods = [None; 2];
        for fixed in 0..2 {
            let (from, to) = domains[fixed];
            let mut narrow = [false; 2];
            for (side, at) in [from, to].into_iter().enumerate() {
                let first = point(fixed, at, domains[1 - fixed].0);
                narrow[side] =
                    along(fixed).all(|free| distance(point(fixed, at, free), first) < near);
                if narrow[side] {
                    poles.push(Pole {
                        fixed,
                        at,
                        point: first,
                    });
                }
            }
            let closed = along(fixed)
                .all(|free| distance(point(fixed, from, free), point(fixed, to, free)) < near);
            if closed && !narrow[0] {
                periods[fixed] = Some(to - from);
            }
        }
        Self {
            surface,
            periods,
            poles,
            seeds,
        }
    }
}

/// What is left of a slope where it vanishes.
fn around(u: f64, (from, to): (f64, f64), period: Option<f64>) -> f64 {
    if u >= from && u <= to {
        return u;
    }
    match period {
        Some(period) => from + (u - from).rem_euclid(period),
        None => u.clamp(from, to),
    }
}

impl Surface {
    /// The point and its slopes along `u` and `v`.
    pub fn at(&self, u: f64, v: f64) -> (P3, P3, P3) {
        match self {
            Surface::Plane(frame) => (frame.point(u, v, 0.0), frame.x, frame.y),
            Surface::Cylinder { frame, radius } => {
                let (sin, cos) = u.sin_cos();
                (
                    frame.point(radius * cos, radius * sin, v),
                    frame.direction(-radius * sin, radius * cos, 0.0),
                    frame.z,
                )
            }
            Surface::Cone {
                frame,
                radius,
                slope,
            } => {
                let (sin, cos) = u.sin_cos();
                let wide = radius + v * slope;
                (
                    frame.point(wide * cos, wide * sin, v),
                    frame.direction(-wide * sin, wide * cos, 0.0),
                    frame.direction(slope * cos, slope * sin, 1.0),
                )
            }
            Surface::Sphere { frame, radius } => {
                let (sin, cos) = u.sin_cos();
                let (up, out) = v.sin_cos();
                (
                    frame.point(radius * out * cos, radius * out * sin, radius * up),
                    frame.direction(-radius * out * sin, radius * out * cos, 0.0),
                    frame.direction(-radius * up * cos, -radius * up * sin, radius * out),
                )
            }
            Surface::Torus {
                frame,
                major,
                minor,
            } => {
                let (sin, cos) = u.sin_cos();
                let (up, out) = v.sin_cos();
                let wide = major + minor * out;
                (
                    frame.point(wide * cos, wide * sin, minor * up),
                    frame.direction(-wide * sin, wide * cos, 0.0),
                    frame.direction(-minor * up * cos, -minor * up * sin, minor * out),
                )
            }
            Surface::Extrusion { curve, along } => {
                let (point, slope) = curve.at(u);
                (plus(point, *along, v), slope, *along)
            }
            Surface::Revolution { curve, frame } => {
                let (sin, cos) = u.sin_cos();
                let (point, slope) = curve.at(v);
                let [x, y, z] = frame.local(point);
                let along = [
                    dot(slope, frame.x),
                    dot(slope, frame.y),
                    dot(slope, frame.z),
                ];
                let (tx, ty) = (x * cos - y * sin, x * sin + y * cos);
                (
                    frame.point(tx, ty, z),
                    frame.direction(-ty, tx, 0.0),
                    frame.direction(
                        along[0] * cos - along[1] * sin,
                        along[0] * sin + along[1] * cos,
                        along[2],
                    ),
                )
            }
            Surface::Spline(net) => net.surface.at(
                around(u, net.surface.u.domain(), net.periods[0]),
                around(v, net.surface.v.domain(), net.periods[1]),
            ),
            Surface::Offset { base, by } => {
                let domain = base.domain();
                let periods = base.periods();
                let small = domain.map(|(from, to)| {
                    let wide = to - from;
                    if wide.is_finite() { wide * 1e-6 } else { 1e-5 }
                });
                let point = |u: f64, v: f64| {
                    let (point, by_u, by_v) = base.at(u, v);
                    let normal = unit(cross(by_u, by_v))
                        .filter(|_| length(by_u) > 1e-9 && length(by_v) > 1e-9);
                    // In a pole the normal is that of a place right by it.
                    let normal = normal.or_else(|| {
                        let inward = |at: f64, axis: usize| {
                            let (from, to) = domain[axis];
                            let middle = 0.5 * (from + to);
                            if middle.is_finite() {
                                at + small[axis] * (middle - at).signum()
                            } else {
                                at + small[axis]
                            }
                        };
                        base.normal(inward(u, 0), inward(v, 1))
                    });
                    normal.map_or(point, |normal| plus(point, normal, *by))
                };
                // Slopes from two places as far apart as the domain lets them.
                let ends = |at: f64, axis: usize| {
                    let (from, to) = (at - small[axis], at + small[axis]);
                    if periods[axis].is_some() {
                        (from, to)
                    } else {
                        (from.max(domain[axis].0), to.min(domain[axis].1))
                    }
                };
                let (u0, u1) = ends(u, 0);
                let (v0, v1) = ends(v, 1);
                (
                    point(u, v),
                    times(sub(point(u1, v), point(u0, v)), 1.0 / (u1 - u0)),
                    times(sub(point(u, v1), point(u, v0)), 1.0 / (v1 - v0)),
                )
            }
        }
    }

    pub fn normal(&self, u: f64, v: f64) -> Option<P3> {
        let (_, by_u, by_v) = self.at(u, v);
        let normal = cross(by_u, by_v);
        // Close to a pole the slope along it all but vanishes.
        (length(normal) > 1e-9 * length(by_u) * length(by_v))
            .then(|| unit(normal))
            .flatten()
    }

    /// Between what each parameter runs, endless where nothing ends it.
    pub fn domain(&self) -> [(f64, f64); 2] {
        let endless = (f64::NEG_INFINITY, f64::INFINITY);
        let round = (0.0, TAU);
        match self {
            Surface::Plane(_) => [endless, endless],
            Surface::Cylinder { .. } | Surface::Cone { .. } => [round, endless],
            Surface::Sphere { .. } => [round, (-FRAC_PI_2, FRAC_PI_2)],
            Surface::Torus { .. } => [round, round],
            Surface::Extrusion { curve, .. } => [curve.domain().unwrap_or(endless), endless],
            Surface::Revolution { curve, .. } => [round, curve.domain().unwrap_or(endless)],
            Surface::Spline(net) => [net.surface.u.domain(), net.surface.v.domain()],
            Surface::Offset { base, .. } => base.domain(),
        }
    }

    /// After how much each parameter is back where it was.
    pub fn periods(&self) -> [Option<f64>; 2] {
        match self {
            Surface::Plane(_) => [None, None],
            Surface::Cylinder { .. } | Surface::Cone { .. } | Surface::Sphere { .. } => {
                [Some(TAU), None]
            }
            Surface::Torus { .. } => [Some(TAU), Some(TAU)],
            Surface::Extrusion { curve, .. } => [curve.period(), None],
            Surface::Revolution { curve, .. } => [Some(TAU), curve.period()],
            Surface::Spline(net) => net.periods,
            Surface::Offset { base, .. } => base.periods(),
        }
    }

    /// Points all over a surface that may go anywhere between its edges.
    pub fn samples(&self) -> Vec<P3> {
        match self {
            Surface::Spline(net) => net.seeds.iter().map(|(_, point)| *point).collect(),
            Surface::Offset { base, .. } => base.samples(),
            _ => vec![],
        }
    }

    pub fn poles(&self) -> Vec<Pole> {
        match self {
            Surface::Cone {
                frame,
                radius,
                slope,
            } if *slope != 0.0 => {
                let at = -radius / slope;
                vec![Pole {
                    fixed: 1,
                    at,
                    point: frame.point(0.0, 0.0, at),
                }]
            }
            Surface::Sphere { frame, radius } => [-1.0, 1.0]
                .map(|side| Pole {
                    fixed: 1,
                    at: side * FRAC_PI_2,
                    point: frame.point(0.0, 0.0, side * radius),
                })
                .to_vec(),
            Surface::Revolution { curve, frame } => {
                let Some((from, to)) = curve.domain() else {
                    return vec![];
                };
                if curve.period().is_some() {
                    return vec![];
                }
                [from, to]
                    .into_iter()
                    .map(|at| (at, curve.at(at).0))
                    .filter(|(_, point)| {
                        let [x, y, _] = frame.local(*point);
                        x.hypot(y) < 1e-6
                    })
                    .map(|(at, point)| Pole {
                        fixed: 1,
                        at,
                        point,
                    })
                    .collect()
            }
            Surface::Spline(net) => net.poles.clone(),
            Surface::Offset { base, by } => {
                // Only where the normals of the row agree is it still a point.
                let mut poles = base.poles();
                poles.retain_mut(|pole| {
                    let [low, high] = [0.25, 0.75].map(|part| {
                        let (from, to) = base.domain()[1 - pole.fixed];
                        let free = if (to - from).is_finite() {
                            from + (to - from) * part
                        } else {
                            part
                        };
                        let place = if pole.fixed == 0 {
                            [pole.at, free]
                        } else {
                            [free, pole.at]
                        };
                        self.at(place[0], place[1]).0
                    });
                    pole.point = low;
                    distance(low, high) < 1e-5 * (1.0 + by.abs())
                });
                poles
            }
            _ => vec![],
        }
    }

    /// The parameters of a point on it, near `hint` where there is a choice,
    /// and how far off the surface the point lies.
    pub fn place(&self, point: P3, hint: Option<P2>) -> (P2, f64) {
        let turn = |x: f64, y: f64| {
            if x.hypot(y) < 1e-9 {
                hint.map_or(0.0, |hint| hint[0])
            } else {
                y.atan2(x)
            }
        };
        let place = match self {
            Surface::Plane(frame) => {
                let [x, y, _] = frame.local(point);
                [x, y]
            }
            Surface::Cylinder { frame, .. } => {
                let [x, y, z] = frame.local(point);
                [turn(x, y), z]
            }
            Surface::Cone {
                frame,
                radius,
                slope,
            } => {
                let [x, y, z] = frame.local(point);
                // Past the tip the radius is negative.
                if radius + z * slope < 0.0 {
                    [turn(-x, -y), z]
                } else {
                    [turn(x, y), z]
                }
            }
            Surface::Sphere { frame, .. } => {
                let [x, y, z] = frame.local(point);
                [turn(x, y), z.atan2(x.hypot(y))]
            }
            Surface::Torus { frame, major, .. } => {
                let [x, y, z] = frame.local(point);
                [turn(x, y), z.atan2(x.hypot(y) - major)]
            }
            Surface::Extrusion { curve, along } => {
                let up = times(*along, 1.0 / length(*along));
                let flat = |a: P3| plus(a, up, -dot(a, up));
                let (u, _) = curve.nearest(|at, slope| (flat(sub(at, point)), flat(slope)));
                let v = dot(sub(point, curve.at(u).0), up) / length(*along);
                [u, v]
            }
            Surface::Revolution { curve, frame } => {
                let [x, y, z] = frame.local(point);
                let wide = x.hypot(y);
                let (v, _) = curve.nearest(|at, slope| {
                    let [ax, ay, az] = frame.local(at);
                    let out = ax.hypot(ay);
                    let (sx, sy) = (dot(slope, frame.x), dot(slope, frame.y));
                    let grows = if out > 1e-12 {
                        (ax * sx + ay * sy) / out
                    } else {
                        sx.hypot(sy)
                    };
                    ([out - wide, az - z, 0.0], [grows, dot(slope, frame.z), 0.0])
                });
                let [ax, ay, _] = frame.local(curve.at(v).0);
                let u = if wide < 1e-9 || ax.hypot(ay) < 1e-9 {
                    hint.map_or(0.0, |hint| hint[0])
                } else {
                    y.atan2(x) - ay.atan2(ax)
                };
                [u, v]
            }
            Surface::Spline(net) => {
                if let Some(hint) = hint {
                    let (place, off) = self.searched(point, hint);
                    if off < 1e-4 {
                        return (place, off);
                    }
                }
                let mut near: Vec<(f64, P2)> = (net.seeds.iter())
                    .map(|&(place, at)| (distance(at, point), place))
                    .collect();
                let few = 6.min(near.len());
                near.select_nth_unstable_by(few - 1, |a, b| {
                    a.0.total_cmp(&b.0)
                        .then(a.1[0].total_cmp(&b.1[0]))
                        .then(a.1[1].total_cmp(&b.1[1]))
                });
                near.truncate(few);
                near.sort_by(|a, b| {
                    a.0.total_cmp(&b.0)
                        .then(a.1[0].total_cmp(&b.1[0]))
                        .then(a.1[1].total_cmp(&b.1[1]))
                });
                let mut best = ([0.0; 2], f64::INFINITY);
                for (_, seed) in near {
                    let found = self.searched(point, seed);
                    if found.1 < best.1 {
                        best = found;
                    }
                    if best.1 < 1e-9 {
                        break;
                    }
                }
                return best;
            }
            Surface::Offset { base, .. } => {
                let start = hint.unwrap_or_else(|| base.place(point, None).0);
                return self.searched(point, start);
            }
        };
        (place, distance(self.at(place[0], place[1]).0, point))
    }

    /// Walks from a place to where the point is nearest (Gauss and Newton).
    fn searched(&self, point: P3, start: P2) -> (P2, f64) {
        let domain = self.domain();
        let periods = self.periods();
        let mut place = start;
        let (mut at, mut by_u, mut by_v) = self.at(place[0], place[1]);
        let mut off = distance(at, point);
        for _ in 0..60 {
            let r = sub(at, point);
            let (uu, uv, vv) = (dot(by_u, by_u), dot(by_u, by_v), dot(by_v, by_v));
            let (ru, rv) = (dot(r, by_u), dot(r, by_v));
            // At an edge of the domain that the step runs over, only the
            // other parameter moves.
            let square = uu * vv - uv * uv;
            let mut step = if square > 1e-14 * uu * vv {
                [(uv * rv - vv * ru) / square, (uv * ru - uu * rv) / square]
            } else if uu >= vv && uu > 0.0 {
                [-ru / uu, 0.0]
            } else if vv > 0.0 {
                [0.0, -rv / vv]
            } else {
                break;
            };
            for (axis, along, other) in [(0, rv, vv), (1, ru, uu)] {
                let (low, high) = domain[axis];
                let out = |c: f64| {
                    periods[axis].is_none()
                        && ((place[axis] <= low && c < 0.0) || (place[axis] >= high && c > 0.0))
                };
                if out(step[axis]) {
                    step[axis] = 0.0;
                    step[1 - axis] = if other > 0.0 { -along / other } else { 0.0 };
                }
            }
            // By a pole a step may be any number of turns long; the whole
            // ones lead nowhere but lose the place its digits.
            for (step, period) in step.iter_mut().zip(periods) {
                if let Some(period) = period {
                    *step %= period;
                }
            }
            let mut better = false;
            for _ in 0..16 {
                let mut next = add([place[0], place[1], 0.0], [step[0], step[1], 0.0]);
                for axis in 0..2 {
                    if periods[axis].is_none() {
                        next[axis] = next[axis].clamp(domain[axis].0, domain[axis].1);
                    }
                }
                let found = self.at(next[0], next[1]);
                let far = distance(found.0, point);
                if far < off {
                    place = [next[0], next[1]];
                    (at, by_u, by_v) = found;
                    off = far;
                    better = true;
                    break;
                }
                step = step.map(|c| c * 0.5);
            }
            if !better || off < 1e-13 {
                break;
            }
        }
        (place, off)
    }

    /// Beside a surface, by its normal. An elementary one stays one.
    pub fn offset(self: &Arc<Self>, by: f64) -> Surface {
        match &**self {
            Surface::Plane(frame) => Surface::Plane(Frame {
                origin: plus(frame.origin, frame.z, by),
                ..*frame
            }),
            &Surface::Cylinder { frame, radius } if radius + by > 0.0 => Surface::Cylinder {
                frame,
                radius: radius + by,
            },
            &Surface::Sphere { frame, radius } if radius + by > 0.0 => Surface::Sphere {
                frame,
                radius: radius + by,
            },
            &Surface::Torus {
                frame,
                major,
                minor,
            } if minor + by > 0.0 && minor + by < major => Surface::Torus {
                frame,
                major,
                minor: minor + by,
            },
            _ => Surface::Offset {
                base: self.clone(),
                by,
            },
        }
    }

    /// A curve moved along a vector. A line gives a plane and a circle that
    /// stands square to the way a cylinder, which are read off exactly.
    pub fn extruded(curve: Arc<Curve>, along: P3) -> Result<(Surface, bool), String> {
        let Some(up) = unit(along) else {
            return Err("an extrusion that goes nowhere".into());
        };
        let plain = match &*curve {
            Curve::Line {
                origin,
                along: line,
            } => {
                if unit(cross(*line, up))
                    .is_none_or(|_| length(cross(*line, up)) < 1e-9 * length(*line))
                {
                    return Err("a line extruded along itself".into());
                }
                Some(Surface::Plane(Frame::new(
                    *origin,
                    Some(cross(*line, up)),
                    Some(*line),
                )))
            }
            Curve::Circle { frame, radius } if length(cross(frame.z, up)) < 1e-9 => {
                Some(Surface::Cylinder {
                    frame: Frame::new(frame.origin, Some(up), Some(frame.x)),
                    radius: *radius,
                })
            }
            _ => None,
        };
        let general = Surface::Extrusion { curve, along };
        Ok(general.made_plain(plain, [0.3, 0.4]))
    }

    /// A curve turned about an axis (the frame's `z`), read off as a plane,
    /// cylinder, cone, sphere or torus where it is one.
    pub fn revolved(curve: Arc<Curve>, axis: Frame) -> (Surface, bool) {
        let mut look = [0.3, 0.4];
        // An arc is as good as its circle: the face says how much of it.
        let whole = match &*curve {
            Curve::Part { curve, .. } if matches!(**curve, Curve::Circle { .. }) => curve,
            _ => &curve,
        };
        let plain = match &**whole {
            Curve::Line {
                origin,
                along: line,
            } => {
                let along = unit(*line).unwrap_or(axis.z);
                let [x, y, z] = axis.local(*origin);
                let run = [dot(along, axis.x), dot(along, axis.y), dot(along, axis.z)];
                let skew = (x * run[1] - y * run[0]).abs();
                if run[0].hypot(run[1]) < 1e-9 {
                    Some(Surface::Cylinder {
                        frame: axis,
                        radius: x.hypot(y),
                    })
                } else if skew > 1e-7 {
                    None
                } else if run[2].abs() < 1e-9 {
                    Some(Surface::Plane(Frame {
                        origin: axis.point(0.0, 0.0, z),
                        ..axis
                    }))
                } else {
                    // Where the line meets the axis, and half a unit further.
                    let wide = run[0].hypot(run[1]);
                    let to_axis = -(x * run[0] + y * run[1]) / (wide * wide);
                    let tip = z + to_axis * run[2];
                    look[1] = (to_axis + 1.0) / length(*line);
                    Some(Surface::Cone {
                        frame: Frame {
                            origin: axis.point(0.0, 0.0, tip),
                            ..axis
                        },
                        radius: 0.0,
                        slope: wide / run[2].abs(),
                    })
                }
            }
            Curve::Circle { frame, radius } => {
                let [x, y, z] = axis.local(frame.origin);
                let off = x.hypot(y);
                let origin = axis.point(0.0, 0.0, z);
                let upright = dot(frame.z, axis.z).abs() < 1e-9;
                let in_plane = dot(sub(frame.origin, origin), frame.z).abs() < 1e-7;
                let turned = Frame { origin, ..axis };
                if upright && off < 1e-7 {
                    Some(Surface::Sphere {
                        frame: turned,
                        radius: *radius,
                    })
                } else if upright && in_plane && off > *radius {
                    Some(Surface::Torus {
                        frame: turned,
                        major: off,
                        minor: *radius,
                    })
                } else {
                    None
                }
            }
            _ => None,
        };
        let curve = match &plain {
            Some(_) => curve,
            None => one_side(&curve, &axis).unwrap_or(curve),
        };
        let general = Surface::Revolution { curve, frame: axis };
        general.made_plain(plain, look)
    }

    /// The elementary form of a surface where there is one that holds the
    /// same points, and whether its normal looks the other way.
    fn made_plain(self, plain: Option<Surface>, look: P2) -> (Surface, bool) {
        let Some(plain) = plain else {
            return (self, false);
        };
        let (point, _, _) = self.at(look[0], look[1]);
        let (place, off) = plain.place(point, None);
        match (
            self.normal(look[0], look[1]),
            plain.normal(place[0], place[1]),
        ) {
            (Some(own), Some(other)) if off < 1e-6 && dot(own, other).abs() > 0.999 => {
                (plain, dot(own, other) < 0.0)
            }
            _ => (self, false),
        }
    }
}

/// A closed curve that is the same on both sides of an axis in its plane, an
/// ellipse about its own axis, covers what it is turned to twice. Half of it,
/// from the axis to the axis, does.
fn one_side(curve: &Arc<Curve>, axis: &Frame) -> Option<Arc<Curve>> {
    const LOOKS: u32 = 256;
    let period = curve.period()?;
    let (start, _) = curve.domain()?;
    let local = |t: f64| axis.local(curve.at(t).0);
    let place = |k: u32| start + period * f64::from(k) / f64::from(LOOKS);
    let far = (0..LOOKS)
        .map(|k| local(place(k)))
        .max_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])))?;
    let size = far[0].hypot(far[1]);
    let (x, y) = (far[0] / size, far[1] / size);
    let side = |t: f64| {
        let [a, b, _] = local(t);
        a * x + b * y
    };
    let mut ends = Vec::new();
    for k in 0..LOOKS {
        let [a, b, _] = local(place(k));
        // Not in one plane with the axis.
        if (a * y - b * x).abs() > 1e-6 * size.max(1.0) {
            return None;
        }
        // Looked at between the places, so that none falls on the axis.
        let (mut low, mut high) = (place(k), place(k + 1));
        let from = side(low);
        if (from > 0.0) == (side(high) > 0.0) {
            continue;
        }
        for _ in 0..80 {
            let middle = 0.5 * (low + high);
            if (side(middle) > 0.0) == (from > 0.0) {
                low = middle;
            } else {
                high = middle;
            }
        }
        ends.push(0.5 * (low + high));
    }
    let [from, to] = ends[..] else {
        return None;
    };
    // The other side has to be the same one.
    for part in 1..8 {
        let [a, b, z] = local(from + (to - from) * f64::from(part) / 8.0);
        if curve.locate(axis.point(-a, -b, z)).1 > 1e-6 * size.max(1.0) {
            return None;
        }
    }
    Some(Arc::new(Curve::Part {
        curve: curve.clone(),
        from,
        to,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spline::weighted;

    fn tilted() -> Frame {
        Frame::new(
            [3.0, -2.0, 7.0],
            Some([1.0, 2.0, 2.0]),
            Some([0.0, 1.0, 0.0]),
        )
    }

    fn bent() -> Surface {
        let points: Vec<_> = (0..5)
            .flat_map(|i| {
                (0..4).map(move |j| {
                    let (x, y) = (f64::from(i) * 4.0, f64::from(j) * 5.0);
                    weighted(
                        [x, y, (x * 0.4).sin() * 3.0 + y * y * 0.05],
                        1.0 + 0.2 * f64::from(j),
                    )
                })
            })
            .collect();
        let row = |count| crate::spline::default_knots("QUASI_UNIFORM", 3, count).unwrap();
        Surface::Spline(Box::new(Net::new(
            SplineSurface::new([3, 3], [row(5), row(4)], [5, 4], points).unwrap(),
        )))
    }

    fn every() -> Vec<Surface> {
        let frame = tilted();
        let arc = Curve::Part {
            curve: Arc::new(Curve::Ellipse {
                frame: Frame::new([12.0, 0.0, 0.0], Some([0.0, 1.0, 0.0]), None),
                half: [4.0, 2.0],
            }),
            from: 0.3,
            to: 2.0,
        };
        vec![
            Surface::Plane(frame),
            Surface::Cylinder { frame, radius: 4.0 },
            Surface::Cone {
                frame,
                radius: 9.0,
                slope: -0.5,
            },
            Surface::Sphere { frame, radius: 5.0 },
            Surface::Torus {
                frame,
                major: 8.0,
                minor: 2.0,
            },
            Surface::Extrusion {
                curve: Arc::new(arc.clone()),
                along: [0.5, 3.0, 1.0],
            },
            Surface::Revolution {
                curve: Arc::new(arc),
                frame: Frame::HOME,
            },
            bent(),
            Surface::Offset {
                base: Arc::new(bent()),
                by: 0.7,
            },
        ]
    }

    #[test]
    fn slopes_are_those_of_the_points() {
        for surface in every() {
            let (u, v) = (0.41, 0.63);
            let (_, by_u, by_v) = surface.at(u, v);
            let step = 1e-5;
            let along_u = sub(surface.at(u + step, v).0, surface.at(u - step, v).0);
            let along_v = sub(surface.at(u, v + step).0, surface.at(u, v - step).0);
            assert!(
                distance(by_u, times(along_u, 0.5 / step)) < 1e-3,
                "{surface:?}"
            );
            assert!(
                distance(by_v, times(along_v, 0.5 / step)) < 1e-3,
                "{surface:?}"
            );
        }
    }

    #[test]
    fn a_point_is_placed_where_it_came_from() {
        for surface in every() {
            for (u, v) in [(0.2, 0.3), (0.9, 0.7), (0.5, 0.05)] {
                let (point, _, _) = surface.at(u, v);
                let ([found_u, found_v], off) = surface.place(point, None);
                assert!(off < 1e-8, "{off} {surface:?}");
                assert!(
                    (found_u - u).abs() < 1e-6 && (found_v - v).abs() < 1e-6,
                    "{found_u} {found_v} {surface:?}"
                );
            }
        }
    }

    #[test]
    fn swept_lines_and_circles_are_elementary() {
        let line = |origin, along| Arc::new(Curve::Line { origin, along });
        let circle = |origin, axis| {
            Arc::new(Curve::Circle {
                frame: Frame::new(origin, Some(axis), None),
                radius: 2.0,
            })
        };
        let up = [0.0, 0.0, 1.0];
        type Test = fn(&Surface) -> bool;
        let swept: Vec<(Arc<Curve>, Test)> = vec![
            (
                line([5.0, 0.0, 0.0], [0.0, 0.0, 3.0]),
                |s| matches!(s, Surface::Cylinder { radius, .. } if (radius - 5.0).abs() < 1e-12),
            ),
            (line([5.0, 0.0, 0.0], [2.0, 0.0, 0.0]), |s| {
                matches!(s, Surface::Plane(_))
            }),
            (
                line([5.0, 0.0, 0.0], [-2.0, 0.0, 2.0]),
                |s| matches!(s, Surface::Cone { slope, .. } if (slope - 1.0).abs() < 1e-12),
            ),
            (line([5.0, 0.0, 0.0], [0.0, 1.0, 1.0]), |s| {
                matches!(s, Surface::Revolution { .. })
            }),
            (circle([0.0, 0.0, 4.0], [0.0, 1.0, 0.0]), |s| {
                matches!(s, Surface::Sphere { .. })
            }),
            (circle([6.0, 0.0, 4.0], [0.0, -1.0, 0.0]), |s| {
                matches!(s, Surface::Torus { .. })
            }),
        ];
        for (curve, is) in swept {
            let own = Surface::Revolution {
                curve: curve.clone(),
                frame: Frame::HOME,
            };
            let (surface, turned) = Surface::revolved(curve, Frame::HOME);
            assert!(is(&surface), "{surface:?}");
            let (point, by_u, by_v) = own.at(0.3, 0.7);
            let (place, off) = surface.place(point, None);
            assert!(off < 1e-9, "{surface:?} {off}");
            let same = dot(
                cross(by_u, by_v),
                surface.normal(place[0], place[1]).unwrap(),
            ) > 0.0;
            assert_eq!(same, !turned, "{surface:?}");
        }
        let (surface, _) =
            Surface::extruded(circle([1.0, 2.0, 0.0], up), [0.0, 0.0, -3.0]).unwrap();
        assert!(matches!(surface, Surface::Cylinder { .. }));
        assert!(Surface::extruded(line([0.0; 3], up), up).is_err());
        assert!(Surface::extruded(line([0.0; 3], up), [0.0; 3]).is_err());
    }

    #[test]
    fn a_spline_knows_where_it_closes() {
        // A quarter arc from pole to pole of the unit sphere, turned: the
        // usual rational net of nine by three.
        let half = 0.5f64.sqrt();
        let ring = [
            (1.0, 0.0, 1.0),
            (1.0, 1.0, half),
            (0.0, 1.0, 1.0),
            (-1.0, 1.0, half),
            (-1.0, 0.0, 1.0),
            (-1.0, -1.0, half),
            (0.0, -1.0, 1.0),
            (1.0, -1.0, half),
            (1.0, 0.0, 1.0),
        ];
        let side = [(0.0, -1.0, 1.0), (1.0, -1.0, half), (1.0, 0.0, 1.0)];
        let points = ring
            .iter()
            .flat_map(|&(x, y, w)| side.map(|(out, z, wv)| weighted([x * out, y * out, z], w * wv)))
            .collect();
        let around = vec![0.0, 0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0, 4.0];
        let net = Net::new(
            SplineSurface::new(
                [2, 2],
                [around, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]],
                [9, 3],
                points,
            )
            .unwrap(),
        );
        let surface = Surface::Spline(Box::new(net));
        assert_eq!(surface.periods(), [Some(4.0), None]);
        let poles = surface.poles();
        assert_eq!(poles.len(), 1);
        assert!(poles[0].fixed == 1 && poles[0].at == 0.0);
        assert!(distance(poles[0].point, [0.0, 0.0, -1.0]) < 1e-15);
        // It runs on over the seam.
        assert!(distance(surface.at(4.1, 0.5).0, surface.at(0.1, 0.5).0) < 1e-12);
    }
}
