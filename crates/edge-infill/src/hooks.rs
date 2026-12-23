//! Joining the lines of an octree pattern: most of them end on another
//! line, and are tied to it by a hook along it, or run on along it into
//! the next line that ends there. A port of FillAdaptive.cpp
//! `connect_lines_using_hooks`.

use edge_geom::{Coord, ExPolygon, Point2};

/// libslic3r's `SCALED_EPSILON`.
const NEAR: f64 = 100.0;

type Segment = (Point2, Point2);
type V2 = (f64, f64);

fn minus(a: Point2, b: Point2) -> V2 {
    ((a.x - b.x) as f64, (a.y - b.y) as f64)
}

fn dot(a: V2, b: V2) -> f64 {
    a.0 * b.0 + a.1 * b.1
}

fn cross(a: V2, b: V2) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn unit(v: V2) -> V2 {
    let length = v.0.hypot(v.1);
    if length > 0.0 {
        (v.0 / length, v.1 / length)
    } else {
        v
    }
}

/// `p` moved by `by` times `v`, the step cut to whole units.
fn moved(p: Point2, v: V2, by: f64) -> Point2 {
    Point2 {
        x: p.x + (v.0 * by) as Coord,
        y: p.y + (v.1 * by) as Coord,
    }
}

/// How far a point is from a segment, squared.
pub(crate) fn from_segment((a, b): Segment, p: Point2) -> f64 {
    from_ends(
        (a.x as f64, a.y as f64),
        (b.x as f64, b.y as f64),
        (p.x as f64, p.y as f64),
    )
}

