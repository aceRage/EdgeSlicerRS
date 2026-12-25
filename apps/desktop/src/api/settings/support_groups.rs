//! Support groups: parts of an object whose supports have an interface of
//! their own, under a name (SupportGroupsDialog.cpp; GUI_Factories.cpp
//! `append_menu_items_support_group`, `assign_support_group`). The values
//! are the parts' own, so a project carries them; the name is the label
//! kept with them (`support_group`), and where a support set has that very
//! name the group is of the set.
//!
//! The session answers what the window shows (`support_groups`); every
//! change is a `scene_edit`, one step of the undo history.

use edge_config::Settings;
use edge_engine::{Bed, Model, PartKind, SettingChange};
use serde_json::{Value, json};

use super::{
    Book, Session,
    items::{global, laid_over},
    lock, pages, shown, stored,
    support_sets::{INTERFACE_FILAMENT, Set, missing, resolved},
};
use crate::api::{
    i18n::{fill, tr},
    needed,
};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 1] = ["support_groups"];

/// The `scene_edit` operations made here.
pub(in crate::api) const OPS: [&str; 5] = [
    "support_group_set",
    "support_group_rename",
    "support_group_delete",
    "support_group_reapply",
    "support_group_apply",
];

/// The key of a part's group.
const GROUP: &str = "support_group";

/// What a group holds (PrintConfig.cpp `part_support_keys`).
const KEYS: [&str; 17] = [
    "support_interface_top_layers",
    "support_interface_bottom_layers",
    "support_interface_spacing",
    "support_bottom_interface_spacing",
    "support_interface_pattern",
    "support_interface_loop_pattern",
    INTERFACE_FILAMENT,
    "support_ironing",
    "support_ironing_pattern",
    "support_ironing_flow",
    "support_ironing_spacing",
    "over_support_surfaces",
    "over_support_flow",
    "over_support_speed",
    "support_top_z_distance",
    "support_style",
    "support_threshold_angle",
];

/// The name a new group is given: not translated, as it goes into the
/// project's file.
const NEW: &str = "Group";

type Own = Vec<(String, String)>;

/// A part or modifier of an object, the only kinds that are of a group
/// (`SettingsFactory::part_support_group`).
struct Member {
    id: u64,
    solid: bool,
    own: Own,
}

impl Member {
    fn group(&self) -> &str {
        (self.own.iter())
            .find(|(key, _)| key == GROUP)
            .map_or("", |(_, name)| name)
    }
}

/// The support group a part of these settings is of, none for one that is
/// of none.
pub(in crate::api) fn group_of(kind: PartKind, own: &[(String, String)]) -> Option<&str> {
    if !matches!(kind, PartKind::Normal | PartKind::Modifier) {
        return None;
    }
    (own.iter())
        .find(|(key, value)| key == GROUP && !value.is_empty())
        .map(|(_, name)| name.as_str())
}

fn members(model: &Model, object: u64) -> Result<(String, Own, Vec<Member>), String> {
    let object = (model.objects().iter())
        .find(|held| held.id() == object)
        .ok_or_else(|| format!("there is no object {object}"))?;
    let shape = object.shape();
    let members = (shape.parts().iter().zip(shape.part_ids()))
        .filter(|(part, _)| matches!(part.kind, PartKind::Normal | PartKind::Modifier))
        .map(|(part, id)| Member {
            id: *id,
            solid: part.kind == PartKind::Normal,
            own: part.settings(),
        })
        .collect();
    Ok((object.name().to_owned(), object.settings(), members))
}

/// The names in use, in the order of the parts
/// (`object_support_group_names`).
fn names(members: &[Member]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for member in members {
        let name = member.group();
        if !name.is_empty() && names.iter().all(|held| held != name) {
            names.push(name.to_owned());
        }
    }
    names
}

/// "Group", "Group 2"...: the first of them not in use
/// (`unique_support_group_name`).
fn free_name(used: &[String], base: &str) -> String {
    let taken = |name: &String| used.contains(name);
    std::iter::once(base.to_owned())
        .chain((2..).map(|at| format!("{base} {at}")))
        .find(|name| !taken(name))
        .unwrap_or_default()
}

/// A setting as a project's file has it.
fn kept(key: &str, settings: &Settings) -> Option<String> {
    match pages(Book::Process).options.get(key) {
        Some(option) => Some(stored(option, &shown(option, settings.get(key)?))),
        // On no page (`support_interface_loop_pattern`).
        None => settings.text(key).map(str::to_owned),
    }
}

