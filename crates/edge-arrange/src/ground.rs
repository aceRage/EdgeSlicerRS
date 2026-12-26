//! The bed as the packer is given it: a box, and for a bed that is no box
//! its edge inside that.
//!
//! The reference has a packer for each kind (Arrange.cpp `call_with_bed`:
//! a box, a circle, a polygon), and the last two pack in the box round the
//! bed: a pile starts in that box's corner, off the bed, is held to a
//! circle no larger than the bed, and is moved to the middle at the end.
//! A pile that grows from a corner can only become a quarter of a bed's
//! full round, so that beds stay a good deal emptier than they need, and
//! one that may not be moved (a prime tower or anything else that stays on
//! the plate) is left where it was packed, off the bed or not. Here every
//! part is kept on the bed as it is placed, from the middle out.

use edge_geom::{Coord, ExPolygon, Point2, Polygon, convex_hull};

use crate::{
    geom::{Bbox, signed_area},
    item::Item,
};

/// What parts are arranged on, in nanometres.
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    /// `[min_x, min_y, max_x, max_y]`, the margins taken off. What is kept
    /// round a part is kept in here too.
    pub bounds: [Coord; 4],
    /// The bed's own corners, where it is no box, counter-clockwise and
    /// round what notches it has; else none.
    edge: Vec<Point2>,
    /// How far from that edge a part stays besides the room kept round it.
    /// Below 0 where the bounds were let out by that room (printing by
    /// object).
    inset: Coord,
}

impl From<[Coord; 4]> for Ground {
    fn from(bounds: [Coord; 4]) -> Self {
        Self {
            bounds,
            edge: Vec::new(),
            inset: 0,
        }
    }
}

impl Ground {
    /// A bed with these corners, parts kept `inset` from its edge.
    pub fn with_edge(bounds: [Coord; 4], corners: &[Point2], inset: Coord) -> Self {
        let edge = convex_hull(corners.iter().copied()).points;
        Self {
            bounds,
            edge: if edge.len() < 3 { Vec::new() } else { edge },
            inset,
        }
    }

    pub(crate) fn bbox(&self) -> Bbox {
        let [x0, y0, x1, y1] = self.bounds;
        Bbox::new(Point2 { x: x0, y: y0 }, Point2 { x: x1, y: y1 })
    }

    pub(crate) fn is_box(&self) -> bool {
        self.edge.is_empty()
    }

    /// The places in `within` for `reference`, a point that moves with
    /// `outlines`, at which each of those is as far inside the edge as is
    /// given with it. `within` is convex.
    fn keep_inside<'a>(
        &self,
        within: Polygon,
        reference: Point2,
        outlines: impl Iterator<Item = (&'a Polygon, Coord)> + Clone,
    ) -> Option<Polygon> {
        let mut places: Vec<[f64; 2]> = (within.points.iter())
            .map(|p| [(p.x - reference.x) as f64, (p.y - reference.y) as f64])
            .collect();
        for (a, b) in self.edge.iter().zip(self.edge.iter().cycle().skip(1)) {
            let along = [(b.x - a.x) as f64, (b.y - a.y) as f64];
            let long = along[0].hypot(along[1]);
            let inwards = [-along[1] / long, along[0] / long];
            // How far it has to go from where it is.
            let least = outlines
                .clone()
                .flat_map(|(outline, room)| {
                    outline.points.iter().map(move |p| {
                        room as f64
                            - inwards[0] * (p.x - a.x) as f64
                            - inwards[1] * (p.y - a.y) as f64
                    })
                })
                .fold(f64::NEG_INFINITY, f64::max);
            let over = |at: &[f64; 2]| inwards[0].mul_add(at[0], inwards[1] * at[1]) - least;
            if places.iter().all(|at| over(at) >= 0.0) {
                continue;
            }
            let mut kept = Vec::with_capacity(places.len() + 1);
            for (at, next) in places.iter().zip(places.iter().cycle().skip(1)) {
                let (here, there) = (over(at), over(next));
                if here >= 0.0 {
                    kept.push(*at);
                }
                if (here >= 0.0) != (there >= 0.0) {
                    let part = here / (here - there);
                    kept.push([
                        at[0] + part * (next[0] - at[0]),
                        at[1] + part * (next[1] - at[1]),
                    ]);
                }
            }
            places = kept;
            if places.is_empty() {
                return None;
            }
        }
        let mut points: Vec<Point2> = (places.iter())
            .map(|at| Point2 {
                x: reference.x + at[0].round() as Coord,
                y: reference.y + at[1].round() as Coord,
            })
            .collect();
        points.dedup();
        if points.first() == points.last() {
            points.pop();
        }
        (points.len() >= 3).then_some(Polygon { points })
    }

