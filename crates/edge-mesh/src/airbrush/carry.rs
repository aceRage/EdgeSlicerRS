//! A field taken along when its part gets another mesh: cut, simplified,
//! repaired, joined with another, turned or sized (AirbrushBake.cpp
//! `airbrush_carry_field`, AirbrushField.cpp `transform`).

use rustc_hash::FxHashMap;

use super::{
    Baked, Codes, Field, Flat, Ladder, MAX_SLOTS, Params, Record, V3, Weights,
    bake::{TouchUps, bake_over},
    face_normal, facing_of, key_at,
};
use crate::{Mesh, Transform};

/// A paint's codes, by triangle.
type Listed<'a> = &'a [(u32, String)];

/// The paint of a field's old mesh as the new one has it, by whatever way
/// the part's other paint goes there.
pub struct Laid<'a> {
    /// The paint without what the airbrush made ([`Field::without`]).
    pub under: &'a [(u32, String)],
    /// What the last bake left and what was there at the end, where other
    /// tools painted on it in between ([`Field::last_bake`]).
    pub touched: Option<(Listed<'a>, Listed<'a>)>,
}

impl Field {
    /// A part's paint without what the airbrush made of it
    /// (`airbrush_paint_under`): as it is where the field was baked on
    /// another mesh than one of `facets` triangles.
    pub fn without(&self, facets: usize, paint: &[(u32, String)]) -> Codes {
        if self.record.facets == 0 || self.record.facets as usize != facets {
            return paint.to_vec();
        }
        super::bake::with_owned(paint, &self.record.owned, &self.record.under)
    }

    /// What the last bake left, when other tools painted on it since; none
    /// where they did not, or where it cannot be told.
    pub fn last_bake(&self, facets: usize, paint: &[(u32, String)]) -> Option<Codes> {
        if self.record.facets == 0 || self.record.facets as usize != facets {
            return None;
        }
        super::bake::last_bake(&self.record, paint).filter(|before| before != paint)
    }

    /// The field on `old` moved to where `to` takes that mesh, with no
    /// record of a bake.
    ///
    /// The reference moves each cell by its middle and lays it over as many
    /// as it grows to; a cell knows only which of six ways its surface
    /// faces, so on a slanted or round surface that is turned it comes to
    /// face another way than the surface does and its colour is lost. Here
    /// the surface itself is gone over, each new cell taking the mean of
    /// what the old field has on it.
    pub fn moved(&self, old: &Mesh, to: &Transform) -> Field {
        let mut out = self.clone();
        out.record = Record::default();
        out.anchor = None;
        if *to == Transform::IDENTITY {
            return out;
        }
        let place = |p: V3| to.apply(p.map(f64::from));
        if let Some(mut recipe) = out.recipe() {
            for point in [&mut recipe.start, &mut recipe.end] {
                *point = place(*point).map(|c| c as f32);
            }
            out.recipe = recipe.written();
        }
        out.origin = to.apply(self.origin);
        if to.rows[..3] == Transform::IDENTITY.rows[..3] {
            return out;
        }
        self.lay_over(old, &mut out, to.is_mirrored(), |at| {
            old.triangle(at).map(|p| place(p).map(|c| c as f32))
        });
        out
    }

    /// The field on `old` when that mesh's corners were moved, its
    /// triangles as they were: the colour goes with the surface, and what
    /// the last bake did stays true.
    ///
    /// The reference leaves the colour where it was sprayed, off the
    /// surface that was moved, and the next bake loses it.
    pub fn followed(&self, old: &Mesh, new: &Mesh) -> Field {
        let mut out = self.clone();
        if old.triangles == new.triangles && old.vertices != new.vertices {
            self.lay_over(old, &mut out, false, |at| new.triangle(at));
        }
        out.anchor = super::box_of(new);
        out
    }

    /// Gives `out` this field's colour, each triangle's of `old` where
    /// `to` has its corners.
    fn lay_over(&self, old: &Mesh, out: &mut Field, mirrored: bool, to: impl Fn(usize) -> [V3; 3]) {
        out.cells = FxHashMap::default();
        let mut sums: FxHashMap<u64, ([u32; MAX_SLOTS], u32)> = FxHashMap::default();
        for at in 0..old.triangles.len() {
            let was = old.triangle(at);
            let Some(facing) = facing_of(face_normal(was)) else {
                continue;
            };
            if !self.near(was, facing) {
                continue;
            }
            let corners = to(at);
            let normal = face_normal(corners);
            // A mirrored mesh has its triangles turned round.
            let normal = if mirrored { normal.map(|c| -c) } else { normal };
            let Some(now) = facing_of(normal) else {
                continue;
            };
            let mut give = |p: V3, [a, b, c]: [f32; 3]| {
                let from: [f64; 3] = std::array::from_fn(|k| {
                    f64::from(was[0][k] * a + was[1][k] * b + was[2][k] * c)
                });
                let held = self.on(from, facing);
                let key = out.key_of(p.map(f64::from), now);
                let (sum, n) = sums.entry(key).or_default();
                for (sum, weight) in sum.iter_mut().zip(held.unwrap_or_default()) {
                    *sum += u32::from(weight);
                }
                *n += 1;
            };
            let third = 1.0 / 3.0;
            let middle = std::array::from_fn(|k| corners.iter().map(|p| p[k]).sum::<f32>() * third);
            give(middle, [third; 3]);
            if let Some(flat) = Flat::of(corners, normal, 0.5 * self.cell) {
                let (low, high) = flat.bounds();
                flat.each(low, high, |q, p| give(p, flat.shares(q)));
            }
        }
        for (key, (sum, n)) in sums {
            let weights: Weights = sum.map(|sum| ((sum + n / 2) / n) as u8);
            out.set(key, weights);
        }
    }

