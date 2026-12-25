//! A layer of texture laid on from where the page looks: "From view",
//! "Capture current view", "Project only on visible" and "Apply projection
//! frame" (GLGizmoTextureDisplacement.cpp `capture_view_projection`,
//! `select_visible_faces`, `apply_projection_frame`).

use edge_engine::{
    Textures,
    selector::{Look, seen},
    textured::{View, framed},
};

use super::*;

/// What such an event makes: the part's layers with the one laid on, and
/// the step's name.
pub(super) struct Laid {
    pub part: u64,
    pub textures: Textures,
    pub name: &'static str,
}

impl Painter {
    /// Lays the layer painted on from the view `args` tells of (`right`,
    /// `up`, `ahead` without perspective, `frame`), and with `seen` or a
    /// frame paints what is seen, and nothing else. None when nothing is:
    /// then nothing changes.
    pub(super) fn look(
        &mut self,
        args: &Value,
        file: &File,
        worlds: &[Affine],
        eye: [f64; 3],
        clip: Option<Clip>,
    ) -> Result<Option<Laid>, String> {
        let PaintKind::Texture(slot) = self.kind else {
            return Err("only a layer of texture is laid on from a view".into());
        };
        let at = (self.parts.iter())
            .position(|part| self.only.is_none_or(|only| part.id == only))
            .ok_or("the part painted is gone")?;
        let world = worlds[at];
        let given = |key: &str| args.get(key).filter(|value| !value.is_null());
        let frame = given("frame")
            .map(|frame| numbers::<12>(Some(frame), "frame"))
            .transpose()?
            .map(|m| std::array::from_fn(|row| std::array::from_fn(|k| m[4 * row + k])));
        let view = View {
            right: numbers(args.get("right"), "right")?,
            up: numbers(args.get("up"), "up")?,
            frame,
        };
        let part = self.parts[at].id;
        let textures = file.model.textures(self.object, part);
        let mut textures = (textures.map_err(|e| e.to_string())?)
            .as_deref()
            .cloned()
            .unwrap_or_default();
        let layer = (textures.layers.iter_mut())
            .find(|layer| layer.slot() == Some(slot))
            .ok_or("the layer is gone")?;
        view.lay(&mut layer.says, &world);
        let through = framed(&layer.says);
        let wanted = through || args.get("seen").and_then(Value::as_bool) == Some(true);
        if wanted {
            let ahead = given("ahead")
                .map(|ahead| numbers::<3>(Some(ahead), "ahead"))
                .transpose()?;
            let codes = self.seen(at, worlds, &view, eye, ahead, clip)?;
            if codes.is_empty() {
                return Ok(None);
            }
            let selector = &mut self.parts[at].selector;
            selector.reset();
            selector.load_all(codes.iter().map(|(t, code)| (*t, code.as_str())), 1);
        }
        Ok(Some(Laid {
            part,
            textures,
            name: match (through, wanted) {
                (true, _) => "Apply texture projection frame",
                (_, true) => "Select visible faces for texture displacement",
                _ => "Texture displacement",
            },
        }))
    }

    /// What of the part `at` is seen, behind nothing of the object that is
    /// printed. (The reference looks for what the part itself hides.)
    fn seen(
        &self,
        at: usize,
        worlds: &[Affine],
        view: &View,
        eye: [f64; 3],
        ahead: Option<[f64; 3]>,
        clip: Option<Clip>,
    ) -> Result<Vec<(u32, String)>, String> {
        let world = worlds[at];
        let backs: Vec<Affine> = (worlds.iter())
            .map(|world| world.inverse().ok_or("the part is flat"))
            .collect::<Result<_, _>>()?;
        let way = |back: &Affine, of: [f64; 3]| -> [f64; 3] {
            std::array::from_fn(|i| (0..3).map(|j| back.m[i][j] * of[j]).sum())
        };
        let kept = |place: [f64; 3]| clip.is_none_or(|clip| !clip.clipped(to32(place)));
        let clear = |own: [f64; 3]| {
            let place = world.apply64(own);
            // Back to the eye, from a hair off the surface.
            let to: [f64; 3] = match ahead {
                Some(ahead) => ahead.map(|c| -c),
                None => std::array::from_fn(|k| eye[k] - place[k]),
            };
            let length = to.iter().map(|c| c * c).sum::<f64>().sqrt().max(1e-9);
            let range = (
                1e-3 / length,
                if ahead.is_some() { f64::INFINITY } else { 1.0 },
            );
            kept(place)
                && self
                    .parts
                    .iter()
                    .zip(&backs)
                    .zip(worlds)
                    .all(|((part, back), world)| {
                        let keep = |point: [f64; 3]| kept(world.apply64(point));
                        (part.tree)
                            .hit(back.apply64(place), way(back, to), range, &keep)
                            .is_none()
                    })
        };
        let look = Look {
            eye: backs[at].apply64(eye),
            ahead: ahead.map(|ahead| way(&backs[at], ahead)),
            window: view.frame_in(&world),
        };
        Ok(seen(&self.parts[at].mesh, &look, &clear))
    }
}
