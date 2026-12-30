//! What is painted and sprayed on a part taken over to a part made of it:
//! a half of a cut, a simplified or repaired mesh, a boolean's result, a
//! piece of a split (libslic3r's PaintTransfer.cpp `transfer`,
//! RepairPaint.cpp `restore`, Model.cpp `replace_volume_with_object_mesh`,
//! Airbrush/AirbrushBake.cpp `airbrush_carry_field`).
//!
//! What the Airbrush sprayed goes as the field it is, so that it is as soft
//! as it was and can be sprayed on; the specks baked of it are taken off
//! the paint first, the rest of the paint is carried, and the field is
//! baked again over it, with what other tools painted on it since kept.
//!
//! Where this differs, on purpose:
//!
//! - a part has one field. Where a part is made of several that were
//!   sprayed, the first's goes on as a field and the others' colour as the
//!   paint it is; the reference drops theirs;
//! - in a cut each half has the field of the part it was cut from. The
//!   reference gives it the first field whose box it meets, so parts side by
//!   side come away with each other's;
//! - a boolean's result keeps the paint that was under the spray, which the
//!   reference drops, and an object made one part (`ObjectList::boolean`)
//!   and the pieces of a split keep the spray; there the first loses it and
//!   the others keep a field that is not where they are.

use std::collections::HashMap;

use edge_config::mixed::{Mixed, Row, Turns};
use edge_mesh::{
    Mesh, Transform,
    airbrush::{Laid, carry, touched_up},
    raycast::Tree,
    selector::code::{self, Node},
};
use rayon::prelude::*;

use super::*;
use edited::{DEEPEST, Paint, paint_of, pieces};
use textured::Painted;

/// A part another is made of.
pub(super) struct MadeOf<'a> {
    pub part: &'a Part,
    /// From its mesh to the made one's.
    pub to: Transform,
    /// Taken away from the others: the wall it leaves stays plain.
    pub cutter: bool,
}

impl<'a> MadeOf<'a> {
    pub fn whole(part: &'a Part, to: Transform) -> Self {
        MadeOf {
            part,
            to,
            cutter: false,
        }
    }
}

/// How far a made surface may be from the one it was made of where that is
/// not rounded alone, in millimetres.
pub(super) const EXACT: f64 = 0.005;

/// The same for a mesh made anew over the old one (`auto_tolerance`).
pub(super) fn near(mesh: &Mesh) -> f64 {
    let across = mesh.bounds().map_or(0.0, |(low, high)| {
        (0..3)
            .map(|a| (f64::from(high[a]) - f64::from(low[a])).powi(2))
            .sum::<f64>()
            .sqrt()
    });
    (0.02 * across).max(0.1)
}

fn printed(part: &Part) -> bool {
    part.kind == PartKind::Normal
}

/// `made` with what is painted and sprayed on `from`, by where their
/// surfaces are: no farther than `within`, and facing the same way.
pub(super) fn repainted(from: &[MadeOf], made: Part, within: f64, mixed: &Mixed) -> Part {
    let mesh = made.mesh.clone();
    repainted_by(from, made, mixed, &|parts| {
        by_place(from, parts, &mesh, within, None)
    })
}

/// The same for a boolean: what is not painted of a part of another
/// filament is painted in that one (`paint_boolean_result`).
pub(super) fn repainted_in_own(from: &[MadeOf], made: Part, mixed: &Mixed) -> Part {
    let mesh = made.mesh.clone();
    let own = made.filament;
    let others = (from.iter()).any(|from| !from.cutter && from.part.filament != own);
    if !others {
        return repainted(from, made, EXACT, mixed);
    }
    if !printed(&made) {
        return made;
    }
    sprayed_by(from, made, mixed, &|parts| {
        by_place(from, parts, &mesh, EXACT, Some(own))
    })
}

/// The same with a way of its own for the paint: `lay` answers the made
/// mesh's of parts painted as `from` are.
pub(super) fn repainted_by(
    from: &[MadeOf],
    made: Part,
    mixed: &Mixed,
    lay: &dyn Fn(&[Part]) -> Paint,
) -> Part {
    let any = |from: &MadeOf| {
        from.part.airbrush().is_some()
            || PaintKind::ALL
                .into_iter()
                .any(|kind| from.part.has_paint(kind))
    };
    if !printed(&made) || !from.iter().any(any) {
        return made;
    }
    sprayed_by(from, made, mixed, lay)
}

