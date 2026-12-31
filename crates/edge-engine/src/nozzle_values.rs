//! Values for particular nozzles that a preset or a project keeps as text
//! or as places in a list, put where the slice reads them (ToolSlots.cpp,
//! NozzleProcess.cpp):
//!
//! - `filament_nozzle_variants`, a text for each filament: what it prints
//!   with on a nozzle of one size or flow, or on one tool ("0.6:
//!   nozzle_temperature=230 | T2: filament_flow_ratio=0.95"). They become
//!   the filament's own values for the nozzle it prints from
//!   ([`of_filaments`]).
//! - `process_nozzle_line_widths`, in the same form: line widths for one
//!   nozzle size or tool ([`width`]; `crate::nozzle_process` asks for them).
//! - A process with values for each nozzle size
//!   (`print_extruder_nozzle_diameter`), or on a printer whose process is
//!   read by tool, flow and size (`tool_slot_model`): laid out for each
//!   extruder, as a process with values for each nozzle is ([`by_size`]).

use edge_config::{Kind, Settings, Value};

use crate::{
    Failure,
    nozzle_process::{Layout, Mode, PER_NOZZLE_KEYS, extruders_of, filament_modes, flow_mode},
    rack::same,
};

/// The key of the filaments' texts.
const VARIANTS: &str = "filament_nozzle_variants";
/// The nozzle size each place of a process's lists is for, 0 for any.
const SIZES: &str = "print_extruder_nozzle_diameter";

/// One entry of a text: which nozzles it is for, and what it sets.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Entry {
    /// The tool, from 1; 0 for any.
    pub tool: usize,
    /// The nozzle's size; 0 for any.
    pub size: f64,
    /// The flow; none for either.
    pub flow: Option<Mode>,
    pub values: Vec<(String, String)>,
}

impl Entry {
    /// ToolSlots.cpp `variant_specificity`: the more said of the nozzle, the
    /// later it is laid over the rest.
    fn weight(&self) -> usize {
        8 * usize::from(self.tool > 0)
            + 4 * usize::from(self.size > 0.0)
            + 2 * usize::from(self.flow.is_some())
    }

    /// Whether it is for `tool` (from 1) with a nozzle of `size`.
    fn fits(&self, tool: usize, size: f64) -> bool {
        (self.tool == 0 || self.tool == tool) && (self.size <= 0.0 || same(self.size, size))
    }
}

/// ToolSlots.cpp `parse_filament_nozzle_variants`: the entries of a text,
/// and what of it cannot be read, in the reference's words.
pub(crate) fn parse(text: &str) -> (Vec<Entry>, Vec<String>) {
    let (mut entries, mut problems) = (Vec::new(), Vec::new());
    for part in text.split('|').map(str::trim).filter(|p| !p.is_empty()) {
        let Some((nozzle, pairs)) = part.split_once(':') else {
            problems.push(format!("\"{part}\": no \"<nozzle>:\" before the values"));
            continue;
        };
        let Some(mut entry) = selector(nozzle) else {
            problems.push(format!(
                "\"{nozzle}\": not a nozzle diameter, flow type or tool"
            ));
            continue;
        };
        for pair in pairs.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            match pair.split_once('=') {
                Some((key, value)) if !key.trim().is_empty() => {
                    let of = |text: &str| text.trim().to_owned();
                    entry.values.push((of(key), of(value)));
                }
                _ => problems.push(format!("\"{pair}\": not key=value")),
            }
        }
        if !entry.values.is_empty() {
            entries.push(entry);
        }
    }
    (entries, problems)
}