/// A group's settings of these (`object_support_values`).
fn values_of(settings: &Settings) -> Own {
    KEYS.iter()
        .filter_map(|key| Some(((*key).to_owned(), kept(key, settings)?)))
        .collect()
}

/// A set's settings a group holds (`support_set_values`), and what to say
/// where its interface filament is not one of the project's.
fn values_of_set(set: &Set, global: &Settings) -> (Own, Option<String>) {
    let (wanted, warning) = resolved(set, global);
    let held = (wanted.into_iter())
        .filter(|(key, _)| KEYS.contains(&key.as_str()))
        .collect();
    (held, warning)
}

/// Gives parts these settings and no others a group holds
/// (`assign_support_group`): one left behind would keep a part in a group
/// nobody asked for.
fn assign(
    model: &mut Model,
    bed: Option<&Bed>,
    object: u64,
    parts: &[u64],
    group: &str,
    values: &Own,
) -> Result<(), String> {
    let label = (!group.is_empty()).then(|| group.to_owned());
    let changes: Vec<SettingChange> = std::iter::once((GROUP.to_owned(), label))
        .chain(KEYS.iter().map(|key| {
            let value = values.iter().find(|(held, _)| held == key);
            ((*key).to_owned(), value.map(|(_, value)| value.clone()))
        }))
        .collect();
    for part in parts {
        model
            .set_part_settings(bed, object, *part, &changes)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Takes what is about to become a helper out of its group: only a part
/// or a modifier is of one (GUI_ObjectList.cpp, "Change type").
pub(in crate::api) fn leave(
    model: &mut Model,
    bed: Option<&Bed>,
    object: u64,
    parts: &[u64],
) -> Result<(), String> {
    let (_, _, held) = members(model, object)?;
    let parts: Vec<u64> = (held.iter())
        .filter(|member| parts.contains(&member.id))
        .filter(|member| {
            (member.own.iter()).any(|(key, _)| key == GROUP || KEYS.contains(&key.as_str()))
        })
        .map(|member| member.id)
        .collect();
    assign(model, bed, object, &parts, "", &Own::new())
}

/// What an edit made: its name in the history, none where nothing
/// changed, and what there is to say of it.
type Made = (Option<&'static str>, Option<String>);

/// Makes one of [`OPS`].
pub(in crate::api) fn apply(
    model: &mut Model,
    bed: Option<&Bed>,
    op: &str,
    args: &Value,
    global: &Settings,
    sets: &[Set],
) -> Result<Made, String> {
    let set_named =
        |name: &str| (sets.iter().find(|set| set.name == name)).ok_or_else(|| missing(name));
    if op == "support_group_apply" {
        // "Apply to Groups": every group of the set, in every object
        // (SupportSet.cpp `support_set_group_volumes`).
        let name = needed(args, "name")?;
        let (values, warning) = values_of_set(set_named(name)?, global);
        let mut any = false;
        let objects: Vec<u64> = model.objects().iter().map(|object| object.id()).collect();
        for object in objects {
            let (_, _, held) = members(model, object)?;
            let parts = of_group(&held, name);
            any |= !parts.is_empty();
            assign(model, bed, object, &parts, name, &values)?;
        }
        return Ok(match any {
            true => (Some("Support set applied to groups"), warning),
            false => (None, None),
        });
    }
    let object = (args.get("object").and_then(Value::as_u64)).ok_or("object was not given")?;
    let (_, own, held) = members(model, object)?;
    let used = names(&held);
    if op == "support_group_set" {
        let parts: Vec<u64> = (args["parts"].as_array().into_iter().flatten())
            .filter_map(Value::as_u64)
            .filter(|id| held.iter().any(|member| member.id == *id))
            .collect();
        if parts.is_empty() {
            return Ok((None, None));
        }
        let (group, values, warning) = match needed(args, "to")? {
            "none" => (String::new(), Own::new(), None),
            "new" => (
                free_name(&used, NEW),
                values_of(&laid_over(global, &own)),
                None,
            ),
            // As the group's first part has them, so that the part is of
            // the same group for the slicer too (`support_group_values`).
            "group" => {
                let name = needed(args, "name")?;
                let first = (held.iter().find(|member| member.group() == name))
                    .ok_or_else(|| format!("the object has no support group {name}"))?;
                (name.to_owned(), first.own.clone(), None)
            }
            "set" => {
                let set = set_named(needed(args, "name")?)?;
                let (values, warning) = values_of_set(set, global);
                (free_name(&used, &set.name), values, warning)
            }
            other => return Err(format!("a support group cannot be {other}")),
        };
        assign(model, bed, object, &parts, &group, &values)?;
        return Ok(match group.is_empty() {
            true => (Some("Support group cleared"), None),
            false => (Some("Support group assigned"), warning),
        });
    }
    let group = needed(args, "group")?;
    let parts = of_group(&held, group);
    if group.is_empty() || parts.is_empty() {
        return Err(format!("the object has no support group {group}"));
    }
    match op {
        // Only the label: the parts keep their settings.
        "support_group_rename" => {
            let to = needed(args, "name")?.trim();
            if to.is_empty() || to == group {
                return Ok((None, None));
            }
            if used.iter().any(|name| name == to) {
                let text = tr("This object already has a group called \"%1%\".");
                return Err(fill(&text, &[&to]));
            }
            for part in parts {
                model
                    .set_part_settings(bed, object, part, &[(GROUP.into(), Some(to.into()))])
                    .map_err(|error| error.to_string())?;
            }
            Ok((Some("Support group renamed"), None))
        }
        "support_group_delete" => {
            assign(model, bed, object, &parts, "", &Own::new())?;
            Ok((Some("Support group deleted"), None))
        }
        "support_group_reapply" => {
            let (values, warning) = values_of_set(set_named(group)?, global);
            assign(model, bed, object, &parts, group, &values)?;
            Ok((Some("Support set re-applied"), warning))
        }
        other => Err(format!("there is no edit named {other}")),
    }
}

fn of_group(members: &[Member], name: &str) -> Vec<u64> {
    (members.iter())
        .filter(|member| member.group() == name)
        .map(|member| member.id)
        .collect()
}

/// Whether a project has a group of that name.
pub(super) fn has_group(model: &Model, name: &str) -> bool {
    (model.objects().iter()).any(|object| {
        members(model, object.id()).is_ok_and(|(_, _, held)| !of_group(&held, name).is_empty())
    })
}

/// A value as the Support page shows it (`option_display`).
fn told(key: &str, settings: &Settings) -> String {
    let Some(value) = kept(key, settings) else {
        return "-".to_owned();
    };
    let option = &pages(Book::Process).json["options"][key];
    let labels = option["values"].as_array().zip(option["labels"].as_array());
    let label = labels.and_then(|(values, labels)| {
        let at = values.iter().position(|each| *each == json!(value))?;
        labels.get(at)?.as_str()
    });
    label.map_or(value, tr)
}

fn number(key: &str, settings: &Settings) -> f64 {
    (settings.text(key))
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(0.0)
}

/// "2 parts, 1 modifier" (`members_display`).
fn count(members: &[&Member]) -> String {
    let parts = members.iter().filter(|member| member.solid).count();
    let modifiers = members.len() - parts;
    let mut said = Vec::new();
    if parts > 0 || modifiers == 0 {
        said.push(match parts {
            1 => tr("1 part"),
            _ => fill(&tr("%1% parts"), &[&parts]),
        });
    }
    if modifiers > 0 {
        said.push(match modifiers {
            1 => tr("1 modifier"),
            _ => fill(&tr("%1% modifiers"), &[&modifiers]),
        });
    }
    said.join(", ")
}

impl Session {
    pub(in crate::api) fn support_groups_json(
        &self,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "support_groups" => self.support_groups(args),
            _ => Err(format!("there is no call {name}")),
        }
    }

    /// The window's table for an object (`SupportGroupsDialog::reload`),
    /// and what there is to say of its groups (`notices`).
    fn support_groups(&self, args: &Value) -> Result<Value, String> {
        let object = (args.get("object").and_then(Value::as_u64)).ok_or("object was not given")?;
        let (id, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.file.clone())
        };
        let file = file.ok_or("the project has no model")?;
        let (name, own, held) = members(&file.model, object)?;
        let (global, filaments) = global(self, id)?;
        let of_object = laid_over(&global, &own);
        let sets = self.support_sets_kept();

        let mut rows = Vec::new();
        let mut notices: Vec<String> = Vec::new();
        let mut say = |text: String, with: &[&dyn std::fmt::Display]| {
            notices.push(fill(&text, with));
        };
        let style = of_object.text("support_style").unwrap_or_default();
        let older_tree = (of_object.text("support_type"))
            .is_some_and(|kind| kind.starts_with("tree"))
            && ["tree_slim", "tree_strong", "tree_hybrid"].contains(&style);
        let mut said_older_tree = false;
        for group in std::iter::once(String::new()).chain(names(&held)) {
            let of: Vec<&Member> = (held.iter())
                // A modifier without a name is of no group, not even the
                // object's (`volume_carries_support_group`).
                .filter(|member| member.group() == group && (member.solid || !group.is_empty()))
                .collect();
            let mut settings = of_object.clone();
            if let Some(first) = of.first().filter(|_| !group.is_empty()) {
                let theirs: Own = (first.own.iter())
                    .filter(|(key, _)| KEYS.contains(&key.as_str()))
                    .cloned()
                    .collect();
                settings = laid_over(&of_object, &theirs);
            }
            let set = (sets.iter()).find(|set| !group.is_empty() && set.name == group);
            let modified = set.is_some_and(|set| {
                (values_of_set(set, &global).0.iter())
                    .any(|(key, value)| kept(key, &settings).as_ref() != Some(value))
            });
            let slot = number(INTERFACE_FILAMENT, &settings) as usize;
            let both = |top: &str, bottom: &str| {
                format!("{} / {}", told(top, &settings), told(bottom, &settings))
            };
            rows.push(json!({
                "name": group,
                "title": if group.is_empty() { tr("Object settings") } else { group.clone() },
                "parts": of.iter().map(|member| member.id).collect::<Vec<_>>(),
                "cells": [
                    count(&of),
                    match slot {
                        0 => tr("Default"),
                        slot => tr("Filament %d").replace("%d", &slot.to_string()),
                    },
                    told("support_top_z_distance", &settings),
                    both("support_interface_top_layers", "support_interface_bottom_layers"),
                    told("support_interface_pattern", &settings),
                    both("support_interface_spacing", "support_bottom_interface_spacing"),
                    match (set, modified) {
                        (None, _) => "-".to_owned(),
                        (Some(set), false) => set.name.clone(),
                        (Some(set), true) => fill(&tr("%1% (modified)"), &[&set.name]),
                    },
                ],
                "set": set.is_some(),
            }));
            if group.is_empty() {
                continue;
            }
            // Not of a name given to a new group, which was never a set's; the
            // reference says it of those too.
            let given = (group.strip_prefix(NEW))
                .is_some_and(|rest| rest.is_empty() || rest.trim().parse::<u32>().is_ok());
            if set.is_none() && !given {
                say(
                    tr(
                        "Group \"%1%\" references a support set that is not on this machine. Its values still apply - they live on the parts.",
                    ),
                    &[&group],
                );
            }
            let solid = of.iter().any(|member| member.solid);
            if solid
                && number("support_top_z_distance", &settings) <= 0.0
                && number("support_top_z_distance", &of_object) > 0.0
            {
                say(
                    tr(
                        "Group \"%1%\" asks for a soluble interface, so this whole object uses a 0 mm top Z distance.",
                    ),
                    &[&group],
                );
            }
            if slot > filaments {
                say(
                    tr(
                        "Group \"%1%\" asks for interface filament %2%, which is not loaded on this printer.",
                    ),
                    &[&group, &slot],
                );
            }
            let layers = "support_interface_top_layers";
            if older_tree
                && !said_older_tree
                && number(layers, &settings) > number(layers, &of_object)
            {
                said_older_tree = true;
                say(
                    tr(
                        "Interface layer count is object-wide for classic tree supports; use organic trees or normal supports for per-group interface layers.",
                    ),
                    &[],
                );
            }
            if of.iter().any(|member| !member.solid) {
                say(
                    tr(
                        "Group \"%1%\" has modifiers, which do not act on supports here yet: what they cover keeps the support settings of its part.",
                    ),
                    &[&group],
                );
            }
        }
        let hint = tr(
            "Support groups of \"%1%\". A group's values live on its parts, so the project keeps them; the name is only a label.",
        );
        Ok(json!({
            "object": object,
            "hint": fill(&hint, &[&name]),
            "rows": rows,
            "notices": notices,
        }))
    }
}

#[cfg(test)]
mod tests;
