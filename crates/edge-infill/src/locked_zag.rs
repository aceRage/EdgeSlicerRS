//! Sparse fill in two bands (`lockedzag`; FillRectilinear.cpp
//! `FillLockedZag`): a skin that follows the part's walls and a skeleton
//! inside it, each with a density, a line width and a pattern of its own,
//! the skeleton reaching some way into the skin to lock the two together.

use std::f64::consts::FRAC_PI_2;

use edge_clip::Join;
use edge_extrusion::{ExtrusionPath, Flow};
use edge_geom::{ExPolygon, scaled};

use crate::{FillError, FillParams, Frame, Pattern, Surface, SurfaceKind, fill_from};

/// How one band is laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    /// None lays the zigzag of the pattern itself.
    pub pattern: Option<Pattern>,
    /// The share of the band covered.
    pub density: f64,
    /// The lines' width in mm. How far apart they lie follows the sparse
    /// fill's own line width, as in the reference.
    pub width: f64,
}

/// The two bands of a locked zigzag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Locked {
    pub skin: Band,
    pub skeleton: Band,
    /// How wide the skin is, and how far the skeleton reaches into it, mm.
    pub skin_depth: f64,
    pub lock_depth: f64,
    /// Whether the solid surfaces of a layer are laid as skin too, instead
    /// of solid (`infill_instead_top_bottom_surfaces`).
    pub all: bool,
    /// Whether only the lines that carry a bridge over them are wanted: the
    /// skeleton's, and the skin's where there is no skeleton.
    pub bearing: bool,
}

impl FillParams {
    /// To find the sparse lines a bridge is to end on. A bridge runs across
    /// the lines it finds round it, and the skin's, which lie along every
    /// wall, run square to the skeleton's: by them it would run along the
    /// skeleton's lines and lie between two of them for its whole length.
    /// The reference does that; it looks for the bands' lines as one zigzag
    /// that runs as the skin does, at the sparse fill's own density
    /// (`generate_sparse_infill_polylines_for_anchoring`).
    #[must_use]
    pub fn bearing(mut self) -> Self {
        if let Some(locked) = &mut self.locked {
            locked.bearing = true;
        }
        self
    }
}

/// All of a layer's surfaces as one sparse fill, and what of it was not
/// that, which is skin however deep it lies (Fill.cpp
/// `Layer::set_outlook_range`).
pub(crate) fn all_sparse(
    surfaces: &[Surface],
) -> Result<(Vec<Surface>, Vec<ExPolygon>), edge_clip::ClipError> {
    let areas = |sparse: bool| -> Vec<ExPolygon> {
        (surfaces.iter())
            .filter(|surface| sparse || surface.kind != SurfaceKind::Sparse)
            .map(|surface| surface.area.clone())
            .collect()
    };
    // Surfaces that touch are one, across a gap of rounding.
    let near = 10;
    let grown = edge_clip::offset(&areas(true), near, Join::MITER)?;
    // That leaves edges a few nanometres long round every curve, which
    // point any way at all: moved in by half a line, each is a tooth of
    // some hundredths of a mm.
    let smooth = |areas: &[ExPolygon]| edge_clip::simplify_rings(areas, 10 * near);
    let whole = smooth(&edge_clip::offset(&grown, -near, Join::MITER)?);
    let solid = smooth(&edge_clip::offset(&areas(false), near, Join::MITER)?);
    Ok((whole.into_iter().map(sparse).collect(), solid))
}

fn sparse(area: ExPolygon) -> Surface {
    Surface {
        kind: SurfaceKind::Sparse,
        area,
        angle: None,
    }
}

