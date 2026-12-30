//! Painting by a rule instead of a brush, for an agent's test copy
//! (`crate::mcp`; PaintingTools.cpp): every facet, a band of heights, those
//! that look a way, or those painted already; and what is painted where.
//! With the gizmos' own selectors and one step of the undo history.

use std::sync::Arc;

use edge_engine::PaintKind;
use edge_engine::selector::{Affine, Cursor, Shape as Brush, code};
use serde_json::{Value, json};

use super::{Painted, affine_of, kind_of, numbers, push_step, whole};
use crate::api::{File, Session, lock, needed};

/// The most facets one call goes through.
const MOST: usize = 300_000;

/// The part's triangle's corners in the world.
fn corners(part: &Painted, world: &Affine, at: usize) -> [[f64; 3]; 3] {
    (part.mesh.triangle(at)).map(|p| world.apply64(p.map(f64::from)))
}

/// Twice its area along its normal.
fn across([a, b, c]: [[f64; 3]; 3]) -> [f64; 3] {
    let u: [f64; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [f64; 3] = std::array::from_fn(|i| c[i] - a[i]);
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn length(v: [f64; 3]) -> f64 {
    v.iter().map(|c| c * c).sum::<f64>().sqrt()
}

/// For each state on a part how many facets or pieces of them have it,
/// their area and between which heights they are.
fn states(part: &Painted, world: &Affine) -> Vec<Value> {
    let mut found: std::collections::BTreeMap<u8, (usize, f64, f64, f64)> = Default::default();
    let mut leaves = Vec::new();
    for at in 0..part.mesh.triangles.len() {
        leaves.clear();
        part.selector.leaves(at, &mut leaves);
        for (piece, state, _) in &leaves {
            let piece = piece.map(|p| world.apply64(p.map(f64::from)));
            let entry = found
                .entry(*state)
                .or_insert((0, 0.0, f64::INFINITY, f64::NEG_INFINITY));
            entry.0 += 1;
            entry.1 += length(across(piece)) / 2.0;
            for corner in piece {
                entry.2 = entry.2.min(corner[2]);
                entry.3 = entry.3.max(corner[2]);
            }
        }
    }
    (found.into_iter())
        .map(|(state, (count, area, low, high))| {
            json!({ "state": state, "triangle_count": count, "area": area, "z_min": low, "z_max": high })
        })
        .collect()
}

impl Session {
    /// What an object is painted with (`copy`, its `matrix` in the scene;
    /// `kind`): for each printed part its id, how many facets it has and
    /// its [`states`].
    pub fn paint_states(&self, args: &Value) -> Result<Vec<Value>, String> {
        let (_, parts, matrix) = self.paint_parts(args)?;
        Ok((parts.iter())
            .map(|part| {
                json!({
                    "part": part.id,
                    "facet_count": part.mesh.triangles.len(),
                    "states": states(part, &matrix.after(&part.transform)),
                })
            })
            .collect())
    }

    fn paint_parts(&self, args: &Value) -> Result<(PaintKind, Vec<Painted>, Affine), String> {
        let stage = self.stage_of(args)?;
        let kind = kind_of(needed(args, "kind")?)?;
        let copy = whole(args, "copy")?;
        let file = stage.file.as_ref().ok_or("the project has no objects")?;
        let object = (file.model.objects().iter())
            .find(|object| object.copies().iter().any(|held| held.id() == copy))
            .ok_or_else(|| format!("there is no copy {copy}"))?;
        let matrix = affine_of(args.get("matrix"), "matrix")?;
        Ok((
            kind,
            self.painted_parts(&file.model, object, kind, 127),
            matrix,
        ))
    }

    /// Paints by the rule `select` in `state`: `all`; `height_band`
    /// (`z_min`, `z_max` in the scene, `split`); `normal_direction`
    /// (`direction`, `max_angle` in degrees); `painted_with` (`from`).
    /// Only the part `part` (its id) when it is given. One step named
    /// `name`; false when nothing changed.
    pub fn paint_by_rule(&self, args: &Value) -> Result<bool, String> {
        let (kind, mut parts, matrix) = self.paint_parts(args)?;
        let state = u8::try_from(whole(args, "state")?).map_err(|_| "state is too high")?;
        let copy = whole(args, "copy")?;
        let only = args.get("part").and_then(Value::as_u64);
        let number = |key: &str| args.get(key).and_then(Value::as_f64);
        let chosen = |part: &Painted| only.is_none_or(|only| part.id == only);
        let facets: usize = (parts.iter().filter(|part| chosen(part)))
            .map(|part| part.mesh.triangles.len())
            .sum();
        if facets > MOST {
            return Err(format!(
                "too_many_facets: {facets} facets, {MOST} at the most"
            ));
        }
        let select = needed(args, "select")?;
        for part in parts.iter_mut().filter(|part| chosen(part)) {
            let world = matrix.after(&part.transform);
            let count = part.mesh.triangles.len();
            match select {
                "all" => (0..count).for_each(|at| part.selector.set_facet(at, state)),
                "normal_direction" => {
                    let towards = numbers::<3>(args.get("direction"), "direction")?;
                    let least = number("max_angle").unwrap_or(45.0).to_radians().cos();
                    let far = length(towards);
                    if far < 1e-9 {
                        return Err("direction has no length".into());
                    }
                    for at in 0..count {
                        let normal = across(corners(part, &world, at));
                        // A part placed mirrored turns its facets over.
                        let turned = if part.mirrored { -1.0 } else { 1.0 };
                        let along: f64 = (0..3).map(|i| normal[i] * towards[i] * turned).sum();
                        if along >= (least - 1e-9) * far * length(normal) && length(normal) > 0.0 {
                            part.selector.set_facet(at, state);
                        }
                    }
                }
                "painted_with" => {
                    let from =
                        u8::try_from(whole(args, "from")?).map_err(|_| "from is too high")?;
                    let mut codes = part.selector.serialize();
                    if from == 0 {
                        // One without paint has no code.
                        let painted: std::collections::BTreeSet<u32> =
                            codes.iter().map(|(at, _)| *at).collect();
                        let bare = (0..count as u32).filter(|at| !painted.contains(at));
                        let whole = code::write(&[code::Node::Leaf(0)]);
                        codes.extend(bare.map(|at| (at, whole.clone())));
                    }
                    for (_, text) in &mut codes {
                        let mut nodes = code::parse(text).ok_or("the paint could not be read")?;
                        for node in &mut nodes {
                            if *node == code::Node::Leaf(from) {
                                *node = code::Node::Leaf(state);
                            }
                        }
                        *text = code::write(&nodes);
                    }
                    let codes = codes.iter().map(|(at, code)| (*at, code.as_str()));
                    part.selector.load_all(codes, 127);
                }
                "height_band" => {
                    let low = number("z_min").unwrap_or(-1e6);
                    let high = number("z_max").unwrap_or(1e6);
                    if args.get("split").and_then(Value::as_bool) == Some(false) {
                        for at in 0..count {
                            let inside = corners(part, &world, at)
                                .iter()
                                .all(|corner| (low - 1e-4..=high + 1e-4).contains(&corner[2]));
                            if inside {
                                part.selector.set_facet(at, state);
                            }
                        }
                        continue;
                    }
                    let source = (world.inverse()).map_or([0.0; 3], |back| {
                        back.apply64([0.0, 0.0, 1e4]).map(|c| c as f32)
                    });
                    let band = Brush::HeightRange {
                        z: low as f32,
                        height: (high - low) as f32,
                    };
                    let cursor = Cursor::new(band, [0.0; 3], [0.0; 3], source, 1.0, world, None);
                    // A band is looked for in every facet, not from the
                    // first on.
                    part.selector
                        .select_patch(0, cursor, state, &world, true, 0.0, false);
                }
                other => return Err(format!("select cannot be {other}")),
            }
        }
        let codes: Vec<(u64, Vec<(u32, String)>)> = (parts.iter())
            .map(|part| (part.id, part.selector.serialize()))
            .collect();
        let stage = self.stage_of(args)?;
        let file = stage.file.as_ref().ok_or("the project has no objects")?;
        let object = (file.model.objects().iter())
            .find(|object| object.copies().iter().any(|held| held.id() == copy))
            .ok_or("the object painted is gone")?
            .id();
        let mut model = file.model.clone();
        let changed = model
            .set_paint(stage.bed().as_ref(), object, kind, &codes)
            .map_err(|error| error.to_string())?;
        if changed {
            let next = Arc::new(File::of(model));
            let mut session = lock(&self.state);
            let at = (session.index_of(stage.id))
                .ok_or_else(|| format!("there is no project {}", stage.id))?;
            let project = &mut session.projects[at];
            let before = project.file.replace(next);
            push_step(project, needed(args, "name")?, before, None);
        }
        Ok(changed)
    }
}
