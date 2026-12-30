use super::*;
use crate::selector::code;

/// A block with its corner at the origin.
fn block(x: f32, y: f32, z: f32) -> Arc<Mesh> {
    let p = |i: u32| {
        let at = |bit: u32, side: f32| if i & bit != 0 { side } else { 0.0 };
        [at(1, x), at(2, y), at(4, z)]
    };
    Arc::new(Mesh {
        vertices: (0..8).map(p).collect(),
        triangles: vec![
            [0, 2, 3],
            [0, 3, 1],
            [4, 5, 7],
            [4, 7, 6],
            [0, 1, 5],
            [0, 5, 4],
            [2, 6, 7],
            [2, 7, 3],
            [0, 4, 6],
            [0, 6, 2],
            [1, 3, 7],
            [1, 7, 5],
        ],
    })
}

fn surface(mesh: &Arc<Mesh>) -> Surface {
    Surface::new(mesh.clone(), Arc::new(Tree::new(mesh)))
}

fn dab(at: V3, facing: V3) -> Dab {
    Dab {
        at,
        radius: 4.0,
        hardness: 0.3,
        flow: 0.2,
        facing,
    }
}

const FRONT: V3 = [0.0, -1.0, 0.0];

/// Sprays `times` dabs of a filament on the front of a block.
fn spray(field: &mut Field, mesh: &Arc<Mesh>, filament: Option<u8>, at: V3, times: usize) {
    let slot = filament.map(|filament| field.slot(filament).unwrap());
    let mut stroke = Stroke::new(slot);
    let surface = surface(mesh);
    for _ in 0..times {
        field.dab(&surface, &mut stroke, &dab(at, FRONT));
    }
}

/// The area of each state of a paint on a mesh.
fn areas(mesh: &Mesh, paint: &[(u32, String)]) -> FxHashMap<u8, f32> {
    let mut out = FxHashMap::default();
    for (at, text) in paint {
        for ([a, b, c], state) in code::pieces(text, mesh.triangle(*at as usize)).unwrap() {
            *out.entry(state).or_insert(0.0) += 0.5 * length(cross(sub(b, a), sub(c, a)));
        }
    }
    out.remove(&0);
    out
}

/// Keeps what was baked on the field, as the tool does.
fn keep(field: &mut Field, baked: &Baked, params: &Params) {
    field.record = baked.record.clone();
    field.set_params(params);
}

fn whole(filament: u8) -> String {
    code::write(&[code::Node::Leaf(filament)])
}

#[test]
fn the_noise_is_a_permutation_spread_evenly() {
    let mask = noise::mask(noise::SIZE);
    let n = mask.len();
    let mut ranks: Vec<usize> = mask
        .iter()
        .map(|t| (t * n as f32 - 0.5).round() as usize)
        .collect();
    ranks.sort_unstable();
    assert!(ranks.iter().enumerate().all(|(at, rank)| at == *rank));
    // At a tenth the lit cells keep apart: chance alone would have about 328
    // of them touching, this about 44.
    let lit = |x: usize, y: usize| mask[(y % 64) * 64 + x % 64] < 0.1;
    let mut touching = 0;
    for at in (0..n).filter(|at| lit(at % 64, at / 64)) {
        for beside in (0..9).filter(|beside| *beside != 4) {
            let (x, y) = (at % 64 + 63 + beside % 3, at / 64 + 63 + beside / 3);
            touching += usize::from(lit(x, y));
        }
    }
    assert!(touching < 80, "{touching}");
}

#[test]
fn a_key_holds_a_place_and_the_way_a_surface_faces() {
    for place in [[0, 0, 0], [-1, 5, -524_288], [524_287, -7, 3]] {
        for facing in 0..6 {
            assert_eq!(split_key(key_at(place, facing)), (place, facing));
        }
    }
    assert_eq!(facing_of([0.0, -2.0, 1.0]), Some(3));
    // Of equals the first.
    assert_eq!(facing_of([1.0, 1.0, 1.0]), Some(0));
    assert_eq!(facing_of([0.0; 3]), None);
}

