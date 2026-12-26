//! Text bent along an arc ("Curve"): libslic3r/EmbossBend.cpp. The flat
//! outlines are bent in their own plane about the way they are raised, so
//! that what raises them, or cuts them from a surface, need not know.
//!
//! The line y = 0 through the text's origin becomes a circle that keeps
//! the origin where it is: an arch has the text outside the circle, its
//! middle below, a smile has it inside, the middle above. Lengths along
//! that line stay what they are. The letters are bent with it, or each kept
//! as it is and turned ("Rigid").

use edge_geom::{ExPolygon, Point2, Polygon};

use crate::extents;

/// The widest a line of text may span, in degrees; a closed ring is not
/// made (`BEND_MAX_ANGLE_DEG`).
pub const MAX_ANGLE_DEG: f64 = 359.0;
/// How far a bent edge may be off the true arc, in mm
/// (`BEND_TOLERANCE_MM`), and with "Use surface"
/// (`BEND_SURFACE_TOLERANCE_MM`).
pub const TOLERANCE_MM: f64 = 0.01;
pub const SURFACE_TOLERANCE_MM: f64 = 0.02;
/// How many times the letters' reach towards the arc's middle the radius
/// is at least (`BEND_MIN_RADIUS_RATIO`).
pub const MIN_RADIUS_RATIO: f64 = 1.05;

/// What is asked for (EmbossShape.hpp `EmbossBend`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bend {
    pub by: By,
    /// The text inside the circle ("Smile"), not outside it ("Arch").
    pub inside: bool,
    /// The letters keep their shape.
    pub rigid: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    /// The degrees the widest line spans.
    Angle(f64),
    /// The circle's radius in mm.
    Radius(f64),
}

/// Where a character's room is along its line, in shape units, as laid out
/// (`GlyphAdvance`); none for what takes no room.
pub type Advance = Option<[f64; 2]>;

/// A character laid out: what it shows, and the room it takes.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub shape: Vec<ExPolygon>,
    pub advance: Advance,
    /// Whether it ends its line (`ENTER_UNICODE`).
    pub ends_line: bool,
}

impl Laid {
    /// Its reach along the line: its outline's and its room's.
    pub fn reach(&self) -> Option<[f64; 2]> {
        let shown = extents(&self.shape).map(|(low, high)| [low.x as f64, high.x as f64]);
        match (shown, self.advance) {
            (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].max(b[1])]),
            (a, b) => a.or(b),
        }
    }

    /// What it is turned about: the middle of its room, else of its
    /// outline (`glyph_pivots`).
    pub fn pivot(&self) -> Option<f64> {
        let shown = || extents(&self.shape).map(|(low, high)| [low.x as f64, high.x as f64]);
        self.advance
            .or_else(shown)
            .map(|[low, high]| (low + high) / 2.0)
    }
}

/// What a bend is worked out from, in shape units (`BendInput`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// The widest line's.
    pub width: f64,
    /// The least and greatest Y of all outlines.
    pub low: f64,
    pub high: f64,
}

/// `measure_bend_input`; none for a text that shows nothing.
pub fn measure(letters: &[Laid]) -> Option<Measured> {
    let mut width = 0.0f64;
    for line in letters.split(|letter| letter.ends_line) {
        let reach =
            (line.iter().filter_map(Laid::reach)).reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]);
        if let Some([low, high]) = reach {
            width = width.max(high - low);
        }
    }
    let (low, high) = extents(letters.iter().flat_map(|letter| &letter.shape))?;
    (width > 0.0).then_some(Measured {
        width,
        low: low.y as f64,
        high: high.y as f64,
    })
}

/// A bend worked out for a text, in shape units (`BendSpec`), and what the
/// panel says of it (`BendResult`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arc {
    pub radius: f64,
    pub inside: bool,
    /// How far a bent edge may be off the arc.
    pub tolerance: f64,
    /// What the widest line spans, in degrees.
    pub angle_deg: f64,
    pub radius_mm: f64,
    /// The radius was raised: so that the letters keep clear of the arc's
    /// middle, or so that the text goes round less than once.
    pub limited_by_height: bool,
    pub limited_by_length: bool,
}

