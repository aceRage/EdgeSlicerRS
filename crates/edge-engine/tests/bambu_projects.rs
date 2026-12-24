//! A project Bambu Studio saved, opened, sliced and exported again: its
//! settings under Bambu Studio's names and values are followed as ours, and
//! what has no counterpart here is said.

use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};

use edge_config::{Settings, Value};
use edge_engine::{Chosen, Model, Overrides, Saving, Unwatched};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// The reference's project for its test of this
/// (tests/libslic3r/test_bambu_import_renames.cpp).
fn theirs() -> PathBuf {
    reference("tests/data/bambu_import_renames/auto_pa_line_single.3mf")
}

/// It with `set` on its first object and `over` over its settings (JSON).
fn changed(to: &Path, set: &[(&str, &str)], over: &[(&str, &str)]) {
    let mut from = zip::ZipArchive::new(std::fs::File::open(theirs()).unwrap()).unwrap();
    let mut out = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
    for at in 0..from.len() {
        let mut entry = from.by_index(at).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if name == "Metadata/model_settings.config" {
            let mut text = String::from_utf8(bytes).unwrap();
            let start = text.find("<object ").unwrap();
            let at = start + text[start..].find('>').unwrap() + 1;
            for (key, value) in set {
                text.insert_str(at, &format!(r#"<metadata key="{key}" value="{value}"/>"#));
            }
            bytes = text.into_bytes();
        }
        if name == "Metadata/project_settings.config" {
            let mut text = String::from_utf8(bytes).unwrap();
            // The last of a name counts.
            for (key, value) in over {
                text.insert_str(text.rfind('}').unwrap(), &format!(", \"{key}\": {value}"));
            }
            bytes = text.into_bytes();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap();
}

fn sliced(path: &Path) -> edge_engine::Sliced {
    let loaded = Model::open(path).unwrap().place(Some(1)).unwrap();
    let job = edge_engine::prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
    edge_engine::slice(job, &Unwatched).unwrap()
}

fn said(path: &Path) -> Vec<String> {
    let loaded = Model::open(path).unwrap().place(Some(1)).unwrap();
    let job = edge_engine::prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
    let remarks = job.remarks.clone();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    (remarks.into_iter())
        .chain(sliced.notes().cloned())
        .collect()
}

/// The reference's expectations of its file, in the G-code's own list of
/// settings.
#[test]
fn a_bambu_studio_project_is_sliced_by_its_own_settings() {
    let gcode = sliced(&theirs())
        .gcode("1970-01-01 at 00:00:01 UTC")
        .unwrap();
    let text = String::from_utf8(gcode.text).unwrap();
    for line in [
        "; wipe_tower_wall_type = rib\n",
        "; wipe_tower_rib_width = 8\n",
        "; wipe_tower_fillet_wall = 1\n",
        "; wipe_tower_max_purge_speed = 90\n",
        "; extruder_clearance_radius = 73\n",
        "; extruder_clearance_max_radius = 73\n",
        "; role_based_wipe_speed = 1\n",
        "; only_one_wall_top = 1\n",
        "; ironing_angle = 45\n",
        "; infill_anchor = 400%\n",
    ] {
        assert!(text.contains(line), "{line}");
    }
    assert!(!text.contains("bambu_studio:"), "kept apart, not written");
}

#[test]
fn what_has_no_counterpart_is_said_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("theirs.3mf");
    changed(
        &path,
        &[
            ("top_surface_pattern", "globalmonotonicline"),
            ("support_ironing_pattern", "ironingarchimedeanspiral"),
        ],
        &[
            ("ironing_pattern", r#""ironingarchimedeanspiral""#),
            ("top_one_wall_type", r#""topmost""#),
            ("infill_rotate_step", r#""30""#),
        ],
    );
    let said = said(&path);
    let one = |start: &str, holds: &str| {
        let found: Vec<&String> = said.iter().filter(|note| note.starts_with(start)).collect();
        assert_eq!(found.len(), 1, "{start}: {said:#?}");
        assert!(found[0].contains(holds), "{}", found[0]);
    };
    one(
        "ironing_pattern \"ironingarchimedeanspiral\": Bambu",
        "rectilinear",
    );
    one("top_one_wall_type \"topmost\"", "only_one_wall_top on");
    one(
        "only Bambu Studio has these settings",
        "infill_rotate_step \"30\"",
    );
    one(
        "support_ironing_pattern \"ironingarchimedeanspiral\"",
        "on object ",
    );
    // An old name of a pattern both have is no loss.
    assert!(!said.iter().any(|note| note.contains("globalmonotonicline")));
}

/// Exported from the settled settings of the desktop app, which are all
/// ours: what only Bambu Studio has goes with it.
#[test]
fn a_project_exported_again_keeps_what_only_bambu_studio_has() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("theirs.3mf");
    changed(
        &path,
        &[],
        &[
            ("infill_rotate_step", r#""30""#),
            ("top_one_wall_type", r#""topmost""#),
            ("sparse_infill_pattern", r#""2dlattice""#),
        ],
    );
    let model = Model::open(&path).unwrap();
    let mut settled = Settings::clone(model.settings().unwrap());
    settled.insert("wall_loops", Value::One("5".into()));
    let settings = edge_engine::project_settings(&settled, &edge_engine::Changed::default());
    assert_eq!(settings.get("infill_rotate_step"), None);
    for saving in [
        Saving::Own,
        Saving::Settings {
            settings,
            presets: true,
        },
    ] {
        let out = dir.path().join("out.3mf");
        model.save_bambu(&out, &saving, None).unwrap();
        let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let mut text = String::new();
        (archive.by_name("Metadata/project_settings.config").unwrap())
            .read_to_string(&mut text)
            .unwrap();
        for holds in [
            r#""infill_rotate_step": "30""#,
            r#""top_one_wall_type": "topmost""#,
            r#""sparse_infill_pattern": "2dlattice""#,
            r#""sparse_infill_anchor": "400%""#,
        ] {
            assert!(text.contains(holds), "{holds}");
        }
        let walls = matches!(saving, Saving::Settings { .. });
        assert_eq!(text.contains(r#""wall_loops": "5""#), walls);
    }
}