fn sprayed_by(from: &[MadeOf], made: Part, mixed: &Mixed, lay: &dyn Fn(&[Part]) -> Paint) -> Part {
    let painted = |parts: &[Part]| {
        (lay(parts).iter()).fold(made.clone(), |part, (kind, codes)| {
            part.with_paint(*kind, codes)
        })
    };
    let sprayed = from.iter().enumerate().find_map(|(at, one)| {
        let field = one.part.airbrush().filter(|_| !one.cutter)?;
        field.meets(&one.to, &made.mesh).then_some((at, one, field))
    });
    let whole: Vec<Part> = from.iter().map(|one| one.part.clone()).collect();
    let Some((at, one, field)) = sprayed else {
        return painted(&whole);
    };
    let facets = one.part.mesh.triangles.len();
    let codes = one.part.paint_codes(PaintKind::Color);
    let mut parts = whole.clone();
    parts[at] = parts[at].with_paint(PaintKind::Color, &field.without(facets, &codes));
    // The halves of a cut, put together again, have the same field: the
    // specks of the others are its too, as long as they are as baked.
    for (other, from) in from.iter().enumerate().filter(|(other, _)| *other != at) {
        let codes = from.part.paint_codes(PaintKind::Color);
        if let Some(own) = from.part.airbrush().filter(|_| !from.cutter)
            && field.same_colour(&one.to, own, &from.to)
            && !touched_up(own, &from.part.mesh, &codes)
        {
            let codes = own.without(from.part.mesh.triangles.len(), &codes);
            parts[other] = parts[other].with_paint(PaintKind::Color, &codes);
        }
    }
    let next = painted(&parts);
    // Only that part's colour, as one paint and as another.
    let alone = |codes: &[(u32, String)]| {
        let mut parts: Vec<Part> = from.iter().map(|one| unpainted(one.part)).collect();
        parts[at] = parts[at].with_paint(PaintKind::Color, codes);
        (lay(&parts).into_iter())
            .find(|(kind, _)| *kind == PaintKind::Color)
            .map_or_else(Vec::new, |(_, codes)| codes)
    };
    let touched = (field.last_bake(facets, &codes)).map(|before| (alone(&before), alone(&codes)));
    let under = next.paint_codes(PaintKind::Color);
    let laid = Laid {
        under: &under,
        touched: (touched.as_ref()).map(|(before, now)| (before.as_slice(), now.as_slice())),
    };
    let ladder = |a, b, step, steps| mix_step(mixed, a, b, step, steps);
    let carried = carry(
        field,
        &one.part.mesh,
        &made.mesh,
        &one.to,
        &laid,
        Some(&ladder),
    );
    match carried {
        Some((codes, field)) => next
            .with_paint(PaintKind::Color, &codes)
            .with_airbrush(Some(Arc::new(field))),
        // It gave up: the colour stays as what was baked of it.
        None => painted(&whole),
    }
}

/// A part without what is painted and sprayed on it.
pub(super) fn bare(part: &Part) -> Part {
    (PaintKind::ALL.into_iter())
        .filter(|kind| part.has_paint(*kind))
        .fold(part.with_airbrush(None), |part, kind| {
            part.with_paint(kind, &[])
        })
}

/// A part's mesh with nothing on it.
fn unpainted(part: &Part) -> Part {
    Part {
        paint: None,
        seam: None,
        kept: None,
        ..part.clone()
    }
}

