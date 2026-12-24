//! Generic shapes: their sizes, where they are put, and that they print.

use edge_3mf::PartKind;
use edge_engine::{Bed, Chosen, Model, Overrides, PRIMITIVES, Unwatched, primitive_size};

const U1: Bed = Bed {
    min: [0.5, 1.0],
    max: [270.5, 271.0],
};

#[test]
fn every_shape_is_an_object_of_the_size_asked_for() {
    for shape in PRIMITIVES {
        let own = primitive_size(shape, &U1).unwrap();
        let doubled: Vec<f64> = own.iter().map(|(_, size)| 2.0 * size).collect();
        let across = |size: Option<&[f64]>| {
            let mut model = Model::new();
            let made = model.add_primitive(Some(&U1), None, shape, size).unwrap();
            let object = &model.objects()[0];
            assert_eq!((made.len(), object.name()), (1, shape));
            assert_eq!(object.filament(), None);
            assert_eq!(object.shape().parts()[0].name.as_deref(), Some(shape));
            let [low, high] = object.copies()[0].reach().unwrap();
            assert!(low[2].abs() < 1e-5, "{shape} stands on the bed");
            [0, 1, 2].map(|axis| high[axis] - low[axis])
        };
        let expected: [f64; 3] = match shape {
            "Cube" | "Cylinder" | "Sphere" | "Cone" => [27.0; 3],
            "Disc" => [27.0, 27.0, 0.2],
            _ => [0.75 * 27.0 + 2.0 * 6.75, 0.75 * 27.0 + 2.0 * 6.75, 6.75],
        };
        for (found, times) in [(across(None), 1.0), (across(Some(&doubled)), 2.0)] {
            for axis in 0..3 {
                // A circle's sides may cut 0.002 mm off either end of it.
                assert!(
                    (found[axis] - times * expected[axis]).abs() < 0.0041,
                    "{shape}: {found:?}"
                );
            }
        }
    }
}

#[test]
fn every_shape_prints_as_high_as_it_is() {
    for shape in PRIMITIVES {
        let (size, height): (&[f64], f64) = match shape {
            "Cube" => (&[6.0, 6.0, 2.0], 2.0),
            "Sphere" => (&[4.0], 4.0),
            "Torus" => (&[4.0, 2.0], 2.0),
            _ => (&[6.0, 2.0], 2.0),
        };
        let mut model = Model::new();
        (model.add_primitive(Some(&U1), None, shape, Some(size))).unwrap();
        let job = edge_engine::prepare(
            model.place(None).unwrap(),
            &Chosen::default(),
            &Overrides::default(),
        )
        .unwrap();
        let sliced = edge_engine::slice(job, &Unwatched).unwrap();
        let text = sliced.gcode("2001-01-01 at 00:00:00").unwrap().text;
        let text = String::from_utf8(text).unwrap();
        let layers = text.matches(";LAYER_CHANGE").count();
        // A ball's or a ring's first layer stands on less than a line.
        let whole = (height / 0.2_f64).round() as usize;
        assert!(
            layers <= whole && layers + 1 >= whole,
            "{shape}: {layers} of {whole}"
        );
    }
}

#[test]
fn a_shape_becomes_a_part_beside_its_object() {
    let mut model = Model::new();
    model
        .add_primitive(Some(&U1), None, "Cube", Some(&[20.0, 20.0, 10.0]))
        .unwrap();
    let object = model.objects()[0].id();
    model
        .add_generic(
            Some(&U1),
            object,
            None,
            PartKind::Modifier,
            "Torus",
            Some(&[10.0, 4.0]),
        )
        .unwrap();
    let part = &model.objects()[0].shape().parts()[1];
    assert_eq!(part.name.as_deref(), Some("Generic-Torus"));
    // In the object's coordinates, about its middle: right of its right
    // side, its front level with its front, its foot with its foot.
    let mut low = [f64::MAX; 3];
    for corner in &part.mesh.vertices {
        let at = part.transform.apply(corner.map(f64::from));
        low = [0, 1, 2].map(|axis| low[axis].min(at[axis]));
    }
    let whole = model.objects()[0].shape().parts()[0].clone();
    let mut around = [[f64::MAX; 3], [f64::MIN; 3]];
    for corner in &whole.mesh.vertices {
        let at = whole.transform.apply(corner.map(f64::from));
        around[0] = [0, 1, 2].map(|axis| around[0][axis].min(at[axis]));
        around[1] = [0, 1, 2].map(|axis| around[1][axis].max(at[axis]));
    }
    let expected = [around[1][0], around[0][1], around[0][2]];
    for axis in 0..3 {
        assert!(
            (low[axis] - expected[axis]).abs() < 0.0021,
            "{low:?} {expected:?}"
        );
    }
}

#[test]
fn a_shape_there_is_not_or_of_no_size_is_refused() {
    let add = |shape: &str, size: &[f64]| {
        let added = Model::new().add_primitive(Some(&U1), None, shape, Some(size));
        added.unwrap_err().to_string()
    };
    assert!(add("Teapot", &[1.0]).contains("there is no shape named Teapot"));
    assert!(add("Cube", &[1.0]).contains("Invalid numeric input."));
    assert!(add("Cube", &[1.0, f64::NAN, 1.0]).contains("Invalid numeric input."));
    assert!(add("Cube", &[1.0, 0.0, 1.0]).contains("The size must be greater than zero"));
    let none = Model::new().add_primitive(None, None, "Cube", None);
    assert!(none.unwrap_err().to_string().contains("no printer"));
}
