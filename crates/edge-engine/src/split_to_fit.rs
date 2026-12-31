//! "Split to fit the printer...": a copy's object cut into parts that each
//! fit, with dowels and labels, as [`edge_split`] plans it
//! (SplitToVolume.cpp `split_apply`, `SplitApplyRun`, `split_leaf`,
//! `collapse_dowels`; SplitToFitJob.cpp for the arranging).
//!
//! Each cut is the Cut tool's own ([`super::cut`]), so paint, settings,
//! modifiers and the holes' parts go the same way as there.
//!
//! Differs on purpose: an object of several copies is refused here too, not
//! only by the tool, since the others would be gone; the parts take the
//! object's place in the list, as a cut's do; and what no plate takes waits
//! just beside the plates, not ten metres off.

use std::sync::Arc;

use edge_3mf::{CutId, ObjectKept, Part, PartKind};
use edge_config::Settings;
use edge_mesh::{Mesh, Transform};
use edge_split::{
    Box3, Cell, DowelKind, DowelOptions, DowelShape, Fit, LEAST_CONTACT_AREA, Options, Plan,
    PrinterVolume, Site, Usable, Warning, nudged_off,
};
use rustc_hash::FxHashMap;

use super::{
    ArrangeOptions, ArrangeScope, Bed, Connector, ConnectorKind, ConnectorShape, ConnectorStyle,
    CutOptions, Model, ModelCopy, ModelObject, Shape,
    cut::{
        connector_parts, is_connector, linear, meets, part_of, plane_halves, reach_of, shells,
        sides_of,
    },
    fresh,
    mesh_ops::open_edges,
    refused,
};
use crate::{Failure, pushfit::Pin, reach::Reach};

/// How near two boxes are when a hole, a label or a modifier is of a piece
/// it hardly touches (`split_leaf`), in mm.
const TOUCH: f64 = 0.5;

/// How far from where it was a corner is still taken as the plan's own.
const SAME_CORNER: f64 = 1e-3;

/// A part of the split object, an object of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitPart {
    pub object: u64,
    pub copy: u64,
    /// The plan's section and piece it is.
    pub section: usize,
    pub piece: Option<usize>,
    /// It came off the main piece of its section.
    pub loose: bool,
    /// Turned to lie on one of its cut faces.
    pub laid: bool,
}

/// What is told how a split gets on (cuts done, of how many), and asked
/// whether to stop.
pub struct SplitWatch<'a> {
    pub progress: &'a dyn Fn(usize, usize),
    pub stopped: &'a dyn Fn() -> bool,
}

/// What a split made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SplitDone {
    /// In the plan's order.
    pub parts: Vec<SplitPart>,
    /// The copies of the dowels or pins, those of one object together.
    pub dowels: Vec<u64>,
    pub labels: usize,
    /// Labels on a face that now lies on the bed.
    pub labels_on_bed: usize,
    pub warnings: Vec<Warning>,
}

/// Where the arranging put the main parts, the loose ones and the dowels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SplitArranged {
    /// The plates of each, by number.
    pub plates: [Vec<u32>; 3],
    /// Whether it stands with one before it.
    pub shares: [bool; 3],
    /// The names of what is on no plate.
    pub unplaced: Vec<String>,
}

/// The printer's volume, as its settings give it
/// (`split_printer_volume_from_config`).
pub fn printer_volume(settings: &Settings) -> Result<PrinterVolume, Failure> {
    let points = |key: &str| crate::excluded::points(settings.texts(key).unwrap_or_default());
    let excluded = crate::excluded::boxes(&points("bed_exclude_area"))?;
    let reach = Reach::of(settings)?;
    let every_nozzle = match &reach {
        Some(reach) if crate::reach::has_reach_zones(settings) => {
            edge_split::extents(&reach.shared()?)
        }
        _ => None,
    };
    Ok(PrinterVolume {
        bed: points("printable_area"),
        excluded: (excluded.into_iter())
            .map(|[x0, y0, x1, y1]| [[x0, y0], [x1, y1]])
            .collect(),
        height: settings.float("printable_height")?.unwrap_or(0.0),
        every_nozzle,
        nozzle_heights: (settings
            .floats("extruder_printable_height")?
            .unwrap_or_default())
        .into_iter()
        .flatten()
        .collect(),
    })
}

