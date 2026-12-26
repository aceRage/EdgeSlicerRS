//! A painted part split by its colours: each painted colour becomes a solid
//! of its own, as deep as asked, in the place it was painted on, and the
//! rest stays the part (ColorSplit.cpp, ColorSplitShell.cpp,
//! ColorSplitPartition.cpp).
//!
//! Where a colour is painted, the surface is taken inwards to a closed
//! shell ([`shells`]); the shells of a colour are united and cut out of the
//! part, the lowest filament first. Together the pieces are the part again.
//!
//! The reference still has this but no longer offers it: its "By painted
//! colour" opens "Paint Split", a tool that cuts out one painted region
//! after another in several ways, which is not here yet.

use std::collections::BTreeMap;

use edge_mesh::boolean::{Op, Solid};
use edge_mesh::raycast::Tree;
use edge_mesh::selector::{Selector, Topology};
use edge_mesh::{Mesh, Transform};
use rayon::prelude::*;

use edge_config::Settings;
use edge_paint::depth;
use edge_perimeter::WallSettings;

use crate::Failure;

mod shells;
#[cfg(test)]
mod tests;

/// How deep the colours go, in mm of the split's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Depths {
    /// None: to the middle of the part.
    pub(crate) depth: Option<f64>,
    /// An outer wall's width and spacing.
    pub(crate) wall_stack: f64,
    /// How deep a flat top, and a flat bottom, goes at most.
    pub(crate) cap_top: f64,
    pub(crate) cap_bottom: f64,
    pub(crate) layer: f64,
}

impl Depths {
    /// The depths that `settings`, a part's own over the plate's, let paint
    /// in `filaments` go to, `asked` in place of the setting where it is
    /// given (`color_split_depths`). The filament with the widest walls
    /// counts.
    pub(crate) fn of(
        settings: &Settings,
        filaments: &[usize],
        asked: Option<f64>,
    ) -> Result<Depths, Failure> {
        let layer = settings.float("layer_height")?.unwrap_or(0.2);
        let mode = settings.text("paint_depth_mode").unwrap_or("unlimited");
        let mode = depth::Mode::parse(mode)
            .ok_or_else(|| format!("paint_depth_mode \"{mode}\" is not known."))?;
        let count = settings.integer("paint_depth_walls")?.unwrap_or(3);
        let mm = settings.float("paint_depth_mm")?.unwrap_or(0.0);
        let nozzles: Vec<f64> = (settings.floats("nozzle_diameter")?.unwrap_or_default())
            .into_iter()
            .flatten()
            .collect();
        let mut walls = WallSettings::from_settings(settings)?;
        let (mut band, mut wall_stack) = (0.0_f32, 0.0_f32);
        for &filament in filaments {
            if let Some(&nozzle) = nozzles.get(filament.max(1) - 1).or(nozzles.last()) {
                walls.nozzle_diameter = nozzle;
            }
            let params = walls.params(layer, false)?;
            let (width, spacing) = (params.outer.width as f32, params.outer.spacing as f32);
            let inner = params.inner.spacing as f32;
            let mut theirs = depth::band_mm(mode, count, mm, width, spacing, inner);
            if params.arachne.is_none() {
                theirs = depth::band_classic_floor_mm(theirs, width, spacing);
            }
            band = band.max(theirs);
            wall_stack = wall_stack.max(width + spacing);
        }
        // As thick as the solid layers there, a layer at least.
        let cap = |layers: &str, thickness: &str| -> Result<f64, Failure> {
            let count = settings.integer(layers)?.unwrap_or(0);
            if count <= 0 {
                return Ok(layer);
            }
            let thickness = settings.float(thickness)?.unwrap_or(0.0);
            let spanned = (thickness / layer - 1e-4).ceil();
            Ok(layer * spanned.max(count as f64))
        };
        let bounded = mode != depth::Mode::Unlimited;
        Ok(Depths {
            depth: asked.or(bounded.then_some(f64::from(band))),
            wall_stack: f64::from(wall_stack),
            cap_top: cap("top_shell_layers", "top_shell_thickness")?,
            cap_bottom: cap("bottom_shell_layers", "bottom_shell_thickness")?,
            layer,
        })
    }

    /// Whether the colours stop somewhere short of the middle.
    pub(crate) fn is_bounded(&self) -> bool {
        self.depth.is_some()
    }

