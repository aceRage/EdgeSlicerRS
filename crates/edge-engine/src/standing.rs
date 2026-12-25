//! What a cut's connectors stand on when the cut is not flat: the bent
//! sheet or the drawn line's surface, asked for a connector's place and
//! frame, how far the surface strays from the connector's own plane under
//! it, and where the two halves' faces are along its axis (the reference's
//! libslic3r/CutUtils.cpp `CutSurfaceProbe`, `cut_connector_fit`,
//! `cut_surface_section`, and GLGizmoCut.cpp `connector_pos_on_sheet`,
//! `connector_rotation_m`, `connector_surface_fit`).
//!
//! A connector stands on its own plane, square to its axis. On a flat cut
//! that is the cut; on a bent or drawn one it only touches the surface at
//! the connector's middle, and the surface may fall away from it towards
//! the connector's rim by at most [`MAX_DEVIATION`].
//!
//! Everything is in the cut plane's own frame. Differs from the reference
//! where its own rule leaves a connector that cannot be used:
//!
//! - A connector clicked onto the flat core of a loop (a plug's foot)
//!   takes the frame of the core there. The reference takes the frame of
//!   the band beside it, whose axis lies along the core, and then refuses
//!   the connector.
//! - A plug's or a snap's foot goes as far below its plane as the surface
//!   strays from it, and so does its hole ([`Stand::relief`]). In the
//!   reference only a pin's hole does: a plug on a dome touches the lower
//!   half at one point, and the upper half keeps a thin skin across the
//!   mouth of its hole.

use std::sync::OnceLock;

use edge_mesh::Mesh;
use edge_mesh::raycast::Tree;

use crate::curved::Sheet;
use crate::drawn::{self, DrawCutParams, DrawCutStroke, DrawnSurface, OnDrawn};

type V = [f64; 3];

/// How far, along a connector's axis, the cut's surface may stray from the
/// connector's own plane anywhere under it, in mm
/// (`CutConnectorMaxSurfaceDeviation`).
pub const MAX_DEVIATION: f64 = 0.5;

/// A connector leaning further than this off the plane's normal is said to
/// (`CurvedConnectorTiltWarnDeg`), in degrees.
pub const TILT_WARNED: f64 = 60.0;

/// How far off the drawn line's own rulings a point may be and still take
/// their frame; past it, it stands on the surface's core.
const OFF_RULINGS: f64 = 0.25;

fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}
fn mul(a: V, by: f64) -> V {
    a.map(|v| v * by)
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: V) -> f64 {
    dot(a, a).sqrt()
}

/// The axes of something standing along `n`: its x the plane's own x laid
/// onto the surface, so that a connector's "Rotation" means the same
/// everywhere (`curved_cut_sheet_frame`, `draw_cut_surface_frame`).
fn axes(n: V) -> [V; 3] {
    if norm(sub(n, [0.0, 0.0, 1.0])) < 1e-4 {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let laid = |axis: V| sub(axis, mul(n, dot(axis, n)));
    let mut x = laid([1.0, 0.0, 0.0]);
    if norm(x) < 1e-6 {
        x = laid([0.0, 1.0, 0.0]);
    }
    let x = mul(x, 1.0 / norm(x));
    [x, cross(n, x), n]
}

/// A drawn cut's surface: the solid its line sweeps, closed.
struct Drawn {
    surface: DrawnSurface,
    closed: bool,
    /// The solid with no thickness, and with one those at the halves' own
    /// faces.
    middle: Mesh,
    tree: Tree,
    faces: Option<(Mesh, Mesh)>,
    /// How far into the part the surface goes (`draw_cut_depth_reach`).
    reach: f64,
}

enum Kind {
    Bent(Sheet),
    Drawn(Box<Drawn>),
}

/// The surface of a bent or drawn cut of one object, ready to be asked
/// about connectors ([`crate::Model::cut_standing`]).
pub struct Standing {
    kind: Kind,
    /// The lower and upper half's faces over the surface, along the
    /// plane's normal (along the surface's own for a drawn one).
    faces: [f64; 2],
    /// The object's printed parts in the plane's frame.
    object: Tree,
    size: V,
    low: V,
    high: V,
    /// The surface where it goes through the object, for a click.
    section: OnceLock<Option<Tree>>,
}

/// How a connector stands on the cut's surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// Its middle, on the surface with no thickness.
    pub at: V,
    /// Its own axes; the third points into the upper half.
    pub axes: [V; 3],
    /// Whether its axis meets the surface there, the halves either side.
    pub on: bool,
    /// Whether that point is inside the part.
    pub inside: bool,
    /// The most the surface strays from the connector's plane under it;
    /// infinite where part of it is off the surface.
    pub deviation: f64,
    /// The lower and the upper half's faces along its axis.
    pub faces: [f64; 2],
    /// Its lean off the plane's normal, in degrees.
    pub tilt: f64,
    /// Whether it is clear of a drawn surface's edges.
    pub clear: bool,
}

