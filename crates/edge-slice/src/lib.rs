//! Mesh to layer contours: the first stage of the slicing pipeline.

use edge_clip::{ClipError, Join};
use edge_geom::{Coord, ExPolygon, Point2, Polygon};
use edge_mesh::{Mesh, SlicingMesh};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use std::sync::atomic::{AtomicBool, Ordering};

mod circle_compensation;
mod elephant_foot;
mod flat;
mod interlocking;
mod open;
mod polyholes;
mod rings;

pub use circle_compensation::{
    Circle, CircleCompensation, Marked, approx_circle, auto_circle_compensation, compensation,
};
pub use elephant_foot::compensate_elephant_foot;
pub use flat::one_face;
pub use interlocking::{Beams, Side, interlock};
pub use open::LARGEST_GAP;
pub use polyholes::{
    Margin, Polyholes, RoundHole, Share, create_polyholes, hole_to_polyholes, polyhole_edges,
    round_hole,
};
pub use rings::{Replaced, centroid, same_ring};

pub mod layering;
mod precise_z;
mod printable;

pub use precise_z::{ADJUSTED_LAYERS, Aligned, align_to_height};
pub use printable::{make_overhangs_printable, make_overhangs_printable_where};

#[derive(Clone, Debug)]
pub struct Layer {
    /// Height of the cutting plane in millimetres.
    pub z: f64,
    /// Closed contours with the solid on their left: outer boundaries run
    /// counter-clockwise, holes clockwise.
    pub polygons: Vec<Polygon>,
    /// Pieces of outlines that nothing closed: the mesh is open at this
    /// height by [`LARGEST_GAP`] or more, and what they go round is not in
    /// `polygons`.
    pub open_chains: usize,
}

/// Cutting planes at the middle of each layer, as the reference slicer does,
/// so a contour represents the layer's average cross-section; the
/// printer's least layer height taken as the layer height (see
/// [`layer_planes_for`]).
pub fn layer_planes(
    z_min: f64,
    z_max: f64,
    first_layer_height: f64,
    layer_height: f64,
) -> Vec<f64> {
    layer_planes_for(z_min, z_max, first_layer_height, layer_height, layer_height)
}

/// Cutting planes at the middle of each layer of an object from `z_min` to
/// `z_max` laid at one layer height: the first layer always, then a layer
/// for as long as its middle is below the object's top, as the reference
/// lays them (Slicing.cpp `generate_object_layers`, over the profile
/// `layer_height_profile_from_ranges` gives an object with no ranges). A
/// layer whose middle falls on the top exactly is not made. How many there
/// are is the reference's own count, its heights added up one by one
/// (`layering::object_layers`, which the printer's least layer height
/// `min_layer_height` plays a part in), so a top that falls within a hair
/// of a layer's middle is decided as there; the planes themselves are
/// worked out from their index, so tall prints do not drift.
pub fn layer_planes_for(
    z_min: f64,
    z_max: f64,
    first_layer_height: f64,
    layer_height: f64,
    min_layer_height: f64,
) -> Vec<f64> {
    assert!(
        first_layer_height > 0.0 && layer_height > 0.0,
        "layer heights must be positive"
    );
    if z_max <= z_min {
        return Vec::new();
    }
    let params = layering::SlicingParams {
        layer_height,
        first_layer_height,
        on_raft: false,
        min_layer_height,
        max_layer_height: layer_height.max(min_layer_height),
        height: z_max - z_min,
    };
    let profile = layering::profile_from_ranges(&params, &[]);
    let count = layering::object_layers(&params, &profile, false).len();
    (0..count)
        .map(|index| {
            if index == 0 {
                z_min + first_layer_height / 2.0
            } else {
                z_min + first_layer_height + (index as f64 - 0.5) * layer_height
            }
        })
        .collect()
}

/// Cuts `mesh` at each plane height. `planes` must be sorted ascending.
///
/// A vertex lying exactly on a plane counts as above it, so every triangle
/// either misses a plane or crosses it through exactly two of its edges, and
/// horizontal faces never produce degenerate contours.
///
/// A contour has no point where the plane crosses an edge inside a flat
/// face, as the reference's has none (TriangleMeshSlicer.cpp
/// `coplanar_edges`): those are corners of the mesh's triangles, not of
/// the model. Left in, they lie a unit or two off their flat, and closing
/// such an outline by `slice_closing_radius` leaves a kink there, some
/// hundredths of a millimetre from where the corner beside it was.
pub fn slice(mesh: &Mesh, planes: &[f64]) -> Vec<Layer> {
    slice_with(mesh, planes, None, None)
}

/// [`slice`] for a mesh in the reference's slicing frame
/// ([`edge_mesh::slicing`]), with the reference's arithmetic
/// (TriangleMeshSlicer.cpp `slice_facet`): each plane in single
/// precision, as its heights are (`zs`); a corner on the plane taken as
/// it is, cut off toward zero to whole units; an edge crossing it met at
/// `t = (z - z_b) / (z_a - z_b)` from its corner `b` of the higher number,
/// in double precision, and rounded half up. Faces in one plane are told
/// by the corners in millimetres (`exact`). The outlines are moved to
/// where the copy stands (`shift`); each layer keeps its plane's height
/// as given.
pub fn slice_cut(cut: &SlicingMesh, planes: &[f64]) -> Vec<Layer> {
    let mut layers = slice_with(&cut.mesh, planes, Some(cut.shift), Some(&cut.exact));
    if let Some(end) = cut.ends_at {
        let from = planes.partition_point(|plane| *plane < end);
        for layer in &mut layers[from..] {
            layer.polygons.clear();
        }
    }
    layers
}

fn slice_with(
    mesh: &Mesh,
    planes: &[f64],
    frame: Option<[i64; 2]>,
    exact: Option<&[[f64; 3]]>,
) -> Vec<Layer> {
    let (layers, whole) = cut_at(mesh, planes, frame, exact);
    if whole {
        return layers;
    }
    // Where some triangles face the wrong way the pieces run both ways, and
    // joined they no longer say what is a hole. The reference turns such
    // triangles only in an STL file, on reading it; here the mesh is left
    // as it is, since paint is kept by its triangles' corners.
    let mut agreed = mesh.clone();
    match edge_mesh::orient::agree(&mut agreed) {
        0 => layers,
        _ => cut_at(&agreed, planes, frame, exact).0,
    }
}

/// The mesh's layers, and whether every outline closed by itself.
fn cut_at(
    mesh: &Mesh,
    planes: &[f64],
    frame: Option<[i64; 2]>,
    exact: Option<&[[f64; 3]]>,
) -> (Vec<Layer>, bool) {
    assert!(planes.is_sorted(), "planes must be sorted ascending");
    // The heights compared with the mesh's corners.
    let cut_at: Vec<f64> = match frame {
        None => planes.to_vec(),
        Some(_) => planes.iter().map(|&p| f64::from(p as f32)).collect(),
    };
    let planes_given = planes;
    let planes = cut_at.as_slice();
    let edges = match exact {
        Some(exact) if exact.len() == mesh.vertices.len() => {
            flat::flat_edges_by(mesh, |vertex| exact[vertex as usize])
        }
        _ => flat::flat_edges(mesh),
    };

    // Half-open range of planes each triangle crosses: lowest < plane <= highest.
    let spans: Vec<(u32, u32)> = mesh
        .triangles
        .par_iter()
        .map(|ids| {
            let zs = ids.map(|v| f64::from(mesh.vertices[v as usize][2]));
            let lowest = zs[0].min(zs[1]).min(zs[2]);
            let highest = zs[0].max(zs[1]).max(zs[2]);
            (
                planes.partition_point(|&p| p <= lowest) as u32,
                planes.partition_point(|&p| p <= highest) as u32,
            )
        })
        .collect();

    // Bucket triangle indices per plane in one flat array so layers can be
    // processed independently without each rescanning the whole mesh.
    let mut offsets = vec![0usize; planes.len() + 1];
    for &(first, end) in &spans {
        for plane in first..end {
            offsets[plane as usize + 1] += 1;
        }
    }
    for plane in 0..planes.len() {
        offsets[plane + 1] += offsets[plane];
    }
    let mut cursor = offsets.clone();
    let mut buckets = vec![0u32; offsets[planes.len()]];
    for (triangle, &(first, end)) in spans.iter().enumerate() {
        for plane in first..end {
            buckets[cursor[plane as usize]] = triangle as u32;
            cursor[plane as usize] += 1;
        }
    }

    let whole = AtomicBool::new(true);
    let layers = planes
        .par_iter()
        .enumerate()
        .map(|(plane, &z)| {
            let (mut layer, closed) = slice_layer(
                mesh,
                z,
                &buckets[offsets[plane]..offsets[plane + 1]],
                &edges,
                frame,
            );
            if !closed {
                whole.store(false, Ordering::Relaxed);
            }
            layer.z = planes_given[plane];
            layer
        })
        .collect();
    (layers, whole.into_inner())
}

/// What of a part's outlines at one height is material (`slicing_mode`;
/// TriangleMeshSlicer.hpp `SlicingMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlicingMode {
    /// By the way each outline runs: overlapping shells are one, and an
    /// outline that runs the other way is a hole.
    #[default]
    Regular,
    /// Whichever way they run, what an odd number of them go round, for
    /// models made of shells through one another.
    EvenOdd,
    /// All that any of them goes round: holes are filled.
    CloseHoles,
}

