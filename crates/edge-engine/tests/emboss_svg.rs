//! SVG drawings made into parts (GLGizmoSVG.cpp): the solid is the
//! drawing's area raised by its depth, flat or off a surface, and a project
//! holds the drawing so that it can be made again.

use std::{path::Path, sync::Arc};

use edge_engine::{
    Bed, Chosen, Model, Overrides, PartKind, Saving, Transform, Unwatched,
    emboss::{
        Embossed, NewEmboss,
        svg::{Drawing, DrawnShape, stem},
    },
};
use edge_mesh::{Mesh, primitives::cuboid};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};

/// An L of 8 by 8 mm with a 4 mm square out of it: 48 mm².
const CORNER: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8mm" height="8mm"
    viewBox="0 0 8 8"><path d="M0 0h8v4h-4v4h-4z"/></svg>"#;

fn drawn(text: &str) -> DrawnShape {
    let data = Arc::new(text.as_bytes().to_vec());
    Drawing::read(data).unwrap().shape(1.0).unwrap()
}

fn part(text: &str, depth: f64, kind: PartKind, path: &str) -> NewEmboss {
    drawn(text)
        .raise(depth, kind, None, Some(path.into()), None)
        .unwrap()
}

fn volume(mesh: &Mesh) -> f64 {
    (0..mesh.triangles.len())
        .map(|t| {
            let [a, b, c] = mesh.triangle(t).map(|p| p.map(f64::from));
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

/// A 20 mm cube stood on the bed, and the middle of its top in the scene.
fn cube_model(dir: &Path) -> (Model, u64, u64, [f64; 3]) {
    let path = dir.join("cube.stl");
    let cube = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0; 3]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&cube)).unwrap();
    let mut model = Model::open(&path).unwrap();
    model.add_plate(Some(&BED)).unwrap();
    let object = model.objects()[0].id();
    let copy = model.objects()[0].copies()[0].id();
    let [low, high] = model.in_scene(Some(&BED), copy).unwrap().1.unwrap();
    let top = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0, high[2]];
    (model, object, copy, top)
}

fn sliced(model: &Model) -> String {
    let place = model.place(Some(model.plates()[0].id())).unwrap();
    let job = edge_engine::prepare(place, &Chosen::default(), &Overrides::default()).unwrap();
    let sliced = edge_engine::slice(job, &Unwatched).unwrap();
    String::from_utf8(sliced.gcode("2001-01-01 at 00:00:00").unwrap().text).unwrap()
}

/// The names of a package's entries, and one of them.
fn entries(path: &Path) -> Vec<String> {
    let zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    zip.file_names()
        .map(|name| name.unwrap().into_owned())
        .collect()
}

fn entry(path: &Path, name: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    std::io::read_to_string(zip.by_name(name).unwrap()).unwrap()
}

