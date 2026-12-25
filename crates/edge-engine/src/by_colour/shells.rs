//! The closed shells painted areas are made solid with
//! (ColorSplitShell.cpp).
//!
//! An area of one colour is taken apart where the surface bends sharply:
//! each smooth patch is a shell, its painted face, a copy of it further in,
//! and walls between the two. How the walls go down depends on what lies
//! beside: mitred at an edge shared with another face, straight at an inner
//! corner and beside the same colour, a wall stack in from the edge under a
//! painted top. No shell goes past the middle of the part.

use edge_clip::Join;
use edge_geom::{Point2, Polygon, scaled};
use edge_mesh::Mesh;
use edge_mesh::boolean::check::is_closed;
use edge_mesh::boolean::{BooleanError, Op, Solid};
use edge_mesh::raycast::Tree;
use edge_mesh::split::neighbours;
use rayon::prelude::*;
use rustc_hash::FxHashMap;

use super::{Depths, Surface};

type V = [f64; 3];

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn times(a: V, by: f64) -> V {
    a.map(|c| c * by)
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
fn length(a: V) -> f64 {
    dot(a, a).sqrt()
}
/// None for one of no length.
fn unit(a: V) -> Option<V> {
    let long = length(a);
    (long > 0.0).then(|| times(a, 1.0 / long))
}

/// Two triangles are of one patch where the surface bends less than 30°:
/// a cylinder of 36 sides stays whole, a boss is parted from its top.
const SMOOTH: f64 = 0.866_025_4;
/// Less bent than 15° is no edge.
const FLAT: f64 = 0.965_925_83;
/// How far the wedges that meet in one corner only are moved apart.
const APART: f64 = 1e-3;
/// How much further a corner may go in than the depth asked for: at the
/// tip of a needle the mitre has no end.
const MITRE_IN: f64 = 4.0;
const MITRE_DOWN: f64 = 0.5;

/// A corner of the surface in one of the wedges of an area that meet there.
type Corner = (u32, u32);

/// The surface with what every shell is worked out from.
struct Ground<'a> {
    triangles: &'a [[u32; 3]],
    states: &'a [u8],
    points: Vec<V>,
    beside: Vec<[Option<u32>; 3]>,
    /// The way each triangle faces; nothing for one of no area.
    facing: Vec<V>,
    /// The way the surface faces at each corner, each triangle counted by
    /// its angle there.
    normals: Vec<V>,
    /// How far in from each corner the middle of the part is.
    room: Vec<f64>,
    tree: &'a Tree,
    depths: Depths,
}

/// An area made one shell: triangles of one colour, and how deep it goes
/// at most where it is a flat top or bottom.
struct Area {
    state: u8,
    triangles: Vec<u32>,
    cap: Option<f64>,
}

/// The solids that make up what is painted, each with its colour.
///
/// DIFFERS FROM THE REFERENCE where a shell is not sound. A colour that goes
/// in deeper than a rounding's radius folds over itself there; the reference
/// then makes the whole area shallower, down to a layer, and leaves it out
/// where that does not help, so that one small rounding is enough for a
/// painted wall not to be split at all. Here an area that is not sound is
/// taken in halves until what folds is alone, and that, triangle by
/// triangle, as the hull of what it covers: as deep as asked all over.
pub(super) fn build(
    surface: &Surface,
    tree: &Tree,
    depths: Depths,
) -> Result<Vec<(u8, Solid)>, BooleanError> {
    let ground = Ground::of(surface, tree, depths);
    let areas = ground.areas();
    let mut area_of = vec![usize::MAX; ground.triangles.len()];
    for (at, area) in areas.iter().enumerate() {
        for &triangle in &area.triangles {
            area_of[triangle as usize] = at;
        }
    }
    let solids: Vec<Option<(u8, Solid)>> = (areas.par_iter().enumerate())
        .map(|(at, area)| {
            let within = |triangle: u32| area_of[triangle as usize] == at;
            let solid = Shell::of(&ground, area, &within).solid()?;
            Ok(solid.map(|solid| (area.state, solid)))
        })
        .collect::<Result<_, BooleanError>>()?;
    Ok(solids.into_iter().flatten().collect())
}

