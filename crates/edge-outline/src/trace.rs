//! A picture turned into flat shapes, one for each colour level
//! (ImageTrace.cpp `trace_image`): for one colour what is dark, or what is
//! not clear; for several the points nearest to each colour of the
//! [`crate::palette`]. Each level is smoothed, its outline found between
//! the points, cleaned of specks and simplified.
//!
//! The levels as drawings with the settings in them, and how far each is
//! raised, are [`crate::levels`]'.

use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};

use crate::palette::{Palette, to_rgb};
use crate::picture::Picture;
use crate::{OutlineError, Said};

/// `IMAGE_TRACE_MAX_COLORS`.
pub const MAX_COLOURS: usize = 8;
/// The longest side of the picture that decides colours, background and
/// threshold, so that a quick trace and a fine one decide alike
/// (`ANALYSIS_SIDE`).
const ANALYSIS_SIDE: usize = 256;
/// More outlines than this in one level are noise (`MAX_RINGS`).
const MAX_RINGS: usize = 100_000;
/// What the reference takes as too detailed: the limits of an SVG part
/// (`SVG_MAX_PATHS`, `SVG_MAX_POINTS` at three points a side).
const MAX_OUTLINES: usize = 50_000;
const MAX_CORNERS: usize = 250_000;

/// What of a picture is the shape when it has one level
/// (`TraceShapeFrom`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeFrom {
    /// What is not clear where some of it is, otherwise what is dark.
    #[default]
    Auto,
    Alpha,
    Brightness,
}

/// `ImageTraceParams`, as far as shapes go.
#[derive(Clone, Debug, PartialEq)]
pub struct Params {
    /// How many levels, 1 to [`MAX_COLOURS`].
    pub colours: usize,
    pub shape_from: ShapeFrom,
    /// Points no brighter than this, 0 to 255, are the shape; `None` finds
    /// it (Otsu).
    pub threshold: Option<u8>,
    /// The light or clear part is the shape. Stacked: the darkest level on
    /// top.
    pub invert: bool,
    /// The colour most of the border has is left out, where nothing is
    /// clear.
    pub remove_background: bool,
    /// Level k covers all above it as well, instead of only its own points.
    pub stacked: bool,
    /// Smoothing in points of the worked-on picture.
    pub blur: f64,
    /// Islands and holes smaller than this go, in mm².
    pub despeckle: f64,
    /// How far outlines are simplified, in points of the worked-on picture.
    pub detail: f64,
    /// The longest side of the worked-on picture.
    pub max_side: usize,
    /// The width of the whole picture in mm.
    pub width: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            colours: 4,
            shape_from: ShapeFrom::Auto,
            threshold: None,
            invert: false,
            remove_background: true,
            stacked: false,
            blur: 1.0,
            despeckle: 0.05,
            detail: 0.5,
            max_side: 1024,
            width: 40.0,
        }
    }
}

impl Params {
    pub(crate) fn within_limits(&self) -> Self {
        let number = |v: f64, low: f64, high: f64, otherwise: f64| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                otherwise
            }
        };
        Self {
            colours: self.colours.clamp(1, MAX_COLOURS),
            blur: number(self.blur, 0.0, 10.0, 1.0),
            despeckle: number(self.despeckle, 0.0, 100.0, 0.05),
            detail: number(self.detail, 0.05, 10.0, 0.5),
            max_side: self.max_side.clamp(64, 2048),
            width: number(self.width, 0.1, 2000.0, 40.0),
            ..self.clone()
        }
    }
}

/// `ImageTraceLayer`.
#[derive(Clone, Debug)]
pub struct Level {
    /// In mm from the picture's top left corner, Y down.
    pub shape: Vec<ExPolygon>,
    pub colour: [u8; 3],
}

/// `ImageTraceResult`.
#[derive(Clone, Debug)]
pub struct Traced {
    /// From dark to light.
    pub levels: Vec<Level>,
    /// The whole picture, in mm.
    pub width: f64,
    pub height: f64,
    /// The brightness told apart at, where that made the shape.
    pub threshold: Option<u8>,
    /// How many colours there are, the background not counted.
    pub colours_found: usize,
    pub from_alpha: bool,
    pub warnings: Vec<Said>,
}