impl Stand {
    /// Whether the surface is flat enough under it.
    pub fn fits(&self) -> bool {
        self.on && self.deviation <= MAX_DEVIATION
    }

    /// Why it cannot be cut, in the reference's words
    /// (`prepare_non_planar_connectors`).
    pub fn refusal(&self) -> Option<&'static str> {
        if !self.on {
            Some("A connector is not on the cut surface. Place it on the surface again.")
        } else if !self.inside {
            Some(
                "A connector is outside the part's cross-section on the cut surface. Place it where the cut goes through the part.",
            )
        } else if !self.fits() {
            Some(
                "A connector stands where the cut surface curves too much under it. Move it to a flatter spot, use a smaller connector, or flatten the surface there.",
            )
        } else {
            None
        }
    }

    /// How far past its own plane a hole has to go to be open.
    pub fn relief(&self) -> f64 {
        if self.deviation.is_finite() {
            self.deviation
        } else {
            0.0
        }
    }
}

impl Standing {
    /// `object` is the printed parts in the plane's frame, `sheet` in it
    /// too.
    pub fn bent(sheet: &Sheet, faces: [f64; 2], object: &Mesh) -> Option<Self> {
        Self::new(Kind::Bent(sheet.clone()), faces, object)
    }

    /// A finished line and its sweep, as they are cut with
    /// ([`drawn::draw_cut_line`]), the thickness in `params`.
    pub fn drawn(
        stroke: &DrawCutStroke,
        params: &DrawCutParams,
        faces: [f64; 2],
        object: &Mesh,
    ) -> Option<Self> {
        let (low, high) = object.bounds()?;
        let bounds = Some((low.map(f64::from), high.map(f64::from)));
        let solid = |face: f64| {
            let made = drawn::draw_cut_cutter_solid(stroke, params, bounds, face, Some(object));
            (!made.triangles.is_empty()).then_some(made)
        };
        let middle = solid(0.0)?;
        let diagonal = norm(sub(high.map(f64::from), low.map(f64::from)));
        let made = Drawn {
            surface: DrawnSurface::new(stroke, params)?,
            closed: stroke.is_closed(),
            tree: Tree::new(&middle),
            middle,
            faces: (faces[1] > faces[0])
                .then(|| solid(faces[0]).zip(solid(faces[1])))
                .flatten(),
            reach: if params.through_all {
                1.05 * diagonal + 1.0
            } else {
                params.depth.max(0.01)
            },
        };
        Self::new(Kind::Drawn(Box::new(made)), faces, object)
    }

    fn new(kind: Kind, faces: [f64; 2], object: &Mesh) -> Option<Self> {
        let (low, high) = object.bounds()?;
        let (low, high) = (low.map(f64::from), high.map(f64::from));
        Some(Self {
            kind,
            faces,
            object: Tree::new(object),
            size: sub(high, low),
            low,
            high,
            section: OnceLock::new(),
        })
    }

    /// Whether a point is on the upper half's side of the surface with no
    /// thickness (`is_upper_mid`).
    fn over(&self, p: V) -> bool {
        match &self.kind {
            Kind::Bent(sheet) => p[2] > sheet.height(p[0], p[1]),
            Kind::Drawn(d) => drawn::draw_cut_classify_upper(&d.middle, d.closed, p),
        }
    }

    /// Whether a point is in what the upper half keeps (`is_upper`), or the
    /// lower (`is_lower`).
    fn kept(&self, p: V, upper: bool) -> bool {
        match &self.kind {
            Kind::Bent(sheet) => {
                let z = p[2] - sheet.height(p[0], p[1]);
                if upper {
                    z > self.faces[1]
                } else {
                    z < self.faces[0]
                }
            }
            Kind::Drawn(d) => match &d.faces {
                None => self.over(p) == upper,
                Some((low, high)) => {
                    // A loop's upper half is the plug, held by the solid at
                    // the lower face; an open line's is what is out of the
                    // one at the upper.
                    let solid = if upper == d.closed { low } else { high };
                    drawn::draw_cut_classify_upper(solid, d.closed, p) == upper
                }
            },
        }
    }

