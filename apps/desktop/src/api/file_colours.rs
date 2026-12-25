//! "Obj file Import color" (ObjColorDialog.cpp): the colours a model's file
//! came in, each given a filament the project has or a new one of that
//! colour.
//!
//! The reference asks before the object is there; here it is on the plate
//! first, plain, and stays so when the question is called off. What is
//! chosen is one step of the history, new filaments with it.

use edge_engine::{ColourGroups, colours_of};
use serde_json::{Value, json};

use super::matching::{hex, read};
use super::{Session, lock, whole};

/// The most filaments a file's colours are given, with those there are
/// (`g_max_color`).
pub(super) const MOST: usize = 16;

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
            return Err(super::i18n::tr(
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
    /// What the dialog shows of an object (`object`): `{ colours: [{
    /// colour, share, filament }], most, filaments, pictures }`, the colours
    /// put together in `count` groups (none: as many as there are, up to
    /// `most`), each with the number of the filament that looks most like
    /// it; null when its file had no colours.
    pub(super) fn file_colours(&self, args: &Value) -> Result<Value, String> {
        let file = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].file.clone()
        };
        let Some(file) = file else {
            return Ok(Value::Null);
        };
        let object = whole(args, "object")?;
        let looks = (file.model.objects().iter())
            .find(|held| held.id() == object)
            .map_or_else(Vec::new, |held| held.file_looks());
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
        let mut pictures: Vec<&String> = (looks.iter())
            .flat_map(|(_, look)| &look.pictures)
            .collect();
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