impl Bend {
    /// `resolve_bend`, `scale` being mm per shape unit. None for an angle or
    /// radius of nothing.
    pub fn resolve(&self, text: &Measured, scale: f64, tolerance_mm: f64) -> Option<Arc> {
        let mut limited_by_length = false;
        let mut radius = match self.by {
            By::Angle(angle) if angle > 0.0 => text.width / angle.min(MAX_ANGLE_DEG).to_radians(),
            By::Radius(radius) if radius > 0.0 => {
                let least = text.width / MAX_ANGLE_DEG.to_radians();
                limited_by_length = radius / scale < least;
                (radius / scale).max(least)
            }
            _ => return None,
        };
        let least = MIN_RADIUS_RATIO * self.towards_middle(text.low, text.high);
        let limited_by_height = radius < least;
        radius = radius.max(least);
        (radius.is_finite() && radius > 0.0).then_some(Arc {
            radius,
            inside: self.inside,
            tolerance: tolerance_mm / scale,
            angle_deg: (text.width / radius).to_degrees(),
            radius_mm: radius * scale,
            limited_by_height,
            limited_by_length,
        })
    }

    /// How far what reaches from `low` to `high` along Y does towards the
    /// arc's middle.
    pub fn towards_middle(&self, low: f64, high: f64) -> f64 {
        if self.inside { high } else { -low }.max(0.0)
    }

    /// Bends the letters of a text (`apply_bend`).
    pub fn apply(&self, letters: &mut [Laid], arc: &Arc) {
        for letter in letters.iter_mut() {
            if self.rigid {
                if let Some(pivot) = letter.pivot() {
                    arc.turn(&mut letter.shape, pivot);
                }
            } else {
                letter.shape = arc.bend(&letter.shape);
            }
        }
    }
}

fn whole(p: [f64; 2]) -> Point2 {
    Point2 {
        x: p[0].round() as i64,
        y: p[1].round() as i64,
    }
}

impl Arc {
    /// 1 for an arch, -1 for a smile.
    fn side(&self) -> f64 {
        if self.inside { -1.0 } else { 1.0 }
    }

    /// Where a point of the flat text goes (`bend_point`).
    pub fn point(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let s = self.side();
        let theta = x / self.radius;
        let half = (theta / 2.0).sin();
        // y cos θ - s R (1 - cos θ), without the loss of a large R.
        [
            (self.radius + s * y) * theta.sin(),
            y * theta.cos() - s * self.radius * 2.0 * half * half,
        ]
    }

    /// The largest turn of one straight piece at `rho` from the middle that
    /// stays on the arc (`bend_max_angle_step`).
    fn step(&self, rho: f64) -> f64 {
        let most = std::f64::consts::PI / 8.0;
        if rho <= self.tolerance || self.tolerance <= 0.0 {
            return most;
        }
        let step = 2.0 * (1.0 - self.tolerance / rho).acos();
        if step.is_finite() && step > 0.0 {
            step.min(most)
        } else {
            most
        }
    }

    /// `bend_polygon`: its edges cut finely enough, then every point moved.
    fn bend_ring(&self, ring: &Polygon) -> Polygon {
        let count = ring.points.len();
        let s = self.side();
        let mut out: Vec<Point2> = Vec::with_capacity(count * 2);
        let mut push = |p: [f64; 2]| {
            let p = whole(p);
            if out.last() != Some(&p) {
                out.push(p);
            }
        };
        for at in 0..count {
            let [a, b] = [at, (at + 1) % count].map(|at| {
                let p = ring.points[at];
                [p.x as f64, p.y as f64]
            });
            push(self.point(a));
            // An upright edge runs to the middle and stays straight.
            let turn = (b[0] - a[0]).abs() / self.radius;
            if turn <= 0.0 {
                continue;
            }
            let rho = (self.radius + s * a[1]).max(self.radius + s * b[1]);
            let parts = (turn / self.step(rho)).ceil().min(4096.0) as u32;
            for part in 1..parts {
                let t = f64::from(part) / f64::from(parts);
                push(self.point([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]));
            }
        }
        while out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        Polygon { points: out }
    }

    /// `bend_expolygons`.
    pub fn bend(&self, shape: &[ExPolygon]) -> Vec<ExPolygon> {
        shape
            .iter()
            .filter_map(|region| {
                let contour = self.bend_ring(&region.contour);
                (contour.points.len() >= 3).then(|| ExPolygon {
                    contour,
                    holes: (region.holes.iter().map(|hole| self.bend_ring(hole)))
                        .filter(|hole| hole.points.len() >= 3)
                        .collect(),
                })
            })
            .collect()
    }

    /// A letter moved whole: turned about its `pivot` on the line and set
    /// on the arc (`place_glyphs_on_arc`).
    fn turn(&self, shape: &mut [ExPolygon], pivot: f64) {
        let to = self.point([pivot, 0.0]);
        let (sin, cos) = (-self.side() * pivot / self.radius).sin_cos();
        for region in shape {
            for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
                for p in &mut ring.points {
                    let (x, y) = (p.x as f64 - pivot, p.y as f64);
                    *p = whole([to[0] + cos * x - sin * y, to[1] + sin * x + cos * y]);
                }
            }
        }
    }
}
