//! A print's lines as a model in the Wavefront form, for a renderer: the
//! geometry, and beside it the materials that colour it (GCodeViewer.cpp
//! `ToolpathsObjExporter`).
//!
//! Each run of lines laid without a break is one tube with a rhombus for a
//! cross-section, as wide and as high as the lines, a tip at both ends and
//! the outside of every bend filled.
//!
//! **Differs**: a line that turns right back on itself ends there and the
//! next begins anew (the reference goes on with its left and right changed
//! over, so that the tube is twisted); a line that goes straight up or down
//! has a side too, the X axis's; a line of no length is left out.

use std::io::{self, Write};

use crate::toolpath::{MoveKind, Toolpath};

type Point = [f32; 3];

/// How far a tip stands out, by the line's width (`Cap_Rounding_Factor`).
const TIP: f32 = 0.25;
/// How near to straight on two lines are one (libslic3r.h `EPSILON`).
const STRAIGHT: f32 = 1e-4;

fn along(from: Point, way: Point, by: f32) -> Point {
    std::array::from_fn(|k| from[k] + way[k] * by)
}

fn less(a: Point, b: Point) -> Point {
    along(a, b, -1.0)
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: Point) -> Option<Point> {
    let length = dot(a, a).sqrt();
    (length > 1e-5).then(|| a.map(|part| part / length))
}

/// One line laid: where it starts and ends in its middle, and its section.
#[derive(Clone, Copy)]
struct Line {
    from: Point,
    to: Point,
    forward: Point,
    right: Point,
    up: Point,
    width: f32,
    height: f32,
    colour: usize,
}

impl Line {
    /// Whether `next` goes on from this one as the same tube.
    fn goes_on(&self, next: &Line) -> bool {
        let gap = less(next.from, self.to);
        // The next one's middle is at its own height.
        gap[0].hypot(gap[1]) < 1e-3
            && gap[2].abs() <= 0.5 * (self.height - next.height).abs() + 1e-3
            && dot(self.forward, next.forward) > STRAIGHT - 1.0
            && unit(along(self.right, next.right, 1.0)).is_some()
    }
}

/// The model as far as it is written.
struct Writer<'a, W> {
    out: &'a mut W,
    /// How many vertices are written.
    written: usize,
    colour: Option<usize>,
    triangles: usize,
}

/// A number as short as it can be said in `places` places.
fn number(out: &mut impl Write, value: f32, places: usize) -> io::Result<()> {
    let text = format!("{value:.places$}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    out.write_all(if text == "-0" { "0" } else { text }.as_bytes())
}

impl<W: Write> Writer<'_, W> {
    fn vertex(&mut self, at: Point, normal: Point) -> io::Result<usize> {
        for (word, values, places) in [("v", at, 3), ("vn", normal, 4)] {
            self.out.write_all(word.as_bytes())?;
            for value in values {
                self.out.write_all(b" ")?;
                number(self.out, value, places)?;
            }
            self.out.write_all(b"\n")?;
        }
        self.written += 1;
        Ok(self.written)
    }

    fn paint(&mut self, colour: usize) -> io::Result<()> {
        if self.colour != Some(colour) {
            self.colour = Some(colour);
            write!(self.out, "\nusemtl material_{}\n", colour + 1)?;
        }
        Ok(())
    }

    fn triangle(&mut self, [a, b, c]: [usize; 3]) -> io::Result<()> {
        self.triangles += 1;
        writeln!(self.out, "f {a}//{a} {b}//{b} {c}//{c}")
    }

    /// The four corners of a line's section: right, top, left, bottom.
    fn section(&mut self, at: Point, line: &Line) -> io::Result<[usize; 4]> {
        let mut out = [0; 4];
        for (side, id) in out.iter_mut().enumerate() {
            *id = self.corner(at, line, line.right, side)?;
        }
        Ok(out)
    }

    /// One of them, with its sides to `right`.
    fn corner(&mut self, at: Point, line: &Line, right: Point, side: usize) -> io::Result<usize> {
        let (way, by) = match side % 2 {
            0 => (right, 0.5 * line.width),
            _ => (line.up, 0.5 * line.height),
        };
        let way = if side < 2 { way } else { way.map(|part| -part) };
        self.vertex(along(at, way, by), way)
    }

    /// The four sides between two sections.
    fn body(&mut self, from: [usize; 4], to: [usize; 4]) -> io::Result<()> {
        for side in 0..4 {
            let next = (side + 1) % 4;
            self.triangle([from[side], to[side], to[next]])?;
            self.triangle([from[side], to[next], from[next]])?;
        }
        Ok(())
    }

    /// A tube of lines that go on from one another.
    fn tube(&mut self, lines: &[Line]) -> io::Result<()> {
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return Ok(());
        };
        let back = first.forward.map(|part| -part);
        self.paint(first.colour)?;
        let tip = self.vertex(along(first.from, back, TIP * first.width), back)?;
        let mut from = self.section(first.from, first)?;
        for side in 0..4 {
            self.triangle([tip, from[side], from[(side + 1) % 4]])?;
        }
        for (at, line) in lines.iter().enumerate() {
            self.paint(line.colour)?;
            let next = match lines.get(at + 1) {
                Some(next) if dot(line.forward, next.forward) <= 1.0 - STRAIGHT => next,
                _ => {
                    let to = self.section(line.to, line)?;
                    self.body(from, to)?;
                    from = to;
                    continue;
                }
            };
            // The inside of the bend is one corner both lines share, the
            // outside is filled from the one's to the other's
            // (`corner_cross_section`).
            let right = unit(along(line.right, next.right, 1.0)).unwrap_or(line.right);
            let turns_right = dot(line.up, cross(line.forward, next.forward)) < 0.0;
            let (inside, outside) = if turns_right { (0, 2) } else { (2, 0) };
            let mut to = [0; 4];
            for (side, id) in to.iter_mut().enumerate() {
                let right = if side == inside { right } else { line.right };
                *id = self.corner(line.to, line, right, side)?;
            }
            let outer = self.corner(line.to, line, right, outside)?;
            let beyond = self.corner(line.to, line, next.right, outside)?;
            self.body(from, to)?;
            for [a, b] in [[to[outside], outer], [outer, beyond]] {
                let (a, b) = if turns_right { (a, b) } else { (b, a) };
                self.triangle([to[1], b, a])?;
                self.triangle([to[3], a, b])?;
            }
            from = to;
            from[outside] = beyond;
        }
        let end = self.vertex(along(last.to, last.forward, TIP * last.width), last.forward)?;
        for side in 0..4 {
            self.triangle([end, from[(side + 1) % 4], from[side]])?;
        }
        Ok(())
    }
}

