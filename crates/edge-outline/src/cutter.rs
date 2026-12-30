//! The cookie cutter (OutlineObjects.cpp `make_cookie_cutter`): a blade
//! round the silhouette, its inner side the silhouette itself, on a flange
//! to hold it by. It is printed flange down, cutting edge up.

use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};

use crate::bands::{self, Band};
use crate::shapes::{self, ROUND, extents, longest, united};
use crate::{Made, Object, OutlineError, Part, Said};

/// `CutterBraces`: bars across the opening, which keep a large cutter in
/// shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Braces {
    /// Where the silhouette is longer than [`AUTO_BRACE_SIDE`].
    #[default]
    Auto,
    Always,
    Never,
}

/// `COOKIE_CUTTER_AUTO_BRACE_SIDE`, in mm.
pub const AUTO_BRACE_SIDE: f64 = 90.0;

/// `CookieCutterParams`, in mm.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// From the bed, the handle included.
    pub blade_height: f64,
    pub blade_thickness: f64,
    pub handle_width: f64,
    pub handle_height: f64,
    /// The blade gets thinner towards its edge.
    pub sharp_edge: bool,
    pub tip_width: f64,
    pub tip_height: f64,
    /// The height of one step of that; the layer height does well.
    pub taper_step: f64,
    pub braces: Braces,
    pub brace_width: f64,
    pub brace_spacing: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            blade_height: 12.5,
            blade_thickness: 0.8,
            handle_width: 4.0,
            handle_height: 3.5,
            sharp_edge: true,
            tip_width: 0.4,
            tip_height: 2.0,
            taper_step: 0.2,
            braces: Braces::Auto,
            brace_width: 3.0,
            brace_spacing: 60.0,
        }
    }
}

impl Params {
    /// What can be printed, nearest to what is asked for (`sanitize`).
    pub fn printable(&self) -> Self {
        let mut p = self.clone();
        p.blade_thickness = p.blade_thickness.clamp(0.3, 5.0);
        p.handle_height = p.handle_height.clamp(0.4, 20.0);
        p.handle_width = p.handle_width.clamp(p.blade_thickness, 30.0);
        p.blade_height = p.blade_height.clamp(p.handle_height + 1.0, 100.0);
        p.tip_width = p.tip_width.clamp(0.2, p.blade_thickness);
        p.tip_height = p.tip_height.clamp(0.0, p.blade_height - p.handle_height);
        p.taper_step = p.taper_step.clamp(0.05, 1.0);
        p.brace_width = p.brace_width.clamp(1.0, 20.0);
        p.brace_spacing = p.brace_spacing.clamp(10.0, 500.0);
        if p.tip_height <= 0.0 || p.tip_width >= p.blade_thickness {
            p.sharp_edge = false;
        }
        p
    }
}

/// The cutter from above, in the silhouette's frame
/// (`CookieCutterSections`).
#[derive(Clone, Debug, Default)]
pub struct Sections {
    /// The flange, with the braces.
    pub handle: Vec<ExPolygon>,
    pub blade: Vec<ExPolygon>,
    /// The blade at its edge.
    pub tip: Vec<ExPolygon>,
    pub braces: bool,
}

/// A wall round the shape, the shape its inner side. Not simplified: the
/// rings of all heights share the shape's own points there, so walls that
/// stand on each other are flush.
fn ring(shape: &[ExPolygon], thickness: f64) -> Result<Vec<ExPolygon>, OutlineError> {
    Ok(edge_clip::difference(
        &shapes::grown_round(shape, thickness)?,
        shape,
    )?)
}

pub fn sections(silhouette: &[ExPolygon], params: &Params) -> Result<Sections, OutlineError> {
    if silhouette.is_empty() {
        return Ok(Sections::default());
    }
    let p = params.printable();
    let blade = ring(silhouette, p.blade_thickness)?;
    let tip = if p.sharp_edge {
        ring(silhouette, p.tip_width)?
    } else {
        blade.clone()
    };
    let mut handle = ring(silhouette, p.handle_width)?;
    let braces = match p.braces {
        Braces::Auto => longest(silhouette) > AUTO_BRACE_SIDE,
        Braces::Always => true,
        Braces::Never => false,
    };
    if braces {
        handle = united(&handle, &brace_bars(silhouette, &p)?)?;
    }
    Ok(Sections {
        handle,
        blade,
        tip,
        braces,
    })
}

