//! Edges given a chamfer or a rounding.
//!
//! Not as the reference, which takes the triangles about the edges apart
//! and sews strips and corner patches in (MeshEdit.cpp `bevel_edges`):
//! here a body is laid along the chain, as wide as the chamfer, and taken
//! off the part by one exact boolean, or put to it in an inside corner,
//! which the reference leaves alone. What is not at the chain stays the
//! same, triangle for triangle, but for faces the boolean cuts anew.

use edge_measure::vec3::{Vec3, add, along, cross, dot, length, scale, sub, unit};
use edge_mesh::Mesh;
use edge_mesh::boolean::{self, Op};

use crate::select::{Chain, Grow, Seen};

/// `BevelMaxSegments`.
pub const MOST_SEGMENTS: u32 = 32;
/// An edge that bends by less, in degrees, is left (`min_dihedral_deg`).
const LEAST_BEND: f64 = 5.0;
/// How far the body stands out of the faces it is cut from, and into what
/// it is put to, in mm: well over what single precision can place.
const OVER: f64 = 0.02;
/// How far it goes into a wall it ends at, or stays short of a face it
/// ends in, so that no film is left there and none is made.
const FILM: f64 = 0.001;
/// How much of a face an edge may take, the rest being for the edge
/// across (`clamp_fraction`).
const SHARE: f64 = 0.5;
/// How much of an edge the turns at its ends may take off.
const TURNS: f64 = 0.95;
/// The narrowest chamfer that is made.
const LEAST_WIDTH: f64 = 0.01;

/// `BevelParams`.
#[derive(Clone, Copy, Debug)]
pub struct Bevel {
    /// How far from the edge it starts on either face, in mm.
    pub width: f64,
    /// How many flat pieces it is made of: one is a chamfer.
    pub segments: u32,
}

#[derive(Clone, Debug)]
pub struct Beveled {
    pub mesh: Mesh,
    /// How wide it is: less than asked for where there is no room.
    pub width: f64,
}

/// Why no chamfer was made (`BevelStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BevelError {
    /// An edge of it is not between two faces.
    Edges,
    /// The faces at an edge hardly turn from one another.
    Flat,
    /// Outside and inside corners in one chain.
    Mixed,
    /// There is no room for it.
    Small,
    /// No whole body came of it.
    Failed,
}

/// One edge of the chain, the way the chain runs.
struct Run {
    from: Vec3,
    way: Vec3,
    long: f64,
    /// Into the face on its left and on its right, square to the edge.
    into: [Vec3; 2],
    /// The way those faces look.
    out: [Vec3; 2],
    /// Their triangles.
    on: [u32; 2],
    outside: bool,
}

fn runs(seen: &Seen, chain: &Chain) -> Result<Vec<Run>, BevelError> {
    let many = chain.corners.len();
    let mirrored = seen.placed.is_mirrored();
    let mut runs = Vec::with_capacity(chain.edges.len());
    for (at, &edge) in chain.edges.iter().enumerate() {
        let whole = seen.edges.get(edge as usize).ok_or(BevelError::Edges)?;
        if whole.count != 2 || at >= many {
            return Err(BevelError::Edges);
        }
        let ends = [chain.corners[at], chain.corners[(at + 1) % many]];
        // The triangle that runs the edge the chain's way has it on its
        // left, seen from outside; in a mirrored part on its right.
        let same = |t: &u32| {
            let ids = seen.mesh.triangles[*t as usize];
            (0..3).any(|k| [ids[k], ids[(k + 1) % 3]] == ends)
        };
        let [a, b] = whole.faces;
        let (left, right) = if same(&a) != mirrored { (a, b) } else { (b, a) };
        let [from, to] = ends.map(|end| seen.at[end as usize]);
        let way = unit(sub(to, from)).ok_or(BevelError::Edges)?;
        let out = [left, right].map(|t| seen.faces[t as usize]);
        let [Some(one), Some(two)] = out else {
            return Err(BevelError::Edges);
        };
        if seen.bend(edge).is_none_or(|bend| bend < LEAST_BEND) {
            return Err(BevelError::Flat);
        }
        let into = [cross(one, way), cross(way, two)];
        runs.push(Run {
            from,
            way,
            long: length(sub(to, from)),
            into,
            out: [one, two],
            on: [left, right],
            outside: dot(one, into[1]) < 0.0,
        });
    }
    if runs.iter().any(|run| run.outside != runs[0].outside) {
        return Err(BevelError::Mixed);
    }
    if runs.is_empty() {
        return Err(BevelError::Edges);
    }
    Ok(runs)
}

