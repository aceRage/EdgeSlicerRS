//! Pieces laid by hand, and as a net (`TextureIsland`,
//! `compute_connected_net`, `join_chart_placement`).

use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};

use super::{Patch, Place, Unwrap, box_of, shelve};

/// How a piece is moved from where it was packed: turned and sized about
/// its middle, then shifted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Island {
    pub shift: Place,
    pub turn_deg: f64,
    pub scale: f64,
}

impl Default for Island {
    fn default() -> Self {
        Self {
            shift: [0.0; 2],
            turn_deg: 0.0,
            scale: 1.0,
        }
    }
}

impl Island {
    /// `island_transform_matrix`.
    pub fn lay(&self, at: Place, centre: Place) -> Place {
        let (sin, cos) = self.turn_deg.to_radians().sin_cos();
        let [x, y] = [at[0] - centre[0], at[1] - centre[1]];
        [
            centre[0] + self.shift[0] + self.scale * (cos * x - sin * y),
            centre[1] + self.shift[1] + self.scale * (sin * x + cos * y),
        ]
    }

    /// The one that lays the edge `own` on the edge `to`, as large as it is
    /// (`solve_edge_alignment`).
    fn onto(own: [Place; 2], to: [Place; 2], centre: Place) -> Self {
        let way = |[a, b]: [Place; 2]| (b[1] - a[1]).atan2(b[0] - a[0]);
        let mut out = Self {
            turn_deg: (way(to) - way(own)).to_degrees(),
            ..Self::default()
        };
        let now = out.lay(own[0], centre);
        out.shift = std::array::from_fn(|k| to[0][k] - now[k]);
        out
    }
}

/// An edge two pieces share: its corners on each, in the same order.
#[derive(Clone, Copy)]
struct Fold {
    ends: [u32; 2],
    on: [[u32; 2]; 2],
    long: f64,
}

type Triangle = [Place; 3];

/// Whether two triangles are over each other by more than `by`; to share an
/// edge is not to be (`triangles_overlap`).
fn over(a: &Triangle, b: &Triangle, by: f64) -> bool {
    for t in [a, b] {
        for k in 0..3 {
            let (from, to) = (t[k], t[(k + 1) % 3]);
            let edge = [to[0] - from[0], to[1] - from[1]];
            let long = edge[0].hypot(edge[1]);
            if long < 1e-12 {
                continue;
            }
            let axis = [-edge[1] / long, edge[0] / long];
            let span = |t: &Triangle| {
                let on = t.map(|p| p[0] * axis[0] + p[1] * axis[1]);
                (on[0].min(on[1]).min(on[2]), on[0].max(on[1]).max(on[2]))
            };
            let ((a0, a1), (b0, b1)) = (span(a), span(b));
            if a1.min(b1) - a0.max(b0) <= by {
                return false;
            }
        }
    }
    true
}

/// The triangles laid so far, by where they are (`NetGrid`).
struct Laid {
    cell: f64,
    by: f64,
    all: Vec<(Triangle, [Place; 2])>,
    cells: HashMap<[i64; 2], Vec<u32>>,
    /// Those over very many cells.
    large: Vec<u32>,
}

impl Laid {
    fn cells(&self, [low, high]: [Place; 2]) -> Option<Vec<[i64; 2]>> {
        let of = |c: f64| (c / self.cell).floor() as i64;
        let (from, to) = (low.map(of), high.map(of));
        ((to[0] - from[0]).max(to[1] - from[1]) <= 32).then(|| {
            (from[0]..=to[0])
                .flat_map(|x| (from[1]..=to[1]).map(move |y| [x, y]))
                .collect()
        })
    }

    fn meets(&self, own: &Triangle) -> bool {
        let span = box_of(own.iter().copied());
        let hit = |k: &u32| {
            let (other, [low, high]) = &self.all[*k as usize];
            (0..2).all(|i| span[0][i] <= high[i] + self.by && low[i] <= span[1][i] + self.by)
                && over(own, other, self.by)
        };
        if self.large.iter().any(hit) {
            return true;
        }
        match self.cells(span) {
            Some(cells) => (cells.iter().filter_map(|cell| self.cells.get(cell)))
                .any(|list| list.iter().any(hit)),
            None => (0..self.all.len() as u32).any(|k| hit(&k)),
        }
    }

