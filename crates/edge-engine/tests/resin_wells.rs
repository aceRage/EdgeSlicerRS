//! Resin wells (`resin_well_mode`) through the whole pipeline: which layers
//! each mode opens, what is said of the areas left out, and what the walls
//! and floors of a well are laid as. The parts and their figures are those
//! of the reference's own tests (`tests/fff_print/test_resin_wells.cpp`).

use std::path::PathBuf;

use edge_config::Settings;
use edge_engine::{Chosen, Model, Overrides, Sliced, Unwatched, Warning};
use edge_extrusion::Role;
use edge_infill::SurfaceKind;
use edge_mesh::{Mesh, primitives::cuboid};

type Block = [f32; 6];

/// Blocks, each `[x0, y0, z0, x1, y1, z1]` with its filament, one object of
/// as many parts, in layers of 0.2 mm with `set` over the defaults.
fn try_sliced(blocks: &[(Block, usize)], set: &str) -> Result<Sliced, String> {
    let dir = tempfile::tempdir().unwrap();
    let write = |at: usize, [x0, y0, z0, x1, y1, z1]: Block| -> PathBuf {
        let path = dir.path().join(format!("block{at}.stl"));
        let mesh = Mesh::from_triangle_soup(cuboid([x0, y0, z0], [x1, y1, z1]));
        std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
        path
    };
    let soup = (blocks.iter())
        .flat_map(|([x0, y0, z0, x1, y1, z1], _)| cuboid([*x0, *y0, *z0], [*x1, *y1, *z1]));
    let model = match blocks {
        [(block, _)] => Model::open(&write(0, *block)).unwrap(),
        _ => {
            let path = dir.path().join("blocks.stl");
            let mesh = Mesh::from_triangle_soup(soup);
            std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
            let mut model = Model::open(&path).unwrap();
            if blocks.iter().any(|(_, filament)| *filament != blocks[0].1) {
                let object = model.objects()[0].id();
                model.split_to_parts(None, object).unwrap();
                let parts = model.objects()[0].shape().part_ids().to_vec();
                assert_eq!(parts.len(), blocks.len());
                for (part, (_, filament)) in parts.into_iter().zip(blocks) {
                    model
                        .set_part_filament(None, object, &[part], Some(*filament))
                        .unwrap();
                }
            }
            model
        }
    };
    slice_model(&model, set)
}

fn slice_model(model: &Model, set: &str) -> Result<Sliced, String> {
    let mut settings = Settings::from_json(
        r##"{"layer_height": "0.2", "initial_layer_print_height": "0.2", "wall_loops": "2",
            "top_shell_layers": "4", "bottom_shell_layers": "3", "elefant_foot_compensation": "0",
            "filament_colour": ["#FF0000", "#00FF00"], "enable_prime_tower": "0",
            "resin_rim_layers": "3"}"##,
    )
    .unwrap();
    settings.overlay(&Settings::from_json(set).unwrap());
    let overrides = Overrides {
        settings,
        ..Overrides::default()
    };
    let loaded = model.place(None).unwrap();
    let job = edge_engine::prepare(loaded, &Chosen::default(), &overrides)
        .map_err(|error| error.to_string())?;
    edge_engine::slice(job, &Unwatched).map_err(|error| error.to_string())
}

fn sliced(blocks: &[(Block, usize)], set: &str) -> Sliced {
    try_sliced(blocks, set).unwrap()
}

const CUBE: [(Block, usize); 1] = [([0.0, 0.0, 0.0, 30.0, 30.0, 6.0], 1)];

/// A backdrop 3 mm thick with a letter O 0.8 mm high on it, in a filament.
fn plaque(letter: usize) -> Vec<(Block, usize)> {
    vec![
        ([0.0, 0.0, 0.0, 40.0, 20.0, 3.0], 1),
        ([13.0, 3.0, 3.0, 16.0, 17.0, 3.8], letter),
        ([24.0, 3.0, 3.0, 27.0, 17.0, 3.8], letter),
        ([16.0, 3.0, 3.0, 24.0, 6.0, 3.8], letter),
        ([16.0, 14.0, 3.0, 24.0, 17.0, 3.8], letter),
    ]
}

/// A slab 5 mm thick with a rim 1 mm high round its top.
fn tray() -> Vec<(Block, usize)> {
    vec![
        ([0.0, 0.0, 0.0, 30.0, 30.0, 5.0], 1),
        ([0.0, 0.0, 5.0, 5.0, 30.0, 6.0], 1),
        ([25.0, 0.0, 5.0, 30.0, 30.0, 6.0], 1),
        ([5.0, 0.0, 5.0, 25.0, 5.0, 6.0], 1),
        ([5.0, 25.0, 5.0, 25.0, 30.0, 6.0], 1),
    ]
}