impl<'a> Ground<'a> {
    fn of(surface: &'a Surface, tree: &'a Tree, depths: Depths) -> Self {
        let triangles = &surface.mesh.triangles[..];
        let points: Vec<V> = (surface.mesh.vertices.iter())
            .map(|vertex| vertex.map(f64::from))
            .collect();
        let corners = |t: &[u32; 3]| t.map(|v| points[v as usize]);
        let facing: Vec<V> = (triangles.iter())
            .map(|t| {
                let [a, b, c] = corners(t);
                unit(cross(sub(b, a), sub(c, a))).unwrap_or_default()
            })
            .collect();
        let mut normals = vec![V::default(); points.len()];
        for (t, facing) in triangles.iter().zip(&facing) {
            let at = corners(t);
            for k in 0..3 {
                let (u, w) = (sub(at[(k + 1) % 3], at[k]), sub(at[(k + 2) % 3], at[k]));
                let (Some(u), Some(w)) = (unit(u), unit(w)) else {
                    continue;
                };
                let angle = dot(u, w).clamp(-1.0, 1.0).acos();
                let normal = &mut normals[t[k] as usize];
                *normal = add(*normal, times(*facing, angle));
            }
        }
        for normal in &mut normals {
            *normal = unit(*normal).unwrap_or_default();
        }
        let mut ground = Ground {
            triangles,
            states: &surface.states,
            beside: neighbours(&surface.mesh),
            facing,
            normals,
            room: Vec::new(),
            points,
            tree,
            depths,
        };
        ground.room = (0..ground.points.len())
            .map(|v| ground.room_along(ground.points[v], ground.normals[v]))
            .collect();
        ground
    }

    /// Half of how thick the part is from a point of its surface straight
    /// in, against `way`, and a hair less (`half_thickness_along`).
    fn room_along(&self, at: V, way: V) -> f64 {
        const IN: f64 = 1e-3;
        let from = sub(at, times(way, IN));
        let range = (5.0 * IN, f64::INFINITY);
        match self.tree.hit(from, times(way, -1.0), range, &|_| true) {
            Some(hit) => ((hit.t + IN) / 2.0 - 0.002).max(0.0),
            // Along the surface, there is nothing across.
            None if self.depths.depth.is_none() => self.depths.wall_stack,
            None => f64::INFINITY,
        }
    }

    /// How deep a corner goes before anything of the area is looked at.
    fn depth(&self, v: u32) -> f64 {
        let room = self.room[v as usize];
        self.depths.depth.map_or(room, |depth| depth.min(room))
    }

    fn smooth(&self, a: u32, b: u32) -> bool {
        dot(self.facing[a as usize], self.facing[b as usize]) > SMOOTH
    }

    /// The stretches `members` fall into, going from one to the next across
    /// smooth edges (`connected_components`).
    fn stretches(&self, members: &[u32], left: &mut [bool]) -> Vec<Vec<u32>> {
        for &t in members {
            left[t as usize] = true;
        }
        let mut out = Vec::new();
        for &seed in members {
            if !std::mem::take(&mut left[seed as usize]) {
                continue;
            }
            let mut found = vec![seed];
            let mut next = 0;
            while let Some(&at) = found.get(next) {
                next += 1;
                for other in self.beside[at as usize].into_iter().flatten() {
                    if left[other as usize] && self.smooth(at, other) {
                        left[other as usize] = false;
                        found.push(other);
                    }
                }
            }
            found.sort_unstable();
            out.push(found);
        }
        out
    }

