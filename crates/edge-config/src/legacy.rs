//! Settings under the names and values other slicers and older versions
//! wrote them with, read as ours (PrintConfig.cpp
//! `PrintConfigDef::handle_legacy`, which the reference puts every setting
//! it reads through: a project's, a preset's, and an object's, a part's or
//! a height range's own).
//!
//! First of all come Bambu Studio's (Format/BambuKeyAliases.cpp
//! `import_key`, `import_enum_value`, `load_fallbacks`), from the tables
//! "Export Bambu 3MF" goes the other way with ([`crate::bambu`]). They are
//! read whatever application the file names: a preset copied from Bambu
//! Studio says nothing of where it is from.
//!
//! Bambu Studio also writes "nil" for the nozzles and flows a setting does
//! not apply to, where ours has a value for each (BambuConfigCompat.cpp):
//! those take a value of the same list, and on an object, a part or a
//! height range the value of what it is on ([`settle_nil`]).
//!
//! What has no counterpart here is not read, so the default or what is
//! inherited stands, and it is not lost either: it stays among the settings
//! under a name of its own ([`UNREAD`]), which no stage reads, for
//! [`crate::bambu::without_counterpart`] to say it and for "Export Bambu
//! 3MF" to write it back.
//!
//! Where this differs from the reference:
//! - A setting's name of today wins over an old one in the same file. The
//!   reference has that rule for Bambu Studio's names only; for the others
//!   the last in the order of the alphabet wins.
//! - `wall_infill_order` with the infill first, and `support_type`
//!   "hybrid(auto)", set the second setting they stand for on an object as
//!   well (the reference: in a project or a preset only,
//!   Config.cpp `load_from_json_document`).
//! - A name in `different_settings_to_system` is replaced where it is the
//!   whole name (the reference replaces the text wherever it stands, also
//!   inside a longer name).
//! - The settings the reference drops as obsolete stay, as nothing reads
//!   them.

use std::collections::BTreeMap;

use crate::{Settings, Value, bambu, settings::LEGACY_PERCENT};

/// Before the name of a setting that was not read, as its file has it.
pub(crate) const UNREAD: &str = "bambu_studio:";

/// Settings that go by another name today, their values as they were.
const RENAMED: [(&str, &str); 25] = [
    ("enable_wipe_tower", "enable_prime_tower"),
    ("wipe_tower_width", "prime_tower_width"),
    ("wiping_volume", "prime_volume"),
    ("wipe_tower_brim_width", "prime_tower_brim_width"),
    ("tool_change_gcode", "change_filament_gcode"),
    ("bridge_fan_speed", "overhang_fan_speed"),
    ("tpms_adaptive", "adaptive_infill_mode"),
    ("tpms_interior_density", "adaptive_infill_interior_density"),
    ("tpms_adaptive_gradient", "adaptive_infill_gradient"),
    ("infill_extruder", "sparse_infill_filament"),
    ("solid_infill_extruder", "solid_infill_filament"),
    ("perimeter_extruder", "wall_filament"),
    ("wipe_tower_extruder", "wipe_tower_filament"),
    ("support_material_extruder", "support_filament"),
    (
        "support_material_interface_extruder",
        "support_interface_filament",
    ),
    ("support_material_angle", "support_angle"),
    ("support_material_enforce_layers", "enforce_support_layers"),
    ("inherits_cummulative", "inherits_group"),
    (
        "compatible_printers_condition_cummulative",
        "compatible_machine_expression_group",
    ),
    (
        "compatible_prints_condition_cummulative",
        "compatible_process_expression_group",
    ),
    ("cooling", "slow_down_for_layer_cooling"),
    ("timelapse_no_toolhead", "timelapse_type"),
    ("thumbnail_size", "thumbnails"),
    ("counterbole_hole_bridging", "counterbore_hole_bridging"),
    // Its value is turned as well.
    ("wall_infill_order", "wall_sequence"),
];

