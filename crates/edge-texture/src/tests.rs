use super::*;

/// A box with its foot on the ground.
fn block(size: [f32; 3]) -> Mesh {
    let [x, y, z] = size;
    let quad = |a: [f32; 3], b, c, d| [[a, b, c], [a, c, d]];
    let at = |i: u8| {
        let on = |bit: u8, size: f32| if i & bit != 0 { size } else { 0.0 };
        [on(1, x), on(2, y), on(4, z)]
    };
    Mesh::from_triangle_soup(
        [
            quad(at(0), at(2), at(3), at(1)),
            quad(at(4), at(5), at(7), at(6)),
            quad(at(0), at(1), at(5), at(4)),
            quad(at(2), at(6), at(7), at(3)),
            quad(at(0), at(4), at(6), at(2)),
            quad(at(1), at(3), at(7), at(5)),
        ]
        .into_iter()
        .flatten(),
    )
}

/// Those of its triangles that face so, whole.
fn facing(mesh: &Mesh, faces: impl Fn(Vec3) -> bool) -> Vec<([[f32; 3]; 3], u32)> {
    (0..mesh.triangles.len())
        .map(|t| (mesh.triangle(t), t as u32))
        .filter(|(t, _)| faces(vec3::unit(vec3::across(t.map(|c| c.map(f64::from)))).unwrap()))
        .collect()
}

/// Every edge is of two triangles that go along it opposite ways.
fn closed(mesh: &Mesh) {
    let mut sides: HashMap<(u32, u32), i32> = HashMap::new();
    for [a, b, c] in &mesh.triangles {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            *sides.entry((*from, *to)).or_default() += 1;
        }
    }
    for ((a, b), many) in &sides {
        assert_eq!((*many, sides.get(&(*b, *a))), (1, Some(&1)));
    }
}

fn baked(mesh: &Mesh, placed: &Transform, layers: &[Laid], edge: f64) -> Baked {
    let fineness = Fineness {
        edge: Some(edge),
        ..Fineness::default()
    };
    let baked = bake(mesh, placed, layers, &|_, _| 0, &fineness, &|_| {}, &|| {
        false
    });
    baked.unwrap().unwrap()
}

/// Half black, half white.
fn stripes() -> Image {
    Image::new(
        16,
        16,
        (0..256).map(|k| if k % 16 < 8 { 0 } else { 255 }).collect(),
    )
    .unwrap()
}

#[test]
fn a_white_image_moves_a_face_out_by_its_depth_and_the_rest_stays() {
    let mesh = block([20.0, 20.0, 10.0]);
    let white = Image::new(1, 1, vec![255]).unwrap();
    let layer = Layer {
        depth_mm: 1.0,
        ..Layer::default()
    };
    let laid = |on| Laid {
        layer: &layer,
        image: &white,
        on,
    };
    let top = facing(&mesh, |n| n[2] > 0.5);
    let out = baked(&mesh, &Transform::IDENTITY, &[laid(top)], 1.0);
    closed(&out.mesh);
    // The edge of what moves stays: a millimetre in it is up.
    let volume = out.mesh.signed_volume();
    assert!(volume > 4000.0 + 18.0 * 18.0 && volume < 4400.0, "{volume}");
    // What came out flat is few triangles again.
    assert!(
        out.mesh.triangles.len() < 1500,
        "{}",
        out.mesh.triangles.len()
    );
    assert_eq!(out.limited, None);
    // Turned inside out by "Invert", and no lower than the ground.
    let layer = Layer {
        depth_mm: 1.0,
        invert: true,
        ..Layer::default()
    };
    let foot = Laid {
        layer: &Layer {
            invert: false,
            ..layer.clone()
        },
        image: &white,
        on: facing(&mesh, |n| n[2] < -0.5),
    };
    let same = baked(&mesh, &Transform::IDENTITY, &[foot], 1.0);
    closed(&same.mesh);
    assert!((same.mesh.signed_volume() - 4000.0).abs() < 1e-3);
    let deep = Laid {
        layer: &layer,
        image: &white,
        on: facing(&mesh, |n| n[2] > 0.5),
    };
    let volume = baked(&mesh, &Transform::IDENTITY, &[deep], 1.0)
        .mesh
        .signed_volume();
    assert!(volume < 4000.0 - 18.0 * 18.0 && volume > 3600.0, "{volume}");
}

