//! The levels of a traced picture in an object ("Edit image trace",
//! Plater.cpp `edit_image_trace`, GLGizmoSVG.cpp `sync_image_trace_group`):
//! parts raised of a drawing each, that belong together by what their
//! drawings say ([`edge_outline::levels`]) and stand in one frame, each its
//! own offset from the middle of it.

use std::sync::Arc;

use edge_mesh::Transform;
use edge_outline::levels::{Kept, LevelPart};

use super::super::{Bed, Model, Part, fresh, refused};
use super::svg::Drawing;
use super::{EmbossPart, PartKind, Surface};
use crate::Failure;

/// A level of a trace, as an object has it.
#[derive(Clone, Debug)]
pub struct TraceLevel {
    /// The part's number.
    pub id: u64,
    pub name: String,
    pub kind: PartKind,
    /// The filament it prints in, counting from 1.
    pub filament: usize,
    /// In mm.
    pub depth: f64,
    pub use_surface: bool,
    /// The part's own frame in its object ([`Model::emboss_frame`]).
    pub frame: Transform,
    /// What its drawing says of it.
    pub kept: Kept,
}

impl TraceLevel {
    /// The frame all levels stand in, by where this one is.
    pub fn shared_frame(&self) -> Transform {
        let [x, y] = self.kept.offset;
        EmbossPart::place([-x, -y]).then(&self.frame)
    }
}

/// A word all parts have that one drawing was made into, and no others:
/// those of a traced picture, or of a drawing taken apart
/// (`read_image_trace_meta`, `svg_split_group_of`).
pub(super) fn group_of(part: &Part) -> Option<String> {
    let svg = part.svg.as_deref()?;
    let split = (svg.shape.svg_path_in_3mf.as_deref())
        .and_then(|entry| entry.strip_prefix("3D/svgsplit_")?.rsplit_once('_'))
        .map(|(group, _)| format!("split {group}"));
    split.or_else(|| Some(format!("trace {}", Kept::read(&svg.data)?.group)))
}

/// The part a level makes, kept in the project under a name with its
/// trace's `group` in it and one no other drawing has. Off `surface` when
/// given one it can follow, else flat.
pub fn level_part(
    level: &LevelPart,
    (group, at): (&str, usize),
    name: String,
    kind: PartKind,
    surface: Option<&Surface>,
    filament: Option<usize>,
) -> Result<EmbossPart, Failure> {
    let unread = |e: edge_svg::SvgError| Failure::from(e.to_string());
    let drawing = Drawing::read(Arc::new(level.data.clone())).map_err(unread)?;
    let shape = drawing.shape(1.0).map_err(unread)?;
    let own = edge_outline::recipe::new_group();
    let entry = Some(format!("3D/imagetrace_{group}_{}_{own}.svg", at + 1));
    let raise = |on| shape.raise(level.depth, kind, on, None, entry.clone());
    let followed = surface.and_then(|on| raise(Some(on)).ok());
    let mut made = match followed {
        Some(made) => made,
        None => raise(None)?,
    };
    made.name = name;
    Ok(EmbossPart {
        made,
        offset: level.offset,
        filament,
    })
}

