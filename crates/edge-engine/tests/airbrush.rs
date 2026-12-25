//! What the Airbrush sprays on a part is the model's: kept beside the paint
//! it was baked into, saved with the project and read again, renumbered
//! with the filaments, and let go with the mesh it is on.

use std::{path::Path, sync::Arc};

use edge_engine::{Bed, Model, PaintKind, Saving, Sprayed};
use edge_mesh::{
    Mesh,
    airbrush::{Codes, Dab, Field, Params, Stroke, Surface, bake, touched_up},
    primitives::cuboid,
    raycast::Tree,
};

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [270.0, 270.0],
};

/// A cube in a project of three filaments, filament 3 sprayed on its front.
fn sprayed(dir: &Path) -> Model {
    let path = dir.join("cube.stl");
    let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0; 3]));
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    for colour in ["#E02020", "#2020E0"] {
        model
            .add_filament(None, colour, &Default::default())
            .unwrap();
    }
    let (object, part) = ids(&model);
    let mesh = model.objects()[0].shape().parts()[0].mesh.clone();
    let (low, high) = mesh.bounds().unwrap();
    let mut field = Field::default();
    let mut stroke = Stroke::new(field.slot(3));
    let surface = Surface::new(mesh.clone(), Arc::new(Tree::new(&mesh)));
    let at = [(low[0] + high[0]) / 2.0, low[1], (low[2] + high[2]) / 2.0];
    let dab = Dab {
        at,
        radius: 5.0,
        hardness: 0.3,
        flow: 0.2,
        facing: [0.0, -1.0, 0.0],
    };
    for _ in 0..5 {
        field.dab(&surface, &mut stroke, &dab);
    }
    field.attach(&mesh);
    let params = Params::default();
    let baked = bake(&mesh, &field, &[], &params, None, true, false).unwrap();
    assert!(!baked.paint.is_empty());
    field.set_params(&params);
    field.record = baked.record;
    let sprayed = Sprayed {
        part,
        codes: baked.paint,
        field: Some(Arc::new(field)),
    };
    assert!(
        model
            .set_airbrush(Some(&BED), object, std::slice::from_ref(&sprayed))
            .unwrap()
    );
    // The same again changes nothing.
    assert!(!model.set_airbrush(Some(&BED), object, &[sprayed]).unwrap());
    model
}

fn ids(model: &Model) -> (u64, u64) {
    let object = &model.objects()[0];
    (object.id(), object.shape().part_ids()[0])
}

fn held(model: &Model) -> (Codes, Option<Arc<Field>>) {
    let part = &model.objects()[0].shape().parts()[0];
    (part.paint_codes(PaintKind::Color), part.airbrush().cloned())
}

/// The names of a file's entries.
fn entries(path: &Path) -> String {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let names: Vec<String> = zip
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect();
    let mut text = names.join("\n");
    let mut settings = zip.by_name("Metadata/model_settings.config").unwrap();
    std::io::Read::read_to_string(&mut settings, &mut text).unwrap();
    text
}

#[test]
fn a_project_keeps_what_was_sprayed() {
    let dir = tempfile::tempdir().unwrap();
    let model = sprayed(dir.path());
    let path = dir.path().join("sprayed.3mf");
    model.save(&path, &Saving::None, Some(&BED)).unwrap();
    let text = entries(&path);
    assert!(text.contains(r#"key="airbrush_field_file" value="Metadata/airbrush/field_1.bin""#));
    let back = Model::open(&path).unwrap();
    assert_eq!(held(&back), held(&model));
    // Saved again it is there once.
    let again = dir.path().join("again.3mf");
    back.save(&again, &Saving::None, Some(&BED)).unwrap();
    let text = entries(&again);
    assert_eq!(
        text.matches("field_1.bin").count(),
        2,
        "its entry, and its name"
    );
    assert!(!text.contains("field_2.bin"));
    assert_eq!(held(&Model::open(&again).unwrap()), held(&model));

    // Bambu Studio is given the paint alone.
    let bambu = dir.path().join("bambu.3mf");
    model.save_bambu(&bambu, &Saving::None, Some(&BED)).unwrap();
    assert!(!entries(&bambu).contains("airbrush"));
    assert_eq!(held(&Model::open(&bambu).unwrap()), (held(&model).0, None));
}

#[test]
fn other_paint_and_filaments_leave_it_true() {
    let dir = tempfile::tempdir().unwrap();
    let mut model = sprayed(dir.path());
    let (object, part) = ids(&model);
    let mesh = model.objects()[0].shape().parts()[0].mesh.clone();
    // Another filament for the spray, and back.
    for (from, to) in [(3, 1), (1, 3)] {
        assert!(
            model
                .remap_filaments(Some(&BED), object, &[(from, to)])
                .unwrap()
        );
        let (codes, field) = held(&model);
        let field = field.unwrap();
        assert_eq!(field.slots(), [to as u8]);
        assert!(!touched_up(&field, &mesh, &codes));
    }
    // Filament 2 goes: what was sprayed with 3 is 2 now, here and there.
    model.remove_filament(Some(&BED), 2, None).unwrap();
    let (codes, field) = held(&model);
    let field = field.unwrap();
    assert_eq!(field.slots(), [2]);
    assert!(!touched_up(&field, &mesh, &codes));
    // Painted on with another tool: the field stays, and knows it.
    let mut more = codes.clone();
    more.retain(|(at, _)| *at != codes[0].0);
    model
        .set_paint(Some(&BED), object, PaintKind::Color, &[(part, more)])
        .unwrap();
    let (codes, kept) = held(&model);
    assert_eq!(kept.as_ref(), Some(&field));
    assert!(touched_up(&field, &mesh, &codes));
    // Erased, field and all.
    let bare = Sprayed {
        part,
        codes: Vec::new(),
        field: None,
    };
    assert!(model.set_airbrush(Some(&BED), object, &[bare]).unwrap());
    assert_eq!(held(&model), (Vec::new(), None));
}
