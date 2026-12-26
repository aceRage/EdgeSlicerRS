//! Diamond windows cut into walls (`support_fin_wall_cutouts`). The rails,
//! posts and webs left between them and the steep roof follow Support Fins
//! (gittrahan/support-fins, printfins.com, MIT), after Slant3D's designed-in
//! supports, as the reference's do; the layout is a port of its
//! `diamond_windows` and `window_cut` (Support/FinWalls.cpp).
//!
//! A wall is sliced whole first, as each of its layers stands on the one
//! under it and a window cut there would be a slot open at the top; the
//! windows then come out of its bodies alone.

use edge_geom::{ExPolygon, Point2, Polygon};

use super::{
    EPSILON, Layer, Piece, SupportError, Vec2, Wall, WallSettings, dot, in_mm, length, less,
    placed, plus, times,
};

/// What is left whole, in mm: over the wall's foot and under its top, at
/// each end, and between two windows (`CUTOUT_FOOT_RAIL`, `CUTOUT_TIP_RAIL`,
/// `CUTOUT_END_POST`, `CUTOUT_WEB`).
pub(super) const FOOT_RAIL: f64 = 1.2;
const TIP_RAIL: f64 = 1.2;
const END_POST: f64 = 2.0;
const WEB: f64 = 1.6;
/// How steep a window's roof is, in degrees, and how wide a window is at
/// least and at most (`CUTOUT_ROOF_DEG`, `CUTOUT_MIN_HOLE`,
/// `CUTOUT_MAX_HOLE`).
const ROOF: f64 = 60.0;
pub(super) const NARROWEST: f64 = 3.0;
pub(super) const WIDEST: f64 = 6.0;
/// A run of a wall is straight while it turns no more than this, in degrees
/// (`CUTOUT_RUN_MAX_TURN_DEG`), and looked at this often, in mm
/// (`CUTOUT_STATION`).
const STRAIGHT: f64 = 6.0;
const STATION: f64 = 0.25;

/// A straight run of a wall's middle line.
struct Run {
    from: Vec2,
    way: Vec2,
    long: f64,
}

/// A window: the run it is in, how far along that and how high its middle
/// is, and half its width and height.
struct Window<'a> {
    run: &'a Run,
    along: f64,
    height: f64,
    half: f64,
    tall: f64,
}

/// `line` in straight runs (`straight_runs`).
fn runs(line: &[Point2]) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut close = |from: usize, to: usize| {
        let from = in_mm(line[from]);
        let whole = less(in_mm(line[to]), from);
        let long = length(whole);
        if long > EPSILON {
            runs.push(Run {
                from,
                way: times(whole, 1.0 / long),
                long,
            });
        }
    };
    let (mut start, mut first) = (0, None);
    for at in 1..line.len() {
        let step = less(in_mm(line[at]), in_mm(line[at - 1]));
        let long = length(step);
        if long < EPSILON {
            continue;
        }
        let way = times(step, 1.0 / long);
        let begun = *first.get_or_insert(way);
        if dot(begun, way).clamp(-1.0, 1.0).acos() > STRAIGHT.to_radians() {
            close(start, at - 1);
            (start, first) = (at - 1, Some(way));
        }
    }
    if line.len() > 1 {
        close(start, line.len() - 1);
    }
    runs
}

/// From where to where a wall is whole over a place on the bed, if it is
/// there at all.
type Whole = Option<(f64, f64)>;

/// The windows of a run, laid out on what the wall is high along it
/// (`diamond_windows`).
fn of_run<'a>(
    layers: &[Layer<'_>],
    pieces: &[Piece],
    tines: &[(Vec2, f64, f64)],
    run: &'a Run,
    windows: &mut Vec<Window<'a>>,
) {
    let room = run.long - 2.0 * END_POST;
    if room < NARROWEST - EPSILON {
        return;
    }
    let count = (run.long / STATION).floor() as usize + 1;
    let profile: Vec<(f64, Whole)> = (0..count)
        .map(|index| {
            let along = (index as f64 * STATION).min(run.long);
            let at = placed(plus(run.from, times(run.way, along)));
            let mut whole: Option<(f64, f64, usize)> = None;
            for piece in pieces {
                let there = crate::tree::geometry::contains(&piece.laid.body, at);
                let layer = &layers[piece.layer];
                whole = match whole {
                    None if there => Some((layer.top - layer.height, layer.top, piece.layer)),
                    None => None,
                    Some((bottom, _, last)) if there && piece.layer == last + 1 => {
                        Some((bottom, layer.top, piece.layer))
                    }
                    Some(_) => break,
                };
            }
            (along, whole.map(|(bottom, top, _)| (bottom, top)))
        })
        .collect();
    // As many side by side as fit.
    let mut columns = ((room + WEB) / (WIDEST + WEB) - EPSILON).ceil().max(1.0);
    let mut width = (room + WEB) / columns - WEB;
    if width < NARROWEST - EPSILON && columns > 1.0 {
        columns -= 1.0;
        width = (room + WEB) / columns - WEB;
    }
    let width = width.min(WIDEST);
    let begin = END_POST + 0.5 * (room - (columns * width + (columns - 1.0) * WEB));
    let steep = ROOF.to_radians().tan();
    for column in 0..columns as usize {
        let along = begin + 0.5 * width + column as f64 * (width + WEB);
        // The widest that fits there.
        let mut half = 0.5 * width;
        loop {
            let tall = half * steep;
            if let Some((low, high)) = heights(&profile, along, half, tall) {
                // One over the other, in the middle of the room there is.
                let room = (high - low).max(0.0);
                let step = 2.0 * tall + WEB;
                let stacked = (room / step + EPSILON).floor();
                let first = low + 0.5 * (room - stacked * step);
                for index in 0..=stacked as usize {
                    let window = Window {
                        run,
                        along,
                        height: first + index as f64 * step,
                        half,
                        tall,
                    };
                    if !tines.iter().any(|tine| window.meets(tine)) {
                        windows.push(window);
                    }
                }
                break;
            }
            if half <= 0.5 * NARROWEST + EPSILON {
                break;
            }
            half = (0.85 * half).max(0.5 * NARROWEST);
        }
    }
}

