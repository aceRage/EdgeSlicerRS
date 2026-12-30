//! Parts whose mesh is read from a file again: "Reload from disk", "Reload
//! All" (Plater.cpp `reload_from_disk`, Model.cpp
//! `find_reload_from_disk_match`) and "Replace with STL" (Plater.cpp
//! `replace_volume_with_stl`); and "Separate", parts made an object of
//! their own (GUI_ObjectList.cpp `assemble_separately`).
//!
//! What the reference does, and so this: a part remembers the file it was
//! read from and which object and part of it it was; read again it keeps
//! its place in the object, its kind, filament and settings, and the unit it
//! was converted from; each copy is stood on the bed again, unless it was
//! sunk into it.
//!
//! Different on purpose:
//!
//! - A part among others is put where its file has it, as "Replace with
//!   STL" does there. "Reload from disk" there puts the middle of the new
//!   mesh where the middle of the old one was, so a part that has grown on
//!   one side is moved against the others. A part alone in its object keeps
//!   its middle, as there is nothing else to fit it to.
//! - The paint is laid out anew on the new surface. There a reload drops
//!   it, and "Replace with STL" gives it to the triangles that have the same
//!   numbers in the other file.
//! - A part read again keeps the name it was given.
//! - "Separate" makes a copy of the new object for each copy of the old one,
//!   and the new object keeps the old one's own settings, which its parts
//!   were printed with.

use std::path::Path;
use std::sync::Arc;

use edge_3mf::{Converted, MeshStat, PaintKind, PartKind, Source};
use edge_mesh::{Mesh, Transform};

use super::edited::laid_out;
use super::repainted::{MadeOf, repainted_by};
use super::{Bed, Model, ModelCopy, ModelObject, Part, Shape, fresh, refused};
use crate::Failure;

/// What reading a part again came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reloaded {
    /// Something painted or sprayed on it could not be kept.
    pub unpainted: bool,
}

/// What a file has for a part.
struct Found {
    mesh: Mesh,
    stat: MeshStat,
}

/// The printed parts of an object as one mesh, where the object has them.
fn whole_object(object: &ModelObject) -> Mesh {
    let mut mesh = Mesh::default();
    for part in object.shape.printed() {
        mesh.append(&part.mesh, &part.transform);
    }
    mesh
}

/// Whether two meshes' boxes meet.
fn meet(a: &Mesh, b: &Mesh) -> bool {
    let (Some(a), Some(b)) = (a.bounds(), b.bounds()) else {
        return false;
    };
    (0..3).all(|k| a.0[k] <= b.1[k] && b.0[k] <= a.1[k])
}

impl ModelObject {
    /// What the part at `index` can be read from again (Plater.cpp
    /// `reloadable_volumes`, `can_reload_from_disk`): none for one of a cut
    /// object, or whose file has a name without an ending.
    pub fn source_of(&self, index: usize) -> Option<Source> {
        let source = self.shape.parts.get(index)?.kept.as_deref()?.source()?;
        source.file.extension()?;
        (!self.is_cut()).then_some(source)
    }
}

impl Model {
    /// Notes with each printed part that has no source yet that it is of
    /// this file (Model.cpp `add_object`, bbs_3mf.cpp: `source.input_file`),
    /// so that it can be read again from it.
    pub fn note_sources(&mut self) {
        let Some(path) = self.path.clone() else {
            return;
        };
        for (at, object) in self.objects.iter_mut().enumerate() {
            let mut parts = object.shape.parts.clone();
            for (number, part) in parts.iter_mut().enumerate() {
                let known = (part.kept.as_deref()).is_some_and(|kept| kept.source().is_some());
                if part.kind != PartKind::Normal || known || part.text.is_some() {
                    continue;
                }
                let kept = part.kept.as_deref().cloned().unwrap_or_default();
                part.kept = Some(Arc::new(kept.with_source(Some(&Source {
                    file: path.clone(),
                    of: Some((at, number)),
                    offset: [0.0; 3],
                }))));
            }
            object.shape = Shape::keeping(parts, object.shape.ids.clone());
        }
    }

    /// The parts that can be read from their files again, of the objects
    /// named or of `parts` of the one named, and what each was read from
    /// ([`ModelObject::source_of`]).
    pub fn sources(
        &self,
        objects: &[u64],
        parts: Option<&[u64]>,
    ) -> Result<Vec<(u64, u64, Source)>, Failure> {
        let mut found = Vec::new();
        for id in objects {
            let at = self.object_at(*id)?;
            let object = &self.objects[at];
            let which = match parts {
                Some(parts) => self.parts_at(at, parts)?,
                None => (0..object.shape.parts.len()).collect(),
            };
            found.extend(which.into_iter().filter_map(|index| {
                Some((*id, object.shape.ids[index], object.source_of(index)?))
            }));
        }
        Ok(found)
    }

