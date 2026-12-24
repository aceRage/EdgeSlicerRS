//! What of an outline is narrower than its walls can follow: gone from the
//! print, or bolder in it than the model has it (ThinFeatures.cpp
//! `find_thin_features`; PerimeterGenerator.cpp `observe_thin_features`).
//! Only looked at: no wall is laid any differently for it.

use edge_clip::Join;
use edge_extrusion::Flow;
use edge_geom::{Coord, ExPolygon, Polygon, scaled, unscaled};

use crate::{Error, Params, WallSettings, settings::FineDetail};

/// Thinner than this, in mm, is what rounding leaves along an edge
/// (`kNoiseWidth`).
const NOISE: f64 = 0.03;
/// A line is wider than the part where the part is a tenth narrower
/// (`kWidenedFraction`).
const WIDENED: f64 = 0.9;
/// How exactly the narrowest width is told, and where looking for it
/// starts, in mm (`kWidthStep`, `kLowestWidth`).
const STEP: f64 = 0.01;
const LOWEST: f64 = 0.04;
/// What is taken off round what is skipped before the rest counts as
/// widened (`kBandMargin`).
const MARGIN: f64 = 0.02;

/// What a layer's walls can follow, in mm of the model (`ThinFeatureLimits`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Limits {
    /// Narrower than this gets no line.
    skip: f64,
    /// How wide the line of the thinnest part is that gets one; 0 where a
    /// line is as wide as the part.
    line: f64,
    /// Shorter than this is let be.
    least: f64,
}

/// One piece narrower than a limit (`ThinSpot`).
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub shape: ExPolygon,
    /// About how long it is, in mm.
    pub length: f64,
    /// The width that gets no line, or the width of the line it got, in mm.
    pub limit: f64,
}

/// What of one island is not laid as the model has it (`ThinFeatureLayer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thin {
    pub skipped: Vec<Spot>,
    pub widened: Vec<Spot>,
    /// How narrow the narrowest of each is, in mm.
    pub skipped_from: f64,
    pub widened_from: f64,
    /// `fine_detail` at fine text would print it thinner.
    pub finer_helps: bool,
    /// And so would `detect_thin_wall`.
    pub thin_walls_help: bool,
}

impl Thin {
    fn is_empty(&self) -> bool {
        self.skipped.is_empty() && self.widened.is_empty()
    }
}

/// About how long a piece is that was found against `limit`: half its edge
/// less the limit, which is right for a strip of that width.
fn length_of(spot: &ExPolygon, limit: f64) -> f64 {
    let round = |ring: &Polygon| ring.perimeter_mm();
    let edge = round(&spot.contour) + spot.holes.iter().map(round).sum::<f64>();
    (0.5 * edge - limit).max(0.0)
}

fn half(width: f64) -> Coord {
    scaled(0.5 * width)
}

/// The part of `outline` narrower than `width`, without slivers.
fn narrower(outline: &[ExPolygon], width: f64) -> Result<Vec<ExPolygon>, Error> {
    let opened = edge_clip::opening(outline, half(width), Join::MITER)?;
    let thin = edge_clip::difference(outline, &opened)?;
    if thin.is_empty() {
        return Ok(thin);
    }
    Ok(edge_clip::opening(&thin, half(NOISE), Join::MITER)?)
}

/// `narrow` without `skipped` and a margin round it.
fn beside(narrow: Vec<ExPolygon>, skipped: &[ExPolygon]) -> Result<Vec<ExPolygon>, Error> {
    if narrow.is_empty() || skipped.is_empty() {
        return Ok(narrow);
    }
    let round = edge_clip::offset(skipped, scaled(MARGIN), Join::MITER)?;
    let band = edge_clip::difference(&narrow, &round)?;
    if band.is_empty() {
        return Ok(band);
    }
    Ok(edge_clip::opening(&band, half(NOISE), Join::MITER)?)
}

fn long(thin: &[ExPolygon], limit: f64, least: f64) -> impl Iterator<Item = (&ExPolygon, f64)> {
    (thin.iter())
        .map(move |spot| (spot, length_of(spot, limit)))
        .filter(move |(_, length)| *length >= least)
}

/// The least width from `low` to `high`, in steps of [`STEP`], at which
/// there is something; at `high` there is.
fn narrowest(
    low: f64,
    high: f64,
    there: impl Fn(f64) -> Result<bool, Error>,
) -> Result<f64, Error> {
    let mut low = (low / STEP - 1e-9).ceil() as i64;
    let mut top = (high / STEP + 1e-9).floor() as i64;
    if top < low {
        return Ok(high);
    }
    while low < top {
        let middle = low + (top - low) / 2;
        if there(middle as f64 * STEP)? {
            top = middle;
        } else {
            low = middle + 1;
        }
    }
    Ok(low as f64 * STEP)
}

