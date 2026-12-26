//! The sparse lines supports are filled with: a port of
//! FillRectilinear.cpp `FillSupportBase::fill_surface` and FillBase.cpp
//! `Fill::connect_base_support` with its helpers.
//!
//! Straight rows as any sparse fill has them, joined otherwise: every
//! stretch of the outline that something above may need is taken, most
//! needed first, so that a support's edge is held up all the way round
//! and not only where a row happens to end. Rows run up the y axis of a
//! frame turned to them, which is what tells an arc that goes on along
//! the rows (`up`, `down`) from one that goes across to the next.

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};

use crate::connect::{
    Graph, NONE, SCALED_EPSILON, as_f, boundary_graph, ccw, cw, lerp, take, take_full,
    take_limited, take_limited_run, thick_collision,
};
use crate::rectilinear::{Sweep, fill_lines, rotate};

type Line = Vec<Point2>;

/// How far within an area straight lines run and turn, in line spacings.
const LINES_INSET: f64 = 0.05;
const TURNS_INSET: f64 = 0.5;

/// Plain straight lines across `area` for a support, joined end to end
/// (FillRectilinear.cpp `fill_surface_by_lines`): `spacing` mm wide,
/// covering `density` of it, at `angle` (radians counter-clockwise from
/// +x), laid out from `through` or the middle of the area.
pub fn swept_lines(
    area: &ExPolygon,
    spacing: f64,
    density: f64,
    angle: f64,
    through: Option<Point2>,
) -> Result<Vec<Line>, edge_clip::ClipError> {
    let width = spacing * UNITS_PER_MM;
    let line_spacing = (width / f64::from(density as f32)) as Coord;
    if area.contour.points.len() < 3 || line_spacing < 1 {
        return Ok(Vec::new());
    }
    let through = through.unwrap_or_else(|| middle(area));
    // The areas are turned and only then drawn in, so that the rows stand
    // upright, and the lines turned back.
    let turn = f64::from(angle as f32 + std::f32::consts::FRAC_PI_2);
    let turned = |points: &[Point2], (sin, cos): (f64, f64)| -> Vec<Point2> {
        points.iter().map(|&p| rotate(p, cos, sin)).collect()
    };
    let (there, back) = ((-turn).sin_cos(), turn.sin_cos());
    // Rows lie on a grid from here.
    let from = turned(&[through], there)[0].x;
    let upright = |ring: &Polygon| Polygon {
        points: (turned(&ring.points, there).into_iter())
            .map(|p| Point2 {
                x: p.x - from,
                y: p.y,
            })
            .collect(),
    };
    let source = ExPolygon {
        contour: upright(&area.contour),
        holes: area.holes.iter().map(upright).collect(),
    };
    let (lines, turns) = (
        (LINES_INSET * width) as Coord,
        (TURNS_INSET * width) as Coord,
    );
    let outer = edge_clip::offset(std::slice::from_ref(&source), -lines, Join::MITER)?;
    let inner = edge_clip::offset(&outer, lines - turns, Join::MITER)?;
    // Solid lines lie half a line beside that grid, and a hair more.
    let first = if density as f32 > 0.9999 {
        (line_spacing + SCALED_EPSILON as Coord) / 2
    } else {
        0
    };
    // Where the first row lies has been through a float there, which has no
    // room for the last unit of more than 16.8 mm.
    let low = source.contour.points.iter().map(|p| p.x).min().unwrap_or(0);
    let row = from + low.div_euclid(line_spacing) * line_spacing + first;
    let first = first + (row as f32 as Coord - row);
    let rows = crate::lines::paths_turned(
        &outer,
        &inner,
        line_spacing as f64,
        first as f64,
        -std::f64::consts::FRAC_PI_2,
        i64::MAX / 4,
        crate::lines::Order::Sweep,
    );
    Ok((rows.into_iter())
        .map(|row| {
            let row: Vec<Point2> = (row.into_iter())
                .map(|p| Point2 {
                    x: p.x + from,
                    y: p.y,
                })
                .collect();
            turned(&row, back)
        })
        .collect())
}

/// The middle of the box round `area`.
fn middle(area: &ExPolygon) -> Point2 {
    let points = &area.contour.points;
    let (x, y) = (points.iter().map(|p| p.x), points.iter().map(|p| p.y));
    Point2 {
        x: (x.clone().min().unwrap_or(0) + x.max().unwrap_or(0)) / 2,
        y: (y.clone().min().unwrap_or(0) + y.max().unwrap_or(0)) / 2,
    }
}

