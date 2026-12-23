//! The lines of adaptive and support cubic that turn back where they would
//! cross (`sparse_infill_strategy` at `non_crossing`; FillAdaptive.cpp
//! `multiline_paths`).
//!
//! The lines run three ways, 60 degrees apart. Taking one of the ways as
//! level, every path runs from left to right and at a crossing goes on
//! along the line it would have crossed; the two that turn there are cut
//! back so that they keep `apart` from one another. A path that ends on
//! another stops short of its wall.

use std::collections::HashMap;

use edge_geom::{Point2, UNITS_PER_MM};

type V = [f64; 2];

/// A straight line as its slope and its height at x = 0.
#[derive(Debug, Clone, Copy)]
struct Straight {
    slope: f64,
    height: f64,
}

impl Straight {
    fn at(self, x: f64) -> f64 {
        self.slope * x + self.height
    }
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}

fn along(a: V, by: f64, way: V) -> V {
    [a[0] + by * way[0], a[1] + by * way[1]]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: V, b: V) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn norm(a: V) -> f64 {
    a[0].hypot(a[1])
}

fn turned(p: V, angle: f64) -> V {
    let (sin, cos) = angle.sin_cos();
    [cos * p[0] - sin * p[1], sin * p[0] + cos * p[1]]
}

/// The way each of the three sets of lines runs, the first level.
fn ways() -> [V; 3] {
    let up = 0.5 * 3f64.sqrt();
    [[1.0, 0.0], [0.5, up], [0.5, -up]]
}

/// A line of a set, its first end to the left.
struct Line {
    a: V,
    b: V,
    set: usize,
    on: Straight,
    /// The crossings on it, by x.
    crossings: Vec<(f64, usize)>,
}

impl Line {
    fn long(&self) -> f64 {
        norm(sub(self.b, self.a))
    }

    fn how_far(&self, p: V) -> f64 {
        dot(ways()[self.set], sub(p, self.a))
    }
}

#[derive(Default)]
struct Crossing {
    at: V,
    lines: Vec<usize>,
    /// The line each path through comes by and goes on by, from below up.
    through: Vec<(usize, usize)>,
    /// The path and which of its bends each of those is; None where it goes
    /// straight on.
    bends: Vec<Option<(usize, usize)>>,
}

struct Path {
    /// Its start, its bends and its end.
    points: Vec<V>,
    /// The line each piece is of.
    lines: Vec<usize>,
    /// The crossing each bend is at.
    crossings: Vec<usize>,
    /// Whether each bend turns up.
    up: Vec<bool>,
    cuts: Vec<Vec<Straight>>,
    /// Lines a bend is moved to so that a wall keeps off a neighbour's cut.
    pushes: Vec<(Straight, usize)>,
    /// The crossing where it starts or ends on another line.
    starts_on: Option<usize>,
    ends_on: Option<usize>,
}

/// A line's pieces, those that lie in one another's run made one.
fn sets_of(lines: &[(Point2, Point2)], sweep: usize, cover: (Point2, Point2)) -> Option<Vec<Line>> {
    let near = near();
    let turn = -(sweep as f64) * std::f64::consts::FRAC_PI_3;
    let ways = ways();
    let square = |way: V| [-way[1], way[0]];
    let mut pieces: [Vec<[f64; 3]>; 3] = Default::default();
    for &(a, b) in lines {
        let plain = |p: Point2| [p.x as f64, p.y as f64];
        let Some((a, b)) = clipped(plain(a), plain(b), plain(cover.0), plain(cover.1)) else {
            continue;
        };
        if norm(sub(b, a)) < 10.0 * near {
            continue;
        }
        let (a, b) = (turned(a, turn), turned(b, turn));
        let d = sub(b, a);
        let angle = d[1].atan2(d[0]) / std::f64::consts::FRAC_PI_3;
        if (angle - angle.round()).abs() > 0.01 {
            return None;
        }
        let set = (angle.round() as i64).rem_euclid(3) as usize;
        let (from, to) = (dot(ways[set], a), dot(ways[set], b));
        pieces[set].push([dot(square(ways[set]), a), from.min(to), from.max(to)]);
    }
    let mut out = Vec::new();
    for (set, mut pieces) in pieces.into_iter().enumerate() {
        let way = ways[set];
        let slope = way[1] / way[0];
        pieces.sort_by(|a, b| a[0].total_cmp(&b[0]));
        let mut rest = &mut pieces[..];
        while let Some(first) = rest.first().map(|piece| piece[0]) {
            let count = rest
                .iter()
                .position(|piece| piece[0] - first >= near)
                .unwrap_or(rest.len());
            let (row, others) = rest.split_at_mut(count);
            rest = others;
            row.sort_by(|a, b| a[1].total_cmp(&b[1]));
            let off = row.iter().map(|piece| piece[0] / count as f64).sum::<f64>();
            let mut push = |from: f64, to: f64| {
                let end = |s: f64| along([s * way[0], s * way[1]], off, square(way));
                let a = end(from);
                out.push(Line {
                    a,
                    b: end(to),
                    set,
                    on: Straight {
                        slope,
                        height: a[1] - slope * a[0],
                    },
                    crossings: Vec::new(),
                });
            };
            let (mut from, mut to) = (row[0][1], row[0][2]);
            for piece in &row[1..] {
                if piece[1] <= to + near {
                    to = to.max(piece[2]);
                } else {
                    push(from, to);
                    (from, to) = (piece[1], piece[2]);
                }
            }
            push(from, to);
        }
    }
    Some(out)
}

