//! Texture on a part: the layers it has, where each is painted, and the
//! bake that makes relief of them (TextureDisplacement.cpp,
//! GLGizmoTextureDisplacement.cpp, Jobs/TextureDisplacementBakeJob.cpp;
//! `edge_texture` does the geometry).
//!
//! The slice knows nothing of layers: until they are baked they change
//! nothing that is printed, as in the reference.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use edge_3mf::{MeshStat, PaintKind, Part, PartKind, TextureLayer, Textures};
use edge_mesh::{
    Mesh, Transform,
    raycast::Tree,
    selector::{Affine, code},
};
use edge_texture::{Fineness, Laid, Layer, Projection};
use serde_json::{Map, Value, json};

use super::{Bed, Model, refused};
use crate::Failure;

pub use edge_texture::{Blend, Cancelled, Image, Tiling, edge_for};

pub mod unwrapped;

/// The painted pieces of triangles, each with the triangle it is of.
type Pieces = Vec<([[f32; 3]; 3], u32)>;

/// "From view" (`TextureProjectionMethod::ViewProjected`).
pub const FROM_VIEW: u64 = 4;

/// How a layer is laid on, of those there are here
/// (`TextureProjectionMethod`: a model's own coordinates are not read).
fn projection_of(says: &Map<String, Value>) -> Option<Projection> {
    let number = says.get("projection_method").and_then(Value::as_u64);
    Some(match number.unwrap_or(0) {
        0 => Projection::Box,
        1 => Projection::Cylinder,
        2 => Projection::Sphere,
        unwrapped::UNWRAPPED => Projection::Unwrapped(None),
        FROM_VIEW => {
            let framed = says.get("view_project_projective") == Some(&Value::Bool(true));
            match numbers::<12>(says.get("view_project_matrix")).filter(|_| framed) {
                Some(m) => Projection::Window(std::array::from_fn(|row| {
                    std::array::from_fn(|k| m[4 * row + k])
                })),
                None => Projection::View {
                    right: numbers(says.get("view_project_right")).unwrap_or([1.0, 0.0, 0.0]),
                    up: numbers(says.get("view_project_up")).unwrap_or([0.0, 1.0, 0.0]),
                },
            }
        }
        _ => return None,
    })
}

fn numbers<const N: usize>(list: Option<&Value>) -> Option<[f64; N]> {
    let list = list?.as_array().filter(|list| list.len() == N)?;
    let mut out = [0.0; N];
    for (out, number) in out.iter_mut().zip(list) {
        *out = number.as_f64().filter(|n| n.is_finite())?;
    }
    Some(out)
}

/// A view an image is laid on from, in the scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub right: [f64; 3],
    pub up: [f64; 3],
    /// The projection frame, as [`Projection::Window`] has it.
    pub frame: Option<[[f64; 4]; 3]>,
}

impl View {
    /// The frame for places that are a part's own, which `world` takes to
    /// the scene.
    pub fn frame_in(&self, world: &Affine) -> Option<[[f64; 4]; 3]> {
        Some(self.frame?.map(|row| {
            let along = |of: [f64; 3]| row[0] * of[0] + row[1] * of[1] + row[2] * of[2];
            let column = |k: usize| along([world.m[0][k], world.m[1][k], world.m[2][k]]);
            [column(0), column(1), column(2), along(world.t) + row[3]]
        }))
    }

    /// Lays a layer on from here, on a part that `world` takes to the
    /// scene (`capture_view_projection`, `apply_projection_frame`). It is
    /// kept in the part's own coordinates, so that it stays on it.
    ///
    /// A view taken anew without a frame takes the place of a frame there
    /// was. In the reference it changes nothing then, until the frame is
    /// cleared.
    pub fn lay(&self, says: &mut Map<String, Value>, world: &Affine) {
        let back = world.inverse().unwrap_or(Affine::IDENTITY);
        let own = |way: [f64; 3], or: [f64; 3]| {
            let way: [f64; 3] =
                std::array::from_fn(|k| (0..3).map(|j| back.m[k][j] * way[j]).sum());
            let length = way.iter().map(|c| c * c).sum::<f64>().sqrt();
            json!(if length > 1e-9 {
                way.map(|c| c / length)
            } else {
                or
            })
        };
        let mut set = |key: &str, value: Value| says.insert(key.into(), value);
        set("projection_method", json!(FROM_VIEW));
        set("view_project_right", own(self.right, [1.0, 0.0, 0.0]));
        set("view_project_up", own(self.up, [0.0, 1.0, 0.0]));
        match self.frame_in(world) {
            Some(rows) => {
                set("view_project_projective", json!(true));
                set("view_project_matrix", json!(rows.concat()));
                // Nothing of the image goes on past the frame.
                set("tile_enabled", json!(false));
            }
            None => clear_frame(says),
        }
    }
}

