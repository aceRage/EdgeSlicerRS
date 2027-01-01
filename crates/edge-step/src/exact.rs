//! The solids of a STEP file again, for a mesh that was made of them: which
//! of the file's it is, whether it still is that one, and what of the file
//! says it (STEPExport.cpp `find_source_brep`, `mesh_matches_shape`).
//!
//! A mesh is a solid's as long as every corner of the solid is one of the
//! mesh, every point of the mesh lies on the solid, every triangle near it,
//! both are closed, hang together alike and hold as much. Where one of these
//! fails, or what the file says is not wholly known here, there is no exact
//! solid: a wrong one is worse than none.
//!
//! **Differs**: the reference asks for no corner and not how the two hang
//! together, so it takes a part with a small hole filled for the source's.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use edge_mesh::raycast::Tree;
use edge_mesh::{Mesh, Transform};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::math::{P2, P3, Placement, add, cross, distance, dot, length, sub, times, unit};
use crate::part21::{Data, Value};
use crate::shape::{Edge, Face, Kind, Loop, Reader, Shape, Units};
use crate::solid::Cut;
use crate::surface::Surface;
use crate::write::passed::{Kept, kept};
use crate::{Fineness, StepError, StepFile};

/// A STEP file that parts were made of, with what it says of its solids.
pub struct Source {
    file: StepFile,
    data: Data,
    bodies: Vec<Body>,
    /// How exact each solid is by the file, in millimetres.
    precise: FxHashMap<u64, f64>,
}

/// What may have become a part: a body of the file, or one solid of it.
struct Body {
    name: String,
    solids: Vec<(usize, Placement)>,
    look: OnceLock<Result<Look, &'static str>>,
}

/// A body cut finely, to measure a mesh by.
struct Look {
    surface: Tree,
    /// Each face's own surface, with what brings a point to it, and the face
    /// of each triangle.
    faces: Vec<(Arc<Surface>, Placement)>,
    of_triangles: Vec<u32>,
    /// How far the edges of its faces are off their surfaces.
    slack: f64,
    points: Vec<P3>,
    form: Form,
    /// What of the file each solid is.
    kept: Vec<Vec<Kept>>,
}

/// How a mesh hangs together and what it holds.
struct Form {
    closed: bool,
    /// Vertices and triangles less edges, where no edge is one of more than
    /// two triangles: how many pieces and holes there are.
    euler: Option<i64>,
    volume: f64,
    area: f64,
}

/// A mesh's solids in its source, and how far the mesh was moved from there.
#[derive(Clone, Copy)]
pub struct Found<'a> {
    source: &'a Source,
    body: &'a Body,
    offset: P3,
}

/// Solids of a source, each where it is to go.
#[derive(Clone)]
pub struct Exact<'a> {
    pub(crate) data: &'a Data,
    pub(crate) units: Units,
    /// The coarsest the source has for them, in millimetres.
    pub(crate) precise: Option<f64>,
    pub(crate) solids: Vec<(&'a [Kept], Placement)>,
    pub(crate) faces: usize,
}

impl std::fmt::Debug for Exact<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} exact solids", self.solids.len())
    }
}

/// The largest deflection parts are made with in the import dialog, and more
/// than a triangle made so is off: one beyond that does not stand for what is
/// under it.
const MOST_LINEAR: f64 = 0.1;
const MOST_SAG: f64 = 0.25;
/// How far the edges of a sound file are off its surfaces at most, in mm.
const MOST_SLACK: f64 = 0.02;
/// How far a turn may be off a right one, as a project writes it in few
/// digits.
const SQUARE: f64 = 1e-5;

const UNSOUND: &str = "its source is not a sound solid";
const MISREAD: &str = "other programs may read its source differently";
const OFF: &str = "the part's mesh is no longer on the surface of its source";
const CHANGED: &str = "the part or its source STEP file was changed since";