/// Fills `area`, all skin where it lies in `solid`, the skeleton first. A skeleton of the pattern's own runs
/// across the skin's lines and is the same on every second layer; the skin
/// moves on from layer to layer as a cross zag does.
pub(crate) fn fill(
    area: &ExPolygon,
    solid: &[ExPolygon],
    locked: &Locked,
    layer_index: usize,
    params: &FillParams,
    frame: Frame,
    part: u32,
) -> Result<Vec<ExtrusionPath>, FillError> {
    let whole = std::slice::from_ref(area);
    let left = if solid.is_empty() {
        whole.to_vec()
    } else {
        edge_clip::difference(whole, solid)?
    };
    let inner = edge_clip::offset(&left, -scaled(locked.skin_depth), Join::MITER)?;
    let skin = edge_clip::difference(whole, &inner)?;
    let reaching = edge_clip::offset(&inner, scaled(locked.lock_depth), Join::MITER)?;
    let skeleton = edge_clip::intersection(&reaching, whole)?;
    let mut paths = Vec::new();
    for (areas, band, own) in [
        (skeleton, locked.skeleton, Pattern::ZigZag),
        (skin, locked.skin, Pattern::CrossZag),
    ] {
        if band.density <= 0.0 || locked.bearing && !paths.is_empty() {
            continue;
        }
        let pattern = band.pattern.unwrap_or(own);
        // Lines, and only those, are turned across the skin's
        // (`fill_surface_by_lines`).
        let across = own == Pattern::ZigZag
            && (matches!(pattern, Pattern::ZigZag | Pattern::CrossZag)
                || params.side_by_side == 1
                    && matches!(pattern, Pattern::Lines | Pattern::AlignedLines));
        let of_band = FillParams {
            locked: None,
            pattern,
            density: band.density,
            sparse_angle: params.sparse_angle + if across { FRAC_PI_2 } else { 0.0 },
            ..params.clone()
        };
        let areas: Vec<Surface> = areas.into_iter().map(sparse).collect();
        let flow = Flow::new(
            band.width,
            params.sparse.height,
            params.sparse.nozzle_diameter,
        )?;
        let laid = fill_from(&areas, layer_index, &of_band, &|_| frame)?;
        paths.extend(
            laid.into_iter()
                .map(|path| ExtrusionPath { flow, part, ..path }),
        );
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::{Point2, Polygon};

    fn square(low: f64, high: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(low, low), (high, low), (high, high), (low, high)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn params(all: bool) -> FillParams {
        let json = format!(
            r#"{{"sparse_infill_pattern": "lockedzag", "nozzle_diameter": ["0.4"],
                "skin_infill_density": "30%", "skeleton_infill_density": "10%",
                "skin_infill_line_width": "0.5", "skeleton_infill_line_width": "150%",
                "skin_infill_depth": "3", "infill_lock_depth": "1", "infill_anchor_max": "0",
                "infill_shift_step": "0.7", "infill_instead_top_bottom_surfaces": "{}"}}"#,
            u8::from(all)
        );
        let settings = edge_config::Settings::from_json(&json).unwrap();
        let settings = crate::InfillSettings::from_settings(&settings).unwrap();
        assert!(
            settings.unsupported.is_empty(),
            "{:?}",
            settings.unsupported
        );
        settings.params(0.2, false).unwrap()
    }

    fn laid(surfaces: &[Surface], layer: usize, all: bool) -> [Vec<ExtrusionPath>; 2] {
        let origin = Point2::from_mm(20.0, 20.0);
        let frame = Frame {
            origin,
            bounds: None,
            turned: 0.0,
            body: None,
        };
        let paths = fill_from(surfaces, layer, &params(all), &|_| frame).unwrap();
        let (skin, skeleton) = paths.into_iter().partition(|path| path.flow.width < 0.55);
        [skin, skeleton]
    }

    fn depths(paths: &[ExtrusionPath]) -> Vec<f64> {
        (paths.iter().flat_map(|path| &path.points))
            .map(|p| {
                let of = |v: i64| (v as f64 / 1e6).min(40.0 - v as f64 / 1e6);
                of(p.x).min(of(p.y))
            })
            .collect()
    }

    #[test]
    fn a_skin_along_the_walls_and_a_skeleton_that_reaches_into_it() {
        let area = [sparse(square(0.0, 40.0))];
        let [skin, skeleton] = laid(&area, 4, false);
        assert!(!skin.is_empty() && !skeleton.is_empty());
        assert!(skin.iter().all(|path| (path.flow.width - 0.5).abs() < 1e-9));
        assert!(
            skeleton
                .iter()
                .all(|path| (path.flow.width - 0.6).abs() < 1e-9)
        );
        // The skin ends 3 mm in, the skeleton begins 2 mm in.
        assert!(depths(&skin).iter().all(|depth| *depth < 3.0));
        assert!(depths(&skeleton).iter().all(|depth| *depth > 2.0));
        // The skeleton comes round every second layer; the skin moves on.
        let [later_skin, later_skeleton] = laid(&area, 6, false);
        assert_eq!(skeleton, later_skeleton);
        assert_ne!(skin, later_skin);
    }

    #[test]
    fn a_band_is_laid_in_the_line_pattern() {
        let frame = Frame {
            origin: Point2::from_mm(20.0, 20.0),
            bounds: None,
            turned: 0.0,
            body: None,
        };
        // The ways the long lines of one band run, in whole degrees.
        let ways = |skin: Option<Pattern>, skeleton: Option<Pattern>, width: f64| {
            let mut params = params(false);
            let locked = params.locked.as_mut().unwrap();
            (locked.skin.pattern, locked.skeleton.pattern) = (skin, skeleton);
            let paths = fill_from(&[sparse(square(0.0, 40.0))], 4, &params, &|_| frame).unwrap();
            (paths.iter())
                .filter(|path| (path.flow.width - width).abs() < 1e-9)
                .flat_map(|path| path.points.windows(2))
                .map(|ends| [ends[1].x - ends[0].x, ends[1].y - ends[0].y].map(|d| d as f64))
                .filter(|[dx, dy]| dx.hypot(*dy) > 2.5e6)
                .map(|[dx, dy]| (dy.atan2(dx).to_degrees().round() as i64).rem_euclid(180))
                .collect::<std::collections::BTreeSet<i64>>()
        };
        // Rectilinear lines all run one way; every other one of `line` leans.
        for skin in [true, false] {
            let laid = |pattern| {
                if skin {
                    ways(Some(pattern), None, 0.5)
                } else {
                    ways(None, Some(pattern), 0.6)
                }
            };
            let (straight, leaning) = (laid(Pattern::Lines), laid(Pattern::Line));
            assert!(leaning.len() > straight.len(), "{straight:?} {leaning:?}");
        }
    }

    #[test]
    fn solid_surfaces_are_skin_only_where_asked() {
        let surfaces = [
            sparse(square(0.0, 40.0)),
            Surface {
                kind: SurfaceKind::Top,
                area: ExPolygon {
                    contour: Polygon {
                        points: [(40.0, 0.0), (60.0, 0.0), (60.0, 40.0), (40.0, 40.0)]
                            .map(|(x, y)| Point2::from_mm(x, y))
                            .to_vec(),
                    },
                    holes: Vec::new(),
                },
                angle: None,
            },
        ];
        let solid = |all: bool| {
            (laid(&surfaces, 4, all).concat().iter())
                .filter(|path| path.role != edge_extrusion::Role::SparseInfill)
                .count()
        };
        assert!(solid(false) > 0);
        assert_eq!(solid(true), 0);
        let [skin, _] = laid(&surfaces, 4, true);
        assert!((skin.iter().flat_map(|path| &path.points)).any(|p| p.x > 50_000_000));
    }

    #[test]
    fn surfaces_made_one_keep_their_round_holes() {
        // As the slicer leaves it: a corner every 0.3 mm, to the nanometre.
        let ring = |r: f64| -> Polygon {
            let at = |k: i32| f64::from(k) * std::f64::consts::TAU / 64.0 + 0.013;
            Polygon {
                points: (0..64)
                    .map(|k| Point2::from_mm(20.0 + r * at(k).cos(), 20.0 - r * at(k).sin()))
                    .collect(),
            }
        };
        let mut plate = square(0.0, 40.0);
        plate.holes.push(ring(3.247_705));
        let (whole, _) = all_sparse(&[sparse(plate)]).unwrap();
        let hole = &whole[0].area.holes[0];
        assert_eq!(hole.points.len(), 64);
        // Half a line in, no corner sticks out.
        let moved = edge_clip::offset(&[whole[0].area.clone()], -200_000, Join::MITER).unwrap();
        for p in &moved[0].holes[0].points {
            let r = ((p.x as f64 / 1e6 - 20.0).powi(2) + (p.y as f64 / 1e6 - 20.0).powi(2)).sqrt();
            assert!((3.443..3.4525).contains(&r), "{r}");
        }
    }

    #[test]
    fn a_bridge_is_shown_the_lines_it_is_to_cross() {
        let frame = Frame {
            origin: Point2::from_mm(20.0, 20.0),
            bounds: None,
            turned: 0.0,
            body: None,
        };
        let laid = |area: ExPolygon| {
            fill_from(&[sparse(area)], 4, &params(false).bearing(), &|_| frame).unwrap()
        };
        // The skeleton alone, or the skin where there is no more.
        let wide = laid(square(0.0, 40.0));
        assert!(!wide.is_empty() && wide.iter().all(|path| path.flow.width > 0.55));
        let narrow = laid(square(0.0, 5.0));
        assert!(!narrow.is_empty() && narrow.iter().all(|path| path.flow.width < 0.55));
    }
}
