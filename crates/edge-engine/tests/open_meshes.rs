//! Parts whose mesh is not closed (TriangleMeshSlicer.cpp `make_loops`):
//! what can be closed is printed whole, and what can't is named.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Sliced, Unwatched};
use edge_mesh::{Mesh, Triangle, primitives::cuboid};

/// The STL file `soup`, sliced for a U1.
fn sliced(soup: &[Triangle], more: &str) -> Result<Sliced, String> {
    let profiles: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join("resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle")],
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thing.stl");
    let mesh = Mesh::from_triangle_soup(soup.iter().copied());
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let model = Model::open(&path).unwrap();
    let mut settings =
        Settings::from_json(r#"{"enable_prime_tower": "0", "elefant_foot_compensation": "0"}"#)
            .unwrap();
    settings.overlay(&Settings::from_json(more).unwrap());
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    edge_engine::slice(job, &Unwatched).map_err(|failure| failure.to_string())
}

/// What each layer's outline goes round, in mm².
fn areas(sliced: &Sliced) -> Vec<f64> {
    (sliced.layers.iter())
        .map(|layer| layer.regions.iter().map(|region| region.area_mm2()).sum())
        .collect()
}

/// Two blocks 10 mm square and 6 high side by side in one file, the second
/// with its walls in upright strips 1 mm wide.
fn two_blocks() -> (Vec<Triangle>, usize) {
    let mut soup = cuboid([100.0, 100.0, 0.0], [110.0, 110.0, 6.0]).to_vec();
    let first = soup.len();
    let corners = [
        ([120.0, 100.0], [1.0, 0.0]),
        ([130.0, 100.0], [0.0, 1.0]),
        ([130.0, 110.0], [-1.0, 0.0]),
        ([120.0, 110.0], [0.0, -1.0]),
    ];
    let mut round = Vec::new();
    for ([x, y], [along, up]) in corners {
        round.extend((0..10).map(|i| [x + along * i as f32, y + up * i as f32]));
    }
    let at = |i: usize, z: f32| [round[i % 40][0], round[i % 40][1], z];
    for i in 0..40 {
        soup.push([at(i, 0.0), at(i + 1, 0.0), at(i + 1, 6.0)]);
        soup.push([at(i, 0.0), at(i + 1, 6.0), at(i, 6.0)]);
        soup.push([[125.0, 105.0, 0.0], at(i + 1, 0.0), at(i, 0.0)]);
        soup.push([[125.0, 105.0, 6.0], at(i, 6.0), at(i + 1, 6.0)]);
    }
    (soup, first)
}

#[test]
fn a_part_with_a_missing_triangle_is_printed_beside_a_whole_one() {
    let (whole, second) = two_blocks();
    let sound = sliced(&whole, "{}").unwrap();
    assert!(areas(&sound).iter().all(|area| (area - 200.0).abs() < 0.01));
    // One wall triangle, one and a half strips, and a whole strip gone.
    for gone in [vec![0], vec![1, 4], vec![0, 1]] {
        let mut soup = whole.clone();
        for at in gone.iter().rev() {
            soup.remove(second + 40 + at);
        }
        let open = sliced(&soup, "{}").unwrap();
        assert_eq!(open.open_outlines, []);
        assert_eq!(open.layers.len(), sound.layers.len());
        for (index, area) in areas(&open).iter().enumerate() {
            assert!((area - 200.0).abs() < 0.01, "{gone:?} {index}: {area}");
        }
    }
}

#[test]
fn a_hole_too_wide_to_close_is_named_with_its_heights() {
    // The second block without three strips of a wall, over its whole
    // height.
    let (mut soup, second) = two_blocks();
    soup.retain({
        let mut at = 0;
        move |triangle| {
            at += 1;
            let wall = triangle.iter().any(|p| p[2] == 0.0) && triangle.iter().any(|p| p[2] > 0.0);
            let within = triangle
                .iter()
                .all(|p| p[1] == 100.0 && (123.0..=126.0).contains(&p[0]));
            !(at > second && wall && within)
        }
    });
    assert_eq!(soup.len(), 172 - 6);
    let open = sliced(&soup, "{}").unwrap();
    let [said] = open.open_outlines.as_slice() else {
        panic!("{:?}", open.open_outlines);
    };
    assert_eq!((said.layers, said.modifier), (30, false));
    assert_eq!(said.spans.len(), 1);
    // A first layer of 0.25 mm, then 0.2.
    let (from, to) = said.spans[0];
    assert!(from.abs() < 1e-9 && (to - 6.05).abs() < 1e-9);
    let said = said.to_string();
    assert!(said.starts_with("Object: "), "{said}");
    assert!(
        said.contains("at 0 to 6.05 mm") && said.contains("is not printed"),
        "{said}"
    );
    // By itself there is nothing to print, and the refusal says why.
    let alone = sliced(&soup[second..], "{}").err().unwrap();
    assert!(alone.contains("empty initial layer"), "{alone}");
    assert!(alone.contains("has a hole 2 mm wide or wider"), "{alone}");
}

#[test]
fn turned_triangles_do_not_fill_a_hole() {
    // A block with a square hole right through, every third triangle of
    // the hole's walls turned round.
    let hole = |z: f32| {
        [
            [103.0, 103.0, z],
            [107.0, 103.0, z],
            [107.0, 107.0, z],
            [103.0, 107.0, z],
        ]
    };
    let rim = |z: f32| {
        [
            [100.0, 100.0, z],
            [110.0, 100.0, z],
            [110.0, 110.0, z],
            [100.0, 110.0, z],
        ]
    };
    let mut soup: Vec<Triangle> = Vec::new();
    let mut quad = |a, b, c, d| soup.extend([[a, b, c], [a, c, d]]);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let ([ol, oh], [il, ih]) = ([rim(0.0), rim(6.0)], [hole(0.0), hole(6.0)]);
        quad(il[j], il[i], ih[i], ih[j]);
        quad(ol[i], ol[j], oh[j], oh[i]);
        quad(oh[i], oh[j], ih[j], ih[i]);
        quad(ol[j], ol[i], il[i], il[j]);
    }
    for at in [0, 9, 16] {
        soup[at].swap(1, 2);
    }
    let open = sliced(&soup, "{}").unwrap();
    assert_eq!(open.open_outlines, []);
    for area in areas(&open) {
        assert!((area - 84.0).abs() < 0.01, "{area}");
    }
}
