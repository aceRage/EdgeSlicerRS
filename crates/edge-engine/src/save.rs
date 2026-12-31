//! Saving a model as a project file the reference opens as its own: what
//! it holds as it stands, its settings, and everything its file carried
//! that it does not change (`edge_3mf::write`).

use std::path::Path;

use edge_3mf::{Instance, InstanceRef, Object, Plate, Project};
use edge_config::{Kind, Settings, Value};

use super::{Bed, Model};
use crate::{Failure, load::plate_origin};

/// The settings a project is saved with.
#[derive(Clone, Debug)]
pub enum Saving {
    /// The settings its file carried, as they were (what would reach a
    /// printer taken out), with the presets the file carried.
    Own,
    /// These settings, complete: [`project_settings`] for presets chosen
    /// here, [`own_settings`] for the file's own with what was set over
    /// them. `presets`: whether the presets the file carried go with it.
    Settings { settings: Settings, presets: bool },
    /// No settings: a model saved before a printer is chosen.
    None,
}

/// What was set by hand over each preset, by the reference's name for
/// each setting: the reference keeps this as `different_settings_to_system`
/// and, when it opens the file, takes every other value of a preset from
/// the preset the file names (Preset.cpp `load_external_preset`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changed {
    pub process: Vec<String>,
    /// Filament 1's first.
    pub filaments: Vec<Vec<String>>,
    pub printer: Vec<String>,
}

/// What a project was saved as.
#[derive(Clone, Debug)]
pub struct Saved {
    /// The file's size.
    pub bytes: u64,
    /// The entries of the package, in order.
    pub entries: Vec<String>,
}

/// The keys a project's settings name besides the options themselves
/// (PresetBundle.cpp `full_fff_config`).
const NAMES: [&str; 9] = [
    "print_settings_id",
    "printer_settings_id",
    "filament_settings_id",
    "filament_ids",
    "different_settings_to_system",
    "inherits_group",
    "compatible_machine_expression_group",
    "compatible_process_expression_group",
    "print_compatible_printers",
];

/// Which nozzle a filament was put on by hand, saved where one was: a
/// toolchanger's tool, or the side of a printer with two nozzles
/// (PartPlate.cpp and PresetBundle.cpp keep them with the project).
const PLACED: [&str; 5] = [
    "filament_nozzle_assignment",
    "filament_side_pin",
    "filament_rack_nozzle_diameter",
    "filament_rack_nozzle_slot",
    "filament_volume_map",
];

/// The nozzles in each extruder's rack, the project's and the printer's
/// own, saved where they say something.
const RACKS: [&str; 2] = [
    "extruder_rack_nozzle_override",
    "extruder_rack_nozzle_diameter",
];

/// The process chosen for each nozzle, for each other size of a rack, and what is changed of single
/// nozzles' processes, saved where there is any (PresetBundle.cpp
/// `set_nozzle_process`, `set_nozzle_process_edits` keep them with the
/// project).
const PROCESSES: [&str; 3] = [
    "nozzle_process_presets",
    "nozzle_slot_process_presets",
    crate::nozzle_edits::KEY,
];

/// A printer's address, its keys and what is for a plugin: a preset's, but
/// not for a file that is passed on.
const NOT_PASSED_ON: [&str; 5] = [
    "print_host",
    "printhost_",
    "plugin",
    "serial_number",
    "inherits",
];

/// Whether `key` is an option of a preset that says something. The
/// reference's G-code, and so the table of its defaults, lists some only
/// where they are used: a filament's own retraction, its values for single
/// nozzles, line widths by nozzle.
fn is_said(key: &str, value: &Value) -> bool {
    let says = |text: &String| !text.trim().is_empty() && text.trim() != "nil";
    let said = match value {
        Value::One(text) => says(text),
        Value::Many(items) => items.iter().any(says),
    };
    said && !NOT_PASSED_ON.iter().any(|part| key.contains(part))
        && [Kind::Process, Kind::Filament, Kind::Machine]
            .into_iter()
            .any(|kind| edge_config::preset_options(kind).any(|option| option == key))
}