impl Source {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StepError> {
        Self::parse(&std::fs::read(path)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, StepError> {
        let data = crate::part21::read(bytes)?;
        let file = StepFile::of(&data)?;
        let body = |name: String, solids: Vec<(usize, Placement)>| Body {
            name,
            solids,
            look: OnceLock::new(),
        };
        let mut bodies: Vec<Body> = (file.bodies.iter())
            .map(|held| body(held.name.clone(), held.solids.clone()))
            .collect();
        for held in file.bodies.iter().filter(|held| held.solids.len() > 1) {
            let solid = |(at, _): &&(usize, Placement)| file.solids[*at].kind() == Kind::Solid;
            for (k, one) in held.solids.iter().filter(solid).enumerate() {
                bodies.push(body(format!("{}-SOLID-{}", held.name, k + 1), vec![*one]));
            }
        }
        let wanted: FxHashSet<u64> = file.solids.iter().map(|s| s.shape().id).collect();
        let precise = precisions(&data, &wanted);
        Ok(Self {
            file,
            data,
            bodies,
            precise,
        })
    }

    /// The solids a mesh was made of, or in a few words why there are none.
    /// `offset` takes the mesh to where the file has it.
    pub fn find(
        &self,
        name: &str,
        mesh: &Mesh,
        offset: P3,
        stop: &AtomicBool,
    ) -> Result<Found<'_>, &'static str> {
        if mesh.triangles.is_empty() {
            return Err("the part has no mesh");
        }
        let given = Given::new(mesh);
        let (own, others): (Vec<&Body>, Vec<&Body>) =
            self.bodies.iter().partition(|body| body.name == name);
        let mut why = None;
        for body in own.iter().chain(&others) {
            if given.has_corners(self, body, offset) {
                match given.is_still(self, body, offset, stop) {
                    Ok(()) => return Ok(self.found(body, offset)),
                    Err(reason) => why = why.or(Some(reason)),
                }
            }
        }
        // One that was put somewhere else since, as a part loaded into an
        // object is.
        let alike = if self.bodies.len() == 1 {
            &others
        } else {
            &own
        };
        for body in own.iter().chain(alike) {
            if let Some(moved) = given.moved(self, body, stop)
                && given.is_still(self, body, moved, stop).is_ok()
            {
                return Ok(self.found(body, moved));
            }
        }
        Err(why.unwrap_or(if own.is_empty() {
            "no solid of the source STEP file matches the part"
        } else {
            CHANGED
        }))
    }

    fn found<'a>(&'a self, body: &'a Body, offset: P3) -> Found<'a> {
        Found {
            source: self,
            body,
            offset,
        }
    }

    /// The corners of a body: where its edges end.
    fn corners(&self, body: &Body) -> Vec<P3> {
        let mut corners = Vec::new();
        for &(at, place) in &body.solids {
            let shape = self.file.solids[at].shape();
            let mut seen = vec![false; shape.points.len()];
            for face in shape.shells.iter().flat_map(|shell| &shell.faces) {
                for bound in &face.loops {
                    let Loop::Edges(uses) = bound else { continue };
                    for end in uses.iter().flat_map(|used| shape.edges[used.edge].ends) {
                        if !std::mem::replace(&mut seen[end], true) {
                            corners.push(place.apply(shape.points[end]));
                        }
                    }
                }
            }
        }
        corners
    }

    fn look<'a>(&self, body: &'a Body, stop: &AtomicBool) -> Result<&'a Look, &'static str> {
        (body.look.get_or_init(|| self.looked(body, stop)).as_ref()).map_err(|why| *why)
    }