/// Lets go of a layer's projection frame: it is laid on along the frame's
/// line of sight, sized, turned and repeated as it says ("Clear").
pub fn clear_frame(says: &mut Map<String, Value>) {
    if framed(says) {
        says.insert("tile_enabled".into(), json!(true));
    }
    says.insert("view_project_projective".into(), json!(false));
}

/// Whether a layer is placed by a projection frame.
pub fn framed(says: &Map<String, Value>) -> bool {
    matches!(projection_of(says), Some(Projection::Window(_)))
}

/// What a layer says of itself, as it is baked; none for one laid on in a
/// way there is not here. What is missing is as in a new one
/// (`texture_displacement_layers_from_json`).
pub fn layer_of(says: &Map<String, Value>) -> Option<Layer> {
    let plain = Layer::default();
    let number = |key: &str, or: f64| {
        (says.get(key).and_then(Value::as_f64))
            .filter(|n| n.is_finite())
            .unwrap_or(or)
    };
    let flag = |key: &str, or: bool| says.get(key).and_then(Value::as_bool).unwrap_or(or);
    let choice = |key: &str| says.get(key).and_then(Value::as_u64).unwrap_or(0);
    let offset = |k: usize| {
        (says.get("offset").and_then(|at| at.get(k)))
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    };
    Some(Layer {
        depth_mm: number("depth_mm", plain.depth_mm).clamp(-100.0, 100.0),
        tile_mm: number("tiling_scale", plain.tile_mm),
        turn_deg: number("rotation_deg", 0.0),
        offset: [offset(0), offset(1)],
        invert: flag("invert", false),
        level: number("midlevel", 0.0),
        smoothing: number("smoothing", 0.0),
        tiling: match (flag("tile_enabled", true), choice("tile_method")) {
            (false, _) => Tiling::Once,
            (true, 1) => Tiling::Mirror,
            (true, _) => Tiling::Repeat,
        },
        projection: projection_of(says)?,
        blend: match choice("blend_mode") {
            1 => Blend::Subtract,
            2 => Blend::Multiply,
            3 => Blend::Divide,
            4 => Blend::Replace,
            _ => Blend::Add,
        },
    })
}

/// A part to bake: it is held as it is now, so that this can go on beside
/// everything else.
pub struct Texturing {
    part: Part,
    /// How its first copy stands.
    placed: Transform,
}

/// What a bake made of a part.
pub struct Textured {
    mesh: Mesh,
    paint: Vec<(PaintKind, Vec<(u32, String)>)>,
    /// The slots of the layers that were baked: their paint is gone.
    pub baked: Vec<u8>,
    /// How many triangles it takes and how many it was kept to, when that
    /// is fewer.
    pub limited: Option<(usize, usize)>,
    /// Whether the pieces of an unwrap were laid out anew, as they are
    /// others than those that were laid by hand.
    pub relaid: bool,
}

impl Textured {
    pub fn mesh(&self) -> &Mesh {
        &self.mesh
    }
}

