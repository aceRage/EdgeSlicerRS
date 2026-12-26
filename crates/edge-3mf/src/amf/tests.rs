use super::*;

/// The vertices and triangles of a tetrahedron with legs of `size`, its
/// triangles facing outwards.
fn vertices(size: f64) -> String {
    let vertex = |[x, y, z]: [f64; 3]| {
        format!("<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>")
    };
    let s = size;
    let all: String = [[0.0; 3], [s, 0.0, 0.0], [0.0, s, 0.0], [0.0, 0.0, s]]
        .map(vertex)
        .concat();
    format!("<vertices>{all}</vertices>")
}

const OUTWARDS: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]];

fn triangles(corners: &[[usize; 3]]) -> String {
    (corners.iter())
        .map(|[a, b, c]| format!("<triangle><v1>{a}</v1><v2>{b}</v2><v3> {c} </v3></triangle>"))
        .collect()
}

fn volume(inside: &str) -> String {
    format!("<volume>{inside}{}</volume>", triangles(&OUTWARDS))
}

fn object(id: &str, inside: &str) -> String {
    format!(
        "<object id=\"{id}\">{inside}<mesh>{}{}</mesh></object>",
        vertices(10.0),
        volume("")
    )
}

fn document(attributes: &str, inside: &str) -> String {
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<amf {attributes}>\n{inside}\n</amf>\n")
}

fn read(attributes: &str, inside: &str) -> Amf {
    parse(document(attributes, inside).as_bytes()).expect("the file is read")
}

fn near(at: [f64; 3], wanted: [f64; 3]) {
    for axis in 0..3 {
        assert!(
            (at[axis] - wanted[axis]).abs() < 1e-6,
            "{at:?}, not {wanted:?}"
        );
    }
}

#[test]
fn objects_and_their_volumes_are_read() {
    let two = format!(
        "<metadata type=\"cad\">a program</metadata><object id=\"7\">\
         <metadata type=\"name\">Cup &amp; <![CDATA[<lid>]]></metadata>\
         <mesh>{}{}{}</mesh></object>",
        vertices(10.0),
        volume("<metadata type=\"name\">first</metadata><color><r>1</r></color>"),
        volume("")
    );
    let amf = read("unit=\"millimeter\"", &two);
    assert_eq!(amf.notes, Vec::<String>::new());
    let [object] = &amf.objects[..] else {
        panic!("one object, not {}", amf.objects.len());
    };
    assert_eq!(object.name.as_deref(), Some("Cup & <lid>"));
    assert_eq!(object.parts.len(), 2);
    assert_eq!(object.parts[0].name.as_deref(), Some("first"));
    assert_eq!(object.parts[1].name, None);
    let mesh = &object.parts[0].mesh;
    assert_eq!((mesh.vertices.len(), mesh.triangles.len()), (4, 4));
    assert!((mesh.signed_volume() - 1000.0 / 6.0).abs() < 1e-3);
    assert_eq!(object.instances[0].transform, Transform::IDENTITY);
}

#[test]
fn a_volume_turned_inside_out_is_turned_back() {
    let inwards = OUTWARDS.map(|[a, b, c]| [a, c, b]);
    let inside = format!(
        "<object id=\"0\"><mesh>{}<volume>{}</volume></mesh></object>",
        vertices(10.0),
        triangles(&inwards)
    );
    let amf = read("", &inside);
    assert!(amf.objects[0].parts[0].mesh.signed_volume() > 0.0);
}

#[test]
fn a_unit_is_made_millimetres_of() {
    let placed = object("0", "")
        + "<constellation id=\"1\"><instance objectid=\"0\"><deltax>2</deltax></instance></constellation>";
    for (unit, size) in [
        ("inch", 25.4),
        ("feet", 304.8),
        ("meter", 1000.0),
        ("micron", 0.001),
        ("millimeter", 1.0),
    ] {
        let amf = read(&format!("unit=\"{unit}\""), &placed);
        assert!((amf.objects[0].parts[0].mesh.vertices[1][0] - 10.0 * size as f32).abs() < 1e-3);
        let moved = amf.objects[0].instances[0].transform.rows[3];
        near(moved, [2.0 * size, 0.0, 0.0]);
    }
    let amf = read("unit=\"cubit\"", &placed);
    assert_eq!(
        amf.notes,
        ["Its unit \"cubit\" is not known, so its numbers are taken as millimetres."]
    );
}

#[test]
fn an_object_stands_wherever_the_file_puts_it() {
    let inside = object("a", "<metadata type=\"name\">Peg</metadata>")
        + &object("b", "")
        + "<constellation id=\"1\">\
           <instance objectid=\"a\"><deltax>5</deltax><deltay>6</deltay><rz>90</rz></instance>\
           <instance objectid=\"a\"><deltax>50</deltax><scale>2</scale><mirrorx>-1</mirrorx>\
           <printable>0</printable></instance>\
           <instance objectid=\"gone\"><deltax>5</deltax></instance>\
           </constellation>";
    let amf = read("", &inside);
    assert_eq!(amf.objects.len(), 3);
    let names: Vec<_> = amf.objects.iter().map(|o| o.name.as_deref()).collect();
    assert_eq!(names, [Some("Peg"), Some("Peg"), None]);
    let [first, second, third] = [0, 1, 2].map(|at| &amf.objects[at].instances[0]);
    // A quarter turn, in the degrees of the standard: x goes to y.
    near(first.transform.apply([10.0, 0.0, 0.0]), [5.0, 16.0, 0.0]);
    assert!(first.printable);
    near(second.transform.apply([10.0, 1.0, 3.0]), [30.0, 2.0, 6.0]);
    assert!(!second.printable);
    assert_eq!(third.transform, Transform::IDENTITY);
    assert_eq!(
        amf.notes,
        ["It places an object \"gone\" that is not in it, which is left out."]
    );
    let ids: Vec<_> = amf.objects.iter().map(|object| object.id).collect();
    assert_eq!(ids, [1, 2, 3]);
}