/// Support lines across `area`: `spacing` mm wide, covering `density` of
/// it, at `angle` (radians counter-clockwise from +x), one of them
/// through `through` were it long enough (the middle of the area, when
/// not given). `None` where the reference gives up on the area
/// (`InfillFailedException`).
pub fn support_lines(
    area: &ExPolygon,
    spacing: f64,
    density: f64,
    angle: f64,
    through: Option<Point2>,
) -> Result<Option<Vec<Line>>, edge_clip::ClipError> {
    let width = spacing * UNITS_PER_MM;
    let line_spacing = width / f64::from(density as f32);
    if area.contour.points.len() < 3 || width < 1.0 || !line_spacing.is_finite() {
        return Ok(Some(Vec::new()));
    }
    let through = through.unwrap_or_else(|| middle(area));
    // `_infill_direction` adds a right angle; the frame is turned back by
    // it, so that the rows stand upright.
    let turn = angle as f32 + std::f32::consts::FRAC_PI_2;
    let turned = |points: &[Point2], (sin, cos): (f64, f64)| -> Vec<Point2> {
        points.iter().map(|&p| rotate(p, cos, sin)).collect()
    };
    // Turned there as a double and back as a float, which is up to a unit
    // off: where an organic tree's tips go hangs on it.
    let there = (-f64::from(turn)).sin_cos();
    let back = (f64::from(turn.sin()), f64::from(turn.cos()));
    let upright = |ring: &Polygon| Polygon {
        points: turned(&ring.points, there),
    };
    let source = ExPolygon {
        contour: upright(&area.contour),
        holes: area.holes.iter().map(upright).collect(),
    };
    let inside = edge_clip::offset(
        std::slice::from_ref(&source),
        (-0.5 * width) as Coord,
        Join::MITER,
    )?;
    if inside.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let rings: Vec<&Polygon> = inside.iter().flat_map(ExPolygon::rings).collect();
    let still = Sweep {
        angle: 0.0,
        shift: 0,
    };
    let Some(rows) = fill_lines(
        &source,
        &rings,
        turned(&[through], there)[0],
        line_spacing as Coord,
        0,
        &[still],
    ) else {
        return Ok(None);
    };
    let mut lines = connect_base_support(rows, &rings, width, line_spacing);
    lines.retain(|line| line.len() >= 2);
    Ok(Some(lines.iter().map(|line| turned(line, back)).collect()))
}

/// Which way an end's neighbour along the ring lies
/// (`BoundaryInfillGraph::dir_prev`, `dir_next`): straight up or down the
/// row is all that is asked.
fn upright(graph: &Graph, at: usize, to: usize, could: bool) -> bool {
    could && point(graph, at).x == point(graph, to).x
}

fn point(graph: &Graph, at: usize) -> Point2 {
    let cp = &graph.cps[at];
    graph.boundary[cp.contour][cp.point]
}

fn ring_length(graph: &Graph, at: usize) -> f64 {
    graph.params[graph.cps[at].contour]
        .last()
        .copied()
        .unwrap_or(0.0)
}

fn length_of(line: &[Point2]) -> f64 {
    line.windows(2)
        .map(|pair| {
            let (a, b) = (as_f(pair[0]), as_f(pair[1]));
            (b.0 - a.0).hypot(b.1 - a.1)
        })
        .sum()
}

/// Polyline.cpp `clip_end`: `distance` taken off the end of a line.
fn clip_end(line: &mut Line, mut distance: f64) {
    while distance > 0.0 {
        let Some(last) = line.pop() else { return };
        let Some(&before) = line.last() else { return };
        let (a, b) = (as_f(last), as_f(before));
        let length = (b.0 - a.0).hypot(b.1 - a.1);
        if length > distance {
            let t = distance / length;
            line.push(Point2 {
                x: (a.0 + (b.0 - a.0) * t) as Coord,
                y: (a.1 + (b.1 - a.1) * t) as Coord,
            });
            return;
        }
        distance -= length;
    }
}

fn clip_start(line: &mut Line, distance: f64) {
    line.reverse();
    clip_end(line, distance);
    line.reverse();
}

/// Which line a line has been joined into.
struct Merged(Vec<usize>);

impl Merged {
    fn of(&mut self, end: usize) -> usize {
        let index = end / 2;
        let mut last = index;
        while self.0[last] != last {
            last = self.0[last];
        }
        self.0[index] = last;
        last
    }
}