/// Those whose value is turned into another ([`turned`]).
const REPLACED: [(&str, &str); 3] = [
    (
        "rotate_solid_infill_direction",
        "solid_infill_rotate_template",
    ),
    ("reduce_infill_retraction", "reduce_infill_retraction_mode"),
    (
        "support_interface_filament_source",
        "support_filament_matching",
    ),
];

/// What an object, a part or a height range sets: keys and values.
pub type Pairs = Vec<(String, String)>;

/// Our name of today for a setting, which most have already.
pub(crate) fn name(key: &str) -> &str {
    if let Some(alias) = bambu::alias_from(key) {
        return alias.ours;
    }
    (RENAMED.iter().chain(&REPLACED))
        .find(|(old, _)| *old == key)
        .map_or(key, |(_, new)| new)
}

/// What a setting of a file is read as.
enum Read {
    /// One of ours, with what else it sets.
    As(String, Value, Option<(&'static str, &'static str)>),
    /// One of ours, only nearly what the file says.
    Nearly(String, Value),
    /// Nothing here says it.
    Unread,
    /// Dropped: what is inherited, or the default, stands.
    Dropped,
}

/// Every text of a value through `turn`.
fn each(value: Value, turn: impl Fn(&str) -> Option<&'static str>) -> Value {
    let one = |text: String| turn(&text).map_or(text, str::to_owned);
    match value {
        Value::One(text) => Value::One(one(text)),
        Value::Many(items) => Value::Many(items.into_iter().map(one).collect()),
    }
}

/// The text of a setting that has one value, and whether a list of it held
/// different ones (joined by commas, as Config.cpp
/// `load_from_json_document` hands them on).
fn single(value: Value) -> (String, bool) {
    match value {
        Value::One(text) => (text, false),
        Value::Many(items) => match items.split_first() {
            None => (String::new(), false),
            Some((first, rest)) if rest.iter().all(|item| item == first) => (first.clone(), false),
            Some(_) => (items.join(","), true),
        },
    }
}

/// A list a project holds as a list and an object as one text, with each
/// entry through `turn`; none where one has no counterpart. "nil", an entry
/// that does not apply, stays.
fn listed(value: Value, texts: bool, turn: impl Fn(&mut String) -> bool) -> Option<Value> {
    let turned = |mut items: Vec<String>| {
        (items.iter_mut())
            .all(|item| item == "nil" || turn(item))
            .then_some(items)
    };
    Some(match value {
        Value::Many(items) => Value::Many(turned(items)?),
        Value::One(text) if text.is_empty() => Value::One(text),
        Value::One(text) if texts => Value::One(bambu::escape_strings_cstyle(&turned(
            bambu::unescape_strings_cstyle(&text),
        )?)),
        Value::One(text) if text.contains('"') => {
            Value::One(turned(bambu::unescape_strings_cstyle(&text))?.join(","))
        }
        Value::One(text) => {
            Value::One(turned(text.split(',').map(str::to_owned).collect())?.join(","))
        }
    })
}

/// One of Bambu Studio's settings under our name (`import_key`).
fn from_bambu(alias: &bambu::Alias, value: Value) -> Read {
    let ours = alias.ours.to_owned();
    let turn = |text: &mut String| {
        alias
            .from_bambu
            .is_none_or(|function| bambu::from_bambu(function, text))
    };
    if alias.kind.ends_with('s') {
        return match listed(value, alias.kind == "coStrings", turn) {
            Some(value) => Read::As(ours, value, None),
            None => Read::Unread,
        };
    }
    let (mut text, differ) = single(value);
    // A list of numbers where there is one here, or a number with a comma
    // in it: the reference reads it up to there. Of switches or choices it
    // can read none.
    match alias.kind {
        "coFloat" | "coInt" | "coFloatOrPercent" => {
            text.truncate(text.find(',').unwrap_or(text.len()));
        }
        _ if differ => return Read::Unread,
        _ => {}
    }
    let nearly = alias.bambu == "top_one_wall_type" && text == "topmost";
    match text.is_empty() || turn(&mut text) {
        true if nearly => Read::Nearly(ours, Value::One(text)),
        true => Read::As(ours, Value::One(text), None),
        false => Read::Unread,
    }
}

