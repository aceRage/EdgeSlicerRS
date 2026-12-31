//! A project opened again stands on the presets it was saved with, what was
//! changed in them set over them (PresetBundle.cpp `load_config_file_config`:
//! the project's settings are loaded into the presets its file names, which
//! are then edited ones). So its lists of processes, filaments and nozzles
//! can be used as before it was closed, and each change is marked and can be
//! put back.
//!
//! Only where nothing of the print changes by it: the settings a slice gets
//! are settled both ways, and a project one of whose values the presets
//! with the pages' options over them cannot say stays on its own settings
//! as a whole, as before.

use edge_config::{Kind, Settings, Value};

use super::super::settings::{flows::switches_of, kept, overrides};
use super::super::{Choices, File, Session, flushing, lock, presets::inside_of};

/// What says where settings come from, not how anything is printed.
const NAMES: [&str; 17] = [
    "compatible_printers",
    "compatible_printers_condition",
    "compatible_printers_condition_cummulative",
    "compatible_prints",
    "compatible_prints_condition",
    "different_settings_to_system",
    "filament_ids",
    "filament_settings_id",
    "from",
    "inherits",
    "inherits_group",
    "name",
    "print_compatible_printers",
    "print_settings_id",
    "printer_settings_id",
    "upward_compatible_machine",
    "version",
];

/// The settings two settled sets differ in, but for the names. One is one
/// of the reference's options; a profile's other lines (its description,
/// what it was once called) are none.
fn differing(a: &Settings, b: &Settings) -> Vec<String> {
    let defaults = edge_config::reference_defaults();
    (defaults.iter())
        .filter(|(key, _)| !NAMES.contains(key))
        .filter(|(key, default)| {
            // "nil" is as much as not saying.
            let unsaid = items(default).into_iter().next().unwrap_or_default();
            let of = |settings: &Settings| {
                let mut items = items(settings.get(key).unwrap_or(default));
                for item in &mut items {
                    if item == "nil" {
                        item.clone_from(&unsaid);
                    }
                }
                items
            };
            !alike(of(a), of(b))
        })
        .map(|(key, _)| key.to_owned())
        .collect()
}

/// A value's texts, as they are compared: one line of several may begin
/// with the break before it, and a break may be written out.
fn items(value: &Value) -> Vec<String> {
    let plain = |text: &str| text.replace("\\n", "\n").trim().to_owned();
    match value {
        Value::One(text) => vec![plain(text)],
        Value::Many(items) => items.iter().map(|item| plain(item)).collect(),
    }
}

/// Whether two values say the same: one that is the same for each filament
/// may be written once or for each, a point as one text or as its two
/// numbers.
fn alike(mut a: Vec<String>, mut b: Vec<String>) -> bool {
    let nothing = |list: &[String]| list.iter().all(String::is_empty);
    if nothing(&a) && nothing(&b) {
        return true;
    }
    if a.join(",") == b.join(",") {
        return true;
    }
    let longest = a.len().max(b.len());
    for list in [&mut a, &mut b] {
        if let [only] = list.as_slice() {
            *list = vec![only.clone(); longest];
        }
    }
    edge_config::user::same(&Value::Many(a), &Value::Many(b))
}

impl Session {
    /// Puts a project just opened, on its own settings, on the presets it
    /// was saved with; whether it did.
    pub(in crate::api) fn stand_on_presets(&self, id: u32) -> Result<bool, String> {
        let (choices, file) = {
            let state = lock(&self.state);
            let Some(at) = state.index_of(id) else {
                return Ok(false);
            };
            let project = &state.projects[at];
            (project.choices.clone(), project.file.clone())
        };
        let Some(file) = file.filter(|file| file.settings.is_some()) else {
            return Ok(false);
        };
        if choices.from_presets {
            return Ok(false);
        }
        let Some((to, enable)) = self.standing(&choices, &file) else {
            return Ok(false);
        };
        if !enable.is_empty() {
            self.show_filaments(&enable);
        }
        let mut state = lock(&self.state);
        let Some(at) = state.index_of(id) else {
            return Ok(false);
        };
        let project = &mut state.projects[at];
        // Changed since it was looked at.
        if project.choices != choices {
            return Ok(false);
        }
        // "Keep project values" finds it on its own settings again.
        if let Some(put_back) = &mut project.put_back {
            put_back.before = to.machine.clone().map(|on| (choices, on));
        }
        project.choices = to;
        project.baseline = project.choices.clone();
        Ok(true)
    }