/// `Fill::connect_base_support`. `width` is the lines' width and
/// `line_spacing` how far apart they lie, in scaled units.
fn connect_base_support(
    mut lines: Vec<Line>,
    rings: &[&Polygon],
    width: f64,
    line_spacing: f64,
) -> Vec<Line> {
    let mut graph = boundary_graph(&lines, rings, width);
    if graph.cps.iter().any(|cp| cp.contour == NONE) {
        // An end that lies on no ring; rows cut to the rings have none.
        return lines;
    }
    let half_width = 0.5 * width;
    let min_arch = 1.3 * line_spacing;
    let trim = half_width * 0.3;
    let ends = graph.cps.len();
    mark_overlapping(&mut graph, &lines, width);

    let mut out: Vec<Line> = Vec::new();
    // A ring no row ends on is laid as a loop.
    let mut ends_on = vec![0usize; graph.boundary.len()];
    for cp in &graph.cps {
        ends_on[cp.contour] += 1;
    }
    for (ring, &count) in ends_on.iter().enumerate() {
        let length = graph.params[ring].last().copied().unwrap_or(0.0);
        if count == 0 && length > trim + 0.5 * line_spacing {
            let mut line = graph.boundary[ring].clone();
            line.push(line[0]);
            clip_end(&mut line, trim);
            if line.len() > 1 {
                out.push(line);
            }
        }
    }
    // Arcs that a row runs beside at both ends, but that leave the rows in
    // between: what of them lies between the rows.
    for at in 0..ends {
        let cp = graph.cps[at];
        let next = graph.cps[cp.next];
        if !(cp.next_trimmed && next.prev_trimmed) {
            continue;
        }
        let x = point(&graph, at).x;
        let (near, far) = (half_width as Coord, (line_spacing - half_width) as Coord);
        let (left, right) = if at & 1 == 0 {
            (x + near, x + far)
        } else {
            (x - far, x - near)
        };
        let length = ring_length(&graph, at);
        let mut from = cp.param + cp.not_taken_next;
        let mut to = next.param - next.not_taken_prev;
        if from >= length {
            from -= length;
        }
        if to < 0.0 {
            to += length;
        }
        if left < right {
            loops_in_band(
                (left, right),
                &graph.boundary[cp.contour],
                &graph.params[cp.contour],
                (from, to),
                0.5 * line_spacing,
                &mut out,
            );
        }
    }

    extend_rows(&mut lines, &mut graph, line_spacing);

    let mut merged = Merged((0..lines.len()).collect());
    let sizes = Sizes { half_width, trim };
    // Arcs that go on along the row first; one a row runs beside only when
    // enough of it is left.
    for at in 0..ends {
        let cp = graph.cps[at];
        if cp.consumed {
            continue;
        }
        let other = at ^ 1;
        let can_prev = upright(&graph, at, cp.prev, graph.could_take_prev(at))
            && !graph.cps[cp.prev].consumed
            && cp.prev != other;
        let can_next = upright(&graph, at, cp.next, graph.could_take_next(at))
            && !graph.cps[cp.next].consumed
            && cp.next != other;
        let prev_better = if cp.prev_trimmed == cp.next_trimmed {
            cp.not_taken_prev > cp.not_taken_next
        } else {
            !cp.prev_trimmed
        };
        if can_prev && (!can_next || prev_better) {
            if !cp.prev_trimmed || cp.not_taken_prev > min_arch {
                take_next(&mut graph, &mut lines, &mut merged, cp.prev, false, sizes);
            }
        } else if can_next && (!cp.next_trimmed || cp.not_taken_next > min_arch) {
            take_next(&mut graph, &mut lines, &mut merged, at, true, sizes);
        }
    }

    // What each arc is worth to the support: [towards the end before, and
    // after], two for each end.
    let arcs = arc_costs(&graph);
    let (low, high, very_high) = (line_spacing * 1.3, line_spacing * 2.0, line_spacing * 3.0);
    let take_arc = |arc: usize, graph: &mut Graph, lines: &mut Vec<Line>, merged: &mut Merged| {
        let at = arc / 2;
        if arc & 1 == 0 {
            take_next(graph, lines, merged, graph.cps[at].prev, false, sizes);
        } else {
            take_next(graph, lines, merged, at, true, sizes);
        }
    };
    let mut chosen: Vec<usize> = Vec::new();
    for at in 0..ends {
        if graph.cps[at].consumed {
            continue;
        }
        let (prev, next) = (arcs[at * 2].cost, arcs[at * 2 + 1].cost);
        let (least, most) = (prev.min(next), prev.max(next));
        // Where neither is much needed, or both alike, a zigzag will do.
        if most < low || least > high || (most - least) / most < 0.25 {
            continue;
        }
        if prev > low {
            chosen.push(at * 2);
        }
        if next > low {
            chosen.push(at * 2 + 1);
        }
    }
    crate::cxx_sort::sort_by(&mut chosen, |&a, &b| arcs[a].cost > arcs[b].cost);
    for arc in chosen {
        if !graph.cps[arc / 2].consumed {
            take_arc(arc, &mut graph, &mut lines, &mut merged);
        }
    }

    // The rest in a zigzag, one row to the next.
    for at in 0..ends {
        let cp = graph.cps[at];
        if cp.consumed {
            continue;
        }
        if at & 1 == 0 {
            if merged.of(at) != merged.of(cp.next) {
                take_next(&mut graph, &mut lines, &mut merged, at, true, sizes);
            }
        } else if merged.of(at) != merged.of(cp.prev) {
            take_next(&mut graph, &mut lines, &mut merged, cp.prev, false, sizes);
        }
    }

    // The caps of a row, from one of its ends round to the other.
    for at in 0..ends {
        let cp = graph.cps[at];
        let other = at ^ 1;
        if graph.cps[other].next == at && graph.could_take_prev(at) {
            take_next(&mut graph, &mut lines, &mut merged, cp.prev, false, sizes);
        }
        if cp.next == other && graph.could_take_next(at) {
            take_next(&mut graph, &mut lines, &mut merged, at, true, sizes);
        }
    }

    // Long arcs that end against a line already laid.
    let mut left_over: Vec<usize> = Vec::new();
    for at in 0..ends {
        if graph.could_take_prev(at) {
            left_over.push(at * 2);
        }
        if graph.could_take_next(at) {
            left_over.push(at * 2 + 1);
        }
    }
    crate::cxx_sort::sort_by(&mut left_over, |&a, &b| arcs[a].cost > arcs[b].cost);
    for arc in left_over {
        let at = arc / 2;
        let (could, to) = if arc & 1 == 0 {
            (graph.could_take_prev(at), graph.cps[at].prev)
        } else {
            (graph.could_take_next(at), graph.cps[at].next)
        };
        if could && (merged.of(at) != merged.of(to) || arcs[arc].cost > high) {
            take_arc(arc, &mut graph, &mut lines, &mut merged);
        }
    }

    // Very long arcs, and caps of some length, even between two ends that
    // are joined already: lines of their own.
    let needed = |arc: &Arc| {
        arc.cost
            > if arc.self_loop {
                0.5 * line_spacing
            } else {
                very_high
            }
    };
    for at in 0..ends {
        for (backward, arc) in [(true, &arcs[at * 2]), (false, &arcs[at * 2 + 1])] {
            let left = |graph: &Graph| {
                let cp = &graph.cps[at];
                if backward {
                    cp.not_taken_prev
                } else {
                    cp.not_taken_next
                }
            };
            if left(&graph) <= SCALED_EPSILON || !needed(arc) {
                continue;
            }
            let cp = graph.cps[at];
            let to = if backward { cp.prev } else { cp.next };
            let trimmed = if backward {
                cp.prev_trimmed
            } else {
                cp.next_trimmed
            };
            if !trimmed {
                let kept = left(&graph) - half_width;
                if backward {
                    graph.trim_prev(at, kept);
                    graph.trim_next(to, 0.0);
                } else {
                    graph.trim_next(at, kept);
                    graph.trim_prev(to, 0.0);
                }
            }
            if left(&graph) > SCALED_EPSILON {
                let mut line = vec![point(&graph, at)];
                take_limited_run(
                    &mut line,
                    &graph.boundary[cp.contour],
                    &graph.params[cp.contour],
                    cp.point,
                    graph.cps[to].point,
                    left(&graph),
                    backward,
                );
                if backward {
                    graph.trim_prev(at, 0.0);
                } else {
                    graph.trim_next(at, 0.0);
                }
                clip_start(&mut line, half_width);
                out.push(line);
            }
        }
    }
    out.extend(lines.into_iter().filter(|line| !line.is_empty()));
    out
}

