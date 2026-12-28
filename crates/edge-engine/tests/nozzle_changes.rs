//! Single settings of one nozzle's process changed in the project
//! (`nozzle_process_edits`), sliced whole on a Snapmaker U1 whose nozzles
//! are all of one size.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use edge_config::{Kind, Settings, Vendor};
use edge_engine::{Chosen, Model, NozzleEdits, Overrides, Unwatched};
use edge_mesh::{Mesh, primitives::cuboid};

fn reference(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer")
        .join(path)
}

/// Two blocks side by side in filaments 1 and 2, which are on tools 1 and
/// 2: parts of one object.
fn two_blocks(dir: &Path) -> Model {
    two_rising(dir, 0.0)
}

/// Two parts of one object in filaments 1 and 2, each a slab that stands
/// 4 mm up on one leg.
fn two_tables(dir: &Path) -> Model {
    in_two_filaments(dir, |left| {
        // One closed outline, so that it stays one part.
        let corners = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 4.0],
            [16.0, 4.0],
            [16.0, 6.0],
            [0.0, 6.0],
        ];
        let at = |corner: usize, y: f32| [left + corners[corner][0], y, corners[corner][1]];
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
        soup
    })
}

/// The same, each `rise` higher on its right than on its left.
fn two_rising(dir: &Path, rise: f32) -> Model {
    in_two_filaments(dir, |left| {
        let block = cuboid([left, 120.0, 0.0], [left + 12.0, 132.0, 2.0]);
        (block.into_iter())
            .map(|triangle| {
                triangle.map(|[x, y, z]| [x, y, if z > 0.0 && x > left { z + rise } else { z }])
            })
            .collect()
    })
}

/// `shape` from 120 and from 140 mm on: parts of one object in filaments 1
/// and 2.
fn in_two_filaments(dir: &Path, shape: impl Fn(f32) -> Vec<edge_mesh::Triangle>) -> Model {
    let soup = [120.0, 140.0].into_iter().flat_map(shape);
    let path = dir.join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_parts(None, object).unwrap();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    for (filament, part) in parts.iter().enumerate() {
        model
            .set_part_filament(None, object, &[*part], Some(filament + 1))
            .unwrap();
    }
    model
}

fn u1() -> Chosen {
    let vendor = Vendor::open(&reference("resources/profiles"), "Snapmaker").unwrap();
    let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
    let filament = preset(Kind::Filament, "Generic PLA @U1 0.4 nozzle");
    Chosen {
        machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
        process: Some(preset(
            Kind::Process,
            "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
        )),
        filaments: vec![filament.clone(), filament],
    }
}

/// "Cube" in filament 1 with one side painted in filament `colour`, and
/// "Post" beside it in filament `other`, in the middle of the U1's bed.
fn painted_cube(dir: &Path, colour: u8, other: usize) -> Model {
    let front = |corners: [[f32; 3]; 3]| corners.iter().all(|[_, y, _]| *y == 0.0);
    painted(dir, colour, other, &[0.0, 12.0], &front)
}

