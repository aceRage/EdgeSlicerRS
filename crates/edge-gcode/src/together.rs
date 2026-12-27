//! The regions of a layer that one tool prints one after another, as where
//! a modifier has settings of its own: they are laid island by island, the
//! walls of every region on it first and then the fill of every region
//! (GCode.cpp `process_layer`, the loop over an object's `islands`:
//! `extrude_perimeters` and `extrude_infill` each go through all regions).
//! So no wall is laid against fill that is down, and none of the island's
//! fill has to wait for another island.

use std::ops::Range;

use edge_extrusion::{ExtrusionPath, Role};
use edge_geom::{ExPolygon, Point2};

use crate::{GcodeError, Layer, PrintSettings, Writer, inside, unsupported};

/// Whether `next` is laid right after `layer`, by the same tool, on the same
/// layer and with nothing of its own to do first.
pub(crate) fn goes_on(layer: &Layer<'_>, next: &Layer<'_>) -> bool {
    let same = |a: &[ExPolygon], b: &[ExPolygon]| std::ptr::eq(a.as_ptr(), b.as_ptr());
    next.filament == layer.filament
        && next.ahead == layer.ahead
        && (next.z, next.height, next.slabs) == (layer.z, layer.height, layer.slabs)
        && next.pass == layer.pass
        && same(next.below, layer.below)
        && same(next.shelter, layer.shelter)
        && !layer.outline.is_empty()
        && same(next.outline, layer.outline)
        && next.ram.is_none()
        && next.enter.is_empty()
        && next.before.is_none()
        && next.wipe.is_none()
        && next.tower.is_empty()
        && next.time_tower.is_none()
        && next.visits.is_empty()
        && next.around.is_empty()
        && next.support.is_empty()
}

/// Whether walls of `layer` that are no loops lie in none of its islands, as
/// where a picture has cut the outer walls of all of them into lines: which
/// belong together, and before what fill they go, its outline tells.
pub(crate) fn walls_are_loose(layer: &Layer<'_>, homes: &[usize]) -> bool {
    !layer.outline.is_empty()
        && (layer.paths.iter().zip(homes)).any(|(path, home)| {
            *home == layer.islands.len()
                && matches!(path.role, Role::ExternalPerimeter | Role::Perimeter)
        })
}

/// Whether some of `islands`, a region's own, lie together on one island of
/// the layer, as where paint cuts a part in pieces: the walls of all of them
/// go before the fill of any (`by_region` of an island has all of a region's
/// there).
pub(crate) fn in_pieces(layer: &Layer<'_>, islands: &[usize]) -> bool {
    let count = layer.outline.len();
    if islands.len() < 2 || count == 0 {
        return false;
    }
    let mut met = vec![false; count];
    let mut next = 0;
    islands.iter().any(|island| {
        let loops = &layer.loops[layer.islands[*island].clone()];
        let Some(begins) = loops.iter().find_map(|wall| wall.polygon.points.first()) else {
            return false;
        };
        // Most often they come in the outline's order.
        let place = (next..count)
            .chain(0..next)
            .find(|at| on(&layer.outline[*at], *begins));
        next = place.map_or(next, |place| (place + 1) % count);
        place.is_some_and(|place| std::mem::replace(&mut met[place], true))
    })
}

fn on(island: &ExPolygon, point: Point2) -> bool {
    inside::within(&island.contour, point)
        && !island.holes.iter().any(|hole| inside::within(hole, point))
}

/// One region's entry, as [`Writer::regions_together`] takes it.
pub(crate) struct Entry<'l> {
    pub layer: &'l Layer<'l>,
    /// The island each of its paths lies in, their count for none.
    pub homes: &'l [usize],
    /// The islands of its own to be laid, and which of its paths of no
    /// island are (all for none).
    pub islands: Vec<usize>,
    pub loose: Option<Vec<bool>>,
}

/// What one region lays on one island of the layer.
struct Share<'l> {
    layer: &'l Layer<'l>,
    walls: Vec<Walls<'l>>,
    /// The waves of a bridge, which the walls hold on to.
    waves: Vec<&'l ExtrusionPath>,
    fill: Vec<&'l ExtrusionPath>,
    ironing: Vec<&'l ExtrusionPath>,
}

/// The walls of one of a region's own islands: its loops, and with them the
/// walls that are no loops, those over air and those of thin parts.
#[derive(Default)]
struct Walls<'l> {
    island: Range<usize>,
    over_air: Vec<&'l ExtrusionPath>,
    thin: Vec<&'l ExtrusionPath>,
    held: Option<unsupported::Held>,
}

