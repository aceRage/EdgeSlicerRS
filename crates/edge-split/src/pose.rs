//! Which way up a part prints best, and what a click on the plan points at
//! (SplitToVolume.cpp `split_choose_lay_flat`, `split_pick`).

use edge_geom::Point2;
use edge_mesh::{Mesh, Transform};

use crate::{
    Box3, LEAST_CONTACT_AREA, POS_EPS, Plan, cross, dot, norm, outline,
    section::{u_axis, v_axis},
    sub,
};

/// The area of the triangles that hang over more than `threshold` degrees
/// from upright, `mesh` turned by `turn`, and of those that lie on the bed,
/// in mm².
pub fn overhang_area(mesh: &Mesh, turn: &Transform, threshold: f64) -> [f64; 2] {
    let turned: Vec<[f64; 3]> = mesh
        .vertices
        .iter()
        .map(|v| turn.apply(v.map(f64::from)))
        .collect();
    let bed = turned.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min) + 1e-2;
    let limit = -threshold.to_radians().sin();
    let (mut hanging, mut lying) = (0.0, 0.0);
    for t in &mesh.triangles {
        let [a, b, c] = t.map(|v| turned[v as usize]);
        let n = cross(sub(b, a), sub(c, a));
        let long = norm(n);
        if long <= 0.0 {
            continue;
        }
        let down = n[2] / long;
        if down >= limit - 1e-9 {
            continue;
        }
        if a[2].max(b[2]).max(c[2]) > bed {
            hanging += 0.5 * long;
        } else if down < -0.999 {
            lying += 0.5 * long;
        }
    }
    [hanging, lying]
}

/// How a part is laid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaidFlat {
    /// None: it stays as it stands.
    pub turn: Option<Transform>,
    /// The face it was laid on, outward, before the turn.
    pub normal: Option<[f64; 3]>,
    pub overhang: f64,
    pub contact: f64,
    pub fits: bool,
}

/// The least turn that takes the direction `from` to straight down.
fn turned_down(from: [f64; 3]) -> Transform {
    let to = [0.0, 0.0, -1.0];
    let c = dot(from, to);
    let mut out = Transform::IDENTITY;
    if c < -1.0 + 1e-12 {
        // Upside down: half a turn about x.
        out.rows[1][1] = -1.0;
        out.rows[2][2] = -1.0;
        return out;
    }
    let v = cross(from, to);
    let k = 1.0 / (1.0 + c);
    // Column by column: the image of each axis (Rodrigues).
    for (axis, row) in out.rows.iter_mut().take(3).enumerate() {
        let mut e = [0.0; 3];
        e[axis] = 1.0;
        let across = cross(v, e);
        let twice = cross(v, across);
        *row = std::array::from_fn(|i| e[i] + across[i] + k * twice[i]);
    }
    out
}

fn quarter_turn() -> Transform {
    let mut out = Transform::IDENTITY;
    out.rows[0] = [0.0, 1.0, 0.0];
    out.rows[1] = [-1.0, 0.0, 0.0];
    out
}

#[derive(Clone, Copy)]
struct Pose {
    turn: Option<Transform>,
    normal: Option<[f64; 3]>,
    current: bool,
    overhang: f64,
    contact: f64,
    fits: bool,
}

impl Pose {
    fn new(
        mesh: &Mesh,
        turn: Option<Transform>,
        normal: Option<[f64; 3]>,
        usable: Option<[f64; 3]>,
    ) -> Self {
        let mut turn = turn;
        let by = turn.unwrap_or(Transform::IDENTITY);
        let [overhang, contact] = overhang_area(mesh, &by, 45.0);
        let mut bounds = Box3::default();
        for v in &mesh.vertices {
            bounds.add(by.apply(v.map(f64::from)));
        }
        let size = bounds.size();
        let within = |x: usize, y: usize, usable: [f64; 3]| {
            size[2] <= usable[2] + POS_EPS
                && size[x] <= usable[0] + POS_EPS
                && size[y] <= usable[1] + POS_EPS
        };
        let fits = match usable {
            None => true,
            Some(usable) if within(0, 1, usable) => true,
            Some(usable) if within(1, 0, usable) => {
                turn = Some(by.then(&quarter_turn()));
                true
            }
            _ => false,
        };
        Self {
            turn,
            normal,
            current: false,
            overhang,
            contact,
            fits,
        }
    }
}