#[test]
fn the_solid_is_the_drawing_raised_by_its_depth() {
    let shape = drawn(CORNER);
    let [width, height] = shape.size();
    assert!((width - 8.0).abs() < 1e-3 && (height - 8.0).abs() < 1e-3);
    assert!(shape.warnings.is_empty());
    let out = part(CORNER, 2.0, PartKind::Normal, "/a/b/corner.svg");
    assert_eq!(out.name, "corner");
    assert!((volume(&out.mesh) - 96.0).abs() < 0.05);
    let (low, high) = out.mesh.bounds().unwrap();
    assert!((low[2] + 0.015).abs() < 1e-5 && (high[2] - 1.985).abs() < 1e-5);
    // A negative part goes in.
    let cut = part(CORNER, 2.0, PartKind::Negative, "corner.svg");
    let (low, high) = cut.mesh.bounds().unwrap();
    assert!((low[2] + 1.985).abs() < 1e-5 && (high[2] - 0.015).abs() < 1e-5);
    // Nothing to raise, no depth.
    let empty = drawn(r#"<svg><rect width="0" height="4"/></svg>"#);
    assert!(empty.is_empty());
    assert!(
        empty
            .raise(1.0, PartKind::Normal, None, None, None)
            .is_err()
    );
    assert!(
        shape
            .raise(0.0, PartKind::Normal, None, None, None)
            .is_err()
    );
    assert_eq!(stem(r"C:\x\a.b.SVG"), "a.b");
}

#[test]
fn a_drawing_goes_on_a_face_and_into_a_project_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, copy, top) = cube_model(dir.path());
    let hit = Some((top, [0.0, 0.0, 1.0]));
    let mut add = |made: NewEmboss, kind, angle| {
        model
            .add_emboss(Some(&BED), object, copy, hit, angle, None, kind, made)
            .unwrap()
    };
    let first = add(
        part(CORNER, 1.5, PartKind::Normal, "/a/corner.svg"),
        PartKind::Normal,
        Some(0.3),
    );
    // Another drawing of the same name, and the first again from elsewhere.
    let other = CORNER.replace("h-4z", "h-3z");
    add(
        part(&other, 0.5, PartKind::Modifier, "/b/corner.svg"),
        PartKind::Modifier,
        None,
    );
    add(
        part(CORNER, 1.0, PartKind::Negative, "/c/corner.svg"),
        PartKind::Negative,
        None,
    );
    let path = dir.path().join("svg.3mf");
    model.save(&path, &Saving::None, Some(&BED)).unwrap();
    if let Some(keep) = std::env::var_os("EDGE_KEEP_SAVED") {
        std::fs::copy(&path, Path::new(&keep).join("svg.3mf")).unwrap();
    }
    let mut names = entries(&path);
    names.retain(|name| name.ends_with(".svg"));
    names.sort();
    assert_eq!(names, ["3D/corner.svg", "3D/corner_2.svg"]);
    assert_eq!(entry(&path, "3D/corner.svg"), CORNER);
    assert_eq!(entry(&path, "3D/corner_2.svg"), other);
    let settings = entry(&path, "Metadata/model_settings.config");
    assert!(settings.contains(
        r#"<slic3rpe:shape filepath="/a/corner.svg" filepath3mf="3D/corner.svg" scale="#
    ));

    let mut again = Model::open(&path).unwrap();
    let object_again = again.objects()[0].id();
    let ids = again.objects()[0].shape().part_ids().to_vec();
    let read = again.svg_of(object_again, ids[1]).unwrap().unwrap();
    assert_eq!(read.data.as_slice(), CORNER.as_bytes());
    assert_eq!(read.shape.depth, 1.5);
    assert!(again.text_of(object_again, ids[1]).unwrap().is_none());
    let frame = model.emboss_frame(object, first).unwrap();
    let frame_again = again.emboss_frame(object_again, ids[1]).unwrap();
    for (a, b) in frame
        .rows
        .iter()
        .flatten()
        .zip(frame_again.rows.iter().flatten())
    {
        assert!((a - b).abs() < 1e-5, "{frame:?} {frame_again:?}");
    }
    assert_eq!(sliced(&model), sliced(&again));
    // Saved again, everything is as it was.
    let path2 = dir.path().join("svg2.3mf");
    again.save(&path2, &Saving::None, Some(&BED)).unwrap();
    let mut names2 = entries(&path2);
    names2.retain(|name| name.ends_with(".svg"));
    names2.sort();
    assert_eq!(names2, names);
    let shapes = |path: &Path| -> Vec<String> {
        let text = entry(path, "Metadata/model_settings.config");
        let of = |line: &&str| line.contains("slic3rpe:");
        text.lines().filter(of).map(str::to_owned).collect()
    };
    assert_eq!(shapes(&path), shapes(&path2));

    // Made again in its place, with its path let go, then baked: its
    // drawing leaves the project with it.
    again
        .set_svg_path(Some(&BED), object_again, ids[2], None)
        .unwrap();
    again.bake_emboss(Some(&BED), object_again, ids[1]).unwrap();
    again.bake_emboss(Some(&BED), object_again, ids[3]).unwrap();
    assert!(again.bake_emboss(Some(&BED), object_again, ids[1]).is_err());
    again.save(&path2, &Saving::None, Some(&BED)).unwrap();
    let names = entries(&path2);
    assert!(!names.contains(&"3D/corner.svg".into()));
    assert!(names.contains(&"3D/corner_2.svg".into()));
    let left = shapes(&path2);
    assert_eq!(left.len(), 1);
    assert!(left[0].contains(r#"<slic3rpe:shape filepath3mf="3D/corner_2.svg""#));
    assert_eq!(sliced(&model), sliced(&again));
}

#[test]
fn a_drawing_is_made_again_scaled_mirrored_and_off_a_surface() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, copy, top) = cube_model(dir.path());
    let made = part(CORNER, 1.0, PartKind::Normal, "corner.svg");
    let id = model
        .add_emboss(
            Some(&BED),
            object,
            copy,
            Some((top, [0.0, 0.0, 1.0])),
            None,
            None,
            PartKind::Normal,
            made,
        )
        .unwrap();
    // Twice as wide and mirrored: the scene's scale tells it.
    let mut wide = Transform::IDENTITY;
    wide.rows[0][0] = -2.0;
    let frame = wide.then(&model.emboss_frame(object, id).unwrap());
    let scale = model.emboss_scale(Some(&BED), copy, &frame).unwrap();
    assert!((scale[0] - 2.0).abs() < 1e-9 && (scale[1] - 1.0).abs() < 1e-9);
    // Off the cube's surface: where it is flat, the same solid.
    let key = model.emboss_surface_key(object, Some(id), &frame).unwrap();
    let surface = key.surface().unwrap();
    let made = drawn(CORNER)
        .raise(1.0, PartKind::Normal, Some(&surface), None, None)
        .unwrap();
    assert_eq!(made.name, "SVG shape");
    assert!((volume(&made.mesh) - 48.0 * 1.015).abs() < 0.1);
    let Embossed::Svg(svg) = &made.volume else {
        panic!("a drawing")
    };
    assert!(svg.shape.use_surface);
    model
        .set_emboss(
            Some(&BED),
            object,
            id,
            made,
            Some(frame),
            Some(PartKind::Normal),
        )
        .unwrap();
    assert!(model.svg_of(object, id).unwrap().is_some());
    // Moved as it is.
    let mesh = model.objects()[0].shape().parts()[1].mesh.clone();
    let moved = frame.then(&Transform::translation([1.0, 2.0, 0.0]));
    model.move_emboss(Some(&BED), object, id, &moved).unwrap();
    let now = model.emboss_frame(object, id).unwrap();
    for (a, b) in now.rows.iter().flatten().zip(moved.rows.iter().flatten()) {
        assert!((a - b).abs() < 1e-9);
    }
    assert!(Arc::ptr_eq(
        &mesh,
        &model.objects()[0].shape().parts()[1].mesh
    ));
    // A mirrored one faces the camera turned as it was.
    let turned = model.emboss_turned(Some(&BED), copy, &moved, -0.6).unwrap();
    let angle = |frame: &Transform| {
        edge_engine::emboss::calc_up(frame, edge_engine::emboss::UP_LIMIT).unwrap_or(0.0)
    };
    assert!((angle(&turned) + 0.6).abs() < 1e-9);
    let forward = [0.0, 0.0, -1.0];
    let facing = model
        .emboss_facing(Some(&BED), object, copy, &turned, None, forward, true)
        .unwrap();
    assert!((angle(&facing) + 0.6).abs() < 1e-6, "{}", angle(&facing));
    let scale = model.emboss_scale(Some(&BED), copy, &facing).unwrap();
    assert!((scale[0] - 2.0).abs() < 1e-6 && (scale[1] - 1.0).abs() < 1e-6);
    assert!(facing.determinant() < 0.0);
    // Text is not put where a drawing is, nor the only part made to cut.
    let cube = model.objects()[0].shape().part_ids()[0];
    let made = part(CORNER, 1.0, PartKind::Normal, "corner.svg");
    assert!(
        model
            .set_emboss(Some(&BED), object, cube, made, None, None)
            .is_err()
    );
}