/// What is taken for the same place, in whole units.
fn near() -> f64 {
    0.002 * UNITS_PER_MM
}

/// The part of a line in a box (`liang_barsky_line_clipping`).
fn clipped(a: V, b: V, low: V, high: V) -> Option<(V, V)> {
    let d = sub(b, a);
    let (mut first, mut last) = (0.0f64, 1.0f64);
    for k in 0..2 {
        for (toward, room) in [(-d[k], a[k] - low[k]), (d[k], high[k] - a[k])] {
            if toward == 0.0 {
                if room < 0.0 {
                    return None;
                }
            } else {
                let at = room / toward;
                if toward < 0.0 {
                    first = first.max(at);
                } else {
                    last = last.min(at);
                }
            }
        }
    }
    (first <= last).then(|| (along(a, first, d), along(a, last, d)))
}

/// Where lines cross, or one ends on another.
fn crossings_of(lines: &mut [Line]) -> Vec<Crossing> {
    let near = near();
    let mut hits: Vec<(V, usize, usize)> = Vec::new();
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&l, &r| lines[l].a[0].total_cmp(&lines[r].a[0]));
    for (number, &i) in order.iter().enumerate() {
        let one = &lines[i];
        for &j in order[number + 1..]
            .iter()
            .take_while(|&&j| lines[j].a[0] <= one.b[0] + near)
        {
            let other = &lines[j];
            if one.set == other.set {
                continue;
            }
            let x = (other.on.height - one.on.height) / (one.on.slope - other.on.slope);
            let p = [x, one.on.at(x)];
            let holds = |line: &Line| {
                let t = line.how_far(p);
                t > -near && t < line.long() + near
            };
            if holds(one) && holds(other) {
                hits.push((p, i, j));
            }
        }
    }
    hits.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
    let mut crossings: Vec<Crossing> = Vec::new();
    for (p, i, j) in hits {
        let found = (crossings.iter().enumerate().rev())
            .take_while(|(_, crossing)| crossing.at[0] > p[0] - near)
            .find(|(_, crossing)| (crossing.at[1] - p[1]).abs() < near)
            .map(|(index, _)| index);
        let index = found.unwrap_or_else(|| {
            crossings.push(Crossing {
                at: p,
                ..Crossing::default()
            });
            crossings.len() - 1
        });
        for line in [i, j] {
            if !crossings[index].lines.contains(&line) {
                crossings[index].lines.push(line);
            }
        }
    }
    for line in lines.iter_mut() {
        line.crossings.clear();
    }
    for (index, crossing) in crossings.iter().enumerate() {
        for &line in &crossing.lines {
            lines[line].crossings.push((crossing.at[0], index));
        }
    }
    for line in lines.iter_mut() {
        line.crossings
            .sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    }
    crossings
}

/// Whether a line goes on past a point of it, to the left or the right.
fn goes_on(line: &Line, at: V, right: bool) -> bool {
    let t = line.how_far(at);
    if right {
        t < line.long() - near()
    } else {
        t > near()
    }
}