/// How far a face goes on from an edge into it, across all of its
/// triangles that lie flat.
fn room(run: &Run, side: usize, around: &[[Vec3; 2]], tries: &[f64]) -> f64 {
    let into = run.into[side];
    let mut least = f64::MAX;
    for part in tries {
        let from = along(run.from, run.way, run.long * part);
        for [a, b] in around {
            // Where the line from the edge into the face meets one about it.
            let flat = |p: Vec3| [dot(sub(p, from), run.way), dot(sub(p, from), into)];
            let ([ax, ay], [bx, by]) = (flat(*a), flat(*b));
            if (ax > 0.0) == (bx > 0.0) {
                continue;
            }
            let far = ay + (by - ay) * (ax / (ax - bx));
            // Not the edge itself, nor what starts at it.
            if far > 1e-4 {
                least = least.min(far);
            }
        }
    }
    least
}

/// The widest the chamfer can be, all along the chain alike: half of each
/// face beside it, and not so wide that the turns of the chain use up an
/// edge. The reference goes by the triangles beside the edge
/// (`solve_bevel_widths`), whose size says nothing on a face that is cut
/// finely.
fn widest(seen: &Seen, runs: &[Run], bends: &[Option<Vec3>]) -> f64 {
    let mut most = f64::MAX;
    let mut around: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    let mut faces: Vec<Vec<[Vec3; 2]>> = Vec::new();
    let tries: &[f64] = if runs.len() > 200 {
        &[0.5]
    } else {
        &[0.02, 0.5, 0.98]
    };
    for (at, run) in runs.iter().enumerate() {
        for side in 0..2 {
            let known = around.get(&run.on[side]).copied();
            let face = known.unwrap_or_else(|| {
                let grow = Grow::Flat { within: 1.0 };
                let whole = seen.region(run.on[side] as usize, grow);
                let list = whole.map_or(Vec::new(), |whole| whole.triangles);
                let within: std::collections::HashSet<u32> = list.iter().copied().collect();
                let mut lines = Vec::new();
                for &t in &list {
                    around.insert(t, faces.len());
                    for &edge in &seen.of[t as usize] {
                        let own = &seen.edges[edge as usize];
                        if own.count != 2 || own.faces.iter().any(|t| !within.contains(t)) {
                            lines.push(seen.ends(edge));
                        }
                    }
                }
                faces.push(lines);
                faces.len() - 1
            });
            most = most.min(SHARE * room(run, side, &faces[face], tries));
            // What the turns at its ends take off it for each mm of width.
            let shift = |turn: Option<Vec3>| {
                turn.map_or(0.0, |turn| {
                    -dot(run.into[side], turn) / dot(run.way, turn).max(1e-6)
                })
            };
            let less = shift(bends[at]) - shift(bends[at + 1]);
            if less > 1e-9 {
                most = most.min(TURNS * run.long / less);
            }
        }
    }
    most
}

/// The outline of the body across an edge, from the edge: the chamfer or
/// the arc from the left face to the right, then back outside of the part
/// (inside of it for an inside corner).
fn section(run: &Run, width: f64, segments: u32) -> Vec<Vec3> {
    let [one, two] = run.into;
    let half = length(cross(one, two)).atan2(dot(one, two)) / 2.0;
    let middle = unit(add(one, two)).unwrap_or(one);
    let mut points = vec![scale(one, width)];
    if segments > 1 {
        // Round about the point both faces are touched from.
        let centre = scale(middle, width / half.cos());
        let (from, to) = (
            sub(scale(one, width), centre),
            sub(scale(two, width), centre),
        );
        let whole = length(cross(from, to)).atan2(dot(from, to));
        for step in 1..segments {
            let part = f64::from(step) / f64::from(segments);
            let (a, b) = (((1.0 - part) * whole).sin(), (part * whole).sin());
            let arm = scale(add(scale(from, a), scale(to, b)), 1.0 / whole.sin());
            points.push(add(centre, arm));
        }
    }
    points.push(scale(two, width));
    let over = if run.outside { OVER } else { -OVER };
    let [out, beside] = run.out;
    points.push(along(scale(two, width), beside, over));
    points.push(scale(add(out, beside), over / (1.0 + dot(out, beside))));
    points.push(along(scale(one, width), out, over));
    points
}

/// How far on each line of the body goes past an end of the chain, `way`
/// pointing out of it: through the faces that end there, up to a wall
/// that stands there. An inside corner's ends the other way round.
fn past(seen: &Seen, corner: u32, run: &Run, way: Vec3, points: &[Vec3]) -> Vec<f64> {
    let mut on = vec![0.0_f64; points.len()];
    let mut to = vec![f64::MAX; points.len()];
    for (t, ids) in seen.mesh.triangles.iter().enumerate() {
        if !ids.contains(&corner) {
            continue;
        }
        let Some(out) = seen.faces[t] else {
            continue;
        };
        // The faces the chain runs between do not end it.
        if run.out.iter().any(|own| dot(*own, out) > 0.9998) {
            continue;
        }
        let facing = dot(out, way);
        if facing.abs() < 0.05 {
            continue;
        }
        let through = (facing > 0.0) == run.outside;
        let over = match (run.outside, through) {
            (_, true) => OVER,
            (true, false) => FILM,
            (false, false) => -FILM,
        };
        for (at, point) in points.iter().enumerate() {
            let meets = -dot(out, *point) / facing;
            if through {
                on[at] = on[at].max(meets + over);
            } else {
                to[at] = to[at].min(meets + over);
            }
        }
    }
    on.iter().zip(to).map(|(on, to)| on.min(to)).collect()
}

