//! A print's lines as a model: every tube is closed, faces outward and
//! has its lines' size.

use std::collections::HashMap;

use edge_engine::{Toolpath, read_toolpath, write_mtl, write_obj};

/// A triangle's corners and its material.
type Triangle = ([usize; 3], String);

/// A model read back.
fn read(text: &str) -> (Vec<[f64; 3]>, Vec<Triangle>) {
    let (mut vertices, mut triangles) = (Vec::new(), Vec::new());
    let mut material = String::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.first() {
            Some(&"v") => vertices.push(std::array::from_fn(|k| words[k + 1].parse().unwrap())),
            Some(&"usemtl") => material = words[1].to_owned(),
            Some(&"f") => triangles.push((
                std::array::from_fn(|k| {
                    let (vertex, normal) = words[k + 1].split_once("//").unwrap();
                    assert_eq!(vertex, normal);
                    vertex.parse::<usize>().unwrap() - 1
                }),
                material.clone(),
            )),
            _ => {}
        }
    }
    assert_eq!(
        text.lines().filter(|line| line.starts_with("vn ")).count(),
        vertices.len()
    );
    (vertices, triangles)
}

/// What the triangles hold, and that they are closed.
fn volume(vertices: &[[f64; 3]], triangles: &[Triangle]) -> f64 {
    let mut edges: HashMap<(usize, usize), i32> = HashMap::new();
    let mut volume = 0.0;
    for ([a, b, c], _) in triangles {
        for (from, to) in [(a, b), (b, c), (c, a)] {
            *edges.entry((*from, *to)).or_default() += 1;
        }
        let [a, b, c] = [vertices[*a], vertices[*b], vertices[*c]];
        volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
    }
    for ((from, to), count) in &edges {
        assert_eq!(
            (*count, edges.get(&(*to, *from))),
            (1, Some(&1)),
            "{from} {to}"
        );
    }
    volume
}

fn path(moves: &str) -> Toolpath {
    read_toolpath(
        format!(
            "M83\n;LAYER_CHANGE\n;Z:0.2\n;HEIGHT:0.2\nG1 X10 Y10 Z0.2 F3000\n;TYPE:Outer wall\n;WIDTH:0.4\n{moves}"
        )
        .as_bytes(),
    )
}

fn model(path: &Toolpath, runs: &[(usize, Option<usize>)]) -> (Vec<[f64; 3]>, Vec<Triangle>) {
    let mut out = Vec::new();
    let count = write_obj(&mut out, path, 0, runs, "a.mtl").unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.contains("\nmtllib ./a.mtl\n"), "{text}");
    let model = read(&text);
    assert_eq!(model.1.len(), count);
    model
}

#[test]
fn a_line_is_a_tube_of_its_size() {
    let path = path("G1 X30 E1\n");
    let (vertices, triangles) = model(&path, &[(usize::MAX, Some(0))]);
    // Two tips and four sides.
    assert_eq!((vertices.len(), triangles.len()), (10, 16));
    // A rhombus 0.4 by 0.2 is 0.04; 20 mm of it, and a tip of 0.1 at each end.
    let holds = volume(&vertices, &triangles);
    assert!((holds - 0.04 * (20.0 + 0.2 / 3.0)).abs() < 1e-4, "{holds}");
    // The nozzle stood at the top of it.
    let high = vertices.iter().map(|at| at[2]).fold(f64::MIN, f64::max);
    assert!((high - 0.2).abs() < 1e-6, "{high}");
}

#[test]
fn bends_both_ways_are_closed_and_a_turn_back_begins_anew() {
    let all = [(usize::MAX, Some(0))];
    let bent = path("G1 X30 E1\nG1 Y30 E1\nG1 X50 E1\nG1 X55 Y25 E1\n");
    let (vertices, triangles) = model(&bent, &all);
    assert!(volume(&vertices, &triangles) > 0.04 * 60.0);
    // One tube: ten corners, and six at each of the three bends.
    assert_eq!(vertices.len(), 10 + 3 * 6);
    let back = path("G1 X30 E1\nG1 X10 E1\n");
    let (vertices, triangles) = model(&back, &all);
    assert_eq!(vertices.len(), 20);
    let holds = volume(&vertices, &triangles);
    assert!((holds - 0.08 * (20.0 + 0.2 / 3.0)).abs() < 1e-4, "{holds}");
}

#[test]
fn colours_are_materials_and_what_is_left_out_is_not_there() {
    let path = path("G1 X30 E1\nG1 Y30 E1\nG1 X50 E1\n");
    let last = path.moves.len();
    let runs = [(last - 2, Some(0)), (1, None), (1, Some(1))];
    let (vertices, triangles) = model(&path, &runs);
    assert_eq!(vertices.len(), 20);
    volume(&vertices, &triangles);
    let of = |name: &str| {
        triangles
            .iter()
            .filter(|(_, material)| material == name)
            .count()
    };
    assert_eq!((of("material_1"), of("material_2")), (16, 16));
    // From a move on, the ones before are not there.
    let mut out = Vec::new();
    let few = write_obj(&mut out, &path, last - 1, &[(1, Some(0))], "a.mtl").unwrap();
    assert_eq!(few, 16);
    let mut out = Vec::new();
    write_mtl(&mut out, &[[255, 0, 51]]).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.contains("newmtl material_1\nKa 1 1 1\nKd 1 0 0.2\nKs 0 0 0\n"),
        "{text}"
    );
}
