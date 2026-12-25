//! "Unwrap (LSCM)": where a layer is painted, laid flat for the pane that
//! shows it, and what is done to its pieces there (GUI/UVEditorCanvas.cpp;
//! GLGizmoTextureDisplacement.cpp `run_uv_command`, `on_island_edited`,
//! `on_uv_vertex_edited`, `toggle_seam_at`, `mark_seam_path`).

use std::collections::{BinaryHeap, HashMap};
use std::sync::{Arc, Mutex};

use edge_engine::textured::Texturing;
use edge_engine::textured::unwrapped::{self as flat, Flat, How, Island};
use edge_engine::{Mesh, Model, Transform};

use super::*;
use crate::api::lock;

/// The layers laid flat last, by the part and slot and their words.
#[derive(Default)]
pub(in crate::api) struct Known(Mutex<Vec<(String, Arc<Flat>)>>);

/// How many are kept.
const KEPT: usize = 4;
/// "Seam angle" (`UVEditorCanvas.cpp`), degrees.
pub(super) const ANGLES: [f64; 2] = [5.0, 90.0];

/// The edits here, that need the layer laid flat or are of its seams.
pub(super) const EDITS: [&str; 12] = [
    "unwrap",
    "connect",
    "islands",
    "corners",
    "average",
    "join",
    "unjoin",
    "cut",
    "seam",
    "seam_path",
    "clear_seams",
    "clear_moves",
];

/// What the panel and the pane are told of a layer's unwrap, but for what
/// takes laying it flat.
pub(super) fn state(
    says: &Map<String, Value>,
    (mesh, on): (&Mesh, &Transform),
    work: &Texturing,
    slot: u8,
) -> Value {
    let word = work.flat_word(slot);
    let laid = flat::laid(says);
    let islands = flat::islands(says);
    let seams = flat::seams(says);
    let lines: Vec<[[f64; 3]; 2]> = (seams.iter())
        .filter_map(|[a, b]| {
            let at = |v: &u32| Some(on.apply(mesh.vertices.get(*v as usize)?.map(f64::from)));
            Some([at(a)?, at(b)?])
        })
        .collect();
    json!({
        "angle": flat::seam_angle(says),
        "connect": flat::connected(says),
        "laid": laid,
        // Whether its pieces are those there are now. A project of the
        // reference's does not say: the pane finds out.
        "current": laid && flat::laid_for(says).is_none_or(|made| Some(made) == word.as_deref()),
        "drawn": work.drawn_word(slot),
        "islands": islands.iter().map(row).collect::<Vec<_>>(),
        "groups": flat::groups(says, islands.len()),
        "seams": lines,
        "moved": flat::moved(says),
    })
}

fn row(own: &Island) -> [f64; 4] {
    [own.shift[0], own.shift[1], own.turn_deg, own.scale]
}

fn stale() -> String {
    tr(
        "Out of date - the paint, the seams or the seam angle changed since this unwrap was made. Press to unwrap again.",
    )
}

impl Session {
    /// A layer laid flat, as it is kept or made now; `mesh_cancel` calls it
    /// off.
    fn flat_of(&self, work: &Texturing, own: (u64, u64, u8)) -> Result<Arc<Flat>, String> {
        let none = || tr("Paint the area on the model, then press Unwrap");
        let word = work.drawn_word(own.2).ok_or("the layer is gone")?;
        let key = format!("{}:{}:{}:{word}", own.0, own.1, own.2);
        if let Some((_, known)) = lock(&self.flats.0).iter().find(|(own, _)| *own == key) {
            return Ok(known.clone());
        }
        let (id, cancel, _) = self.mesh_start();
        let made = work.flat(own.2, &|| cancel.load(Ordering::Relaxed));
        self.mesh_ended(id, &cancel)?;
        let made = Arc::new(made.map_err(|_| "stopped")?.ok_or_else(none)?);
        let mut kept = lock(&self.flats.0);
        kept.truncate(KEPT - 1);
        kept.insert(0, (key, made.clone()));
        Ok(made)
    }

