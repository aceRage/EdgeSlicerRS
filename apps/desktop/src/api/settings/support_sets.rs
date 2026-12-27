//! Support sets: support settings kept by name, to be put to work in any
//! project (libslic3r's SupportSet.cpp; Tab.cpp `support_set_create_widget`
//! and SupportSetEditDialog.cpp for the page). A set is a file of its own
//! in the account folder, beside the presets, the same file the reference
//! reads and writes. It names the interface's filament by its type, which
//! becomes a filament of the project when the set is applied.
//!
//! Parts of an object hold a set's values as a support group
//! (support_groups.rs). The reference's list for a second account folder, whose sets are
//! "(shared)", has nothing to list: this app has the one folder.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use edge_config::Settings;
use serde_json::{Map, Value, json};

use super::{
    Book, Described, Session, Setting, checked, give, lock, needs, overrides, pages, preset_values,
    shown, stored, tidy,
};
use crate::api::{
    i18n::{fill, tr},
    menu, needed,
};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 6] = [
    "support_sets",
    "support_set",
    "support_set_apply",
    "support_set_save",
    "support_set_change",
    "support_set_delete",
];

const FOLDER: &str = "support_set";
const TYPE: &str = "support_set";
const VERSION: i64 = 1;
/// The interface printed with what the part is printed with.
const SAME: &str = "same";
const SOLUBLE: &str = "soluble";
pub(super) const INTERFACE_FILAMENT: &str = "support_interface_filament";

/// What a set may hold (`support_set_keys`): the object's and the
/// regions' settings of the category "Support", without those that do not
/// travel (filament numbers, the raft, enforced layers, brims, bridges).
const KEYS: [&str; 89] = [
    "enable_support",
    "object_prime_tower",
    "over_support_flow",
    "over_support_speed",
    "over_support_surfaces",
    "stabilizer_brace_max_span",
    "stabilizer_brace_max_unbraced",
    "stabilizer_bracing",
    "stabilizer_column_length",
    "stabilizer_column_min_height",
    "stabilizer_column_shape",
    "stabilizer_column_width",
    "stabilizer_infill_density",
    "stabilizer_infill_pattern",
    "stabilizer_max_island_width",
    "stabilizer_pillar_base_diameter",
    "stabilizer_pillar_diameter",
    "stabilizer_points_per_ring",
    "stabilizer_rib_grip_from",
    "stabilizer_rib_tine_spacing",
    "stabilizer_ring_spacing",
    "stabilizer_supports",
    "stabilizer_tip_diameter",
    "stabilizer_tip_gap",
    "stabilizer_wall_loops",
    "support_anchor_count",
    "support_anchor_direction",
    "support_anchor_gap",
    "support_anchor_spacing",
    "support_anchor_tip_diameter",
    "support_anchors",
    "support_angle",
    "support_base_pattern",
    "support_base_pattern_spacing",
    "support_bottom_interface_spacing",
    "support_bottom_z_distance",
    "support_critical_regions_only",
    "support_expansion",
    "support_filament_matching",
    "support_fin_depth",
    "support_fin_gap",
    "support_fin_height",
    "support_fin_lean_side_only",
    "support_fin_spacing",
    "support_fin_thickness",
    "support_fin_tine_base_rows",
    "support_fin_tine_depth",
    "support_fin_tine_spacing",
    "support_fin_wall_cutouts",
    "support_fin_wall_spacing",
    "support_fin_walls",
    "support_fins",
    "support_interface_bottom_layers",
    "support_interface_interlock",
    "support_interface_interlock_beam_lines",
    "support_interface_interlock_layers",
    "support_interface_loop_pattern",
    "support_interface_not_for_body",
    "support_interface_nozzle_temperature",
    "support_interface_pattern",
    "support_interface_spacing",
    "support_interface_top_layers",
    "support_ironing",
    "support_ironing_direction",
    "support_ironing_flow",
    "support_ironing_inset",
    "support_ironing_pattern",
    "support_ironing_spacing",
    "support_ironing_speed",
    "support_object_first_layer_gap",
    "support_object_xy_distance",
    "support_on_build_plate_only",
    "support_remove_small_overhang",
    "support_style",
    "support_threshold_angle",
    "support_threshold_overlap",
    "support_top_z_distance",
    "support_type",
    "tree_support_angle_slow",
    "tree_support_branch_angle",
    "tree_support_branch_angle_organic",
    "tree_support_branch_diameter",
    "tree_support_branch_diameter_angle",
    "tree_support_branch_diameter_organic",
    "tree_support_branch_distance",
    "tree_support_branch_distance_organic",
    "tree_support_tip_diameter",
    "tree_support_top_rate",
    "tree_support_wall_count",
];

