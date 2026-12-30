//! What hangs over on each layer of an object ([`crate::Sliced::hanging`])
//! brought back onto its faces, to be looked at and painted before it is
//! printed: the "By layer (before slicing)" of the reference's support
//! painting (SupportOverhangHighlight.cpp `preview_from_object`,
//! `overhang_facets_from_layers`, `overhang_surface_triangles`).
//!
//! What is new on a layer is made by the faces between the height the layer
//! below is cut at and its own: a face that looks down is cut there, and each
//! piece looked for in the areas of its layer.

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};
use edge_mesh::{Mesh, selector::Affine};
use rayon::prelude::*;

use crate::{Failure, Sliced};

type Triangle2 = [[f64; 2]; 3];
type Triangle3 = [[f64; 3]; 3];

/// A printed part of the object.
pub struct FacesOf<'a> {
    pub mesh: &'a Mesh,
    /// Its own coordinates to the plate's.
    pub world: Affine,
}

/// What hangs over of one object: `held` by supports and `loose`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverhangFaces {
    /// The top of each of the object's layers over the bed, in mm, without
    /// what a raft lifts it.
    pub tops: Vec<f64>,
    /// On each layer, seen from above.
    pub held: Vec<Vec<Triangle2>>,
    pub loose: Vec<Vec<Triangle2>>,
    /// What of the faces themselves it is, cut where the areas end.
    pub held_faces: Vec<Triangle3>,
    pub loose_faces: Vec<Triangle3>,
    /// Of each part's triangles: 0, or [`HELD`] or [`LOOSE`] where half of
    /// one or more hangs over.
    pub triangles: Vec<Vec<u8>>,
}

pub const HELD: u8 = 1;
pub const LOOSE: u8 = 2;

/// How much of a triangle hangs over for all of it to count.
const LEAST: f64 = 0.5;

impl OverhangFaces {
    /// How many layers anything hangs over on.
    pub fn layers(&self) -> usize {
        (self.held.iter().zip(&self.loose))
            .filter(|(held, loose)| !held.is_empty() || !loose.is_empty())
            .count()
    }
}

/// The areas of a layer, asked for point by point: their edges by the row
/// they are in (`RowLocator`).
struct Rows {
    low: [f64; 2],
    high: [f64; 2],
    tall: f64,
    rows: Vec<Vec<[[f64; 2]; 2]>>,
}

fn in_mm(ring: &Polygon) -> Vec<[f64; 2]> {
    (ring.points.iter())
        .map(|point| [unscaled(point.x), unscaled(point.y)])
        .collect()
}

impl Rows {
    fn of(areas: &[ExPolygon]) -> Option<Rows> {
        let rings: Vec<Vec<[f64; 2]>> = (areas.iter().flat_map(ExPolygon::rings))
            .map(in_mm)
            .collect();
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        for point in rings.iter().flatten() {
            for i in 0..2 {
                low[i] = low[i].min(point[i]);
                high[i] = high[i].max(point[i]);
            }
        }
        if low[0] > high[0] {
            return None;
        }
        let count = (rings.iter().map(Vec::len).sum::<usize>() / 4).clamp(1, 4096);
        let tall = ((high[1] - low[1]) / count as f64).max(1e-6);
        let mut rows = vec![Vec::new(); count];
        for ring in &rings {
            for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                if a[1] == b[1] {
                    continue;
                }
                let row = |y: f64| (((y - low[1]) / tall) as usize).min(count - 1);
                for row in &mut rows[row(a[1].min(b[1]))..=row(a[1].max(b[1]))] {
                    row.push([*a, *b]);
                }
            }
        }
        Some(Rows {
            low,
            high,
            tall,
            rows,
        })
    }

    fn meets(&self, low: [f64; 2], high: [f64; 2]) -> bool {
        (0..2).all(|i| low[i] <= self.high[i] && high[i] >= self.low[i])
    }

    fn has(&self, [x, y]: [f64; 2]) -> bool {
        if !self.meets([x, y], [x, y]) {
            return false;
        }
        let row = (((y - self.low[1]) / self.tall) as usize).min(self.rows.len() - 1);
        let mut winding = 0;
        for [a, b] in &self.rows[row] {
            let side = (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
            if a[1] <= y {
                winding += i32::from(b[1] > y && side > 0.0);
            } else {
                winding -= i32::from(b[1] <= y && side < 0.0);
            }
        }
        winding != 0
    }
}