/// The same with the triangles `where_` says painted, the front of "Cube"
/// cut at each of `at`.
fn painted(
    dir: &Path,
    colour: u8,
    other: usize,
    at: &[f32],
    where_: &dyn Fn([[f32; 3]; 3]) -> bool,
) -> Model {
    let mesh_xml = |x: f32, paint: &str| {
        // Round the outline, the front first.
        let mut round: Vec<[f32; 2]> = at.iter().map(|at| [x + at, 0.0]).collect();
        round.extend([[x + 12.0, 12.0], [x, 12.0]]);
        let mut soup = Vec::new();
        for (from, [x0, y0]) in round.iter().copied().enumerate() {
            let [x1, y1] = round[(from + 1) % round.len()];
            let (low, high) = ([x0, y0, 0.0], [x0, y0, 2.0]);
            soup.push([low, [x1, y1, 0.0], [x1, y1, 2.0]]);
            soup.push([low, [x1, y1, 2.0], high]);
            let middle = [x + 6.0, 6.0];
            soup.push([[middle[0], middle[1], 0.0], [x1, y1, 0.0], low]);
            soup.push([[middle[0], middle[1], 2.0], high, [x1, y1, 2.0]]);
        }
        let mesh = Mesh::from_triangle_soup(soup);
        let mut text = String::from("<mesh><vertices>");
        for [x, y, z] in &mesh.vertices {
            text += &format!(r#"<vertex x="{x}" y="{y}" z="{z}"/>"#);
        }
        text += "</vertices><triangles>";
        for [a, b, c] in &mesh.triangles {
            let corners = [a, b, c].map(|at| mesh.vertices[*at as usize]);
            let paint = if where_(corners) { paint } else { "" };
            text += &format!(r#"<triangle v1="{a}" v2="{b}" v3="{c}"{paint}/>"#);
        }
        text + "</triangles></mesh>"
    };
    // TriangleSelector.cpp's codes for a whole triangle.
    let code = ["4", "8"][usize::from(colour) - 1];
    let model = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xml:lang="en-US" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:BambuStudio="http://schemas.bambulab.com/package/2021">
 <metadata name="Application">EdgeSlicer-2.4.9.0</metadata>
 <metadata name="BambuStudio:3mfVersion">1</metadata>
 <resources><object id="1" type="model">{}</object><object id="2" type="model">{}</object></resources>
 <build>
  <item objectid="1" transform="1 0 0 0 1 0 0 0 1 119.5 130 0" printable="1"/>
  <item objectid="2" transform="1 0 0 0 1 0 0 0 1 119.5 130 0" printable="1"/>
 </build>
</model>"#,
        mesh_xml(0.0, &format!(r#" paint_color="{code}""#)),
        mesh_xml(20.0, "")
    );
    let settings = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <object id="1"><metadata key="name" value="Cube"/><metadata key="extruder" value="1"/></object>
  <object id="2"><metadata key="name" value="Post"/><metadata key="extruder" value="{other}"/></object>
</config>"#
    );
    let path = dir.join(format!("painted{colour}{other}.3mf"));
    let mut file = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    for (name, text) in [
        ("3D/3dmodel.model", model),
        ("Metadata/model_settings.config", settings),
    ] {
        file.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
    }
    file.finish().unwrap();
    Model::open(&path).unwrap()
}

/// The G-code with `plate` set for the plate and `entries` for single
/// nozzles, and what is said of them.
fn slice(model: &Model, plate: &str, entries: &[&str]) -> (String, Vec<String>) {
    let entries: Vec<String> = entries.iter().map(|entry| (*entry).to_owned()).collect();
    let overrides = Overrides {
        settings: Settings::from_json(plate).unwrap(),
        nozzle_edits: NozzleEdits::read(&entries),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    let notes = (sliced.remarks.iter().chain(sliced.notes()))
        .filter(|note| note.contains("nozzle_process") || note.contains("nozzle T"))
        .cloned()
        .collect();
    let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
    (String::from_utf8(gcode.text).unwrap(), notes)
}

/// What the printer does: everything but the comments.
fn moves(gcode: &str) -> Vec<&str> {
    gcode
        .lines()
        .filter(|line| !line.starts_with(';'))
        .collect()
}

const WALLS: &str = "wall_loops = 4\nouter_wall_speed = 60,60\nouter_wall_line_width = 0.5";

/// Tool 2's own walls on a plate as it is, and tool 1 kept as it was on a
/// plate with those walls, are one print.
#[test]
fn one_nozzles_own_settings_are_printed_from_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    // The brim, skirt and tower would go by the plate's own.
    let plain = r#""brim_type": "no_brim", "skirt_loops": "0", "enable_prime_tower": "0""#;
    let process = u1().process.unwrap().1;
    let text = |key: &str| process.texts(key).unwrap().join(",");
    let back = format!(
        "T1\nwall_loops = {}\nouter_wall_speed = {}\nouter_wall_line_width = {}",
        text("wall_loops"),
        text("outer_wall_speed"),
        text("outer_wall_line_width")
    );
    let (second, notes) = slice(&model, &format!("{{{plain}}}"), &[&format!("T2\n{WALLS}")]);
    assert_eq!(notes, Vec::<String>::new());
    let (first, _) = slice(
        &model,
        &format!(
            r#"{{{plain}, "wall_loops": "4", "outer_wall_speed": ["60", "60"],
                "outer_wall_line_width": "0.5"}}"#
        ),
        &[&back],
    );
    let (none, _) = slice(&model, &format!("{{{plain}}}"), &[]);
    assert_eq!(moves(&second), moves(&first));
    assert_ne!(moves(&second), moves(&none));
    // The file says them, as the reference's does, and only where there are
    // any.
    let said = r#"; nozzle_process_edits = "T2\nouter_wall_line_width = 0.5\nouter_wall_speed = 60,60\nwall_loops = 4""#;
    assert!(second.lines().any(|line| line == said));
    assert!(!none.contains("nozzle_process_edits"));

    let same = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap()
        .install(|| slice(&model, &format!("{{{plain}}}"), &[&format!("T2\n{WALLS}")]).0);
    assert_eq!(second, same);
}