/// One setting as `handle_legacy` reads it.
fn read(key: &str, value: Value) -> Read {
    if let Some(alias) = bambu::alias_from(key) {
        return from_bambu(alias, value);
    }
    let mut also = None;
    let value = match key {
        // An old profile's value written as a percentage, where the setting
        // now takes a number ("this is old profile in which value is
        // expressed as percentage").
        _ if LEGACY_PERCENT.contains(&key) => {
            let percent = match &value {
                Value::One(text) => text.contains('%'),
                Value::Many(items) => items.iter().any(|item| item.contains('%')),
            };
            if percent {
                return Read::Dropped;
            }
            value
        }
        // As Bambu Studio 1.7 wrote it; the reference does not read the
        // file's at all and has the printer's.
        "extruder_type" => each(value, |text| {
            (text == "DirectDrive").then_some("Direct Drive")
        }),
        "timelapse_type" => each(value, |text| (text == "2").then_some("0")),
        "support_type" => {
            let (text, _) = single(value);
            Value::One(match text.as_str() {
                "normal" => "normal(manual)".to_owned(),
                "tree" => "tree(manual)".to_owned(),
                "hybrid(auto)" => {
                    also = Some(("support_style", "tree_hybrid"));
                    "tree(auto)".to_owned()
                }
                _ => text,
            })
        }
        "support_base_pattern" => each(value, |text| (text == "none").then_some("hollow")),
        "ironing_angle" => each(value, |text| text.starts_with('-').then_some("0")),
        "overhang_fan_threshold" => each(value, |text| (text == "5%").then_some("10%")),
        "top_surface_pattern" | "bottom_surface_pattern" | "internal_solid_infill_pattern" => {
            each(value, |text| {
                (text == "globalmonotonicline").then_some("monotonicline")
            })
        }
        "undertop_surface_pattern" => {
            each(value, |text| (text == "zig-zag").then_some("rectilinear"))
        }
        "wall_infill_order" => {
            let (text, _) = single(value);
            if text.starts_with("infill/") {
                also = Some(("is_infill_first", "1"));
            }
            let order = text.strip_prefix("infill/").unwrap_or(&text);
            let order = order.strip_suffix("/infill").unwrap_or(order);
            Value::One(order.to_owned())
        }
        // A switch at first (Orca #11582, #11616).
        "enable_power_loss_recovery" => each(value, |text| on_or_off(text, "enable", "disable")),
        "ensure_vertical_shell_thickness" => each(value, |text| match text {
            "1" => Some("ensure_all"),
            "0" => Some("ensure_moderate"),
            _ => None,
        }),
        // A switch that became a template: on is a quarter turn every
        // layer, off none, both from the x axis.
        "rotate_solid_infill_direction" => each(Value::One(single(value).0), |text| {
            (text == "1").then_some("0,90")
        }),
        "stabilizer_supports" => each(value, |text| on_or_off(text, "auto", "off")),
        // The switch became a choice of three: on is "Enabled", so an old
        // project prints as it did.
        "reduce_infill_retraction" => each(Value::One(single(value).0), |text| {
            on_or_off(text, "Enabled", "Disabled")
        }),
        "draft_shield" => each(value, |text| (text == "limited").then_some("disabled")),
        "support_interface_filament_source" => each(value, |text| {
            Some(match text {
                "nearest_wall" | "nearest_surface" => "1",
                _ => "0",
            })
        }),
        "thumbnail_size" => match value {
            Value::Many(items) => Value::One(items.join(",")),
            one => one,
        },
        "different_settings_to_system" => {
            let renamed = |names: String| {
                let names: Vec<&str> = names.split(';').map(name).collect();
                names.join(";")
            };
            match value {
                Value::One(text) if text.contains('"') => Value::One(bambu::escape_strings_cstyle(
                    &(bambu::unescape_strings_cstyle(&text).into_iter())
                        .map(renamed)
                        .collect::<Vec<_>>(),
                )),
                Value::One(text) => Value::One(renamed(text)),
                Value::Many(items) => Value::Many(items.into_iter().map(renamed).collect()),
            }
        }
        _ => value,
    };
    let key = name(key);
    // A choice Bambu Studio spells otherwise, or has alone.
    if let Value::One(text) = &value {
        if let Some(ours) = bambu::enum_from_bambu(key, text) {
            return Read::As(key.to_owned(), Value::One(ours.to_owned()), also);
        }
        if bambu::enum_unmatched(key, text) {
            return Read::Unread;
        }
    }
    Read::As(key.to_owned(), value, also)
}

