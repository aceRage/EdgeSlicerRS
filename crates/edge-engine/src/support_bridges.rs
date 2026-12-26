//! What of a layer carries itself over a gap, so that the supports leave it
//! out: with normal supports every bridge (`bridge_no_support`), with trees
//! those shorter than `max_bridge_length` (SupportMaterial.cpp
//! `SupportMaterialInternal::remove_bridges_from_contacts`, PrintObject.cpp
//! `PrintObject::remove_bridges_from_contacts`).
//!
//! It goes by the walls as they are laid and by the bridges the fill has
//! found, so the supports are made after both.
//!
//! The reference means to hold up the ends of a bridge that rest on nothing
//! as well (`unsupported_bridge_edges`), but what would find them is
//! commented out in LayerRegion.cpp and the list is always empty.

use edge_clip::Join;
use edge_config::Settings;
use edge_extrusion::Role;
use edge_geom::{ExPolygon, Point2, scaled, unscaled};
use edge_infill::{Surface, SurfaceKind};
use edge_perimeter::{Perimeters, WallSettings};
use edge_support::{Style, SupportSettings};
use rayon::prelude::*;

use crate::Failure;
use crate::slabs::OfPlate;

/// Which bridges are left without support.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LeftOut {
    /// All of them, as normal supports do when told to.
    All,
    /// Those shorter than `length`, in mm, as trees do. `line` is how wide
    /// the object's lines are, which trees go by.
    Shorter { length: f64, line: f64 },
}

impl LeftOut {
    /// What the settings ask for; none where all is held up, or only what
    /// is asked for by hand.
    pub fn new(settings: &Settings, support: &SupportSettings) -> Result<Option<Self>, Failure> {
        if !support.enabled || !(support.auto || support.enforced_layers > 0) {
            return Ok(None);
        }
        Ok(match support.style {
            Style::Normal => {
                (settings.flag("bridge_no_support")?.unwrap_or(false)).then_some(Self::All)
            }
            Style::Tree | Style::OlderTree(_) => {
                let length = support.max_bridge_length;
                let line = support.line_width.resolve(support.nozzle_diameter);
                (length > 0.0).then_some(Self::Shorter { length, line })
            }
        })
    }
}

/// What one region of the plate lays, layer by layer.
pub(crate) struct Region<'a> {
    pub walls: &'a [Perimeters],
    pub surfaces: &'a [Vec<Surface>],
    pub settings: &'a WallSettings,
    /// Whether a locked zigzag lays the solid surfaces and bridges as well
    /// (`infill_instead_top_bottom_surfaces`): what it lays over a gap is
    /// no bridge and needs its supports (Fill.cpp `set_outlook_range`).
    pub all_sparse: bool,
}