/// How to lay a part: on the one of its cut faces (`normals`, outward) that
/// leaves the least overhang, or as it is where it stands on a flat base
/// already. Poses within 1 mm² or 1 % tie, and the larger base wins, then
/// the part as it is. A pose must fit `usable`, turned a quarter where that
/// helps; with none that does the part is left alone.
pub fn lay_flat(mesh: &Mesh, normals: &[[f64; 3]], usable: Option<[f64; 3]>) -> LaidFlat {
    let mut current = Pose::new(mesh, None, None, usable);
    current.current = true;
    let mut out = LaidFlat {
        turn: None,
        normal: None,
        overhang: current.overhang,
        contact: current.contact,
        fits: current.fits,
    };
    if mesh.triangles.is_empty() {
        return out;
    }
    let stands = current.contact >= LEAST_CONTACT_AREA;
    let mut poses = Vec::new();
    if stands {
        poses.push(current);
    }
    let mut seen: Vec<[f64; 3]> = Vec::new();
    for normal in normals {
        let long = norm(*normal);
        if long < 1e-9 {
            continue;
        }
        let normal = normal.map(|x| x / long);
        if seen.iter().any(|s| norm(sub(*s, normal)) < 1e-6) {
            continue;
        }
        seen.push(normal);
        if norm(sub(normal, [0.0, 0.0, -1.0])) < 1e-9 {
            // It rests on this face as it is.
            if !stands {
                poses.push(Pose {
                    normal: Some(normal),
                    ..current
                });
            }
        } else {
            poses.push(Pose::new(
                mesh,
                Some(turned_down(normal)),
                Some(normal),
                usable,
            ));
        }
    }
    poses.retain(|pose| pose.fits);
    let least = poses
        .iter()
        .map(|pose| pose.overhang)
        .fold(f64::INFINITY, f64::min);
    let tie = (0.01 * least).max(1.0);
    let mut best: Option<&Pose> = None;
    for pose in poses.iter().filter(|pose| pose.overhang <= least + tie) {
        if best.is_none_or(|best| {
            pose.contact > best.contact + 1e-6
                || ((pose.contact - best.contact).abs() <= 1e-6 && pose.current && !best.current)
        }) {
            best = Some(pose);
        }
    }
    if let Some(best) = best {
        out = LaidFlat {
            turn: best.turn,
            normal: best.normal,
            overhang: best.overhang,
            contact: best.contact,
            fits: best.fits,
        };
    }
    out
}

/// What a click points at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PickTarget {
    /// A dowel ([`Plan::sites`]).
    Site { site: usize, at: [f64; 3] },
    /// The material of a cut face, of a pair of pieces.
    Face {
        plane: usize,
        mate: usize,
        at: [f64; 3],
    },
}

/// What a click along a ray points at: the nearest dowel it goes through,
/// else the nearest material on a plane. The planes lie inside the model,
/// so its surface is not in the way.
pub fn pick(plan: &Plan, origin: [f64; 3], toward: [f64; 3]) -> Option<PickTarget> {
    let long = norm(toward);
    if long < 1e-12 {
        return None;
    }
    let toward = toward.map(|x| x / long);
    let meets = |axis: usize, at: f64| {
        if toward[axis].abs() < 1e-9 {
            return None;
        }
        let t = (at - origin[axis]) / toward[axis];
        (t >= 0.0).then(|| {
            let mut p: [f64; 3] = std::array::from_fn(|k| origin[k] + t * toward[k]);
            p[axis] = at;
            (t, p)
        })
    };
    let mut best: Option<(f64, PickTarget)> = None;
    for (index, site) in plan.sites.iter().enumerate() {
        let axis = plan.planes[site.plane].axis;
        if let Some((t, at)) = meets(axis, site.at[axis])
            && norm(sub(at, site.at)) <= site.footprint.max(1.0)
            && best.is_none_or(|(nearest, _)| t < nearest)
        {
            best = Some((t, PickTarget::Site { site: index, at }));
        }
    }
    if best.is_none() {
        for (index, mate) in plan.mates.iter().enumerate() {
            let plane = plan.faces[mate.face].plane;
            let axis = plan.planes[plane].axis;
            if let Some((t, at)) = meets(axis, plan.planes[plane].at)
                && best.is_none_or(|(nearest, _)| t < nearest)
            {
                let p = Point2::from_mm(at[u_axis(axis)], at[v_axis(axis)]);
                if mate.patches.iter().any(|patch| outline::holds(patch, p)) {
                    let mate = index;
                    best = Some((t, PickTarget::Face { plane, mate, at }));
                }
            }
        }
    }
    best.map(|(_, target)| target)
}
