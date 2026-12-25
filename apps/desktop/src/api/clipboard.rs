//! "Cut", "Copy" and "Paste" of objects and parts (Selection.cpp
//! `copy_to_clipboard`, `paste_from_clipboard`). What was copied is kept by
//! the session as it was then, so it can be pasted once its objects are
//! gone, and in any of the open projects: in the reference each project's
//! view has a clipboard of its own.

use edge_engine::{Bed, Copied, Model};
use serde_json::{Value, json};

use super::{
    Session,
    edit::{Outcome, ids},
    i18n::tr,
    lock, mixed, whole,
};

/// What a paste is called in the history.
const PASTE: &str = "Paste From Clipboard";

impl Session {
    /// `clip_copy`: copies some copies of objects, or parts of the object
    /// of one.
    pub(super) fn clip_copy(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let model = &stage.file.as_ref().ok_or("the project has no model")?.model;
        let copied = if args.get("parts").is_some() {
            model.copy_parts_out(bed.as_ref(), whole(args, "copy")?, &ids(args, "parts")?)
        } else {
            model.copy_out(bed.as_ref(), &ids(args, "copies")?)
        }
        .map_err(|error| error.to_string())?;
        let answer = json!({ "parts": copied.is_parts(), "names": copied.names() });
        lock(&self.state).clipboard = Some(copied);
        Ok(answer)
    }

    /// The `paste` step of `scene_edit`: objects on a plate, parts into the
    /// object of `copy`.
    pub(super) fn paste(
        &self,
        model: &mut Model,
        bed: Option<&Bed>,
        shown: Option<u32>,
        args: &Value,
    ) -> Result<Outcome, String> {
        let copied = lock(&self.state).clipboard.clone();
        let mut copied: Copied = copied.ok_or("nothing was copied")?;
        let filaments = mixed::colours(model).len().max(1);
        let mut note = Vec::new();
        if let Some((highest, names)) = copied.fit_filaments(filaments) {
            note.push(
                tr("\"%1%\" uses filament %2%, but this project has %3% filament(s). Everything assigned to a missing filament now uses filament 1.")
                    .replace("%2%", &highest.to_string())
                    .replace("%3%", &filaments.to_string())
                    .replace("%1%", &names.join(", ")),
            );
        }
        let failed = |error: edge_engine::Failure| error.to_string();
        let mut outcome = Outcome::named(PASTE);
        if copied.is_parts() {
            outcome.parts = model
                .paste_parts(bed, &copied, whole(args, "copy")?)
                .map_err(failed)?;
        } else {
            let plate = args.get("plate").and_then(Value::as_u64);
            let plate = plate.and_then(|plate| u32::try_from(plate).ok()).or(shown);
            outcome.made = model.paste(bed, &copied, plate).map_err(failed)?;
            note.extend(outcome.beside(model));
        }
        outcome.note = Some(note.join("\n")).filter(|note| !note.is_empty());
        Ok(outcome)
    }
}
