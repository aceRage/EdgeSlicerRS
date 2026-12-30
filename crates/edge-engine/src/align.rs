//! "Align" and "Distribute" of the Move tool (GLGizmoAlignment.cpp,
//! AlignMath.hpp): copies on the plate, or the parts of one copy, brought
//! to a side or the middle of the plate, of their object, of one another or
//! of one of them that stays, along one axis; or spread evenly.
//!
//! What counts of each is the box round it as it stands in the scene, so a
//! turned one goes by the box round it.

use edge_mesh::Transform;

use super::{Bed, Failure, Model, refused};
use crate::idle_modifiers::FLOATS;

/// How far inside the plate's edge a copy brought to it stays, in mm.
const INSET: f64 = 0.1;
/// A smaller move is none (`ALIGN_EPSILON`).
const LEAST: f64 = 1e-6;

/// A place along an axis: left, front and bottom are the low side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Low,
    Middle,
    High,
}

/// What a side is measured on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AlignTo {
    /// The plate of this number, up to the height that can be printed. All
    /// move together.
    Plate { plate: u32, height: f64 },
    /// The object the parts are of. They move together.
    Object,
    /// All of them together; each moves by itself.
    Selection,
    /// This copy or part, which stays.
    Item(u64),
}

/// What an alignment did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Aligned {
    /// Whether anything moved.
    pub moved: bool,
    /// The objects left in the air, whose "Auto-Drop" is off now.
    pub lifted: Vec<u64>,
}

/// From where to where one of them reaches along an axis.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    low: f64,
    high: f64,
}

impl Span {
    fn at(self, side: Side) -> f64 {
        match side {
            Side::Low => self.low,
            Side::Middle => (self.low + self.high) / 2.0,
            Side::High => self.high,
        }
    }

    fn round(spans: &[Span]) -> Span {
        (spans.iter()).fold(
            Span {
                low: f64::INFINITY,
                high: f64::NEG_INFINITY,
            },
            |all, one| Span {
                low: all.low.min(one.low),
                high: all.high.max(one.high),
            },
        )
    }
}

/// What the spans are brought to.
enum Reference {
    /// A fixed span, `inset` inside its edges.
    Fixed { span: Span, inset: f64 },
    /// Their own extremes.
    Union,
    /// The one at this place.
    Anchor(usize),
}

/// How far each goes (`axis_offsets`): `origin` is the place of each that
/// is brought to the `button`'s side of the reference, the same side
/// without one.
fn offsets(spans: &[Span], button: Side, origin: Option<Side>, to: &Reference) -> Vec<f64> {
    let own = origin.unwrap_or(button);
    let by: Vec<f64> = match to {
        Reference::Fixed { span, inset } => {
            let mut target = span.at(button);
            if own == button {
                target += match button {
                    Side::Low => *inset,
                    Side::Middle => 0.0,
                    Side::High => -inset,
                };
            }
            vec![target - Span::round(spans).at(own); spans.len()]
        }
        Reference::Union => {
            let target = Span::round(spans).at(button);
            spans.iter().map(|span| target - span.at(own)).collect()
        }
        Reference::Anchor(stays) => {
            let target = spans[*stays].at(button);
            (spans.iter().enumerate())
                .map(|(at, span)| match at == *stays {
                    true => 0.0,
                    false => target - span.at(own),
                })
                .collect()
        }
    };
    (by.into_iter())
        .map(|by| if by.abs() < LEAST { 0.0 } else { by })
        .collect()
}

/// How far each goes for their middles to be evenly apart; the first and
/// the last along the axis stay.
fn spread(spans: &[Span]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    let middle = |at: usize| spans[at].at(Side::Middle);
    order.sort_by(|a, b| middle(*a).total_cmp(&middle(*b)));
    let mut by = vec![0.0; spans.len()];
    let (Some(first), Some(last)) = (order.first(), order.last()) else {
        return by;
    };
    let (from, to) = (middle(*first), middle(*last));
    let step = (to - from) / (spans.len().max(2) - 1) as f64;
    for (place, at) in order.iter().enumerate().take(spans.len() - 1).skip(1) {
        let move_by = from + step * place as f64 - middle(*at);
        by[*at] = if move_by.abs() < LEAST { 0.0 } else { move_by };
    }
    by
}

/// How far something reaches: its low and its high corner.
type Ends = [[f64; 3]; 2];

/// What moves: copies, or parts as they stand in one copy.
enum Items {
    Copies(Vec<(u64, Transform)>),
    Parts {
        object: usize,
        scene: Transform,
        parts: Vec<usize>,
    },
}

