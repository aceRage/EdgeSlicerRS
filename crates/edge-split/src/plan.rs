//! The plan itself (SplitToVolume.cpp `split_plan_grid`).

use edge_clip::ClipError;
use edge_geom::ExPolygon;
use edge_mesh::{Mesh, raycast::Tree, split::neighbours};

use crate::{
    Adjusted, Box3, Cell, DowelOptions, Label, LabelOptions, ManualRefusal, ManualSite, Mate,
    POS_EPS, Piece, Site, Usable, Weights, adjust, between, cross, dot, dowels,
    dowels::{Fit, MaterialDepth},
    labels, outline, pieces,
    pieces::on_plane,
    section::{LEAST_FACE, Stack, inside, sections, u_axis, v_axis},
    sub,
};

/// What a part should stand on at the least, in mm²
/// (`SPLIT_MIN_CONTACT_AREA`).
pub const LEAST_CONTACT_AREA: f64 = 100.0;
/// How far over its lowest point a part's footing is measured.
pub const CONTACT_HEIGHT: f64 = 0.3;
/// A grid of more cells (a tiny printer, a slip in the margins) is refused.
pub const LARGEST_GRID: usize = 1000;

/// A cell with less than this in any direction is touched, not filled.
const LEAST_EXTENT: f64 = 1e-3;
/// A section with less of what its outlines go round than this, in walls
/// thinner than `HOLLOW_WALL`, is of a hollow model.
const HOLLOW_SHARE: f64 = 0.35;
const HOLLOW_WALL: f64 = 5.0;

const LETTERS: [char; 3] = ['X', 'Y', 'Z'];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("stopped")]
    Stopped,
    #[error(transparent)]
    Clip(#[from] ClipError),
}

/// Where the planes go along an axis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Parts of one length.
    #[default]
    Even,
    /// The longest the printer takes, and the rest last.
    FullSizeFirst,
}

/// A plane the user moved, which stays where it was put.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PinnedPlane {
    pub axis: usize,
    pub index: usize,
    pub at: f64,
}

/// How to split.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// The axes the grid may cut along.
    pub axes: [bool; 3],
    pub layout: Layout,
    /// With the longest first, the last part is no thinner (mm).
    pub least_thickness: f64,
    pub pinned: Vec<PinnedPlane>,
    /// Whether planes may be moved to better places, and how far (mm).
    pub adjust: bool,
    pub adjust_limit: f64,
    pub weights: Weights,
    /// A piece under this is small (mm³), and may be left out.
    pub small_volume: f64,
    pub discard_small: bool,
    pub dowels: DowelOptions,
    pub labels: LabelOptions,
    /// Dowels added and taken off by hand.
    pub manual: Vec<ManualSite>,
}

impl Default for Options {
    /// The planner's own: nothing but the cuts. The tool turns on more.
    fn default() -> Self {
        Self {
            axes: [true; 3],
            layout: Layout::Even,
            least_thickness: 10.0,
            pinned: Vec::new(),
            adjust: false,
            adjust_limit: 10.0,
            weights: Weights::default(),
            small_volume: 1000.0,
            discard_small: false,
            dowels: DowelOptions::default(),
            labels: LabelOptions::default(),
            manual: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub axis: usize,
    /// Which of its axis it is, in order.
    pub index: usize,
    pub at: f64,
    /// Where the layout put it.
    pub nominal: f64,
    pub pinned: bool,
    pub adjusted: bool,
    /// The material it cuts through, in mm².
    pub area: f64,
}

impl Plane {
    /// "X1".
    pub fn name(&self) -> String {
        format!("{}{}", LETTERS[self.axis], self.index + 1)
    }
}

/// A section: a cell of the grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub cell: Cell,
    /// "X2-Y1", the axes not cut left out.
    pub name: String,
    pub bounds: Box3,
    pub empty: bool,
    pub fits: bool,
    pub volume: f64,
    pub contact: f64,
}

/// Where two sections meet.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub plane: usize,
    /// The section on the plane's lesser side, and on its greater.
    pub below: usize,
    pub above: usize,
    pub area: f64,
    /// "X1.2": the plane and which of its faces.
    pub code: String,
    /// How many patches of material it has.
    pub islands: usize,
    pub sites: Vec<usize>,
}