/// Whether what it places is turned inside out.
fn mirrors(world: &Affine) -> bool {
    let m = &world.m;
    let minor = |a: usize, b: usize| m[1][a] * m[2][b] - m[1][b] * m[2][a];
    m[0][0] * minor(1, 2) - m[0][1] * minor(0, 2) + m[0][2] * minor(0, 1) < 0.0
}

/// A triangle that looks down, on the plate.
struct Face {
    corners: Triangle3,
    normal: [f64; 3],
    low: f64,
    high: f64,
}

impl Face {
    fn of(part: &FacesOf<'_>, mirrored: bool, at: usize) -> Option<Face> {
        let corners =
            (part.mesh.triangle(at)).map(|corner| part.world.apply64(corner.map(f64::from)));
        let [a, b, c] = corners;
        let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let long = cross.iter().map(|n| n * n).sum::<f64>().sqrt();
        let sign = if mirrored { -1.0 } else { 1.0 };
        let normal = cross.map(|n| sign * n / long);
        // Not one that has no area, stands upright or looks up.
        (long > 0.0 && normal[2] < -1e-6).then(|| Face {
            low: a[2].min(b[2]).min(c[2]),
            high: a[2].max(b[2]).max(c[2]),
            corners,
            normal,
        })
    }

    fn is_level(&self) -> bool {
        self.high - self.low < 1e-5
    }

    /// The layers it makes something new on, by the heights they are `cut`
    /// at. One that lies level at such a height belongs to the layer above.
    fn layers(&self, cuts: &[f64]) -> std::ops::Range<usize> {
        let from = cuts.partition_point(|cut| *cut <= self.low);
        let to = match self.is_level() {
            true => from,
            false => cuts.partition_point(|cut| *cut < self.high),
        };
        from.max(1)..(to + 1).min(cuts.len())
    }

    /// What of it is made on layer `index`: a convex piece.
    fn piece(&self, cuts: &[f64], index: usize) -> Vec<[f64; 3]> {
        let whole = self.corners.to_vec();
        if self.is_level() {
            return whole;
        }
        let over = clipped(&whole, |at| at[2] - cuts[index - 1]);
        clipped(&over, |at| cuts[index] - at[2])
    }

    /// The place on it over `at`, no higher or lower than `piece`.
    fn over(&self, at: [f64; 2], piece: &[[f64; 3]]) -> [f64; 3] {
        let [a, ..] = self.corners;
        let n = self.normal;
        let z = a[2] - (n[0] * (at[0] - a[0]) + n[1] * (at[1] - a[1])) / n[2];
        let heights = || piece.iter().map(|corner| corner[2]);
        let (low, high) = (
            heights().fold(f64::MAX, f64::min),
            heights().fold(f64::MIN, f64::max),
        );
        [at[0], at[1], z.max(low).min(high)]
    }
}

/// What of a convex piece is where `inside` is not below nought.
fn clipped(piece: &[[f64; 3]], inside: impl Fn(&[f64; 3]) -> f64) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity(piece.len() + 1);
    for (a, b) in piece.iter().zip(piece.iter().cycle().skip(1)) {
        let (from, to) = (inside(a), inside(b));
        if from >= 0.0 {
            out.push(*a);
        }
        if (from > 0.0 && to < 0.0) || (from < 0.0 && to > 0.0) {
            let share = from / (from - to);
            out.push(std::array::from_fn(|i| a[i] + share * (b[i] - a[i])));
        }
    }
    out
}

fn seen_from_above(corner: &[f64; 3]) -> [f64; 2] {
    [corner[0], corner[1]]
}