/// Which nozzles an entry is for: words with spaces between, a number a
/// size, "T2" a tool, the rest a flow ("High Flow" is two words).
fn selector(text: &str) -> Option<Entry> {
    let mut entry = Entry::default();
    let mut flow: Vec<&str> = Vec::new();
    for word in text.split_whitespace() {
        let size = word.parse().ok();
        if let Some(size) = size.filter(|size: &f64| size.is_finite() && *size > 0.0) {
            entry.size = size;
        } else if let Some(tool) = word
            .strip_prefix(['T', 't'])
            .filter(|tool| !tool.is_empty() && tool.bytes().all(|digit| digit.is_ascii_digit()))
        {
            entry.tool = tool.parse().ok().filter(|tool| *tool > 0)?;
        } else {
            flow.push(word);
        }
    }
    if !flow.is_empty() {
        entry.flow = Some(match flow.join("_").to_lowercase().as_str() {
            "standard" | "std" => Mode::Standard,
            "high_flow" | "highflow" | "hf" => Mode::HighFlow,
            _ => return None,
        });
    }
    (entry.weight() > 0).then_some(entry)
}

/// NozzleProcess.cpp `process_nozzle_width_override`: the width a table
/// (`process_nozzle_line_widths`) gives `key` on `tool` (from 1, 0 where
/// that is not known) with a nozzle of `size`; the entry that says most of
/// the nozzle wins, the first of two alike.
pub(crate) fn width(table: &str, key: &str, tool: usize, size: f64) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    // A width is no matter of the flow: such an entry is passed over.
    let entries = parse(table).0.into_iter().filter(|e| e.flow.is_none());
    for entry in entries.filter(|entry| entry.fits(tool, size)) {
        if best
            .as_ref()
            .is_some_and(|(so_far, _)| entry.weight() <= *so_far)
        {
            continue;
        }
        let given = (entry.values.iter().rev())
            .find(|(of, value)| of == key && is_width(value))
            .map(|(_, value)| (entry.weight(), value.clone()));
        best = given.or(best);
    }
    best.map(|(_, value)| value)
}

/// NozzleProcess.cpp `parse_width`.
fn is_width(text: &str) -> bool {
    let number = text.strip_suffix('%').unwrap_or(text);
    (number.parse::<f64>()).is_ok_and(|value| value.is_finite() && value >= 0.0)
}

/// What of a table of widths cannot be followed (NozzleProcess.cpp
/// `validate_process_nozzle_line_widths`, which the reference leaves
/// uncalled when it slices), for a note.
pub(crate) fn width_problems(table: &str, widths: &[&str]) -> Vec<String> {
    let (entries, mut problems) = parse(table);
    for entry in entries {
        if entry.flow.is_some() {
            problems.push("line widths do not differ per flow type".to_owned());
        }
        for (key, value) in &entry.values {
            if !widths.contains(&key.as_str()) {
                problems.push(format!("\"{key}\" is not a line width setting"));
            } else if !is_width(value) {
                problems.push(format!("{key}: \"{value}\" is not a line width"));
            }
        }
    }
    problems
}

/// The filaments' entries, each filament's from the one that says least of
/// the nozzle to the one that says most; none where no text says anything.
fn entries(settings: &Settings) -> Option<(Vec<Vec<Entry>>, Vec<String>)> {
    let texts = settings.texts(VARIANTS)?;
    if texts.iter().all(|text| text.trim().is_empty()) {
        return None;
    }
    let mut problems = Vec::new();
    let all = (texts.iter())
        .map(|text| {
            let (mut entries, wrong) = parse(text);
            problems.extend(wrong);
            entries.sort_by_key(Entry::weight);
            entries
        })
        .collect();
    Some((all, problems))
}

/// Whether which nozzle a filament prints from says which of its values it
/// prints with, on extruders with nozzles of `sizes`: with an automatic
/// filament map that has to be settled first.
pub(crate) fn go_by_the_nozzle(settings: &Settings, sizes: &[f64]) -> bool {
    let alike = sizes.iter().all(|size| same(*size, sizes[0]));
    entries(settings).is_some_and(|(all, _)| {
        (all.iter().flatten()).any(|entry| entry.tool > 0 || (entry.size > 0.0 && !alike))
    })
}

