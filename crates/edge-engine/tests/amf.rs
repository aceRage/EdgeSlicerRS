//! AMF files opened to be printed: their objects, by name, where the file
//! puts them and on the bed.

use edge_engine::Model;

const BLOCK: &str = "<volume>\
<triangle><v1>0</v1><v2>2</v2><v3>3</v3></triangle><triangle><v1>0</v1><v2>3</v2><v3>1</v3></triangle>\
<triangle><v1>4</v1><v2>5</v2><v3>7</v3></triangle><triangle><v1>4</v1><v2>7</v2><v3>6</v3></triangle>\
<triangle><v1>0</v1><v2>1</v2><v3>5</v3></triangle><triangle><v1>0</v1><v2>5</v2><v3>4</v3></triangle>\
<triangle><v1>2</v1><v2>6</v2><v3>7</v3></triangle><triangle><v1>2</v1><v2>7</v2><v3>3</v3></triangle>\
<triangle><v1>0</v1><v2>4</v2><v3>6</v3></triangle><triangle><v1>0</v1><v2>6</v2><v3>2</v3></triangle>\
<triangle><v1>1</v1><v2>3</v2><v3>7</v3></triangle><triangle><v1>1</v1><v2>7</v2><v3>5</v3></triangle>\
</volume>";

/// A block of 10 mm a side, its lowest corner at 0, 0, 3 mm.
fn block(id: u32, name: &str) -> String {
    let corners: String = (0..8)
        .map(|corner| [0, 1, 2].map(|axis| (corner >> axis & 1) * 10))
        .map(|[x, y, z]| {
            let z = z + 3;
            format!("<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>")
        })
        .collect();
    format!("<object id=\"{id}\">{name}<mesh><vertices>{corners}</vertices>{BLOCK}</mesh></object>")
}

#[test]
fn its_objects_stand_on_the_bed_where_it_puts_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("two blocks.zip.amf");
    let text = format!(
        "<amf unit=\"millimeter\">{}{}<constellation id=\"9\">\
         <instance objectid=\"1\"><deltax>20</deltax><deltay>30</deltay></instance>\
         <instance objectid=\"2\"><deltax>60</deltax><deltay>30</deltay><rz>90</rz></instance>\
         </constellation></amf>",
        block(1, "<metadata type=\"name\">Left</metadata>"),
        block(2, ""),
    );
    std::fs::write(&path, text).unwrap();
    let opened = edge_engine::open(&path, None).unwrap();
    assert_eq!(opened.notes(), Vec::<String>::new());
    let model = Model::from(opened);
    let names: Vec<&str> = model.objects().iter().map(|object| object.name()).collect();
    assert_eq!(names, ["Left", "two blocks"]);
    let placed = model.place(None).unwrap();
    let boxes: Vec<[[i64; 3]; 2]> = (placed.bodies.iter())
        .map(|body| {
            let reach = |pick: fn(f32, f32) -> f32| {
                [0, 1, 2].map(|axis| {
                    let along = body.solid.vertices.iter().map(|vertex| vertex[axis]);
                    along.reduce(pick).unwrap().round() as i64
                })
            };
            [reach(f32::min), reach(f32::max)]
        })
        .collect();
    assert_eq!(
        boxes,
        [[[20, 30, 0], [30, 40, 10]], [[50, 30, 0], [60, 40, 10]],]
    );
}

#[test]
fn one_that_cannot_be_read_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("half.AMF");
    std::fs::write(&path, "<amf><object id=\"1\">").unwrap();
    let error = (edge_engine::open(&path, None).err())
        .expect("it is refused")
        .to_string();
    assert!(
        error.contains("half.AMF") && error.contains("AMF"),
        "{error}"
    );
}