/// What of `outline` is narrower than `limits` (`find_thin_features`). One
/// opening settles most outlines.
fn find(outline: &[ExPolygon], limits: Limits) -> Result<Thin, Error> {
    let Limits { skip, line, least } = limits;
    let wide = if line > 0.0 { WIDENED * line } else { 0.0 };
    let skips = skip > NOISE;
    let widens = wide > skip.max(NOISE) + STEP;
    let mut found = Thin::default();
    if outline.is_empty() || !(skips || widens) {
        return Ok(found);
    }
    let top = if widens { wide } else { skip };
    let all = narrower(outline, top)?;
    let shortest = if skips { skip } else { top };
    if long(&all, shortest, least).next().is_none() {
        return Ok(found);
    }
    let spots = |thin: &[ExPolygon], against: f64, limit: f64| -> Vec<Spot> {
        long(thin, against, least)
            .map(|(shape, length)| Spot {
                shape: shape.clone(),
                length,
                limit,
            })
            .collect()
    };
    let out = match (skips, widens) {
        (false, _) => Vec::new(),
        (true, false) => all.clone(),
        (true, true) => narrower(outline, skip)?,
    };
    found.skipped = spots(&out, skip, skip);
    if widens {
        found.widened = spots(&beside(all, &out)?, wide, line);
    }
    if !found.skipped.is_empty() {
        found.skipped_from = narrowest(LOWEST, skip, |width| {
            Ok(long(&narrower(outline, width)?, width, least)
                .next()
                .is_some())
        })?;
    }
    if !found.widened.is_empty() {
        let low = if skips { skip } else { LOWEST };
        found.widened_from = narrowest(low, wide, |width| {
            let band = beside(narrower(outline, width)?, &out)?;
            Ok(long(&band, width, least).next().is_some())
        })?;
    }
    Ok(found)
}

/// How thin a part Arachne's walls follow, and how wide the line of the
/// thinnest is (PerimeterGenerator.cpp `process_arachne`, `thin_limits`): a
/// part reaches them narrower by what the outer line is wider than its
/// spacing, and their widths are spacings.
fn arachne_limits(params: &Params, tuning: &crate::ArachneParams) -> Limits {
    let (width, spacing) = (params.outer.scaled_width(), params.outer.scaled_spacing());
    let height = params.outer.height;
    let (part, line) =
        edge_arachne::thinnest(&crate::arachne_params(params, tuning, spacing, 0, 0, false));
    let shrink = if params.precise_outer_wall { 2 } else { 1 } * (width - spacing);
    Limits {
        skip: unscaled(part + shrink),
        line: Flow::width_of_spacing(unscaled(line), height),
        least: unscaled(2 * width),
    }
}