/// ToolSlots.cpp `resolve_filament_nozzle_variants`: lays over each
/// filament's own values what it is given for the nozzle it prints from.
/// Returns what cannot be followed, as the reference warns of it
/// (Print.cpp `validate`).
pub(crate) fn of_filaments(settings: &mut Settings) -> Vec<String> {
    let Some((all, mut problems)) = entries(settings) else {
        return Vec::new();
    };
    let count = settings.texts("filament_diameter").map_or(0, <[_]>::len);
    let nozzles = settings.texts("nozzle_diameter").map_or(0, <[_]>::len);
    let extruders = extruders_of(settings, nozzles.max(1));
    let racks = crate::rack::racks(settings);
    let flows = filament_modes(settings, count);
    let mut given: Vec<(usize, String, String)> = Vec::new();
    for (filament, entries) in all.iter().take(count).enumerate() {
        let tool = extruders[filament] + 1;
        let size = crate::rack::filament_size(settings, &racks, filament);
        for entry in entries {
            // A project's lists are one value for each filament by now, that
            // of the flow it prints with (`edge_config::variants`).
            let here =
                entry.fits(tool, size) && entry.flow.is_none_or(|flow| flow == flows[filament]);
            for (key, value) in &entry.values {
                if !is_filaments(key) {
                    problems.push(format!("\"{key}\" is not a filament value"));
                } else if !is_value(key, value) {
                    problems.push(format!("\"{value}\" is not a value of {key}"));
                } else if here {
                    given.push((filament, key.clone(), value.clone()));
                }
            }
        }
    }
    for (filament, key, value) in given {
        let value = match value.as_str() {
            "true" => "1".to_owned(),
            "false" => "0".to_owned(),
            _ => value,
        };
        crate::job::set_entry(settings, &key, filament, count, &Value::One(value));
    }
    (problems.first())
        .map(|first| format!("Some per-nozzle filament values were ignored: {first}"))
        .into_iter()
        .collect()
}

/// ToolSlots.cpp `is_filament_nozzle_variant_key`: a list a filament preset
/// holds, and not one that says what filament it is.
fn is_filaments(key: &str) -> bool {
    const NOT: [&str; 16] = [
        VARIANTS,
        "filament_settings_id",
        "filament_vendor",
        "filament_type",
        "filament_colour",
        "default_filament_colour",
        "filament_ids",
        "inherits",
        "compatible_printers",
        "compatible_prints",
        "filament_extruder_variant",
        "filament_self_index",
        "filament_diameter",
        "filament_flow_support",
        // No lists.
        "compatible_printers_condition",
        "compatible_prints_condition",
    ];
    !NOT.contains(&key) && edge_config::preset_options(Kind::Filament).any(|option| option == key)
}

/// ToolSlots.cpp `value_text_valid`: whether a text is one value of `key`.
fn is_value(key: &str, value: &str) -> bool {
    // What a filament sets over its printer is of the printer's kind, and
    // may be left to it.
    let over = (key.strip_prefix("filament_"))
        .filter(|of| edge_config::filaments::RETRACTION_OVERRIDES.contains(of));
    let defaults = edge_config::reference_defaults();
    let default = (defaults.texts(over.unwrap_or(key)))
        .and_then(<[String]>::first)
        .map_or("", String::as_str);
    if value == "nil" && (over.is_some() || default == "nil") {
        return true;
    }
    let number = value.strip_suffix('%').unwrap_or(value);
    if edge_config::plain_number(key) && !edge_config::float_number(key) {
        return value.parse::<i64>().is_ok();
    }
    if edge_config::plain_number(key) || default.ends_with('%') {
        return number.parse::<f64>().is_ok_and(f64::is_finite);
    }
    if let Some(choice) = edge_config::choice_of(key) {
        return choice.names.contains(&value);
    }
    if matches!(default, "0" | "1") {
        return matches!(value, "0" | "1" | "true" | "false");
    }
    !value.is_empty()
}