/// A line that ends on another just past a crossing ends at the crossing:
/// its stub would leave a hole there.
fn without_stubs(lines: &mut [Line], apart: f64) -> Vec<Crossing> {
    let near = near();
    let mut crossings = crossings_of(lines);
    for _ in 0..3 {
        let mut touched = vec![false; lines.len()];
        let mut changed = false;
        for index in 0..crossings.len() {
            let crossing = &crossings[index];
            let &[one, other] = &crossing.lines[..] else {
                continue;
            };
            let at = crossing.at;
            let crosses =
                |line: usize| goes_on(&lines[line], at, false) && goes_on(&lines[line], at, true);
            if touched[one] || touched[other] || !crosses(one) || !crosses(other) {
                continue;
            }
            // How far each goes on at the shorter end where it ends on
            // another line; whether that is its second end; and where.
            let stub = |line: usize| -> Option<(f64, bool, usize)> {
                let line = &lines[line];
                let place = line.crossings.iter().position(|&(_, c)| c == index)?;
                let t = line.how_far(at);
                let far = |place: usize| line.how_far(crossings[line.crossings[place].1].at);
                let mut stub = None;
                if place + 1 < line.crossings.len() && line.long() - far(place + 1) < near {
                    stub = Some((line.long() - t, true, line.crossings[place + 1].1));
                }
                if place > 0
                    && far(place - 1) < near
                    && stub.is_none_or(|(length, _, _)| t < length)
                {
                    stub = Some((t, false, line.crossings[place - 1].1));
                }
                stub
            };
            let length = |stub: &Option<(f64, bool, usize)>| stub.map_or(f64::MAX, |s| s.0);
            let (first, second) = (stub(one), stub(other));
            let (line, stub) = if length(&first) <= length(&second) {
                (one, first)
            } else {
                (other, second)
            };
            let Some((length, second_end, end)) = stub else {
                continue;
            };
            if length >= 2.0 * apart {
                continue;
            }
            if second_end {
                lines[line].b = at;
            } else {
                lines[line].a = at;
            }
            // What is known of the crossings of that line and of those it
            // ended on is out of date until the next round.
            for &line in &crossings[end].lines {
                touched[line] = true;
            }
            changed = true;
        }
        if !changed {
            break;
        }
        crossings = crossings_of(lines);
    }
    crossings
}

/// The paths from left to right that go on by the other line at each
/// crossing.
fn bounced(lines: &[Line], crossings: &mut [Crossing]) -> Vec<Path> {
    let near = near();
    for crossing in crossings.iter_mut() {
        let mut left: Vec<usize> = (crossing.lines.iter().copied())
            .filter(|&line| {
                goes_on(&lines[line], crossing.at, false)
                    && goes_on(&lines[line], crossing.at, true)
            })
            .collect();
        let mut right = left.clone();
        let slope = |line: &usize| lines[*line].on.slope;
        left.sort_by(|l, r| slope(r).total_cmp(&slope(l)));
        right.sort_by(|l, r| slope(l).total_cmp(&slope(r)));
        crossing.through = left.into_iter().zip(right).collect();
        crossing.bends = vec![None; crossing.through.len()];
    }
    let mut paths: Vec<Path> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let starts_on = (line.crossings.first())
            .map(|&(_, crossing)| crossing)
            .filter(|&crossing| !goes_on(line, crossings[crossing].at, false));
        let start = starts_on.map_or(line.a, |crossing| crossings[crossing].at);
        let mut path = Path {
            points: vec![start],
            lines: vec![index],
            crossings: Vec::new(),
            up: Vec::new(),
            cuts: Vec::new(),
            pushes: Vec::new(),
            starts_on,
            ends_on: None,
        };
        let (mut on, mut x) = (index, start[0]);
        loop {
            let Some(&(next_x, at)) =
                (lines[on].crossings.iter()).find(|(next, _)| *next > x + 0.25 * near)
            else {
                path.points.push(lines[on].b);
                break;
            };
            let crossing = &mut crossings[at];
            let Some(k) = crossing.through.iter().position(|&(from, _)| from == on) else {
                path.points.push(crossing.at);
                path.ends_on = Some(at);
                break;
            };
            let next = crossing.through[k].1;
            if next != on {
                crossing.bends[k] = Some((paths.len(), path.crossings.len()));
                path.points.push(crossing.at);
                path.lines.push(next);
                path.crossings.push(at);
                path.up.push(lines[next].on.slope > lines[on].on.slope);
                on = next;
            }
            x = next_x;
        }
        path.cuts = vec![Vec::new(); path.crossings.len()];
        paths.push(path);
    }
    paths
}