    fn add(&mut self, own: Triangle) {
        let span = box_of(own.iter().copied());
        let number = self.all.len() as u32;
        self.all.push((own, span));
        match self.cells(span) {
            Some(cells) => {
                for cell in cells {
                    self.cells.entry(cell).or_default().push(number);
                }
            }
            None => self.large.push(number),
        }
    }
}

/// How far two pieces share their rim, the least at the top of a heap last.
#[derive(PartialEq)]
struct Reach(f64, usize, usize);

impl Eq for Reach {}

impl Ord for Reach {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.0.total_cmp(&other.0)).then_with(|| (other.1, other.2).cmp(&(self.1, self.2)))
    }
}

impl PartialOrd for Reach {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Unwrap {
    /// The edges of two pieces: by which two, every one they share.
    fn folds(&self) -> BTreeMap<(usize, usize), Vec<Fold>> {
        let mut many: HashMap<(u32, u32), u32> = HashMap::new();
        for [a, b, c] in &self.triangles {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *many.entry((*from.min(to), *from.max(to))).or_default() += 1;
            }
        }
        // Its corners on the patch, and those of each piece there.
        type Rim = Vec<(usize, [u32; 2])>;
        let mut rims: BTreeMap<(u32, u32), Rim> = BTreeMap::new();
        for ((a, b), _) in many.iter().filter(|(_, many)| **many == 1) {
            let (from, to) = (self.of[*a as usize], self.of[*b as usize]);
            let on = if from < to { [*a, *b] } else { [*b, *a] };
            rims.entry((from.min(to), from.max(to)))
                .or_default()
                .push((self.piece[*a as usize] as usize, on));
        }
        let mut out: BTreeMap<(usize, usize), Vec<Fold>> = BTreeMap::new();
        for ((from, to), mut on) in rims {
            on.sort_unstable();
            for (k, (one, own)) in on.iter().enumerate() {
                for (other, theirs) in on[k + 1..].iter().filter(|(other, _)| other != one) {
                    let [a, b] = own.map(|v| self.places[v as usize]);
                    out.entry((*one, *other)).or_default().push(Fold {
                        ends: [from, to],
                        on: [*own, *theirs],
                        long: (b[0] - a[0]).hypot(b[1] - a[1]),
                    });
                }
            }
        }
        out
    }

    /// The edge two pieces are folded about, of the longest run of edges
    /// they share, and how long that is: other runs do not meet, so the
    /// image jumps there least.
    fn longest(folds: &[Fold]) -> (Fold, f64) {
        let mut root: HashMap<u32, u32> = HashMap::new();
        fn find(root: &mut HashMap<u32, u32>, mut v: u32) -> u32 {
            while let Some(up) = root.get(&v).copied().filter(|up| *up != v) {
                v = up;
            }
            v
        }
        for fold in folds {
            let [a, b] = fold.ends.map(|v| find(&mut root, v));
            root.insert(a.max(b), a.min(b));
        }
        let mut runs: BTreeMap<u32, (usize, f64)> = BTreeMap::new();
        for (k, fold) in folds.iter().enumerate() {
            let run = find(&mut root, fold.ends[0]);
            runs.entry(run).or_insert((k, 0.0)).1 += fold.long;
        }
        let best = (runs.values()).fold(
            (0, -1.0),
            |best, run| if run.1 > best.1 { *run } else { best },
        );
        (folds[best.0], best.1)
    }

    fn at(&self, corner: u32) -> Place {
        self.places[corner as usize]
    }

