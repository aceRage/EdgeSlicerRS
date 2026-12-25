//! A part painted with a picture, piece of a triangle by piece of a triangle,
//! each in the one filament that looks most like it (ImageFill.cpp
//! `image_fill_compute`): what a project shows of a picture, and what its
//! walls are printed in where no line of theirs is cut by it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use edge_mesh::Mesh;
use edge_mesh::selector::code;

use super::lay::Laid;
use super::params::{Faces, Params, Projection, Rgb};
use super::png::Pixels;

/// How often a triangle is cut in four at the most
/// (`IMAGE_FILL_MAX_SUBDIVISION`).
pub(crate) const MOST_CUTS: u32 = 6;
/// The most pieces a part is cut into (`IMAGE_FILL_MAX_LEAVES`).
const MOST_PIECES: usize = 4_000_000;
/// The most colours that are told apart.
const MOST_COLOURS: usize = 256;

const STAYS: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// What came of it.
#[derive(Debug, PartialEq)]
pub(crate) struct Painted {
    /// The paint of all of the part, by the triangle's place in its mesh.
    pub(crate) codes: Vec<(u32, String)>,
    /// How many pieces have a filament, and which there are.
    pub(crate) pieces: usize,
    pub(crate) filaments: BTreeSet<usize>,
    /// How often each triangle was cut in four.
    pub(crate) cuts: u32,
}

/// The corners of a mesh told from the middle of it, as a picture's box is
/// (`crate::load::PlacedMesh`), with that middle.
pub(crate) fn corners(mesh: &Mesh) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
    let (low, high) = mesh.bounds()?;
    let middle: [f64; 3] = std::array::from_fn(|c| (f64::from(low[c]) + f64::from(high[c])) * 0.5);
    let from = |corner: [f32; 3]| std::array::from_fn(|c| f64::from(corner[c]) - middle[c]);
    Some((from(low), from(high), middle))
}

fn less(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|c| a[c] - b[c])
}

fn length(v: [f32; 3]) -> f32 {
    v.iter().map(|part| part * part).sum::<f32>().sqrt()
}

/// The longest edge of any triangle, in mm.
pub(crate) fn longest_edge(mesh: &Mesh) -> f32 {
    (mesh.triangles.iter())
        .flat_map(|triangle| {
            let [a, b, c] = triangle.map(|at| mesh.vertices[at as usize]);
            [less(b, a), less(c, b), less(a, c)].map(length)
        })
        .fold(0.0, f32::max)
}

/// How often each of `triangles` is cut in four for pieces of `detail` mm (0:
/// not at all), as many as may be (`image_fill_depth_for_detail`).
pub(crate) fn cuts_for(longest: f32, detail: f32, triangles: usize) -> u32 {
    if detail <= 0.0 || longest <= 0.0 {
        return 0;
    }
    let need = (f64::from(longest) / f64::from(detail)).log2().ceil();
    let mut cuts = need.clamp(0.0, f64::from(MOST_CUTS)) as u32;
    while cuts > 0 && triangles.saturating_mul(4usize.pow(cuts)) > MOST_PIECES {
        cuts -= 1;
    }
    cuts
}

/// The filament that looks most like each colour (ColorSolver.cpp, by
/// sentientstardust, AGPL-3.0: its `OklabSoftCap4Dark4` with one filament a
/// colour). Lightness counts as it is and hue more the stronger the colour,
/// and one much darker than a strong colour counts against it.
pub(crate) struct Alike(Vec<(usize, [f32; 3])>);

impl Alike {
    pub(crate) fn new(filaments: &[(usize, Rgb)]) -> Self {
        Self(
            (filaments.iter())
                .map(|(own, rgb)| (*own, lab(*rgb)))
                .collect(),
        )
    }

    pub(crate) fn to(&self, colour: Rgb) -> Option<usize> {
        let wanted = Wanted::new(colour);
        let mut best: Option<(usize, f32)> = None;
        for (filament, own) in &self.0 {
            let off = wanted.off(*own);
            if best.is_none_or(|(_, least)| off < least) {
                best = Some((*filament, off));
            }
        }
        best.map(|(filament, _)| filament)
    }
}

/// A colour others are held against.
pub(super) struct Wanted {
    looks: [f32; 3],
    strong: f32,
    hue: f32,
}

impl Wanted {
    pub(super) fn new(colour: Rgb) -> Self {
        let looks = lab(colour);
        let strong = ((looks[1].hypot(looks[2]) - 0.015) / 0.13).clamp(0.0, 1.0);
        Self {
            looks,
            strong,
            hue: (1.25 + (8.0 - 1.25) * strong).min(4.0),
        }
    }

