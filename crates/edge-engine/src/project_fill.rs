//! What a project does not say because it was saved before the setting
//! existed, or by another slicer: it is taken from the printer and the
//! process preset the project is on, as the reference does it
//! (ProjectConfigFill.hpp, called from Snapmaker_Orca.cpp l.3375; its
//! window the same in Preset.cpp `load_external_preset`).
//!
//! The reference's defaults are not the same: a U1's project from before
//! `wipe_tower_material_blocks` would lose the blocks its preset turns on,
//! an X2D's without `auxiliary_fan` its auxiliary fan.
//!
//! As there, a filament's settings are left at their defaults, and a preset
//! that is not among the vendors' (a person's own that names none it
//! inherits) fills nothing.

use std::path::Path;

use edge_config::{
    Kind, Settings, Value, Vendor, preset_options, reference_defaults,
    variants::{PER_NOZZLE_PROCESS_KEYS, PRINT_WIDE_PROCESS_KEYS, PRINTER_EXTRUDER_VARIANT_KEYS},
};

/// Never taken from a preset, of the settings one holds
/// (ProjectConfigFill.hpp `project_config_fill_skip_keys`; the rest of
/// those are not a preset's, [`preset_options`]): how the lists by extruder
/// are laid out, which nozzles are fitted, and where a printer is reached.
pub(crate) const NOT_TAKEN: [&str; 21] = [
    "extruder_variant_list",
    "physical_extruder_map",
    "print_extruder_id",
    "print_extruder_variant",
    "printer_extruder_id",
    "printer_extruder_variant",
    "process_extruder_values",
    "default_nozzle_volume_type",
    "extruder_nozzle_volume_type",
    "print_host",
    "print_host_webui",
    "printhost_apikey",
    "printhost_authorization_type",
    "printhost_cafile",
    "printhost_password",
    "printhost_port",
    "printhost_ssl_ignore_revoke",
    "printhost_user",
    "host_type",
    "bbl_use_printhost",
    "flashforge_serial_number",
];

pub(crate) fn entries(value: &Value) -> Vec<String> {
    match value {
        Value::One(one) => vec![one.clone()],
        Value::Many(list) => list.clone(),
    }
}

/// Whether every entry is the reference's default, as a number where both
/// are: a setting it has no default for is none that changes a print.
fn is_default(key: &str, value: &Value) -> bool {
    let Some(default) = reference_defaults().unnoted(key).map(entries) else {
        return true;
    };
    let same = |own: &str, default: &str| match (own.parse::<f64>(), default.parse::<f64>()) {
        (Ok(own), Ok(default)) => own == default,
        _ => own == default,
    };
    entries(value) == default
        || (entries(value).iter())
            .all(|own| same(own.trim(), default.first().map_or("", |first| first.trim())))
}

/// Which extruder and which of its nozzles each entry of a preset's lists
/// is for.
pub(crate) fn slots(settings: &Settings, of: &str) -> Vec<(String, String)> {
    let texts = |key: String| (settings.unnoted(&key)).map_or_else(Vec::new, entries);
    let ids = texts(format!("{of}_extruder_id"));
    let variants = texts(format!("{of}_extruder_variant"));
    if ids.len() != variants.len() {
        return Vec::new();
    }
    ids.into_iter().zip(variants).collect()
}

/// A list by extruder and nozzle as laid out for `theirs`, laid out for
/// `ours`: the same nozzle's entry, else the same extruder's first. Where
/// the project has no layout, each extruder's first.
///
/// The reference copies the list as it is, so that the entries fall to
/// other nozzles where the two layouts are not the same.
pub(crate) fn laid_out(
    list: &[String],
    theirs: &[(String, String)],
    ours: &[(String, String)],
) -> Vec<String> {
    if list.len() != theirs.len() || theirs == ours {
        return list.to_vec();
    }
    if ours.is_empty() {
        return (theirs.iter().enumerate())
            .filter(|(at, slot)| theirs[..*at].iter().all(|before| before.0 != slot.0))
            .map(|(at, _)| list[at].clone())
            .collect();
    }
    (ours.iter())
        .map(|slot| {
            let at = (theirs.iter().position(|own| own == slot))
                .or_else(|| theirs.iter().position(|own| own.0 == slot.0))
                .unwrap_or(0);
            list[at].clone()
        })
        .collect()
}