/// A number for each point of the picture, 0 to 1.
struct Field {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

const TOO_DETAILED_FOR_A_PART: &str = "The trace is too detailed for an SVG part. Raise the smoothing, the simplification or remove specks, or lower the resolution.";
const TOO_DETAILED: &str = "The image is too detailed (noise or a photo?). Raise the smoothing, remove specks or use fewer colours.";

pub fn trace(picture: &Picture, params: &Params) -> Result<Traced, OutlineError> {
    if picture.width() == 0 {
        return Err(OutlineError::said("The image is empty."));
    }
    let p = params.within_limits();
    let analysis = picture.smaller(ANALYSIS_SIDE);
    let work = picture.smaller(p.max_side);
    let mm_per_point = p.width / work.width() as f64;
    let mut out = Traced {
        levels: Vec::new(),
        width: p.width,
        height: work.height() as f64 * mm_per_point,
        threshold: None,
        colours_found: 0,
        from_alpha: false,
        warnings: Vec::new(),
    };
    let field = |values: Vec<f32>| Field {
        width: work.width(),
        height: work.height(),
        values,
    };

    let clear = picture.has_alpha();
    let mut at = 0.5f32;
    let mut fields: Vec<(Field, [u8; 3])> = Vec::new();
    if p.colours == 1 {
        out.from_alpha = match p.shape_from {
            ShapeFrom::Alpha => true,
            ShapeFrom::Auto => clear,
            ShapeFrom::Brightness => false,
        };
        let values: Vec<f32> = if out.from_alpha {
            (work.points())
                .map(|[.., a]| {
                    let a = f32::from(a) / 255.0;
                    if p.invert { 1.0 - a } else { a }
                })
                .collect()
        } else {
            let threshold = p.threshold.unwrap_or_else(|| otsu(&analysis));
            out.threshold = Some(threshold);
            let threshold = f32::from(threshold);
            at = if p.invert {
                (threshold + 1.0) / 255.0
            } else {
                (255.0 - threshold) / 255.0
            };
            at = at.clamp(0.5 / 255.0, 1.0);
            (work.points())
                .map(|point| {
                    let light = brightness(point) as f32;
                    let of = if p.invert { light } else { 255.0 - light };
                    // A clear point is never the shape.
                    of / 255.0 * (f32::from(point[3]) / 255.0)
                })
                .collect()
        };
        let colour = mean(&work, &values, at);
        fields.push((field(values), colour));
    } else {
        let without_ground = p.remove_background && !clear;
        let palette = Palette::of(
            &analysis,
            p.colours + usize::from(without_ground),
            without_ground,
        );
        if palette.centres.is_empty() {
            return Err(OutlineError::said("The image has no visible pixels."));
        }
        let ground = (without_ground && palette.centres.len() > 1)
            .then(|| most_at_border(&palette, &analysis));
        let mut order: Vec<usize> = (0..palette.centres.len())
            .filter(|i| Some(*i) != ground)
            .collect();
        order.sort_by(|a, b| palette.centres[*a][0].total_cmp(&palette.centres[*b][0]));
        order.truncate(p.colours);
        out.colours_found = order.len();
        if p.stacked && p.invert {
            order.reverse();
        }
        let labels = palette.labels(&work);
        let mut rank = vec![None; palette.centres.len()];
        for (r, colour) in order.iter().enumerate() {
            rank[*colour] = Some(r);
        }
        for (r, colour) in order.iter().enumerate() {
            let values = (labels.iter())
                .map(|label| match label.and_then(|label| rank[label]) {
                    Some(of) if of == r || (p.stacked && of > r) => 1.0,
                    _ => 0.0,
                })
                .collect();
            let colour = to_rgb(palette.centres[*colour]).map(|c| c.round() as u8);
            fields.push((field(values), colour));
        }
    }

    // Levels side by side lie over each other a little, so that simplifying
    // each leaves no gap between them; the later one has what both cover.
    let overlap = (!p.stacked && fields.len() > 1).then(|| p.detail.max(0.25) * mm_per_point);
    let tolerance = (p.detail * mm_per_point).max(0.002);
    for (mut field, colour) in fields {
        if p.blur > 0.01 {
            field.blur(p.blur);
        }
        let rings = field
            .outlines(at, mm_per_point)
            .ok_or_else(|| OutlineError::said(TOO_DETAILED))?;
        let mut shape = edge_clip::union_even_odd(&rings)?;
        remove_specks(&mut shape, p.despeckle);
        shape = edge_clip::simplify(&shape, edge_geom::scaled(tolerance))?;
        remove_specks(&mut shape, p.despeckle);
        if let Some(by) = overlap {
            shape = edge_clip::offset(&shape, edge_geom::scaled(by), edge_clip::Join::MITER)?;
        }
        to_micrometres(&mut shape);
        if !shape.is_empty() {
            out.levels.push(Level { shape, colour });
        }
    }
    if out.levels.is_empty() {
        return Err(OutlineError::said(
            "Nothing to trace with these settings. Change the threshold or the number of colours.",
        ));
    }
    for level in &out.levels {
        let (mut outlines, mut corners) = (0, 0);
        for ring in level.shape.iter().flat_map(ExPolygon::rings) {
            outlines += 1;
            corners += ring.points.len();
        }
        if outlines > MAX_OUTLINES || 3 * corners + 4 * outlines > MAX_CORNERS {
            return Err(OutlineError::said(TOO_DETAILED_FOR_A_PART));
        }
    }
    if p.colours > 1 && out.colours_found > out.levels.len() {
        out.warnings.push(Said::of(
            "Some colours had no shape left after removing specks.",
        ));
    }
    Ok(out)
}

/// `luminance`, 0 to 255.
fn brightness([r, g, b, _]: [u8; 4]) -> f64 {
    0.2126 * f64::from(r) + 0.7152 * f64::from(g) + 0.0722 * f64::from(b)
}

/// The mean colour of the shape's points.
fn mean(work: &Picture, values: &[f32], at: f32) -> [u8; 3] {
    let mut sum = [0.0; 3];
    let mut count = 0.0;
    for (point, value) in work.points().zip(values) {
        if *value >= at {
            for (sum, c) in sum.iter_mut().zip(point) {
                *sum += f64::from(c);
            }
            count += 1.0;
        }
    }
    sum.map(|c| {
        if count > 0.0 {
            (c / count).round() as u8
        } else {
            0
        }
    })
}

/// The brightness that tells dark from light best (`otsu_threshold`:
/// OpenCV's THRESH_OTSU, on the picture laid on white). In the middle of the
/// brightnesses no point has above it: at the lower end of them, where the
/// reference leaves it, a drawing of plain black on white is not found, as
/// its black is just what the threshold asks for.
fn otsu(picture: &Picture) -> u8 {
    let mut counts = [0u32; 256];
    for point in picture.points() {
        let a = f64::from(point[3]) / 255.0;
        let grey = brightness(point) * a + 255.0 * (1.0 - a);
        counts[grey.round().clamp(0.0, 255.0) as usize] += 1;
    }
    let each = 1.0 / (picture.width() * picture.height()) as f64;
    let mean: f64 = (counts.iter().enumerate())
        .map(|(i, n)| i as f64 * f64::from(*n) * each)
        .sum();
    let (mut mean1, mut share1) = (0.0, 0.0);
    let mut best = (0, 0.0);
    for (i, n) in counts.iter().enumerate() {
        let share = f64::from(*n) * each;
        mean1 *= share1;
        share1 += share;
        let share2 = 1.0 - share1;
        let least = f64::from(f32::EPSILON);
        if share1.min(share2) < least || share1.max(share2) > 1.0 - least {
            continue;
        }
        mean1 = (mean1 + i as f64 * share) / share1;
        let mean2 = (mean - share1 * mean1) / share2;
        let between = share1 * share2 * (mean1 - mean2) * (mean1 - mean2);
        if between > best.1 {
            best = (i, between);
        }
    }
    let next = (best.0 + 1..256).find(|i| counts[*i] > 0);
    ((best.0 + next.map_or(best.0, |next| next - 1)) / 2) as u8
}

/// The colour most of the picture's border has.
fn most_at_border(palette: &Palette, picture: &Picture) -> usize {
    let labels = palette.labels(picture);
    let (w, h) = (picture.width(), picture.height());
    let mut counts = vec![0u32; palette.centres.len()];
    let across = (0..w).flat_map(|x| [x, (h - 1) * w + x]);
    let down = (0..h).flat_map(|y| [y * w, y * w + w - 1]);
    for at in across.chain(down) {
        if let Some(label) = labels[at] {
            counts[label] += 1;
        }
    }
    let mut most = 0;
    for (i, count) in counts.iter().enumerate() {
        if *count > counts[most] {
            most = i;
        }
    }
    most
}

impl Field {
    /// A Gaussian blur of `sigma` points, the border's points carried on
    /// outside (OpenCV's `GaussianBlur` with a kernel of its own size).
    fn blur(&mut self, sigma: f64) {
        let reach = ((sigma * 8.0 + 1.0).round_ties_even() as usize | 1) / 2;
        let kernel: Vec<f64> = (0..=2 * reach)
            .map(|i| {
                let x = i as f64 - reach as f64;
                (-x * x / (2.0 * sigma * sigma)).exp()
            })
            .collect();
        let all: f64 = kernel.iter().sum();
        let kernel: Vec<f32> = kernel.iter().map(|k| (k / all) as f32).collect();
        let (w, h) = (self.width, self.height);
        let from = |at: usize, k: usize, end: usize| (at + k).saturating_sub(reach).min(end - 1);
        let mut across = vec![0.0f32; w * h];
        for (row, out) in self.values.chunks(w).zip(across.chunks_mut(w)) {
            for (x, out) in out.iter_mut().enumerate() {
                *out = (kernel.iter().enumerate())
                    .map(|(k, by)| row[from(x, k, w)] * by)
                    .sum();
            }
        }
        for (y, out) in self.values.chunks_mut(w).enumerate() {
            out.fill(0.0);
            for (k, by) in kernel.iter().enumerate() {
                let row = from(y, k, h) * w;
                for (out, v) in out.iter_mut().zip(&across[row..row + w]) {
                    *out += v * by;
                }
            }
        }
    }

