//! Supports keep off a part by the walls its own nozzle lays, on a
//! Snapmaker U1 with nozzles of two sizes.

use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, Overrides, Unwatched};
use edge_mesh::Mesh;

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// A slab that stands 6 mm up on one leg, in filament `filament`.
fn table(dir: &Path, filament: usize) -> Model {
    let corners = [
        [120.0, 0.0],
        [124.0, 0.0],
        [124.0, 6.0],
        [136.0, 6.0],
        [136.0, 8.0],
        [120.0, 8.0],
    ];
    let at = |corner: usize, y: f32| [corners[corner][0], y, corners[corner][1]];
    let mut soup = Vec::new();
    for [a, b, c] in [[0, 1, 2], [0, 2, 5], [2, 3, 4], [2, 4, 5]] {
        soup.push([at(a, 120.0), at(b, 120.0), at(c, 120.0)]);
        soup.push([at(a, 132.0), at(c, 132.0), at(b, 132.0)]);
    }
    for from in 0..corners.len() {
        let to = (from + 1) % corners.len();
        soup.push([at(from, 120.0), at(from, 132.0), at(to, 132.0)]);
        soup.push([at(from, 120.0), at(to, 132.0), at(to, 120.0)]);
    }
    let path = dir.join(format!("table{filament}.stl"));
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    model
        .set_part_filament(None, object, &parts, Some(filament))
        .unwrap();
    model
}

/// The places plastic is laid to as support, sorted.
fn supports(model: &Model, set: &str) -> Vec<String> {
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle");
    let chosen = Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament.clone(), filament],
    };
    let settings = Settings::from_json(&format!(
        r#"{{"enable_support": "1", "support_type": "tree(auto)", "support_style": "organic",
            "line_width": "105%", "support_line_width": "0.42", "wall_loops": "1",
            "enable_prime_tower": "0",
            "elefant_foot_compensation": "0", {set}}}"#
    ))
    .unwrap();
    let overrides = Overrides {
        settings,
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let written = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    let text = String::from_utf8(written.text).unwrap();
    let mut of_support = false;
    let mut laid = Vec::new();
    for line in text.lines() {
        if let Some(role) = line.strip_prefix(";TYPE:") {
            of_support = role.starts_with("Support");
        } else if of_support && line.starts_with("G1 X") && line.contains(" E") {
            laid.push(line.split(" E").next().unwrap().to_owned());
        }
    }
    // Which is laid first goes by where the nozzle comes from.
    laid.sort();
    laid
}

/// Half the outer wall is what organic branches keep off the part they hold
/// up (TreeSupportCommon.hpp, `external_perimeter_width`): the wall as the
/// nozzle that prints the part lays it, not as the first nozzle would.
#[test]
fn organic_tips_keep_off_a_part_by_its_own_nozzle_s_wall() {
    let dir = tempfile::tempdir().unwrap();
    // The U1's processes for a 0.6 mm nozzle have walls of 0.62 mm.
    let own = supports(
        &table(dir.path(), 2),
        r#""nozzle_diameter": ["0.4", "0.6", "0.4", "0.4"]"#,
    );
    let as_wide = supports(&table(dir.path(), 1), r#""outer_wall_line_width": "0.62""#);
    let as_first = supports(&table(dir.path(), 1), r#""outer_wall_line_width": "0.42""#);
    assert!(!own.is_empty());
    assert!(as_wide != as_first, "the wall makes no difference");
    assert!(own == as_wide, "laid by another wall than its own");
}
