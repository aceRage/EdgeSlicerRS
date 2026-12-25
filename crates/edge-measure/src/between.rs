//! Distances and angles between two features (`get_measurement`).
//!
//! As the tool shows them, a circle is measured from its centre. The
//! reference's slips are not taken over: edges that run the same way are
//! found whatever their lengths, two edges that pass one another are
//! measured where they pass, a point over a circle's centre is as far from
//! it as it is, and a circle is as far from a face as its centre is from
//! the face's plane (there: from the face's nearest edge).

use crate::feature::{Edge, Feature};
use crate::vec3::{
    Vec3, add, along, cross, distance, dot, length, middle, parallel, scale, square, square_to,
    sub, unit,
};

/// A distance and the two points it is between.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub length: f64,
    pub from: Vec3,
    pub to: Vec3,
}

/// An angle (in radians) at `centre` between two edges that point away
/// from it, with the radius its arc is drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Angle {
    pub angle: f64,
    pub centre: Vec3,
    pub edges: [Edge; 2],
    pub radius: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measurement {
    pub angle: Option<Angle>,
    /// To the line or plane the other lies in, however far it reaches
    /// ("Perpendicular distance"; `distance_infinite`).
    pub plain: Option<Span>,
    /// To the other itself ("Direct distance"; `distance_strict`).
    pub direct: Option<Span>,
    /// Along the axes, from the first to the second.
    pub axes: Option<Vec3>,
}

impl Measurement {
    /// The two distances, when they are not one and the same: the direct
    /// one is shown only then.
    pub fn both_differ(&self) -> bool {
        match (self.plain, self.direct) {
            (Some(plain), Some(direct)) => (plain.length - direct.length).abs() > 1e-4,
            _ => false,
        }
    }

    fn turned(mut self) -> Self {
        for span in [&mut self.plain, &mut self.direct].into_iter().flatten() {
            std::mem::swap(&mut span.from, &mut span.to);
        }
        if let Some(angle) = &mut self.angle {
            angle.edges.swap(0, 1);
        }
        self.axes = self.axes.map(|axes| scale(axes, -1.0));
        self
    }
}

fn span(from: Vec3, to: Vec3) -> Span {
    Span {
        length: distance(from, to),
        from,
        to,
    }
}

/// `at` on the plane through `on` square to `normal`.
pub(crate) fn onto_plane(at: Vec3, on: Vec3, normal: Vec3) -> Vec3 {
    along(at, normal, dot(sub(on, at), normal))
}

/// How far `at` is in front of a face (behind it, less than nothing).
pub fn in_front((normal, on): (Vec3, Vec3), at: Vec3) -> f64 {
    dot(sub(at, on), normal)
}

/// The point of an edge nearest `at`.
pub(crate) fn onto_edge(at: Vec3, [from, to]: Edge) -> Vec3 {
    let run = sub(to, from);
    let long = dot(run, run);
    if long == 0.0 {
        return from;
    }
    along(from, run, (dot(sub(at, from), run) / long).clamp(0.0, 1.0))
}

fn rank(feature: &Feature) -> u8 {
    match feature {
        Feature::Point(_) => 0,
        Feature::Edge(..) => 1,
        Feature::Circle { .. } => 2,
        Feature::Face(_) => 3,
    }
}

/// What there is to measure from `a` to `b`.
pub fn measure(a: &Feature, b: &Feature) -> Measurement {
    if rank(a) > rank(b) {
        return ordered(b, a).turned();
    }
    ordered(a, b)
}

