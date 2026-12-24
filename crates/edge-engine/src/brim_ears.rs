//! Brim ears put on an object by hand (GLGizmoBrimEars.cpp): where they
//! are, putting them, finding places for them at the first layer's corners,
//! and telling which would print apart from the object.
//!
//! An ear is kept with the object, in its coordinates, at the height of the
//! bed ([`edge_3mf::ObjectKept::brim_ears`]); here it is given and answered
//! where the copy in hand has it in the scene. A brim is made of them where
//! `brim_type` is "painted".

use std::sync::Arc;

use edge_3mf::PartKind;
use edge_adhesion::{Corners, Ear};
use edge_geom::{ExPolygon, Point2, Polygon, scaled};
use edge_mesh::{Mesh, Transform};

use super::{Model, refused};
use crate::{Bed, Failure};

/// How large an ear's radius may be, in mm (`BRIM_EAR_RADIUS_MIN`,
/// `BRIM_EAR_RADIUS_MAX`).
pub const EAR_RADIUS: [f64; 2] = [0.1, 100.0];

/// The height an ear is kept at, just under the bed.
const FOOT: f64 = -0.0001;

/// An ear where a copy has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrimEar {
    /// Its middle across the scene, in mm.
    pub at: [f64; 2],
    /// Its radius, in mm.
    pub radius: f64,
}

/// The ears of an object as a copy of it has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrimEars {
    pub ears: Vec<BrimEar>,
    /// Those that touch neither the object's first layer nor an ear that
    /// does ("invalid brim ears"), by their place in the list.
    pub apart: Vec<usize>,
    /// The longest detection length that changes which corners are found,
    /// in mm.
    pub longest: f64,
}

fn failed(error: impl std::fmt::Display) -> Failure {
    refused(error.to_string())
}

fn on_bed(ear: &BrimEar) -> Ear {
    Ear {
        at: Point2 {
            x: scaled(ear.at[0]),
            y: scaled(ear.at[1]),
        },
        radius: ear.radius,
    }
}

/// A ring by itself, taken anticlockwise.
fn ring(points: impl DoubleEndedIterator<Item = Point2>, hole: bool) -> ExPolygon {
    let points = if hole {
        points.rev().collect()
    } else {
        points.collect()
    };
    ExPolygon {
        contour: Polygon { points },
        holes: Vec::new(),
    }
}

/// Which of `ears` print apart from `outline` (`find_single`).
fn apart(outline: &[ExPolygon], ears: &[BrimEar]) -> Result<Vec<usize>, Failure> {
    let pads: Vec<[ExPolygon; 1]> = ears.iter().map(|ear| [on_bed(ear).pad()]).collect();
    let meet = |a: &[ExPolygon], b: &[ExPolygon]| {
        edge_clip::intersection(a, b).map(|both| !both.is_empty())
    };
    let mut left: Vec<usize> = (0..pads.len()).collect();
    let mut reached: Vec<ExPolygon> = outline.to_vec();
    // Those that touch what was reached last, until nothing more does.
    while !reached.is_empty() && !left.is_empty() {
        let mut next = Vec::new();
        let mut still = Vec::new();
        for at in left {
            if meet(&reached, &pads[at]).map_err(failed)? {
                next.push(pads[at][0].clone());
            } else {
                still.push(at);
            }
        }
        left = still;
        reached = next;
    }
    Ok(left)
}

/// `get_detection_radius_max`: past it, no corner more is smoothed away.
fn longest(outline: &[ExPolygon]) -> f64 {
    let of = |island: &ExPolygon| {
        let alone = [ring(island.contour.points.iter().copied(), false)];
        let left = |length: f64| -> usize {
            (edge_clip::simplify_rings(&alone, scaled(length)).first())
                .map_or(0, |ring| ring.contour.points.len())
        };
        let (mut least, mut length, mut same) = (left(0.0), 0.0, 0);
        for _ in 0..100 {
            length += 10.0;
            let now = left(length);
            same += usize::from(now == least);
            least = now;
            if same > 1 {
                break;
            }
        }
        while length > 0.0 && left(length - 1.0) <= least {
            length -= 1.0;
        }
        length
    };
    let longest = outline.iter().map(of).fold(0.0, f64::max);
    if longest > 0.0 && longest <= 100.0 {
        longest
    } else {
        100.0
    }
}

impl Model {
    /// A copy's outline where it meets the bed, in the scene: its parts cut
    /// 0.1 mm up, without its negative ones (`first_layer_slicer`).
    fn first_layer(&self, at: usize, placed: &Transform) -> Result<Vec<ExPolygon>, Failure> {
        let cut = |kind: PartKind| -> Result<Vec<ExPolygon>, Failure> {
            let meshes: Vec<Mesh> = (self.objects[at].shape.parts.iter())
                .filter(|part| part.kind == kind)
                .map(|part| {
                    let mut mesh = Mesh::default();
                    mesh.append(&part.mesh, &part.transform.then(placed));
                    mesh
                })
                .collect();
            let bodies: Vec<edge_slice::Body<'_>> = (meshes.iter())
                .map(|solid| edge_slice::Body {
                    solid,
                    negative: None,
                    filament: 1,
                    cut: None,
                })
                .collect();
            let layers = edge_slice::slice_regions(&bodies, &[0.1], scaled(0.1)).map_err(failed)?;
            let regions = layers.into_iter().flat_map(|layer| layer.regions).collect();
            Ok(regions)
        };
        let negative = cut(PartKind::Negative)?;
        let solid = cut(PartKind::Normal)?;
        if negative.is_empty() {
            return Ok(solid);
        }
        edge_clip::difference(&solid, &negative).map_err(failed)
    }