/// The paint of `parts`, which are where `from` are, on a mesh made of
/// them. A triangle one of them has keeps its pieces, another is given what
/// is painted nearest to each place of it.
fn by_place(
    from: &[MadeOf],
    parts: &[Part],
    mesh: &Mesh,
    within: f64,
    own: Option<usize>,
) -> Paint {
    struct Placed {
        tree: Tree,
        mesh: Mesh,
        cutter: bool,
        mirrored: bool,
        back: Transform,
    }
    // Each as it lies in the made mesh's coordinates.
    let sources: Vec<Option<Placed>> = (from.iter())
        .map(|one| {
            let mut placed = Mesh::default();
            placed.append(&one.part.mesh, &one.to);
            if one.cutter {
                // Its wall is seen from the other side.
                placed.triangles.iter_mut().for_each(|t| t.swap(1, 2));
            }
            Some(Placed {
                tree: Tree::new(&placed),
                mesh: placed,
                cutter: one.cutter,
                mirrored: one.to.is_mirrored(),
                back: one.to.inverse()?,
            })
        })
        .collect();
    let key = |mesh: &Mesh, t: usize| mesh.triangle(t).map(|c| c.map(|c| (c + 0.0).to_bits()));
    let mut was: HashMap<_, (usize, u32)> = HashMap::new();
    for (at, source) in sources.iter().enumerate().rev() {
        let Some(source) = source.as_ref().filter(|s| !s.cutter && !s.mirrored) else {
            continue;
        };
        was.extend(
            (0..source.mesh.triangles.len()).map(|t| (key(&source.mesh, t), (at, t as u32))),
        );
    }
    // Where each place of the made surface comes from.
    let origin = |place: [f64; 3], normal: [f64; 3]| {
        let mut best: Option<(f64, usize, u32)> = None;
        for (at, source) in sources.iter().enumerate() {
            let Some(source) = source else { continue };
            let most = best.map_or(within, |(d, ..)| d);
            let found = source.tree.closest_facing(place, normal, most);
            if let Some((d, t)) = found
                && best.is_none_or(|(least, ..)| d + 1e-4 < least)
            {
                best = Some((d, at, t as u32));
            }
        }
        best
    };
    (PaintKind::ALL.into_iter())
        .filter_map(|kind| {
            let painted: Vec<Option<Painted>> =
                parts.iter().map(|part| Painted::new(part, kind)).collect();
            // What a part's unpainted skin is given.
            let skin = |at: usize| match own {
                Some(own) if kind == PaintKind::Color && parts[at].filament != own => {
                    u8::try_from(parts[at].filament).unwrap_or(0)
                }
                _ => 0,
            };
            let plain = |at: usize| painted[at].is_none() && (from[at].cutter || skin(at) == 0);
            if (0..parts.len()).all(plain) {
                return None;
            }
            let state = |at: usize, t: u32, place: [f64; 3]| {
                if from[at].cutter {
                    return 0;
                }
                let of = (painted[at].as_ref()).map_or(0, |own| own.at(place, t));
                match if of == 0 { skin(at) } else { of } {
                    state if own == Some(usize::from(state)) && kind == PaintKind::Color => 0,
                    state => state,
                }
            };
            let codes = (0..mesh.triangles.len())
                .into_par_iter()
                .filter_map(|t| {
                    if let Some(&(at, same)) = was.get(&key(mesh, t))
                        && skin(at) == 0
                    {
                        let text = painted[at].as_ref()?.texts.get(&same)?;
                        return Some((t as u32, text.clone()));
                    }
                    let corners = mesh.triangle(t);
                    let normal = normal_of(corners.map(|p| p.map(f64::from)))?;
                    let at = |place: [f64; 3]| {
                        origin(place, normal).map_or(0, |(_, at, t)| {
                            let back = sources[at].as_ref().map_or(place, |s| s.back.apply(place));
                            state(at, t, back)
                        })
                    };
                    let nodes = pieces(corners, &at, DEEPEST);
                    (nodes != [Node::Leaf(0)]).then(|| (t as u32, code::write(&nodes)))
                })
                .collect();
            Some((kind, codes))
        })
        .collect()
}

/// A triangle's unit normal; none for one of no area.
fn normal_of([a, b, c]: [[f64; 3]; 3]) -> Option<[f64; 3]> {
    let u: [f64; 3] = std::array::from_fn(|k| b[k] - a[k]);
    let v: [f64; 3] = std::array::from_fn(|k| c[k] - a[k]);
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = n.iter().map(|c| c * c).sum::<f64>().sqrt();
    (length > 0.0).then(|| n.map(|c| c / length))
}

/// `made` with all that is on `part`, whose triangles it has, their corners
/// moved: the paint as it is, and what was sprayed gone along with the
/// surface.
pub(super) fn followed(part: &Part, made: Part) -> Part {
    let field = part.airbrush().cloned();
    let made =
        (paint_of(part).iter()).fold(made, |made, (kind, codes)| made.with_paint(*kind, codes));
    match field {
        Some(field) => {
            let field = field.followed(&part.mesh, &made.mesh);
            made.with_airbrush(Some(Arc::new(field)))
        }
        None => made,
    }
}

/// The share of the second of a pair in a mixed filament, percent; none for
/// one that is not a step between two (`ladder_rows`). The reference takes
/// a gradient from one to the other for an even step; not followed.
fn share(row: &Row) -> Option<i32> {
    if row.turns == Turns::Picture || row.ids.len() > 2 || row.gradient {
        return None;
    }
    let turns: Vec<&String> = row.pattern.iter().flatten().collect();
    if turns.is_empty() {
        return Some(row.mix_b);
    }
    let second = turns.iter().filter(|turn| turn.as_str() == "2").count();
    Some((100.0 * second as f64 / turns.len() as f64).round() as i32)
}