/// Whether `key` is one of [`PLACED`], [`RACKS`] or [`PROCESSES`] and says
/// something.
fn is_placed(key: &str, value: &Value) -> bool {
    let Value::Many(items) = value else {
        return false;
    };
    if PROCESSES.contains(&key) || RACKS.contains(&key) {
        return items.iter().any(|name| !name.trim().is_empty());
    }
    PLACED.contains(&key)
        && (items.iter()).any(|item| item.trim().parse::<f64>().is_ok_and(|n| n > 0.0))
}

/// Settings settled here, as a project's file holds them: only the
/// reference's options and the names above (a preset's own `name`,
/// `inherits`, `type` and the like are the preset's, not the project's),
/// and what was set by hand noted for each preset.
pub fn project_settings(settled: &Settings, changed: &Changed) -> Settings {
    let defaults = edge_config::reference_defaults();
    let mut settings = Settings::default();
    for (key, value) in settled.iter() {
        if !(edge_config::reference_knows(key)
            || NAMES.contains(&key)
            || is_placed(key, value)
            || is_said(key, value))
        {
            continue;
        }
        // A value taken from the table of the reference's defaults is in
        // the form its G-code lists it in, escapes and all; a project holds
        // the text itself.
        let value = if defaults.get(key) == Some(value) {
            match value {
                Value::One(text) => Value::One(unescaped(text)),
                Value::Many(items) => {
                    Value::Many(items.iter().map(|item| unescaped(item)).collect())
                }
            }
        } else {
            value.clone()
        };
        settings.insert(key, value);
    }
    edge_config::filaments::list_each(&mut settings);
    // The lists the reference writes only when one of their entries says
    // something (PresetBundle.cpp `add_if_some_non_empty`).
    for key in [
        "inherits_group",
        "compatible_machine_expression_group",
        "compatible_process_expression_group",
        "print_compatible_printers",
    ] {
        if settings
            .texts(key)
            .is_some_and(|items| items.iter().all(String::is_empty))
        {
            settings.remove(key);
        }
    }
    let filaments = settings
        .texts("filament_colour")
        .map_or(1, <[String]>::len)
        .max(changed.filaments.len());
    // As the reference reads it back (PresetBundle.cpp
    // `load_config_file_config`): the process, each filament, the printer.
    let mut groups: Vec<String> = Vec::with_capacity(filaments + 2);
    let join = |keys: &[String]| {
        let mut keys = keys.to_vec();
        keys.sort();
        keys.dedup();
        keys.join(";")
    };
    groups.push(join(&changed.process));
    for filament in 0..filaments {
        groups.push(join(
            changed.filaments.get(filament).map_or(&[], Vec::as_slice),
        ));
    }
    groups.push(join(&changed.printer));
    settings.remove("different_settings_to_system");
    if groups.iter().any(|group| !group.is_empty()) {
        settings.insert("different_settings_to_system", Value::Many(groups));
    }
    settings
}

