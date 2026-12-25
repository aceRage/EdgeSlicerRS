//! The edges of some rings sorted into square cells, so that those near
//! a point or along a line are found without looking at all of them.
//!
//! It stands in for the reference's `EdgeGrid`. An edge is listed in
//! every cell it passes through and, to be on the safe side of rounding,
//! in some it only passes close to; what a query gives back is every
//! edge that could matter and some that do not, each once and always in
//! the same order, for the caller to test.

use std::borrow::Borrow;

use crate::{Coord, Point2, Polygon};

/// The edges of some rings by the square cell they lie in.
pub struct Grid {
    min: Point2,
    cell: Coord,
    cols: i64,
    rows: i64,
    /// Where each cell's edges start in `items`, and one past the last.
    starts: Vec<u32>,
    /// Indices into `edges`, cell by cell.
    items: Vec<u32>,
    /// (ring, index of the edge's first point).
    edges: Vec<(u32, u32)>,
}

impl Grid {
    /// No more cells than this, however small the cell asked for: larger
    /// cells find the same edges, only more slowly.
    const MOST_CELLS: i64 = 1 << 22;

    /// Of `rings`, whose places in the list are what an edge is known by.
    pub fn new<R: Borrow<Polygon>>(rings: &[R], cell: Coord) -> Self {
        let all = || rings.iter().flat_map(|ring| ring.borrow().points.iter());
        let low = |axis: fn(&Point2) -> Coord| all().map(axis).min().unwrap_or(0) - 1;
        let high = |axis: fn(&Point2) -> Coord| all().map(axis).max().unwrap_or(0) + 1;
        let min = Point2 {
            x: low(|p| p.x),
            y: low(|p| p.y),
        };
        let (width, height) = (high(|p| p.x) - min.x, high(|p| p.y) - min.y);
        let mut cell = cell.max(1);
        while (width / cell + 1).saturating_mul(height / cell + 1) > Self::MOST_CELLS {
            cell = cell.saturating_mul(2);
        }
        let mut grid = Grid {
            min,
            cell,
            cols: width / cell + 1,
            rows: height / cell + 1,
            starts: Vec::new(),
            items: Vec::new(),
            edges: Vec::new(),
        };
        // (cell, edge), in the order found, then sorted by cell.
        let mut listed: Vec<(u32, u32)> = Vec::new();
        for (ring, polygon) in rings.iter().enumerate() {
            let points = &polygon.borrow().points;
            for (index, &a) in points.iter().enumerate() {
                let b = points[(index + 1) % points.len()];
                let edge = grid.edges.len() as u32;
                grid.edges.push((ring as u32, index as u32));
                grid.cells_along(a, b, |cell| {
                    listed.push((cell as u32, edge));
                    false
                });
            }
        }
        listed.sort_unstable();
        let mut starts = vec![0u32; (grid.cols * grid.rows) as usize + 1];
        for &(cell, _) in &listed {
            starts[cell as usize + 1] += 1;
        }
        for index in 1..starts.len() {
            starts[index] += starts[index - 1];
        }
        grid.starts = starts;
        grid.items = listed.into_iter().map(|(_, edge)| edge).collect();
        grid
    }

    /// [`Grid::new`] with cells of about the size that leaves one edge in
    /// each, but none smaller than `least`.
    pub fn even<R: Borrow<Polygon>>(rings: &[R], least: Coord) -> Self {
        let all = || rings.iter().flat_map(|ring| ring.borrow().points.iter());
        let span = |axis: fn(&Point2) -> Coord| {
            let (low, high) = (all().map(axis).min(), all().map(axis).max());
            (high.unwrap_or(0) - low.unwrap_or(0)) as f64
        };
        let area = span(|p| p.x) * span(|p| p.y);
        let each = (area / all().count().max(1) as f64).sqrt();
        Self::new(rings, least.max(each as Coord))
    }

    fn row(&self, y: Coord) -> i64 {
        (y - self.min.y)
            .div_euclid(self.cell)
            .clamp(0, self.rows - 1)
    }

    fn col(&self, x: Coord) -> i64 {
        (x - self.min.x)
            .div_euclid(self.cell)
            .clamp(0, self.cols - 1)
    }

