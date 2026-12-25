//! Shortens a chain of lines by cutting it and laying the pieces in another
//! order, turned or not: a port of ShortestPath.cpp
//! `improve_ordering_by_two_exchanges_with_segment_flipping`, which cuts it
//! in two places as long as that helps and then in three.

use edge_geom::Point2;

type At = (f64, f64);

/// Up to how many lines the chain is cut in three places too. Not as the
/// reference, which does it for any number: every three hops are tried, so
/// 240 lines take three seconds, on every layer, for some travel less.
const MOST_IN_THREE: usize = 80;

/// A line where it lies in the chain.
#[derive(Clone, Copy)]
struct Line {
    from: At,
    to: At,
    index: usize,
    turned: bool,
}

impl Line {
    fn turn(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            turned: !self.turned,
            ..self
        }
    }
}

/// The hops from the start of the chain up to a line: as it is, and with
/// every line of it turned where it lies.
#[derive(Clone, Copy, Default)]
struct Hops {
    plain: f64,
    turned: f64,
}

/// A stretch of the chain and what its own hops come to.
#[derive(Clone, Copy)]
struct Piece {
    begin: usize,
    end: usize,
    hops: Hops,
}

/// How a piece is laid: last line first (1), each of its lines the other way
/// round where it lies (2), or both. A piece laid backwards as a whole is 1.
type Way = usize;

/// The orders of three and of four pieces that are not one another
/// backwards, as the reference counts them.
const OF_THREE: [&[usize]; 3] = [&[0, 1, 2], &[0, 2, 1], &[1, 0, 2]];
const OF_FOUR: [&[usize]; 12] = [
    &[0, 1, 2, 3],
    &[0, 1, 3, 2],
    &[0, 2, 1, 3],
    &[0, 2, 3, 1],
    &[0, 3, 1, 2],
    &[0, 3, 2, 1],
    &[1, 0, 2, 3],
    &[1, 0, 3, 2],
    &[1, 2, 0, 3],
    &[1, 3, 0, 2],
    &[2, 0, 1, 3],
    &[2, 1, 0, 3],
];

/// The best of the ways to lay the pieces found so far. Of two as short the
/// one the reference comes to first: by the ways, then by the order.
struct Best {
    cost: f64,
    place: Option<(usize, usize)>,
}

fn apart(a: At, b: At) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Piece {
    /// Where the piece begins and ends when laid that way.
    fn ends(&self, lines: &[Line], way: Way) -> (At, At) {
        let (first, last) = (lines[self.begin], lines[self.end - 1]);
        let (from, to) = if way & 2 == 0 {
            (first.from, last.to)
        } else {
            (first.to, last.from)
        };
        if way & 1 == 0 { (from, to) } else { (to, from) }
    }

    fn cost(&self, way: Way) -> f64 {
        if way & 2 == 0 {
            self.hops.plain
        } else {
            self.hops.turned
        }
    }
}

/// Lays the pieces of `order` from `at` on in every way that can still be
/// shorter than the best. `cost` is what is laid, and of the pieces left at
/// least their plain or turned hops, whichever are less.
#[allow(clippy::too_many_arguments)]
fn search(
    lines: &[Line],
    pieces: &[Piece],
    number: usize,
    order: &[usize],
    at: usize,
    here: Option<At>,
    cost: f64,
    ways: usize,
    best: &mut Best,
) {
    let Some(&piece) = order.get(at) else {
        let place = (ways, number);
        let first = best.place.is_some_and(|of| cost == best.cost && place < of);
        if (cost < best.cost || first) && place != (0, 0) {
            best.cost = cost;
            best.place = Some(place);
        }
        return;
    };
    let piece = &pieces[piece];
    let least = piece.hops.plain.min(piece.hops.turned);
    for way in 0..4 {
        // One line backwards is the same line turned.
        if way & 1 == 1 && piece.begin + 1 == piece.end {
            continue;
        }
        let (from, to) = piece.ends(lines, way);
        let cost = cost - least + piece.cost(way) + here.map_or(0.0, |here| apart(here, from));
        if cost > best.cost {
            continue;
        }
        let ways = ways | way << (2 * at);
        search(
            lines,
            pieces,
            number,
            order,
            at + 1,
            Some(to),
            cost,
            ways,
            best,
        );
    }
}

/// The best way to lay the chain cut before each of `cuts`, if it is
/// shorter than `most`.
fn best_of(lines: &[Line], hops: &[Hops], cuts: &[usize], most: f64) -> Best {
    let mut pieces = Vec::with_capacity(cuts.len() + 1);
    let mut begin = 0;
    for end in cuts.iter().copied().chain([lines.len()]) {
        let (first, last) = (hops[begin], hops[end - 1]);
        pieces.push(Piece {
            begin,
            end,
            hops: Hops {
                plain: last.plain - first.plain,
                turned: last.turned - first.turned,
            },
        });
        begin = end;
    }
    let least = (pieces.iter())
        .map(|piece| piece.hops.plain.min(piece.hops.turned))
        .sum();
    let mut best = Best {
        cost: most,
        place: None,
    };
    let orders: &[&[usize]] = if cuts.len() == 2 { &OF_THREE } else { &OF_FOUR };
    for (number, order) in orders.iter().enumerate() {
        search(lines, &pieces, number, order, 0, None, least, 0, &mut best);
    }
    best
}

