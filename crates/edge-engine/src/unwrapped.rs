//! "Unwrap (LSCM)" (`TextureProjectionMethod::LSCM`, GUI/UVEditorCanvas.cpp
//! and the commands of its pane in GLGizmoTextureDisplacement.cpp): where a
//! layer is painted is laid flat in pieces, which can be moved by hand.
//!
//! How they were moved is kept by their numbers. The reference puts that on
//! whatever pieces there are when it bakes; here it goes only on those it
//! was made for, and others are laid out anew.

use std::sync::Arc;

use edge_3mf::PaintKind;
use edge_mesh::{Transform, selector::code};
use edge_texture::{
    Cancelled, Projection,
    unwrap::{Patch, SEAM_ANGLE, Sheet, Unwrap},
};
use serde_json::{Map, Value, json};

use super::{Texturing, numbers};

pub use edge_texture::unwrap::Island;

/// "Unwrap (LSCM)" (`TextureProjectionMethod::LSCM`).
pub const UNWRAPPED: u64 = 3;
/// What the layout was made for, beside the reference's own keys.
const LAYOUT: &str = "edge_layout";

/// How the pieces come to lie as they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// As the layer says.
    Kept,
    /// By themselves: nobody has laid them.
    Anew,
    /// By themselves, as the layer speaks of other pieces than there are.
    Changed,
}

/// Where a layer is painted, laid flat.
#[derive(Debug)]
pub struct Flat {
    /// [`Texturing::flat_word`] of what it was made of.
    word: String,
    patch: Patch,
    unwrap: Unwrap,
    /// How the part stood, about itself, when it was laid flat, sized as it
    /// is now.
    turned: Transform,
    /// From how it stands to that.
    from: Transform,
    /// How much larger it is now than when its pieces were laid.
    grown: f64,
}

/// What is asked of the reference's keys, as it starts a layer.
pub fn seam_angle(says: &Map<String, Value>) -> f64 {
    (says.get("lscm_seam_angle_deg").and_then(Value::as_f64))
        .filter(|angle| angle.is_finite())
        .unwrap_or(SEAM_ANGLE)
}

/// "Connect islands".
pub fn connected(says: &Map<String, Value>) -> bool {
    says.get("auto_connect_islands") != Some(&Value::Bool(false))
}

/// The edges marked, by the mesh's corners, the lesser first.
pub fn seams(says: &Map<String, Value>) -> Vec<[u32; 2]> {
    let list = says.get("lscm_seam_edges").and_then(Value::as_array);
    let list = list.map(Vec::as_slice).unwrap_or_default();
    (list.as_chunks::<2>().0.iter())
        .filter_map(|ends| {
            let of = |end: &Value| u32::try_from(end.as_u64()?).ok();
            let (a, b) = (of(&ends[0])?, of(&ends[1])?);
            Some([a.min(b), a.max(b)])
        })
        .collect()
}

pub fn mark(says: &mut Map<String, Value>, seams: &[[u32; 2]]) {
    says.insert("lscm_seam_edges".into(), json!(seams.concat()));
}

/// The pieces as they were laid by hand.
pub fn islands(says: &Map<String, Value>) -> Vec<Island> {
    let list = says.get("islands").and_then(Value::as_array);
    (list.into_iter().flatten())
        .filter_map(|own| {
            let [x, y, turn_deg, scale] = numbers(Some(own))?;
            Some(Island {
                shift: [x, y],
                turn_deg,
                scale,
            })
        })
        .collect()
}

/// The places given to single corners (`lscm_uv_overrides`).
fn moves(says: &Map<String, Value>) -> Vec<(i64, [f64; 2])> {
    let list = says.get("lscm_uv_overrides").and_then(Value::as_array);
    (list.into_iter().flatten())
        .filter_map(|own| {
            let [key, x, y] = numbers(Some(own))?;
            Some((key as i64, [x, y]))
        })
        .collect()
}

/// Whether corners were moved by hand.
pub fn moved(says: &Map<String, Value>) -> bool {
    !moves(says).is_empty()
}

/// "Clear UV edits".
pub fn clear_moves(says: &mut Map<String, Value>) {
    says.remove("lscm_uv_overrides");
}

fn named(says: &Map<String, Value>) -> Option<&str> {
    says.get(LAYOUT)?.get("key")?.as_str()
}