/// A text with its C-style escapes taken out (Config.cpp
/// `unescape_string_cstyle`).
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// A file's own settings with what was set over them: each setting
/// changed takes its value as `settled` has it, everything else stays as
/// the file has it, and what was changed is added to what the file says
/// was changed over its presets. Where the file holds a filament's values
/// for each kind of nozzle side by side (Bambu Studio's), what was set for
/// a filament goes in all of its own, and the other filaments keep theirs.
pub fn own_settings(own: &Settings, settled: &Settings, changed: &Changed) -> Settings {
    let mut settings = own.clone();
    let keys = changed
        .process
        .iter()
        .chain(changed.filaments.iter().flatten())
        .chain(&changed.printer);
    let slots = edge_config::filaments::nozzle_slots(own).unwrap_or_default();
    let packed: usize = slots.iter().map(Vec::len).sum();
    for key in keys {
        let Some(value) = settled.get(key) else {
            continue;
        };
        let value = match (own.get(key), value) {
            (Some(Value::Many(held)), Value::Many(set))
                if packed > 0
                    && held.len() == packed
                    && set.len() == slots.len()
                    && edge_config::filaments::is_per_filament(key) =>
            {
                let mut held = held.clone();
                let for_all = changed.process.contains(key) || changed.printer.contains(key);
                for (filament, slots) in slots.iter().enumerate() {
                    let own = changed.filaments.get(filament);
                    if for_all || own.is_some_and(|own| own.contains(key)) {
                        for slot in slots {
                            held[*slot].clone_from(&set[filament]);
                        }
                    }
                }
                Value::Many(held)
            }
            _ => value.clone(),
        };
        settings.insert(key.clone(), value);
    }
    let filaments = settings
        .texts("filament_colour")
        .map_or(1, <[String]>::len)
        .max(changed.filaments.len());
    let mut groups: Vec<String> = settings
        .texts("different_settings_to_system")
        .map(<[String]>::to_vec)
        .unwrap_or_default();
    groups.resize(filaments + 2, String::new());
    let mut add = |slot: usize, keys: &[String]| {
        let mut all: Vec<String> = groups[slot]
            .split(';')
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
            .chain(keys.iter().cloned())
            .collect();
        all.sort();
        all.dedup();
        groups[slot] = all.join(";");
    };
    add(0, &changed.process);
    for (filament, keys) in changed.filaments.iter().enumerate().take(filaments) {
        add(filament + 1, keys);
    }
    add(filaments + 1, &changed.printer);
    if groups.iter().any(|group| !group.is_empty()) {
        settings.insert("different_settings_to_system", Value::Many(groups));
    }
    settings
}

impl Saving {
    /// Whether the presets the file carried go with it.
    pub(crate) fn presets(&self) -> bool {
        match self {
            Saving::Own => true,
            Saving::Settings { presets, .. } => *presets,
            Saving::None => false,
        }
    }
}

impl Model {
    /// The model as a project file holds it, laid out for `settings`: each
    /// copy where the reference will read it to be, its plate where that
    /// printer's bed puts it. A bare model is first stood in the middle
    /// of `bed`, on a plate of its own, as slicing puts it.
    pub fn as_project(&self, bed: Option<&Bed>, settings: Option<&Settings>) -> Project {
        let mut model = self.clone();
        if model.bare || model.plates.is_empty() {
            model.settle(bed);
        }
        model.write_histories();
        let count = model.plates.len();
        let origins: Vec<Option<(f64, f64)>> = (0..count)
            .map(|index| plate_origin(index, count, settings).or(model.plates[index].origin))
            .collect();
        let mut objects: Vec<Object> = model
            .objects
            .iter()
            .enumerate()
            .map(|(at, object)| Object {
                id: at as u32 + 1,
                // A model read alone (an STL) goes by its file's name, as
                // the reference names what it loads and as `import` does.
                name: Some(object.name.clone())
                    .filter(|name| !name.is_empty())
                    .or_else(|| {
                        object.kept.is_none().then(|| {
                            self.path
                                .as_deref()
                                .and_then(Path::file_name)
                                .map(|name| name.to_string_lossy().into_owned())
                        })?
                    }),
                filament: object.filament,
                parts: object.shape.parts.clone(),
                instances: object
                    .copies
                    .iter()
                    .map(|copy| {
                        let plate = model.plate_of(copy.id);
                        let held = plate.and_then(|plate| model.plates[plate].origin);
                        let wanted = plate.and_then(|plate| origins[plate]);
                        // Where the plate is where it was read, the copy is
                        // written where it was read, to the bit.
                        let transform = match (held, wanted) {
                            (Some(held), Some(wanted)) if held == wanted => copy.world,
                            (_, Some((x, y))) => copy
                                .local
                                .then(&edge_mesh::Transform::translation([x, y, 0.0])),
                            _ => copy.world,
                        };
                        Instance {
                            transform,
                            printable: copy.printable,
                        }
                    })
                    .collect(),
                kept: object.kept.clone(),
            })
            .collect();
        for object in &mut objects {
            crate::sole_part::to_write(object, settings);
        }
        let plates = model
            .plates
            .iter()
            .map(|plate| {
                // Its pictures go with it while it is as it was read.
                let unchanged = plate.read.as_ref() == Some(&model.stamp(Some(plate.id)));
                let kept = plate.kept.as_ref().map(|kept| {
                    if unchanged || !kept.has_pictures() {
                        kept.clone()
                    } else {
                        std::sync::Arc::new(kept.without_pictures())
                    }
                });
                Plate {
                    id: plate.id,
                    name: plate.name.clone(),
                    first_layer_sequence: plate.first_layer_sequence.clone(),
                    instances: plate
                        .order
                        .iter()
                        .filter_map(|copy| model.find(*copy))
                        .map(|(object, instance)| InstanceRef { object, instance })
                        .collect(),
                    kept,
                }
            })
            .collect();
        Project {
            objects,
            plates,
            settings: settings.cloned(),
            custom_gcode: model.custom_gcode_by_plate(),
            kept: model.kept.clone(),
        }
    }

