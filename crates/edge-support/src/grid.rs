//! The grid normal supports stand on: every square of it that what is held
//! up reaches into is taken whole, as far as the part lets it. A port of
//! the reference's `SupportGridPattern` (SupportMaterial.cpp), and of what
//! that has the Anti-Grain Geometry library do: a square is made of pixels
//! about a line wide, and one counts that a region touches by as little as a
//! 256th of its width.

use edge_clip::Join;
use edge_extrusion::Flow;
use edge_geom::{ExPolygon, Point2, Polygon};

use crate::{SupportError, SupportSettings};

/// How far a sample lies within what it stands for, in scaled units
/// (`island_samples`).
const SAMPLE_INSET: i64 = 20;
/// How many samples are taken of a piece at most.
const SAMPLES: usize = 4;
/// A pixel's width in the units its cover is counted in
/// (`poly_subpixel_scale`), and the shift that comes to.
const SUBPIXELS: i64 = 256;
const SHIFT: u32 = 8;

/// The grid a support's areas are squared off to.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Grid {
    /// How wide its squares are; they lie through the part's middle.
    cell: i64,
    /// How wide a pixel is, and how many are in a square each way.
    pixel: f64,
    across: usize,
    /// How far the grid is turned, in degrees.
    turn: f64,
    /// How far beyond its squares an area is drawn, so that lines on the
    /// grid fall inside it (`expansion_to_slice`).
    reach: i64,
}

/// An area squared off (`extract_support`).
#[derive(Clone, Debug, Default)]
pub(crate) struct Squared {
    /// What is filled with lines: half a line past the squares.
    pub laid: Vec<ExPolygon>,
    /// What goes on down: a hair within them, so that squared off again it
    /// is the same (`expansion_to_propagate`).
    pub kept: Vec<ExPolygon>,
}

/// How far within its squares what goes on down stays, in scaled units.
const KEPT: i64 = -3;

impl Grid {
    /// Of supports whose lines are `flow` (`SupportGridParams`).
    pub fn new(settings: &SupportSettings, flow: &Flow) -> Self {
        // Cut off, not rounded, as the reference's.
        let whole = |mm: f64| (mm * 1e6) as i64;
        let line = whole(flow.spacing);
        let cell = whole(flow.spacing + settings.base_spacing).max(1);
        let across = (cell / (line + 100)).clamp(1, 8);
        Self {
            cell,
            pixel: ((line + 21) as f64).max(cell as f64 / across as f64),
            across: across as usize,
            turn: settings.angle.rem_euclid(90.0),
            reach: flow.scaled_spacing() / 2 + 5,
        }
    }

    /// `area` squared off, kept off `part`. With `closed`, a gap a pixel
    /// wide between two that count does as well (`fill_holes`).
    pub fn square(
        &self,
        area: &[ExPolygon],
        part: &[ExPolygon],
        closed: bool,
    ) -> Result<Squared, SupportError> {
        // A grid turned by a right angle is the same grid.
        if self.turn == 0.0 {
            return self.level(area, part, closed);
        }
        let Squared { laid, kept } =
            self.level(&turned(area, -self.turn), &turned(part, -self.turn), closed)?;
        Ok(Squared {
            laid: edge_clip::union_ex(&turned(&laid, self.turn))?,
            kept: edge_clip::union_ex(&turned(&kept, self.turn))?,
        })
    }

    fn level(
        &self,
        area: &[ExPolygon],
        part: &[ExPolygon],
        closed: bool,
    ) -> Result<Squared, SupportError> {
        let Some(mut pixels) = Pixels::new(self, area) else {
            return Ok(Squared::default());
        };
        pixels.set = pixels.cover(area);
        let kept_off = match part.is_empty() {
            true => vec![false; pixels.set.len()],
            false => pixels.within(&pixels.cover(part)),
        };
        pixels.fill_squares(&kept_off, self.across);
        if closed {
            pixels.close_gaps();
        }
        let outlines = pixels.outlines();
        let extract = |by: i64| -> Result<Vec<ExPolygon>, SupportError> {
            let outlines = pixels.placed(&outlines, by);
            let islands = edge_clip::difference(&edge_clip::union(&outlines)?, part)?;
            // Only those that hold some of `area`: a square the part cuts in
            // two keeps the side that was reached into.
            let samples = samples(&if by > 0 {
                area.to_vec()
            } else {
                edge_clip::intersection(area, &islands)?
            })?;
            Ok((islands.into_iter())
                .filter(|island| holds_any(island, &samples))
                .collect())
        };
        Ok(Squared {
            laid: extract(self.reach)?,
            kept: extract(KEPT)?,
        })
    }
}