    /// A layer (`object`, `part`, `slot`) laid flat, for the pane. Numbers
    /// of four bytes, the least first: how many corners, triangles and
    /// pieces there are, how the pieces come to lie (0 as they were laid, 1
    /// by themselves, 2 by themselves as they are others than were laid),
    /// the length of the word; the word; then of each corner its place in
    /// mm, its piece and its place on the object; of each triangle its
    /// corners; of each piece its middle, how much it is stretched, and
    /// where it lies (moved by, turned by, sized by).
    pub(super) fn texture_unwrap(&self, args: &Value) -> Result<Vec<u8>, String> {
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no model")?;
        let (object, part) = (whole(args, "object")?, whole(args, "part")?);
        let slot = u8::try_from(whole(args, "slot")?).map_err(|_| "there is no such layer")?;
        let on = shape_of(&file.model, object, part)?.1;
        let work = file.model.texturing(object, part).map_err(fail)?;
        let own = self.textures_of(args)?;
        let layer = own.layers.iter().find(|layer| layer.slot() == Some(slot));
        let says = &layer.ok_or("the layer is gone")?.says;
        let flat = self.flat_of(&work, (object, part, slot))?;
        let (islands, how) = flat.settle(says);
        let word = work.drawn_word(slot).unwrap_or_default();

        let mut out = Vec::new();
        let mut whole = |number: u32| out.extend(number.to_le_bytes());
        whole(flat.places().len() as u32);
        whole(flat.triangles().len() as u32);
        whole(flat.pieces() as u32);
        whole(match how {
            How::Kept => 0,
            How::Anew => 1,
            How::Changed => 2,
        });
        whole(word.len() as u32);
        out.extend(word.as_bytes());
        // Each number where one of four bytes can be.
        out.resize(out.len().next_multiple_of(4), 0);
        let mut real = |numbers: &[f64]| {
            for number in numbers {
                out.extend((*number as f32).to_le_bytes());
            }
        };
        flat.places().iter().for_each(|at| real(at));
        flat.corners().iter().for_each(|at| real(&on.apply(*at)));
        flat.centres().iter().for_each(|at| real(at));
        real(&flat.stretch());
        islands.iter().for_each(|own| real(&row(own)));
        for piece in flat.piece() {
            out.extend(piece.to_le_bytes());
        }
        for v in flat.triangles().iter().flatten() {
            out.extend(v.to_le_bytes());
        }
        Ok(out)
    }

