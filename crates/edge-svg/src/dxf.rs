//! Flat outlines as an ASCII DXF file (Format/DXF.cpp), for CAD and laser
//! software: AutoCAD R12 (AC1009), the oldest flavour everything still
//! reads, in mm, each outline and hole a closed POLYLINE on the layer of its
//! group.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use edge_geom::{ExPolygon, Polygon, UNITS_PER_MM};

/// The longest layer name R12 has.
const LONGEST: usize = 31;

/// A layer name R12 takes: letters, digits, `_`, `$` and `-`, anything else
/// a `_`, a run of other alphabets' letters one `_`; "LAYER" for none
/// (`dxf_sanitize_layer_name`).
pub fn layer_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '$') {
            out.push(c);
        } else if c.is_ascii() || !out.ends_with('_') {
            out.push('_');
        }
    }
    out.truncate(LONGEST);
    if out.is_empty() {
        out.push_str("LAYER");
    }
    out
}

/// The names of all layers, no two the same (in R12 case makes no
/// difference, which the reference does not look at) and none "0", which
/// every file has.
fn layer_names<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut used = BTreeSet::from(["0".to_owned()]);
    names
        .map(|name| {
            let base = layer_name(name);
            let mut name = base.clone();
            let mut number = 2;
            while !used.insert(name.to_ascii_uppercase()) {
                let end = format!("_{number}");
                name = format!("{}{end}", &base[..base.len().min(LONGEST - end.len())]);
                number += 1;
            }
            name
        })
        .collect()
}

/// The file of `layers`, each its name and its shapes, Y up. `None` where
/// there is no outline in any (`dxf_to_string`, `export_dxf`).
pub fn write<S: AsRef<str>>(layers: &[(S, Vec<ExPolygon>)]) -> Option<String> {
    if layers.iter().all(|(_, shapes)| shapes.is_empty()) {
        return None;
    }
    let names = layer_names(layers.iter().map(|(name, _)| name.as_ref()));
    let mut out = String::from(concat!(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1009\n",
        "9\n$INSBASE\n10\n0.000000\n20\n0.000000\n30\n0.000000\n",
        // Metric, and a unit is a mm.
        "9\n$MEASUREMENT\n70\n1\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
        "0\nSECTION\n2\nTABLES\n",
        "0\nTABLE\n2\nLTYPE\n70\n1\n0\nLTYPE\n2\nCONTINUOUS\n70\n0\n",
        "3\nSolid line\n72\n65\n73\n0\n40\n0.000000\n0\nENDTAB\n",
    ));
    let _ = write!(out, "0\nTABLE\n2\nLAYER\n70\n{}\n", names.len() + 1);
    let colours = (0..names.len()).map(|at| at % 7 + 1);
    let all = names.iter().map(String::as_str).zip(colours);
    for (name, colour) in std::iter::once(("0", 7)).chain(all) {
        let _ = write!(
            out,
            "0\nLAYER\n2\n{name}\n70\n0\n62\n{colour}\n6\nCONTINUOUS\n"
        );
    }
    out.push_str("0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n");
    for ((_, shapes), name) in layers.iter().zip(&names) {
        for ring in shapes.iter().flat_map(ExPolygon::rings) {
            outline(&mut out, ring, name);
        }
    }
    out.push_str("0\nENDSEC\n0\nEOF\n");
    Some(out)
}