    /// Says that it is now the project saved at `path`, which is the file
    /// it goes by from then on. An object that went by the name of the
    /// file it came from (an STL's) keeps that name, which is the one it
    /// was saved with.
    pub fn saved_as(&mut self, path: &Path) {
        for at in 0..self.objects.len() {
            if self.objects[at].name.is_empty() {
                self.objects[at].name = self.name_of(at);
            }
        }
        self.path = Some(path.to_owned());
    }

    /// What its file held that saving it as it stands would not keep, as
    /// sentences to ask the person about first; empty when all is kept.
    pub fn save_losses(&self, saving: &Saving) -> Vec<String> {
        let project = self.as_project(None, None);
        edge_3mf::losses(&project, saving.presets() || self.inside.is_some())
    }

    /// The presets its file keeps inside it, and the entries that could
    /// not be read as one.
    pub fn inside_presets(&self) -> (Vec<edge_3mf::InsidePreset>, Vec<edge_3mf::InsideUnread>) {
        self.kept
            .as_ref()
            .map(|kept| kept.inside_presets())
            .unwrap_or_default()
    }

    /// The project's own fees and markup as its file has them, JSON of the
    /// reference's (CostPricing.cpp).
    pub fn pricing(&self) -> Option<&str> {
        self.kept.as_ref()?.pricing()
    }

    /// Says what its own fees and markup are when it is saved: written in
    /// place of those its file has, empty for none.
    pub fn set_pricing(&mut self, text: String) {
        self.pricing = Some(text);
    }

    /// Says which presets are kept inside it when it is saved: written in
    /// place of those its file carried.
    pub fn set_inside(&mut self, presets: Vec<edge_3mf::InsidePreset>) {
        self.inside = Some(std::sync::Arc::new(presets));
    }

    /// Writes it to `path` as a project file, whole or not at all. `bed`
    /// is the printer's, for a bare model that has no place yet.
    /// `Metadata/project_settings.config` as `saving` has it written, and
    /// the settings it holds.
    pub(crate) fn saving_text(
        &self,
        saving: &Saving,
    ) -> Result<(Option<String>, Option<Settings>), Failure> {
        Ok(match saving {
            // Its own settings laid out for filaments changed here.
            Saving::Own if self.filaments_edited => {
                let settings = self
                    .settings
                    .as_deref()
                    .ok_or("the project has no settings of its own to save")?;
                (
                    Some(edge_3mf::settings_text(settings)),
                    Some(settings.clone()),
                )
            }
            Saving::Own => {
                let text = self
                    .kept
                    .as_ref()
                    .and_then(|kept| kept.settings_text())
                    .ok_or("the project has no settings of its own to save")?;
                let settings = self.settings.as_deref().cloned();
                let short = Settings::from_json(text).is_ok_and(|mut own| {
                    own.get("filament_colour").is_some()
                        && edge_config::filaments::fill_colours(&mut own)
                });
                // Short of colours, which it was given as it was opened: as
                // it was, the reference would lose filaments of it.
                let text = match &settings {
                    Some(settings) if short => edge_3mf::settings_text(settings),
                    _ => edge_3mf::own_settings_text(text)?,
                };
                (Some(text), settings)
            }
            Saving::Settings { settings, .. } => (
                Some(edge_3mf::settings_text(settings)),
                Some(settings.clone()),
            ),
            Saving::None => (None, None),
        })
    }

