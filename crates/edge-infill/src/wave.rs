//! Lines that spread like waves over a bridge from where it rests on the
//! layer below, each held by the one before it (`bridge_pattern` `wave` and
//! `wavezigzag`; Fill/FillWave.cpp). Wave overhangs are by Janis A.
//! Andersons, on the arc overhangs of Steven McCulloch.

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, Polygon, UNITS_PER_MM, scaled};

use crate::FillError;

/// The waves over one surface.
pub(crate) struct Waves<'a> {
    /// The layer below it, whole or what is near; none under a first layer.
    pub(crate) below: Option<&'a [ExPolygon]>,
    /// From one line to the next, in mm.
    pub(crate) distance: f64,
    /// Whether each line starts where the one before ends, and is joined to
    /// it where that is near.
    pub(crate) zig_zag: bool,
    /// What a closed line is left open by, in mm (`seam_gap`).
    pub(crate) gap: f64,
    /// `resolution`, in mm.
    pub(crate) resolution: f64,
}

fn between(a: Point2, b: Point2) -> f64 {
    ((a.x - b.x) as f64).hypot((a.y - b.y) as f64)
}

fn length(line: &[Point2]) -> f64 {
    line.windows(2).map(|pair| between(pair[0], pair[1])).sum()
}

/// All of them together, in square units.
fn area(regions: &[ExPolygon]) -> f64 {
    regions.iter().map(ExPolygon::area_mm2).sum::<f64>() * UNITS_PER_MM * UNITS_PER_MM
}

/// The outlines, each a line that ends where it starts.
pub(crate) fn outlines(regions: &[ExPolygon]) -> Vec<Vec<Point2>> {
    (regions.iter().flat_map(ExPolygon::rings))
        .map(|ring| {
            let mut line = ring.points.clone();
            line.extend(ring.points.first().copied());
            line
        })
        .collect()
}

fn closed(line: &[Point2]) -> bool {
    line.len() > 3 && line.first() == line.last()
}

/// `line` with `cut` units taken off its end; empty where there is no more.
pub(crate) fn shortened(mut line: Vec<Point2>, mut cut: f64) -> Vec<Point2> {
    while cut > 0.0 && line.len() >= 2 {
        let (from, to) = (line[line.len() - 2], line[line.len() - 1]);
        let last = between(from, to);
        line.pop();
        if last > cut {
            let part = (last - cut) / last;
            line.push(Point2 {
                x: from.x + ((to.x - from.x) as f64 * part).round() as i64,
                y: from.y + ((to.y - from.y) as f64 * part).round() as i64,
            });
            return line;
        }
        cut -= last;
    }
    if line.len() < 2 { Vec::new() } else { line }
}

