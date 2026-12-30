//! Mixed filaments (`edge_config::mixed`) in a print: each layer in the loaded
//! filament whose turn it is. The filaments of the layers are those the
//! reference gives them, counted by hand from MixedFilament.cpp `resolve`.

use std::collections::BTreeSet;
use std::path::Path;

use edge_config::mixed::{Mixed, Row};
use edge_config::{Kind, Settings, Vendor};
use edge_engine::{
    Bed, Chosen, FlushBasis, Model, NewPart, Overrides, PaintKind, PartKind, Unwatched,
};
use edge_mesh::{Mesh, Transform, primitives::cuboid};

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
    blended(model.unwrap(), rows)
}

/// The model with three filaments and the mixes of `rows`.
fn blended(mut model: Model, rows: &str) -> Model {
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

/// A vendor's machine, process and filament.
type On = [&'static str; 4];

const U1: On = [
    "Snapmaker",
    "Snapmaker U1 (0.4 nozzle)",
    "0.20 Standard @Snapmaker U1 (0.4 nozzle)",
    "Snapmaker PLA SnapSpeed @U1",
];

/// One nozzle, and Bambu's prime tower.
const X1C: On = [
    "BBL",
    "Bambu Lab X1 Carbon 0.4 nozzle",
    "0.20mm Standard @BBL X1C",
    "Bambu PLA Basic @BBL X1C",
];

/// The file and what is said of it.
fn sliced(model: &Model, set: &str) -> (String, Vec<String>) {
    sliced_on(U1, model, set)
}

fn sliced_on(on: On, model: &Model, set: &str) -> (String, Vec<String>) {
    let (mut said, sliced) = slice_on(on, model, set);
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    said.extend(sliced.remarks.iter().chain(sliced.notes()).cloned());
    said.retain(|remark| remark.contains("mixed"));
    (String::from_utf8(gcode.text).unwrap(), said)
}

/// What is said before the slice, and the slice.
fn slice_on(on: On, model: &Model, set: &str) -> (Vec<String>, edge_engine::Sliced) {
    let profiles =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles");
    let [vendor, machine, process, filament] = on;
    let vendor = Vendor::open(&profiles, vendor).unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, filament);
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, machine)),
        process: Some(preset(Kind::Process, process)),
        filaments: vec![filament; 3],
    };
    let overrides = Overrides {
        settings: Settings::from_json(set).unwrap(),
        profiles: Some(profiles),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let said = job.remarks.clone();
    (said, edge_engine::slice(job, &Unwatched).unwrap())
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
    let (gcode, said) = sliced(&model, "{}");
    let both: BTreeSet<usize> = [1, 2].into();
    assert!(layers(&gcode)[0].iter().all(|layer| *layer == both));
    // The outer wall's goes first: 1 and 2 by turns, each layer beginning with
    // the filament the last one ended with.
    assert_eq!(said, Vec::<String>::new());

    // Given no filament, it prints in the features' own.
    let model = blocks(&[4.0], "1,2,1,1,50,0,12,21;1,3,1,50");
    let set =
        r#"{"wall_filament": "2", "sparse_infill_filament": "5", "solid_infill_filament": "2"}"#;
    let (gcode, _) = sliced(&model, set);
    let layers = &layers(&gcode)[0];
    assert_eq!((&layers[8], &layers[9]), (&[1, 2].into(), &[2, 3].into()));
}

/// The outside of a part so thin that its outer wall is one line and no loop is
/// in the outer wall's filament all the same (GCode.cpp
/// `split_extrusion_collection_for_multi_perimeter_pattern`).
#[test]
fn a_thin_part_shows_the_outer_walls_filament() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block0.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([100.0, 100.0, 0.0], [120.0, 100.6, 2.0]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    // Filament 1 outside and 2 inside.
    let mut model = blended(Model::open(&path).unwrap(), "1,2,1,1,50,0,1,2");
    let fin = ids(&model)[0];
    model.set_filament(None, fin, 4).unwrap();
    for thin in [
        r#"{"wall_generator": "arachne"}"#,
        r#"{"wall_generator": "classic", "detect_thin_wall": "1"}"#,
    ] {
        let (gcode, said) = sliced(&model, thin);
        let layers = &layers(&gcode)[0];
        assert!(layers.len() > 5);
        assert!(
            layers.iter().all(|layer| *layer == [1].into()),
            "{thin}: {layers:?}"
        );
        assert_eq!(said, Vec::<String>::new());
    }
}

/// Beside a part in one filament the first layer begins as the parts of the
/// object come: with the outermost wall of a mix that is the first of them
/// (PrintApply.cpp `generate_print_object_regions`).
#[test]
fn the_first_of_an_objects_parts_is_begun_with() {
    let begins = |of_block: usize, of_part: usize| {
        let mut model = blocks(&[2.0], "1,2,1,1,50,0,12,21");
        let block = ids(&model)[0];
        let part = NewPart {
            name: "beside".into(),
            kind: PartKind::Normal,
            mesh: Mesh::from_triangle_soup(cuboid([112.0, 100.0, 0.0], [124.0, 112.0, 2.0])),
            transform: Transform::IDENTITY,
        };
        let part = model.add_part(Some(&BED), block, part).unwrap();
        model.set_filament(None, block, of_block).unwrap();
        (model.set_part_filament(None, block, &[part], Some(of_part))).unwrap();
        let (gcode, _) = sliced(&model, "{}");
        let mut tool = 1;
        for line in gcode.lines() {
            if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
                tool = number + 1;
            } else if line.starts_with(";TYPE:Outer wall") {
                break;
            }
        }
        tool
    };
    assert_eq!(begins(4, 2), 1);
    assert_eq!(begins(2, 4), 2);
}

/// A block of 12 mm, 2 mm high, in filament 3 with filament 4, which is `row`,
/// painted on its front from 0.6 mm up, which is its fourth layer.
fn painted_block(row: &str) -> Model {
    striped_block(row, [100.0, 112.0])
}

/// The same with paint only between two places along the front.
fn striped_block(row: &str, stripe: [f32; 2]) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block0.stl");
    let low = cuboid([100.0, 100.0, 0.0], [112.0, 112.0, 0.6]);
    let high = [[100.0, stripe[0]], stripe, [stripe[1], 112.0]]
        .into_iter()
        .filter(|[from, to]| from < to)
        .flat_map(|[from, to]| cuboid([from, 100.0, 0.6], [to, 112.0, 2.0]));
    let mesh = Mesh::from_triangle_soup(low.into_iter().chain(high));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    for _ in 0..2 {
        (model.add_filament(None, "#E02020", &FlushBasis::default())).unwrap();
    }
    let rows = Mixed::parse(row, 3).rows().to_vec();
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
            at.iter()
                .all(|at| at[1] == front && (stripe[0]..=stripe[1]).contains(&at[0]))
                && at.iter().any(|at| at[2] == top)
        })
        // Filament 4, as TriangleSelector.cpp serializes a whole triangle in it.
        .map(|(at, _)| (at as u32, "1C".to_owned()))
        .collect();
    assert_eq!(codes.len(), 2);
    (model.set_paint(None, block, PaintKind::Color, &[(part, codes)])).unwrap();
    model
}