impl SlicingMode {
    /// The setting's value, as a project names it.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "regular" => Some(Self::Regular),
            "even_odd" => Some(Self::EvenOdd),
            "close_holes" => Some(Self::CloseHoles),
            _ => None,
        }
    }

    /// Turns one cut's outlines so that by the way they run they say what
    /// this takes as material (TriangleMeshSlicer.cpp `make_loops` for
    /// `Positive`, `slice_mesh_ex` for `EvenOdd`).
    fn settle(self, polygons: &mut Vec<Polygon>) -> Result<(), ClipError> {
        match self {
            Self::Regular => {}
            Self::EvenOdd if polygons.is_empty() => {}
            Self::EvenOdd => {
                *polygons = (edge_clip::union_even_odd(polygons.iter())?.into_iter())
                    .flat_map(|region| std::iter::once(region.contour).chain(region.holes))
                    .collect();
            }
            Self::CloseHoles => {
                for polygon in polygons {
                    if polygon.signed_area_mm2() < 0.0 {
                        polygon.points.reverse();
                    }
                }
            }
        }
        Ok(())
    }

    /// One cut's outlines as regions.
    pub fn regions(self, mut polygons: Vec<Polygon>) -> Result<Vec<ExPolygon>, ClipError> {
        self.settle(&mut polygons)?;
        edge_clip::union(&polygons)
    }
}

/// How a part's outlines at one height become its material.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Making {
    /// Cracks narrower than twice this are filled (`slice_closing_radius`);
    /// zero leaves them open.
    pub closing_radius: Coord,
    pub mode: SlicingMode,
    /// Of two parts of one object that overlap, the smaller has the
    /// overlap, whichever comes first in the object
    /// (`enable_order_independent_overlap_carving`); off, the later.
    pub smaller_carves: bool,
}

impl From<Coord> for Making {
    fn from(closing_radius: Coord) -> Self {
        Self {
            closing_radius,
            mode: SlicingMode::Regular,
            smaller_carves: false,
        }
    }
}

/// A solid and, optionally, the volume carved out of it. The carving
/// applies to this body alone, as a negative part applies only to its object.
#[derive(Clone, Copy)]
pub struct Body<'a> {
    pub solid: &'a Mesh,
    pub negative: Option<&'a Mesh>,
    /// Which filament the solid is printed in, counting from 1.
    pub filament: usize,
    /// The solid and its negative volume in the reference's slicing
    /// frame ([`slice_cut`]): cut instead of `solid` and `negative` when
    /// given.
    pub cut: Option<(&'a SlicingMesh, Option<&'a SlicingMesh>)>,
}

impl Body<'_> {
    /// How much the box round the solid holds, in mm³, in the frame it is
    /// cut in (PrintApply.cpp, `VolumeRegion::bbox`).
    fn box_volume(&self) -> f64 {
        let mesh = self.cut.map_or(self.solid, |(cut, _)| &cut.mesh);
        mesh.bounds().map_or(0.0, |(min, max)| {
            (0..3)
                .map(|axis| f64::from(max[axis]) - f64::from(min[axis]))
                .product()
        })
    }
}

/// One layer's material as regions with holes, ready for perimeters.
#[derive(Clone, Debug)]
pub struct LayerRegions {
    /// Height of the cutting plane in millimetres.
    pub z: f64,
    /// Disjoint regions, overlapping and touching shells merged; those of
    /// two objects that touch or overlap are not.
    pub regions: Vec<ExPolygon>,
    /// The same material shared out among the filaments it is printed in,
    /// in ascending order of filament; empty when there is only one.
    /// Where bodies of one object overlap, the later one has the overlap,
    /// as the reference gives it to whichever part comes later in its
    /// object.
    pub by_filament: Vec<(usize, Vec<ExPolygon>)>,
    /// Each filament's own material as cut, in ascending order of
    /// filament; empty when there is only one. As sliced it is
    /// `by_filament`; it stays as it is where later stages change that.
    pub cut_by_filament: Vec<(usize, Vec<ExPolygon>)>,
    /// See [`Layer::open_chains`]; summed over every mesh cut at this height.
    pub open_chains: usize,
}

