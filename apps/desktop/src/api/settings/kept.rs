//! The pages' side of a person's own presets: what is set over a preset,
//! put into the preset itself as its file holds it, and the options two
//! sets of settings differ in, by page and group, as the reference lists
//! them in "Transfer or discard changes" (UnsavedChangesDialog.cpp
//! `update_tree`) and "Compare presets" (`DiffPresetDialog::update_tree`).

use std::collections::{BTreeMap, BTreeSet};

use edge_config::variants::{PRINTER_EXTRUDER_VARIANT_KEYS, extruder_entry};
use edge_config::{Settings, Value as Setting};
use serde_json::{Value, json};

use super::super::i18n::{fill, tr};
use super::flows::{Layout, PLACES, Place, SEPARATE, View, split};
use super::{
    Asked, Book, Session, address, extruder_count, for_nozzles, held, lock, over_of, pages,
    preset_values, printer_rules, unescaped, values_in,
};

/// A preset with what is set over it put in, each value as the preset's
/// file holds it: a list with a value for each variant keeps its length,
/// an extruder's own value goes into its place of the list, a text of
/// several lines is the text itself (the reference writes a string as it
/// is, `ConfigBase::save_to_json`).
pub(in crate::api) fn with_edits(
    book: Book,
    preset: &Settings,
    own: &BTreeMap<String, String>,
) -> Settings {
    let defaults = edge_config::reference_defaults();
    let layout = match book {
        Book::Process => Layout::of(preset),
        _ => Layout::default(),
    };
    let counted = (book == Book::Printer).then(|| extruder_count::counted(preset, own));
    let preset = counted.as_ref().unwrap_or(preset);
    let mut out = preset.clone();
    for (name, value) in own {
        let (key, extruder) = address(name);
        if key == extruder_count::COUNT {
            continue;
        }
        let Some(option) = pages(book).options.get(key) else {
            continue;
        };
        // A process's value for one nozzle flow, in its place of the list.
        if book == Book::Process && name.contains('#') {
            let now = out.get(key).or_else(|| defaults.get(key));
            let set = split(name)
                .1
                .filter(|_| layout.takes(name, preset))
                .and_then(|place| layout.with(now, place, value.clone()));
            if let Some(set) = set {
                out.insert(key, set);
            }
            continue;
        }
        let under = preset.get(key).or_else(|| defaults.get(key));
        let mut setting = match extruder {
            Some(extruder) => {
                let mut items = match under {
                    Some(Setting::Many(items)) => items.clone(),
                    Some(Setting::One(text)) => vec![text.clone()],
                    None => Vec::new(),
                };
                if items.len() <= extruder {
                    let last = items.last().cloned().unwrap_or_default();
                    items.resize(extruder + 1, last);
                }
                // Of a list with a value for each nozzle variant, the
                // extruder's own (Tab.cpp `extruder_field_index`).
                let texts = |key: &str| preset.texts(key).unwrap_or_default();
                let at = match PRINTER_EXTRUDER_VARIANT_KEYS.contains(&key) {
                    true => extruder_entry(texts, items.len(), extruder),
                    false => extruder,
                };
                items[at] = value.clone();
                Setting::Many(items)
            }
            None => held(option, value, under),
        };
        if option.escaped {
            setting = match setting {
                Setting::One(text) => Setting::One(unescaped(&text)),
                Setting::Many(items) => {
                    Setting::Many(items.iter().map(|item| unescaped(item)).collect())
                }
            };
        }
        out.insert(key, setting);
    }
    if book == Book::Filament && own.contains_key(for_nozzles::TEXT) {
        for_nozzles::into_lists(&mut out);
    }
    out
}

/// What to set by hand over the process `under` for its settings to be those
/// of `set`: each by the name and in the words the pages have for it, a
/// value for one nozzle flow by its own.
pub(in crate::api) fn set_over(
    under: &Settings,
    set: &BTreeMap<String, Setting>,
) -> BTreeMap<String, String> {
    let mut with = under.clone();
    for (key, value) in set {
        with.insert(key.clone(), value.clone());
    }
    let asked = Asked {
        book: Book::Process,
        filament: 0,
        view: View::default(),
        tool: None,
        nozzles: Default::default(),
    };
    let layout = Layout::of(under);
    let was = values_in(asked, Some(under));
    (values_in(asked, Some(&with)).into_iter())
        .filter(|(name, value)| {
            let (key, place) = split(name);
            set.contains_key(key)
                && was.get(name) != Some(value)
                && (place.is_some() || !layout.holds(key))
        })
        .collect()
}