fn on_or_off(text: &str, on: &'static str, off: &'static str) -> Option<&'static str> {
    match text.to_ascii_lowercase().as_str() {
        "1" | "true" => Some(on),
        "0" | "false" => Some(off),
        _ => None,
    }
}

/// Where settings come from, as far as it changes how they are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A project, a preset of the person's own or of another program's.
    File,
    /// A preset that comes with the reference, whose
    /// `prime_tower_skip_points` is not read (`SystemPresetTowerKeysScope`):
    /// some of them carry Bambu's "0" and are printed with the gaps.
    Shipped,
}

/// A whole file's settings, read as ours.
pub(crate) fn read_all(found: BTreeMap<String, Value>, source: Source) -> BTreeMap<String, Value> {
    let mut settings = BTreeMap::new();
    let mut set_too = Vec::new();
    let names: Vec<String> = found.keys().cloned().collect();
    let has = |key: &str| {
        names
            .binary_search_by(|name| name.as_str().cmp(key))
            .is_ok()
    };
    for (key, value) in found {
        let today = name(&key);
        if (today != key && has(today))
            || (source == Source::Shipped && key == "prime_tower_skip_points")
        {
            continue;
        }
        // A list of one choice, where there is one here, is that choice.
        let value = match value {
            Value::Many(items)
                if items.windows(2).all(|two| two[0] == two[1])
                    && items.first().is_some_and(|item| {
                        bambu::enum_from_bambu(&key, item).is_some()
                            || bambu::enum_unmatched(&key, item)
                    }) =>
            {
                Value::One(items.into_iter().next().unwrap_or_default())
            }
            other => other,
        };
        match read(&key, value.clone()) {
            Read::As(key, value, also) => {
                // One that applies nowhere is left at what is inherited.
                if let Some(value) = without_nil(&key, value) {
                    settings.insert(key, value);
                }
                set_too.extend(also);
            }
            Read::Nearly(ours, read) => {
                settings.insert(ours, read);
                settings.insert(format!("{UNREAD}{key}"), value);
            }
            Read::Unread => {
                settings.insert(format!("{UNREAD}{key}"), value);
            }
            Read::Dropped => {}
        }
    }
    for (key, value) in set_too {
        settings.insert(key.to_owned(), Value::One(value.to_owned()));
    }
    for (theirs, ours) in bambu::fallbacks() {
        if !settings.contains_key(ours)
            && let Some(value) = settings.get(theirs).cloned()
        {
            settings.insert(ours.to_owned(), value);
        }
    }
    settings
}

/// A list with each "nil" replaced: by the entry in its place in the
/// nearest of `parents` that has one, else by the one before it in the list,
/// or the first there is; where the setting has `one` value, that is the one
/// most entries have. None where every entry is "nil"
/// (`translate_nil_array`, `translate_nil_override`).
fn filled(items: &[String], one: bool, parents: &[&[String]]) -> Option<Vec<String>> {
    let real: Vec<&String> = items.iter().filter(|item| *item != "nil").collect();
    let first = *real.first()?;
    if one {
        let count = |item: &String| real.iter().filter(|other| **other == item).count();
        // The first of those there are most of.
        let most = (real.iter()).fold(first, |best, item| {
            if count(item) > count(best) {
                item
            } else {
                best
            }
        });
        return Some(vec![most.clone()]);
    }
    let mut last = first;
    let mut out = Vec::with_capacity(items.len());
    for (at, item) in items.iter().enumerate() {
        if item != "nil" {
            last = item;
            out.push(item.clone());
            continue;
        }
        let above = (parents.iter())
            .filter(|parent| parent.len() == items.len())
            .find_map(|parent| Some(&parent[at]).filter(|item| *item != "nil"));
        out.push(above.unwrap_or(last).clone());
    }
    Some(out)
}

