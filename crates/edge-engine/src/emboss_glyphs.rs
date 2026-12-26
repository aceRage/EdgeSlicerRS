//! Text placed letter by letter ("Per glyph"): each line of the text laid
//! along the outline of a section through the object, every letter
//! standing square to it (slic3r/GUI/TextLines.cpp `TextLinesModel::init`,
//! `select_closest_contour`; libslic3r/Emboss.cpp `sample_slice`,
//! `calculate_angles`; Jobs/EmbossJob.cpp `create_mesh_per_glyph`,
//! `cut_per_glyph_surface`).
//!
//! What the reference makes. The object's other printed parts are cut by a
//! plane through each line, a third of the letters' height over its base
//! line and square to the text; of the outlines there the one nearest the
//! text's origin is the line's, and the letters are set out along it from
//! the point nearest the origin, each as far from the one before it as
//! their middles are apart, in a straight line. A letter faces square to
//! the line between the two points of the outline 5 mm either way of it.
//! It is raised as a flat letter is; with "Use surface" it is cut from the
//! surface along the way it faces.
//!
//! Not as there:
//! - where a line's plane meets nothing, nor the plane through the text's
//!   origin tried after it, the reference sets every letter of the line on
//!   the origin, one on the other; here the line stays flat as without
//!   "Per glyph";
//! - on a part so small that no point of its outline is 5 mm away, the
//!   reference takes the letter to face along the text rather than off the
//!   part; here a nearer pair of points is taken;
//! - "From surface": the reference moves the letters off the outline by
//!   the panel's figure and leaves the text where it is, and measures the
//!   figure from there when the tool is opened again, so that the letters
//!   jump back at the next change. Here the text itself is moved, as a
//!   flat one is, and the letters stand off by what is measured.

use std::sync::Arc;

use edge_3mf::{EmbossShape, PartKind, TextConfiguration, TextVolume};
use edge_geom::{ExPolygon, Point2, Polygon, scaled, unscaled};
use edge_mesh::{Mesh, Transform};
use edge_text::Font;
use rayon::prelude::*;

use super::super::{Model, refused};
use super::surface::{NO_SURFACE, Surface, try_on_surface};
use super::{
    Embossed, NewEmboss, TextFonts, UNION_DELTA, UNION_MAX_HEAL, check_text, font_prop, raise,
    text_name, transform_of, turn,
};
use crate::Failure;

/// How far either way of a letter the outline is looked at for the way it
/// faces, in mm (`create_mesh_per_glyph`'s `em_2_mm`).
const FACING_MM: f64 = 5.0;

/// A place on a closed outline: the corner the edge it is on starts from,
/// and the point (`PolygonPoint`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    corner: usize,
    at: Point2,
}

/// What a line of the text is laid along (`TextLine`): the outline of a
/// section of the object in the text's X and downward Z, and the place on
/// it nearest the text's origin. Empty where the object has none.
#[derive(Clone, Debug, Default)]
pub struct TextLine {
    outline: Polygon,
    start: Place,
    /// The section's height along the text's Y, in mm.
    y: f64,
}

impl TextLine {
    /// The outline's corners in the text's frame, in mm.
    pub fn points(&self) -> impl Iterator<Item = [f64; 3]> + '_ {
        (self.outline.points.iter()).map(|p| [unscaled(p.x), self.y, -unscaled(p.y)])
    }

    fn is_empty(&self) -> bool {
        self.outline.points.len() < 3
    }
}

/// The heights along the text's Y the lines of `config` are cut at, in mm.
pub fn line_centers(font: &Font, config: &TextConfiguration) -> Vec<f64> {
    let lines = 1 + config.text.matches('\n').count();
    edge_text::line_centers(font, &font_prop(config), lines)
}

fn minus(a: Point2, b: Point2) -> [f64; 2] {
    [(a.x - b.x) as f64, (a.y - b.y) as f64]
}

fn along(from: Point2, dir: [f64; 2], t: f64) -> Point2 {
    Point2 {
        x: from.x + (dir[0] * t).round() as i64,
        y: from.y + (dir[1] * t).round() as i64,
    }
}

