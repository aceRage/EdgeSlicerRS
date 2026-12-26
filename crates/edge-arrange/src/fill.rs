//! Filling a bed with copies of one thing (libslic3r FillBedPack.cpp): how
//! many may be expected to fit, the bed inside the margins asked for, and
//! the "Grid" layout.

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};

use crate::geom::{Bbox, rotated, translated};
use crate::ground::Ground;

/// The most copies the "Compact" layout packs, whose time grows with their
/// square; a fill of more is laid out as a grid (`COUNT_CAP`).
pub const FILL_CAP: usize = 150;

/// How many more copies than expected the packer is handed, so that it does
/// not run out of them (`COUNT_OVERSHOOT`).
const OVERSHOOT: f64 = 1.3;

/// How many copies `width` mm by `depth` mm tile `free` mm² with `gap` mm
/// between neighbours, who share it (`estimate_count`).
pub fn fill_estimate(width: f64, depth: f64, gap: f64, free: f64) -> usize {
    if width <= 0.0 || depth <= 0.0 || free <= 0.0 {
        return 0;
    }
    let gap = gap.max(0.0);
    (free / ((width + gap) * (depth + gap))).floor().min(1e9) as usize
}

/// The copies to hand the packer for an estimate
/// (`estimate_count_with_overshoot`).
pub fn fill_overshoot(estimate: usize) -> usize {
    ((estimate as f64 * OVERSHOOT).ceil() as usize).min(FILL_CAP)
}

/// A bed `[min_x, min_y, max_x, max_y]` already `shrunk` by some mm at its
/// sides and at its front and back, taken in until its sides are `edge` mm
/// and its front is `front` mm clear; never let out
/// (`shrink_bed_per_side`).
pub fn fill_bed(bed: [Coord; 4], edge: f64, front: Option<f64>, shrunk: [f64; 2]) -> [Coord; 4] {
    let edge = edge.max(0.0);
    let front = front.map_or(edge, |front| front.max(edge));
    let more = |margin: f64, had: f64| scaled((margin - had).max(0.0));
    let side = more(edge, shrunk[0]);
    [
        bed[0] + side,
        bed[1] + more(front, shrunk[1]),
        bed[2] - side,
        bed[3] - more(edge, shrunk[1]),
    ]
}

/// Something on the plate the grid keeps clear of: its outline, and the
/// room round it in nanometres.
#[derive(Clone, Debug)]
pub struct FillObstacle {
    pub outline: Polygon,
    pub inflation: Coord,
}

/// The places of a grid of `outline` on `bed`: how far it is moved
/// after a turn of 0 or a quarter, whichever gives more places (`turning`;
/// a tie is not turned). On a bed that is no box those off it are left out. Places are `gap` apart, in rows from the front
/// left, the whole in the middle of the bed; one that would touch an
/// obstacle is left out and the others stay (`grid_pack`).
pub fn fill_grid(
    outline: &Polygon,
    bed: &Ground,
    gap: Coord,
    turning: bool,
    obstacles: &[FillObstacle],
) -> Vec<(Point2, f64)> {
    if outline.points.len() < 3 {
        return Vec::new();
    }
    let gap = gap.max(0);
    let straight = grid(outline, bed, gap, obstacles);
    let quarter = std::f64::consts::FRAC_PI_2;
    let (places, turn) = if turning {
        let turned = grid(&rotated(outline, quarter), bed, gap, obstacles);
        if turned.len() > straight.len() {
            (turned, quarter)
        } else {
            (straight, 0.0)
        }
    } else {
        (straight, 0.0)
    };
    places.into_iter().map(|place| (place, turn)).collect()
}