#[test]
fn holding_builds_the_colour_up_and_the_eraser_takes_it_off() {
    let mesh = block(20.0, 10.0, 20.0);
    let middle = [10.0, 0.0, 10.0];
    let mut field = Field::default();
    let key = field.key_of([10.0, 0.0, 10.0], 3);
    spray(&mut field, &mesh, Some(2), middle, 1);
    // One dab of a fifth.
    assert_eq!(field.cell(key).unwrap()[0], 51);
    spray(&mut field, &mesh, Some(2), middle, 1);
    // A fifth of what is left.
    assert_eq!(field.cell(key).unwrap()[0], 92);
    spray(&mut field, &mesh, Some(3), middle, 1);
    assert_eq!(field.cell(key).unwrap()[..2], [74, 51]);
    // It fades to the edge of the brush, and past it there is nothing.
    let near = field.cell(field.key_of([13.0, 0.0, 10.0], 3)).unwrap()[0];
    assert!(near > 0 && near < 74, "{near}");
    assert!(field.cell(field.key_of([14.2, 0.0, 10.0], 3)).is_none());
    spray(&mut field, &mesh, None, middle, 60);
    assert!(field.cell(key).is_none());
}

#[test]
fn a_dab_does_not_go_through_a_thin_wall() {
    let mesh = block(20.0, 0.1, 20.0);
    let mut field = Field::default();
    spray(&mut field, &mesh, Some(2), [10.0, 0.0, 10.0], 5);
    assert!(!field.is_empty());
    assert!(field.cells.keys().all(|key| split_key(*key).1 == 3));
    // Nor does what is baked of it.
    let baked = bake(&mesh, &field, &[], &Params::default(), None, true, false).unwrap();
    let front = [4, 5];
    assert!(baked.paint.iter().all(|(at, _)| front.contains(at)));
}

#[test]
fn a_filament_whose_colour_is_gone_gives_its_slot_up() {
    let mesh = block(20.0, 10.0, 20.0);
    let mut field = Field::default();
    for filament in 1..=8 {
        spray(&mut field, &mesh, Some(filament), [10.0, 0.0, 10.0], 1);
    }
    assert_eq!(field.slot(9), None);
    // A wider brush, whose soft edge is past what was sprayed.
    let mut stroke = Stroke::new(None);
    let wide = Dab {
        radius: 10.0,
        hardness: 0.6,
        ..dab([10.0, 0.0, 10.0], FRONT)
    };
    for _ in 0..80 {
        field.dab(&surface(&mesh), &mut stroke, &wide);
    }
    assert!(field.slot(9).is_some());
    assert_eq!(field.slots().len(), 8);
}

/// Every cell of the front covered `part` of 255 with a filament.
fn covered(mesh: &Arc<Mesh>, filament: u8, part: u8) -> Field {
    let mut field = Field::default();
    spray(&mut field, mesh, Some(filament), [10.0, 0.0, 10.0], 1);
    field.cells.clear();
    for i in 0..134 {
        for k in 0..134 {
            for j in [-1, 0] {
                let mut weights = [0; MAX_SLOTS];
                weights[0] = part;
                field.set(key_at([i, j, k], 3), weights);
            }
        }
    }
    field
}

#[test]
fn specks_cover_what_the_field_covers_and_are_a_grain_wide() {
    let mesh = block(20.0, 10.0, 20.0);
    for part in [26, 77, 128, 204] {
        let field = covered(&mesh, 2, part);
        let params = Params::default();
        let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
        let share = areas(&mesh, &baked.paint)[&2] / 400.0;
        let asked = f32::from(part) / 255.0;
        assert!((share - asked).abs() < 0.03, "{share} of {asked}");
        // The same again, and other specks of another seed.
        let again = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
        assert_eq!(again.paint, baked.paint);
        let other = Params { seed: 7, ..params };
        let other = bake(&mesh, &field, &[], &other, None, true, false).unwrap();
        assert_ne!(other.paint, baked.paint);
    }
    // One cell of the grain alone.
    let mut field = covered(&mesh, 2, 255);
    field.cells.retain(|key, _| {
        let ([i, _, k], _) = split_key(*key);
        (40..46).contains(&i) && (40..46).contains(&k)
    });
    let baked = bake(&mesh, &field, &[], &Params::default(), None, true, false).unwrap();
    let speck = areas(&mesh, &baked.paint)[&2];
    assert!((speck - 1.0).abs() < 0.15, "{speck}");
    // Printed twice as large, the grain is half of it on the mesh.
    let field = covered(&mesh, 2, 77);
    let count = |scale| {
        let params = Params {
            scale,
            min_grain: 0.1,
            ..Params::default()
        };
        let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
        baked.stats.cells
    };
    assert!(count(2.0) > 3 * count(1.0));
}

