//! Whether the print head meets plastic already laid: the file's moves are
//! followed over a map of how high the plastic stands, with the head's
//! shape round the nozzle's tip (the reference's HeadCollisionCheck.cpp,
//! after the idea of PancakeSlicer's ClearanceVerifier). It says what it
//! finds and changes nothing.

use std::sync::Arc;

use crate::clearance::Head;

/// What a move does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Extrude,
    /// Rubs over the surface on purpose: only the head's body is checked.
    Iron,
    /// Drawn back along a line just laid.
    Wipe,
    Travel,
}

/// A straight move of the file, from where the one before it ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    pub kind: Kind,
    pub to: [f64; 3],
    /// How wide the line is, in mm; 0 where that is not known.
    pub width: f64,
    pub layer: u32,
}

/// What the check allows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Allowed {
    /// Contact no deeper than this is none, in mm: the lines of one layer
    /// touch the nozzle's flat, and contoured ones are uneven by about it.
    pub tolerance: f64,
    /// The curved layers, where there are any.
    pub curved: Option<Curved>,
}

impl Default for Allowed {
    fn default() -> Self {
        Allowed {
            tolerance: 0.1,
            curved: None,
        }
    }
}

/// What is allowed on the layer of the curved ones and after it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curved {
    pub from_layer: u32,
    /// The steepest slope of the surface that is followed, in degrees. The
    /// line beside the one being laid is that surface, not in its way,
    /// where the nozzle is no more than the tolerance over its tip.
    pub slope: f64,
    /// How deep the nozzle, and nothing else of the head, may go through
    /// plastic; 0 where it may not.
    pub nozzle_contact: f64,
}

/// A move that meets plastic.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub layer: u32,
    /// Where the tip is at its deepest.
    pub at: [f64; 3],
    pub depth: f64,
    pub extrudes: bool,
    /// The part of the head: "nozzle", or a box's name.
    pub part: Arc<str>,
}

/// How often one part of the head met plastic.
#[derive(Clone, Debug, PartialEq)]
pub struct PartHits {
    /// "nozzle tip", "nozzle flank", or a box's name.
    pub part: Arc<str>,
    pub moves: usize,
    pub deepest: f64,
}

/// How near a box came to the plastic under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Nearest {
    /// In mm; less than nothing where it was in it.
    pub gap: f64,
    pub part: Arc<str>,
    pub at: [f64; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub moves: usize,
    pub hits: usize,
    pub deepest: f64,
    /// The first [`REPORTED`] of them.
    pub first: Vec<Hit>,
    pub parts: Vec<PartHits>,
    /// Over the curved layers.
    pub nearest: Option<Nearest>,
    /// Moves whose only contact is the nozzle's, no deeper than allowed.
    /// They are not hits.
    pub tolerated: usize,
    pub tolerated_deepest: f64,
}

/// How many hits are told one by one.
pub const REPORTED: usize = 20;
/// The map's cells: their side in mm, how many there are at most, and how
/// many a side go by one maximum.
const CELL: f64 = 0.1;
const CELLS: f64 = 4e6;
const TILE: usize = 16;
const NOTHING: f32 = -1e9;

/// A rectangle of cells, both ends in it.
type Cells = ([usize; 2], [usize; 2]);

/// How high the plastic stands, by cells, and by tiles of them.
struct Map {
    low: [f64; 2],
    cell: f64,
    size: [usize; 2],
    tiles: usize,
    top: Vec<f32>,
    tile_top: Vec<f32>,
    highest: f32,
}

impl Map {
    fn new(low: [f64; 2], high: [f64; 2], cell: f64) -> Self {
        let size = [0, 1].map(|c| (((high[c] - low[c]) / cell).ceil() as usize).max(1));
        let tiles = size.map(|n| n.div_ceil(TILE));
        Map {
            low,
            cell,
            size,
            tiles: tiles[0],
            top: vec![NOTHING; size[0] * size[1]],
            tile_top: vec![NOTHING; tiles[0] * tiles[1]],
            highest: NOTHING,
        }
    }