/// Whether a layer's pieces were ever laid ("Unwrap").
pub fn laid(says: &Map<String, Value>) -> bool {
    named(says).is_some() || !islands(says).is_empty() || moved(says)
}

/// The word of the pieces a layer's were laid for.
pub fn laid_for(says: &Map<String, Value>) -> Option<&str> {
    says.get(LAYOUT)?.get("word")?.as_str()
}

/// Which pieces go together when one is moved, a number for each
/// (`island_groups`).
pub fn groups(says: &Map<String, Value>, many: usize) -> Vec<usize> {
    let list = says.get("island_groups").and_then(Value::as_array);
    let list = list.map(Vec::as_slice).unwrap_or_default();
    (0..many)
        .map(|k| {
            let own = list.get(k).and_then(Value::as_u64);
            own.map_or(k, |own| own as usize)
        })
        .collect()
}

/// A number for what was read, the same each time it is (FNV-1a).
struct Seen(u64);

impl Seen {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn text(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// `turned` without where it is.
fn about(placed: &Transform) -> Transform {
    let mut turned = *placed;
    turned.rows[3] = [0.0; 3];
    turned
}

/// How the part stood when its pieces were laid, and how much larger it is
/// now: `now` itself, unless it was only turned and sized since.
fn stood(says: &Map<String, Value>, now: &Transform) -> (Transform, f64) {
    let kept = says
        .get(LAYOUT)
        .and_then(|own| numbers::<9>(own.get("turned")));
    let was = kept.map(|m| {
        let mut was = Transform::IDENTITY;
        for (k, row) in was.rows.iter_mut().take(3).enumerate() {
            *row = [m[3 * k], m[3 * k + 1], m[3 * k + 2]];
        }
        was
    });
    let Some((was, back)) = was.and_then(|was| Some((was, was.inverse()?))) else {
        return (*now, 1.0);
    };
    let since = back.then(now);
    let grown = since.determinant().cbrt();
    let same = (0..3).all(|a| {
        (0..3).all(|b| {
            let by: f64 = (0..3).map(|k| since.rows[a][k] * since.rows[b][k]).sum();
            (by / (grown * grown) - f64::from(u8::from(a == b))).abs() < 1e-5
        })
    });
    if !(grown > 0.0 && same) {
        return (*now, 1.0);
    }
    // As good as not at all.
    let close = |by: f64| {
        let far = |k: usize, j: usize| (by * was.rows[k][j] - now.rows[k][j]).abs();
        (0..3).all(|k| (0..3).all(|j| far(k, j) < 1e-6))
    };
    match close(grown) {
        true => (*now, grown),
        false => (was.then(&Transform::scaling(grown)), grown),
    }
}

impl Texturing {
    fn says(&self, slot: u8) -> Option<&Map<String, Value>> {
        let textures = self.part.textures()?;
        let layer = textures.layers.iter().find(|own| own.slot() == Some(slot));
        layer.map(|own| &own.says)
    }

    /// A word for all that says how a layer's pieces come to be: its paint,
    /// the seams, the seam angle and how the part stands.
    pub fn flat_word(&self, slot: u8) -> Option<String> {
        let says = self.says(slot)?;
        let mut seen = Seen::new();
        let mesh = &self.part.mesh;
        seen.add(&(mesh.vertices.len() as u64).to_le_bytes());
        seen.add(&(mesh.triangles.len() as u64).to_le_bytes());
        for (triangle, text) in self.part.paint_codes(PaintKind::Texture(slot)) {
            seen.add(&triangle.to_le_bytes());
            seen.add(text.as_bytes());
        }
        let (turned, _) = stood(says, &about(&self.placed));
        for c in turned.rows[..3].iter().flatten() {
            seen.add(&((c * 1e5).round() as i64).to_le_bytes());
        }
        let seams = seams(says);
        for v in seams.iter().flatten() {
            seen.add(&v.to_le_bytes());
        }
        if seams.is_empty() {
            seen.add(&seam_angle(says).to_le_bytes());
        }
        Some(seen.text())
    }

    /// The same with where corners were moved to by hand: while that is the
    /// same, so is what [`Texturing::flat`] makes.
    pub fn drawn_word(&self, slot: u8) -> Option<String> {
        let says = self.says(slot)?;
        let mut seen = Seen::new();
        for (key, at) in moves(says) {
            seen.add(&key.to_le_bytes());
            seen.add(&at[0].to_le_bytes());
            seen.add(&at[1].to_le_bytes());
        }
        if moved(says) {
            // Whether they are put there hangs on what they were made for.
            seen.add(named(says).unwrap_or_default().as_bytes());
            seen.add(&(islands(says).len() as u64).to_le_bytes());
        }
        Some(self.flat_word(slot)? + &seen.text())
    }

    /// Lays flat where a layer is painted; none where it is not.
    pub fn flat(
        &self,
        slot: u8,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Flat>, Cancelled> {
        let Some(says) = self.says(slot) else {
            return Ok(None);
        };
        let mesh = &*self.part.mesh;
        let (mut on, mut corners) = (Vec::new(), Vec::new());
        for (triangle, text) in self.part.paint_codes(PaintKind::Texture(slot)) {
            if triangle as usize >= mesh.triangles.len() {
                continue;
            }
            let whole = mesh.triangle(triangle as usize);
            let pieces = code::pieces(&text, whole).unwrap_or_default();
            if pieces.len() > 1 {
                corners.extend(pieces.iter().flat_map(|(piece, _)| *piece));
            }
            on.extend(
                pieces
                    .iter()
                    .filter(|(_, state)| *state != 0)
                    .map(|own| own.0),
            );
        }
        let now = about(&self.placed);
        let (turned, grown) = stood(says, &now);
        let Some(back) = now.inverse() else {
            return Ok(None);
        };
        let patch = Patch::new(mesh, on, corners, &seams(says), &turned);
        if patch.triangles.is_empty() {
            return Ok(None);
        }
        let angle = seam_angle(says).clamp(0.0, 180.0);
        let unwrap = Unwrap::of(&patch, angle, stop).ok_or(Cancelled)?;
        let mut flat = Flat {
            word: self.flat_word(slot).unwrap_or_default(),
            patch,
            unwrap,
            turned,
            from: back.then(&turned),
            grown,
        };
        let moves: Vec<_> = (moves(says).into_iter())
            .map(|(key, at)| (key, at.map(|c| c * grown)))
            .collect();
        if !moves.is_empty() && flat.holds(says) {
            flat.unwrap.moved(&flat.patch, &moves);
        }
        Ok(Some(flat))
    }

    /// Gives each layer that is unwrapped the sheet it is laid on by.
    /// Whether one of them had its pieces laid out anew, as they are others
    /// than its layout was made for.
    pub(super) fn unwrap(
        &self,
        layers: &mut [(u8, super::Layer, super::Image, super::Pieces)],
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<bool, Cancelled> {
        let mut changed = false;
        for (slot, layer, ..) in layers {
            if !matches!(layer.projection, Projection::Unwrapped(_)) {
                continue;
            }
            let (Some(says), Some(flat)) = (self.says(*slot), self.flat(*slot, stop)?) else {
                continue;
            };
            let (islands, how) = flat.settle(says);
            changed |= how == How::Changed;
            let sheet = Sheet::new(&flat.patch, &flat.unwrap, &islands, flat.from);
            layer.projection = Projection::Unwrapped(Some(Arc::new(sheet)));
        }
        Ok(changed)
    }
}

impl Flat {
    /// What tells these pieces from others: how the corners go together
    /// and which piece each is on. Neither where they are nor how large.
    fn key(&self) -> String {
        let mut seen = Seen::new();
        for t in &self.unwrap.triangles {
            for v in t {
                seen.add(&self.unwrap.of[*v as usize].to_le_bytes());
            }
            seen.add(&self.unwrap.piece[t[0] as usize].to_le_bytes());
        }
        seen.text()
    }

    /// Whether what a layer says of its pieces is of these.
    ///
    /// A project of the reference does not say what its layout was made
    /// for. It is taken when it is of as many pieces, all of them flat:
    /// curved ones lie otherwise here.
    fn holds(&self, says: &Map<String, Value>) -> bool {
        match named(says) {
            Some(key) => key == self.key(),
            None => {
                let many = [0, self.pieces()].contains(&islands(says).len());
                many && self.unwrap.flat.iter().all(|flat| *flat)
            }
        }
    }

    /// Where the pieces lie, and how that comes.
    pub fn settle(&self, says: &Map<String, Value>) -> (Vec<Island>, How) {
        if !laid(says) {
            return (self.fresh(connected(says)), How::Anew);
        }
        if !self.holds(says) {
            return (self.fresh(connected(says)), How::Changed);
        }
        let grown = self.grown;
        let mut out: Vec<Island> = (islands(says).into_iter())
            .map(|own| Island {
                shift: own.shift.map(|c| c * grown),
                ..own
            })
            .collect();
        out.resize(self.pieces(), Island::default());
        (out, How::Kept)
    }

    /// The pieces laid out by themselves: as a net when they are to be
    /// connected, else beside each other.
    pub fn fresh(&self, connect: bool) -> Vec<Island> {
        match connect {
            true => self.unwrap.net(),
            false => vec![Island::default(); self.pieces()],
        }
    }

    /// Has a layer keep where the pieces lie. What it said of others goes.
    pub fn keep(&self, says: &mut Map<String, Value>, islands: &[Island]) {
        if !self.holds(says) {
            clear_moves(says);
            says.remove("island_groups");
        }
        let rows: Vec<[f64; 4]> = (islands.iter())
            .map(|own| [own.shift[0], own.shift[1], own.turn_deg, own.scale])
            .collect();
        says.insert("islands".into(), json!(rows));
        let turned = self.turned.rows[..3].concat();
        // Moves are kept as they were made, so they grow with the part here.
        let moves: Vec<Value> = (moves(says).into_iter())
            .map(|(key, at)| json!([key, at[0] * self.grown, at[1] * self.grown]))
            .collect();
        says.insert("lscm_uv_overrides".into(), json!(moves));
        let made = json!({ "key": self.key(), "turned": turned, "word": self.word });
        says.insert(LAYOUT.into(), made);
    }

    /// Has a layer keep where single corners were moved to, by the numbers
    /// they have here ("Edit texture UV"). The pieces are kept after that.
    pub fn move_corners(&self, says: &mut Map<String, Value>, to: &[(u32, [f64; 2])]) {
        let mut all = moves(says);
        for (corner, at) in to {
            let key = -i64::from(*corner) - 1;
            all.retain(|(own, _)| *own != key);
            all.push((key, at.map(|c| c / self.grown)));
        }
        let all: Vec<Value> = all.iter().map(|(key, [x, y])| json!([key, x, y])).collect();
        says.insert("lscm_uv_overrides".into(), json!(all));
    }

    pub fn pieces(&self) -> usize {
        self.unwrap.pieces()
    }

    /// "Join": the nearest piece it shares an edge with, and how it lies
    /// unfolded onto that.
    pub fn join(&self, islands: &[Island], piece: usize) -> Option<(usize, Island)> {
        self.unwrap.join(islands, piece)
    }

    /// "Cut": the seams that take a piece apart across its long axis.
    pub fn cut(&self, piece: usize) -> Option<Vec<[u32; 2]>> {
        self.unwrap.cut(&self.patch, piece)
    }

    /// The islands that lay these pieces as `old`, of the same paint, was
    /// laid, and which piece of that each was on.
    pub fn laid_as(&self, old: &Flat, islands: &[Island]) -> (Vec<Island>, Vec<usize>) {
        self.unwrap.laid_as(&old.unwrap, islands)
    }

    /// Where each corner lies before its piece is moved, in mm.
    pub fn places(&self) -> &[[f64; 2]] {
        &self.unwrap.places
    }

    /// Where on the part each corner is, in the part's own coordinates.
    pub fn corners(&self) -> Vec<[f64; 3]> {
        let back = self.turned.inverse().unwrap_or(Transform::IDENTITY);
        let own = self.unwrap.of.iter().map(|v| self.patch.at[*v as usize]);
        own.map(|at| back.apply(at)).collect()
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.unwrap.triangles
    }

    /// The piece each corner is on.
    pub fn piece(&self) -> &[u32] {
        &self.unwrap.piece
    }

    /// About what each piece is turned and sized.
    pub fn centres(&self) -> &[[f64; 2]] {
        &self.unwrap.centres
    }

    /// How much larger each piece lies than it is, as a power of two,
    /// against the one in the middle of all ("Distortion").
    pub fn stretch(&self) -> Vec<f64> {
        self.unwrap.stretch(&self.patch)
    }
}
