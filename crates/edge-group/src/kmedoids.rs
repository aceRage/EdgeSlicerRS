//! Grouping many filaments: k-medoids (FilamentGroup.cpp `KMediods`,
//! `FlushDistanceEvaluator`; ToolOrderUtils.cpp `MaxFlowSolver`,
//! `MinCostMaxFlow`). One filament stands for each nozzle (its medoid), the
//! others go to the nearest one's nozzle, and a medoid is swapped for another
//! filament as long as that makes the whole plate cheaper.
//!
//! On purpose not as there:
//!
//! - **no clock.** The reference starts up to thirty times and stops after
//!   three seconds, so that a slow or busy computer groups the same plate
//!   differently. Here all thirty starts are always run to their end, as the
//!   reference does with time enough; the work is bounded because each swap
//!   makes the plate cheaper, and a grouping met again is not scored again;
//! - a filament is no medoid of a nozzle it may not go to. The reference
//!   means that too but looks it up the wrong way round
//!   (`m_unplaceable_limits[cluster_id]` for `elem`, a table by filament);
//! - the plate's own layer orders count in a grouping's score, as they do
//!   where every grouping is tried; the reference leaves them out here only.

use std::collections::{BTreeMap, HashMap, VecDeque};

use crate::group::FlushMatrix;

/// How often the search starts anew (`ClusteringBudget::max_restarts`).
const STARTS: u32 = 30;
/// How many filaments a nozzle takes (`DEFAULT_CLUSTER_SIZE`).
const NOZZLE_SIZE: i32 = 16;
/// How much the dearer way between two filaments counts
/// (`FlushDistanceEvaluator`'s `p`).
const DEARER: f64 = 0.65;
/// The most an edge costs (`MCMF_MAX_EDGE_COST`).
const MOST: i32 = 10_000_000;

/// For each filament, by its place among the used ones, the nozzles it may
/// not go to.
type Refused = BTreeMap<usize, Vec<i32>>;

/// The search's givens.
pub(crate) struct Search<'a> {
    /// The filaments the plate uses, ascending.
    pub used: &'a [u32],
    /// Each nozzle's extruder.
    pub extruder_of: Vec<usize>,
    /// How many filaments each extruder takes.
    pub extruder_size: &'a [i32],
    pub refused: &'a Refused,
    pub flush: &'a [FlushMatrix],
    pub layers: &'a [Vec<u32>],
    /// Where a filament goes that fits nowhere (`m_default_group_id`).
    pub otherwise: i32,
}

/// Each used filament's nozzle, by `score`, less being better
/// (`do_clustering`).
pub(crate) fn search(givens: &Search<'_>, score: impl Fn(&[i32]) -> f64) -> Vec<i32> {
    let distances = distances(givens);
    let mut known: HashMap<Vec<i32>, f64> = HashMap::new();
    let mut score = |labels: &Vec<i32>| match known.get(labels) {
        Some(score) => *score,
        None => {
            let worked = score(labels);
            known.insert(labels.clone(), worked);
            worked
        }
    };
    let mut best = (f64::MAX, vec![givens.otherwise; givens.used.len()]);
    for start in 0..STARTS {
        let mut medoids = first_medoids(givens, start);
        let mut labels = nearest(givens, &distances, &medoids);
        let mut cost = score(&labels);
        loop {
            let mut swap = None;
            let mut least = cost;
            for nozzle in 0..medoids.len() {
                if medoids[nozzle].is_none() {
                    continue;
                }
                for filament in 0..givens.used.len() {
                    let refused = (givens.refused.get(&filament))
                        .is_some_and(|refused| refused.contains(&(nozzle as i32)));
                    if refused || medoids.contains(&Some(filament)) {
                        continue;
                    }
                    let mut tried = medoids.clone();
                    tried[nozzle] = Some(filament);
                    let cost = score(&nearest(givens, &distances, &tried));
                    if cost < least {
                        least = cost;
                        swap = Some(tried);
                    }
                }
            }
            let Some(better) = swap else {
                break;
            };
            medoids = better;
            labels = nearest(givens, &distances, &medoids);
            cost = least;
        }
        if cost < best.0 {
            best = (cost, labels);
        }
    }
    best.1
}

