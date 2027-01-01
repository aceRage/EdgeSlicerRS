//! The pages of settings of the three kinds of preset: the process's
//! ("Quality", "Strength", "Speed", "Support", "Multimaterial", "Others"),
//! each filament's ("Filament", "Cooling", "Setting Overrides",
//! "Advanced", "Multimaterial", "Dependencies", "Notes") and the
//! printer's ("Basic information", "Machine G-code", "Multimaterial", an
//! "Extruder n" for each extruder, "Motion ability", "Notes"); every
//! option on them, what a project sets over its presets, and what the
//! engine does with each.
//!
//! - The pages and the options are data, `settings_pages.json`, made from
//!   the reference's own source by `tools/make_settings_pages.py`
//!   (Tab.cpp `TabPrint::build`, `TabFilament::build`,
//!   `TabPrinter::build_fff` and the rest; PrintConfig.cpp
//!   `PrintConfigDef`). Nothing here names an option but the rules and
//!   the four the page set before there were pages.
//! - A value set here is the project's own, over the preset
//!   ([`Choices::over`] for the process, [`Choices::filament_over`] for
//!   each filament, [`Choices::printer_over`] for the printer); it goes
//!   into the settings a slice uses ([`overrides`]) and stays through a
//!   change of preset or printer, as the reference carries what was
//!   changed by hand (Tab.cpp `capture_print_settings_carry`).
//! - A filament's value is that filament's alone: the one entry of a list
//!   with a value for each filament. An extruder's likewise, its options
//!   named `key#n` (n from 0) as the reference names a field of one
//!   extruder. A list with a value for each nozzle flow (Standard, High
//!   Flow) or each mode (normal, silent) is shown and set as the process
//!   pages do it: the first value, set alike for every flow; of the
//!   machine limits the normal mode's alone.
//! - Whether an option is followed is said by the list in [`standing`];
//!   whether this print has a use for it, and the notes on it, are the
//!   engine's own answer for the settings as they stand
//!   ([`edge_engine::followed_in`]).
//! - Which options are shown and which are greyed out is the reference's
//!   (`ConfigManipulation::toggle_print_fff_options` in [`rules`],
//!   `TabFilament::toggle_options` in [`filament_rules`],
//!   `TabPrinter::toggle_options` in [`printer_rules`]).

mod bed_leveling;
pub(super) mod color_pattern;
pub(super) mod extruder_count;
mod filament_rules;
pub(super) mod flow_curves;
pub(super) mod flows;
mod for_nozzles;
pub(super) mod gcode_box;
pub(super) mod items;
pub(super) mod kept;
mod needs;
mod nozzle_page;
pub(super) mod nozzle_table;
mod own_needs;
pub(crate) mod plate_vase;
mod printer_rules;
mod rules;
mod short_layers;
mod standing;
pub(super) mod support_groups;
pub(super) mod support_sets;
mod tower_defaults;

use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
};

use edge_config::{Settings, Value as Setting, filaments::FILAMENT_NUMBERS, object_own};
use edge_engine::{Chosen, Overrides};
use flows::{Layout, View};
use serde_json::{Value, json};

pub(super) use needs::Pair;

use super::{
    Choices, File, Session,
    i18n::{fill, tr},
    lock, text,
};

/// The pages, as `tools/make_settings_pages.py` writes them.
const PAGES: &str = include_str!("settings_pages.json");

/// The three kinds of preset, each with its pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Book {
    Process,
    Filament,
    Printer,
}

impl Book {
    fn name(self) -> &'static str {
        match self {
            Book::Process => "process",
            Book::Filament => "filament",
            Book::Printer => "printer",
        }
    }

    /// The kind a call names (`kind`), the process's when it names none.
    pub(super) fn of(args: &Value) -> Result<Book, String> {
        match text(args, "kind") {
            None | Some("process") => Ok(Book::Process),
            Some("filament") => Ok(Book::Filament),
            Some("printer") => Ok(Book::Printer),
            Some(other) => Err(format!("there are no {other} settings")),
        }
    }
}

/// What kind of value an option takes (PrintConfig.cpp `coFloat` and the
/// rest, a list of them counting as what it is a list of).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bool,
    Int,
    Float,
    Percent,
    FloatOrPercent,
    Enum,
    Text,
    /// Several texts, a line each.
    Texts,
    /// Points "XxY", several joined by commas.
    Points,
}

/// Where a filament's override takes its value from while it is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fallback {
    Printer,
    Process,
}

/// What the reference says of one option, as far as a value is checked
/// against it.
struct Described {
    label: String,
    kind: Kind,
    /// One value for each nozzle or flow variant; set alike for all.
    list: bool,
    /// Of a filament or a printer: a value for each filament or extruder.
    vector: bool,
    /// A value for the normal mode, then the silent: the first is set.
    modes: bool,
    min: Option<f64>,
    max: Option<f64>,
    /// The most a length may be, where a percentage may be more.
    max_literal: Option<f64>,
    /// The values of a list to pick from.
    values: Vec<String>,
    /// May be "nil", which takes the value from elsewhere.
    nullable: bool,
    /// A text of several lines (G-code, notes), which the settings hold
    /// with its line breaks, quotes and backslashes escaped.
    escaped: bool,
    /// A filament's override of a printer's or a process's option.
    fallback: Option<(Fallback, String)>,
    /// Why it cannot be set here, when it cannot.
    fixed: Option<&'static str>,
}

/// One page: its title, the options on each of its lines, and when it is
/// there.
struct Page {
    title: String,
    /// One page for each extruder ("Extruder %d"), its options `key#n`.
    per_extruder: bool,
    /// The G-code flavors it is shown for, when not for every one.
    flavors: Option<Vec<String>>,
    lines: Vec<Vec<String>>,
}

struct Pages {
    json: Value,
    options: BTreeMap<String, Described>,
    pages: Vec<Page>,
}

/// What the page says of an option that is set in a dialog of the
/// reference's own.
const IN_A_DIALOG: &str = "Set in a dialog of its own in the reference (the bed shape, the ramming, the compatible printers and processes), which is not built here yet; shown as the preset has it.";
/// Of a filament preset's setting that is not a filament's (the
/// conditions on the printers and processes it is offered with).
const THE_PRESETS_OWN: &str = "Says which printers and processes the preset is offered with: kept with a saved preset, and presets are not saved yet.";

fn read(book: Book, all: &Value) -> Pages {
    let mut json = all[book.name()].clone();
    // Those that name a filament are picked from the project's.
    for key in FILAMENT_NUMBERS {
        if let Some(option) = json["options"]
            .get_mut(key)
            .filter(|_| book == Book::Process)
        {
            // What 0 stands for (Plater.cpp, the dynamic lists).
            option["filament"] = json!(match key {
                "top_surface_filament" | "bottom_surface_filament" => "walls",
                "ironing_filament" => "ironed",
                _ => "default",
            });
        }
    }
    // On none of the reference's pages, though its tooltip is written for one:
    // here it comes after the other settings of mixes, and is in the dialog of
    // a mix too (`mixed.rs`).
    if book == Book::Process {
        let groups = (json["pages"].as_array_mut().into_iter().flatten())
            .flat_map(|page| page["groups"].as_array_mut().into_iter().flatten());
        for lines in groups.filter_map(|group| group["lines"].as_array_mut()) {
            let of_mixes = |line: &Value| line["keys"][0] == "dithering_local_z_infill";
            if let Some(at) = lines.iter().position(of_mixes) {
                lines.insert(at + 1, json!({ "keys": [super::mixed::BIAS] }));
            }
        }
        json["options"][super::mixed::BIAS] = json!({
            "label": "Enable mixed filament bias",
            "type": "bool",
            "tooltip": "Show and apply the per-row mixed filament Bias control.\n\nWhen enabled, the selected filament in a mixed pair is recessed slightly so the other component becomes more visible.\n\nBias is ignored for grouped wall patterns, same-layer pointillisme, and Local Z dithering.",
            "mode": "advanced",
            "default": "0",
        });
    }
    let options = json["options"]
        .as_object()
        .expect("options")
        .iter()
        .map(|(key, option)| {
            let vector = option["vector"].as_bool().unwrap_or(false);
            let kind = match option["type"].as_str() {
                Some("bool") => Kind::Bool,
                Some("int") => Kind::Int,
                Some("float") => Kind::Float,
                Some("percent") => Kind::Percent,
                Some("float_or_percent") => Kind::FloatOrPercent,
                Some("enum") => Kind::Enum,
                // A filament's or an extruder's one text.
                Some("strings") if book != Book::Process => Kind::Text,
                Some("strings") => Kind::Texts,
                Some("point" | "points") => Kind::Points,
                _ => Kind::Text,
            };
            let fixed = if key == "small_area_infill_flow_compensation_model" {
                // Its dialog is built (`flow_curves`).
                None
            } else if option["widget"].as_bool() == Some(true) {
                Some(IN_A_DIALOG)
            } else if option["readonly"].as_bool() == Some(true) {
                Some("It is not changed by hand.")
            } else if book == Book::Filament && !vector {
                Some(THE_PRESETS_OWN)
            } else {
                None
            };
            let fallback = match (option["override"].as_str(), option["of"].as_str()) {
                (Some("printer"), Some(of)) => Some((Fallback::Printer, of.to_owned())),
                (Some("process"), Some(of)) => Some((Fallback::Process, of.to_owned())),
                _ => None,
            };
            let described = Described {
                label: option["label"].as_str().unwrap_or(key).to_owned(),
                kind,
                list: option["list"].as_bool().unwrap_or(false),
                vector,
                modes: option["modes"].as_bool().unwrap_or(false),
                min: option["min"].as_f64(),
                max: option["max"].as_f64(),
                max_literal: option["max_literal"].as_f64(),
                values: option["values"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|value| value.as_str().map(str::to_owned))
                    .collect(),
                nullable: option["nullable"].as_bool().unwrap_or(false) || fallback.is_some(),
                escaped: kind == Kind::Text
                    && (option["code"].as_bool() == Some(true)
                        || option["multiline"].as_bool() == Some(true)),
                fallback,
                fixed,
            };
            (key.clone(), described)
        })
        .collect();
    let pages = json["pages"]
        .as_array()
        .expect("pages")
        .iter()
        .map(|page| Page {
            title: page["title"].as_str().unwrap_or_default().to_owned(),
            per_extruder: page["per"].as_str() == Some("extruder"),
            flavors: page["flavors"].as_array().map(|flavors| {
                flavors
                    .iter()
                    .filter_map(|flavor| flavor.as_str().map(str::to_owned))
                    .collect()
            }),
            lines: page["groups"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|group| group["lines"].as_array().into_iter().flatten())
                .map(|line| {
                    line["keys"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|key| key.as_str().map(str::to_owned))
                        .collect()
                })
                .collect(),
        })
        .collect();
    Pages {
        json,
        options,
        pages,
    }
}

