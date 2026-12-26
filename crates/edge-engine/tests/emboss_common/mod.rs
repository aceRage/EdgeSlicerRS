//! What the tests of text on a surface share: parts to put it on, and
//! where it stands on them.
#![allow(dead_code)]

use std::path::Path;

use edge_engine::{
    Bed, Model, TextConfiguration, Transform,
    emboss::{self, TextFonts},
};
use edge_mesh::{Mesh, primitives::cuboid};
use edge_text::Font;

pub const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 200.0],
};

pub type V = [f64; 3];

pub fn nanum() -> Font {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../reference/EdgeSlicer/resources/fonts");
    Font::open(&dir.join("NanumGothic-Regular.ttf")).unwrap()
}

pub fn config(text: &str) -> TextConfiguration {
    TextConfiguration {
        text: text.into(),
        style_name: "NORMAL".into(),
        font_descriptor: "NanumGothic-Regular.ttf".into(),
        descriptor_type: edge_3mf::DescriptorType::FileName,
        face_name: Some("NanumGothic".into()),
        ..TextConfiguration::default()
    }
}

/// Every edge is a side of exactly two triangles, once each way.
pub fn closed(mesh: &Mesh) -> bool {
    let mut edges = std::collections::HashMap::new();
    for t in &mesh.triangles {
        for k in 0..3 {
            *edges.entry((t[k], t[(k + 1) % 3])).or_insert(0) += 1;
        }
    }
    !mesh.triangles.is_empty()
        && edges
            .iter()
            .all(|(&(a, b), &n)| n == 1 && edges.get(&(b, a)) == Some(&1))
}

/// A model of one mesh, stood on a plate.
pub fn model_of(dir: &Path, mesh: &Mesh) -> Model {
    let path = dir.join("part.stl");
    std::fs::write(&path, edge_mesh::stl::to_binary(mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    model.add_plate(Some(&BED)).unwrap();
    model
}

pub fn cube(min: [f32; 3], max: [f32; 3]) -> Mesh {
    Mesh::from_triangle_soup(cuboid(min, max))
}

/// A cylinder standing on Z, `n` sides.
pub fn cylinder(radius: f64, height: f64, n: usize) -> Mesh {
    let ring: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            [(radius * a.cos()) as f32, (radius * a.sin()) as f32]
        })
        .collect();
    edge_mesh::primitives::prism(&[(ring, Vec::new())], 0.0, height as f32).unwrap()
}

/// A UV sphere about the origin.
pub fn sphere(radius: f64, seg: usize) -> Mesh {
    let rings = seg / 2;
    let p = |i: usize, j: usize| -> [f32; 3] {
        let th = std::f64::consts::PI * i as f64 / rings as f64;
        let ph = std::f64::consts::TAU * (j % seg) as f64 / seg as f64;
        let (s, z) = (radius * th.sin(), -radius * th.cos());
        [(s * ph.cos()) as f32, (s * ph.sin()) as f32, z as f32]
    };
    let mut soup = Vec::new();
    for i in 0..rings {
        for j in 0..seg {
            let (a, b, c, d) = (p(i, j), p(i, j + 1), p(i + 1, j + 1), p(i + 1, j));
            if i > 0 {
                soup.push([a, b, c]);
            }
            if i + 1 < rings {
                soup.push([a, c, d]);
            }
        }
    }
    Mesh::from_triangle_soup(soup)
}

pub struct Placed {
    pub model: Model,
    pub object: u64,
    pub copy: u64,
    /// The object in the scene.
    pub scene: Transform,
}

pub fn placed(dir: &Path, mesh: &Mesh) -> Placed {
    let model = model_of(dir, mesh);
    let object = model.objects()[0].id();
    let copy = model.objects()[0].copies()[0].id();
    let (scene, _) = model.in_scene(Some(&BED), copy).unwrap();
    Placed {
        model,
        object,
        copy,
        scene,
    }
}

impl Placed {
    /// A point given in the mesh's own coordinates, in the scene.
    pub fn at(&self, p: V) -> V {
        let part = self.model.objects()[0].shape().parts()[0].transform;
        part.then(&self.scene).apply(p)
    }

    /// The frame of a text at `point` facing `normal`, both in the mesh's
    /// coordinates, and its surface.
    pub fn frame(&mut self, point: V, normal: V) -> (Transform, emboss::Surface) {
        let part = self.model.objects()[0].shape().parts()[0].transform;
        let world = part.then(&self.scene);
        let tip = world.apply(std::array::from_fn(|i| point[i] + normal[i]));
        let at = world.apply(point);
        let normal = std::array::from_fn(|i| tip[i] - at[i]);
        let frame = self
            .model
            .emboss_frame_on(Some(&BED), self.copy, (at, normal), None, None)
            .unwrap();
        let surface = self
            .model
            .text_surface(self.object, None, &frame)
            .unwrap()
            .unwrap();
        (frame, surface)
    }

    /// A mesh in the text's frame, in the mesh's own coordinates.
    pub fn in_part(&self, frame: &Transform, mesh: &Mesh) -> Vec<V> {
        let part = self.model.objects()[0].shape().parts()[0].transform;
        let back = part.inverse().unwrap();
        let to = frame.then(&back);
        mesh.vertices
            .iter()
            .map(|v| to.apply(v.map(f64::from)))
            .collect()
    }
}

pub fn fonts(font: &Font) -> TextFonts<'_> {
    TextFonts {
        font,
        fallback: None,
        drawings: None,
    }
}

/// How much a closed mesh holds.
pub fn volume(mesh: &Mesh) -> f64 {
    let six: f64 = (0..mesh.triangles.len())
        .map(|t| {
            let [a, b, c] = mesh.triangle(t).map(|p| p.map(f64::from));
            a[0] * (b[1] * c[2] - b[2] * c[1])
                + a[1] * (b[2] * c[0] - b[0] * c[2])
                + a[2] * (b[0] * c[1] - b[1] * c[0])
        })
        .sum();
    six / 6.0
}