/// The pixels round an area, those at its rim never set.
struct Pixels {
    width: usize,
    height: usize,
    pixel: f64,
    corner: Point2,
    set: Vec<bool>,
}

impl Pixels {
    fn new(grid: &Grid, area: &[ExPolygon]) -> Option<Self> {
        let [min_x, min_y, max_x, max_y] = (area.iter().map(crate::bounds))
            .reduce(|[a, b, c, d], [e, f, g, h]| [a.min(e), b.min(f), c.max(g), d.max(h)])?;
        let border = grid.pixel.round() as i64;
        let low = |at: i64| (at - 20).div_euclid(grid.cell) * grid.cell - border;
        let corner = Point2 {
            x: low(min_x),
            y: low(min_y),
        };
        let count = |from: i64, to: i64| {
            let raw = ((to + 20 + border - from) as f64 / grid.pixel).ceil() as usize;
            raw.saturating_sub(2).div_ceil(grid.across) * grid.across + 2
        };
        Some(Self {
            width: count(corner.x, max_x),
            height: count(corner.y, max_y),
            pixel: grid.pixel,
            corner,
            set: Vec::new(),
        })
    }

    /// The pixels `regions` touch (`rasterize_polygons`).
    fn cover(&self, regions: &[ExPolygon]) -> Vec<bool> {
        let mut cells = Cells {
            width: self.width as i64,
            height: self.height as i64,
            // A column more for what lies left of all.
            cells: vec![(0, 0); (self.width + 1) * self.height],
        };
        let fine = |at: i64, from: i64| {
            ((at - from) as f64 / self.pixel * SUBPIXELS as f64).round() as i64
        };
        for ring in regions.iter().flat_map(ExPolygon::rings) {
            let points =
                (ring.points.iter()).map(|p| (fine(p.x, self.corner.x), fine(p.y, self.corner.y)));
            let Some(mut from) = points.clone().next_back() else {
                continue;
            };
            for to in points {
                cells.line(from, to);
                from = to;
            }
        }
        let mut set = Vec::with_capacity(self.width * self.height);
        for row in cells.cells.chunks(self.width + 1) {
            let mut cover = row[0].0;
            for &(own, area) in &row[1..] {
                cover += own;
                // `calculate_alpha`: material counts as less than nothing,
                // and is rounded away from it.
                set.push((((cover << (SHIFT + 1)) - area) >> (SHIFT + 1)) != 0);
            }
        }
        set
    }

    /// Of the pixels `set`, those with all eight round them set as well
    /// (`dilate_trimming_region`).
    fn within(&self, set: &[bool]) -> Vec<bool> {
        let mut within = vec![false; set.len()];
        for row in 1..self.height.saturating_sub(1) {
            for column in 1..self.width.saturating_sub(1) {
                let at = row * self.width + column;
                within[at] = [at - self.width, at, at + self.width]
                    .iter()
                    .all(|&middle| set[middle - 1] && set[middle] && set[middle + 1]);
            }
        }
        within
    }

    /// Fills each square one pixel of which is set, up to the pixels `off`
    /// (`seed_fill_block`): one sweep there and one back, as far as they
    /// get.
    fn fill_squares(&mut self, off: &[bool], across: usize) {
        if across == 1 {
            return;
        }
        let stride = self.width;
        for block_row in 0..(self.height - 2) / across {
            for block in 0..(self.width - 2) / across {
                let first = block * across + 1 + (block_row * across + 1) * stride;
                let row = |row: usize| first + row * stride..first + row * stride + across;
                if !(0..across).any(|at| self.set[row(at)].contains(&true)) {
                    continue;
                }
                if !(0..across).any(|at| off[row(at)].contains(&true)) {
                    (0..across).for_each(|at| self.set[row(at)].fill(true));
                    continue;
                }
                let mut step = |to: usize, from: usize| {
                    if self.set[from] && !off[to] && !off[from] {
                        self.set[to] = true;
                    }
                };
                let along = |row: usize, step: &mut dyn FnMut(usize, usize)| {
                    let start = first + row * stride;
                    (start + 1..start + across).for_each(|at| step(at, at - 1));
                    (start..start + across - 1)
                        .rev()
                        .for_each(|at| step(at, at + 1));
                };
                for at in 0..across {
                    if at > 0 {
                        row(at).for_each(|to| step(to, to - stride));
                    }
                    along(at, &mut step);
                }
                for at in (0..across - 1).rev() {
                    row(at).for_each(|to| step(to, to + stride));
                    along(at, &mut step);
                }
            }
        }
    }

    /// Sets each pixel between two that are, side by side or one over the
    /// other (`contours_simplified`, `fill_holes`).
    fn close_gaps(&mut self) {
        let before = self.set.clone();
        for row in 1..self.height - 1 {
            for column in 1..self.width - 1 {
                let at = row * self.width + column;
                self.set[at] |= (before[at - 1] && before[at + 1])
                    || (before[at - self.width] && before[at + self.width]);
            }
        }
    }