fn middle_of(piece: &[[f64; 3]]) -> [f64; 2] {
    let count = piece.len().max(1) as f64;
    [0, 1].map(|i| piece.iter().map(|corner| corner[i]).sum::<f64>() / count)
}

fn between(a: [f64; 2], b: [f64; 2], share: f64) -> [f64; 2] {
    [0, 1].map(|i| a[i] + share * (b[i] - a[i]))
}

/// The area of a piece seen from above, below nought for one that is
/// clockwise.
fn area_of(piece: &[[f64; 3]]) -> f64 {
    let next = piece.iter().cycle().skip(1);
    0.5 * (piece.iter().zip(next))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum::<f64>()
}

/// Which of a part's triangles lie in the areas by half or more.
fn counted(part: &FacesOf<'_>, cuts: &[f64], areas: &[Option<Rows>]) -> Vec<bool> {
    let mirrored = mirrors(&part.world);
    (0..part.mesh.triangles.len())
        .into_par_iter()
        .map(|at| {
            let Some(face) = Face::of(part, mirrored, at) else {
                return false;
            };
            let layers = face.layers(cuts);
            if areas[layers.clone()].iter().all(Option::is_none) {
                return false;
            }
            let (mut total, mut covered) = (0.0, 0.0);
            for index in layers {
                let piece = face.piece(cuts, index);
                if piece.len() < 3 {
                    continue;
                }
                let area = area_of(&piece).abs();
                total += area;
                let Some(rows) = &areas[index] else {
                    continue;
                };
                let middle = middle_of(&piece);
                let hits = usize::from(rows.has(middle))
                    + (piece.iter())
                        .filter(|corner| rows.has(between(middle, seen_from_above(corner), 0.5)))
                        .count();
                covered += area * hits as f64 / (piece.len() + 1) as f64;
            }
            total > 0.0 && covered >= LEAST * total
        })
        .collect()
}

/// What of a part's faces lies in the areas.
fn cut_out(
    part: &FacesOf<'_>,
    cuts: &[f64],
    areas: &[Vec<ExPolygon>],
    rows: &[Option<Rows>],
) -> Result<Vec<Triangle3>, Failure> {
    let mirrored = mirrors(&part.world);
    let faces: Vec<Vec<Triangle3>> = (0..part.mesh.triangles.len())
        .into_par_iter()
        .map(|at| {
            let mut out = Vec::new();
            let Some(face) = Face::of(part, mirrored, at) else {
                return Ok(out);
            };
            for index in face.layers(cuts) {
                let Some(rows) = &rows[index] else {
                    continue;
                };
                let piece = face.piece(cuts, index);
                if piece.len() < 3 {
                    continue;
                }
                let bound = |pick: fn(f64, f64) -> f64, start: f64| {
                    [0, 1].map(|i| piece.iter().map(|corner| corner[i]).fold(start, pick))
                };
                if !rows.meets(bound(f64::min, f64::MAX), bound(f64::max, f64::MIN)) {
                    continue;
                }
                // Whole, where it is in the area all over.
                let middle = middle_of(&piece);
                let within = rows.has(middle)
                    && (piece.iter().map(seen_from_above)).all(|corner| {
                        rows.has(between(middle, corner, 0.5))
                            && rows.has(between(middle, corner, 0.95))
                    });
                if within {
                    out.extend((1..piece.len() - 1).map(|k| [piece[0], piece[k], piece[k + 1]]));
                    continue;
                }
                let mut contour = Polygon {
                    points: (piece.iter())
                        .map(|corner| Point2::from_mm(corner[0], corner[1]))
                        .collect(),
                };
                let clockwise = area_of(&piece) < 0.0;
                if clockwise {
                    contour.points.reverse();
                }
                let own = ExPolygon {
                    contour,
                    holes: Vec::new(),
                };
                for left in edge_clip::intersection(&[own], &areas[index])? {
                    // Turned as the face is, to be seen from where it is.
                    out.extend(flat(&left).into_iter().map(|[a, b, c]| {
                        let corners = if clockwise { [a, c, b] } else { [a, b, c] };
                        corners.map(|at| face.over(at, &piece))
                    }));
                }
            }
            Ok(out)
        })
        .collect::<Result<_, edge_clip::ClipError>>()?;
    Ok(faces.into_iter().flatten().collect())
}