/// One line of the table of a filament's values for particular nozzles
/// (FilamentNozzleValuesDialog.cpp): which nozzles, and one value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleValue {
    /// The tool, from 1; none for any.
    pub tool: Option<usize>,
    /// In mm.
    pub size: Option<f64>,
    pub high_flow: Option<bool>,
    pub key: String,
    pub value: String,
}

impl NozzleValue {
    /// Whether two lines are for the same nozzles.
    pub fn same_nozzles(&self, other: &Self) -> bool {
        let sized = match (self.size, other.size) {
            (Some(a), Some(b)) => same(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        self.tool == other.tool && sized && self.high_flow == other.high_flow
    }
}

/// A filament's text (`filament_nozzle_variants`) as lines of the table, and
/// what of it cannot be read.
pub fn filament_nozzle_values(text: &str) -> (Vec<NozzleValue>, Vec<String>) {
    let (entries, problems) = parse(text);
    let line = |entry: &Entry, (key, value): &(String, String)| NozzleValue {
        tool: Some(entry.tool).filter(|tool| *tool > 0),
        size: Some(entry.size).filter(|size| *size > 0.0),
        high_flow: entry.flow.map(|flow| flow == Mode::HighFlow),
        key: key.clone(),
        value: value.clone(),
    };
    let lines = (entries.iter())
        .flat_map(|entry| entry.values.iter().map(move |value| line(entry, value)))
        .collect();
    (lines, problems)
}

/// The lines as a filament's text: those for the same nozzles in one entry,
/// where the first of them stands (`FilamentNozzleValuesDialog::text`). One
/// for no nozzle in particular, or without a value, says nothing.
pub fn filament_nozzle_text(lines: &[NozzleValue]) -> String {
    let mut entries: Vec<(&NozzleValue, Entry)> = Vec::new();
    for line in lines {
        let own = Entry {
            tool: line.tool.unwrap_or(0),
            size: line.size.unwrap_or(0.0),
            flow: line.high_flow.map(|high| match high {
                true => Mode::HighFlow,
                false => Mode::Standard,
            }),
            values: Vec::new(),
        };
        if own.weight() == 0 || line.key.is_empty() || line.value.is_empty() {
            continue;
        }
        let at = (entries.iter())
            .position(|(first, _)| first.same_nozzles(line))
            .unwrap_or_else(|| {
                entries.push((line, own));
                entries.len() - 1
            });
        let values = &mut entries[at].1.values;
        match values.iter_mut().find(|(key, _)| *key == line.key) {
            Some((_, value)) => value.clone_from(&line.value),
            None => values.push((line.key.clone(), line.value.clone())),
        }
    }
    let entries: Vec<Entry> = entries.into_iter().map(|(_, entry)| entry).collect();
    written(&entries)
}

/// Whether a setting may stand in such a text at all (ToolSlots.cpp
/// `is_filament_nozzle_variant_key`): one a filament has several of.
pub fn is_filament_nozzle_key(key: &str) -> bool {
    is_filaments(key)
}

/// Whether a filament's value may stand in such a text, and whether
/// `value` is one of it (ToolSlots.cpp `validate_filament_nozzle_value`,
/// without its limits, which are `edge_config::range_of`).
pub fn is_filament_nozzle_value(key: &str, value: &str) -> bool {
    is_filaments(key) && !value.contains([',', '|', ':', '\n', '\r']) && is_value(key, value)
}

/// The nozzles a filament's value is asked for or set for: of one size, of
/// one flow, or of both; neither for any.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ForNozzles {
    /// In mm.
    pub size: Option<f64>,
    pub high_flow: Option<bool>,
}

impl ForNozzles {
    fn flow(self) -> Option<Mode> {
        self.high_flow.map(|high| match high {
            true => Mode::HighFlow,
            false => Mode::Standard,
        })
    }

