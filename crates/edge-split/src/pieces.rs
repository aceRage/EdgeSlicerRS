//! What each section of the grid falls apart into (SplitToVolume.cpp
//! `find_pieces`, `finish_pieces`).
//!
//! The pieces are found without cutting the mesh. Every triangle, clipped
//! to the cells it goes through, is a fragment of the surface in each; a
//! plane's section on each rectangle of the grid is a set of islands, each
//! the cap of what is under it and of what is over it. Two fragments of one
//! cell are one piece where their triangles share an edge that runs through
//! the cell; a fragment and a cap, where the triangle's crossing of the
//! plane lies on the cap's outline; two caps of one cell, where both run
//! along the line their planes meet in, so that a cell deep inside a model,
//! with no surface at all, is one piece of its caps.
//!
//! Then what the surface does not tell: pieces of different shells whose
//! boxes overlap stay together, so a model made of overlapping bodies is
//! not pulled apart, and a hollow goes with the piece round it.

use std::collections::BTreeMap;

use edge_geom::ExPolygon;
use edge_mesh::Mesh;
use edge_slice::centroid;
use rustc_hash::FxHashMap;

use crate::{
    Box3, Cell, Error, LEAST_CONTACT_AREA, Options, POS_EPS, Plan, Warning, between, cross, dot,
    norm,
    outline::{self, Sides, mm, overlap, spans_along, units},
    plan::{CONTACT_HEIGHT, Grid, clip},
    section::{LEAST_FACE, Stack, inside, sections, u_axis, v_axis},
    sub,
};

/// One connected piece of material in a section: what carrying the plan out
/// makes one object of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    /// Its section ([`Plan::parts`]).
    pub section: usize,
    /// Which of its section it is, the largest first.
    pub index: usize,
    /// "X1-Y2-Z1", with "_b" where the section has several and "_tiny"
    /// under the volume of a small piece.
    pub name: String,
    pub bounds: Box3,
    pub fits: bool,
    /// In mm³.
    pub volume: f64,
    /// What it stands on as it is, in mm².
    pub contact: f64,
    /// The most it can stand on: that, or a cut face it can be laid on and
    /// still fit.
    pub best_contact: f64,
    pub tiny: bool,
    /// Left out ("Discard pieces smaller than").
    pub discarded: bool,
    /// The pairs it is of ([`Plan::mates`]) and its labels.
    pub mates: Vec<usize>,
    pub labels: Vec<usize>,
}

/// Two pieces that meet on a cut face, on one patch of it or more (a U cut
/// across both legs is one pair with two).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mate {
    pub face: usize,
    /// The piece on the plane's lesser side, and the one on its greater.
    pub below: usize,
    pub above: usize,
    /// In mm².
    pub area: f64,
    /// The patches in the plane's own axes, the largest first.
    pub patches: Vec<ExPolygon>,
    /// What both pieces are marked with: the face's code, with a letter
    /// where the face joins several pairs.
    pub code: String,
    pub sites: Vec<usize>,
    pub labels: Vec<usize>,
}

/// Sets of numbers joined two at a time, each known by its least.
struct Joined(Vec<usize>);

impl Joined {
    fn new(count: usize) -> Self {
        Self((0..count).collect())
    }

    fn add(&mut self) -> usize {
        self.0.push(self.0.len());
        self.0.len() - 1
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b)] = a.min(b);
    }

    fn join_some(&mut self, a: Option<usize>, b: Option<usize>) {
        if let (Some(a), Some(b)) = (a, b) {
            self.join(a, b);
        }
    }
}