/// The connector of a site (`site_connector`).
fn connector(options: &DowelOptions, diameter: f64, half: f64, at: [f64; 3]) -> Connector {
    let pinned = options.kind == DowelKind::Pin;
    let own = Pin::default();
    Connector {
        at,
        radius: 0.5 * diameter,
        height: half,
        radius_tolerance: if pinned { 0.0 } else { options.tolerance },
        height_tolerance: if pinned { 0.0 } else { options.depth_tolerance },
        z_angle: 0.0,
        kind: match options.kind {
            DowelKind::Dowel => ConnectorKind::Dowel,
            DowelKind::Pin => ConnectorKind::Pin,
        },
        style: ConnectorStyle::Prism,
        shape: match options.shape {
            _ if pinned => ConnectorShape::Circle,
            DowelShape::Round => ConnectorShape::Circle,
            DowelShape::Square => ConnectorShape::Square,
            DowelShape::Hexagon => ConnectorShape::Hexagon,
            DowelShape::Triangle => ConnectorShape::Triangle,
        },
        // The default pin is the 6 mm one: what is on it stays in
        // proportion.
        pin: Pin {
            diameter,
            length_upper: half,
            length_lower: half,
            clearance_upper: options.tolerance,
            clearance_lower: options.tolerance,
            flat_depth: 0.15 * diameter,
            slot_width: (diameter / 6.0).min(1.0),
            slot_length: own.slot_length.min(0.6 * half),
            preset: 3,
            ..own
        },
        flexi: crate::flexi::FlexiParams::default(),
        tac: crate::tac::TacParams::default(),
    }
}

/// Plans a split of `mesh` ([`Model::split_mesh`]) with the holes as the
/// Cut tool's connectors make them.
pub fn split_plan(
    mesh: &Mesh,
    usable: &Usable,
    options: &Options,
    stopped: &(dyn Fn() -> bool + Sync),
) -> Result<Plan, edge_split::Error> {
    let dowels = &options.dowels;
    let footprint =
        |diameter: f64, half: f64| connector(dowels, diameter, half, [0.0; 3]).footprint();
    let fit = Fit {
        footprint: &footprint,
        extra_depth: match dowels.kind {
            DowelKind::Dowel => 0.5 * dowels.depth_tolerance,
            DowelKind::Pin => Pin::default().depth_clearance,
        },
    };
    edge_split::plan(mesh, usable, options, &fit, stopped)
}

/// A plane across an axis, its normal along it (`plane_rotation`).
fn across(axis: usize, at: f64) -> Transform {
    let mut rows = match axis {
        0 => [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3]],
        1 => [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [0.0; 3]],
        _ => Transform::IDENTITY.rows,
    };
    rows[3][axis] = at;
    Transform { rows }
}

/// The parts of a piece under way, in the object's coordinates with its
/// copy's turn and size in them.
type Parts = Vec<Part>;

struct Run<'a> {
    plan: &'a Plan,
    dowels: &'a DowelOptions,
    positions: [Vec<f64>; 3],
    /// The copy's move in the scene.
    offset: [f64; 3],
    mixed: edge_config::mixed::Mixed,
    watch: &'a SplitWatch<'a>,
    done: usize,
    /// Each part there will be, by its cell.
    leaves: Vec<(Cell, Parts)>,
    /// Each dowel or pin, with its site.
    made: Vec<(usize, Part)>,
}