/// The settings the edit window shows, by its groups.
const EDITED: [(&str, &[&str]); 3] = [
    (
        "Support",
        &["support_type", "support_style", "support_threshold_angle"],
    ),
    (
        "Ironing",
        &[
            "support_ironing",
            "support_ironing_pattern",
            "support_ironing_flow",
            "support_ironing_spacing",
        ],
    ),
    (
        "Advanced",
        &[
            "support_top_z_distance",
            "support_interface_top_layers",
            "support_interface_bottom_layers",
            "support_interface_pattern",
            "support_interface_spacing",
            "support_bottom_interface_spacing",
        ],
    ),
];

const NORMAL_STYLES: [&str; 3] = ["default", "grid", "snug"];
const TREE_STYLES: [&str; 5] = [
    "default",
    "tree_slim",
    "tree_strong",
    "tree_hybrid",
    "organic",
];

/// The filament types always offered for the interface.
const TYPES: [&str; 12] = [
    "PLA", "PETG", "ABS", "ASA", "TPU", "HIPS", "PC", "PA", "PVA", "BVOH", "PET", "PP",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::api) struct Set {
    pub(super) name: String,
    description: String,
    created: String,
    app_version: String,
    /// "same", "soluble" or a filament's type.
    interface_filament: String,
    values: BTreeMap<String, String>,
    file: PathBuf,
}

impl Set {
    /// A set of a file's text; none for what is not one, or is a newer
    /// version's.
    fn of(text: &str) -> Option<Self> {
        let json: Value = serde_json::from_str(text).ok()?;
        let text = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
        if json["type"].as_str().is_some_and(|kind| kind != TYPE)
            || json["version"].as_i64().is_some_and(|at| at > VERSION)
            || text("name").is_empty()
        {
            return None;
        }
        let filament = text("interface_filament_type");
        Some(Self {
            name: text("name"),
            description: text("description"),
            created: text("created"),
            app_version: text("app_version"),
            interface_filament: if filament.is_empty() {
                SAME.to_owned()
            } else {
                filament
            },
            values: (json["values"].as_object().into_iter().flatten())
                .filter(|(key, _)| KEYS.contains(&key.as_str()))
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect(),
            file: PathBuf::new(),
        })
    }

    /// The file's text, as the reference lays it out.
    fn text(&self) -> Result<String, String> {
        let json = json!({
            "app_version": self.app_version,
            "created": self.created,
            "description": self.description,
            "interface_filament_type": self.interface_filament,
            "name": self.name,
            "type": TYPE,
            "values": self.values,
            "version": VERSION,
        });
        let two = serde_json::to_string_pretty(&json).map_err(|error| error.to_string())?;
        // Four spaces a level where serde_json has two.
        Ok((two.lines())
            .map(|line| {
                let bare = line.trim_start_matches(' ');
                format!("{}{bare}\n", " ".repeat(2 * (line.len() - bare.len())))
            })
            .collect())
    }
}