/// Cuts the two bends of each crossing `apart`, neither further than the
/// bends beside it that turn the other way.
fn cut_apart(lines: &[Line], crossings: &[Crossing], paths: &mut [Path], apart: f64) {
    let ways = ways();
    for crossing in crossings {
        let [first, .., last] = &crossing.bends[..] else {
            continue;
        };
        let (Some((low, low_bend)), Some((high, high_bend))) = (*first, *last) else {
            continue;
        };
        let top = crossing.through[crossing.through.len() - 1];
        let d = sub(ways[lines[top.1].set], ways[lines[top.0].set]);
        let n = [d[0] / norm(d), d[1] / norm(d)];
        let cut = |by: f64| {
            let q = along(crossing.at, by, n);
            let slope = -n[0] / n[1];
            Straight {
                slope,
                height: q[1] - slope * q[0],
            }
        };
        if crossing.through.len() == 3 {
            paths[low].cuts[low_bend].push(cut(-apart));
            paths[high].cuts[high_bend].push(cut(apart));
            continue;
        }
        // Only the tip of a small triangle, between the two sets that are
        // not level, stops at the bends beside it.
        let sharp = lines[crossing.through[0].0].set != 0 && lines[crossing.through[0].1].set != 0;
        let beside = |path: &Path, bend: usize, up: bool| {
            [bend.checked_sub(1), Some(bend + 1)]
                .into_iter()
                .flatten()
                .filter(|&at| path.up.get(at) == Some(&up))
                .collect::<Vec<_>>()
        };
        let room = |path: &Path, bend: usize, away: bool, sign: f64| {
            let far = |p: V| sign * dot(n, sub(p, crossing.at));
            let mut room = f64::MAX;
            if sharp {
                for at in beside(path, bend, away) {
                    room = room.min(far(crossings[path.crossings[at]].at));
                }
            }
            if bend == 0 && path.starts_on.is_some() {
                room = room.min(far(path.points[0]));
            }
            if bend + 1 == path.crossings.len() && path.ends_on.is_some() {
                room = room.min(far(path.points[path.points.len() - 1]));
            }
            room.max(0.0)
        };
        let below = room(&paths[low], low_bend, true, -1.0);
        let above = room(&paths[high], high_bend, false, 1.0);
        let mut down = 0.5 * apart;
        if apart - above <= below {
            down = down.max(apart - above).min(below);
        } else if below + above > 0.0 {
            down = apart * below / (below + above);
        }
        let up = apart - down;
        paths[low].cuts[low_bend].push(cut(-down));
        paths[high].cuts[high_bend].push(cut(up));
        if !sharp {
            continue;
        }
        for (path, bend, away, step, by) in [
            (low, low_bend, true, -1i64, -down - apart),
            (high, high_bend, false, 1, up + apart),
        ] {
            for at in beside(&paths[path], bend, away) {
                let there = &crossings[paths[path].crossings[at]];
                let line = paths[path].lines[at];
                let Some(k) = there.through.iter().position(|&(from, _)| from == line) else {
                    continue;
                };
                let next = usize::try_from(k as i64 + step).ok();
                if let Some(Some((path, bend))) = next.and_then(|k| there.bends.get(k)) {
                    paths[*path].pushes.push((cut(by), *bend));
                }
            }
        }
    }
}

/// Where a cut may move a path, by x.
struct Reach {
    /// The run the cut is for.
    window: (f64, f64),
    /// As far as it may go.
    limits: (f64, f64),
    /// Whether it stops at the window, and whether a stretch that reaches
    /// the limits is left alone.
    at_window: bool,
    not_past: bool,
}