    pub fn save(&self, path: &Path, saving: &Saving, bed: Option<&Bed>) -> Result<Saved, Failure> {
        self.save_as(path, saving, bed, edge_3mf::Layout::Project)
    }

    /// [`Model::save`] laid out as `layout` says: "Export Generic 3MF" is
    /// [`edge_3mf::Layout::Core`].
    pub fn save_as(
        &self,
        path: &Path,
        saving: &Saving,
        bed: Option<&Bed>,
        layout: edge_3mf::Layout,
    ) -> Result<Saved, Failure> {
        let (text, settings) = self.saving_text(saving)?;
        // A bare model is stood in the middle of the printer's bed.
        let own_bed = settings.as_ref().and_then(|settings| {
            edge_gcode::PrintSettings::from_settings(settings)
                .ok()?
                .bed
                .map(Bed::of)
        });
        let project = self.as_project(bed.or(own_bed.as_ref()), settings.as_ref());
        let filaments = settings
            .as_ref()
            .and_then(|settings| settings.texts("filament_colour").map(<[String]>::len))
            .unwrap_or(1);
        let save = edge_3mf::Save {
            project: &project,
            settings: text,
            presets: saving.presets(),
            inside: self.inside.as_deref().map(Vec::as_slice),
            filaments,
            pricing: self.pricing.as_deref(),
        };
        let written = edge_3mf::write_as(&save, path, layout)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Saved {
            bytes: written.bytes,
            entries: written.entries,
        })
    }

    /// "Export Bambu 3MF" (Plater.cpp `export_bambu_3mf`): the project as
    /// [`Model::save`] writes it, in the form Bambu Studio reads as a
    /// project of its own (`edge_3mf::write_bambu`), and what its settings
    /// lost and how they were changed on the way.
    pub fn save_bambu(
        &self,
        path: &Path,
        saving: &Saving,
        bed: Option<&Bed>,
    ) -> Result<(Saved, edge_config::bambu::Report), Failure> {
        let (mut text, mut settings) = self.saving_text(saving)?;
        // What only Bambu Studio has goes back as its project had it.
        if let (Saving::Settings { .. }, Some(settings), Some(opened)) =
            (saving, &mut settings, self.settings.as_deref())
        {
            edge_config::bambu::carry(opened, settings);
            text = Some(edge_3mf::settings_text(settings));
        }
        let own_bed = settings.as_ref().and_then(|settings| {
            edge_gcode::PrintSettings::from_settings(settings)
                .ok()?
                .bed
                .map(Bed::of)
        });
        let project = self.as_project(bed.or(own_bed.as_ref()), settings.as_ref());
        let filaments = settings
            .as_ref()
            .and_then(|settings| settings.texts("filament_colour").map(<[String]>::len))
            .unwrap_or(1);
        let save = edge_3mf::Save {
            project: &project,
            settings: text,
            presets: saving.presets(),
            inside: self.inside.as_deref().map(Vec::as_slice),
            filaments,
            pricing: self.pricing.as_deref(),
        };
        let (written, report) = edge_3mf::write_bambu(&save, path, edge_3mf::Layout::Project)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok((
            Saved {
                bytes: written.bytes,
                entries: written.entries,
            },
            report,
        ))
    }
}