/// The sets of a folder by name, capitals not counting; a file that is not
/// one is passed over, and so is a second one of a name.
fn sets_in(folder: &Path) -> Vec<Set> {
    let mut files: Vec<PathBuf> = (std::fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    let mut sets: Vec<Set> = Vec::new();
    for file in files {
        let Some(set) = (std::fs::read_to_string(&file).ok()).and_then(|text| Set::of(&text))
        else {
            continue;
        };
        if sets.iter().all(|held| held.name != set.name) {
            sets.push(Set { file, ..set });
        }
    }
    sets.sort_by_key(|set| set.name.to_lowercase());
    sets
}

/// A new file for a set of that name (`sanitize_support_set_filename`,
/// `support_set_file_path`).
fn file_for(folder: &Path, name: &str) -> PathBuf {
    let stem: String = (name.bytes())
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b' ' | b'_' | b'.' | b'-' => char::from(byte),
            _ => '_',
        })
        .collect();
    let stem = match stem.trim() {
        dots if dots.chars().all(|each| each == '.') => "support_set",
        stem => stem,
    };
    let plain = folder.join(format!("{stem}.json"));
    std::iter::once(plain.clone())
        .chain((2..1000).map(|at| folder.join(format!("{stem} ({at}).json"))))
        .find(|path| !path.exists())
        .unwrap_or(plain)
}

/// The type a set names the interface's filament by
/// (`support_set_interface_filament_type`).
fn type_of_interface(settled: &Settings) -> String {
    let slot: usize = (settled.text(INTERFACE_FILAMENT))
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0);
    let Some(at) = slot.checked_sub(1) else {
        return SAME.to_owned();
    };
    let entry = |key: &str| (settled.texts(key).unwrap_or_default().get(at)).cloned();
    if entry("filament_soluble").is_some_and(|soluble| soluble == "1") {
        return SOLUBLE.to_owned();
    }
    (entry("filament_type").filter(|kind| !kind.is_empty())).unwrap_or_else(|| SAME.to_owned())
}

/// The project's filament (from 1) a set's type stands for, none (0) for
/// the part's own, and what to say where it has none of it
/// (`resolve_interface_filament`).
fn interface_filament(kind: &str, settled: &Settings) -> (usize, Option<String>) {
    if kind.is_empty() || kind.eq_ignore_ascii_case(SAME) {
        return (0, None);
    }
    let types = settled.texts("filament_type").unwrap_or_default();
    let solubles = settled.texts("filament_soluble").unwrap_or_default();
    let first = |fits: &dyn Fn(usize, &str) -> bool| {
        (types.iter().enumerate())
            .find(|(at, each)| fits(*at, each))
            .map(|(at, _)| (at + 1, None))
    };
    if kind.eq_ignore_ascii_case(SOLUBLE) {
        return first(&|at, _| solubles.get(at).is_some_and(|soluble| soluble == "1"))
            .or_else(|| {
                first(&|_, each| {
                    each.eq_ignore_ascii_case("PVA") || each.eq_ignore_ascii_case("BVOH")
                })
            })
            .unwrap_or_else(|| {
                let none = tr(
                    "No soluble filament is loaded; the support interface will use the current filament.",
                );
                (0, Some(none))
            });
    }
    // "PLA" is met by "PLA-CF" too, where there is none of that very type.
    let family = format!("{kind}-").to_lowercase();
    first(&|_, each| each.eq_ignore_ascii_case(kind))
        .or_else(|| {
            first(&|_, each| each.len() > family.len() && each.to_lowercase().starts_with(&family))
        })
        .unwrap_or_else(|| {
            let none = tr(
                "No %1% filament is loaded; the support interface will use the current filament.",
            );
            (0, Some(fill(&none, &[&kind])))
        })
}

fn option(key: &str) -> Option<&'static Described> {
    pages(Book::Process).options.get(key)
}

/// A set's value as the pages have it; none for one they do not take.
fn page_value(key: &str, value: &str) -> Option<String> {
    let option = option(key)?;
    checked(
        option,
        &json!(shown(option, &Setting::One(value.to_owned()))),
    )
    .ok()
}

pub(super) fn missing(name: &str) -> String {
    fill(&tr("There is no support set named \"%1%\"."), &[&name])
}

/// A set's settings as a project keeps them, with the project's filament
/// its interface's type stands for (`support_set_apply_to`), and what to
/// say where it has none of it.
pub(super) fn resolved(set: &Set, settled: &Settings) -> (Vec<(String, String)>, Option<String>) {
    let (slot, warning) = interface_filament(&set.interface_filament, settled);
    let mut wanted: Vec<(String, String)> = (set.values.iter())
        .filter(|(key, _)| key.as_str() != INTERFACE_FILAMENT)
        .filter_map(|(key, value)| {
            let value = match option(key) {
                Some(option) => stored(option, &page_value(key, value)?),
                // On no page (`support_interface_loop_pattern`).
                None => value.clone(),
            };
            Some((key.clone(), value))
        })
        .collect();
    wanted.push((INTERFACE_FILAMENT.to_owned(), slot.to_string()));
    (wanted, warning)
}

