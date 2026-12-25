//! The pictures a model file covers its surface with, and the colours they
//! give it (libslic3r/Format/GLTF.cpp `TextureImage`, `load_gltf`,
//! `sample_obj_textures`).
//!
//! A picture's file is only carried here, whatever kind it is: who can read
//! it gives its pixels back ([`Look::seen`]).

use std::sync::Arc;

use crate::obj::{Colours, Look};
use crate::selector::code::cut_evenly;

/// How often a covered triangle is cut in four, for the picture to have
/// more than one colour on it (`GLTF_TEXTURE_SUBDIVISION`), and how many
/// pieces that makes.
pub const CUTS: u32 = 2;
pub const PIECES: usize = 16;
/// The largest picture's file that is read (`MAX_TEXTURE_BYTES`).
pub const LARGEST_FILE: usize = 64 << 20;

/// A picture that materials are covered with.
#[derive(Clone, Debug, PartialEq)]
pub struct Covering {
    pub name: String,
    /// Its file as it is; none when there is no such file by the model's.
    pub file: Option<Arc<Vec<u8>>>,
}

/// Where a triangle lies on a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Laid {
    /// Which of the look's pictures.
    pub on: usize,
    /// Where its corners are, from the picture's left and from its top, all
    /// of it being 1 wide and high; beyond that it goes on anew.
    pub corners: [[f32; 2]; 3],
    /// What the light of the picture's colours is multiplied by
    /// (`modulate_srgb`).
    pub times: [f32; 3],
}

/// A picture that was read: three bytes to a pixel, the top row first.
#[derive(Clone, Copy, Debug)]
pub struct Pixels<'a> {
    pub width: usize,
    pub height: usize,
    pub rgb: &'a [u8],
}

impl Pixels<'_> {
    /// The colour of the pixel at a place, the picture lying beside itself
    /// without end (`TextureImage::sample`).
    fn at(&self, u: f32, v: f32) -> Option<[u8; 3]> {
        let place = |along: f32, count: usize| {
            let along = if along.is_finite() { along } else { 0.0 };
            (((along - along.floor()) * count as f32) as usize).min(count.saturating_sub(1))
        };
        let from = (place(v, self.height) * self.width + place(u, self.width)) * 3;
        self.rgb.get(from..from + 3)?.try_into().ok()
    }
}

/// A part of a colour as light has it, as a screen has it (sRGB).
pub(crate) fn shown_as(part: f64) -> u8 {
    let part = part.clamp(0.0, 1.0);
    let bent = if part <= 0.003_130_8 {
        part * 12.92
    } else {
        1.055 * part.powf(1.0 / 2.4) - 0.055
    };
    (bent * 255.0).round() as u8
}

/// The other way round.
pub(crate) fn light_of(shown: u8) -> f64 {
    let shown = f64::from(shown) / 255.0;
    if shown <= 0.040_45 {
        shown / 12.92
    } else {
        ((shown + 0.055) / 1.055).powf(2.4)
    }
}