/// The chain cut before each of `cuts` and laid that way.
fn laid(lines: &[Line], cuts: &[usize], (ways, number): (usize, usize)) -> Vec<Line> {
    let edges: Vec<usize> = [0]
        .into_iter()
        .chain(cuts.iter().copied())
        .chain([lines.len()])
        .collect();
    let orders: &[&[usize]] = if cuts.len() == 2 { &OF_THREE } else { &OF_FOUR };
    let mut out = Vec::with_capacity(lines.len());
    for (at, &piece) in orders[number].iter().enumerate() {
        let way = ways >> (2 * at) & 3;
        let (backwards, each) = (way & 1 == 1, way & 2 == 2);
        let own = lines[edges[piece]..edges[piece + 1]].iter().copied();
        let turn = |line: Line| if backwards != each { line.turn() } else { line };
        if backwards {
            out.extend(own.rev().map(turn));
        } else {
            out.extend(own.map(turn));
        }
    }
    out
}

/// Cuts the chain at its longest hop that helps and at `more` others, and
/// lays it the shortest way, until nothing helps or `rounds` are up.
fn improve_by(lines: &mut Vec<Line>, more: usize, rounds: usize) {
    let count = lines.len();
    for _ in 0..rounds {
        let mut hops = vec![Hops::default(); count];
        let mut longest = Vec::with_capacity(count - 1);
        for at in 1..count {
            let (before, line) = (lines[at - 1], lines[at]);
            let hop = apart(before.to, line.from);
            hops[at] = Hops {
                plain: hops[at - 1].plain + hop,
                turned: hops[at - 1].turned + apart(before.from, line.to),
            };
            longest.push((hop, at));
        }
        longest.sort_by(|a, b| b.0.total_cmp(&a.0));
        // Shorter by more than what adding the hops up another way gives.
        let whole = hops[count - 1].plain - 1e-3;
        let mut tried = vec![false; count];
        let mut change = None;
        for (_, first) in longest {
            tried[first] = true;
            let mut best = Best {
                cost: whole,
                place: None,
            };
            let mut cut_at = Vec::new();
            let mut look = |cuts: &mut [usize]| {
                cuts.sort_unstable();
                let found = best_of(lines, &hops, cuts, best.cost);
                if found.place.is_some() && found.cost < best.cost {
                    best = found;
                    cut_at = cuts.to_vec();
                }
            };
            for second in (1..count).filter(|&at| !tried[at]) {
                if more == 1 {
                    look(&mut [first, second]);
                    continue;
                }
                for third in (second + 1..count).filter(|&at| !tried[at]) {
                    look(&mut [first, second, third]);
                }
            }
            if let Some(place) = best.place {
                change = Some((cut_at, place));
                break;
            }
        }
        let Some((cuts, place)) = change else {
            return;
        };
        *lines = laid(lines, &cuts, place);
    }
}

/// `order` of the lines with those `ends`, made shorter where it can be.
/// Either end of it may change.
pub(crate) fn improve(ends: &[[Point2; 2]], order: Vec<(usize, bool)>) -> Vec<(usize, bool)> {
    if order.len() < 2 {
        return order;
    }
    let at = |point: Point2| (point.x as f64, point.y as f64);
    let mut lines: Vec<Line> = (order.iter())
        .map(|&(index, turned)| {
            let line = Line {
                from: at(ends[index][0]),
                to: at(ends[index][1]),
                index,
                turned: false,
            };
            if turned { line.turn() } else { line }
        })
        .collect();
    let count = lines.len();
    improve_by(&mut lines, 1, count.min(100));
    if (3..=MOST_IN_THREE).contains(&count) {
        improve_by(&mut lines, 2, count);
    }
    (lines.into_iter())
        .map(|line| (line.index, line.turned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn length(ends: &[[Point2; 2]], order: &[(usize, bool)]) -> f64 {
        let end = |&(at, turned): &(usize, bool), last: bool| {
            let point = ends[at][usize::from(turned != last)];
            (point.x as f64, point.y as f64)
        };
        (order.windows(2))
            .map(|pair| apart(end(&pair[0], true), end(&pair[1], false)))
            .sum()
    }

    /// The shortest of all orders and turnings.
    fn shortest(ends: &[[Point2; 2]], order: &mut Vec<(usize, bool)>, best: &mut f64) {
        if order.len() == ends.len() {
            *best = best.min(length(ends, order));
            return;
        }
        for at in 0..ends.len() {
            if order.iter().any(|line| line.0 == at) {
                continue;
            }
            for turned in [false, true] {
                order.push((at, turned));
                shortest(ends, order, best);
                order.pop();
            }
        }
    }

    #[test]
    fn a_chain_is_made_shorter_and_keeps_every_line() {
        let mut seed = 7u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % 10_000
        };
        let mut found = 0;
        for _ in 0..60 {
            let ends: Vec<[Point2; 2]> = (0..5)
                .map(|_| {
                    [0, 1].map(|_| Point2 {
                        x: next(),
                        y: next(),
                    })
                })
                .collect();
            let before = crate::chain::greedy_open(&ends);
            let after = improve(&ends, before.clone());
            let mut lines: Vec<usize> = after.iter().map(|line| line.0).collect();
            lines.sort_unstable();
            assert_eq!(lines, [0, 1, 2, 3, 4]);
            assert!(length(&ends, &after) <= length(&ends, &before) + 1e-6);
            let mut best = f64::MAX;
            shortest(&ends, &mut Vec::new(), &mut best);
            found += usize::from(length(&ends, &after) < best + 1e-6);
        }
        // Three cuts of five lines leave little to find.
        assert!(found >= 57, "{found} of 60 are the shortest");
    }
}
