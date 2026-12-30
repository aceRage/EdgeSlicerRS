//! A drawing taken apart ("SVG (Split)", SvgSplit.cpp): one part for each
//! fill and each stroke, in the order they are painted, less what is painted
//! over it. The parts do not overlap, and each is what is seen of its shape.

use std::fmt::Write as _;

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};

use crate::image::Image;
use crate::shapes::drawn;
use crate::{SvgError, tolerance};

/// Islands and holes smaller than this many mm², or than this share of the
/// box round the drawing, are specks (`svg_split_min_area`).
const LEAST_AREA: f64 = 0.01;
const SPECK: f64 = 1e-6;
/// Slivers thinner than this many mm, or than this share of the box's
/// diagonal, are too (`svg_split_min_width`).
const LEAST_WIDTH: f64 = 0.005;
const SLIVER: f64 = 1e-5;
/// A µm, which a part's own file is written in.
const UM: Coord = UNITS_PER_MM as Coord / 1000;

/// What is seen of one fill or one stroke (`SvgSplitPart`).
#[derive(Clone, Debug)]
pub struct SplitPart {
    /// Twice the element's place in the file, one more for its stroke.
    pub id: usize,
    pub colour: [u8; 3],
    /// How far the middle of the box round it is from that of the whole
    /// drawing, in mm, Y up.
    pub offset: [f64; 2],
    /// In mm².
    pub area: f64,
    /// A file of its own, as large as the whole drawing.
    pub data: Vec<u8>,
}

/// A drawing in its parts (`SvgSplitResult`).
#[derive(Clone, Debug, Default)]
pub struct Split {
    /// In the order they are painted.
    pub parts: Vec<SplitPart>,
    /// Fills and strokes wholly painted over, or but for specks.
    pub covered: usize,
}

/// One colour of a split drawing (`SvgSplitColor`).
#[derive(Clone, Debug, PartialEq)]
pub struct SplitColour {
    pub colour: [u8; 3],
    /// Places in [`Split::parts`].
    pub parts: Vec<usize>,
    /// In mm².
    pub area: f64,
}

impl Split {
    /// Its colours, in the order of their first part (`svg_split_colors`).
    pub fn colours(&self) -> Vec<SplitColour> {
        let mut found: Vec<SplitColour> = Vec::new();
        for (at, part) in self.parts.iter().enumerate() {
            let held = match found.iter().position(|one| one.colour == part.colour) {
                Some(held) => held,
                None => {
                    found.push(SplitColour {
                        colour: part.colour,
                        parts: Vec::new(),
                        area: 0.0,
                    });
                    found.len() - 1
                }
            };
            found[held].parts.push(at);
            found[held].area += part.area;
        }
        found
    }
}

/// Takes a drawing apart (`split_svg_by_shapes`). One with nothing to raise
/// in it gives no parts.
pub fn split(image: &Image) -> Result<Split, SvgError> {
    let shapes = drawn(image, tolerance(1.0))?;
    let Some((low, high)) = edge_text::extents(shapes.iter().flat_map(|one| &one.shape)) else {
        return Ok(Split::default());
    };
    let [wide, tall] = [high.x - low.x, high.y - low.y].map(|v| v as f64 / UNITS_PER_MM);
    let least_area = LEAST_AREA.max(SPECK * wide * tall);
    let least_width = LEAST_WIDTH.max(SLIVER * wide.hypot(tall));
    let radius = (least_width / 2.0 * UNITS_PER_MM) as Coord;

    // From the top of the painting down: everything painted later covers a
    // shape, but for the specks that were dropped of it, whose ground stays
    // with the shape below. What is seen of the shapes does not overlap, so
    // it is kept piece by piece with the box round each, and a shape is cut
    // by those alone that may lie over it: of thousands of small shapes each
    // has but a few. (The reference unites them all after each shape.)
    let mut result = Split::default();
    let mut covered: Vec<(Point2, Point2, ExPolygon)> = Vec::new();
    for one in shapes.iter().rev() {
        let over: Vec<ExPolygon> = match edge_text::extents(&one.shape) {
            Some((from, to)) => (covered.iter())
                .filter(|(low, high, _)| {
                    low.x <= to.x && high.x >= from.x && low.y <= to.y && high.y >= from.y
                })
                .map(|(.., piece)| piece.clone())
                .collect(),
            None => Vec::new(),
        };
        let seen = if over.is_empty() {
            one.shape.clone()
        } else {
            edge_clip::difference(&one.shape, &over)?
        };
        let mut seen = edge_clip::opening(&seen, radius, Join::MITER)?;
        drop_small(&mut seen, least_area);
        to_micrometres(&mut seen);
        let Some((from, to)) = edge_text::extents(&seen) else {
            result.covered += 1;
            continue;
        };
        covered.extend(seen.iter().filter_map(|piece| {
            let (low, high) = edge_text::extents(std::slice::from_ref(piece))?;
            Some((low, high, piece.clone()))
        }));
        let element = &image.shapes[one.id / 2];
        let colour = if one.id % 2 == 1 {
            element.stroke_colour
        } else {
            element.fill_colour
        };
        let middle = |a: Coord, b: Coord| (a + b) / 2;
        let off = |at: Coord, of: Coord| (at - of) as f64 / UNITS_PER_MM;
        result.parts.push(SplitPart {
            id: one.id,
            colour,
            offset: [
                off(middle(from.x, to.x), middle(low.x, high.x)),
                off(middle(from.y, to.y), middle(low.y, high.y)),
            ],
            area: seen.iter().map(ExPolygon::area_mm2).sum(),
            data: file_of(&seen, (low, high), colour).into_bytes(),
        });
    }
    result.parts.reverse();
    Ok(result)
}

