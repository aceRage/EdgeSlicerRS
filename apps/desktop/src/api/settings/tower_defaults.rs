//! "Use Bambu defaults" at the head of the process's Multimaterial page:
//! the prime tower as Bambu Studio has it for the printer (Tab.cpp
//! `TabPrint::on_tower_defaults`, libslic3r/PrimeTowerDefaults.cpp).
//! Offered on a Bambu Lab printer while its prime tower is on.

use std::collections::BTreeMap;

use edge_config::{Kind as Preset, Settings};
use serde_json::{Value, json};

use super::{Book, Kind, give, needs, pages, preset_values, shown, tidy, tr};
use crate::api::{Session, i18n::fill, lock};

/// The settings of the process that make up its tower
/// (`bambu_default_tower_keys`); what is left out is a choice made for each
/// print (`excluded_tower_keys`).
const KEYS: [&str; 46] = [
    "prime_tower_width",
    "prime_volume",
    "prime_tower_brim_width",
    "wipe_tower_rotation_angle",
    "wipe_tower_bridging",
    "wipe_tower_extra_spacing",
    "wipe_tower_extra_flow",
    "wipe_tower_max_purge_speed",
    "prime_tower_acceleration",
    "prime_tower_line_width",
    "prime_tower_infill_gap",
    "prime_tower_enable_framework",
    "prime_tower_flat_ironing",
    "prime_tower_line_ironing",
    "prime_tower_ironing_speed",
    "prime_tower_feedrate_factor",
    "prime_tower_tail_speed_factor",
    "prime_tower_tail_slowdown_volume",
    "prime_tower_side_scrape",
    "prime_tower_side_scrape_face",
    "prime_tower_side_scrape_length",
    "prime_tower_side_scrape_height",
    "prime_tower_side_scrape_speed",
    "prime_tower_side_scrape_wall_gap",
    "prime_tower_side_scrape_point_spacing",
    "prime_tower_side_scrape_along_length",
    "prime_tower_wipe_speed",
    "prime_tower_wipe_distance",
    "wipe_tower_wall_type",
    "wipe_tower_cone_angle",
    "wipe_tower_extra_rib_length",
    "wipe_tower_rib_width",
    "wipe_tower_fillet_wall",
    "wipe_tower_no_sparse_layers",
    "wipe_tower_sparse_layers_combination",
    "wipe_tower_wall_gap",
    "wipe_tower_stagger_toolchange_start",
    "enable_tower_interface_features",
    "enable_tower_interface_cooldown_during_tower",
    "wipe_tower_interface_temp",
    "wipe_tower_interface_run_in",
    "wipe_tower_interface_extra_prime",
    "wipe_tower_interface_trigger",
    "wipe_tower_run_in_trigger",
    "single_extruder_multi_material_priming",
    "preload_all_filaments",
];

/// A value as the question shows it (`tower_default_value_text`).
fn said(key: &str, value: &str) -> String {
    let option = &pages(Book::Process).options[key];
    let json = &pages(Book::Process).json["options"][key];
    match option.kind {
        Kind::Bool if value == "1" => tr("On"),
        Kind::Bool => tr("Off"),
        Kind::Enum => (option.values.iter())
            .position(|held| held == value)
            .and_then(|at| json["labels"][at].as_str())
            .map_or_else(|| value.to_owned(), tr),
        Kind::Int | Kind::Float => match json["unit"].as_str().filter(|unit| !unit.is_empty()) {
            Some(unit) => format!("{value} {}", tr(unit)),
            None => value.to_owned(),
        },
        _ => value.to_owned(),
    }
}

impl Session {
    /// `tower_defaults`: asks, naming what would change, then sets it over
    /// the process in one go, as the support sets are.
    pub(in crate::api) fn tower_defaults(&self, args: &Value) -> Result<Value, String> {
        let answers = needs::answers(args)?;
        let (id, mut choices, file, filaments) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
            )
        };
        let asked = Self::asked(args, Book::Process, filaments)?;
        if asked.tool.is_some() {
            return Err(tr(
                "Not available while a nozzle's own process is shown. Show the plate's process first.",
            ));
        }
        let basis = self.basis(&choices, file.as_deref())?;
        // The vendors' process the one chosen comes from, else the
        // printer's usual one.
        let source = (basis.profiles.as_deref())
            .and_then(|profiles| {
                let own = (basis.chosen.process.as_ref()).and_then(|(name, preset)| {
                    edge_engine::vendors_own(name, preset, Preset::Process, profiles)
                });
                own.or_else(|| {
                    let usual = basis.printer()?.text("default_print_profile")?;
                    edge_engine::vendors_own(usual, &Settings::default(), Preset::Process, profiles)
                })
            })
            .ok_or_else(|| {
                tr("No Bambu system process was found for this preset or printer, so there are no defaults to apply.")
            })?;
        let now = self.support_settled(&json!({ "project": id }))?;
        let usual = edge_config::reference_defaults();
        let mut wanted = BTreeMap::new();
        let mut lines = String::new();
        for key in KEYS {
            let Some(option) = pages(Book::Process).options.get(key) else {
                continue;
            };
            let value = source.1.get(key).or_else(|| usual.get(key));
            let (Some(value), Some(now)) = (value, now.get(key)) else {
                continue;
            };
            // Bambu Studio's towers have ribs; the profiles do not say so.
            let value = match key {
                "wipe_tower_wall_type" => "rib".to_owned(),
                _ => shown(option, value),
            };
            let now = shown(option, now);
            if now != value {
                let (from, to) = (said(key, &now), said(key, &value));
                lines += &format!("- {}: {from} -> {to}\n", tr(&option.label));
                wanted.insert(key, value);
            }
        }
        let title = tr("Use Bambu defaults");
        if wanted.is_empty() {
            let text = tr("The prime tower already uses Bambu's defaults.");
            return Ok(json!({ "settings": null, "told": { "title": title, "text": text } }));
        }
        let Some(yes) = answers.first() else {
            let mut text = fill(
                &tr(
                    "Set the prime tower to Bambu Studio's defaults for this printer, taken from \"%1%\"?",
                ),
                &[&source.0],
            );
            text += &format!("\n\n{}\n{lines}", tr("These process settings will change:"));
            if wanted.contains_key("wipe_tower_wall_type") {
                text += &format!(
                    "\n{}",
                    tr(
                        "Wall type becomes Rib, Bambu Studio's default: the tower gets four ribs and a nearly square cross-section, so its shape and its footprint on the plate change."
                    )
                );
            }
            text += &format!(
                "\n\n{}\n{}",
                tr(
                    "Filament settings (for example the tower interface temperature and the prime volume) are not changed."
                ),
                tr(
                    "There is no undo: each changed setting gets a revert arrow, and discarding the process changes goes back too."
                )
            );
            return Ok(json!({ "question": {
                "title": title, "text": text, "yes": tr("Apply"), "no": tr("Cancel"),
            } }));
        };
        if !yes {
            return Ok(json!({ "settings": null }));
        }
        let preset = preset_values(asked, &choices, &basis);
        for (key, value) in wanted {
            give(&mut choices.over, &preset, key.to_owned(), value);
        }
        tidy(&mut choices);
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
        }
        Ok(json!({ "settings": self.settings(args, Book::Process)? }))
    }
}