/// Cuts every body at each plane and resolves the contours into regions:
/// each body's outlines are made into material as `making` says (a closing
/// radius alone will do), its
/// negative volume is removed from it, and bodies that overlap or touch
/// are united. `planes` must be sorted ascending.
///
/// The bodies are taken as the parts of one object
/// ([`slice_regions_by_object`]).
pub fn slice_regions(
    bodies: &[Body<'_>],
    planes: &[f64],
    making: impl Into<Making>,
) -> Result<Vec<LayerRegions>, ClipError> {
    slice_regions_vase(bodies, planes, making, &[])
}

/// [`slice_regions`], with each body cut, from the layer `largest_from`
/// gives it on, to its largest region alone, whichever way its outlines run:
/// a vase's layers above its bottom, whose holes are closed and whose
/// other islands are dropped (TriangleMeshSlicer.cpp
/// `SlicingMode::PositiveLargestContour`). `largest_from` has an entry
/// for each body, or none at all.
pub fn slice_regions_vase(
    bodies: &[Body<'_>],
    planes: &[f64],
    making: impl Into<Making>,
    largest_from: &[Option<usize>],
) -> Result<Vec<LayerRegions>, ClipError> {
    slice_regions_by_object(bodies, &[], planes, making, largest_from, 0)
}

/// [`slice_regions_vase`], each part closed by itself and then
/// simplified, as the reference makes each volume's slices
/// (TriangleMeshSlicer.cpp `slice_mesh_ex`, `make_expolygons`: united,
/// grown and shrunk by the closing radius, then `ExPolygon::simplify` by
/// the slicing resolution), and an object's parts then put together as
/// the reference shares them out among its regions (see `object_layer`).
/// Each body is one part; `objects` gives each body's object, and bodies
/// with the same entry are one object's parts, in the object's order; an
/// empty list makes every body one object. Bodies of one object with the
/// same `filament` are one region. Parts and objects standing closer than
/// twice the closing radius are not joined, and objects that touch or
/// overlap keep an outline each. `simplify` is the largest a ring may
/// be moved by dropping its points (Douglas-Peucker), zero for none.
pub fn slice_regions_by_object(
    bodies: &[Body<'_>],
    objects: &[Option<usize>],
    planes: &[f64],
    making: impl Into<Making>,
    largest_from: &[Option<usize>],
    simplify: Coord,
) -> Result<Vec<LayerRegions>, ClipError> {
    let Making {
        closing_radius,
        mode,
        smaller_carves,
    } = making.into();
    let settle = |layers: &mut [Layer]| {
        (layers.par_iter_mut()).try_for_each(|layer| mode.settle(&mut layer.polygons))
    };
    // An object's parts each carry its negative volume: cut once.
    let mut negative_of: Vec<Option<usize>> = Vec::with_capacity(bodies.len());
    type Negative<'m> = (&'m Mesh, Option<[i64; 2]>, Option<&'m [[f64; 3]]>);
    let mut negative_meshes: Vec<Negative<'_>> = Vec::new();
    for body in bodies {
        let negative = match body.cut {
            Some((_, cut)) => {
                cut.map(|cut| (&cut.mesh, Some(cut.shift), Some(cut.exact.as_slice())))
            }
            None => body.negative.map(|mesh| (mesh, None, None)),
        };
        negative_of.push(negative.map(
            |(mesh, frame, exact)| match negative_meshes.iter().position(|(seen, seen_frame, _)| {
                *seen_frame == frame
                    && (std::ptr::eq(*seen, mesh)
                        || (seen.triangles == mesh.triangles && seen.vertices == mesh.vertices))
            }) {
                Some(at) => at,
                None => {
                    negative_meshes.push((mesh, frame, exact));
                    negative_meshes.len() - 1
                }
            },
        ));
    }
    let negatives: Vec<Vec<Layer>> = negative_meshes
        .iter()
        .map(|(mesh, frame, exact)| {
            let mut cut = slice_with(mesh, planes, *frame, *exact);
            settle(&mut cut)?;
            Ok(cut)
        })
        .collect::<Result<_, ClipError>>()?;
    let sliced: Vec<(Vec<Layer>, Option<&Vec<Layer>>)> = bodies
        .iter()
        .enumerate()
        .map(|(at, body)| {
            let mut solid = match body.cut {
                Some((cut, _)) => slice_cut(cut, planes),
                None => slice(body.solid, planes),
            };
            // Above a vase's bottom that is all there is to it, whatever the
            // mode (PrintObjectSlice.cpp: `mode_below` is the setting's).
            let vase = (largest_from.get(at).copied().flatten())
                .map_or(solid.len(), |from| from.min(solid.len()));
            let (below, above) = solid.split_at_mut(vase);
            settle(below)?;
            (above.par_iter_mut())
                .try_for_each(|layer| keep_largest(&mut layer.polygons, closing_radius))?;
            Ok((solid, negative_of[at].map(|at| &negatives[at])))
        })
        .collect::<Result<_, ClipError>>()?;
    // What is empty inside a hollowed part, taken out of its own outlines
    // (FDMHollowing.cpp `hollow_volume_slices`).
    let cavities: Vec<Option<Vec<Layer>>> = (bodies.iter())
        .map(|body| {
            let cavity = body.cut.and_then(|(cut, _)| cut.cavity.as_deref())?;
            Some(slice_cut(cavity, planes))
        })
        .collect();
    // The objects, each with its bodies, in the order they first come.
    let object_of = |at: usize| objects.get(at).copied().flatten();
    let mut groups: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
    for at in 0..bodies.len() {
        match groups
            .iter_mut()
            .find(|(object, _)| *object == object_of(at))
        {
            Some((_, members)) => members.push(at),
            None => groups.push((object_of(at), vec![at])),
        }
    }

    let several = bodies
        .iter()
        .any(|body| body.filament != bodies[0].filament);
    // How much each part's box holds, by which one carves the other;
    // nothing where the later one does.
    let sizes: Vec<f64> = match smaller_carves {
        true => bodies.iter().map(Body::box_volume).collect(),
        false => vec![0.0; bodies.len()],
    };
    planes
        .par_iter()
        .enumerate()
        .map(|(index, &z)| {
            let mut open_chains = 0;
            let mut regions = Vec::new();
            let mut by_filament: Vec<(usize, Vec<ExPolygon>)> = Vec::new();
            let mut cut_by_filament: Vec<(usize, Vec<ExPolygon>)> = Vec::new();
            for (_, members) in &groups {
                let object = object_layer(
                    members
                        .iter()
                        .map(|&at| (&bodies[at], &sliced[at], cavities[at].as_ref(), sizes[at])),
                    index,
                    several,
                    closing_radius,
                    simplify,
                )?;
                open_chains += object.open_chains;
                regions.extend(object.regions);
                for (into, from) in [
                    (&mut by_filament, object.by_filament),
                    (&mut cut_by_filament, object.cut_by_filament),
                ] {
                    for (filament, mut material) in from {
                        match into.iter_mut().find(|(own, _)| *own == filament) {
                            Some((_, regions)) => regions.append(&mut material),
                            None => into.push((filament, material)),
                        }
                    }
                }
            }
            if groups.len() > 1 {
                regions = apart(regions)?;
                for (_, material) in by_filament.iter_mut().chain(&mut cut_by_filament) {
                    *material = apart(std::mem::take(material))?;
                }
                by_filament.sort_by_key(|(filament, _)| *filament);
                cut_by_filament.sort_by_key(|(filament, _)| *filament);
            }
            Ok(LayerRegions {
                z,
                regions,
                by_filament,
                cut_by_filament,
                open_chains,
            })
        })
        .collect()
}

/// The regions of several objects, each object's own disjoint, in the order
/// the clipping library gives them. Where objects touch or overlap they
/// keep an outline each, as in the reference, which slices every object by
/// itself: each has its walls, and they come off the bed as two.
pub fn apart(regions: Vec<ExPolygon>) -> Result<Vec<ExPolygon>, ClipError> {
    let united = edge_clip::union_ex(&regions)?;
    Ok(match united.len() == regions.len() {
        true => united,
        false => regions,
    })
}

/// What the reference unites the parts of one region with: a closing by
/// `EPSILON` (1e-4 mm), which joins parts that touch, or miss each other by
/// less than a fifth of a micron, and nothing wider (PrintObjectSlice.cpp
/// `slices_to_regions`, `closing_ex(expolygons, float(scale_(EPSILON)))`).
const PARTS_MERGE: Coord = 100;

/// What the reference unites a layer's regions with for its outline: a
/// grow and shrink by `ClipperSafetyOffset` (10 units; Layer.cpp
/// `Layer::make_slices`, `union_safety_offset_ex`), so regions that touch
/// are one. The reference does not shrink it again, and does it when the
/// regions have their size: so does `edge-engine`, from these.
const SAFETY_OFFSET: Coord = 10;

/// One part's cut at one layer as the reference makes a volume's slice
/// (TriangleMeshSlicer.cpp `slice_mesh_ex`, `make_expolygons`): united,
/// grown and shrunk by the closing radius, then simplified.
fn closed_part(
    polygons: &[Polygon],
    closing_radius: Coord,
    simplify: Coord,
) -> Result<Vec<ExPolygon>, ClipError> {
    if polygons.is_empty() {
        return Ok(Vec::new());
    }
    let united = edge_clip::union(polygons)?;
    let closed = if closing_radius > 0 {
        edge_clip::closing(&united, closing_radius, Join::MITER)?
    } else {
        united
    };
    if simplify > 0 {
        edge_clip::simplify(&closed, simplify)
    } else {
        Ok(closed)
    }
}

/// The box round some regions, `None` for none.
fn extent(regions: &[ExPolygon]) -> Option<[Coord; 4]> {
    let mut points = regions.iter().flat_map(|region| &region.contour.points);
    let first = points.next()?;
    Some(points.fold(
        [first.x, first.y, first.x, first.y],
        |[x0, y0, x1, y1], p| [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
    ))
}

/// One part of an object: the body, its layers and those of its negative
/// volume, those of the cavity inside it, and its size.
type Member<'a, 'b> = (
    &'a Body<'b>,
    &'a (Vec<Layer>, Option<&'a Vec<Layer>>),
    Option<&'a Vec<Layer>>,
    f64,
);

/// One object's layer, from its bodies and their cuts: what
/// [`slice_regions_by_object`] gives for it alone. Each body is a part
/// (volume), in the object's order, and is closed and simplified by
/// itself, its negative volume closed and simplified the same way and
/// taken out of it (PrintObjectSlice.cpp `slice_volumes_inner`). Where two
/// parts overlap, the later one has the overlap: it carves every earlier
/// one (`slices_to_regions`), or with [`Making::smaller_carves`] the one of the
/// smaller size given has it, the later of two alike. The parts of one
/// region are then put together by [`PARTS_MERGE`], and the regions into the layer's
/// outline by [`SAFETY_OFFSET`]. Nothing joins two parts that stand apart:
/// a crack between them stays, of one filament or of two (the reference
/// keeps two parts 0.05 mm apart as two outlines, measured), and neither
/// region reaches into what closing would have filled between them.
fn object_layer<'a, 'b: 'a>(
    members: impl Iterator<Item = Member<'a, 'b>>,
    index: usize,
    several: bool,
    closing_radius: Coord,
    simplify: Coord,
) -> Result<LayerRegions, ClipError> {
    let mut open_chains = 0;
    // Each part's material in the object's order, with its region.
    let mut parts: Vec<(usize, Vec<ExPolygon>)> = Vec::new();
    let mut sizes: Vec<f64> = Vec::new();
    // Negative volumes already closed, by the cut they came from: an
    // object's parts all carry the same one.
    let mut negatives: Vec<(&Layer, Vec<ExPolygon>)> = Vec::new();
    for (body, (solid, negative), cavity, size) in members {
        sizes.push(size);
        let solid = &solid[index];
        open_chains += solid.open_chains;
        let mut mine = closed_part(&solid.polygons, closing_radius, simplify)?;
        if let Some(cavity) = cavity.map(|layers| &layers[index].polygons)
            && !(mine.is_empty() || cavity.is_empty())
        {
            mine = edge_clip::difference(&mine, &edge_clip::union(cavity)?)?;
        }
        if let Some(negative) = negative.map(|layers| &layers[index]) {
            let seen = (negatives.iter()).position(|(cut, _)| std::ptr::eq(*cut, negative));
            let at = match seen {
                Some(at) => at,
                None => {
                    open_chains += negative.open_chains;
                    let closed = closed_part(&negative.polygons, closing_radius, simplify)?;
                    negatives.push((negative, closed));
                    negatives.len() - 1
                }
            };
            if !mine.is_empty() && !negatives[at].1.is_empty() {
                mine = edge_clip::difference(&mine, &negatives[at].1)?;
            }
        }
        parts.push((body.filament, mine));
    }
    // A later part carves every earlier one it meets, or is carved by it
    // where it is the larger (PrintObjectSlice.cpp `slices_to_regions`,
    // `current_carves`).
    if parts.len() > 1 {
        let boxes: Vec<Option<[Coord; 4]>> = parts.iter().map(|(_, own)| extent(own)).collect();
        for later in 1..parts.len() {
            let Some([x0, y0, x1, y1]) = boxes[later] else {
                continue;
            };
            let (earlier, rest) = parts.split_at_mut(later);
            let new = &mut rest[0].1;
            for (at, (_, own)) in earlier.iter_mut().enumerate() {
                let meets = boxes[at]
                    .is_some_and(|[a0, b0, a1, b1]| !(a1 < x0 || a0 > x1 || b1 < y0 || b0 > y1));
                if !meets || own.is_empty() || new.is_empty() {
                    continue;
                }
                if sizes[later] <= sizes[at] {
                    *own = edge_clip::difference(own, new)?;
                } else {
                    *new = edge_clip::difference(new, own)?;
                }
            }
        }
    }
    // Each region's parts put together, in ascending order of region.
    let mut by_region: Vec<(usize, Vec<ExPolygon>, usize)> = Vec::new();
    for (key, own) in parts {
        if own.is_empty() {
            continue;
        }
        match by_region.iter_mut().find(|(of, _, _)| *of == key) {
            Some((_, material, count)) => {
                material.extend(own);
                *count += 1;
            }
            None => by_region.push((key, own, 1)),
        }
    }
    let mut by_filament: Vec<(usize, Vec<ExPolygon>)> = Vec::with_capacity(by_region.len());
    for (key, material, count) in by_region {
        let material = if count > 1 {
            edge_clip::closing(&material, PARTS_MERGE, Join::MITER)?
        } else {
            material
        };
        by_filament.push((key, material));
    }
    by_filament.sort_by_key(|(key, _)| *key);
    let regions = match by_filament.as_mut_slice() {
        [] => Vec::new(),
        [(_, only)] if !several => std::mem::take(only),
        [(_, only)] => only.clone(),
        _ => edge_clip::closing(
            &by_filament
                .iter()
                .flat_map(|(_, own)| own.iter().cloned())
                .collect::<Vec<_>>(),
            SAFETY_OFFSET,
            Join::MITER,
        )?,
    };
    if !several {
        by_filament.clear();
    }
    let cut_by_filament = by_filament.clone();
    Ok(LayerRegions {
        z: 0.0,
        regions,
        by_filament,
        cut_by_filament,
        open_chains,
    })
}

/// Keeps the largest region of what any of the outlines goes round, once
/// cracks are closed, as counter-clockwise outlines (TriangleMeshSlicer.cpp
/// `slice_mesh_ex` for `PositiveLargestContour`: `Positive`, then
/// `make_expolygons`, then `keep_largest_contour_only`).
fn keep_largest(polygons: &mut Vec<Polygon>, closing_radius: Coord) -> Result<(), ClipError> {
    SlicingMode::CloseHoles.settle(polygons)?;
    if polygons.len() < 2 {
        return Ok(());
    }
    let united = edge_clip::union(polygons.iter())?;
    let closed = edge_clip::closing(&united, closing_radius, Join::MITER)?;
    // What one region holds is united and closed with the rest.
    if closed.len() < 2 {
        return Ok(());
    }
    let mut largest: Option<(ExPolygon, f64)> = None;
    for region in closed {
        let area = region.contour.signed_area_mm2();
        if largest.as_ref().is_none_or(|(_, most)| area > *most) {
            largest = Some((region, area));
        }
    }
    if let Some((region, _)) = largest {
        *polygons = std::iter::once(region.contour)
            .chain(region.holes)
            .collect();
    }
    Ok(())
}

/// One triangle's cut: a directed step from one mesh edge to another.
struct Segment {
    from: u64,
    to: u64,
    /// Where the segment starts, on the `from` edge.
    point: Point2,
    /// Another unused segment leaving the same edge, or `NONE`.
    sibling: u32,
}

const NONE: u32 = u32::MAX;

/// Every triangle in `triangles` must cross the plane at `z`. A point cut
/// on a flat edge of `edges` is left out of its contour. Also whether every
/// contour closed by itself.
fn slice_layer(
    mesh: &Mesh,
    z: f64,
    triangles: &[u32],
    edges: &flat::Edges,
    frame: Option<[i64; 2]>,
) -> (Layer, bool) {
    let kept = |edge: u64| !edges.is_flat(edge);
    // Each triangle contributes one segment between two mesh edges, and
    // segments chain by edge identity, so contours close exactly with no
    // distance tolerance. A watertight mesh has one segment leaving each edge.
    // Where shells touch along an edge several leave it and as many arrive;
    // there each goes on in the one it is paired with (`flat::Edges::name`),
    // and where they could not be paired, taking any unused one still
    // closes every contour.
    let mut segments: Vec<Segment> = Vec::with_capacity(triangles.len());
    let mut unused: FxHashMap<u64, u32> =
        FxHashMap::with_capacity_and_hasher(triangles.len(), Default::default());

    for &triangle in triangles {
        let [(from, point), (to, _)] = cross(mesh, z, triangle, frame);
        let [from, to] = [from, to].map(|key| edges.name(key, triangle));
        let sibling = unused.insert(from, segments.len() as u32).unwrap_or(NONE);
        segments.push(Segment {
            from,
            to,
            point,
            sibling,
        });
    }

    // Removes and returns an unused segment leaving `edge`, with its number.
    let take = |unused: &mut FxHashMap<u64, u32>, edge: u64| -> Option<(usize, &Segment)> {
        let head = unused.get_mut(&edge)?;
        let at = *head as usize;
        let segment = segments.get(at)?;
        *head = segment.sibling;
        Some((at, segment))
    };

    // Start contours in triangle order so output is identical run to run and
    // across thread counts; parity checks against the reference depend on that.
    let mut polygons = Vec::new();
    let mut pieces = Vec::new();
    for start in segments.iter().map(|segment| segment.from) {
        while let Some((mut last, first)) = take(&mut unused, start) {
            // A crossing on a flat edge is never a point of the contour,
            // the first no more than the rest ("The seed point is also a
            // triangle junction"). It is left out as it is met, not taken
            // back afterwards: where the plane passes through a corner
            // of the mesh, the crossings of every edge that meets there
            // are that one point, and taking a flat edge's back would
            // take the corner with it.
            let mut points = Vec::new();
            if kept(first.from) {
                points.push(first.point);
            }
            let mut to = first.to;
            let closed = loop {
                if to == start {
                    break true;
                }
                match take(&mut unused, to) {
                    Some((at, segment)) => {
                        last = at;
                        // Planes through a vertex yield zero-length segments.
                        if kept(segment.from) && points.last() != Some(&segment.point) {
                            points.push(segment.point);
                        }
                        to = segment.to;
                    }
                    None => break false,
                }
            };
            if !closed {
                // A piece has both its ends, on a flat edge or not.
                if !kept(first.from) {
                    points.insert(0, first.point);
                }
                let [_, (_, end)] = cross(mesh, z, triangles[last], frame);
                points.push(end);
                pieces.push(open::Piece {
                    start: corner_or_edge(mesh, z, first.from, edges),
                    end: corner_or_edge(mesh, z, to, edges),
                    points,
                });
                continue;
            }
            if points.len() > 1 && points.last() == points.first() {
                points.pop();
            }
            if points.len() >= 3 {
                polygons.push(Polygon { points });
            }
        }
    }

    let whole = pieces.is_empty();
    debug_assert!(
        !whole || agrees_with_cuts(mesh, z, triangles, frame, &polygons),
        "the outlines at z {z} hold another area than the triangles bound"
    );
    let open_chains = match whole {
        true => 0,
        false => open::join(pieces, edges.flat(), &mut polygons),
    };
    let layer = Layer {
        z,
        polygons,
        open_chains,
    };
    (layer, whole)
}

/// Whether closed contours hold what the cuts through the triangles bound,
/// whichever way these were put together: both areas are the same sum round
/// the outline, but for the points left out on flat faces, which lie within
/// a few units of the line past them: each edge left out is flat to a unit,
/// and on a curved face of very small triangles that adds up (3 units on a
/// ball of 520 mm and two million triangles). Only debug builds ask.
fn agrees_with_cuts(
    mesh: &Mesh,
    z: f64,
    triangles: &[u32],
    frame: Option<[i64; 2]>,
    polygons: &[Polygon],
) -> bool {
    // About a corner of the outline, or small parts far off lose their digits.
    let about = polygons.first().map_or(Point2::default(), |p| p.points[0]);
    let mut length = 0.0;
    let mut under = |a: Point2, b: Point2| {
        let [ax, ay] = [(a.x - about.x) as f64, (a.y - about.y) as f64];
        let [bx, by] = [(b.x - about.x) as f64, (b.y - about.y) as f64];
        length += (bx - ax).hypot(by - ay);
        (ax * by - ay * bx) / 2.0
    };
    let cuts: f64 = (triangles.iter())
        .map(|&triangle| {
            let [(_, from), (_, to)] = cross(mesh, z, triangle, frame);
            under(from, to)
        })
        .sum();
    let held: f64 = (polygons.iter())
        .flat_map(|p| {
            (0..p.points.len()).map(|i| (p.points[i], p.points[(i + 1) % p.points.len()]))
        })
        .map(|(a, b)| under(a, b))
        .sum();
    // Ten units all along, and what contours of less than three points held.
    (cuts - held).abs() <= 10.0 * length + 1e3
}

/// Where a triangle that crosses the plane is cut, each point with its
/// edge's key: where the outline comes in and where it goes out, with the
/// solid on its left.
#[inline]
fn cross(mesh: &Mesh, z: f64, triangle: u32, frame: Option<[i64; 2]>) -> [(u64, Point2); 2] {
    let ids = mesh.triangles[triangle as usize];
    let v = ids.map(|id| mesh.vertices[id as usize].map(f64::from));
    let above = v.map(|p| p[2] >= z);

    // Exactly one vertex sits alone on its side of the plane, and the
    // segment joins its two edges. With counter-clockwise winding, leaving
    // through the edge after an above-plane vertex keeps the solid on the
    // left. Deciding this from winding rather than from the segment's
    // direction also holds when the plane passes through a vertex and the
    // segment has zero length.
    let lone = if above[0] == above[1] {
        2
    } else if above[0] == above[2] {
        1
    } else {
        0
    };
    let (after, before) = ((lone + 1) % 3, (lone + 2) % 3);
    let meet = |a: usize, b: usize| match frame {
        None => {
            let (key, [x, y]) = crossing(ids[a], v[a], ids[b], v[b], z);
            (key, Point2::from_mm(x, y))
        }
        Some(shift) => crossing_units(ids[a], v[a], ids[b], v[b], z, shift),
    };
    let leaving = meet(lone, after);
    let entering = meet(before, lone);
    if above[lone] {
        [leaving, entering]
    } else {
        [entering, leaving]
    }
}

/// What a piece ends on: the edge whose key it is, or the corner of it
/// that lies on the plane, which all edges that meet there share
/// (`IntersectionReference`).
fn corner_or_edge(mesh: &Mesh, z: f64, edge: u64, edges: &flat::Edges) -> u64 {
    let key = edges.key(edge);
    let corners = [(key >> 32) as u32, key as u32];
    (corners.into_iter())
        .find(|&corner| f64::from(mesh.vertices[corner as usize][2]) == z)
        .map_or(edge, |corner| flat::edge_key(corner, corner))
}

/// [`crossing`] in the reference's slicing frame, in whole units moved
/// by `shift` ([`slice_cut`]).
fn crossing_units(
    a: u32,
    pa: [f64; 3],
    b: u32,
    pb: [f64; 3],
    z: f64,
    shift: [i64; 2],
) -> (u64, Point2) {
    let (low, p_low, high, p_high) = if a < b {
        (a, pa, b, pb)
    } else {
        (b, pb, a, pa)
    };
    // A corner's coordinates are single-precision numbers, which the
    // reference turns to whole units by cutting off toward zero.
    let [x, y] = if p_low[2] == z {
        [p_low[0].trunc(), p_low[1].trunc()]
    } else if p_high[2] == z {
        [p_high[0].trunc(), p_high[1].trunc()]
    } else {
        let t = (z - p_high[2]) / (p_low[2] - p_high[2]);
        [0, 1].map(|c| (p_high[c] + (p_low[c] - p_high[c]) * t + 0.5).floor())
    };
    (
        u64::from(low) << 32 | u64::from(high),
        Point2 {
            x: x as Coord + shift[0],
            y: y as Coord + shift[1],
        },
    )
}

/// What of `cut` faces down, laid flat: for each plane the pieces of its
/// triangles between the plane below and it, each running counter-clockwise
/// (TriangleMeshSlicer.cpp `slice_mesh_slabs`, `out_bottom`). A face that
/// lies on a plane goes with the one over it, as [`slice_cut`] cuts there
/// what is under the face. With the same arithmetic as that, so that the
/// pieces of a part's own faces end on the corners of its layers.
pub fn facing_down(cut: &SlicingMesh, planes: &[f64]) -> Vec<Vec<Polygon>> {
    let zs: Vec<f64> = planes.iter().map(|z| f64::from(*z as f32)).collect();
    let mut laid = vec![Vec::new(); planes.len()];
    for ids in &cut.mesh.triangles {
        let v = ids.map(|id| cut.mesh.vertices[id as usize].map(f64::from));
        let flat = v.map(|p| [p[0].trunc() as i64, p[1].trunc() as i64]);
        let along = |a: [i64; 2], b: [i64; 2]| [i128::from(b[0] - a[0]), i128::from(b[1] - a[1])];
        let (ab, bc) = (along(flat[0], flat[1]), along(flat[1], flat[2]));
        if ab[0] * bc[1] >= ab[1] * bc[0] {
            continue;
        }
        let low = v[0][2].min(v[1][2]).min(v[2][2]);
        let high = v[0][2].max(v[1][2]).max(v[2][2]);
        let first = match low == high {
            true => zs.partition_point(|z| *z <= low),
            false => zs.partition_point(|z| *z < low),
        };
        for index in first..zs.len() {
            let floor = index.checked_sub(1).map_or(f64::MIN, |under| zs[under]);
            if floor >= high && index > first {
                break;
            }
            let top = zs[index];
            let mut points: Vec<Point2> = Vec::with_capacity(5);
            for at in 0..3 {
                let next = (at + 1) % 3;
                let (a, b) = (v[at], v[next]);
                if (floor..=top).contains(&a[2]) {
                    points.push(Point2 {
                        x: flat[at][0] + cut.shift[0],
                        y: flat[at][1] + cut.shift[1],
                    });
                }
                let levels = if a[2] < b[2] {
                    [floor, top]
                } else {
                    [top, floor]
                };
                for z in levels {
                    if (a[2] < z) != (b[2] < z) && a[2] != z && b[2] != z {
                        points.push(crossing_units(ids[at], a, ids[next], b, z, cut.shift).1);
                    }
                }
            }
            points.dedup();
            if points.len() > 2 {
                points.reverse();
                laid[index].push(Polygon { points });
            }
        }
    }
    laid
}

/// Where the edge between two vertices meets the plane, with the edge's key.
fn crossing(a: u32, pa: [f64; 3], b: u32, pb: [f64; 3], z: f64) -> (u64, [f64; 2]) {
    // Always interpolate from the lower vertex id, so the two triangles
    // sharing this edge compute bit-identical points.
    let (low, p_low, high, p_high) = if a < b {
        (a, pa, b, pb)
    } else {
        (b, pb, a, pa)
    };
    let t = (z - p_low[2]) / (p_high[2] - p_low[2]);
    (
        u64::from(low) << 32 | u64::from(high),
        [
            p_low[0] + t * (p_high[0] - p_low[0]),
            p_low[1] + t * (p_high[1] - p_low[1]),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_mesh::primitives::{cuboid, inverted};

    fn cube(min: f32, max: f32) -> Vec<edge_mesh::Triangle> {
        cuboid([min; 3], [max; 3])
    }

    fn areas(layer: &Layer) -> Vec<f64> {
        layer
            .polygons
            .iter()
            .map(Polygon::signed_area_mm2)
            .collect()
    }

    #[test]
    fn planes_sit_mid_layer_and_stop_at_the_top() {
        let planes = layer_planes(0.0, 10.0, 0.2, 0.2);
        assert_eq!(planes.len(), 50);
        assert!((planes[0] - 0.1).abs() < 1e-12 && (planes[49] - 9.9).abs() < 1e-9);

        let planes = layer_planes(5.0, 6.05, 0.3, 0.2);
        assert!((planes[0] - 5.15).abs() < 1e-12 && (planes[1] - 5.4).abs() < 1e-12);
        assert_eq!(planes.len(), 5);
    }

    #[test]
    fn a_layer_whose_middle_is_the_top_is_not_made() {
        // Slicing.cpp `generate_object_layers`: a layer only while
        // `print_z + height / 2 < top`. A 12 mm part at 0.08 mm over a
        // 0.2 mm first layer: the 149th layer's middle, 12.000, is the top
        // itself, so it ends at 11.96 in 148 layers (a P1S project the
        // reference slices so).
        let planes = layer_planes_for(0.0, 12.0, 0.2, 0.08, 0.08);
        assert_eq!(planes.len(), 148);
        assert!((planes[147] - 11.92).abs() < 1e-9);
        // A hair over the middle and the layer is made.
        assert_eq!(layer_planes_for(0.0, 12.001, 0.2, 0.08, 0.08).len(), 149);
        // Raised off the bed the same.
        assert_eq!(layer_planes_for(3.0, 15.0, 0.2, 0.08, 0.08).len(), 148);
        // The first layer is always laid; nothing for nothing.
        assert_eq!(layer_planes_for(0.0, 0.05, 0.2, 0.2, 0.08).len(), 1);
        assert!(layer_planes_for(1.0, 1.0, 0.2, 0.2, 0.08).is_empty());
    }

    /// A mesh in the reference's slicing frame is cut as the reference
    /// cuts it: a wall standing up is met where its corners stand,
    /// rounded half up; a slanted edge at `t` from its corner of the
    /// higher number; a corner on the plane cut off toward zero; and the
    /// outline moved by the copy's shift.
    #[test]
    fn a_cut_mesh_is_cut_with_the_reference_s_arithmetic() {
        // A wedge, x and y in coordinate units, z in millimetres: its
        // corner at (2.5, 0) leans over to (12.5, 0) at the top.
        let mesh =
            Mesh::from_triangle_soup(cuboid([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).into_iter().map(
                |t| {
                    t.map(|[x, y, z]| {
                        [
                            x * 1_000.5 + if z > 0.5 { 12.5 } else { 2.5 },
                            y * 1_000.0,
                            z,
                        ]
                    })
                },
            ));
        let cut = SlicingMesh {
            mesh,
            shift: [100, -50],
            cavity: None,
            exact: Vec::new(),
            ends_at: None,
        };
        let at = |z: f64| {
            let mut xs: Vec<i64> = slice_cut(&cut, &[z])[0].polygons[0]
                .points
                .iter()
                .map(|p| p.x)
                .collect();
            xs.sort_unstable();
            xs.dedup();
            xs
        };
        // Halfway up: 2.5 + 5 = 7.5 rounds up to 8, 1003 + 5 = 1008.
        assert_eq!(at(0.5), [108, 1108]);
        // On the top: its corners as they are, 12.5 and 1013 cut down.
        assert_eq!(at(1.0), [112, 1113]);
        // Planes are taken in single precision.
        assert_eq!(slice_cut(&cut, &[0.5])[0].z, 0.5);
        let y = slice_cut(&cut, &[0.5])[0].polygons[0]
            .points
            .iter()
            .map(|p| p.y)
            .max();
        assert_eq!(y, Some(950));
    }

    #[test]
    fn cube_gives_one_outer_contour_per_layer() {
        let mesh = Mesh::from_triangle_soup(cube(0.0, 10.0));
        let layers = slice(&mesh, &layer_planes(0.0, 10.0, 0.2, 0.2));
        assert_eq!(layers.len(), 50);
        for layer in &layers {
            assert_eq!(layer.open_chains, 0);
            assert_eq!(areas(layer), vec![100.0], "z = {}", layer.z);
        }
    }

    #[test]
    fn an_outline_that_lost_a_corner_does_not_agree_with_the_cuts() {
        let mesh = Mesh::from_triangle_soup(cube(-1.0, 1.0));
        let all: Vec<u32> = (0..12)
            .filter(|&t| {
                let up = mesh.triangle(t as usize).map(|corner| corner[2] > 0.0);
                up.contains(&true) && up.contains(&false)
            })
            .collect();
        let mut polygons = slice(&mesh, &[0.5])[0].polygons.clone();
        assert!(agrees_with_cuts(&mesh, 0.5, &all, None, &polygons));
        polygons[0].points.remove(2);
        assert!(!agrees_with_cuts(&mesh, 0.5, &all, None, &polygons));
        assert!(!agrees_with_cuts(&mesh, 0.5, &all, None, &[]));
    }

    #[test]
    fn cavity_comes_out_as_a_clockwise_hole() {
        let mut soup = cube(0.0, 10.0);
        soup.extend(inverted(cube(2.0, 8.0)));
        let layers = slice(&Mesh::from_triangle_soup(soup), &[1.0, 5.0]);
        assert_eq!(areas(&layers[0]), vec![100.0]);
        let mut middle = areas(&layers[1]);
        middle.sort_by(f64::total_cmp);
        assert_eq!(middle, vec![-36.0, 100.0]);
    }

    #[test]
    fn what_faces_down_is_laid_on_the_layers_it_hangs_over() {
        let cut = |triangles: &[edge_mesh::Triangle]| {
            let mut cut = SlicingMesh::at([1_000_000, 0]);
            let mesh = Mesh::from_triangle_soup(triangles.to_vec());
            cut.append(&mesh, &edge_mesh::Transform::IDENTITY);
            cut
        };
        // A square face 1 mm up, facing down; and one facing up.
        let down: Vec<edge_mesh::Triangle> = vec![
            [[0.0, 0.0, 1.0], [0.0, 2.0, 1.0], [2.0, 2.0, 1.0]],
            [[0.0, 0.0, 1.0], [2.0, 2.0, 1.0], [2.0, 0.0, 1.0]],
        ];
        let up: Vec<edge_mesh::Triangle> = down.iter().map(|[a, b, c]| [*a, *c, *b]).collect();
        let area = |pieces: &[Polygon]| -> f64 {
            edge_clip::union(pieces)
                .unwrap()
                .iter()
                .map(ExPolygon::area_mm2)
                .sum()
        };
        let planes = [0.1, 0.3, 0.5, 0.7, 0.9, 1.1, 1.3];
        for (index, pieces) in facing_down(&cut(&down), &planes).iter().enumerate() {
            let expected = if index == 5 { 4.0 } else { 0.0 };
            assert!((area(pieces) - expected).abs() < 1e-6, "{index}");
        }
        assert!(facing_down(&cut(&up), &planes).iter().all(Vec::is_empty));
        // On a plane it goes with the one over it, where the part begins.
        let laid = facing_down(&cut(&down), &[0.5, 1.0, 1.5]);
        assert_eq!(laid.iter().map(Vec::len).collect::<Vec<_>>(), [0, 0, 2]);
        // A face leaning out as it goes down is laid out in strips, one
        // a layer, each as wide as the face is in the layer's slab.
        let leaning: Vec<edge_mesh::Triangle> = vec![
            [[0.0, 0.0, 0.0], [1.0, 2.0, 1.0], [1.0, 0.0, 1.0]],
            [[0.0, 0.0, 0.0], [0.0, 2.0, 0.0], [1.0, 2.0, 1.0]],
        ];
        let laid = facing_down(&cut(&leaning), &planes);
        assert!((area(&laid[1]) - 0.4).abs() < 1e-6);
        let all: f64 = laid.iter().map(|pieces| area(pieces)).sum();
        assert!((all - 2.0).abs() < 1e-6, "{all}");
    }

    /// What is painted under a part ends on the corners of its layers, to
    /// the last unit: tips are set from there.
    #[test]
    fn painted_faces_end_on_the_corners_of_the_layers() {
        // A cone standing on its tip, its corners no whole numbers.
        let ring = |at: usize, r: f32, z: f32| {
            let turn = (at % 24) as f32 * std::f32::consts::TAU / 24.0;
            [r * turn.cos(), r * turn.sin(), z]
        };
        let side: Vec<edge_mesh::Triangle> = (0..24)
            .flat_map(|at| {
                let (low, high) = (|at| ring(at, 3.1, 0.0), |at| ring(at, 14.3, 9.7));
                [
                    [low(at), low(at + 1), high(at + 1)],
                    [low(at), high(at + 1), high(at)],
                ]
            })
            .collect();
        let mut solid = side.clone();
        for at in 0..24 {
            solid.push([[0.0, 0.0, 0.0], ring(at + 1, 3.1, 0.0), ring(at, 3.1, 0.0)]);
            solid.push([
                [0.0, 0.0, 9.7],
                ring(at, 14.3, 9.7),
                ring(at + 1, 14.3, 9.7),
            ]);
        }
        let cut = |triangles: Vec<edge_mesh::Triangle>| {
            let mut cut = SlicingMesh::at([125_000_000, 117_300_001]);
            cut.append(
                &Mesh::from_triangle_soup(triangles),
                &edge_mesh::Transform::IDENTITY,
            );
            cut
        };
        let planes: Vec<f64> = (0..48).map(|at| 0.1 + 0.2 * f64::from(at)).collect();
        let painted = facing_down(&cut(side), &planes);
        for (layer, pieces) in slice_cut(&cut(solid), &planes).iter().zip(&painted).skip(1) {
            let corners: std::collections::HashSet<Point2> = pieces
                .iter()
                .flat_map(|piece| piece.points.iter().copied())
                .collect();
            for corner in layer.polygons.iter().flat_map(|ring| &ring.points) {
                assert!(corners.contains(corner), "{corner:?} at {}", layer.z);
            }
        }
    }

    #[test]
    fn plane_through_vertices_cuts_the_face_below_it() {
        let mesh = Mesh::from_triangle_soup(cube(0.0, 10.0));
        let layers = slice(&mesh, &[0.0, 10.0, 10.5]);
        assert!(layers[0].polygons.is_empty());
        assert_eq!(areas(&layers[1]), vec![100.0]);
        assert_eq!(layers[1].polygons[0].points.len(), 4);
        assert!(layers[2].polygons.is_empty());
    }

    #[test]
    fn shells_touching_along_an_edge_both_close() {
        // The vertical edge at x = y = 1 belongs to four triangles.
        let mut soup = cuboid([0.0; 3], [1.0; 3]);
        soup.extend(cuboid([1.0, 1.0, 0.0], [2.0, 2.0, 1.0]));
        let layers = slice(&Mesh::from_triangle_soup(soup), &[0.5]);
        assert_eq!(layers[0].open_chains, 0);
        assert_eq!(areas(&layers[0]).iter().sum::<f64>(), 2.0);
        assert!(areas(&layers[0]).iter().all(|&area| area > 0.0));
    }

    fn shapes(layer: &LayerRegions) -> Vec<(f64, usize)> {
        layer
            .regions
            .iter()
            .map(|region| (region.area_mm2(), region.holes.len()))
            .collect()
    }

    #[test]
    fn regions_pair_holes_with_contours_and_merge_overlaps() {
        let mut hollow = cube(0.0, 10.0);
        hollow.extend(inverted(cube(2.0, 8.0)));
        hollow.extend(cuboid([8.0, 8.0, 0.0], [14.0, 14.0, 10.0]));
        let mesh = Mesh::from_triangle_soup(hollow);
        let body = Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        let layers = slice_regions(&[body], &[1.0, 5.0], 0).unwrap();
        // Two overlapping boxes: 100 + 36 - 4 shared.
        assert_eq!(shapes(&layers[0]), [(132.0, 0)]);
        assert_eq!(shapes(&layers[1]), [(96.0, 1)]);
        assert_eq!(layers[1].z, 5.0);
    }

    #[test]
    fn negative_volume_carves_only_its_own_body() {
        let block = Mesh::from_triangle_soup(cube(0.0, 10.0));
        // Reaches past the block into where the neighbour stands.
        let drill = Mesh::from_triangle_soup(cuboid([4.0, 4.0, 2.0], [16.0, 6.0, 20.0]));
        let neighbour = Mesh::from_triangle_soup(cuboid([12.0, 0.0, 0.0], [20.0, 10.0, 10.0]));
        let bodies = [
            Body {
                solid: &block,
                negative: Some(&drill),
                filament: 1,
                cut: None,
            },
            Body {
                solid: &neighbour,
                negative: None,
                filament: 1,
                cut: None,
            },
        ];
        let layers = slice_regions(&bodies, &[1.0, 5.0], 0).unwrap();
        // Below the drill both are whole; at z = 5 the block loses a 6 x 2 slot.
        let sorted = |layer: &LayerRegions| {
            let mut all = shapes(layer);
            all.sort_by(|a, b| b.0.total_cmp(&a.0));
            all
        };
        assert_eq!(sorted(&layers[0]), [(100.0, 0), (80.0, 0)]);
        assert_eq!(sorted(&layers[1]), [(88.0, 0), (80.0, 0)]);
        assert!(layers.iter().all(|layer| layer.open_chains == 0));
    }

    /// Several closed shells as one mesh.
    fn together(shells: &[Mesh]) -> Mesh {
        let mut all = Mesh::default();
        for shell in shells {
            let first = all.vertices.len() as u32;
            all.vertices.extend(&shell.vertices);
            (all.triangles).extend(shell.triangles.iter().map(|ids| ids.map(|v| v + first)));
        }
        all
    }

    #[test]
    fn a_slicing_mode_says_what_of_shells_through_one_another_is_material() {
        let shell = |low, high| Mesh::from_triangle_soup(cuboid(low, high));
        // 20 mm square, with a post through it that runs as it does and a
        // hole that runs the other way, 4 and 2 mm square.
        let mut hole = shell([12.0, 12.0, 0.0], [14.0, 14.0, 5.0]);
        for ids in &mut hole.triangles {
            ids.reverse();
        }
        let mesh = together(&[
            shell([0.0, 0.0, 0.0], [20.0, 20.0, 5.0]),
            shell([4.0, 4.0, 0.0], [8.0, 8.0, 5.0]),
            hole,
        ]);
        let body = Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        let area = |mode, vase: &[Option<usize>]| -> Vec<(usize, f64)> {
            let making = Making {
                closing_radius: 49_000,
                mode,
                smaller_carves: false,
            };
            (slice_regions_vase(&[body], &[1.0, 2.0], making, vase)
                .unwrap()
                .iter())
            .map(|layer| {
                assert_eq!(layer.regions.len(), 1);
                let region = &layer.regions[0];
                let holes: f64 = region.holes.iter().map(Polygon::signed_area_mm2).sum();
                let area = region.contour.signed_area_mm2() + holes;
                (region.holes.len(), (area * 100.0).round() / 100.0)
            })
            .collect()
        };
        assert_eq!(area(SlicingMode::Regular, &[]), [(1, 396.0); 2]);
        assert_eq!(area(SlicingMode::EvenOdd, &[]), [(2, 380.0); 2]);
        assert_eq!(area(SlicingMode::CloseHoles, &[]), [(0, 400.0); 2]);
        // A vase above its first layer.
        assert_eq!(
            area(SlicingMode::EvenOdd, &[Some(1)]),
            [(2, 380.0), (0, 400.0)]
        );
    }

    #[test]
    fn a_vase_keeps_what_overlaps_its_largest_outline_and_nothing_beside_it() {
        let shell = |low, high| Mesh::from_triangle_soup(cuboid(low, high));
        // 10 mm square with a block half in its side, and one standing apart.
        let mesh = together(&[
            shell([0.0, 0.0, 0.0], [10.0, 10.0, 5.0]),
            shell([8.0, 2.0, 0.0], [12.0, 6.0, 5.0]),
            shell([20.0, 0.0, 0.0], [25.0, 5.0, 5.0]),
        ]);
        let body = Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        let layers = slice_regions_vase(&[body], &[1.0, 2.0], 49_000, &[Some(1)]).unwrap();
        let areas = |layer: &LayerRegions| -> Vec<f64> {
            (layer.regions.iter())
                .map(|region| (region.contour.signed_area_mm2() * 100.0).round() / 100.0)
                .collect()
        };
        let mut below = areas(&layers[0]);
        below.sort_by(f64::total_cmp);
        assert_eq!(below, [25.0, 108.0]);
        assert_eq!(areas(&layers[1]), [108.0]);
    }

    #[test]
    fn closing_radius_joins_parts_that_almost_touch() {
        let mut soup = cube(0.0, 10.0);
        soup.extend(cuboid([10.05, 0.0, 0.0], [20.0, 10.0, 10.0]));
        let mesh = Mesh::from_triangle_soup(soup);
        let body = Body {
            solid: &mesh,
            negative: None,
            filament: 1,
            cut: None,
        };
        let open = slice_regions(&[body], &[5.0], 0).unwrap();
        assert_eq!(open[0].regions.len(), 2);
        let closed = slice_regions(&[body], &[5.0], edge_geom::scaled(0.049)).unwrap();
        assert_eq!(shapes(&closed[0]), [(200.0, 0)]);
    }

    #[test]
    fn missing_face_is_reported_not_closed() {
        let mut soup = cube(0.0, 10.0);
        soup.truncate(10); // removes the +x side
        let layers = slice(&Mesh::from_triangle_soup(soup), &[5.0]);
        assert!(layers[0].polygons.is_empty());
        assert!(layers[0].open_chains > 0);
    }

    #[test]
    fn a_missing_triangle_costs_no_outline() {
        // Each of a box's twelve triangles taken away in turn: a cut is
        // whole where the side it opens is crossed by less than 2 mm of
        // hole, or the rest of that side's cut is still there.
        for gone in 0..12 {
            let mut soup = cube(0.0, 1.5);
            soup.remove(gone);
            let layers = slice(&Mesh::from_triangle_soup(soup), &[0.2, 0.75, 1.3]);
            for layer in &layers {
                assert_eq!(layer.open_chains, 0, "{gone} at {}", layer.z);
                let whole = areas(layer);
                assert_eq!(whole.len(), 1, "{gone} at {}", layer.z);
                assert!((whole[0] - 2.25).abs() < 1e-6, "{gone}: {whole:?}");
            }
        }
    }

    #[test]
    fn corners_that_are_not_shared_make_the_same_outline() {
        // Every triangle with corners of its own, as some files have them.
        let shared = Mesh::from_triangle_soup(cube(0.0, 10.0));
        let apart = Mesh {
            vertices: (shared.triangles.iter().flatten())
                .map(|&corner| shared.vertices[corner as usize])
                .collect(),
            triangles: (0..shared.triangles.len() as u32)
                .map(|at| [3 * at, 3 * at + 1, 3 * at + 2])
                .collect(),
        };
        let layers = slice(&apart, &[0.5, 5.0, 9.9]);
        for layer in &layers {
            assert_eq!(layer.open_chains, 0);
            assert_eq!(areas(layer), [100.0]);
        }
    }

    #[test]
    fn a_triangle_turned_round_costs_no_outline() {
        for turned in 0..12 {
            let mut soup = cube(0.0, 10.0);
            soup[turned].swap(1, 2);
            let layers = slice(&Mesh::from_triangle_soup(soup), &[2.0, 5.0, 9.0]);
            for layer in &layers {
                assert_eq!(layer.open_chains, 0, "{turned}");
                assert_eq!(areas(layer), [100.0], "{turned}");
            }
        }
    }

    #[test]
    fn a_hole_with_turned_triangles_stays_a_hole() {
        // Every one, two or three of the inner box's walls turned, in a
        // mesh given as it is.
        for turned in 0..12 {
            let mut soup = cube(0.0, 10.0);
            soup.extend(inverted(cuboid([2.0; 3], [8.0; 3])));
            for at in [turned, (turned + 5) % 12, (turned + 7) % 12] {
                soup[12 + at].swap(1, 2);
            }
            for layer in slice(&Mesh::from_triangle_soup(soup), &[3.0, 5.0, 7.0]) {
                assert_eq!(layer.open_chains, 0, "{turned}");
                let mut both = areas(&layer);
                both.sort_by(f64::total_cmp);
                assert_eq!(both, [-36.0, 100.0], "{turned} at {}", layer.z);
            }
        }
    }

    #[test]
    fn pieces_turned_and_apart_make_a_wall_and_its_hole() {
        // No corner shared, each triangle up to a tenth of a millimetre off
        // its place and every third turned: both outlines are put together
        // across the gaps, and the inner one is still a hole.
        let mut soup = cube(0.0, 10.0);
        soup.extend(inverted(cuboid([2.0; 3], [8.0; 3])));
        for (at, triangle) in soup.iter_mut().enumerate() {
            let off = [(at * 7 % 11) as f32 / 110.0, (at * 5 % 11) as f32 / 110.0];
            for corner in triangle.iter_mut() {
                corner[0] += off[0];
                corner[1] += off[1];
            }
            if at % 3 == 0 {
                triangle.swap(1, 2);
            }
        }
        for layer in slice(&Mesh::from_triangle_soup(soup), &[3.0, 5.0, 7.0]) {
            assert_eq!(layer.open_chains, 0, "{}", layer.z);
            let mut both = areas(&layer);
            both.sort_by(f64::total_cmp);
            assert_eq!(both.len(), 2, "{both:?}");
            assert!((both[0] + 36.0).abs() < 1.5, "{both:?}");
            assert!((both[1] - 100.0).abs() < 2.0, "{both:?}");
        }
    }

    #[test]
    fn output_does_not_depend_on_thread_count() {
        let mut soup = Vec::new();
        for i in 0..40 {
            let at = i as f32 * 3.0;
            soup.extend(cuboid([at, 0.0, 0.0], [at + 2.0, 2.0, 1.0 + i as f32]));
        }
        let mesh = Mesh::from_triangle_soup(soup);
        let planes = layer_planes(0.0, 41.0, 0.2, 0.2);
        let run = |threads| {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap();
            pool.install(|| slice(&mesh, &planes))
                .into_iter()
                .map(|layer| layer.polygons)
                .collect::<Vec<_>>()
        };
        assert_eq!(run(1), run(8));
    }

    #[test]
    fn slices_are_simplified_by_the_tolerance_each_body_by_itself() {
        // A block whose front bows out by 2 um in the middle: within the
        // 2.5 um tolerance, so the bend goes; 10 um is kept.
        let bowed = |bow: f32| {
            edge_mesh::primitives::prism(
                &[(
                    vec![
                        [0.0, 0.0],
                        [5.0, -bow],
                        [10.0, 0.0],
                        [10.0, 10.0],
                        [0.0, 10.0],
                    ],
                    Vec::new(),
                )],
                0.0,
                10.0,
            )
            .unwrap()
        };
        let (slight, marked) = (bowed(0.002), bowed(0.01));
        let tolerance = edge_geom::scaled(0.0025);
        let count = |mesh: &Mesh, simplify: Coord| {
            let body = Body {
                solid: mesh,
                negative: None,
                filament: 1,
                cut: None,
            };
            let layers =
                slice_regions_by_object(&[body], &[Some(0)], &[5.0], 0, &[], simplify).unwrap();
            layers[0].regions[0].contour.points.len()
        };
        assert_eq!(count(&slight, 0), 5);
        assert_eq!(count(&slight, tolerance), 4);
        assert_eq!(count(&marked, tolerance), 5);
        // Two bodies of one object are each simplified before they are
        // put together.
        let other = Mesh::from_triangle_soup(cuboid([20.0, 0.0, 0.0], [30.0, 10.0, 10.0]));
        let bodies = [&slight, &other].map(|solid| Body {
            solid,
            negative: None,
            filament: 1,
            cut: None,
        });
        let layers =
            slice_regions_by_object(&bodies, &[Some(0), Some(0)], &[5.0], 0, &[], tolerance)
                .unwrap();
        let mut points: Vec<usize> = (layers[0].regions.iter())
            .map(|region| region.contour.points.len())
            .collect();
        points.sort_unstable();
        assert_eq!(points, [4, 4]);
    }

    #[test]
    fn closing_joins_neither_the_parts_of_one_object_nor_two_objects() {
        // The reference closes each part by itself: two parts 0.05 mm
        // apart stay two outlines (gap1.3mf, measured), in one object as
        // in two.
        let (left, right) = (
            Mesh::from_triangle_soup(cube(0.0, 10.0)),
            Mesh::from_triangle_soup(cuboid([10.05, 0.0, 0.0], [20.0, 10.0, 10.0])),
        );
        let bodies = [&left, &right].map(|solid| Body {
            solid,
            negative: None,
            filament: 1,
            cut: None,
        });
        let radius = edge_geom::scaled(0.049);
        for objects in [[Some(0), Some(0)], [Some(0), Some(1)]] {
            let layers =
                slice_regions_by_object(&bodies, &objects, &[5.0], radius, &[], 0).unwrap();
            let mut apart = shapes(&layers[0]);
            apart.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(apart, [(99.5, 0), (100.0, 0)], "{objects:?}");
        }
        // Parts that overlap or touch are one region, objects are not: walls
        // run between them.
        let over = Mesh::from_triangle_soup(cuboid([5.0, 0.0, 0.0], [15.0, 10.0, 10.0]));
        let bodies = [&left, &over].map(|solid| Body {
            solid,
            negative: None,
            filament: 1,
            cut: None,
        });
        let cut = |bodies: &[Body<'_>], objects: [Option<usize>; 2]| {
            let layers = slice_regions_by_object(bodies, &objects, &[5.0], radius, &[], 0);
            shapes(&layers.unwrap()[0])
        };
        assert_eq!(cut(&bodies, [Some(0); 2]), [(150.0, 0)]);
        assert_eq!(cut(&bodies, [Some(0), Some(1)]), [(100.0, 0); 2]);
        let beside = Mesh::from_triangle_soup(cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]));
        let bodies = [&left, &beside].map(|solid| Body {
            solid,
            negative: None,
            filament: 1,
            cut: None,
        });
        assert_eq!(cut(&bodies, [Some(0); 2]), [(200.0, 0)]);
        assert_eq!(cut(&bodies, [Some(0), Some(1)]), [(100.0, 0); 2]);
    }

    #[test]
    fn parts_of_one_region_that_touch_are_one() {
        // A face shared by two parts in one filament leaves no seam
        // (`slices_to_regions` closes a region's parts by `EPSILON`).
        let (left, right) = (
            Mesh::from_triangle_soup(cube(0.0, 10.0)),
            Mesh::from_triangle_soup(cuboid([10.0, 0.0, 0.0], [20.0, 10.0, 10.0])),
        );
        let bodies = [&left, &right].map(|solid| Body {
            solid,
            negative: None,
            filament: 1,
            cut: None,
        });
        let layers = slice_regions(&bodies, &[5.0], edge_geom::scaled(0.049)).unwrap();
        assert_eq!(shapes(&layers[0]), [(200.0, 0)]);
        assert_eq!(layers[0].regions[0].contour.points.len(), 4);
    }

    #[test]
    fn each_part_is_closed_by_itself() {
        // A notch 0.05 mm wide in one part is closed; the same gap between
        // two parts is not.
        let notched = Mesh::from_triangle_soup({
            let mut soup = cuboid([0.0; 3], [10.0, 4.0, 10.0]);
            soup.extend(cuboid([0.0, 4.05, 0.0], [10.0, 10.0, 10.0]));
            soup.extend(cuboid([9.0, 3.0, 0.0], [10.0, 5.0, 10.0]));
            soup
        });
        let body = Body {
            solid: &notched,
            negative: None,
            filament: 1,
            cut: None,
        };
        let layers = slice_regions(&[body], &[5.0], edge_geom::scaled(0.049)).unwrap();
        let closed = shapes(&layers[0]);
        assert_eq!(closed.len(), 1);
        assert!(
            (closed[0].0 - 100.0).abs() < 1e-6 && closed[0].1 == 0,
            "{closed:?}"
        );
    }
}

#[cfg(test)]
mod filament_tests {
    use edge_geom::unscaled;
    use edge_mesh::primitives::cuboid;

    use super::*;

    fn block(min: [f32; 3], max: [f32; 3]) -> Mesh {
        Mesh::from_triangle_soup(cuboid(min, max))
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        regions.iter().map(ExPolygon::area_mm2).sum()
    }

    #[test]
    fn one_filament_needs_no_sharing_out() {
        let (a, b) = (
            block([0.0; 3], [10.0; 3]),
            block([20.0, 0.0, 0.0], [30.0, 10.0, 10.0]),
        );
        let bodies = [&a, &b].map(|solid| Body {
            solid,
            negative: None,
            filament: 3,
            cut: None,
        });
        let layers = slice_regions(&bodies, &[5.0], 0).unwrap();
        assert_eq!(layers[0].regions.len(), 2);
        assert!(layers[0].by_filament.is_empty());
    }

    #[test]
    fn material_is_shared_out_among_its_filaments() {
        // Two blocks side by side that overlap by 2 mm, and a third apart.
        let left = block([0.0; 3], [10.0; 3]);
        let right = block([8.0, 0.0, 0.0], [20.0, 10.0, 10.0]);
        let apart = block([40.0, 0.0, 0.0], [50.0, 10.0, 10.0]);
        let bodies = [(&left, 1), (&right, 2), (&apart, 1)].map(|(solid, filament)| Body {
            solid,
            negative: None,
            filament,
            cut: None,
        });
        let layers = slice_regions(&bodies, &[5.0], 0).unwrap();
        let layer = &layers[0];
        assert!((area(&layer.regions) - 300.0).abs() < 1e-6);
        // In ascending order of filament, and adding up to the whole.
        assert_eq!(
            layer
                .by_filament
                .iter()
                .map(|(f, _)| *f)
                .collect::<Vec<_>>(),
            [1, 2]
        );
        let (first, second) = (&layer.by_filament[0].1, &layer.by_filament[1].1);
        // The overlap goes to the higher filament.
        assert!((area(second) - 120.0).abs() < 1e-6, "{}", area(second));
        assert!((area(first) - 180.0).abs() < 1e-6, "{}", area(first));
        let reach = first
            .iter()
            .flat_map(|region| &region.contour.points)
            .map(|p| unscaled(p.x))
            .filter(|x| *x < 30.0)
            .fold(f64::MIN, f64::max);
        assert!((reach - 8.0).abs() < 1e-6, "filament 1 reaches {reach}");
        assert!(edge_clip::intersection(first, second).unwrap().is_empty());
    }

    #[test]
    fn a_crack_between_filaments_stays_open_for_both() {
        // Blocks 0.05 mm apart: each is closed by itself, so neither
        // reaches into the crack (the reference put both walls 0.21 mm
        // either side of a face two filaments share, measured).
        let left = block([0.0; 3], [10.0; 3]);
        let right = block([10.05, 0.0, 0.0], [20.0, 10.0, 10.0]);
        let bodies = [(&left, 1), (&right, 2)].map(|(solid, filament)| Body {
            solid,
            negative: None,
            filament,
            cut: None,
        });
        let layers = slice_regions(&bodies, &[5.0], edge_geom::scaled(0.049)).unwrap();
        let layer = &layers[0];
        assert_eq!(layer.regions.len(), 2);
        assert!((area(&layer.by_filament[0].1) - 100.0).abs() < 1e-9);
        assert!((area(&layer.by_filament[1].1) - 99.5).abs() < 1e-9);
    }

    #[test]
    fn filaments_that_touch_keep_their_faces_and_are_one_outline() {
        let left = block([0.0; 3], [10.0; 3]);
        let right = block([10.0, 0.0, 0.0], [20.0, 10.0, 10.0]);
        let bodies = [(&left, 1), (&right, 2)].map(|(solid, filament)| Body {
            solid,
            negative: None,
            filament,
            cut: None,
        });
        let layers = slice_regions(&bodies, &[5.0], edge_geom::scaled(0.049)).unwrap();
        let layer = &layers[0];
        assert_eq!(layer.regions.len(), 1);
        assert!((area(&layer.regions) - 200.0).abs() < 1e-6);
        for (at, (_, own)) in layer.by_filament.iter().enumerate() {
            assert!((area(own) - 100.0).abs() < 1e-9);
            let xs: Vec<f64> = own[0]
                .contour
                .points
                .iter()
                .map(|p| unscaled(p.x))
                .collect();
            let (low, high) = (
                xs.iter().copied().fold(f64::MAX, f64::min),
                xs.iter().copied().fold(f64::MIN, f64::max),
            );
            assert_eq!((low, high), (10.0 * at as f64, 10.0 * (at + 1) as f64));
        }
    }

    #[test]
    fn the_smaller_part_has_the_overlap_wherever_it_stands_if_asked() {
        // A small block inside a plate, listed before it and after it
        // (`enable_order_independent_overlap_carving`).
        let plate = block([0.0; 3], [20.0, 20.0, 10.0]);
        let small = block([5.0, 5.0, 0.0], [10.0, 10.0, 10.0]);
        let areas = |first: &Mesh, second: &Mesh, smaller_carves| {
            let bodies = [(first, 1), (second, 2)].map(|(solid, filament)| Body {
                solid,
                negative: None,
                filament,
                cut: None,
            });
            let making = Making {
                smaller_carves,
                ..Making::default()
            };
            let layers = slice_regions(&bodies, &[5.0], making).unwrap();
            (layers[0].by_filament.iter())
                .map(|(filament, own)| (*filament, area(own).round() as i64))
                .collect::<Vec<_>>()
        };
        assert_eq!(areas(&plate, &small, true), [(1, 375), (2, 25)]);
        assert_eq!(areas(&small, &plate, true), [(1, 25), (2, 375)]);
        // The later one otherwise, which leaves nothing of the small one.
        assert_eq!(areas(&plate, &small, false), [(1, 375), (2, 25)]);
        assert_eq!(areas(&small, &plate, false), [(2, 400)]);
        // Of two alike the later one still.
        assert_eq!(areas(&plate, &plate, true), [(2, 400)]);
    }

    #[test]
    fn the_later_part_has_the_overlap_whatever_its_filament() {
        // The reference carves each earlier part by every later one
        // (`slices_to_regions`), not by filament number.
        let first = block([0.0; 3], [10.0; 3]);
        let second = block([8.0, 0.0, 0.0], [20.0, 10.0, 10.0]);
        let bodies = [(&first, 2), (&second, 1)].map(|(solid, filament)| Body {
            solid,
            negative: None,
            filament,
            cut: None,
        });
        let layers = slice_regions(&bodies, &[5.0], 0).unwrap();
        let layer = &layers[0];
        assert!((area(&layer.by_filament[0].1) - 120.0).abs() < 1e-6);
        assert!((area(&layer.by_filament[1].1) - 80.0).abs() < 1e-6);
    }
}