/// The bridges over the infill of a nozzle's parts are run out by its own
/// thread and spacing (PrintObject.cpp `bridge_over_infill`): set for one
/// nozzle is as set for the plate and put back for the other.
#[test]
fn bridges_over_infill_go_by_the_nozzles_own_settings() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let plain = r#""sparse_infill_pattern": "gyroid", "top_shell_layers": "2",
        "bottom_shell_layers": "1", "top_shell_thickness": "0", "bottom_shell_thickness": "0""#;
    for (key, own, other) in [
        ("bridge_flow", "1.5", "0.8"),
        ("internal_solid_infill_line_width", "0.6", "0.42"),
    ] {
        let one = format!(r#"{{{plain}, "{key}": "{other}"}}"#);
        let (none, _) = slice(&model, &one, &[]);
        let (one, _) = slice(&model, &one, &[&format!("T2\n{key} = {own}")]);
        let all = format!(r#"{{{plain}, "{key}": "{own}"}}"#);
        let (all, _) = slice(&model, &all, &[&format!("T1\n{key} = {other}")]);
        assert!(moves(&one) != moves(&none), "{key}");
        assert!(moves(&one) == moves(&all), "{key}");
    }
}

/// Z contouring turned on or off for one nozzle: its parts are, and the
/// object is cut as low as that asks (PrintObjectSlice.cpp
/// `compute_slice_z`).
#[test]
fn one_nozzles_parts_are_contoured() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_rising(dir.path(), 0.7);
    let plate = |on: &str| format!(r#"{{"zaa_enabled": "{on}"}}"#);
    let (none, _) = slice(&model, &plate("0"), &[]);
    let (one, _) = slice(&model, &plate("0"), &["T2\nzaa_enabled = 1"]);
    let (all, _) = slice(&model, &plate("1"), &["T1\nzaa_enabled = 0"]);
    assert!(moves(&one) != moves(&none));
    assert!(moves(&one) == moves(&all));
}

/// What an object sets goes before its nozzle's process, also where it is
/// what the plate has (PrintObject.cpp `region_config_from_model_volume`).
#[test]
fn an_objects_own_value_goes_before_its_nozzles() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_blocks(dir.path());
    let plate = r#"{"wall_loops": "2"}"#;
    let edit = "T2\nwall_loops = 4";
    let (none, _) = slice(&model, plate, &[]);
    let (nozzles, _) = slice(&model, plate, &[edit]);
    assert!(moves(&nozzles) != moves(&none));
    let object = model.objects()[0].id();
    let own = [("wall_loops".to_owned(), Some("2".to_owned()))];
    model.set_object_settings(None, object, &own).unwrap();
    let (own, _) = slice(&model, plate, &[edit]);
    assert!(moves(&own) == moves(&none));
}

/// Fill from another nozzle than the walls goes by that nozzle's changes
/// (NozzleProcess.cpp `stamp_nozzle_region_values`), and by what the object
/// sets itself before them, also where that is what the plate has.
#[test]
fn fill_from_another_nozzle_goes_by_its_changes_unless_the_object_sets_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_blocks(dir.path());
    let object = model.objects()[0].id();
    let parts = model.objects()[0].shape().part_ids().to_vec();
    (model.set_part_filament(None, object, &parts, Some(1))).unwrap();
    let mut set = |own: &[(&str, &str)]| {
        let own: Vec<_> = (own.iter())
            .map(|(key, value)| ((*key).to_owned(), Some((*value).to_owned())))
            .collect();
        model.set_object_settings(None, object, &own).unwrap();
        model.clone()
    };
    let plate = r#"{"sparse_infill_density": "15%", "top_shell_layers": "2",
        "bottom_shell_layers": "2", "top_shell_thickness": "0"}"#;
    let edit = "T2\nsparse_infill_density = 40%\nwall_loops = 4";
    let fill = ("sparse_infill_filament", "2");
    let filled = set(&[fill]);
    let (none, _) = slice(&filled, plate, &[]);
    let (own, _) = slice(&filled, plate, &[edit]);
    let dense = plate.replace("15%", "40%");
    let (all, _) = slice(&filled, &dense, &[]);
    assert!(moves(&own) != moves(&none));
    assert!(moves(&own) == moves(&all), "the fill's nozzle has no walls");
    let kept = set(&[fill, ("sparse_infill_density", "15%")]);
    let (kept, _) = slice(&kept, plate, &[edit]);
    assert!(moves(&kept) == moves(&none));
}