/// What to set by hand over a project's presets for it to have the values
/// it was saved with: `was` its settings settled as its file has them,
/// `there` those of the presets with nothing set over them.
pub(in crate::api) struct SetOver {
    pub(in crate::api) process: BTreeMap<String, String>,
    pub(in crate::api) filaments: Vec<BTreeMap<String, String>>,
    pub(in crate::api) printer: BTreeMap<String, String>,
}

pub(in crate::api) fn set_over_presets(
    was: &Settings,
    there: &Settings,
    filaments: usize,
) -> SetOver {
    let own = |book: Book, filament: usize| {
        let asked = Asked {
            book,
            filament,
            view: View::default(),
            tool: None,
            nozzles: Default::default(),
        };
        // Of another number of extruders: against the preset with that many.
        let count = printer_rules::extruders(was);
        let other = book == Book::Printer && count != printer_rules::extruders(there);
        let mut counted = there.clone();
        if other {
            edge_config::extruders::set_extruder_count(&mut counted, count);
        }
        let there = if other { &counted } else { there };
        let presets = values_in(asked, Some(there));
        let layout = match book {
            Book::Process => Layout::of(there),
            _ => Layout::default(),
        };
        (values_in(asked, Some(was)).into_iter())
            .filter(|(name, value)| {
                let (key, place) = split(name);
                // A file may hold the break between two lines with either,
                // and written out.
                let lines = |text: &str| -> Vec<String> {
                    let text = text.replace("\\n", "\n");
                    let lines = text.lines().map(str::trim);
                    (lines.filter(|line| !line.is_empty()).map(str::to_owned)).collect()
                };
                let differs = match presets.get(name) {
                    Some(preset) => lines(preset) != lines(value),
                    // "nil" is as much as not saying.
                    None => value != "nil",
                };
                differs && (place.is_some() || !layout.holds(key))
            })
            .chain(other.then(|| (extruder_count::COUNT.to_owned(), count.to_string())))
            .collect::<BTreeMap<_, _>>()
    };
    let mut each: Vec<_> = (0..filaments).map(|at| own(Book::Filament, at)).collect();
    while each.last().is_some_and(BTreeMap::is_empty) {
        each.pop();
    }
    SetOver {
        process: own(Book::Process, 0),
        filaments: each,
        printer: own(Book::Printer, 0),
    }
}

/// Whether a setting is one of this kind of preset's: on its pages, or
/// one of the settings that say which printers and processes it goes
/// with.
pub(in crate::api) fn is_of(book: Book, key: &str) -> bool {
    pages(book).options.contains_key(key)
        || matches!(
            key,
            "compatible_printers"
                | "compatible_printers_condition"
                | "compatible_prints"
                | "compatible_prints_condition"
        )
        || book == Book::Process && (key == SEPARATE || PLACES.contains(&key))
        || book == Book::Printer && extruder_count::is_of(key)
}

/// The kind of preset a book is of.
pub(in crate::api) fn kind(book: Book) -> edge_config::Kind {
    match book {
        Book::Process => edge_config::Kind::Process,
        Book::Filament => edge_config::Kind::Filament,
        Book::Printer => edge_config::Kind::Machine,
    }
}

/// One option that differs.
struct Row {
    key: String,
    old: String,
    new: String,
}