impl Texturing {
    /// `build_texture_displacement` of all layers that are painted, have an
    /// image and can be laid on here; none when there is no such layer.
    /// `far` is told how far it is, 0 to 1.
    pub fn bake(
        &self,
        far: &(dyn Fn(f64) + Sync),
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Textured>, Cancelled> {
        let mesh = &*self.part.mesh;
        let Some(textures) = self.part.textures() else {
            return Ok(None);
        };
        let mut ready: Vec<(u8, Layer, Image, Pieces)> = (textures.layers.iter())
            .filter_map(|layer| {
                let slot = layer.slot()?;
                let on = painted(&self.part, slot);
                let laid = layer_of(&layer.says).filter(|_| !on.is_empty())?;
                let image = Image::from_png(layer.image.as_deref()?).ok()?;
                Some((slot, laid, image, on))
            })
            .collect();
        let relaid = self.unwrap(&mut ready, stop)?;
        let layers: Vec<Laid> = (ready.iter())
            .map(|(_, layer, image, on)| Laid {
                layer,
                image,
                on: on.clone(),
            })
            .collect();
        let option = |key: &str| textures.options.get(key).and_then(Value::as_f64);
        let plain = Fineness::default();
        let fineness = Fineness {
            // 0 and below is what suits the part (`v2_refine_mm`,
            // `v2_max_triangles_k`).
            edge: option("v2_refine_mm").filter(|edge| *edge > 0.0),
            triangles: (option("v2_max_triangles_k").filter(|many| *many >= 0.0))
                .map_or(plain.triangles, |many| (many * 1000.0) as usize),
        };
        let slots: Vec<u8> = ready.iter().map(|(slot, ..)| *slot).collect();
        // What else is painted, to stay where it is.
        let others: Vec<Painted> = (PaintKind::ALL.into_iter())
            .filter(|kind| !matches!(kind, PaintKind::Texture(slot) if slots.contains(slot)))
            .filter_map(|kind| Painted::new(&self.part, kind))
            .collect();
        // What is painted at a place, all kinds as one number: those there
        // are, in the order they were found.
        let known = Mutex::new((Vec::<Vec<u8>>::new(), HashMap::<Vec<u8>, u32>::new()));
        let mark = |place: [f64; 3], triangle: u32| {
            let states: Vec<u8> = others.iter().map(|own| own.at(place, triangle)).collect();
            if states.iter().all(|state| *state == 0) {
                return 0;
            }
            let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
            let (list, numbers) = &mut *known;
            *numbers.entry(states).or_insert_with_key(|states| {
                list.push(states.clone());
                list.len() as u32
            })
        };
        let baked = edge_texture::bake(mesh, &self.placed, &layers, &mark, &fineness, far, stop)?;
        let Some(baked) = baked.filter(|baked| !baked.mesh.triangles.is_empty()) else {
            return Ok(None);
        };
        let (list, _) = known.into_inner().unwrap_or_else(PoisonError::into_inner);
        let paint = (others.iter().enumerate())
            .map(|(at, own)| {
                let codes = (baked.same.iter().zip(&baked.marks).enumerate())
                    .filter_map(|(t, (same, mark))| {
                        // One that is still what it was keeps its pieces.
                        let text = match same {
                            Some(was) => own.texts.get(was)?.clone(),
                            None => {
                                let states = list.get((*mark as usize).checked_sub(1)?)?;
                                let leaf = code::Node::Leaf(states[at]);
                                (states[at] != 0).then(|| code::write(&[leaf]))?
                            }
                        };
                        Some((t as u32, text))
                    })
                    .collect();
                (own.kind, codes)
            })
            .collect();
        Ok(Some(Textured {
            mesh: baked.mesh,
            paint,
            baked: slots,
            limited: baked.limited.map(|takes| (takes, fineness.triangles)),
            relaid,
        }))
    }
}

/// The pieces of a part's triangles a layer is painted on.
fn painted(part: &Part, slot: u8) -> Pieces {
    let mut out = Vec::new();
    for (triangle, text) in part.paint_codes(PaintKind::Texture(slot)) {
        if triangle as usize >= part.mesh.triangles.len() {
            continue;
        }
        let whole = part.mesh.triangle(triangle as usize);
        let pieces = code::pieces(&text, whole).unwrap_or_default();
        out.extend(
            (pieces.into_iter())
                .filter(|(_, state)| *state != 0)
                .map(|(piece, _)| (piece, triangle)),
        );
    }
    out
}

/// One kind of paint on a part, to be asked what is painted at a place.
pub(super) struct Painted {
    pub(super) kind: PaintKind,
    pub(super) texts: HashMap<u32, String>,
    /// What a triangle is painted with that is so all over.
    pub(super) whole: HashMap<u32, u8>,
    /// The pieces of the others, with their states.
    tree: Tree,
    states: Vec<u8>,
}

impl Painted {
    pub(super) fn new(part: &Part, kind: PaintKind) -> Option<Self> {
        let texts: HashMap<u32, String> = (part.paint_codes(kind).into_iter())
            .filter(|(triangle, _)| (*triangle as usize) < part.mesh.triangles.len())
            .collect();
        let (mut whole, mut soup, mut states) = (HashMap::new(), Mesh::default(), Vec::new());
        for (triangle, text) in &texts {
            let corners = part.mesh.triangle(*triangle as usize);
            let pieces = code::pieces(text, corners).unwrap_or_else(|| vec![(corners, 0)]);
            if let [(_, state)] = pieces[..] {
                whole.insert(*triangle, state);
                continue;
            }
            for (piece, state) in pieces {
                let first = soup.vertices.len() as u32;
                soup.vertices.extend(piece);
                soup.triangles.push([first, first + 1, first + 2]);
                states.push(state);
            }
        }
        (!texts.is_empty()).then(|| Self {
            kind,
            texts,
            whole,
            tree: Tree::new(&soup),
            states,
        })
    }