impl WallSettings {
    /// What the walls of `regions` will not show as the model has it, island
    /// by island: `params` are those the walls are laid by, on layer `layer`
    /// of `layers`. With walls that narrow and widen it is what is thinner
    /// than `min_feature_size` and what gets a line wider than itself;
    /// with classic ones, what no loop goes round.
    pub fn thin_in(
        &self,
        regions: &[ExPolygon],
        params: &Params,
        layer: usize,
        layers: usize,
    ) -> Result<Vec<Thin>, Error> {
        if params.wall_loops == 0 {
            return Ok(Vec::new());
        }
        let width = params.outer.scaled_width();
        let least = unscaled(2 * width);
        let mut found = Vec::new();
        for island in regions {
            let island = std::slice::from_ref(island);
            if let Some(tuning) = &params.arachne {
                let limits = arachne_limits(params, tuning);
                let mut thin = find(island, limits)?;
                if !thin.is_empty() && layer > 0 {
                    // Whether fine text would follow it further
                    // (`fine_text_prints_thinner`).
                    let mut finer = *self;
                    finer.fine_detail = Some(FineDetail::FINE_TEXT);
                    let height = params.outer.height;
                    if let Some(text) = finer.params_at(height, layer, layers)?.arachne {
                        let text = arachne_limits(params, &text);
                        thin.finer_helps = text.skip < limits.skip || text.line < limits.line;
                    }
                }
                found.push(thin);
                continue;
            }
            let island = edge_clip::simplify(island, params.resolution)?;
            if params.thin_walls {
                // A thin wall's line is as wide as the part, down to a third
                // of the nozzle.
                let limits = Limits {
                    skip: params.outer.nozzle_diameter / 3.0,
                    line: 0.0,
                    least,
                };
                found.push(find(&island, limits)?);
                continue;
            }
            let (narrow_flow, tight, narrow_area) = crate::narrow_loop(params)?;
            for piece in &island {
                let narrow = piece.area_mm2() < narrow_area && {
                    let piece = std::slice::from_ref(piece);
                    edge_clip::offset2(piece, -(width / 2 + tight / 2), tight / 2, Join::MITER)?
                        .is_empty()
                };
                let mut thin = find(
                    std::slice::from_ref(piece),
                    Limits {
                        skip: if narrow {
                            narrow_flow.width
                        } else {
                            params.outer.width
                        },
                        line: 0.0,
                        least,
                    },
                )?;
                if !thin.is_empty() {
                    (thin.finer_helps, thin.thin_walls_help) = (true, true);
                }
                found.push(thin);
            }
        }
        found.retain(|thin| !thin.is_empty());
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use edge_config::Settings;
    use edge_geom::Point2;

    use super::*;

    /// A block 10 mm square with a rib of this width, 8 mm long, on its side.
    fn ribbed(width: f64) -> [ExPolygon; 1] {
        let points = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 5.0),
            (18.0, 5.0),
            (18.0, 5.0 + width),
            (10.0, 5.0 + width),
            (10.0, 10.0),
            (0.0, 10.0),
        ];
        [ExPolygon {
            contour: Polygon {
                points: points.map(|(x, y)| Point2::from_mm(x, y)).to_vec(),
            },
            holes: Vec::new(),
        }]
    }

    fn thin(rib: f64, set: &str) -> Vec<Thin> {
        let settings = Settings::from_json(set).unwrap();
        let walls = WallSettings::from_settings(&settings).unwrap();
        let params = walls.params_at(0.2, 5, 20).unwrap();
        walls.thin_in(&ribbed(rib), &params, 5, 20).unwrap()
    }

    const CLASSIC: &str = r#"{"wall_generator": "classic", "detect_thin_wall": "0",
        "outer_wall_line_width": "0.42", "nozzle_diameter": ["0.4"]}"#;

    #[test]
    fn a_rib_no_loop_goes_round_is_told() {
        let [found] = &thin(0.3, CLASSIC)[..] else {
            panic!("one island")
        };
        let [rib] = &found.skipped[..] else {
            panic!("{found:?}")
        };
        assert!(found.widened.is_empty());
        assert!((rib.length - 8.0).abs() < 0.2, "{rib:?}");
        assert!((rib.limit - 0.42).abs() < 1e-9, "{rib:?}");
        assert!((found.skipped_from - 0.3).abs() < 0.011, "{found:?}");
        assert!(found.finer_helps && found.thin_walls_help);
        // One as wide as a line is laid, and nothing is said.
        assert!(thin(0.5, CLASSIC).is_empty());
        // With thin walls looked for, a line is laid as narrow as it.
        let looked = CLASSIC.replace(r#""detect_thin_wall": "0""#, r#""detect_thin_wall": "1""#);
        assert!(thin(0.3, &looked).is_empty());
        let least = &thin(0.1, &looked)[0];
        assert!(!least.skipped.is_empty() && !least.finer_helps, "{least:?}");
    }

    #[test]
    fn a_line_wider_than_its_rib_is_told() {
        let arachne = r#"{"wall_generator": "arachne", "outer_wall_line_width": "0.42",
            "nozzle_diameter": ["0.4"], "min_bead_width": "85%", "min_feature_size": "25%"}"#;
        let found = &thin(0.25, arachne)[0];
        let [rib] = &found.widened[..] else {
            panic!("{found:?}")
        };
        assert!(found.skipped.is_empty(), "{found:?}");
        assert!((rib.length - 8.0).abs() < 0.2, "{rib:?}");
        assert!(rib.limit > 0.33 && rib.limit < 0.42, "{rib:?}");
        assert!((found.widened_from - 0.25).abs() < 0.011, "{found:?}");
        assert!(found.finer_helps && !found.thin_walls_help);
        // Too thin for any line.
        let gone = &thin(0.09, arachne)[0];
        assert!(
            gone.widened.is_empty() && gone.skipped.len() == 1,
            "{gone:?}"
        );
        assert!(thin(0.45, arachne).is_empty());
    }
}
