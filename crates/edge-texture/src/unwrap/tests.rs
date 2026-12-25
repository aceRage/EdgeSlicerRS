use edge_mesh::Transform;

use super::*;

fn mesh_of(triangles: Vec<[[f32; 3]; 3]>) -> Mesh {
    Mesh::from_triangle_soup(triangles)
}

/// A box of 20 by 10 by 30 mm.
fn block() -> Mesh {
    mesh_of(edge_mesh::primitives::cuboid([0.0; 3], [20.0, 10.0, 30.0]))
}

/// The wall of a tube, 10 mm in radius and 20 high, out to the outside.
fn wall(sides: usize) -> Mesh {
    let at = |k: usize, z: f32| {
        let turn = (k % sides) as f64 / sides as f64 * std::f64::consts::TAU;
        [(10.0 * turn.cos()) as f32, (10.0 * turn.sin()) as f32, z]
    };
    mesh_of(
        (0..sides)
            .flat_map(|k| {
                let [a, b, c, d] = [at(k, 0.0), at(k + 1, 0.0), at(k + 1, 20.0), at(k, 20.0)];
                [[a, b, c], [a, c, d]]
            })
            .collect(),
    )
}

/// The upper part of a ball, down to 60 degrees from its top.
fn cap(rings: usize, sides: usize) -> Mesh {
    let at = |ring: usize, k: usize| {
        let down = ring as f64 / rings as f64 * std::f64::consts::FRAC_PI_3;
        let turn = (k % sides) as f64 / sides as f64 * std::f64::consts::TAU;
        [
            (10.0 * down.sin() * turn.cos()) as f32,
            (10.0 * down.sin() * turn.sin()) as f32,
            (10.0 * down.cos()) as f32,
        ]
    };
    let mut out = Vec::new();
    for ring in 0..rings {
        for k in 0..sides {
            let [a, b, c, d] = [
                at(ring, k),
                at(ring + 1, k),
                at(ring + 1, k + 1),
                at(ring, k + 1),
            ];
            out.push([a, b, c]);
            if ring > 0 {
                out.push([a, c, d]);
            }
        }
    }
    mesh_of(out)
}

fn whole(mesh: &Mesh, seams: &[[u32; 2]], turned: &Transform) -> Patch {
    let all = (0..mesh.triangles.len()).map(|t| mesh.triangle(t));
    Patch::new(mesh, all, [], seams, turned)
}

fn flat(patch: &Patch, angle: f64) -> Unwrap {
    Unwrap::of(patch, angle, &|| false).unwrap()
}

/// How far any edge of the pieces is from its length on the surface, and
/// whether every triangle lies the way round it is seen from outside.
fn stretched(patch: &Patch, unwrap: &Unwrap) -> f64 {
    let mut most: f64 = 0.0;
    for (t, face) in unwrap.triangles.iter().zip(&unwrap.faces) {
        let own = patch.triangles[*face as usize].map(|v| patch.at[v as usize]);
        let [a, b, c] = t.map(|v| unwrap.places[v as usize]);
        // Down the image, not up: clockwise is outside.
        let round = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        assert!(round < 0.0, "mirrored: {round}");
        for (from, to, on) in [
            (a, b, sub(own[1], own[0])),
            (b, c, sub(own[2], own[1])),
            (c, a, sub(own[0], own[2])),
        ] {
            let long = length(on);
            most = most.max(((to[0] - from[0]).hypot(to[1] - from[1]) / long - 1.0).abs());
        }
    }
    most
}

/// How many edges of two pieces meet as they are laid.
fn meeting(unwrap: &Unwrap, islands: &[Island]) -> (usize, usize) {
    let mut on: std::collections::BTreeMap<(u32, u32), Vec<[Place; 2]>> = Default::default();
    for t in &unwrap.triangles {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (a, b) = if unwrap.of[a as usize] < unwrap.of[b as usize] {
                (a, b)
            } else {
                (b, a)
            };
            let laid = [unwrap.laid(a, islands), unwrap.laid(b, islands)];
            on.entry((unwrap.of[a as usize], unwrap.of[b as usize]))
                .or_default()
                .push(laid);
        }
    }
    let same = |p: Place, q: Place| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3;
    let shared = on.values().filter(|laid| laid.len() == 2);
    let meet = shared
        .clone()
        .filter(|laid| same(laid[0][0], laid[1][0]) && same(laid[0][1], laid[1][1]));
    (meet.count(), shared.count())
}

