//! The connected bodies of an object, for fill that is laid about the
//! middle of each (`separated_infills`, and `center_of_surface_pattern` at
//! `each_model`; PrintObject.cpp `prepare_infill`, "precompute the object's
//! 3D connected bodies", and Fill.cpp `infill_body`).

use edge_clip::ClipError;
use edge_geom::{ExPolygon, Point2};

/// The least and greatest corners of a box across the bed.
type Bounds = (Point2, Point2);

/// The bodies the objects of a plate fall into.
pub(crate) struct Bodies<'a> {
    outlines: &'a [&'a [ExPolygon]],
    /// Each island's box, layer by layer.
    islands: Vec<Vec<Bounds>>,
    /// The box of the body each island is of, layer by layer; None where
    /// its object is all one piece.
    of: Vec<Vec<Option<Bounds>>>,
}

fn bounds(area: &ExPolygon) -> Bounds {
    let (mut low, mut high) = (
        Point2 {
            x: i64::MAX,
            y: i64::MAX,
        },
        Point2 {
            x: i64::MIN,
            y: i64::MIN,
        },
    );
    for p in &area.contour.points {
        (low.x, low.y) = (low.x.min(p.x), low.y.min(p.y));
        (high.x, high.y) = (high.x.max(p.x), high.y.max(p.y));
    }
    (low, high)
}

fn merged(one: Bounds, other: Bounds) -> Bounds {
    let (low, high) = one;
    (
        Point2 {
            x: low.x.min(other.0.x),
            y: low.y.min(other.0.y),
        },
        Point2 {
            x: high.x.max(other.1.x),
            y: high.y.max(other.1.y),
        },
    )
}

fn apart(one: Bounds, other: Bounds) -> bool {
    one.1.x < other.0.x || other.1.x < one.0.x || one.1.y < other.0.y || other.1.y < one.0.y
}

fn root(parent: &mut [usize], mut at: usize) -> usize {
    while parent[at] != at {
        parent[at] = parent[parent[at]];
        at = parent[at];
    }
    at
}

/// The pieces the layers of a print are in: islands of one owner whose
/// areas overlap on layers that follow one another are of one piece
/// (ConnectedBodies.cpp `connected_bodies`). The number of the piece of each
/// island, layer by layer, from the bed up, and how many there are.
pub(crate) fn joined<Owner: PartialEq>(
    layers: &[&[ExPolygon]],
    owner: &dyn Fn(usize, usize) -> Owner,
) -> Result<(Vec<Vec<usize>>, usize), ClipError> {
    let boxes: Vec<Vec<Bounds>> = (layers.iter())
        .map(|layer| layer.iter().map(bounds).collect())
        .collect();
    let mut first = vec![0];
    for layer in layers {
        first.push(first[first.len() - 1] + layer.len());
    }
    let mut parent: Vec<usize> = (0..first[layers.len()]).collect();
    for at in 1..layers.len() {
        for (a, below) in layers[at - 1].iter().enumerate() {
            for (b, above) in layers[at].iter().enumerate() {
                if apart(boxes[at - 1][a], boxes[at][b]) || owner(at - 1, a) != owner(at, b) {
                    continue;
                }
                let (one, other) = (
                    root(&mut parent, first[at - 1] + a),
                    root(&mut parent, first[at] + b),
                );
                if one != other
                    && !edge_clip::intersection(
                        std::slice::from_ref(below),
                        std::slice::from_ref(above),
                    )?
                    .is_empty()
                {
                    parent[one] = other;
                }
            }
        }
    }
    let mut numbers = std::collections::BTreeMap::<usize, usize>::new();
    let of = (layers.iter().enumerate())
        .map(|(at, layer)| {
            (0..layer.len())
                .map(|island| {
                    let next = numbers.len();
                    *(numbers.entry(root(&mut parent, first[at] + island))).or_insert(next)
                })
                .collect()
        })
        .collect();
    Ok((of, numbers.len()))
}