/// `at` moved, by at most a twentieth of a millimetre, to where none of
/// `sorted` is within 2.5 µm of it (`nudge_off`, `clear_of_vertices`). A
/// grid's planes go through corners all the time: an even split of a box
/// puts the second plane where the first cut's cap met the diagonals.
pub fn nudged_off(sorted: &[f64], at: f64) -> f64 {
    const CLEAR: f64 = 2.5e-3;
    const STEP: f64 = 2.5e-3;
    let clear = |x: f64| {
        let next = sorted.partition_point(|c| *c < x);
        sorted.get(next).is_none_or(|c| c - x > CLEAR)
            && next.checked_sub(1).is_none_or(|p| x - sorted[p] > CLEAR)
    };
    std::iter::once(0.0)
        .chain((1..=20).flat_map(|k| [f64::from(k) * STEP, -f64::from(k) * STEP]))
        .map(|by| at + by)
        .find(|x| clear(*x))
        .unwrap_or(at)
}

/// One island of a plane's section on one rectangle of the grid.
struct Cap {
    plane: usize,
    face: Option<usize>,
    cells: [usize; 2],
    shape: ExPolygon,
    area: f64,
    nodes: [usize; 2],
}

/// The islands of one rectangle, to find the one an outline's point is of.
struct Caps {
    islands: Vec<usize>,
    of_side: Vec<usize>,
    sides: Sides,
}

#[derive(Clone, Default)]
struct Group {
    cell: usize,
    bounds: Box3,
    volume: f64,
    shells: Vec<usize>,
    surface: bool,
}

impl Group {
    fn add_shell(&mut self, shell: usize) {
        if !self.shells.contains(&shell) {
            self.shells.push(shell);
        }
    }
}

/// The piece of a section a point is of, by the pieces' boxes: the smallest
/// that holds it, else the one whose middle is nearest (`piece_at`).
pub(crate) fn piece_at(pieces: &[Piece], among: &[usize], p: [f64; 3]) -> Option<usize> {
    let least = |key: &dyn Fn(&Box3) -> Option<f64>| {
        among
            .iter()
            .filter_map(|&i| Some((key(&pieces[i].bounds)?, i)))
            .reduce(|best, found| if found.0 < best.0 { found } else { best })
            .map(|(_, i)| i)
    };
    least(&|b| b.holds(p, 1e-3).then(|| b.size().iter().product())).or_else(|| {
        least(&|b| {
            (!b.is_empty()).then(|| {
                let off = sub(b.centre(), p);
                dot(off, off)
            })
        })
    })
}

/// "a", "b", ... "z", "aa": the letters of the pieces of a section.
fn letters(mut i: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'a' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).expect("letters")
}