impl<'l> Share<'l> {
    /// Puts `path` where its kind is laid; `curved` where it is of a curved
    /// top, whose walls stay among their fill.
    fn take(&mut self, path: &'l ExtrusionPath, curved: bool) {
        match path.role {
            Role::OverhangPerimeter | Role::ExternalPerimeter | Role::Perimeter if !curved => {
                if self.walls.is_empty() {
                    self.walls.push(Walls::default());
                }
                if let Some(walls) = self.walls.last_mut() {
                    match path.role {
                        Role::OverhangPerimeter => walls.over_air.push(path),
                        _ => walls.thin.push(path),
                    }
                }
            }
            Role::Ironing => self.ironing.push(path),
            _ if path.waves() => self.waves.push(path),
            _ => self.fill.push(path),
        }
    }

    /// Where its walls run, or its lines where it has none.
    fn points(&self) -> impl Iterator<Item = Point2> {
        let loops = (self.walls.iter()).flat_map(|walls| &self.layer.loops[walls.island.clone()]);
        let lines = (self.fill.iter()).filter(|_| self.walls.is_empty());
        (loops.flat_map(|wall| &wall.polygon.points))
            .chain(lines.flat_map(|path| &path.points))
            .copied()
    }
}

/// The islands found so far by their places in the layer's outline, none
/// for what lies outside it, each with the regions that have something there.
type Found<'l> = Vec<(Option<usize>, Vec<(usize, Share<'l>)>)>;

/// The share of region `at` in the island `place`.
fn share_of<'f, 'l>(
    found: &'f mut Found<'l>,
    place: Option<usize>,
    at: usize,
    layer: &'l Layer<'l>,
) -> &'f mut Share<'l> {
    let island = (found.iter().position(|(own, _)| *own == place)).unwrap_or_else(|| {
        found.push((place, Vec::new()));
        found.len() - 1
    });
    let shares = &mut found[island].1;
    if shares.last().is_none_or(|(own, _)| *own != at) {
        let share = Share {
            layer,
            walls: Vec::new(),
            waves: Vec::new(),
            fill: Vec::new(),
            ironing: Vec::new(),
        };
        shares.push((at, share));
    }
    let last = shares.len() - 1;
    &mut shares[last].1
}

/// Shares `entries` out among the islands of the layer's outline; `curved`
/// says which paths are of a curved top.
fn shared_out<'l>(entries: &[Entry<'l>], curved: impl Fn(&ExtrusionPath) -> bool) -> Found<'l> {
    let mut found = Found::new();
    for (at, entry) in entries.iter().enumerate() {
        let layer = entry.layer;
        let place = |point: Point2| (layer.outline.iter()).position(|own| on(own, point));
        for &island in &entry.islands {
            let loops = &layer.loops[layer.islands[island].clone()];
            let begins = loops.iter().find_map(|wall| wall.polygon.points.first());
            let share = share_of(&mut found, begins.and_then(|at| place(*at)), at, layer);
            share.walls.push(Walls {
                island: layer.islands[island].clone(),
                ..Walls::default()
            });
            for (path, _) in (layer.paths.iter().zip(entry.homes)).filter(|own| *own.1 == island) {
                share.take(path, curved(path));
            }
        }
        let mut last = None;
        for (index, path) in layer.paths.iter().enumerate() {
            let own = entry.homes[index] == layer.islands.len()
                && entry.loose.as_ref().is_none_or(|loose| loose[index]);
            if !own {
                continue;
            }
            // A path laid in turn goes wherever the one before it went.
            if !path.in_turn {
                last = path.points.iter().find_map(|point| place(*point));
            }
            share_of(&mut found, last, at, layer).take(path, curved(path));
        }
    }
    found
}