#[test]
fn what_is_far_from_an_image_is_left_as_it_was() {
    let mesh = block([20.0, 20.0, 100.0]);
    let (image, layer) = (stripes(), Layer::default());
    let laid = Laid {
        layer: &layer,
        image: &image,
        on: facing(&mesh, |n| n[2] > 0.5),
    };
    let out = baked(&mesh, &Transform::IDENTITY, &[laid], 1.0);
    closed(&out.mesh);
    // The foot's two triangles, and the ones they were.
    let foot: Vec<_> = (facing(&mesh, |n| n[2] < -0.5).into_iter())
        .map(|(_, of)| Some(of))
        .collect();
    let same: Vec<_> = out.same.into_iter().filter(Option::is_some).collect();
    assert_eq!(same, foot);
}

#[test]
fn an_image_is_as_large_as_it_is_said_to_be_on_a_scaled_and_a_mirrored_part() {
    let mesh = block([10.0, 10.0, 10.0]);
    let (image, layer) = (
        stripes(),
        Layer {
            depth_mm: 0.5,
            tile_mm: 8.0,
            ..Layer::default()
        },
    );
    let mut placed = Transform::scaling(1.0);
    placed.rows[0][0] = -4.0;
    placed.rows[1][1] = 2.0;
    placed.rows[3] = [100.0, 50.0, 0.0];
    let on = facing(&mesh, |n| n[2] > 0.5);
    let laid = Laid {
        layer: &layer,
        image: &image,
        on,
    };
    let out = baked(&mesh, &placed, &[laid], 0.5);
    closed(&out.mesh);
    assert!(out.mesh.signed_volume() > 1000.0);
    // Along x in the world, from the part's own origin: 4 mm down, 4 mm
    // up, five times over 40 mm. A place in the middle of each is as high
    // as it is told, in the world's millimetres.
    let up = |x: f64| {
        let at = |v: u32| placed.apply(out.mesh.vertices[v as usize].map(f64::from));
        (out.mesh.triangles.iter())
            .flatten()
            .map(|v| at(*v))
            .filter(|at| at[2] > 9.0 && (at[1] - 60.0).abs() < 8.0)
            .filter(|at| (at[0] - 100.0 - x).abs() < 1.2)
            .map(|at| at[2])
            .collect::<Vec<_>>()
    };
    for stripe in 0..5 {
        for (x, high) in [(-6.0, 10.0), (-2.0, 10.5)] {
            let found = up(x - 8.0 * f64::from(stripe));
            assert!(
                found.iter().all(|z| (z - high).abs() < 0.02),
                "{x} {found:?}"
            );
        }
    }
}

#[test]
fn a_face_painted_in_part_moves_there_and_a_second_layer_goes_over_the_first() {
    let mesh = block([20.0, 20.0, 10.0]);
    let white = Image::new(1, 1, vec![255]).unwrap();
    let on: Vec<_> = (facing(&mesh, |n| n[2] > 0.5).into_iter())
        .map(|(t, of)| {
            // The half of each towards its first corner.
            let half = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|k| (a[k] + b[k]) / 2.0);
            ([t[0], half(t[0], t[1]), half(t[0], t[2])], of)
        })
        .collect();
    let layer = |blend| Layer {
        depth_mm: 1.0,
        blend,
        ..Layer::default()
    };
    let first = layer(Blend::Add);
    let height = |second: Option<Blend>| {
        let mut layers = vec![Laid {
            layer: &first,
            image: &white,
            on: on.clone(),
        }];
        let second = second.map(|blend| Layer {
            depth_mm: 0.5,
            ..layer(blend)
        });
        layers.extend(second.as_ref().map(|layer| Laid {
            layer,
            image: &white,
            on: on.clone(),
        }));
        let out = baked(&mesh, &Transform::IDENTITY, &layers, 0.5);
        closed(&out.mesh);
        let far = |v: &&[f32; 3]| v[2] > 10.001 && v[0] + v[1] > 21.0;
        assert_eq!(out.mesh.vertices.iter().filter(far).count(), 0);
        let top = out.mesh.vertices.iter().map(|v| v[2]).fold(0.0, f32::max);
        (f64::from(top) * 1000.0).round() / 1000.0
    };
    assert_eq!(height(None), 11.0);
    for (blend, high) in [
        (Blend::Add, 11.5),
        (Blend::Subtract, 10.5),
        (Blend::Multiply, 10.5),
        (Blend::Divide, 12.0),
        (Blend::Replace, 10.5),
    ] {
        assert_eq!(height(Some(blend)), high, "{blend:?}");
    }
}