fn ordered(a: &Feature, b: &Feature) -> Measurement {
    let none = Measurement::default();
    match (a, b) {
        (Feature::Point(from), Feature::Point(to)) => Measurement {
            direct: Some(span(*from, *to)),
            axes: Some(sub(*to, *from)),
            ..none
        },
        (Feature::Point(at), Feature::Edge(edge, _)) => point_edge(*at, *edge),
        (Feature::Point(at), Feature::Circle { centre, .. }) => Measurement {
            direct: Some(span(*at, *centre)),
            ..none
        },
        (Feature::Circle { centre: at, .. }, Feature::Circle { centre, .. }) => Measurement {
            direct: Some(span(*at, *centre)),
            ..none
        },
        (
            Feature::Point(at) | Feature::Circle { centre: at, .. },
            Feature::Face(crate::Face { normal, centre, .. }),
        ) => Measurement {
            plain: Some(span(*at, onto_plane(*at, *centre, *normal))),
            ..none
        },
        (Feature::Edge(edge, _), Feature::Circle { centre, .. }) => {
            point_edge(*centre, *edge).turned()
        }
        (Feature::Edge(first, _), Feature::Edge(second, _)) => Measurement {
            plain: Some(edge_edge(*first, *second)),
            angle: angle_edges(*first, *second),
            ..none
        },
        (Feature::Edge(edge, _), Feature::Face(face)) => {
            let Some(way) = unit(sub(edge[1], edge[0])) else {
                return none;
            };
            let plain = if square(way, face.normal) {
                let ends = edge.map(|end| span(end, onto_plane(end, face.centre, face.normal)));
                Some(nearer(ends[0], ends[1]))
            } else {
                (face.edges.iter())
                    .map(|other| edge_edge(*edge, *other))
                    .reduce(nearer)
            };
            Measurement {
                plain,
                angle: angle_edge_face(*edge, way, face.normal, face.centre),
                ..none
            }
        }
        (Feature::Face(first), Feature::Face(second)) => {
            if parallel(first.normal, second.normal) {
                Measurement {
                    plain: Some(span(
                        first.centre,
                        onto_plane(first.centre, second.centre, second.normal),
                    )),
                    ..none
                }
            } else {
                Measurement {
                    angle: angle_faces(
                        (first.normal, first.centre),
                        (second.normal, second.centre),
                    ),
                    ..none
                }
            }
        }
        // The other way round `measure` has put right.
        _ => none,
    }
}

fn nearer(a: Span, b: Span) -> Span {
    if b.length < a.length { b } else { a }
}

fn point_edge(at: Vec3, edge: Edge) -> Measurement {
    let on = onto_edge(at, edge);
    let run = sub(edge[1], edge[0]);
    let foot = match dot(run, run) {
        0.0 => edge[0],
        long => along(edge[0], run, dot(sub(at, edge[0]), run) / long),
    };
    Measurement {
        plain: Some(span(at, foot)),
        direct: Some(span(at, on)),
        ..Measurement::default()
    }
}

/// The least distance between two edges: where they pass one another, or
/// from an end of one.
fn edge_edge(a: Edge, b: Edge) -> Span {
    let mut best = nearer(
        nearer(
            span(a[0], onto_edge(a[0], b)),
            span(a[1], onto_edge(a[1], b)),
        ),
        nearer(
            span(onto_edge(b[0], a), b[0]),
            span(onto_edge(b[1], a), b[1]),
        ),
    );
    let (u, v, w) = (sub(a[1], a[0]), sub(b[1], b[0]), sub(a[0], b[0]));
    let (uu, uv, vv) = (dot(u, u), dot(u, v), dot(v, v));
    let below = uu * vv - uv * uv;
    if below > 1e-12 * uu * vv {
        let s = (uv * dot(v, w) - vv * dot(u, w)) / below;
        let t = (uu * dot(v, w) - uv * dot(u, w)) / below;
        if (0.0..=1.0).contains(&s) && (0.0..=1.0).contains(&t) {
            best = nearer(best, span(along(a[0], u, s), along(b[0], v, t)));
        }
    }
    best
}