    fn looked(&self, body: &Body, stop: &AtomicBool) -> Result<Look, &'static str> {
        let solids = || body.solids.iter().map(|&(at, _)| &self.file.solids[at]);
        if solids().any(|solid| solid.kind() != Kind::Solid) {
            return Err("its source is an open surface, not a solid");
        }
        if solids().any(|solid| solid.shape().ready.is_some()) {
            return Err("its source has triangles, no exact surfaces");
        }
        if !body.solids.iter().all(|(_, place)| is_rigid(place)) {
            return Err("its source is mirrored or scaled within the file");
        }
        // Open CASCADE, which most programs read with, loses the normal in a
        // pole as soon as the surface is not where the file has it.
        let beside_pole = |surface: &Surface| matches!(surface, Surface::Offset { base, .. } if !base.poles().is_empty());
        let mut faces = solids().flat_map(|solid| &solid.shape().shells);
        if faces.any(|shell| shell.faces.iter().any(|face| beside_pole(&face.surface))) {
            return Err(MISREAD);
        }
        let units = solids().map(|solid| solid.shape().units);
        if units
            .clone()
            .any(|units| units != solids().next().unwrap().shape().units)
        {
            return Err("its source is in more than one unit");
        }
        let kept = solids()
            .map(|solid| kept(&self.data, solid.shape().id))
            .collect::<Result<Vec<_>, _>>()?;
        let across = across(self.corners(body).into_iter());
        // Something far out of all proportion would be cut for minutes.
        let reach = solids().map(|solid| {
            let shape = solid.shape();
            let faces = shape.shells.iter().flat_map(|shell| &shell.faces);
            let edges = shape.edges.iter().flat_map(|edge| along(shape, edge));
            self::across(edges.chain(faces.flat_map(|face| face.surface.samples())))
        });
        let reach = reach.fold(0.0, f64::max);
        let fine = Fineness {
            linear: (across * 5e-4).clamp(0.002, 0.02).max(reach * 1e-5),
            angular: 0.2,
        };
        let cut = solids()
            .map(|solid| solid.cut(fine, stop))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "its source cannot be measured")?;
        // A surface that closes on itself is cut open along a line of its own,
        // which is where others take its parameters to begin and end.
        let seams = solids().all(|solid| {
            let shape = solid.shape();
            let mut faces = shape.shells.iter().flat_map(|shell| &shell.faces);
            faces.all(|face| seams_fit(shape, face))
        });
        if !seams {
            return Err(MISREAD);
        }
        // What this reader puts right another one may not.
        if cut.iter().any(|cut| cut.turned || !cut.notes.is_empty()) {
            return Err(UNSOUND);
        }
        for (solid, cut) in solids().zip(&cut) {
            let shape = solid.shape();
            let faces = shape.shells.iter().flat_map(|shell| &shell.faces);
            let mut from = 0;
            for (face, count) in faces.zip(&cut.of_faces) {
                let own = &cut.triangles[from..from + count];
                from += count;
                if !has_a_side(shape, face, cut, own) {
                    return Err(MISREAD);
                }
            }
        }
        let places = body.solids.iter().enumerate();
        let places: Vec<(usize, Placement)> = places.map(|(k, &(_, place))| (k, place)).collect();
        let mesh = crate::part(&cut, String::new(), &places).ok_or("its source is empty")?;
        let form = Form::of(&mesh.mesh);
        if !form.closed || form.volume <= 0.0 {
            return Err("its source is not a closed solid");
        }
        let (faces, of_triangles) = self.faces(body, &cut).ok_or(UNSOUND)?;
        if of_triangles.len() != mesh.mesh.triangles.len() {
            return Err(UNSOUND);
        }
        let mut look = Look {
            surface: Tree::new(&mesh.mesh),
            faces,
            of_triangles,
            slack: 0.0,
            points: (mesh.mesh.vertices.iter())
                .map(|p| p.map(f64::from))
                .collect(),
            form,
            kept,
        };
        // An edge that lies beside the surfaces it is to join is cut here as
        // it is given; another program may take the surface's side.
        look.slack = look.most_off(self, body);
        if look.slack > MOST_SLACK {
            return Err(UNSOUND);
        }
        Ok(look)
    }
}

impl Source {
    /// The faces of a body, and which of them each triangle of its mesh is
    /// of ([`crate::part`]).
    #[allow(clippy::type_complexity)]
    fn faces(
        &self,
        body: &Body,
        cut: &[Cut],
    ) -> Option<(Vec<(Arc<Surface>, Placement)>, Vec<u32>)> {
        let (mut faces, mut of) = (Vec::new(), Vec::new());
        for (&(at, place), cut) in body.solids.iter().zip(cut) {
            let back = place.inverse()?;
            let shape = self.file.solids[at].shape();
            let mut triangles = cut.triangles.iter();
            let own = shape.shells.iter().flat_map(|shell| &shell.faces);
            for (face, count) in own.zip(&cut.of_faces) {
                for triangle in triangles.by_ref().take(*count) {
                    let [a, b, c] =
                        triangle.map(|k| (place.apply(cut.points[k as usize])).map(|c| c as f32));
                    // Those that come to nothing are not in the mesh.
                    if a != b && b != c && c != a {
                        of.push(faces.len() as u32);
                    }
                }
                faces.push((face.surface.clone(), back));
            }
        }
        Some((faces, of))
    }
}