impl Model {
    /// The items named and the box round each. Without `parts`, one copy
    /// alone whose parts are to go by one another (`within`) gives the
    /// parts of its object, but its modifiers (`items_are_parts`).
    fn items(
        &self,
        bed: Option<&Bed>,
        copies: &[u64],
        parts: &[u64],
        within: bool,
    ) -> Result<(Items, Vec<Ends>), Failure> {
        let seen = |copy: u64| {
            self.in_scene(bed, copy)
                .ok_or_else(|| refused("there is no such copy"))
        };
        if copies.is_empty() {
            return Err(refused("nothing is selected"));
        }
        for copy in copies {
            self.copy_at(*copy)?;
        }
        if parts.is_empty() && !(within && copies.len() == 1) {
            let mut placed = Vec::new();
            let mut boxes = Vec::new();
            for copy in copies {
                let (scene, reach) = seen(*copy)?;
                boxes.push(reach.ok_or_else(|| refused("the object has no mesh"))?);
                placed.push((*copy, scene));
            }
            return Ok((Items::Copies(placed), boxes));
        }
        let [copy] = copies[..] else {
            return Err(refused("parts are of one copy"));
        };
        let (object, _) = self.copy_at(copy)?;
        let shape = &self.objects[object].shape;
        let found = match parts.is_empty() {
            true => (0..shape.parts.len())
                .filter(|at| !matches!(shape.parts[*at].kind, edge_3mf::PartKind::Modifier))
                .collect(),
            false => self.parts_at(object, parts)?,
        };
        let (scene, _) = seen(copy)?;
        let mut boxes = Vec::new();
        for at in &found {
            let part = &shape.parts[*at];
            let placed = part.transform.then(&scene);
            let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
            for vertex in &part.mesh.vertices {
                let at = placed.apply(vertex.map(f64::from));
                for axis in 0..3 {
                    low[axis] = low[axis].min(at[axis]);
                    high[axis] = high[axis].max(at[axis]);
                }
            }
            if !low.iter().all(|low| low.is_finite()) {
                return Err(refused("the part has no mesh"));
            }
            boxes.push([low, high]);
        }
        let parts = found;
        Ok((
            Items::Parts {
                object,
                scene,
                parts,
            },
            boxes,
        ))
    }

    /// Moves each item its way along `axis`. What an object's copies are
    /// left in the air by has its "Auto-Drop" turned off, or it would be
    /// brought down again (`finish_operation`).
    fn move_items(
        &mut self,
        bed: Option<&Bed>,
        items: Items,
        boxes: &[[[f64; 3]; 2]],
        axis: usize,
        by: &[f64],
    ) -> Result<Aligned, Failure> {
        let mut done = Aligned::default();
        if by.iter().all(|by| *by == 0.0) {
            return Ok(done);
        }
        let shift = |by: f64| {
            let mut way = [0.0; 3];
            way[axis] = by;
            Transform::translation(way)
        };
        match items {
            Items::Copies(placed) => {
                if axis == 2 {
                    for (((copy, _), reach), by) in placed.iter().zip(boxes).zip(by) {
                        let (object, _) = self.copy_at(*copy)?;
                        let object = &self.objects[object];
                        if reach[0][2] + by >= FLOATS
                            && object.auto_drop()
                            && !done.lifted.contains(&object.id)
                        {
                            done.lifted.push(object.id);
                        }
                    }
                    if !done.lifted.is_empty() {
                        self.set_auto_drop(bed, &done.lifted, false)?;
                    }
                }
                let to: Vec<(u64, Transform)> = (placed.iter().zip(by))
                    .filter(|(_, by)| **by != 0.0)
                    .map(|((copy, scene), by)| (*copy, scene.then(&shift(*by))))
                    .collect();
                self.set_transforms(bed, &to)?;
            }
            Items::Parts {
                object,
                scene,
                parts,
            } => {
                let back =
                    (scene.inverse()).ok_or_else(|| refused("the object is squashed flat"))?;
                let held = &self.objects[object];
                let to: Vec<(u64, Transform)> = (parts.iter().zip(by))
                    .filter(|(_, by)| **by != 0.0)
                    .map(|(at, by)| {
                        let stands = held.shape.parts[*at].transform.then(&scene);
                        let moved = stands.then(&shift(*by)).then(&back);
                        (held.shape.ids[*at], moved)
                    })
                    .collect();
                let object = held.id;
                self.set_part_transforms(bed, object, &to)?;
            }
        }
        done.moved = true;
        Ok(done)
    }