    /// The object of a copy, and where the copy puts it in the scene.
    fn ears_of(&self, bed: Option<&Bed>, copy: u64) -> Result<(usize, Transform), Failure> {
        let (at, _) = self.copy_at(copy)?;
        let (placed, _) = self
            .in_scene(bed, copy)
            .ok_or_else(|| refused(format!("there is no copy {copy}")))?;
        Ok((at, placed))
    }

    /// The ears of a copy's object.
    pub fn brim_ears(&self, bed: Option<&Bed>, copy: u64) -> Result<BrimEars, Failure> {
        if self.bare {
            let mut settled = self.clone();
            settled.settle(bed);
            return settled.brim_ears(bed, copy);
        }
        let (at, placed) = self.ears_of(bed, copy)?;
        let known = self
            .kept
            .as_deref()
            .is_none_or(|kept| kept.brim_ears_known());
        let ears: Vec<BrimEar> = (self.objects[at].kept.iter())
            .filter(|_| known)
            .flat_map(|kept| kept.brim_ears())
            .map(|[x, y, z, radius]| {
                let [x, y, _] = placed.apply([x, y, z]);
                BrimEar { at: [x, y], radius }
            })
            .collect();
        let outline = self.first_layer(at, &placed)?;
        Ok(BrimEars {
            apart: apart(&outline, &ears)?,
            longest: longest(&outline),
            ears,
        })
    }

    /// Gives a copy's object these ears in place of those it has; one put
    /// twice counts once.
    pub fn set_brim_ears(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        ears: &[BrimEar],
    ) -> Result<(), Failure> {
        let numbers = |ear: &BrimEar| ear.at.iter().all(|side| side.is_finite());
        if !ears.iter().all(numbers) {
            return Err(refused("Invalid numeric."));
        }
        let [least, most] = EAR_RADIUS;
        if (ears.iter()).any(|ear| !(least - 1e-6..=most + 1e-6).contains(&ear.radius)) {
            return Err(refused(format!(
                "a brim ear's radius is from {least} to {most} mm"
            )));
        }
        if (self.kept.as_deref()).is_some_and(|kept| !kept.brim_ears_known()) {
            return Err(refused(
                "the project's file has brim ears in a form this version does not know",
            ));
        }
        self.settle(bed);
        let (at, placed) = self.ears_of(bed, copy)?;
        let back = placed
            .inverse()
            .ok_or_else(|| refused("the object is flat"))?;
        let mut kept: Vec<[f64; 4]> = Vec::with_capacity(ears.len());
        for ear in ears {
            let [x, y, z] = back.apply([ear.at[0], ear.at[1], FOOT]);
            let point = [x, y, z, ear.radius];
            let same =
                |other: &[f64; 4]| other.iter().zip(point).all(|(a, b)| (a - b).abs() < 1e-4);
            if !kept.iter().any(same) {
                kept.push(point);
            }
        }
        let object = self.object_kept(at).with_brim_ears(&kept);
        self.objects[at].kept = Some(Arc::new(object));
        self.restamp(at);
        Ok(())
    }

    /// Adds an ear of `radius` at each corner of a copy's first layer, those
    /// of its holes too, sharp enough ("Auto-generate
    /// points": `max_angle` and `detection_length` as
    /// [`edge_adhesion::Corners`] has them). Answers how many there were.
    pub fn auto_brim_ears(
        &mut self,
        bed: Option<&Bed>,
        copy: u64,
        [max_angle, detection_length]: [f64; 2],
        radius: f64,
    ) -> Result<usize, Failure> {
        let corners = Corners {
            max_angle,
            detection_length,
        };
        self.settle(bed);
        let (at, placed) = self.ears_of(bed, copy)?;
        let mut ears = self.brim_ears(bed, copy)?.ears;
        let had = ears.len();
        for island in self.first_layer(at, &placed)? {
            let contour = ring(island.contour.points.iter().copied(), false);
            let holes = (island.holes.iter()).map(|hole| ring(hole.points.iter().copied(), true));
            let mut found = corners.of(&contour, false);
            found.extend(holes.flat_map(|hole| corners.of(&hole, true)));
            ears.extend(found.into_iter().map(|at| BrimEar {
                at: [edge_geom::unscaled(at.x), edge_geom::unscaled(at.y)],
                radius,
            }));
        }
        let found = ears.len() - had;
        if found > 0 {
            self.set_brim_ears(bed, copy, &ears)?;
        }
        Ok(found)
    }
}
