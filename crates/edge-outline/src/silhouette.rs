//! The one shape, in mm, an object is made from: the colour levels of a
//! trace united, cleaned up, made as large as asked for and put about the
//! origin (OutlineObjects.cpp `make_silhouette`).

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, scaled};

use crate::shapes::{self, area, extents, longest, simplified};
use crate::{Levels, OutlineError, Said};

/// `SilhouetteParams`; lengths in mm, 0 is off.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// The longest side of the shape's box.
    pub longest_side: f64,
    /// Gaps narrower than this are closed, parts nearer than this joined.
    pub close_gaps: f64,
    /// Parts of the shape narrower than this go.
    pub min_feature: f64,
    /// Only the outer outline counts.
    pub fill_holes: bool,
    /// Only the island with the largest area is kept.
    pub largest_only: bool,
    /// Left and right swapped: a cookie cutter is turned over to be used.
    pub mirror: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            longest_side: 80.0,
            close_gaps: 0.3,
            min_feature: 1.2,
            fill_holes: true,
            largest_only: true,
            mirror: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Silhouette {
    /// Y up, the middle of its box at the origin.
    pub shape: Vec<ExPolygon>,
    /// The thin parts `min_feature` took away, for the picture of it.
    pub removed: Vec<ExPolygon>,
    /// How many islands there were before `largest_only`.
    pub islands: usize,
    /// The size of the shape's box in mm.
    pub width: f64,
    pub height: f64,
    pub warnings: Vec<Said>,
    /// How the traced shapes got here: turned over, made larger by the
    /// factor and moved back by the centre.
    factor: f64,
    centre: Point2,
    mirrored: bool,
}

impl Default for Silhouette {
    fn default() -> Self {
        Self {
            shape: Vec::new(),
            removed: Vec::new(),
            islands: 0,
            width: 0.0,
            height: 0.0,
            warnings: Vec::new(),
            factor: 1.0,
            centre: Point2::default(),
            mirrored: false,
        }
    }
}

impl Silhouette {
    pub fn is_empty(&self) -> bool {
        self.shape.is_empty()
    }

    /// How much larger the shape is than what was traced.
    pub fn factor(&self) -> f64 {
        self.factor
    }

    /// A shape of the same trace, one colour level say, put where it lies
    /// on the silhouette (`to_silhouette_frame`).
    pub fn place(&self, traced: &[ExPolygon]) -> Result<Vec<ExPolygon>, OutlineError> {
        let mut out = upright(traced, self.mirrored)?;
        shapes::scale(&mut out, self.factor);
        edge_text::translate(&mut out, back(self.centre));
        Ok(out)
    }

    /// Makes the silhouette of traced shapes (in mm, Y down): all levels
    /// together. An empty one says why in its warnings.
    pub fn of(levels: &Levels, params: &Params) -> Result<Self, OutlineError> {
        let all = edge_clip::union(levels.iter().flatten().flat_map(ExPolygon::rings))?;
        let source = upright(&all, params.mirror)?;
        let first = longest(&source);
        if first <= 0.0 {
            return Ok(Self {
                warnings: vec![Said::of("The image has no shape.")],
                ..Self::default()
            });
        }
        let target = params.longest_side.clamp(5.0, 2000.0);
        let mut factor = target / first;
        let mut used = factor;
        let mut out = Self::default();
        // Islands and thin parts that go change the size, so the scale is
        // found in a few rounds.
        for _ in 0..4 {
            out = Self::built(&source, params, factor)?;
            used = factor;
            let now = longest(&out.shape);
            if now <= 0.0 || (now - target).abs() <= 0.002 * target {
                break;
            }
            factor *= target / now;
        }
        let Some(first) = extents(&out.shape) else {
            return Ok(Self {
                warnings: vec![Said::of(
                    "Nothing is left of the shape. Lower \"Remove thin parts\" or make the object larger.",
                )],
                ..Self::default()
            });
        };

        let fix = target / longest(&out.shape);
        shapes::scale(&mut out.shape, fix);
        shapes::scale(&mut out.removed, fix);
        let centre = shapes::centre(extents(&out.shape).unwrap_or(first));
        edge_text::translate(&mut out.shape, back(centre));
        edge_text::translate(&mut out.removed, back(centre));
        [out.width, out.height] = shapes::size(&out.shape);
        out.factor = used * fix;
        out.centre = centre;
        out.mirrored = params.mirror;

        if params.largest_only && out.islands > 1 {
            out.warnings.push(Said {
                id: "The image has %1% separate parts, only the largest one is used. Untick \"Largest part only\" to keep all.",
                with: vec![out.islands.to_string()],
            });
        }
        if area(&out.removed) > 0.01 * area(&out.shape) {
            out.warnings.push(Said::of(
                "Thin parts of the shape were removed (red in the preview).",
            ));
        }
        Ok(out)
    }

    /// `build_silhouette`: the shape made larger and cleaned up, where it
    /// lies.
    fn built(source: &[ExPolygon], params: &Params, factor: f64) -> Result<Self, OutlineError> {
        let mut shape = source.to_vec();
        shapes::scale(&mut shape, factor);
        shape = edge_clip::union_ex(&shape)?;
        if params.close_gaps > 0.0 {
            shape = edge_clip::closing(&shape, scaled(params.close_gaps / 2.0), shapes::ROUND)?;
        }
        if params.fill_holes {
            shape = shapes::without_holes(&shape)?;
        }
        let mut removed = Vec::new();
        if params.min_feature > 0.0 {
            // Mitred, so that the outline's corners stay sharp.
            let radius = scaled(params.min_feature / 2.0);
            let opened = edge_clip::opening(&shape, radius, Join::MITER)?;
            removed = edge_clip::difference(&shape, &opened)?;
            shape = opened;
        }
        shape = simplified(&shape)?;
        let islands = shape.len();
        if params.largest_only && islands > 1 {
            // The first of equals, as they lie.
            let mut largest = 0;
            for (at, island) in shape.iter().enumerate() {
                if island.area_mm2() > shape[largest].area_mm2() {
                    largest = at;
                }
            }
            shape = vec![shape.swap_remove(largest)];
        }
        Ok(Self {
            shape,
            removed,
            islands,
            ..Self::default()
        })
    }
}

/// Rows of a picture go down and the bed's Y up (`flip`).
fn upright(shape: &[ExPolygon], mirror: bool) -> Result<Vec<ExPolygon>, edge_clip::ClipError> {
    shapes::turned(shape, |p| Point2 {
        x: if mirror { -p.x } else { p.x },
        y: -p.y,
    })
}

fn back(centre: Point2) -> Point2 {
    Point2 {
        x: -centre.x,
        y: -centre.y,
    }
}