    /// Every cell the segment from `a` to `b` passes through, row by row
    /// from `a`'s to `b`'s, with a unit to spare either side. Cells
    /// beyond the grid's edge are counted as the ones on it. Stops, and
    /// says so, as soon as `visit` says it has seen enough.
    fn cells_along(&self, a: Point2, b: Point2, mut visit: impl FnMut(usize) -> bool) -> bool {
        let (first, last) = (self.row(a.y), self.row(b.y));
        let mut row = first;
        loop {
            // The stretch of the segment within this row of cells.
            let (x0, x1) = if a.y == b.y {
                (a.x as f64, b.x as f64)
            } else {
                let x_at = |y: Coord| {
                    let t = ((y - a.y) as f64 / (b.y - a.y) as f64).clamp(0.0, 1.0);
                    a.x as f64 + t * (b.x - a.x) as f64
                };
                (
                    x_at(self.min.y + row * self.cell),
                    x_at(self.min.y + (row + 1) * self.cell),
                )
            };
            let col = |x: f64| self.col(x as Coord);
            for col in col(x0.min(x1) - 2.0)..=col(x0.max(x1) + 2.0) {
                if visit((row * self.cols + col) as usize) {
                    return true;
                }
            }
            if row == last {
                return false;
            }
            row += if last > first { 1 } else { -1 };
        }
    }