    /// The areas shells are built on, colour by colour.
    fn areas(&self) -> Vec<Area> {
        let mut of_state: std::collections::BTreeMap<u8, Vec<u32>> = Default::default();
        for (at, &state) in self.states.iter().enumerate() {
            if state != 0 {
                of_state.entry(state).or_default().push(at as u32);
            }
        }
        let mut left = vec![false; self.states.len()];
        let mut out = Vec::new();
        for (state, members) in of_state {
            for patch in self.stretches(&members, &mut left) {
                out.extend((self.by_depth(patch, &mut left).into_iter()).map(
                    |(triangles, cap)| Area {
                        state,
                        triangles,
                        cap,
                    },
                ));
            }
        }
        out
    }

    /// A patch's flat tops and bottoms, each with how deep it goes (as deep
    /// as the solid layers behind it), and what is left of it
    /// (`classify_depth_groups`). A strip less than three wall stacks wide
    /// is walls through and through, and goes as deep as the walls beside.
    fn by_depth(&self, patch: Vec<u32>, left: &mut [bool]) -> Vec<(Vec<u32>, Option<f64>)> {
        let Depths {
            depth,
            wall_stack,
            cap_top,
            cap_bottom,
            layer,
        } = self.depths;
        let Some(depth) = depth.filter(|depth| wall_stack > 0.0 && *depth >= wall_stack) else {
            return vec![(patch, None)];
        };
        let slope = layer / (3.0 * wall_stack);
        let level = 1.0 / (1.0 + slope * slope).sqrt();
        let mut out = Vec::new();
        for (up, cap) in [(1.0, cap_top), (-1.0, cap_bottom)] {
            if cap <= 0.0 || cap >= depth {
                continue;
            }
            let flat: Vec<u32> = (patch.iter().copied())
                .filter(|&t| up * self.facing[t as usize][2] > level)
                .collect();
            for stretch in self.stretches(&flat, left) {
                if self.survives(&stretch, [0.0, 0.0, 1.0], 1.5 * wall_stack) {
                    out.push((stretch, Some(cap)));
                }
            }
        }
        if out.is_empty() {
            return vec![(patch, None)];
        }
        let mut capped: Vec<u32> = out.iter().flat_map(|(area, _)| area).copied().collect();
        capped.sort_unstable();
        let rest: Vec<u32> = (patch.into_iter())
            .filter(|t| capped.binary_search(t).is_err())
            .collect();
        out.extend((self.stretches(&rest, left).into_iter()).map(|area| (area, None)));
        out
    }

    /// Whether anything of an area is left, seen along `axis`, with `by`
    /// taken off all round (`projection_survives`).
    fn survives(&self, area: &[u32], axis: V, by: f64) -> bool {
        let aside = match axis[0].abs() < 0.6 {
            true => [1.0, 0.0, 0.0],
            false => [0.0, 1.0, 0.0],
        };
        let Some(u) = unit(cross(axis, aside)) else {
            return false;
        };
        let w = cross(axis, u);
        let seen: Vec<Polygon> = (area.iter())
            .map(|&t| {
                let mut corners = self.triangles[t as usize].map(|v| {
                    let at = self.points[v as usize];
                    Point2::from_mm(dot(at, u), dot(at, w))
                });
                let [a, b, c] = corners;
                let across = (b.x - a.x) as f64 * (c.y - a.y) as f64
                    - (b.y - a.y) as f64 * (c.x - a.x) as f64;
                if across < 0.0 {
                    corners.reverse();
                }
                Polygon {
                    points: corners.to_vec(),
                }
            })
            .collect();
        (edge_clip::union(&seen))
            .and_then(|whole| edge_clip::offset(&whole, -scaled(by), Join::Miter { limit: 3.0 }))
            .is_ok_and(|left| !left.is_empty())
    }

    /// The way an area faces as a whole.
    fn faces(&self, area: &[u32]) -> V {
        let mut sum = V::default();
        for &t in area {
            let [a, b, c] = self.triangles[t as usize].map(|v| self.points[v as usize]);
            sum = add(sum, cross(sub(b, a), sub(c, a)));
        }
        unit(sum).unwrap_or([0.0, 0.0, 1.0])
    }
}

