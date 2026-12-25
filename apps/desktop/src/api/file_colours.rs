//! "Obj file Import color" (ObjColorDialog.cpp): the colours a model's file
//! came in, each given a filament the project has or a new one of that
//! colour.
//!
//! The reference asks before the object is there; here it is on the plate
//! first, plain, and stays so when the question is called off. What is
//! chosen is one step of the history, new filaments with it.
//!
//! The pictures a file covers its surface with may be of any kind; the page
//! has a browser to read them with and sends their pixels as PNG before it
//! asks what the colours are.

use std::sync::Mutex;

use edge_engine::{ColourGroups, Decoded, Looks, Model, colours_of, covered, coverings_of};
use serde_json::{Value, json};

use super::export::from_base64;
use super::i18n::tr;
use super::matching::{hex, read};
use super::{Session, lock, needed, whole};
use crate::hosts::base64;

/// The most filaments a file's colours are given, with those there are
/// (`g_max_color`).
pub(super) const MOST: usize = 16;

/// What the page has read of the pictures of the object it asks about last.
#[derive(Default)]
pub(super) struct Seen(Mutex<Option<Kept>>);

struct Kept {
    /// The project's number and the object's.
    of: (u32, u64),
    /// In the order of [`coverings_of`].
    pictures: Vec<Option<Decoded>>,
    /// What the object looks like with them, once it was asked for: then
    /// the pictures themselves are let go of.
    looks: Option<Looks>,
}

/// The colours of an object's file.
fn looks_of(model: &Model, object: u64) -> Looks {
    (model.objects().iter())
        .find(|held| held.id() == object)
        .map_or_else(Vec::new, |held| held.file_looks())
}

/// What one group of colours is to be printed in.
#[derive(Clone, Debug, PartialEq)]
enum Wanted {
    /// A filament of the project's, from 1.
    Held(usize),
    /// A new one, in this colour.
    New(String),
}

/// What the dialog's OK asks for.
pub(super) struct Asked {
    pub(super) object: u64,
    pub(super) count: Option<usize>,
    filaments: Vec<Wanted>,
}

/// How many groups were asked for; none for as many as there are.
fn count_of(args: &Value) -> Result<Option<usize>, String> {
    match args.get("count") {
        None | Some(Value::Null) => Ok(None),
        Some(_) => Ok(Some(whole(args, "count")? as usize)),
    }
}

impl Asked {
    /// Reads `object`, `count` and `filaments`, for each group a
    /// number or the colour ("#RRGGBB") of a new one.
    pub(super) fn of(args: &Value, held: usize) -> Result<Self, String> {
        let list = (args.get("filaments").and_then(Value::as_array))
            .ok_or("filaments: a list is needed")?;
        let filaments = (list.iter())
            .map(|one| match (one.as_u64(), one.as_str()) {
                (Some(number), _) if (1..=held as u64).contains(&number) => {
                    Ok(Wanted::Held(number as usize))
                }
                (_, Some(colour)) if read(colour).is_some() => {
                    Ok(Wanted::New(read(colour).map(hex).unwrap_or_default()))
                }
                _ => Err(format!("{one} is no filament of the project and no colour")),
            })
            .collect::<Result<Vec<_>, String>>()?;
        let asked = Self {
            object: whole(args, "object")?,
            count: count_of(args)?,
            filaments,
        };
        let new = asked.new_ones().len();
        if new > 0 && held + new > MOST {
            return Err(tr(
                "Warning: The count of newly added and \ncurrent extruders exceeds 16.",
            ));
        }
        Ok(asked)
    }

    /// The colours of the filaments to add, each once.
    pub(super) fn new_ones(&self) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        for one in &self.filaments {
            if let Wanted::New(colour) = one
                && !found.contains(colour)
            {
                found.push(colour.clone());
            }
        }
        found
    }

    /// The number of each group's filament, the new ones after the `held`.
    pub(super) fn numbers(&self, held: usize) -> Vec<usize> {
        let new = self.new_ones();
        (self.filaments.iter())
            .map(|one| match one {
                Wanted::Held(number) => *number,
                Wanted::New(colour) => {
                    held + 1 + new.iter().position(|other| other == colour).unwrap_or(0)
                }
            })
            .collect()
    }
}