/// Moves a path onto a line wherever the line lies beyond it, in the
/// stretches that touch the window (`clip_profile`).
fn moved(path: &mut Vec<V>, on: Straight, up: bool, reach: &Reach) {
    let side = if up { 1.0 } else { -1.0 };
    let (w0, w1) = reach.window;
    let (lim0, lim1) = reach.limits;
    let (r0, r1) = (lim0.max(path[0][0]), lim1.min(path[path.len() - 1][0]));
    if r1 <= r0 {
        return;
    }
    let first = path.partition_point(|p| p[0] <= r0);
    let last = first + path[first..].partition_point(|p| p[0] < r1);
    let between = |a: V, b: V, x: f64| {
        if b[0] > a[0] {
            a[1] + (x - a[0]) / (b[0] - a[0]) * (b[1] - a[1])
        } else {
            b[1]
        }
    };
    let mut local = vec![[r0, between(path[first - 1], path[first], r0)]];
    local.extend_from_slice(&path[first..last]);
    local.push([r1, between(path[last - 1], path[last], r1)]);

    let least = 1.0;
    let beyond = |p: V| side * (on.at(p[0]) - p[1]) - least;
    let mut stretches: Vec<(f64, f64)> = Vec::new();
    for pair in local.windows(2) {
        let (p, q) = (pair[0], pair[1]);
        if q[0] <= p[0] {
            continue;
        }
        let (bp, bq) = (beyond(p), beyond(q));
        let x = || p[0] + bp / (bp - bq) * (q[0] - p[0]);
        let (from, to) = match (bp > 0.0, bq > 0.0) {
            (true, true) => (p[0], q[0]),
            (true, false) => (p[0], x()),
            (false, true) => (x(), q[0]),
            (false, false) => continue,
        };
        match stretches.last_mut() {
            Some(last) if last.1 >= from => last.1 = to,
            _ => stretches.push((from, to)),
        }
    }
    stretches.retain(|&(x0, x1)| {
        let past = (x0 <= r0 && r0 == lim0) || (x1 >= r1 && r1 == lim1);
        !(x1 < w0 || x0 > w1 || reach.not_past && past)
    });
    if stretches.is_empty() {
        return;
    }
    if reach.at_window {
        for stretch in &mut stretches {
            *stretch = (stretch.0.max(w0), stretch.1.min(w1));
        }
    }
    let height = |x: f64| {
        let mut i = 1;
        while i + 1 < local.len() && local[i][0] < x {
            i += 1;
        }
        between(local[i - 1], local[i], x)
    };
    let mut out = path[..first].to_vec();
    let push = |out: &mut Vec<V>, p: V| {
        if (out.last()).is_none_or(|last| p[0] > last[0] || (p[1] - last[1]).abs() > 2.0 * least) {
            out.push(p);
        }
    };
    let over = |out: &mut Vec<V>, (x0, x1): (f64, f64)| {
        push(out, [x0, height(x0)]);
        push(out, [x0, on.at(x0)]);
        push(out, [x1, on.at(x1)]);
        push(out, [x1, height(x1)]);
    };
    let mut left = stretches.into_iter().peekable();
    for &p in &local {
        while let Some(stretch) = left.next_if(|stretch| stretch.1 < p[0]) {
            over(&mut out, stretch);
        }
        if left.peek().is_some_and(|s| s.0 <= p[0] && p[0] <= s.1) {
            continue;
        }
        push(&mut out, p);
    }
    for stretch in left {
        over(&mut out, stretch);
    }
    for &p in &path[last..] {
        push(&mut out, p);
    }
    *path = out;
}