/// What to say of a plan, or of what became of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Warning {
    NoUsableVolume,
    TooManyParts {
        cells: usize,
    },
    PartDoesNotFit {
        piece: usize,
    },
    BedNotRectangular,
    BedExclusion,
    NozzleReach,
    NotWatertight {
        edges: usize,
    },
    Hollow {
        plane: usize,
        wall: f64,
    },
    PlaneMoved {
        plane: usize,
        by: f64,
        why: Adjusted,
    },
    /// It wanted to go `by` mm, and a part would not have fitted.
    AdjustRefused {
        plane: usize,
        by: f64,
    },
    /// Nothing better within the limit.
    PlaneInDetail {
        plane: usize,
        limit: f64,
    },
    AdjustImpossible {
        axis: usize,
    },
    SmallPart {
        piece: Option<usize>,
        volume: f64,
    },
    NoFlatFace {
        piece: Option<usize>,
        area: f64,
    },
    DiscardedPieces {
        count: usize,
        volume: f64,
    },
    /// No dowel on a pair: no room on it, or too little behind it.
    NoDowel {
        mate: usize,
        too_thin: bool,
    },
    IslandsWithoutDowel {
        mate: usize,
        count: usize,
    },
    DowelCanTurn {
        mate: usize,
    },
    DowelScaledDown {
        mate: usize,
        diameter: f64,
    },
    DowelShortened {
        mate: usize,
        length: f64,
    },
    /// One added by hand ([`Options::manual`]) that was not placed.
    ManualRefused {
        site: usize,
        why: ManualRefusal,
    },
    LabelSmaller {
        mate: usize,
        height: f64,
    },
    LabelPattern {
        mate: usize,
    },
    NoLabel {
        mate: usize,
    },
    /// After the cuts: shells of one part that do not touch, and edges the
    /// cuts left open.
    LoosePieces {
        piece: Option<usize>,
        count: usize,
    },
    OpenEdges {
        piece: Option<usize>,
        count: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Whether there is anything to carry out.
    pub valid: bool,
    pub usable: Usable,
    pub bounds: Box3,
    /// Cells along each axis.
    pub counts: Cell,
    /// The axes the model is too long along.
    pub too_long: [bool; 3],
    /// Those across x first, then y, then z, each in order.
    pub planes: Vec<Plane>,
    /// Every cell, x fastest.
    pub parts: Vec<Part>,
    pub faces: Vec<Face>,
    /// The pieces, section by section, the largest of each first.
    pub pieces: Vec<Piece>,
    pub mates: Vec<Mate>,
    pub sites: Vec<Site>,
    pub labels: Vec<Label>,
    pub warnings: Vec<Warning>,
    /// The piece each corner of the mesh is of, which tells what each shell
    /// of a cut part is.
    pub vertex_piece: Vec<Option<usize>>,
}

impl Plan {
    /// Where the planes of an axis stand, in order.
    pub fn positions(&self, axis: usize) -> Vec<f64> {
        let own = self.planes.iter().filter(|plane| plane.axis == axis);
        own.map(|plane| plane.at).collect()
    }

    pub fn plane_index(&self, axis: usize, index: usize) -> Option<usize> {
        self.planes
            .iter()
            .position(|plane| plane.axis == axis && plane.index == index)
    }

    pub fn cell_index(&self, cell: Cell) -> usize {
        cell[0] + self.counts[0] * (cell[1] + self.counts[1] * cell[2])
    }

    /// The pieces that become parts.
    pub fn kept(&self) -> impl Iterator<Item = &Piece> {
        self.pieces.iter().filter(|piece| !piece.discarded)
    }

    /// The pieces of a section.
    pub fn pieces_of(&self, section: usize) -> Vec<usize> {
        (0..self.pieces.len())
            .filter(|&index| self.pieces[index].section == section)
            .collect()
    }

    /// The outlines of a pair's patches on their plane, two points a line,
    /// to be drawn.
    pub fn mate_lines(&self, mate: usize) -> Vec<[f64; 3]> {
        let mate = &self.mates[mate];
        let plane = &self.planes[self.faces[mate.face].plane];
        outline::lines(&mate.patches, |p| on_plane(plane.axis, plane.at, p))
    }