    /// `compute_connected_net`: each piece unfolded onto the one it shares
    /// the longest edge with, from the largest on, unless it would lie over
    /// others; the nets beside each other.
    pub fn net(&self) -> Vec<Island> {
        let many = self.pieces();
        let mut islands = vec![Island::default(); many];
        if many < 2 {
            return islands;
        }
        let folds: BTreeMap<(usize, usize), (Fold, f64)> = (self.folds().into_iter())
            .map(|(pair, folds)| (pair, Self::longest(&folds)))
            .collect();
        let mut beside: Vec<Vec<usize>> = vec![Vec::new(); many];
        for (a, b) in folds.keys() {
            beside[*a].push(*b);
            beside[*b].push(*a);
        }
        let mut of: Vec<Vec<Triangle>> = vec![Vec::new(); many];
        let (mut sum, mut reach) = (0.0, 0.0_f64);
        let mut area = vec![0.0; many];
        for t in &self.triangles {
            let own = t.map(|v| self.at(v));
            let piece = self.piece[t[0] as usize] as usize;
            let [low, high] = box_of(own.iter().copied());
            sum += (high[0] - low[0]).max(high[1] - low[1]);
            reach = own
                .iter()
                .flatten()
                .fold(reach, |reach, c| reach.max(c.abs()));
            let [a, b, c] = own;
            area[piece] +=
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0;
            of[piece].push(own);
        }
        let cell = (sum / self.triangles.len().max(1) as f64).max(1e-6);
        // Neighbours may be over each other by a hair.
        let by = (0.02 * cell).max(4e-6 * reach);
        let mut order: Vec<usize> = (0..many).collect();
        order.sort_by(|a, b| area[*b].total_cmp(&area[*a]));

        let mut net_of: Vec<Option<usize>> = vec![None; many];
        let mut nets = 0;
        for root in order {
            if net_of[root].is_some() {
                continue;
            }
            net_of[root] = Some(nets);
            let mut laid = Laid {
                cell,
                by,
                all: Vec::new(),
                cells: HashMap::new(),
                large: Vec::new(),
            };
            of[root].iter().for_each(|t| laid.add(*t));
            let mut next = BinaryHeap::new();
            let weight = |a: usize, b: usize| folds[&(a.min(b), a.max(b))].1;
            next.extend(
                beside[root]
                    .iter()
                    .map(|to| Reach(weight(root, *to), root, *to)),
            );
            while let Some(Reach(_, from, to)) = next.pop() {
                if net_of[to].is_some() {
                    continue;
                }
                let (fold, _) = folds[&(from.min(to), from.max(to))];
                let [base, own] = if from < to {
                    fold.on
                } else {
                    [fold.on[1], fold.on[0]]
                };
                let base = base.map(|v| islands[from].lay(self.at(v), self.centres[from]));
                let island = Island::onto(own.map(|v| self.at(v)), base, self.centres[to]);
                let lie: Vec<Triangle> = (of[to].iter())
                    .map(|t| t.map(|p| island.lay(p, self.centres[to])))
                    .collect();
                if lie.iter().any(|t| laid.meets(t)) {
                    continue;
                }
                lie.into_iter().for_each(|t| laid.add(t));
                islands[to] = island;
                net_of[to] = Some(nets);
                next.extend(beside[to].iter().map(|on| Reach(weight(to, *on), to, *on)));
            }
            nets += 1;
        }

        let mut on: Vec<Vec<Place>> = vec![Vec::new(); nets];
        for corner in 0..self.places.len() as u32 {
            if let Some(net) = net_of[self.piece[corner as usize] as usize] {
                on[net].push(self.laid(corner, &islands));
            }
        }
        let boxes: Vec<[Place; 2]> = on.into_iter().map(|on| box_of(on.into_iter())).collect();
        let shift = shelve(&boxes, 0.02);
        for (island, net) in islands.iter_mut().zip(&net_of) {
            if let Some(net) = net {
                let by = shift[*net];
                island.shift = [island.shift[0] + by[0], island.shift[1] + by[1]];
            }
        }
        islands
    }

    /// `piece` unfolded onto the nearest of those it shares an edge with,
    /// and which that is (the pane's "Join").
    pub fn join(&self, islands: &[Island], piece: usize) -> Option<(usize, Island)> {
        let island = |k: usize| islands.get(k).copied().unwrap_or_default();
        let own = self.centres.get(piece)?;
        let here = island(piece).lay(*own, *own);
        let mut best: Option<(f64, usize, Island)> = None;
        for ((a, b), folds) in self.folds() {
            let to = match (a == piece, b == piece) {
                (true, _) => b,
                (_, true) => a,
                _ => continue,
            };
            let (fold, _) = Self::longest(&folds);
            let [base, own] = if to < piece {
                fold.on
            } else {
                [fold.on[1], fold.on[0]]
            };
            let centre = self.centres[to];
            let base = base.map(|v| island(to).lay(self.at(v), centre));
            let there = island(to).lay(centre, centre);
            let far = (there[0] - here[0]).hypot(there[1] - here[1]);
            if best.is_none_or(|(least, ..)| far < least) {
                let own = own.map(|v| self.at(v));
                best = Some((far, to, Island::onto(own, base, self.centres[piece])));
            }
        }
        best.map(|(_, to, island)| (to, island))
    }