/// The vendor that has `preset`, and the preset. Whether a vendor's index
/// names it at all is looked at first (as `nozzle_process::lists`: opening
/// a vendor reads far more).
pub(crate) fn find(profiles: &Path, kind: Kind, preset: &str) -> Option<(Vendor, Settings)> {
    for vendor in Vendor::list(profiles).ok()? {
        if !crate::nozzle_process::lists(profiles, &vendor, preset) {
            continue;
        }
        let Ok(vendor) = Vendor::open(profiles, &vendor) else {
            continue;
        };
        if vendor.has(kind, preset) {
            let settings = vendor.resolve(kind, preset).ok()?;
            return Some((vendor, settings));
        }
    }
    None
}

/// The vendor's preset of this kind the project is on: the one it names,
/// or for a person's own the one that inherits
/// (`resolve_project_system_preset_name`).
fn vendors_own(project: &Settings, kind: Kind) -> Option<String> {
    let (at, named) = match kind {
        Kind::Process => (0, "print_settings_id"),
        _ => (
            crate::regions::filaments_in(project) + 1,
            "printer_settings_id",
        ),
    };
    let group = project.texts("inherits_group").unwrap_or_default();
    let whole = group.len() == crate::regions::filaments_in(project) + 2;
    (whole.then(|| group[at].as_str()))
        .filter(|parent| !parent.is_empty())
        .or_else(|| project.text(named))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// Fills in what `project` does not say of its printer and its process,
/// each where it is asked for: one chosen in its place says all of its kind
/// itself. Returns what the person should be told: the settings that came
/// out other than the reference's default for them.
pub(crate) fn fill(
    project: &mut Settings,
    profiles: &Path,
    printer: bool,
    process: bool,
) -> Vec<String> {
    let mut notes = Vec::new();
    for (kind, of, what, asked) in [
        (Kind::Machine, "printer", "printer", printer),
        (Kind::Process, "print", "process", process),
    ] {
        let missing: Vec<&str> = preset_options(kind)
            .filter(|key| !NOT_TAKEN.contains(key) && project.unnoted(key).is_none())
            .collect();
        if !asked || missing.is_empty() {
            continue;
        }
        let Some(name) = vendors_own(project, kind) else {
            continue;
        };
        let Some((_, preset)) = find(profiles, kind, &name) else {
            continue;
        };
        let (theirs, ours) = (slots(&preset, of), slots(project, of));
        // A process's lists laid out for other flows than the project's say
        // nothing for it.
        const FLOWS: &str = "process_flow_support";
        let other_flows = kind == Kind::Process
            && (project.unnoted(FLOWS).zip(preset.unnoted(FLOWS)))
                .is_some_and(|(own, preset)| entries(own) != entries(preset));
        let mut said = Vec::new();
        for key in missing {
            let by_nozzle = match kind {
                Kind::Machine => PRINTER_EXTRUDER_VARIANT_KEYS.contains(&key),
                _ => {
                    PER_NOZZLE_PROCESS_KEYS.contains(&key) || PRINT_WIDE_PROCESS_KEYS.contains(&key)
                }
            };
            let Some(value) = preset.unnoted(key).filter(|_| !(by_nozzle && other_flows)) else {
                continue;
            };
            let value = match value {
                Value::Many(list) if by_nozzle => Value::Many(laid_out(list, &theirs, &ours)),
                value => value.clone(),
            };
            if !is_default(key, &value) {
                said.push(key);
            }
            project.insert(key, value);
        }
        if !said.is_empty() {
            notes.push(format!(
                "the project does not say {}, which its {what} preset \"{name}\" sets: taken from the preset",
                said.join(", ")
            ));
        }
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profiles() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles")
    }

    fn u1(more: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"filament_diameter": ["1.75"], "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"],
                "printer_settings_id": "Snapmaker U1 (0.4 nozzle)",
                "print_settings_id": "0.20mm Standard @Snapmaker U1 (0.4 nozzle)"{more}}}"#
        ))
        .unwrap()
    }

    /// The blocks a U1's processes turn on, off by default.
    const BLOCKS: &str = "wipe_tower_material_blocks";

    #[test]
    fn what_an_older_project_does_not_say_is_as_its_presets_have_it() {
        let mut project = u1("");
        let notes = fill(&mut project, &profiles(), true, true);
        assert_eq!(project.text(BLOCKS), Some("1"));
        // A default's value goes unsaid.
        assert!(notes.iter().any(|note| note.contains(BLOCKS)), "{notes:?}");
        assert!(!notes.iter().any(|note| note.contains("spiral_mode")));
        assert_eq!(project.text("spiral_mode"), Some("0"));
        // How a printer is reached is not the project's.
        assert_eq!(project.text("host_type"), None);

        // What it says stays.
        let mut project = u1(r#", "wipe_tower_material_blocks": "0""#);
        fill(&mut project, &profiles(), true, true);
        assert_eq!(project.text(BLOCKS), Some("0"));

        // A process chosen in place of its own says the rest itself.
        let mut project = u1("");
        fill(&mut project, &profiles(), true, false);
        assert_eq!(project.text(BLOCKS), None);
        assert!(project.text("extruder_clearance_dist_to_rod").is_some());
    }

    #[test]
    fn a_persons_own_preset_goes_by_the_one_it_inherits() {
        let own = r#", "inherits_group": ["0.20mm Standard @Snapmaker U1 (0.4 nozzle)", "", ""]"#;
        for (group, blocks) in [(own, Some("1")), ("", None)] {
            let mut project = u1(group);
            project.insert("print_settings_id", Value::One("Mine".into()));
            fill(&mut project, &profiles(), true, true);
            assert_eq!(project.text(BLOCKS), blocks);
        }
    }

    #[test]
    fn a_list_by_nozzle_goes_to_the_nozzles_it_is_for() {
        let slots = |text: &str| -> Vec<(String, String)> {
            (text.split(' ').filter(|slot| !slot.is_empty()))
                .map(|slot| (slot[..1].to_owned(), slot[1..].to_owned()))
                .collect()
        };
        let list = ["a", "b", "c", "d"].map(str::to_owned);
        for (ours, wanted) in [
            ("1S 1H 2S 2H", "abcd"),
            ("1S 2S", "ac"),
            ("1S 1H 1T 2H", "abad"),
            // No layout: one for each extruder.
            ("", "ac"),
        ] {
            let got = laid_out(&list, &slots("1S 1H 2S 2H"), &slots(ours));
            assert_eq!(got.concat(), wanted, "{ours}");
        }
        // One entry for all of them.
        assert_eq!(laid_out(&list[..1], &slots("1S 1H"), &slots("1S")), ["a"]);
    }

    /// An X2D's project from before the setting keeps its auxiliary fan.
    #[test]
    fn a_job_is_filled_where_the_profiles_are_known() {
        let mut settings = Settings::default();
        for (key, value) in [
            ("printer_settings_id", "Bambu Lab X2D 0.4 nozzle"),
            ("machine_start_gcode", "G28"),
        ] {
            settings.insert(key, Value::One(value.into()));
        }
        let cube =
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]));
        for (profiles, lone, fan) in [
            (Some(profiles()), false, "1"),
            (None, false, "0"),
            // A bare model is no project.
            (Some(profiles()), true, "0"),
        ] {
            let mut loaded =
                crate::load::lone(std::path::Path::new("cube.stl"), cube.clone()).unwrap();
            loaded.settings = Some(settings.clone());
            loaded.lone = lone;
            let overrides = crate::Overrides {
                profiles,
                ..Default::default()
            };
            let job = crate::job::prepare(loaded, &crate::Chosen::default(), &overrides).unwrap();
            assert_eq!(job.settings.text("auxiliary_fan"), Some(fan));
            assert_eq!(
                job.remarks
                    .iter()
                    .any(|remark| remark.contains("auxiliary_fan")),
                fan == "1",
                "{:?}",
                job.remarks
            );
        }
    }
}