impl Look {
    /// The look with its pictures' colours on its surface, a colour to each
    /// of [`PIECES`] pieces of every triangle. `pictures` has the pixels of
    /// each of its pictures; what one that could not be read covers keeps
    /// its own colour, and that picture stays named.
    pub fn seen(&self, pictures: &[Option<Pixels<'_>>]) -> Look {
        let read = |laid: &Laid| pictures.get(laid.on)?.as_ref();
        if !(self.laid.iter().flatten()).any(|laid| read(laid).is_some()) {
            return Look {
                laid: Vec::new(),
                ..self.clone()
            };
        }
        let own = match &self.colours {
            Colours::Triangles(each) => &each[..],
            _ => &[],
        };
        let mut each = Vec::with_capacity(self.laid.len() * PIECES);
        let mut pieces = Vec::with_capacity(PIECES);
        for (at, laid) in self.laid.iter().enumerate() {
            let own = own.get(at).copied().flatten();
            let on = (laid.as_ref()).and_then(|laid| Some((laid, read(laid)?)));
            let Some((laid, picture)) = on else {
                each.extend([own; PIECES]);
                continue;
            };
            pieces.clear();
            cut_evenly(laid.corners.map(|[u, v]| [u, v, 0.0]), CUTS, &mut pieces);
            each.extend(pieces.iter().map(|[a, b, c]| {
                let middle = |k: usize| (a[k] + b[k] + c[k]) / 3.0;
                let mut colour = picture.at(middle(0), middle(1))?;
                if laid.times != [1.0; 3] {
                    for (part, times) in colour.iter_mut().zip(laid.times) {
                        *part = shown_as(light_of(*part) * f64::from(times));
                    }
                }
                Some(colour)
            }));
        }
        let missing = (self.pictures.iter().enumerate())
            .filter(|(at, _)| !matches!(pictures.get(*at), Some(Some(_))));
        Look {
            colours: Colours::Pieces(each),
            pictures: missing.map(|(_, picture)| picture.clone()).collect(),
            laid: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four pixels: red and green over blue and white.
    const FOUR: Pixels<'_> = Pixels {
        width: 2,
        height: 2,
        rgb: &[255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255],
    };

    #[test]
    fn a_picture_goes_on_beside_itself() {
        assert_eq!(FOUR.at(0.1, 0.1), Some([255, 0, 0]));
        assert_eq!(FOUR.at(0.6, 0.1), Some([0, 255, 0]));
        assert_eq!(FOUR.at(-0.9, 1.6), Some([0, 0, 255]));
        assert_eq!(FOUR.at(3.6, 0.9), Some([255; 3]));
        assert_eq!(FOUR.at(f32::NAN, 1.0), Some([255, 0, 0]));
        // One with fewer bytes than it says has no colour there.
        assert_eq!(Pixels { height: 3, ..FOUR }.at(0.0, 0.9), None);
    }

    #[test]
    fn a_covered_triangle_has_the_colours_under_its_pieces() {
        let laid = |on: usize, times: [f32; 3]| {
            // Its first corner at the top left, the others two pictures off.
            let corners = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
            Some(Laid { on, corners, times })
        };
        let picture = |name: &str| Covering {
            name: name.into(),
            file: None,
        };
        let look = Look {
            colours: Colours::Triangles(vec![Some([1; 3]), Some([2; 3]), None, Some([4; 3])]),
            pictures: vec![picture("four"), picture("lost")],
            laid: vec![
                laid(0, [1.0; 3]),
                laid(0, [0.5, 1.0, 1.0]),
                laid(1, [1.0; 3]),
                None,
            ],
        };
        let seen = look.seen(&[Some(FOUR), None]);
        assert_eq!(seen.pictures, [picture("lost")]);
        let Colours::Pieces(each) = &seen.colours else {
            panic!("{seen:?}");
        };
        assert_eq!(each.len(), 4 * PIECES);
        let count = |triangle: usize, colour: [u8; 3]| {
            let own = &each[triangle * PIECES..][..PIECES];
            own.iter().filter(|one| **one == Some(colour)).count()
        };
        // The half square: a whole quarter of the picture is a half of it,
        // each of the two beside it a quarter.
        let quarters = [[255, 0, 0], [0, 255, 0], [0, 0, 255]].map(|colour| count(0, colour));
        assert_eq!(quarters.iter().sum::<usize>(), PIECES);
        assert!(
            quarters[0] > quarters[1] && quarters[1] == quarters[2],
            "{quarters:?}"
        );
        // Half the red light is 188 of 255 on a screen.
        assert_eq!(count(1, [188, 0, 0]), quarters[0]);
        assert_eq!(count(1, [0, 255, 0]), quarters[1]);
        // Nothing read of one: the material's own, or none.
        assert!(each[2 * PIECES..3 * PIECES].iter().all(Option::is_none));
        assert_eq!(count(3, [4; 3]), PIECES);
        // Nothing read at all: as it was, both still named.
        let plain = look.seen(&[None, None]);
        assert_eq!((&plain.colours, plain.pictures.len()), (&look.colours, 2));
    }
}