/// A path with its bends cut.
fn shaped(path: &Path, lines: &[Line], reach: f64) -> Vec<V> {
    let mut points = path.points.clone();
    if path.crossings.is_empty() {
        return points;
    }
    let (start, end) = (points[0][0], points[points.len() - 1][0]);
    let count = path.crossings.len();
    let x = |bend: usize| path.points[bend + 1][0];
    let sharp =
        |bend: usize| lines[path.lines[bend]].set != 0 && lines[path.lines[bend + 1]].set != 0;
    // The run of bends that turn as this one does, to the ones beside it
    // that turn the other way.
    let window = |bend: usize| {
        let other = |at: &usize| path.up[*at] != path.up[bend];
        (
            (0..bend).rev().find(other).map_or(start, x),
            (bend + 1..count).find(other).map_or(end, x),
        )
    };
    let limits = |bend: usize| (x(bend) - reach, x(bend) + reach);
    // The sharp bends come last, so that they win at the tip of a small
    // triangle.
    for bend in (0..count).filter(|&bend| !sharp(bend)) {
        for &cut in &path.cuts[bend] {
            let reach = Reach {
                window: window(bend),
                limits: limits(bend),
                at_window: true,
                not_past: false,
            };
            moved(&mut points, cut, path.up[bend], &reach);
        }
    }
    for bend in (0..count).filter(|&bend| sharp(bend)) {
        for &cut in &path.cuts[bend] {
            let reach = Reach {
                window: (x(bend), x(bend)),
                limits: limits(bend),
                at_window: false,
                not_past: true,
            };
            moved(&mut points, cut, path.up[bend], &reach);
        }
    }
    for &(cut, bend) in &path.pushes {
        let reach = Reach {
            window: window(bend),
            limits: limits(bend),
            at_window: true,
            not_past: true,
        };
        moved(&mut points, cut, path.up[bend], &reach);
    }
    let mut out: Vec<V> = Vec::with_capacity(points.len());
    for p in points {
        while let [.., before, last] = out[..] {
            let (d, e) = (sub(last, before), sub(p, last));
            if cross(d, e).abs() > 1e-9 * norm(d) * norm(e) {
                break;
            }
            out.pop();
        }
        out.push(p);
    }
    out
}

fn length(points: &[V]) -> f64 {
    points
        .windows(2)
        .map(|pair| norm(sub(pair[1], pair[0])))
        .sum()
}

/// The point this far along a line, and which piece it is on, from 1.
fn point_along(points: &[V], mut t: f64) -> (V, usize) {
    for (index, pair) in points.windows(2).enumerate() {
        let d = sub(pair[1], pair[0]);
        let long = norm(d);
        if t <= long {
            let part = if long > 0.0 { t / long } else { 0.0 };
            return (along(pair[0], part, d), index + 1);
        }
        t -= long;
    }
    (points[points.len() - 1], points.len() - 1)
}

/// The pieces of all paths, to find those near a point.
struct Pieces {
    /// Each piece, its path and how far along that it starts.
    pieces: Vec<(V, V, usize, f64)>,
    cells: HashMap<(i64, i64), Vec<usize>>,
    cell: f64,
}

impl Pieces {
    /// `within` is the furthest that is looked for.
    fn of(paths: &[Vec<V>], within: f64) -> Self {
        let mut all = Self {
            pieces: Vec::new(),
            cells: HashMap::new(),
            cell: 2.0 * within,
        };
        for (path, points) in paths.iter().enumerate() {
            let mut far = 0.0;
            for pair in points.windows(2) {
                let d = sub(pair[1], pair[0]);
                let index = all.pieces.len();
                // A point within reach of the piece is within reach and a
                // half of one of these, so no more than a cell off.
                let steps = (norm(d) / within).ceil().max(1.0) as usize;
                for step in 0..=steps {
                    let p = along(pair[0], step as f64 / steps as f64, d);
                    let cell = all.cells.entry(all.cell_of(p)).or_default();
                    if cell.last() != Some(&index) {
                        cell.push(index);
                    }
                }
                all.pieces.push((pair[0], pair[1], path, far));
                far += norm(d);
            }
        }
        all
    }

    fn cell_of(&self, p: V) -> (i64, i64) {
        (
            (p[0] / self.cell).floor() as i64,
            (p[1] / self.cell).floor() as i64,
        )
    }

    /// How far a point is from the other paths, as much of each as is kept.
    fn clear(&self, path: usize, q: V, kept: &[(f64, f64)]) -> f64 {
        let (x, y) = self.cell_of(q);
        let mut least = f64::MAX;
        for beside in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy))) {
            for &index in self.cells.get(&beside).into_iter().flatten() {
                let (a, b, other, start) = self.pieces[index];
                let d = sub(b, a);
                let long = norm(d);
                let from = (kept[other].0 - start).max(0.0);
                let to = (kept[other].1 - start).min(long);
                if other == path || long <= 0.0 || from > to {
                    continue;
                }
                let t = (dot(sub(q, a), d) / long).clamp(from, to);
                least = least.min(norm(sub(q, along(a, t / long, d))));
            }
        }
        least
    }
}