impl<'a> Writer<'a> {
    /// Lays the regions `entries` island by island, nearest first from the
    /// nozzle.
    pub(crate) fn regions_together(
        &mut self,
        entries: &[Entry<'_>],
        ironing_fan: Option<u8>,
        picture: bool,
    ) -> Result<(), GcodeError> {
        let own = self.settings;
        let mut found = shared_out(entries, |path| self.is_curved(path));
        let mut laid = Ok(());
        while !found.is_empty() && laid.is_ok() {
            let nearest = self.nearest(
                (found.iter())
                    .map(|(_, shares)| shares.iter().flat_map(|(_, share)| share.points())),
            );
            let (_, shares) = found.remove(nearest);
            laid = self.island_of_regions(shares, own, ironing_fan, picture);
            self.settings = own;
        }
        laid
    }

    /// One island: the walls of its regions, their fill, and then the walls
    /// that wait for it. Whose fill goes first has its walls after all
    /// fill, and each is laid by its region's settings over `own`.
    fn island_of_regions(
        &mut self,
        mut shares: Vec<(usize, Share<'_>)>,
        own: &'a PrintSettings,
        ironing_fan: Option<u8>,
        picture: bool,
    ) -> Result<(), GcodeError> {
        let regions = self.regions;
        let enter = |this: &mut Self, layer: &Layer<'_>| {
            this.settings = (layer.region.and_then(|at| regions.get(at))).unwrap_or(own);
            this.rests_on(layer);
        };
        for (_, share) in &shares {
            enter(self, share.layer);
            self.lines(&share.waves, share.layer.shelter)?;
        }
        for (_, share) in &mut shares {
            enter(self, share.layer);
            if !self.fill_first() {
                self.walls_of_region(share)?;
            }
        }
        // A bed-slinger's timelapse picture, as in [`Self::islands`].
        let filled = (shares.iter()).find(|(_, share)| !share.fill.is_empty());
        if let Some((_, share)) = filled.filter(|_| picture && !self.state.pictured) {
            self.pass_picture(share.layer)?;
        }
        for (_, share) in &shares {
            enter(self, share.layer);
            self.lines(&share.fill, share.layer.shelter)?;
        }
        for (_, share) in &shares {
            enter(self, share.layer);
            if self.fill_first() {
                continue;
            }
            let waiting = |walls: &&Walls<'_>| {
                (walls.held.as_ref()).is_some_and(|held| held.any_after_fill())
            };
            for walls in share.walls.iter().filter(waiting) {
                let (layer, held) = (share.layer, walls.held.as_ref());
                self.region_walls(layer);
                self.walls(layer, &walls.island, held, true, &mut Vec::new())?;
            }
        }
        for (_, share) in &mut shares {
            enter(self, share.layer);
            if self.fill_first() {
                self.walls_of_region(share)?;
            }
        }
        for (_, share) in &shares {
            enter(self, share.layer);
            self.ironing(&share.ironing, share.layer.shelter, ironing_fan)?;
        }
        Ok(())
    }

    /// The walls of a region on an island of the layer, those of its own
    /// islands there nearest first.
    fn walls_of_region(&mut self, share: &mut Share<'_>) -> Result<(), GcodeError> {
        let layer = share.layer;
        self.region_walls(layer);
        let mut remaining: Vec<&mut Walls<'_>> = share.walls.iter_mut().collect();
        while !remaining.is_empty() {
            let nearest = self.nearest(remaining.iter().map(|walls| {
                (layer.loops[walls.island.clone()].iter())
                    .flat_map(|wall| &wall.polygon.points)
                    .copied()
            }));
            let walls = remaining.remove(nearest);
            let loops = &layer.loops[walls.island.clone()];
            walls.held = self.held(loops, &walls.thin);
            self.lines(&walls.over_air, layer.shelter)?;
            let held = walls.held.as_ref();
            let Some([first, last]) = self.cut_walls(loops, &walls.thin) else {
                self.walls(layer, &walls.island, held, false, &mut walls.thin)?;
                self.lines(&walls.thin, layer.shelter)?;
                continue;
            };
            self.lines(&first, layer.shelter)?;
            self.walls(layer, &walls.island, held, false, &mut Vec::new())?;
            self.lines(&last, layer.shelter)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::single_range_in_vec_init)]
    use edge_geom::Polygon;

    use crate::WallOrder;
    use crate::tests::{basic, line, print, wall};

    use super::*;

