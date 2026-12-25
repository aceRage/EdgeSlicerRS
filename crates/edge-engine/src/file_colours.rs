//! The colours a model file comes in, printed with the filaments at hand
//! ("Obj file Import color": ObjColorDialog.cpp, ObjColorUtils.hpp
//! `QuantKMeans`): colours alike are put together, each group is given a
//! filament, and the part is painted with them (Model.cpp
//! `paint_volume_from_vertex_colors`, `paint_volume_from_face_colors`).

use std::collections::HashMap;
use std::sync::Arc;

use edge_config::mixed::{colour_distance, lab};
use edge_mesh::Mesh;
use edge_mesh::obj::{Colours, Look};
use edge_mesh::selector::code::{self, Node};

use super::{Model, ModelObject, Shape, refused};
use crate::{Bed, Failure, PaintKind};

type Rgb = [u8; 3];

/// The most groups colours are put into (`max_cluster`).
pub const MOST_GROUPS: usize = 15;
/// How often groups are drawn anew at the most.
const ROUNDS: usize = 300;

/// The colours of a file, those alike together, in the order they are first
/// met in it.
#[derive(Clone, Debug, PartialEq)]
pub struct ColourGroups {
    /// The colour each group stands for.
    pub colours: Vec<Rgb>,
    /// How much of what has a colour is of each, from 0 to 1.
    pub shares: Vec<f64>,
    /// The group of each vertex or triangle; none for one without a colour.
    of: Vec<Option<usize>>,
}

impl ColourGroups {
    /// Puts colours together in `count` groups or fewer; without a number
    /// in as many as there are colours, up to [`MOST_GROUPS`]. The same
    /// colours make the same groups every time, which the reference's,
    /// begun at random, need not.
    pub fn new(each: &[Option<Rgb>], count: Option<usize>) -> Self {
        let mut places: HashMap<Rgb, usize> = HashMap::new();
        let mut distinct: Vec<(Rgb, f64)> = Vec::new();
        for colour in each.iter().flatten() {
            let at = *places.entry(*colour).or_insert_with(|| {
                distinct.push((*colour, 0.0));
                distinct.len() - 1
            });
            distinct[at].1 += 1.0;
        }
        let count = count.unwrap_or(MOST_GROUPS).clamp(1, MOST_GROUPS);
        let group = if distinct.len() <= count {
            (0..distinct.len()).collect()
        } else {
            alike(&distinct, count)
        };
        // Numbered as they are first met, those with nothing left out.
        let mut numbers: HashMap<usize, usize> = HashMap::new();
        let mut sums: Vec<([f64; 3], f64)> = Vec::new();
        let group: Vec<usize> = (group.iter().zip(&distinct))
            .map(|(old, (colour, times))| {
                let at = *numbers.entry(*old).or_insert_with(|| {
                    sums.push(([0.0; 3], 0.0));
                    sums.len() - 1
                });
                let (sum, all) = &mut sums[at];
                (sum.iter_mut().zip(colour)).for_each(|(sum, c)| *sum += f64::from(*c) * times);
                *all += times;
                at
            })
            .collect();
        let all: f64 = sums.iter().map(|(_, times)| times).sum();
        Self {
            colours: (sums.iter())
                .map(|(sum, times)| sum.map(|c| (c / times).round() as u8))
                .collect(),
            shares: sums.iter().map(|(_, times)| times / all).collect(),
            of: (each.iter())
                .map(|colour| Some(group[places[&(*colour)?]]))
                .collect(),
        }
    }