impl Run<'_> {
    /// The sites of a plane on the faces inside the cells `lo..hi`.
    fn sites_in(&self, axis: usize, index: usize, lo: Cell, hi: Cell) -> Vec<(usize, &Site)> {
        let plane = self.plan.plane_index(axis, index);
        (self.plan.sites.iter().enumerate())
            .filter(|(_, site)| Some(site.plane) == plane)
            .filter(|(_, site)| {
                let cell = self.plan.parts[self.plan.faces[site.face].below].cell;
                (0..3).all(|a| a == axis || (lo[a]..hi[a]).contains(&cell[a]))
            })
            .collect()
    }

    /// Cuts a piece of the cells `lo..hi` in two, and those again, until
    /// each is one cell's. False when it was stopped.
    fn cut(&mut self, parts: Parts, lo: Cell, hi: Cell) -> bool {
        if !parts.iter().any(|part| part.kind == PartKind::Normal) {
            return true;
        }
        let Some(axis) = (0..3).find(|&a| hi[a] - lo[a] > 1) else {
            self.leaves.push((lo, parts));
            return true;
        };
        if (self.watch.stopped)() {
            return false;
        }
        let middle = lo[axis] + (hi[axis] - lo[axis]) / 2;
        let wanted = self.positions[axis][middle - 1] - self.offset[axis];
        // Off every corner, within the reach of the search for such a place.
        let mut corners: Vec<f64> = (parts.iter())
            .filter(|part| part.kind == PartKind::Normal)
            .flat_map(|part| part.mesh.vertices.iter().map(move |v| (part, v)))
            .map(|(part, v)| part.transform.apply(v.map(f64::from))[axis])
            .filter(|x| (x - wanted).abs() < 0.1)
            .collect();
        corners.sort_by(f64::total_cmp);
        let clear = nudged_off(&corners, wanted);

        // A cut that opens edges is made again a little to the side; the
        // last try is kept whatever it gives.
        let mut halves = [Parts::new(), Parts::new()];
        let mut at = clear;
        let mut open_before = None;
        for (attempt, aside) in [0.0, 0.01, -0.01, 0.02].into_iter().enumerate() {
            at = clear + aside;
            let back = across(axis, at);
            let to_plane = back.inverse().unwrap_or(Transform::IDENTITY);
            halves = [Parts::new(), Parts::new()];
            let mut chains = 0;
            for part in parts.iter().filter(|part| part.kind == PartKind::Normal) {
                let (made, open) = plane_halves(
                    part,
                    &part.transform,
                    [&to_plane, &back],
                    [0.0; 2],
                    [true; 2],
                    &self.mixed,
                );
                chains += open;
                for (half, into) in made.into_iter().zip(&mut halves) {
                    into.extend(half);
                }
            }
            if chains == 0 || attempt == 3 {
                break;
            }
            let count = |parts: &[Part]| -> u64 {
                (parts.iter())
                    .filter(|part| part.kind == PartKind::Normal)
                    .map(|part| open_edges(&part.mesh))
                    .sum()
            };
            let before = *open_before.get_or_insert_with(|| count(&parts));
            if halves.iter().map(|half| count(half)).sum::<u64>() <= before {
                break;
            }
        }
        let back = across(axis, at);
        let to_plane = back.inverse().unwrap_or(Transform::IDENTITY);
        for part in parts.iter().filter(|part| part.kind != PartKind::Normal) {
            let sides = sides_of(part, &part.transform.then(&to_plane));
            for (half, goes) in halves.iter_mut().zip(sides) {
                if goes && reach_of(half).is_some_and(|reach| meets(&reach, part)) {
                    half.push(part.clone());
                }
            }
        }
        let template = (parts.iter())
            .find(|part| part.kind == PartKind::Normal && !is_connector(part))
            .or_else(|| parts.iter().find(|part| part.kind == PartKind::Normal));
        if let Some(template) = template
            && halves.iter().all(|half| !half.is_empty())
        {
            let mut made = Vec::new();
            for (number, site) in self.sites_in(axis, middle - 1, lo, hi) {
                let mut stands: [f64; 3] = std::array::from_fn(|a| site.at[a] - self.offset[a]);
                stands[axis] = at;
                let one = CutOptions {
                    connectors: vec![connector(
                        self.dowels,
                        site.diameter,
                        site.half_length,
                        stands,
                    )],
                    ..CutOptions::default()
                };
                let out = connector_parts(&one, &back, [0.0; 3], None, template);
                let [above, below] = &mut halves;
                for (holes, into, mark) in [(out.upper, above, "_A"), (out.lower, below, "_B")] {
                    into.extend(holes.into_iter().map(|hole| Part {
                        name: Some(format!("{}{mark}", site.name)),
                        ..hole
                    }));
                }
                let pins = out.pins.into_iter().map(|(pin, ..)| pin);
                made.extend(out.dowels.into_iter().chain(pins).map(|dowel| {
                    let mut transform = dowel.transform;
                    transform.rows[3] = [0.0; 3];
                    let named = Part {
                        name: Some(site.name.clone()),
                        transform,
                        ..dowel
                    };
                    (number, named)
                }));
            }
            self.made.extend(made);
        }
        self.done += 1;
        (self.watch.progress)(self.done, self.plan.parts.len().saturating_sub(1));
        let (mut under, mut over) = (hi, lo);
        under[axis] = middle;
        over[axis] = middle;
        let [above, below] = halves;
        self.cut(below, lo, under) && self.cut(above, over, hi)
    }
}