impl Look {
    /// How far a point is off a face's surface; looked for further only when
    /// that is more than `enough`.
    fn off_face(&self, face: u32, point: P3, enough: f64) -> f64 {
        let (surface, back) = &self.faces[face as usize];
        let point = back.apply(point);
        let mut off = surface.place(point, None).1;
        let domain = surface.domain();
        if off <= enough || !matches!(**surface, Surface::Spline(_) | Surface::Offset { .. }) {
            return off;
        }
        // The search stays in a pole it was started in.
        const ALONG: i32 = 7;
        for k in 0..ALONG * ALONG {
            let start = [(0, k % ALONG), (1, k / ALONG)].map(|(axis, k)| {
                let (from, to) = domain[axis];
                from + (to - from) * (f64::from(k) + 0.5) / f64::from(ALONG)
            });
            if start.iter().all(|at| at.is_finite()) {
                off = off.min(surface.place(point, Some(start)).1);
            }
            if off <= enough {
                break;
            }
        }
        off
    }

    /// Where two surfaces meet a file has a curve, which lies on both only
    /// as exactly as the file was made: how far the edges of the faces are
    /// off them.
    fn most_off(&self, source: &Source, body: &Body) -> f64 {
        let shapes = body.solids.iter().map(|&(at, place)| {
            let shape = source.file.solids[at].shape();
            (shape, place)
        });
        let faces = shapes.flat_map(|(shape, place)| {
            let faces = shape.shells.iter().flat_map(|shell| &shell.faces);
            faces.map(move |face| (shape, place, face))
        });
        let faces: Vec<_> = (0u32..).zip(faces).collect();
        (faces.par_iter())
            .flat_map_iter(|&(at, (shape, place, face))| {
                let edges = crate::solid::edges_of(face).map(move |edge| &shape.edges[edge]);
                edges.flat_map(move |edge| {
                    along(shape, edge).map(move |point| (at, place.apply(point)))
                })
            })
            .map(|(face, point)| self.off_face(face, point, 1e-4))
            .reduce(|| 0.0, f64::max)
    }
}

impl<'a> Found<'a> {
    /// The solids where `place` puts the mesh they are of; nothing when it
    /// does more than turn and move it.
    pub fn at(&self, place: &Transform) -> Option<Exact<'a>> {
        let [x, y, z, offset] = place.rows;
        let place = Placement {
            columns: [x, y, z],
            offset,
        };
        let place = place.after(&Placement {
            offset: times(self.offset, -1.0),
            ..Placement::HOME
        });
        let place = square(&place)?;
        let Some(Ok(look)) = self.body.look.get() else {
            return None;
        };
        let solids = &self.source.file.solids;
        let shapes = || self.body.solids.iter().map(|&(at, _)| solids[at].shape());
        Some(Exact {
            data: &self.source.data,
            units: shapes().next()?.units,
            precise: (shapes().filter_map(|shape| self.source.precise.get(&shape.id).copied()))
                .reduce(f64::max),
            solids: (look.kept.iter().zip(&self.body.solids))
                .map(|(kept, (_, within))| Some((&kept[..], square(&place.after(within))?)))
                .collect::<Option<_>>()?,
            faces: (shapes().flat_map(|shape| &shape.shells))
                .map(|shell| shell.faces.len())
                .sum(),
        })
    }
}

/// Points all along an edge.
fn along(shape: &Shape, edge: &Edge) -> impl Iterator<Item = P3> {
    const ALONG: u32 = 24;
    let ([from, to], [a, b]) = (edge.span, edge.ends.map(|end| shape.points[end]));
    (0..=ALONG).map(move |k| {
        let part = f64::from(k) / f64::from(ALONG);
        match &edge.curve {
            Some(curve) => curve.at(from + (to - from) * part).0,
            None => add(a, times(sub(b, a), part)),
        }
    })
}

