//! The plate's process made for another nozzle size than the project has
//! fitted: one for its size is taken, as the reference's window does
//! (PresetBundle.cpp `replace_incompatible_plate_process`), and said.

use std::path::PathBuf;

use edge_config::Settings;
use edge_engine::{Chosen, Job, Library, Loaded, Overrides, Unwatched};

fn reference(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

const U1: &str = "Snapmaker U1 (0.4 nozzle)";
const FILAMENT: &str = "Snapmaker PLA SnapSpeed @U1";

fn cube() -> Loaded {
    let model = reference("resources/handy_models/OrcaToleranceTest.stl");
    edge_engine::open(&model, None).unwrap().place().unwrap()
}

/// A cube on a printer with a process, its nozzles set to `sizes`, and
/// more settings set by hand.
fn with(machine: &str, process: &str, sizes: &str, more: &str) -> Job {
    let library = Library::new(reference("resources/profiles"));
    let shelf = library.shelf("Snapmaker").unwrap();
    let chosen = shelf
        .choose(Some(machine), Some(process), &[FILAMENT])
        .unwrap();
    prepared(cube(), &chosen, sizes, more)
}

fn prepared(loaded: Loaded, chosen: &Chosen, sizes: &str, more: &str) -> Job {
    let mut settings =
        Settings::from_json(&format!(r#"{{"nozzle_diameter_override": [{sizes}]}}"#)).unwrap();
    settings.overlay(&Settings::from_json(more).unwrap());
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    edge_engine::prepare(loaded, chosen, &overrides).unwrap()
}

fn process(job: &Job) -> &str {
    job.settings.text("print_settings_id").unwrap()
}

fn said(job: &Job) -> Vec<&String> {
    (job.remarks.iter())
        .filter(|remark| remark.contains("was replaced by"))
        .collect()
}

const FINER: &str = r#""0.2", "0", "0", "0""#;

#[test]
fn a_finer_nozzle_takes_the_process_of_its_size() {
    // None of the same layer height: the usual one of the U1 with 0.2 mm
    // nozzles.
    let job = with(
        U1,
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        FINER,
        "{}",
    );
    let to = "0.10mm High Quality @Snapmaker U1 (0.2 nozzle)";
    assert_eq!(process(&job), to);
    assert_eq!(job.layer_height.0, 0.1);
    assert_eq!(
        said(&job),
        [&format!(
            "Plate process \"0.20mm Standard @Snapmaker U1 (0.4 nozzle)\" was replaced by \
             \"{to}\": made for a 0.4 mm nozzle, not the 0.2 mm nozzle it prints with. The \
             project's changes to it were dropped."
        )]
    );
    // It was refused, as 0.2 mm layers are not for the finer nozzle's
    // process and 0.25 mm first ones are too high for it.
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    sliced.gcode("now").unwrap();
}

#[test]
fn one_of_the_same_layer_height_comes_first() {
    let job = with(
        U1,
        "0.12mm Standard @Snapmaker U1 (0.4 nozzle)",
        FINER,
        "{}",
    );
    assert_eq!(process(&job), "0.12mm Standard @Snapmaker U1 (0.2 nozzle)");
    // The height the plate has, set by hand.
    let job = with(
        U1,
        "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        FINER,
        r#"{"layer_height": "0.08"}"#,
    );
    assert_eq!(
        process(&job),
        "0.08mm High Quality @Snapmaker U1 (0.2 nozzle)"
    );
    // Of two, the first by name.
    let job = with(
        "Snapmaker U1 (0.6 nozzle)",
        "0.24mm Standard @Snapmaker U1 (0.6 nozzle)",
        r#""0.4", "0", "0", "0""#,
        r#"{"layer_height": "0.2"}"#,
    );
    assert_eq!(
        process(&job),
        "0.20mm High Quality @Snapmaker U1 (0.4 nozzle)"
    );
}

#[test]
fn nozzles_all_of_another_size_take_one_of_theirs() {
    let job = with(
        U1,
        "0.24mm Standard @Snapmaker U1 (0.4 nozzle)",
        r#""0.6", "0.6", "0.6", "0.6""#,
        "{}",
    );
    assert_eq!(process(&job), "0.24mm Standard @Snapmaker U1 (0.6 nozzle)");
}

#[test]
fn a_process_that_fits_the_finest_nozzle_stays() {
    let standard = "0.20mm Standard @Snapmaker U1 (0.4 nozzle)";
    for sizes in [
        r#""0", "0", "0", "0""#,
        r#""0.4", "0.4", "0.4", "0.4""#,
        r#""0", "0", "0.6", "0""#,
    ] {
        let job = with(U1, standard, sizes, "{}");
        assert_eq!(process(&job), standard, "{sizes}");
        assert!(said(&job).is_empty(), "{sizes}");
    }
    // One for the finer nozzle already.
    let own = "0.12mm Standard @Snapmaker U1 (0.2 nozzle)";
    assert_eq!(process(&with(U1, own, FINER, "{}")), own);
}

#[test]
fn a_projects_own_process_is_replaced_whole() {
    let open = || {
        let opened = edge_engine::open(&reference("tests/mcbrim_test.3mf"), Some(1)).unwrap();
        opened.place().unwrap()
    };
    let before = prepared(open(), &Chosen::default(), r#""0", "0", "0", "0""#, "{}");
    assert!(said(&before).is_empty());
    let job = prepared(open(), &Chosen::default(), FINER, "{}");
    assert_eq!(said(&job).len(), 1);
    assert!(process(&job).ends_with("@Snapmaker U1 (0.2 nozzle)"));
    // What the project had changed in its own goes with it.
    let brim = |job: &Job| job.settings.text("brim_type").map(str::to_owned);
    assert_eq!(brim(&before).as_deref(), Some("outer_only"));
    assert_ne!(brim(&job), brim(&before));
    // What is no process setting stays.
    let colours = |job: &Job| job.settings.texts("filament_colour").unwrap().to_vec();
    assert_eq!(colours(&job), colours(&before));
}