/// Paths before those whose lines they stop on, so that they give way.
fn order_of(lines: &[Line], crossings: &[Crossing], paths: &[Path]) -> Vec<usize> {
    let near = near();
    let mut carried: Vec<Vec<(f64, f64, usize)>> = vec![Vec::new(); lines.len()];
    for (index, path) in paths.iter().enumerate() {
        for (line, pair) in path.lines.iter().zip(path.points.windows(2)) {
            carried[*line].push((pair[0][0], pair[1][0], index));
        }
    }
    let mut stopping: Vec<Vec<usize>> = vec![Vec::new(); paths.len()];
    for (index, path) in paths.iter().enumerate() {
        for (at, own) in [
            (path.starts_on, path.lines.first()),
            (path.ends_on, path.lines.last()),
        ] {
            let Some(crossing) = at.map(|at| &crossings[at]) else {
                continue;
            };
            let x = crossing.at[0];
            for &line in crossing.lines.iter().filter(|line| Some(*line) != own) {
                for &(from, to, other) in &carried[line] {
                    if other != index && from - near <= x && x <= to + near {
                        stopping[other].push(index);
                    }
                }
            }
        }
    }
    // Each after all that stop on it, however deep.
    let mut order = Vec::with_capacity(paths.len());
    let mut seen = vec![false; paths.len()];
    for from in 0..paths.len() {
        if std::mem::replace(&mut seen[from], true) {
            continue;
        }
        let mut open = vec![(from, 0)];
        while let Some((path, next)) = open.last_mut() {
            if let Some(&child) = stopping[*path].get(*next) {
                *next += 1;
                if !std::mem::replace(&mut seen[child], true) {
                    open.push((child, 0));
                }
            } else {
                order.push(*path);
                open.pop();
            }
        }
    }
    order
}