fn from_ends(a: V2, b: V2, p: V2) -> f64 {
    let (v, w) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let length = dot(v, v);
    let along = if length > 0.0 {
        (dot(w, v) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let off = (w.0 - along * v.0, w.1 - along * v.1);
    dot(off, off)
}

/// Where two segments cross (Line.hpp `line_alg::intersection`).
fn crossing(one: Segment, other: Segment) -> Option<Point2> {
    let (v1, v2) = (minus(one.1, one.0), minus(other.1, other.0));
    let across = cross(v1, v2);
    if across.abs() < 1e-4 {
        return None;
    }
    let from = minus(one.0, other.0);
    let (t1, t2) = (cross(v2, from) / across, cross(v1, from) / across);
    ((0.0..=1.0).contains(&t1) && (0.0..=1.0).contains(&t2)).then_some(Point2 {
        x: (one.0.x as f64 + t1 * v1.0) as Coord,
        y: (one.0.y as f64 + t1 * v1.1) as Coord,
    })
}

/// Segments by the cells they pass through. The reference keeps them in
/// single precision, and so do these, for what is measured from them.
struct Near {
    low: Point2,
    cell: Coord,
    cols: i64,
    rows: i64,
    cells: Vec<Vec<u32>>,
    segments: Vec<(V2, V2)>,
    gone: Vec<bool>,
}

fn single(p: Point2) -> V2 {
    (f64::from(p.x as f32), f64::from(p.y as f32))
}

impl Near {
    /// Room for segments and questions within the bounds given; what lies
    /// outside is counted to the cells at the edge.
    fn new(low: Point2, high: Point2, cell: Coord) -> Self {
        let mut cell = cell.max(1);
        let across = |cell: Coord| ((high.x - low.x) / cell + 1, (high.y - low.y) / cell + 1);
        while across(cell).0.saturating_mul(across(cell).1) > 1 << 18 {
            cell *= 2;
        }
        let (cols, rows) = across(cell);
        Near {
            low,
            cell,
            cols,
            rows,
            cells: vec![Vec::new(); (cols * rows) as usize],
            segments: Vec::new(),
            gone: Vec::new(),
        }
    }

    /// Every cell a segment passes through, with `spare` units round it.
    fn along(&self, (a, b): (V2, V2), spare: f64, mut visit: impl FnMut(usize)) {
        let cell = self.cell as f64;
        let col = |x: f64| (((x - self.low.x as f64) / cell) as i64).clamp(0, self.cols - 1);
        let row = |y: f64| (((y - self.low.y as f64) / cell) as i64).clamp(0, self.rows - 1);
        let (from, to) = (row(a.1.min(b.1) - spare), row(a.1.max(b.1) + spare));
        for at in from..=to {
            // The stretch of it within this row; the rows at the edge hold
            // all that is beyond them.
            let x_at = |y: f64| {
                let t = ((y - a.1) / (b.1 - a.1)).clamp(0.0, 1.0);
                a.0 + t * (b.0 - a.0)
            };
            let bottom = self.low.y as f64 + at as f64 * cell - spare;
            let (mut x0, mut x1) = (a.0, b.0);
            if a.1 != b.1 && from != to {
                let (low_end, high_end) = if a.1 < b.1 { (a, b) } else { (b, a) };
                x0 = if at == from { low_end.0 } else { x_at(bottom) };
                x1 = if at == to {
                    high_end.0
                } else {
                    x_at(bottom + cell + 2.0 * spare)
                };
            }
            for along in col(x0.min(x1) - spare)..=col(x0.max(x1) + spare) {
                visit((at * self.cols + along) as usize);
            }
        }
    }

    fn insert(&mut self, (a, b): Segment) {
        let segment = (single(a), single(b));
        let number = self.segments.len() as u32;
        let mut cells = Vec::new();
        self.along(segment, 32.0, |cell| cells.push(cell));
        for cell in cells {
            self.cells[cell].push(number);
        }
        self.segments.push(segment);
        self.gone.push(false);
    }

    /// The segments in the cells round about `around`, each once, in the
    /// order they were put in.
    fn about(&self, around: (V2, V2), spare: f64) -> Vec<usize> {
        let mut found = Vec::new();
        self.along(around, spare, |cell| {
            found.extend(self.cells[cell].iter().map(|at| *at as usize));
        });
        found.sort_unstable();
        found.dedup();
        found.retain(|at| !self.gone[*at]);
        found
    }

    /// The segment nearest to a point of those within `reach` that `fits`.
    fn nearest(&self, p: Point2, reach: f64, fits: impl Fn(usize) -> bool) -> Option<usize> {
        let p = single(p);
        self.about((p, p), reach)
            .into_iter()
            .filter(|at| fits(*at))
            .map(|at| (from_ends(self.segments[at].0, self.segments[at].1, p), at))
            .filter(|(away, _)| *away <= reach * reach)
            .min_by(|one, other| one.0.total_cmp(&other.0))
            .map(|(_, at)| at)
    }

    /// The segments that meet the one given.
    fn meeting(&self, (a, b): Segment) -> Vec<usize> {
        let segment = (single(a), single(b));
        self.about(segment, 32.0)
            .into_iter()
            .filter(|at| meet(self.segments[*at], segment))
            .collect()
    }
}

/// Whether two segments have a point in common.
fn meet((a, b): (V2, V2), (c, d): (V2, V2)) -> bool {
    let less = |p: V2, q: V2| (p.0 - q.0, p.1 - q.1);
    let side = |p: V2, q: V2, r: V2| cross(less(q, p), less(r, p));
    let within = |p: V2, q: V2, r: V2| {
        r.0 >= p.0.min(q.0) && r.0 <= p.0.max(q.0) && r.1 >= p.1.min(q.1) && r.1 <= p.1.max(q.1)
    };
    let (s1, s2) = (side(a, b, c), side(a, b, d));
    let (s3, s4) = (side(c, d, a), side(c, d, b));
    (((s1 > 0.0 && s2 < 0.0) || (s1 < 0.0 && s2 > 0.0))
        && ((s3 > 0.0 && s4 < 0.0) || (s3 < 0.0 && s4 > 0.0)))
        || (s1 == 0.0 && within(a, b, c))
        || (s2 == 0.0 && within(a, b, d))
        || (s3 == 0.0 && within(c, d, a))
        || (s4 == 0.0 && within(c, d, b))
}

/// An end of a line that stops on another (`Intersection`).
#[derive(Clone, Copy)]
struct Stop {
    /// The line stopped on, and the one that stops, as they first lay.
    on: usize,
    line: usize,
    /// The path that line is part of by now.
    path: usize,
    point: Point2,
    /// Whether `point` starts the path or ends it.
    front: bool,
    /// Which side of `on` the line lies.
    left: bool,
    used: bool,
}

/// The widths hooks are laid by, in units.
struct Widths {
    /// How far a hook lies off the line it runs along.
    offset: f64,
    /// How far short of another line it stops.
    trim: f64,
    hook: f64,
}

/// The lines of the pattern as they are first laid, and what is near.
struct Laid {
    lines: Vec<Segment>,
    near: Near,
    widths: Widths,
}

impl Laid {
    fn direction(&self, line: usize) -> V2 {
        unit(minus(self.lines[line].1, self.lines[line].0))
    }

    /// `line` moved to where a hook along it lies, and made longer at both
    /// ends, so that it meets the lines beside it (`create_offset_line`).
    fn beside(&self, line: Segment, stop: &Stop) -> Segment {
        let along = self.direction(stop.on);
        let side = if stop.left { 1.0 } else { -1.0 } * self.widths.offset;
        let (a, b) = (
            moved(line.0, (-along.1, along.0), side),
            moved(line.1, (-along.1, along.0), side),
        );
        let on = unit(minus(b, a));
        let more = f64::from((self.widths.offset * 1.16) as Coord as f32);
        (moved(a, on, -more), moved(b, on, more))
    }

    /// How long a hook from `from` towards `way` can be before it comes to
    /// a line, the edge, or the hook at its own path's other end.
    fn room(&self, from: Point2, way: V2, met: &[usize], own: Option<(Point2, Segment)>) -> f64 {
        let short = |other: V2| self.widths.trim * cross(way, unit(other)).abs();
        let at = (from.x as f64, from.y as f64);
        let mut most = self.widths.hook;
        for &segment in met {
            let (a, b) = self.near.segments[segment];
            let along = (b.0 - a.0, b.1 - a.1);
            let mut room = cross((a.0 - at.0, a.1 - at.1), along) / cross(way, along);
            if segment < self.lines.len() {
                room -= short(along);
            }
            if room < most {
                most = room;
            }
        }
        if let Some((point, hook)) = own {
            most = most.min(dot(minus(point, from), way) - short(minus(hook.1, hook.0)));
        }
        most.max(0.0)
    }

    /// Ties a path's end to the line it stops on, by a hook along that line
    /// to the side with more room (`add_hook`).
    fn hook(&self, stop: &Stop, path: &mut Vec<Point2>) {
        if self.widths.hook < NEAR {
            return;
        }
        let Some(start) = crossing(
            self.lines[stop.line],
            self.beside(self.lines[stop.on], stop),
        ) else {
            return;
        };
        let other = other_hook(path, stop.front);
        let along = self.direction(stop.on);
        let reach = self.widths.hook + 1.16 * self.widths.trim;
        let room = |way: V2| {
            let line = (start, moved(start, way, reach));
            let mut met = self.near.meeting(line);
            met.retain(|segment| *segment != stop.line);
            let own = other.and_then(|hook| Some((crossing(hook, line)?, hook)));
            self.room(start, way, &met, own)
        };
        let forward = room(along);
        let backward = if forward < self.widths.hook - NEAR {
            room((-along.0, -along.1))
        } else {
            0.0
        };
        let end = moved(
            start,
            along,
            if forward > backward {
                forward
            } else {
                -backward
            },
        );
        if stop.front {
            path[0] = start;
            path.insert(0, end);
        } else {
            *path.last_mut().expect("a path has points") = start;
            path.push(end);
        }
    }
}

/// The hook at the far end of a path, or what is next to its last line.
fn other_hook(path: &[Point2], front: bool) -> Option<Segment> {
    match path {
        [.., before, last, _] if !front => Some((*last, *before)),
        [_, first, after, ..] if front => Some((*first, *after)),
        _ => None,
    }
}

/// The path a line's points went to.
fn now_in(merged: &mut [usize], path: usize) -> usize {
    let mut at = path;
    while merged[at] != at {
        at = merged[at];
    }
    merged[path] = at;
    at
}

/// Joins an octree pattern's `lines`, cut to `boundary` already, where they
/// stop on one another. `spacing` is a line's, `hook` the longest hook and
/// `joined` the longest join, all in units.
pub(crate) fn join(
    lines: Vec<Vec<Point2>>,
    boundary: &ExPolygon,
    spacing: f64,
    hook: f64,
    joined: f64,
) -> Vec<Vec<Point2>> {
    let mut paths: Vec<Vec<Point2>> = lines
        .into_iter()
        .filter(|line| line.len() > 1)
        .map(|line| vec![line[0], line[line.len() - 1]])
        .collect();
    if paths.len() < 2 {
        return paths;
    }
    let single = |x: f64| f64::from(x as f32);
    let widths = Widths {
        offset: single(spacing * 0.81),
        trim: single(spacing * 0.5 * 0.75),
        hook: single(hook),
    };
    let rings = || std::iter::once(&boundary.contour).chain(&boundary.holes);
    let bounds = (rings().flat_map(|ring| &ring.points))
        .chain(paths.iter().flatten())
        .fold(None, |bounds: Option<(Point2, Point2)>, p| {
            let (low, high) = bounds.unwrap_or((*p, *p));
            Some((
                Point2 {
                    x: low.x.min(p.x),
                    y: low.y.min(p.y),
                },
                Point2 {
                    x: high.x.max(p.x),
                    y: high.y.max(p.y),
                },
            ))
        });
    let (low, high) = bounds.expect("there are lines");
    let mut near = Near::new(low, high, (2.0 * spacing) as Coord);

    // Pieces of one line parted by a dent in the edge are one again; those
    // that touch end to end otherwise are kept in mind, the first first.
    const CLOSE: f64 = 1200.0;
    let mut touching: Vec<(usize, usize)> = Vec::new();
    for at in 0..paths.len() {
        let mut found = [None, None];
        if at > 0 {
            for (end, found) in found.iter_mut().enumerate() {
                let (point, far) = (paths[at][end], paths[at][1 - end]);
                let Some(other) = near.nearest(point, CLOSE, |_| true) else {
                    continue;
                };
                let (first, last) = (paths[other][0], paths[other][1]);
                let away = |p: Point2, q: Point2| dot(minus(p, q), minus(p, q));
                let closest = away(first, point).min(away(last, point));
                if closest >= CLOSE * CLOSE || away(first, far).min(away(last, far)) <= closest {
                    continue;
                }
                let alike = dot(unit(minus(far, point)), unit(minus(last, first))).abs();
                if alike > 0.99 {
                    near.gone[other] = true;
                    *found = Some((other, closest == away(first, point)));
                } else {
                    touching.push((other.min(at), other.max(at)));
                }
            }
        }
        for (end, found) in found.into_iter().enumerate() {
            if let Some((other, by_its_first)) = found
                && let [first, last] = paths[other][..]
            {
                paths[at][end] = if by_its_first { last } else { first };
                paths[other].clear();
            }
        }
        near.insert((paths[at][0], paths[at][1]));
    }
    touching.sort_unstable();
    touching.dedup();
    let nowhere = Point2 { x: 0, y: 0 };
    let mut laid = Laid {
        lines: (paths.iter())
            .map(|path| match path[..] {
                [a, b] => (a, b),
                _ => (nowhere, nowhere),
            })
            .collect(),
        near,
        widths,
    };

    let mut stops = stops_of(&laid, &mut paths, &touching);
    // By the line stopped on and the side of it.
    stops.sort_by_key(|stop| (stop.on, stop.left));

    // From here on the edge counts as something not to cross.
    for ring in rings() {
        for (at, point) in ring.points.iter().enumerate() {
            let before = ring.points[(at + ring.points.len() - 1) % ring.points.len()];
            laid.near.insert((before, *point));
        }
    }

    let mut merged: Vec<usize> = (0..paths.len()).collect();
    // Those that touch end to end are one path, but never a closed one.
    for &(one, other) in touching.iter().rev() {
        let other = now_in(&mut merged, other);
        if one == other || paths[one].is_empty() || paths[other].is_empty() {
            continue;
        }
        let mut second = std::mem::take(&mut paths[other]);
        let first = &mut paths[one];
        let away = |p: Option<&Point2>, q: Option<&Point2>| match (p, q) {
            (Some(p), Some(q)) => dot(minus(*p, *q), minus(*p, *q)),
            _ => f64::MAX,
        };
        let from_first = (
            away(first.first(), second.first()),
            away(first.first(), second.last()),
        );
        let from_last = (
            away(first.last(), second.first()),
            away(first.last(), second.last()),
        );
        let (nearest_first, nearest_last) =
            (from_first.0.min(from_first.1), from_last.0.min(from_last.1));
        if nearest_first < nearest_last {
            first.reverse();
            if from_first.1 == nearest_first {
                second.reverse();
            }
        } else if from_last.1 == nearest_last {
            second.reverse();
        }
        let end = first.last_mut().expect("a path has points");
        *end = Point2 {
            x: (end.x + second[0].x) / 2,
            y: (end.y + second[0].y) / 2,
        };
        first.extend(&second[1..]);
        merged[other] = one;
    }

    // Line by line stopped on, each side by itself, from end to end.
    let mut from = 0;
    while from < stops.len() {
        let of = (stops[from].on, stops[from].left);
        let to = from + stops[from..].partition_point(|stop| (stop.on, stop.left) == of);
        let (a, b) = laid.lines[of.0];
        let along = minus(b, a);
        let row = &mut stops[from..to];
        let place = |stop: &Stop| dot(along, (stop.point.x as f64, stop.point.y as f64));
        row.sort_by(|one, other| place(one).total_cmp(&place(other)));
        for at in 0..row.len() {
            let around = at.saturating_sub(1)..(at + 2).min(row.len());
            for stop in &mut row[around] {
                stop.path = now_in(&mut merged, stop.path);
                if let (false, Some(first)) = (stop.used, paths[stop.path].first()) {
                    stop.front = *first == stop.point;
                }
            }
            let fresh = |stop: &Stop| !stop.used && !paths[stop.path].is_empty();
            if !fresh(&row[at]) {
                continue;
            }
            let next = neighbour(row, at, &place, &fresh);
            let ends = next
                .filter(|next| fresh(&row[*next]))
                .and_then(|next| laid.span(&row[at], &row[next], joined));
            match (next, ends) {
                (Some(next), Some(ends)) => {
                    laid.run_on((&row[at], &row[next]), ends, &mut paths, &mut merged);
                    row[next].used = true;
                }
                _ => {
                    let stop = row[at];
                    laid.hook(&stop, &mut paths[stop.path]);
                }
            }
            row[at].used = true;
        }
        from = to;
    }
    paths.retain(|path| !path.is_empty());
    paths
}

/// Which of the stops before and after one its path runs on to: the nearer
/// where both are free (`get_nearest_intersection`).
fn neighbour(
    row: &[Stop],
    at: usize,
    place: &impl Fn(&Stop) -> f64,
    fresh: &impl Fn(&Stop) -> bool,
) -> Option<usize> {
    match (
        at.checked_sub(1),
        Some(at + 1).filter(|next| *next < row.len()),
    ) {
        (Some(before), Some(after)) => {
            let onward = if fresh(&row[before]) && fresh(&row[after]) {
                place(&row[after]) - place(&row[at]) < place(&row[at]) - place(&row[before])
            } else {
                fresh(&row[after])
            };
            Some(if onward { after } else { before })
        }
        (before, after) => before.or(after),
    }
}

impl Laid {
    /// The ends of the join from one stop to the next on the same line,
    /// where it is no longer than `most` and crosses nothing.
    fn span(&self, one: &Stop, other: &Stop, most: f64) -> Option<Segment> {
        let line = self.beside((one.point, other.point), one);
        let ends = (
            crossing(self.lines[one.line], line)?,
            crossing(self.lines[other.line], line)?,
        );
        let span = minus(ends.1, ends.0);
        (dot(span, span) <= most * most
            && (self.near.meeting(ends).iter()).all(|at| *at == one.line || *at == other.line))
        .then_some(ends)
    }

    /// Runs one path on into another along the line both stop on, or closes
    /// one path on itself.
    fn run_on(
        &self,
        (one, other): (&Stop, &Stop),
        (start, end): Segment,
        paths: &mut [Vec<Point2>],
        merged: &mut [usize],
    ) {
        if one.path == other.path {
            let (start, end) = if one.front {
                (start, end)
            } else {
                (end, start)
            };
            let path = &mut paths[one.path];
            path[0] = start;
            *path.last_mut().expect("a path has points") = end;
            path.insert(0, end);
            return;
        }
        // A hook already made at the far end of either is cut short where
        // the join comes by it.
        let along = self.direction(one.on);
        let side = if one.left { 1.0 } else { -1.0 } * self.widths.trim;
        let past = (
            moved(start, (-along.1, along.0), side),
            moved(end, (-along.1, along.0), side),
        );
        let cut = |stop: &Stop| {
            let path = &paths[stop.path];
            (path.len() == 3)
                .then(|| crossing(other_hook(path, stop.front)?, past))
                .flatten()
        };
        let (cut_start, cut_end) = (cut(one), cut(other));
        let mut path = std::mem::take(&mut paths[one.path]);
        let mut second = std::mem::take(&mut paths[other.path]);
        if one.front {
            path.reverse();
        }
        if !other.front {
            second.reverse();
        }
        if let Some(point) = cut_start {
            path[0] = point;
        }
        *path.last_mut().expect("a path has points") = start;
        path.push(end);
        path.extend(&second[1..]);
        if let Some(point) = cut_end {
            *path.last_mut().expect("a path has points") = point;
        }
        let (keep, gone) = (one.path.min(other.path), one.path.max(other.path));
        paths[keep] = path;
        merged[gone] = keep;
    }
}

/// Where lines stop on others, less those too short to be worth tying: the
/// shortest are dropped, and those a little longer only cut back.
fn stops_of(laid: &Laid, paths: &mut [Vec<Point2>], touching: &[(usize, usize)]) -> Vec<Stop> {
    let offset = laid.widths.offset;
    let slant = (std::f64::consts::PI / 6.0).cos();
    let drop = [
        offset * (1.0 / slant + 1.5) + NEAR,
        offset * (2.0 / slant + 0.5) + NEAR,
    ];
    let mut stops: Vec<Stop> = Vec::new();
    for at in 0..paths.len() {
        let [first, last] = paths[at][..] else {
            continue;
        };
        let on = |point: Point2| -> Option<usize> {
            // Beyond this from every line it stops on none.
            const REACH: f64 = 1000.0;
            let found = laid.near.nearest(point, REACH + 64.0, |other| {
                let (a, b) = laid.lines[other];
                let (v, w) = (minus(b, a), minus(point, a));
                let (along, length) = (dot(w, v), dot(v, v));
                other != at && length > 0.0 && along > NEAR && along < length - NEAR
            })?;
            let [a, b] = paths[found][..] else {
                return None;
            };
            (from_segment((a, b), point) <= REACH * REACH
                && touching
                    .binary_search(&(at.min(found), at.max(found)))
                    .is_err())
            .then_some(found)
        };
        let ends = [on(first), on(last)];
        let count = ends.iter().flatten().count();
        if count == 0 {
            continue;
        }
        let length = minus(last, first).0.hypot(minus(last, first).1);
        if length < drop[count - 1] {
            paths[at].clear();
        } else if length > drop[count - 1] + offset {
            for (end, on) in ends.into_iter().enumerate() {
                let Some(on) = on else { continue };
                let (point, far) = (paths[at][end], paths[at][1 - end]);
                let (a, b) = laid.lines[on];
                stops.push(Stop {
                    on,
                    line: at,
                    path: at,
                    point,
                    front: end == 0,
                    left: cross(minus(b, a), minus(far, point)) > 0.0,
                    used: false,
                });
            }
        } else {
            let back = laid.widths.trim * 1.155;
            for (end, on) in ends.into_iter().enumerate() {
                if on.is_some() {
                    let (point, far) = (paths[at][end], paths[at][1 - end]);
                    paths[at][end] = moved(point, unit(minus(far, point)), back);
                }
            }
        }
    }
    stops.retain(|stop| !paths[stop.on].is_empty());
    stops
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mm(points: &[(f64, f64)]) -> Vec<Point2> {
        points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect()
    }

    fn square() -> ExPolygon {
        ExPolygon {
            contour: edge_geom::Polygon {
                points: mm(&[(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]),
            },
            holes: Vec::new(),
        }
    }

    fn laid(lines: &[&[(f64, f64)]]) -> Vec<Vec<Point2>> {
        let lines = lines.iter().map(|line| mm(line)).collect();
        join(lines, &square(), 450_000.0, 2_000_000.0, 3_000_000.0)
    }

    const LEVEL: [(f64, f64); 2] = [(-10.0, 0.0), (10.0, 0.0)];

    /// FillAdaptive.cpp `connect_lines_using_hooks`: a line stops 0.81 of
    /// a line's width short of the one it ends on, and runs on beside it.
    #[test]
    fn a_line_that_ends_on_another_is_hooked_to_it() {
        assert_eq!(
            laid(&[&LEVEL, &[(0.0, 0.0), (0.0, 10.0)]]),
            [mm(&LEVEL), mm(&[(2.0, 0.3645), (0.0, 0.3645), (0.0, 10.0)])]
        );
        // From below, on the other side.
        assert_eq!(
            laid(&[&LEVEL, &[(0.0, -10.0), (0.0, 0.0)]])[1][1..],
            mm(&[(0.0, -0.3645), (2.0, -0.3645)])
        );
    }

    /// Two that end on the same line near one another are one, with no
    /// hooks.
    #[test]
    fn neighbours_on_a_line_are_joined_along_it() {
        assert_eq!(
            laid(&[
                &LEVEL,
                &[(0.0, 0.0), (0.0, 10.0)],
                &[(1.5, 0.0), (1.5, 10.0)]
            ]),
            [
                mm(&LEVEL),
                mm(&[(0.0, 10.0), (0.0, 0.3645), (1.5, 0.3645), (1.5, 10.0)])
            ]
        );
        // Further off than the longest join they are two.
        let apart = laid(&[
            &LEVEL,
            &[(0.0, 0.0), (0.0, 10.0)],
            &[(6.0, 0.0), (6.0, 10.0)],
        ]);
        assert_eq!(apart.len(), 3);
    }

    /// A line that stops at the area's edge keeps its end.
    #[test]
    fn an_end_on_the_edge_is_left() {
        let lines: [&[(f64, f64)]; 2] = [&LEVEL, &[(3.0, 4.0), (3.0, 10.0)]];
        assert_eq!(laid(&lines), lines.map(mm));
    }
}