    /// One of [`EDITS`] on the layer `at`, and the step's name:
    ///
    /// - `unwrap`: its pieces as they are now, laid out anew ("Unwrap");
    /// - `connect`, `on` ("Connect islands"): on lays the net at once;
    /// - `islands`, `islands`: where all lie (moved, turned, sized by hand);
    /// - `corners`, `corners` ([number, x, y] each);
    /// - `average`, and `join`, `unjoin`, `cut` with `island`;
    /// - `seam`, `edge`: marks an edge of the mesh or takes the mark off;
    /// - `seam_path`, `from`, `to`: marks the shortest way between corners;
    /// - `clear_seams`, `clear_moves`.
    pub(super) fn unwrap_edit(
        &self,
        op: &str,
        args: &Value,
        own: &mut Textures,
        at: usize,
        (model, object, part): (&Model, u64, u64),
    ) -> Result<&'static str, String> {
        let slot = own.layers[at].slot().ok_or("the layer is gone")?;
        let says = &mut own.layers[at].says;
        let work = model.texturing(object, part).map_err(fail)?;
        let laid = |says: &Map<String, Value>| {
            if !flat::laid(says) {
                return Err(tr(
                    "Press Unwrap first - there are no islands to work on yet.",
                ));
            }
            let made = self.flat_of(&work, (object, part, slot))?;
            match made.settle(says) {
                (islands, How::Kept) => Ok((made, islands)),
                _ => Err(stale()),
            }
        };
        // The piece chosen in the pane.
        let island = |many: usize| {
            let chosen = args.get("island").and_then(Value::as_u64);
            chosen
                .and_then(|own| usize::try_from(own).ok())
                .filter(|own| *own < many)
                .ok_or_else(|| tr("Select an island in the UV editor first."))
        };
        let step = match op {
            "unwrap" => {
                let made = self.flat_of(&work, (object, part, slot))?;
                says.insert("island_groups".into(), json!([]));
                made.keep(says, &made.fresh(flat::connected(says)));
                "Unwrap"
            }
            "connect" => {
                let on = args.get("on").and_then(Value::as_bool).unwrap_or(true);
                if on && let Ok((made, _)) = laid(says) {
                    made.keep(says, &made.fresh(true));
                }
                says.insert("auto_connect_islands".into(), json!(on));
                "Connect islands"
            }
            "islands" => {
                let (made, _) = laid(says)?;
                let given = Map::from_iter([(
                    "islands".to_owned(),
                    args.get("islands").cloned().unwrap_or_default(),
                )]);
                let mut islands = flat::islands(&given);
                if islands.len() != made.pieces() {
                    return Err("the islands are not those there are".into());
                }
                for own in &mut islands {
                    own.scale = own.scale.clamp(0.001, 1000.0);
                }
                made.keep(says, &islands);
                "Move texture island"
            }
            "corners" => {
                let (made, islands) = laid(says)?;
                let many = made.places().len();
                let to: Vec<(u32, [f64; 2])> = (args.get("corners").and_then(Value::as_array))
                    .into_iter()
                    .flatten()
                    .filter_map(|own| {
                        let number = |k: usize| own.get(k)?.as_f64().filter(|n| n.is_finite());
                        Some((number(0)? as u32, [number(1)?, number(2)?]))
                    })
                    .filter(|(corner, _)| (*corner as usize) < many)
                    .collect();
                made.move_corners(says, &to);
                made.keep(says, &islands);
                "Edit texture UV"
            }
            "average" => {
                let (made, mut islands) = laid(says)?;
                let sum: f64 = islands.iter().map(|own| own.scale).sum();
                let mean = sum / islands.len().max(1) as f64;
                islands.iter_mut().for_each(|own| own.scale = mean);
                made.keep(says, &islands);
                "Average island scale"
            }
            "join" => {
                let (made, mut islands) = laid(says)?;
                let own = island(islands.len())?;
                let (to, lies) = (made.join(&islands, own))
                    .ok_or_else(|| tr("This island has no neighbour it shares an edge with."))?;
                islands[own] = lies;
                made.keep(says, &islands);
                // From here on they are moved together (`join_island_groups`).
                let mut groups = flat::groups(says, islands.len());
                let (a, b) = (groups[own], groups[to]);
                for group in &mut groups {
                    if *group == a || *group == b {
                        *group = a.min(b);
                    }
                }
                says.insert("island_groups".into(), json!(groups));
                "Join texture island"
            }
            "unjoin" => {
                let (made, mut islands) = laid(says)?;
                let own = island(islands.len())?;
                islands[own] = Island::default();
                made.keep(says, &islands);
                let mut groups = flat::groups(says, islands.len());
                // Alone, under a number no other has. Those that went by its
                // own go by the first of them.
                let rest = (0..groups.len()).find(|k| *k != own && groups[*k] == own);
                for group in groups.iter_mut().filter(|group| **group == own) {
                    *group = rest.unwrap_or(own);
                }
                groups[own] = own;
                says.insert("island_groups".into(), json!(groups));
                "Unjoin texture island"
            }
            "cut" => {
                let (made, islands) = laid(says)?;
                let own = island(islands.len())?;
                let seams = made.cut(own).ok_or(
                    "This island cannot be cut in two: no edge of the model runs across its middle.",
                )?;
                flat::mark(says, &seams);
                // The corners have other numbers once it is cut.
                flat::clear_moves(says);
                let mut model = model.clone();
                let mut cut = Textures::clone(own_textures(&model, object, part)?.as_ref());
                cut.layers[at].says = says.clone();
                model.set_textures(None, object, part, cut).map_err(fail)?;
                let work = model.texturing(object, part).map_err(fail)?;
                let after = self.flat_of(&work, (object, part, slot))?;
                let (lie, from) = after.laid_as(&made, &islands);
                let groups = flat::groups(says, islands.len());
                after.keep(says, &lie);
                // The halves go by themselves, the others as they went.
                let of = |k: usize| match from[k] == own {
                    true => k,
                    false => (0..from.len())
                        .find(|j| from[*j] != own && groups[from[*j]] == groups[from[k]])
                        .unwrap_or(k),
                };
                let groups: Vec<usize> = (0..from.len()).map(of).collect();
                says.insert("island_groups".into(), json!(groups));
                "Cut texture island"
            }
            "seam" => {
                let given = Map::from_iter([(
                    "lscm_seam_edges".to_owned(),
                    args.get("edge").cloned().unwrap_or_default(),
                )]);
                let edge = *flat::seams(&given).first().ok_or("edge was not given")?;
                let mut seams = flat::seams(says);
                match seams.iter().position(|own| *own == edge) {
                    Some(k) => drop(seams.remove(k)),
                    None => seams.push(edge),
                }
                flat::mark(says, &seams);
                "Mark texture seam"
            }
            "seam_path" => {
                let (mesh, _) = shape_of(model, object, part)?;
                let ends = [whole(args, "from")?, whole(args, "to")?];
                let ends = ends.map(|v| u32::try_from(v).unwrap_or(u32::MAX));
                let way = shortest(mesh, ends).ok_or("no edges lead from one to the other")?;
                let mut seams = flat::seams(says);
                for edge in way {
                    if !seams.contains(&edge) {
                        seams.push(edge);
                    }
                }
                flat::mark(says, &seams);
                "Mark texture seam path"
            }
            "clear_seams" => {
                flat::mark(says, &[]);
                "Clear texture seams"
            }
            "clear_moves" => {
                flat::clear_moves(says);
                "Clear texture UV edits"
            }
            other => return Err(format!("there is no texture edit {other}")),
        };
        Ok(step)
    }
}