#[test]
fn mix_steps_go_on_walls_and_never_on_tops() {
    let mesh = block(20.0, 10.0, 20.0);
    let ladder = |a: u8, b: u8, step: u32, steps: u32| {
        assert_eq!((a, b, steps), (1, 2, 4));
        Some(10 + step as u8)
    };
    let params = Params {
        base: 1,
        ..Params::default()
    };
    let field = covered(&mesh, 2, 128);
    let baked = bake(&mesh, &field, &[], &params, Some(&ladder), true, false).unwrap();
    let on = areas(&mesh, &baked.paint);
    // Half covered: the step of a half all over, but for a few specks.
    assert!(on[&12] > 370.0, "{on:?}");
    assert!(baked.stats.mixed > 0);

    let mut top = Field::default();
    let slot = top.slot(2);
    let mut stroke = Stroke::new(slot);
    let up = dab([10.0, 5.0, 20.0], [0.0, 0.0, 1.0]);
    for _ in 0..3 {
        top.dab(&surface(&mesh), &mut stroke, &up);
    }
    let baked = bake(&mesh, &top, &[], &params, Some(&ladder), true, false).unwrap();
    assert_eq!(baked.stats.mixed, 0);
    assert_eq!(areas(&mesh, &baked.paint).keys().collect::<Vec<_>>(), [&2]);
}

#[test]
fn a_bake_replaces_its_own_specks_alone() {
    let mesh = block(20.0, 10.0, 20.0);
    // The front is painted 4 and the back 5 before anything is sprayed.
    let first: Codes = vec![(4, whole(4)), (5, whole(4)), (6, whole(5)), (7, whole(5))];
    let field = covered(&mesh, 2, 77);
    let params = Params::default();
    let mut once = field.clone();
    let baked = bake(&mesh, &field, &first, &params, None, true, false).unwrap();
    keep(&mut once, &baked, &params);
    let on = areas(&mesh, &baked.paint);
    assert!(
        (on[&2] + on[&4] - 400.0).abs() < 0.1 && on[&2] > 100.0,
        "{on:?}"
    );
    assert!((on[&5] - 400.0).abs() < 0.1);
    // Baked again with another seed: as if it had been the first.
    let other = Params { seed: 9, ..params };
    let again = bake(&mesh, &once, &baked.paint, &other, None, false, false).unwrap();
    let anew = bake(&mesh, &field, &first, &other, None, true, false).unwrap();
    assert_eq!(again.paint, anew.paint);
    assert_eq!(again.stats.kept, 0);
    // Sprayed away: the paint is what it was.
    once.cells.clear();
    let bare = bake(&mesh, &once, &baked.paint, &params, None, true, false).unwrap();
    assert_eq!(bare.paint, first);
}

#[test]
fn what_other_tools_paint_stays_until_it_is_sprayed_over_or_reset() {
    let mesh = block(20.0, 10.0, 20.0);
    let params = Params::default();
    let mut field = covered(&mesh, 2, 77);
    let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
    keep(&mut field, &baked, &params);
    assert!(!touched_up(&field, &mesh, &baked.paint));
    // One triangle of the front filled with 6.
    let mut filled = baked.paint.clone();
    filled.iter_mut().find(|(at, _)| *at == 4).unwrap().1 = whole(6);
    assert!(touched_up(&field, &mesh, &filled));

    // Another seed: the fill stays whole, the rest is speckled anew.
    let fine = Params { seed: 5, ..params };
    let kept = bake(&mesh, &field, &filled, &fine, None, false, false).unwrap();
    let on = areas(&mesh, &kept.paint);
    assert!(on[&6] > 120.0, "{on:?}");
    assert_ne!(kept.paint[1], filled[1]);
    assert!(kept.stats.kept > 0);

    // Sprayed on with 3 since: where that lands goes over the fill.
    let mut more = field.clone();
    spray(&mut more, &mesh, Some(3), [14.0, 0.0, 6.0], 6);
    let over = bake(&mesh, &more, &filled, &params, None, true, false).unwrap();
    let on = areas(&mesh, &over.paint);
    assert!(on[&3] > 5.0 && on[&6] > 100.0, "{on:?}");
    // And after that bake the fill is still known for a touch-up.
    keep(&mut more, &over, &params);
    assert!(touched_up(&more, &mesh, &over.paint));

    // "Reset to spray": as baked first.
    let reset = bake(&mesh, &field, &filled, &params, None, false, true).unwrap();
    assert_eq!(reset.paint, baked.paint);
}