    /// What `file` has for a part that was read from it
    /// (`find_reload_from_disk_match`): the part at the numbers remembered
    /// while it has the same name; else one of that name, or an object of
    /// it, whole; else, the part having been given another name, the one at
    /// the numbers. A part that was all there is in its file is that again.
    fn found_for(&self, at: usize, index: usize, file: &Model) -> Option<Found> {
        let part = &self.objects[at].shape.parts[index];
        let source = part.kept.as_deref()?.source()?;
        let name = match &part.name {
            Some(name) if !name.is_empty() => name.clone(),
            _ => self.name_of(at),
        };
        let own = |object: usize, part: usize| {
            let held = file.objects.get(object)?.shape.parts.get(part)?;
            Some(match &held.name {
                Some(name) if !name.is_empty() => name.clone(),
                _ => file.name_of(object),
            })
        };
        let of = |object: usize, part: usize| {
            let held = &file.objects[object].shape.parts[part];
            Found {
                mesh: (*held.mesh).clone(),
                stat: (held.kept.as_deref())
                    .map_or_else(MeshStat::default, |kept| kept.mesh_stat()),
            }
        };
        let there = source
            .of
            .filter(|(object, part)| own(*object, *part).is_some());
        if let Some((object, part)) = there
            && own(object, part).as_deref() == Some(&name)
        {
            return Some(of(object, part));
        }
        for (number, object) in file.objects.iter().enumerate() {
            if let Some(part) = (0..object.shape.parts.len())
                .find(|part| own(number, *part).as_deref() == Some(&name))
            {
                return Some(of(number, part));
            }
            if file.name_of(number) == name {
                return Some(Found {
                    mesh: whole_object(object),
                    stat: MeshStat::default(),
                });
            }
        }
        match (there, source.of) {
            (Some((object, part)), _) => Some(of(object, part)),
            (None, None) => Some(Found {
                mesh: file.whole(),
                stat: MeshStat::default(),
            }),
            (None, Some(_)) => None,
        }
    }

    /// Every printed part of every copy in it as one mesh, where they stand
    /// on their plates.
    pub(super) fn whole(&self) -> Mesh {
        let mut mesh = Mesh::default();
        for object in &self.objects {
            for copy in &object.copies {
                for part in object.shape.printed() {
                    mesh.append(&part.mesh, &part.transform.then(&copy.local));
                }
            }
        }
        mesh
    }

    /// "Reload from disk" for one part: its mesh as `file`, read again from
    /// `path`, has it. None when there is nothing in the file for it.
    pub fn reload_part(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: u64,
        file: &Model,
        path: &Path,
    ) -> Result<Option<Reloaded>, Failure> {
        let at = self.object_at(object)?;
        let index = self.part_at(at, part)?;
        let Some(found) = self.found_for(at, index, file) else {
            return Ok(None);
        };
        if found.mesh.triangles.is_empty() {
            return Ok(None);
        }
        self.take_mesh(bed, at, index, found, path, None).map(Some)
    }

    /// "Replace with STL": a part's mesh as `file` has it, which is one part
    /// alone. The part is named after the file, and its object too when it
    /// has no other.
    pub fn replace_part(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        part: Option<u64>,
        file: &Model,
        path: &Path,
    ) -> Result<Reloaded, Failure> {
        let at = self.object_at(object)?;
        let index = match part {
            Some(part) => self.part_at(at, part)?,
            None if self.objects[at].shape.parts.len() == 1 => 0,
            None => return Err(refused("one part is replaced at a time")),
        };
        if self.objects[at].is_cut() {
            return Err(refused("a part of a cut object cannot be replaced"));
        }
        let [one] = &file.objects[..] else {
            return Err(refused("Unable to replace with more than one volume"));
        };
        let [only] = &one.shape.parts[..] else {
            return Err(refused("Unable to replace with more than one volume"));
        };
        if only.mesh.triangles.is_empty() {
            return Err(refused("there is nothing in that part"));
        }
        let name = match &only.name {
            Some(name) if !name.is_empty() => name.clone(),
            _ => file.name_of(0),
        };
        let found = Found {
            mesh: (*only.mesh).clone(),
            stat: (only.kept.as_deref()).map_or_else(MeshStat::default, |kept| kept.mesh_stat()),
        };
        self.take_mesh(bed, at, index, found, path, Some(name))
    }