/// The paths of these lines that do not cross, their middles `apart` and
/// their ends reaching `overlap` into the wall they stop on. `sweep` is
/// which of the three sets they run along, and `cover` the box they are
/// wanted in. None where the lines are not of the three sets, and none at
/// all where nothing is left.
pub(crate) fn paths(
    lines: &[(Point2, Point2)],
    apart: f64,
    overlap: f64,
    sweep: usize,
    cover: (Point2, Point2),
) -> Option<Vec<Vec<Point2>>> {
    let mut lines = sets_of(lines, sweep, cover)?;
    let mut crossings = without_stubs(&mut lines, apart);
    let mut paths = bounced(&lines, &mut crossings);
    cut_apart(&lines, &crossings, &mut paths, apart);
    let whole: Vec<Vec<V>> = (paths.iter())
        .map(|path| shaped(path, &lines, 4.0 * apart))
        .collect();
    let pieces = Pieces::of(&whole, apart);
    let mut kept: Vec<(f64, f64)> = whole.iter().map(|points| (0.0, length(points))).collect();
    let clearance = apart - overlap;
    // Cuts the front back until it is clear, and says by how much.
    let trim_front = |path: usize, points: &mut Vec<V>, kept: &[(f64, f64)]| {
        let (total, step) = (length(points), apart / 32.0);
        let close = |t: f64| pieces.clear(path, point_along(points, t).0, kept) < clearance;
        let mut t = 0.0;
        while t <= total && close(t) {
            t += step;
        }
        if t > total {
            points.clear();
            return total;
        }
        if t == 0.0 {
            return 0.0;
        }
        let mut low = (t - step).max(0.0);
        while t - low > step / 256.0 {
            let middle = 0.5 * (low + t);
            if close(middle) {
                low = middle;
            } else {
                t = middle;
            }
        }
        let (q, piece) = point_along(points, t);
        points.drain(..piece - 1);
        points[0] = q;
        t
    };
    let mut trimmed: Vec<Vec<V>> = vec![Vec::new(); paths.len()];
    let order = order_of(&lines, &crossings, &paths);
    // An end grows back where the one it gave way to was cut back later;
    // the last round only shortens.
    for round in 0..3 {
        for &index in &order {
            let mut points = std::mem::take(&mut trimmed[index]);
            if round < 2 {
                points.clone_from(&whole[index]);
                kept[index] = (0.0, length(&points));
            } else if points.is_empty() {
                continue;
            }
            if paths[index].starts_on.is_some() {
                kept[index].0 += trim_front(index, &mut points, &kept);
            }
            if paths[index].ends_on.is_some() && !points.is_empty() {
                points.reverse();
                kept[index].1 -= trim_front(index, &mut points, &kept);
                points.reverse();
            }
            if points.len() < 2 || length(&points) < apart {
                points.clear();
                kept[index] = (0.0, -1.0);
            }
            trimmed[index] = points;
        }
    }
    let turn = sweep as f64 * std::f64::consts::FRAC_PI_3;
    Some(
        (trimmed.into_iter())
            .filter(|points| !points.is_empty())
            .map(|points| {
                (points.into_iter())
                    .map(|p| {
                        let [x, y] = turned(p, turn);
                        Point2 {
                            x: x.round() as edge_geom::Coord,
                            y: y.round() as edge_geom::Coord,
                        }
                    })
                    .collect()
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three sets of lines 60 degrees apart, `gap` mm between, over 40 mm.
    fn grid(gap: f64) -> Vec<(Point2, Point2)> {
        let mut lines = Vec::new();
        for (set, way) in ways().into_iter().enumerate() {
            for k in -8..=8 {
                // Off one another, so that no three meet.
                let off = gap * (f64::from(k) + 0.17 * set as f64);
                let middle = [-way[1] * off, way[0] * off];
                let end = |t: f64| {
                    let [x, y] = along(middle, t, way);
                    Point2::from_mm(x, y)
                };
                lines.push((end(-40.0), end(40.0)));
            }
        }
        lines
    }

    /// Whether two pieces cross.
    fn cross_over(a: [Point2; 2], b: [Point2; 2]) -> bool {
        let side = |p: Point2, q: Point2, r: Point2| {
            (i128::from(q.x - p.x) * i128::from(r.y - p.y)
                - i128::from(q.y - p.y) * i128::from(r.x - p.x))
            .signum()
        };
        side(a[0], a[1], b[0]) * side(a[0], a[1], b[1]) < 0
            && side(b[0], b[1], a[0]) * side(b[0], b[1], a[1]) < 0
    }

    #[test]
    fn lines_three_ways_turn_back_where_they_would_cross() {
        let cover = (Point2::from_mm(-20.0, -20.0), Point2::from_mm(20.0, 20.0));
        let lines = grid(5.0);
        let as_paths: Vec<Vec<Point2>> = lines.iter().map(|&(a, b)| vec![a, b]).collect();
        let crossing = |paths: &[Vec<Point2>]| {
            let pieces: Vec<[Point2; 2]> = (paths.iter())
                .flat_map(|path| path.windows(2).map(|pair| [pair[0], pair[1]]))
                .collect();
            (pieces.iter().enumerate())
                .map(|(i, a)| pieces[..i].iter().filter(|b| cross_over(*a, **b)).count())
                .sum::<usize>()
        };
        assert!(crossing(&as_paths) > 100);
        for sweep in 0..3 {
            let apart = 0.9 * UNITS_PER_MM;
            let paths = paths(&lines, apart, 0.45 * UNITS_PER_MM / 2.0, sweep, cover).unwrap();
            assert!(paths.len() > 10, "{}", paths.len());
            assert_eq!(crossing(&paths), 0, "sweep {sweep}");
            // What is laid is about as much as before.
            let long = |paths: &[Vec<Point2>]| -> f64 {
                (paths.iter().flat_map(|path| path.windows(2)))
                    .map(|p| ((p[1].x - p[0].x) as f64).hypot((p[1].y - p[0].y) as f64))
                    .sum()
            };
            let clipped: Vec<Vec<Point2>> = (lines.iter())
                .filter_map(|&(a, b)| {
                    let plain = |p: Point2| [p.x as f64, p.y as f64];
                    let whole = |p: V| Point2 {
                        x: p[0] as i64,
                        y: p[1] as i64,
                    };
                    clipped(plain(a), plain(b), plain(cover.0), plain(cover.1))
                        .map(|(a, b)| vec![whole(a), whole(b)])
                })
                .collect();
            let share = long(&paths) / long(&clipped);
            assert!((0.8..1.0).contains(&share), "{share}");
        }
        // Lines that run another way are not of the three sets.
        let odd = [(Point2::from_mm(-10.0, 0.0), Point2::from_mm(10.0, 9.0))];
        assert!(super::paths(&odd, 9000.0, 0.0, 0, cover).is_none());
    }
}
