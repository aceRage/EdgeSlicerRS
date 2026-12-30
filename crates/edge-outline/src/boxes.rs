//! A box in the shape of the silhouette with a lid, the picture's colours
//! inlaid in the lid's top (OutlineObjects.cpp `make_outline_box`). The
//! lid is printed on its top face, so it is mirrored against the base.

use edge_clip::Join;
use edge_geom::{ExPolygon, scaled};

use crate::bands::{self, Band};
use crate::cutter::steps;
use crate::shapes::{self, area, inset, mirrored, united};
use crate::{Levels, Made, Object, OutlineError, Part, Said};

/// `OutlineBoxParams`, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// Of the base, its floor included.
    pub height: f64,
    pub wall: f64,
    pub floor: f64,
    /// Of the base's bottom edge, against elephant foot.
    pub chamfer: f64,
    pub lid_thickness: f64,
    /// How far the lid stands out over the base on every side.
    pub lid_overhang: f64,
    /// The lip under the lid goes into the base.
    pub lip_height: f64,
    pub lip_thickness: f64,
    /// The gap between lip and wall on every side.
    pub clearance: f64,
    pub decoration: bool,
    pub decoration_depth: f64,
    /// How far the picture keeps from the edge of the base.
    pub decoration_margin: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            height: 25.0,
            wall: 1.6,
            floor: 1.2,
            chamfer: 0.6,
            lid_thickness: 2.0,
            lid_overhang: 1.5,
            lip_height: 4.0,
            lip_thickness: 1.6,
            clearance: 0.2,
            decoration: true,
            decoration_depth: 0.6,
            decoration_margin: 0.8,
        }
    }
}

impl Params {
    /// What can be printed, nearest to what is asked for (`sanitize`).
    pub fn printable(&self) -> Self {
        let mut p = self.clone();
        p.wall = p.wall.clamp(0.4, 10.0);
        p.floor = p.floor.clamp(0.2, 10.0);
        p.height = p.height.clamp(p.floor + 2.0, 300.0);
        p.chamfer = p.chamfer.clamp(0.0, p.floor.min(p.wall));
        p.lid_overhang = p.lid_overhang.clamp(0.0, 10.0);
        p.lip_height = p.lip_height.clamp(1.0, (p.height - p.floor).min(20.0));
        p.lip_thickness = p.lip_thickness.clamp(0.8, 5.0);
        p.clearance = p.clearance.clamp(0.0, 1.0);
        p.decoration_depth = p.decoration_depth.clamp(0.2, 2.0);
        // The picture never goes through the lid.
        p.lid_thickness = (p.lid_thickness.clamp(0.6, 10.0)).max(p.decoration_depth + 0.4);
        p.decoration_margin = p.decoration_margin.clamp(0.0, 10.0);
        p
    }
}

/// The box from above, closed, in the silhouette's frame
/// (`OutlineBoxSections`).
#[derive(Clone, Debug, Default)]
pub struct Sections {
    pub wall: Vec<ExPolygon>,
    /// Inside the base; empty where the shape is too thin for one.
    pub cavity: Vec<ExPolygon>,
    pub lid: Vec<ExPolygon>,
    pub lip: Vec<ExPolygon>,
    /// The picture, a shape for each colour level, none over another.
    pub decoration: Vec<Vec<ExPolygon>>,
}

/// Slivers of the picture thinner than this are not printed
/// (`DECORATION_MIN_WIDTH`).
const PICTURE_MIN_WIDTH: f64 = 0.4;
/// The height of a step of a chamfer (`CHAMFER_STEP`).
pub(crate) const CHAMFER_STEP: f64 = 0.2;
/// Gaps between the colours of a picture narrower than this are closed
/// (`PICTURE_GAP`).
const PICTURE_GAP: f64 = 0.1;
/// Pieces left round a picture smaller than this, in mm², go
/// (`PICTURE_MIN_AREA`).
const PICTURE_MIN_AREA: f64 = 0.02;

/// The picture on a top face: the levels within the outline, each point in
/// one of them at most (`picture_levels`).
pub(crate) fn picture(
    silhouette: &[ExPolygon],
    detail: &Levels,
    margin: f64,
) -> Result<Vec<Vec<ExPolygon>>, OutlineError> {
    let within = inset(silhouette, margin)?;
    let mut used: Vec<ExPolygon> = Vec::new();
    let mut out = Vec::with_capacity(detail.len());
    for level in detail {
        let mut shape = edge_clip::intersection(level, &within)?;
        if !used.is_empty() {
            shape = edge_clip::difference(&shape, &used)?;
        }
        shape = edge_clip::opening(&shape, scaled(PICTURE_MIN_WIDTH / 2.0), Join::MITER)?;
        if !shape.is_empty() {
            used = united(&used, &shape)?;
        }
        out.push(shape);
    }
    if used.is_empty() {
        out.clear();
    }
    Ok(out)
}

/// The part of the plate the picture leaves (`around_picture`). The
/// colours of a trace do not quite meet, and the slivers between them
/// cannot be printed.
fn around(plate: &[ExPolygon], picture: &[ExPolygon]) -> Result<Vec<ExPolygon>, OutlineError> {
    if picture.is_empty() {
        return Ok(plate.to_vec());
    }
    let covered = edge_clip::closing(picture, scaled(PICTURE_GAP / 2.0), Join::MITER)?;
    let mut out = Vec::new();
    for piece in edge_clip::difference(plate, &covered)? {
        if piece.area_mm2() < PICTURE_MIN_AREA {
            continue;
        }
        let piece = [piece];
        if !edge_clip::opening(&piece, scaled(PICTURE_GAP / 4.0), Join::MITER)?.is_empty() {
            out.extend(piece);
        }
    }
    Ok(out)
}