/// What a setting's page calls it, in the page's language.
pub(super) fn label(key: &str) -> Option<String> {
    [Book::Process, Book::Filament, Book::Printer]
        .into_iter()
        .find_map(|book| pages(book).options.get(key))
        .map(|option| tr(&option.label))
}

/// What an object sets in its filaments' place, a line each with the
/// setting's name, its value and its unit (GUI_ObjectList.cpp
/// `filament_overrides_tooltip`); empty where it follows them in all.
pub(super) fn filament_overrides(own: &[(String, String)]) -> Vec<String> {
    let settings =
        edge_config::bambu::object_settings(own.iter().map(|(key, value)| (&**key, &**value)));
    let mut keys: Vec<&str> = (object_own::chosen(&settings).into_iter())
        .map(|(key, _)| key)
        .collect();
    if object_own::degrees(&settings) != 0 {
        keys.push(object_own::TEMPERATURE);
    }
    keys.sort_unstable();
    let options = &pages(Book::Process).json["options"];
    let line = |key: &str| {
        let option = &options[key];
        let value = settings.text(key)?.trim();
        let label = (option["full_label"].as_str())
            .or(option["label"].as_str())
            .map_or_else(|| key.to_owned(), tr);
        let listed = (option["values"].as_array())
            .and_then(|values| values.iter().position(|each| each == value))
            .and_then(|at| option["labels"][at].as_str());
        let shown = match (listed, option["unit"].as_str()) {
            (Some(listed), _) => tr(listed),
            (None, Some(unit)) if !value.ends_with('%') => format!("{value} {}", tr(unit)),
            _ => value.to_owned(),
        };
        Some(format!("{label}: {shown}"))
    };
    keys.into_iter().filter_map(line).collect()
}

/// Whether the pages of a book have a setting, and then whether each
/// extruder has one of its own.
pub(super) fn known(book: Book, key: &str) -> Option<bool> {
    let pages = pages(book);
    pages.options.contains_key(key).then(|| {
        (pages.pages.iter())
            .any(|page| page.per_extruder && page.lines.iter().flatten().any(|named| named == key))
    })
}

fn pages(book: Book) -> &'static Pages {
    static PAGES_READ: OnceLock<[Pages; 3]> = OnceLock::new();
    let all = PAGES_READ.get_or_init(|| {
        let all: Value = serde_json::from_str(PAGES).expect("settings_pages.json is JSON");
        [Book::Process, Book::Filament, Book::Printer].map(|book| read(book, &all))
    });
    match book {
        Book::Process => &all[0],
        Book::Filament => &all[1],
        Book::Printer => &all[2],
    }
}

/// An option's name on the page, and the option and extruder it is of:
/// `retraction_length#1` is extruder 2's retraction length.
fn address(key: &str) -> (&str, Option<usize>) {
    match key.split_once('#') {
        Some((key, extruder)) => (key, extruder.parse().ok()),
        None => (key, None),
    }
}

/// A text as the reference writes it in its settings
/// (`escape_string_cstyle`): line breaks, quotes and backslashes escaped.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\r' => out.push_str("\\r"),
            '\n' => out.push_str("\\n"),
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// The text an escaped one stands for (`unescape_string_cstyle`).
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
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// A value of the pages as the settings hold the text of it.
fn stored(option: &Described, value: &str) -> String {
    if option.escaped {
        escaped(value)
    } else {
        value.to_owned()
    }
}

/// A number as short as it can be written: 0.30 is "0.3", 3.0 is "3".
fn plain(number: f64) -> String {
    format!("{number}")
}

/// What is said when a value is outside what an option takes, in the
/// reference's words (Field.cpp): with both limits, the message the
/// reference gives with them (l.483); with one, "Value is out of range."
/// (l.498), which here is followed by the limit, "(≥ 0)". The option's
/// label comes first.
fn out_of_range(option: &Described, shown: &str, least: Option<f64>, most: Option<f64>) -> String {
    let label = tr(&option.label);
    match (least, most) {
        (Some(least), Some(most)) => format!(
            "{label}: {}",
            fill(
                &tr("Value %s is out of range. The valid range is from %d to %d."),
                &[&shown, &plain(least), &plain(most)]
            )
        ),
        (Some(least), None) => {
            format!(
                "{label}: {} (≥ {})",
                tr("Value is out of range."),
                plain(least)
            )
        }
        (None, Some(most)) => {
            format!(
                "{label}: {} (≤ {})",
                tr("Value is out of range."),
                plain(most)
            )
        }
        (None, None) => format!("{label}: {}", tr("Value is out of range.")),
    }
}

/// Whether a text is a point, "XxY" (PrintConfig.cpp `ConfigOptionPoint`).
fn is_point(text: &str) -> bool {
    text.split_once('x').is_some_and(|(x, y)| {
        [x, y]
            .iter()
            .all(|part| part.trim().parse::<f64>().is_ok_and(f64::is_finite))
    })
}