    /// The piece of a section a point is of, by the pieces' boxes.
    pub fn piece_at(&self, among: &[usize], p: [f64; 3]) -> Option<usize> {
        pieces::piece_at(&self.pieces, among, p)
    }

    pub(crate) fn mates_by_face(&self) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); self.faces.len()];
        for (index, mate) in self.mates.iter().enumerate() {
            out[mate.face].push(index);
        }
        out
    }

    pub(crate) fn grid(&self) -> Grid {
        Grid {
            planes: std::array::from_fn(|axis| self.positions(axis)),
            counts: self.counts,
            bounds: self.bounds,
        }
    }
}

/// The planes and the cells between them.
#[derive(Clone, Debug)]
pub(crate) struct Grid {
    pub planes: [Vec<f64>; 3],
    pub counts: Cell,
    pub bounds: Box3,
}

impl Grid {
    pub fn index(&self, cell: Cell) -> usize {
        cell[0] + self.counts[0] * (cell[1] + self.counts[1] * cell[2])
    }

    pub fn lo(&self, axis: usize, cell: usize) -> f64 {
        match cell {
            0 => self.bounds.min[axis],
            _ => self.planes[axis][cell - 1],
        }
    }

    pub fn hi(&self, axis: usize, cell: usize) -> f64 {
        match self.planes[axis].get(cell) {
            Some(at) => *at,
            None => self.bounds.max[axis],
        }
    }

    /// Which cell along an axis a height is in; one on a plane is in the
    /// lesser.
    pub fn along(&self, axis: usize, x: f64) -> usize {
        self.planes[axis].partition_point(|plane| *plane < x)
    }

    pub fn cell_of(&self, p: [f64; 3]) -> usize {
        self.index(std::array::from_fn(|axis| self.along(axis, p[axis])))
    }

    /// The cells either side of a plane, over one rectangle of it.
    pub fn beside(&self, axis: usize, index: usize, [u, v]: [usize; 2]) -> [usize; 2] {
        [index, index + 1].map(|along| {
            let mut cell = [0; 3];
            cell[axis] = along;
            cell[u_axis(axis)] = u;
            cell[v_axis(axis)] = v;
            self.index(cell)
        })
    }

    /// One rectangle of the grid on a plane across `axis`.
    pub fn rectangle(&self, axis: usize, [u, v]: [usize; 2]) -> [[f64; 2]; 2] {
        let (a, b) = (u_axis(axis), v_axis(axis));
        [
            [self.lo(a, u), self.lo(b, v)],
            [self.hi(a, u), self.hi(b, v)],
        ]
    }
}

/// A convex polygon cut off at `at` along an axis; corners the cut makes
/// stand on it exactly.
fn clip_at(polygon: &[[f64; 3]], axis: usize, at: f64, above: bool) -> Vec<[f64; 3]> {
    let kept = |p: &[f64; 3]| {
        if above { p[axis] >= at } else { p[axis] <= at }
    };
    let mut out = Vec::with_capacity(polygon.len() + 2);
    for (i, a) in polygon.iter().enumerate() {
        let b = &polygon[(i + 1) % polygon.len()];
        if kept(a) {
            out.push(*a);
        }
        if kept(a) != kept(b) {
            let mut p = between(*a, *b, (at - a[axis]) / (b[axis] - a[axis]));
            p[axis] = at;
            out.push(p);
        }
    }
    out
}

/// What of a triangle lies in a cell.
pub(crate) fn clip(grid: &Grid, mut polygon: Vec<[f64; 3]>, cell: Cell) -> Vec<[f64; 3]> {
    for (axis, cell) in cell.into_iter().enumerate() {
        if cell > 0 {
            polygon = clip_at(&polygon, axis, grid.planes[axis][cell - 1], true);
        }
        if let Some(at) = grid.planes[axis].get(cell) {
            polygon = clip_at(&polygon, axis, *at, false);
        }
    }
    polygon
}

/// "X2-Y1-Z1", the axes not cut left out.
fn cell_name(cell: Cell, counts: Cell) -> String {
    let named: Vec<String> = (0..3)
        .filter(|&axis| counts[axis] > 1)
        .map(|axis| format!("{}{}", LETTERS[axis], cell[axis] + 1))
        .collect();
    named.join("-")
}