/// The part with a chamfer or a rounding along a chain (`bevel_chain`).
pub fn bevel(seen: &Seen, chain: &Chain, how: &Bevel) -> Result<Beveled, BevelError> {
    if !how.width.is_finite() || how.width <= 0.0 {
        return Err(BevelError::Small);
    }
    let runs = runs(seen, chain)?;
    let many = runs.len();
    // The planes the pieces of the body meet in, by the corner before each
    // edge; none at an end.
    let bends: Vec<Option<Vec3>> = (0..=many)
        .map(|at| {
            let (before, after) = match (chain.closed, at) {
                (true, _) => (&runs[(at + many - 1) % many], &runs[at % many]),
                (false, _) if at == 0 || at == many => return None,
                (false, _) => (&runs[at - 1], &runs[at]),
            };
            unit(add(before.way, after.way))
        })
        .collect();
    let width = how.width.min(widest(seen, &runs, &bends));
    if width < LEAST_WIDTH.min(how.width) {
        return Err(BevelError::Small);
    }
    let segments = how.segments.clamp(1, MOST_SEGMENTS);
    let sections: Vec<Vec<Vec3>> = (runs.iter())
        .map(|run| section(run, width, segments))
        .collect();
    let round = sections[0].len();

    // The body's outline at each corner of the chain.
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(many + 1);
    for at in 0..if chain.closed { many } else { many + 1 } {
        let corner = seen.at[chain.corners[at] as usize];
        let ring = match bends[at] {
            Some(turn) => {
                let meet = |run: &Run, point: Vec3| {
                    let on = -dot(point, turn) / dot(run.way, turn);
                    along(point, run.way, on)
                };
                let before = (at + many - 1) % many;
                (0..round)
                    .map(|k| {
                        let one = meet(&runs[before], sections[before][k]);
                        let two = meet(&runs[at], sections[at][k]);
                        add(corner, scale(add(one, two), 0.5))
                    })
                    .collect()
            }
            None => {
                let run = &runs[at.min(many - 1)];
                let way = scale(run.way, if at == 0 { -1.0 } else { 1.0 });
                let points = &sections[at.min(many - 1)];
                (past(seen, chain.corners[at], run, way, points).iter())
                    .zip(points)
                    .map(|(on, point)| add(corner, along(*point, way, *on)))
                    .collect()
            }
        };
        rings.push(ring);
    }
    let body = laid(seen, &rings, chain.closed).ok_or(BevelError::Failed)?;
    let op = if runs[0].outside {
        Op::Difference
    } else {
        Op::Union
    };
    let mesh = boolean::boolean(&seen.mesh, &body, op).map_err(|_| BevelError::Failed)?;
    if mesh.triangles.is_empty() {
        return Err(BevelError::Failed);
    }
    Ok(Beveled { mesh, width })
}

/// The body through all the rings, in the part's own frame.
fn laid(seen: &Seen, rings: &[Vec<Vec3>], closed: bool) -> Option<Mesh> {
    let back = seen.placed.inverse()?;
    let round = rings.first()?.len() as u32;
    let mut mesh = Mesh::default();
    for point in rings.iter().flatten() {
        mesh.vertices.push(back.apply(*point).map(|c| c as f32));
    }
    let many = rings.len() as u32;
    for at in 0..if closed { many } else { many - 1 } {
        let next = (at + 1) % many;
        for k in 0..round {
            let l = (k + 1) % round;
            let [a, b] = [at * round + k, at * round + l];
            let [c, d] = [next * round + l, next * round + k];
            mesh.triangles.extend([[a, b, c], [a, c, d]]);
        }
    }
    if !closed {
        // The outline is not convex where it is an arc: its ends are cut
        // from the outer corner, which sees all of it.
        let eye = round - 2;
        let last = (many - 1) * round;
        for k in 0..round {
            let l = (k + 1) % round;
            if k != eye && l != eye {
                mesh.triangles.push([eye, l, k]);
                mesh.triangles.push([last + eye, last + k, last + l]);
            }
        }
    }
    if mesh.signed_volume() < 0.0 {
        for triangle in &mut mesh.triangles {
            triangle.swap(1, 2);
        }
    }
    Some(mesh)
}