#[test]
fn a_record_that_cannot_be_told_from_the_paint_is_not_baked_over() {
    let mesh = block(20.0, 10.0, 20.0);
    let params = Params::default();
    let mut field = covered(&mesh, 2, 77);
    let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
    keep(&mut field, &baked, &params);
    // As a file of an older version has it.
    field.record.baked.clear();
    field.record.baked_known = false;
    assert!(bake(&mesh, &field, &baked.paint, &params, None, true, false).is_some());
    let mut edited = baked.paint.clone();
    edited[0].1 = whole(6);
    assert!(bake(&mesh, &field, &edited, &params, None, true, false).is_none());
    assert!(bake(&mesh, &field, &edited, &params, None, true, true).is_some());
    // Of another mesh.
    field.record.facets = 11;
    assert!(bake(&mesh, &field, &baked.paint, &params, None, true, false).is_none());
}

#[test]
fn a_field_reads_back_as_it_was_written_and_damage_is_turned_down() {
    let mesh = block(20.0, 10.0, 20.0);
    let params = Params {
        grain: 0.45,
        nozzle: 0.25,
        scale: 1.5,
        ..Params::default()
    };
    let mut field = Field::default();
    spray(&mut field, &mesh, Some(2), [10.0, 0.0, 10.0], 3);
    spray(&mut field, &mesh, Some(17), [6.0, 0.0, 10.0], 3);
    field.attach(&mesh);
    let under = [(4, whole(20))];
    let baked = bake(&mesh, &field, &under, &params, None, true, false).unwrap();
    keep(&mut field, &baked, &params);
    let bytes = field.to_bytes();
    let back = Field::from_bytes(&bytes).unwrap();
    assert_eq!(back, field);
    assert_eq!(back.params(), Some(params));
    assert_eq!(back.to_bytes(), bytes);
    // Cut short in the older part it is not read; in what later versions
    // added, only that is lost.
    for cut in (0..bytes.len() / 2).step_by(97) {
        assert!(Field::from_bytes(&bytes[..cut]).is_none(), "{cut}");
    }
    let cut = Field::from_bytes(&bytes[..bytes.len() - 1]).unwrap();
    assert!(!cut.record.baked_known && cut.cells == field.cells);
    // Changed bytes never bring it down.
    for at in (0..bytes.len()).step_by(31) {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0x5A;
        let _ = Field::from_bytes(&damaged);
    }
}

#[test]
fn the_parameters_are_written_as_the_reference_writes_them() {
    let mut params = Params {
        base: 2,
        seed: 12,
        ..Params::default()
    };
    params.for_nozzle(0.6);
    assert_eq!(
        params.written(),
        "grain=1;wall_min=0.1;top_min=1.2;flat_cos=0.866;steps=4;low=1.5;min_cov=0.02;seed=12;base=2"
    );
    let back = Params::read(&params.written()).unwrap();
    assert_eq!(back.written(), params.written());
    assert_eq!(Params::read(""), None);
    assert_eq!(Params::read("grain=0"), None);
    assert_eq!(clean_grain(0.4), (0.6, 0.8));
}

#[test]
fn a_field_follows_its_mesh_and_its_filaments() {
    let mesh = block(20.0, 10.0, 20.0);
    let mut field = Field::default();
    spray(&mut field, &mesh, Some(2), [10.0, 0.0, 10.0], 3);
    spray(&mut field, &mesh, Some(3), [10.0, 0.0, 10.0], 1);
    field.attach(&mesh);
    let params = Params {
        base: 1,
        ..Params::default()
    };
    let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
    keep(&mut field, &baked, &params);
    let mut moved = (*mesh).clone();
    for p in &mut moved.vertices {
        p[0] -= 10.0;
    }
    let mut there = field.clone();
    there.attach(&moved);
    let again = bake(&moved, &there, &[], &params, None, true, true).unwrap();
    assert_eq!(again.paint, baked.paint);

    // Filament 2 is taken away: 3 is 2 now, in the paint and in the field.
    let map = |filament: u8| match filament {
        2 => 0,
        3.. => filament - 1,
        other => other,
    };
    let paint: Codes = (baked.paint.iter())
        .filter_map(|(at, text)| Some((*at, renumbered(text, &map)?)))
        .collect();
    field.renumber(&map, &baked.paint, &paint);
    assert_eq!(field.slots(), [2]);
    assert!(!touched_up(&field, &mesh, &paint));
}