/// The corners of a plan's mesh, to be found by where they are.
struct Corners {
    cells: FxHashMap<[i32; 3], Vec<u32>>,
    mesh: Mesh,
}

impl Corners {
    /// Wide enough that a corner is seldom near the side of its cell.
    const CELL: f64 = 0.05;

    fn of(mesh: Mesh) -> Self {
        let mut cells: FxHashMap<[i32; 3], Vec<u32>> = FxHashMap::default();
        for (at, v) in mesh.vertices.iter().enumerate() {
            let cell = v.map(|x| (f64::from(x) / Self::CELL).floor() as i32);
            cells.entry(cell).or_default().push(at as u32);
        }
        Self { cells, mesh }
    }

    /// The nearest within [`SAME_CORNER`].
    fn at(&self, p: [f64; 3]) -> Option<usize> {
        let ends =
            p.map(|x| [x - SAME_CORNER, x + SAME_CORNER].map(|x| (x / Self::CELL).floor() as i32));
        let mut best: Option<(f64, usize)> = None;
        for x in ends[0][0]..=ends[0][1] {
            for y in ends[1][0]..=ends[1][1] {
                for z in ends[2][0]..=ends[2][1] {
                    for &at in self.cells.get(&[x, y, z]).into_iter().flatten() {
                        let v = self.mesh.vertices[at as usize];
                        let far: f64 = (0..3).map(|a| (f64::from(v[a]) - p[a]).powi(2)).sum();
                        if far <= SAME_CORNER * SAME_CORNER
                            && best.is_none_or(|(least, held)| (far, at as usize) < (least, held))
                        {
                            best = Some((far, at as usize));
                        }
                    }
                }
            }
        }
        best.map(|(_, at)| at)
    }
}

/// A part's box in the scene.
fn box_of(part: &Part, offset: [f64; 3]) -> Box3 {
    let mut out = Box3::default();
    for v in &part.mesh.vertices {
        let p = part.transform.apply(v.map(f64::from));
        out.add(std::array::from_fn(|a| p[a] + offset[a]));
    }
    out
}

impl Run<'_> {
    /// A section's parts as those of each of its pieces (`split_leaf`):
    /// each shell goes to the piece most of its own corners were of, else
    /// to the one it stands in; what is not printed goes with every piece
    /// it touches. A piece that is left out makes nothing.
    fn pieces_of(
        &self,
        parts: Parts,
        section: usize,
        among: &[usize],
        corners: &Corners,
    ) -> Vec<(Option<usize>, Parts)> {
        let discarded = |piece: Option<usize>| piece.is_some_and(|p| self.plan.pieces[p].discarded);
        if let [] | [_] = among {
            let piece = among.first().copied();
            return if discarded(piece) {
                Vec::new()
            } else {
                vec![(piece, parts)]
            };
        }
        // Each piece, the box of what is of it, and the triangles of each part.
        let mut own: Vec<(Option<usize>, Box3, Vec<Vec<u32>>)> = Vec::new();
        for (number, part) in parts.iter().enumerate() {
            if part.kind != PartKind::Normal {
                continue;
            }
            for shell in shells(&part.mesh) {
                let mut bounds = Box3::default();
                let mut votes = vec![0usize; among.len()];
                let stride = (shell.len() * 3 / 64).max(1);
                let its = shell.iter().flat_map(|&t| part.mesh.triangles[t as usize]);
                for (k, v) in its.enumerate() {
                    let p = part
                        .transform
                        .apply(part.mesh.vertices[v as usize].map(f64::from));
                    let p: [f64; 3] = std::array::from_fn(|a| p[a] + self.offset[a]);
                    bounds.add(p);
                    if k % stride == 0
                        && let Some(at) = corners.at(p)
                        && let Some(piece) = self.plan.vertex_piece.get(at).copied().flatten()
                        && let Some(vote) = among.iter().position(|&one| one == piece)
                    {
                        votes[vote] += 1;
                    }
                }
                let most = votes.iter().copied().max().unwrap_or(0);
                let piece = (votes.iter().position(|&count| count == most && most > 0))
                    .map(|at| among[at])
                    .or_else(|| self.plan.piece_at(among, bounds.centre()));
                let at = own
                    .iter()
                    .position(|(one, ..)| *one == piece)
                    .unwrap_or_else(|| {
                        own.push((piece, Box3::default(), vec![Vec::new(); parts.len()]));
                        own.len() - 1
                    });
                own[at].1.join(&bounds);
                own[at].2[number].extend(shell);
            }
        }
        own.sort_by_key(|(piece, ..)| *piece);
        debug_assert!(
            among
                .iter()
                .all(|&p| self.plan.pieces[p].section == section)
        );
        let mut out = Vec::new();
        for (piece, bounds, faces) in own {
            if discarded(piece) {
                continue;
            }
            let mut its = Parts::new();
            for (part, mut faces) in parts.iter().zip(faces) {
                if part.kind != PartKind::Normal {
                    if box_of(part, self.offset).touches(&bounds, TOUCH) {
                        its.push(part.clone());
                    }
                } else if faces.len() == part.mesh.triangles.len() {
                    its.push(part.clone());
                } else if !faces.is_empty() {
                    faces.sort_unstable();
                    its.push(part_of(part, &faces, &self.mixed));
                }
            }
            out.push((piece, its));
        }
        out
    }

    /// The faces of a piece that a plane cut it by, outward.
    fn cut_faces(&self, cell: Cell, bounds: &Box3) -> Vec<[f64; 3]> {
        let mut out = Vec::new();
        for a in 0..3 {
            let mut face = |out_by: f64| {
                let mut normal = [0.0; 3];
                normal[a] = out_by;
                out.push(normal);
            };
            if cell[a] > 0 && bounds.min[a] <= self.positions[a][cell[a] - 1] + TOUCH {
                face(-1.0);
            }
            if cell[a] + 1 < self.plan.counts[a]
                && bounds.max[a] >= self.positions[a][cell[a]] - TOUCH
            {
                face(1.0);
            }
        }
        out
    }
}