/// The places of one turn (`grid_for_rotation`).
fn grid(outline: &Polygon, ground: &Ground, gap: Coord, obstacles: &[FillObstacle]) -> Vec<Point2> {
    let bed = ground.bounds;
    let own = Bbox::of(&outline.points);
    let (w, h) = (own.width(), own.height());
    let (span_x, span_y) = (bed[2] - bed[0], bed[3] - bed[1]);
    if w <= 0 || h <= 0 || span_x < w || span_y < h {
        return Vec::new();
    }
    let (step_x, step_y) = (w + gap, h + gap);
    let (cols, rows) = ((span_x + gap) / step_x, (span_y + gap) / step_y);
    let start_x = bed[0] + (span_x - (cols * step_x - gap)) / 2;
    let start_y = bed[1] + (span_y - (rows * step_y - gap)) / 2;
    // The obstacles with their room, and the boxes round those.
    let kept: Vec<(Bbox, Vec<ExPolygon>)> = obstacles
        .iter()
        .filter(|obstacle| obstacle.outline.points.len() >= 3)
        .filter_map(|obstacle| {
            let region = ExPolygon {
                contour: obstacle.outline.clone(),
                holes: Vec::new(),
            };
            let grown = edge_clip::offset(
                std::slice::from_ref(&region),
                obstacle.inflation,
                Join::Miter { limit: 3.0 },
            )
            .ok()?;
            Some((Bbox::of_regions(&grown), grown))
        })
        .collect();
    let half = gap / 2;
    let free = |x: Coord, y: Coord| {
        let room = [x - half, y - half, x + w + half, y + h + half];
        !kept.iter().any(|(held, region)| {
            room[0] <= held.max.x
                && room[2] >= held.min.x
                && room[1] <= held.max.y
                && room[3] >= held.min.y
                && edge_clip::intersection(&[boxed(room)], region)
                    .is_ok_and(|both| !both.is_empty())
        })
    };
    let mut places = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let (x, y) = (start_x + col * step_x, start_y + row * step_y);
            let place = Point2 {
                x: x - own.min.x,
                y: y - own.min.y,
            };
            if free(x, y) && ground.holds(&translated(outline, place)) {
                places.push(place);
            }
        }
    }
    places
}

fn boxed([left, front, right, back]: [Coord; 4]) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: left, y: front },
                Point2 { x: right, y: front },
                Point2 { x: right, y: back },
                Point2 { x: left, y: back },
            ],
        },
        holes: Vec::new(),
    }
}

/// An outline turned about the origin and moved to a place of the grid.
pub fn fill_placed(outline: &Polygon, place: Point2, turn: f64) -> Polygon {
    translated(&rotated(outline, turn), place)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mm(v: f64) -> Coord {
        scaled(v)
    }

    fn rect(w: f64, h: f64) -> Polygon {
        boxed([0, 0, mm(w), mm(h)]).contour
    }

    #[test]
    fn neighbours_share_the_gap() {
        // Four cells of 11 x 11 on 484 mm²; without a gap 4.84 of 10 x 10.
        assert_eq!(fill_estimate(10.0, 10.0, 1.0, 484.0), 4);
        assert_eq!(fill_estimate(10.0, 10.0, 0.0, 484.0), 4);
        assert_eq!(fill_estimate(10.0, 0.0, 1.0, 484.0), 0);
        assert_eq!((fill_overshoot(4), fill_overshoot(140)), (6, FILL_CAP));
    }

    #[test]
    fn a_margin_only_takes_in() {
        let bed = [mm(1.0), mm(1.0), mm(99.0), mm(99.0)];
        assert_eq!(fill_bed(bed, 0.5, None, [1.0, 1.0]), bed);
        assert_eq!(
            fill_bed(bed, 5.0, Some(40.0), [1.0, 1.0]),
            [mm(5.0), mm(40.0), mm(95.0), mm(95.0)]
        );
        // The front no nearer than the sides.
        assert_eq!(fill_bed(bed, 5.0, Some(2.0), [1.0, 1.0])[1], mm(5.0));
    }

    #[test]
    fn the_grid_is_in_the_middle_and_goes_round_what_is_there() {
        let bed = [0, 0, mm(100.0), mm(50.0)];
        // 30 x 20 with 5 between: 3 by 2, 1 % left at the sides.
        let places = fill_grid(&rect(30.0, 20.0), &bed.into(), mm(5.0), false, &[]);
        assert_eq!(places.len(), 6);
        assert_eq!(places[0].0, Point2 { x: 0, y: mm(2.5) });
        let block = FillObstacle {
            outline: fill_placed(&rect(4.0, 4.0), Point2 { x: mm(50.0), y: 0 }, 0.0),
            inflation: mm(2.5),
        };
        let round = fill_grid(&rect(30.0, 20.0), &bed.into(), mm(5.0), false, &[block]);
        assert_eq!(round.len(), 5);
        assert!(!round.contains(&places[1]));
    }

    #[test]
    fn a_quarter_turn_is_taken_when_it_holds_more() {
        let bed = [0, 0, mm(100.0), mm(30.0)];
        let upright = fill_grid(&rect(30.0, 9.0), &bed.into(), mm(1.0), true, &[]);
        assert_eq!(
            (upright.len(), upright[0].1),
            (10, std::f64::consts::FRAC_PI_2)
        );
        let block = fill_placed(&rect(30.0, 9.0), upright[0].0, upright[0].1);
        assert_eq!(
            Bbox::of(&block.points).min,
            Point2 {
                x: mm(0.0) + mm(0.5),
                y: 0
            }
        );
        // Left as it is where the turn gains nothing.
        assert_eq!(
            fill_grid(&rect(10.0, 10.0), &bed.into(), 0, true, &[])[0].1,
            0.0
        );
    }
}