/// The project's mixed filament nearest `step` of `steps` from `a` to `b`,
/// nearer than a quarter of a step (`pick_ladder`).
pub fn mix_step(mixed: &Mixed, a: u8, b: u8, step: u32, steps: u32) -> Option<u8> {
    if a == b {
        return None;
    }
    let (a, b) = (usize::from(a), usize::from(b));
    let wanted = 100.0 * f64::from(step) / f64::from(steps);
    let mut best = None;
    let mut off = 25.0 / f64::from(steps);
    for (number, row) in mixed.numbered() {
        let Some(second) = share(row) else { continue };
        let second = match (row.a, row.b) {
            pair if pair == (a, b) => second,
            pair if pair == (b, a) => 100 - second,
            _ => continue,
        };
        let away = (f64::from(second) - wanted).abs();
        if away < off
            && let Ok(number) = u8::try_from(number)
        {
            (best, off) = (Some(number), away);
        }
    }
    best
}

/// How much larger than it is a part is printed (`airbrush_print_scale`).
fn print_scale(part: &Part, copy: Option<&ModelCopy>) -> f32 {
    let placed = copy.map_or(part.transform, |copy| {
        part.transform.then(&copy.transform())
    });
    let scale = placed.determinant().abs().cbrt() as f32;
    if scale <= 0.0 || (scale - 1.0).abs() < 1e-5 {
        1.0
    } else {
        scale
    }
}

impl Model {
    /// Bakes what is sprayed on an object's parts again where they are
    /// printed at another size than it was baked for, by more than one half
    /// percent: the grain is a length as printed
    /// (`airbrush_rebake_after_scale`). The object's first copy counts.
    pub(super) fn bake_for_size(&mut self, at: usize) {
        let object = &self.objects[at];
        let copy = object.copies.first();
        let stale: Vec<(usize, f32)> = (object.shape.parts.iter().enumerate())
            .filter_map(|(index, part)| {
                let was = part.airbrush().filter(|_| printed(part))?.params()?.scale;
                let now = print_scale(part, copy);
                ((now - was).abs() > 0.005 * now.max(was)).then_some((index, now))
            })
            .collect();
        if stale.is_empty() {
            return;
        }
        let mixed = self.mixed();
        let ladder = |a, b, step, steps| mix_step(&mixed, a, b, step, steps);
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        for (index, scale) in stale {
            let part = &list[index];
            let Some(mut field) = part.airbrush().map(|field| (**field).clone()) else {
                continue;
            };
            let Some(mut params) = field.params() else {
                continue;
            };
            params.scale = scale;
            let codes = part.paint_codes(PaintKind::Color);
            let ladder = (params.steps >= 2).then_some(&ladder as _);
            // One whose own paint cannot be told from the rest stays.
            let Some(baked) = edge_mesh::airbrush::bake(
                &part.mesh, &field, &codes, &params, ladder, false, false,
            ) else {
                continue;
            };
            field.set_params(&params);
            field.record = baked.record;
            list[index] = part
                .with_paint(PaintKind::Color, &baked.paint)
                .with_airbrush(Some(Arc::new(field)));
        }
        self.objects[at].shape = Shape::keeping(list, shape.ids.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The steps of a mix are the project's mixed filaments of that pair,
    /// either way round, by share or by pattern; not a gradient, and none
    /// farther than a quarter of a step.
    #[test]
    fn a_mix_step_is_the_nearest_mixed_filament_of_the_pair() {
        let mut quarter = Row::pair(1, 2, 25);
        let mut turned = Row::pair(2, 1, 25);
        let mut half = Row::pair(1, 2, 50);
        assert!(half.set_pattern("1122"));
        let mut gradient = Row::pair(1, 3, 50);
        gradient.gradient = true;
        for (at, row) in [&mut quarter, &mut turned, &mut half, &mut gradient]
            .into_iter()
            .enumerate()
        {
            row.id = at as u64 + 1;
            row.custom = true;
        }
        let mixed = Mixed::parse("", 3).with_rows(vec![quarter, turned, half, gradient]);
        let steps = |a, b| [1, 2, 3].map(|step| mix_step(&mixed, a, b, step, 4));
        assert_eq!(steps(1, 2), [Some(4), Some(6), Some(5)]);
        assert_eq!(steps(2, 1), [Some(5), Some(6), Some(4)]);
        assert_eq!((steps(1, 3), steps(1, 1)), ([None; 3], [None; 3]));
        // A third or a fifth of the way, 25 % is just the tolerance off: not
        // that step.
        assert_eq!(
            [3, 5].map(|steps| mix_step(&mixed, 1, 2, 1, steps)),
            [None; 2]
        );
    }
}