    /// Where the line from `p` along the unit `dir` meets the surface, the
    /// crossing nearest `p` within `reach` either way (`surface_along`).
    fn along(&self, p: V, dir: V, reach: f64) -> Option<f64> {
        match &self.kind {
            Kind::Bent(sheet) => {
                let over = |t: f64| {
                    let q = add(p, mul(dir, t));
                    q[2] - sheet.height(q[0], q[1])
                };
                let start = over(0.0);
                if start == 0.0 {
                    return Some(0.0);
                }
                let mut best: Option<f64> = None;
                for sign in [1.0, -1.0] {
                    let mut from = (0.0, start);
                    for k in 1..=96 {
                        let t = sign * reach * f64::from(k) / 96.0;
                        let to = (t, over(t));
                        if (from.1 < 0.0) != (to.1 < 0.0) {
                            let (mut a, mut b, below) = (from.0, to.0, from.1 < 0.0);
                            for _ in 0..60 {
                                let m = 0.5 * (a + b);
                                if (over(m) < 0.0) == below {
                                    a = m;
                                } else {
                                    b = m;
                                }
                            }
                            let root = 0.5 * (a + b);
                            if best.is_none_or(|held| root.abs() < held.abs()) {
                                best = Some(root);
                            }
                            break;
                        }
                        from = to;
                    }
                }
                best
            }
            Kind::Drawn(d) => {
                // The nearest each way: the solid's far faces are met too.
                let ahead = d.tree.hit(p, dir, (0.0, reach), &|_| true).map(|h| h.t);
                let behind = d
                    .tree
                    .hit(p, dir.map(|v| -v), (0.0, reach), &|_| true)
                    .map(|h| -h.t);
                match (ahead, behind) {
                    (Some(a), Some(b)) => Some(if b.abs() < a.abs() { b } else { a }),
                    (a, b) => a.or(b),
                }
            }
        }
    }

    /// The surface's normal at a point of it, into the upper half.
    fn normal(&self, at: V) -> (V, Option<OnDrawn>) {
        let (n, on) = match &self.kind {
            // `curved_cut_sheet_normal`, by the same step.
            Kind::Bent(sheet) => {
                const STEP: f64 = 1e-3;
                let slope = |dx: f64, dy: f64| {
                    (sheet.height(at[0] + dx, at[1] + dy) - sheet.height(at[0] - dx, at[1] - dy))
                        / (2.0 * STEP)
                };
                let n = [-slope(STEP, 0.0), -slope(0.0, STEP), 1.0];
                return (mul(n, 1.0 / norm(n)), None);
            }
            Kind::Drawn(d) => {
                let on = d.surface.project(at);
                if on.off <= OFF_RULINGS {
                    (d.surface.normal(on.s), Some(on))
                } else {
                    let n = d
                        .tree
                        .closest_point(at)
                        .map_or([0.0, 0.0, 1.0], |(_, triangle, _)| d.tree.normal(triangle));
                    (n, None)
                }
            }
        };
        // `draw_frame_upright`: into the upper half, asked a step either
        // way.
        const STEP: f64 = 0.3;
        let turned = !self.over(add(at, mul(n, STEP))) && self.over(sub(at, mul(n, STEP)));
        (if turned { n.map(|v| -v) } else { n }, on)
    }

    /// How a connector placed at `at` stands: on a bent sheet over the same
    /// point of the plane, whatever its height; on a drawn surface where it
    /// is. `radius` is the circle round what it takes
    /// ([`crate::Connector::footprint`]).
    pub fn stand(&self, at: V, radius: f64) -> Stand {
        let at = match &self.kind {
            Kind::Bent(sheet) => [at[0], at[1], sheet.height(at[0], at[1])],
            Kind::Drawn(d) => d
                .tree
                .closest_point(at)
                // A click lands on the surface; a hair off it is rounding.
                .filter(|(near, _, _)| norm(sub(*near, at)) < 1e-2)
                .map_or(at, |(near, _, _)| near),
        };
        let (n, on) = self.normal(at);
        let axes = axes(n);
        let thick = self.faces[1] - self.faces[0];
        let mut out = Stand {
            at,
            axes,
            on: false,
            inside: inside(at, &self.object),
            deviation: f64::INFINITY,
            faces: [0.0; 2],
            tilt: n[2].abs().clamp(0.0, 1.0).acos().to_degrees(),
            clear: match (&self.kind, on) {
                (Kind::Drawn(d), Some(on)) => d.surface.contains(on, radius, d.reach),
                _ => true,
            },
        };
        // `cut_connector_fit`: the point on the surface, a side each way.
        let reach = (3.0 * radius + thick).max(5.0);
        let Some(middle) = self.along(at, n, reach) else {
            return out;
        };
        let centre = add(at, mul(n, middle));
        const STEP: f64 = 0.3;
        if !self.over(add(centre, mul(n, STEP))) || self.over(sub(centre, mul(n, STEP))) {
            return out;
        }
        out.on = true;
        let mut deviation = 0.0_f64;
        if radius > 0.0 {
            for ring in [0.5, 1.0] {
                for k in 0..24 {
                    let a = std::f64::consts::TAU * f64::from(k) / 24.0;
                    let q = add(
                        at,
                        add(
                            mul(axes[0], ring * radius * a.cos()),
                            mul(axes[1], ring * radius * a.sin()),
                        ),
                    );
                    match self.along(q, n, reach) {
                        Some(t) => deviation = deviation.max((t - middle).abs()),
                        None => return out,
                    }
                }
            }
        }
        out.deviation = deviation;
        // The halves' faces: from the surface each way to where the half's
        // material starts.
        let mut low = 0.0;
        let mut high = 0.0;
        if thick > 0.0 {
            let span = 2.0 * thick + 1.0;
            let starts = |upper: bool| {
                let dir = if upper { n } else { n.map(|v| -v) };
                let held = |t: f64| self.kept(add(centre, mul(dir, t)), upper);
                if held(0.0) {
                    return 0.0;
                }
                if !held(span) {
                    return span;
                }
                let (mut a, mut b) = (0.0, span);
                for _ in 0..40 {
                    let m = 0.5 * (a + b);
                    if held(m) { b = m } else { a = m }
                }
                0.5 * (a + b)
            };
            high = starts(true);
            low = -starts(false);
        }
        out.faces = [low + middle, high + middle];
        out
    }