/// `svgsplit_remove_small`.
fn drop_small(shape: &mut Vec<ExPolygon>, least: f64) {
    let large = |ring: &Polygon| ring.signed_area_mm2().abs() >= least;
    shape.retain(|one| large(&one.contour));
    for one in shape {
        one.holes.retain(large);
    }
}

/// Every point on a whole µm, as it is written (`svgsplit_snap_to_um`).
fn to_micrometres(shape: &mut Vec<ExPolygon>) {
    let snap = |ring: &mut Polygon| {
        for point in &mut ring.points {
            point.x = um(point.x) * UM;
            point.y = um(point.y) * UM;
        }
        ring.points.dedup();
        while ring.points.len() > 1 && ring.points.first() == ring.points.last() {
            ring.points.pop();
        }
    };
    for one in shape.iter_mut() {
        snap(&mut one.contour);
        one.holes.iter_mut().for_each(snap);
        one.holes.retain(|hole| hole.points.len() > 2);
    }
    shape.retain(|one| one.contour.points.len() > 2);
}

/// Whole µm.
pub fn um(at: Coord) -> i64 {
    (at as f64 / UM as f64).round() as i64
}

/// `svgsplit_um_to_mm`.
fn mm(um: i64) -> String {
    format!("{}.{:03}", um / 1000, um % 1000)
}

/// "#rrggbb".
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The file of one part: one path in µm on a page as large as the whole
/// drawing (`svg_split_part_svg`).
fn file_of(shape: &[ExPolygon], (low, high): (Point2, Point2), colour: [u8; 3]) -> String {
    let (left, top) = (um(low.x), um(high.y));
    let (wide, tall) = ((um(high.x) - left).max(1), (top - um(low.y)).max(1));
    let path = path(shape, |point| [um(point.x) - left, top - um(point.y)]);
    page(
        [wide, tall],
        "",
        &format!(
            "<path fill=\"{}\" fill-rule=\"evenodd\" d=\"{path}\"/>",
            hex(colour)
        ),
    )
}

/// Shapes as path data in whole µm, each point where `place` puts it; to be
/// filled by the even-odd rule.
pub fn path(shape: &[ExPolygon], place: impl Fn(&Point2) -> [i64; 2]) -> String {
    let mut path = String::new();
    for ring in shape.iter().flat_map(ExPolygon::rings) {
        for (at, point) in ring.points.iter().enumerate() {
            let before = ["M", "L", " "][at.min(2)];
            let [x, y] = place(point);
            let _ = write!(path, "{before}{x} {y}");
        }
        path.push('Z');
    }
    path
}

/// A file of `body` on a page of that many µm, after `head`.
pub fn page([wide, tall]: [i64; 2], head: &str, body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}mm\" height=\"{}mm\" viewBox=\"0 0 {wide} {tall}\">\n\
         {head}{body}\n</svg>\n",
        mm(wide),
        mm(tall),
    )
}