/// How a wall goes down from a corner on the outline of an area.
#[derive(Clone, Copy)]
enum Wall {
    /// Along the surface's own normal, a bend of one layer's depth in it.
    Plain,
    /// Straight against the way the area faces: at an inner corner, where a
    /// slanted wall would reach under the neighbour, and beside the same
    /// colour, whose own wall meets it there.
    Straight,
    /// Under a face more level than the one beside it, a painted top: a
    /// wall stack in from the edge first, so that the walls of the face
    /// beside it keep their colour, then straight down.
    Inset { way: V },
    /// Behind a face less level than the one beside it, a painted side
    /// under a top: a wall stack straight in, so that its walls keep their
    /// colour to the last layer, then along the normal.
    Stack,
}

/// What is known of a corner of an area.
struct At {
    /// The way the area faces there.
    faces: V,
    /// Whether it is on the outline, and how the wall goes down there.
    wall: Option<Wall>,
    /// How far in the middle is against [`At::faces`], for the walls that
    /// go that way.
    room: f64,
    /// How far it is moved from another wedge in the same place.
    nudge: V,
}

/// Where a corner's copies lie from it: the bend in the wall and the inner
/// face; the bend is none of its own where the two are one.
struct Offsets {
    bend: V,
    inner: V,
    bent: bool,
}

/// An area being made a shell.
struct Shell<'a> {
    ground: &'a Ground<'a>,
    area: &'a Area,
    /// The wedge each triangle is of at a corner where several meet.
    wedge_of: FxHashMap<(u32, u32), u32>,
    corners: FxHashMap<Corner, At>,
}