/// Where the planes of one axis go, for `count` parts.
fn laid_out(lo: f64, hi: f64, largest: f64, count: usize, options: &Options) -> Vec<f64> {
    if options.layout == Layout::Even {
        return (1..count)
            .map(|k| lo + k as f64 * (hi - lo) / count as f64)
            .collect();
    }
    let mut out: Vec<f64> = (1..count).map(|k| lo + k as f64 * largest).collect();
    let thinnest = options.least_thickness.min(0.5 * largest);
    let before = out.len().checked_sub(2).map_or(lo, |at| out[at]);
    if let Some(last) = out.last_mut()
        && hi - *last < thinnest
    {
        *last = (hi - thinnest).max(before + POS_EPS);
    }
    out
}

/// The plan for `mesh`, which stands as it does in the scene. `stopped` is
/// asked now and then.
pub fn plan(
    mesh: &Mesh,
    usable: &Usable,
    options: &Options,
    fit: &Fit,
    stopped: &dyn Fn() -> bool,
) -> Result<Plan, Error> {
    let stop = || {
        if stopped() {
            Err(Error::Stopped)
        } else {
            Ok(())
        }
    };
    let mut plan = Plan {
        usable: usable.clone(),
        counts: [1; 3],
        ..Plan::default()
    };
    if mesh.triangles.is_empty() {
        return Ok(plan);
    }
    for v in &mesh.vertices {
        plan.bounds.add(v.map(f64::from));
    }
    if !usable.valid {
        plan.warnings.push(Warning::NoUsableVolume);
        return Ok(plan);
    }
    for (said, warning) in [
        (usable.not_rectangular, Warning::BedNotRectangular),
        (usable.less_excluded, Warning::BedExclusion),
        (usable.less_reach, Warning::NozzleReach),
    ] {
        if said {
            plan.warnings.push(warning);
        }
    }

    for axis in 0..3 {
        let long = plan.bounds.size()[axis];
        plan.too_long[axis] = long > usable.size[axis] + POS_EPS;
        if plan.too_long[axis] && options.axes[axis] {
            // A float to a count saturates, so a huge one is refused too.
            plan.counts[axis] = ((long - POS_EPS) / usable.size[axis]).ceil() as usize;
        }
    }
    let cells = plan
        .counts
        .iter()
        .fold(1usize, |cells, count| cells.saturating_mul(*count));
    if cells > LARGEST_GRID {
        plan.warnings.push(Warning::TooManyParts { cells });
        return Ok(plan);
    }
    for axis in 0..3 {
        let (lo, hi) = (plan.bounds.min[axis], plan.bounds.max[axis]);
        let laid = laid_out(lo, hi, usable.size[axis], plan.counts[axis], options);
        let mut own: Vec<Plane> = laid
            .into_iter()
            .map(|at| Plane {
                axis,
                index: 0,
                at,
                nominal: at,
                pinned: false,
                adjusted: false,
                area: 0.0,
            })
            .collect();
        // Those the user moved stay where they were put, inside the model.
        for pinned in options.pinned.iter().filter(|p| p.axis == axis) {
            if let Some(plane) = own.get_mut(pinned.index)
                && pinned.at.is_finite()
            {
                let edge = (0.25 * (hi - lo)).min(0.1);
                plane.at = pinned.at.clamp(lo + edge, hi - edge);
                plane.pinned = true;
            }
        }
        own.sort_by(|a, b| a.at.total_cmp(&b.at));
        for (index, plane) in own.iter_mut().enumerate() {
            plane.index = index;
        }
        plan.planes.append(&mut own);
    }
    if options.adjust {
        adjust::adjust(&mut plan, mesh, options, fit, &stop)?;
    }

    let grid = plan.grid();
    let mut cuts: Vec<Vec<ExPolygon>> = Vec::with_capacity(plan.planes.len());
    for axis in 0..3 {
        cuts.extend(sections(mesh, axis, &grid.planes[axis])?);
        stop()?;
    }
    let mut hollow: Option<(f64, Warning)> = None;
    for (index, cut) in cuts.iter().enumerate() {
        let material = outline::area(cut);
        plan.planes[index].area = material;
        let round: f64 = cut.iter().map(|r| r.contour.signed_area_mm2().abs()).sum();
        let along: f64 = cut
            .iter()
            .flat_map(ExPolygon::rings)
            .map(|ring| ring.perimeter_mm())
            .sum();
        if round > 0.0 && along > 0.0 {
            let (share, wall) = (material / round, 2.0 * material / along);
            if share < HOLLOW_SHARE
                && wall < HOLLOW_WALL
                && hollow.is_none_or(|(least, _)| share < least)
            {
                hollow = Some((share, Warning::Hollow { plane: index, wall }));
            }
        }
    }

    let volumes = sections_filled(&mut plan, mesh, &grid, &cuts, &stop)?;
    faces_between(&mut plan, &grid, &cuts, volumes)?;
    if !plan.planes.is_empty() {
        let low =
            |part: &Part| part.bounds.min[2] + CONTACT_HEIGHT.min(0.5 * part.bounds.size()[2]);
        let heights: Vec<f64> = plan.parts.iter().filter(|p| !p.empty).map(low).collect();
        let bottoms = Stack::new(mesh, 2, &heights)?;
        for part in plan.parts.iter_mut().filter(|part| !part.empty) {
            let rect = grid.rectangle(2, [part.cell[0], part.cell[1]]);
            let cut = &bottoms.slices[bottoms.index(low(part))];
            part.contact = outline::area(&inside(cut, rect)?);
        }
    }
    stop()?;

    let near = if plan.planes.is_empty() {
        Vec::new()
    } else {
        neighbours(mesh)
    };
    pieces::find(&mut plan, mesh, &near, &cuts, &stop)?;
    pieces::finish(&mut plan, mesh, options, &grid)?;

    if !plan.mates.is_empty() && (options.dowels.enabled || options.labels.enabled) {
        stop()?;
        let tree = Tree::new(mesh);
        let depth = MaterialDepth(&tree);
        if options.dowels.enabled {
            dowels::place(&mut plan, options, fit, &depth, &grid, &stop)?;
        }
        if options.labels.enabled {
            labels::place(&mut plan, &options.labels, &depth, &stop)?;
        }
    }
    if let Some((_, hollow)) = hollow {
        plan.warnings.push(hollow);
    }
    let edges = open_edges(mesh, near);
    if edges > 0 {
        plan.warnings.push(Warning::NotWatertight { edges });
    }
    plan.valid = plan.pieces.iter().any(|piece| !piece.discarded);
    Ok(plan)
}

