//! Rounding off an outline's concave corners by filling them, never by
//! taking away (MutablePolygon.cpp `smooth_outward`, there adapted from
//! Cura): where two branches of a tree meet, the notch between them is
//! filled up to a line's width across, so the walls run round it instead of
//! into it.

use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};

use crate::tree::geometry::Polys;

/// The reference's `SCALED_EPSILON`.
const EPS: i64 = 100;

type V = (i64, i64);

fn sub(a: V, b: V) -> V {
    (a.0 - b.0, a.1 - b.1)
}
fn cross(a: V, b: V) -> i64 {
    a.0 * b.1 - a.1 * b.0
}
fn dot(a: V, b: V) -> i64 {
    a.0 * b.0 + a.1 * b.1
}
fn norm2(a: V) -> i64 {
    dot(a, a)
}
fn along(a: V, v: V, t: f64) -> V {
    (
        a.0 + (v.0 as f64 * t) as Coord,
        a.1 + (v.1 as f64 * t) as Coord,
    )
}

/// An outline as a ring of points to take out and put in, with the stretch
/// of it that has not been looked at yet (`first` to `last`).
struct Ring {
    points: Vec<(V, usize, usize)>,
    head: usize,
    size: usize,
    todo: Option<(usize, usize)>,
}

impl Ring {
    fn new(polygon: &Polygon) -> Self {
        let n = polygon.points.len();
        Self {
            points: (polygon.points.iter().enumerate())
                .map(|(i, p)| ((p.x, p.y), (i + n - 1) % n, (i + 1) % n))
                .collect(),
            head: 0,
            size: n,
            todo: (n > 0).then(|| (0, n - 1)),
        }
    }
    fn at(&self, i: usize) -> V {
        self.points[i].0
    }
    fn prev(&self, i: usize) -> usize {
        self.points[i].1
    }
    fn next(&self, i: usize) -> usize {
        self.points[i].2
    }
    /// Takes a point out; the one after it.
    fn remove(&mut self, i: usize) -> usize {
        let (_, prev, next) = self.points[i];
        self.points[prev].2 = next;
        self.points[next].1 = prev;
        self.size -= 1;
        if self.head == i {
            self.head = next;
        }
        next
    }
    /// Puts a point in before `i`; where it is.
    fn insert(&mut self, i: usize, point: V) -> usize {
        let prev = self.prev(i);
        let new = self.points.len();
        self.points.push((point, prev, i));
        self.points[prev].2 = new;
        self.points[i].1 = new;
        self.size += 1;
        new
    }
    fn drop_first(&mut self) {
        if let Some((first, last)) = self.todo {
            self.todo = (first != last).then(|| (self.next(first), last));
        }
    }
    fn remove_front(&mut self, i: usize) -> usize {
        if self.todo.is_some_and(|(first, _)| first == i) {
            self.drop_first();
        }
        self.remove(i)
    }
    fn remove_back(&mut self, i: usize) -> usize {
        if let Some((first, last)) = self.todo
            && last == i
        {
            self.todo = (first != last).then(|| (first, self.prev(last)));
        }
        self.remove(i)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Free,
    Blocked,
    Far,
}

/// `clip_narrow_corner`: the corner at `p1` has been cut off between `i0`
/// and `i2`, closer together than `reach`; goes on cutting along both sides
/// of the notch as long as the cut is shorter than `reach`. True when the
/// ring is done with: nothing or a lone triangle is left.
fn close_notch(ring: &mut Ring, p1: V, ends: (usize, usize), mut now: i64, reach: i64) -> bool {
    use Side::{Blocked, Far, Free};
    let (mut i0, mut i2) = ends;
    let reach2 = reach * reach;
    let (mut forward, mut backward) = (Free, Free);
    let (mut p0, mut p2) = (ring.at(i0), ring.at(i2));
    let (mut p02, mut p22) = ((0, 0), (0, 0));
    let mut next = 0;
    while ring.size >= 3 {
        if forward == Far && backward == Far {
            p02 = ring.at(ring.prev(i0));
            p22 = ring.at(ring.next(i2));
            let d2 = norm2(sub(p22, p02));
            if d2 > reach2 {
                // It gets wider from here.
                next = d2;
                break;
            }
            let after = ring.remove_back(i0);
            i0 = ring.prev(after);
            i2 = ring.remove_front(i2);
            if ring.size <= 2 {
                return true;
            }
            (forward, backward) = (Free, Free);
            (now, p0, p2) = (d2, p02, p22);
        } else if forward != Free && backward != Free {
            break;
        }
        if forward == Free && (backward != Free || norm2(sub(p2, p1)) < norm2(sub(p0, p1))) {
            p22 = ring.at(ring.next(i2));
            if cross(sub(p2, p0), sub(p22, p0)) > 0 {
                forward = Blocked;
            } else {
                let d2 = norm2(sub(p22, p0));
                if d2 > reach2 {
                    forward = Far;
                    next = d2;
                } else {
                    i2 = ring.remove_front(i2);
                    (p2, now) = (p22, d2);
                }
            }
        } else {
            p02 = ring.at(ring.prev(i0));
            if cross(sub(p02, p2), sub(p0, p2)) > 0 {
                backward = Blocked;
            } else {
                let d2 = norm2(sub(p2, p02));
                if d2 > reach2 {
                    backward = Far;
                    next = d2;
                } else {
                    let after = ring.remove_back(i0);
                    i0 = ring.prev(after);
                    (p0, now) = (p02, d2);
                }
            }
        }
    }
    if ring.size <= 3 {
        if ring.size < 3 || (forward == Far && backward == Far) {
            ring.size = 0;
        }
        return true;
    }
    let short = (reach - EPS) * (reach - EPS);
    if (forward == Blocked && backward == Blocked) || now > short {
        // Filled; the last cut stays.
    } else if next < short {
        // No tiny edges.
        if forward == Far {
            ring.remove_back(i0);
        }
        if backward == Far {
            ring.remove_front(i2);
        }
        if ring.size <= 2 {
            return true;
        }
    } else if forward == Blocked || backward == Blocked {
        // One side goes on, the other does not: along the first to where the
        // cut is `reach` long.
        let (moved, v, d) = if forward == Far {
            (i2, sub(p22, p2), sub(p2, p0))
        } else {
            (i0, sub(p02, p0), sub(p0, p2))
        };
        let a = norm2(v) as f64;
        let b = 2.0 * dot(d, v) as f64;
        let u = (b * b - 4.0 * a * (norm2(d) as f64 - reach2 as f64)).max(0.0);
        let t = (u.sqrt() - b) / (2.0 * a);
        ring.points[moved].0 = along(ring.at(moved), v, t);
    } else {
        // Wider on both sides: the last cut is put where it is `reach` long.
        let current = (now as f64).sqrt();
        let t = (reach as f64 - current) / ((next as f64).sqrt() - current);
        ring.points[i0].0 = along(ring.at(i0), sub(p02, p0), t);
        ring.points[i2].0 = along(ring.at(i2), sub(p22, p2), t);
    }
    false
}

/// One outline, `None` when nothing of it is left (a hole filled).
fn smoothed(polygon: &Polygon, reach: i64) -> Option<Polygon> {
    if polygon.points.len() < 3 {
        return None;
    }
    let mut ring = Ring::new(polygon);
    // Points closer than 0.01 mm to the one before them.
    let close = (scaled(0.01) as f64).powi(2);
    let mut i = ring.next(ring.head);
    while i != ring.head {
        let near = (norm2(sub(ring.at(i), ring.at(ring.prev(i)))) as f64) < close;
        i = if near { ring.remove(i) } else { ring.next(i) };
    }
    ring.todo = Some((ring.head, ring.prev(ring.head)));

    let reach2 = reach * reach;
    let reach2_over = (reach + EPS) * (reach + EPS);
    while ring.size > 2 {
        let Some((i1, _)) = ring.todo else { break };
        ring.drop_first();
        let (i0, i2) = (ring.prev(i1), ring.next(i1));
        let (p0, p1, p2) = (ring.at(i0), ring.at(i1), ring.at(i2));
        let (mut v1, mut v2) = (sub(p0, p1), sub(p2, p1));
        if cross(v1, v2) <= 0 {
            continue;
        }
        let d = dot(v1, v2);
        let (mut l1, mut l2) = (norm2(v1) as f64, norm2(v2) as f64);
        // Sharper than 135 degrees.
        if d <= 0 && (d as f64).powi(2) * 2.0 >= l1 * l2 {
            continue;
        }
        let across = norm2(sub(p2, p0));
        ring.remove(i1);
        if across < reach2 {
            if close_notch(&mut ring, p1, (i0, i2), across, reach) {
                return outline(&ring);
            }
            continue;
        }
        if across <= reach2_over {
            continue;
        }
        let swap = l1 > l2;
        if swap {
            (v1, v2) = (v2, v1);
            (l1, l2) = (l2, l1);
        }
        let (len1, len2) = (l1.sqrt(), l2.sqrt());
        let bisector = (
            v1.0 as f64 / len1 + v2.0 as f64 / len2,
            v1.1 as f64 / len1 + v2.1 as f64 / len2,
        );
        let on = v1.0 as f64 * bisector.0 + v1.1 as f64 * bisector.1;
        let d2 = l1 - on * on / (bisector.0.powi(2) + bisector.1.powi(2));
        let quarter = 0.25 * reach2 as f64;
        if d2 < (EPS * EPS) as f64 {
            // All but straight: the corner is just left out.
        } else if d2 < quarter + EPS as f64 {
            // The shorter side goes whole, the longer one to `reach` from it.
            let b = -2.0 * d as f64;
            let u = (b * b - 4.0 * l2 * (l1 - reach2 as f64)).max(0.0);
            ring.insert(i2, along(p1, v2, (u.sqrt() - b) / (2.0 * l2)));
        } else {
            let t = (quarter / d2).sqrt();
            let mut a = along(p1, v1, t);
            let mut b = along(p1, v2, t * len1 / len2);
            if swap {
                (a, b) = (b, a);
            }
            let at = ring.insert(i2, b);
            ring.insert(at, a);
        }
    }
    if ring.size == 3 {
        // A hole of a triangle lower than `reach` is filled.
        let i1 = ring.head;
        let (p0, p1, p2) = (ring.at(ring.prev(i1)), ring.at(i1), ring.at(ring.next(i1)));
        let (v1, v2) = (sub(p0, p1), sub(p2, p1));
        if cross(v1, v2) > 0 {
            let longest = norm2(v1).max(norm2(v2)).max(norm2(sub(p2, p0)));
            if (cross(v1, v2) as f64).powi(2) / (longest as f64) < reach2 as f64 {
                return None;
            }
        }
    }
    outline(&ring)
}

fn outline(ring: &Ring) -> Option<Polygon> {
    if ring.size < 3 {
        return None;
    }
    let mut points = Vec::with_capacity(ring.size);
    let mut i = ring.head;
    for _ in 0..ring.size {
        let (x, y) = ring.at(i);
        points.push(Point2 { x, y });
        i = ring.next(i);
    }
    Some(Polygon { points })
}

/// Fills the concave corners sharper than 135 degrees, and the notches
/// behind them, with a cut `reach` long. The outlines are left as that makes
/// them, as in the reference, and not united: they begin where they began,
/// which is where [`crate::tree::geometry::simplify`] thins them from.
pub(crate) fn outward(polys: &[ExPolygon], reach: Coord) -> Polys {
    polys
        .iter()
        .filter_map(|poly| {
            Some(ExPolygon {
                contour: smoothed(&poly.contour, reach)?,
                holes: (poly.holes.iter())
                    .filter_map(|hole| smoothed(hole, reach))
                    .collect(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(points: &[(f64, f64)]) -> Polygon {
        Polygon {
            points: points
                .iter()
                .map(|&(x, y)| Point2 {
                    x: scaled(x),
                    y: scaled(y),
                })
                .collect(),
        }
    }
    fn area(polys: &[ExPolygon]) -> f64 {
        polys.iter().map(ExPolygon::area_mm2).sum()
    }
    fn alone(contour: Polygon) -> Vec<ExPolygon> {
        vec![ExPolygon {
            contour,
            holes: Vec::new(),
        }]
    }

    #[test]
    fn a_square_corner_is_cut_by_a_line_as_long_as_asked() {
        // An L: its inner corner gets a triangle with a hypotenuse of 0.4.
        let l = shape(&[
            (0.0, 0.0),
            (4.0, 0.0),
            (4.0, 2.0),
            (2.0, 2.0),
            (2.0, 4.0),
            (0.0, 4.0),
        ]);
        let out = outward(&alone(l), scaled(0.4));
        assert!((area(&out) - 12.04).abs() < 1e-3, "{}", area(&out));
        assert_eq!(out[0].contour.points.len(), 7);
    }

    #[test]
    fn a_crack_narrower_than_asked_is_filled_and_a_wide_one_is_not() {
        let slit = |w: f64| {
            alone(shape(&[
                (0.0, 0.0),
                (4.0, 0.0),
                (4.0, 4.0),
                (2.0 + w / 2.0, 4.0),
                (2.0, 1.0),
                (2.0 - w / 2.0, 4.0),
                (0.0, 4.0),
            ]))
        };
        let out = outward(&slit(0.3), scaled(0.4));
        assert!((area(&out) - 16.0).abs() < 1e-3, "{}", area(&out));
        // 1 mm wide at the top: filled to where it is 0.4 mm wide, 1.2 of
        // its 3 mm up.
        let out = outward(&slit(1.0), scaled(0.4));
        let left = 16.0 - 1.5 + 0.24;
        assert!((area(&out) - left).abs() < 1e-3, "{}", area(&out));
    }

    #[test]
    fn outer_corners_stay_and_a_sliver_of_a_hole_goes() {
        let square = shape(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        let mut poly = alone(square);
        poly[0].holes = vec![shape(&[(1.0, 1.0), (1.0, 1.2), (3.0, 1.0)])];
        let out = outward(&poly, scaled(0.4));
        assert!((area(&out) - 16.0).abs() < 1e-6);
        assert!(out[0].holes.is_empty());
    }

    #[test]
    fn an_outline_begins_where_it_began() {
        // Nothing to fill, and the corner in the middle of a side stays too:
        // the outlines are not united, which would begin them elsewhere and
        // drop it.
        let square = shape(&[(3.0, 0.0), (3.0, 3.0), (0.0, 3.0), (0.0, 0.0), (1.5, 0.0)]);
        let out = outward(&alone(square.clone()), scaled(0.4));
        assert_eq!(out, alone(square));
    }
}