/// A file's setting without its "nil"s, where ours has none; none where it
/// has nothing else.
fn without_nil(key: &str, value: Value) -> Option<Value> {
    match &value {
        Value::Many(items) if items.iter().any(|item| item == "nil") => {
            let Some(one) = bambu::has_no_nil(key) else {
                return Some(value);
            };
            let mut items = filled(items, one, &[])?;
            Some(match items.pop() {
                Some(item) if one => Value::One(item),
                last => Value::Many(items.into_iter().chain(last).collect()),
            })
        }
        _ => Some(value),
    }
}

/// Fills in the "nil"s of what an object, a part or a height range sets
/// ([`renamed`]) from what it is on, the nearest first; one that sets
/// nothing but "nil" sets nothing. False where there was none.
pub fn settle_nil(pairs: &mut Vec<(String, String)>, parents: &[&Settings]) -> bool {
    let mut any = false;
    pairs.retain_mut(|(key, value)| {
        let items: Vec<String> = (value.split(','))
            .map(|item| item.trim().to_owned())
            .collect();
        if !items.iter().any(|item| item == "nil") {
            return true;
        }
        let Some(one) = bambu::has_no_nil(key) else {
            return true;
        };
        any = true;
        let above: Vec<&[String]> = (parents.iter())
            .filter_map(|parent| match parent.unnoted(key)? {
                Value::One(text) => Some(std::slice::from_ref(text)),
                Value::Many(items) => Some(items),
            })
            .collect();
        match filled(&items, one, &above) {
            Some(items) => {
                *value = items.join(",");
                true
            }
            None => false,
        }
    });
    any
}

/// What an object, a part or a height range sets, as pairs of key and
/// value in the file's order, read as ours, and apart from them what was
/// not read, or only nearly, as the file has it under a name of its own
/// ([`unread`]). One set under two names keeps today's.
pub fn renamed(pairs: Pairs) -> (Pairs, Pairs) {
    let (mut ours, mut unread) = (Vec::with_capacity(pairs.len()), Vec::new());
    let mut set_too = Vec::new();
    let names: Vec<String> = pairs.iter().map(|(key, _)| key.clone()).collect();
    for (key, text) in pairs {
        let today = name(&key);
        if today != key && names.iter().any(|name| name == today) {
            continue;
        }
        let one = |value: Value| match value {
            Value::One(text) => text,
            Value::Many(items) => items.join(","),
        };
        match read(&key, Value::One(text.clone())) {
            Read::As(name, value, also) => {
                ours.push((name, one(value)));
                set_too.extend(also);
            }
            Read::Nearly(name, value) => {
                ours.push((name, one(value)));
                unread.push((format!("{UNREAD}{key}"), text));
            }
            Read::Unread => unread.push((format!("{UNREAD}{key}"), text)),
            Read::Dropped => {}
        }
    }
    for (name, value) in set_too {
        ours.retain(|(key, _)| key != name);
        ours.push((name.to_owned(), value.to_owned()));
    }
    (ours, unread)
}

/// The name in its file of a setting that was not read, for one kept so.
pub fn unread(key: &str) -> Option<&str> {
    key.strip_prefix(UNREAD)
}

/// The one of ours a setting that was not read stands for.
pub fn stands_for(unread_key: &str) -> &str {
    name(unread(unread_key).unwrap_or(unread_key))
}

#[cfg(test)]
mod tests;