/// How far apart two filaments are on each extruder: what a change between
/// them flushes, the dearer way counting more, times the layers that print
/// both (`FlushDistanceEvaluator`).
fn distances(givens: &Search<'_>) -> Vec<Vec<Vec<f32>>> {
    let n = givens.used.len();
    let place = |filament: &u32| givens.used.binary_search(filament).ok();
    let mut together = vec![vec![0i32; n]; n];
    for layer in givens.layers {
        for (i, one) in layer.iter().enumerate() {
            for other in &layer[i + 1..] {
                if let (Some(a), Some(b)) = (place(one), place(other)) {
                    together[a][b] += 1;
                    together[b][a] += 1;
                }
            }
        }
    }
    let flushed = |matrix: &FlushMatrix, a: usize, b: usize| {
        (matrix.get(givens.used[a] as usize))
            .and_then(|row| row.get(givens.used[b] as usize))
            .copied()
            .unwrap_or(0.0)
    };
    (givens.flush.iter())
        .map(|matrix| {
            (0..n)
                .map(|a| {
                    (0..n)
                        .map(|b| {
                            if a == b {
                                return 0.0;
                            }
                            let (there, back) = (flushed(matrix, a, b), flushed(matrix, b, a));
                            let one_change = f64::from(there.max(back)) * DEARER
                                + f64::from(there.min(back)) * (1.0 - DEARER);
                            (one_change * f64::from(together[a][b].max(1))) as f32
                        })
                        .collect()
                })
                .collect()
        })
        .collect()
}

/// A medoid for each nozzle, none where no filament is left that may go
/// there: the filaments shuffled, then as many matched to nozzles as can be
/// (`init_cluster_center`).
fn first_medoids(givens: &Search<'_>, start: u32) -> Vec<Option<usize>> {
    let (n, k) = (givens.used.len(), givens.extruder_of.len());
    let mut shuffled: Vec<usize> = (0..n).collect();
    shuffle(&mut shuffled, &mut Twister::new(start));
    let (source, sink) = (n + k, n + k + 1);
    let mut graph = Graph::new(n + k + 2);
    for filament in 0..n {
        graph.edge(source, filament, 1, 0);
    }
    for nozzle in 0..k {
        graph.edge(n + nozzle, sink, 1, 0);
    }
    for (at, filament) in shuffled.iter().enumerate() {
        let refused = givens.refused.get(filament);
        for nozzle in 0..k {
            if !refused.is_some_and(|refused| refused.contains(&(nozzle as i32))) {
                graph.edge(at, n + nozzle, 1, 0);
            }
        }
    }
    while graph.widen(source, sink) {}
    let mut medoids = vec![None; k];
    for (at, filament) in shuffled.iter().enumerate() {
        if let Some(nozzle) = graph.goes_to(at, n, k) {
            medoids[nozzle] = Some(*filament);
        }
    }
    medoids
}

/// Each filament's nozzle: that of the nearest medoid, as far as each nozzle
/// and extruder has room, over all the least distance
/// (`assign_cluster_label`). Room does not count where there is not enough for
/// all of them.
fn nearest(
    givens: &Search<'_>,
    distances: &[Vec<Vec<f32>>],
    medoids: &[Option<usize>],
) -> Vec<i32> {
    let (n, k) = (givens.used.len(), medoids.len());
    let extruders = givens.extruder_size.len();
    let room: i64 = givens.extruder_size.iter().map(|s| i64::from(*s)).sum();
    let limited = room >= n as i64 && k as i64 * i64::from(NOZZLE_SIZE) >= n as i64;
    let groups = if limited { extruders } else { 0 };
    let (source, sink) = (n + k + groups, n + k + groups + 1);
    let mut graph = Graph::new(sink + 1);
    for filament in 0..n {
        graph.edge(source, filament, 1, 0);
    }
    for (nozzle, extruder) in givens.extruder_of.iter().enumerate() {
        if limited {
            graph.edge(n + nozzle, n + k + extruder, NOZZLE_SIZE, 0);
        } else {
            graph.edge(n + nozzle, sink, n as i32, 0);
        }
    }
    for (extruder, size) in givens.extruder_size.iter().enumerate().take(groups) {
        graph.edge(n + k + extruder, sink, *size, 0);
    }
    for filament in 0..n {
        let refused = givens.refused.get(&filament);
        for (nozzle, medoid) in medoids.iter().enumerate() {
            if refused.is_some_and(|refused| refused.contains(&(nozzle as i32))) {
                continue;
            }
            let cost = medoid.map_or(MOST, |medoid| {
                let extruder = givens.extruder_of[nozzle];
                (distances.get(extruder)).map_or(0, |d| (d[filament][medoid] as i32).min(MOST))
            });
            graph.edge(filament, n + nozzle, 1, cost);
        }
    }
    while graph.cheapen(source, sink) {}
    (0..n)
        .map(|filament| {
            if let Some(nozzle) = graph.goes_to(filament, n, k) {
                return nozzle as i32;
            }
            // No room left where it may go: the first nozzle it may go to.
            match givens.refused.get(&filament) {
                Some(refused) => (0..k as i32)
                    .find(|nozzle| !refused.contains(nozzle))
                    .unwrap_or(givens.otherwise),
                None => givens.otherwise,
            }
        })
        .collect()
}