/// The rows that differ, by page and group in the pages' order: `pages`
/// of `{ title, groups: [{ title, rows: [{ key, label, old, new }] }] }`,
/// each title and label a message id of the reference's. An extruder's
/// page is there for each extruder (`Extruder %d` with its number).
fn by_page(
    book: Book,
    extruders: usize,
    // A process setting's names, where it has a value for each flow.
    apart: impl Fn(&str) -> Vec<String>,
    differs: impl Fn(&str) -> Option<(String, String)>,
) -> Value {
    let described = pages(book);
    let mut out = Vec::new();
    for page in described.json["pages"].as_array().into_iter().flatten() {
        let per_extruder = page["per"].as_str() == Some("extruder");
        let copies = if per_extruder { extruders.max(1) } else { 1 };
        for extruder in 0..copies {
            let mut groups = Vec::new();
            for group in page["groups"].as_array().into_iter().flatten() {
                let mut rows: Vec<Row> = Vec::new();
                let mut seen = BTreeSet::new();
                for line in group["lines"].as_array().into_iter().flatten() {
                    for key in line["keys"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                    {
                        let mut names = apart(key);
                        if per_extruder {
                            names = vec![format!("{key}#{extruder}")];
                        } else if names.is_empty() {
                            names = vec![key.to_owned()];
                        }
                        for name in names {
                            if !seen.insert(name.clone()) {
                                continue;
                            }
                            if let Some((old, new)) = differs(&name) {
                                rows.push(Row {
                                    key: name,
                                    old,
                                    new,
                                });
                            }
                        }
                    }
                }
                if !rows.is_empty() {
                    groups.push(json!({
                        "title": group["title"],
                        "rows": rows
                            .into_iter()
                            .map(|row| {
                                let label = described
                                    .options
                                    .get(address(&row.key).0)
                                    .map_or(row.key.clone(), |option| option.label.clone());
                                // The words after the label are ids of
                                // their own: the page puts them in the
                                // language ("Outer wall (High flow, 2)").
                                let place = split(&row.key).1;
                                json!({
                                    "key": row.key, "label": label, "old": row.old, "new": row.new,
                                    "flow": place.map(|place| place.flow.label()),
                                    "nozzle": place.and_then(|place| place.nozzle.number()).filter(|n| *n > 1),
                                    "size": place.and_then(|place| place.nozzle.size()),
                                })
                            })
                            .collect::<Vec<_>>(),
                    }));
                }
            }
            if !groups.is_empty() {
                out.push(json!({
                    "title": page["title"],
                    "extruder": per_extruder.then_some(extruder + 1),
                    "groups": groups,
                }));
            }
        }
    }
    Value::Array(out)
}

/// Another number of extruders, before all else and by the words the
/// reference has for it here (`update_tree`, "process changes of extruders
/// count").
fn with_count(listed: Value, was: Option<&String>, now: Option<&String>) -> Value {
    let (Some(was), Some(now), Value::Array(mut listed)) = (was, now, listed.clone()) else {
        return listed;
    };
    if was != now {
        let row = json!({
            "key": extruder_count::COUNT, "label": "Extruders count", "old": was, "new": now,
            "flow": null, "nozzle": null, "size": null,
        });
        let group = json!({ "title": "Capabilities", "rows": [row] });
        let page = json!({ "title": "General", "extruder": null, "groups": [group] });
        listed.insert(0, page);
    }
    Value::Array(listed)
}

/// What is set over a preset, against the preset's own values: the list
/// of "Transfer or discard changes".
pub(in crate::api) fn changes(
    book: Book,
    preset_values: &BTreeMap<String, String>,
    own: &BTreeMap<String, String>,
    extruders: usize,
) -> Value {
    let apart = |key: &str| -> Vec<String> {
        (own.keys())
            .filter(|name| book == Book::Process && address(name).0 == key)
            .cloned()
            .collect()
    };
    let count = extruder_count::COUNT;
    let listed = by_page(book, extruders, apart, |name| {
        let new = own.get(name).filter(|_| name != count)?;
        let old = preset_values.get(name).cloned().unwrap_or_default();
        Some((old, new.clone()))
    });
    with_count(listed, preset_values.get(count), own.get(count))
}

/// Where two presets of a kind differ, each as the pages show it: the
/// list of "Compare presets". Of a filament, the first filament's.
pub(in crate::api) fn differences(book: Book, left: &Settings, right: &Settings) -> Value {
    let asked = Asked {
        book,
        filament: 0,
        view: View::default(),
        tool: None,
        nozzles: Default::default(),
    };
    let (old, new) = (values_in(asked, Some(left)), values_in(asked, Some(right)));
    let extruders = printer_rules::extruders(left).max(printer_rules::extruders(right));
    let pages_kind = pages(book);
    let layouts = [left, right].map(|preset| match book {
        Book::Process => Layout::of(preset),
        _ => Layout::default(),
    });
    // Told apart where both have a value for each flow; else by the first.
    // Where only one has values for each nozzle or size, or both have them
    // for others: by each of those, against what the other has for it.
    let alike = layouts[0].whose() == layouts[1].whose();
    let told = |key: &str| -> Vec<String> {
        let of = |values: &BTreeMap<String, String>| -> BTreeSet<String> {
            (values.keys())
                .filter(|name| book == Book::Process && split(name).1.is_some())
                .filter(|name| address(name).0 == key)
                .cloned()
                .collect()
        };
        let (old, new) = (of(&old), of(&new));
        if alike {
            return old.intersection(&new).cloned().collect();
        }
        let mut names = BTreeSet::new();
        for (layout, own) in layouts.iter().zip([old, new]) {
            if !layout.whose().is_empty() {
                names.extend(own);
            }
        }
        names.into_iter().collect()
    };
    let shared = |values: &BTreeMap<String, String>, layout: &Layout, name: &str| {
        let own = values.get(name).cloned();
        own.or_else(|| {
            let (key, place) = split(name);
            let place = Place {
                nozzle: layout.first(),
                ..place?
            };
            values.get(&place.name(key)).or(values.get(key)).cloned()
        })
    };
    let count = extruder_count::COUNT;
    let listed = by_page(book, extruders, told, |name| {
        pages_kind
            .options
            .get(address(name).0)
            .filter(|_| name != count)?;
        let a = shared(&old, &layouts[0], name);
        let b = shared(&new, &layouts[1], name);
        (a != b).then(|| (a.unwrap_or_default(), b.unwrap_or_default()))
    });
    with_count(listed, old.get(count), new.get(count))
}

/// Of a list of settings found by page, how many rows there are.
pub(in crate::api) fn count(listed: &Value) -> usize {
    listed
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|page| page["groups"].as_array().into_iter().flatten())
        .map(|group| group["rows"].as_array().map_or(0, Vec::len))
        .sum()
}