/// Supports in a filament chosen for them are as wide as its nozzle's
/// process has them, unless the object sets a width; in no filament of
/// their own they keep the plate's, and that is said.
#[test]
fn supports_are_as_wide_as_their_filaments_nozzle_asks() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = two_tables(dir.path());
    let plate = |filament: &str, width: &str| {
        format!(
            r#"{{"enable_support": "1", "support_type": "normal(auto)",
                "support_filament": "{filament}", "support_line_width": "{width}"}}"#
        )
    };
    let edit = "T2\nsupport_line_width = 0.6";
    let (none, _) = slice(&model, &plate("2", "0.42"), &[]);
    let (wide, _) = slice(&model, &plate("2", "0.6"), &[]);
    let (own, notes) = slice(&model, &plate("2", "0.42"), &[edit]);
    assert!(none.contains(";TYPE:Support") && moves(&none) != moves(&wide));
    assert!(moves(&own) == moves(&wide));
    assert!(notes.is_empty(), "{notes:?}");

    let (none, _) = slice(&model, &plate("0", "0.42"), &[]);
    let (at_hand, notes) = slice(&model, &plate("0", "0.42"), &[edit]);
    assert!(moves(&at_hand) == moves(&none));
    assert!(
        notes.len() == 1 && notes[0].contains("support_line_width of T2"),
        "{notes:?}"
    );

    let object = model.objects()[0].id();
    let set = [("support_line_width".to_owned(), Some("0.42".to_owned()))];
    model.set_object_settings(None, object, &set).unwrap();
    let (none, _) = slice(&model, &plate("2", "0.42"), &[]);
    let (kept, _) = slice(&model, &plate("2", "0.42"), &[edit]);
    assert!(moves(&kept) == moves(&none));
}

/// The parts one nozzle prints are hollow by that nozzle's own settings
/// (NozzleProcess.cpp `nozzle_region_option_keys` has both), and the others
/// are not.
#[test]
fn a_nozzles_own_settings_make_its_parts_hollow() {
    let dir = tempfile::tempdir().unwrap();
    let model = in_two_filaments(dir.path(), |left| {
        cuboid([left, 120.0, 0.0], [left + 12.0, 132.0, 12.0])
    });
    // Lines laid at 6 mm up in the middle 5 mm of a block: nothing but
    // sparse infill is there, and in a cavity not that.
    let within = |gcode: &str, left: f64| {
        let (mut at, mut inside, mut z) = ([0.0f64; 2], 0, 0.0);
        for line in gcode.lines() {
            if let Some(height) = line.strip_prefix(";Z:") {
                z = height.parse().unwrap();
            }
            if !(line.starts_with("G1 ") || line.starts_with("G0 ")) {
                continue;
            }
            let word = |axis: char| -> Option<f64> {
                (line.split_whitespace()).find_map(|word| word.strip_prefix(axis)?.parse().ok())
            };
            let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
            let middle = [(at[0] + to[0]) / 2.0, (at[1] + to[1]) / 2.0];
            if word('E').is_some_and(|e| e > 0.0)
                && (5.9..6.3).contains(&z)
                && (middle[0] - left - 6.0).abs() < 2.5
                && (middle[1] - 126.0).abs() < 2.5
            {
                inside += 1;
            }
            at = to;
        }
        inside
    };
    let plain = r#"{"enable_prime_tower": "0"}"#;
    let hollow = ["T2\nhollow_interior = 1\nhollow_shell_thickness = 2"];
    let (gcode, notes) = slice(&model, plain, &hollow);
    assert_eq!(notes, Vec::<String>::new());
    let (whole, _) = slice(&model, plain, &[]);
    // Placed on the bed's middle as one, 20 mm apart.
    let [left, right] = [120.0, 140.0].map(|at| at - 136.0 + 135.0);
    assert!(within(&whole, left) > 0 && within(&whole, right) > 0);
    assert_eq!(within(&gcode, left), within(&whole, left));
    assert_eq!(within(&gcode, right), 0);
}