    /// The outlines of what is set, corners of pixels one after the other;
    /// pixels that only touch at a corner are in one (`contours_simplified`).
    fn outlines(&self) -> Vec<Vec<(i64, i64)>> {
        let stride = self.width + 1;
        // Each edge from corner to corner, and those that leave a corner,
        // two at most.
        let mut edges: Vec<(usize, usize)> = Vec::new();
        let mut leaving = vec![[usize::MAX; 2]; stride * (self.height + 1)];
        let mut add = |from: usize, to: usize| {
            let own = &mut leaving[from];
            own[usize::from(own[0] != usize::MAX)] = edges.len();
            edges.push((from, to));
        };
        for row in 1..self.height {
            for column in 1..self.width {
                let at = row * self.width + column;
                let (left, under, own) =
                    (self.set[at - 1], self.set[at - self.width], self.set[at]);
                let corner = row * stride + column;
                match (left, own) {
                    (true, false) => add(corner + stride, corner),
                    (false, true) => add(corner, corner + stride),
                    _ => {}
                }
                match (under, own) {
                    (true, false) => add(corner, corner + 1),
                    (false, true) => add(corner + 1, corner),
                    _ => {}
                }
            }
        }
        let place = |corner: usize| ((corner % stride) as i64, (corner / stride) as i64);
        let along = |(from, to): (usize, usize)| {
            let ((x0, y0), (x1, y1)) = (place(from), place(to));
            (x1 - x0, y1 - y0)
        };
        let mut done = vec![false; edges.len()];
        let mut outlines = Vec::new();
        for first in 0..edges.len() {
            if done[first] {
                continue;
            }
            let mut outline = vec![place(edges[first].1)];
            let mut current = first;
            done[first] = true;
            loop {
                let next = leaving[edges[current].1];
                if next.contains(&first) {
                    break;
                }
                let (x, y) = along(edges[current]);
                // Where two pixels touch at a corner, on to the other one.
                let next = (next.into_iter())
                    .filter(|&next| next != usize::MAX && !done[next])
                    .max_by_key(|&next| {
                        let (to_x, to_y) = along(edges[next]);
                        x * to_y - to_x * y > 0
                    });
                let Some(next) = next else {
                    break;
                };
                done[next] = true;
                outline.push(place(edges[next].1));
                current = next;
            }
            outlines.push(outline);
        }
        outlines
    }

    /// The outlines where they lie on the plane, `by` outward.
    fn placed(&self, outlines: &[Vec<(i64, i64)>], by: i64) -> Vec<Polygon> {
        let place = |(x, y): (i64, i64)| Point2 {
            x: (x as f64 * self.pixel) as i64 + self.corner.x,
            y: (y as f64 * self.pixel) as i64 + self.corner.y,
        };
        (outlines.iter())
            .map(|outline| {
                let count = outline.len();
                let points = (0..count)
                    .filter_map(|at| {
                        let before = outline[(at + count - 1) % count];
                        let after = outline[(at + 1) % count];
                        let (x, y) = (after.0 - before.0, after.1 - before.1);
                        // Only its corners.
                        (x != 0 && y != 0).then(|| {
                            let p = place(outline[at]);
                            Point2 {
                                x: p.x + if y > 0 { -by } else { by },
                                y: p.y + if x < 0 { -by } else { by },
                            }
                        })
                    })
                    .collect();
                Polygon { points }
            })
            .collect()
    }
}

/// How much of each pixel some outlines cover, as Anti-Grain Geometry adds
/// it up (`rasterizer_cells_aa`): for each pixel, how far edges climb in it,
/// and twice the area between them and its left side.
struct Cells {
    width: i64,
    height: i64,
    cells: Vec<(i64, i64)>,
}

impl Cells {
    fn add(&mut self, x: i64, y: i64, climb: i64, area: i64) {
        if climb == 0 && area == 0 || y < 0 || y >= self.height || x >= self.width {
            return;
        }
        let cell = &mut self.cells[(y * (self.width + 1) + (x + 1).max(0)) as usize];
        cell.0 += climb;
        cell.1 += area;
    }