impl Session {
    /// What is set over a project's preset of one kind (and filament,
    /// from 1), against the preset's values: `{ kind, filament, name,
    /// count, pages }` for "Transfer or discard changes".
    pub(in crate::api) fn preset_changes(&self, args: &Value, book: Book) -> Result<Value, String> {
        let (id, choices, file, filaments) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
            )
        };
        let asked = Self::asked(args, book, filaments)?;
        let basis = self.basis(&choices, file.as_deref())?;
        let mut own = over_of(&choices, book, asked.filament)
            .cloned()
            .unwrap_or_default();
        if book == Book::Process {
            let (process, layout) = basis.flows();
            own = layout.spread(&own, process);
            own.retain(|name, _| layout.takes(name, process));
        }
        let values = preset_values(asked, &choices, &basis);
        let extruders = basis
            .chosen
            .machine
            .as_ref()
            .map_or(1, |(_, printer)| printer_rules::extruders(printer));
        let listed = changes(book, &values, &own, extruders);
        let name = match book {
            Book::Process => choices.process.clone(),
            Book::Printer => choices.machine.clone(),
            Book::Filament => choices
                .filaments
                .get(asked.filament)
                .or(choices.filaments.last())
                .cloned(),
        };
        // Whether the changes may go over the preset chosen next (`to`):
        // Tab.cpp `select_preset` offers it for a process, for a filament
        // of the same `filament_type`, never for a printer (`no_transfer`).
        // Where it is offered the pinned reference does it without asking
        // (UnsavedChangesDialog.cpp `ShowModal`, "Ultra: don't nag") and
        // says what was kept (Tab.cpp l.9516); the dialog is shown only
        // where it is not.
        let to = crate::api::text(args, "to");
        let transfer = match (book, to) {
            (_, None) | (Book::Printer, _) => false,
            (Book::Process, Some(_)) => true,
            (Book::Filament, Some(to)) => {
                let now = own
                    .get("filament_type")
                    .or_else(|| values.get("filament_type"))
                    .cloned()
                    .unwrap_or_default();
                let vendor = choices.vendor.clone().unwrap_or_default();
                let next = self
                    .shelf(&vendor)
                    .and_then(|shelf| self.resolve_named(&shelf, edge_config::Kind::Filament, to))
                    .ok()
                    .and_then(|settings| {
                        settings
                            .texts("filament_type")
                            .and_then(|types| types.first().cloned())
                    })
                    .unwrap_or_default();
                now == next
            }
        };
        // A layer height set by hand is not one of those a process takes over
        // (`Session::project_set`), so it is not counted.
        let keys: BTreeSet<&str> = (own.keys().map(|name| address(name).0))
            .filter(|key| !(book == Book::Process && *key == "layer_height"))
            .collect();
        let kept = keys.len();
        let from = name.clone().unwrap_or_default();
        let note = (transfer && kept > 0).then(|| match (book, kept) {
            (Book::Process, 1) => fill(
                &tr("Kept 1 modified process setting from \"%1%\" (revertable)."),
                &[&from],
            ),
            (Book::Process, _) => fill(
                &tr("Kept %1% modified process settings from \"%2%\" (revertable)."),
                &[&kept, &from],
            ),
            (_, 1) => fill(
                &tr("Kept 1 modified filament setting from \"%1%\" (revertable)."),
                &[&from],
            ),
            _ => fill(
                &tr("Kept %1% modified filament settings from \"%2%\" (revertable)."),
                &[&kept, &from],
            ),
        });
        Ok(json!({
            "project": id,
            "kind": book.name(),
            "filament": (book == Book::Filament).then_some(asked.filament + 1),
            "name": name,
            "count": count(&listed),
            "pages": listed,
            "transfer": transfer,
            "note": note,
        }))
    }
}