    /// Of the places `within` for `sliding`'s reference vertex those that
    /// keep `items`, which move with it, on the bed.
    pub(crate) fn hold(
        &self,
        within: Polygon,
        sliding: &Polygon,
        items: &[&Item],
    ) -> Option<Polygon> {
        if self.is_box() {
            return Some(within);
        }
        let outlines: Vec<(Polygon, Coord)> = items
            .iter()
            .map(|item| (item.bare(), (self.inset + item.inflation()).max(0)))
            .collect();
        let reference = edge_clip::reference_vertex(sliding)?;
        self.keep_inside(
            within,
            reference,
            outlines.iter().map(|(outline, room)| (outline, *room)),
        )
    }

    /// Whether an outline is on the bed, with the margin but no room of its
    /// own.
    pub(crate) fn holds(&self, outline: &Polygon) -> bool {
        let room = self.inset.max(0) as f64;
        self.edge
            .iter()
            .zip(self.edge.iter().cycle().skip(1))
            .all(|(a, b)| {
                let (x, y) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                let long = x.hypot(y);
                outline.points.iter().all(|p| {
                    // Within a micrometre: places are whole nanometres.
                    (x * (p.y - a.y) as f64 - y * (p.x - a.x) as f64) / long >= room - 1e3
                })
            })
    }

    /// What there is to stand on, in square nanometres.
    pub fn area(&self) -> f64 {
        let whole = self.bbox();
        if self.is_box() {
            return whole.area().abs();
        }
        let inside = Polygon {
            points: vec![Point2::default()],
        };
        self.keep_inside(
            whole.polygon(),
            Point2::default(),
            std::iter::once((&inside, self.inset)),
        )
        .map_or(0.0, |inside| signed_area(&inside).abs())
    }
}

/// The free places as regions, less `taken`.
pub(crate) fn less(places: Polygon, taken: &[ExPolygon]) -> Vec<ExPolygon> {
    let places = ExPolygon {
        contour: places,
        holes: Vec::new(),
    };
    if taken.is_empty() {
        return vec![places];
    }
    edge_clip::difference(&[places], taken).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MM: Coord = 1_000_000;

    fn at(x: Coord, y: Coord) -> Point2 {
        Point2 {
            x: x * MM,
            y: y * MM,
        }
    }

    fn square(half: Coord) -> Polygon {
        Polygon {
            points: vec![
                at(-half, -half),
                at(half, -half),
                at(half, half),
                at(-half, half),
            ],
        }
    }

    /// A square on its corner, 100 mm from the middle to each: a 20 mm box
    /// goes 80 mm from the middle towards a corner, and its reference
    /// vertex, the top right one, with it.
    #[test]
    fn a_box_stays_within_slanting_sides() {
        let corners = [at(100, 0), at(0, 100), at(-100, 0), at(0, -100)];
        let ground = Ground::with_edge([-100 * MM, -100 * MM, 100 * MM, 100 * MM], &corners, 0);
        let mut item = Item::new(square(10));
        let within = Bbox::new(at(-80, -80), at(100, 100)).polygon();
        let places = ground
            .hold(within.clone(), &item.transformed(), &[&item])
            .unwrap();
        let bb = Bbox::of(&places.points);
        let near = |a: Point2, b: Point2| (a.x - b.x).abs() < 1000 && (a.y - b.y).abs() < 1000;
        assert!(near(bb.min, at(-70, -70)), "{bb:?}");
        assert!(near(bb.max, at(90, 90)), "{bb:?}");
        assert_eq!(places.points.len(), 4);
        // With room of its own it stays that much further in, measured
        // straight from the side; let out by it (printing by object) not.
        item.set_inflation(5 * MM);
        let in_by = |ground: &Ground| {
            let places = ground
                .hold(within.clone(), &item.transformed(), &[&item])
                .unwrap();
            // The reference vertex is that of the grown outline.
            let top = item.reference_vertex().y;
            100 * MM - (Bbox::of(&places.points).max.y - top + 20 * MM)
        };
        assert!(
            (in_by(&ground) - 7_071_068).abs() < 1000,
            "{}",
            in_by(&ground)
        );
        let let_out = Ground {
            inset: -5 * MM,
            ..ground.clone()
        };
        assert!(in_by(&let_out).abs() < 1000, "{}", in_by(&let_out));
        // The bed is half its box.
        assert!((ground.area() / 2e16 - 1.0).abs() < 1e-6);
    }

    #[test]
    fn what_is_in_a_corner_of_the_box_is_not_on_the_bed() {
        let corners = [at(100, 0), at(0, 100), at(-100, 0), at(0, -100)];
        let ground = Ground::with_edge([-100 * MM, -100 * MM, 100 * MM, 100 * MM], &corners, 0);
        let moved = |x, y| crate::geom::translated(&square(10), at(x, y));
        assert!(ground.holds(&moved(40, 40)));
        assert!(!ground.holds(&moved(41, 40)));
        assert!(Ground::from([0, 0, 1, 1]).holds(&moved(41, 40)));
    }
}