/// Changes that say what the plate says already change nothing.
#[test]
fn changes_to_what_the_plate_has_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let process = u1().process.unwrap().1;
    let walls = process.texts("wall_loops").unwrap().join(",");
    let (same, _) = slice(&model, "{}", &[&format!("T2\nwall_loops = {walls}")]);
    let (none, _) = slice(&model, "{}", &[]);
    assert_eq!(moves(&same), moves(&none));
}

/// The G-code with `plate` set for the plate, whose nozzles have the
/// processes made for their sizes.
fn sized(model: &Model, plate: &str) -> String {
    sized_in(model, &u1(), plate)
}

/// The same with what is `chosen`.
fn sized_in(model: &Model, chosen: &Chosen, plate: &str) -> String {
    let overrides = Overrides {
        settings: Settings::from_json(plate).unwrap(),
        profiles: Some(reference("resources/profiles")),
        ..Overrides::default()
    };
    let job = edge_engine::prepare(model.place(None).unwrap(), chosen, &overrides).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

/// The length of filament each tool lays of a kind of line, and the heights
/// it lays it at, in the G-code of a plate.
fn laid(gcode: &str, kind: &str) -> [(f64, BTreeSet<String>); 2] {
    let mut by = [(0.0, BTreeSet::new()), (0.0, BTreeSet::new())];
    let (mut tool, mut on, mut z) = (0, false, String::new());
    for line in gcode.lines() {
        if let Some(height) = line.strip_prefix(";Z:") {
            z = height.to_owned();
        } else if let Some(now) = line.strip_prefix(";TYPE:") {
            on = now == kind;
        } else if line == "T0" || line == "T1" {
            tool = usize::from(line == "T1");
        } else if on && line.starts_with("G1 ") && line.contains(" X") {
            let e = (line.split_whitespace())
                .find_map(|word| word.strip_prefix('E')?.parse::<f64>().ok())
                .unwrap_or(0.0);
            if e > 0.0 {
                by[tool].0 += e;
                by[tool].1.insert(z.clone());
            }
        }
    }
    by
}

/// Colour painted on a part is laid with the settings of the nozzle it
/// prints from, and the part with those of its own.
#[test]
fn paint_is_laid_with_its_own_nozzles_settings() {
    let dir = tempfile::tempdir().unwrap();
    let model = painted_cube(dir.path(), 2, 1);
    let (plain, _) = slice(&model, "{}", &[]);
    let [part, paint] = laid(&plain, "Inner wall");
    let (own, notes) = slice(&model, "{}", &["T2\nwall_loops = 4"]);
    assert_eq!(notes, Vec::<String>::new());
    let [same, more] = laid(&own, "Inner wall");
    assert_eq!(same, part);
    assert!(more.0 > 2.0 * paint.0, "{more:?} {paint:?}");
    let (own, _) = slice(&model, "{}", &["T1\nwall_loops = 4"]);
    let [more, same] = laid(&own, "Inner wall");
    assert_eq!(same, paint);
    assert!(more.0 > 2.0 * part.0, "{more:?} {part:?}");
    // A nozzle of twice the size lays the paint in lines as wide, two of
    // the plate's layers at a time, and the part's walls are as they were.
    let [part, paint] = laid(&plain, "Outer wall");
    let coarse = sized(
        &model,
        r#"{"nozzle_diameter_override": ["0", "0.8", "0", "0"]}"#,
    );
    let [same, wide] = laid(&coarse, "Outer wall");
    assert!((same.0 / part.0 - 1.0).abs() < 0.01, "{same:?} {part:?}");
    assert_eq!(same.1, part.1);
    // From the second layer on, as the first is printed as it is, where the
    // paint is too thin to.
    let tops = ["0.650", "1.050", "1.450", "1.850"].map(str::to_owned);
    assert_eq!(wide.1, BTreeSet::from(tops));
    assert!(wide.0 > 1.5 * paint.0, "{wide:?} {paint:?}");
}

/// A stripe narrower than the line of its colour's nozzle is no slot in
/// the part: the part's own filament lays it.
#[test]
fn paint_too_narrow_for_its_nozzle_is_the_parts_own() {
    let dir = tempfile::tempdir().unwrap();
    let at = [0.0, 3.0, 3.6, 12.0];
    let stripe = |corners: [[f32; 3]; 3]| {
        (corners.iter()).all(|[x, y, _]| *y == 0.0 && (3.0..=3.6).contains(x))
    };
    let plate = r#"{"nozzle_diameter_override": ["0", "0.8", "0", "0"]}"#;
    let striped = sized(&painted(dir.path(), 2, 1, &at, &stripe), plate);
    let bare = sized(&painted(dir.path(), 2, 1, &at, &|_| false), plate);
    for kind in ["Outer wall", "Inner wall", "Top surface", "Bottom surface"] {
        assert_eq!(laid(&striped, kind), laid(&bare, kind), "{kind}");
    }
    // Its own line fits in where the nozzle is the plate's.
    let fine = sized(&painted(dir.path(), 2, 1, &at, &stripe), "{}");
    assert!(laid(&fine, "Outer wall")[1].0 > 0.0);
}

/// The same with one size of nozzle, where the stripe is narrower still.
#[test]
fn paint_narrower_than_the_plates_line_is_the_parts_own() {
    let dir = tempfile::tempdir().unwrap();
    let at = [0.0, 3.0, 3.3, 12.0];
    let stripe = |corners: [[f32; 3]; 3]| {
        corners
            .iter()
            .all(|[x, y, _]| *y == 0.0 && (2.9..3.4).contains(x))
    };
    let on = |plate: &str, paint: &dyn Fn([[f32; 3]; 3]) -> bool| {
        laid(
            &sized(&painted(dir.path(), 2, 1, &at, &paint), plate),
            "Outer wall",
        )
    };
    assert_eq!(on("{}", &stripe), on("{}", &|_| false));
    // Arachne lays it, in a thinner line.
    let arachne = r#"{"wall_generator": "arachne"}"#;
    assert!(on(arachne, &stripe)[1].0 > 0.0);
}

/// Under a top painted in a filament on a finer nozzle the part keeps its
/// own outer wall, slab by slab.
#[test]
fn the_parts_own_wall_has_room_round_a_painted_top() {
    let dir = tempfile::tempdir().unwrap();
    let top = |corners: [[f32; 3]; 3]| corners.iter().all(|[_, _, z]| *z == 2.0);
    let plate = r#"{"nozzle_diameter_override": ["0.8", "0", "0", "0"]}"#;
    let outer = |model: &Model| laid(&sized(model, plate), "Outer wall");
    let [own, _] = outer(&painted(dir.path(), 2, 2, &[0.0, 12.0], &top));
    for within in ["1.450", "1.850"] {
        assert!(own.1.contains(within), "{own:?}");
    }
}

/// Speeds go by the filament that is laid: a painted colour's by the nozzle
/// it prints from.
#[test]
fn paint_is_as_fast_as_its_own_nozzle_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let model = painted_cube(dir.path(), 2, 1);
    let (slow, _) = slice(&model, "{}", &["T2\nouter_wall_speed = 7,7"]);
    let (plain, _) = slice(&model, "{}", &[]);
    // The greatest speed, in mm/min, a tool's outer walls are laid at above
    // the first layer.
    let fastest = |gcode: &str, tool: &str| {
        let (mut on, mut outer, mut layer) = ("T0", false, 0);
        let (mut feed, mut most) = (0.0_f64, 0.0_f64);
        for line in gcode.lines() {
            let word = |letter: char| {
                (line.split_whitespace())
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            match line {
                "T0" | "T1" => on = line,
                ";LAYER_CHANGE" => layer += 1,
                _ if line.starts_with(";TYPE:") => outer = line == ";TYPE:Outer wall",
                _ if line.starts_with("G1 ") => {
                    feed = word('F').unwrap_or(feed);
                    let lays = word('X').is_some() && word('E').is_some_and(|e| e > 0.0);
                    if lays && outer && on == tool && layer > 1 {
                        most = most.max(feed);
                    }
                }
                _ => {}
            }
        }
        most
    };
    assert_eq!(fastest(&slow, "T1"), 420.0);
    assert!(fastest(&slow, "T0") > 420.0);
    assert!(fastest(&plain, "T1") > 420.0);
}

/// Line widths set for one nozzle (`process_nozzle_line_widths`, as older
/// projects have them) are laid as the same widths changed in its process,
/// on nozzles of one size and of two.
#[test]
fn line_widths_set_for_a_nozzle_are_laid_by_it_alone() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let plain = r#""brim_type": "no_brim", "skirt_loops": "0", "enable_prime_tower": "0""#;
    let (none, _) = slice(&model, &format!("{{{plain}}}"), &[]);
    let table = r#""process_nozzle_line_widths":
        "T2: outer_wall_line_width=0.5 | 0.8: outer_wall_line_width=0.9""#;
    let (set, notes) = slice(&model, &format!("{{{plain}, {table}}}"), &[]);
    let (changed, _) = slice(
        &model,
        &format!("{{{plain}}}"),
        &["T2\nouter_wall_line_width = 0.5"],
    );
    assert_eq!(notes, Vec::<String>::new());
    assert_eq!(moves(&set), moves(&changed));
    assert_ne!(moves(&set), moves(&none));
    // Listed as the reference lists it, only where it is used.
    let said = "; process_nozzle_line_widths = ";
    assert!(set.lines().any(|line| line.starts_with(said)));
    assert!(!none.contains(said));
}