/// How many edges have a triangle on one side alone (`its_num_open_edges`).
fn open_edges(mesh: &Mesh, near: Vec<[Option<u32>; 3]>) -> usize {
    let near = if near.is_empty() {
        neighbours(mesh)
    } else {
        near
    };
    near.iter().flatten().filter(|next| next.is_none()).count()
}

/// Every cell's material: its box, and its volume without the caps, by the
/// surface clipped to it.
fn sections_filled(
    plan: &mut Plan,
    mesh: &Mesh,
    grid: &Grid,
    cuts: &[Vec<ExPolygon>],
    stop: &dyn Fn() -> Result<(), Error>,
) -> Result<Vec<f64>, Error> {
    let origin = plan.bounds.centre();
    let tetrahedron = |a: [f64; 3], b: [f64; 3], c: [f64; 3]| {
        dot(sub(a, origin), cross(sub(b, origin), sub(c, origin))) / 6.0
    };
    let cells = grid.counts.iter().product();
    let mut boxes = vec![Box3::default(); cells];
    let mut volumes = vec![0.0; cells];
    for (t, ids) in mesh.triangles.iter().enumerate() {
        if t & 0xFFFF == 0 {
            stop()?;
        }
        let v = ids.map(|v| mesh.vertices[v as usize].map(f64::from));
        // One that touches a plane counts on both sides of it.
        let ends: [[usize; 2]; 3] = std::array::from_fn(|a| {
            let lo = v[0][a].min(v[1][a]).min(v[2][a]);
            let hi = v[0][a].max(v[1][a]).max(v[2][a]);
            let to = grid.planes[a].partition_point(|plane| *plane <= hi);
            [grid.along(a, lo), to]
        });
        let mut put = |cell: Cell, polygon: &[[f64; 3]]| {
            let cell = grid.index(cell);
            polygon.iter().for_each(|p| boxes[cell].add(*p));
            for pair in polygon.get(1..).unwrap_or_default().windows(2) {
                volumes[cell] += tetrahedron(polygon[0], pair[0], pair[1]);
            }
        };
        if ends.iter().all(|[from, to]| from == to) {
            put(ends.map(|[from, _]| from), &v);
            continue;
        }
        for k in ends[2][0]..=ends[2][1] {
            for j in ends[1][0]..=ends[1][1] {
                for i in ends[0][0]..=ends[0][1] {
                    put([i, j, k], &clip(grid, v.to_vec(), [i, j, k]));
                }
            }
        }
    }

    for k in 0..grid.counts[2] {
        for j in 0..grid.counts[1] {
            for i in 0..grid.counts[0] {
                let cell = [i, j, k];
                let index = grid.index(cell);
                // A side of the cell no surface reaches is all inside the
                // model or all outside.
                for axis in 0..3 {
                    for side in 0..2 {
                        let Some(plane) = (cell[axis] + side).checked_sub(1) else {
                            continue;
                        };
                        let Some(&at) = grid.planes[axis].get(plane) else {
                            continue;
                        };
                        let bounds = &mut boxes[index];
                        let reached = if side == 0 {
                            bounds.min[axis] <= at + POS_EPS
                        } else {
                            bounds.max[axis] >= at - POS_EPS
                        };
                        if !bounds.is_empty() && reached {
                            continue;
                        }
                        let over = [cell[u_axis(axis)], cell[v_axis(axis)]];
                        let [lo, hi] = grid.rectangle(axis, over);
                        let middle = [0, 1].map(|a| 0.5 * (lo[a] + hi[a]));
                        let Some(cut) = plan.plane_index(axis, plane) else {
                            continue;
                        };
                        if outline::any_holds(&cuts[cut], middle) {
                            bounds.add(on_plane(axis, at, lo));
                            bounds.add(on_plane(axis, at, hi));
                        }
                    }
                }
                let bounds = boxes[index];
                let size = bounds.size();
                let empty = size.iter().any(|s| *s < LEAST_EXTENT);
                plan.parts.push(Part {
                    cell,
                    name: cell_name(cell, grid.counts),
                    bounds: if empty { Box3::default() } else { bounds },
                    empty,
                    fits: !empty && (0..3).all(|a| size[a] <= plan.usable.size[a] + POS_EPS),
                    volume: 0.0,
                    contact: 0.0,
                });
            }
        }
    }
    Ok(volumes)
}

