//! SVG drawings as flat shapes to raise into parts: what the reference's
//! SVG tool makes of a file (`NSVGUtils.cpp`, with NanoSVG as the parser,
//! [`image`](parse)). Free of any interface; the text tool's sibling, and
//! healed the same way (`edge_text::heal_polygons`). Shapes also leave as
//! drawings of their own ([`page`]) and for CAD software ([`dxf`]).
//!
//! A file is untrusted: nothing in it is run or fetched, and it is refused
//! in words ([`SvgError`]) when it is larger or more complicated than any
//! drawing meant for a part, before the work it asks for is begun.

mod colour;
pub mod dxf;
mod image;
mod inline;
mod number;
mod shapes;
mod simple;
mod split;
mod warnings;
mod xml;

pub use image::{Curves, Image, LineCap, LineJoin, MAX_BYTES, Paint, Shape, parse};
pub use inline::{Builtin, Library, UnitBox, unit};
pub use shapes::{PathShape, count_points, shapes, tolerance};
pub use simple::{SimpleKind, SimpleShape};
pub use split::{Split, SplitColour, SplitPart, hex, page, path, split, um};
pub use warnings::{Unsupported, Warning, warnings};

/// mm per unit of the shapes: whole nanometres (`EmbossShape::scale`, the
/// reference's `SCALING_FACTOR`).
pub const SCALE: f64 = 1.0 / edge_geom::UNITS_PER_MM;

/// Why a file is not taken (NSVGUtils.hpp `SvgRefusal`).
#[derive(Debug, thiserror::Error)]
pub enum SvgError {
    #[error("the file holds no SVG drawing")]
    NotSvg,
    #[error("the SVG file is larger than any drawing this reads")]
    TooLarge,
    #[error("the SVG drawing has too many shapes, points or crossings")]
    TooComplex,
    #[error("the SVG drawing reaches further than any printer")]
    OutOfReach,
    #[error("the SVG drawing shows nothing")]
    Empty,
    #[error("the SVG drawing has no usable size")]
    NoSize,
    #[error("the SVG drawing is too long for its width")]
    TooThin,
    #[error(transparent)]
    Clip(#[from] edge_clip::ClipError),
    #[error(transparent)]
    Heal(#[from] edge_text::TextError),
}