    /// The presets a project was saved with and what is set over them, and
    /// the filaments to show in the lists; none where they are not all
    /// known, or cannot say all the project does.
    fn standing(&self, choices: &Choices, file: &File) -> Option<(Choices, Vec<String>)> {
        let saved = file.settings.as_deref()?;
        let text = |key: &str| saved.text(key).filter(|name| !name.is_empty());
        let machine = text("printer_settings_id")?.to_owned();
        // Of a printer that was added: another is not among the lists.
        let base = self.system_printer(&machine);
        let vendor = (self.installed().into_iter())
            .find(|model| model.machines.iter().any(|own| own.name == base))
            .map(|model| model.vendor)?;
        let shelf = self.shelf(&vendor).ok()?;
        // A preset the vendor has renamed since is the one it is now.
        let now = |kind: Kind, name: &str| -> Option<String> {
            if self.is_users(kind, name) || inside_of(&choices.inside, kind, name).is_some() {
                return Some(name.to_owned());
            }
            let preset = shelf.resolve(kind, name).ok()?;
            Some(preset.text("name").unwrap_or(name).to_owned())
        };
        let process = now(Kind::Process, text("print_settings_id")?)?;
        let filaments = (saved.texts("filament_settings_id")?.iter())
            .map(|name| now(Kind::Filament, name))
            .collect::<Option<Vec<String>>>()?;
        if filaments.is_empty() {
            return None;
        }
        let offered = self.offered_in(&shelf, &machine, &choices.inside);
        if !offered.all_processes().contains(&process.as_str()) {
            return None;
        }
        let shown = offered.all_filaments();
        let mut enable = Vec::new();
        for name in &filaments {
            if shown.contains(&name.as_str()) || enable.contains(name) {
                continue;
            }
            // One not ticked in "Filament Selection" is ticked now.
            if !shelf.knows(Kind::Filament, name)
                || !self.fits_in(&shelf, Kind::Filament, name, &machine, &choices.inside)
            {
                return None;
            }
            enable.push(name.clone());
        }
        let own = self.basis(choices, Some(file)).ok()?;
        let settle = |choices: &Choices, basis: &super::super::settings::Basis| {
            let over = overrides(choices, basis);
            edge_engine::settled(&basis.chosen, &over, basis.project.as_deref()).ok()
        };
        let was = settle(choices, &own)?;
        let mut to = Choices {
            from_presets: true,
            vendor: Some(vendor),
            machine: Some(machine),
            process: Some(process),
            filaments,
            bed_type: (choices.bed_type.clone())
                .or_else(|| was.text("curr_bed_type").map(str::to_owned)),
            flushing: flushing::Multiplier::Own,
            over: Default::default(),
            filament_over: Vec::new(),
            printer_over: Default::default(),
            ..choices.clone()
        };
        // Values of its own for each nozzle or size, or none over a preset
        // that has them.
        let mut basis = self.basis(&to, Some(file)).ok()?;
        let (has, own) = (switches_of(basis.flows().0), switches_of(&was));
        if has != own {
            let off = |(name, _): &(String, String)| (name.clone(), "0".to_owned());
            to.over.extend(has.iter().map(off));
            to.over.extend(own);
            basis = self.basis(&to, Some(file)).ok()?;
        }
        let changes = kept::set_over_presets(&was, &settle(&to, &basis)?, to.filaments.len());
        to.over.extend(changes.process);
        to.filament_over = changes.filaments;
        to.printer_over = changes.printer;
        // With as many extruders as the project has.
        let basis = self.basis(&to, Some(file)).ok()?;
        let left = differing(&was, &settle(&to, &basis)?);
        left.is_empty().then_some((to, enable))
    }

    /// Ticks filaments of a vendor's in "Filament Selection"'s list, where
    /// one was made.
    fn show_filaments(&self, names: &[String]) {
        let mut state = lock(&self.state);
        if state.store.data.filaments.is_some() {
            super::keep(&mut state, |data| {
                if let Some(section) = &mut data.filaments {
                    section.extend(names.iter().cloned());
                }
            });
        }
    }
}

#[cfg(test)]
#[path = "standing/tests.rs"]
mod tests;