    /// How far another is off it, that one in Oklab.
    pub(super) fn off(&self, own: [f32; 3]) -> f32 {
        let [l, a, b] = less(own, self.looks);
        let darker = (-l - 0.04).max(0.0);
        l * l + self.hue * a * a + self.hue * b * b + 4.0 * self.strong * darker * darker
    }
}

/// A colour in Oklab.
pub(super) fn lab(rgb: Rgb) -> [f32; 3] {
    let [r, g, b] = rgb.map(|part| {
        let part = part.clamp(0.0, 1.0);
        if part <= 0.04045 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_47 * r + 0.536_332_54 * g + 0.051_445_993 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_84 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// The filament of each of these colours: first those met most, told apart in
/// 32 steps a channel, each in the filament most like it, then every colour as
/// the nearest of them (`image_fill_quantise`, `image_fill_solve`).
pub(crate) fn solved(colours: &[Rgb], filaments: &[(usize, Rgb)]) -> Vec<usize> {
    let step = |part: f32| (part.clamp(0.0, 1.0) * 31.0).round() as u32;
    let mut met: BTreeMap<u32, ([f64; 3], usize)> = BTreeMap::new();
    for colour in colours {
        let key = step(colour[0]) << 10 | step(colour[1]) << 5 | step(colour[2]);
        let (sum, count) = met.entry(key).or_default();
        for (sum, part) in sum.iter_mut().zip(colour) {
            *sum += f64::from(*part);
        }
        *count += 1;
    }
    let mut most: Vec<([f64; 3], usize)> = met.into_values().collect();
    // Those met as often stay in the order of their steps.
    most.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    most.truncate(MOST_COLOURS);
    let alike = Alike::new(filaments);
    let palette: Vec<(Rgb, usize)> = (most.into_iter())
        .filter_map(|(sum, count)| {
            let own = sum.map(|sum| (sum / count as f64) as f32);
            Some((own, alike.to(own)?))
        })
        .collect();
    let mut known: HashMap<[u32; 3], usize> = HashMap::new();
    (colours.iter())
        .map(|colour| {
            *known.entry(colour.map(f32::to_bits)).or_insert_with(|| {
                let mut best = (0, f32::INFINITY);
                for (own, filament) in &palette {
                    let off = less(*own, *colour).iter().map(|by| by * by).sum::<f32>();
                    if off < best.1 {
                        best = (*filament, off);
                    }
                }
                best.0
            })
        })
        .collect()
}

/// Paints a part. `before` is its paint now: with `only` a filament, just the
/// triangles that are whole in it are painted, and the others keep theirs. A
/// `detail` of 0 leaves the triangles as they are.
pub(crate) fn painted(
    mesh: &Mesh,
    before: &[(u32, String)],
    params: &Params,
    pixels: Option<Arc<Pixels>>,
    filaments: &[(usize, Rgb)],
) -> Result<Painted, &'static str> {
    if mesh.triangles.is_empty() {
        return Err("The part has no triangles.");
    }
    if filaments.is_empty() {
        return Err("No filaments were allowed for the image fill.");
    }
    if pixels.is_none() && params.gradient.is_none() {
        return Err("No image and no gradient was chosen.");
    }
    if params.projection == Projection::MeshUv {
        return Err("This part has no texture coordinates to project through.");
    }
    let (low, high, middle) = corners(mesh).ok_or("The part has no triangles.")?;
    let laid = Laid::new(params.clone(), pixels, None, (low, high), &STAYS)
        .ok_or("The image did not cover any of the part.")?;
    let shift = middle.map(|by| by as f32);
    let place = |at: [f32; 3]| less(at, shift).map(f64::from);
    let own: Vec<[[f32; 3]; 3]> = (mesh.triangles.iter())
        .map(|triangle| triangle.map(|at| mesh.vertices[at as usize]))
        .collect();

    // With only one filament's paint to be painted over, all else is kept.
    let only = params.only;
    let mut codes: BTreeMap<u32, String> = BTreeMap::new();
    let mut whole: BTreeSet<usize> = BTreeSet::new();
    if only > 0 {
        codes.extend(before.iter().cloned());
        let mut some = false;
        for (at, text) in before {
            let at = *at as usize;
            let pieces = (own.get(at))
                .and_then(|corners| code::pieces(text, *corners))
                .unwrap_or_default();
            let of = |piece: &([[f32; 3]; 3], u8)| usize::from(piece.1) == only;
            some |= pieces.iter().any(of);
            if matches!(&pieces[..], [piece] if of(piece)) {
                whole.insert(at);
            }
        }
        if !some {
            return Err("Nothing is painted with the selected filament.");
        }
        if whole.is_empty() {
            return Err(
                "The face selection is finer than the part's own triangles; paint whole \
                 facets, or apply the image to the whole part.",
            );
        }
    }
    let picked = |at: usize| only == 0 || whole.contains(&at);
    // The way each triangle faces, for those that have the picture.
    let facing: Vec<(usize, [f64; 3])> = (own.iter().enumerate())
        .filter(|(at, _)| picked(*at))
        .filter_map(|(at, [a, b, c])| {
            let ([ux, uy, uz], [vx, vy, vz]) = (less(*b, *a), less(*c, *a));
            let way = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx].map(f64::from);
            let centre = std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0);
            laid.lands(place(centre), way).then_some((at, way))
        })
        .collect();
    if facing.is_empty() {
        return Err(if params.faces == Faces::Through {
            "No face of the part is square-on to that axis; try another axis."
        } else {
            "No face of the part faces that axis; try another axis, the other side of it, or \
             \"Project through (both sides)\"."
        });
    }
    let cuts = cuts_for(longest_edge(mesh), params.detail, own.len());
    let per = 4usize.pow(cuts);
    let mut colours: Vec<Rgb> = Vec::new();
    // The colour of each piece by its place in `colours`, triangle by triangle.
    let mut has: Vec<Option<usize>> = Vec::with_capacity(facing.len() * per);
    let mut pieces = Vec::with_capacity(per);
    for (at, way) in &facing {
        pieces.clear();
        code::cut_evenly(own[*at], cuts, &mut pieces);
        for [a, b, c] in &pieces {
            let centre = std::array::from_fn(|axis| (a[axis] + b[axis] + c[axis]) / 3.0);
            has.push(laid.colour(place(centre), *way).map(|colour| {
                colours.push(colour);
                colours.len() - 1
            }));
        }
    }
    if colours.is_empty() {
        return Err("The image did not cover any of the part.");
    }
    let solved = solved(&colours, filaments);
    let bare = u8::try_from(params.background).unwrap_or(0);
    if bare > 0
        && only == 0
        && let Some(code) = code::evenly(&[bare])
    {
        codes.extend((0..own.len() as u32).map(|at| (at, code.clone())));
    }
    for ((at, _), own) in facing.iter().zip(has.chunks(per)) {
        let states: Vec<u8> = (own.iter())
            .map(|colour| colour.map_or(bare, |at| u8::try_from(solved[at]).unwrap_or(bare)))
            .collect();
        let at = *at as u32;
        match code::evenly(&states) {
            Some(code) => codes.insert(at, code),
            None => codes.remove(&at),
        };
    }
    Ok(Painted {
        codes: codes.into_iter().collect(),
        pieces: solved.iter().filter(|filament| **filament > 0).count(),
        filaments: solved.iter().copied().filter(|own| *own > 0).collect(),
        cuts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOADED: [(usize, Rgb); 4] = [
        (1, [1.0, 0.0, 0.0]),
        (2, [0.0, 1.0, 0.0]),
        (3, [0.0, 0.0, 1.0]),
        (4, [1.0, 1.0, 1.0]),
    ];

    /// The reference's own (test_image_fill.cpp, "the solver returns the
    /// obvious filament for an obvious colour").
    #[test]
    fn a_colour_goes_to_the_filament_most_like_it() {
        let wanted = [
            [0.95, 0.05, 0.05],
            [0.05, 0.9, 0.1],
            [0.1, 0.1, 0.95],
            [0.98, 0.98, 0.98],
        ];
        assert_eq!(solved(&wanted, &LOADED), [1, 2, 3, 4]);
        assert_eq!(solved(&wanted, &LOADED[2..]), [4, 4, 3, 4]);
    }

    /// A strong colour goes to a lighter filament of its hue before a darker
    /// one as far from it.
    #[test]
    fn a_strong_colour_is_not_made_dark() {
        let red = [0.9, 0.1, 0.1];
        let alike = Alike::new(&[(1, [0.55, 0.05, 0.05]), (2, [1.0, 0.45, 0.4])]);
        assert_eq!(alike.to(red), Some(2));
    }

    #[test]
    fn triangles_are_cut_as_finely_as_asked_and_not_beyond_four_million() {
        assert_eq!(cuts_for(17.0, 1.0, 12), 5);
        assert_eq!(cuts_for(17.0, 0.0, 12), 0);
        assert_eq!(cuts_for(17.0, 0.001, 12), 6);
        assert_eq!(cuts_for(17.0, 0.001, 1_000_000), 1);
        assert_eq!(cuts_for(17.0, 0.001, 5_000_000), 0);
    }
}