    fn middle(&self, cell: [usize; 2]) -> [f64; 2] {
        [0, 1].map(|c| self.low[c] + (cell[c] as f64 + 0.5) * self.cell)
    }

    /// The cells of a rectangle in mm that are on the map.
    fn cells(&self, low: [f64; 2], high: [f64; 2]) -> Option<Cells> {
        let at = |c: usize, v: f64| ((v - self.low[c]) / self.cell).floor();
        let last = self.size.map(|n| n as f64 - 1.0);
        let from = [0, 1].map(|c| at(c, low[c]).max(0.0));
        let to = [0, 1].map(|c| at(c, high[c]).min(last[c]));
        (from[0] <= to[0] && from[1] <= to[1])
            .then(|| (from.map(|v| v as usize), to.map(|v| v as usize)))
    }

    /// Whether any plastic in the rectangle can be higher than `over`.
    fn may_reach(&self, (from, to): Cells, over: f32) -> bool {
        (from[1] / TILE..=to[1] / TILE).any(|y| {
            let row = &self.tile_top[y * self.tiles..];
            (row[from[0] / TILE..=to[0] / TILE].iter()).any(|top| *top > over)
        })
    }

    /// Each cell of the rectangle where plastic is higher than `over`.
    fn above(&self, (from, to): Cells, over: f32, mut each: impl FnMut([usize; 2], f32)) {
        for ty in from[1] / TILE..=to[1] / TILE {
            for tx in from[0] / TILE..=to[0] / TILE {
                if self.tile_top[ty * self.tiles + tx] <= over {
                    continue;
                }
                let xs = from[0].max(tx * TILE)..=to[0].min(tx * TILE + TILE - 1);
                for y in from[1].max(ty * TILE)..=to[1].min(ty * TILE + TILE - 1) {
                    for x in xs.clone() {
                        let top = self.top[y * self.size[0] + x];
                        if top > over {
                            each([x, y], top);
                        }
                    }
                }
            }
        }
    }

    /// A line laid from `a` to `b`, so wide to either side.
    fn lay(&mut self, a: [f64; 3], b: [f64; 3], half: f64) {
        let low = [0, 1].map(|c| a[c].min(b[c]) - half);
        let high = [0, 1].map(|c| a[c].max(b[c]) + half);
        let Some((from, to)) = self.cells(low, high) else {
            return;
        };
        let along = [b[0] - a[0], b[1] - a[1]];
        let length = along[0] * along[0] + along[1] * along[1];
        for y in from[1]..=to[1] {
            for x in from[0]..=to[0] {
                let p = self.middle([x, y]);
                let off = [p[0] - a[0], p[1] - a[1]];
                let t = if length > 0.0 {
                    ((off[0] * along[0] + off[1] * along[1]) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let away = [0, 1].map(|c| along[c] * t - off[c]);
                if away[0] * away[0] + away[1] * away[1] > half * half {
                    continue;
                }
                let z = (a[2] + (b[2] - a[2]) * t) as f32;
                let top = &mut self.top[y * self.size[0] + x];
                if z > *top {
                    *top = z;
                    let tile = &mut self.tile_top[y / TILE * self.tiles + x / TILE];
                    *tile = tile.max(z);
                    self.highest = self.highest.max(z);
                }
            }
        }
    }
}

/// What one move met.
struct Met {
    /// How deep each part went: the nozzle's tip, its side, then the boxes.
    parts: Vec<f64>,
    /// How high over the tip the plastic stands that the nozzle met.
    beside: f64,
    /// The deepest: how deep, which part, and where the tip was.
    worst: Option<(f64, usize, [f64; 3])>,
}

impl Met {
    fn meets(&mut self, depth: f64, part: usize, at: [f64; 3]) {
        self.parts[part] = self.parts[part].max(depth);
        if self.worst.is_none_or(|worst| depth > worst.0) {
            self.worst = Some((depth, part, at));
        }
    }
}

struct Check<'a> {
    head: &'a Head,
    map: Map,
    tolerance: f64,
    radius: f64,
    lowest: f64,
}

impl Check<'_> {
    /// Where the head stands in plastic with its tip at `p`; `slope` is the
    /// rise per mm of the surface being followed.
    fn at(&self, p: [f64; 3], nozzle: bool, slope: f64, met: &mut Met) {
        let (map, tolerance) = (&self.map, self.tolerance);
        if nozzle && self.radius > 0.0 {
            let over = (p[2] + tolerance) as f32;
            let low = [p[0] - self.radius, p[1] - self.radius];
            let high = [p[0] + self.radius, p[1] + self.radius];
            let cells = map.cells(low, high);
            if let Some(cells) = cells.filter(|cells| map.may_reach(*cells, over)) {
                map.above(cells, over, |cell, top| {
                    let middle = map.middle(cell);
                    let away = (middle[0] - p[0]).hypot(middle[1] - p[1]);
                    let mut under = self.head.underside(away);
                    if under.is_infinite() {
                        return;
                    }
                    let part = usize::from(under > tolerance);
                    if part == 0 {
                        under = under.max(away * slope);
                    }
                    let depth = f64::from(top) - (p[2] + under);
                    if depth > tolerance {
                        met.meets(depth, part, p);
                        met.beside = met.beside.max(f64::from(top) - p[2]);
                    }
                });
            }
        }
        if f64::from(map.highest) <= p[2] + self.lowest + tolerance {
            return;
        }
        for (index, part) in self.head.parts.iter().enumerate() {
            let bottom = p[2] + part.min[2];
            let over = (bottom + tolerance) as f32;
            let cells = self.under(index, p);
            if let Some(cells) = cells.filter(|cells| map.may_reach(*cells, over)) {
                let mut highest = NOTHING;
                map.above(cells, over, |_, top| highest = highest.max(top));
                if highest > NOTHING {
                    met.meets(f64::from(highest) - bottom, 2 + index, p);
                }
            }
        }
    }