#[derive(Clone, Copy)]
struct Sizes {
    half_width: f64,
    /// How far short of its own start a closed loop stops.
    trim: f64,
}

/// The lambda `take_next` of `connect_base_support`: the arc from the end
/// `one` to the next along the ring. Whole, it joins the two rows; else as
/// much as there is of it goes to the row at `one` (`from_one`), or to the
/// row at the next.
fn take_next(
    graph: &mut Graph,
    lines: &mut [Line],
    merged: &mut Merged,
    one: usize,
    from_one: bool,
    sizes: Sizes,
) {
    let two = graph.cps[one].next;
    let start = if from_one { one } else { two };
    if graph.cps[start].consumed {
        return;
    }
    let (index1, index2) = (merged.of(one), merged.of(two));
    let mut trimmed = if from_one {
        graph.cps[one].next_trimmed
    } else {
        graph.cps[two].prev_trimmed
    };
    if !trimmed {
        // Closing a loop, or running up against a line already laid.
        let far = if from_one { two } else { one };
        trimmed = one == two || index1 == index2 || graph.cps[far].consumed || two == one ^ 1;
        if trimmed {
            let length = ring_length(graph, one);
            let along = if one == two {
                length
            } else {
                ccw(graph.cps[one].param, graph.cps[two].param, length)
            };
            let kept = (along - sizes.trim - SCALED_EPSILON).max(0.0);
            graph.trim_next(one, if from_one { kept } else { 0.0 });
            graph.trim_prev(two, if from_one { 0.0 } else { kept });
        }
    }
    if trimmed {
        let (line, start, end) = if from_one {
            (index1, one, two)
        } else {
            (index2, two, one)
        };
        take_limited(
            graph,
            &mut lines[line],
            start,
            end,
            !from_one,
            1e10,
            sizes.half_width,
        );
    } else if !graph.cps[one].consumed && !graph.cps[two].consumed {
        let (point1, point2) = (point(graph, one), point(graph, two));
        if lines[index1].first() == Some(&point1) {
            lines[index1].reverse();
        }
        if lines[index2].last() == Some(&point2) {
            lines[index2].reverse();
        }
        let second = std::mem::take(&mut lines[index2]);
        take(graph, &mut lines[index1], &second, one, two, false);
        if index2 < index1 {
            lines[index2] = std::mem::take(&mut lines[index1]);
            merged.0[index1] = merged.0[index2];
        } else {
            merged.0[index2] = merged.0[index1];
        }
    }
}