/// How far apart the corners of the box around points are.
fn across(points: impl Iterator<Item = P3>) -> f64 {
    let (mut low, mut high) = ([f64::MAX; 3], [f64::MIN; 3]);
    for point in points {
        for k in 0..3 {
            low[k] = low[k].min(point[k]);
            high[k] = high[k].max(point[k]);
        }
    }
    if low[0] > high[0] {
        0.0
    } else {
        distance(low, high)
    }
}

/// The parameters of an edge on a surface.
fn drawn(shape: &Shape, edge: &Edge, surface: &Surface) -> Vec<P2> {
    let mut hint = None;
    along(shape, edge)
        .map(|point| {
            let (at, _) = surface.place(point, hint);
            hint = Some(at);
            at
        })
        .collect()
}

/// Whether a line on a surface keeps one parameter at a value, but for whole
/// periods.
fn stays(surface: &Surface, line: &[P2], axis: usize, value: f64) -> bool {
    let period = surface.periods()[axis];
    line.iter().all(|&[u, v]| {
        let off = [u, v][axis] - value;
        let off = period.map_or(off, |period| off - period * (off / period).round());
        let (_, du, dv) = surface.at(u, v);
        off.abs() * length([du, dv][axis]) < MOST_SLACK
    })
}

/// Whether every edge that has one face on both sides is a line of the face's
/// surface along which that closes: of one parameter that comes round, and at
/// its first and last value where it has such.
fn seams_fit(shape: &Shape, face: &Face) -> bool {
    let surface = &*face.surface;
    let (periods, domain) = (surface.periods(), surface.domain());
    let ends = match surface {
        Surface::Spline(_) | Surface::Offset { .. } => [true, true],
        Surface::Extrusion { .. } => [true, false],
        Surface::Revolution { .. } => [false, true],
        _ => [false, false],
    };
    seams(face).iter().all(|&edge| {
        let line = drawn(shape, &shape.edges[edge], surface);
        let middle = line[line.len() / 2];
        (0..2).any(|axis| {
            let first = if ends[axis] {
                domain[axis].0
            } else {
                middle[axis]
            };
            periods[axis].is_some() && stays(surface, &line, axis, first)
        })
    })
}

/// The edges a face has on both of their sides.
fn seams(face: &Face) -> Vec<usize> {
    let mut edges: Vec<usize> = crate::solid::edges_of(face).collect();
    edges.sort_unstable();
    (edges.windows(2).filter(|two| two[0] == two[1]))
        .map(|two| two[0])
        .collect()
}

/// Whether others find the side of its edges that a face is on. Open CASCADE
/// takes the smaller side, or a part of it, where a face has a pole inside
/// that none of its edges names and an edge that does not run around that,
/// and where a ring is whole but for a hole.
fn has_a_side(shape: &Shape, face: &Face, cut: &Cut, triangles: &[[u32; 3]]) -> bool {
    let surface = &*face.surface;
    let mut edges: Vec<usize> = crate::solid::edges_of(face).collect();
    if edges.is_empty() {
        return true;
    }
    edges.sort_unstable();
    edges.dedup();
    let near = |a: P3, b: P3| distance(a, b) < 1e-4;
    for pole in surface.poles() {
        let named = (edges.iter())
            .flat_map(|&edge| shape.edges[edge].ends)
            .any(|end| near(shape.points[end], pole.point));
        let inside = || {
            (triangles.as_flattened().iter()).any(|&at| near(cut.points[at as usize], pole.point))
        };
        let around = |&edge: &usize| {
            let line = drawn(shape, &shape.edges[edge], surface);
            stays(surface, &line, pole.fixed, line[0][pole.fixed])
        };
        if !named && inside() && !edges.iter().all(around) {
            return false;
        }
    }
    if !surface.periods().iter().all(Option::is_some) || !seams(face).is_empty() {
        return true;
    }
    // By Euler: corners less sides and triangles, with the rims, is 2 but
    // for the hole of a ring.
    let mut corners = triangles.as_flattened().to_vec();
    corners.sort_unstable();
    corners.dedup();
    let mut sides: Vec<[u32; 2]> = (triangles.iter())
        .flat_map(|&[a, b, c]| [[a, b], [b, c], [c, a]])
        .map(|[a, b]| [a.min(b), a.max(b)])
        .collect();
    sides.sort_unstable();
    sides.dedup();
    corners.len() + triangles.len() + face.loops.len() == sides.len() + 2
}