/// From where to where the middle of a window may be: the rails over and
/// under it whole all along it, and so the wall beside it.
fn heights(profile: &[(f64, Whole)], along: f64, half: f64, tall: f64) -> Option<(f64, f64)> {
    let (mut low, mut high) = (f64::MIN, f64::MAX);
    for (at, whole) in profile {
        let off = (at - along).abs();
        if off > half + WEB + EPSILON {
            continue;
        }
        let (bottom, top) = (*whole)?;
        let open = if off < half {
            tall * (1.0 - off / half)
        } else {
            0.0
        };
        low = low.max(bottom + FOOT_RAIL + open);
        high = high.min(top - TIP_RAIL - open);
    }
    (low <= high + EPSILON).then_some((low, high))
}

impl Window<'_> {
    /// Whether it comes near where a tine holds on to the wall: that is
    /// kept whole a post's length to each side, a rail's height over and
    /// under it.
    fn meets(&self, (at, bottom, top): &(Vec2, f64, f64)) -> bool {
        let from = less(*at, self.run.from);
        let way = self.run.way;
        if (from[0] * way[1] - from[1] * way[0]).abs() >= END_POST {
            return false;
        }
        let aside = ((dot(from, way) - self.along).abs() - END_POST).max(0.0);
        let over = ((bottom - self.height).max(self.height - top) - TIP_RAIL).max(0.0);
        aside / self.half + over / self.tall < 1.0 + EPSILON
    }

    /// What it takes out of a layer, `reach` to either side of the wall's
    /// middle: the narrower of what it is wide at the layer's top and at
    /// its bottom, so that nothing bridges over it (`window_cut`).
    fn on(&self, layer: &Layer<'_>, reach: f64) -> Option<ExPolygon> {
        let half_at = |z: f64| self.half * (1.0 - (z - self.height).abs() / self.tall);
        let half = half_at(layer.top - layer.height).min(half_at(layer.top));
        if half <= 0.005 {
            return None;
        }
        let way = self.run.way;
        let aside = times([-way[1], way[0]], reach);
        let at = |along: f64| plus(self.run.from, times(way, along));
        let (from, to) = (at(self.along - half), at(self.along + half));
        let corners = [
            less(from, aside),
            less(to, aside),
            plus(to, aside),
            plus(from, aside),
        ];
        Some(ExPolygon {
            contour: Polygon {
                points: corners.map(placed).to_vec(),
            },
            holes: Vec::new(),
        })
    }
}

/// Cuts windows into a wall sliced whole, and says how many.
pub(super) fn cut(
    layers: &[Layer<'_>],
    settings: &WallSettings,
    wall: &Wall,
    pieces: &mut [Piece],
) -> Result<usize, SupportError> {
    // Where the tines hold on to the wall, and between which heights.
    let tines: Vec<(Vec2, f64, f64)> = (pieces.iter())
        .flat_map(|piece| {
            let layer = &layers[piece.layer];
            (piece.laid.tines.iter())
                .map(|[from, _]| (in_mm(*from), layer.top - layer.height, layer.top))
        })
        .collect();
    let runs = runs(&wall.centre);
    let mut windows = Vec::new();
    for run in &runs {
        of_run(layers, pieces, &tines, run, &mut windows);
    }
    if windows.is_empty() {
        return Ok(0);
    }
    let reach = 0.5 * settings.fin.thickness + super::FOOT_GROWTH + settings.fin.line_width;
    for piece in pieces {
        let body = &mut piece.laid.body;
        let cuts: Vec<ExPolygon> = (windows.iter())
            .filter_map(|window| window.on(&layers[piece.layer], reach))
            .collect();
        if body.is_empty() || cuts.is_empty() {
            continue;
        }
        let taken = edge_clip::intersection(body, &cuts)?;
        if !taken.is_empty() {
            *body = edge_clip::difference(body, &cuts)?;
            piece.laid.cuts = taken;
        }
    }
    Ok(windows.len())
}