#[test]
fn a_drawing_turns_as_it_shows_on_an_object_scaled_turned_and_mirrored() {
    let dir = tempfile::tempdir().unwrap();
    let (mut model, object, copy, _) = cube_model(dir.path());
    // Mirrored along X, half as wide again, a fifth higher, turned by 30°
    // about Z and laid over by 90° about X.
    let (sin, cos) = 30.0f64.to_radians().sin_cos();
    let uneven = Transform {
        rows: [
            [-1.5 * cos, 0.0, -1.5 * sin],
            [-sin, 0.0, cos],
            [0.0, -1.2, 0.0],
            [100.0, 100.0, 40.0],
        ],
    };
    model.set_transforms(Some(&BED), &[(copy, uneven)]).unwrap();
    // On a face looking sideways, upright.
    let id = model
        .add_emboss(
            Some(&BED),
            object,
            copy,
            Some(([100.0, 60.0, 40.0], [0.0, -1.0, 0.0])),
            None,
            None,
            PartKind::Normal,
            part(CORNER, 1.0, PartKind::Normal, "corner.svg"),
        )
        .unwrap();
    let mut frame = model.emboss_frame(object, id).unwrap();
    let is = |frame: &Transform| {
        (
            model.emboss_angle(Some(&BED), copy, frame).unwrap(),
            model.emboss_scale(Some(&BED), copy, frame).unwrap(),
        )
    };
    for mirrored in [false, true] {
        if mirrored {
            let mut mirror = Transform::IDENTITY;
            mirror.rows[0][0] = -1.0;
            frame = mirror.then(&frame);
        }
        for wanted in [0.5, -1.2, 3.0, 0.0] {
            let (now, _) = is(&frame);
            frame = model
                .emboss_turned(Some(&BED), copy, &frame, wanted - now)
                .unwrap();
            let (angle, scale) = is(&frame);
            assert!((angle - wanted).abs() < 1e-6, "{angle} for {wanted}");
            assert!(scale.iter().all(|s| (s - 1.0).abs() < 1e-6), "{scale:?}");
        }
    }
}