fn is_rigid(place: &Placement) -> bool {
    let [x, y, z] = place.columns;
    place.determinant() > 0.0
        && [x, y, z]
            .iter()
            .all(|&axis| (dot(axis, axis) - 1.0).abs() < SQUARE)
        && [(x, y), (y, z), (z, x)]
            .iter()
            .all(|&(a, b)| dot(a, b).abs() < SQUARE)
        && place.offset.iter().all(|v| v.abs() < 1e9)
}

/// A placement that turns and moves, with its axes made exactly square.
fn square(place: &Placement) -> Option<Placement> {
    if !is_rigid(place) {
        return None;
    }
    if place.columns == Placement::HOME.columns {
        return Some(*place);
    }
    let x = unit(place.columns[0])?;
    let z = unit(cross(x, place.columns[1]))?;
    Some(Placement {
        columns: [x, cross(z, x), z],
        offset: place.offset,
    })
}

impl Form {
    fn of(mesh: &Mesh) -> Form {
        let mut sides: FxHashMap<[u32; 2], [u32; 2]> = FxHashMap::default();
        let mut used = vec![false; mesh.vertices.len()];
        let mut area = 0.0;
        for &[a, b, c] in &mesh.triangles {
            for [from, to] in [[a, b], [b, c], [c, a]] {
                let held = sides.entry([from.min(to), from.max(to)]).or_default();
                held[usize::from(from > to)] += 1;
                used[from as usize] = true;
            }
            let [a, b, c] = [a, b, c].map(|k| mesh.vertices[k as usize].map(f64::from));
            area += 0.5 * length(cross(sub(b, a), sub(c, a)));
        }
        let corners = used.iter().filter(|used| **used).count();
        let plain = sides.values().all(|held| *held == [1, 1]);
        Form {
            closed: sides.values().all(|[up, down]| up == down),
            euler: (plain)
                .then(|| corners as i64 + mesh.triangles.len() as i64 - sides.len() as i64),
            volume: mesh.signed_volume(),
            area,
        }
    }
}

/// The mesh of a part that may be a source's.
struct Given<'a> {
    mesh: &'a Mesh,
    points: Vec<P3>,
    /// The points by cells as wide as `near`.
    cells: FxHashMap<[i64; 3], Vec<u32>>,
    near: f64,
    form: OnceLock<Form>,
}

impl<'a> Given<'a> {
    fn new(mesh: &'a Mesh) -> Self {
        let points: Vec<P3> = mesh.vertices.iter().map(|p| p.map(f64::from)).collect();
        let reach = (points.iter().flatten()).fold(0.0f64, |most, c| most.max(c.abs()));
        // What the single precision of a mesh may lose, twice over.
        let near = 2e-4 + 2e-6 * reach;
        let mut cells: FxHashMap<[i64; 3], Vec<u32>> = FxHashMap::default();
        for (at, point) in points.iter().enumerate() {
            let cell = point.map(|c| (c / near).floor() as i64);
            cells.entry(cell).or_default().push(at as u32);
        }
        Self {
            mesh,
            points,
            cells,
            near,
            form: OnceLock::new(),
        }
    }

    fn has(&self, point: P3) -> bool {
        let own = point.map(|c| (c / self.near).floor() as i64);
        (0..27).any(|k| {
            let cell = [
                own[0] + k % 3 - 1,
                own[1] + k / 3 % 3 - 1,
                own[2] + k / 9 - 1,
            ];
            (self.cells.get(&cell).into_iter().flatten())
                .any(|&at| distance(self.points[at as usize], point) <= self.near)
        })
    }

    /// Whether each corner of a body is one of the mesh.
    fn has_corners(&self, source: &Source, body: &Body, offset: P3) -> bool {
        (source.corners(body).iter()).all(|&corner| self.has(sub(corner, offset)))
    }