    /// An edge, in 256ths of a pixel (`line`).
    fn line(&mut self, (x1, y1): (i64, i64), (x2, y2): (i64, i64)) {
        let (row1, row2) = (y1 >> SHIFT, y2 >> SHIFT);
        let (in1, in2) = (y1 & (SUBPIXELS - 1), y2 & (SUBPIXELS - 1));
        if row1 == row2 {
            self.stretch(row1, x1, in1, x2, in2);
            return;
        }
        let (dx, dy) = (x2 - x1, (y2 - y1).abs());
        let up = y2 > y1;
        let (last, step) = if up { (SUBPIXELS, 1) } else { (0, -1) };
        let first = (if up { SUBPIXELS - in1 } else { in1 }) * dx;
        let (mut by, mut over) = (first.div_euclid(dy), first.rem_euclid(dy));
        let mut from = x1 + by;
        self.stretch(row1, x1, in1, from, last);
        let mut row = row1 + step;
        let (lift, rest) = (
            (SUBPIXELS * dx).div_euclid(dy),
            (SUBPIXELS * dx).rem_euclid(dy),
        );
        over -= dy;
        while row != row2 {
            by = lift;
            over += rest;
            if over >= 0 {
                over -= dy;
                by += 1;
            }
            self.stretch(row, from, SUBPIXELS - last, from + by, last);
            from += by;
            row += step;
        }
        self.stretch(row2, from, SUBPIXELS - last, x2, in2);
    }

    /// The part of an edge within a row (`render_hline`).
    fn stretch(&mut self, row: i64, x1: i64, y1: i64, x2: i64, y2: i64) {
        if y1 == y2 {
            return;
        }
        let (column1, column2) = (x1 >> SHIFT, x2 >> SHIFT);
        let (in1, in2) = (x1 & (SUBPIXELS - 1), x2 & (SUBPIXELS - 1));
        let climb = y2 - y1;
        if column1 == column2 {
            self.add(column1, row, climb, (in1 + in2) * climb);
            return;
        }
        let dx = (x2 - x1).abs();
        let right = x2 > x1;
        let (last, step) = if right { (SUBPIXELS, 1) } else { (0, -1) };
        let first = (if right { SUBPIXELS - in1 } else { in1 }) * climb;
        let (mut by, mut over) = (first.div_euclid(dx), first.rem_euclid(dx));
        self.add(column1, row, by, (in1 + last) * by);
        let mut column = column1 + step;
        let mut y = y1 + by;
        if column != column2 {
            let through = SUBPIXELS * (y2 - y + by);
            let (lift, rest) = (through.div_euclid(dx), through.rem_euclid(dx));
            over -= dx;
            while column != column2 {
                by = lift;
                over += rest;
                if over >= 0 {
                    over -= dx;
                    by += 1;
                }
                self.add(column, row, by, SUBPIXELS * by);
                y += by;
                column += step;
            }
        }
        let by = y2 - y;
        self.add(column2, row, by, (in2 + SUBPIXELS - last) * by);
    }
}

/// Points a hair within each piece of `area` (`island_samples`).
fn samples(area: &[ExPolygon]) -> Result<Vec<Point2>, SupportError> {
    let within = edge_clip::offset(area, -SAMPLE_INSET, Join::MITER)?;
    let mut samples: Vec<Point2> = (within.iter())
        .flat_map(|piece| {
            let points = &piece.contour.points;
            let step = (points.len() / SAMPLES).max(1);
            points.iter().copied().step_by(step)
        })
        .collect();
    samples.sort_unstable_by_key(|p| (p.x, p.y));
    Ok(samples)
}

/// Whether `island` has one of the samples within, which are sorted.
fn holds_any(island: &ExPolygon, samples: &[Point2]) -> bool {
    let [min_x, min_y, max_x, max_y] = crate::bounds(island);
    let from = samples.partition_point(|p| p.x < min_x);
    (samples[from..].iter())
        .take_while(|p| p.x <= max_x)
        .filter(|p| p.y >= min_y && p.y <= max_y)
        .any(|p| {
            let mut inside = false;
            for ring in island.rings() {
                let mut before = ring.points.last();
                for at in &ring.points {
                    let Some(from) = before.replace(at) else {
                        continue;
                    };
                    if (at.y > p.y) != (from.y > p.y) {
                        let along = (p.y - at.y) as f64 / (from.y - at.y) as f64;
                        inside ^= (p.x as f64) < at.x as f64 + (from.x - at.x) as f64 * along;
                    }
                }
            }
            inside
        })
}

fn turned(regions: &[ExPolygon], degrees: f64) -> Vec<ExPolygon> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let ring = |ring: &Polygon| Polygon {
        points: (ring.points.iter())
            .map(|p| {
                let (x, y) = (p.x as f64, p.y as f64);
                Point2 {
                    x: (x * cos - y * sin).round() as i64,
                    y: (x * sin + y * cos).round() as i64,
                }
            })
            .collect(),
    };
    (regions.iter())
        .map(|region| ExPolygon {
            contour: ring(&region.contour),
            holes: region.holes.iter().map(ring).collect(),
        })
        .collect()
}