/// The faces between the cells, which also close the cells' volumes.
fn faces_between(
    plan: &mut Plan,
    grid: &Grid,
    cuts: &[Vec<ExPolygon>],
    mut volumes: Vec<f64>,
) -> Result<(), Error> {
    let origin = plan.bounds.centre();
    for (index, cut) in cuts.iter().enumerate() {
        let plane = plan.planes[index];
        let (u, v) = (u_axis(plane.axis), v_axis(plane.axis));
        let (first, second) = (u.min(v), u.max(v));
        let mut on_plane = 0;
        for c1 in 0..grid.counts[second] {
            for c0 in 0..grid.counts[first] {
                let over = if u == first { [c0, c1] } else { [c1, c0] };
                let [below, above] = grid.beside(plane.axis, plane.index, over);
                if plan.parts[below].empty && plan.parts[above].empty {
                    continue;
                }
                let area = outline::area(&inside(cut, grid.rectangle(plane.axis, over))?);
                let cap = (plane.at - origin[plane.axis]) * area / 3.0;
                volumes[below] += cap;
                volumes[above] -= cap;
                if plan.parts[below].empty || plan.parts[above].empty || area < LEAST_FACE {
                    continue;
                }
                on_plane += 1;
                plan.faces.push(Face {
                    plane: index,
                    below,
                    above,
                    area,
                    code: format!("{}.{on_plane}", plane.name()),
                    islands: 0,
                    sites: Vec::new(),
                });
            }
        }
    }
    for (part, volume) in plan.parts.iter_mut().zip(volumes) {
        if !part.empty {
            part.volume = volume.max(0.0);
        }
    }
    Ok(())
}