    /// Where a body's corners fit the mesh though it was moved.
    fn moved(&self, source: &Source, body: &Body, stop: &AtomicBool) -> Option<P3> {
        let look = source.look(body, stop).ok()?;
        let (low, high) = look.surface.bounds()?;
        let (from, to) = self.mesh.bounds()?;
        let middle = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|k| 0.5 * f64::from(a[k] + b[k]));
        // By the boxes, which the deflection leaves a little uncertain.
        let about = sub(middle(low, high), middle(from, to));
        let corners = source.corners(body);
        let first = sub(*corners.first()?, about);
        (self.points.iter())
            .filter(|&&point| distance(point, first) < 2.0 * MOST_SAG)
            .map(|&point| sub(corners[0], point))
            .find(|&offset| corners.iter().all(|&corner| self.has(sub(corner, offset))))
    }

    /// Whether the mesh, moved by `offset`, is still that body.
    fn is_still(
        &self,
        source: &Source,
        body: &Body,
        offset: P3,
        stop: &AtomicBool,
    ) -> Result<(), &'static str> {
        let look = source.look(body, stop)?;
        let form = self.form.get_or_init(|| Form::of(self.mesh));
        if !form.closed {
            return Err("the part's mesh is not closed");
        }
        if let (Some(own), Some(wanted)) = (form.euler, look.form.euler)
            && own != wanted
        {
            return Err(CHANGED);
        }
        let (low, high) = look.surface.bounds().ok_or(CHANGED)?;
        let across = distance(low.map(f64::from), high.map(f64::from));
        let near = (across * 5e-4).clamp(0.002, 0.02) + 0.005 + 1e-5 * across;
        let stopped = || stop.load(Ordering::Relaxed);
        // By the triangles of the source first; by its surfaces after that,
        // for one that is a little wider now.
        let on = (self.points.par_iter()).all(|&point| {
            let point = add(point, offset);
            !stopped()
                && (look.surface.closest_point(point))
                    .is_some_and(|(there, _, _)| distance(there, point) <= near)
        });
        if !on {
            return Err(OFF);
        }
        // How far the middle of each triangle is off, and the triangle of the
        // source it stands for.
        let over = (self.mesh.triangles.par_iter())
            .map(|triangle| {
                if stopped() {
                    return None;
                }
                let [a, b, c] = triangle.map(|k| add(self.points[k as usize], offset));
                let normal = cross(sub(b, a), sub(c, a));
                let longest = [(a, b), (b, c), (c, a)].map(|(p, q)| distance(p, q));
                let longest = longest.into_iter().fold(0.0, f64::max);
                let middle = times(add(add(a, b), c), 1.0 / 3.0);
                let most = near + (0.3 * longest).min(MOST_SAG);
                // One with hardly a width faces anywhere.
                match unit(normal) {
                    Some(way) if length(normal) > 2.0 * near * longest => {
                        let (far, at) = look.surface.closest_facing(middle, way, most)?;
                        // One that closes a hole lies beside the surface,
                        // not above or under it.
                        let corner = look.surface.corners(at)[0];
                        let above = dot(sub(middle, corner), look.surface.normal(at)).abs();
                        (above > 0.5 * far || far <= MOST_LINEAR + near).then_some((far, Some(at)))
                    }
                    _ => (look.surface.closest_point(middle))
                        .map(|(there, _, _)| (distance(there, middle), None))
                        .filter(|(far, _)| *far <= most),
                }
            })
            .collect::<Option<Vec<_>>>();
        let Some(over) = over else {
            return Err("the part's mesh has faces away from its source");
        };
        let sag = over.iter().fold(0.0f64, |most, (far, _)| most.max(*far));
        if !self.is_on_faces(look, offset, &over, self.near, near)
            && !self.is_on_faces(look, offset, &over, self.near + 2.0 * look.slack, near)
        {
            return Err(OFF);
        }
        // And nothing of the source is missing.
        let mesh = Tree::new(self.mesh);
        let whole = (look.points.par_iter()).all(|&point| {
            let point = sub(point, offset);
            !stopped()
                && (mesh.closest_point(point))
                    .is_some_and(|(there, _, _)| distance(there, point) <= near + 2.0 * sag)
        });
        if !whole {
            return Err("the part's mesh is smaller than its source");
        }
        let may = 0.002 * look.form.volume + look.form.area * (sag + near);
        if form.volume <= 0.0 || (form.volume - look.form.volume).abs() > may {
            return Err("the part's volume differs from its source's");
        }
        Ok(())
    }
}