    /// The outlines of where the field is `at` or more, in mm, found
    /// between the points by their values (`march`: marching squares).
    /// Outside the picture the field is 0, so every outline closes. `None`
    /// for more than [`MAX_RINGS`].
    fn outlines(&self, at: f32, mm_per_point: f64) -> Option<Vec<Polygon>> {
        let (w, h) = (self.width + 2, self.height + 2);
        let value = |x: usize, y: usize| {
            if x == 0 || y == 0 || x > self.width || y > self.height {
                0.0
            } else {
                self.values[(y - 1) * self.width + x - 1]
            }
        };
        // Every side between two neighbouring points has a number: twice
        // that of its first point, one more for the side going down. For
        // each side an outline leaves by, the one it goes to.
        const NONE: u32 = u32::MAX;
        let side = |x: usize, y: usize, down: bool| (y * w + x) * 2 + usize::from(down);
        let mut next = vec![NONE; w * h * 2];
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                // Clockwise from the top left, as Y goes down.
                let corners = [
                    value(x, y),
                    value(x + 1, y),
                    value(x + 1, y + 1),
                    value(x, y + 1),
                ];
                let inside = corners.map(|v| v >= at);
                if inside.iter().all(|i| *i == inside[0]) {
                    continue;
                }
                let sides = [
                    side(x, y, false),
                    side(x + 1, y, true),
                    side(x, y + 1, false),
                    side(x, y, true),
                ];
                let leaves = |k: usize| inside[k] && !inside[(k + 1) % 4];
                let enters = |k: usize| !inside[k] && inside[(k + 1) % 4];
                // Two corners across from each other: one shape or two, by
                // the value in the middle. (With any other corners there is
                // one side to go to, whichever way it is looked for.)
                let one = corners.iter().sum::<f32>() * 0.25 >= at;
                for k in (0..4).filter(|k| leaves(*k)) {
                    let to = (1..4)
                        .map(|s| if one { (k + s) % 4 } else { (k + 4 - s) % 4 })
                        .find(|j| enters(*j));
                    if let Some(to) = to {
                        next[sides[k]] = sides[to] as u32;
                    }
                }
            }
        }
        let place = |side: usize| {
            let (x, y) = (side / 2 % w, side / 2 / w);
            let down = side % 2 == 1;
            let first = value(x, y);
            let second = if down {
                value(x, y + 1)
            } else {
                value(x + 1, y)
            };
            let t = if first == second {
                0.5
            } else {
                (f64::from(at - first) / f64::from(second - first)).clamp(0.0, 1.0)
            };
            let (x, y) = (x as f64 - 0.5, y as f64 - 0.5);
            let (x, y) = if down { (x, y + t) } else { (x + t, y) };
            let units = |v: f64| (v * mm_per_point * UNITS_PER_MM).round() as Coord;
            Point2 {
                x: units(x),
                y: units(y),
            }
        };
        let mut rings = Vec::new();
        for start in 0..next.len() {
            if next[start] == NONE {
                continue;
            }
            if rings.len() >= MAX_RINGS {
                return None;
            }
            let mut points: Vec<Point2> = Vec::new();
            let mut now = start;
            loop {
                points.push(place(now));
                let to = std::mem::replace(&mut next[now], NONE);
                if to == NONE || to as usize == start {
                    break;
                }
                now = to as usize;
            }
            tidy(&mut points);
            if points.len() >= 3 {
                rings.push(Polygon { points });
            }
        }
        Some(rings)
    }
}

/// Points that are the same as the one before go.
fn tidy(points: &mut Vec<Point2>) {
    points.dedup();
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
}

fn remove_specks(shape: &mut Vec<ExPolygon>, least: f64) {
    if least <= 0.0 {
        return;
    }
    shape.retain(|region| region.contour.signed_area_mm2().abs() >= least);
    for region in shape {
        region
            .holes
            .retain(|hole| hole.signed_area_mm2().abs() >= least);
    }
}

/// Points put on whole micrometres (`snap_to_um`).
fn to_micrometres(shape: &mut Vec<ExPolygon>) {
    const UM: f64 = UNITS_PER_MM / 1000.0;
    let snap = |ring: &mut Polygon| {
        for p in &mut ring.points {
            p.x = ((p.x as f64 / UM).round() * UM) as Coord;
            p.y = ((p.y as f64 / UM).round() * UM) as Coord;
        }
        tidy(&mut ring.points);
        ring.points.len() >= 3
    };
    for region in shape.iter_mut() {
        region.holes.retain_mut(snap);
    }
    shape.retain_mut(|region| snap(&mut region.contour));
}