    /// Brings copies, or `parts` of one copy, to the `button`'s side of
    /// `to` along `axis` (0 for X, 1 for Y, 2 for Z), by the place `origin`
    /// of each, the same side without one.
    #[allow(clippy::too_many_arguments)]
    pub fn align(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        parts: &[u64],
        axis: usize,
        button: Side,
        origin: Option<Side>,
        to: AlignTo,
    ) -> Result<Aligned, Failure> {
        if axis > 2 {
            return Err(refused("there is no such axis"));
        }
        self.settle(bed);
        let within = matches!(to, AlignTo::Selection | AlignTo::Item(_));
        let (items, boxes) = self.items(bed, copies, parts, within)?;
        let span = |reach: &[[f64; 3]; 2]| Span {
            low: reach[0][axis],
            high: reach[1][axis],
        };
        let spans: Vec<Span> = boxes.iter().map(span).collect();
        let reference = match to {
            AlignTo::Selection => Reference::Union,
            AlignTo::Item(id) => {
                let at = match &items {
                    Items::Copies(placed) => placed.iter().position(|(copy, _)| *copy == id),
                    Items::Parts { object, parts, .. } => {
                        (parts.iter()).position(|at| self.objects[*object].shape.ids[*at] == id)
                    }
                };
                Reference::Anchor(at.ok_or_else(|| refused("what stays is not selected"))?)
            }
            AlignTo::Object => {
                let (_, reach) = (self.in_scene(bed, copies[0]))
                    .ok_or_else(|| refused("there is no such copy"))?;
                let reach = reach.ok_or_else(|| refused("the object has no mesh"))?;
                Reference::Fixed {
                    span: span(&reach),
                    inset: 0.0,
                }
            }
            AlignTo::Plate { plate, height } => {
                let bed = bed.ok_or_else(|| refused("the printer's bed has no size"))?;
                let at = (self.plate_index(plate))
                    .ok_or_else(|| refused(format!("there is no plate {plate}")))?;
                let (x, y) = bed.origin(at, self.plates.len());
                let span = match axis {
                    2 => Span {
                        low: 0.0,
                        high: height,
                    },
                    _ => Span {
                        low: bed.min[axis] + [x, y][axis],
                        high: bed.max[axis] + [x, y][axis],
                    },
                };
                let inset = if axis == 2 { 0.0 } else { INSET };
                Reference::Fixed { span, inset }
            }
        };
        let by = offsets(&spans, button, origin, &reference);
        self.move_items(bed, items, &boxes, axis, &by)
    }

    /// Spreads three or more copies, or parts of one copy, along `axis`, so
    /// that their middles are evenly apart; the outer two stay.
    pub fn distribute(
        &mut self,
        bed: Option<&Bed>,
        copies: &[u64],
        parts: &[u64],
        axis: usize,
    ) -> Result<Aligned, Failure> {
        if axis > 2 {
            return Err(refused("there is no such axis"));
        }
        self.settle(bed);
        let (items, boxes) = self.items(bed, copies, parts, true)?;
        if boxes.len() < 3 {
            return Err(refused("Please select at least 3 parts or objects"));
        }
        let spans: Vec<Span> = (boxes.iter())
            .map(|reach| Span {
                low: reach[0][axis],
                high: reach[1][axis],
            })
            .collect();
        let by = spread(&spans);
        self.move_items(bed, items, &boxes, axis, &by)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPANS: [Span; 3] = [
        Span {
            low: 0.0,
            high: 10.0,
        },
        Span {
            low: 20.0,
            high: 24.0,
        },
        Span {
            low: 40.0,
            high: 60.0,
        },
    ];

    #[test]
    fn a_fixed_side_moves_all_together_and_keeps_within_the_edge() {
        let to = Reference::Fixed {
            span: Span {
                low: 0.0,
                high: 270.5,
            },
            inset: 0.25,
        };
        assert_eq!(offsets(&SPANS, Side::High, None, &to), [210.25; 3]);
        assert_eq!(offsets(&SPANS, Side::Middle, None, &to), [105.25; 3]);
        // Another place of them goes to the edge itself.
        assert_eq!(
            offsets(&SPANS, Side::Low, Some(Side::Middle), &to),
            [-30.0; 3]
        );
    }

    #[test]
    fn one_another_and_one_that_stays() {
        assert_eq!(
            offsets(&SPANS, Side::Low, None, &Reference::Union),
            [0.0, -20.0, -40.0]
        );
        // Each one's right side to the left of the one that stays.
        let by = offsets(&SPANS, Side::Low, Some(Side::High), &Reference::Anchor(1));
        assert_eq!(by, [10.0, 0.0, -40.0]);
    }

    #[test]
    fn spread_leaves_the_outer_two() {
        assert_eq!(spread(&SPANS), [0.0, 5.5, 0.0]);
        let turned = [SPANS[2], SPANS[0], SPANS[1]];
        assert_eq!(spread(&turned), [0.0, 0.0, 5.5]);
        assert_eq!(spread(&[]), [0.0; 0]);
    }
}