/// How each of a stretch of moves is coloured: runs of so many moves of
/// one colour of the list, or left out.
pub type Runs = [(usize, Option<usize>)];

/// Writes the lines among a print's moves from `first` on as a model,
/// coloured by `runs`, whose materials are in the file named `materials`.
/// Answers how many triangles it has.
pub fn write_obj(
    out: &mut impl Write,
    path: &Toolpath,
    first: usize,
    runs: &Runs,
    materials: &str,
) -> io::Result<usize> {
    writeln!(out, "# G-Code Toolpaths\n# Generated by EdgeSlicerRS\n")?;
    writeln!(out, "mtllib ./{materials}")?;
    let mut writer = Writer {
        out,
        written: 0,
        colour: None,
        triangles: 0,
    };
    let mut tube: Vec<Line> = Vec::new();
    let mut at = first;
    for (count, colour) in runs {
        for index in at..at.saturating_add(*count).min(path.moves.len()) {
            let step = &path.moves[index];
            let laid = (step.kind == MoveKind::Extrude && index > 0)
                .then_some(*colour)
                .flatten()
                .map(|colour| line_of(&path.moves[index - 1].to, step, colour));
            match laid {
                // Of no length: nothing is there, and the tube goes on.
                Some(None) => {}
                Some(Some(line)) => {
                    if tube.last().is_some_and(|last| !last.goes_on(&line)) {
                        writer.tube(&tube)?;
                        tube.clear();
                    }
                    tube.push(line);
                }
                None => {
                    writer.tube(&tube)?;
                    tube.clear();
                }
            }
        }
        at = at.saturating_add(*count);
    }
    writer.tube(&tube)?;
    Ok(writer.triangles)
}

/// The line a move lays; nothing where it goes nowhere. The nozzle is at
/// the top of it, its middle half its height lower.
fn line_of(from: &Point, step: &crate::Move, colour: usize) -> Option<Line> {
    let middle = |[x, y, z]: Point| [x, y, z - 0.5 * step.height];
    let (from, to) = (middle(*from), middle(step.to));
    let forward = unit(less(to, from))?;
    let right = unit(cross(forward, [0.0, 0.0, 1.0])).unwrap_or([1.0, 0.0, 0.0]);
    Some(Line {
        from,
        to,
        forward,
        right,
        up: cross(right, forward),
        width: step.width,
        height: step.height,
        colour,
    })
}

/// Writes the materials of a list of colours, red, green and blue.
pub fn write_mtl(out: &mut impl Write, colours: &[[u8; 3]]) -> io::Result<()> {
    writeln!(
        out,
        "# G-Code Toolpaths Materials\n# Generated by EdgeSlicerRS"
    )?;
    for (at, colour) in colours.iter().enumerate() {
        write!(out, "\nnewmtl material_{}\nKa 1 1 1\nKd", at + 1)?;
        for part in colour {
            out.write_all(b" ")?;
            number(out, f32::from(*part) / 255.0, 4)?;
        }
        writeln!(out, "\nKs 0 0 0")?;
    }
    Ok(())
}