    fn is(self, entry: &Entry) -> bool {
        let sized = match self.size {
            Some(size) => entry.size > 0.0 && same(entry.size, size),
            None => entry.size <= 0.0,
        };
        entry.tool == 0 && sized && entry.flow == self.flow()
    }
}

/// ToolSlots.cpp `format_filament_nozzle_variants`.
fn written(entries: &[Entry]) -> String {
    let of = |entry: &Entry| {
        let mut words = Vec::new();
        if entry.tool > 0 {
            words.push(format!("T{}", entry.tool));
        }
        if entry.size > 0.0 {
            words.push(format!("{}", entry.size));
        }
        match entry.flow {
            Some(Mode::HighFlow) => words.push("high_flow".into()),
            Some(_) => words.push("standard".into()),
            None => {}
        }
        let values = entry.values.iter().map(|(k, v)| format!("{k}={v}"));
        let values = values.collect::<Vec<_>>().join(", ");
        format!("{}: {values}", words.join(" "))
    };
    let said = entries.iter().filter(|entry| !entry.values.is_empty());
    said.map(of).collect::<Vec<_>>().join(" | ")
}

/// What a filament's text (`filament_nozzle_variants`) gives `key` on
/// nozzles of a size and flow, on no tool in particular: the entry that
/// says most of them (ToolSlots.cpp `apply_filament_nozzle_size_view`).
pub fn filament_value_for(text: &str, on: ForNozzles, key: &str) -> Option<String> {
    let (mut entries, _) = parse(text);
    entries.sort_by_key(Entry::weight);
    let fits = |entry: &&Entry| {
        let sized = entry.size <= 0.0 || on.size.is_some_and(|size| same(size, entry.size));
        entry.tool == 0 && sized && entry.flow.is_none_or(|flow| Some(flow) == on.flow())
    };
    let values = entries.iter().filter(fits).flat_map(|entry| &entry.values);
    values
        .filter(|(named, _)| named == key)
        .map(|(_, value)| value.clone())
        .next_back()
}

/// The text with `key` set for just those nozzles, or no longer set for
/// them (ToolSlots.cpp `set_filament_nozzle_value`). What of the text
/// cannot be read is left out, as there.
pub fn set_filament_value_for(
    text: &str,
    on: ForNozzles,
    key: &str,
    value: Option<&str>,
) -> String {
    let (mut entries, _) = parse(text);
    for entry in entries.iter_mut().filter(|entry| on.is(entry)) {
        entry.values.retain(|(named, _)| named != key);
    }
    if let Some(value) = value {
        let pair = (key.to_owned(), value.to_owned());
        match entries.iter_mut().find(|entry| on.is(entry)) {
            Some(entry) => entry.values.push(pair),
            None => entries.push(Entry {
                tool: 0,
                size: on.size.unwrap_or(0.0),
                flow: on.flow(),
                values: vec![pair],
            }),
        }
    }
    written(&entries)
}

/// What a text sets for just those nozzles.
pub fn filament_values_set_for(text: &str, on: ForNozzles) -> Vec<(String, String)> {
    let (entries, _) = parse(text);
    let own = entries.into_iter().filter(|entry| on.is(entry));
    own.flat_map(|entry| entry.values).collect()
}

/// The nozzle sizes a text names, small to large.
pub fn filament_value_sizes(text: &str) -> Vec<f64> {
    let mut sizes: Vec<f64> = (parse(text).0.iter())
        .filter(|entry| entry.size > 0.0)
        .map(|entry| entry.size)
        .collect();
    sizes.sort_by(f64::total_cmp);
    sizes.dedup_by(|a, b| same(*a, *b));
    sizes
}

/// ToolSlots.cpp `is_filament_nozzle_size_key`: whether a filament's value
/// can go by the nozzle: a number, a choice or a switch; the spool's and
/// the bed's do not.
pub fn goes_by_nozzle(key: &str) -> bool {
    const NOT: [&str; 22] = [
        // Texts: no value of one nozzle, and most hold a comma or a colon.
        "adaptive_pressure_advance_model",
        "filament_adaptive_flow_table",
        "filament_change_extrusion_role_gcode",
        "filament_end_gcode",
        "filament_notes",
        "filament_prime_tower_speed_factor_curve",
        "filament_ramming_parameters",
        "filament_start_gcode",
        "filament_cost",
        "filament_density",
        "filament_soluble",
        "filament_is_support",
        "filament_shrink",
        "filament_shrinkage_compensation_z",
        "required_nozzle_HRC",
        "temperature_vitrification",
        "fins_extrude_safe_temp",
        "chamber_temperature",
        "filament_flow_step_size",
        "pellet_flow_coefficient",
        "filament_change_length",
        "idle_temperature",
    ];
    is_filaments(key)
        && !NOT.contains(&key)
        && !key.ends_with("_plate_temp")
        && !key.ends_with("_plate_temp_initial_layer")
}

/// Lays a process that has values for each nozzle size, or one of a printer
/// that reads its process by tool, flow and size, out as one with values
/// for each extruder: each extruder's from the place that fits its nozzle
/// best (`edge_config::variants::place_for`), and where none does those it
/// reads without. Only where a nozzle has a process or values of its own to
/// lay beside them, as the reference does it (NozzleProcess.cpp
/// `fill_nozzle_process_slots`); read as they are otherwise
/// (`edge_config::variants::process_entry`).
pub(crate) fn by_size(settings: &mut Settings) -> Result<(), Failure> {
    if !edge_config::variants::reads_by_tool(settings) {
        return Ok(());
    }
    let layout = Layout::of(settings);
    let places = layout.ids.len();
    let nozzles: Vec<f64> = (settings.floats("nozzle_diameter")?.unwrap_or_default())
        .into_iter()
        .map(|size| size.unwrap_or(0.0))
        .collect();
    if nozzles.is_empty() {
        return Ok(());
    }
    let split = settings.flag("process_extruder_values")? == Some(true);
    let modes: Vec<Mode> = [Mode::Standard, Mode::HighFlow]
        .into_iter()
        .filter(|mode| {
            (layout.variants.iter()).any(|variant| flow_mode(variant) == Some(*mode))
                || *mode == Mode::Standard
        })
        .collect();
    let read = |size: usize, extruder: usize, mode: Mode| {
        (size == places)
            .then(|| {
                let fitted = nozzles[extruder];
                edge_config::variants::place_for(settings, extruder, fitted, mode.name())
            })
            .flatten()
            .unwrap_or_else(|| {
                if split {
                    layout.index(size, extruder, mode)
                } else {
                    layout.column(size, mode)
                }
            })
    };
    let mut laid = Vec::new();
    for key in PER_NOZZLE_KEYS {
        let Some(values) = settings.texts(key).filter(|own| own.len() > 1) else {
            continue;
        };
        let own = (0..nozzles.len())
            .flat_map(|extruder| modes.iter().map(move |mode| (extruder, *mode)))
            .map(|(extruder, mode)| values[read(values.len(), extruder, mode)].clone())
            .collect();
        laid.push((key, Value::Many(own)));
    }
    for (key, value) in laid {
        settings.insert(key, value);
    }
    let (mut ids, mut variants) = (Vec::new(), Vec::new());
    for extruder in 1..=nozzles.len() {
        for mode in &modes {
            ids.push(extruder.to_string());
            variants.push(match mode {
                Mode::Standard => "Direct Drive Standard".to_owned(),
                Mode::HighFlow => "Direct Drive High Flow".to_owned(),
            });
        }
    }
    settings.insert("print_extruder_id", Value::Many(ids));
    settings.insert("print_extruder_variant", Value::Many(variants));
    if layout.flow_support.len() < modes.len() {
        let names = modes.iter().map(|mode| mode.name().to_owned()).collect();
        settings.insert("process_flow_support", Value::Many(names));
    }
    settings.insert(SIZES, Value::Many(vec!["0".to_owned()]));
    if nozzles.len() > 1 {
        settings.insert("process_extruder_values", Value::One("1".to_owned()));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
