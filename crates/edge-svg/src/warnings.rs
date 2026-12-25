//! What of a drawing is not made as it is drawn (GLGizmoSVG.cpp
//! `create_shape_warnings`).

use crate::image::{Image, Paint, Shape};
use crate::shapes::{PathShape, is_stroked};

/// One thing to say of a drawing: the reference's message ids, for the
/// caller to translate, with what goes in their places.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    /// "Path can't be healed from self-intersection and multiple points."
    NotHealed,
    /// "Final shape contains self-intersection or multiple points with same
    /// coordinate."
    FinalNotHealed,
    /// "Shape is marked as invisible (%1%)."
    Invisible(String),
    /// "Fill of shape (%1%) contains unsupported: %2%."
    Fill(String, Vec<Unsupported>),
    /// "Stroke of shape (%1%) contains unsupported: %2%."
    Stroke(String, Vec<Unsupported>),
    /// "Stroke of shape (%1%) is too thin (minimal width is %2% mm)."
    ThinStroke(String, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Unsupported {
    /// "Opacity (%1%)"
    Opacity(f32),
    /// "Color gradient (%1%)"
    Gradient(String),
    /// "Open filled path"
    OpenPath,
}

/// The thinnest stroke that prints at all, in mm.
const MIN_STROKE: f64 = 1e-3;

/// The warnings of a drawing made into `shapes`, for a part scaled by
/// `scale` in its scene; `clean` is whether they united into a healed
/// shape. In the drawing's order.
///
/// Not as the reference: a stroke is called too thin only when the element
/// is stroked (there an element with nothing but a fill is told so as well,
/// when its scale is small); an open path is told of wherever in the
/// element it is (there only the first is looked at); and a stroke's width
/// is taken in the scene (there a larger part makes the least width larger,
/// not smaller).
pub fn warnings(image: &Image, shapes: &[PathShape], clean: bool, scale: f64) -> Vec<Warning> {
    let mut found = Vec::new();
    if !clean {
        found.push(Warning::FinalNotHealed);
        found.extend(
            shapes
                .iter()
                .filter(|one| !one.healed)
                .map(|_| Warning::NotHealed),
        );
    }
    for shape in &image.shapes {
        let id = || shape.id.to_string();
        if !shape.visible {
            found.push(Warning::Invisible(id()));
            continue;
        }
        if shape.fill != Paint::None {
            let mut unsupported = painted(shape, &shape.fill_gradient);
            if shape.paths.iter().any(|path| !path.closed) {
                unsupported.push(Unsupported::OpenPath);
            }
            if !unsupported.is_empty() {
                found.push(Warning::Fill(id(), unsupported));
            }
        }
        if shape.stroke != Paint::None {
            if f64::from(shape.stroke_width) * scale <= MIN_STROKE {
                found.push(Warning::ThinStroke(id(), MIN_STROKE));
            } else if is_stroked(shape) {
                let unsupported = painted(shape, &shape.stroke_gradient);
                if !unsupported.is_empty() {
                    found.push(Warning::Stroke(id(), unsupported));
                }
            }
        }
    }
    found
}

fn painted(shape: &Shape, gradient: &str) -> Vec<Unsupported> {
    let mut found = Vec::new();
    if shape.opacity <= 1.0 - 1e-4 {
        found.push(Unsupported::Opacity(shape.opacity));
    }
    if !gradient.is_empty() {
        found.push(Unsupported::Gradient(gradient.to_owned()));
    }
    found
}