impl Model {
    /// The levels of the trace `part` is of, in their order; none when it is
    /// of no trace.
    pub fn trace_of(&self, object: u64, part: u64) -> Result<Vec<TraceLevel>, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = &self.objects[at].shape;
        let kept = |part: &Part| Kept::read(&part.svg.as_deref()?.data);
        let Some(own) = kept(&shape.parts[index]) else {
            return Ok(Vec::new());
        };
        let mut levels = Vec::new();
        for (held, id) in shape.parts.iter().zip(&shape.ids) {
            let (Some(kept), Some(svg)) = (kept(held), &held.svg) else {
                continue;
            };
            if kept.group == own.group {
                levels.push(TraceLevel {
                    id: *id,
                    name: held.name.clone().unwrap_or_default(),
                    kind: held.kind,
                    filament: held.filament,
                    depth: svg.shape.depth,
                    use_surface: svg.shape.use_surface,
                    frame: self.emboss_frame(object, *id)?,
                    kept,
                });
            }
        }
        levels.sort_by_key(|level| level.kept.level);
        Ok(levels)
    }

    /// The small copy of the picture the trace of `part` was made from,
    /// whichever level has it.
    pub fn trace_picture(&self, object: u64, part: u64) -> Result<Option<Vec<u8>>, Failure> {
        for level in self.trace_of(object, part)? {
            let svg = self.svg_of(object, level.id)?;
            let picture = svg.and_then(|svg| Kept::read_with_picture(&svg.data));
            if let Some(kept) = picture.filter(|kept| !kept.picture.is_empty()) {
                return Ok(Some(kept.picture));
            }
        }
        Ok(None)
    }

    /// Which part each of `count` new levels takes the place of, and its
    /// kind: the part that is that level now, else a new one like `part`.
    pub fn trace_seats(
        &self,
        object: u64,
        part: u64,
        count: usize,
    ) -> Result<Vec<(Option<u64>, PartKind)>, Failure> {
        let levels = self.trace_of(object, part)?;
        let like = (levels.iter().find(|level| level.id == part))
            .ok_or_else(|| refused("that part is not of a traced picture"))?;
        Ok((0..count)
            .map(|at| {
                let own = levels.iter().find(|level| level.kept.level == at);
                (own.map(|level| level.id), own.unwrap_or(like).kind)
            })
            .collect())
    }

    /// Puts new levels in the place of those of the trace `part` is of, each
    /// raised for its kind by [`Model::trace_seats`], in the frame they stand
    /// in now. A level that was there keeps its part with the settings on it;
    /// one that is no more goes. Answers their parts.
    pub fn set_trace(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        made: Vec<EmbossPart>,
    ) -> Result<Vec<u64>, Failure> {
        if made.is_empty() {
            return Err(refused("there is nothing to make an object of"));
        }
        let was = self.trace_of(object, part)?;
        let seats = self.trace_seats(object, part, made.len())?;
        for (made, (_, kind)) in made.iter().zip(&seats) {
            super::may_have_filaments(*kind, std::slice::from_ref(made))?;
        }
        let frame = (was.iter().find(|level| level.id == part))
            .ok_or_else(|| refused("that part is not of a traced picture"))?
            .shared_frame();
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let shape = self.objects[at].shape.clone();
        let default = self.objects[at].default_filament();
        let like = shape.parts[index].clone();
        let mut held: Vec<(Part, u64)> = (shape.parts.iter().cloned())
            .zip(shape.ids.iter().copied())
            .collect();
        let mut ids = Vec::with_capacity(made.len());
        // New levels follow the one before them.
        let mut after = 0;
        for (made, (seat, kind)) in made.into_iter().zip(seats) {
            let place = seat.and_then(|id| held.iter().position(|(_, own)| *own == id));
            let old = place.map_or(&like, |place| &held[place].0);
            let filament = made.filament.or(old.own_filament);
            let mut new = made.into_part(kind, &frame, filament, default);
            new.kept = (old.kept.as_deref())
                .map(|kept| Arc::new(kept.with_new_mesh(edge_3mf::MeshStat::default())));
            let id = seat.unwrap_or_else(fresh);
            ids.push(id);
            match place {
                Some(place) => {
                    held[place].0 = new;
                    after = place + 1;
                }
                None => {
                    held.insert(after, (new, id));
                    after += 1;
                }
            }
        }
        held.retain(|(_, id)| ids.contains(id) || was.iter().all(|level| level.id != *id));
        if held.iter().all(|(part, _)| part.kind != PartKind::Normal) {
            return Err(refused("Deleting the last solid part is not allowed."));
        }
        self.settle(bed);
        let (mut list, all): (Vec<Part>, Vec<u64>) = held.into_iter().unzip();
        self.last_part_to_object(at, &mut list);
        self.reshape(bed, at, list, all);
        Ok(ids)
    }
}
