//! The flat body under a curved block: its top taken away where the block
//! goes, and what is then its top made solid (`clip_collection`,
//! `solid_under_curved_block` and `fill_holes_under_curved_block` of the
//! reference's CurvedTops.cpp).

use edge_clip::{ClipError, Join};
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, scaled};
use edge_infill::{Surface, SurfaceKind};
use edge_medial::ThickPolyline;
use edge_perimeter::Perimeters;

use super::plan::length;

/// Shorter pieces of a line that is cut are left out, in mm.
const SHORTEST: f64 = 0.2;

/// Bounds of points, `more` units wider all round.
fn bounds<'a>(points: impl IntoIterator<Item = &'a Point2>, more: i64) -> Option<[i64; 4]> {
    let mut points = points.into_iter();
    let first = points.next()?;
    let start = [first.x, first.y, first.x, first.y];
    let [a, b, c, d] = points.fold(start, |[a, b, c, d], p| {
        [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)]
    });
    Some([a - more, b - more, c + more, d + more])
}

/// Regions with the bounds of all of them, for passing over what is nowhere
/// near.
struct Ground<'a> {
    regions: &'a [ExPolygon],
    bounds: Option<[i64; 4]>,
}

impl<'a> Ground<'a> {
    fn new(regions: &'a [ExPolygon]) -> Self {
        let outlines = regions.iter().flat_map(|region| &region.contour.points);
        Ground {
            regions,
            bounds: bounds(outlines, 0),
        }
    }

    fn near(&self, line: &[Point2], more: i64) -> bool {
        match (self.bounds, bounds(line, more)) {
            (Some(a), Some(b)) => a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3],
            _ => false,
        }
    }

    fn touches(&self, line: &[Point2]) -> Result<bool, ClipError> {
        Ok(
            self.near(line, 0)
                && !edge_clip::clip_lines(&[line.to_vec()], self.regions)?.is_empty(),
        )
    }

    fn left_of(&self, line: &[Point2]) -> Result<Vec<Vec<Point2>>, ClipError> {
        let mut left = edge_clip::lines_outside(&[line.to_vec()], self.regions)?;
        left.retain(|piece| length(piece) >= SHORTEST);
        Ok(left)
    }
}

/// A loop's points round to its first again.
pub(super) fn round(wall: &ExtrusionLoop) -> Vec<Point2> {
    let points = &wall.polygon.points;
    points.iter().chain(points.first()).copied().collect()
}

/// A loop as open lines, of one width each.
fn opened(wall: &ExtrusionLoop) -> Vec<ExtrusionPath> {
    let points = round(wall);
    if wall.widths.is_empty() {
        return vec![ExtrusionPath {
            points,
            role: wall.role,
            flow: wall.flow,
            in_turn: false,
            part: 0,
        }];
    }
    let widths = wall.widths.iter().map(|width| *width as f64);
    let widths: Vec<f64> = widths.collect();
    let next = widths.iter().skip(1).chain(widths.first());
    let line = ThickPolyline {
        points,
        widths: widths
            .iter()
            .zip(next)
            .flat_map(|(a, b)| [*a, *b])
            .collect(),
        open_ends: (false, false),
    };
    edge_medial::varying_width(&line, wall.role, &wall.flow)
}

/// Takes the lines that lie in `ground` away. A loop or a line that does
/// not touch it stays as it is, a loop's seam and all; what is left of one
/// that does is laid as lines of its own, among the fill.
pub(super) fn clear(
    walls: &mut Perimeters,
    fills: &mut Vec<ExtrusionPath>,
    ground: &[ExPolygon],
) -> Result<(), ClipError> {
    let within = Ground::new(ground);
    let mut pieces = Vec::new();
    let mut kept = Vec::with_capacity(walls.loops.len());
    for wall in &walls.loops {
        let cut = within.touches(&round(wall))?;
        kept.push(!cut);
        if cut {
            for path in opened(wall) {
                for points in within.left_of(&path.points)? {
                    let path = path.clone();
                    pieces.push(ExtrusionPath { points, ..path });
                }
            }
        }
    }
    if kept.contains(&false) {
        // Where each loop comes to be in what is left.
        let mut at = vec![0];
        for kept in &kept {
            at.push(at[at.len() - 1] + usize::from(*kept));
        }
        walls.islands = (walls.islands.iter())
            .map(|island| at[island.start]..at[island.end])
            .filter(|island| !island.is_empty())
            .collect();
        let mut own = kept.iter();
        walls.loops.retain(|_| own.next() == Some(&true));
    }
    clear_lines(fills, &within)?;
    fills.splice(0..0, pieces);
    Ok(())
}