    /// The cells under a box of the head.
    fn under(&self, part: usize, p: [f64; 3]) -> Option<Cells> {
        let part = &self.head.parts[part];
        let mut low = [p[0] + part.min[0], p[1] + part.min[1]];
        let mut high = [p[0] + part.max[0], p[1] + part.max[1]];
        if part.spans_x {
            (low[0], high[0]) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        self.map.cells(low, high)
    }

    /// Whether a box is nearer to the plastic under it than any before.
    fn near(&self, p: [f64; 3], names: &[Arc<str>], nearest: &mut Option<Nearest>) {
        for (index, part) in self.head.parts.iter().enumerate() {
            let bottom = p[2] + part.min[2];
            let over = (nearest.as_ref()).map_or(NOTHING + 1.0, |near| (bottom - near.gap) as f32);
            let cells = self.under(index, p);
            let Some(cells) = cells.filter(|cells| self.map.may_reach(*cells, over)) else {
                continue;
            };
            let mut highest = NOTHING;
            (self.map).above(cells, over, |_, top| highest = highest.max(top));
            let gap = bottom - f64::from(highest);
            if highest > NOTHING && nearest.as_ref().is_none_or(|near| gap < near.gap) {
                *nearest = Some(Nearest {
                    gap,
                    part: names[2 + index].clone(),
                    at: p,
                });
            }
        }
    }
}

/// Follows the moves with the head. None where nothing is laid, or where
/// `cancelled` says to stop.
pub fn check(
    moves: &[Move],
    head: &Head,
    allowed: &Allowed,
    cancelled: &dyn Fn() -> bool,
) -> Option<Report> {
    // Room for all that is laid, and the nozzle round it.
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut from: Option<[f64; 3]> = None;
    for step in moves {
        if matches!(step.kind, Kind::Extrude | Kind::Iron) {
            for end in from.iter().chain([&step.to]) {
                low = [0, 1].map(|c| low[c].min(end[c]));
                high = [0, 1].map(|c| high[c].max(end[c]));
            }
        }
        from = Some(step.to);
    }
    if low[0] > high[0] {
        return None;
    }
    let margin = head.nozzle_radius().max(1.0) + 1.0;
    let (low, high) = (low.map(|v| v - margin), high.map(|v| v + margin));
    let area = (high[0] - low[0]) * (high[1] - low[1]);
    let cell = if area / (CELL * CELL) > CELLS {
        (area / CELLS).sqrt()
    } else {
        CELL
    };
    let mut check = Check {
        head,
        map: Map::new(low, high, cell),
        tolerance: allowed.tolerance,
        radius: head.nozzle_radius(),
        lowest: head.lowest_part(),
    };
    let names: Vec<Arc<str>> = (["nozzle tip", "nozzle flank"].into_iter())
        .chain(head.parts.iter().map(|part| part.name.as_str()))
        .map(Arc::from)
        .collect();
    let mut report = Report {
        parts: (names.iter())
            .map(|part| PartHits {
                part: part.clone(),
                moves: 0,
                deepest: 0.0,
            })
            .collect(),
        ..Report::default()
    };
    let mut met = Met {
        parts: vec![0.0; names.len()],
        beside: 0.0,
        worst: None,
    };
    let mut at = moves.first()?.to;
    for (index, step) in moves.iter().enumerate().skip(1) {
        if index % 4096 == 0 && cancelled() {
            return None;
        }
        let (from, to) = (std::mem::replace(&mut at, step.to), step.to);
        let by = [0, 1, 2].map(|c| to[c] - from[c]);
        if by.iter().map(|d| d * d).sum::<f64>() < 1e-12 {
            continue;
        }
        report.moves += 1;
        let curved = allowed.curved.filter(|c| step.layer >= c.from_layer);
        let lays = matches!(step.kind, Kind::Extrude | Kind::Iron);
        let slope = match curved {
            Some(curved) if lays => curved.slope.min(60.0).to_radians().tan(),
            _ => 0.0,
        };
        let level = by[0].hypot(by[1]);
        let steps = ((level / (2.0 * cell)).ceil()).max(1.0);
        met.parts.fill(0.0);
        (met.beside, met.worst) = (0.0, None);
        for k in 1..=steps as usize {
            let t = k as f64 / steps;
            let p = [0, 1, 2].map(|c| from[c] + by[c] * t);
            check.at(p, step.kind != Kind::Iron, slope, &mut met);
            if curved.is_some() {
                check.near(p, &names, &mut report.nearest);
            }
        }
        for (part, depth) in report.parts.iter_mut().zip(&met.parts) {
            if *depth > 0.0 {
                part.moves += 1;
                part.deepest = part.deepest.max(*depth);
            }
        }
        if let Some((depth, part, tip)) = met.worst {
            // The nozzle may touch plastic that stands no higher over its
            // tip than is allowed, where it lays a line, follows one back,
            // or comes down on it; never on its way over the part.
            let nozzle = met.parts[0].max(met.parts[1]);
            let most = curved.map_or(0.0, |curved| curved.nozzle_contact);
            let close = lays || step.kind == Kind::Wipe || level < 1e-3;
            let only = met.parts[2..].iter().all(|depth| *depth <= 0.0);
            if most > 0.0 && close && only && nozzle <= most && met.beside <= most {
                report.tolerated += 1;
                report.tolerated_deepest = report.tolerated_deepest.max(nozzle);
            } else {
                report.hits += 1;
                report.deepest = report.deepest.max(depth);
                if report.first.len() < REPORTED {
                    report.first.push(Hit {
                        layer: step.layer,
                        at: tip,
                        depth,
                        extrudes: lays,
                        part: if part < 2 {
                            Arc::from("nozzle")
                        } else {
                            names[part].clone()
                        },
                    });
                }
            }
        }
        if lays {
            let width = if step.width > 0.0 { step.width } else { 0.4 };
            check.map.lay(from, to, width / 2.0);
        }
    }
    Some(report)
}

#[cfg(test)]
#[path = "collision_tests.rs"]
mod tests;