/// `angle_edge_edge`: between the edges as they show looking square to
/// both. Edges that run the same way have an angle of nothing.
fn angle_edges(a: Edge, b: Edge) -> Option<Angle> {
    let mut ways = [unit(sub(a[1], a[0]))?, unit(sub(b[1], b[0]))?];
    let mut edges = [a, b];
    if parallel(ways[0], ways[1]) {
        return Some(Angle {
            angle: 0.0,
            centre: a[0],
            edges,
            radius: 0.0,
        });
    }
    let normal = unit(cross(ways[0], ways[1]))?;
    let mut flat = edges.map(|edge| edge.map(|end| onto_plane(end, a[0], normal)));
    // Where the two lines meet, looked at square to both.
    let across = cross(ways[1], normal);
    let centre = along(
        flat[0][0],
        ways[0],
        dot(sub(flat[1][0], flat[0][0]), across) / dot(ways[0], across),
    );
    for i in 0..2 {
        if distance(centre, flat[i][0]) > distance(centre, flat[i][1]) {
            flat[i].swap(0, 1);
            edges[i].swap(0, 1);
            ways[i] = scale(ways[i], -1.0);
        }
    }
    let to_middle = flat.map(|[from, to]| distance(centre, middle(from, to)));
    Some(Angle {
        angle: dot(ways[0], ways[1]).clamp(-1.0, 1.0).acos(),
        centre,
        edges,
        radius: to_middle[0].min(to_middle[1]),
    })
}

/// `angle_edge_plane`: between an edge and what of it lies in the face.
fn angle_edge_face(edge: Edge, way: Vec3, normal: Vec3, on: Vec3) -> Option<Angle> {
    let lean = dot(way, normal);
    if square(way, normal) {
        return Some(Angle {
            angle: 0.0,
            centre: edge[0],
            edges: [edge, edge],
            radius: 0.0,
        });
    }
    let centre = along(edge[0], way, dot(sub(on, edge[0]), normal) / lean);
    let mut edge = edge;
    let mut way = way;
    if distance(edge[0], centre) > distance(edge[1], centre) {
        edge.swap(0, 1);
        way = scale(way, -1.0);
    }
    let radius = distance(centre, middle(edge[0], edge[1]));
    let long = distance(edge[0], edge[1]);
    // Straight out of the face any direction in it does: the one towards
    // the face's middle.
    let flat = unit(along(way, normal, -dot(way, normal)))
        .filter(|_| !parallel(way, normal))
        .or_else(|| unit(sub(onto_plane(on, centre, normal), centre)))
        .unwrap_or_else(|| square_to(normal));
    let near = distance(edge[0], centre);
    Some(Angle {
        angle: dot(way, flat).clamp(-1.0, 1.0).acos(),
        centre,
        edges: [
            edge,
            [along(centre, flat, near), along(centre, flat, near + long)],
        ],
        radius,
    })
}

/// `angle_plane_plane`: seen along the line the two faces' planes meet in.
fn angle_faces(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> Option<Angle> {
    let line = unit(cross(a.0, b.0))?;
    // A point of both planes, nearest the first face's middle.
    let down = unit(cross(line, a.0))?;
    let on = along(a.1, down, dot(sub(b.1, a.1), b.0) / dot(down, b.0));
    let feet = [a.1, b.1].map(|at| along(on, line, dot(sub(at, on), line)));
    let away = [sub(a.1, feet[0]), sub(b.1, feet[1])];
    // A face whose middle is on the line shows no side: the side the other
    // face does not look at.
    let ways = [
        unit(away[0]).unwrap_or(down),
        unit(away[1]).or_else(|| unit(cross(b.0, line)))?,
    ];
    let radius = away.iter().fold(10.0f64, |r, way| r.max(length(*way)));
    let edges: [Edge; 2] = std::array::from_fn(|i| {
        [
            along(feet[i], ways[i], radius),
            along(feet[i], ways[i], 2.0 * radius),
        ]
    });
    let mut out = angle_edges(edges[0], edges[1])?;
    if out.radius == 0.0 {
        out.centre = add(feet[0], [0.0; 3]);
    }
    out.radius = radius;
    Some(out)
}