    /// Puts what a file has in a part's place.
    fn take_mesh(
        &mut self,
        bed: Option<&Bed>,
        at: usize,
        index: usize,
        found: Found,
        path: &Path,
        name: Option<String>,
    ) -> Result<Reloaded, Failure> {
        let shape = self.objects[at].shape.clone();
        let old = &shape.parts[index];
        let kept = old.kept.as_deref().cloned().unwrap_or_default();
        // The file's coordinates, as the part's mesh is in them: from where
        // its middle was put, and in millimetres when it is itself.
        let source = kept.source();
        let offset = (source.as_ref()).map_or([0.0; 3], |source| source.offset);
        let times = match kept.converted() {
            Some((unit, Converted::Mesh | Converted::MeshPutBack)) => unit.mm(),
            _ => 1.0,
        };
        let mut mesh = found.mesh;
        if times != 1.0 || offset != [0.0; 3] {
            for corner in &mut mesh.vertices {
                *corner = [0, 1, 2].map(|k| ((f64::from(corner[k]) - offset[k]) * times) as f32);
            }
        }
        // Read again it is known by the numbers it had, as there.
        let source = Source {
            file: path.to_owned(),
            of: match (&name, source) {
                (None, Some(source)) => source.of,
                _ => Some((0, 0)),
            },
            offset,
        };
        let mut did = Reloaded::default();
        let same = old.mesh.vertices == mesh.vertices && old.mesh.triangles == mesh.triangles;
        let next = if same {
            // As it was, with all that is on it.
            Part {
                kept: Some(Arc::new(kept.with_source(Some(&source)))),
                ..old.clone()
            }
        } else {
            let painted = old.airbrush().is_some()
                || PaintKind::ALL.into_iter().any(|kind| old.has_paint(kind));
            let there = painted && meet(&old.mesh, &mesh);
            let mesh = Arc::new(mesh);
            let next = Part {
                mesh: mesh.clone(),
                paint: None,
                seam: None,
                text: None,
                svg: None,
                decoration: false,
                kept: Some(Arc::new(
                    kept.with_new_mesh(found.stat).with_source(Some(&source)),
                )),
                ..old.clone()
            };
            let next = if there {
                let whole = MadeOf::whole(old, Transform::IDENTITY);
                repainted_by(&[whole], next, &self.mixed(), &|parts| {
                    laid_out(&parts[0], &mesh)
                })
            } else {
                next
            };
            did.unpainted =
                painted != there || (old.airbrush().is_some() && next.airbrush().is_none());
            next
        };
        let mut list = shape.parts.clone();
        list[index] = next;
        let alone = list.len() == 1;
        if let Some(name) = name {
            if alone {
                self.objects[at].name = name.clone();
            }
            list[index].name = Some(name);
        }
        self.settle(bed);
        if alone && !same {
            self.reshape_about_middles(bed, at, list, shape.ids.clone());
        } else {
            self.reshape(bed, at, list, shape.ids.clone());
        }
        Ok(did)
    }

    /// Whether "Separate" can be done to these parts of an object: not to
    /// all of its printed ones, nor without one among them.
    pub fn separates(&self, object: u64, parts: &[u64]) -> Result<bool, Failure> {
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let printed = |inside: bool| {
            (self.objects[at].shape.parts.iter().enumerate()).any(|(index, part)| {
                part.kind == PartKind::Normal && found.contains(&index) == inside
            })
        };
        Ok(!self.objects[at].is_cut() && printed(true) && printed(false))
    }

    /// "Separate": parts of an object made an object of their own, each
    /// staying where it stands and printing as it did. Answers the new
    /// object's copies, and whether its "Auto-Drop" went off for it to stay
    /// over the bed ([`Model::stand_lifted`]).
    pub fn separate(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        parts: &[u64],
    ) -> Result<(Vec<u64>, bool), Failure> {
        if !self.separates(object, parts)? {
            return Err(refused(
                "both the object and what is separated from it need a printed part",
            ));
        }
        self.settle(bed);
        let at = self.object_at(object)?;
        let found = self.parts_at(at, parts)?;
        let shape = self.objects[at].shape.clone();
        let mut out = Vec::new();
        for (index, part) in shape.parts.iter().enumerate() {
            if found.contains(&index) {
                out.push(part.clone());
            }
        }
        // A part alone gives its object its name, as one that is left alone
        // gives it its filament and settings.
        let name = match &out[..] {
            [one] => (one.name.clone())
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| self.name_of(at)),
            _ => "Assembly".into(),
        };
        let held = &self.objects[at];
        let copies: Vec<(u64, u64, Transform)> = (held.copies.iter())
            .filter_map(|copy| {
                let (scene, _) = self.in_scene(bed, copy.id)?;
                Some((copy.id, fresh(), scene))
            })
            .collect();
        let new = ModelObject {
            id: fresh(),
            name,
            filament: held.filament,
            shape: Shape::new(out.clone()),
            copies: (held.copies.iter())
                .zip(&copies)
                .map(|(copy, (_, id, _))| ModelCopy {
                    id: *id,
                    reach: None,
                    ..copy.clone()
                })
                .collect(),
            // Ears lie on the old object's outline.
            kept: (held.kept.as_deref()).map(|kept| Arc::new(kept.with_brim_ears(&[]))),
        };
        self.objects.insert(at + 1, new);
        self.last_part_to_object(at + 1, &mut out);
        self.objects[at + 1].shape = Shape::new(out);
        for plate in &mut self.plates {
            plate.order = (plate.order.iter())
                .flat_map(|copy| {
                    let made = copies.iter().find(|(was, ..)| was == copy);
                    [Some(*copy), made.map(|(_, id, _)| *id)]
                })
                .flatten()
                .collect();
        }
        let mut lifted = false;
        for (_, copy, scene) in &copies {
            lifted |= self.stand_lifted(bed, *copy, *scene)?;
        }
        self.remove_parts(bed, object, parts)?;
        Ok((
            copies.into_iter().map(|(_, copy, _)| copy).collect(),
            lifted,
        ))
    }
}