/// "6x18": how wide and how long a dowel is as it lies, to a tenth of a mm
/// (`dowel_size_text`).
fn size_text(shape: &Shape) -> String {
    let [low, high] = shape.reach(&Transform::IDENTITY).unwrap_or_default();
    let size: [f64; 3] = std::array::from_fn(|a| high[a] - low[a]);
    let tenth = |x: f64| (x * 10.0).round() / 10.0;
    format!("{}x{}", tenth(size[0].max(size[1])), tenth(size[2]))
}

fn failed(error: edge_split::Error) -> Failure {
    refused(format!("The model could not be split. {error}"))
}

impl Model {
    /// A copy's printed parts as one mesh in the scene: what a split of it
    /// is planned on (`split_object_mesh`).
    pub fn split_mesh(&self, bed: Option<&Bed>, copy: u64) -> Result<Mesh, Failure> {
        let (at, _) = self.copy_at(copy)?;
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.split_mesh(bed, copy);
        }
        let (scene, _) = (self.in_scene(bed, copy))
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        Ok(self.objects[at].shape.printed_mesh(&scene))
    }

    /// Splits a copy's object as `plan` has it, which was made of
    /// [`Model::split_mesh`] with `options`: each piece an object where it
    /// was, or turned to lie on a cut face (`lay_flat`), and the dowels
    /// objects of their own, those alike copies of one. None, and nothing
    /// changed, when it was stopped.
    pub fn split_to_fit(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        plan: &Plan,
        options: &Options,
        lay_flat: bool,
        watch: &SplitWatch<'_>,
    ) -> Result<Option<SplitDone>, Failure> {
        let (at, _) = self.copy_at(copy)?;
        let copies = self.objects[at].copies.len();
        if copies > 1 {
            return Err(refused(format!(
                "This object has {copies} copies. Split to Fit works on an object with one copy: delete the other copies first."
            )));
        }
        if !plan.valid || plan.planes.is_empty() {
            return Err(refused(
                "The model already fits the printer: there is nothing to split.",
            ));
        }
        self.settle(bed);
        let (scene, _) = (self.in_scene(bed, copy))
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        let held = self.objects[at].clone();
        let base = self.name_of(at);
        let offset = scene.rows[3];
        let turned = linear(&scene);
        let mut run = Run {
            plan,
            dowels: &options.dowels,
            positions: std::array::from_fn(|axis| plan.positions(axis)),
            offset,
            mixed: self.mixed(),
            watch,
            done: 0,
            leaves: Vec::new(),
            made: Vec::new(),
        };
        let whole = (held.shape.parts.iter())
            .filter(|part| part.kind != PartKind::Normal || !part.mesh.triangles.is_empty())
            .map(|part| Part {
                transform: part.transform.then(&turned),
                ..part.clone()
            })
            .collect();
        if !run.cut(whole, [0; 3], plan.counts) {
            return Ok(None);
        }
        let mut leaves = std::mem::take(&mut run.leaves);
        leaves.sort_by_key(|(cell, _)| plan.cell_index(*cell));

        let mut out = SplitDone::default();
        let kept = held
            .kept
            .as_deref()
            .map(ObjectKept::cut_half)
            .unwrap_or_default();
        let object = |name: String, shape: Arc<Shape>, locals: Vec<Transform>| {
            let copies = (locals.into_iter())
                .map(|mut local| {
                    let low = shape.reach(&local).map_or(0.0, |[low, _]| low[2]);
                    local.rows[3][2] -= low;
                    ModelCopy {
                        id: fresh(),
                        reach: shape.reach(&local),
                        local,
                        world: local,
                        printable: held.copies[0].printable,
                    }
                })
                .collect();
            let mut made = ModelObject {
                id: fresh(),
                name,
                filament: held.filament,
                shape,
                copies,
                kept: Some(Arc::new(kept.clone())),
            };
            // Laid out to be printed: on the bed whatever the object's
            // "Auto-Drop".
            made.keep_height(false);
            made
        };

        // The parts.
        let mut corners: Option<Corners> = None;
        let mut objects: Vec<ModelObject> = Vec::new();
        let whole_mesh = || held.shape.printed_mesh(&scene);
        for (cell, parts) in leaves {
            if (watch.stopped)() {
                return Ok(None);
            }
            let section = plan.cell_index(cell);
            let among: Vec<usize> = (0..plan.pieces.len())
                .filter(|&piece| plan.pieces[piece].section == section)
                .collect();
            let corners = corners.get_or_insert_with(|| {
                // Looked for only where a section has several pieces.
                Corners::of(if among.len() > 1 {
                    whole_mesh()
                } else {
                    Mesh::default()
                })
            });
            if among.len() > 1 && corners.mesh.vertices.is_empty() {
                *corners = Corners::of(whole_mesh());
            }
            for (piece, mut parts) in run.pieces_of(parts, section, &among, corners) {
                let planned = piece.map(|piece| &plan.pieces[piece]);
                let suffix = planned.map_or(&plan.parts[section].name, |piece| &piece.name);
                let name = match (base.is_empty(), suffix.is_empty()) {
                    (_, true) => base.clone(),
                    (true, _) => suffix.clone(),
                    _ => format!("{base} {suffix}"),
                };
                let mut world = Mesh::default();
                let (mut open, mut count) = (0, 0);
                for part in parts.iter().filter(|part| part.kind == PartKind::Normal) {
                    world.append(&part.mesh, &part.transform);
                    open += open_edges(&part.mesh);
                    count += shells(&part.mesh).len();
                }
                let template = (parts.iter())
                    .find(|part| part.kind == PartKind::Normal)
                    .cloned();
                for &label in planned.map_or(&[][..], |piece| &piece.labels) {
                    let label = &plan.labels[label];
                    let (Some(mut mesh), Some(template)) =
                        (edge_split::label_mesh(label).map_err(failed)?, &template)
                    else {
                        continue;
                    };
                    for v in &mut mesh.vertices {
                        *v = std::array::from_fn(|a| (f64::from(v[a]) - offset[a]) as f32);
                    }
                    out.labels += 1;
                    parts.push(Part {
                        name: Some(format!("Label {}", label.text)),
                        kind: PartKind::Negative,
                        mesh: Arc::new(mesh),
                        paint: None,
                        seam: None,
                        transform: Transform::IDENTITY,
                        decoration: false,
                        text: None,
                        svg: None,
                        kept: None,
                        ..template.clone()
                    });
                }
                let mut turn = Transform::IDENTITY;
                let mut laid = false;
                if let Some(planned) = planned.filter(|_| lay_flat) {
                    let faces = run.cut_faces(cell, &planned.bounds);
                    let usable = plan.usable.valid.then_some(plan.usable.size);
                    if !faces.is_empty()
                        && let Some(best) = edge_split::lay_flat(&world, &faces, usable).turn
                    {
                        turn = best;
                        laid = true;
                    }
                }
                out.labels_on_bed += (planned.iter())
                    .flat_map(|piece| &piece.labels)
                    .filter(|&&label| turn.apply(plan.labels[label].normal)[2] < -0.999)
                    .count();

                if count > 1 {
                    out.warnings.push(Warning::LoosePieces { piece, count });
                }
                if open > 0 {
                    let count = open as usize;
                    out.warnings.push(Warning::OpenEdges { piece, count });
                }
                let volume = world.signed_volume().abs();
                if volume < options.small_volume {
                    out.warnings.push(Warning::SmallPart { piece, volume });
                } else {
                    // As it will stand; as it was, only when no cut face
                    // would give it a base either.
                    let mut stands = Mesh::default();
                    stands.append(&world, &turn);
                    let area = edge_split::contact_area(&stands).map_err(failed)?;
                    let could = !laid
                        && planned.is_some_and(|piece| piece.best_contact >= LEAST_CONTACT_AREA);
                    if area < LEAST_CONTACT_AREA && !could {
                        out.warnings.push(Warning::NoFlatFace { piece, area });
                    }
                }
                let at = held.copies[0].local.rows[3];
                let made = object(
                    name,
                    Shape::new(parts),
                    vec![turn.then(&Transform::translation(at))],
                );
                out.parts.push(SplitPart {
                    object: made.id,
                    copy: made.copies[0].id,
                    section,
                    piece,
                    loose: planned.is_some_and(|piece| piece.index > 0),
                    laid,
                });
                objects.push(made);
            }
        }
        if objects.is_empty() {
            return Err(refused(
                "Split to Fit made no parts. The object is unchanged.",
            ));
        }
        let gone = plan.pieces.iter().filter(|piece| piece.discarded);
        let (count, volume) = gone.fold((0, 0.0), |(count, sum), piece| {
            (count + 1, sum + piece.volume)
        });
        if count > 0 {
            out.warnings
                .push(Warning::DiscardedPieces { count, volume });
        }

        // The dowels, those alike copies of one object, each where it was.
        run.made.sort_by_key(|(site, _)| *site);
        let mut alike: Vec<([i64; 2], Part, Vec<usize>)> = Vec::new();
        for (site, part) in std::mem::take(&mut run.made) {
            let own = &plan.sites[site];
            let size = [own.diameter, own.half_length].map(|x| (x * 1e6).round() as i64);
            match alike.iter_mut().find(|(one, ..)| *one == size) {
                Some((.., sites)) => sites.push(site),
                None => alike.push((size, part, vec![site])),
            }
        }
        let word = match options.dowels.kind {
            DowelKind::Dowel => "Dowel",
            DowelKind::Pin => "Pin",
        };
        for (_, part, sites) in alike {
            let shape = Shape::new(vec![part]);
            let name = match sites.as_slice() {
                [one] => format!("{base}-{word}-{}", plan.sites[*one].name),
                _ => format!("{base}-{word} {}", size_text(&shape)),
            };
            let plate = held.copies[0].local.rows[3];
            let stands = (sites.iter())
                .map(|&site| {
                    let at = plan.sites[site].at;
                    Transform::translation(std::array::from_fn(|a| at[a] - offset[a] + plate[a]))
                })
                .collect();
            let made = object(name, shape, stands);
            out.dowels.extend(made.copies.iter().map(|copy| copy.id));
            objects.push(made);
        }

        // One linked cut with dowels, or where the object was of one
        // already: then its others learn how many there are now.
        let was = held.kept.as_deref().and_then(ObjectKept::cut_id);
        let linked = match was {
            Some(was) => Some(CutId {
                check_sum: was.check_sum + objects.len() as u64 - 1,
                connectors: was.connectors + out.dowels.len() as u64,
                ..was
            }),
            None => (!out.dowels.is_empty()).then(|| CutId {
                id: fresh(),
                check_sum: objects.len() as u64,
                connectors: out.dowels.len() as u64,
            }),
        };
        if let Some(linked) = linked {
            for object in &mut self.objects {
                if let Some(kept) = &object.kept
                    && kept.cut_id().is_some_and(|own| own.id == linked.id)
                {
                    object.kept = Some(Arc::new(kept.with_cut_id(Some(linked))));
                }
            }
            for object in &mut objects {
                let kept = object.kept.as_deref().cloned().unwrap_or_default();
                object.kept = Some(Arc::new(kept.with_cut_id(Some(linked))));
            }
        }

        let new: Vec<u64> = (objects.iter())
            .flat_map(|object| object.copies.iter().map(|copy| copy.id))
            .collect();
        self.objects.splice(at..=at, objects);
        for plate in &mut self.plates {
            if let Some(place) = plate.order.iter().position(|one| *one == copy) {
                plate.order.splice(place..=place, new.iter().copied());
            }
        }
        for copy in new {
            let plate = self.plate_of(copy);
            if let Some((object, place)) = self.find(copy) {
                let local = self.objects[object].copies[place].local;
                self.stand((object, place), plate, local);
            }
            if let Some((scene, _)) = self.in_scene(bed, copy) {
                self.stand_in_scene(bed, copy, scene);
            }
        }
        Ok(Some(out))
    }

    /// Lays out what a split made: the main parts on the plates there are
    /// and new ones, the loose ones with them or on plates of their own,
    /// the dowels on plates of theirs (`SplitArrangeChain`,
    /// `split_arrange_step`).
    pub fn arrange_split(
        &mut self,
        bed: &Bed,
        settings: Option<&Settings>,
        options: &ArrangeOptions,
        done: &SplitDone,
        loose_apart: bool,
    ) -> Result<SplitArranged, Failure> {
        let mut groups: [Vec<u64>; 3] = Default::default();
        for part in &done.parts {
            groups[usize::from(loose_apart && part.loose)].push(part.copy);
        }
        groups[2].clone_from(&done.dowels);

        // All off the plates, in a row beside the first: only what is there
        // is laid out, and what no plate takes stays there.
        self.settle(Some(bed));
        let waiting: Vec<u64> = groups.iter().flatten().copied().collect();
        let mut next = self.set_aside(bed, &waiting, None);

        let mut unplaced = Vec::new();
        let mut out = SplitArranged::default();
        for (number, group) in groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.is_empty())
        {
            // The plates in use are shut to the later groups while they are
            // laid out.
            let shut: Vec<(u32, _)> = (self.plates.iter())
                .filter(|plate| number > 0 && !plate.order.is_empty())
                .map(|plate| (plate.id, plate.kept.clone()))
                .collect();
            for (plate, _) in &shut {
                self.lock_plate(*plate, true)?;
            }
            let laid = self.arrange_with(Some(bed), settings, options, ArrangeScope::Copies(group));
            for (plate, kept) in shut {
                if let Some(at) = self.plate_index(plate) {
                    self.plates[at].kept = kept;
                }
            }
            laid?;
            // The arranger leaves what it has no place for where the next
            // plate would be, and the next group may well add that plate.
            let left: Vec<u64> = (group.iter().copied())
                .filter(|copy| self.plate_of(*copy).is_none())
                .collect();
            next = self.set_aside(bed, &left, Some(next));
            unplaced.extend(left);
        }
        self.set_aside(bed, &unplaced, None);
        for (number, group) in groups.iter().enumerate() {
            for copy in group {
                match self.plate_of(*copy) {
                    Some(plate) => out.plates[number].push(self.plates[plate].id),
                    None => {
                        let name = self.find(*copy).map(|(object, _)| self.name_of(object));
                        out.unplaced.extend(name);
                    }
                }
            }
            out.plates[number].sort_unstable();
            out.plates[number].dedup();
            out.shares[number] = (out.plates[..number].iter().flatten())
                .any(|plate| out.plates[number].contains(plate));
        }
        out.unplaced.sort_unstable();
        out.unplaced.dedup();
        Ok(out)
    }

    /// Stands copies in a row to the left of the plates, off them all: from
    /// `from` on, or from the first plate's side. Returns where the row ends.
    fn set_aside(&mut self, bed: &Bed, copies: &[u64], from: Option<f64>) -> f64 {
        let [left, front, ..] = bed.at(bed.origin(0, self.plates.len()));
        let mut next = from.unwrap_or(left - 20.0);
        for copy in copies.iter().copied() {
            let Some((object, place)) = self.find(copy) else {
                continue;
            };
            let mut local = self.objects[object].copies[place].local;
            if let Some([low, high]) = self.objects[object].shape.reach(&local) {
                local.rows[3][0] += next - high[0];
                local.rows[3][1] += front - low[1];
                next -= high[0] - low[0] + 20.0;
            }
            self.assign(copy, None);
            self.stand((object, place), None, local);
        }
        next
    }
}
