//! A stroke of a brush: pressed on the part, drawn along, let go
//! (GLGizmoSculpt.cpp, `start_stroke` to `make_brush`).

use edge_measure::vec3::{Vec3, add, along, distance, dot, length, sub};

use crate::{Brush, Kind, Plane, Sculpt, brush::Held};

/// How far one touch of "Inflate" goes, as a part of the radius.
const SWELL: f64 = 0.06;

/// The brushes, in the order they are listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Grab,
    Inflate,
    Deflate,
    Smooth,
    Flatten,
    Crease,
    Pinch,
    Nudge,
    SnakeHook,
    ClayStrips,
    Mask,
}

impl Tool {
    /// Those that only do something as they are drawn along
    /// (`brush_is_drag_driven`).
    pub fn drags(self) -> bool {
        matches!(self, Tool::Grab | Tool::Nudge | Tool::SnakeHook)
    }

    /// Whether there is an opposite (`brush_inverts_with_ctrl`).
    pub fn turns(self) -> bool {
        !self.drags() && self != Tool::Smooth
    }
}

/// How a stroke is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub tool: Tool,
    /// "Brush size", in millimetres of the scene.
    pub radius: f64,
    /// "Strength", or for a mask "Mask strength", 0 to 1.
    pub strength: f64,
    /// "Smooth falloff".
    pub soft: bool,
    /// "Preserve volume (Taubin)", for "Smooth".
    pub keep: bool,
    /// "Clay height", as a part of the radius.
    pub clay: f64,
}

/// A line of sight in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub from: Vec3,
    pub way: Vec3,
}

/// A stroke under way.
pub struct Stroke {
    how: Settings,
    /// The way the camera looks: what is dragged stays as far from it.
    forward: Vec3,
    /// Where it was pressed, and where the pointer is on the plane through
    /// there.
    pressed: Vec3,
    pointer: Vec3,
    /// Where the brush is.
    at: Vec3,
    /// The surface where it was pressed. It holds for the whole stroke:
    /// taken anew at every touch, "Flatten" would run after what it has
    /// just levelled, and never come to an end.
    plane: Option<Plane>,
    /// What "Grab" has hold of.
    held: Vec<Held>,
}

impl Stroke {
    /// The brush pressed on the part; None beside it. Answers the triangles
    /// the first touch changed too.
    pub fn press(
        sculpt: &mut Sculpt,
        how: Settings,
        ray: Ray,
        forward: Vec3,
        turned: bool,
    ) -> Option<(Stroke, Vec<u32>)> {
        let at = sculpt.sight(ray)?;
        let mut stroke = Stroke {
            how,
            forward,
            pressed: at,
            pointer: at,
            at,
            plane: sculpt.plane(at, how.radius, how.soft),
            held: Vec::new(),
        };
        if how.tool == Tool::Grab {
            stroke.held = sculpt.hold(at, how.radius, how.strength, how.soft);
        }
        let changed = if how.tool.drags() {
            Vec::new()
        } else {
            stroke.draw(sculpt, ray, turned)
        };
        Some((stroke, changed))
    }

    /// Where the brush is in the scene.
    pub fn at(&self) -> Vec3 {
        self.at
    }

    /// The brush drawn on to where a line of sight goes. Answers the
    /// triangles that changed.
    pub fn draw(&mut self, sculpt: &mut Sculpt, ray: Ray, turned: bool) -> Vec<u32> {
        let how = self.how;
        if !how.tool.drags() {
            // Off the part it stays where it was.
            if let Some(at) = sculpt.sight(ray) {
                self.at = at;
            }
            return self.touch(sculpt, turned && how.tool.turns(), [0.0; 3]);
        }
        let steep = dot(self.forward, ray.way);
        if steep.abs() < 1e-9 * length(self.forward) * length(ray.way) {
            return Vec::new();
        }
        let far = dot(self.forward, sub(self.pressed, ray.from)) / steep;
        let to = along(ray.from, ray.way, far);
        if !to.iter().all(|c| c.is_finite()) || distance(to, self.pointer) < 1e-6 {
            return Vec::new();
        }
        let by = sub(to, self.pointer);
        self.pointer = to;
        if how.tool == Tool::Grab {
            self.at = to;
            return sculpt.pull(&self.held, sub(to, self.pressed));
        }
        // "Snake Hook" pulls at what is under the pointer now, "Nudge" at
        // what was.
        let next = add(self.at, by);
        if how.tool == Tool::SnakeHook {
            self.at = next;
        }
        let changed = self.touch(sculpt, false, by);
        self.at = next;
        changed
    }

    fn touch(&self, sculpt: &mut Sculpt, turned: bool, by: Vec3) -> Vec<u32> {
        let Settings { radius, .. } = self.how;
        let sign = if turned { -1.0 } else { 1.0 };
        let plane = || (self.plane).or_else(|| sculpt.plane(self.at, radius, self.how.soft));
        let kind = match self.how.tool {
            Tool::Grab | Tool::SnakeHook => Some(Kind::Move(by)),
            Tool::Nudge => Some(Kind::Slide(by)),
            Tool::Inflate => Some(Kind::Swell(sign * SWELL * radius)),
            Tool::Deflate => Some(Kind::Swell(-sign * SWELL * radius)),
            Tool::Smooth => Some(Kind::Smooth {
                keep: self.how.keep,
            }),
            Tool::Flatten => plane().map(|plane| Kind::Flatten {
                normal: plane.normal,
                fill: turned,
            }),
            Tool::Crease => plane().map(|plane| Kind::Crease {
                normal: plane.normal,
                ridge: turned,
            }),
            Tool::Pinch => plane().map(|plane| Kind::Pinch {
                normal: plane.normal,
                apart: turned,
            }),
            Tool::ClayStrips => plane().map(|plane| Kind::Clay {
                plane,
                over: sign * self.how.clay * radius,
            }),
            Tool::Mask => Some(Kind::Mask(sign)),
        };
        let Some(kind) = kind else {
            return Vec::new();
        };
        sculpt.touch(&Brush {
            at: self.at,
            radius,
            strength: self.how.strength,
            soft: self.how.soft,
            kind,
        })
    }
}