/// A value for an option as the settings hold it, or why it cannot be
/// one: not a number, outside the option's range, not one of its list.
fn checked(option: &Described, value: &Value) -> Result<String, String> {
    let label = &option.label;
    let given = match value {
        Value::Bool(on) => if *on { "1" } else { "0" }.to_owned(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        _ => return Err(format!("{label} cannot be {value}")),
    };
    let entered = given.trim();
    // An override turned off, which takes its value from elsewhere.
    if option.nullable && entered == "nil" {
        return Ok("nil".into());
    }
    let number = |entered: &str| -> Result<f64, String> {
        match entered.trim().parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(number),
            _ => Err(format!("{}: {}", tr(label), tr("Invalid numeric."))),
        }
    };
    let within = |number: f64, shown: &str, most: Option<f64>| -> Result<(), String> {
        let under = option.min.is_some_and(|least| number < least);
        let over = most.is_some_and(|most| number > most);
        if under || over {
            return Err(out_of_range(option, shown, option.min, most));
        }
        Ok(())
    };
    match option.kind {
        Kind::Bool => match entered {
            "1" | "true" => Ok("1".into()),
            "0" | "false" => Ok("0".into()),
            _ => Err(format!("{label} is on or off, not \"{entered}\"")),
        },
        Kind::Int => {
            let number = number(entered)?;
            if number.fract() != 0.0 {
                // Field.cpp says no more of a whole number (l.537).
                return Err(format!("{}: {}", tr(label), tr("Invalid numeric.")));
            }
            within(number, entered, option.max)?;
            Ok(plain(number))
        }
        Kind::Float => {
            if entered.ends_with('%') {
                return Err(fill(&tr("%s can't be a percentage"), &[&tr(label)]));
            }
            let number = number(entered)?;
            within(number, entered, option.max)?;
            Ok(plain(number))
        }
        Kind::Percent => {
            let number = number(entered.trim_end_matches('%'))?;
            let shown = format!("{}%", plain(number));
            within(number, &shown, option.max)?;
            Ok(shown)
        }
        Kind::FloatOrPercent => match entered.strip_suffix('%') {
            Some(percent) => {
                let number = number(percent)?;
                let shown = format!("{}%", plain(number));
                within(number, &shown, option.max)?;
                Ok(shown)
            }
            None => {
                let number = number(entered)?;
                within(number, entered, option.max_literal.or(option.max))?;
                Ok(plain(number))
            }
        },
        Kind::Enum => {
            if option.values.iter().any(|known| known == entered) {
                Ok(entered.to_owned())
            } else {
                Err(format!(
                    "{label} cannot be \"{entered}\"; it is one of {}",
                    option.values.join(", ")
                ))
            }
        }
        Kind::Points => {
            let points: Vec<&str> = entered.split(',').map(str::trim).collect();
            if points.iter().all(|point| is_point(point)) {
                Ok(points.join(","))
            } else {
                Err(format!(
                    "{label}: \"{entered}\" is not points in the form XxY, XxY, ..."
                ))
            }
        }
        Kind::Text => Ok(given),
        Kind::Texts => Ok(given
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")),
    }
}

/// One text of a setting as the pages show it: a number as short as it
/// can be written, a tick as 1 or 0.
fn shown_text(option: &Described, first: &str) -> String {
    let number = |text: &str| text.trim().parse::<f64>().ok().map(plain);
    let as_it_is = || first.to_owned();
    if first.trim() == "nil" {
        return "nil".into();
    }
    match option.kind {
        Kind::Bool => match first.trim() {
            "1" | "true" => "1".into(),
            "0" | "false" => "0".into(),
            _ => as_it_is(),
        },
        Kind::Int | Kind::Float => number(first).unwrap_or_else(as_it_is),
        Kind::Percent => number(first.trim().trim_end_matches('%'))
            .map_or_else(as_it_is, |number| format!("{number}%")),
        Kind::FloatOrPercent => match first.trim().strip_suffix('%') {
            Some(percent) => number(percent).map_or_else(as_it_is, |number| format!("{number}%")),
            None => number(first).unwrap_or_else(as_it_is),
        },
        Kind::Text if option.escaped => unescaped(first),
        Kind::Enum | Kind::Text | Kind::Points => as_it_is(),
        Kind::Texts => first
            .lines()
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// A setting as the pages show it: of a list with a value for each
/// variant the first, of several texts a line each, of points all of
/// them, a number as short as it can be written.
fn shown(option: &Described, value: &Setting) -> String {
    let first = match value {
        Setting::One(text) => text.as_str(),
        Setting::Many(items) if option.kind == Kind::Texts => {
            return items
                .iter()
                .map(|item| item.trim_matches(['\n', '\r']))
                .filter(|item| !item.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
        }
        Setting::Many(items) if option.kind == Kind::Points => {
            return items.join(",");
        }
        Setting::Many(items) => items.first().map_or("", String::as_str),
    };
    shown_text(option, first)
}

/// Entry `index` of a setting with a value for each filament or
/// extruder, as the pages show it: the last where the list is shorter,
/// as the engine reads it.
fn shown_at(option: &Described, value: &Setting, index: usize) -> String {
    match value {
        Setting::One(text) => shown_text(option, text),
        Setting::Many(items) => items
            .get(index)
            .or(items.last())
            .map_or_else(String::new, |text| shown_text(option, text)),
    }
}

/// A value of the pages as the settings hold it, in the shape `under`
/// has it in: a list with a value for each variant keeps its length; of
/// one with a value for each mode only the first is set.
fn held(option: &Described, value: &str, under: Option<&Setting>) -> Setting {
    if option.kind == Kind::Texts {
        let lines: Vec<String> = value.lines().map(str::to_owned).collect();
        return if lines.is_empty() {
            Setting::Many(vec![String::new()])
        } else {
            Setting::Many(lines)
        };
    }
    if option.kind == Kind::Points {
        return Setting::Many(value.split(',').map(str::to_owned).collect());
    }
    match under {
        Some(Setting::Many(items)) if option.modes && !items.is_empty() => {
            let mut items = items.clone();
            items[0] = value.to_owned();
            Setting::Many(items)
        }
        Some(Setting::Many(items)) if option.list || option.vector => {
            Setting::Many(vec![stored(option, value); items.len().max(1)])
        }
        _ if option.vector => Setting::Many(vec![stored(option, value)]),
        _ => Setting::One(stored(option, value)),
    }
}

/// What a project is sliced with beside its file: the presets chosen and
/// the settings the file carries.
pub(super) struct Basis {
    pub(super) chosen: Chosen,
    pub(super) project: Option<Arc<Settings>>,
    /// How many filaments there are.
    pub(super) filaments: usize,
    /// Where the vendors' profiles are: nozzles of two sizes print each
    /// with a process of its own size, picked from them (edge-engine
    /// `nozzle_process`).
    profiles: Option<PathBuf>,
    /// The person's processes chosen for single nozzles, and those kept
    /// inside the project.
    pub(super) own_processes: Vec<(String, Settings)>,
    /// The process's settings "Edit nozzles separately", "Edit by nozzle
    /// size" or their links laid out anew ([`flows::switched`]).
    pub(super) relaid: Vec<String>,
    /// The printer has its nozzles as they are set by hand
    /// ([`extruder_count::laid`]): what its preset itself has there, by the
    /// pages' names; none where nothing of them is set.
    nozzles_were: Option<BTreeMap<String, String>>,
    /// What objects, parts and height ranges have of their own of what
    /// decides on more fill for short layers.
    own_fill: short_layers::OwnFill,
}

impl Basis {
    /// Whether the project's own settings are not as its file has them.
    pub(super) fn is_laid(&self) -> bool {
        !self.relaid.is_empty() || self.nozzles_were.is_some()
    }

    /// Whether all filaments go through one nozzle.
    fn shares_nozzle(&self) -> bool {
        let one = extruder_count::ONE_NOZZLE;
        let set = self.printer().and_then(|own| own.flag(one).ok().flatten());
        set.or_else(|| edge_config::reference_defaults().flag(one).ok().flatten()) == Some(true)
    }

    /// How many extruders the printer's preset has itself.
    fn preset_extruders(&self) -> usize {
        let own = self.nozzles_were.as_ref();
        let own = own.and_then(|own| own.get(extruder_count::COUNT)?.parse().ok());
        own.unwrap_or_else(|| self.printer().map_or(1, printer_rules::extruders))
    }

    /// The printer's settings: the preset's, else the project's own.
    pub(super) fn printer(&self) -> Option<&Settings> {
        self.under(Book::Printer)
    }

    /// The settings a value set by hand lies over: the preset's when
    /// presets are chosen, else the project's own.
    fn under(&self, book: Book) -> Option<&Settings> {
        let preset = match book {
            Book::Process => self.chosen.process.as_ref(),
            Book::Printer => self.chosen.machine.as_ref(),
            Book::Filament => self.chosen.filaments.first(),
        };
        preset
            .map(|(_, settings)| settings)
            .or(self.project.as_deref())
    }

    /// The process's settings, and how it lays out its values for each
    /// nozzle flow.
    pub(super) fn flows(&self) -> (&Settings, Layout) {
        static NONE: OnceLock<Settings> = OnceLock::new();
        let none = || NONE.get_or_init(Settings::default);
        let process = self.under(Book::Process).unwrap_or_else(none);
        (process, Layout::of(process))
    }
}

/// What the person set over the presets and the project, for the engine:
/// the bed type, every process and printer option set here in the shape
/// the settings under it have it in, and each filament's and extruder's
/// own values.
pub(super) fn overrides(choices: &Choices, basis: &Basis) -> Overrides {
    let mut settings = Settings::default();
    let mut extruders: Vec<Settings> = Vec::new();
    let (process, layout) = basis.flows();
    // The nozzles' own places, over a project's settings as over a preset's.
    for key in &basis.relaid {
        if let Some(value) = process.get(key) {
            settings.insert(key, value.clone());
        }
    }
    for (book, over) in [
        (Book::Process, &choices.over),
        (Book::Printer, &choices.printer_over),
    ] {
        let under = basis.under(book);
        for (name, value) in over {
            let (key, extruder) = address(name);
            let Some(option) = pages(book).options.get(key) else {
                continue;
            };
            // The printer has that many already ([`Basis`]).
            if key == extruder_count::COUNT {
                continue;
            }
            // A process's value for one nozzle flow: its place in the
            // list, over what is set for all of them (`key`, which comes
            // before `key#..`).
            if book == Book::Process && name.contains('#') {
                let now = settings
                    .get(key)
                    .or_else(|| flows::value_in(process, key))
                    .cloned();
                let set = flows::split(name)
                    .1
                    .filter(|_| layout.takes(name, process))
                    .and_then(|place| layout.with(now.as_ref(), place, stored(option, value)));
                if let Some(set) = set {
                    settings.insert(key, set);
                }
                continue;
            }
            match extruder {
                Some(extruder) => {
                    if extruders.len() <= extruder {
                        extruders.resize_with(extruder + 1, Settings::default);
                    }
                    extruders[extruder].insert(key, Setting::One(stored(option, value)));
                }
                None => {
                    let below = under
                        .and_then(|settings| settings.get(key))
                        .or_else(|| edge_config::reference_defaults().get(key));
                    settings.insert(key, held(option, value, below));
                }
            }
        }
    }
    let printer = basis.chosen.machine.as_ref().map(|(_, printer)| printer);
    let project = basis.project.as_deref();
    if let Some(multiplier) = choices.flushing.over(choices, printer, project) {
        settings.insert("flush_multiplier", multiplier);
    }
    choices.nozzles.over(choices, basis, &mut settings);
    let filaments = choices
        .filament_over
        .iter()
        .map(|own| {
            let mut settings = Settings::default();
            for (key, value) in own {
                if let Some(option) = pages(Book::Filament).options.get(key) {
                    settings.insert(key.clone(), Setting::One(stored(option, value)));
                }
            }
            settings
        })
        .collect();
    Overrides {
        bed_type: choices.bed_type.clone(),
        settings,
        filaments,
        extruders,
        profiles: basis.profiles.clone(),
        own_processes: basis.own_processes.clone(),
        ..Overrides::default()
    }
}

/// What is set by hand for one book (and filament, from 0).
fn over_of(choices: &Choices, book: Book, filament: usize) -> Option<&BTreeMap<String, String>> {
    match book {
        Book::Process => Some(&choices.over),
        Book::Printer => Some(&choices.printer_over),
        Book::Filament => choices.filament_over.get(filament),
    }
}

fn over_mut(choices: &mut Choices, book: Book, filament: usize) -> &mut BTreeMap<String, String> {
    match book {
        Book::Process => &mut choices.over,
        Book::Printer => &mut choices.printer_over,
        Book::Filament => {
            if choices.filament_over.len() <= filament {
                choices
                    .filament_over
                    .resize_with(filament + 1, BTreeMap::new);
            }
            &mut choices.filament_over[filament]
        }
    }
}

/// Leaves out what is no longer set: an empty filament at the end.
fn tidy(choices: &mut Choices) {
    while choices.filament_over.last().is_some_and(BTreeMap::is_empty) {
        choices.filament_over.pop();
    }
}

/// Which pages are asked about: a book, and of the filaments the one
/// (from 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Asked {
    book: Book,
    filament: usize,
    /// Of a process's values for each nozzle flow, which.
    view: View,
    /// The nozzle, from 0, whose process is shown (`nozzle_page`); none for
    /// the plate's.
    tool: Option<usize>,
    /// Of a filament's values for each nozzle flow and size, which.
    nozzles: for_nozzles::Nozzles,
}

impl Session {
    /// The presets a project's choices name, found, and the settings its
    /// file carries.
    pub(super) fn basis(&self, choices: &Choices, file: Option<&File>) -> Result<Basis, String> {
        let chosen = match (choices.from_presets, &choices.vendor) {
            (true, Some(vendor)) => {
                let filaments: Vec<&str> = choices.filaments.iter().map(String::as_str).collect();
                self.choose_presets(
                    vendor,
                    choices.machine.as_deref(),
                    choices.process.as_deref(),
                    &filaments,
                    &choices.inside,
                )?
            }
            _ => Chosen::default(),
        };
        let mut chosen = chosen;
        let mut project = file.and_then(|file| file.model.underlying().cloned());
        let own_processes = self.nozzles_own_processes(choices, project.as_deref());
        // The printer with its nozzles as set by hand, before the process is
        // laid out for them.
        let printer = (chosen.machine.as_ref().map(|(_, printer)| printer)).or(project.as_deref());
        let laid = printer.and_then(|own| extruder_count::laid(own, &choices.printer_over));
        let nozzles_were = laid.map(|(printer, were)| {
            match &mut chosen.machine {
                Some((_, machine)) => *machine = printer,
                None => project = Some(Arc::new(printer)),
            }
            were
        });
        let mut relaid = Vec::new();
        if choices.over.keys().any(|name| flows::is_switch(name)) {
            let printer = (chosen.machine.as_ref().map(|(_, printer)| printer))
                .or(project.as_deref())
                .map_or(1, printer_rules::extruders);
            let process =
                (chosen.process.as_ref().map(|(_, process)| process)).or(project.as_deref());
            let next =
                process.and_then(|was| Some((was, flows::switched(was, &choices.over, printer)?)));
            if let Some((was, next)) = next {
                relaid = (next.iter())
                    .filter(|(key, value)| was.get(key) != Some(value))
                    .map(|(key, _)| key.to_owned())
                    .collect();
                match &mut chosen.process {
                    Some((_, process)) => *process = next,
                    None => project = Some(Arc::new(next)),
                }
            }
        }
        Ok(Basis {
            filaments: file
                .map_or(0, |file| file.model.filament_count())
                .max(chosen.filaments.len()),
            chosen,
            // What the presets are laid over: the file's own settings, or
            // what says what its filaments are once they were changed.
            project,
            profiles: self.profiles(),
            own_processes,
            relaid,
            nozzles_were,
            own_fill: file.map_or_else(short_layers::OwnFill::default, |file| {
                short_layers::own_fill(&file.model)
            }),
        })
    }

    /// Whether a kind's pages have a group of that title on that page,
    /// both by the reference's message id (an extruder's page by its
    /// "Extruder %d").
    pub(super) fn has_group(book: Book, page: &str, group: &str) -> bool {
        pages(book).json["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|each| each["title"] == page)
            .flat_map(|each| each["groups"].as_array().into_iter().flatten())
            .any(|each| each["title"] == group)
    }

    /// The pages of a kind of preset and their options, as the reference
    /// has them.
    pub(super) fn settings_pages(book: Book) -> Value {
        pages(book).json.clone()
    }

    /// Which book, and which filament: `filament` counts from 1 and is one
    /// the project has.
    fn asked(args: &Value, book: Book, filaments: usize) -> Result<Asked, String> {
        let filament = match (book, args.get("filament").and_then(Value::as_u64)) {
            (Book::Filament, Some(number)) => {
                let number = usize::try_from(number).unwrap_or(usize::MAX);
                if number == 0 || number > filaments {
                    return Err(format!(
                        "the project has {filaments} filament(s); there is no filament {number}"
                    ));
                }
                number - 1
            }
            (Book::Filament, None) => return Err("filament was not given".into()),
            _ => 0,
        };
        let view = match book {
            Book::Process => View::of(args)?,
            _ => View::default(),
        };
        let tool = match (book, args.get("tool")) {
            (Book::Process, Some(tool)) if !tool.is_null() => {
                let tool = tool.as_u64().and_then(|tool| usize::try_from(tool).ok());
                Some(
                    tool.and_then(|tool| tool.checked_sub(1))
                        .ok_or("tool is not a number from 1")?,
                )
            }
            _ => None,
        };
        let nozzles = match book {
            Book::Filament => for_nozzles::Nozzles::of(args)?,
            _ => Default::default(),
        };
        Ok(Asked {
            book,
            filament,
            view,
            tool,
            nozzles,
        })
    }

    /// The settings of a project of one kind (and filament): each option's
    /// value by the preset, what is set over it, and what the engine and
    /// the rules say of it with the settings as they stand.
    pub(super) fn settings(&self, args: &Value, book: Book) -> Result<Value, String> {
        let (id, choices, file, filaments, taken) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
                project.taken.clone(),
            )
        };
        let asked = Self::asked(args, book, filaments)?;
        let (choices, basis) = self.fitted(id, choices, file.as_deref())?;
        let mut answer = described(id, asked, &choices, &basis, filaments);
        if book == Book::Process {
            // What a change of printer took along.
            answer["taken"] = taken.json(&choices);
        }
        Ok(answer)
    }

    /// Sets an option over the preset (`key`, `value`), gives it back to
    /// the preset (`value` null), or gives all of the book's (and the
    /// filament's) back (`reset`). A value the option does not take, or
    /// one the engine would stop at, is refused and nothing is changed; but
    /// for a G-code, which is kept as it is typed.
    pub(super) fn settings_set(&self, args: &Value, book: Book) -> Result<Value, String> {
        if let Some(nozzle) = Self::asked(args, book, usize::MAX)?.tool {
            return self.nozzle_process_set(args, nozzle);
        }
        let (id, mut choices, file, filaments, declined, plate) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
                project.kept_gaps.clone(),
                project.plate,
            )
        };
        // A No to the offer of no gap under the support's interface.
        let mut declines = None;
        let mut asked = Self::asked(args, book, filaments)?;
        let was = choices.clone();
        let basis = self.basis(&choices, file.as_deref())?;
        let (process, layout) = basis.flows();
        let extruders = basis.printer().map_or(1, printer_rules::extruders);
        let shares_nozzle = basis.shares_nozzle();
        if book == Book::Process {
            choices.over = layout.spread(&choices.over, process);
        }
        if args.get("reset").and_then(Value::as_bool) == Some(true) {
            over_mut(&mut choices, book, asked.filament).clear();
        } else if let Some(separate) =
            (args.get("separate").and_then(Value::as_bool)).filter(|_| book == Book::Process)
        {
            let how = (Apart::Nozzles, separate);
            let question =
                self.set_apart(args, how, asked, &mut choices, &basis, file.as_deref())?;
            if let Some(question) = question {
                return Ok(json!({ "question": question.json(flows::SEPARATE) }));
            }
        } else if let Some(by_size) =
            (args.get("by_size").and_then(Value::as_bool)).filter(|_| book == Book::Process)
        {
            let how = (Apart::Sizes, by_size);
            let question =
                self.set_apart(args, how, asked, &mut choices, &basis, file.as_deref())?;
            if let Some(question) = question {
                return Ok(json!({ "question": question.json(flows::SIZES) }));
            }
        } else if let Some(from) = (book == Book::Process)
            .then(|| flows::copy_from(args))
            .transpose()?
            .flatten()
        {
            // "Copy Standard to High flow", and the choice "Both" asks for
            // (Tab.cpp `on_copy_standard_to_high_flow`,
            // `enter_flow_variant_both`).
            let settled = edge_engine::settled(
                &basis.chosen,
                &overrides(&choices, &basis),
                basis.project.as_deref(),
            )
            .map_err(|failed| failed.to_string())?;
            let preset = preset_values(asked, &choices, &basis);
            for (key, place, value) in flows::copied(&layout, &settled, asked.view, from) {
                let Some(option) = pages(Book::Process).options.get(key) else {
                    continue;
                };
                give(
                    &mut choices.over,
                    &preset,
                    place.name(key),
                    shown_text(option, &value),
                );
            }
        } else {
            let mut name = text(args, "key").ok_or("key was not given")?;
            // One value by the name it is set under (`preset_transfer`).
            if let (Book::Process, (key, Some(place))) = (book, flows::split(name)) {
                if !layout.takes(name, process) {
                    return Err(match place.nozzle.size() {
                        Some(size) => format!(
                            "{key}: the process has no values of its own for {size} mm nozzles (\"Edit by nozzle size\" on the Speed page gives it some)"
                        ),
                        None => format!("the process has no value of its own for {name}"),
                    });
                }
                asked.view = View::at(place);
                name = key;
            }
            let (key, extruder) = address(name);
            let option = pages(book)
                .options
                .get(key)
                .ok_or_else(|| format!("there is no {} setting named {key}", book.name()))?;
            let per_extruder = pages(book).pages.iter().any(|page| {
                page.per_extruder && page.lines.iter().flatten().any(|named| named == key)
            });
            // The values of a process setting the pages show of it.
            let held_in: Vec<String> = if book == Book::Process && layout.holds(name) {
                let under = flows::value_in(process, key);
                (layout.seen(under, asked.view).iter())
                    .map(|place| place.name(key))
                    .collect()
            } else {
                vec![name.to_owned()]
            };
            if name.contains('#') && (extruder.is_none() || !per_extruder) {
                return Err(format!("{} is not an extruder's own", option.label));
            }
            if per_extruder && extruder.is_none() {
                return Err(format!(
                    "{} is an extruder's own: name it {key}#n",
                    option.label
                ));
            }
            if let Some(extruder) = extruder {
                let now = edge_engine::settled(
                    &basis.chosen,
                    &overrides(&choices, &basis),
                    basis.project.as_deref(),
                )
                .map(|settled| printer_rules::extruders(&settled))
                .unwrap_or(1);
                if extruder >= now {
                    return Err(format!(
                        "the printer has {now} extruder(s); there is no extruder {}",
                        extruder + 1
                    ));
                }
            }
            if let Some(why) = option.fixed {
                return Err(format!("{} cannot be changed here. {why}", option.label));
            }
            if key == extruder_count::COUNT && shares_nozzle {
                return Err(format!(
                    "{} cannot be changed while all filaments go through one nozzle",
                    option.label
                ));
            }
            match args.get("value") {
                None => return Err("value was not given".into()),
                _ if !asked.nozzles.takes(name) => {
                    return Err(for_nozzles::refuse(&option.label));
                }
                Some(given) if !asked.nozzles.any() => {
                    let given = match given.is_null() {
                        true => None,
                        false => Some(checked(option, given)?),
                    };
                    let preset = preset_values(asked, &choices, &basis);
                    // Looked at as one set for every nozzle is; what it
                    // brings with it is for the same nozzles.
                    let mut wanted = vec![(name.to_owned(), given.clone())];
                    if let Some(value) = &given {
                        let answers = needs::answers(args)?;
                        match own_edit(book, name, option, value, &choices, &basis, asked, &answers)
                        {
                            Ok(brought) => wanted.extend(
                                (brought.into_iter())
                                    .filter(|(key, _)| asked.nozzles.takes(key))
                                    .map(|(key, value)| (key, Some(value))),
                            ),
                            Err(question) => {
                                return Ok(json!({ "question": question.json(name) }));
                            }
                        }
                    }
                    for (key, value) in wanted {
                        let value = value.as_deref();
                        let text = for_nozzles::set(asked, &key, value, &choices, &basis, &preset);
                        let own = over_mut(&mut choices, book, asked.filament);
                        give(own, &preset, for_nozzles::TEXT.into(), text);
                    }
                }
                Some(Value::Null) => {
                    if book == Book::Filament {
                        let preset = preset_values(asked, &choices, &basis);
                        let text = for_nozzles::set_for_all(asked, name, &choices, &preset);
                        if let Some(text) = text {
                            let own = over_mut(&mut choices, book, asked.filament);
                            give(own, &preset, for_nozzles::TEXT.into(), text);
                        }
                    }
                    let own = over_mut(&mut choices, book, asked.filament);
                    if key == extruder_count::COUNT {
                        let preset = basis.preset_extruders();
                        extruder_count::put(own, preset, extruders, preset);
                    }
                    for name in &held_in {
                        own.remove(name);
                    }
                }
                Some(value) => {
                    let value = checked(option, value)?;
                    // Field.cpp, `bed_exclude_area`: one that crosses itself
                    // or takes no ground would exclude nothing.
                    if name == "bed_exclude_area"
                        && !edge_engine::is_valid_excluded(std::slice::from_ref(&value))
                    {
                        return Err(tr(
                            "The excluded bed area is invalid. It must be a simple, non-self-intersecting polygon.",
                        ));
                    }
                    // The settings that need one another: what the
                    // reference changes with this one, by itself or once
                    // the person has answered (`needs`). A question goes
                    // back in place of the change; the same call again
                    // with one answer more goes on from there.
                    let mut brought = BTreeMap::new();
                    if book == Book::Process {
                        let answers = needs::answers(args)?;
                        let seen = edge_engine::settled(
                            &basis.chosen,
                            &overrides(&choices, &basis),
                            basis.project.as_deref(),
                        )
                        .ok()
                        .map(|settled| {
                            let mut complete = edge_config::reference_defaults().clone();
                            complete.overlay(&settled);
                            // Of the values for each nozzle flow, those the
                            // page shows.
                            layout.as_seen(&complete, asked.view)
                        });
                        let edit = seen.and_then(|seen| {
                            process_edit(name, option, &value, seen, &choices, &basis)
                        });
                        if let Some((settled, preset_style)) = edit {
                            let prints = needs::prints(file.as_deref(), plate, &settled);
                            let edit = needs::Edit {
                                key: name,
                                settled,
                                scope: needs::Scope::Global,
                                filaments,
                                preset_style,
                                declined: &declined,
                                adaptive: needs::adaptive(file.as_deref()),
                                prints,
                            };
                            match needs::settle(edit, &answers) {
                                Ok(outcome) => {
                                    brought = outcome.changes;
                                    declines = outcome.declined;
                                    // With the advanced settings hidden the
                                    // style is out of sight: another type
                                    // starts with its own (Tab.cpp
                                    // `on_value_change`, `comSimple`).
                                    if name == "support_type" && args["simple"] == json!(true) {
                                        let style = ("support_style".into(), "default".into());
                                        brought.extend([style]);
                                    }
                                }
                                Err(question) => {
                                    return Ok(json!({ "question": question.json(name) }));
                                }
                            }
                        }
                    }
                    if book != Book::Process {
                        let answers = needs::answers(args)?;
                        match own_edit(
                            book, name, option, &value, &choices, &basis, asked, &answers,
                        ) {
                            Ok(changes) => brought = changes,
                            Err(question) => {
                                return Ok(json!({ "question": question.json(name) }));
                            }
                        }
                    }
                    // Set to what the preset has, it is the preset's again.
                    let preset = preset_values(asked, &choices, &basis);
                    if book == Book::Filament
                        && let Some(text) = for_nozzles::set_for_all(asked, name, &choices, &preset)
                    {
                        let own = over_mut(&mut choices, book, asked.filament);
                        give(own, &preset, for_nozzles::TEXT.into(), text);
                    }
                    let options = &pages(book).options;
                    let own = over_mut(&mut choices, book, asked.filament);
                    let wanted = (held_in.iter()).map(|name| (name, &value)).chain(
                        brought
                            .iter()
                            .filter(|(key, _)| options.contains_key(address(key).0)),
                    );
                    for (name, value) in wanted {
                        give(own, &preset, name.clone(), value.clone());
                    }
                    // One nozzle for all filaments is one extruder (Tab.cpp
                    // l.8680, "If SEMM is enabled, we set extruder count to 1").
                    let to = match key {
                        extruder_count::COUNT => value.parse().ok(),
                        extruder_count::ONE_NOZZLE if value == "1" => Some(1),
                        _ => None,
                    };
                    if let Some(to) = to {
                        extruder_count::put(own, basis.preset_extruders(), extruders, to);
                    }
                }
            }
            tidy(&mut choices);
            // What the engine would stop at is not kept either, unless it
            // stopped at the settings as they were. A G-code is kept: it is
            // a text one works on, and losing it to a mistyped name would
            // cost more than the slice that is refused until it is mended
            // (the page says so, "refused"), as in the reference.
            if choices != was && !name.ends_with("_gcode") {
                let in_filament = asked.filament + 1;
                // The printer may have other nozzles now.
                let next = (book == Book::Printer).then(|| self.basis(&choices, file.as_deref()));
                let next = next.transpose()?;
                let (before, basis) = (&basis, next.as_ref().unwrap_or(&basis));
                // A process chosen for a nozzle that is not made for the
                // new layer height is taken off, not a reason to refuse it.
                let fitting = self.fitting(&choices, basis);
                let next = fitting.as_ref().map_or(&choices, |(next, _)| next);
                let now = edge_engine::followed_in(
                    &basis.chosen,
                    &overrides(next, basis),
                    basis.project.as_deref(),
                    in_filament,
                );
                if let Some(refused) = now.refused {
                    let was_refused = edge_engine::followed_in(
                        &before.chosen,
                        &overrides(&was, before),
                        before.project.as_deref(),
                        in_filament,
                    );
                    if was_refused.refused.is_none() {
                        return Err(format!("{}: {refused}", option.label));
                    }
                }
            }
        }
        tidy(&mut choices);
        {
            let mut state = lock(&self.state);
            let at = state
                .index_of(id)
                .ok_or_else(|| format!("there is no project {id}"))?;
            let project = &mut state.projects[at];
            // Only what this call changed is written, in case the project
            // was given other choices meanwhile.
            let mut current = project.choices.clone();
            *over_mut(&mut current, book, asked.filament) = over_of(&choices, book, asked.filament)
                .cloned()
                .unwrap_or_default();
            tidy(&mut current);
            if !current.settle_as(&project.choices) {
                project.forget();
            }
            project.choices = current;
            project.kept_gaps.extend(declines);
        }
        let mut file = file;
        let mut filaments = filaments;
        if book == Book::Printer {
            let next = self.basis(&choices, file.as_deref())?;
            let now = next.printer().map_or(1, printer_rules::extruders);
            if now != extruders {
                let counts = (extruders, now);
                self.count_changed(id, was, file, counts, next.shares_nozzle())?;
                let state = lock(&self.state);
                let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
                let project = &state.projects[at];
                choices = project.choices.clone();
                file = project.file.clone();
                filaments = project.filament_count();
            }
        }
        let (choices, basis) = self.fitted(id, choices, file.as_deref())?;
        Ok(described(id, asked, &choices, &basis, filaments))
    }

    /// "Edit nozzles separately": every nozzle gets values of its own in
    /// the plate's process, those it prints with now. "Link nozzles": all go
    /// on with the values of the nozzle shown, asked first where another's
    /// would be lost (Tab.cpp `on_apply_nozzle_to_all`). The same for the
    /// nozzle sizes, "Edit by nozzle size" and "Link nozzle sizes"
    /// (`on_split_by_nozzle_size`).
    fn set_apart(
        &self,
        args: &Value,
        (apart, on): (Apart, bool),
        asked: Asked,
        choices: &mut Choices,
        basis: &Basis,
        file: Option<&File>,
    ) -> Result<Option<needs::Question>, String> {
        let (process, layout) = basis.flows();
        let (split, by_size) = (
            edge_engine::nozzles_split(process),
            edge_engine::split_by_size(process),
        );
        if on
            == match apart {
                Apart::Nozzles => split,
                Apart::Sizes => by_size,
            }
        {
            return Ok(None);
        }
        let mut settled = edge_config::reference_defaults().clone();
        let now = edge_engine::settled(
            &basis.chosen,
            &overrides(choices, basis),
            basis.project.as_deref(),
        );
        settled.overlay(&now.map_err(|failed| failed.to_string())?);
        let nozzles = printer_rules::extruders(&settled);
        let sizes = edge_engine::nozzle_sizes(&settled);
        let refused = match apart {
            _ if !on => None,
            Apart::Nozzles if nozzles < 2 => Some("the printer has one nozzle".into()),
            Apart::Nozzles => by_size.then(sizes_first),
            Apart::Sizes if sizes.len() < 2 => {
                Some("the printer's nozzles are all of one size".into())
            }
            Apart::Sizes => split.then(nozzles_first),
        };
        if let Some(refused) = refused {
            return Err(refused);
        }
        let from = match on {
            true => layout.first(),
            false => layout.shown(asked.view),
        };
        let lost = !on
            && match apart {
                Apart::Nozzles => edge_engine::nozzles_differ(&settled),
                Apart::Sizes => edge_engine::sizes_differ(&settled),
            };
        if lost {
            match needs::answers(args)?.first() {
                Some(true) => {}
                Some(false) => return Ok(None),
                None => {
                    let (title, text, of) = match apart {
                        Apart::Nozzles => (
                            tr("Link nozzles"),
                            tr(
                                "Use the %1% values for all nozzles? The other nozzles' own values will be discarded.",
                            ),
                            flows::nozzle_label(&settled, layout.number(asked.view), nozzles),
                        ),
                        Apart::Sizes => (
                            tr("Link nozzle sizes"),
                            tr(
                                "Use the %1% mm values for all nozzle sizes? The other sizes' own values will be discarded.",
                            ),
                            from.size().unwrap_or_default(),
                        ),
                    };
                    return Ok(Some(needs::Question {
                        title,
                        text: fill(&text, &[&of]),
                        yes: tr("Yes"),
                        no: Some(tr("No")),
                    }));
                }
            }
        }
        choices
            .over
            .retain(|name, _| flows::split(name).1.is_none());
        // Back to how the preset has it, or away from that.
        let (switch, to) = match apart {
            Apart::Nozzles => (flows::SEPARATE, "1".to_owned()),
            Apart::Sizes => (flows::SIZES, flows::sizes_text(&sizes)),
        };
        if choices.over.remove(switch).is_none() {
            let to = if on { to } else { "0".to_owned() };
            choices.over.insert(switch.into(), to);
        }
        let next = self.basis(choices, file)?;
        let (under, places) = next.flows();
        let preset = preset_values(asked, choices, &next);
        for (key, place, value) in flows::relaid((&layout, &settled), (&places, under), from) {
            if let Some(option) = pages(Book::Process).options.get(key) {
                let shown = shown_text(option, &value);
                give(&mut choices.over, &preset, place.name(key), shown);
            }
        }
        Ok(None)
    }
}

