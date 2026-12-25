//! Simple shapes to raise into parts without drawing a file (SimpleShape.cpp):
//! a circle, a polygon, a star or a ring as an SVG file made here, which
//! holds what it was made of, so that a shape can be changed later.

use std::f64::consts::PI;
use std::fmt::Write as _;

use edge_clip::Join;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, UNITS_PER_MM};
use serde_json::{Value, json};

use crate::{SvgError, split::page};

const BEGIN: &str = "<metadata id=\"edgeslicer-shape\">";
const END: &str = "</metadata>";

/// Points of a circle's outline.
const ROUND: usize = 256;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SimpleKind {
    #[default]
    Circle,
    Square,
    Triangle,
    Pentagon,
    Hexagon,
    Octagon,
    Star,
    Ring,
}

impl SimpleKind {
    /// In the order they are offered.
    pub const ALL: [SimpleKind; 8] = [
        SimpleKind::Circle,
        SimpleKind::Square,
        SimpleKind::Triangle,
        SimpleKind::Pentagon,
        SimpleKind::Hexagon,
        SimpleKind::Octagon,
        SimpleKind::Star,
        SimpleKind::Ring,
    ];

    /// What a file calls it (`shape_key`).
    pub fn key(self) -> &'static str {
        match self {
            SimpleKind::Circle => "circle",
            SimpleKind::Square => "square",
            SimpleKind::Triangle => "triangle",
            SimpleKind::Pentagon => "pentagon",
            SimpleKind::Hexagon => "hexagon",
            SimpleKind::Octagon => "octagon",
            SimpleKind::Star => "star",
            SimpleKind::Ring => "ring",
        }
    }

    /// What a part made of it is called (`simple_shape_name`).
    pub fn name(self) -> &'static str {
        match self {
            SimpleKind::Circle => "Circle",
            SimpleKind::Square => "Square",
            SimpleKind::Triangle => "Triangle",
            SimpleKind::Pentagon => "Pentagon",
            SimpleKind::Hexagon => "Hexagon",
            SimpleKind::Octagon => "Octagon",
            SimpleKind::Star => "Star",
            SimpleKind::Ring => "Ring",
        }
    }

    pub fn of(key: &str) -> Option<SimpleKind> {
        SimpleKind::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// Whether it has corners to round.
    pub fn cornered(self) -> bool {
        !matches!(self, SimpleKind::Circle | SimpleKind::Ring)
    }
}

/// What a simple shape is made of (`SimpleShapeParams`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimpleShape {
    pub kind: SimpleKind,
    /// Its width in mm; its height goes by its proportions.
    pub size: f64,
    /// How far it is raised, in mm.
    pub depth: f64,
    /// A star's points.
    pub points: u32,
    /// A star's inner corners or a ring's hole, as a share of the outside.
    pub inner: f64,
    /// Radius of the corners in mm.
    pub corner: f64,
}

impl Default for SimpleShape {
    fn default() -> Self {
        SimpleShape {
            kind: SimpleKind::Circle,
            size: 10.0,
            depth: 1.0,
            points: 5,
            inner: 0.5,
            corner: 0.0,
        }
    }
}

impl SimpleShape {
    /// Within what the reference's window takes (SimpleShapeDialog.cpp).
    pub fn within_limits(self) -> SimpleShape {
        let held = |value: f64, low: f64, high: f64, usual: f64| {
            if value.is_finite() {
                value.clamp(low, high)
            } else {
                usual
            }
        };
        SimpleShape {
            kind: self.kind,
            size: held(self.size, 0.5, 500.0, 10.0),
            depth: held(self.depth, 0.05, 100.0, 1.0),
            points: self.points.clamp(3, 24),
            inner: held(self.inner, 0.05, 0.95, 0.5),
            corner: if self.kind.cornered() {
                held(self.corner, 0.0, 100.0, 0.0)
            } else {
                0.0
            },
        }
    }

    /// The shape its file says it was made of (`read_simple_shape_meta`);
    /// none for any other drawing.
    pub fn read(data: &[u8]) -> Option<SimpleShape> {
        let text = std::str::from_utf8(data).ok()?;
        let held = &text[text.find(BEGIN)? + BEGIN.len()..];
        let held: Value = serde_json::from_str(&held[..held.find(END)?]).ok()?;
        let usual = SimpleShape::default();
        let number = |key: &str, usual: f64| match held.get(key) {
            None => Some(usual),
            Some(value) => value.as_f64(),
        };
        Some(
            SimpleShape {
                kind: SimpleKind::of(held.get("type")?.as_str()?)?,
                size: number("size", usual.size)?,
                depth: number("depth", usual.depth)?,
                points: number("star_points", usual.points.into())? as u32,
                inner: number("inner_ratio", usual.inner)?,
                corner: number("corner_radius", usual.corner)?,
            }
            .within_limits(),
        )
    }