/// A part's mesh, and how it stands on its object.
fn shape_of(model: &Model, object: u64, part: u64) -> Result<(&Mesh, Transform), String> {
    let object = model.objects().iter().find(|own| own.id() == object);
    let shape = object.ok_or("the object is gone")?.shape();
    (shape.parts().iter().zip(shape.part_ids()))
        .find(|(_, id)| **id == part)
        .map(|(part, _)| (&*part.mesh, part.transform))
        .ok_or_else(|| "the part is gone".into())
}

fn own_textures(model: &Model, object: u64, part: u64) -> Result<Arc<Textures>, String> {
    let own = model.textures(object, part).map_err(fail)?;
    own.ok_or_else(|| "the layer is gone".into())
}

/// The shortest way along the mesh's edges between two of its corners, as
/// edges (`mark_seam_path`). Corners at one place are one here.
fn shortest(mesh: &Mesh, [from, to]: [u32; 2]) -> Option<Vec<[u32; 2]>> {
    #[derive(PartialEq)]
    struct Reach(f64, u32);
    impl Eq for Reach {}
    impl Ord for Reach {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
        }
    }
    impl PartialOrd for Reach {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    let mut first = HashMap::new();
    let one: Vec<u32> = (mesh.vertices.iter().enumerate())
        .map(|(v, at)| {
            *first
                .entry(at.map(|c| (c + 0.0).to_bits()))
                .or_insert(v as u32)
        })
        .collect();
    let (from, to) = (*one.get(from as usize)?, *one.get(to as usize)?);
    let mut beside: HashMap<u32, Vec<u32>> = HashMap::new();
    for t in &mesh.triangles {
        let t = t.map(|v| one[v as usize]);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            beside.entry(a).or_default().push(b);
            beside.entry(b).or_default().push(a);
        }
    }
    let long = |a: u32, b: u32| {
        let (a, b) = (mesh.vertices[a as usize], mesh.vertices[b as usize]);
        let by = |k: usize| f64::from(a[k] - b[k]);
        by(0).hypot(by(1)).hypot(by(2))
    };
    let mut far: HashMap<u32, (f64, u32)> = HashMap::from([(from, (0.0, from))]);
    let mut next = BinaryHeap::from([Reach(0.0, from)]);
    while let Some(Reach(gone, v)) = next.pop() {
        if v == to {
            break;
        }
        if gone > far[&v].0 {
            continue;
        }
        for on in beside.get(&v).into_iter().flatten() {
            let there = gone + long(v, *on);
            if far.get(on).is_none_or(|(least, _)| there < *least) {
                far.insert(*on, (there, v));
                next.push(Reach(there, *on));
            }
        }
    }
    let (mut way, mut v) = (Vec::new(), to);
    while v != from {
        let (_, back) = *far.get(&v)?;
        way.push([v.min(back), v.max(back)]);
        v = back;
    }
    Some(way)
}