#[test]
fn it_is_called_off_and_does_nothing_without_paint() {
    let mesh = block([20.0, 20.0, 10.0]);
    let (image, layer) = (stripes(), Layer::default());
    let laid = |on| Laid {
        layer: &layer,
        image: &image,
        on,
    };
    let run = |on, stop: bool| {
        bake(
            &mesh,
            &Transform::IDENTITY,
            &[laid(on)],
            &|_, _| 0,
            &Fineness {
                edge: Some(0.4),
                triangles: 3000,
            },
            &|_| {},
            &move || stop,
        )
        .map(|baked| baked.map(|baked| (baked.limited.is_some(), baked.mesh.triangles.len())))
    };
    assert_eq!(run(Vec::new(), false), Ok(None));
    assert_eq!(run(facing(&mesh, |_| true), true), Err(Cancelled));
    // As many triangles as it was told at the most.
    let (limited, many) = run(facing(&mesh, |_| true), false).unwrap().unwrap();
    assert!(limited && many > 1500 && many <= 3000, "{many}");
}

#[test]
fn a_png_is_read_as_it_was_written_and_a_broken_one_is_refused() {
    let image = Image::new(7, 5, (0..35).map(|k| k * 7).collect()).unwrap();
    let png = image.to_png();
    assert_eq!(Image::from_png(&png).unwrap(), image);
    for cut in 0..png.len() {
        // Without its last bytes, the image itself is there.
        let _ = Image::from_png(&png[..cut]);
        let mut spoilt = png.clone();
        spoilt[cut] ^= 0x55;
        let _ = Image::from_png(&spoilt);
    }
    assert!(Image::from_png(&png[..40]).is_err());
    // A header that promises more than there is, and more than is read.
    let mut large = png.clone();
    large[16..24].copy_from_slice(&[0xff; 8]);
    assert_eq!(Image::from_png(&large), Err("the image is too large"));
    large[16..24].copy_from_slice(&[0, 0, 0x1f, 0xff, 0, 0, 0x1f, 0xff]);
    assert_eq!(Image::from_png(&large), Err("the image ends too soon"));
    assert_eq!(Image::from_png(b"GIF89a"), Err("it is not a PNG"));
}

#[test]
fn an_image_is_read_between_its_points_and_blurred_round_its_edges() {
    let image = stripes();
    assert_eq!(image.at([0.25, 0.5], Tiling::Repeat), 0.0);
    assert_eq!(image.at([0.75, 0.5], Tiling::Repeat), 1.0);
    assert_eq!(image.at([-0.25, 7.5], Tiling::Repeat), 1.0);
    assert_eq!(image.at([1.25, 0.5], Tiling::Mirror), 1.0);
    assert_eq!(image.at([1.25, 0.5], Tiling::Once), 0.0);
    assert_eq!(image.at([f64::NAN, 0.5], Tiling::Repeat), 0.0);
    // Half way between the last black point and the first white one.
    assert!((image.at([7.5 / 16.0, 0.5], Tiling::Repeat) - 0.5).abs() < 1e-9);
    let soft = image.smoothed(1.0);
    let sum = |image: &Image| image.grey().iter().map(|g| u32::from(*g)).sum::<u32>();
    assert!(sum(&soft).abs_diff(sum(&image)) < 600);
    // It is blurred over the edge it goes on at, too.
    assert!(soft.grey()[0] > 0 && soft.grey()[15] < 255);
    assert_eq!(image.smoothed(0.0), image);
}

#[test]
fn a_circle_that_does_not_quite_meet_is_not_torn_open() {
    // The last corner is not the first to the last bit, as a sine makes it.
    let turn = |k: usize| k as f64 / 12.0 * std::f64::consts::TAU;
    let ring = |z: f32| {
        (0..=12).map(move |k| [10.0 * turn(k).cos() as f32, 10.0 * turn(k).sin() as f32, z])
    };
    let mut mesh = Mesh {
        vertices: ring(0.0)
            .chain(ring(10.0))
            .chain([[0.0; 3], [0.0, 0.0, 10.0]])
            .collect(),
        ..Mesh::default()
    };
    assert_ne!(mesh.vertices[0], mesh.vertices[12]);
    for k in 0..12 {
        mesh.triangles.extend([
            [k, k + 1, k + 14],
            [k, k + 14, k + 13],
            [26, k + 1, k],
            [27, k + 13, k + 14],
        ]);
    }
    let on = facing(&mesh, |normal| normal[2].abs() < 0.5);
    let layer = Layer::default();
    let image = stripes();
    let laid = [Laid {
        layer: &layer,
        image: &image,
        on,
    }];
    let fineness = Fineness {
        edge: Some(0.8),
        triangles: 1_000_000,
    };
    let baked = bake(
        &mesh,
        &Transform::IDENTITY,
        &laid,
        &|_, _| 0,
        &fineness,
        &|_| {},
        &|| false,
    );
    closed(&baked.unwrap().unwrap().mesh);
}