#[test]
fn a_painted_patch_counts_from_where_it_begins() {
    let model = painted_block("1,2,1,50");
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

/// How wide what filaments 1 and 2 lay is, in tenths of a millimetre: only
/// what is painted is laid in them.
fn painted_width(gcode: &str) -> i64 {
    let (mut filament, mut x, mut inside) = (0, 0.0f64, false);
    let mut reach = [f64::MAX, f64::MIN];
    for line in gcode.lines() {
        if let Some(tool) = line.strip_prefix('T').and_then(|at| at.parse().ok()) {
            filament = tool;
        }
        inside |= line.starts_with("; printing object");
        inside &= !line.starts_with("; stop printing object");
        if !line.starts_with("G1 X") {
            continue;
        }
        let word = |of: char| -> Option<f64> {
            (line.split(' ')).find_map(|word| word.strip_prefix(of)?.parse().ok())
        };
        let from = std::mem::replace(&mut x, word('X').unwrap());
        if inside && filament < 2 && word('E').is_some_and(|fed| fed > 0.0) {
            reach = [reach[0].min(from).min(x), reach[1].max(from).max(x)];
        }
    }
    ((reach[1] - reach[0]) * 10.0).round() as i64
}

/// `mixed_filament_surface_indentation`: from both ends of the paint above 0,
/// and to both sides below it.
#[test]
fn what_is_painted_in_a_mix_is_drawn_in_or_spread_out() {
    let width = |model: &Model, by: &str| {
        let set = format!(r#"{{"mixed_filament_surface_indentation": "{by}"}}"#);
        let (gcode, said) = sliced(model, &set);
        assert_eq!(said, Vec::<String>::new());
        painted_width(&gcode)
    };
    let whole = painted_block("1,2,1,50");
    // Its ends run inward at 45 degrees from the block's corners: 1 mm and
    // the diagonal of that along the front, at each.
    assert_eq!(width(&whole, "0") - width(&whole, "1"), 48);
    // Spread out, it goes on to the block's corners and no further.
    assert_eq!(width(&whole, "-1") - width(&whole, "0"), 6);
    assert_eq!(width(&whole, "-1"), width(&whole, "-2"));
    let stripe = striped_block("1,2,1,50", [104.0, 108.0]);
    assert_eq!(width(&stripe, "-1") - width(&stripe, "0"), 20);
}

/// A stripe in a mix too narrow for a line is the part's own on every layer,
/// whichever filament has its turn there, and also in thinner layers.
#[test]
fn a_stripe_in_a_mix_narrower_than_a_line_is_the_parts_own() {
    let laid = |model: &Model, set: &str| -> Vec<String> {
        let (gcode, _) = sliced(model, set);
        assert!(layers(&gcode)[0].iter().all(|layer| *layer == [3].into()));
        (gcode.lines())
            .filter(|line| line.starts_with("G1 X") && line.contains(" E"))
            .map(str::to_owned)
            .collect()
    };
    let striped = striped_block("1,2,1,50", [105.0, 105.3]);
    let mut plain = striped_block("1,2,1,50", [105.0, 105.3]);
    let block = ids(&plain)[0];
    let part = plain.objects()[0].shape().part_ids()[0];
    (plain.set_paint(None, block, PaintKind::Color, &[(part, Vec::new())])).unwrap();
    for set in ["{}", r#"{"dithering_local_z_mode": "1"}"#] {
        assert_eq!(laid(&striped, set), laid(&plain, set), "{set}");
    }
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

/// One object of 4 mm with a part from the bed to 2 mm and one from there up.
fn stacked(row: &str) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block0.stl");
    let mut soup = cuboid([100.0, 100.0, 0.0], [112.0, 112.0, 2.05]).to_vec();
    soup.extend(cuboid([120.0, 100.0, 2.05], [132.0, 112.0, 4.05]));
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    for _ in 0..2 {
        (model.add_filament(None, "#E02020", &FlushBasis::default())).unwrap();
    }
    let rows = Mixed::parse(row, 3).rows().to_vec();
    model.set_mixed(None, rows).unwrap();
    let block = ids(&model)[0];
    model.split_to_parts(Some(&BED), block).unwrap();
    assert_eq!(model.objects()[0].parts(), 2);
    model.set_filament(None, block, 4).unwrap();
    model
}

#[test]
fn a_gradient_starts_over_in_each_part_where_it_is_asked_to() {
    // Ten layers in each part, in the order of the test above both times.
    let (gcode, said) = sliced(&stacked("1,2,1,1,50,0,sm1,r1/0.9/0.25,rp1"), "{}");
    assert_eq!(said, Vec::<String>::new());
    let laid = turns(&gcode);
    assert_eq!(laid[0][..10], [1, 1, 2, 1, 1, 2, 1, 2, 2, 1]);
    assert_eq!(laid[0][10..], [1, 1, 2, 1, 1, 2, 1, 2, 2, 1]);
    let (gcode, _) = sliced(&stacked("1,2,1,1,50,0,sm1,r1/0.9/0.25"), "{}");
    assert_ne!(turns(&gcode), laid);

    // In thinner layers too: each part starts with the first filament alone and
    // ends with the second.
    let (gcode, said) = sliced(&stacked("1,2,1,1,50,0,sm3,r1/0.9/0.1,rp1"), "{}");
    assert_eq!(said, Vec::<String>::new());
    let of = |own: &[(usize, i64)]| own.iter().map(|(tool, _)| *tool).collect::<Vec<_>>();
    let laid = steps(&gcode);
    let ends = [0, 9, 10, 19].map(|layer| of(&laid[layer]));
    assert_eq!(ends, [[1], [2], [1], [2]], "{laid:?}");
    assert!(laid.iter().any(|own| own.len() == 2), "{laid:?}");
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
            "mixed filament 4 (of 1, 2): a thinner layer of each filament in every layer is for what is painted; a part in it is laid in whole layers in turns, as in the reference: dithering_local_z_whole_objects puts a thinner layer of each filament in every layer there too"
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

/// The one mix there is names the last filament: it stays, a number down, when
/// the first is deleted.
#[test]
fn a_mix_of_the_last_filament_outlives_the_first() {
    let mut model = blocks(&[1.0], "2,3,1,40");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    model.remove_filament(None, 1, None).unwrap();
    assert_eq!(model.objects()[0].filament(), Some(3));
    assert_eq!(model.mixed().made_of(3), [1, 2]);
    assert_eq!(model.mixed().row(3).unwrap().mix_b, 40);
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

/// What each layer of a file is laid in, in the order it is, with the top of
/// each step in hundredths of a millimetre: a filament's lines at one height.
fn steps(gcode: &str) -> Vec<Vec<(usize, i64)>> {
    let mut layers: Vec<Vec<(usize, i64)>> = Vec::new();
    let (mut tool, mut z, mut object) = (1, 0, false);
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layers.push(Vec::new());
        } else if line.starts_with("; printing object block") {
            object = true;
        } else if line.starts_with("; stop printing object") {
            object = false;
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = number + 1;
        } else if line.starts_with("G1 ") {
            for word in line.split(';').next().unwrap().split(' ') {
                if let Some(Ok(at)) = word.strip_prefix('Z').map(str::parse::<f64>) {
                    z = (at * 100.0).round() as i64;
                }
            }
            if object && line.starts_with("G1 X") && line.contains(" E") && !line.contains(" E-") {
                let own = layers.last_mut().unwrap();
                if own.last() != Some(&(tool, z)) {
                    own.push((tool, z));
                }
            }
        }
    }
    layers
}

const SUBLAYERS: &str = r#"{"enable_mixed_color_sublayer": "1"}"#;
const WHOLE_PARTS: &str =
    r#"{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1"}"#;

#[test]
fn a_part_in_thinner_layers_has_each_filament_in_every_layer() {
    let mut model = blocks(&[1.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let (gcode, said) = sliced(&model, WHOLE_PARTS);
    assert_eq!(said, Vec::<String>::new());
    let laid = steps(&gcode);
    assert_eq!(laid.len(), 5);
    // The first layer is whole; then half of each, the lower one in the
    // filament that is in hand.
    assert_eq!(laid[0].len(), 1);
    let mut held = laid[0][0].0;
    for (layer, own) in laid.iter().enumerate().skip(1) {
        let top = 25 + 20 * layer as i64;
        // What is seen from above always ends with the same one.
        let low = if layer == 4 { 1 } else { held };
        assert_eq!(*own, [(low, top - 10), (3 - low, top)], "layer {layer}");
        held = 3 - low;
    }
    // A part is laid so only where that is asked for.
    let (gcode, said) = sliced(&model, SUBLAYERS);
    assert!(steps(&gcode).iter().all(|own| own.len() == 1));
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("dithering_local_z_whole_objects"));
}

/// With tools changed in a fixed order (`toolchange_ordering`) a mix is laid in
/// thinner layers all the same, the order held among what ends at one height.
#[test]
fn thinner_layers_keep_a_fixed_order_of_tools() {
    let mut model = blocks(&[2.0, 2.0], "1,2,1,50");
    let own = ids(&model);
    model.set_filament(None, own[0], 4).unwrap();
    model.set_filament(None, own[1], 3).unwrap();
    let set = WHOLE_PARTS.replace(
        '}',
        r#", "toolchange_ordering": "cyclic", "toolchange_cyclic_order": "3,2,1"}"#,
    );
    let (gcode, said) = sliced(&model, &set);
    assert_eq!(said, Vec::<String>::new());
    for (layer, own) in steps(&gcode).iter().enumerate().skip(1) {
        let top = 25 + 20 * layer as i64;
        let (low, high) = (own[0], &own[1..]);
        assert_eq!(low.1, top - 10, "layer {layer}: {own:?}");
        // The third filament, and then the mix's other one.
        assert_eq!(high, [(3, top), (3 - low.0, top)], "layer {layer}: {own:?}");
    }
}

/// What is done on each layer in turn: a filament changed to, on the prime
/// tower or away from it, the tower laid, and lines of the part with their
/// top in hundredths of a millimetre.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Did {
    OnTower(usize),
    Aside(usize),
    Tower,
    Lines(i64),
}

fn done(gcode: &str) -> Vec<Vec<Did>> {
    let mut layers: Vec<Vec<Did>> = vec![Vec::new()];
    let (mut on_tower, mut tower, mut z) = (false, false, 0);
    for line in gcode.lines() {
        let own = layers.last_mut().unwrap();
        if line == "; CHANGE_LAYER" {
            layers.push(Vec::new());
        } else if line.starts_with("; CP TOOLCHANGE ") {
            on_tower = line.ends_with("START") || line.ends_with("WIPE");
        } else if let Some(kind) = line.strip_prefix("; FEATURE: ") {
            tower = kind == "Prime tower";
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            if number < 3 {
                own.push(match on_tower {
                    true => Did::OnTower(number + 1),
                    false => Did::Aside(number + 1),
                });
            }
        } else if line.starts_with("G1 ") {
            for word in line.split(';').next().unwrap().split(' ') {
                if let Some(Ok(at)) = word.strip_prefix('Z').map(str::parse::<f64>) {
                    z = (at * 100.0).round() as i64;
                }
            }
            if line.contains(" X") && line.contains(" E") && !line.contains(" E-") {
                let did = if tower { Did::Tower } else { Did::Lines(z) };
                if own.last() != Some(&did) {
                    own.push(did);
                }
            }
        }
    }
    layers.remove(0);
    layers
}

/// On Bambu's tower a change to a filament for a thinner layer is not primed,
/// and the layer's own visit to the tower comes after the lower of them
/// (Print.cpp `_make_wipe_tower`, GCode.cpp `emit_local_z_unplanned_toolchange`;
/// every change was made on the tower here, which took twice the plastic).
#[test]
fn a_thinner_layer_is_not_primed_on_bambus_tower() {
    let mut model = blocks(&[2.0], "1,2,1,50");
    // Beside the mix one in the third filament, with nothing of it in between.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.stl");
    let low = cuboid([140.0, 100.0, 0.0], [152.0, 112.0, 0.6]);
    let high = cuboid([140.0, 100.0, 1.4], [152.0, 112.0, 2.0]);
    let mesh = Mesh::from_triangle_soup(low.into_iter().chain(high));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    (model.import(Some(&BED), &Model::open(&path).unwrap(), None)).unwrap();
    let own = ids(&model);
    model.set_filament(None, own[0], 4).unwrap();
    model.set_filament(None, own[1], 3).unwrap();
    let set = WHOLE_PARTS.replace('}', r#", "enable_prime_tower": "1"}"#);
    let (gcode, _) = sliced_on(X1C, &model, &set);
    let laid = done(&gcode);
    // Three layers with the block beside, four without, three with it again;
    // each filament of the mix begins where the layer before it ended.
    use Did::{Aside, Lines, OnTower, Tower};
    let third = |to: Did, z: i64| vec![Lines(z - 10), OnTower(3), Tower, Lines(z), to, Lines(z)];
    let alone = |to: Did, z: i64| vec![Lines(z - 10), to, Tower, Lines(z)];
    let (one, two) = (Aside(1), Aside(2));
    assert_eq!(laid[0], [Lines(20), OnTower(3), Tower, Lines(20)]);
    assert_eq!(
        laid[1][..],
        [
            &[one][..],
            &[Lines(30), OnTower(3), Tower, Lines(40), two, Lines(40)]
        ]
        .concat()
    );
    assert_eq!(laid[2], third(one, 60));
    assert_eq!(
        laid[3..7],
        [
            alone(two, 80),
            alone(one, 100),
            alone(two, 120),
            alone(one, 140)
        ]
    );
    assert_eq!(laid[7..9], [third(two, 160), third(one, 180)]);
    // What is seen from above ends with the same filament.
    let last = [Lines(190), two, Lines(200), OnTower(3), Tower, Lines(200)];
    assert_eq!(laid[9], last);
    // Off the tower no higher than off any other part, though the change
    // before it left the head 3 mm up.
    let mut left = 0;
    for layer in gcode.split("; CHANGE_LAYER\n; Z_HEIGHT: ").skip(1) {
        let top: f64 = layer.lines().next().unwrap().parse().unwrap();
        for after in layer.split("; WIPE_TOWER_END\n").skip(1) {
            let mut moves = after.lines().filter_map(|line| line.strip_prefix("G1 Z"));
            let Some(up) = moves.next().and_then(|to| to.split(' ').next()) else {
                continue;
            };
            assert!(up.parse::<f64>().unwrap() < top + 0.41, "{up} at {top}");
            left += 1;
        }
    }
    assert!(left >= 9, "{left}");
}

#[test]
fn what_is_painted_is_laid_in_thinner_layers_beside_the_rest() {
    let model = painted_block("1,2,1,50");
    let (gcode, said) = sliced(&model, SUBLAYERS);
    assert_eq!(said, Vec::<String>::new());
    for (layer, own) in steps(&gcode).iter().enumerate() {
        let top = 25 + 20 * layer as i64;
        let of = |tool: usize| -> Vec<i64> {
            (own.iter())
                .filter(|(own, _)| *own == tool)
                .map(|(_, z)| *z)
                .collect()
        };
        // The block itself always at the layer's own height, after what is lower.
        assert_eq!(of(3), [top], "layer {layer}: {own:?}");
        assert!(own.is_sorted_by_key(|(_, z)| *z), "layer {layer}: {own:?}");
        let mut painted = [of(1), of(2)].concat();
        painted.sort_unstable();
        match layer {
            // Nor the last one, under which the paint ends.
            0..=2 | 9 => assert!(painted.is_empty(), "layer {layer}: {own:?}"),
            _ => assert_eq!(painted, [top - 10, top], "layer {layer}: {own:?}"),
        }
    }
}

#[test]
fn a_gradient_goes_from_one_filament_to_the_other_in_thinner_layers() {
    let mut model = blocks(&[2.0], "1,2,1,1,50,0,r1/0.9/0.1");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let (gcode, said) = sliced(&model, SUBLAYERS);
    assert_eq!(said, Vec::<String>::new());
    let laid = steps(&gcode);
    assert!(laid.iter().all(|own| own.len() <= 2), "{laid:?}");
    // Mostly the first below, mostly the second above: never less of either than
    // the 0.08 mm the nozzle lays, so only the middle is split.
    let first = |layers: &[Vec<(usize, i64)>]| -> i64 {
        let mut under = 0;
        let mut all = 0;
        for own in layers {
            for (tool, z) in own {
                all += if *tool == 1 { z - under } else { 0 };
                under = *z;
            }
        }
        all
    };
    let below = first(&laid[..5]);
    let above = first(&laid) - below;
    assert!(below > 60 && above < 40, "{below} {above}");
    let split = laid.iter().filter(|own| own.len() == 2).count();
    assert_eq!(split, 2, "{laid:?}");
}

#[test]
fn a_part_in_a_gradient_of_several_is_laid_in_thinner_layers() {
    // Filament 1, then 2, then 3 going up, whose row alone asks for it.
    let row = "1,2,1,1,50,0,rs1:0:0.2_2:0.4:0.6_3:0.8:1";
    let mut model = blocks(&[4.0], row);
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let (gcode, said) = sliced(&model, "{}");
    assert_eq!(said, Vec::<String>::new());
    let laid = steps(&gcode);
    let of = |own: &[(usize, i64)]| own.iter().map(|(tool, _)| *tool).collect::<Vec<_>>();
    assert_eq!(of(&laid[0]), [1]);
    assert_eq!(of(&laid[10]), [2]);
    assert_eq!(of(&laid[19]), [3]);
    assert!(laid.iter().any(|own| own.len() == 2), "{laid:?}");
}

/// In a height range the gradient goes from the first of its layers to the
/// last (PrintObjectSlice.cpp `gradient_t_for_row`), also where none of them
/// is split: here it went by the whole object's height, so that a range in
/// its middle never came to filament 3.
#[test]
fn a_gradient_in_a_height_range_goes_from_its_first_layer_to_its_last() {
    let mut model = blocks(&[15.0], "1,2,1,1,50,0,sm3,rs1:0:0.2_2:0.4:0.6_3:0.8:1");
    let block = ids(&model)[0];
    let range = edge_engine::LayerRange {
        min_z: 3.75,
        max_z: 9.0,
        settings: vec![("extruder".into(), "4".into())],
    };
    model
        .set_height_ranges(Some(&BED), block, vec![range])
        .unwrap();
    let (gcode, _) = sliced(&model, "{}");
    let laid: String = (steps(&gcode).iter())
        .map(|own| {
            assert_eq!(own.len(), 1, "{own:?}");
            own[0].0.to_string()
        })
        .collect();
    let laid = laid.trim_start_matches('1');
    // As the reference has it on a U1.
    assert_eq!(laid.trim_end_matches('1'), "21222222222323333333");
}

/// The plastic after each `;TYPE:` of a file, in mm of filament.
fn plastic(gcode: &str) -> std::collections::BTreeMap<String, f64> {
    let mut all = std::collections::BTreeMap::new();
    let mut kind = String::new();
    for line in gcode.lines() {
        if let Some(own) = line.strip_prefix(";TYPE:") {
            kind = own.to_owned();
        } else if line.starts_with("G1 X")
            && let Some(Ok(e)) = (line.split(" E").nth(1))
                .and_then(|rest| rest.split(' ').next())
                .map(str::parse::<f64>)
            && e > 0.0
        {
            *all.entry(kind.clone()).or_default() += e;
        }
    }
    all
}

/// A plate on a post, in filament `of`, with a block in filament `beside`
/// next to it.
fn table(of: usize, beside: usize) -> Model {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block0.stl");
    let post = cuboid([116.0, 116.0, 0.0], [120.0, 120.0, 1.2]);
    let plate = cuboid([106.0, 106.0, 1.2], [130.0, 130.0, 2.0]);
    let mesh = Mesh::from_triangle_soup(post.into_iter().chain(plate));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = blocks(&[2.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, beside).unwrap();
    (model.set_transforms(
        Some(&BED),
        &[(
            model.objects()[0].copies()[0].id(),
            edge_mesh::Transform::translation([60.0, 106.0, 0.0]),
        )],
    ))
    .unwrap();
    let table = Model::open(&path).unwrap();
    model.import(Some(&BED), &table, None).unwrap();
    let table = ids(&model)[1];
    model.set_filament(None, table, of).unwrap();
    model
}

#[test]
fn supports_of_a_mix_in_thinner_layers_are_laid() {
    // Everything on the plate in the mix: nothing but the supports is as
    // thick as its layer.
    let model = table(4, 4);
    let supported = |set: &str| {
        let set = format!(r#"{{"enable_support": "1", "support_type": "normal(auto)", {set}}}"#);
        let laid = plastic(&sliced(&model, &set).0);
        (laid["Support"], laid["Support interface"])
    };
    let whole = supported(r#""enable_mixed_color_sublayer": "0""#);
    assert!(whole.0 > 1.0 && whole.1 > 1.0, "{whole:?}");
    let thin =
        supported(r#""enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1""#);
    assert!(
        (whole.0 - thin.0).abs() < 0.01 * whole.0,
        "{whole:?} {thin:?}"
    );
    assert!(
        (whole.1 - thin.1).abs() < 0.01 * whole.1,
        "{whole:?} {thin:?}"
    );
}

#[test]
fn changes_are_flushed_beside_thinner_layers_and_leave_those_alone() {
    // What is beside the block, in filament 3 or 1, is as thick as its
    // layers; the block is in thinner ones.
    let mut beside = blocks(&[2.0, 2.0], "1,2,1,50");
    let [block, other] = ids(&beside)[..] else {
        panic!()
    };
    beside.set_filament(None, block, 4).unwrap();
    beside.set_filament(None, other, 3).unwrap();
    let set = |more: &str| {
        format!(
            r#"{{"enable_support": "1", "support_type": "normal(auto)",
                "enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                "enable_prime_tower": "1", "purge_in_prime_tower": "1", "wipe_tower_y": ["170"],
                "single_extruder_multi_material": "1", "flush_multiplier": "1",
                "enable_filament_ramming": "0", "ooze_prevention": "0",
                "top_shell_layers": "1", "bottom_shell_layers": "1",
                "flush_volumes_matrix": ["0", "90", "90", "90", "0", "90", "90", "90", "0"],
                {more}}}"#
        )
    };
    let of_block = |gcode: &str| -> Vec<Vec<(usize, i64)>> {
        // The first object is the block.
        let mut own = String::new();
        let mut on = true;
        for line in gcode.lines() {
            if line.starts_with("; printing object") {
                on = line.contains("id:0 ");
            }
            if on || !line.contains(" E") {
                own.push_str(line);
                own.push('\n');
            }
        }
        steps(&own)
    };
    let off = r#""flush_into_support": "0", "flush_into_infill": "0""#;
    for (model, into) in [
        (
            &table(1, 4),
            r#""flush_into_support": "1", "flush_into_infill": "0""#,
        ),
        (
            &beside,
            r#""flush_into_support": "0", "flush_into_infill": "1""#,
        ),
        (
            &beside,
            r#""flush_into_support": "0", "flush_into_objects": "1""#,
        ),
    ] {
        let (plain, _) = sliced(model, &set(off));
        let laid = of_block(&plain);
        assert!(laid.iter().skip(1).all(|own| own.len() == 2), "{laid:?}");
        let (gcode, _) = sliced(model, &set(into));
        assert_eq!(of_block(&gcode), laid, "{into}");
        // The same is laid, but for the tower, which is smaller.
        let (before, after) = (plastic(&plain), plastic(&gcode));
        for (kind, own) in &before {
            let now = after[kind];
            match kind.as_str() {
                "Prime tower" => assert!(now < 0.99 * own, "{into}: {own} {now}"),
                _ => assert!(
                    (own - now).abs() < 0.02 * own + 0.05,
                    "{into} {kind}: {own} {now}"
                ),
            }
        }
    }
}

/// The filament and the height, in hundredths of a mm, of what is laid of the
/// plate's first object, in turn; and how far under what is laid already the
/// nozzle goes from one object to another, in mm.
fn first_object(gcode: &str) -> (Vec<(usize, i64)>, f64) {
    let mut own: Vec<(usize, i64)> = Vec::new();
    let (mut tool, mut z, mut at, mut mine) = (1, 0.0_f64, 0.0_f64, false);
    let (mut high, mut low, mut relative) = (0.0_f64, 0.0_f64, false);
    for line in gcode.lines() {
        if line.starts_with("; printing object") {
            mine = line.contains("id:0 ");
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = number + 1;
        } else if line == "G90" || line == "G91" {
            relative = line == "G91";
        } else if line.starts_with("G1 ") {
            let line = line.split(';').next().unwrap();
            let word = |axis: char| {
                (line.split(' ')).find_map(|word| word.strip_prefix(axis)?.parse::<f64>().ok())
            };
            let from = if relative { z } else { 0.0 };
            z = word('Z').map_or(z, |to| from + to);
            let Some(x) = word('X').filter(|_| !relative) else {
                continue;
            };
            if word('E').is_some_and(|e| e > 0.0) {
                high = high.max(z);
                let laid = (tool, (z * 100.0).round() as i64);
                if mine && own.last() != Some(&laid) {
                    own.push(laid);
                }
            } else if (x - at).abs() > 20.0 {
                low = low.max(high - z);
            }
            at = x;
        }
    }
    (own, low)
}

#[test]
fn thinner_layers_beside_an_object_of_other_layer_heights_stay_as_they_are() {
    // The mix at the plate's layers or its own, beside thicker and thinner
    // ones: what is laid of it is what is laid of it alone.
    for (of_mix, beside) in [("0.2", "0.28"), ("0.28", "0.2"), ("0.28", "0.12")] {
        let mut alone = blocks(&[1.37], "1,2,1,50");
        let block = ids(&alone)[0];
        alone.set_filament(None, block, 4).unwrap();
        let set = |height: &str| {
            format!(
                r#"{{"enable_mixed_color_sublayer": "1", "enable_prime_tower": "0",
                    "dithering_local_z_whole_objects": "1", "layer_height": "{height}"}}"#
            )
        };
        let (gcode, _) = sliced(&alone, &set(of_mix));
        let (expected, _) = first_object(&gcode);
        assert!(expected.len() > 8, "{expected:?}");

        let mut both = blocks(&[1.37, 1.37], "1,2,1,50");
        let [mix, other] = ids(&both)[..] else {
            panic!()
        };
        both.set_filament(None, mix, 4).unwrap();
        both.set_filament(None, other, 1).unwrap();
        for (object, height) in [(mix, of_mix), (other, beside)] {
            let own = [("layer_height".to_owned(), Some(height.into()))];
            both.set_object_settings(Some(&BED), object, &own).unwrap();
        }
        let (gcode, said) = sliced(&both, &set("0.2"));
        assert_eq!(said, Vec::<String>::new());
        let (laid, low) = first_object(&gcode);
        assert_eq!(laid, expected, "{of_mix} beside {beside}");
        assert!(low < 0.001, "{of_mix} beside {beside}: {low} mm too low");
    }
}

/// The 0.4 and 0.6 mm nozzles of a U1 with two sizes, two of each.
const U1_TWO_SIZES: On = [
    "Snapmaker",
    "Snapmaker U1 (0.4+0.6 nozzle)",
    "0.20mm Standard @Snapmaker U1 (0.4+0.6 nozzle)",
    "Generic PLA @U1 0.4 nozzle",
];

#[test]
fn what_keeps_layers_from_being_laid_thinner_is_said() {
    // The third filament is the wide nozzle's.
    let mut model = blocks(&[1.0, 1.0], "1,2,1,50;1,3,1,50");
    let [left, right] = ids(&model)[..] else {
        panic!()
    };
    model.set_filament(None, left, 4).unwrap();
    model.set_filament(None, right, 3).unwrap();
    // As thick as both lay them, the layers are split.
    let (gcode, said) = sliced_on(U1_TWO_SIZES, &model, WHOLE_PARTS);
    assert_eq!(said, Vec::<String>::new());
    let (laid, _) = first_object(&gcode);
    assert_eq!(laid[1..3], [(1, 35), (2, 45)], "{laid:?}");
    // A wide nozzle lays 0.08 mm layers two at a time; it is in no mix here.
    let thin = r#"{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                   "layer_height": "0.08"}"#;
    let (_, said) = sliced_on(U1_TWO_SIZES, &model, thin);
    assert_eq!(said, Vec::<String>::new());
}

/// Beside a finer nozzle a 0.6 mm nozzle lays layers of 0.08 mm two at a time:
/// each two are one turn. Counted layer by layer, only every second turn would
/// be seen, and an even mix would be all in one filament.
#[test]
fn layers_a_wide_nozzle_lays_as_one_are_one_turn() {
    // The first two filaments are the wide nozzles'.
    let set = r#"{"layer_height": "0.08", "nozzle_diameter": ["0.6", "0.6", "0.4", "0.4"]}"#;
    let laid = |model: &Model, at: usize| -> Vec<Vec<usize>> {
        let (gcode, _) = sliced_on(U1_TWO_SIZES, model, set);
        (layers(&gcode).swap_remove(at).into_iter())
            .map(|layer| layer.into_iter().filter(|own| *own != 3).collect())
            .filter(|layer: &Vec<usize>| !layer.is_empty())
            .collect()
    };
    for (row, turns) in [
        ("1,2,1,50", [[1].as_slice(), &[2], &[1], &[2], &[1], &[2]]),
        ("1,2,1,25", [&[1], &[1], &[1], &[2], &[1], &[1]]),
        (
            "1,2,1,1,50,0,112,221",
            [&[1, 2], &[1, 2], &[1, 2], &[1, 2], &[1, 2], &[1, 2]],
        ),
    ] {
        let mut model = blocks(&[2.0, 2.0], row);
        let [left, right] = ids(&model)[..] else {
            panic!()
        };
        model.set_filament(None, left, 4).unwrap();
        model.set_filament(None, right, 3).unwrap();
        let own = laid(&model, 0);
        assert!(own.len() < 15, "{row}: two layers at a time: {own:?}");
        assert_eq!(own[..6], turns, "{row}");
    }
    // Where it is painted as well, from where the paint begins.
    let mut model = painted_block("1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 3).unwrap();
    let own = laid(&model, 0);
    let turns: Vec<usize> = own.concat();
    assert!(
        turns.len() > 6 && turns.windows(2).all(|two| two[0] != two[1]),
        "{own:?}"
    );
}

/// With the first two filaments on 0.8 mm nozzles and the others on 0.4 mm
/// ones: layers of 0.2 mm, which the wide ones lay two at a time, or alone.
fn on_wide_nozzles(more: &str) -> String {
    format!(
        r#"{{"layer_height": "0.2", "nozzle_diameter": ["0.8", "0.8", "0.4", "0.4"],
            "min_layer_height": ["0.16", "0.16", "0.08", "0.08"],
            "max_layer_height": ["0.56", "0.56", "0.32", "0.32"]{more}}}"#
    )
}

/// What a wide nozzle lays two layers of together has each filament of the mix
/// in it, the lower one up to the top of the layer under it: 0.2 mm of each, as
/// `adapt_local_z_ratio_plan_to_merge_bands` has it.
#[test]
fn a_slab_of_several_layers_has_each_filament_in_it() {
    let set = on_wide_nozzles(
        r#", "enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1""#,
    );
    let mut model = blocks(&[2.0, 2.0], "1,2,1,50;1,2,1,25");
    let [left, right] = ids(&model)[..] else {
        panic!()
    };
    model.set_filament(None, right, 3).unwrap();
    let slabs = |model: &Model| -> (Vec<Vec<(usize, i64)>>, Vec<String>) {
        let (gcode, said) = sliced_on(U1_TWO_SIZES, model, &set);
        let laid = (steps(&gcode).into_iter().skip(1))
            .map(|own| own.into_iter().filter(|(tool, _)| *tool != 3).collect())
            .filter(|own: &Vec<_>| !own.is_empty())
            .collect();
        (laid, said)
    };
    model.set_filament(None, left, 4).unwrap();
    let (laid, said) = slabs(&model);
    assert_eq!(said, Vec::<String>::new());
    assert!((3..=5).contains(&laid.len()), "{laid:?}");
    let mut held = None;
    for own in &laid[..laid.len() - 1] {
        let [(low, under), (high, top)] = own[..] else {
            panic!("{laid:?}")
        };
        assert_eq!((low + high, top - under), (3, 20), "{laid:?}");
        assert!(held.is_none_or(|held| held == low), "{laid:?}");
        held = Some(high);
    }
    // A quarter is too thin for the nozzle in one, and is in every other.
    model.set_filament(None, left, 5).unwrap();
    let (laid, said) = slabs(&model);
    assert!(
        said.len() == 1 && said[0].contains("2 of the 4 slabs"),
        "{said:?}"
    );
    assert_eq!(laid[0].len(), 1, "{laid:?}");
    assert_eq!(laid[1].len(), 2, "{laid:?}");
    assert_eq!(laid[2].len(), 1, "{laid:?}");
}

/// Laid in whole turns, a mix takes them layer by layer from a wide nozzle that
/// can lay one alone, painted or a part in it, even or a gradient.
#[test]
fn a_mix_takes_turns_by_the_layer_where_its_nozzle_lays_one_alone() {
    let set = on_wide_nozzles("");
    let laid = |model: &Model| -> Vec<Vec<usize>> {
        let (gcode, _) = sliced_on(U1_TWO_SIZES, model, &set);
        (layers(&gcode).swap_remove(0).into_iter())
            .map(|layer| layer.into_iter().filter(|own| *own != 3).collect())
            .collect()
    };
    let mut model = blocks(&[2.0, 2.0], "1,2,1,50");
    let [left, right] = ids(&model)[..] else {
        panic!()
    };
    model.set_filament(None, left, 4).unwrap();
    model.set_filament(None, right, 3).unwrap();
    let own = laid(&model);
    assert_eq!(own[..6], [[1], [2], [1], [2], [1], [2]]);
    let mut model = painted_block("1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 3).unwrap();
    let own = laid(&model);
    // The top layer holds no paint, nor does it from nozzles of one size.
    assert_eq!(own[3..9], [[1], [2], [1], [2], [1], [2]], "{own:?}");
}

/// Supports go by the nozzle of the part they hold up, also where that is in a
/// mix (SupportMergePlan.cpp): beside a finer nozzle they are the wide one's,
/// several layers at a time.
#[test]
fn supports_go_by_the_nozzle_of_a_part_in_a_mix() {
    let of = |filament: usize| {
        let set = on_wide_nozzles(
            r#", "enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                "enable_support": "1", "support_type": "normal(auto)""#,
        );
        let gcode = sliced_on(U1_TWO_SIZES, &table(filament, 3), &set).0;
        plastic(&gcode)["Support"]
    };
    let (plain, mixed) = (of(1), of(4));
    assert!(plain > 1.0, "{plain}");
    assert!((plain - mixed).abs() < 0.02 * plain, "{plain} {mixed}");
}

/// How wide the outer walls of each filament are, in hundredths of a
/// millimetre, and between what they stand, by the plastic's edge.
fn outer_walls(gcode: &str) -> std::collections::BTreeMap<usize, (BTreeSet<i64>, [i64; 4])> {
    let number = |text: &str| text.trim().parse::<f64>().ok();
    let mut found = std::collections::BTreeMap::new();
    let (mut tool, mut width, mut wall, mut first) = (1, 0.0, false, 0);
    let mut at = [0.0f64; 2];
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            first += 1;
        } else if let Some(kind) = line.strip_prefix(";TYPE:") {
            wall = kind == "Outer wall";
        } else if let Some(own) = line.strip_prefix(";WIDTH:").and_then(number) {
            width = own;
        } else if let Some(Ok(own)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = own + 1;
        } else if line.starts_with("G0 X") || line.starts_with("G1 X") {
            let from = at;
            for word in line.split(';').next().unwrap().split(' ') {
                match (word.chars().next(), word.get(1..).and_then(number)) {
                    (Some('X'), Some(x)) => at[0] = x,
                    (Some('Y'), Some(y)) => at[1] = y,
                    _ => {}
                }
            }
            // The first layer is squeezed onto the bed.
            if wall && first > 1 && line.contains(" E") && !line.contains(" E-") {
                let (widths, edge) =
                    (found.entry(tool)).or_insert((BTreeSet::new(), [i64::MAX, i64::MAX, 0, 0]));
                widths.insert((width * 100.0).round() as i64);
                for [x, y] in [from, at] {
                    let of = |own: f64| (own * 100.0).round() as i64;
                    edge[0] = edge[0].min(of(x - width / 2.0));
                    edge[1] = edge[1].min(of(y - width / 2.0));
                    edge[2] = edge[2].max(of(x + width / 2.0));
                    edge[3] = edge[3].max(of(y + width / 2.0));
                }
            }
        }
    }
    found
}

/// A mix of filaments on nozzles of two sizes in whole layers in turns: each
/// layer is as wide as its own nozzle lays any, and they end on one outline.
#[test]
fn a_mix_on_two_nozzle_sizes_takes_whole_layers_in_turns() {
    let mut model = blocks(&[2.0], "1,3,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let (gcode, said) = sliced_on(U1_TWO_SIZES, &model, "{}");
    assert_eq!(said, Vec::<String>::new());
    let own = turns(&gcode).swap_remove(0);
    assert_eq!(own.len(), 10, "{own:?}");
    assert!(own.windows(2).all(|two| two[0] + two[1] == 4), "{own:?}");
    let walls = outer_walls(&gcode);
    let (fine, wide) = (&walls[&1], &walls[&3]);
    assert_eq!(fine.1, wide.1, "one outline");
    assert!(fine.0.iter().max() < wide.0.iter().min(), "{walls:?}");
    // The widths are those of parts in each of the two.
    for (filament, own) in [(1, fine), (3, wide)] {
        model.set_filament(None, block, filament).unwrap();
        let (gcode, _) = sliced_on(U1_TWO_SIZES, &model, "{}");
        assert_eq!(outer_walls(&gcode)[&filament], *own);
    }
    // Painted on, it goes over to the two as any mix does.
    let mut model = painted_block("1,3,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 2).unwrap();
    let (gcode, said) = sliced_on(U1_TWO_SIZES, &model, "{}");
    assert_eq!(said, Vec::<String>::new());
    let own: Vec<usize> = (layers(&gcode).swap_remove(0).into_iter())
        .map(|layer| layer.into_iter().filter(|own| *own != 2).sum())
        .collect();
    assert_eq!(own[..9], [0, 0, 0, 1, 3, 1, 3, 1, 3], "{own:?}");
    // Only the sparse fill in it.
    let model = blocks(&[5.0], "1,3,1,50");
    let (gcode, _) = sliced_on(U1_TWO_SIZES, &model, r#"{"sparse_infill_filament": "4"}"#);
    let laid = plastic_by_tool(&gcode, "Sparse infill");
    assert!(laid[&1] > 0.0 && laid[&3] > 0.0, "{laid:?}");
}

/// The filament's length each tool lays of a kind of line, in mm.
fn plastic_by_tool(gcode: &str, of: &str) -> std::collections::BTreeMap<usize, f64> {
    let mut laid = std::collections::BTreeMap::new();
    let (mut tool, mut kind) = (1, "");
    for line in gcode.lines() {
        if let Some(own) = line.strip_prefix(";TYPE:") {
            kind = own;
        } else if let Some(Ok(own)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = own + 1;
        } else if kind == of
            && line.starts_with("G1 X")
            && let Some(Ok(length)) = (line.split(" E").nth(1))
                .map(|rest| rest.split([' ', ';']).next().unwrap_or("").parse::<f64>())
            && length > 0.0
        {
            *laid.entry(tool).or_insert(0.0) += length;
        }
    }
    laid
}

/// Any other way of laying such a mix is refused, by name and with what to
/// change: the reference lays lines its nozzles can't, or leaves layers out.
#[test]
fn a_mix_on_two_nozzle_sizes_is_refused_any_other_way() {
    let refused = |model: &Model, set: &str| -> Option<String> {
        let profiles = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles");
        let [vendor, machine, process, filament] = U1_TWO_SIZES;
        let vendor = Vendor::open(&profiles, vendor).unwrap();
        let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
        let filament = preset(Kind::Filament, filament);
        let chosen = Chosen {
            machine: Some(preset(Kind::Machine, machine)),
            process: Some(preset(Kind::Process, process)),
            filaments: vec![filament; 3],
        };
        let overrides = Overrides {
            settings: Settings::from_json(set).unwrap(),
            profiles: Some(profiles),
            ..Overrides::default()
        };
        let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides);
        let sliced = job.and_then(|job| edge_engine::slice(job, &Unwatched));
        sliced.err().map(|error| error.to_string())
    };
    let part = |row: &str| {
        let mut model = blocks(&[2.0], row);
        let block = ids(&model)[0];
        model.set_filament(None, block, 4).unwrap();
        model
    };
    let even = "1,3,1,1,50,0";
    let sublayers = r#"{"enable_mixed_color_sublayer": "1"}"#;
    let split = r#"{"dithering_local_z_mode": "1"}"#;
    for (row, set, what, instead) in [
        (
            even,
            sublayers,
            "enable_mixed_color_sublayer",
            "turn that off",
        ),
        (even, split, "dithering_local_z_mode", "turn that off"),
        (
            "1,3,1,1,50,0,sm2",
            "{}",
            "its own method splits",
            "whole layers",
        ),
        ("1,3,1,1,50,0,13,31", "{}", "an order each", "one pattern"),
        (
            "1,3,1,1,50,0,r1/0.9/0.1",
            "{}",
            "a gradient",
            "turn its gradient off",
        ),
        (
            "1,3,1,1,50,0,xa0.05",
            r#"{"mixed_filament_component_bias_enabled": "1"}"#,
            "it has a bias",
            "set its bias to 0",
        ),
        // The 0.6 mm nozzle lays 0.12 mm and more, the 0.4 mm one up to 0.28.
        (
            even,
            r#"{"layer_height": "0.1"}"#,
            "layer 2 is 0.1 mm high",
            "0.12 and 0.28 mm",
        ),
        (
            even,
            r#"{"initial_layer_print_height": "0.1"}"#,
            "layer 1 is 0.1 mm high",
            "initial_layer_print_height",
        ),
    ] {
        for model in [part(row), painted_whole(row)] {
            let said = refused(&model, set).unwrap_or_else(|| panic!("{row} {set}"));
            assert!(
                said.contains("mixed filament 4 (of 1, 3) is laid from nozzles of 0.4 and 0.6 mm")
                    && said.contains(what)
                    && said.contains(instead)
                    && said.contains("no G-code was written"),
                "{row} {set}: {said}"
            );
        }
    }
    // A row that asks for whole layers itself has them whatever the project says.
    assert_eq!(refused(&part("1,3,1,1,50,0,sm1"), split), None);
    assert_eq!(refused(&part(even), "{}"), None);
    // Nothing is printed in it.
    assert_eq!(refused(&blocks(&[2.0], even), sublayers), None);
}

/// A block in filament 3 painted all over in filament 4.
fn painted_whole(row: &str) -> Model {
    let mut model = blocks(&[2.0], row);
    let block = ids(&model)[0];
    model.set_filament(None, block, 3).unwrap();
    let part = model.objects()[0].shape().part_ids()[0];
    let count = model.objects()[0].shape().parts()[0].mesh.triangles.len();
    let codes = (0..count as u32).map(|at| (at, "1C".to_owned())).collect();
    (model.set_paint(None, block, PaintKind::Color, &[(part, codes)])).unwrap();
    model
}

/// One object after another, each is laid as it is alone.
#[test]
fn thinner_layers_are_laid_object_by_object_too() {
    for (rows, set) in [
        ("1,2,1,50", r#""enable_mixed_color_sublayer": "1""#),
        ("1,2,1,25", r#""dithering_local_z_mode": "1""#),
    ] {
        let set = |more: &str| {
            format!(
                r#"{{{set}, "dithering_local_z_whole_objects": "1", "enable_prime_tower": "0"{more}}}"#
            )
        };
        let mut alone = blocks(&[2.0], rows);
        let block = ids(&alone)[0];
        alone.set_filament(None, block, 4).unwrap();
        let (gcode, _) = sliced(&alone, &set(""));
        let alone = steps(&gcode);
        let mut both = blocks(&[2.0, 2.0], rows);
        for block in ids(&both) {
            both.set_filament(None, block, 4).unwrap();
        }
        let (gcode, said) = sliced(&both, &set(r#", "print_sequence": "by object""#));
        assert_eq!(said, Vec::<String>::new());
        let laid = steps(&gcode);
        assert_eq!(laid.len(), 2 * alone.len());
        assert_eq!(laid[..alone.len()], alone);
        // The second begins in the filament in hand; its layers are no less
        // thin and go from the lowest up.
        let tops = |layers: &[Vec<(usize, i64)>]| -> Vec<Vec<i64>> {
            (layers.iter())
                .map(|own| own.iter().map(|(_, z)| *z).collect())
                .collect()
        };
        assert_eq!(tops(&laid[alone.len()..]), tops(&alone));
    }
}

/// What a part has beside its split walls on the layer's own height goes after
/// them on each copy, whatever filament the copy before ended with.
#[test]
fn a_copys_thinner_layers_go_from_the_lowest_up() {
    let mut model = painted_block("1,2,1,25");
    let block = ids(&model)[0];
    model.set_filament(None, block, 2).unwrap();
    let set = r#"{"dithering_local_z_mode": "1", "print_sequence": "by object"}"#;
    let (gcode, said) = sliced(&model, set);
    assert_eq!(said, Vec::<String>::new());
    let laid = steps(&gcode);
    assert!(laid.iter().any(|own| own.len() > 2), "{laid:?}");
    for (layer, own) in laid.iter().enumerate() {
        assert!(own.is_sorted_by_key(|(_, z)| *z), "layer {layer}: {own:?}");
    }
}

/// An object with thinner layers is not contoured, and its layers are cut
/// through their middle; one beside it is contoured
/// (PrintObject.cpp `need_z_contouring`).
#[test]
fn an_object_with_thinner_layers_is_not_contoured() {
    // A slope 12 mm long that rises by 0.6 mm.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("block0.stl");
    let mut slope = cuboid([100.0, 100.0, 0.0], [112.0, 112.0, 1.6]);
    for corner in slope.iter_mut().flatten() {
        if corner[2] > 1.0 && corner[0] < 105.0 {
            corner[2] = 1.0;
        }
    }
    let mesh = Mesh::from_triangle_soup(slope);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = blended(Model::open(&path).unwrap(), "1,2,1,50");
    let block = ids(&model)[0];
    // Lines that change height as they go.
    let sloped = |gcode: &str| {
        (gcode.lines())
            .filter(|line| line.starts_with("G1 X") && line.contains(" Z") && line.contains(" E"))
            .count()
    };
    let on = r#"{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                 "zaa_enabled": "1", "z_hop": "0"}"#;
    model.set_filament(None, block, 1).unwrap();
    let (gcode, _) = sliced(&model, on);
    assert!(sloped(&gcode) > 10);
    model.set_filament(None, block, 4).unwrap();
    let (thin, said) = sliced(&model, on);
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(sloped(&thin), 0);
    let off = on.replace(r#""zaa_enabled": "1""#, r#""zaa_enabled": "0""#);
    let (flat, _) = sliced(&model, &off);
    assert_eq!(steps(&thin), steps(&flat));
    assert!(steps(&thin)[1].len() > 1);
}

/// Layers too thin to be split go by what each filament is owed as well, from
/// the second on, so that they begin with the first of the mix.
#[test]
fn layers_too_thin_to_split_go_by_what_each_filament_is_owed() {
    let mut model = blocks(&[1.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let set = r#"{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                  "layer_height": "0.12"}"#;
    let (gcode, _) = sliced(&model, set);
    let laid: Vec<Vec<usize>> = (steps(&gcode).iter())
        .map(|own| own.iter().map(|(tool, _)| *tool).collect())
        .collect();
    assert_eq!(laid[..6], [[1], [1], [2], [1], [2], [1]]);
}

#[test]
fn walls_are_split_in_turns_and_fill_is_whole() {
    let mut model = blocks(&[1.0], "1,2,1,25");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let whole = r#""dithering_local_z_mode": "1", "dithering_local_z_whole_objects": "1""#;
    let (gcode, said) = sliced(&model, &format!("{{{whole}}}"));
    assert_eq!(said, Vec::<String>::new());
    let laid = steps(&gcode);
    // The first layer whole; then 0.07 mm of the second under 0.13 mm of the
    // first, with the fill in the filament whose layer it is: every fourth in
    // the second.
    assert_eq!(laid[0], [(1, 25)]);
    for (layer, own) in laid.iter().enumerate().skip(1) {
        let top = 25 + 20 * layer as i64;
        assert_eq!(own[0], (2, top - 13), "layer {layer}: {own:?}");
        let mut over = own[1..].to_vec();
        over.sort_unstable();
        over.dedup();
        let fill = mixed_turn(layer);
        let expected = if fill == 1 {
            vec![(1, top)]
        } else {
            vec![(1, top), (2, top)]
        };
        assert_eq!(over, expected, "layer {layer}: {own:?}");
    }
    // With the fill split too, nothing of the second lies at the layer's top.
    let (gcode, _) = sliced(
        &model,
        &format!("{{{whole}, \"dithering_local_z_infill\": \"1\"}}"),
    );
    for (layer, own) in steps(&gcode).iter().enumerate().skip(1) {
        let top = 25 + 20 * layer as i64;
        assert_eq!(*own, [(2, top - 13), (1, top)], "layer {layer}");
    }
    // Only what is painted is split without that.
    let (gcode, said) = sliced(&model, r#"{"dithering_local_z_mode": "1"}"#);
    assert!(steps(&gcode).iter().all(|own| own.len() == 1));
    assert!(said[0].contains("splitting its layers in turns is for what is painted"));
}

/// The filament of a whole layer of a quarter of the second.
fn mixed_turn(layer: usize) -> usize {
    let place = edge_config::mixed::Place {
        layer,
        print_z: 0.25 + 0.2 * layer as f64,
        height: 0.2,
    };
    Mixed::parse("1,2,1,25", 3).at(4, place)
}

#[test]
fn a_filament_may_come_more_than_once_in_a_layer() {
    let mut model = blocks(&[1.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let set = r#"{"dithering_local_z_mode": "1", "dithering_local_z_whole_objects": "1",
                  "dithering_local_z_infill": "1", "mixed_filament_height_upper_bound": "0.06"}"#;
    let (gcode, _) = sliced(&model, set);
    for (layer, own) in steps(&gcode).iter().enumerate().skip(1) {
        let top = 25 + 20 * layer as i64;
        let expected = [(1, top - 15), (2, top - 10), (1, top - 5), (2, top)];
        assert_eq!(*own, expected, "layer {layer}");
    }
}

#[test]
fn a_painted_mix_is_split_as_if_the_parts_mix_were_not_there() {
    // The block in filament 5, half of each; its front in filament 4.
    let model = painted_block("1,2,1,25;1,3,1,50");
    let block = ids(&model)[0];
    let mut model = model;
    model.set_filament(None, block, 5).unwrap();
    let (gcode, _) = sliced(&model, r#"{"dithering_local_z_mode": "1"}"#);
    for (layer, own) in steps(&gcode).iter().enumerate().take(9).skip(3) {
        let top = 25 + 20 * layer as i64;
        assert_eq!(own[0], (2, top - 13), "layer {layer}: {own:?}");
        assert!(
            own[1..].iter().all(|(_, z)| *z == top),
            "layer {layer}: {own:?}"
        );
    }
}

/// How thick each layer over the first is, in hundredths of a millimetre.
fn thick(model: &Model, set: &str) -> Vec<i64> {
    let (gcode, said) = sliced(model, set);
    for key in ["dithering_z_step_size: ", "mixed_filament_gradient_mode: "] {
        assert!(!said.iter().any(|said| said.starts_with(key)), "{said:?}");
    }
    let tops: Vec<i64> = (gcode.lines())
        .filter_map(|line| line.strip_prefix(";Z:"))
        .map(|top| (top.parse::<f64>().unwrap() * 100.0).round() as i64)
        .collect();
    tops.windows(2).map(|two| two[1] - two[0]).collect()
}

#[test]
fn layers_are_as_thick_as_a_painted_mix_asks_for() {
    let painted = painted_block("1,2,1,25");
    let plain = blocks(&[1.0], "1,2,1,25");
    let all = |thick: Vec<i64>, one: i64| !thick.is_empty() && thick.iter().all(|own| *own == one);
    let step = r#"{"dithering_z_step_size": "0.1"}"#;
    // It is painted from 0.6 mm up: under that the layers stay.
    let own = thick(&painted, step);
    assert_eq!(own[..2], [20, 20]);
    assert!(own[2..].iter().all(|own| *own == 10), "{own:?}");
    assert!(all(thick(&plain, step), 20));
    let everywhere =
        r#"{"dithering_z_step_size": "0.1", "dithering_step_painted_zones_only": "0"}"#;
    let own = thick(&plain, everywhere);
    assert!(own[1..].iter().all(|own| *own == 10), "{own:?}");
    // Split layers go before it, as in the reference.
    let split = r#"{"dithering_z_step_size": "0.1", "dithering_local_z_mode": "1"}"#;
    assert!(!thick(&painted, split).contains(&10));
    // A quarter of the second between 0.04 and 0.16 mm.
    let by_height = r#"{"mixed_filament_gradient_mode": "1"}"#;
    let own = thick(&painted, by_height);
    assert!(
        own.windows(2).any(|two| *two == [13, 7]) && own.windows(2).any(|two| *two == [7, 13]),
        "{own:?}"
    );
    assert!(all(thick(&plain, by_height), 20));
}

#[test]
fn a_thin_pass_says_how_high_it_is() {
    let mut model = blocks(&[1.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    // What each line laid is said to be, a layer at a time.
    let heights = |set: &str| {
        let (gcode, _) = sliced(&model, set);
        let mut layers: Vec<Vec<f64>> = Vec::new();
        let (mut height, mut object) = (0.0, false);
        for line in gcode.lines() {
            if line == ";LAYER_CHANGE" {
                layers.push(Vec::new());
            } else if let Some(said) = line.strip_prefix(";HEIGHT:") {
                height = said.parse().unwrap();
            } else if let Some(kind) = line.strip_prefix(";TYPE:") {
                object = kind.contains("wall") || kind.contains("solid") || kind.contains("urface");
            } else if object && line.starts_with("G1 X") && line.contains(" E0.") {
                let own = layers.last_mut().unwrap();
                if own.last() != Some(&height) {
                    own.push(height);
                }
            }
        }
        layers
    };
    let thin = heights(WHOLE_PARTS);
    assert_eq!(thin[0], [0.25]);
    assert!(thin[1..].iter().all(|layer| *layer == [0.1]), "{thin:?}");
    // Split in turns, the walls are thin and the fill is whole.
    let split =
        heights(r#"{"dithering_local_z_mode": "1", "dithering_local_z_whole_objects": "1"}"#);
    for layer in &split[1..] {
        assert!(layer.contains(&0.1) && layer.contains(&0.2), "{split:?}");
    }
    let whole = heights("{}");
    assert!(whole[1..].iter().all(|layer| *layer == [0.2]), "{whole:?}");
}

/// A shield round each object beside one laid in thinner layers: one round
/// each on every layer, at the layer's own height, whatever turns lay the
/// objects.
#[test]
fn a_shield_round_each_object_stands_beside_thinner_layers() {
    // One of the two in the mix, then both.
    for mixes in [1, 2] {
        let mut model = blocks(&[1.0, 1.0], "1,2,1,50");
        for block in &ids(&model)[..mixes] {
            model.set_filament(None, *block, 4).unwrap();
        }
        let set = r#"{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                  "skirt_type": "perobject", "skirt_loops": "1", "draft_shield": "enabled"}"#;
        let (gcode, _) = sliced(&model, set);
        assert!(steps(&gcode)[1..].iter().any(|own| own.len() > 1));
        // Left and right of the middle between them, by layer, with the height.
        let mut around: Vec<BTreeSet<(bool, i64)>> = Vec::new();
        let (mut skirt, mut z) = (false, 0);
        for line in gcode.lines() {
            if line.starts_with(";LAYER_CHANGE") {
                around.push(BTreeSet::new());
            } else if let Some(kind) = line.strip_prefix(";TYPE:") {
                skirt = kind == "Skirt";
            } else if line.starts_with("G1 ") {
                let of = |axis: char| {
                    (line.split(' ').find_map(|word| word.strip_prefix(axis)))
                        .and_then(|at| at.parse::<f64>().ok())
                };
                z = of('Z').map_or(z, |at| (at * 100.0).round() as i64);
                if let (true, Some(x), true) = (skirt, of('X'), of('E').is_some_and(|e| e > 0.0)) {
                    around.last_mut().unwrap().insert((x > 126.0, z));
                }
            }
        }
        for (layer, around) in around.iter().enumerate() {
            let top = 25 + 20 * layer as i64;
            assert_eq!(
                around.iter().copied().collect::<Vec<_>>(),
                [(false, top), (true, top)],
                "{mixes} layer {layer}"
            );
        }
    }
}

/// Changes are flushed into a print that has thinner layers in it, so none of
/// the settings that ask for it is said to be left out.
#[test]
fn flushing_into_a_print_with_thinner_layers_is_not_said_to_be_left_out() {
    let mut model = blocks(&[1.0, 1.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let set = r#"{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                  "flush_into_infill": "1", "flush_into_objects": "1", "enable_prime_tower": "1"}"#;
    let (_, said) = sliced(&model, set);
    assert!(
        !said.iter().any(|said| said.starts_with("flush_into")),
        "{said:?}"
    );
    let (_, said) = sliced(&model, WHOLE_PARTS);
    assert_eq!(said, Vec::<String>::new());
}

/// The walls of a resin rim take the turns of the part they stand on.
#[test]
fn a_resin_rim_goes_on_with_the_turns() {
    let mut model = blocks(&[2.0], "1,2,1,50");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let set = r#"{"resin_well_mode": "lower_highest", "resin_rim_layers": "3",
        "top_shell_layers": "3", "bottom_shell_layers": "2"}"#;
    let (gcode, _) = sliced(&model, set);
    assert_eq!(turns(&gcode), [[1, 2, 1, 2, 1, 2, 1, 2, 1, 2]]);
}

/// The order set for the layers after the first holds beside thinner layers,
/// among the filaments laid at the layer's own height.
#[test]
fn an_order_set_for_later_layers_is_kept_beside_thinner_ones() {
    let mut model = blocks(&[1.0, 1.0], "1,2,1,50");
    let [left, right] = ids(&model)[..] else {
        panic!()
    };
    model.set_filament(None, left, 4).unwrap();
    model.set_filament(None, right, 3).unwrap();
    for order in [["1", "2", "3"], ["3", "2", "1"], ["2", "3", "1"]] {
        let set = format!(
            r#"{{"enable_mixed_color_sublayer": "1", "dithering_local_z_whole_objects": "1",
                "other_layers_print_sequence": ["2", "2147483646", "{}"],
                "other_layers_print_sequence_nums": "1"}}"#,
            order.join("\", \"")
        );
        let (gcode, _) = sliced(&model, &set);
        let place = |tool: usize| order.iter().position(|at| *at == tool.to_string());
        for (layer, own) in steps(&gcode).iter().enumerate().skip(1) {
            let top = 25 + 20 * layer as i64;
            let whole: Vec<usize> = (own.iter().filter(|(_, z)| *z == top))
                .map(|(tool, _)| *tool)
                .collect();
            assert_eq!(whole.len(), 2, "{own:?}");
            assert!(
                whole.is_sorted_by_key(|tool| place(*tool)),
                "{order:?} {own:?}"
            );
        }
    }
}

/// Said of the object that has both, once, and not where the mix is laid in
/// whole layers.
#[test]
fn a_mix_in_thinner_layers_is_told_of_where_the_heights_vary() {
    let mut model = blocks(&[2.0, 2.0], "1,2,1,50");
    let own = ids(&model);
    model.set_filament(None, own[0], 4).unwrap();
    let told = |model: &Model, set: &str| {
        slice_on(U1, model, set)
            .1
            .warnings
            .iter()
            .map(ToString::to_string)
            .filter(|said| said.contains("variable layer height"))
            .collect::<Vec<_>>()
    };
    assert_eq!(told(&model, WHOLE_PARTS), Vec::<String>::new());
    let heights = [
        0.0, 0.25, 0.25, 0.25, 0.25, 0.2, 1.0, 0.2, 1.0, 0.1, 2.0, 0.1,
    ];
    for id in own {
        model
            .set_layer_height_profile(None, id, Some(heights.to_vec()))
            .unwrap();
    }
    assert_eq!(told(&model, "{}"), Vec::<String>::new());
    let said = told(&model, WHOLE_PARTS);
    assert_eq!(said.len(), 1, "{said:?}");
}

/// The filaments of the first object's layers, each layer's in their turn.
fn turns_in_order(gcode: &str) -> Vec<Vec<usize>> {
    let mut layers: Vec<Vec<usize>> = Vec::new();
    let (mut tool, mut first) = (1, false);
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layers.push(Vec::new());
        } else if line.starts_with("; printing object ") {
            first = line.contains("block0");
        } else if line.starts_with("; stop printing object") {
            first = false;
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = number + 1;
        } else if first && line.starts_with("G1 X") && line.contains(" E") && !line.contains(" E-")
        {
            let layer = layers.last_mut().unwrap();
            if layer.last() != Some(&tool) {
                layer.push(tool);
            }
        }
    }
    layers.retain(|layer| !layer.is_empty());
    layers
}

/// Object by object, a copy's filaments go in the order worked out for it
/// alone, not in that of the plate's layers, where the other objects have a
/// say (ToolOrdering.cpp, the constructor for one object).
#[test]
fn object_by_object_the_other_objects_have_no_say_in_the_order() {
    let set = |more: &str| format!(r#"{{"enable_prime_tower": "0"{more}}}"#);
    let row = "1,2,1,25";
    let painted = || {
        let mut model = painted_block(row);
        let block = ids(&model)[0];
        let own = [("solid_infill_filament".to_owned(), Some("1".to_owned()))];
        model.set_object_settings(None, block, &own).unwrap();
        model
    };
    let alone = turns_in_order(&sliced(&painted(), &set("")).0);
    // Two filaments on most layers, and the mix's other one on some.
    let of = |many: usize| alone.iter().filter(|layer| layer.len() == many).count();
    assert!(of(2) > 0 && of(3) > 0, "{alone:?}");
    let mut both = painted();
    both.import(Some(&BED), &blocks(&[2.0], row), None).unwrap();
    let beside = ids(&both)[1];
    both.rename(None, beside, "beside").unwrap();
    both.set_filament(None, beside, 2).unwrap();
    let (gcode, _) = sliced(&both, &set(r#", "print_sequence": "by object""#));
    assert_eq!(turns_in_order(&gcode), alone);
}

/// How far back the front of the outer walls of each layer is, in hundredths of
/// a millimetre behind the frontmost of layers past the first, by filament.
fn fronts(gcode: &str) -> Vec<std::collections::BTreeMap<usize, i64>> {
    let mut layers: Vec<std::collections::BTreeMap<usize, f64>> = Vec::new();
    let (mut tool, mut outer) = (1, false);
    for line in gcode.lines() {
        if line.starts_with(";LAYER_CHANGE") {
            layers.push(Default::default());
        } else if let Some(kind) = line.strip_prefix(";TYPE:") {
            outer = kind == "Outer wall";
        } else if let Some(Ok(number)) = line.strip_prefix('T').map(str::parse::<usize>) {
            tool = number + 1;
        } else if let Some(layer) = layers.last_mut()
            && outer
            && line.starts_with("G1 X")
            && line.contains(" E")
            && !line.contains(" E-")
        {
            let y = (line.split(' ')).find_map(|word| word.strip_prefix('Y')?.parse().ok());
            if let Some(y) = y {
                let front = layer.entry(tool).or_insert(f64::MAX);
                *front = front.min(y);
            }
        }
    }
    let least = (layers.iter().skip(1))
        .flat_map(|layer| layer.values().copied())
        .fold(f64::MAX, f64::min);
    (layers.iter())
        .map(|layer| {
            (layer.iter())
                .map(|(tool, front)| (*tool, ((front - least) * 100.0).round() as i64))
                .collect()
        })
        .collect()
}

const BIAS: &str = r#"{"mixed_filament_component_bias_enabled": "1"}"#;

/// The reference's own places of the walls: 0.1, 0.2 and at most 0.35 mm
/// further in on the layers of the one filament, those of the other as before.
#[test]
fn a_bias_moves_the_surface_in_where_the_one_filament_is_laid() {
    let of = |row: &str, set: &str| {
        let mut model = blocks(&[1.0], row);
        let block = ids(&model)[0];
        model.set_filament(None, block, 4).unwrap();
        let (gcode, said) = sliced(&model, set);
        let fronts = fronts(&gcode)[1..].to_vec();
        let one = |layer: &std::collections::BTreeMap<usize, i64>| {
            assert_eq!(layer.len(), 1);
            layer.iter().next().map(|(tool, at)| (*tool, *at)).unwrap()
        };
        (fronts.iter().map(one).collect::<Vec<_>>(), said)
    };
    let laid = |by: [i64; 2]| [(2, by[1]), (1, by[0]), (2, by[1]), (1, by[0])];
    for (row, by) in [
        ("1,2,1,1,50,0,xb0.1", [0, 10]),
        ("1,2,1,1,50,0,xa0.2", [20, 0]),
        ("1,2,1,1,50,0,xb0.9", [0, 35]),
    ] {
        assert_eq!(of(row, BIAS), (laid(by).to_vec(), Vec::new()), "{row}");
        assert_eq!(of(row, "{}").0, laid([0, 0]), "{row} without the setting");
    }
    // What has none, as the reference says of it.
    let (at, said) = of("1,2,1,1,50,0,12,21,xb0.1", BIAS);
    assert_eq!(at.iter().map(|(_, at)| *at).collect::<Vec<_>>(), [0; 4]);
    assert!(
        said.iter()
            .any(|own| own.contains("is not used where each wall")),
        "{said:?}"
    );
    let split = r#"{"mixed_filament_component_bias_enabled": "1", "dithering_local_z_mode": "1"}"#;
    let (at, said) = of("1,2,1,1,50,0,xb0.1", split);
    assert_eq!(at, laid([0, 0]));
    assert!(
        said.iter()
            .any(|own| own.contains("is not used with dithering")),
        "{said:?}"
    );
}

/// Paint counts its turns from where it begins, here an odd layer, and the
/// bias goes with the filament that is laid.
#[test]
fn a_bias_moves_paint_in_on_the_layers_of_its_filament() {
    let (gcode, said) = sliced(&painted_block("1,2,1,1,50,0,xb0.1"), BIAS);
    assert_eq!(said, Vec::<String>::new());
    let at = fronts(&gcode);
    for (layer, own) in at.iter().enumerate().take(9).skip(3) {
        let (tool, by) = if layer % 2 == 1 { (1, 0) } else { (2, 10) };
        assert_eq!(own.get(&tool), Some(&by), "layer {layer}: {own:?}");
        assert!(!own.contains_key(&(3 - tool)), "layer {layer}: {own:?}");
    }
    // Two filaments in every layer: nothing to move, and it says so.
    let set =
        r#"{"mixed_filament_component_bias_enabled": "1", "enable_mixed_color_sublayer": "1"}"#;
    let (gcode, said) = sliced(&painted_block("1,2,1,1,50,0,xb0.1"), set);
    let at = fronts(&gcode);
    for filament in [1, 2] {
        let mut own = at
            .iter()
            .filter_map(|layer| layer.get(&filament))
            .peekable();
        assert!(own.peek().is_some() && own.all(|at| *at == 0), "{at:?}");
    }
    assert!(
        said.iter()
            .any(|own| own.contains("holds all of its filaments")),
        "{said:?}"
    );
}

/// A gradient takes its filaments by height, not in even turns.
#[test]
fn a_bias_goes_with_a_gradients_filaments() {
    let mut model = blocks(&[4.0], "1,2,1,1,50,0,r1/0.8/0.2,xa0.1");
    let block = ids(&model)[0];
    model.set_filament(None, block, 4).unwrap();
    let at = fronts(&sliced(&model, BIAS).0);
    let (mut first, mut second) = (0, 0);
    for own in &at[1..] {
        match own.iter().next() {
            Some((1, 10)) => first += 1,
            Some((2, 0)) => second += 1,
            _ => panic!("{own:?}"),
        }
    }
    assert!(first > 5 && second > 5, "{first} and {second}");
}