struct Edge {
    from: usize,
    to: usize,
    room: i32,
    cost: i32,
    flow: i32,
}

/// A flow network, each edge followed by its way back.
struct Graph {
    edges: Vec<Edge>,
    from: Vec<Vec<usize>>,
}

impl Graph {
    fn new(nodes: usize) -> Self {
        Self {
            edges: Vec::new(),
            from: vec![Vec::new(); nodes],
        }
    }

    fn edge(&mut self, from: usize, to: usize, room: i32, cost: i32) {
        for (from, to, room, cost) in [(from, to, room, cost), (to, from, 0, -cost)] {
            self.from[from].push(self.edges.len());
            self.edges.push(Edge {
                from,
                to,
                room,
                cost,
                flow: 0,
            });
        }
    }

    /// Sends more along the shortest way there is; whether there was one
    /// (`MaxFlowSolver::solve`).
    fn widen(&mut self, source: usize, sink: usize) -> bool {
        let mut sent = vec![0i32; self.from.len()];
        let mut by = vec![0usize; self.from.len()];
        sent[source] = i32::MAX;
        let mut queue = VecDeque::from([source]);
        while let Some(at) = queue.pop_front() {
            for id in &self.from[at] {
                let edge = &self.edges[*id];
                if sent[edge.to] == 0 && edge.room > edge.flow {
                    by[edge.to] = *id;
                    sent[edge.to] = sent[at].min(edge.room - edge.flow);
                    queue.push_back(edge.to);
                }
            }
            if sent[sink] != 0 {
                break;
            }
        }
        if sent[sink] == 0 {
            return false;
        }
        self.send(source, sink, &by, sent[sink]);
        true
    }

    /// Sends more along the cheapest way there is; whether there was one
    /// (`MinCostMaxFlow::spfa`).
    fn cheapen(&mut self, source: usize, sink: usize) -> bool {
        let nodes = self.from.len();
        let mut cost: Vec<Option<i64>> = vec![None; nodes];
        let mut sent = vec![i32::MAX; nodes];
        let mut by = vec![0usize; nodes];
        let mut queued = vec![false; nodes];
        cost[source] = Some(0);
        let mut queue = VecDeque::from([source]);
        while let Some(at) = queue.pop_front() {
            queued[at] = false;
            for id in &self.from[at] {
                let edge = &self.edges[*id];
                let Some(here) = cost[at] else {
                    continue;
                };
                let there = here + i64::from(edge.cost);
                if edge.flow < edge.room && cost[edge.to].is_none_or(|known| known > there) {
                    cost[edge.to] = Some(there);
                    by[edge.to] = *id;
                    sent[edge.to] = sent[at].min(edge.room - edge.flow);
                    if !queued[edge.to] {
                        queue.push_back(edge.to);
                        queued[edge.to] = true;
                    }
                }
            }
        }
        if cost[sink].is_none() {
            return false;
        }
        self.send(source, sink, &by, sent[sink]);
        true
    }

    fn send(&mut self, source: usize, sink: usize, by: &[usize], amount: i32) {
        let mut at = sink;
        while at != source {
            let id = by[at];
            self.edges[id].flow += amount;
            self.edges[id ^ 1].flow -= amount;
            at = self.edges[id].from;
        }
    }

    /// Which of the `k` nozzles, whose nodes follow the `n` filaments',
    /// filament `at` was sent to.
    fn goes_to(&self, at: usize, n: usize, k: usize) -> Option<usize> {
        (self.from[at].iter())
            .map(|id| &self.edges[*id])
            .filter(|edge| edge.flow > 0 && (n..n + k).contains(&edge.to))
            .map(|edge| edge.to - n)
            .next_back()
    }
}

/// `std::mt19937`.
struct Twister {
    state: [u32; 624],
    at: usize,
}

impl Twister {
    fn new(seed: u32) -> Self {
        let mut state = [0u32; 624];
        state[0] = seed;
        for i in 1..624 {
            let before = state[i - 1];
            state[i] = (before ^ (before >> 30))
                .wrapping_mul(1_812_433_253)
                .wrapping_add(i as u32);
        }
        Self { state, at: 624 }
    }

    fn next(&mut self) -> u32 {
        if self.at == 624 {
            for i in 0..624 {
                let y = (self.state[i] & 0x8000_0000) | (self.state[(i + 1) % 624] & 0x7fff_ffff);
                let odd = if y & 1 == 1 { 0x9908_b0df } else { 0 };
                self.state[i] = self.state[(i + 397) % 624] ^ (y >> 1) ^ odd;
            }
            self.at = 0;
        }
        let mut y = self.state[self.at];
        self.at += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c_5680;
        y ^= (y << 15) & 0xefc6_0000;
        y ^ (y >> 18)
    }
}