/// Where along the scene's X the front of a part, seen from the front, was
/// moved out, with an image whose right half is white.
fn moved(mesh: &Mesh, placed: &Transform, layer: &Layer) -> (f64, f64) {
    let world = |p: [f32; 3]| placed.apply(p.map(f64::from));
    let front = |mesh: &Mesh| {
        let ys = mesh.vertices.iter().map(|v| world(*v)[1]);
        ys.fold(f64::INFINITY, f64::min)
    };
    let was = front(mesh);
    let on = (0..mesh.triangles.len())
        .map(|t| (mesh.triangle(t), t as u32))
        .filter(|(t, _)| t.iter().all(|v| (world(*v)[1] - was).abs() < 1e-3))
        .collect();
    let laid = Laid {
        layer,
        image: &stripes(),
        on,
    };
    let out = baked(mesh, placed, &[laid], 0.5);
    closed(&out.mesh);
    let xs = (out.mesh.vertices.iter().map(|v| world(*v)))
        .filter(|at| at[1] < was - 0.9)
        .map(|at| at[0]);
    xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), x| {
        (low.min(x), high.max(x))
    })
}

#[test]
fn an_image_from_a_view_comes_from_where_it_was_looked_from() {
    // 20 mm wide from the front as it stands in the scene, whichever way
    // the part itself is turned and scaled; it begins at x = 0.
    let still = Transform::IDENTITY;
    let quarter = Transform {
        rows: [
            [0.0, 2.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [20.0, 0.0, 0.0],
        ],
    };
    for (mesh, placed) in [
        (block([20.0, 10.0, 10.0]), still),
        (block([5.0, 20.0, 10.0]), quarter),
    ] {
        let turned = Transform {
            rows: [placed.rows[0], placed.rows[1], placed.rows[2], [0.0; 3]],
        };
        let back = turned.inverse().unwrap();
        let own = |way: Vec3| vec3::unit(back.apply(way)).unwrap();
        let view = Layer {
            depth_mm: 1.0,
            tile_mm: 20.0,
            projection: Projection::View {
                right: own([1.0, 0.0, 0.0]),
                up: own([0.0, 0.0, 1.0]),
            },
            // The bake does not know where the part is.
            offset: [placed.rows[3][0] / 20.0, 0.0],
            ..Layer::default()
        };
        let (low, high) = moved(&mesh, &placed, &view);
        assert!((low - 10.0).abs() < 1.0 && high > 18.5, "{low} to {high}");
        // Through a frame from 4 to 12 mm: the white is from 8 to 12.
        let u = own_row(&placed, [1.0 / 8.0, 0.0, 0.0, -4.0 / 8.0]);
        let v = own_row(&placed, [0.0, 0.0, -1.0 / 10.0, 1.0]);
        let through = Layer {
            projection: Projection::Window([u, v, [0.0, 0.0, 0.0, 1.0]]),
            tiling: Tiling::Once,
            ..view.clone()
        };
        let (low, high) = moved(&mesh, &placed, &through);
        assert!((low - 8.0).abs() < 1.0, "{low} to {high}");
        assert!((high - 12.0).abs() < 1.0, "{low} to {high}");
        // Behind the eye there is none of it.
        let behind = Layer {
            projection: Projection::Window([u, v, [0.0, 0.0, 0.0, -1.0]]),
            ..through
        };
        assert_eq!(
            moved(&mesh, &placed, &behind),
            (f64::INFINITY, f64::NEG_INFINITY)
        );
    }
}

/// A row for places in the scene as one for the part's own.
fn own_row(placed: &Transform, row: [f64; 4]) -> [f64; 4] {
    let along = |k: usize| vec3::dot([row[0], row[1], row[2]], placed.rows[k]);
    [along(0), along(1), along(2), along(3) + row[3]]
}