/// `SupportArcCost`: how much a support needs one arc of its outline.
#[derive(Clone, Copy, Default)]
struct Arc {
    /// From one end of a row to its other end.
    self_loop: bool,
    cost: f64,
}

/// `evaluate_support_arches`.
fn arc_costs(graph: &Graph) -> Vec<Arc> {
    let mut arcs = vec![Arc::default(); graph.cps.len() * 2];
    for (at, cp) in graph.cps.iter().enumerate() {
        for backward in [true, false] {
            let (to, left, trimmed) = if backward {
                (cp.prev, cp.not_taken_prev, cp.prev_trimmed)
            } else {
                (cp.next, cp.not_taken_next, cp.next_trimmed)
            };
            let arc = &mut arcs[at * 2 + usize::from(!backward)];
            arc.self_loop = to == at ^ 1;
            if left <= SCALED_EPSILON {
                continue;
            }
            let ring = &graph.boundary[cp.contour];
            let mut line = vec![point(graph, at)];
            if trimmed {
                take_limited_run(
                    &mut line,
                    ring,
                    &graph.params[cp.contour],
                    cp.point,
                    graph.cps[to].point,
                    left,
                    backward,
                );
            } else {
                take_full(&mut line, ring, cp.point, graph.cps[to].point, backward);
            }
            arc.cost = arc_cost(&line);
        }
    }
    arcs
}

/// `evaluate_support_arch_cost`: how far an arc bulges, from the straight
/// line between its ends and past them along the rows.
fn arc_cost(line: &[Point2]) -> f64 {
    let (front, back) = (as_f(line[0]), as_f(line[line.len() - 1]));
    let (low, high) = (front.1.min(back.1), front.1.max(back.1));
    line.iter().fold(0.0, |most: f64, &p| {
        let p = as_f(p);
        most.max(to_segment_squared(front, back, p).sqrt())
            .max(p.1 - high)
            .max(low - p.1)
    })
}

/// `line_alg::distance_to_squared`.
fn to_segment_squared(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    let (vx, vy) = (b.0 - a.0, b.1 - a.1);
    let (px, py) = (p.0 - a.0, p.1 - a.1);
    let l2 = vx * vx + vy * vy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        ((px * vx + py * vy) / l2).clamp(0.0, 1.0)
    };
    (px - t * vx).powi(2) + (py - t * vy).powi(2)
}

/// `mark_boundary_segments_overlapping_infill`: a short arc that lies
/// under its own row all the way is taken.
fn mark_overlapping(graph: &mut Graph, lines: &[Line], width: f64) {
    let radius = 0.5 * (width + SCALED_EPSILON);
    for at in 0..graph.cps.len() {
        let row = &lines[at / 2];
        let (a, b) = (as_f(row[0]), as_f(row[row.len() - 1]));
        for backward in [false, true] {
            let cp = graph.cps[at];
            let (could, to, left) = if backward {
                (graph.could_take_prev(at), cp.prev, cp.not_taken_prev)
            } else {
                (graph.could_take_next(at), cp.next, cp.not_taken_next)
            };
            let mut inside = true;
            if could {
                let ring = &graph.boundary[cp.contour];
                let params = &graph.params[cp.contour];
                let length = params[params.len() - 1];
                let along = |i: usize| {
                    if backward {
                        cw(params[cp.point], params[i], length)
                    } else {
                        ccw(params[cp.point], params[i], length)
                    }
                };
                let n = ring.len();
                let end = graph.cps[to].point;
                let mut i = cp.point;
                while i != end {
                    let j = if backward {
                        (i + n - 1) % n
                    } else {
                        (i + 1) % n
                    };
                    let corner = as_f(ring[j]);
                    if to_segment_squared(a, b, corner) >= radius * radius {
                        let under = thick_collision(as_f(ring[i]), corner, a, b, radius)
                            .map_or(0.0, |interval| interval.1);
                        if along(i) + under < left {
                            inside = false;
                            break;
                        }
                    }
                    if along(j) >= left {
                        break;
                    }
                    i = j;
                }
            }
            if !inside {
                continue;
            }
            if backward {
                if could && !cp.prev_trimmed {
                    graph.trim_next(to, 0.0);
                }
                graph.trim_prev(at, 0.0);
            } else {
                if could && !cp.next_trimmed {
                    graph.trim_prev(to, 0.0);
                }
                graph.trim_next(at, 0.0);
            }
        }
    }
}