/// `std::shuffle` as the Mac's C++ library does it (each standard library
/// shuffles its own way, so the reference's builds differ among
/// themselves): each place takes one of those from it on, drawn from as few
/// bits as hold their count, too great a draw drawn again.
fn shuffle(list: &mut [usize], random: &mut Twister) {
    for place in 0..list.len().saturating_sub(1) {
        let count = (list.len() - place) as u32;
        let mask = count.next_power_of_two() - 1;
        let drawn = loop {
            let drawn = random.next() & mask;
            if drawn < count {
                break drawn;
            }
        };
        list.swap(place, place + drawn as usize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_twister_and_the_shuffle_are_the_c_libraries() {
        // The C++ standard's own check of mt19937: the 10000th draw from the
        // default seed.
        let mut twister = Twister::new(5489);
        let last = (0..10_000).map(|_| twister.next()).last();
        assert_eq!(last, Some(4_123_659_995));
        // Printed by std::shuffle of 0..15 with seeds 0, 1 and 29, built with
        // the Mac's clang.
        for (seed, expected) in SHUFFLED {
            let mut list: Vec<usize> = (0..16).collect();
            shuffle(&mut list, &mut Twister::new(seed));
            assert_eq!(list, expected, "seed {seed}");
        }
    }

    const SHUFFLED: [(u32, [usize; 16]); 3] = [
        (0, [12, 6, 2, 1, 15, 8, 13, 10, 3, 11, 14, 9, 0, 5, 7, 4]),
        (1, [5, 12, 14, 11, 13, 10, 6, 7, 9, 4, 15, 0, 2, 1, 8, 3]),
        (29, [5, 4, 14, 0, 12, 3, 15, 8, 7, 2, 13, 1, 9, 6, 11, 10]),
    ];

    /// Two families of filaments, even and odd: 10 mm³ within one, 500 from
    /// one to the other.
    fn families(n: usize) -> FlushMatrix {
        (0..n)
            .map(|a| {
                (0..n)
                    .map(|b| match () {
                        () if a == b => 0.0,
                        () if (a + b) % 2 == 0 => 10.0,
                        () => 500.0,
                    })
                    .collect()
            })
            .collect()
    }

    fn cost(labels: &[i32], flush: &FlushMatrix) -> f64 {
        let mut total = 0.0;
        for a in 0..labels.len() {
            for b in a + 1..labels.len() {
                if labels[a] == labels[b] {
                    total += f64::from(flush[a][b]);
                }
            }
        }
        total
    }

    fn group(refused: &Refused, size: &[i32], n: usize) -> Vec<i32> {
        let flush = families(n);
        let used: Vec<u32> = (0..n as u32).collect();
        let givens = Search {
            used: &used,
            extruder_of: vec![0, 1],
            extruder_size: size,
            refused,
            flush: &[flush.clone(), flush.clone()],
            layers: std::slice::from_ref(&used),
            otherwise: 1,
        };
        search(&givens, |labels| cost(labels, &flush))
    }

    #[test]
    fn each_family_gets_a_nozzle() {
        let labels = group(&Refused::new(), &[16, 16], 16);
        for (filament, nozzle) in labels.iter().enumerate() {
            assert_eq!(*nozzle, labels[filament % 2], "{labels:?}");
        }
        assert_ne!(labels[0], labels[1]);
    }

    #[test]
    fn a_filament_never_goes_where_it_may_not() {
        // Four of the even ones barred from nozzle 0 and one odd from 1: the
        // even family is on 1, the odd one on 0. Then an odd one barred from
        // 0 leaves its family.
        let mut refused: Refused = [0, 2, 4, 6].map(|f| (f, vec![0])).into();
        refused.insert(1, vec![1]);
        let labels = group(&refused, &[16, 16], 16);
        assert!(
            (0..16).all(|f| labels[f] == 1 - (f % 2) as i32),
            "{labels:?}"
        );
        refused.insert(3, vec![0]);
        let labels = group(&refused, &[16, 16], 16);
        for (filament, nozzles) in &refused {
            assert!(!nozzles.contains(&labels[*filament]), "{labels:?}");
        }
        // Barred with no room there either.
        let all: Refused = (0..16).map(|f| (f, vec![1])).collect();
        assert_eq!(group(&all, &[8, 8], 16), vec![0; 16]);
    }

    #[test]
    fn an_extruder_takes_no_more_than_it_has_room_for() {
        // Six and ten: two of a family must go to the other nozzle. With
        // room for fewer than all, room does not count.
        let labels = group(&Refused::new(), &[6, 10], 16);
        assert_eq!(labels.iter().filter(|nozzle| **nozzle == 0).count(), 6);
        let labels = group(&Refused::new(), &[1, 1], 16);
        assert_eq!(labels.iter().filter(|nozzle| **nozzle == 0).count(), 8);
    }
}