#[test]
fn dabs_are_even_along_a_drag_and_steady_when_held() {
    let at = |x: f32| Hit {
        at: [x, 0.0, 0.0],
        facing: [0.0, 0.0, 1.0],
    };
    let xs = |hits: Vec<Hit>| hits.iter().map(|hit| hit.at[0]).collect::<Vec<_>>();
    let near = |got: Vec<f32>, want: &[f32]| {
        assert_eq!(got.len(), want.len(), "{got:?}");
        assert!(
            got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-4),
            "{got:?}"
        );
    };
    let (mut held, first) = Dabs::press(at(0.0), 0.0);
    assert_eq!(first.len(), 1);
    // A radius of 4: a dab every millimetre, what is left over carried on.
    near(xs(held.moved(at(2.5), 0.01, 4.0)), &[1.0, 2.0]);
    near(xs(held.moved(at(3.25), 0.02, 4.0)), &[3.0]);
    // A jump across a gap leaves nothing between.
    near(xs(held.moved(at(40.0), 0.03, 4.0)), &[40.0]);
    assert!(held.held(0.05).is_empty());
    assert_eq!(held.held(0.03 + 2.0 / 15.0).len(), 2);
    // A stall is not made up for at once.
    assert_eq!(held.held(5.0).len(), 4);
}

#[test]
fn a_cell_is_shown_as_the_filament_that_covers_most_of_it() {
    let mesh = block(20.0, 10.0, 20.0);
    let mut field = Field::default();
    spray(&mut field, &mesh, Some(5), [10.0, 0.0, 10.0], 2);
    let key = field.key_of([10.0, 0.0, 10.0], 3);
    let gone = key_at([0, 0, 0], 3);
    let squares = field.squares([key, gone]);
    let (corners, filament, level) = &squares[0];
    // 92 of 255: more than a quarter, so the second.
    assert_eq!((*filament, *level), (5, 2));
    let out = cross(sub(corners[1], corners[0]), sub(corners[2], corners[1]));
    assert!(out[1] < 0.0);
    assert_eq!((squares[1].1, squares[1].2), (0, 0));
    assert_eq!(block_of(key_at([-1, 0, 33], 3)), key_at([-1, 0, 1], 3));
}

/// A round bar standing up, of `sides` flat faces.
fn bar(radius: f32, height: f32, sides: u32) -> Arc<Mesh> {
    let mut mesh = Mesh::default();
    for i in 0..sides {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / sides as f32).sin_cos();
        for z in [0.0, height] {
            mesh.vertices.push([radius * cos, radius * sin, z]);
        }
    }
    mesh.vertices.extend([[0.0; 3], [0.0, 0.0, height]]);
    let ends = 2 * sides;
    for i in 0..sides {
        let (a, b) = (2 * i, 2 * ((i + 1) % sides));
        mesh.triangles.extend([
            [a, b, b + 1],
            [a, b + 1, a + 1],
            [ends, b, a],
            [ends + 1, a + 1, b + 1],
        ]);
    }
    Arc::new(mesh)
}

/// All of a mesh covered with a filament.
fn coated(mesh: &Mesh, filament: u8) -> Field {
    let mut field = Field::default();
    let slot = field.slot(filament).unwrap();
    let mut full = [0; MAX_SLOTS];
    full[usize::from(slot)] = 255;
    for at in 0..mesh.triangles.len() {
        let corners = mesh.triangle(at);
        let normal = face_normal(corners);
        let facing = facing_of(normal).unwrap();
        let flat = Flat::of(corners, normal, 0.5 * CELL).unwrap();
        let (low, high) = flat.bounds();
        let mut keys = Vec::new();
        flat.each(low, high, |_, p| {
            keys.push(field.key_of(p.map(f64::from), facing))
        });
        keys.into_iter().for_each(|key| field.set(key, full));
    }
    field
}