/// `place` moved along the outline to the first point `distance` away from
/// it in a straight line, forwards or `back`wards (Emboss.cpp
/// `point_in_distance`, `point_in_reverse_distance`); none when no point
/// of the outline is that far away.
fn walked(outline: &[Point2], place: Place, distance: f64, back: bool) -> Option<Place> {
    let size = outline.len();
    let wanted = distance * distance;
    // The corners in the order they are come to, and the corner each edge
    // to them starts from.
    let steps = (0..size).map(|step| {
        if back {
            let corner = (place.corner + size - step) % size;
            (corner, corner)
        } else {
            let corner = (place.corner + 1 + step) % size;
            (corner, (corner + size - 1) % size)
        }
    });
    let mut from = place.at;
    for (first, (corner, edge)) in steps.enumerate() {
        let to = outline[corner];
        let away = minus(to, place.at);
        let far = away[0] * away[0] + away[1] * away[1];
        if far < wanted {
            from = to;
            continue;
        }
        if first == 0 {
            // On the edge it stands on.
            let t = if far > 0.0 {
                (wanted / far).sqrt()
            } else {
                0.0
            };
            return Some(Place {
                corner: edge,
                at: along(place.at, away, t),
            });
        }
        // Where the edge leaves the circle about the place: `from` is
        // within it, `to` is not.
        let edge_dir = minus(to, from);
        let start = minus(from, place.at);
        let a = edge_dir[0] * edge_dir[0] + edge_dir[1] * edge_dir[1];
        let b = 2.0 * (start[0] * edge_dir[0] + start[1] * edge_dir[1]);
        let c = start[0] * start[0] + start[1] * start[1] - wanted;
        let root = (b * b - 4.0 * a * c).max(0.0).sqrt();
        let t = if a > 0.0 {
            ((root - b) / (2.0 * a)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        return Some(Place {
            corner: edge,
            at: along(from, edge_dir, t),
        });
    }
    None
}

/// The way a letter at `place` faces: the angle of the outline's normal
/// there (`calculate_angle`).
fn facing(outline: &[Point2], place: Place) -> f64 {
    let mut distance = scaled(FACING_MM) as f64;
    // At least a hundredth of a millimetre.
    while distance > scaled(0.01) as f64 {
        let ahead = walked(outline, place, distance, false);
        let behind = walked(outline, place, distance, true);
        if let (Some(ahead), Some(behind)) = (ahead, behind) {
            let dir = minus(behind.at, ahead.at);
            if dir != [0.0, 0.0] {
                return dir[0].atan2(-dir[1]);
            }
        }
        distance /= 2.0;
    }
    -std::f64::consts::FRAC_PI_2
}

/// Where each letter of a line goes on its outline (`sample_slice`), by
/// the letters' boxes along X in mm, none for one that shows nothing. (The
/// reference counts the letters left of the origin without the spaces
/// among them, and so sets out the last of those to its right.)
fn sampled(line: &TextLine, letters: &[Option<[f64; 2]>]) -> Vec<Place> {
    let outline = &line.outline.points;
    // Those that start left of the origin are set out leftwards.
    let split = (letters.iter().enumerate())
        .find(|(_, reach)| reach.is_some_and(|[low, _]| low >= 0.0))
        .map_or(letters.len(), |(at, _)| at);
    let mut places = vec![line.start; letters.len()];
    let set = |places: &mut [Place],
               order: &mut dyn Iterator<Item = usize>,
               from: (f64, Place),
               back: bool| {
        let (mut middle, mut place) = from;
        for at in order {
            if let Some([low, high]) = letters[at] {
                let next = (low + high) / 2.0;
                let distance = scaled((next - middle).abs()) as f64;
                // A letter further off than any point of the outline stays
                // with the one before it.
                place = walked(outline, place, distance, back).unwrap_or(place);
                middle = next;
            }
            places[at] = place;
        }
    };
    // Rightwards the outline runs forwards: the object is on its left, as
    // the text sees it from the side its Z looks to.
    set(
        &mut places,
        &mut (split..letters.len()),
        (0.0, line.start),
        false,
    );
    let from = match letters.get(split).copied().flatten() {
        Some([low, high]) => ((low + high) / 2.0, places[split]),
        None => (0.0, line.start),
    };
    set(&mut places, &mut (0..split).rev(), from, true);
    places
}

/// A letter with where it stands in the text's frame: its shape with its
/// middle at X 0, and the frame it is raised in.
struct Letter {
    shape: Vec<ExPolygon>,
    frame: Transform,
}

/// The letters of a text set out on their lines. `scale` is mm per shape
/// unit.
fn set_out(
    text: &str,
    letters: Vec<Vec<ExPolygon>>,
    lines: &[TextLine],
    scale: f64,
    off: f64,
) -> Vec<Letter> {
    let mut out = Vec::new();
    let mut letters = letters.into_iter();
    for (words, line) in text.split('\n').zip(lines) {
        let count = words.chars().count();
        let shapes: Vec<Vec<ExPolygon>> = letters.by_ref().take(count).collect();
        // The new line's own, empty.
        letters.next();
        let reach: Vec<Option<[i64; 2]>> = (shapes.iter())
            .map(|shape| edge_text::extents(shape).map(|(low, high)| [low.x, high.x]))
            .collect();
        let in_mm: Vec<_> = (reach.iter())
            .map(|r| r.map(|r| r.map(|x| x as f64 * scale)))
            .collect();
        let places = if line.is_empty() {
            Vec::new()
        } else {
            sampled(line, &in_mm)
        };
        for (at, (mut shape, reach)) in shapes.into_iter().zip(reach).enumerate() {
            let Some([low, high]) = reach else { continue };
            let middle = (low + high) / 2;
            edge_text::translate(&mut shape, Point2 { x: -middle, y: 0 });
            let lift = Transform::translation([0.0, 0.0, off]);
            let frame = match places.get(at) {
                Some(place) => {
                    let angle = facing(&line.outline.points, *place) + std::f64::consts::FRAC_PI_2;
                    let to = [unscaled(place.at.x), 0.0, -unscaled(place.at.y)];
                    lift.then(&transform_of(turn(angle, [0.0, 1.0, 0.0])))
                        .then(&Transform::translation(to))
                }
                None => lift.then(&Transform::translation([middle as f64 * scale, 0.0, 0.0])),
            };
            out.push(Letter { shape, frame });
        }
    }
    out
}

/// The text of `config` raised `depth` mm letter by letter on `lines`
/// ([`Model::emboss_lines`]), for a part of `kind`, in the text's own
/// frame: flat letters `off` mm off the outline (`create_mesh_per_glyph`),
/// or, with a `surface`, each cut from it (`cut_per_glyph_surface`).
/// Refused as [`super::emboss`] and [`super::emboss_on_surface`] refuse.
pub fn emboss_per_glyph(
    fonts: TextFonts<'_>,
    config: &TextConfiguration,
    depth: f64,
    kind: PartKind,
    lines: &[TextLine],
    off: f64,
    surface: Option<&Surface>,
) -> Result<NewEmboss, Failure> {
    check_text(config, depth)?;
    let prop = font_prop(config);
    let mut setter = edge_text::Typesetter::new(fonts.font, fonts.fallback, prop);
    let letters = setter.letters(&config.text).map_err(|e| e.to_string())?;
    let shapes = letters.into_iter().map(|letter| letter.shape).collect();
    let scale = edge_text::shape_scale(fonts.font, &prop);
    let off = if surface.is_some() { 0.0 } else { off };
    let letters = set_out(&config.text, shapes, lines, scale, off);
    if letters.is_empty() {
        return Err(refused("Font doesn't have any shape for given text."));
    }
    let mesh = match surface {
        None => {
            let mut mesh = Mesh::default();
            for letter in &letters {
                mesh.append(&raised(&letter.shape, scale, depth, kind)?, &letter.frame);
            }
            mesh
        }
        Some(surface) => cut_letters(&letters, scale, depth, kind, surface)?,
    };
    Ok(NewEmboss {
        name: text_name(&config.text),
        volume: Embossed::Text(Arc::new(TextVolume {
            text: config.clone(),
            shape: EmbossShape {
                scale,
                depth,
                use_surface: surface.is_some(),
                ..EmbossShape::default()
            },
        })),
        mesh,
    })
}

/// One letter raised; one whose outline does not close as it is (skewed
/// or grown until it touches itself) is healed first, as a whole text is.
pub(super) fn raised(
    shape: &[ExPolygon],
    scale: f64,
    depth: f64,
    kind: PartKind,
) -> Result<Mesh, Failure> {
    raise(shape, scale, depth, kind).or_else(|_| {
        let (healed, _) =
            edge_text::union_with_delta(&[shape.to_vec()], UNION_DELTA, UNION_MAX_HEAL)
                .map_err(|e| e.to_string())?;
        raise(&healed, scale, depth, kind)
    })
}

/// Letters each cut from `surface` along the way it faces, put together;
/// one the surface has nothing for is left out, unless that is all.
fn cut_letters(
    letters: &[Letter],
    scale: f64,
    depth: f64,
    kind: PartKind,
    surface: &Surface,
) -> Result<Mesh, Failure> {
    let tall = letters
        .iter()
        .filter_map(|letter| edge_text::extents(&letter.shape))
        .map(|(low, high)| (low.y.abs().max(high.y.abs())) as f64 * scale)
        .fold(0.0, f64::max);
    // The letters turn about the text's Y: the model between the lowest and
    // the highest of them is all that they can meet.
    let around = surface.within_height(tall + 2.0)?;
    let cut: Vec<Option<Mesh>> = letters
        .par_iter()
        .map(|letter| {
            let back = (letter.frame.inverse()).ok_or_else(|| refused("a letter lies flat"))?;
            let Some(seen) = Surface::new([(&around, back)]) else {
                return Ok(None);
            };
            try_on_surface(&letter.shape, scale, depth, kind, &seen)
        })
        .collect::<Result<_, Failure>>()?;
    let mut mesh = Mesh::default();
    for (letter, cut) in letters.iter().zip(cut) {
        if let Some(cut) = cut {
            mesh.append(&cut, &letter.frame);
        }
    }
    if mesh.triangles.is_empty() {
        return Err(refused(NO_SURFACE));
    }
    Ok(mesh)
}

/// The outline of `sections` nearest the origin, and the place on it that
/// is (`select_closest_contour`).
fn nearest_outline(sections: &[Polygon]) -> Result<Option<(Polygon, Place)>, Failure> {
    let regions = edge_clip::union(sections).map_err(|e| e.to_string())?;
    let mut best: Option<(f64, &Polygon, Place)> = None;
    for ring in regions.iter().flat_map(ExPolygon::rings) {
        let points = &ring.points;
        for corner in 0..points.len() {
            let from = points[corner];
            let dir = minus(points[(corner + 1) % points.len()], from);
            let length = dir[0] * dir[0] + dir[1] * dir[1];
            let t = if length > 0.0 {
                (-(from.x as f64 * dir[0] + from.y as f64 * dir[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let at = along(from, dir, t);
            let (x, y) = (at.x as f64, at.y as f64);
            let far = x * x + y * y;
            if best.is_none_or(|(was, _, _)| far < was) {
                best = Some((far, ring, Place { corner, at }));
            }
        }
    }
    Ok(best.map(|(_, ring, place)| (ring.clone(), place)))
}

impl Model {
    /// What the lines of a text in `object` (`part`, none for one not yet
    /// added) standing at `frame` are laid along: the outlines of the
    /// object's other printed parts at the heights `centers` along the
    /// text's Y ([`line_centers`]), and at its origin for a height where
    /// there are none (`TextLinesModel::init`).
    pub fn emboss_lines(
        &self,
        object: u64,
        part: Option<u64>,
        frame: &Transform,
        centers: &[f64],
    ) -> Result<Vec<TextLine>, Failure> {
        let at = self.object_at(object)?;
        let shape = &self.objects[at].shape;
        let back = frame
            .inverse()
            .ok_or_else(|| refused("the text is squashed flat"))?;
        // The text's X, its depth downwards and its Y (`get_rotation`).
        let stood = back.then(&Transform {
            rows: [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [0.0; 3]],
        });
        let mut heights: Vec<f64> = centers.to_vec();
        heights.push(0.0);
        heights.sort_by(f64::total_cmp);
        heights.dedup();
        let mut sections: Vec<Vec<Polygon>> = vec![Vec::new(); heights.len()];
        for (held, id) in shape.parts.iter().zip(&shape.ids) {
            if held.kind != PartKind::Normal || Some(*id) == part {
                continue;
            }
            let mut placed = Mesh::default();
            placed.append(&held.mesh, &held.transform.then(&stood));
            for (section, layer) in (sections.iter_mut()).zip(edge_slice::slice(&placed, &heights))
            {
                section.extend(layer.polygons);
            }
        }
        let at_height = |y: f64| -> &[Polygon] {
            (heights.iter().position(|height| *height == y)).map_or(&[], |at| &sections[at])
        };
        centers
            .iter()
            .map(|&y| {
                let found = match nearest_outline(at_height(y))? {
                    Some(found) => Some(found),
                    None => nearest_outline(at_height(0.0))?,
                };
                Ok(match found {
                    Some((outline, start)) => TextLine { outline, start, y },
                    None => TextLine {
                        y,
                        ..TextLine::default()
                    },
                })
            })
            .collect()
    }
}