/// The areas of each layer that are left without support. `outlines` is the
/// whole of every layer, whose lines are `height_of` high.
///
/// The walls of a slab are laid on the last of its layers, and hang over
/// air from whichever of them the part spreads out on, so they are looked
/// at on each.
pub(crate) fn left_out(
    rule: LeftOut,
    regions: &[Region<'_>],
    outlines: &[&[ExPolygon]],
    slabs: &OfPlate,
    height_of: impl Fn(usize) -> f64 + Sync,
) -> Result<Vec<Vec<ExPolygon>>, Failure> {
    let one = |slot: usize, index: usize| -> Result<Vec<(usize, Vec<ExPolygon>)>, String> {
        let region = &regions[slot];
        let walls = |layer: usize, height: f64| {
            let Some(below) = layer.checked_sub(1) else {
                return Ok(Vec::new());
            };
            let walls = &region.walls[index];
            bridging_walls(rule, walls, region.settings, outlines[below], height)
                .map_err(|error| error.to_string())
        };
        let mut found = Vec::new();
        match slabs.at(slot, index) {
            None => found.push((index, walls(index, height_of(index))?)),
            Some(laid) => {
                for slab in &laid.slabs {
                    for layer in slab.bottom..=slab.top {
                        let theirs = walls(layer, slab.height)?;
                        let theirs = edge_clip::intersection(&theirs, &slab.area)
                            .map_err(|error| error.to_string())?;
                        found.push((layer, theirs));
                    }
                }
            }
        }
        let fill = (region.surfaces[index].iter()).filter(|surface| {
            !region.all_sparse
                && surface.kind == SurfaceKind::Bridge
                && surface.angle.is_some()
                && rule.takes(&surface.area)
        });
        found.push((index, fill.map(|surface| surface.area.clone()).collect()));
        Ok(found)
    };
    let found: Vec<_> = (0..regions.len() * outlines.len())
        .into_par_iter()
        .map(|at| one(at / outlines.len(), at % outlines.len()))
        .collect::<Result<_, _>>()?;
    let mut all = vec![Vec::new(); outlines.len()];
    for (layer, areas) in found.into_iter().flatten() {
        all[layer].extend(areas);
    }
    Ok(all
        .into_par_iter()
        .map(|areas| edge_clip::union_ex(&areas).map_err(|error| error.to_string()))
        .collect::<Result<_, _>>()?)
}

impl LeftOut {
    /// Whether a bridge of the fill's is one of them: a short one is less
    /// than the length both ways.
    fn takes(self, area: &ExPolygon) -> bool {
        let Self::Shorter { length, .. } = self else {
            return true;
        };
        let across = |of: fn(&Point2) -> i64| {
            let ends = (area.contour.points.iter()).fold((i64::MAX, i64::MIN), |(low, high), p| {
                (low.min(of(p)), high.max(of(p)))
            });
            unscaled(ends.1 - ends.0)
        };
        across(|p| p.x) < length && across(|p| p.y) < length
    }
}

/// The straight stretches of a layer's walls that go through the air from
/// one place of the layer below to another, as wide as they are laid.
fn bridging_walls(
    rule: LeftOut,
    walls: &Perimeters,
    settings: &WallSettings,
    below: &[ExPolygon],
    height: f64,
) -> Result<Vec<ExPolygon>, Box<dyn std::error::Error + Send + Sync>> {
    let mut lines: Vec<Vec<Point2>> = Vec::with_capacity(walls.loops.len());
    for wall in &walls.loops {
        lines.push(from_a_corner(&wall.polygon.points));
    }
    // Walls that are not loops, down the middle of thin parts and over air.
    for wall in walls.gap_fill.iter().chain(&walls.over_air) {
        if matches!(
            wall.role,
            Role::ExternalPerimeter | Role::Perimeter | Role::OverhangPerimeter
        ) {
            lines.push(wall.points.clone());
        }
    }
    if lines.is_empty() || below.is_empty() {
        return Ok(Vec::new());
    }
    let flows = settings.params(height, false)?;
    let bridge = flows.inner.bridging_sized(
        settings.bridge_flow,
        settings.thick_bridges,
        settings.bridge_line_width,
    )?;
    // How far the layer below is taken to carry, how far a line has to
    // reach onto it, and how much more than half the line it covers: a
    // micrometre with normal supports, ten nanometres with trees.
    let (carries, onto, more) = match rule {
        LeftOut::All => (0.5 * settings.nozzle_diameter, flows.outer.width, 1000.0),
        LeftOut::Shorter { line, .. } => (0.5 * line, line, 10.0),
    };
    let half = 0.5 * bridge.scaled_width().max(bridge.scaled_spacing()) as f64 + more;
    let held = edge_clip::offset(below, scaled(carries), Join::Square)?;
    let mut found = Vec::new();
    for line in edge_clip::lines_outside(&lines, &held)? {
        let Some(line) = reaching(&line, onto) else {
            continue;
        };
        let ends = [line[0], line[line.len() - 1]];
        if let LeftOut::Shorter { length, .. } = rule
            && (line.windows(2))
                .map(|pair| unscaled(pair[1].x - pair[0].x).hypot(unscaled(pair[1].y - pair[0].y)))
                .sum::<f64>()
                > length + 0.00001
        {
            continue;
        }
        if ends
            .iter()
            .all(|end| below.iter().any(|on| holds(on, *end)))
        {
            found.push(line);
        }
    }
    Ok(edge_clip::thicken_by(
        found.iter().map(Vec::as_slice),
        half,
    )?)
}

/// A loop as an open line from its sharpest corner round to it again, so
/// that no straight stretch of it is cut in two. The reference starts
/// wherever the loop does, and says that this may cut a bridge midway.
fn from_a_corner(points: &[Point2]) -> Vec<Point2> {
    let count = points.len();
    let turn = |at: usize| {
        let (a, b, c) = (
            points[(at + count - 1) % count],
            points[at],
            points[(at + 1) % count],
        );
        let (u, v) = (
            ((b.x - a.x) as f64, (b.y - a.y) as f64),
            ((c.x - b.x) as f64, (c.y - b.y) as f64),
        );
        (u.0 * v.1 - u.1 * v.0).atan2(u.0 * v.0 + u.1 * v.1).abs()
    };
    let sharpest = (0..count).max_by(|a, b| turn(*a).total_cmp(&turn(*b)));
    let from = sharpest.unwrap_or(0);
    (points[from..].iter())
        .chain(&points[..from])
        .chain(points.get(from))
        .copied()
        .collect()
}

/// A straight line with a point more at either end, `further` mm out; none
/// if the line turns anywhere (`Polyline::is_straight`, `extend_start`). A
/// point between its ends stays, though it be a nanometre off the straight:
/// tips are set from the corners of what is held up.
fn reaching(line: &[Point2], further: f64) -> Option<Vec<Point2>> {
    let (first, last) = (*line.first()?, *line.last()?);
    let along = ((last.x - first.x) as f64, (last.y - first.y) as f64);
    let length = along.0.hypot(along.1);
    if length <= 0.0 {
        return None;
    }
    let (dx, dy) = (along.0 / length, along.1 / length);
    let straight = line.windows(2).all(|pair| {
        let (x, y) = (
            (pair[1].x - pair[0].x) as f64,
            (pair[1].y - pair[0].y) as f64,
        );
        // Within `EPSILON`, 1e-4 rad.
        (x * dy - y * dx).abs() <= 1e-4 * x.hypot(y)
    });
    if !straight {
        return None;
    }
    let out = scaled(further) as f64;
    let on = |from: Point2, to: Point2| {
        let (x, y) = ((to.x - from.x) as f64, (to.y - from.y) as f64);
        let by = out / x.hypot(y);
        Point2 {
            x: to.x + (x * by) as i64,
            y: to.y + (y * by) as i64,
        }
    };
    let mut longer = vec![on(line[1], first)];
    longer.extend_from_slice(line);
    longer.push(on(line[line.len() - 2], last));
    Some(longer)
}

/// Whether a point lies on the region.
pub(crate) fn holds(region: &ExPolygon, point: Point2) -> bool {
    let mut inside = false;
    for ring in region.rings() {
        let points = &ring.points;
        for (at, a) in points.iter().enumerate() {
            let b = points[(at + 1) % points.len()];
            if (a.y > point.y) != (b.y > point.y) {
                let along = (point.y - a.y) as f64 / (b.y - a.y) as f64;
                inside ^= (point.x as f64) < a.x as f64 + (b.x - a.x) as f64 * along;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_extrusion::{ExtrusionLoop, Flow};
    use edge_geom::Polygon;

    fn ring(points: &[(f64, f64)]) -> Polygon {
        Polygon {
            points: (points.iter())
                .map(|(x, y)| Point2::from_mm(*x, *y))
                .collect(),
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: ring(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]),
            holes: Vec::new(),
        }
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        regions.iter().map(ExPolygon::area_mm2).sum()
    }

    /// One wall of a layer.
    fn wall(points: &[(f64, f64)]) -> Perimeters {
        Perimeters {
            loops: vec![ExtrusionLoop {
                starts: None,
                polygon: ring(points),
                role: Role::ExternalPerimeter,
                is_hole: false,
                depth: 0,
                flow: Flow::new(0.42, 0.2, 0.4).unwrap(),
                widths: Vec::new(),
                clockwise: false,
                circle_compensation: false,
                no_seam_gap: false,
                brick: Default::default(),
            }],
            ..Perimeters::default()
        }
    }

    const TREES: LeftOut = LeftOut::Shorter {
        length: 10.0,
        line: 0.42,
    };

    fn bridging(rule: LeftOut, walls: &Perimeters, below: &[ExPolygon]) -> f64 {
        let settings = WallSettings::default();
        area(&bridging_walls(rule, walls, &settings, below, 0.2).unwrap())
    }

    #[test]
    fn a_wall_straight_from_post_to_post_is_a_bridge() {
        // A wall that starts halfway along its lower side, over a gap 8 mm
        // wide: two stretches of it, whole.
        let beam = wall(&[(9.0, 0.0), (18.0, 0.0), (18.0, 9.0), (0.0, 9.0), (0.0, 0.0)]);
        let posts = |gap: f64| {
            [
                rect(-1.0, -1.0, 5.0, 10.0),
                rect(5.0 + gap, -1.0, 19.0, 10.0),
            ]
        };
        let found = bridging(LeftOut::All, &beam, &posts(8.0));
        assert!(
            (2.0 * 8.0 * 0.4..2.0 * 9.0 * 0.5).contains(&found),
            "{found}"
        );
        assert!(bridging(TREES, &beam, &posts(8.0)) > 6.0);
        // Over 12 mm trees hold it up, normal supports leave it still.
        assert_eq!(bridging(TREES, &beam, &posts(12.0)), 0.0);
        assert!(bridging(LeftOut::All, &beam, &posts(12.0)) > 9.0);
        // With one post alone it ends in the air, or turns there.
        assert_eq!(bridging(LeftOut::All, &beam, &posts(8.0)[..1]), 0.0);
        // Neither is one that bends over the gap.
        let bent = wall(&[
            (0.0, 0.0),
            (9.0, -0.5),
            (18.0, 0.0),
            (18.0, 9.0),
            (0.0, 9.0),
        ]);
        let found = bridging(LeftOut::All, &bent, &posts(8.0));
        assert!((8.0 * 0.4..9.0 * 0.5).contains(&found), "{found}");
    }

    #[test]
    fn what_a_bridge_covers_is_as_wide_as_its_line_and_a_little() {
        let beam = wall(&[(0.0, 0.0), (18.0, 0.0), (18.0, 9.0), (0.0, 9.0)]);
        let posts = [rect(-1.0, -1.0, 5.0, 10.0), rect(13.0, -1.0, 19.0, 10.0)];
        let wide = |rule: LeftOut| {
            let settings = WallSettings::default();
            let found = bridging_walls(rule, &beam, &settings, &posts, 0.2).unwrap();
            let ys = || found[0].contour.points.iter().map(|point| point.y);
            ys().max().unwrap() - ys().min().unwrap()
        };
        // Ten nanometres more on either side with trees, a micrometre with
        // normal supports.
        assert_eq!(wide(LeftOut::All) - wide(TREES), 2 * 990);
    }

    #[test]
    fn a_bridge_keeps_the_points_along_it() {
        // One of them 30 nanometres off the straight, on a line that is
        // drawn out by half a millimetre at either end, cut to whole units.
        let at = |x: i64, y: i64| Point2 { x, y };
        let line = [at(0, 0), at(4_000_000, 30), at(8_000_000, 0)];
        let longer = reaching(&line, 0.5).unwrap();
        assert_eq!(longer.len(), 5);
        assert_eq!(longer[1..4], line);
        assert_eq!((longer[0].x, longer[4].x), (-499_999, 8_499_999));
        let bent = [at(0, 0), at(4_000_000, 3_000), at(8_000_000, 0)];
        assert_eq!(reaching(&bent, 0.5), None);
    }

    #[test]
    fn a_short_bridge_is_short_both_ways() {
        assert!(TREES.takes(&rect(0.0, 0.0, 9.0, 9.9)));
        assert!(!TREES.takes(&rect(0.0, 0.0, 9.0, 10.1)));
        assert!(!TREES.takes(&rect(0.0, 0.0, 10.1, 2.0)));
        assert!(LeftOut::All.takes(&rect(0.0, 0.0, 90.0, 50.0)));
    }
}