impl Given<'_> {
    /// Whether the corners of each triangle lie on the exact surface of the
    /// face it stands for, `over`, or of another as `near` that faces the
    /// same way.
    fn is_on_faces(
        &self,
        look: &Look,
        offset: P3,
        over: &[(f64, Option<usize>)],
        enough: f64,
        near: f64,
    ) -> bool {
        let on = |face: u32, at: u32| {
            look.off_face(face, add(self.points[at as usize], offset), enough) <= enough
        };
        let of = |at: usize| look.of_triangles[at];
        // Each corner once for a face, however many triangles share it.
        let mut pairs: Vec<(u32, u32)> = (self.mesh.triangles.iter().zip(over))
            .filter_map(|(triangle, (_, at))| Some((triangle, of((*at)?))))
            .flat_map(|(triangle, face)| triangle.map(|corner| (face, corner)))
            .collect();
        pairs.par_sort_unstable();
        pairs.dedup();
        let off: FxHashSet<(u32, u32)> = (pairs.into_par_iter())
            .filter(|&(face, corner)| !on(face, corner))
            .collect();
        off.is_empty()
            || (self.mesh.triangles.par_iter().zip(over)).all(|(triangle, &(far, at))| {
                let Some(at) = at else { return true };
                let first = of(at);
                if !triangle
                    .iter()
                    .any(|&corner| off.contains(&(first, corner)))
                {
                    return true;
                }
                let [a, b, c] = triangle.map(|k| add(self.points[k as usize], offset));
                let way = cross(sub(b, a), sub(c, a));
                let middle = times(add(add(a, b), c), 1.0 / 3.0);
                let mut others: Vec<u32> = (look.surface.within(middle, far + near).into_iter())
                    .filter(|&other| dot(look.surface.normal(other), way) > 0.2 * length(way))
                    .map(of)
                    .filter(|face| *face != first)
                    .collect();
                others.sort_unstable();
                others.dedup();
                (others.into_iter()).any(|face| triangle.iter().all(|&corner| on(face, corner)))
            })
    }
}

/// What a file says of how exact the solids wanted are, in millimetres
/// (`UNCERTAINTY_MEASURE_WITH_UNIT`).
fn precisions(data: &Data, wanted: &FxHashSet<u64>) -> FxHashMap<u64, f64> {
    let reader = Reader { data };
    let of_context = |context: u64| -> Option<f64> {
        let found = reader.get(context).ok()?;
        let record = found.record("GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT")?;
        let held = record.values.last()?.list()?;
        let precise = (held.iter().filter_map(Value::reference))
            .filter_map(|id| {
                let found = reader.get(id).ok()?;
                found.records.iter().find_map(|record| {
                    let at = (record.values.iter()).position(|value| value.number().is_some())?;
                    let unit = record.values.get(at + 1)?.reference()?;
                    reader.get(unit).ok()?.record("LENGTH_UNIT")?;
                    Some(record.values[at].number()? * 1000.0 * reader.in_si(unit, 0).ok()?)
                })
            })
            .reduce(f64::max)?;
        // What a file says of itself, no more than what it was found to be.
        (precise > 0.0 && precise.is_finite()).then(|| precise.clamp(1e-7, MOST_SLACK))
    };
    let mut precise = FxHashMap::default();
    for id in &data.order {
        for record in &data.instances[id].records {
            let [_, Value::List(items), Value::Ref(context), ..] = &record.values[..] else {
                continue;
            };
            if !record.name.ends_with("REPRESENTATION") {
                continue;
            }
            let mut items = (items.iter().filter_map(Value::reference))
                .filter(|item| wanted.contains(item))
                .peekable();
            if items.peek().is_some()
                && let Some(own) = of_context(*context)
            {
                precise.extend(items.map(|item| (item, own)));
            }
        }
    }
    precise
}