/// Fills the plan's pieces, pairs and the piece of every corner.
/// `cuts` are the planes' sections where they stand.
#[allow(clippy::too_many_lines)] // One pass over the surface; its steps share all they find.
pub(crate) fn find(
    plan: &mut Plan,
    mesh: &Mesh,
    neighbours: &[[Option<u32>; 3]],
    cuts: &[Vec<ExPolygon>],
    stop: &dyn Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    let count = mesh.triangles.len();
    let origin = plan.bounds.centre();
    plan.vertex_piece = vec![None; mesh.vertices.len()];
    let mut of_section: Vec<Vec<usize>> = vec![Vec::new(); plan.parts.len()];
    let whole = |plan: &mut Plan, of_section: &mut Vec<Vec<usize>>, section: usize| {
        let part = &plan.parts[section];
        let piece = Piece {
            section,
            bounds: part.bounds,
            volume: part.volume,
            ..Piece::default()
        };
        of_section[section].push(plan.pieces.len());
        plan.pieces.push(piece);
    };
    if plan.planes.is_empty() || count == 0 || neighbours.len() != count {
        for section in 0..plan.parts.len() {
            if !plan.parts[section].empty {
                whole(plan, &mut of_section, section);
            }
        }
        return Ok(());
    }

    // The planes moved off the corners as the cuts will move them, and cut
    // again where one moved.
    let mut grid = plan.grid();
    let mut moved_cuts: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
    for axis in 0..3 {
        let own = &grid.planes[axis];
        if own.is_empty() {
            continue;
        }
        let mut corners: Vec<f64> = mesh.vertices.iter().map(|v| f64::from(v[axis])).collect();
        corners.sort_by(f64::total_cmp);
        let moved: Vec<f64> = own.iter().map(|at| nudged_off(&corners, *at)).collect();
        if moved == *own || !moved.windows(2).all(|pair| pair[0] < pair[1]) {
            continue;
        }
        for (index, cut) in sections(mesh, axis, &moved)?.into_iter().enumerate() {
            if let Some(plane) = plan.plane_index(axis, index) {
                moved_cuts.insert(plane, cut);
            }
        }
        grid.planes[axis] = moved;
        stop()?;
    }
    let grid = grid;
    let corner = |v: u32| mesh.vertices[v as usize].map(f64::from);

    let mut nodes = Joined::new(count);

    // The caps.
    let mut caps: Vec<Cap> = Vec::new();
    let mut caps_at: FxHashMap<(usize, usize, usize), Caps> = FxHashMap::default();
    let face_of: BTreeMap<(usize, usize), usize> = plan
        .faces
        .iter()
        .enumerate()
        .map(|(id, face)| ((face.plane, face.below), id))
        .collect();
    for (index, plane) in plan.planes.iter().enumerate() {
        let (u, v) = (u_axis(plane.axis), v_axis(plane.axis));
        let cut = moved_cuts.get(&index).unwrap_or(&cuts[index]);
        for cv in 0..grid.counts[v] {
            for cu in 0..grid.counts[u] {
                let cells = grid.beside(plane.axis, plane.index, [cu, cv]);
                if cells.iter().any(|&cell| plan.parts[cell].empty) {
                    continue;
                }
                let mut islands = Vec::new();
                let mut of_side = Vec::new();
                let mut sides = Vec::new();
                for shape in inside(cut, grid.rectangle(plane.axis, [cu, cv]))? {
                    let area = shape.area_mm2();
                    if area <= 1e-9 {
                        continue;
                    }
                    islands.push(caps.len());
                    for side in shape.rings().flat_map(outline::sides) {
                        sides.push(side.map(mm));
                        of_side.push(caps.len());
                    }
                    caps.push(Cap {
                        plane: index,
                        face: face_of.get(&(index, cells[0])).copied(),
                        cells,
                        shape,
                        area,
                        nodes: [nodes.add(), nodes.add()],
                    });
                }
                if !islands.is_empty() {
                    let sides = Sides::new(sides);
                    caps_at.insert(
                        (index, cu, cv),
                        Caps {
                            islands,
                            of_side,
                            sides,
                        },
                    );
                }
            }
        }
    }
    let cap_at = |plane: usize, cu: usize, cv: usize, at: [f64; 2]| {
        let caps = caps_at.get(&(plane, cu, cv))?;
        if let [only] = caps.islands[..] {
            return Some(only);
        }
        caps.sides.nearest(at).map(|(_, side)| caps.of_side[side])
    };

    // Two caps of one cell on planes that meet.
    type Along = Vec<(usize, Vec<[f64; 2]>)>;
    let mut along: BTreeMap<(usize, usize, usize), Along> = BTreeMap::new();
    for cap in &caps {
        let axis = plan.planes[cap.plane].axis;
        for side in 0..2 {
            let cell = plan.parts[cap.cells[side]].cell;
            for (coord, other) in [u_axis(axis), v_axis(axis)].into_iter().enumerate() {
                for beside in [cell[other].checked_sub(1), Some(cell[other])] {
                    let Some(beside) = beside.filter(|b| *b + 1 < grid.counts[other]) else {
                        continue;
                    };
                    let Some(plane) = plan.plane_index(other, beside) else {
                        continue;
                    };
                    let spans = spans_along(&cap.shape, coord, units(grid.planes[other][beside]));
                    if !spans.is_empty() {
                        along
                            .entry((cap.cells[side], cap.plane, plane))
                            .or_default()
                            .push((cap.nodes[side], spans));
                    }
                }
            }
        }
    }
    for (&(cell, a, b), mine) in &along {
        if a > b {
            continue;
        }
        for (node, spans) in mine {
            for (other, theirs) in along.get(&(cell, b, a)).into_iter().flatten() {
                if overlap(spans, theirs) {
                    nodes.join(*node, *other);
                }
            }
        }
    }
    drop(along);

    // The triangles: a fragment in each cell for one that crosses planes,
    // joined to the cap where it crosses.
    let mut home: Vec<Option<usize>> = vec![None; count];
    let mut fragment: FxHashMap<(usize, usize), usize> = FxHashMap::default();
    let mut fragments: Vec<(usize, usize, usize, Vec<[f64; 3]>)> = Vec::new();
    let node_of = |home: &[Option<usize>],
                   fragment: &FxHashMap<(usize, usize), usize>,
                   triangle: usize,
                   cell: usize| match home[triangle] {
        Some(own) => (own == cell).then_some(triangle),
        None => fragment.get(&(triangle, cell)).copied(),
    };
    let mut cuts_at: Vec<f64> = Vec::new();
    for t in 0..count {
        if t & 0xFFFF == 0 {
            stop()?;
        }
        let v = mesh.triangles[t].map(corner);
        let span = |a: usize| {
            let (lo, hi) = (
                v[0][a].min(v[1][a]).min(v[2][a]),
                v[0][a].max(v[1][a]).max(v[2][a]),
            );
            (grid.along(a, lo), grid.along(a, hi))
        };
        let (from, to): (Cell, Cell) = (
            std::array::from_fn(|a| span(a).0),
            std::array::from_fn(|a| span(a).1),
        );
        if from == to {
            home[t] = Some(grid.index(from));
            continue;
        }
        for k in from[2]..=to[2] {
            for j in from[1]..=to[1] {
                for i in from[0]..=to[0] {
                    let polygon = clip(&grid, v.to_vec(), [i, j, k]);
                    if polygon.len() < 3 {
                        continue;
                    }
                    let mut n = [0.0; 3];
                    for pair in polygon[1..].windows(2) {
                        let c = cross(sub(pair[0], polygon[0]), sub(pair[1], polygon[0]));
                        n = std::array::from_fn(|k| n[k] + c[k]);
                    }
                    if norm(n) < 1e-12 {
                        continue;
                    }
                    let cell = grid.index([i, j, k]);
                    let node = nodes.add();
                    fragment.insert((t, cell), node);
                    fragments.push((t, cell, node, polygon));
                }
            }
        }
        for axis in 0..3 {
            let (u, w) = (u_axis(axis), v_axis(axis));
            for index in from[axis]..to[axis] {
                let at = grid.planes[axis][index];
                let mut met = Vec::with_capacity(2);
                for e in 0..3 {
                    let (p, q) = (v[e], v[(e + 1) % 3]);
                    let (dp, dq) = (p[axis] - at, q[axis] - at);
                    if (dp < 0.0) != (dq < 0.0) {
                        met.push(between(p, q, dp / (dp - dq)));
                    }
                }
                let (&[p, q], Some(plane)) = (&met[..], plan.plane_index(axis, index)) else {
                    continue;
                };
                let long = norm(sub(q, p));
                cuts_at.clear();
                cuts_at.extend([0.0, 1.0]);
                for b in [u, w] {
                    if p[b] != q[b] {
                        cuts_at.extend(
                            grid.planes[b]
                                .iter()
                                .map(|x| (x - p[b]) / (q[b] - p[b]))
                                .filter(|s| *s > 0.0 && *s < 1.0),
                        );
                    }
                }
                cuts_at.sort_by(f64::total_cmp);
                for pair in cuts_at.windows(2) {
                    if (pair[1] - pair[0]) * long < 1e-7 {
                        continue;
                    }
                    let middle = between(p, q, 0.5 * (pair[0] + pair[1]));
                    let over = [grid.along(u, middle[u]), grid.along(w, middle[w])];
                    let Some(cap) = cap_at(plane, over[0], over[1], [middle[u], middle[w]]) else {
                        continue;
                    };
                    let cells = grid.beside(axis, index, over);
                    for (node, cell) in caps[cap].nodes.into_iter().zip(cells) {
                        nodes.join_some(Some(node), node_of(&home, &fragment, t, cell));
                    }
                }
            }
        }
    }

    // Neighbours' fragments in one cell, where the edge between them runs
    // through it.
    for t in 0..count {
        if t & 0xFFFF == 0 {
            stop()?;
        }
        for (e, next) in neighbours[t].iter().enumerate() {
            let Some(next) = next.map(|n| n as usize).filter(|n| *n != t && *n < count) else {
                continue;
            };
            if let (Some(a), Some(b)) = (home[t], home[next]) {
                if a == b {
                    nodes.join(t, next);
                }
                continue;
            }
            let ids = mesh.triangles[t];
            let (p, q) = (corner(ids[e]), corner(ids[(e + 1) % 3]));
            cuts_at.clear();
            cuts_at.extend([0.0, 1.0]);
            for a in 0..3 {
                if p[a] != q[a] {
                    cuts_at.extend(
                        grid.planes[a]
                            .iter()
                            .map(|x| (x - p[a]) / (q[a] - p[a]))
                            .filter(|s| *s > 0.0 && *s < 1.0),
                    );
                }
            }
            cuts_at.sort_by(f64::total_cmp);
            for pair in cuts_at.windows(2) {
                if pair[1] - pair[0] < 1e-12 {
                    continue;
                }
                let cell = grid.cell_of(between(p, q, 0.5 * (pair[0] + pair[1])));
                nodes.join_some(
                    node_of(&home, &fragment, t, cell),
                    node_of(&home, &fragment, next, cell),
                );
            }
        }
    }

    // The shells of the model.
    let mut shell = vec![usize::MAX; count];
    let mut shells = 0;
    let mut stack = Vec::new();
    for t in 0..count {
        if shell[t] != usize::MAX {
            continue;
        }
        shell[t] = shells;
        stack.push(t);
        while let Some(x) = stack.pop() {
            for next in neighbours[x].iter().flatten().map(|n| *n as usize) {
                if next < count && shell[next] == usize::MAX {
                    shell[next] = shells;
                    stack.push(next);
                }
            }
        }
        shells += 1;
    }

    // What was joined: its box, volume and shells.
    let mut group_of_root = vec![usize::MAX; nodes.0.len()];
    let mut found: Vec<Group> = Vec::new();
    let mut group = |nodes: &mut Joined, found: &mut Vec<Group>, node: usize, cell: usize| {
        let root = nodes.find(node);
        if group_of_root[root] == usize::MAX {
            group_of_root[root] = found.len();
            found.push(Group {
                cell,
                ..Group::default()
            });
        }
        group_of_root[root]
    };
    let tetrahedron = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| {
        dot(sub(a, origin), cross(sub(b, origin), sub(c, origin))) / 6.0
    };
    for t in 0..count {
        let Some(cell) = home[t] else { continue };
        let at = group(&mut nodes, &mut found, t, cell);
        let group = &mut found[at];
        let v = mesh.triangles[t].map(corner);
        v.into_iter().for_each(|p| group.bounds.add(p));
        group.volume += tetrahedron(v[0], v[1], v[2]);
        group.surface = true;
        group.add_shell(shell[t]);
    }
    for (t, cell, node, polygon) in &fragments {
        let at = group(&mut nodes, &mut found, *node, *cell);
        let group = &mut found[at];
        polygon.iter().for_each(|p| group.bounds.add(*p));
        for pair in polygon[1..].windows(2) {
            group.volume += tetrahedron(polygon[0], pair[0], pair[1]);
        }
        group.surface = true;
        group.add_shell(shell[*t]);
    }
    drop(fragments);
    for cap in &caps {
        let plane = &plan.planes[cap.plane];
        let at = grid.planes[plane.axis][plane.index];
        let volume = (at - origin[plane.axis]) * cap.area / 3.0;
        let bounds = outline::extents(std::slice::from_ref(&cap.shape)).unwrap_or_default();
        for side in 0..2 {
            let index = group(&mut nodes, &mut found, cap.nodes[side], cap.cells[side]);
            for p in bounds {
                found[index].bounds.add(on_plane(plane.axis, at, p));
            }
            found[index].volume += if side == 0 { volume } else { -volume };
        }
    }

    let mut joined = Joined::new(found.len());
    let mut by_cell: Vec<Vec<usize>> = vec![Vec::new(); plan.parts.len()];
    for (index, group) in found.iter().enumerate() {
        by_cell[group.cell].push(index);
    }
    for list in by_cell.iter().filter(|list| list.len() > 1) {
        let (surface, bare): (Vec<usize>, Vec<usize>) =
            list.iter().partition(|&&index| found[index].surface);
        // Bodies through one another.
        if surface.len() <= 2000 {
            for (x, &a) in surface.iter().enumerate() {
                for &b in &surface[x + 1..] {
                    let (one, other) = (&found[a], &found[b]);
                    if one.bounds.touches(&other.bounds, 1e-6)
                        && one
                            .shells
                            .iter()
                            .any(|s| other.shells.iter().any(|o| o != s))
                    {
                        joined.join(a, b);
                    }
                }
            }
        }
        // Caps no surface was joined to: with the piece whose box holds
        // them, or of a cell deep inside, one piece.
        for &b in &bare {
            let c = found[b].bounds.centre();
            let mut best: Option<(f64, usize)> = None;
            for &s in &surface {
                let bounds = &found[s].bounds;
                let away = if bounds.holds(c, 1e-3) {
                    -1.0
                } else {
                    let off = sub(bounds.centre(), c);
                    dot(off, off)
                };
                if best.is_none_or(|(least, _)| away < least) {
                    best = Some((away, s));
                }
            }
            joined.join(b, best.map_or(bare[0], |(_, s)| s));
        }
    }
    let mut merged_of: Vec<usize> = vec![usize::MAX; found.len()];
    let mut merged: Vec<Group> = Vec::new();
    for index in 0..found.len() {
        let root = joined.find(index);
        if merged_of[root] == usize::MAX {
            merged_of[root] = merged.len();
            merged.push(Group {
                cell: found[index].cell,
                ..Group::default()
            });
        }
        merged_of[index] = merged_of[root];
        let into = &mut merged[merged_of[root]];
        into.bounds.join(&found[index].bounds);
        into.volume += found[index].volume;
    }
    // A hollow (a shell turned inwards) is of the smallest piece round it;
    // what comes to nothing is no piece.
    let mut final_of: Vec<Option<usize>> = merged
        .iter()
        .enumerate()
        .map(|(index, group)| (group.volume > 1e-6).then_some(index))
        .collect();
    for index in 0..merged.len() {
        if merged[index].volume >= -1e-6 {
            continue;
        }
        let hollow = merged[index].clone();
        let mut best: Option<(f64, usize)> = None;
        for (h, round) in merged.iter().enumerate() {
            if final_of[h] == Some(h)
                && round.cell == hollow.cell
                && round.bounds.holds(hollow.bounds.min, 1e-3)
                && round.bounds.holds(hollow.bounds.max, 1e-3)
                && best.is_none_or(|(least, _)| round.volume < least)
            {
                best = Some((round.volume, h));
            }
        }
        if let Some((_, best)) = best {
            merged[best].volume += hollow.volume;
            final_of[index] = Some(best);
        }
    }

    // The pieces of each section, the largest first.
    let mut piece_of: Vec<Option<usize>> = vec![None; merged.len()];
    let mut own_groups: Vec<Vec<usize>> = vec![Vec::new(); plan.parts.len()];
    for (index, group) in merged.iter().enumerate() {
        if final_of[index] == Some(index) {
            own_groups[group.cell].push(index);
        }
    }
    for (section, mut own) in own_groups.into_iter().enumerate() {
        if plan.parts[section].empty {
            continue;
        }
        own.sort_by(|a, b| merged[*b].volume.total_cmp(&merged[*a].volume));
        if own.is_empty() {
            // Nothing found (of a mesh that is not closed): one piece.
            whole(plan, &mut of_section, section);
        }
        for index in own {
            piece_of[index] = Some(plan.pieces.len());
            of_section[section].push(plan.pieces.len());
            plan.pieces.push(Piece {
                section,
                bounds: merged[index].bounds,
                volume: merged[index].volume,
                ..Piece::default()
            });
        }
    }
    let mut piece_of_node = |node: usize| -> Option<usize> {
        let root = nodes.find(node);
        let index = Some(group_of_root[root]).filter(|index| *index != usize::MAX)?;
        piece_of[final_of[merged_of[index]]?]
    };
    for (t, ids) in mesh.triangles.iter().enumerate() {
        for &v in ids {
            if plan.vertex_piece[v as usize].is_none() {
                plan.vertex_piece[v as usize] =
                    node_of(&home, &fragment, t, grid.cell_of(corner(v)))
                        .and_then(&mut piece_of_node);
            }
        }
    }

    // The pairs: the caps of each listed face by the pieces either side.
    let mut order: Vec<(usize, usize)> = caps
        .iter()
        .enumerate()
        .filter(|(_, cap)| cap.area >= LEAST_FACE)
        .filter_map(|(index, cap)| Some((cap.face?, index)))
        .collect();
    order.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(caps[b.1].area.total_cmp(&caps[a.1].area))
    });
    let mut mate_of: BTreeMap<(usize, usize, usize), usize> = BTreeMap::new();
    for (face, index) in order {
        let cap = &caps[index];
        let plane = &plan.planes[cap.plane];
        let at = grid.planes[plane.axis][plane.index];
        // One the surface did not place: by the pieces' boxes.
        let middle = on_plane(plane.axis, at, mm(centroid(&cap.shape.contour.points)));
        let [below, above] = [0, 1].map(|side| {
            piece_of_node(cap.nodes[side])
                .or_else(|| piece_at(&plan.pieces, &of_section[cap.cells[side]], middle))
        });
        let (Some(below), Some(above)) = (below, above) else {
            continue;
        };
        let mate = *mate_of.entry((face, below, above)).or_insert_with(|| {
            plan.mates.push(Mate {
                face,
                below,
                above,
                ..Mate::default()
            });
            plan.mates.len() - 1
        });
        plan.mates[mate].area += cap.area;
        plan.mates[mate].patches.push(cap.shape.clone());
    }
    for (face, list) in plan.mates_by_face().into_iter().enumerate() {
        for (k, &mate) in list.iter().enumerate() {
            let mut code = plan.faces[face].code.clone();
            if list.len() > 1 {
                match u8::try_from(k) {
                    Ok(k @ 0..26) => code.push(char::from(b'A' + k)),
                    // The reference puts the number straight on: "X1.227"
                    // for the 27th pair of X1.2, which is also a face's.
                    _ => code.push_str(&format!("-{}", k + 1)),
                }
            }
            plan.mates[mate].code = code;
        }
    }
    Ok(())
}

