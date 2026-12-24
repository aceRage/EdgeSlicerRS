//! Mixed filaments (`edge_config::mixed`) in a print: each layer in the loaded
//! filament whose turn it is. The filaments of the layers are those the
//! reference gives them, counted by hand from MixedFilament.cpp `resolve`.

use std::collections::BTreeSet;
use std::path::Path;

use edge_config::mixed::{Mixed, Row};
use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Bed, Chosen, FlushBasis, Model, Overrides, PaintKind, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [270.0, 270.0],
};

/// Blocks of 12 mm, each as high as said, in a project of three filaments with
/// `rows` mixed of them.
fn blocks(heights: &[f32], rows: &str) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let mut model: Option<Model> = None;
    for (at, height) in heights.iter().enumerate() {
        let x = 100.0 + 40.0 * at as f32;
        let path = dir.path().join(format!("block{at}.stl"));
        let mesh = Mesh::from_triangle_soup(cuboid([x, 100.0, 0.0], [x + 12.0, 112.0, *height]));
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        let block = Model::open(&path).unwrap();
        match &mut model {
            Some(model) => {
                model.import(Some(&BED), &block, None).unwrap();
            }
            None => model = Some(block),
        }
    }
    let mut model = model.unwrap();
    for colour in ["#E02020", "#2020E0"] {
        model
            .add_filament(None, colour, &FlushBasis::default())
            .unwrap();
    }
    let rows = Mixed::parse(rows, 3);
    assert!(rows.dropped().is_empty());
    model.set_mixed(None, rows.rows().to_vec()).unwrap();
    model
}

fn ids(model: &Model) -> Vec<u64> {
    model.objects().iter().map(|object| object.id()).collect()
}

/// The file and what is said of it.
fn sliced(model: &Model, set: &str) -> (String, Vec<String>) {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let vendor = Vendor::open(&profiles, "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Snapmaker PLA SnapSpeed @U1");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20 Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament; 3],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        profiles: Some(profiles),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let mut said = job.remarks.clone();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    said.extend(sliced.remarks.iter().chain(sliced.notes()).cloned());
    said.retain(|remark| remark.contains("mixed"));
    (String::from_utf8(gcode.text).unwrap(), said)
}

/// The filaments of the lines of each object, layer by layer.
fn layers(gcode: &str) -> Vec<Vec<BTreeSet<usize>>> {
    let mut objects: Vec<Vec<BTreeSet<usize>>> = Vec::new();
    let (mut tool, mut layer, mut object) = (1, 0, None);
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layer += 1;
        } else if let Some(named) = line.strip_prefix("; printing object block") {
            object = named.split('.').next().and_then(|at| at.parse().ok());
        } else if line.starts_with("; stop printing object") {
            object = None;
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = number + 1;
        } else if let Some(at) = object
            && line.starts_with("G1 X")
            && line.contains(" E")
            && !line.contains(" E-")
        {
            let at: usize = at;
            objects.resize(objects.len().max(at + 1), Vec::new());
            let layers = &mut objects[at];
            layers.resize(layers.len().max(layer), BTreeSet::new());
            layers[layer - 1].insert(tool);
        }
    }
    objects
}

/// As [`layers`], where each has one.
fn turns(gcode: &str) -> Vec<Vec<usize>> {
    let one = |layer: BTreeSet<usize>| {
        assert_eq!(layer.len(), 1, "{layer:?}");
        layer.into_iter().sum()
    };
    let of = |layers: Vec<BTreeSet<usize>>| layers.into_iter().map(one).collect();
    layers(gcode).into_iter().map(of).collect()
}

#[test]
fn an_object_takes_a_layer_of_each_in_turn() {
    let mut model = blocks(&[2.0, 1.0], "1,2,1,25;2,3,1,1,50,0,1121");
    let [left, right] = ids(&model)[..] else {
        panic!()
    };
    model.set_filament(None, left, 4).unwrap();
    model.set_filament(None, right, 5).unwrap();
    // The project's filaments are the loaded ones; a plate prints in what the
    // mixed ones are made of.
    assert_eq!(model.filament_count(), 3);
    assert_eq!(model.filaments(), [1, 2, 3]);
    let (gcode, said) = sliced(&model, "{}");
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(
        turns(&gcode),
        [vec![1, 1, 1, 2, 1, 1, 1, 2, 1, 1], vec![2, 2, 3, 2, 2]]
    );
}