    fn cell(&self, cell: usize) -> impl Iterator<Item = (usize, usize)> + '_ {
        let range = self.starts[cell] as usize..self.starts[cell + 1] as usize;
        self.items[range].iter().map(|&edge| {
            let (ring, index) = self.edges[edge as usize];
            (ring as usize, index as usize)
        })
    }

    fn collect(&self, cell: usize, found: &mut Vec<u32>) {
        let range = self.starts[cell] as usize..self.starts[cell + 1] as usize;
        found.extend_from_slice(&self.items[range]);
    }

    fn listed(&self, mut found: Vec<u32>) -> impl Iterator<Item = (usize, usize)> + '_ {
        found.sort_unstable();
        found.dedup();
        found.into_iter().map(|edge| {
            let (ring, index) = self.edges[edge as usize];
            (ring as usize, index as usize)
        })
    }

    /// The edges in the cells the segment from `a` to `b` passes
    /// through, as (ring, edge).
    pub fn along(&self, a: Point2, b: Point2) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut found = Vec::new();
        self.cells_along(a, b, |cell| {
            self.collect(cell, &mut found);
            false
        });
        self.listed(found)
    }

    /// Whether `hit` says yes to any edge in the cells the segment from
    /// `a` to `b` passes through, asked in the order the segment comes
    /// to them and no further than the first yes. An edge that lies in
    /// several cells may be asked about more than once.
    pub fn any_along(
        &self,
        a: Point2,
        b: Point2,
        mut hit: impl FnMut(usize, usize) -> bool,
    ) -> bool {
        self.cells_along(a, b, |cell| {
            self.cell(cell).any(|(ring, edge)| hit(ring, edge))
        })
    }

    /// Shows `visit` the edges in the cells the square of `radius` about
    /// `point` touches. An edge that lies in several of them is shown
    /// more than once.
    pub fn each_near(&self, point: Point2, radius: Coord, mut visit: impl FnMut(usize, usize)) {
        for row in self.row(point.y - radius)..=self.row(point.y + radius) {
            for col in self.col(point.x - radius)..=self.col(point.x + radius) {
                for (ring, edge) in self.cell((row * self.cols + col) as usize) {
                    visit(ring, edge);
                }
            }
        }
    }

    /// The edges in the cells the square of `radius` about `point` touches.
    pub fn near(&self, point: Point2, radius: Coord) -> impl Iterator<Item = (usize, usize)> + '_ {
        let mut found = Vec::new();
        for row in self.row(point.y - radius)..=self.row(point.y + radius) {
            for col in self.col(point.x - radius)..=self.col(point.x + radius) {
                self.collect((row * self.cols + col) as usize, &mut found);
            }
        }
        self.listed(found)
    }

    /// Shows `visit` the edges in the cells from `point` to the grid's
    /// edge in the direction of +x, all that a ray that way could cross,
    /// each with whether this is the showing to count it at: an edge
    /// lies in several cells, and is counted in the one that holds
    /// `x_of` of it, which is asked for where the edge crosses the ray.
    /// One that crosses behind the point is counted in the point's own
    /// cell if it is there at all, so that rounding in `x_of` can leave
    /// out none that crosses ahead by a hair.
    pub fn each_rightward(
        &self,
        point: Point2,
        x_of: impl Fn(usize, usize) -> Coord,
        mut visit: impl FnMut(usize, usize, bool),
    ) {
        // A point above or below every edge is beside none of them.
        if !(self.min.y..self.min.y + self.rows * self.cell).contains(&point.y) {
            return;
        }
        let row = self.row(point.y);
        let first = self.col(point.x);
        for col in first..self.cols {
            for (ring, edge) in self.cell((row * self.cols + col) as usize) {
                let at = self.col(x_of(ring, edge));
                visit(ring, edge, at == col || (col == first && at < first));
            }
        }
    }

    /// The edges that come within `radius` of the segment from `a` to `b`,
    /// and some further off, put in `found` in place of what it holds.
    pub fn beside(&self, a: Point2, b: Point2, radius: Coord, found: &mut Vec<(usize, usize)>) {
        found.clear();
        let mut listed = Vec::new();
        let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
        for row in self.row(a.y - radius)..=self.row(b.y + radius) {
            // The stretch of the segment that this row of cells, grown by
            // `radius`, holds.
            let low = self.min.y + row * self.cell - radius;
            let high = low + self.cell + 2 * radius;
            let x_at = |y: Coord| {
                let along = ((y - a.y) as f64 / (b.y - a.y) as f64).clamp(0.0, 1.0);
                a.x as f64 + along * (b.x - a.x) as f64
            };
            // The first and the last row hold whatever lies beyond them.
            let from = if low <= a.y || row == 0 {
                a.x as f64
            } else {
                x_at(low)
            };
            let to = if high >= b.y || row == self.rows - 1 {
                b.x as f64
            } else {
                x_at(high)
            };
            let reach = radius as f64 + 2.0;
            let (from, to) = (from.min(to) - reach, from.max(to) + reach);
            for col in self.col(from as Coord)..=self.col(to as Coord) {
                self.collect((row * self.cols + col) as usize, &mut listed);
            }
        }
        found.extend(self.listed(listed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_beside_a_segment_is_found() {
        // A few hundred short edges and some long ones, the way a sheet
        // full of holes has them.
        let mut seed = 3_u64;
        let mut next = |most: u64| {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((seed >> 33) % most) as Coord
        };
        let mut rings = Vec::new();
        for size in [9_000, 700, 700, 700, 700, 700, 300, 300, 300, 40] {
            let (x, y) = (next(10_000), next(6_000));
            let points = (0..40)
                .map(|_| Point2 {
                    x: x + next(size),
                    y: y + next(size),
                })
                .collect();
            rings.push(Polygon { points });
        }
        let grid = Grid::even(&rings, 1);
        let near = |p: (f64, f64), a: Point2, b: Point2| {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (px, py) = (p.0 - a.x as f64, p.1 - a.y as f64);
            let along = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1.0)).clamp(0.0, 1.0);
            (px - along * dx).hypot(py - along * dy)
        };
        let mut found = Vec::new();
        for round in 0..300 {
            let point = |x: Coord, y: Coord| Point2 {
                x: x - 1_500,
                y: y - 1_500,
            };
            let a = point(next(20_000), next(18_000));
            let b = match round % 3 {
                0 => a,
                1 => point(next(20_000), a.y + 1_500),
                _ => point(next(20_000), next(18_000)),
            };
            let radius = next(400);
            grid.beside(a, b, radius, &mut found);
            assert!(found.is_sorted());
            for (ring, polygon) in rings.iter().enumerate() {
                for (edge, &from) in polygon.points.iter().enumerate() {
                    let to = polygon.points[(edge + 1) % polygon.points.len()];
                    let meets = (0..=200).any(|step| {
                        let t = f64::from(step) / 200.0;
                        let at = |p: Coord, q: Coord| p as f64 + t * (q - p) as f64;
                        near((at(a.x, b.x), at(a.y, b.y)), from, to) < radius as f64
                    });
                    assert!(!meets || found.contains(&(ring, edge)));
                }
            }
        }
    }
}