    fn scaled(self, by: f64) -> Depths {
        Depths {
            depth: self.depth.map(|depth| depth * by),
            wall_stack: self.wall_stack * by,
            cap_top: self.cap_top * by,
            cap_bottom: self.cap_bottom * by,
            layer: self.layer * by,
        }
    }
}

/// A part split by its colours, in its own coordinates.
#[derive(Debug, Default)]
pub(crate) struct Split {
    /// What stays in the part's own filament; none when all of it went.
    pub(crate) body: Option<Mesh>,
    /// The solid of each colour, by filament.
    pub(crate) pieces: Vec<(u8, Mesh)>,
    /// What went otherwise than painted, in words for a person.
    pub(crate) notes: Vec<String>,
}

/// The surface of a part with the filament each triangle is painted in, 0
/// for the part's own.
pub(crate) struct Surface {
    pub(crate) mesh: Mesh,
    pub(crate) states: Vec<u8>,
}

/// The painted surface, corners in one place made one, unless the mesh is
/// closed as it is: then some may lie in one place and be two all the same.
fn surface(mesh: &Mesh, paint: &[(u32, String)]) -> Result<Surface, Failure> {
    let closed = |mesh: &Mesh| {
        (edge_mesh::split::neighbours(mesh).as_flattened().iter()).all(Option::is_some)
    };
    let mut mesh = mesh.clone();
    if !closed(&mesh) {
        let mut places = rustc_hash::FxHashMap::default();
        let one: Vec<u32> = (mesh.vertices.iter().enumerate())
            .map(|(at, vertex)| {
                *places
                    .entry(vertex.map(|c| (c + 0.0).to_bits()))
                    .or_insert(at as u32)
            })
            .collect();
        for corner in mesh.triangles.as_flattened_mut() {
            *corner = one[*corner as usize];
        }
    }
    let mut selector = Selector::new(&mesh, Topology::of(&mesh));
    let codes = paint.iter().map(|(at, code)| (*at, code.as_str()));
    selector.load_all(codes, u8::MAX);
    let (mut mesh, mut states) = selector.surface();
    // A triangle without a side encloses nothing; its sides are its
    // neighbours' as well.
    if !closed(&mesh) {
        let whole = |t: &[u32; 3]| t[0] != t[1] && t[1] != t[2] && t[2] != t[0];
        let kept: Vec<bool> = mesh.triangles.iter().map(whole).collect();
        let mut keep = kept.iter();
        mesh.triangles.retain(|_| *keep.next().expect("one each"));
        let mut keep = kept.iter();
        states.retain(|_| *keep.next().expect("one each"));
        if !closed(&mesh) {
            return Err("The part is not closed everywhere, so its colours cannot be made solid. Repair it first.".into());
        }
    }
    Ok(Surface { mesh, states })
}

/// Splits `mesh`, a part that stands on the plate by `placed`, by its
/// `paint`. A colour above `filaments` stays the part's own: there is
/// nothing to print it with.
pub(crate) fn split(
    mesh: &Mesh,
    paint: &[(u32, String)],
    placed: &Transform,
    depths: Depths,
    filaments: usize,
) -> Result<Split, Failure> {
    let mut surface = surface(mesh, paint)?;
    let mut notes = Vec::new();
    let mut found = [false; 256];
    for state in &mut surface.states {
        found[usize::from(*state)] = true;
        if usize::from(*state) > filaments {
            *state = 0;
        }
    }
    for state in (filaments + 1..256).filter(|&state| found[state]) {
        notes.push(format!(
            "There is no filament {state}, so what is painted in it stays in the part."
        ));
    }
    if !surface.states.iter().any(|&state| state != 0) {
        notes.insert(0, "The part has no painted colours.".to_owned());
        return Err(notes.join("\n").into());
    }

    let space = Space::of(placed)?;
    let depths = match space {
        Space::Own { scale } => depths.scaled(1.0 / scale),
        Space::Plate { .. } => {
            surface.mesh = moved(&surface.mesh, placed);
            depths
        }
    };
    let mut split = cut(&surface, depths, notes)?;
    if let Space::Plate { back } = space {
        for mesh in (split.body.iter_mut()).chain(split.pieces.iter_mut().map(|(_, mesh)| mesh)) {
            *mesh = moved(mesh, &back);
        }
    }
    Ok(split)
}

