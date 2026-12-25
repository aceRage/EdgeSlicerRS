//! What of a layer hangs over the edge of the one beneath, for the kind of
//! lift a travel over it takes. A lift left to the slicer (`z_hop_types` at
//! `Auto Lift`) is made on the way, up a ramp; where the ramp would cross an
//! overhang laid within the last 0.4 mm, whose edge may have curled up, the
//! nozzle goes round and up on the spot first and then across
//! (PrintObject.cpp `detect_overhangs_for_lift`, GCode.cpp
//! `needs_retraction`, `is_through_overhang`).

use std::ops::Range;

use edge_clip::{ClipError, Join};
use edge_geom::{ExPolygon, Point2, scaled};

use crate::{Layer, Lift, PrintSettings, Writer};

/// How far a line may reach past the edge beneath, in line widths
/// (`g_min_overhang_percent_for_lift`).
const REACH: f64 = 0.3;

/// How far down a layer's overhangs count, in mm (`protect_z`).
const DEEP: f32 = 0.4;

/// Whether any filament leaves its lifts to the slicer, so that a layer's
/// overhangs matter.
pub fn wanted(settings: &[PrintSettings]) -> bool {
    (settings.iter()).any(|own| own.lift == Lift::Auto && own.z_hop > 0.0)
}

/// What of `outline` hangs over the edge of `below`, the layer beneath, by
/// more than three tenths of `line_width`, in mm; without the slivers
/// narrower than a fifth of it.
pub fn of(
    outline: &[ExPolygon],
    below: &[ExPolygon],
    line_width: f64,
) -> Result<Vec<ExPolygon>, ClipError> {
    let held = edge_clip::offset(below, scaled(REACH * line_width), Join::MITER)?;
    let over = edge_clip::difference(outline, &held)?;
    if over.is_empty() {
        return Ok(over);
    }
    edge_clip::opening(&over, scaled(0.1 * line_width), Join::MITER)
}

/// What hangs on the last of `groups`, the entries that make up each layer,
/// and on those under it that count. Layers of the copy printed before, one
/// object after another, end higher and are not looked at.
pub(crate) fn about<'a>(layers: &[Layer<'a>], groups: &[Range<usize>]) -> Vec<&'a [ExPolygon]> {
    let Some(last) = groups.last() else {
        return Vec::new();
    };
    // In single precision, as there: of layers of 0.2 mm two count beneath
    // this one or one, by how the heights round.
    let lowest = f64::from((layers[last.start].z as f32 - DEEP).max(0.0));
    let mut top = f64::INFINITY;
    (groups.iter().rev())
        .map(|group| &layers[group.start])
        .take_while(|layer| {
            let on = layer.z >= lowest && layer.z <= top;
            top = layer.z;
            on
        })
        .map(|layer| layer.hanging)
        .filter(|hanging| !hanging.is_empty())
        .collect()
}

impl Writer<'_> {
    /// Whether the ramp a lift would climb from `from` on the way to `to`
    /// crosses one of the overhangs about: as long as the highest lift of
    /// any filament takes, or the whole way where that is shorter.
    pub(crate) fn over_hanging(&self, from: Point2, to: Point2) -> bool {
        if self.hanging.is_empty() || self.settings.lift != Lift::Auto {
            return false;
        }
        let highest = (self.all.iter()).fold(0.0, |most: f64, own| most.max(own.z_hop));
        let ramp = scaled(highest / self.settings.travel_slope.to_radians().tan()) as f64;
        let (dx, dy) = ((to.x - from.x) as f64, (to.y - from.y) as f64);
        let length = dx.hypot(dy);
        let share = if length > ramp { ramp / length } else { 1.0 };
        let to = Point2 {
            x: from.x + (dx * share) as i64,
            y: from.y + (dy * share) as i64,
        };
        let line = [vec![from, to]];
        (self.hanging.iter().copied().flatten()).any(|over| {
            let mut near = [false; 4];
            for point in &over.contour.points {
                near[0] |= point.x <= from.x.max(to.x);
                near[1] |= point.x >= from.x.min(to.x);
                near[2] |= point.y <= from.y.max(to.y);
                near[3] |= point.y >= from.y.min(to.y);
            }
            // An outline that cannot be cut is taken as crossed.
            near == [true; 4]
                && edge_clip::clip_lines(&line, std::slice::from_ref(over))
                    .map_or(true, |cut| !cut.is_empty())
        })
    }
}

#[cfg(test)]
mod tests {
    use edge_geom::Polygon;

    use super::*;

    /// By hand, for lines of 0.42 mm: an edge 0.126 mm out is still held,
    /// and what is left of one further out counts from 0.084 mm on.
    #[test]
    fn an_edge_hangs_from_three_tenths_of_a_line_on() {
        let block = |out: f64| {
            vec![ExPolygon {
                contour: Polygon {
                    points: [
                        (0.0, 0.0),
                        (10.0 + out, 0.0),
                        (10.0 + out, 10.0),
                        (0.0, 10.0),
                    ]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
                },
                holes: Vec::new(),
            }]
        };
        let below = block(0.0);
        assert!(of(&block(0.12), &below, 0.42).unwrap().is_empty());
        assert!(of(&block(0.2), &below, 0.42).unwrap().is_empty());
        let hanging = of(&block(0.3), &below, 0.42).unwrap();
        assert_eq!(hanging.len(), 1);
        let left = hanging[0].contour.points.iter().map(|point| point.x).min();
        assert!((left.unwrap() - scaled(10.126)).abs() <= 2);
        // Over nothing all of it hangs.
        let all = of(&below, &[], 0.42).unwrap();
        assert!(edge_clip::difference(&below, &all).unwrap().is_empty());
    }
}