/// What a process can have values of its own for each of; not for both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Apart {
    Nozzles,
    Sizes,
}

/// Why a process with values for each nozzle size has none for each nozzle.
fn sizes_first() -> String {
    tr("The process is edited by nozzle size. Link the sizes first to edit nozzles separately.")
}

/// And the other way round.
fn nozzles_first() -> String {
    tr("The nozzles are edited separately. Link them first to edit by nozzle size.")
}

/// The process of its own a nozzle prints with now, where it has one.
fn own_process(plate: &Settings, basis: &Basis, nozzle: usize) -> Option<String> {
    let mut complete = edge_config::reference_defaults().clone();
    complete.overlay(plate);
    let (profiles, own) = (basis.profiles.as_deref(), &basis.own_processes);
    let process = edge_engine::NozzleProcess::of(&complete, profiles, own, nozzle);
    process.ok()?.name
}

/// What the page's switch between one set of speeds and one for each
/// nozzle has to say (Tab.cpp `refresh_nozzle_controls`): whether they are
/// `on`, why they cannot be (`refused`), and whose the nozzle shown prints
/// with where it is not this process's (`note`). Null for one nozzle.
fn separate_json(plate: &Settings, basis: &Basis, view: View) -> Value {
    let nozzles = printer_rules::extruders(plate);
    if nozzles < 2 {
        return Value::Null;
    }
    let (process, layout) = basis.flows();
    let on = edge_engine::nozzles_split(process);
    let shown = layout.number(view);
    let own = on.then(|| own_process(plate, basis, shown)).flatten();
    let note = own.map(|name| {
        let nozzle = flows::nozzle_label(plate, shown, nozzles);
        fill(
            &tr(
                "%1% takes its speeds, accelerations, jerk and its wall, infill, top surface, support and first-layer line widths from \"%2%\". Layer height, walls and infill settings come from this process.",
            ),
            &[&nozzle, &name],
        )
    });
    json!({
        "on": on,
        "refused": (!on && edge_engine::split_by_size(process)).then(sizes_first),
        "note": note,
    })
}