impl<'a> Shell<'a> {
    /// (`group_topology`)
    fn of(ground: &'a Ground<'a>, area: &'a Area, within: &dyn Fn(u32) -> bool) -> Self {
        // The outline's edges: the triangle, which edge of it, and what is
        // on the other side.
        let outline: Vec<(u32, usize, u32)> = (area.triangles.iter())
            .flat_map(|&t| (0..3).map(move |k| (t, k)))
            .filter_map(|(t, k)| {
                let other = ground.beside[t as usize][k]?;
                (!within(other)).then_some((t, k, other))
            })
            .collect();
        let ends = |t: u32, k: usize| {
            let corners = ground.triangles[t as usize];
            [corners[k], corners[(k + 1) % 3]]
        };
        let mut on_outline: FxHashMap<u32, u32> = FxHashMap::default();
        for &(t, k, _) in &outline {
            for v in ends(t, k) {
                *on_outline.entry(v).or_default() += 1;
            }
        }
        // Where the area meets itself in a corner only, each wedge of it
        // has a corner of its own.
        let mut wedge_of: FxHashMap<(u32, u32), u32> = FxHashMap::default();
        let mut wedges: FxHashMap<u32, u32> = FxHashMap::default();
        for &t in &area.triangles {
            for v in ground.triangles[t as usize] {
                if on_outline.get(&v).is_none_or(|&edges| edges <= 2)
                    || wedge_of.contains_key(&(v, t))
                {
                    continue;
                }
                let count = wedges.entry(v).or_default();
                let wedge = *count;
                *count += 1;
                wedge_of.insert((v, t), wedge);
                let mut left = vec![t];
                while let Some(at) = left.pop() {
                    for (k, other) in ground.beside[at as usize].into_iter().enumerate() {
                        let Some(other) = other.filter(|&other| within(other)) else {
                            continue;
                        };
                        if ends(at, k).contains(&v) && !wedge_of.contains_key(&(v, other)) {
                            wedge_of.insert((v, other), wedge);
                            left.push(other);
                        }
                    }
                }
            }
        }
        let corner = |v: u32, t: u32| (v, wedge_of.get(&(v, t)).copied().unwrap_or(0));

        let mut corners: FxHashMap<Corner, At> = FxHashMap::default();
        for &t in &area.triangles {
            for v in ground.triangles[t as usize] {
                let at = corners.entry(corner(v, t)).or_insert(At {
                    faces: V::default(),
                    wall: None,
                    room: f64::INFINITY,
                    nudge: V::default(),
                });
                at.faces = add(at.faces, ground.facing[t as usize]);
            }
        }
        for at in corners.values_mut() {
            at.faces = unit(at.faces).unwrap_or_default();
        }

        /// The outline as a corner on it sees it.
        #[derive(Default)]
        struct Seen {
            beyond: V,
            inwards: V,
            edges: u32,
            same: bool,
            shortest: f64,
        }
        let mut seen: Vec<(Corner, Seen)> = Vec::new();
        let mut place: FxHashMap<Corner, usize> = FxHashMap::default();
        for &(t, k, other) in &outline {
            let [a, b] = ends(t, k);
            let edge = sub(ground.points[b as usize], ground.points[a as usize]);
            let Some(inwards) = unit(cross(ground.facing[t as usize], edge)) else {
                continue;
            };
            for v in [a, b] {
                let key = corner(v, t);
                let index = *place.entry(key).or_insert_with(|| {
                    seen.push((
                        key,
                        Seen {
                            shortest: f64::INFINITY,
                            ..Seen::default()
                        },
                    ));
                    seen.len() - 1
                });
                let seen = &mut seen[index].1;
                seen.beyond = add(seen.beyond, ground.facing[other as usize]);
                seen.inwards = add(seen.inwards, inwards);
                seen.edges += 1;
                seen.same |= ground.states[other as usize] == area.state;
                seen.shortest = seen.shortest.min(length(edge));
            }
        }
        // Asked only where a painted top meets a side.
        let mut wide = None;
        for (key, seen) in seen {
            let at = corners.get_mut(&key).expect("it is a corner of the area");
            at.wall = Some(Wall::Plain);
            if wedges.contains_key(&key.0) {
                let by = APART.min(0.1 * seen.shortest);
                at.nudge = times(unit(seen.inwards).unwrap_or_default(), by);
            }
            if at.faces == V::default() {
                continue;
            }
            let beyond = unit(seen.beyond).zip(unit(seen.inwards));
            // At a corner the step in from both edges at once.
            let way = beyond.map_or(V::default(), |(_, inwards)| {
                let long = length(seen.inwards);
                times(inwards, (f64::from(seen.edges) / long).min(MITRE_IN))
            });
            let room = || {
                // Looked for a wall stack in, where the wall goes down: at
                // the edge itself it would graze the face beside it.
                let stack = ground.depths.wall_stack;
                let from = add(ground.points[key.0 as usize], times(way, stack));
                let from = (ground.tree.closest_point(from)).map_or(from, |(on, ..)| on);
                ground.room_along(from, at.faces)
            };
            let bent = beyond.filter(|(beyond, _)| dot(at.faces, *beyond) < FLAT);
            let inner = bent.is_some_and(|(beyond, inwards)| dot(beyond, inwards) > 0.0);
            let wall = if inner || seen.same {
                Wall::Straight
            } else if let Some((beyond, _)) = bent {
                let (own, theirs) = (at.faces[2].abs(), beyond[2].abs());
                if (own - theirs).abs() <= 1e-3 {
                    // Two sides: each has half of the edge between them.
                    continue;
                }
                if own < theirs {
                    Wall::Stack
                } else if *wide.get_or_insert_with(|| {
                    let faces = ground.faces(&area.triangles);
                    ground.survives(&area.triangles, faces, ground.depths.wall_stack)
                }) {
                    Wall::Inset { way }
                } else {
                    continue;
                }
            } else {
                continue;
            };
            at.room = room();
            at.wall = Some(wall);
        }
        Shell {
            ground,
            area,
            wedge_of,
            corners,
        }
    }

    fn corner(&self, v: u32, t: u32) -> Corner {
        (v, self.wedge_of.get(&(v, t)).copied().unwrap_or(0))
    }