/// What a filament is given for a nozzle is printed as if the filament had
/// it, on that nozzle alone.
#[test]
fn a_filament_has_the_values_of_the_nozzle_it_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let filament = u1().filaments.remove(0).1;
    let own = |key: &str| filament.texts(key).unwrap()[0].clone();
    let (heat, flow) = (own("nozzle_temperature"), own("filament_flow_ratio"));
    let plain = format!(
        r#"{{"nozzle_temperature": ["{heat}", "231"], "filament_flow_ratio": ["{flow}", "0.8"]}}"#
    );
    let (same, _) = slice(&model, &plain, &[]);
    let (none, _) = slice(&model, "{}", &[]);
    let of = |own: &str| {
        let settings = format!(r#"{{"filament_nozzle_variants": ["{own}", "{own}"]}}"#);
        slice(&model, &settings, &[]).0
    };
    let second = of("T2: nozzle_temperature=231, filament_flow_ratio=0.8");
    assert_eq!(moves(&second), moves(&same));
    assert_ne!(moves(&second), moves(&none));
    let third = of("T3: nozzle_temperature=231 | 0.6: filament_flow_ratio=0.8");
    assert_eq!(moves(&third), moves(&none), "neither is there");
}

/// Which nozzles the file is for is listed after its settings where they
/// are of two sizes, or the printer checks them (GCode.cpp
/// `append_full_config`).
#[test]
fn the_nozzles_a_file_is_for_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let listed = |plate: &str| {
        let overrides = Overrides {
            settings: Settings::from_json(plate).unwrap(),
            profiles: Some(reference("resources/profiles")),
            ..Overrides::default()
        };
        let job = edge_engine::prepare(model.place(None).unwrap(), &u1(), &overrides).unwrap();
        let sliced = edge_engine::slice(job, &Unwatched).unwrap();
        let gcode = sliced.gcode("2001-01-01 at 00:00:00").unwrap();
        (String::from_utf8(gcode.text).unwrap().lines())
            .find_map(|line| line.strip_prefix("; physical_nozzle_properties = "))
            .map(str::to_owned)
    };
    assert_eq!(listed("{}"), None);
    let all = |first: &str, second: &str| {
        Some(format!(
            "{first}-standard,{second}-standard,0.4-standard,0.4-standard"
        ))
    };
    assert_eq!(
        listed(r#"{"support_filament_nozzle_mapping": "1"}"#),
        all("0.4", "0.4")
    );
    assert_eq!(
        listed(r#"{"nozzle_diameter": ["0.4", "0.6", "0.4", "0.4"]}"#),
        all("0.4", "0.6")
    );
}

/// Bambu's prime tower on a printer of four toolheads: each primes in lines
/// of its own nozzle over the finest one's wall, and no toolhead that stands
/// beside the bed is heated for it.
#[test]
fn bambus_tower_is_laid_by_four_toolheads() {
    let dir = tempfile::tempdir().unwrap();
    let model = two_blocks(dir.path());
    let tower = |more: &str| {
        let plate = format!(
            r#"{{"enable_prime_tower": "1", "wipe_tower_type": "type1", "prime_volume": "15"{more}}}"#
        );
        let gcode = sized(&model, &plate);
        assert!(!gcode.contains("reheat before wipe"), "{more}");
        // In the marks of the printer's other lines.
        assert!(!gcode.contains("; FEATURE: ") && !gcode.contains("; LINE_WIDTH: "));
        assert!(!gcode.contains("G4 S0"), "{more}");
        let widths = [1, 2].map(|tool| {
            let (mut on, mut tower, mut width) = (0, false, String::new());
            let mut found = BTreeSet::new();
            for line in gcode.lines() {
                match line {
                    "T0" => on = 1,
                    "T1" => on = 2,
                    _ if line.starts_with(";TYPE:") => tower = line == ";TYPE:Prime tower",
                    _ => {}
                }
                if let Some(own) = line.strip_prefix(";WIDTH:") {
                    width = own.to_owned();
                }
                let lays = line.starts_with("G1 ") && line.contains(" X") && line.contains(" E");
                if on == tool && tower && lays && !line.contains(" E-") {
                    found.insert(width.clone());
                }
            }
            found
        });
        (gcode, widths)
    };
    let (gcode, widths) = tower("");
    assert!(gcode.contains("; CP TOOLCHANGE WIPE"));
    let fine = BTreeSet::from(["0.500000".to_owned()]);
    assert_eq!(widths, [fine.clone(), fine]);
    let (_, [first, second]) = tower(r#", "nozzle_diameter_override": ["0", "0.6", "0", "0"]"#);
    assert_eq!(first, BTreeSet::from(["0.500000".to_owned()]));
    assert!(second.contains("0.750000"), "{second:?}");
}

/// Object by object, a first copy that begins with a slab, so that nothing
/// of it ends with the plate's first layer, starts with the filament its own
/// pieces say (ToolOrdering.cpp `generate_first_layer_tool_order` of an
/// object), and that one lays the skirt. It went by the next copy's before.
#[test]
fn a_first_copy_that_begins_with_a_slab_starts_with_its_own_filament() {
    let dir = tempfile::tempdir().unwrap();
    // One object of two blocks in filaments 1 and 2, the first larger, and
    // one of two in filament 3 from the finer nozzle.
    let soup = [(60.0, 12.0), (80.0, 8.0), (200.0, 12.0), (220.0, 12.0)]
        .into_iter()
        .flat_map(|(x, wide)| cuboid([x, 120.0, 0.0], [x + wide, 132.0, 2.4]));
    let path = dir.path().join("blocks.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    let object = model.objects()[0].id();
    model.split_to_objects(None, object).unwrap();
    let objects: Vec<(u64, u64)> = (model.objects().iter())
        .map(|object| (object.id(), object.copies()[0].id()))
        .collect();
    for (at, (object, _)) in objects.iter().enumerate() {
        model.set_filament(None, *object, 3.min(at + 1)).unwrap();
    }
    for pair in objects.chunks(2) {
        model.assemble(None, &[pair[0].1, pair[1].1]).unwrap();
    }
    let mut chosen = u1();
    chosen.filaments.push(chosen.filaments[0].clone());
    let gcode = sized_in(
        &model,
        &chosen,
        r#"{"nozzle_diameter_override": ["0.8", "0.8", "0", "0"], "layer_height": "0.1",
            "initial_layer_print_height": "0.1", "print_sequence": "by object",
            "enable_prime_tower": "0", "skirt_loops": "1", "skirt_height": "1"}"#,
    );
    let lines: Vec<&str> = (gcode.lines())
        .filter(|line| ["T0", "T1", "T2"].contains(line) || line.starts_with(";TYPE:"))
        .collect();
    let skirt = lines
        .iter()
        .position(|line| *line == ";TYPE:Skirt")
        .unwrap();
    let tools = |lines: &[&str]| -> Vec<String> {
        let mut tools: Vec<String> = (lines.iter())
            .filter(|line| line.starts_with('T'))
            .map(|line| (*line).to_owned())
            .collect();
        tools.dedup();
        tools
    };
    assert_eq!(tools(&lines[..skirt]), ["T0"]);
    // The slab of either colour, and the finer nozzle's block at the end.
    assert_eq!(tools(&lines)[..2], ["T0", "T1"]);
    assert_eq!(tools(&lines).last().unwrap(), "T2");
}