#[test]
fn a_file_of_slic3r_has_radians_and_its_volumes_what_they_are_for() {
    let inside = format!(
        "<metadata type=\"slic3rpe_amf_version\">1</metadata>\
         <object id=\"0\"><metadata type=\"slic3r.extruder\">2</metadata>\
         <metadata type=\"slic3r.fill_density\">5%</metadata><mesh>{}{}{}{}{}</mesh></object>\
         <constellation id=\"1\"><instance objectid=\"0\"><rx>0.5</rx><ry>0.25</ry><rz>1</rz>\
         </instance></constellation>",
        vertices(10.0),
        volume("<metadata type=\"slic3r.extruder\">3</metadata>"),
        volume("<metadata type=\"slic3r.modifier\">1</metadata>"),
        volume("<metadata type=\"slic3r.volume_type\">SupportBlocker</metadata>"),
        volume("<metadata type=\"slic3r.source_offset_x\">4</metadata>"),
    );
    let amf = read("", &inside);
    let object = &amf.objects[0];
    let kinds: Vec<_> = object.parts.iter().map(|part| part.kind).collect();
    assert_eq!(
        kinds,
        [
            PartKind::Normal,
            PartKind::Modifier,
            PartKind::SupportBlocker,
            PartKind::Normal
        ]
    );
    assert_eq!(object.filament, Some(2));
    let filaments: Vec<_> = (object.parts.iter())
        .map(|part| (part.filament, part.own_filament))
        .collect();
    assert_eq!(filaments, [(3, Some(3)), (2, None), (2, None), (2, None)]);
    // Rz(1) · Ry(0.25) · Rx(0.5) of the z axis.
    let (x, y, z): (f64, f64, f64) = (0.5, 0.25, 1.0);
    let after_y = [x.cos() * y.sin(), -x.sin(), x.cos() * y.cos()];
    near(
        object.instances[0].transform.apply([0.0, 0.0, 1.0]),
        [
            after_y[0] * z.cos() - after_y[1] * z.sin(),
            after_y[0] * z.sin() + after_y[1] * z.cos(),
            after_y[2],
        ],
    );
    assert_eq!(
        amf.notes,
        ["The print settings kept with its objects are not taken over, only the filaments."]
    );
}

#[test]
fn an_object_without_triangles_is_left_out_with_a_word() {
    let inside = "<object id=\"0\"><metadata type=\"name\">Air</metadata><mesh><vertices/>\
                  <volume/></mesh></object>"
        .to_owned()
        + &object("1", "");
    let amf = read("", &inside);
    assert_eq!(amf.objects.len(), 1);
    assert_eq!(
        amf.notes,
        ["Air: it has no triangles, so nothing is printed of it."]
    );
}

#[test]
fn what_is_no_amf_says_so() {
    let refused = |text: &str| parse(text.as_bytes()).unwrap_err().to_string();
    assert_eq!(
        refused("<html></html>"),
        "not an AMF file: it does not start with <amf>"
    );
    assert_eq!(
        refused("<amf></amf>"),
        "not an AMF file: there is no object in it"
    );
    assert!(refused("solid cube").contains("AMF"));
    assert!(refused("").contains("AMF"));
    let whole = document("", &object("0", ""));
    let half = refused(&whole[..whole.len() / 2]);
    assert!(half.contains("malformed"), "{half}");
    let far = whole.replace("<v1>1</v1>", "<v1>9</v1>");
    assert_eq!(
        refused(&far),
        "the AMF file is malformed: a triangle has a corner that is not in its mesh"
    );
    let words = whole.replace("<x>10</x>", "<x>ten</x>");
    assert_eq!(
        refused(&words),
        "the AMF file is malformed: \"ten\" is not a number"
    );
    let none = whole.replace("<v1>1</v1>", "");
    assert!(refused(&none).contains("not in its mesh"));
}

#[test]
fn a_zipped_one_is_unpacked() {
    use std::io::Write as _;
    let folder = std::env::temp_dir().join(format!("edge-amf-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let text = document("", &object("0", ""));
    let zipped = |name: &str, inside: &str| {
        let path = folder.join(name);
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file(inside, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
        zip.finish().unwrap();
        path
    };
    for path in [zipped("a.zip.amf", "a.amf"), zipped("b.amf", "in/B.AMF")] {
        assert_eq!(load(&path).unwrap().objects.len(), 1);
    }
    let plain = folder.join("plain.amf");
    std::fs::write(&plain, &text).unwrap();
    assert_eq!(load(&plain).unwrap().objects.len(), 1);
    assert_eq!(
        load(&zipped("c.amf", "c.txt")).unwrap_err().to_string(),
        "not an AMF file: the ZIP holds no .amf"
    );
    assert!(load(&folder.join("none.amf")).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}