impl<'a> Bodies<'a> {
    /// Islands of one object whose areas overlap on layers that follow one
    /// another are of one body. `outlines` are the layers' islands,
    /// `object_of` which object stands at a point, and `pieces` whether an
    /// object is of more than one part or a part of more than one shell:
    /// only those are looked at, and laid by the box of their layers even
    /// where all of it touches, as in the reference.
    pub(crate) fn of(
        outlines: &'a [&'a [ExPolygon]],
        object_of: &dyn Fn(Point2) -> Option<usize>,
        pieces: &dyn Fn(Option<usize>) -> bool,
    ) -> Result<Self, ClipError> {
        let islands: Vec<Vec<Bounds>> = (outlines.iter())
            .map(|layer| layer.iter().map(bounds).collect())
            .collect();
        let objects: Vec<Vec<Option<usize>>> = (outlines.iter())
            .map(|layer| {
                (layer.iter())
                    .map(|area| area.contour.points.first().and_then(|&p| object_of(p)))
                    .collect()
            })
            .collect();
        let (body, _) = joined(outlines, &|at, island| objects[at][island])?;
        let mut boxes = std::collections::BTreeMap::<usize, Bounds>::new();
        for (at, layer) in islands.iter().enumerate() {
            for (island, &own) in layer.iter().enumerate() {
                boxes
                    .entry(body[at][island])
                    .and_modify(|whole| *whole = merged(*whole, own))
                    .or_insert(own);
            }
        }
        let several: std::collections::BTreeMap<Option<usize>, bool> = (objects
            .iter()
            .flatten()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter())
        .map(|&object| (object, pieces(object)))
        .collect();
        let of = (islands.iter().enumerate())
            .map(|(at, layer)| {
                (0..layer.len())
                    .map(|island| {
                        let several = several[&objects[at][island]];
                        several.then(|| boxes[&body[at][island]])
                    })
                    .collect()
            })
            .collect();
        Ok(Self {
            outlines,
            islands,
            of,
        })
    }

    /// The box of the body an area on layer `at` is of: of the island it
    /// lies in, or has most of itself in. None where its object is all one
    /// piece.
    pub(crate) fn body(&self, at: usize, area: &ExPolygon) -> Option<Bounds> {
        let own = bounds(area);
        let near: Vec<usize> = (0..self.islands[at].len())
            .filter(|&island| !apart(self.islands[at][island], own))
            .collect();
        if near.iter().all(|&island| self.of[at][island].is_none()) {
            return None;
        }
        let size = |island: usize| -> f64 {
            edge_clip::intersection(
                std::slice::from_ref(&self.outlines[at][island]),
                std::slice::from_ref(area),
            )
            .map_or(0.0, |shared| shared.iter().map(ExPolygon::area_mm2).sum())
        };
        (near.into_iter())
            .map(|island| (size(island), island))
            .filter(|(size, _)| *size > 0.0)
            .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
            .and_then(|(_, island)| self.of[at][island])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(x: f64, y: f64, size: f64) -> ExPolygon {
        let at = |dx: f64, dy: f64| Point2::from_mm(x + dx, y + dy);
        ExPolygon {
            contour: edge_geom::Polygon {
                points: vec![at(0.0, 0.0), at(size, 0.0), at(size, size), at(0.0, size)],
            },
            holes: Vec::new(),
        }
    }

    #[test]
    fn islands_that_meet_on_the_next_layer_are_one_body() {
        // Two feet that join above, and a block by itself; then another
        // object of one body.
        let layers = [
            vec![
                block(0.0, 0.0, 4.0),
                block(8.0, 0.0, 4.0),
                block(30.0, 0.0, 5.0),
                block(100.0, 0.0, 9.0),
            ],
            vec![
                block(0.0, 0.0, 12.0),
                block(30.0, 0.0, 5.0),
                block(100.0, 0.0, 9.0),
            ],
        ];
        let outlines: Vec<&[ExPolygon]> = layers.iter().map(Vec::as_slice).collect();
        let object_of = |p: Point2| Some(usize::from(p.x >= 90_000_000));
        let pieces = |object: Option<usize>| object == Some(0);
        let bodies = Bodies::of(&outlines, &object_of, &pieces).unwrap();
        let whole = Some((Point2::from_mm(0.0, 0.0), Point2::from_mm(12.0, 12.0)));
        assert_eq!(bodies.body(0, &block(1.0, 1.0, 2.0)), whole);
        assert_eq!(bodies.body(0, &block(9.0, 1.0, 2.0)), whole);
        assert_eq!(
            bodies.body(1, &block(31.0, 1.0, 2.0)),
            Some((Point2::from_mm(30.0, 0.0), Point2::from_mm(35.0, 5.0)))
        );
        assert_eq!(bodies.body(0, &block(101.0, 1.0, 2.0)), None);
        // One over the other's plan but never touching is another body.
        let linked = [
            vec![block(0.0, 0.0, 4.0)],
            vec![],
            vec![block(0.0, 0.0, 6.0)],
        ];
        let outlines: Vec<&[ExPolygon]> = linked.iter().map(Vec::as_slice).collect();
        let bodies = Bodies::of(&outlines, &object_of, &pieces).unwrap();
        assert_eq!(
            bodies.body(2, &block(1.0, 1.0, 1.0)),
            Some((Point2::from_mm(0.0, 0.0), Point2::from_mm(6.0, 6.0)))
        );
    }
}