/// A plate printed on its top face with the picture inlaid in it and
/// something standing on it: the lid with its lip, the cap with its post.
/// Everything is given as seen from above and mirrored here.
pub(crate) fn inlaid(
    name: &str,
    plate: &[ExPolygon],
    decoration: &Levels,
    stands: &[ExPolygon],
    thickness: f64,
    depth: f64,
    high: f64,
) -> Result<Option<(Object, bool)>, OutlineError> {
    let plate = mirrored(plate)?;
    let stands = mirrored(stands)?;
    let pictures: Vec<Vec<ExPolygon>> = (decoration.iter())
        .map(|level| mirrored(level))
        .collect::<Result<_, _>>()?;
    let all = edge_clip::union(pictures.iter().flatten().flat_map(ExPolygon::rings))?;

    let mut stack = Vec::new();
    if !all.is_empty() {
        stack.push(Band {
            shape: around(&plate, &all)?,
            from: 0.0,
            to: depth,
        });
    }
    stack.push(Band {
        shape: plate,
        from: if all.is_empty() { 0.0 } else { depth },
        to: thickness,
    });
    stack.push(Band {
        shape: stands,
        from: thickness,
        to: thickness + high,
    });
    let (mesh, joined) = bands::join(&stack)?;
    if mesh.triangles.is_empty() {
        return Ok(None);
    }
    let mut parts = vec![Part {
        name: name.to_owned(),
        mesh,
        level: None,
    }];
    for (level, shape) in pictures.iter().enumerate() {
        let mesh = bands::prism(shape, 0.0, depth)?;
        if !mesh.triangles.is_empty() {
            parts.push(Part {
                name: format!("Colour {}", level + 1),
                mesh,
                level: Some(level),
            });
        }
    }
    let object = Object {
        name: name.to_owned(),
        parts,
    };
    Ok(Some((object, joined)))
}

/// `detail`: the colour levels in the silhouette's frame
/// ([`crate::silhouette::Silhouette::place`]).
pub fn sections(
    silhouette: &[ExPolygon],
    detail: &Levels,
    params: &Params,
) -> Result<Sections, OutlineError> {
    if silhouette.is_empty() {
        return Ok(Sections::default());
    }
    let p = params.printable();
    let cavity = inset(silhouette, p.wall)?;
    let lip_outer = inset(silhouette, p.wall + p.clearance)?;
    Ok(Sections {
        wall: edge_clip::difference(silhouette, &cavity)?,
        cavity,
        lid: shapes::grown_round(silhouette, p.lid_overhang)?,
        lip: edge_clip::difference(&lip_outer, &inset(&lip_outer, p.lip_thickness)?)?,
        decoration: if p.decoration {
            picture(silhouette, detail, p.decoration_margin)?
        } else {
            Vec::new()
        },
    })
}

pub fn make(
    silhouette: &[ExPolygon],
    detail: &Levels,
    params: &Params,
) -> Result<Made, OutlineError> {
    if silhouette.is_empty() {
        return Err(OutlineError::said("There is no shape to make a box from."));
    }
    let p = params.printable();
    let sections = sections(silhouette, detail, &p)?;
    let mut warnings = Vec::new();

    let mut stack = Vec::new();
    let mut z = 0.0;
    if p.chamfer > 0.0 {
        let steps = steps(p.chamfer, CHAMFER_STEP);
        for i in 0..steps {
            let along = (i as f64 + 0.5) / steps as f64;
            let to = p.chamfer * (i + 1) as f64 / steps as f64;
            stack.push(Band {
                shape: inset(silhouette, p.chamfer * (1.0 - along))?,
                from: z,
                to,
            });
            z = to;
        }
    }
    if p.floor > z + 1e-4 {
        stack.push(Band {
            shape: silhouette.to_vec(),
            from: z,
            to: p.floor,
        });
    }
    if sections.cavity.is_empty() {
        warnings.push(Said::of(
            "The shape is too thin for a cavity, the base is solid. Make the box larger or the wall thinner.",
        ));
    } else if area(&sections.cavity) < 0.25 * area(silhouette) {
        warnings.push(Said::of(
            "Most of the shape is too thin for a cavity; the thin parts of the base are solid.",
        ));
    }
    stack.push(Band {
        // All of it where there is no cavity.
        shape: sections.wall,
        from: p.floor,
        to: p.height,
    });
    let (mesh, base_joined) = bands::join(&stack)?;
    if mesh.triangles.is_empty() {
        return Err(OutlineError::said(
            "The base of the box could not be created.",
        ));
    }
    let base = Object {
        name: "Base".to_owned(),
        parts: vec![Part {
            name: "Base".to_owned(),
            mesh,
            level: None,
        }],
    };

    if sections.lip.is_empty() {
        warnings.push(Said::of(
            "The shape is too thin for a lip under the lid, the lid only lies on the base.",
        ));
    }
    let lid = inlaid(
        "Lid",
        &sections.lid,
        &sections.decoration,
        &sections.lip,
        p.lid_thickness,
        p.decoration_depth,
        p.lip_height,
    )?;
    let Some((lid, lid_joined)) = lid else {
        return Err(OutlineError::said(
            "The lid of the box could not be created.",
        ));
    };
    let joined = base_joined && lid_joined;
    if !joined {
        warnings.push(Said::of(
            "Some parts of the box could not be joined into one mesh; they overlap, which still prints correctly.",
        ));
    }
    Ok(Made {
        objects: vec![base, lid],
        joined,
        warnings,
    })
}
