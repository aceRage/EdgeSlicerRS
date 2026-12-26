//! "Show Surface Collision" (GUI/SurfaceCollisionView.cpp): where the
//! surfaces of the parts in Prepare touch or cross.

use std::sync::Arc;

use edge_engine::raycast::Tree;
use edge_engine::touching::{self, Solid};
use edge_engine::{Mesh, PartKind, Transform};
use serde_json::Value;

use super::Session;

/// This module's calls that answer in bytes.
pub(super) const BYTES: &[&str] = &["surface_collisions"];

/// The first four bytes of where surfaces meet.
pub const MAGIC: &[u8; 4] = b"EDGT";

/// How far what lies on a face is drawn over it, in mm.
const OVER: f64 = 0.015;

/// The trees of the meshes last asked about, each held so that its place in
/// memory stays its own.
pub(super) type Store = Vec<(Arc<Mesh>, Arc<Tree>)>;

impl Session {
    /// `surface_collisions {project}`: where the printed parts of the
    /// project's copies touch and cross, in the scene's coordinates. All
    /// numbers little-endian:
    ///
    /// | at | size | what |
    /// | --- | --- | --- |
    /// | 0 | 4 | the letters `EDGT` |
    /// | 4 | 12 | `u32` how many numbers follow of each kind |
    /// | 16 | | `f32` lines where they touch, both ends of each: x, y, z, x, y, z |
    /// | | | `f32` lines where they cross, the same |
    /// | | | `f32` triangles of faces that lie on one another, just over both |
    fn surface_collisions(&self, args: &Value) -> Result<Vec<u8>, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let settle = Transform::translation(self.settle(&stage));
        let mut held: Vec<(Arc<Tree>, Transform)> = Vec::new();
        let mut trees = Store::new();
        let before = std::mem::take(&mut *self.touching.lock().unwrap());
        for object in (stage.file.iter()).flat_map(|file| file.model.objects()) {
            for part in object
                .shape()
                .parts()
                .iter()
                .filter(|part| part.kind == PartKind::Normal)
            {
                let same = |own: &&(Arc<Mesh>, Arc<Tree>)| Arc::ptr_eq(&own.0, &part.mesh);
                let tree = match trees.iter().find(same).or_else(|| before.iter().find(same)) {
                    Some((_, tree)) => tree.clone(),
                    None => Arc::new(Tree::new(&part.mesh)),
                };
                if !trees.iter().any(|own| same(&own)) {
                    trees.push((part.mesh.clone(), tree.clone()));
                }
                for copy in object.copies() {
                    let model = stage.file.as_ref().map(|file| &file.model);
                    let place = model.and_then(|model| model.in_scene(bed.as_ref(), copy.id()));
                    if let Some((place, _)) = place {
                        held.push((tree.clone(), part.transform.then(&place).then(&settle)));
                    }
                }
            }
        }
        *self.touching.lock().unwrap() = trees;
        let solids: Vec<Solid> = (held.iter())
            .map(|(tree, placed)| Solid {
                tree,
                placed: *placed,
            })
            .collect();
        Ok(bytes(&touching::touching(&solids)))
    }

    pub(super) fn touching_bytes(&self, name: &str, args: &Value) -> Result<Vec<u8>, String> {
        match name {
            "surface_collisions" => self.surface_collisions(args),
            other => Err(format!("there is no call named {other}")),
        }
    }
}

fn bytes(found: &touching::Touching) -> Vec<u8> {
    let mut kinds: [Vec<f32>; 3] = Default::default();
    let mut put = |kind: usize, point: [f64; 3]| {
        kinds[kind].extend(point.map(|at| at as f32));
    };
    for line in &found.lines {
        for (at, crossing) in line.crossing.iter().enumerate() {
            let kind = usize::from(*crossing);
            put(kind, line.points[at]);
            put(kind, line.points[(at + 1) % line.points.len()]);
        }
    }
    for patch in &found.patches {
        for side in [OVER, -OVER] {
            let over = |point: [f64; 3]| -> [f64; 3] {
                std::array::from_fn(|axis| point[axis] + side * patch.normal[axis])
            };
            for pair in patch.corners.windows(2).skip(1) {
                [patch.corners[0], pair[0], pair[1]]
                    .into_iter()
                    .for_each(|corner| put(2, over(corner)));
            }
        }
    }
    let mut out = MAGIC.to_vec();
    for kind in &kinds {
        out.extend((kind.len() as u32).to_le_bytes());
    }
    for number in kinds.iter().flatten() {
        out.extend(number.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use serde_json::json;

    use super::*;

    #[test]
    fn parts_that_lie_on_each_other_are_told() {
        let session = Arc::new(Session::new(None));
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/tests/data/support_corpus/twopart_groups.3mf");
        let project = session
            .call("project_open", &json!({ "path": path }))
            .unwrap()["id"]
            .clone();
        let args = json!({ "project": project });
        let answer = session.call_bytes("surface_collisions", &args).unwrap();
        assert_eq!(&answer[..4], MAGIC);
        let word = |at: usize| u32::from_le_bytes(answer[at..at + 4].try_into().unwrap()) as usize;
        let counts = [4, 8, 12].map(word);
        assert_eq!(answer.len(), 16 + 4 * counts.iter().sum::<usize>());
        assert!(counts[0] % 6 == 0 && counts[1] % 6 == 0 && counts[2] % 9 == 0);
        assert!(counts.iter().sum::<usize>() > 0, "{counts:?}");
        // The trees are kept for the next time.
        assert!(!session.touching.lock().unwrap().is_empty());
        assert_eq!(
            session.call_bytes("surface_collisions", &args).unwrap(),
            answer
        );
    }
}