/// The same of the switch to one set of speeds for each nozzle size
/// (Tab.cpp `refresh_nozzle_controls`): null where the nozzles are of one
/// size and the process has none by size. The `notes` also say what the
/// reference leaves unsaid: a nozzle of the size shown that prints with a
/// process of its own now, and a size the process has no values for.
fn by_size_json(plate: &Settings, basis: &Basis, view: View) -> Value {
    let (process, layout) = basis.flows();
    let on = edge_engine::split_by_size(process);
    let sizes = edge_engine::nozzle_sizes(plate);
    if !on && sizes.len() < 2 {
        return Value::Null;
    }
    let mut notes = Vec::new();
    if let Some(shown) = layout.shown(view).size().filter(|_| on) {
        notes.push(fill(
            &tr(
                "Edited by nozzle size: the fields below are the %1% mm nozzles'. A nozzle with its own process (Speeds from) uses that process instead. Line widths per nozzle size are set on the Quality page (Line widths per nozzle).",
            ),
            &[&shown],
        ));
        let nozzles = printer_rules::extruders(plate);
        for nozzle in 0..nozzles {
            if flows::nozzle_size(plate, nozzle).as_ref() == Some(&shown)
                && let Some(name) = own_process(plate, basis, nozzle)
            {
                notes.push(fill(
                    &tr("%1% prints with \"%2%\" now, not with these values."),
                    &[&flows::nozzle_label(plate, nozzle, nozzles), &name],
                ));
            }
        }
        let has = layout.sizes();
        for size in sizes.iter().map(f64::to_string) {
            if !has.contains(&size)
                && let Some(first) = has.first()
            {
                notes.push(fill(
                    &tr(
                        "There are no values for %1% mm nozzles here: they print with those for %2% mm. Link the nozzle sizes and edit by nozzle size again to add them.",
                    ),
                    &[&size, first],
                ));
            }
        }
    }
    json!({
        "on": on,
        "refused": (!on && edge_engine::nozzles_split(process)).then(nozzles_first),
        "notes": notes,
    })
}