fn placed(mesh: &Mesh, to: &crate::Transform) -> Mesh {
    let mut out = Mesh::default();
    out.append(mesh, to);
    out
}

#[test]
fn a_field_is_carried_with_its_mesh_however_that_is_turned() {
    let mesh = bar(10.0, 20.0, 64);
    let field = coated(&mesh, 2);
    let params = Params {
        base: 1,
        ..Params::default()
    };
    let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
    let mut held = field.clone();
    keep(&mut held, &baked, &params);
    let full = areas(&mesh, &baked.paint)[&2];
    let turn = |degrees: f64, size: f64| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        crate::Transform {
            rows: [
                [size * cos, size * sin, 0.0],
                [-size * sin, size * cos, 0.0],
                [0.0, 0.0, size],
                [3.0, 4.0, 5.0],
            ],
        }
    };
    let mut mirror = turn(20.0, 1.0);
    mirror.rows[2][2] = -1.0;
    for (to, size) in [
        (turn(30.0, 1.0), 1.0_f32),
        (turn(45.0, 1.7), 1.7),
        (turn(0.0, 0.5), 0.5),
        (mirror, 1.0),
    ] {
        let new = placed(&mesh, &to);
        let none = Laid {
            under: &[],
            touched: None,
        };
        let (paint, there) = carry(&held, &mesh, &new, &to, &none, None).unwrap();
        let now = areas(&new, &paint)[&2];
        assert!(
            (now / (full * size * size) - 1.0).abs() < 0.01,
            "{size}: {now} of {full}"
        );
        assert_eq!(there.record.facets as usize, new.triangles.len());
        assert!(!touched_up(&there, &new, &paint));
        // The grain is as printed.
        assert!((there.params().unwrap().scale * size - 1.0).abs() < 1e-4);
    }
    // Moved alone it is the same to the last speck.
    let to = crate::Transform::translation([1.0, -2.0, 0.5]);
    let new = placed(&mesh, &to);
    let there = held.moved(&mesh, &to);
    assert_eq!(there.cells, held.cells);
    let small = placed(&new, &turn(0.0, 0.01));
    let same = crate::Transform::IDENTITY;
    assert!(there.meets(&same, &new) && !there.meets(&same, &small));
    assert!(held.meets(&to, &new) && held.meets(&turn(0.0, 0.01), &small));
    // Off the new mesh altogether, there is nothing to carry.
    let away = placed(&mesh, &crate::Transform::translation([50.0, 0.0, 0.0]));
    let none = Laid {
        under: &[],
        touched: None,
    };
    assert!(carry(&held, &mesh, &away, &same, &none, None).is_none());
}

#[test]
fn a_field_follows_the_corners_of_its_mesh() {
    let mesh = block(20.0, 10.0, 20.0);
    let mut field = Field::default();
    spray(&mut field, &mesh, Some(2), [10.0, 0.0, 10.0], 4);
    let mut pulled = (*mesh).clone();
    for p in pulled.vertices.iter_mut().filter(|p| p[1] == 0.0) {
        p[1] = -3.0;
    }
    let there = field.followed(&mesh, &pulled);
    let at = |field: &Field, y: f64| field.sample([10.0, y, 10.0], 3);
    assert_eq!(at(&there, -3.0), at(&field, 0.0));
    assert!(at(&there, -3.0).is_some() && at(&there, 0.0).is_none());
}

#[test]
fn a_wall_behind_the_sprayed_one_gets_no_specks() {
    let front = block(20.0, 4.0, 20.0);
    let mut two = (*front).clone();
    two.append(&front, &crate::Transform::translation([0.0, 10.0, 0.0]));
    let two = Arc::new(two);
    let mut field = Field::default();
    spray(&mut field, &two, Some(2), [10.0, 0.0, 10.0], 5);
    let baked = bake(&two, &field, &[], &Params::default(), None, true, false).unwrap();
    let first = front.triangles.len() as u32;
    assert!(baked.paint.iter().any(|(t, _)| *t < first));
    assert!(baked.paint.iter().all(|(t, _)| *t < first));
}