#[test]
fn a_box_comes_apart_into_its_sides_and_is_unfolded() {
    let patch = whole(&block(), &[], &Transform::IDENTITY);
    let unwrap = flat(&patch, SEAM_ANGLE);
    assert_eq!(unwrap.pieces(), 6);
    assert!(unwrap.flat.iter().all(|flat| *flat));
    assert!(stretched(&patch, &unwrap) < 1e-6);
    // Six diagonals meet; of the twelve edges none does, or only as it
    // happens; unfolded, five of them do.
    let islands = unwrap.net();
    assert_eq!(meeting(&unwrap, &islands), (6 + 5, 18));
    // None is over another.
    let boxes: Vec<[Place; 2]> = (0..6)
        .map(|piece| {
            box_of(
                (0..unwrap.places.len() as u32)
                    .filter(|v| unwrap.piece[*v as usize] == piece)
                    .map(|v| unwrap.laid(v, &islands)),
            )
        })
        .collect();
    for (k, [low, high]) in boxes.iter().enumerate() {
        for [from, to] in &boxes[k + 1..] {
            let over = (0..2).all(|i| low[i] + 1e-3 < to[i] && from[i] + 1e-3 < high[i]);
            assert!(!over, "{boxes:?}");
        }
    }
    // A blunter angle than any there is: closed, it is cut in halves.
    let blunt = flat(&patch, 180.0);
    assert!(
        blunt.pieces() > 1 && blunt.pieces() < 6,
        "{}",
        blunt.pieces()
    );
}

#[test]
fn a_tube_is_cut_along_and_rolled_out_without_stretching() {
    let patch = whole(&wall(48), &[], &Transform::IDENTITY);
    let unwrap = flat(&patch, SEAM_ANGLE);
    assert_eq!(unwrap.pieces(), 2);
    let most = stretched(&patch, &unwrap);
    assert!(most < 1e-3, "{most}");
    // Its top is up in both.
    for piece in 0..2 {
        let mean = |top: bool| {
            let own: Vec<f64> = (0..unwrap.places.len())
                .filter(|v| unwrap.piece[*v] == piece)
                .filter(|v| (patch.at[unwrap.of[*v] as usize][2] > 10.0) == top)
                .map(|v| unwrap.places[v][1])
                .collect();
            own.iter().sum::<f64>() / own.len() as f64
        };
        assert!((mean(false) - mean(true) - 20.0).abs() < 0.05);
    }
    // Side by side the halves meet along one of the two cuts.
    let (meet, shared) = meeting(&unwrap, &unwrap.net());
    assert_eq!(shared - meet, 1);
    // A seam marked from top to bottom is the only cut there is; what is
    // still a ring with it is cut where it must be.
    let mesh = wall(48);
    let seam = |x: f32, y: f32| {
        let at = |z: f32| {
            (mesh.vertices.iter())
                .position(|v| (v[0] - x).abs() < 1e-3 && (v[1] - y).abs() < 1e-3 && v[2] == z)
                .unwrap() as u32
        };
        [at(0.0), at(20.0)]
    };
    let seams = [seam(10.0, 0.0), seam(-10.0, 0.0)];
    let marked = whole(&mesh, &seams, &Transform::IDENTITY);
    assert_eq!(marked.seams.len(), 2);
    let unwrap = flat(&marked, 1.0);
    assert_eq!(unwrap.pieces(), 2);
    for (v, at) in unwrap.of.iter().zip(&unwrap.piece) {
        let y = marked.at[*v as usize][1];
        assert!(y.abs() < 1e-3 || (y > 0.0) == (*at == 0), "{y} on {at}");
    }
}

#[test]
fn a_round_cap_keeps_its_angles() {
    let patch = whole(&cap(12, 36), &[], &Transform::IDENTITY);
    let unwrap = flat(&patch, SEAM_ANGLE);
    assert_eq!(unwrap.pieces(), 1);
    stretched(&patch, &unwrap);
    // Conformal: as a map of the ball from its other pole, a circle r out
    // is 2 tan(down / 2) wide; the area is that of the surface.
    let centre = (unwrap.of.iter().zip(&unwrap.places))
        .find(|(v, _)| patch.at[**v as usize][2] > 9.999)
        .unwrap()
        .1;
    let far = |down: f64| -> Vec<f64> {
        (unwrap.of.iter().zip(&unwrap.places))
            .filter(|(v, _)| (patch.at[**v as usize][2] / 10.0 - down.cos()).abs() < 1e-6)
            .map(|(_, at)| (at[0] - centre[0]).hypot(at[1] - centre[1]))
            .collect()
    };
    let (half, rim) = (
        far(std::f64::consts::FRAC_PI_6),
        far(std::f64::consts::FRAC_PI_3),
    );
    assert_eq!((half.len(), rim.len()), (36, 36));
    let is = half[0] / rim[0];
    let was = (std::f64::consts::PI / 12.0).tan() / (std::f64::consts::PI / 6.0).tan();
    assert!((is - was).abs() < 0.01, "{is} for {was}");
    for list in [half, rim] {
        let (low, high) = (list.iter()).fold((f64::MAX, 0.0_f64), |(low, high), r| {
            (low.min(*r), high.max(*r))
        });
        assert!(high - low < 0.02 * high, "{low} to {high}");
    }
}