    /// Its file (`create_simple_shape_svg`), with the width and height it
    /// comes to in mm.
    pub fn file(&self) -> Result<(Vec<u8>, [f64; 2]), SvgError> {
        let shape = self.within_limits();
        // As large as it is asked for, so that a radius is one in mm.
        let mut outline = vec![shape.outline()];
        if shape.corner > 0.0 {
            // Shrunk and grown back; a corner rounder than the shape allows
            // is left as it is.
            let radius = (shape.corner * UNITS_PER_MM) as Coord;
            let shrunk = edge_clip::offset(&outline, -radius, Join::MITER)?;
            if !shrunk.is_empty() {
                let tolerance = (0.01 * UNITS_PER_MM) as Coord;
                outline = edge_clip::offset(&shrunk, radius, Join::Round { tolerance })?;
            }
        }
        // Rounded corners make it narrower: as wide as it was asked for
        // again, in whole µm from the top left.
        let Some((low, high)) = edge_text::extents(&outline) else {
            return Err(SvgError::NotSvg);
        };
        let by = shape.size * 1000.0 / ((high.x - low.x).max(1) as f64);
        let um = |at: Coord, from: Coord| ((at - from) as f64 * by).round() as i64;
        let page_size = [um(high.x, low.x), um(high.y, low.y)];
        let mut path = String::new();
        for ring in outline.iter().flat_map(ExPolygon::rings) {
            for (at, point) in ring.points.iter().enumerate() {
                let before = if at == 0 { 'M' } else { 'L' };
                let (x, y) = (um(point.x, low.x), um(point.y, low.y));
                let _ = write!(path, "{before}{x} {y}");
            }
            path.push('Z');
        }
        // Numbers and plain words only: nothing in it to escape.
        let held = json!({
            "format": 1,
            "type": shape.kind.key(),
            "size": shape.size,
            "depth": shape.depth,
            "star_points": shape.points,
            "inner_ratio": shape.inner,
            "corner_radius": shape.corner,
        });
        let text = page(
            page_size,
            &format!("{BEGIN}{held}{END}\n"),
            &format!("<path fill=\"#808080\" fill-rule=\"evenodd\" d=\"{path}\"/>"),
        );
        Ok((text.into_bytes(), page_size.map(|um| um as f64 / 1000.0)))
    }

    /// Its outline with sharp corners, as wide as it is asked for, round the
    /// origin, Y down (`unit_shape`).
    fn outline(&self) -> ExPolygon {
        let round = |at: usize| (2.0 * PI * at as f64 / ROUND as f64, 1.0);
        let polygon = |count: usize| -> Vec<(f64, f64)> {
            // One with an even count lies on an edge; the others do with a
            // corner on top.
            let turn = if count.is_multiple_of(2) {
                PI / count as f64
            } else {
                0.0
            };
            (0..count)
                .map(|at| (turn + 2.0 * PI * at as f64 / count as f64, 1.0))
                .collect()
        };
        let around: Vec<(f64, f64)> = match self.kind {
            SimpleKind::Circle | SimpleKind::Ring => (0..ROUND).map(round).collect(),
            SimpleKind::Square => polygon(4),
            SimpleKind::Triangle => polygon(3),
            SimpleKind::Pentagon => polygon(5),
            SimpleKind::Hexagon => polygon(6),
            SimpleKind::Octagon => polygon(8),
            SimpleKind::Star => (0..2 * self.points as usize)
                .map(|at| {
                    let out = if at % 2 == 0 { 1.0 } else { self.inner };
                    (PI * at as f64 / f64::from(self.points), out)
                })
                .collect(),
        };
        // Each an angle from the top and a share of the circle round it.
        let wide = |points: &[(f64, f64)]| {
            let across = points.iter().map(|(angle, out)| angle.sin() * out);
            across.clone().fold(f64::MIN, f64::max) - across.fold(f64::MAX, f64::min)
        };
        let radius = self.size / wide(&around) * UNITS_PER_MM;
        let ring = |points: &[(f64, f64)], by: f64| Polygon {
            points: (points.iter())
                .map(|(angle, out)| Point2 {
                    x: (angle.sin() * out * by * radius).round() as Coord,
                    y: (-angle.cos() * out * by * radius).round() as Coord,
                })
                .collect(),
        };
        let mut holes = Vec::new();
        if self.kind == SimpleKind::Ring {
            let mut hole = ring(&around, self.inner);
            hole.points.reverse();
            holes.push(hole);
        }
        ExPolygon {
            contour: ring(&around, 1.0),
            holes,
        }
    }
}