fn clear_lines(fills: &mut Vec<ExtrusionPath>, within: &Ground<'_>) -> Result<(), ClipError> {
    let mut left: Vec<ExtrusionPath> = Vec::with_capacity(fills.len());
    // One laid straight after another stays so only while that is there.
    let push = |path: ExtrusionPath, left: &mut Vec<ExtrusionPath>| {
        let follows = left.last().is_some_and(|before| before.part == path.part);
        left.push(ExtrusionPath {
            in_turn: path.in_turn && follows,
            ..path
        });
    };
    for path in std::mem::take(fills) {
        if !within.touches(&path.points)? {
            push(path, &mut left);
            continue;
        }
        let part = path.part
            & !if path.goes_round() {
                ExtrusionPath::ROUND
            } else {
                0
            };
        for points in within.left_of(&path.points)? {
            let path = path.clone();
            push(
                ExtrusionPath {
                    points,
                    part,
                    ..path
                },
                &mut left,
            );
        }
    }
    *fills = left;
    Ok(())
}

/// One region's part of a layer, in what is made solid under a block.
pub(super) struct Part<'a> {
    pub walls: &'a mut Perimeters,
    pub fills: &'a mut Vec<ExtrusionPath>,
    pub surfaces: &'a [Surface],
    pub outline: &'a [ExPolygon],
    /// What its solid fill is laid with on this layer.
    pub solid: Flow,
}

/// Solid fill over `areas`, appended to `fills`; whether there was any.
fn fill(
    fills: &mut Vec<ExtrusionPath>,
    areas: &[ExPolygon],
    flow: Flow,
    layer: usize,
) -> Result<bool, ClipError> {
    let angle = if layer.is_multiple_of(2) {
        45.0f64
    } else {
        135.0
    };
    let middle = super::paths::middle(areas);
    // An area of its own, whose number nothing else on the layer has.
    let part = 1 + (fills.iter().map(ExtrusionPath::area)).max().unwrap_or(0);
    let from = fills.len();
    for area in areas {
        for points in edge_infill::solid_lines(area, &flow, angle.to_radians(), middle)? {
            fills.push(ExtrusionPath {
                points,
                role: Role::SolidInfill,
                flow,
                in_turn: false,
                part,
            });
        }
    }
    Ok(fills.len() > from)
}

/// Makes a layer's `under` solid: its sparse fill there is laid solid, and
/// so is every hole in what covers it, as wide as half a line and more.
/// Whether anything was.
pub(super) fn solid(
    parts: &mut [Part<'_>],
    under: &[ExPolygon],
    layer: usize,
) -> Result<bool, ClipError> {
    let mut made = false;
    for part in parts.iter_mut() {
        let sparse: Vec<ExPolygon> = (part.surfaces.iter())
            .filter(|surface| surface.kind == SurfaceKind::Sparse)
            .map(|surface| surface.area.clone())
            .collect();
        if sparse.is_empty() {
            continue;
        }
        let areas = edge_clip::intersection(under, &sparse)?;
        let areas = edge_clip::opening(&areas, scaled(0.2), Join::MITER)?;
        if areas.is_empty() {
            continue;
        }
        clear_lines(part.fills, &Ground::new(&areas))?;
        made |= fill(part.fills, &areas, part.solid, layer)?;
    }
    let within = Ground::new(under);
    let mut covered = Vec::new();
    for part in parts.iter() {
        let loops = part.walls.loops.iter().flat_map(opened);
        let lines = part
            .fills
            .iter()
            .filter(|path| path.role != Role::SparseInfill);
        for path in loops.chain(lines.cloned()) {
            if path.points.len() < 2 || !within.near(&path.points, scaled(path.flow.width)) {
                continue;
            }
            let half = scaled(0.5 * path.flow.width.max(0.05));
            covered.extend(edge_clip::thicken([path.points.as_slice()], half)?);
        }
    }
    let open = edge_clip::difference(under, &covered)?;
    if open.is_empty() {
        return Ok(made);
    }
    for part in parts.iter_mut() {
        let spacing = part.solid.spacing;
        let holes = edge_clip::intersection(&open, part.outline)?;
        let holes = edge_clip::opening(&holes, scaled(0.25 * spacing), Join::MITER)?;
        if holes.is_empty() {
            continue;
        }
        clear_lines(part.fills, &Ground::new(&holes))?;
        // As much wider that the new lines meet those round them.
        let areas = edge_clip::offset(&holes, scaled(0.5 * spacing), Join::MITER)?;
        let areas = edge_clip::intersection(&areas, part.outline)?;
        made |= fill(part.fills, &areas, part.solid, layer)?;
    }
    Ok(made)
}