    /// The seams that cut a piece in two across its longer way, along the
    /// edges nearest to its middle, by the mesh's corners; those there are
    /// already among them, as with one seam marked no other edge is cut.
    /// None for a piece that cannot be cut so.
    ///
    /// `cut_island` marks the edges that lie across the middle instead,
    /// which takes every triangle there out of the piece, and all other
    /// cuts are gone with the first seam.
    pub fn cut(&self, patch: &Patch, piece: usize) -> Option<Vec<[u32; 2]>> {
        let centre = |t: &[u32; 3]| -> Place {
            let [a, b, c] = t.map(|v| self.at(v));
            std::array::from_fn(|k| (a[k] + b[k] + c[k]) / 3.0)
        };
        let on = |t: &[u32; 3]| self.piece[t[0] as usize] as usize;
        let own = || self.triangles.iter().filter(|t| on(t) == piece);
        let [low, high] = box_of(own().flat_map(|t| t.map(|v| self.at(v))));
        let way = usize::from(high[1] - low[1] > high[0] - low[0]);
        let half = (low[way] + high[way]) / 2.0;
        // Of each edge the piece and the half of the triangles beside it.
        let mut sides: BTreeMap<(u32, u32), Vec<(usize, bool)>> = BTreeMap::new();
        for t in &self.triangles {
            let side = (on(t), on(t) == piece && centre(t)[way] > half);
            for k in 0..3 {
                let (a, b) = (self.of[t[k] as usize], self.of[t[(k + 1) % 3] as usize]);
                sides.entry((a.min(b), a.max(b))).or_default().push(side);
            }
        }
        let mut seams = BTreeSet::new();
        let mut new = false;
        for ((a, b), on) in sides {
            if on.iter().all(|side| *side == on[0]) {
                continue;
            }
            if let Some(edge) = patch.edge(a, b) {
                seams.insert(edge);
                new |= on.iter().all(|(of, _)| *of == piece);
            }
        }
        new.then(|| seams.into_iter().collect())
    }

    /// The islands that lay this as `old`, of the same patch, was laid by
    /// `islands`, and the piece of that each was on.
    pub fn laid_as(&self, old: &Unwrap, islands: &[Island]) -> (Vec<Island>, Vec<usize>) {
        let mut was = HashMap::new();
        for (t, face) in old.triangles.iter().zip(&old.faces) {
            was.insert(*face, *t);
        }
        // Of each piece the pairs of places, now and then.
        let mut pairs: Vec<Vec<(Place, Place)>> = vec![Vec::new(); self.pieces()];
        let mut from = vec![0; self.pieces()];
        for (t, face) in self.triangles.iter().zip(&self.faces) {
            let piece = self.piece[t[0] as usize] as usize;
            if let Some(old_t) = was.get(face) {
                from[piece] = old.piece[old_t[0] as usize] as usize;
                pairs[piece].extend((0..3).map(|k| (self.at(t[k]), old.laid(old_t[k], islands))));
            }
        }
        let lay = |(pairs, centre): (Vec<(Place, Place)>, &Place)| {
            let many = pairs.len().max(1) as f64;
            let (mut now, mut then) = ([0.0; 2], [0.0; 2]);
            for (p, q) in &pairs {
                for k in 0..2 {
                    now[k] += p[k] / many;
                    then[k] += q[k] / many;
                }
            }
            let (mut along, mut beside, mut own) = (0.0, 0.0, 0.0);
            for (p, q) in &pairs {
                let (p, q) = (
                    [p[0] - now[0], p[1] - now[1]],
                    [q[0] - then[0], q[1] - then[1]],
                );
                along += p[0] * q[0] + p[1] * q[1];
                beside += p[0] * q[1] - p[1] * q[0];
                own += p[0] * p[0] + p[1] * p[1];
            }
            let mut out = Island::default();
            if own > 0.0 {
                out.turn_deg = beside.atan2(along).to_degrees();
                out.scale = along.hypot(beside) / own;
                let lies = out.lay(now, *centre);
                out.shift = std::array::from_fn(|k| then[k] - lies[k]);
            }
            out
        };
        (
            pairs.into_iter().zip(&self.centres).map(lay).collect(),
            from,
        )
    }
}