    /// GCode.cpp `process_layer`: on each island of the layer the walls of
    /// both regions and then the fill of both. A U1 block with a modifier of
    /// another wall count has 20 object blocks of 20 layers in both
    /// programs, one a layer; there were 40 here, and the fill of the block
    /// lay before the walls in the modifier.
    #[test]
    fn regions_of_one_tool_are_laid_island_by_island() {
        let square = |x: f64| ExPolygon {
            contour: Polygon {
                points: [(x, 0.0), (x + 20.0, 0.0), (x + 20.0, 10.0), (x, 10.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        let outline = [square(0.0), square(50.0)];
        // The left half of each island is one region's, the right the other's,
        // which has no wall of its own on the second island.
        let one = [wall(1.0, 1.0, 8.0, 0), wall(51.0, 1.0, 8.0, 0)];
        let two = [wall(11.0, 1.0, 8.0, 0)];
        let fill = |x: f64, role| line((x, 3.0), (x + 4.0, 3.0), role);
        let one_fill = [
            fill(3.0, Role::SparseInfill),
            fill(53.0, Role::SparseInfill),
        ];
        let two_fill = [fill(13.0, Role::SolidInfill), fill(63.0, Role::SolidInfill)];
        let first = Layer {
            loops: &one,
            islands: &[0..1, 1..2],
            paths: &one_fill,
            outline: &outline,
            ..Layer::empty(0.2, 0.2)
        };
        let second = Layer {
            loops: &two,
            islands: &[0..1],
            paths: &two_fill,
            region: Some(0),
            ..first
        };
        let laid = |layers: &[Layer<'_>]| -> Vec<(char, bool)> {
            let (text, _) = print(layers, &basic());
            // The layer beneath ended with its fill.
            let mut kind = 'f';
            let mut x = 0.0;
            let mut laid: Vec<(char, bool)> = Vec::new();
            for line in text.lines() {
                if let Some(own) = line.strip_prefix(";TYPE:") {
                    kind = match own {
                        "Sparse infill" => 'a',
                        "Internal solid infill" => 'b',
                        _ => 'w',
                    };
                }
                let mut words = line.split(' ').skip(1);
                if line.starts_with("G1 X") {
                    x = words.next().unwrap()[1..].parse().unwrap();
                }
                let far = x > 40.0;
                let lays = line.starts_with("G1 X") && line.contains(" E");
                if lays && laid.last() != Some(&(kind, far)) {
                    laid.push((kind, far));
                }
            }
            laid
        };
        let by_island = [
            ('w', false),
            ('a', false),
            ('b', false),
            ('w', true),
            ('a', true),
            ('b', true),
        ];
        assert_eq!(laid(&[first, second]), by_island);
        // Without the outline each region is laid by itself.
        let apart = [first, second].map(|layer| Layer {
            outline: &[],
            ..layer
        });
        assert_ne!(laid(&apart), by_island);
    }

    /// The walls a picture cuts into lines go down in the order asked for, with
    /// the loops further in where they belong, and before the fill (GCode.cpp
    /// `process_layer`: "so a layer printed inner-to-outer still is").
    #[test]
    fn walls_a_picture_cuts_keep_the_walls_order() {
        let outline = [ExPolygon {
            contour: wall(0.0, 0.0, 20.0, 0).polygon,
            holes: Vec::new(),
        }];
        let deep = [wall(2.0, 2.0, 16.0, 2)];
        // As the pieces come: after the fill, the outer wall's first, each
        // to be laid the way round its wall goes.
        let piece = |y: f64, role| ExtrusionPath {
            part: ExtrusionPath::KEPT_WAY,
            ..line((y, y), (20.0 - y, y), role)
        };
        let paths = [
            line((4.0, 10.0), (16.0, 10.0), Role::SparseInfill),
            piece(0.5, Role::ExternalPerimeter),
            piece(1.0, Role::Perimeter),
        ];
        let layer = |z: f64| Layer {
            z,
            loops: &deep,
            islands: &[0..1],
            paths: &paths,
            outline: &outline,
            ..Layer::empty(z, 0.2)
        };
        // Loop, outer wall, inner wall and fill by where they run.
        let laid = |order: WallOrder, infill_first: bool| -> String {
            let mut settings = basic();
            settings.wall_order = order;
            settings.infill_first = infill_first;
            let (text, _) = print(&[layer(0.2), layer(0.4)], &settings);
            let mut kinds = String::new();
            // The layer beneath ended with its fill.
            let mut kind = 'f';
            for line in text.split(";LAYER_CHANGE").nth(2).unwrap().lines() {
                match line.strip_prefix(";TYPE:") {
                    Some("Outer wall") => kind = 'o',
                    Some("Inner wall") => kind = 'i',
                    Some(_) => kind = 'f',
                    None => {}
                }
                if !(line.starts_with("G1 X") && line.contains(" E")) || line.contains(" E-") {
                    continue;
                }
                // The loop is 1 mm further in than the inner wall's piece.
                let laid = match kind {
                    'i' if !line.contains(" Y1.000") => 'l',
                    kind => kind,
                };
                if !kinds.ends_with(laid) {
                    kinds.push(laid);
                }
            }
            kinds
        };
        assert_eq!(laid(WallOrder::InnerOuter, false), "liof");
        assert_eq!(laid(WallOrder::OuterInner, false), "oilf");
        assert_eq!(laid(WallOrder::InnerOuterInner, false), "loif");
        assert_eq!(laid(WallOrder::InnerOuter, true), "flio");
    }
}