/// The lines with those joined whose ends are no further than `gap` from
/// each other, the nearest first: clipping cuts a closed line where its ring
/// starts (FillBase.cpp `join_close_ends`). Not looked at, for a gap this
/// small, whether a join crosses another line.
fn joined(mut lines: Vec<Vec<Point2>>, gap: f64) -> Vec<Vec<Point2>> {
    lines.retain(|line| line.len() >= 2);
    loop {
        let ends = |line: &[Point2]| [line[0], line[line.len() - 1]];
        let mut best: Option<(f64, usize, usize)> = None;
        for a in 0..2 * lines.len() {
            // An end of a closed line is where it goes on already.
            if closed(&lines[a / 2]) {
                continue;
            }
            for b in (a / 2 + 1) * 2..2 * lines.len() {
                if closed(&lines[b / 2]) {
                    continue;
                }
                let far = between(ends(&lines[a / 2])[a % 2], ends(&lines[b / 2])[b % 2]);
                if far <= gap && best.is_none_or(|(least, ..)| far < least) {
                    best = Some((far, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else {
            return lines;
        };
        let mut tail = lines.remove(b / 2);
        let head = &mut lines[a / 2];
        if a % 2 == 0 {
            head.reverse();
        }
        if b % 2 == 1 {
            tail.reverse();
        }
        let from = usize::from(head.last() == tail.first());
        head.extend_from_slice(&tail[from..]);
    }
}

/// Puts the lines of one front behind those there are.
struct Laid {
    lines: Vec<Vec<Point2>>,
    previous: Point2,
}

impl Laid {
    fn front(&mut self, mut pieces: Vec<Vec<Point2>>, waves: &Waves<'_>, distance: f64) {
        while !pieces.is_empty() {
            // Nearest first: to the end of the line before in a zigzag, else
            // to its start, for lines the same way round.
            let mut best: Option<(f64, usize, bool)> = None;
            for (index, piece) in pieces.iter_mut().enumerate() {
                if closed(piece) {
                    piece.pop();
                    let ring = Polygon {
                        points: std::mem::take(piece),
                    };
                    let (start, _) = crate::concentric::nearest_corner(&ring, self.previous);
                    *piece = ring.points;
                    piece.rotate_left(start);
                    piece.push(piece[0]);
                }
                for (from_end, end) in [(false, piece[0]), (true, piece[piece.len() - 1])] {
                    let far = between(end, self.previous);
                    if best.is_none_or(|(least, ..)| far < least) {
                        best = Some((far, index, from_end));
                    }
                }
            }
            let Some((far, index, from_end)) = best else {
                break;
            };
            let mut line = pieces.remove(index);
            if closed(&line) {
                let gap = if waves.zig_zag {
                    distance
                } else {
                    waves.gap * UNITS_PER_MM
                };
                line = shortened(line, gap);
            } else if from_end {
                line.reverse();
            }
            if line.len() < 2 {
                continue;
            }
            self.previous = line[if waves.zig_zag { line.len() - 1 } else { 0 }];
            match self.lines.last_mut() {
                Some(last) if waves.zig_zag && far < 1.5 * distance => last.extend(line),
                _ => self.lines.push(line),
            }
        }
    }
}

/// The lines over `surface`, in the order and the direction they are laid.
pub(crate) fn lines(surface: &ExPolygon, waves: &Waves<'_>) -> Result<Vec<Vec<Point2>>, FillError> {
    let distance = waves.distance * UNITS_PER_MM;
    let Some(&start) = surface.contour.points.first().filter(|_| distance >= 100.0) else {
        return Ok(Vec::new());
    };
    let whole = std::slice::from_ref(surface);
    let part = |share: f64| (share * distance).round() as i64;
    let round = |share: f64| Join::Round {
        tolerance: part(share).max(1),
    };
    let touching = part(0.01).max(1);
    // Its edges are no front: there is a wall beside them.
    let inside = edge_clip::offset(whole, -touching, Join::MITER)?;
    let least = 0.05 * distance * distance;

    // What is in the air and what lies on the layer below. A sliver of air
    // counts as held only beside the support, never out in the air.
    let sliver = part(0.25);
    let mut below = match waves.below {
        Some(below) => edge_clip::intersection_near(
            below,
            &edge_clip::offset(whole, 10 * part(1.0), Join::MITER)?,
            scaled(1.0),
        )?,
        None => Vec::new(),
    };
    let (mut air, mut held) = (Vec::new(), Vec::new());
    // A wall thinner than those of this layer ends short of the surface:
    // the support is looked for further and further away.
    for _ in 0..20 {
        air = edge_clip::opening(&edge_clip::difference(whole, &below)?, sliver, Join::MITER)?;
        let on = edge_clip::intersection(whole, &below)?;
        let near = edge_clip::intersection(&edge_clip::offset(&on, sliver, Join::MITER)?, whole)?;
        // Anything thinner is lost when it is grown.
        held = edge_clip::opening(
            &edge_clip::difference(&near, &air)?,
            5 * touching,
            Join::MITER,
        )?;
        if below.is_empty() || area(&held) > least {
            break;
        }
        below = edge_clip::offset(&below, part(0.5), Join::MITER)?;
    }
    let grown = |from: &[ExPolygon], by: f64| -> Result<Vec<ExPolygon>, FillError> {
        let grown = edge_clip::offset(from, by.round() as i64, round(0.01))?;
        Ok(edge_clip::intersection(&grown, whole)?)
    };
    // What the waves cover up to a way from the support's edge, which is
    // less than nothing over the support.
    let up_to = |reach: f64| -> Result<Vec<ExPolygon>, FillError> {
        if reach > 0.0 {
            return grown(&held, reach);
        }
        let short = edge_clip::offset(&air, (-reach).round() as i64, Join::MITER)?;
        Ok(edge_clip::difference(&held, &short)?)
    };

    let mut laid = Laid {
        lines: Vec::new(),
        previous: start,
    };
    let mut fronts: Vec<Vec<Point2>> = Vec::new();
    let mut lay = |laid: &mut Laid, pieces: Vec<Vec<Point2>>| {
        let mut pieces = joined(pieces, (2 * touching) as f64);
        pieces.retain(|piece| length(piece) >= distance);
        fronts.extend(pieces.iter().cloned());
        laid.front(pieces, waves, distance);
    };

    let mut reach = 0.0_f64;
    let mut covered = if area(&air) > least && area(&held) > least {
        // From as far over the support as the surface goes.
        let across = |of: fn(&Point2) -> i64| {
            let along = || surface.contour.points.iter().map(of);
            (along().max().unwrap_or(0) - along().min().unwrap_or(0)) as f64
        };
        let mut step = 0.5 * across(|p| p.x).max(across(|p| p.y));
        while step > 0.05 * distance {
            if area(&up_to(reach - step - (5 * touching) as f64)?) > least {
                reach -= step;
            }
            step *= 0.5;
        }
        up_to(reach)?
    } else {
        // Nothing to start from: they come in from the edges.
        reach = distance;
        let edges = outlines(whole);
        let edges =
            edge_clip::thicken_round(edges.iter().map(Vec::as_slice), 3 * touching, touching)?;
        edge_clip::intersection(&edges, whole)?
    };
    let resolution = (waves.resolution * UNITS_PER_MM).min(0.05 * distance);
    while !covered.is_empty() {
        let front = edge_clip::clip_lines(&outlines(&covered), &inside)?;
        let front = (front.iter())
            .map(|line| edge_clip::douglas_peucker(line, resolution))
            .collect();
        lay(&mut laid, front);
        // Past the support's edge each front follows the one before it,
        // round holes too.
        reach += distance;
        let next = if reach < distance {
            up_to(reach)?
        } else {
            grown(&covered, distance)?
        };
        // Or each wave would add corners to the round ones of the last.
        let next = edge_clip::simplify_rings(&next, touching);
        if area(&next) < area(&covered) + least {
            break;
        }
        covered = next;
    }

    // Where two waves meet, or the last ends short of a wall.
    let beside =
        edge_clip::thicken_round(fronts.iter().map(Vec::as_slice), part(0.65), 5 * touching)?;
    let mut gaps = Vec::new();
    for gap in edge_clip::difference(whole, &beside)? {
        let middle = edge_medial::medial_axis(&gap, 0.02 * distance, 2.0 * distance)?;
        gaps.extend(middle.into_iter().map(|line| line.points));
    }
    let gaps = joined(gaps, (2 * touching) as f64)
        .into_iter()
        .filter(|piece| length(piece) >= distance)
        .collect();
    laid.front(gaps, waves, distance);
    Ok(laid.lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(x: [f64; 2], y: [f64; 2]) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x[0], y[0]), (x[1], y[0]), (x[1], y[1]), (x[0], y[1])]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn over(below: &[ExPolygon], zig_zag: bool) -> Vec<Vec<Point2>> {
        let waves = Waves {
            below: Some(below),
            distance: 0.35,
            zig_zag,
            gap: 0.04,
            resolution: 0.0125,
        };
        lines(&block([0.0, 12.0], [0.0, 6.0]), &waves).unwrap()
    }

    #[test]
    fn waves_go_out_from_what_holds_the_bridge() {
        let held = [block([-10.0, 1.0], [-5.0, 11.0])];
        let laid = over(&held, false);
        // Straight across from the edge that holds it, each further out and
        // the same way round.
        let far = |line: &[Point2]| edge_geom::unscaled(line.iter().map(|p| p.x).max().unwrap());
        let across: Vec<f64> = (laid.iter().filter(|line| length(line) > 5e6))
            .map(|line| far(line))
            .collect();
        assert!(across.len() > 30, "{across:?}");
        assert!(
            across.windows(2).all(|pair| pair[1] > pair[0]),
            "{across:?}"
        );
        assert!((across[20] - across[19] - 0.35).abs() < 0.01, "{across:?}");
        let up = |line: &[Point2]| line[0].y < line[line.len() - 1].y;
        assert!(laid.iter().all(|line| up(line) == up(&laid[0])));
        // They cover what a line every 0.35 mm does.
        let total: f64 = laid.iter().map(|line| length(line)).sum::<f64>() / 1e6;
        assert!((total * 0.35 / 72.0 - 1.0).abs() < 0.1, "{total}");
        assert_eq!(laid, over(&held, false));
        // To and fro they are one line.
        assert!(over(&held, true).len() < 4);
    }

    #[test]
    fn a_bridge_that_nothing_holds_is_filled_from_its_edges() {
        let laid = over(&[], false);
        let total: f64 = laid.iter().map(|line| length(line)).sum::<f64>() / 1e6;
        assert!((total * 0.35 / 72.0 - 1.0).abs() < 0.2, "{total}");
    }
}