/// `write_ring`.
fn outline(out: &mut String, ring: &Polygon, layer: &str) {
    if ring.points.len() < 3 {
        return;
    }
    // Its points follow, and it is closed.
    let _ = write!(
        out,
        "0\nPOLYLINE\n8\n{layer}\n66\n1\n10\n0.000000\n20\n0.000000\n30\n0.000000\n70\n1\n"
    );
    for p in &ring.points {
        let [x, y] = [p.x, p.y].map(|v| v as f64 / UNITS_PER_MM);
        let _ = write!(
            out,
            "0\nVERTEX\n8\n{layer}\n10\n{x:.6}\n20\n{y:.6}\n30\n0.000000\n"
        );
    }
    let _ = write!(out, "0\nSEQEND\n8\n{layer}\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_geom::Point2;

    fn square(x: f64, y: f64, size: f64, hole: f64) -> ExPolygon {
        let ring = |x: f64, y: f64, size: f64| Polygon {
            points: [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
                .map(|(a, b)| Point2 {
                    x: edge_geom::scaled(x + a * size),
                    y: edge_geom::scaled(y + b * size),
                })
                .to_vec(),
        };
        let by = (size - hole) / 2.0;
        let mut inner = ring(x + by, y + by, hole);
        inner.points.reverse();
        ExPolygon {
            contour: ring(x, y, size),
            holes: vec![inner],
        }
    }

    /// A file's outlines, each its layer and points, read by group code.
    fn outlines(text: &str) -> Vec<(String, Vec<[f64; 2]>)> {
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len() % 2, 0, "every value has its code");
        let mut out: Vec<(String, Vec<[f64; 2]>)> = Vec::new();
        let mut point = false;
        for pair in lines.chunks(2) {
            match (pair[0], pair[1]) {
                ("0", "POLYLINE") => {
                    out.push(Default::default());
                    point = false;
                }
                ("0", what) => {
                    point = what == "VERTEX";
                    if let (true, Some(last)) = (point, out.last_mut()) {
                        last.1.push([0.0; 2]);
                    }
                }
                ("8", layer) if !out.is_empty() => out.last_mut().unwrap().0 = layer.into(),
                (code @ ("10" | "20"), value) if point => {
                    let last = out.last_mut().unwrap().1.last_mut().unwrap();
                    last[usize::from(code == "20")] = value.parse().unwrap();
                }
                _ => {}
            }
        }
        out
    }

    /// test_dxf.cpp "DXF export writes closed polylines in mm on named
    /// layers".
    #[test]
    fn outlines_are_closed_and_in_mm_on_their_layers() {
        let text = write(&[
            ("Red filament", vec![square(0.0, 0.0, 20.0, 8.0)]),
            ("Blue", vec![square(30.0, 5.0, 10.5, 2.0)]),
        ])
        .unwrap();
        assert!(text.contains("9\n$ACADVER\n1\nAC1009\n"));
        assert!(text.contains("9\n$INSUNITS\n70\n4\n"));
        assert!(text.contains("2\nLAYER\n70\n3\n0\nLAYER\n2\n0\n70\n0\n62\n7\n"));
        assert!(text.contains("0\nLAYER\n2\nRed_filament\n70\n0\n62\n1\n"));
        assert!(text.ends_with("0\nEOF\n"));
        assert_eq!(text.matches("POLYLINE").count(), 4);
        // Each of them closed, its first point not written again.
        assert_eq!(text.matches("30\n0.000000\n70\n1\n0\nVERTEX").count(), 4);
        let rings = outlines(&text);
        let layers: Vec<&str> = rings.iter().map(|ring| ring.0.as_str()).collect();
        assert_eq!(layers, ["Red_filament", "Red_filament", "Blue", "Blue"]);
        assert!(rings.iter().all(|ring| ring.1.len() == 4));
        assert_eq!(rings[0].1[2], [20.0, 20.0]);
        assert!(rings[1].1.contains(&[6.0, 6.0]) && rings[1].1.contains(&[14.0, 14.0]));
        assert_eq!(rings[2].1[1], [40.5, 5.0]);
        assert!(rings[3].1.contains(&[34.25, 9.25]));
    }

    /// test_dxf.cpp "DXF layer names are valid and unique".
    #[test]
    fn layers_have_names_every_reader_takes() {
        assert_eq!(layer_name("a b/c:d"), "a_b_c_d");
        assert_eq!(layer_name("été 猫猫"), "_t__");
        assert_eq!(layer_name(""), "LAYER");
        assert_eq!(layer_name(&"x".repeat(50)).len(), 31);
        let long = "x".repeat(40);
        let names = layer_names(["Same", "Same", "SAME", "0", &long, &long].into_iter());
        assert_eq!(names[..4], ["Same", "Same_2", "SAME_3", "0_2"]);
        assert_eq!((names[5].len(), &names[5][29..]), (31, "_2"));
    }

    #[test]
    fn nothing_is_no_file() {
        assert!(write(&[("A", Vec::new())]).is_none());
    }
}