/// Sets a value by hand; one that is the preset's is the preset's again.
fn give(
    own: &mut BTreeMap<String, String>,
    preset: &BTreeMap<String, String>,
    name: String,
    value: String,
) {
    if preset.get(&name) == Some(&value) {
        own.remove(&name);
    } else {
        own.insert(name, value);
    }
}

/// `complete`, the settings the pages show over the reference's defaults,
/// with a process option set to `value`, and the support style the preset
/// has: what [`needs`] goes by. None where the option has that value
/// already (nothing is changed).
fn process_edit(
    key: &str,
    option: &Described,
    value: &str,
    mut complete: Settings,
    choices: &Choices,
    basis: &Basis,
) -> Option<(Settings, Option<String>)> {
    let was = complete.get(key).cloned();
    if was.as_ref().is_some_and(|was| shown(option, was) == value) {
        return None;
    }
    complete.insert(key.to_owned(), held(option, value, was.as_ref()));
    let unset = Overrides {
        bed_type: choices.bed_type.clone(),
        ..Overrides::default()
    };
    let style = edge_engine::settled(&basis.chosen, &unset, basis.project.as_deref())
        .ok()
        .and_then(|preset| preset.text("support_style").map(str::to_owned));
    Some((complete, style))
}

/// What an edit of a filament's or a printer's page brings with it, by the
/// names the page has for it, or what [`own_needs`] says first. Nothing
/// where the value is what it was.
#[allow(clippy::too_many_arguments)]
fn own_edit(
    book: Book,
    name: &str,
    option: &Described,
    value: &str,
    choices: &Choices,
    basis: &Basis,
    asked: Asked,
    answers: &[bool],
) -> Result<BTreeMap<String, String>, needs::Question> {
    let settled = |choices: &Choices| {
        let settled = edge_engine::settled(
            &basis.chosen,
            &overrides(choices, basis),
            basis.project.as_deref(),
        )
        .ok()?;
        let mut complete = edge_config::reference_defaults().clone();
        complete.overlay(&settled);
        Some(complete)
    };
    let mut next = choices.clone();
    let own = over_mut(&mut next, book, asked.filament);
    if own.insert(name.to_owned(), value.to_owned()).as_deref() == Some(value) {
        return Ok(BTreeMap::new());
    }
    let (key, extruder) = address(name);
    let index = match book {
        Book::Filament => asked.filament,
        _ => extruder.unwrap_or(0),
    };
    let shown_now = |settings: &Settings| {
        settings
            .get(key)
            .map(|value| shown_at(option, value, index))
    };
    // What cannot be put together is said by the engine, further on.
    let (Some(was), Some(now)) = (settled(choices), settled(&next)) else {
        return Ok(BTreeMap::new());
    };
    if shown_now(&was) == shown_now(&now) {
        return Ok(BTreeMap::new());
    }
    // The start G-code goes with the tool that levels the bed.
    let start = |settings: &Settings| -> Option<String> {
        let option = pages(Book::Printer).options.get("machine_start_gcode")?;
        Some(shown_text(option, settings.text("machine_start_gcode")?))
    };
    let vendors_start = (key == "bed_leveling_tool")
        .then(|| {
            let (name, preset) = basis.chosen.machine.as_ref()?;
            let profiles = basis.profiles.as_deref()?;
            let kind = edge_config::Kind::Machine;
            let (name, vendors) = edge_engine::vendors_own(name, preset, kind, profiles)?;
            Some((name, start(&vendors)?))
        })
        .flatten();
    let edit = own_needs::Edit {
        key,
        index,
        settled: &now,
        vendors_start,
        start: start(&now).unwrap_or_default(),
    };
    match book {
        Book::Filament => own_needs::filament(edit, answers),
        _ => own_needs::printer(edit, answers),
    }
}