    /// Where a corner's copies lie (`side_offsets`).
    fn offsets(&self, corner: Corner) -> Offsets {
        let at = &self.corners[&corner];
        let v = corner.0 as usize;
        let normal = self.ground.normals[v];
        let Depths {
            wall_stack, layer, ..
        } = self.ground.depths;
        let deep = self.ground.depth(corner.0);
        let deep = self.area.cap.map_or(deep, |cap| deep.min(cap));
        // How far to go along the normal to be `deep` behind the area.
        let along = |deep: f64| {
            let lean = match at.faces == V::default() {
                true => 1.0,
                false => dot(normal, at.faces).max(MITRE_DOWN),
            };
            times(normal, -(deep / lean).min(self.ground.room[v]))
        };
        let once = |inner: V| Offsets {
            bend: inner,
            inner,
            bent: false,
        };
        let (bend, inner) = match at.wall {
            None => return once(along(deep)),
            Some(Wall::Straight) => return once(times(at.faces, -deep.min(at.room))),
            Some(Wall::Plain) => (along(deep.min(layer)), along(deep)),
            Some(Wall::Inset { way }) => {
                let deep = deep.min(at.room);
                let first = deep.min(layer);
                let bend = sub(times(way, wall_stack), times(at.faces, first));
                (bend, sub(bend, times(at.faces, deep - first)))
            }
            Some(Wall::Stack) => {
                let deep = deep.min(at.room);
                let first = deep.min(wall_stack);
                let bend = times(at.faces, -first);
                (bend, add(bend, along(deep - first)))
            }
        };
        if length(sub(inner, bend)) <= layer {
            return once(bend);
        }
        Offsets {
            bend,
            inner,
            bent: true,
        }
    }

    /// The closed shell of `set`, triangles of the area in order
    /// (`ShellBuilder::build`). Where only a part of the area is taken, its
    /// walls are where the whole has them, so that the parts meet.
    fn mesh(&self, set: &[u32]) -> Mesh {
        let within = |t: u32| set.binary_search(&t).is_ok();
        let mut out = Mesh {
            vertices: Vec::new(),
            triangles: Vec::new(),
        };
        let mut copies: FxHashMap<Corner, [u32; 3]> = FxHashMap::default();
        let mut copies_of = |v: u32, t: u32, vertices: &mut Vec<[f32; 3]>| {
            let corner = self.corner(v, t);
            *copies.entry(corner).or_insert_with(|| {
                let at = add(self.ground.points[v as usize], self.corners[&corner].nudge);
                let offsets = self.offsets(corner);
                let mut put = |at: V| {
                    vertices.push(at.map(|c| c as f32));
                    vertices.len() as u32 - 1
                };
                let (top, inner) = (put(at), put(add(at, offsets.inner)));
                let bend = match offsets.bent {
                    true => put(add(at, offsets.bend)),
                    false => inner,
                };
                [top, bend, inner]
            })
        };
        for &t in set {
            let corners = self.ground.triangles[t as usize];
            let [a, b, c] = corners.map(|v| copies_of(v, t, &mut out.vertices));
            out.triangles.push([a[0], b[0], c[0]]);
            out.triangles.push([a[2], c[2], b[2]]);
            for k in 0..3 {
                let other = self.ground.beside[t as usize][k];
                if other.is_some_and(within) {
                    continue;
                }
                let [from, to] = [[a, b], [b, c], [c, a]][k];
                for side in [
                    [to[0], from[0], from[1]],
                    [to[0], from[1], to[1]],
                    [to[1], from[1], from[2]],
                    [to[1], from[2], to[2]],
                ] {
                    // None where a corner has no bend.
                    if side[0] != side[1] && side[1] != side[2] && side[2] != side[0] {
                        out.triangles.push(side);
                    }
                }
            }
        }
        out
    }

    /// What the area covers, as one sound solid; none where it has no
    /// thickness anywhere.
    fn solid(&self) -> Result<Option<Solid>, BooleanError> {
        let mut folds = vec![false; self.ground.triangles.len()];
        for &t in &self.area.triangles {
            folds[t as usize] = self.folds(t);
        }
        self.solid_of(self.area.triangles.clone(), &folds)
    }