/// A question for the page to ask before the call is made again.
fn question(title: String, text: String) -> Value {
    json!({ "question": { "title": title, "text": text, "yes": tr("Yes"), "no": tr("No") } })
}

impl Session {
    pub(in crate::api) fn support_sets_json(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "support_sets" => Ok(self.support_sets(None)),
            "support_set" => self.support_set(args),
            "support_set_apply" => self.support_set_apply(args),
            "support_set_save" => self.support_set_save(args),
            "support_set_change" => self.support_set_change(args),
            "support_set_delete" => self.support_set_delete(args),
            _ => Err(format!("there is no call {name}")),
        }
    }

    fn support_set_folder(&self) -> Option<PathBuf> {
        (lock(&self.state).users.dir.as_ref()).map(|dir| dir.join(FOLDER))
    }

    pub(in crate::api) fn support_sets_kept(&self) -> Vec<Set> {
        (self.support_set_folder()).map_or_else(Vec::new, |folder| sets_in(&folder))
    }

    /// The names to pick from, and what has just been done (`note`).
    fn support_sets(&self, note: Option<String>) -> Value {
        let names: Vec<String> = (self.support_sets_kept().into_iter())
            .map(|set| set.name)
            .collect();
        json!({
            // Without an account folder there is nowhere to keep one.
            "kept": self.support_set_folder().is_some(),
            "sets": names,
            "note": note,
        })
    }

    fn support_set_named(&self, args: &Value) -> Result<Set, String> {
        let name = needed(args, "name")?;
        (self.support_sets_kept().into_iter())
            .find(|set| set.name == name)
            .ok_or_else(|| missing(name))
    }

    fn support_set_write(&self, set: &Set) -> Result<(), String> {
        let folder = (self.support_set_folder()).ok_or("there is no folder to keep it in")?;
        std::fs::create_dir_all(&folder)
            .map_err(|error| format!("{}: {error}", crate::api::shown(&folder)))?;
        let file = match set.file.as_os_str().is_empty() {
            true => file_for(&folder, &set.name),
            false => set.file.clone(),
        };
        menu::write_whole(&file, set.text()?.as_bytes())
    }

    /// The project's settings over the reference's defaults.
    pub(super) fn support_settled(&self, args: &Value) -> Result<Settings, String> {
        let (choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.choices.clone(), project.file.clone())
        };
        let basis = self.basis(&choices, file.as_deref())?;
        let settled = edge_engine::settled(
            &basis.chosen,
            &overrides(&choices, &basis),
            basis.project.as_deref(),
        )
        .map_err(|failed| failed.to_string())?;
        let mut complete = edge_config::reference_defaults().clone();
        complete.overlay(&settled);
        Ok(complete)
    }

    /// What the edit window shows of a set (SupportSetEditDialog.cpp).
    fn support_set(&self, args: &Value) -> Result<Value, String> {
        let set = self.support_set_named(args)?;
        let settled = self.support_settled(args)?;
        let described = &pages(Book::Process).json["options"];
        let mut options = Map::new();
        let mut values = Map::new();
        for key in EDITED.iter().flat_map(|(_, keys)| *keys) {
            options.insert((*key).to_owned(), described[*key].clone());
            let value = (set.values.get(*key))
                .and_then(|value| page_value(key, value))
                .or_else(|| {
                    let default = edge_config::reference_defaults().get(key)?;
                    Some(shown(option(key)?, default))
                });
            values.insert((*key).to_owned(), json!(value));
        }
        let mut filaments: Vec<(String, String)> = vec![(SAME.to_owned(), tr("Same as the part"))];
        let mut offer = |label: String, value: &str| {
            if !value.is_empty()
                && (filaments.iter()).all(|(held, _)| !held.eq_ignore_ascii_case(value))
            {
                filaments.push((value.to_owned(), label));
            }
        };
        for kind in settled.texts("filament_type").unwrap_or_default() {
            offer(fill(&tr("%1% (loaded)"), &[kind]), kind);
        }
        for kind in TYPES.into_iter().chain([set.interface_filament.as_str()]) {
            offer(kind.to_owned(), kind);
        }
        let chosen = (filaments.iter())
            .find(|(value, _)| value.eq_ignore_ascii_case(&set.interface_filament))
            .map_or(SAME, |(value, _)| value);
        let offered: Vec<Value> = (filaments.iter())
            .map(|(value, label)| {
                let (slot, warning) = interface_filament(value, &settled);
                let warns = warning.is_some();
                let note = warning.unwrap_or_else(|| match slot {
                    0 => tr("The support interface uses the same filament as the part."),
                    slot => fill(&tr("On this printer that is filament %1%."), &[&slot]),
                });
                json!({ "value": value, "label": label, "note": note, "warns": warns })
            })
            .collect();
        Ok(json!({
            "name": set.name,
            "title": fill(&tr("Edit Support Set - %1%"), &[&set.name]),
            "groups": EDITED
                .iter()
                .map(|(title, keys)| json!({ "title": title, "keys": keys }))
                .collect::<Vec<_>>(),
            "options": options,
            "values": values,
            // The styles each kind of support has (`filter_support_styles`).
            "styles": { "normal": NORMAL_STYLES, "tree": TREE_STYLES },
            "filaments": offered,
            "filament": chosen,
        }))
    }

    /// Copies a set's values into the project's process, over the preset.
    fn support_set_apply(&self, args: &Value) -> Result<Value, String> {
        let set = self.support_set_named(args)?;
        let answers = needs::answers(args)?;
        let (id, mut choices, file, filaments, declined) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
                project.kept_gaps.clone(),
            )
        };
        let asked = Self::asked(args, Book::Process, filaments)?;
        if asked.tool.is_some() {
            return Err("a support set is applied to the plate's process".into());
        }
        let was = choices.clone();
        let basis = self.basis(&choices, file.as_deref())?;
        let mut settled = self.support_settled(&json!({ "project": id }))?;
        let (slot, warning) = interface_filament(&set.interface_filament, &settled);
        let mut wanted: BTreeMap<String, String> = (set.values.iter())
            .filter_map(|(key, value)| Some((key.clone(), page_value(key, value)?)))
            .collect();
        wanted.insert(INTERFACE_FILAMENT.to_owned(), slot.to_string());
        for (key, value) in &wanted {
            if let Some(option) = option(key) {
                settled.insert(key.clone(), Setting::One(stored(option, value)));
            }
        }
        // As after any edit: what the settings need of one another
        // (Tab.cpp `load_config`, `update`), asked where it is a question.
        let unset = edge_engine::Overrides {
            bed_type: choices.bed_type.clone(),
            ..Default::default()
        };
        let preset_style = edge_engine::settled(&basis.chosen, &unset, basis.project.as_deref())
            .ok()
            .and_then(|preset| preset.text("support_style").map(str::to_owned));
        let edit = needs::Edit {
            key: "",
            settled,
            scope: needs::Scope::Global,
            filaments,
            preset_style,
            declined: &declined,
            adaptive: false,
            prints: Vec::new(),
        };
        let outcome = match needs::settle(edit, &answers) {
            Ok(outcome) => outcome,
            Err(question) => return Ok(json!({ "question": question.json("") })),
        };
        wanted.extend(outcome.changes);
        let preset = preset_values(asked, &choices, &basis);
        for (key, value) in wanted {
            if option(&key).is_some() {
                give(&mut choices.over, &preset, key, value);
            }
        }
        tidy(&mut choices);
        let changed = choices.over != was.over;
        {
            let mut state = lock(&self.state);
            let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
            let project = &mut state.projects[at];
            let mut current = project.choices.clone();
            current.over = choices.over;
            if !current.settle_as(&project.choices) {
                project.forget();
            }
            project.choices = current;
            project.kept_gaps.extend(outcome.declined);
        }
        let warns = warning.is_some();
        let note = warning.unwrap_or_else(|| {
            let text = match changed {
                true => tr("Applied \"%1%\". The process preset now shows as modified."),
                false => tr("\"%1%\" is already applied; nothing changed."),
            };
            fill(&text, &[&set.name])
        });
        Ok(json!({
            "settings": self.settings(args, Book::Process)?,
            "note": note,
            "warns": warns,
        }))
    }

    /// Keeps the project's support settings as a set, in place of one of
    /// that name once that is answered.
    fn support_set_save(&self, args: &Value) -> Result<Value, String> {
        let name = needed(args, "name")?.trim();
        if name.is_empty() {
            return Err(tr("A support set needs a name."));
        }
        let held = (self.support_sets_kept().into_iter()).find(|set| set.name == name);
        if held.is_some() && needs::answers(args)?.first() != Some(&true) {
            let text = tr("A support set named \"%1%\" already exists. Replace it?");
            return Ok(question(tr("Save support set"), fill(&text, &[&name])));
        }
        let settled = self.support_settled(args)?;
        let values = KEYS
            .iter()
            .filter_map(|key| {
                let value = settled.get(key)?;
                let text = match option(key) {
                    Some(option) => stored(option, &shown(option, value)),
                    None => settled.text(key)?.to_owned(),
                };
                Some(((*key).to_owned(), text))
            })
            .collect();
        self.support_set_write(&Set {
            name: name.to_owned(),
            description: String::new(),
            created: format!("{}Z", edge_engine::timestamp().replace(" at ", "T")),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            interface_filament: type_of_interface(&settled),
            values,
            file: held.map(|held| held.file).unwrap_or_default(),
        })?;
        Ok(self.support_sets(Some(fill(&tr("Saved \"%1%\"."), &[&name]))))
    }

    /// Writes the edit window's values back to its set. No project is
    /// changed here: with `apply` ("Apply to Groups"), `applied` is what to
    /// say once the page has made the `support_group_apply` edit, where the
    /// project has groups of the set (Tab.cpp `on_support_set_edit`).
    fn support_set_change(&self, args: &Value) -> Result<Value, String> {
        let mut set = self.support_set_named(args)?;
        for (key, value) in args["values"].as_object().into_iter().flatten() {
            let shown_there = EDITED.iter().any(|(_, keys)| keys.contains(&key.as_str()));
            let option = option(key)
                .filter(|_| shown_there)
                .ok_or_else(|| format!("{key} is not a setting of a support set"))?;
            let value = checked(option, value)?;
            set.values.insert(key.clone(), stored(option, &value));
        }
        if let Some(filament) = args["filament"].as_str().filter(|kind| !kind.is_empty()) {
            set.interface_filament = filament.to_owned();
        }
        self.support_set_write(&set)?;
        let text = tr(
            "Saved changes to \"%1%\". The current project is unchanged - use Apply to put them to work.",
        );
        let mut answer = self.support_sets(Some(fill(&text, &[&set.name])));
        if args["apply"].as_bool() == Some(true) {
            let file = {
                let state = lock(&self.state);
                state.projects[state.target(args)?].file.clone()
            };
            if file.is_some_and(|file| super::support_groups::has_group(&file.model, &set.name)) {
                let text =
                    tr("Saved changes to \"%1%\" and applied them to the groups that use it.");
                answer["applied"] = json!(fill(&text, &[&set.name]));
            }
        }
        Ok(answer)
    }

    /// Deletes a set's file, once that is answered.
    fn support_set_delete(&self, args: &Value) -> Result<Value, String> {
        let set = self.support_set_named(args)?;
        if needs::answers(args)?.first() != Some(&true) {
            let text = tr(
                "Delete the support set \"%1%\"? Settings already applied to a project are not affected.",
            );
            return Ok(question(
                tr("Delete support set"),
                fill(&text, &[&set.name]),
            ));
        }
        std::fs::remove_file(&set.file)
            .map_err(|error| format!("{}: {error}", crate::api::shown(&set.file)))?;
        Ok(self.support_sets(Some(fill(&tr("Deleted \"%1%\"."), &[&set.name]))))
    }
}

#[cfg(test)]
mod tests;