#[test]
fn what_is_painted_in_part_shares_its_corners() {
    // One of the two triangles of a side in four, of which three painted,
    // the other whole.
    let mesh = block();
    let side: Vec<usize> = (0..mesh.triangles.len())
        .filter(|t| mesh.triangle(*t).iter().all(|v| v[1] == 0.0))
        .collect();
    let [a, b, c] = mesh.triangle(side[0]);
    let half = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| 0.5 * (a[k] + b[k]));
    let (ab, bc, ca) = (half(a, b), half(b, c), half(c, a));
    let pieces = [[a, ab, ca], [ab, b, bc], [ab, bc, ca]];
    let painted = pieces.iter().copied().chain([mesh.triangle(side[1])]);
    let corners = pieces.iter().flatten().copied();
    let patch = Patch::new(&mesh, painted, corners, &[], &Transform::IDENTITY);
    // The whole one is cut where the other's side was, in two.
    assert_eq!((patch.at.len(), patch.triangles.len()), (6 + 1, 3 + 2));
    assert_eq!(patch.of.iter().filter(|of| of.is_none()).count(), 3);
    let unwrap = flat(&patch, SEAM_ANGLE);
    assert_eq!(unwrap.pieces(), 1);
    // A seam on the edge that was cut is one in both its parts.
    let shared: Vec<u32> = (mesh.triangles[side[0]].iter())
        .filter(|v| mesh.triangles[side[1]].contains(v))
        .copied()
        .collect();
    let painted = pieces.iter().copied().chain([mesh.triangle(side[1])]);
    let corners = pieces.iter().flatten().copied();
    let seam = [[shared[0], shared[1]]];
    let patch = Patch::new(&mesh, painted, corners, &seam, &Transform::IDENTITY);
    assert_eq!(patch.seams.len(), 2);
    assert_eq!(flat(&patch, SEAM_ANGLE).pieces(), 2);
}

#[test]
fn a_piece_is_joined_cut_and_moved_by_hand() {
    let mesh = block();
    let patch = whole(&mesh, &[], &Transform::IDENTITY);
    let mut unwrap = flat(&patch, SEAM_ANGLE);
    let (to, island) = unwrap.join(&[], 0).unwrap();
    assert_ne!(to, 0);
    let islands = [island];
    let (before, _) = meeting(&unwrap, &[]);
    assert_eq!(meeting(&unwrap, &islands).0, before + 1);
    // Cut in two: a side has two triangles. The others stay apart, and all
    // lies as it did.
    let seams = unwrap.cut(&patch, 0).unwrap();
    assert_eq!(seams.len(), 12 + 1);
    let cut = whole(&mesh, &seams, &Transform::IDENTITY);
    let after = flat(&cut, SEAM_ANGLE);
    assert_eq!(after.pieces(), 7);
    let (lie, from) = after.laid_as(&unwrap, &islands);
    assert_eq!(from.iter().filter(|piece| **piece == 0).count(), 2);
    for (t, face) in after.triangles.iter().zip(&after.faces) {
        let old = unwrap.faces.iter().position(|own| own == face).unwrap();
        for (now, then) in t.iter().zip(unwrap.triangles[old]) {
            let (now, then) = (after.laid(*now, &lie), unwrap.laid(then, &islands));
            assert!((now[0] - then[0]).hypot(now[1] - then[1]) < 1e-6);
        }
    }
    // Neither half can be cut again: each is one triangle.
    let half = from.iter().position(|piece| *piece == 0).unwrap();
    assert_eq!(after.cut(&cut, half), None);
    // A corner moved in one piece alone, and one wherever it is.
    let first = unwrap.places[0];
    unwrap.moved(&patch, &[(-1, [first[0] - 5.0, first[1]])]);
    assert_eq!(unwrap.places[0][0], first[0] - 5.0);
    let of = i64::from(patch.of[unwrap.of[1] as usize].unwrap());
    unwrap.moved(&patch, &[(of, [1.0, 2.0])]);
    assert_eq!(
        unwrap.places.iter().filter(|at| **at == [1.0, 2.0]).count(),
        3
    );
}