/// `base_support_extend_infill_lines`: a row that ends where the outline
/// goes on in nearly its own direction goes on with it.
fn extend_rows(lines: &mut [Line], graph: &mut Graph, line_spacing: f64) {
    let across = (line_spacing * 0.33) as Coord;
    let least = (line_spacing * 0.5) as Coord;
    for at in 0..graph.cps.len() {
        let cp = graph.cps[at];
        let first = at & 1 == 0;
        let ring = &graph.boundary[cp.contour];
        let params = &graph.params[cp.contour];
        let (n, length) = (ring.len(), params[params.len() - 1]);
        let here = ring[cp.point];
        // (point to go on to, how far along the row, along the outline)
        let reach = |backward: bool| -> Option<(usize, Coord, f64)> {
            let (to, left) = if backward {
                (cp.prev, cp.not_taken_prev)
            } else {
                (cp.next, cp.not_taken_next)
            };
            let end = graph.cps[to].point;
            if ring[end].x == here.x {
                return None;
            }
            let step = |i: usize| {
                if backward {
                    (i + n - 1) % n
                } else {
                    (i + 1) % n
                }
            };
            let mut i = cp.point;
            let mut j = step(i);
            while j != end && (ring[j].x - here.x).abs() <= across {
                i = j;
                j = step(j);
            }
            if i == cp.point {
                return None;
            }
            let on = if first {
                here.y - ring[i].y
            } else {
                ring[i].y - here.y
            };
            let arc = if backward {
                cw(params[cp.point], params[i], length)
            } else {
                ccw(params[cp.point], params[i], length)
            };
            (on > least && arc < left).then_some((i, on, arc))
        };
        let (prev, next) = (reach(true), reach(false));
        // The side that goes on further. The reference means the same but
        // always takes the side before (`a ? b : c = -1` sets nothing
        // where `a` holds).
        let backward = match (prev, next) {
            (Some(prev), Some(next)) => prev.1 >= next.1,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => continue,
        };
        let Some((to, _, arc)) = (if backward { prev } else { next }) else {
            continue;
        };
        let line = &mut lines[at / 2];
        if first {
            line.reverse();
        }
        take_full(line, ring, cp.point, to, backward);
        if first {
            line.reverse();
        }
        let place = params[to];
        let neighbour = |end: usize| params[graph.cps[end].point];
        let (from_prev, to_next) = (
            ccw(neighbour(cp.prev), place, length),
            ccw(place, neighbour(cp.next), length),
        );
        graph.cps[at].point = to;
        if backward {
            if cp.prev_trimmed {
                graph.cps[at].not_taken_prev -= arc;
            } else {
                graph.cps[at].not_taken_prev = from_prev;
                graph.cps[cp.prev].not_taken_next = from_prev;
            }
            graph.trim_next(at, 0.0);
            graph.cps[cp.next].prev_trimmed = true;
        } else {
            graph.trim_prev(at, 0.0);
            graph.cps[cp.prev].next_trimmed = true;
            if cp.next_trimmed {
                graph.cps[at].not_taken_next -= arc;
            } else {
                graph.cps[at].not_taken_next = to_next;
                graph.cps[cp.next].not_taken_prev = to_next;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Mid,
}

/// The line being traced by [`loops_in_band`].
struct Trace<'a> {
    band: (Coord, Coord),
    least: f64,
    line: Line,
    /// Where the line last left the band; what follows lies outside.
    left_at: usize,
    out: &'a mut Vec<Line>,
}

impl Trace<'_> {
    fn crossing(&self, a: Point2, b: Point2, side: Side) -> Point2 {
        let x = if side == Side::Left {
            self.band.0
        } else {
            self.band.1
        };
        let y = a.y + ((x - a.x) as f64 * (b.y - a.y) as f64 / (b.x - a.x) as f64) as Coord;
        Point2 { x, y }
    }

    fn outside(&mut self, p: Point2) {
        if self.left_at > 0 {
            self.line.push(p);
        }
    }

    fn leave(&mut self, p: Point2) {
        self.left_at = self.line.len();
        self.line.push(p);
    }

    fn enter(&mut self, p: Point2, side: Side) {
        if self.left_at == 0 {
            self.line.push(p);
            return;
        }
        if (side == Side::Left) == (p.y < self.line[self.left_at].y) {
            // Out and in again further on: the way outside is kept.
            self.line.remove(self.left_at);
        } else {
            self.finish();
            self.line.push(p);
        }
        self.left_at = 0;
    }

    fn finish(&mut self) {
        let mut line = std::mem::take(&mut self.line);
        line.truncate(self.left_at);
        let Some(&start) = line.first() else { return };
        if let Some(last) = self.out.last_mut()
            && let Some(&end) = last.last()
            && {
                let (dx, dy) = ((end.x - start.x) as f64, (end.y - start.y) as f64);
                dx * dx + dy * dy < SCALED_EPSILON
            }
        {
            last.extend_from_slice(&line[1..]);
        } else if length_of(&line) > self.least {
            self.out.push(line);
        }
    }
}

/// `emit_loops_in_band`: of the ring from `span.0` to `span.1` along it,
/// what lies inside the upright `band`, where longer than `least`.
fn loops_in_band(
    band: (Coord, Coord),
    ring: &[Point2],
    params: &[f64],
    span: (f64, f64),
    least: f64,
    out: &mut Vec<Line>,
) {
    let n = ring.len();
    let first_from = |value: f64| params.partition_point(|&p| p < value).min(n);
    let mut begin = first_from(span.0);
    if params[begin] != span.0 && begin > 0 {
        begin -= 1;
    }
    let end = first_from(span.1);
    let on_edge = |edge: usize, value: f64| {
        let (from, to) = (params[edge], params[edge + 1]);
        lerp(
            ring[edge],
            ring[(edge + 1) % n],
            if to > from {
                (value - from) / (to - from)
            } else {
                0.0
            },
        )
    };
    let begin = begin.min(n - 1);
    let start_point = on_edge(begin, span.0);
    // On the ring's closing edge the reference measures from the wrong end
    // of it (`iend` made 0 before `t1` and `t2` are read); not so here.
    let end_point = on_edge(end.max(1) - 1, span.1);
    let end = end % n;
    let side = |p: Point2| {
        if p.x < band.0 {
            Side::Left
        } else if p.x > band.1 {
            Side::Right
        } else {
            Side::Mid
        }
    };
    let mut trace = Trace {
        band,
        least,
        line: Vec::new(),
        left_at: 0,
        out,
    };
    let mut from = start_point;
    let mut from_side = side(from);
    if from_side == Side::Mid {
        trace.line.push(from);
    }
    let mut i = begin;
    while i != end {
        let next = (i + 1) % n;
        let to = if next == end { end_point } else { ring[next] };
        let to_side = side(to);
        match (from_side, to_side) {
            (Side::Mid, Side::Mid) => trace.line.push(to),
            (Side::Mid, _) => {
                let p = trace.crossing(from, to, to_side);
                trace.leave(p);
                trace.outside(to);
            }
            (_, Side::Mid) => {
                let p = trace.crossing(from, to, from_side);
                trace.enter(p, from_side);
                trace.line.push(to);
            }
            _ if from_side != to_side => {
                let p = trace.crossing(from, to, from_side);
                trace.enter(p, from_side);
                let p = trace.crossing(from, to, to_side);
                trace.leave(p);
            }
            _ => trace.outside(to),
        }
        (from, from_side, i) = (to, to_side, next);
    }
    trace.finish();
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::unscaled;

    fn ring(corners: &[(f64, f64)]) -> Polygon {
        Polygon {
            points: corners
                .iter()
                .map(|&(x, y)| Point2::from_mm(x, y))
                .collect(),
        }
    }

    fn area(corners: &[(f64, f64)]) -> ExPolygon {
        ExPolygon {
            contour: ring(corners),
            holes: Vec::new(),
        }
    }

    fn mm(line: &[Point2]) -> f64 {
        length_of(line) / UNITS_PER_MM
    }

    /// The reference's own line, to the last unit: for that the area is
    /// turned before it is drawn in, the pitch cut to whole units and the
    /// first row's place put through a float.
    #[test]
    fn solid_lines_lie_where_the_reference_lays_them() {
        let at = |x, y| Point2 { x, y };
        let one = ExPolygon {
            contour: Polygon {
                points: vec![
                    at(8_385_001, 8_385_001),
                    at(-8_385_001, 8_385_001),
                    at(-8_385_001, -12_000_000),
                    at(8_385_001, -12_000_000),
                ],
            },
            holes: Vec::new(),
        };
        let angle = 2.879_793_167_114_258;
        let lines = swept_lines(&one, 0.377_079_64, 1.0, angle, None).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0][..8],
            [
                at(6_467_342, 8_366_149),
                at(8_196_463, 7_902_832),
                at(8_196_463, 7_512_451),
                at(5_643_697, 8_196_463),
                at(4_186_776, 8_196_462),
                at(8_196_463, 7_122_070),
                at(8_196_463, 6_731_690),
                at(2_729_855, 8_196_462),
            ]
        );
        // Farther out than a float has units for: the row before the first
        // that fits would lie at -20 173 677.
        let far = area(&[(-20.0, -20.0), (20.0, -20.0), (20.0, 20.0), (-20.0, 20.0)]);
        let down = -std::f64::consts::FRAC_PI_2;
        let rows = swept_lines(&far, 0.377_079_64, 1.0, down, Some(at(0, 0))).unwrap();
        let first = (rows[0].iter().map(|p| p.x)).min().unwrap();
        assert_eq!(first, -20_173_676 + 377_079);
    }

    #[test]
    fn the_edge_a_row_does_not_lie_on_is_held_up_too() {
        // 0.4 mm lines covering a quarter of 10 x 6 mm: upright rows
        // 1.6 mm apart through the middle, from -4.8 to 4.8 within the
        // lines' own outline at 0.2 mm in. The rows make one zigzag, and
        // the outline is followed where it runs out past the last rows.
        let area = area(&[(-5.0, -3.0), (5.0, -3.0), (5.0, 3.0), (-5.0, 3.0)]);
        let lines = support_lines(
            &area,
            0.4,
            0.25,
            std::f64::consts::FRAC_PI_2,
            Some(Point2 { x: 0, y: 0 }),
        )
        .unwrap()
        .unwrap();
        let points = || lines.iter().flatten();
        for (least, most) in [
            (points().map(|p| p.x).min(), points().map(|p| p.x).max()),
            (points().map(|p| p.y).min(), points().map(|p| p.y).max()),
        ] {
            let (least, most) = (unscaled(least.unwrap()), unscaled(most.unwrap()));
            assert!((least + most).abs() < 1e-4, "{least} to {most}");
        }
        // Seven rows of 5.6 mm (-4.8, -3.2 .. 4.8) and six joins between.
        assert_eq!(lines.len(), 1);
        assert!(
            (mm(&lines[0]) - (7.0 * 5.6 + 6.0 * 1.6)).abs() < 1.0,
            "{}",
            mm(&lines[0])
        );
    }

    /// The reference's own line for the shelf of the test parts, to the
    /// unit: it turns an area upright as a double and its lines back as a
    /// float (FillRectilinear.cpp `FillSupportBase::fill_surface`). Organic
    /// trees set their tips along these lines, and which of the branches
    /// join hangs on such a unit.
    #[test]
    fn lines_are_turned_back_as_a_float() {
        let area = area(&[
            (15.0, 5.0),
            (-3.785_001, 5.0),
            (-3.785_001, -5.0),
            (15.0, -5.0),
        ]);
        let expected = [
            (-3_596_462, 4_628_724),
            (-3_596_462, 4_811_461),
            (-3_225_186, 4_811_461),
            (-3_596_462, 4_440_185),
            (-3_596_462, 3_199_808),
            (-1_984_809, 4_811_461),
            (-744_432, 4_811_461),
            (-3_596_462, 1_959_431),
            (-3_596_462, 719_054),
            (495_945, 4_811_461),
            (1_736_322, 4_811_461),
            (-3_596_462, -521_323),
            (-3_596_462, -1_761_700),
            (2_976_699, 4_811_461),
            (4_217_076, 4_811_461),
            (-3_596_462, -3_002_077),
            (-3_596_462, -4_242_454),
            (5_457_453, 4_811_461),
            (6_697_830, 4_811_461),
            (-2_925_093, -4_811_461),
            (-1_684_716, -4_811_461),
            (7_938_207, 4_811_461),
            (9_178_584, 4_811_461),
            (-444_339, -4_811_461),
            (796_038, -4_811_461),
            (10_418_961, 4_811_461),
            (11_659_338, 4_811_461),
            (2_036_415, -4_811_461),
            (3_276_792, -4_811_461),
            (12_899_715, 4_811_461),
            (14_140_092, 4_811_461),
            (4_517_169, -4_811_461),
            (5_757_546, -4_811_461),
            (14_811_461, 4_242_454),
            (14_811_461, 3_002_077),
            (6_997_923, -4_811_461),
            (8_238_300, -4_811_461),
            (14_811_461, 1_761_700),
            (14_811_461, 521_323),
            (9_478_677, -4_811_461),
            (10_719_054, -4_811_461),
            (14_811_461, -719_054),
            (14_811_461, -1_959_431),
            (11_959_431, -4_811_461),
            (13_199_808, -4_811_461),
            (14_811_461, -3_199_808),
            (14_811_461, -4_440_185),
            (14_440_185, -4_811_461),
            (14_811_461, -4_811_461),
            (14_811_461, -4_628_724),
        ]
        .map(|(x, y)| Point2 { x, y });
        let lines = support_lines(
            &area,
            0.377_079_64,
            0.429_926_306_009_292_6,
            std::f64::consts::FRAC_PI_4,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(lines, [expected.to_vec()]);
    }

    #[test]
    fn an_area_no_row_crosses_is_outlined() {
        // 1 mm across between two rows 4 mm apart through (10, 0).
        let area = area(&[(1.0, 0.0), (2.0, 0.0), (2.0, 8.0), (1.0, 8.0)]);
        let lines = support_lines(
            &area,
            0.4,
            0.1,
            std::f64::consts::FRAC_PI_2,
            Some(Point2::from_mm(0.0, 0.0)),
        )
        .unwrap()
        .unwrap();
        assert_eq!(lines.len(), 1);
        // Round 0.6 x 7.6 mm, 0.06 mm short of closed.
        assert!((mm(&lines[0]) - (2.0 * (0.6 + 7.6) - 0.06)).abs() < 1e-3);
    }

    #[test]
    fn a_long_edge_beyond_the_last_row_is_followed_as_the_reference_does() {
        // The dense layer under the `shelf` fixture (tools/make_fixture.py)
        // as the reference lays it on its layer at 11.65 mm: 0.377 mm lines
        // 0.877 mm apart across 19.39 x 10 mm, 241.4 mm of them in one
        // path, the left edge 0.69 mm from the first row with them.
        let (w, h) = (19.01 + 0.377, 9.62 + 0.377);
        // The first row 0.69 mm in from the lines' outline.
        let first = 0.69 + 0.377 / 2.0;
        let area = area(&[(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]);
        let lines = support_lines(
            &area,
            0.377,
            0.377 / 0.877,
            std::f64::consts::FRAC_PI_2,
            Some(Point2::from_mm(first, 0.0)),
        )
        .unwrap()
        .unwrap();
        assert_eq!(lines.len(), 1);
        assert!((mm(&lines[0]) - 241.4).abs() < 1.5, "{}", mm(&lines[0]));
    }
}