#[test]
fn walls_and_features_take_their_own_turns() {
    // 4 has the outer wall and the rest take turns the other way round.
    let mut model = blocks(&[2.0], "1,2,1,1,50,0,12,21;1,3,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let (gcode, _) = sliced(&model, "{}");
    let both: BTreeSet<usize> = [1, 2].into();
    assert!(layers(&gcode)[0].iter().all(|layer| *layer == both));

    // Given no filament, it prints in the features' own.
    let model = blocks(&[4.0], "1,2,1,1,50,0,12,21;1,3,1,50");
    let set =
        r#"{"wall_filament": "2", "sparse_infill_filament": "5", "solid_infill_filament": "2"}"#;
    let (gcode, _) = sliced(&model, set);
    let layers = &layers(&gcode)[0];
    assert_eq!((&layers[8], &layers[9]), (&[1, 2].into(), &[2, 3].into()));
}

#[test]
fn a_painted_patch_counts_from_where_it_begins() {
    // The front of a block from 0.6 mm up, which is its fourth layer.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block0.stl");
    let low = cuboid([100.0, 100.0, 0.0], [112.0, 112.0, 0.6]);
    let high = cuboid([100.0, 100.0, 0.6], [112.0, 112.0, 2.0]);
    let mesh = Mesh::from_triangle_soup(low.into_iter().chain(high));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    for _ in 0..2 {
        (model.add_filament(None, "#E02020", &FlushBasis::default())).unwrap();
    }
    let rows = Mixed::parse("1,2,1,50", 3).rows().to_vec();
    model.set_mixed(None, rows).unwrap();
    let block = ids(&model)[0];
    model.set_filament(None, block, 3).unwrap();
    let part = model.objects()[0].shape().part_ids()[0];
    let mesh = model.objects()[0].shape().parts()[0].mesh.clone();
    let front = mesh
        .vertices
        .iter()
        .map(|at| at[1])
        .fold(f32::MAX, f32::min);
    let top = mesh
        .vertices
        .iter()
        .map(|at| at[2])
        .fold(f32::MIN, f32::max);
    let codes: Vec<(u32, String)> = (mesh.triangles.iter().enumerate())
        .filter(|(_, corners)| {
            let at = corners.map(|corner| mesh.vertices[corner as usize]);
            at.iter().all(|at| at[1] == front) && at.iter().any(|at| at[2] == top)
        })
        // Filament 4, as TriangleSelector.cpp serializes a whole triangle in it.
        .map(|(at, _)| (at as u32, "1C".to_owned()))
        .collect();
    assert_eq!(codes.len(), 2);
    (model.set_paint(None, block, PaintKind::Color, &[(part, codes)])).unwrap();
    assert_eq!(model.filaments(), [1, 2, 3]);
    let painted = |set: &str| -> Vec<usize> {
        let (gcode, said) = sliced(&model, set);
        assert_eq!(said, Vec::<String>::new());
        (layers(&gcode)[0].iter())
            .map(|layer| layer.iter().copied().find(|filament| *filament < 3))
            .map(|filament| filament.unwrap_or(0))
            .take(9)
            .collect()
    };
    assert_eq!(painted("{}"), [0, 0, 0, 1, 2, 1, 2, 1, 2]);
    // By the object's layers, unless patches are given over as they are cut.
    let apart = r#"{"mixed_filament_region_collapse": "0"}"#;
    assert_eq!(painted(apart), [0, 0, 0, 2, 1, 2, 1, 2, 1]);
}

#[test]
fn a_gradient_goes_over_its_own_objects_height() {
    let mut model = blocks(&[2.0, 1.0], "1,2,1,1,50,0,sm1,r1/0.9/0.25");
    for id in ids(&model) {
        model.set_filament(None, id, 4).unwrap();
    }
    let (gcode, said) = sliced(&model, "{}");
    assert_eq!(said, Vec::<String>::new());
    // Ten layers with shares of .8675 to .2825, and five of .835 .705 .575 .445
    // .315, of 0.25 mm and then 0.2 mm each; whoever is owed most takes the layer.
    // The two are alike but for their height, and each goes by its own.
    assert_eq!(
        turns(&gcode),
        [vec![1, 1, 2, 1, 1, 2, 1, 2, 2, 1], vec![1, 2, 1, 1, 2]]
    );
}

#[test]
fn what_is_not_laid_yet_is_said() {
    let mut model = blocks(&[1.0], "1,2,1,1,50,0,sm3");
    let block = ids(&model)[0];
    let (_, said) = sliced(&model, r#"{"enable_mixed_color_sublayer": "1"}"#);
    assert_eq!(said, Vec::<String>::new(), "nothing prints in it");
    model.set_filament(None, block, 4).unwrap();
    let (_, said) = sliced(&model, "{}");
    assert_eq!(
        said,
        [
            "mixed filament 4 (of 1, 2): its row asks for a thinner layer of each filament in every layer (sm3); that is not done yet, and whole layers are laid in turns"
        ]
    );
    // By height, 0.1 mm of each in turn. The first layer, 0.25 mm thick, has its
    // middle at 0.125 mm, in the second's; the others are a whole turn further on.
    let mut model = blocks(&[2.0], "1,2,1,1,50,0,sm1");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let (gcode, said) = sliced(&model, r#"{"mixed_filament_gradient_mode": "1"}"#);
    assert_eq!(turns(&gcode), [[2; 10]]);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("mixed_filament_gradient_mode lays it by height"));
    let set = r#"{"enable_support": "1", "support_filament": "4"}"#;
    let (_, said) = sliced(&model, set);
    assert!(said.contains(&"support_filament is filament 4, a mixed one: supports are not laid in turns yet, and print in the first filament it is made of".to_owned()), "{said:?}");
}

#[test]
fn deleting_and_adding_filaments_keeps_the_mixed_ones() {
    let mut model = blocks(&[1.0, 1.0, 1.0], "1,2,1,50;2,3,1,25;1,3,1,75");
    let all = ids(&model);
    for (at, id) in all.iter().enumerate() {
        model.set_filament(None, *id, 4 + at).unwrap();
    }
    let given = |model: &Model| -> Vec<Option<usize>> {
        (model.objects().iter())
            .map(|object| object.filament())
            .collect()
    };
    let mut more = model.clone();
    more.add_filament(None, "#FFFFFF", &FlushBasis::default())
        .unwrap();
    assert_eq!(given(&more), [Some(5), Some(6), Some(7)]);
    assert_eq!(more.mixed().made_of(6), [2, 3]);

    let mut less = model.clone();
    less.remove_filament(None, 1, None).unwrap();
    assert_eq!(given(&less), [None, Some(3), None]);
    assert_eq!(less.mixed().made_of(3), [1, 2]);

    // Merged: what is left of 2 and 3 with 3 merged into 2 is 2 alone.
    let mut merged = model.clone();
    merged.remove_filament(None, 3, Some(2)).unwrap();
    assert_eq!(given(&merged), [Some(3), Some(2), Some(4)]);
    assert_eq!(merged.mixed().made_of(4), [1, 2]);

    // A row taken out of the list, and one changed.
    let mut rows: Vec<Row> = model.mixed().rows().to_vec();
    rows.remove(0);
    rows[0].mix_b = 40;
    model.set_mixed(None, rows).unwrap();
    assert_eq!(given(&model), [None, Some(4), Some(5)]);
    assert_eq!(model.mixed().row(4).unwrap().mix_b, 40);
    let one = vec![Row::pair(1, 4, 50)];
    assert!(model.set_mixed(None, one).is_err());
}

#[test]
fn what_cannot_be_mixed_is_refused() {
    let mut model = blocks(&[1.0], "1,2,1,50");
    let block = ids(&model)[0];
    let refused = |model: &Model, set: &str| -> Option<String> {
        let job = edge_engine::prepare(
            model.place(None).unwrap(),
            &Chosen::default(),
            &Overrides {
                settings: Settings::from_json(set).unwrap(),
                ..Overrides::default()
            },
        );
        let sliced = job.and_then(|job| edge_engine::slice(job, &Unwatched));
        sliced.err().map(|error| error.to_string())
    };
    // Two materials, once something prints in it.
    let two = r#"{"filament_type": ["PLA", "PETG", "PLA"]}"#;
    assert_eq!(refused(&model, two), None);
    model.set_filament(None, block, 4).unwrap();
    let said = refused(&model, two).unwrap();
    assert!(
        said.contains("mixes PETG and PLA: filaments of different types cannot be mixed"),
        "{said}"
    );
    assert_eq!(
        refused(&model, r#"{"filament_type": ["PLA", "PLA", "PETG"]}"#),
        None
    );
    // A support filament is another material than its own kind (PLA-S).
    let support =
        r#"{"filament_type": ["PLA", "PLA", "PLA"], "filament_is_support": ["0", "1", "0"]}"#;
    assert!(
        refused(&model, support)
            .unwrap()
            .contains("mixes PLA and PLA-S")
    );
    // A row of a filament that isn't loaded, unless it is off or deleted.
    let missing = r#"{"mixed_filament_definitions": "1,5,1,50;1,2,1,50"}"#;
    let said = refused(&model, missing).unwrap();
    assert!(
        said.contains("made of filaments 1 and 5, and the project has 3"),
        "{said}"
    );
    let off = r#"{"mixed_filament_definitions": "1,5,0,50;1,2,1,50"}"#;
    assert_eq!(refused(&model, off), None);
}