impl Session {
    /// A picture that an object is covered with, for the page to read:
    /// `file_picture { object, at }` answers `{ data }`, its file in base64
    /// or null where there is none, and null past the last. The first one
    /// begins anew.
    pub(super) fn file_picture(&self, args: &Value) -> Result<Value, String> {
        let (of, looks) = self.looks_asked(args)?;
        let at = whole(args, "at")? as usize;
        let all = coverings_of(&looks);
        if at == 0 {
            *lock(&self.seen.0) = (!all.is_empty()).then(|| Kept {
                of,
                pictures: all.iter().map(|_| None).collect(),
                looks: None,
            });
        }
        Ok(all.get(at).map_or(
            Value::Null,
            |picture| json!({ "data": picture.file.as_ref().map(|file| base64(file)) }),
        ))
    }

    /// The pixels of that picture: `file_picture_seen { object, at, data }`,
    /// a PNG in base64.
    pub(super) fn file_picture_seen(&self, args: &Value) -> Result<Value, String> {
        let (of, _) = self.looks_asked(args)?;
        let picture = from_base64(needed(args, "data")?)
            .and_then(|file| Decoded::read(&file))
            .map_err(|why| format!("{} ({why})", tr("This image could not be read.")))?;
        let at = whole(args, "at")? as usize;
        if let Some(kept) = lock(&self.seen.0).as_mut().filter(|kept| kept.of == of)
            && let Some(place) = kept.pictures.get_mut(at)
        {
            *place = Some(picture);
        }
        Ok(Value::Null)
    }

    /// The object a call names, with its project, and what its file looked
    /// like.
    fn looks_asked(&self, args: &Value) -> Result<((u32, u64), Looks), String> {
        let (project, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.file.clone())
        };
        let object = whole(args, "object")?;
        let looks = file.map_or_else(Vec::new, |file| looks_of(&file.model, object));
        Ok(((project, object), looks))
    }

    /// What an object's file looked like, with the pictures that were read.
    pub(super) fn looks_seen(&self, of: (u32, u64), model: &Model) -> Looks {
        let looks = looks_of(model, of.1);
        let mut seen = lock(&self.seen.0);
        let kept = seen.as_mut().filter(|kept| kept.of == of);
        let Some(kept) = kept.filter(|_| !looks.is_empty()) else {
            return looks;
        };
        let pictures = std::mem::take(&mut kept.pictures);
        (kept.looks)
            .get_or_insert_with(|| covered(&looks, &pictures))
            .clone()
    }

    /// The object was asked about.
    pub(super) fn forget_seen(&self) {
        *lock(&self.seen.0) = None;
    }

    /// What the dialog shows of an object (`object`): `{ colours: [{
    /// colour, share, filament }], most, filaments, pictures }`, the colours
    /// put together in `count` groups (none: as many as there are, up to
    /// `most`), each with the number of the filament that looks most like
    /// it; null when its file had no colours. `pictures` are the names of
    /// those that were not read.
    pub(super) fn file_colours(&self, args: &Value) -> Result<Value, String> {
        let (project, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.file.clone())
        };
        let Some(file) = file else {
            return Ok(Value::Null);
        };
        let object = whole(args, "object")?;
        let looks = self.looks_seen((project, object), &file.model);
        if looks.is_empty() {
            return Ok(Value::Null);
        }
        let each = colours_of(&looks);
        let mut held = file.model.filament_colours();
        held.truncate(file.model.filament_count());
        let all = ColourGroups::new(&each, None);
        let most = all.colours.len();
        let groups = match count_of(args)? {
            Some(count) if count < most => ColourGroups::new(&each, Some(count)),
            _ => all,
        };
        let nearest = groups.nearest(
            &held
                .iter()
                .map(|colour| read(colour).unwrap_or([255; 3]))
                .collect::<Vec<_>>(),
        );
        let colours: Vec<Value> = (groups.colours.iter().zip(&groups.shares).zip(nearest))
            .map(|((colour, share), filament)| {
                json!({ "colour": hex(*colour), "share": share, "filament": filament })
            })
            .collect();
        let pictures = coverings_of(&looks);
        let mut pictures: Vec<&String> = pictures.iter().map(|picture| &picture.name).collect();
        pictures.sort_unstable();
        pictures.dedup();
        Ok(json!({
            "colours": colours,
            "most": most,
            "filaments": held,
            "pictures": pictures,
        }))
    }
}

#[cfg(test)]
mod tests;