fn mode(name: &str) -> String {
    format!(r#"{{"resin_well_mode": "{name}"}}"#)
}

fn with(name: &str, more: &str) -> String {
    format!(r#"{{"resin_well_mode": "{name}", {more}}}"#)
}

/// What is printed of a layer, in mm2.
fn area(sliced: &Sliced, layer: usize) -> f64 {
    (sliced.layers[layer].regions.iter())
        .map(|region| region.area_mm2())
        .sum()
}

/// The layers of less area than without wells.
fn opened(sliced: &Sliced, blocks: &[(Block, usize)]) -> Vec<usize> {
    let plain = self::sliced(blocks, "{}");
    (0..sliced.layers.len())
        .filter(|layer| area(sliced, *layer) < area(&plain, *layer) - 0.01)
        .collect()
}

fn said(sliced: &Sliced) -> Vec<String> {
    (sliced.warnings.iter())
        .filter_map(|warning| match warning {
            Warning::ResinWells { .. } => {
                let said = warning.to_string();
                Some(said.split_once(".stl: ").unwrap().1.to_owned())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_cubes_top_is_lowered_by_the_depth() {
    let own = sliced(&CUBE, &mode("lower_highest"));
    assert_eq!(opened(&own, &CUBE), [27, 28, 29]);
    // Two walls of 0.45 mm lines at 0.2 mm, the outer of 0.42.
    for layer in 27..30 {
        let [region] = &own.layers[layer].regions[..] else {
            panic!("{layer}");
        };
        assert_eq!(region.holes.len(), 1);
        let pocket = 900.0 - area(&own, layer);
        let wall = (30.0 - pocket.sqrt()) / 2.0;
        assert!((0.6..1.1).contains(&wall), "{wall}");
        // Nothing but walls.
        assert!(
            own.surfaces_by[0][layer]
                .iter()
                .all(|own| own.area.area_mm2() < 1.0)
        );
        assert_eq!(own.walls_by[0][layer].loops.len(), 2, "{layer}");
    }
    assert!((area(&own, 26) - 900.0).abs() < 0.01);
    assert!(said(&own).is_empty());
}

#[test]
fn any_number_of_threads_writes_the_same_file() {
    let mut texts = Vec::new();
    for count in [1, 4] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(count).build();
        let gcode = pool.unwrap().install(|| {
            let own = sliced(&plaque(2), &mode("lower_all"));
            own.gcode("2001-01-01 at 00:00:00").unwrap().text
        });
        texts.push(gcode);
    }
    assert!(texts[0] == texts[1]);
}

/// The walls along a well are as many as are set for them, whatever is
/// dropped elsewhere, and are closed over `seam_gap`.
#[test]
fn walls_along_a_well_are_its_own() {
    let own = sliced(
        &CUBE,
        &with(
            "lower_highest",
            r#""resin_rim_wall_loops": "3", "only_one_wall_top": "1", "wall_loops": "4""#,
        ),
    );
    for layer in 27..30 {
        let loops = &own.walls_by[0][layer].loops;
        // Three lines side by side: the well's edge, the outline, and one
        // between them, which the elsewhere single wall of a top would drop.
        let deep = |depth: usize| loops.iter().filter(|wall| wall.depth == depth).count();
        assert_eq!(deep(0), 2, "{layer}");
        assert!(deep(1) > 0 && deep(2) == 0, "{layer}");
        assert!(loops.iter().all(|wall| wall.no_seam_gap));
    }
    for layer in 0..26 {
        let loops = &own.walls_by[0][layer].loops;
        assert_eq!(loops.len(), 4, "{layer}");
        assert!(loops.iter().all(|wall| !wall.no_seam_gap));
    }
}

#[test]
fn the_modes_choose_among_a_plaques_tops() {
    // The letter is 0.8 mm: 4 layers, 15 to 18. The backdrop ends on 14.
    let blocks = plaque(1);
    let layers = |name: &str| opened(&sliced(&blocks, &mode(name)), &blocks);
    assert_eq!(layers("lower_highest"), [16, 17, 18]);
    assert_eq!(layers("lower_backdrop"), [12, 13, 14]);
    assert_eq!(layers("lower_all"), [12, 13, 14, 16, 17, 18]);
    // The inside of the letter is a recess already, which is only sealed.
    let sealed = sliced(&blocks, &mode("seal"));
    assert_eq!(opened(&sealed, &blocks), [0; 0]);
    assert!(said(&sealed).is_empty());
}

/// A recess the model has gets walls and a solid floor, and no outline
/// moves.
#[test]
fn a_recess_is_sealed_as_it_is() {
    let blocks = tray();
    let own = sliced(&blocks, &with("seal", r#""resin_rim_wall_loops": "4""#));
    let plain = sliced(&blocks, "{}");
    for layer in 0..30 {
        assert!(
            (area(&own, layer) - area(&plain, layer)).abs() < 1e-6,
            "{layer}"
        );
        let loops = own.walls_by[0][layer].loops.len();
        // The rim's outline and the recess, four walls to each.
        assert_eq!(loops, if layer < 25 { 2 } else { 8 }, "{layer}");
    }
}

#[test]
fn a_border_stands_round_a_second_colour() {
    let blocks = plaque(2);
    let own = sliced(&blocks, &mode("border"));
    let plain = sliced(&blocks, "{}");
    for layer in 0..15 {
        assert!(
            (area(&own, layer) - area(&plain, layer)).abs() < 1e-6,
            "{layer}"
        );
    }
    let base = own.used.iter().position(|filament| *filament == 1).unwrap();
    for layer in 15..19 {
        assert!(area(&own, layer) > area(&plain, layer) + 5.0, "{layer}");
        assert!(!own.walls_by[base][layer].loops.is_empty(), "{layer}");
        assert!(plain.walls_by[base][layer].loops.is_empty(), "{layer}");
    }
    // A plain block has nothing to stand it round.
    let error = try_sliced(&CUBE, &mode("border")).err().unwrap();
    assert_eq!(
        error,
        "No resin well could be made on this plate: there is no flat top or recess for the \
         chosen Resin wells mode. Choose another mode, or set Resin wells to Off."
    );
}

#[test]
fn what_cannot_be_a_well_is_left_out_and_said() {
    // A bar too narrow for a wall on either side beside a block.
    let bar = [
        ([0.0, 0.0, 0.0, 1.2, 30.0, 6.0], 1),
        ([5.0, 0.0, 0.0, 30.0, 30.0, 6.0], 1),
    ];
    assert_eq!(
        said(&sliced(&bar, &mode("lower_all"))),
        ["Resin wells: 1 made, 1 left out (1 too narrow)."]
    );
    let plate = |tall: f32| [([0.0, 0.0, 0.0, 30.0, 30.0, tall], 1)];
    assert_eq!(
        said(&sliced(&plate(1.0), &mode("lower_highest"))),
        ["Resin wells: 1 made. 1 less deep than set, to keep a solid floor."]
    );
    assert_eq!(
        (try_sliced(&plate(0.6), &mode("lower_highest")).err()).unwrap(),
        "No resin well could be made on this plate (1 too thin for a floor). Choose another \
         mode, or set Resin wells to Off."
    );
    assert_eq!(
        said(&sliced(
            &CUBE,
            &with(
                "lower_highest",
                r#""spiral_mode": "1", "wall_loops": "1", "top_shell_layers": "0",
                    "sparse_infill_density": "0%""#,
            ),
        )),
        ["Resin wells are off for this object: spiral vase prints a single wall."]
    );
}

/// The floor under a well is solid and full whatever the shells are.
#[test]
fn a_wells_floor_is_solid() {
    for more in [
        r#""top_shell_layers": "0""#,
        r#""top_surface_density": "0%""#,
        r#""sparse_infill_pattern": "lockedzag""#,
        r#""top_shell_thickness": "1.0""#,
    ] {
        let own = sliced(&CUBE, &with("lower_highest", more));
        let shell = if more.contains("thickness") { 5 } else { 3 };
        for layer in 27 - shell..27 {
            let sparse: f64 = (own.surfaces_by[0][layer].iter())
                .filter(|own| own.kind == SurfaceKind::Sparse)
                .map(|own| own.area.area_mm2())
                .sum();
            // But for what lies under the walls.
            assert!(sparse < 15.0, "{more}, layer {layer}: {sparse} mm2 sparse");
        }
        // Laid as close as it gets: 28 mm square in 0.42 to 0.45 mm lines.
        let length: f64 = (own.fills_by[0][26].iter())
            .filter(|path| path.role != Role::SparseInfill)
            .map(|path| path.length_mm())
            .sum();
        assert!(length > 1600.0, "{more}: {length}");
    }
}

#[test]
fn an_object_with_wells_stays_in_its_layers() {
    let raised = |set: &str| {
        let own = sliced(&CUBE, set);
        let count = (own.walls_by.iter().flatten())
            .flat_map(|walls| &walls.loops)
            .filter(|wall| wall.brick.raise != 0.0)
            .count();
        (count, said(&own))
    };
    let offset = r#""offset_layers": "1", "wall_loops": "3""#;
    assert!(raised(&with("off", offset)).0 > 0);
    assert_eq!(
        raised(&with("lower_highest", offset)),
        (
            0,
            vec!["Resin wells: 1 made. Off for this object: Offset layers.".to_owned()]
        )
    );
}

/// Each object by its own setting, and only what it has itself.
#[test]
fn an_object_has_wells_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two.stl");
    let soup = [0.0, 40.0]
        .into_iter()
        .flat_map(|x| cuboid([x, 0.0, 0.0], [x + 20.0, 20.0, 4.0]));
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let ids: Vec<u64> = (model.objects().iter()).map(|own| own.id()).collect();
    let wells = [("resin_well_mode".into(), Some("lower_highest".into()))];
    model.set_object_settings(None, ids[1], &wells).unwrap();
    let own = slice_model(&model, "{}").unwrap();
    let mut open: Vec<bool> = (own.layers[19].regions.iter())
        .map(|region| !region.holes.is_empty())
        .collect();
    open.sort_unstable();
    assert_eq!(open, [false, true]);
}
