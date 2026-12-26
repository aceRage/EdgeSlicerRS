//! What is asked before curved tops run on a print head no curved print has
//! checked (Plater.cpp `confirm_curved_tops_head_before_slice`): once for a
//! printer preset and its head's values, when "Slice" is pressed. The
//! answer is kept with the app's own settings, as the reference keeps it
//! (`curved_tops_acknowledged`), never with a preset or a project: nobody
//! else's answer comes along with a file.

use edge_engine::Overrides;
use edge_engine::tops::limits::Accepted;
use edge_engine::tops::risk::Risk;
use serde_json::{Value, json};

use super::settings::{Basis, overrides};
use super::store::Data;
use super::{Choices, File, Session, i18n::tr, lock};

/// The heads accepted so far. A developer's overrides
/// (`curved_tops_dev_*`) do not act here, whatever Preferences say: the
/// engine tells of any that are set.
pub(super) fn accepted(data: &Data) -> Accepted {
    Accepted {
        heads: data.curved_tops.keys().cloned().collect(),
        ..Accepted::default()
    }
}

/// What has to be accepted before `file` is sliced with these choices.
pub(super) fn outstanding(
    choices: &Choices,
    basis: &Basis,
    file: &File,
    accepted: &Accepted,
) -> Option<Risk> {
    let overrides = Overrides {
        profiles: None,
        ..overrides(choices, basis)
    };
    // What cannot be settled or read is said when slicing.
    let settled = edge_engine::settled(&basis.chosen, &overrides, basis.project.as_deref()).ok()?;
    if !file.model.has_curved_tops(&settled) {
        return None;
    }
    Risk::of(&settled, accepted).ok().flatten()
}

/// The question, in the reference's words.
pub(super) fn question(risk: &Risk) -> String {
    let fill = |text: &str, with: &[&str]| {
        let whole = tr(text);
        (with.iter()).fold(whole, |said, with| said.replacen("%s", with, 1))
    };
    let of = match risk.own {
        true => tr("your own values from the printer settings"),
        false => tr("an EdgeSlicer estimate"),
    };
    [
        tr("Curved tops is experimental on this printer."),
        fill(
            "The print head clearance for %s is %s and has not been checked on a real print. If it is wrong, the silicone sock, a fan duct, the bed probe or a second nozzle can hit the part.",
            &[&risk.printer, &of],
        ),
        fill(
            "Nozzle stands %s mm below the lowest head part; curved surfaces may rise %s mm, slope up to %s degrees.",
            &[
                &format!("{:.2}", risk.lowest),
                &format!("{:.2}", risk.rise),
                &format!("{:.1}", risk.angle),
            ],
        ),
        tr(
            "The head contact check still runs on every slice and stops the export when it finds a contact. Watch the first print. The values are in Printer settings > Basic information > Head clearance.",
        ),
        tr(
            "This is asked once for this printer preset and these values; changing a value asks again.",
        ),
    ]
    .join("\n\n")
}

impl Session {
    /// What is outstanding for the project `args` name.
    fn risk(&self, args: &Value) -> Result<Option<Risk>, String> {
        let (id, file, choices, accepted) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let Some(file) = project.file.clone() else {
                return Ok(None);
            };
            let accepted = accepted(&state.store.data);
            (project.id, file, project.choices.clone(), accepted)
        };
        let (choices, basis) = self.fitted(id, choices, Some(&file))?;
        Ok(outstanding(&choices, &basis, &file, &accepted))
    }

    /// The question to ask before a project is sliced; null where there is
    /// none.
    pub(super) fn curved_tops_risk(&self, args: &Value) -> Result<Value, String> {
        Ok(self.risk(args)?.map_or(Value::Null, |risk| {
            json!({
                "key": risk.key,
                "title": tr("Curved tops on an unverified print head"),
                "text": question(&risk),
                "ok": tr("I understand the risk, continue"),
                "cancel": tr("Cancel"),
            })
        }))
    }

    /// Keeps the answer to that question: `key` is what was asked about.
    pub(super) fn curved_tops_accept(&self, args: &Value) -> Result<Value, String> {
        let asked = (args.get("key").and_then(Value::as_str)).ok_or("no head was named")?;
        // Only what stands to be accepted now: a value may have changed
        // since it was asked.
        if self.risk(args)?.is_none_or(|risk| risk.key != asked) {
            return Err("the print head's values have changed since; slice again".into());
        }
        lock(&self.state).store.change(|data| {
            (data.curved_tops).insert(asked.to_owned(), edge_engine::timestamp());
        })?;
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests;
