//! One touch of a brush (`SculptSession::apply`).

use edge_measure::vec3::{Vec3, add, along, dot, scale, sub, unit};

use crate::Sculpt;

/// "Preserve volume (Taubin)": a pass that shrinks, and one that lets out
/// again.
const TAUBIN: [f64; 2] = [0.6307, -0.6732];
/// How deep a crease is, as a part of the brush's radius.
const CREASE: f64 = 0.25;

/// A plane by a place on it and the way it faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub on: Vec3,
    pub normal: Vec3,
}

/// What a touch does to the corners under the brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Moved along: "Grab", and "Snake Hook" with a brush that goes along.
    Move(Vec3),
    /// Moved along, but only within the surface: "Nudge".
    Slide(Vec3),
    /// Out by so many millimetres, or in: "Inflate", "Deflate".
    Swell(f64),
    /// "Smooth", or with the volume kept.
    Smooth { keep: bool },
    /// To the plane that lies through the surface facing `normal`; only up
    /// to it with `fill`.
    Flatten { normal: Vec3, fill: bool },
    /// A valley, or a ridge.
    Crease { normal: Vec3, ridge: bool },
    /// Together about the brush's middle, or apart.
    Pinch { normal: Vec3, apart: bool },
    /// Up to so far over the plane, or down to so far under it: "Clay
    /// Strips".
    Clay { plane: Plane, over: f64 },
    /// Held by so much more, or less: "Mask".
    Mask(f64),
}

/// A brush put to a place in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub at: Vec3,
    pub radius: f64,
    /// 0 to 1.
    pub strength: f64,
    /// Weaker to the rim.
    pub soft: bool,
    pub kind: Kind,
}

/// A corner "Grab" has hold of, how much it goes along, and where it was.
pub(crate) struct Held {
    corner: u32,
    weight: f64,
    from: Vec3,
}

/// 1 in the middle, 0 from the rim on, level at both (`falloff_weight`).
pub fn falloff(far: f64, radius: f64) -> f64 {
    if radius <= 0.0 || far >= radius {
        return 0.0;
    }
    let t = 1.0 - (far * far) / (radius * radius);
    t * t
}

impl Sculpt {
    /// The plane through the surface under a brush, facing as it does in
    /// the mean (`fit_plane`). None where there is no surface, or one that
    /// faces all ways alike.
    pub fn plane(&self, at: Vec3, radius: f64, soft: bool) -> Option<Plane> {
        self.fitted(&self.within(at, radius), radius, soft)
    }

    fn fitted(&self, under: &[(u32, f64)], radius: f64, soft: bool) -> Option<Plane> {
        let (mut on, mut normal, mut weights) = ([0.0; 3], [0.0; 3], 0.0);
        for &(corner, far) in under {
            let weight = if soft { falloff(far, radius) } else { 1.0 };
            on = along(on, self.at[corner as usize], weight);
            normal = along(normal, self.normals[corner as usize], weight);
            weights += weight;
        }
        if weights <= 0.0 {
            return None;
        }
        Some(Plane {
            on: scale(on, 1.0 / weights),
            normal: unit(normal)?,
        })
    }

    /// Puts the brush to the part once. Answers the triangles that changed:
    /// their shape, or for a mask how they are held.
    pub fn touch(&mut self, brush: &Brush) -> Vec<u32> {
        let Brush { at, radius, .. } = *brush;
        let sound = |v: Vec3| v.iter().all(|c| c.is_finite());
        if !sound(at) || !radius.is_finite() || !brush.strength.is_finite() {
            return Vec::new();
        }
        let mut under = self.within(at, radius);
        // A mask can be taken off again where it is full.
        let masking = matches!(brush.kind, Kind::Mask(_));
        if !masking {
            under.retain(|(corner, _)| self.masks.free(*corner as usize) > 0.0);
        }
        let weights: Vec<f64> = (under.iter())
            .map(|&(corner, far)| {
                let weight = if brush.soft {
                    falloff(far, radius)
                } else {
                    1.0
                };
                let free = if masking {
                    1.0
                } else {
                    self.masks.free(corner as usize)
                };
                brush.strength.clamp(0.0, 1.0) * weight * free
            })
            .collect();
        let each = || {
            under
                .iter()
                .map(|(corner, _)| *corner as usize)
                .zip(weights.iter().copied())
        };
        let aside = |v: Vec3, normal: Vec3| {
            let from = sub(v, at);
            along(from, normal, -dot(from, normal))
        };
        let to: Vec<Vec3> = match brush.kind {
            Kind::Move(by) => each().map(|(c, w)| along(self.at[c], by, w)).collect(),
            Kind::Slide(by) => each()
                .map(|(c, w)| {
                    let normal = self.normals[c];
                    along(self.at[c], along(by, normal, -dot(by, normal)), w)
                })
                .collect(),
            Kind::Swell(by) => each()
                .map(|(c, w)| along(self.at[c], self.normals[c], w * by))
                .collect(),
            Kind::Flatten { normal, fill } => {
                let Some(plane) = self.fitted(&under, radius, brush.soft) else {
                    return Vec::new();
                };
                each()
                    .map(|(c, w)| {
                        let over = dot(sub(self.at[c], plane.on), normal);
                        if fill && over >= 0.0 {
                            return self.at[c];
                        }
                        along(self.at[c], normal, -w * over)
                    })
                    .collect()
            }
            Kind::Crease { normal, ridge } => {
                let deep = if ridge { CREASE } else { -CREASE } * radius;
                each()
                    .map(|(c, w)| {
                        let v = along(self.at[c], aside(self.at[c], normal), -w);
                        along(v, normal, w * deep)
                    })
                    .collect()
            }
            Kind::Pinch { normal, apart } => {
                let sign = if apart { 1.0 } else { -1.0 };
                each()
                    .map(|(c, w)| along(self.at[c], aside(self.at[c], normal), sign * w))
                    .collect()
            }
            Kind::Clay { plane, over } => each()
                .map(|(c, w)| {
                    let by = over - dot(sub(self.at[c], plane.on), plane.normal);
                    // Only built up, or only carved.
                    if by * over <= 0.0 {
                        return self.at[c];
                    }
                    along(self.at[c], plane.normal, w * by)
                })
                .collect(),
            Kind::Smooth { keep } => {
                self.smooth(&under, &weights, if keep { &TAUBIN } else { &TAUBIN[..1] })
            }
            Kind::Mask(by) => {
                self.masks.painted.resize(self.at.len(), 1.0);
                for ((corner, _), weight) in under.iter().zip(&weights) {
                    let free = &mut self.masks.painted[*corner as usize];
                    *free = (f64::from(*free) - weight * by).clamp(0.0, 1.0) as f32;
                }
                return self.touched(&under);
            }
        };
        self.put(&under, to)
    }