    /// Where a line of sight meets the cut face through the part: on the
    /// lower half's own face of a bent cut, on the surface itself of a
    /// drawn one (`unproject_on_curved_sheet`, `unproject_on_draw_surface`);
    /// None beside it.
    pub fn pick(&self, from: V, toward: V) -> Option<V> {
        let section = self.section.get_or_init(|| self.section()).as_ref()?;
        section
            .hit(from, toward, (0.0, f64::INFINITY), &|_| true)
            .map(|hit| hit.point)
    }

    /// The surface where it goes through the part (`cut_surface_section`):
    /// its long triangles split until none is longer than a 150th of the
    /// part, those inside the part kept.
    fn section(&self) -> Option<Tree> {
        let surface = match &self.kind {
            Kind::Bent(sheet) => {
                let reach = |a: usize| 1.05 * self.low[a].abs().max(self.high[a].abs()) + 1.0;
                crate::curved::upper_face(sheet, [reach(0), reach(1)], self.faces[0])
            }
            Kind::Drawn(d) => d.middle.clone(),
        };
        let edge = (norm(self.size) / 150.0).clamp(0.3, 2.0);
        let mut out = Mesh::default();
        let mut stack: Vec<[V; 3]> = Vec::new();
        for triangle in 0..surface.triangles.len() {
            stack.push(surface.triangle(triangle).map(|p| p.map(f64::from)));
            while let Some(t) = stack.pop() {
                // What lies outside the part's box is not split at all.
                if (0..3).any(|a| {
                    t.iter().all(|p| p[a] < self.low[a]) || t.iter().all(|p| p[a] > self.high[a])
                }) {
                    continue;
                }
                let sides: [f64; 3] = std::array::from_fn(|e| norm(sub(t[(e + 1) % 3], t[e])));
                let longest = (1..3).fold(0, |a, b| if sides[b] > sides[a] { b } else { a });
                if sides[longest] <= edge || stack.len() > 4096 {
                    let middle = mul(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
                    if inside(middle, &self.object) {
                        let base = out.vertices.len() as u32;
                        out.vertices.extend(t.map(|p| p.map(|v| v as f32)));
                        out.triangles.push([base, base + 1, base + 2]);
                    }
                    continue;
                }
                let (a, b, c) = (longest, (longest + 1) % 3, (longest + 2) % 3);
                let m = mul(add(t[a], t[b]), 0.5);
                stack.push([t[a], m, t[c]]);
                stack.push([m, t[b], t[c]]);
            }
        }
        (!out.triangles.is_empty()).then(|| Tree::new(&out))
    }
}

/// Whether a point is inside closed parts: the first face a line from it
/// meets is met from behind. (The reference counts the faces met, so a
/// point where two parts overlap is outside for it.)
fn inside(point: V, tree: &Tree) -> bool {
    // Askew, so that it runs along no edge.
    let dir: V = [0.576_1, 0.708_3, 0.412_7];
    let dir = mul(dir, 1.0 / norm(dir));
    tree.hit(point, dir, (0.0, f64::INFINITY), &|_| true)
        .is_some_and(|hit| dot(tree.normal(hit.triangle), dir) > 0.0)
}

#[cfg(test)]
#[path = "standing/tests.rs"]
mod tests;