fn moved(mesh: &Mesh, by: &Transform) -> Mesh {
    let mut out = Mesh {
        vertices: Vec::with_capacity(mesh.vertices.len()),
        triangles: Vec::with_capacity(mesh.triangles.len()),
    };
    out.append(mesh, by);
    out
}

/// Where the split is worked out (`color_split_space`): in the part's own
/// coordinates where it stands upright and is scaled alike in all
/// directions, which needs no way back; else as it stands on the plate,
/// where up is up and a millimetre one.
enum Space {
    Own { scale: f64 },
    Plate { back: Transform },
}

impl Space {
    fn of(placed: &Transform) -> Result<Space, Failure> {
        let [x, y, z, _] = placed.rows;
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let sides = [x, y, z].map(|side| dot(side, side).sqrt());
        let least = sides.into_iter().fold(f64::INFINITY, f64::min);
        if least <= 1e-9 || placed.determinant().abs() <= 1e-9 * sides.iter().product::<f64>() {
            return Err("The part is scaled to nothing, so it cannot be split.".into());
        }
        let scale = sides[0];
        let near = |a: f64, b: f64, slack: f64| (a - b).abs() < slack;
        let alike = near(sides[1], scale, 1e-6 * scale) && near(sides[2], scale, 1e-6 * scale);
        let square = [dot(x, y), dot(x, z), dot(y, z)]
            .iter()
            .all(|&across| across.abs() < 1e-6 * scale * scale);
        let upright = z[0].abs() < 1e-6 * scale && z[1].abs() < 1e-6 * scale && z[2] > 0.0;
        if alike && square && upright {
            return Ok(Space::Own { scale });
        }
        let back = placed
            .inverse()
            .ok_or("The part is scaled to nothing, so it cannot be split.")?;
        Ok(Space::Plate { back })
    }
}

/// Whether a depth that is right for a part standing on the plate by `one`
/// is right by `other` as well.
pub(crate) fn stand_alike(one: &Transform, other: &Transform) -> bool {
    match (Space::of(one), Space::of(other)) {
        (Ok(Space::Own { scale: a }), Ok(Space::Own { scale: b })) => (a - b).abs() < 1e-6 * a,
        _ => (one.rows.iter().zip(&other.rows))
            .all(|(a, b)| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-6)),
    }
}

/// Cuts each colour's shells out of the part (`partition_by_shells`).
fn cut(surface: &Surface, depths: Depths, mut notes: Vec<String>) -> Result<Split, Failure> {
    let failed = |what: &str, error: &dyn std::fmt::Display| -> Failure {
        format!("The part could not be split by its colours ({what}: {error}).").into()
    };
    let tree = Tree::new(&surface.mesh);
    let mut of_colour: BTreeMap<u8, Vec<Solid>> = BTreeMap::new();
    let shells = shells::build(surface, &tree, depths)
        .map_err(|error| failed("the areas of a colour", &error))?;
    for (state, solid) in shells {
        of_colour.entry(state).or_default().push(solid);
    }
    let whole = Solid::new(&surface.mesh).map_err(|error| failed("the part", &error))?;
    let volume = whole.volume();
    let mut rest = whole;
    let mut pieces: BTreeMap<u8, Mesh> = BTreeMap::new();
    let mut total = 0.0;
    for (state, mut claim) in of_colour {
        // Two and two, so that no large solid is gone over for each small.
        while claim.len() > 1 {
            claim = (claim.par_chunks(2))
                .map(|two| match two {
                    [a, b] => a.boolean(b, Op::Union),
                    _ => Ok(two[0].clone()),
                })
                .collect::<Result<_, _>>()
                .map_err(|error| failed("the areas of a colour", &error))?;
        }
        let claim = &claim[0];
        let piece =
            (rest.boolean(claim, Op::Intersection)).map_err(|error| failed("a colour", &error))?;
        if piece.is_empty() {
            notes.push(format!(
                "Filament {state}: lower filaments take all of what is painted in it."
            ));
            continue;
        }
        rest = (rest.boolean(claim, Op::Difference)).map_err(|error| failed("the rest", &error))?;
        total += piece.volume();
        let piece = piece.mesh().map_err(|error| failed("a colour", &error))?;
        pieces.insert(state, piece);
    }
    total += rest.volume();
    if (total - volume).abs() > 1e-4 * volume.abs() + 1e-9 {
        return Err(failed(
            "the pieces",
            &format!("they come to {total:.3} mm³, the part to {volume:.3} mm³"),
        ));
    }
    let body = match rest.is_empty() {
        true => None,
        false => {
            let rest = rest.mesh().map_err(|error| failed("the rest", &error))?;
            give_islands(rest, &tree, &mut pieces)
        }
    };
    Ok(Split {
        body,
        pieces: pieces.into_iter().collect(),
        notes,
    })
}