/// The names the pages give a book's options: an extruder's own once for
/// each extruder (`key#n`).
fn names(book: Book, extruders: usize) -> Vec<(String, &'static str)> {
    let mut found = Vec::new();
    for page in &pages(book).pages {
        for key in page.lines.iter().flatten() {
            if page.per_extruder {
                for extruder in 0..extruders {
                    found.push((
                        format!("{key}#{extruder}"),
                        pages(book)
                            .options
                            .get_key_value(key)
                            .expect("described")
                            .0
                            .as_str(),
                    ));
                }
            } else {
                found.push((
                    key.clone(),
                    pages(book)
                        .options
                        .get_key_value(key)
                        .expect("described")
                        .0
                        .as_str(),
                ));
            }
        }
    }
    found
}

/// What says which of a filament's values, Standard's or High Flow's, it
/// prints with.
const FLOWS_OF_NOZZLES: [&str; 2] = ["nozzle_volume_type", "filament_volume_type"];

/// Each option's value with nothing set by hand: the preset's, or the
/// project's own, or the reference's default. A filament's of that
/// filament, for the flow of the nozzle it prints from
/// ([`FLOWS_OF_NOZZLES`]); an extruder's of that extruder.
fn preset_values(asked: Asked, choices: &Choices, basis: &Basis) -> BTreeMap<String, String> {
    let mut unset = Overrides {
        bed_type: choices.bed_type.clone(),
        ..Overrides::default()
    };
    if asked.book == Book::Filament {
        let set = overrides(choices, basis).settings;
        for key in FLOWS_OF_NOZZLES {
            if let Some(value) = set.get(key) {
                unset.settings.insert(key, value.clone());
            }
        }
    }
    let settled = edge_engine::settled(&basis.chosen, &unset, basis.project.as_deref()).ok();
    let mut values = values_in(asked, settled.as_ref());
    if let (Book::Printer, Some(were)) = (asked.book, &basis.nozzles_were) {
        values.extend(were.clone());
    }
    values
}

/// Each option's value in `settled`, as the pages show it.
fn values_in(asked: Asked, settled: Option<&Settings>) -> BTreeMap<String, String> {
    let defaults = edge_config::reference_defaults();
    let extruders = settled.map_or(1, printer_rules::extruders);
    let book = pages(asked.book);
    let layout = match (asked.book, settled) {
        (Book::Process, Some(settled)) => Layout::of(settled),
        _ => Layout::default(),
    };
    // Each value for a nozzle flow by its own name, beside the one shown.
    let apart = (names(asked.book, extruders).into_iter())
        .filter(|(_, key)| layout.holds(key))
        .flat_map(|(_, key)| {
            let value = settled.and_then(|settled| flows::value_in(settled, key));
            let option = &book.options[key];
            (layout.places(value).into_iter())
                .filter_map(|place| {
                    let shown = flows::shown_place(&layout, option, value, place)?;
                    Some((place.name(key), shown))
                })
                .collect::<Vec<_>>()
        });
    let mut values: BTreeMap<String, String> = apart.collect();
    values.extend(
        names(asked.book, extruders)
            .into_iter()
            .filter_map(|(name, key)| {
                let option = &book.options[key];
                let value = settled
                    .and_then(|settled| settled.get(key))
                    .or_else(|| defaults.get(key));
                let shown = match (value, address(&name).1) {
                    (Some(value), Some(extruder)) => shown_at(option, value, extruder),
                    (Some(value), None) if asked.book == Book::Filament && option.vector => {
                        shown_at(option, value, asked.filament)
                    }
                    (Some(value), None) if layout.holds(key) => {
                        let place = *layout.seen(Some(value), asked.view).first()?;
                        flows::shown_place(&layout, option, Some(value), place)?
                    }
                    (Some(value), None) => shown(option, value),
                    (None, _) if key == "extruders_count" => extruders.to_string(),
                    (None, _) => return None,
                };
                Some((name, shown))
            }),
    );
    values
}