/// A point of a plane's own axes in space.
pub(crate) fn on_plane(axis: usize, at: f64, [u, v]: [f64; 2]) -> [f64; 3] {
    let mut out = [0.0; 3];
    out[axis] = at;
    out[u_axis(axis)] = u;
    out[v_axis(axis)] = v;
    out
}

/// The pieces' names, sizes, what they stand on and what is warned about,
/// and the pairs of discarded pieces taken out.
pub(crate) fn finish(
    plan: &mut Plan,
    mesh: &Mesh,
    options: &Options,
    grid: &Grid,
) -> Result<(), Error> {
    let mut of_section: Vec<Vec<usize>> = vec![Vec::new(); plan.parts.len()];
    for (index, piece) in plan.pieces.iter().enumerate() {
        of_section[piece.section].push(index);
    }
    let low = |bounds: &Box3| bounds.min[2] + CONTACT_HEIGHT.min(0.5 * bounds.size()[2]);
    let heights: Vec<f64> = plan
        .pieces
        .iter()
        .filter(|piece| of_section[piece.section].len() > 1)
        .map(|piece| low(&piece.bounds))
        .collect();
    let bottoms = Stack::new(mesh, 2, &heights)?;
    let cutting = !plan.planes.is_empty();
    let usable = plan.usable.size;

    for (section, own) in of_section.iter().enumerate() {
        let part = &plan.parts[section];
        for (index, &at) in own.iter().enumerate() {
            let mut contact = part.contact;
            if own.len() > 1 && !bottoms.is_empty() {
                // The section's footprint, shared out by the pieces' boxes.
                let z = low(&plan.pieces[at].bounds);
                contact = 0.0;
                let rect = grid.rectangle(2, [part.cell[0], part.cell[1]]);
                for island in inside(&bottoms.slices[bottoms.index(z)], rect)? {
                    let [x, y] = mm(centroid(&island.contour.points));
                    if piece_at(&plan.pieces, own, [x, y, z]) == Some(at) {
                        contact += island.area_mm2();
                    }
                }
            }
            let piece = &mut plan.pieces[at];
            piece.index = index;
            piece.contact = contact;
            piece.tiny = cutting && piece.volume < options.small_volume;
            piece.discarded = piece.tiny && options.discard_small;
            piece.name.clone_from(&part.name);
            if own.len() > 1 {
                if !piece.name.is_empty() {
                    piece.name.push('_');
                }
                piece.name.push_str(&letters(index));
            }
            if piece.tiny {
                piece.name.push_str("_tiny");
            }
            let size = piece.bounds.size();
            piece.fits = (0..3).all(|a| size[a] <= usable[a] + POS_EPS);
        }
    }

    // What each could stand on: a cut face is flat, and lies at the end of
    // the piece, so laid on it the piece stands on all of it.
    let mut faces = vec![[0.0f64; 3]; plan.pieces.len()];
    let mut sides = vec![[0.0f64; 3]; plan.pieces.len()];
    for mate in &plan.mates {
        let axis = plan.planes[plan.faces[mate.face].plane].axis;
        faces[mate.below][axis] += mate.area;
        sides[mate.above][axis] += mate.area;
    }
    for (index, piece) in plan.pieces.iter_mut().enumerate() {
        piece.best_contact = piece.contact;
        let size = piece.bounds.size();
        for axis in 0..3 {
            let (f0, f1) = (size[u_axis(axis)], size[v_axis(axis)]);
            let lies = |x: f64, y: f64| x <= usable[0] + POS_EPS && y <= usable[1] + POS_EPS;
            if size[axis] <= usable[2] + POS_EPS && (lies(f0, f1) || lies(f1, f0)) {
                piece.best_contact = piece
                    .best_contact
                    .max(faces[index][axis])
                    .max(sides[index][axis]);
            }
        }
    }

    let (mut discarded, mut volume) = (0, 0.0);
    for (index, piece) in plan.pieces.iter().enumerate() {
        if piece.discarded {
            discarded += 1;
            volume += piece.volume;
            continue;
        }
        if !piece.fits {
            plan.warnings.push(Warning::PartDoesNotFit { piece: index });
        }
        if !cutting {
            continue;
        }
        if piece.tiny {
            plan.warnings.push(Warning::SmallPart {
                piece: Some(index),
                volume: piece.volume,
            });
        } else if piece.best_contact < LEAST_CONTACT_AREA {
            plan.warnings.push(Warning::NoFlatFace {
                piece: Some(index),
                area: piece.best_contact,
            });
        }
    }
    if discarded > 0 {
        plan.warnings.push(Warning::DiscardedPieces {
            count: discarded,
            volume,
        });
        let pieces = &plan.pieces;
        plan.mates
            .retain(|mate| !pieces[mate.below].discarded && !pieces[mate.above].discarded);
    }
    for (index, mate) in plan.mates.iter().enumerate() {
        plan.pieces[mate.below].mates.push(index);
        plan.pieces[mate.above].mates.push(index);
    }
    Ok(())
}