/// What is left inside, all round behind colours, goes to the colour that
/// most of its surface touches: nobody would see it. DIFFERS FROM THE
/// REFERENCE for a hollow: a cavity with painted walls counts as such an
/// island there, and is filled.
fn give_islands(rest: Mesh, outside: &Tree, pieces: &mut BTreeMap<u8, Mesh>) -> Option<Mesh> {
    const NEAR: f64 = 1e-4;
    let shells = edge_mesh::split::pieces(&rest);
    if shells.len() < 2 && pieces.is_empty() {
        return Some(rest);
    }
    let bounds = |mesh: &Mesh| {
        let (mut low, mut high) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for vertex in &mesh.vertices {
            for axis in 0..3 {
                low[axis] = low[axis].min(vertex[axis]);
                high[axis] = high[axis].max(vertex[axis]);
            }
        }
        (low, high)
    };
    let hollows: Vec<_> = (shells.iter())
        .filter(|shell| shell.signed_volume() < 0.0)
        .map(bounds)
        .collect();
    let trees: Vec<(u8, Tree)> = (pieces.iter())
        .map(|(state, mesh)| (*state, Tree::new(mesh)))
        .collect();
    let near = |tree: &Tree, at: [f64; 3]| {
        tree.closest_point(at).is_some_and(|(point, ..)| {
            (0..3).map(|k| (point[k] - at[k]).powi(2)).sum::<f64>() < NEAR * NEAR
        })
    };
    let nothing = || Mesh {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    let mut body = nothing();
    let mut given: BTreeMap<u8, Mesh> = BTreeMap::new();
    for shell in &shells {
        let (low, high) = bounds(shell);
        let hollow = |(l, h): &([f32; 3], [f32; 3])| {
            (0..3).all(|axis| low[axis] <= l[axis] && h[axis] <= high[axis])
        };
        let middles = || {
            (0..shell.triangles.len()).map(|at| {
                let corners = shell.triangle(at).map(|corner| corner.map(f64::from));
                let middle =
                    [0, 1, 2].map(|k| (corners[0][k] + corners[1][k] + corners[2][k]) / 3.0);
                let [u, v] = [1, 2].map(|c| [0, 1, 2].map(|k| corners[c][k] - corners[0][k]));
                let across = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                (middle, across.iter().map(|c| c * c).sum::<f64>().sqrt())
            })
        };
        let inside = shell.signed_volume() > 0.0
            && !hollows.iter().any(hollow)
            && !middles().any(|(middle, _)| near(outside, middle));
        let taker = inside.then(|| {
            let mut areas: BTreeMap<u8, f64> = BTreeMap::new();
            for (middle, area) in middles() {
                if let Some((state, _)) = trees.iter().find(|(_, tree)| near(tree, middle)) {
                    *areas.entry(*state).or_default() += area;
                }
            }
            // The lowest filament where two touch as much of it.
            (areas.into_iter())
                .fold(None, |most: Option<(u8, f64)>, (state, area)| match most {
                    Some((_, best)) if best >= area => most,
                    _ => Some((state, area)),
                })
                .map(|(state, _)| state)
        });
        let into = match taker.flatten() {
            Some(state) => given.entry(state).or_insert_with(nothing),
            None => &mut body,
        };
        into.append(shell, &Transform::IDENTITY);
    }
    for (state, islands) in given {
        let piece = pieces.get_mut(&state).expect("it was found by it");
        let whole = (Solid::new(piece).ok())
            .zip(Solid::new(&islands).ok())
            .and_then(|(piece, islands)| piece.boolean(&islands, Op::Union).ok()?.mesh().ok());
        match whole {
            Some(whole) => *piece = whole,
            // Side by side they print as one all the same.
            None => piece.append(&islands, &Transform::IDENTITY),
        }
    }
    (!body.triangles.is_empty()).then_some(body)
}