    /// The filament, from 1, that looks most like each group: what the
    /// dialog begins with (`deal_approximate_match_btn`). `filaments` are
    /// the colours at hand; 1 where there are none.
    pub fn nearest(&self, filaments: &[Rgb]) -> Vec<usize> {
        (self.colours.iter())
            .map(|colour| {
                (filaments.iter().enumerate())
                    .map(|(at, other)| (at + 1, colour_distance(*colour, *other)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map_or(1, |(number, _)| number)
            })
            .collect()
    }
}

/// How far apart two places in Lab are, squared.
fn apart(a: &[f64; 3], b: &[f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum()
}

/// The group of each of `distinct` colours, of `count` groups drawn round
/// their middles in Lab, each colour counting as often as it is there. The
/// first middle is the colour met most, each next one the colour that is
/// furthest from all so far for how often it is there.
fn alike(distinct: &[(Rgb, f64)], count: usize) -> Vec<usize> {
    let points: Vec<([f64; 3], f64)> = (distinct.iter())
        .map(|(colour, times)| (lab(*colour).map(f64::from), *times))
        .collect();
    let first = (points.iter().enumerate())
        .max_by(|a, b| a.1.1.total_cmp(&b.1.1).then(b.0.cmp(&a.0)))
        .map_or(0, |(at, _)| at);
    let mut middles = vec![points[first].0];
    let mut nearest: Vec<f64> = (points.iter())
        .map(|(point, _)| apart(point, &middles[0]))
        .collect();
    while middles.len() < count {
        let next = (points.iter().zip(&nearest).enumerate())
            .map(|(at, ((_, times), far))| (at, far * times))
            .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
        let Some((at, _)) = next.filter(|(_, far)| *far > 0.0) else {
            break;
        };
        let middle = points[at].0;
        for ((point, _), far) in points.iter().zip(&mut nearest) {
            *far = far.min(apart(point, &middle));
        }
        middles.push(middle);
    }
    let mut group = vec![usize::MAX; points.len()];
    for _ in 0..ROUNDS {
        let mut moved = false;
        for ((point, _), group) in points.iter().zip(&mut group) {
            let to = (middles.iter().enumerate())
                .map(|(at, middle)| (at, apart(point, middle)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(0, |(at, _)| at);
            moved |= *group != to;
            *group = to;
        }
        if !moved {
            break;
        }
        let mut sums = vec![([0.0; 3], 0.0); middles.len()];
        for ((point, times), group) in points.iter().zip(&group) {
            let (sum, all) = &mut sums[*group];
            (sum.iter_mut().zip(point)).for_each(|(sum, c)| *sum += c * times);
            *all += times;
        }
        for (middle, (sum, all)) in middles.iter_mut().zip(sums) {
            if all > 0.0 {
                *middle = sum.map(|c| c / all);
            }
        }
    }
    group
}

/// The paint of a triangle whose corners print in `states`, 0 for the
/// part's own: whole where they are the same; one corner cut off where it
/// differs from the two others; and where all three differ, each corner its
/// own piece and the one in the middle shared by the two sharper ones
/// (Model.cpp `paint_volume_from_vertex_colors`).
fn between(corners: [[f32; 3]; 3], states: [u8; 3]) -> Option<String> {
    let [a, b, c] = states;
    let leaf = Node::Leaf;
    let cut = |special: u8, other: u8, corner: u8| {
        vec![
            Node::Split { sides: 2, special },
            leaf(other),
            leaf(other),
            leaf(corner),
        ]
    };
    let nodes = if a == b && b == c {
        if a == 0 {
            return None;
        }
        vec![leaf(a)]
    } else if b == c {
        cut(0, b, a)
    } else if a == c {
        cut(1, a, b)
    } else if a == b {
        cut(2, a, c)
    } else {
        // The bluntest corner is the one opposite the longest side.
        let far = |x: usize, y: usize| {
            (corners[x].iter().zip(&corners[y]))
                .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
                .sum::<f64>()
        };
        let opposite = [far(1, 2), far(2, 0), far(0, 1)];
        let blunt = (0..3).fold(0, |at, next| {
            if opposite[next] > opposite[at] {
                next
            } else {
                at
            }
        });
        let (special, last, first) = [(1, c, b), (2, c, a), (0, a, b)][blunt];
        vec![
            Node::Split {
                sides: 3,
                special: 0,
            },
            Node::Split { sides: 1, special },
            leaf(last),
            leaf(first),
            leaf(c),
            leaf(b),
            leaf(a),
        ]
    };
    Some(code::write(&nodes))
}

/// What a mesh is painted with, each of its vertices or triangles in the
/// filament `prints` has for it, but for what prints in the part's `own`
/// and what has none.
fn painted(
    mesh: &Mesh,
    colours: &Colours,
    prints: &[Option<usize>],
    own: usize,
) -> Vec<(u32, String)> {
    let state = |at: usize| {
        (prints[at].filter(|number| *number != own))
            .and_then(|number| u8::try_from(number).ok())
            .unwrap_or(0)
    };
    (mesh.triangles.iter().enumerate())
        .filter_map(|(index, triangle)| {
            let states = match colours {
                Colours::Vertices(_) => triangle.map(|at| state(at as usize)),
                Colours::Triangles(_) => [state(index); 3],
            };
            Some((index as u32, between(mesh.triangle(index), states)?))
        })
        .collect()
}

/// The number most of them have, the first met of several.
fn most(prints: &[Option<usize>]) -> Option<usize> {
    let mut counts: Vec<(usize, usize)> = Vec::new();
    for number in prints.iter().flatten() {
        match counts.iter_mut().find(|(known, _)| known == number) {
            Some((_, count)) => *count += 1,
            None => counts.push((*number, 1)),
        }
    }
    (counts.iter().rev())
        .max_by_key(|(_, count)| *count)
        .map(|(number, _)| *number)
}

impl ModelObject {
    /// The colours a part's file has, while they were not asked about and
    /// the part has the mesh of its file.
    fn file_look(&self, at: usize) -> Option<&Arc<Look>> {
        let part = &self.shape.parts[at];
        let look = part.kept.as_deref()?.look()?;
        let of = match &look.colours {
            Colours::Vertices(_) => part.mesh.vertices.len(),
            Colours::Triangles(_) => part.mesh.triangles.len(),
        };
        (look.colours.each().len() == of).then_some(look)
    }

    /// The colours its file has, by the places of its parts; nothing when
    /// it has none or they were asked about.
    pub fn file_looks(&self) -> Vec<(usize, Arc<Look>)> {
        (0..self.shape.parts.len())
            .filter_map(|at| Some((at, self.file_look(at)?.clone())))
            .collect()
    }
}

/// All the colours of an object's parts, one part's after another's.
pub fn colours_of(looks: &[(usize, Arc<Look>)]) -> Vec<Option<Rgb>> {
    (looks.iter())
        .flat_map(|(_, look)| look.colours.each().iter().copied())
        .collect()
}

impl Model {
    /// Prints an object in the colours of its file, put together in `count`
    /// groups ([`ColourGroups::new`]); `filaments` has the number of each
    /// group's filament, from 1. A part prints in the filament most of it
    /// takes, and the rest is painted on.
    pub fn print_in_colours(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        count: Option<usize>,
        filaments: &[usize],
    ) -> Result<(), Failure> {
        let index = self.object_at(object)?;
        let looks = self.objects[index].file_looks();
        if looks.is_empty() {
            return Err(refused("the file of this object had no colours"));
        }
        let groups = ColourGroups::new(&colours_of(&looks), count);
        if filaments.len() != groups.colours.len() || filaments.contains(&0) {
            return Err(refused("each colour of the file needs a filament"));
        }
        let mut from = 0;
        for (at, look) in &looks {
            let of = &groups.of[from..from + look.colours.each().len()];
            from += of.len();
            let prints: Vec<Option<usize>> = (of.iter())
                .map(|group| group.map(|group| filaments[group]))
                .collect();
            let Some(own) = most(&prints) else { continue };
            let shape = &self.objects[index].shape;
            let (part, mesh) = (shape.ids[*at], shape.parts[*at].mesh.clone());
            let codes = painted(&mesh, &look.colours, &prints, own);
            self.set_part_filament(bed, object, &[part], Some(own))?;
            self.set_paint(bed, object, PaintKind::Color, &[(part, codes)])?;
        }
        // They were asked about.
        let shape = &self.objects[index].shape;
        let (mut parts, ids) = (shape.parts.clone(), shape.ids.clone());
        for (at, _) in &looks {
            let kept = parts[*at].kept.take().map(Arc::unwrap_or_clone);
            parts[*at].kept = kept.map(|kept| Arc::new(kept.with_look(None)));
        }
        self.objects[index].shape = Shape::keeping(parts, ids);
        Ok(())
    }
}