    /// The colour at a point of a surface; that of the cell under or over
    /// it where rounding took the point across to an empty one, and the mean
    /// of those round a hole: a dab leaves cells out where a surface slants
    /// through them, and the bake reads them so too ([`Field::sample`]). A
    /// cell with one beside it is off the edge of the colour, not in it.
    fn on(&self, p: [f64; 3], facing: u8) -> Option<Weights> {
        let aside = |by: f64| {
            let mut p = p;
            p[usize::from(facing / 2)] += by * f64::from(self.cell);
            self.cells.get(&self.key_of(p, facing)).copied()
        };
        (aside(0.0).or_else(|| aside(0.05)))
            .or_else(|| aside(-0.05))
            .or_else(|| {
                let (at, _) = super::split_key(self.key_of(p, facing));
                let beside = (0..3)
                    .flat_map(|axis| [(axis, 1), (axis, -1)])
                    .filter(|(axis, step)| {
                        let mut beside = at;
                        beside[*axis] += step;
                        self.cells.contains_key(&key_at(beside, facing))
                    })
                    .count();
                (beside > 1).then(|| self.sample(p, facing)).flatten()
            })
    }

    /// Whether any colour is as near a triangle as a cell; true without
    /// looking for one that spans more cells than there are colours.
    fn near(&self, corners: [V3; 3], facing: u8) -> bool {
        let side = f64::from(self.cell);
        let range: [(i64, i64); 3] = std::array::from_fn(|a| {
            let at = |v: f32| ((f64::from(v) - self.origin[a]) / side).floor() as i64;
            let [x, y, z] = corners.map(|p| p[a]);
            (at(x.min(y).min(z)), at(x.max(y).max(z)))
        });
        let count = (range.iter()).fold(1_i64, |n, (low, high)| n.saturating_mul(high - low + 1));
        if count > self.cells.len().min(4096) as i64 {
            return true;
        }
        let [x, y, z] = range.map(|(low, high)| low..=high);
        x.into_iter().any(|i| {
            y.clone()
                .any(|j| (z.clone()).any(|k| self.cells.contains_key(&key_at([i, j, k], facing))))
        })
    }
}

impl Field {
    /// Whether it is the same colour in the same place as another, each
    /// taken there by a transform of its own.
    pub fn same_colour(&self, to: &Transform, other: &Field, others: &Transform) -> bool {
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4);
        self.cell == other.cell
            && self.slots() == other.slots()
            && (0..3).all(|row| near(to.rows[row], others.rows[row]))
            && near(to.apply(self.origin), others.apply(other.origin))
            && self.cells == other.cells
    }

    /// Whether any of it would come to be on `new` when `to` takes the mesh
    /// it is on there.
    pub fn meets(&self, to: &Transform, new: &Mesh) -> bool {
        let side = f64::from(self.cell);
        // How far a cell and one beside it reach once they are moved.
        let round: [f64; 3] = std::array::from_fn(|a| {
            2.0 * side * (0..3).map(|k| to.rows[k][a].abs()).fold(1.0, f64::max)
        });
        let Some((low, high)) = new.bounds() else {
            return false;
        };
        self.cells.keys().any(|key| {
            let (at, _) = super::split_key(*key);
            let p = to.apply(std::array::from_fn(|a| {
                self.origin[a] + (at[a] as f64 + 0.5) * side
            }));
            (0..3).all(|a| {
                p[a] >= f64::from(low[a]) - round[a] && p[a] <= f64::from(high[a]) + round[a]
            })
        })
    }
}

/// A field for a mesh made of the one it was on, baked there as it was
/// before: the new mesh's paint and the field with it. `to` takes the old
/// mesh to where the new one is. None when nothing of it is on the new
/// mesh.
///
/// The grain is a length as printed, so a mesh that was made larger is
/// baked for a part printed that much less enlarged; the reference keeps
/// the old figure, and the grain of the pieces of an enlarged part comes
/// out too fine.
pub fn carry(
    field: &Field,
    old: &Mesh,
    new: &Mesh,
    to: &Transform,
    laid: &Laid<'_>,
    ladder: Option<&Ladder<'_>>,
) -> Option<(Codes, Field)> {
    if field.is_empty() || new.triangles.is_empty() {
        return None;
    }
    let mut field = field.moved(old, to);
    if !field.meets(&Transform::IDENTITY, new) {
        return None;
    }
    field.attach(new);
    let mut params = field.params().unwrap_or_default();
    let grown = to.determinant().abs().cbrt();
    if grown > 0.0 && (grown - 1.0).abs() > 1e-6 {
        let scale = (f64::from(params.scale) / grown) as f32;
        params.scale = if (scale - 1.0).abs() < 1e-5 {
            1.0
        } else {
            scale
        };
    }
    let Baked { paint, record, .. } = settle(&field, new, &params, laid, ladder);
    field.set_params(&params);
    field.record = record;
    Some((paint, field))
}

fn settle(
    field: &Field,
    mesh: &Mesh,
    params: &Params,
    laid: &Laid<'_>,
    ladder: Option<&Ladder<'_>>,
) -> Baked {
    let touched = laid.touched.map(|(before, now)| TouchUps { before, now });
    let ladder = ladder.filter(|_| params.steps >= 2);
    bake_over(mesh, field, laid.under, params, ladder, touched, false)
}
