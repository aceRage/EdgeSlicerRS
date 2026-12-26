//! Drawings among the letters of a text (InlineShapes.cpp
//! `place_inline_shape`): each in a box as high as a capital, on the base
//! line or in the middle of the letters, and styled as they are.

use edge_geom::{Coord, ExPolygon, Point2};

use crate::{Font, Glyph, SHAPE_SCALE, TextError, Typesetter, to_shape_units};

/// How high (or how long, by its longer side) a drawing's own box is
/// (`INLINE_SHAPE_UNIT`).
pub const UNIT: f64 = 1e6;

/// A drawing by itself (`InlineUnitShape`): Y up, the lower left corner of
/// its box at the origin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Unit {
    pub shape: Vec<ExPolygon>,
    pub width: Coord,
    pub height: Coord,
    /// The room it takes along the line.
    pub advance: Coord,
    /// Where the base line is, as a part of the box's height over its lower
    /// side.
    pub baseline: f64,
}

/// What a drawing stands on (`InlineShapeAnchor`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    Baseline,
    XHeightCenter,
    CapCenter,
}

/// How a drawing stands among the letters (`InlineShape`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Its box's height against a capital's.
    pub scale: f32,
    /// How far up, and the room at its sides, in em.
    pub dy: f32,
    pub gap_l: f32,
    pub gap_r: f32,
    pub flip_x: bool,
    pub anchor: Anchor,
}

/// The heights of a capital and of an "x" in font units, 0.7 and 0.5 of the
/// em where the font has nothing over the base line for them
/// (`font_reference_heights`). A font without the letter answers with its
/// box for a missing one, as the reference's reader does.
fn heights(font: &Font) -> Result<[f64; 2], TextError> {
    let face = font.face()?;
    let of = |ch: char| {
        let id = face.glyph_index(ch).unwrap_or_default();
        let top = face.glyph_bounding_box(id)?.y_max;
        (top > 0).then_some(f64::from(top))
    };
    let em = f64::from(font.units_per_em);
    Ok([of('H').unwrap_or(0.7 * em), of('x').unwrap_or(0.5 * em)])
}

impl Typesetter<'_> {
    /// Has `ch` drawn as `drawing` in place of what the fonts have for it;
    /// none is a drawing that cannot be used, and shows nothing.
    pub fn draw(&mut self, ch: char, drawing: Option<(&Unit, &Place)>) -> Result<(), TextError> {
        let glyph = match drawing {
            Some((unit, place)) => self.placed(unit, place)?,
            None => None,
        };
        self.glyphs.insert(ch, glyph);
        Ok(())
    }

    /// The glyphs of the drawings among `chars`, as they are set.
    pub fn drawings(&self, chars: impl IntoIterator<Item = char>) -> Vec<(char, Glyph)> {
        chars
            .into_iter()
            .filter_map(|ch| Some((ch, self.glyphs.get(&ch)?.clone()?)))
            .collect()
    }

    fn placed(&self, unit: &Unit, place: &Place) -> Result<Option<Glyph>, TextError> {
        let [cap, x_height] = heights(self.font)?.map(|height| height / SHAPE_SCALE);
        let em = f64::from(self.font.units_per_em) / SHAPE_SCALE;
        if unit.shape.is_empty() || unit.width <= 0 || unit.height <= 0 || em <= 0.0 {
            return Ok(None);
        }
        let by = cap * f64::from(place.scale).clamp(0.05, 20.0) / unit.height as f64;
        let (width, height) = (unit.width as f64 * by, unit.height as f64 * by);
        let room = match unit.advance {
            advance if advance > 0 => advance as f64 * by,
            _ => width,
        };
        let x = (room - width) / 2.0 + f64::from(place.gap_l) * em;
        let y = f64::from(place.dy) * em
            + match place.anchor {
                Anchor::Baseline => -unit.baseline * height,
                Anchor::XHeightCenter => (x_height - height) / 2.0,
                Anchor::CapCenter => (cap - height) / 2.0,
            };
        let mut shape = unit.shape.clone();
        for ring in shape
            .iter_mut()
            .flat_map(|region| std::iter::once(&mut region.contour).chain(&mut region.holes))
        {
            for p in &mut ring.points {
                let across = if place.flip_x { unit.width - p.x } else { p.x };
                *p = Point2 {
                    x: (across as f64 * by + x).round() as Coord,
                    y: (p.y as f64 * by + y).round() as Coord,
                };
            }
            // Mirrored, a ring runs the other way round.
            if place.flip_x {
                ring.points.reverse();
            }
        }
        self.styled(&mut shape)?;
        if shape.is_empty() {
            return Ok(None);
        }
        let gaps = f64::from(place.gap_l) + f64::from(place.gap_r);
        let own_gap = self
            .prop
            .char_gap
            .map_or(0, |gap| to_shape_units(gap.into()));
        let advance = (room + gaps * em).round() as Coord + own_gap;
        Ok(Some(Glyph {
            shape,
            advance: advance.max(0),
        }))
    }
}