    pub(super) fn at(&self, place: [f64; 3], triangle: u32) -> u8 {
        if !self.texts.contains_key(&triangle) {
            return 0;
        }
        match self.whole.get(&triangle) {
            Some(state) => *state,
            None => (self.tree.closest(place)).map_or(0, |piece| self.states[piece]),
        }
    }
}

impl Model {
    /// The layers of texture a part has.
    pub fn textures(&self, object: u64, part: u64) -> Result<Option<Arc<Textures>>, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        Ok(self.objects[at].shape.parts[index].textures().cloned())
    }

    /// Which layers of a part are painted, by their slots.
    pub fn textured(&self, object: u64, part: u64) -> Result<Vec<u8>, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let part = &self.objects[at].shape.parts[index];
        Ok((0..PaintKind::TEXTURES as u8)
            .filter(|slot| part.has_paint(PaintKind::Texture(*slot)))
            .collect())
    }

    /// Gives a part other layers of texture. The paint of one that is gone
    /// goes with it (GLGizmoTextureDisplacement.cpp `remove_texture_layer`).
    pub fn set_textures(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        textures: Textures,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        if list[index].kind != PartKind::Normal {
            return Err(refused("only a part that is printed is painted"));
        }
        let left: Vec<u8> = (textures.layers.iter())
            .filter_map(TextureLayer::slot)
            .collect();
        let bare = textures.layers.is_empty() && textures.options.is_empty();
        let next = list[index].with_textures((!bare).then(|| Arc::new(textures)));
        list[index] = (0..PaintKind::TEXTURES as u8)
            .filter(|slot| !left.contains(slot))
            .map(PaintKind::Texture)
            .filter(|kind| next.has_paint(*kind))
            .collect::<Vec<_>>()
            .into_iter()
            .fold(next, |part, kind| part.with_paint(kind, &[]));
        self.settle(bed);
        let mut next = super::Shape::keeping(list, shape.ids.clone());
        // Nothing that is drawn or sliced has changed.
        Arc::get_mut(&mut next).expect("just made").look = shape.look.clone();
        self.objects[at].shape = next;
        Ok(())
    }

    /// A part as it is to be baked, standing as its object's first copy
    /// does.
    pub fn texturing(&self, object: u64, part: u64) -> Result<Texturing, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let object = &self.objects[at];
        let part = object.shape.parts[index].clone();
        let mut placed = part.transform;
        if let Some(copy) = object.copies.first() {
            placed = placed.then(&copy.transform());
        }
        Ok(Texturing { part, placed })
    }

    /// Whether a part is still what `work` was begun on: its mesh, its
    /// layers and its paint. Where it stands may have changed.
    pub fn still_textured_as(
        &self,
        object: u64,
        part: u64,
        work: &Texturing,
    ) -> Result<bool, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let (now, then) = (&self.objects[at].shape.parts[index], &work.part);
        Ok(Arc::ptr_eq(&now.mesh, &then.mesh)
            && now.textures() == then.textures()
            && now.painted_as(then))
    }

    /// Puts what a bake made in a part's place, with what was painted on
    /// it. The layers stay, to be painted with again; a text or a drawing
    /// is a plain part from here on, as it no longer has that shape.
    pub fn set_textured(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        made: Textured,
    ) -> Result<(), Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let mut list = shape.parts.clone();
        let old = &list[index];
        let kept =
            (old.kept.as_deref().cloned().unwrap_or_default()).with_new_mesh(MeshStat::default());
        let next = Part {
            mesh: Arc::new(made.mesh),
            paint: None,
            seam: None,
            text: None,
            svg: None,
            kept: Some(Arc::new(kept)),
            ..old.clone()
        };
        list[index] =
            (made.paint.iter()).fold(next, |part, (kind, codes)| part.with_paint(*kind, codes));
        self.settle(bed);
        self.reshape(bed, at, list, shape.ids.clone());
        Ok(())
    }
}