/// An area as triangles.
fn flat(area: &ExPolygon) -> Vec<Triangle2> {
    let holes: Vec<Vec<[f64; 2]>> = area.holes.iter().map(in_mm).collect();
    edge_mesh::filled(&in_mm(&area.contour), &holes)
}

impl Sliced {
    /// What hangs over of the plate's object numbered `object`, which is alone
    /// on it, on the faces of its `parts`. `grow` is how far a layer of a
    /// height may stick out past the one below without a support, in mm, where
    /// what is loose stops that far short of the wall it hangs from, as with
    /// trees; none where it does not.
    pub fn overhang_faces(
        &self,
        object: usize,
        parts: &[FacesOf<'_>],
        grow: Option<&(dyn Fn(f64) -> f64 + Sync)>,
    ) -> Result<OverhangFaces, Failure> {
        let (lift, floor) = self.stands(object);
        // The object's own layers: a raft's lie under what it lifts.
        let first = (0..self.hanging.len())
            .find(|index| self.top_of(*index) > lift + 1e-4)
            .unwrap_or(self.hanging.len());
        let own: Vec<usize> = (first..self.hanging.len()).collect();
        let tops: Vec<f64> = (own.iter())
            .map(|index| self.top_of(*index) - lift + floor)
            .collect();
        let cuts: Vec<f64> = (own.iter().zip(&tops))
            .map(|(index, top)| top - 0.5 * self.height_of(*index))
            .collect();
        let held: Vec<Vec<ExPolygon>> = (own.iter())
            .map(|index| self.hanging[*index].held.clone())
            .collect();
        // Back to the wall below, so that the whole strip of the face that
        // makes it is covered.
        let loose: Vec<Vec<ExPolygon>> = (own.par_iter())
            .map(|index| {
                let loose = &self.hanging[*index].loose;
                match grow.filter(|_| *index > first && !loose.is_empty()) {
                    Some(grow) => {
                        let by = scaled(grow(self.height_of(index - 1)).max(0.0));
                        edge_clip::offset(loose, by, Join::Square)
                    }
                    None => Ok(loose.clone()),
                }
            })
            .collect::<Result<_, _>>()?;
        let rows = |areas: &[Vec<ExPolygon>]| -> Vec<Option<Rows>> {
            areas.par_iter().map(|layer| Rows::of(layer)).collect()
        };
        let (held_rows, loose_rows) = (rows(&held), rows(&loose));
        let rest: Vec<Vec<ExPolygon>> = (loose.par_iter().zip(&held))
            .map(|(loose, held)| match loose.is_empty() || held.is_empty() {
                true => Ok(loose.clone()),
                false => edge_clip::difference(loose, held),
            })
            .collect::<Result<_, _>>()?;
        let rest_rows = rows(&rest);
        let mut out = OverhangFaces {
            tops,
            held: held
                .iter()
                .map(|on| on.iter().flat_map(flat).collect())
                .collect(),
            loose: (own.iter())
                .map(|index| self.hanging[*index].loose.iter().flat_map(flat).collect())
                .collect(),
            ..OverhangFaces::default()
        };
        for part in parts {
            let held_here = counted(part, &cuts, &held_rows);
            let loose_here = counted(part, &cuts, &loose_rows);
            out.triangles.push(
                (held_here.into_iter().zip(loose_here))
                    .map(|own| match own {
                        (true, _) => HELD,
                        (false, true) => LOOSE,
                        (false, false) => 0,
                    })
                    .collect(),
            );
            (out.held_faces).extend(cut_out(part, &cuts, &held, &held_rows)?);
            (out.loose_faces).extend(cut_out(part, &cuts, &rest, &rest_rows)?);
        }
        Ok(out)
    }
}