    /// The shell of `set`, triangles of the area; in halves, united, where
    /// it is not sound.
    fn solid_of(&self, mut set: Vec<u32>, folds: &[bool]) -> Result<Option<Solid>, BooleanError> {
        match set[..] {
            [] => return Ok(None),
            [one] => return self.hull(one),
            _ => {}
        }
        if !set.iter().any(|&t| folds[t as usize]) {
            // In the order they are numbered, for `within`.
            set.sort_unstable();
            let mesh = self.mesh(&set);
            if is_closed(&mesh)
                && mesh.signed_volume() > 0.0
                && let Ok(solid) = Solid::new(&mesh)
                && !solid.crosses_itself()
            {
                return Ok(Some(solid));
            }
        }
        // Halved across its longest side.
        let middle = |t: u32| {
            let [a, b, c] =
                self.ground.triangles[t as usize].map(|v| self.ground.points[v as usize]);
            add(add(a, b), c)
        };
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for &t in &set {
            let at = middle(t);
            for k in 0..3 {
                low[k] = low[k].min(at[k]);
                high[k] = high[k].max(at[k]);
            }
        }
        let axis = (0..3)
            .max_by(|&a, &b| (high[a] - low[a]).total_cmp(&(high[b] - low[b])))
            .unwrap_or(0);
        set.sort_unstable_by(|&a, &b| {
            (middle(a)[axis].total_cmp(&middle(b)[axis])).then(a.cmp(&b))
        });
        let rest = set.split_off(set.len() / 2);
        let (one, other) = rayon::join(|| self.solid_of(set, folds), || self.solid_of(rest, folds));
        united(one?, other?)
    }

    /// Whether a triangle's inner copy is turned over, or next to nothing.
    fn folds(&self, t: u32) -> bool {
        let corners = self.ground.triangles[t as usize];
        let at = corners.map(|v| self.ground.points[v as usize]);
        let outer = cross(sub(at[1], at[0]), sub(at[2], at[0]));
        let [a, b, c] = [0, 1, 2].map(|k| {
            let offsets = self.offsets(self.corner(corners[k], t));
            add(at[k], offsets.inner)
        });
        let inner = cross(sub(b, a), sub(c, a));
        dot(inner, outer) <= 0.0 || length(inner) < 1e-6 * length(outer)
    }

    /// What one triangle covers, from it to the bend in the wall and from
    /// there on in: the hulls of both.
    fn hull(&self, t: u32) -> Result<Option<Solid>, BooleanError> {
        let corners = self.ground.triangles[t as usize];
        let (mut first, mut second) = (Vec::new(), Vec::new());
        let mut bent = false;
        for v in corners {
            let corner = self.corner(v, t);
            let at = add(self.ground.points[v as usize], self.corners[&corner].nudge);
            let offsets = self.offsets(corner);
            first.extend([at, add(at, offsets.bend)]);
            second.extend([add(at, offsets.bend), add(at, offsets.inner)]);
            bent |= offsets.bent;
        }
        let solid = |points: &[V]| {
            let hull = edge_mesh::hull::convex_hull(points)?;
            let mesh = Mesh {
                vertices: (hull.points.iter())
                    .map(|at| at.map(|c| c as f32))
                    .collect(),
                triangles: hull.triangles,
            };
            (Solid::new(&mesh).ok()).filter(|solid| !solid.is_empty())
        };
        let inner = bent.then(|| solid(&second)).flatten();
        united(solid(&first), inner)
    }
}

/// Both as one, where there are two.
pub(super) fn united(
    one: Option<Solid>,
    other: Option<Solid>,
) -> Result<Option<Solid>, BooleanError> {
    match (one, other) {
        (Some(one), Some(other)) => one.boolean(&other, Op::Union).map(Some),
        (one, other) => Ok(one.or(other)),
    }
}