fn brace_bars(silhouette: &[ExPolygon], p: &Params) -> Result<Vec<ExPolygon>, OutlineError> {
    let Some((low, high)) = extents(silhouette) else {
        return Ok(Vec::new());
    };
    let half = scaled(p.brace_width / 2.0);
    // The middles of the bars along a side.
    let middles = |from: Coord, to: Coord| {
        let length = edge_geom::unscaled(to - from);
        let count = ((length / p.brace_spacing.max(10.0)).floor() as usize).max(1);
        (1..=count)
            .map(move |i| from + ((to - from) as f64 * i as f64 / (count + 1) as f64) as Coord)
    };
    let bar = |x: [Coord; 2], y: [Coord; 2]| Polygon {
        points: [(x[0], y[0]), (x[1], y[0]), (x[1], y[1]), (x[0], y[1])]
            .map(|(x, y)| Point2 { x, y })
            .to_vec(),
    };
    let bars: Vec<Polygon> = middles(low.x, high.x)
        .map(|c| bar([c - half, c + half], [low.y, high.y]))
        .chain(middles(low.y, high.y).map(|c| bar([low.x, high.x], [c - half, c + half])))
        .collect();
    // They reach half way into the blade, so as to be one with it.
    let within = edge_clip::offset(silhouette, scaled(p.blade_thickness / 2.0), ROUND)?;
    Ok(edge_clip::intersection(&edge_clip::union(&bars)?, &within)?)
}

/// Makes the cutter of a silhouette's shape.
pub fn make(silhouette: &[ExPolygon], params: &Params) -> Result<Made, OutlineError> {
    if silhouette.is_empty() {
        return Err(OutlineError::said(
            "There is no shape to make a cookie cutter from.",
        ));
    }
    let p = params.printable();
    let sections = sections(silhouette, &p)?;
    if sections.blade.is_empty() || sections.handle.is_empty() {
        return Err(OutlineError::said(
            "The outline of the shape could not be created.",
        ));
    }
    let mut bands = vec![Band {
        shape: sections.handle,
        from: 0.0,
        to: p.handle_height,
    }];
    let straight = if p.sharp_edge {
        p.blade_height - p.tip_height
    } else {
        p.blade_height
    };
    let mut top = p.handle_height;
    if straight > p.handle_height + 1e-4 {
        bands.push(Band {
            shape: sections.blade,
            from: p.handle_height,
            to: straight,
        });
        top = straight;
    }
    if p.sharp_edge {
        let height = p.blade_height - top;
        let steps = steps(height, p.taper_step);
        let at = |i: usize| top + height * i as f64 / steps as f64;
        for i in 0..steps {
            let along = (i as f64 + 0.5) / steps as f64;
            let shape = if i + 1 == steps {
                sections.tip.clone()
            } else {
                let thin = p.blade_thickness + (p.tip_width - p.blade_thickness) * along;
                ring(silhouette, thin)?
            };
            bands.push(Band {
                shape,
                from: at(i),
                to: at(i + 1),
            });
        }
    }
    let (mesh, joined) = bands::join(&bands)?;
    if mesh.triangles.is_empty() {
        return Err(OutlineError::said(
            "The cookie cutter could not be created.",
        ));
    }
    let mut warnings = Vec::new();
    if !joined {
        warnings.push(Said::of(
            "The parts of the cutter could not be joined into one mesh; they overlap, which still prints correctly.",
        ));
    }
    Ok(Made {
        objects: vec![Object {
            name: "Cookie cutter".to_owned(),
            parts: vec![Part {
                name: "Cookie cutter".to_owned(),
                mesh,
                level: None,
            }],
        }],
        joined,
        warnings,
    })
}

/// How many steps a slope of this height takes.
pub(crate) fn steps(height: f64, step: f64) -> usize {
    ((height / step - 1e-6).ceil() as usize).max(1)
}