    /// Corners put to where a brush has them. Answers the triangles about
    /// them.
    fn put(&mut self, under: &[(u32, f64)], to: Vec<Vec3>) -> Vec<u32> {
        for ((corner, _), to) in under.iter().zip(to) {
            let corner = *corner as usize;
            if to.iter().all(|c| c.is_finite()) && to != self.at[corner] {
                self.at[corner] = to;
                self.moved[corner] = true;
            }
        }
        let changed = self.touched(under);
        // How a corner faces hangs on every triangle about it.
        let mut corners: Vec<u32> = (changed.iter())
            .flat_map(|t| self.mesh.triangles[*t as usize])
            .collect();
        corners.sort_unstable();
        corners.dedup();
        for corner in corners {
            self.normals[corner as usize] = self.normal(corner as usize);
        }
        changed
    }

    /// Takes hold of what is under a brush.
    ///
    /// The reference means to hold on to it too, but looks for what is
    /// under the brush at every touch, which goes along by the whole drag
    /// where the surface goes by "Strength" of it: below 100 % it slips off
    /// after a fraction of the brush's size.
    pub(crate) fn hold(&self, at: Vec3, radius: f64, strength: f64, soft: bool) -> Vec<Held> {
        (self.within(at, radius).into_iter())
            .map(|(corner, far)| {
                let weight = if soft { falloff(far, radius) } else { 1.0 };
                let free = self.masks.free(corner as usize);
                Held {
                    corner,
                    weight: strength.clamp(0.0, 1.0) * weight * free,
                    from: self.at[corner as usize],
                }
            })
            .filter(|held| held.weight > 0.0)
            .collect()
    }

    /// Moves what is held to `by` from where it was taken hold of.
    pub(crate) fn pull(&mut self, held: &[Held], by: Vec3) -> Vec<u32> {
        let under: Vec<(u32, f64)> = held.iter().map(|held| (held.corner, 0.0)).collect();
        let to = held.iter().map(|held| along(held.from, by, held.weight));
        self.put(&under, to.collect())
    }

    /// Each corner drawn to the middle of those it has an edge with, all
    /// from where they were.
    fn smooth(&mut self, under: &[(u32, f64)], weights: &[f64], passes: &[f64]) -> Vec<Vec3> {
        let was: Vec<Vec3> = under.iter().map(|(c, _)| self.at[*c as usize]).collect();
        let mut to = was.clone();
        let mut ring = Vec::new();
        for by in passes {
            for (k, (corner, _)) in under.iter().enumerate() {
                ring.clear();
                ring.extend(
                    (self.triangles_about(*corner as usize).iter())
                        .flat_map(|t| self.mesh.triangles[*t as usize])
                        .filter(|other| other != corner),
                );
                ring.sort_unstable();
                ring.dedup();
                if ring.is_empty() {
                    continue;
                }
                let sum = (ring.iter()).fold([0.0; 3], |sum, c| add(sum, self.at[*c as usize]));
                let middle = scale(sum, 1.0 / ring.len() as f64);
                let at = self.at[*corner as usize];
                to[k] = along(at, sub(middle, at), weights[k] * by);
            }
            for ((corner, _), to) in under.iter().zip(&to) {
                self.at[*corner as usize] = *to;
            }
        }
        // `touch` moves them, and marks what it moves.
        for ((corner, _), was) in under.iter().zip(was) {
            self.at[*corner as usize] = was;
        }
        to
    }

    /// The triangles about these corners, each once, in their order.
    pub(crate) fn touched(&mut self, under: &[(u32, f64)]) -> Vec<u32> {
        self.step += 1;
        let mut touched = Vec::new();
        for (corner, _) in under {
            let corner = *corner as usize;
            for &t in &self.about[self.starts[corner] as usize..self.starts[corner + 1] as usize] {
                if std::mem::replace(&mut self.met[t as usize], self.step) != self.step {
                    touched.push(t);
                }
            }
        }
        touched.sort_unstable();
        touched
    }
}