/// What tells one set of settings to answer for from another: the
/// project, the book and filament asked about, what is set by hand, and
/// every value of every preset and of the project's own settings under it.
fn fingerprint(id: u32, asked: Asked, choices: &Choices, basis: &Basis, filaments: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    (
        id,
        asked,
        filaments,
        choices.from_presets,
        &choices.bed_type,
        &basis.profiles,
        &basis.own_fill,
    )
        .hash(&mut hasher);
    choices.over.hash(&mut hasher);
    choices.filament_over.hash(&mut hasher);
    choices.printer_over.hash(&mut hasher);
    // What a slice would get: the nozzles' sizes and flows and the flushing
    // are set apart from the pages.
    for (key, value) in overrides(choices, basis).settings.iter() {
        (key, edge_config::serialized(key, value)).hash(&mut hasher);
    }
    let presets = [&basis.chosen.machine, &basis.chosen.process]
        .into_iter()
        .flatten()
        .chain(&basis.chosen.filaments);
    for (name, settings) in presets {
        name.hash(&mut hasher);
        for (key, value) in settings.iter() {
            (key, edge_config::serialized(key, value)).hash(&mut hasher);
        }
    }
    if let Some(project) = &basis.project {
        for (key, value) in project.iter() {
            (key, edge_config::serialized(key, value)).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// The answer of `settings` and `settings_set`. Working it out slices the
/// engine's block, so the last few answers are kept: the sidebar asks
/// again whenever anything about the project is shown anew.
fn described(id: u32, asked: Asked, choices: &Choices, basis: &Basis, filaments: usize) -> Value {
    static KEPT: Mutex<Vec<(u64, Value)>> = Mutex::new(Vec::new());
    let key = fingerprint(id, asked, choices, basis, filaments);
    if let Some((_, answer)) = lock(&KEPT).iter().find(|(kept, _)| *kept == key) {
        return answer.clone();
    }
    let answer = worked_out(id, asked, choices, basis, filaments);
    let mut kept = lock(&KEPT);
    if kept.len() >= 24 {
        kept.remove(0);
    }
    kept.push((key, answer.clone()));
    answer
}

fn worked_out(
    id: u32,
    mut asked: Asked,
    choices: &Choices,
    basis: &Basis,
    filaments: usize,
) -> Value {
    let book = pages(asked.book);
    let set = overrides(choices, basis);
    let followed = edge_engine::followed_in(
        &basis.chosen,
        &set,
        basis.project.as_deref(),
        asked.filament + 1,
    );
    // The rules go by the settings a slice would get, what is set by
    // hand among them.
    let mut settled = edge_engine::settled(&basis.chosen, &set, basis.project.as_deref())
        .unwrap_or_else(|_| set.settings.clone());
    // One nozzle's process, where that is asked for and there is one.
    let count = settled.texts("nozzle_diameter").map_or(1, <[String]>::len);
    let page = asked
        .tool
        .filter(|nozzle| count > 1 && *nozzle < count)
        .map(|nozzle| {
            (
                nozzle,
                nozzle_page::Page::of(choices, basis, &settled, nozzle),
            )
        });
    let tool = page.as_ref().map(|(nozzle, page)| match page {
        Ok(page) => {
            let nozzles = edge_engine::NozzleProcesses::of(&settled).ok().flatten();
            page.json(*nozzle, nozzles.is_some_and(|nozzles| nozzles.by_hand_only))
        }
        Err(failed) => json!({ "nozzle": nozzle + 1, "refused": failed }),
    });
    let page = page.and_then(|(nozzle, page)| Some((nozzle, page.ok()?)));
    let extruders = printer_rules::extruders(&settled);
    let (mut process, mut layout) = basis.flows();
    let plate = settled.clone();
    if let Some((_, page)) = &page {
        process = page.process.base();
        layout = page.layout.clone();
        settled = page.settled.clone();
    }
    if asked.book == Book::Process {
        asked.view = layout.honest(&settled, asked.view);
    }
    let mut values = preset_values(asked, choices, basis);
    if page.is_some() {
        let of_nozzle = |name: &str| edge_engine::is_nozzles_own(flows::split(name).0);
        values.retain(|name, _| !of_nozzle(name));
        values.extend(
            (values_in(asked, Some(process)).into_iter()).filter(|(name, _)| of_nozzle(name)),
        );
    }
    // Why a field is greyed out, for those that say so.
    let mut grey: BTreeMap<&str, String> = BTreeMap::new();
    let (toggles, labels) = match asked.book {
        Book::Process => {
            let seen = layout.as_seen(&settled, asked.view);
            let mut toggles = rules::toggles(&seen, filaments, true);
            let mut whole = edge_config::reference_defaults().clone();
            whole.overlay(&seen);
            for (key, why) in short_layers::greyed(&rules::Config(&whole), &basis.own_fill) {
                toggles.field(key, false);
                grey.insert(key, why);
            }
            (toggles, BTreeMap::new())
        }
        Book::Filament => filament_rules::toggles(&settled, asked.filament),
        Book::Printer => (printer_rules::toggles(&settled), BTreeMap::new()),
    };
    let mut own = over_of(choices, asked.book, asked.filament)
        .cloned()
        .unwrap_or_default();
    let mut flows = Value::Null;
    // Every setting set by hand, whichever of its values.
    let mut touched: BTreeSet<String> = own.keys().cloned().collect();
    if asked.book == Book::Process {
        let all = match &page {
            Some((_, page)) => {
                own.retain(|name, _| !edge_engine::is_nozzles_own(flows::split(name).0));
                own.extend(page.own());
                own
            }
            None => layout.spread(&own, process),
        };
        let by_hand: Vec<&String> = (all.keys())
            .filter(|name| layout.takes(name, process))
            .collect();
        touched = by_hand
            .iter()
            .map(|name| address(name).0.to_owned())
            .collect();
        let changed = by_hand
            .iter()
            .filter_map(|name| flows::split(name).1)
            .collect();
        flows = match &page {
            Some((nozzle, page)) => page.flows(
                asked.view,
                &changed,
                super::nozzles::readers(choices, basis, *nozzle),
            ),
            None => {
                let read = edge_engine::with_flows(&plate, &basis.chosen, &set);
                layout.json(&read, asked.view, filaments, &changed)
            }
        };
        // What is set of the values shown, by the setting's own name; of
        // both flows' the Standard one, set where either is.
        own = touched
            .iter()
            .filter_map(|key| {
                if !layout.holds(key) {
                    return Some((key.clone(), all.get(key)?.clone()));
                }
                let seen = layout.seen(flows::value_in(process, key), asked.view);
                let names: Vec<String> = seen.iter().map(|place| place.name(key)).collect();
                names.iter().any(|name| all.contains_key(name)).then(|| {
                    let first = &names[0];
                    let value = all.get(first).or_else(|| values.get(first));
                    (key.clone(), value.cloned().unwrap_or_default())
                })
            })
            .collect();
        values.retain(|name, _| !name.contains('#'));
    }
    // The pages as they stand: an extruder's page once for each extruder,
    // its options named for it.
    let mut shown_pages: Vec<(String, Vec<Vec<String>>, bool)> = Vec::new();
    let flavor = settled.text("gcode_flavor").unwrap_or("marlin");
    for page in &book.pages {
        let away = page
            .flavors
            .as_ref()
            .is_some_and(|flavors| !flavors.iter().any(|known| known == flavor));
        if page.per_extruder {
            for extruder in 0..extruders {
                let lines = page
                    .lines
                    .iter()
                    .map(|line| line.iter().map(|key| format!("{key}#{extruder}")).collect())
                    .collect();
                shown_pages.push((
                    page.title.replace("%d", &(extruder + 1).to_string()),
                    lines,
                    away,
                ));
            }
        } else {
            shown_pages.push((page.title.clone(), page.lines.clone(), away));
        }
    }
    // A line is hidden with any option on it, as the reference hides the
    // line an option is on.
    let mut hidden: BTreeSet<&str> = BTreeSet::new();
    for (_, lines, _) in &shown_pages {
        for line in lines {
            if line
                .iter()
                .any(|key| toggles.hidden(key) || toggles.hidden(address(key).0))
            {
                hidden.extend(line.iter().map(String::as_str));
            }
        }
    }
    let all: Vec<&str> = shown_pages
        .iter()
        .flat_map(|(_, lines, _)| lines.iter().flatten())
        .map(String::as_str)
        .collect();
    let off: Vec<&str> = all
        .iter()
        .copied()
        .filter(|key| toggles.off(key) || toggles.off(address(key).0))
        .collect();
    // Marked as not followed is what nothing follows, whether or not the
    // block above read it; what is followed and has no use here says when
    // it counts.
    let mut unread: Vec<&str> = Vec::new();
    let mut why: BTreeMap<&str, String> = BTreeMap::new();
    let mut when: BTreeMap<&str, String> = BTreeMap::new();
    for key in &all {
        let name = address(key).0;
        match standing::standing(name) {
            standing::Standing::Not(reason) => {
                unread.push(key);
                why.insert(key, tr(reason));
            }
            standing::Standing::Followed(at) if !followed.read.contains(name) => {
                when.insert(key, tr(at.unwrap_or(standing::NOT_NEEDED)));
            }
            standing::Standing::Followed(_) | standing::Standing::Information => {}
        }
    }
    let notes: BTreeMap<&str, Vec<&str>> = all
        .iter()
        .filter_map(|key| {
            let said: Vec<&str> = followed.notes_on(address(key).0).collect();
            (!said.is_empty()).then_some((*key, said))
        })
        .collect();
    let counts: BTreeMap<&str, usize> = shown_pages
        .iter()
        .map(|(title, lines, _)| {
            let changed = lines
                .iter()
                .flatten()
                .filter(|key| touched.contains(*key))
                .count();
            (title.as_str(), changed)
        })
        .collect();
    let away: Vec<&str> = shown_pages
        .iter()
        .filter(|(_, _, away)| *away)
        .map(|(title, _, _)| title.as_str())
        .collect();
    // What an override that is off stands for: the printer's value for
    // this filament's extruder, or the process's, as the slice has them.
    let fallback: BTreeMap<&str, String> = if asked.book == Book::Filament {
        book.options
            .iter()
            .filter_map(|(key, option)| {
                let (from, of) = option.fallback.as_ref()?;
                let value = settled.get(of)?;
                let shown = match from {
                    Fallback::Printer => shown_at(option, value, asked.filament),
                    Fallback::Process => shown(option, value),
                };
                Some((key.as_str(), shown))
            })
            .collect()
    } else {
        BTreeMap::new()
    };
    let named = |key: &str| {
        basis
            .project
            .as_ref()
            .and_then(|settings| settings.texts(key).map(<[String]>::to_vec))
    };
    let name = match (asked.book, choices.from_presets) {
        (Book::Process, true) => choices.process.clone(),
        (Book::Printer, true) => choices.machine.clone(),
        (Book::Filament, true) => choices
            .filaments
            .get(asked.filament)
            .or(choices.filaments.last())
            .cloned(),
        (Book::Process, false) => {
            named("print_settings_id").and_then(|names| names.first().cloned())
        }
        (Book::Printer, false) => {
            named("printer_settings_id").and_then(|names| names.first().cloned())
        }
        (Book::Filament, false) => named("filament_settings_id")
            .and_then(|names| names.get(asked.filament).or(names.last()).cloned()),
    };
    let high = (settled.texts("filament_volume_type"))
        .and_then(|flows| flows.get(asked.filament))
        .is_some_and(|flow| flow.trim() == "high_flow");
    let mut off = off;
    let mut nozzles = Value::Null;
    if asked.book == Book::Filament {
        nozzles = for_nozzles::show(asked, choices, basis, high, &mut values, &mut own);
        off.extend((all.iter().copied()).filter(|key| !asked.nozzles.takes(key)));
        off.sort_unstable();
        off.dedup();
    }
    let reads = (asked.book == Book::Filament && high && asked.nozzles.any())
        .then(|| tr(flows::Flow::High.label()));
    let mut answer = json!({
        "project": id,
        "kind": asked.book.name(),
        "source": if choices.from_presets { "presets" } else { "project" },
        "name": name,
        "values": values,
        "set": own,
        "hidden": hidden,
        "off": off,
        "grey": grey,
        "unread": unread,
        "why": why,
        "when": when,
        // The flow a filament's values are for, where it is not Standard.
        "reads": reads,
        // The nozzles whose values these are, and those to pick from.
        "nozzles": nozzles,
        "notes": notes,
        "refused": followed.refused,
        "counts": counts,
        // What giving all of it back takes: of one nozzle's, its own.
        "changed": match page {
            Some(_) => touched.iter().filter(|key| edge_engine::is_nozzles_own(key)).count(),
            None => touched.len(),
        },
    });
    if asked.book == Book::Process
        && let Some(answer) = answer.as_object_mut()
    {
        answer.insert("flows".into(), flows);
        let separate = match asked.tool {
            None => separate_json(&plate, basis, asked.view),
            Some(_) => Value::Null,
        };
        answer.insert("separate".into(), separate);
        let by_size = match asked.tool {
            None => by_size_json(&plate, basis, asked.view),
            Some(_) => Value::Null,
        };
        answer.insert("by_size".into(), by_size);
        // Where the prime tower can be put to Bambu Studio's defaults.
        let bambu = match choices.from_presets {
            true => choices.vendor.as_deref() == Some("BBL"),
            false => {
                (settled.text("printer_model")).is_some_and(|model| model.starts_with("Bambu Lab"))
            }
        };
        let on = matches!(settled.text("enable_prime_tower"), Some("1" | "true"));
        let tower = bambu && on && asked.tool.is_none();
        answer.insert("bambu_tower".into(), tower.into());
        answer.insert("tool".into(), tool.unwrap_or_default());
    }
    if asked.book != Book::Process {
        let extra = json!({
            "filament": asked.filament + 1,
            "filaments": filaments,
            "extruders": extruders,
            "pages": shown_pages.iter().map(|(title, _, _)| title.as_str()).collect::<Vec<_>>(),
            "away": away,
            "labels": labels,
            "fallback": fallback,
            "fixed": book.options.iter().filter_map(|(key, option)| Some((key.as_str(), option.fixed?))).collect::<BTreeMap<_, _>>(),
            // The lists that hold fewer than all of an option's values.
            "among": (asked.book == Book::Printer).then(|| json!({
                "input_shaping_type": own_needs::shapers(flavor),
            })),
            "gcode_flavor": flavor,
        });
        if let (Some(answer), Value::Object(extra)) = (answer.as_object_mut(), extra) {
            answer.extend(extra);
        }
    }
    answer
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod preset_tests;
