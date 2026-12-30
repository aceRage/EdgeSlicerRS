//! Your own costs (CostOverrides.cpp): what you pay for a kilogram of a
//! filament and what an hour of a printer costs you, over what the presets
//! say, with your usual fees and markup (`pricing.rs`). They are kept on
//! this computer in `cost/filament_overrides.json` of the data folder, in
//! the reference's own format, and never in a preset or a project.
//!
//! A price is for a filament of one maker, type and name, whatever printer
//! and nozzle its presets are cut for ("Bambu PLA Basic @BBL X1C" and
//! "... @BBL A1"), or for one preset alone. A rate is for a printer model
//! whatever its nozzle, or for one preset, or one for every printer without
//! any. What applies, the first of:
//! 1. yours for the preset alone;
//! 2. the preset's own, where it is one of your presets and says another
//!    than the preset it is made from;
//! 3. yours for the filament or the model;
//! 4. for a printer, your default rate;
//! 5. the preset's own.
//!
//! 0 is a price ("free"), not the lack of one. The reference drops an entry
//! whose `scope` it does not know at the next save; here it is kept.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::pricing::Pricing;

/// The file's format: 1 prices, 2 rates as well, 3 fees and markup too.
const VERSION: i64 = 3;

/// What a table is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::api) enum Of {
    Filaments,
    Machines,
}

impl Of {
    pub(in crate::api) fn named(text: &str) -> Option<Self> {
        match text {
            "filament" => Some(Self::Filaments),
            "printer" => Some(Self::Machines),
            _ => None,
        }
    }

    /// The table's key in the file, its word for the wider scope, that of
    /// the name and that of the amount.
    fn words(self) -> [&'static str; 4] {
        match self {
            Self::Filaments => ["filament", "family", "family", "price_per_kg"],
            Self::Machines => ["machine", "model", "model", "rate_per_h"],
        }
    }
}

/// Without what the reference takes for space at the ends, and with one
/// where there are several.
pub(super) fn collapse(text: &str) -> String {
    let space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c');
    (text.split(space).filter(|word| !word.is_empty()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Where the nozzle at the end of a name starts ("... 0.4 nozzle",
/// "... (0.6mm nozzle)"), what stands before it included; none for a name
/// without one.
fn nozzle_at(name: &str) -> Option<usize> {
    let rest = name.trim_end();
    let rest = rest.strip_suffix([')', ']']).unwrap_or(rest).trim_end();
    let word = rest.len().checked_sub("nozzle".len())?;
    if !rest.is_char_boundary(word) || !rest[word..].eq_ignore_ascii_case("nozzle") {
        return None;
    }
    let mut rest = rest[..word].trim_end();
    if let Some(unit) = rest.len().checked_sub(2)
        && rest.is_char_boundary(unit)
        && rest[unit..].eq_ignore_ascii_case("mm")
    {
        rest = rest[..unit].trim_end();
    }
    let digits = |text: &str| text.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let mut start = digits(rest);
    if start == rest.len() {
        return None;
    }
    // "0.4": the digits before the point are the size's too.
    if let Some(whole) = rest[..start].strip_suffix('.')
        && digits(whole) < whole.len()
    {
        start = digits(whole);
    }
    let before = rest[..start].trim_end();
    let before = before.strip_suffix(['(', '[']).unwrap_or(before).trim_end();
    Some(before.len())
}

/// A printer preset's name without its nozzle: "Bambu Lab X1 Carbon 0.4
/// nozzle" is "Bambu Lab X1 Carbon" (`printer_family_name`).
pub(super) fn printer_name(preset: &str) -> String {
    let mut name = collapse(preset);
    while let Some(at) = nozzle_at(&name).filter(|at| *at > 0) {
        name.truncate(at);
        name = collapse(&name);
    }
    name
}

/// A filament preset's name without the printer and nozzle it is cut for:
/// "Bambu PLA Basic @BBL X1C 0.2 nozzle" is "Bambu PLA Basic"
/// (`family_name`).
pub(super) fn filament_name(preset: &str) -> String {
    printer_name(preset.split('@').next().unwrap_or(preset))
}

/// What a price or a rate is looked up by.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::api) struct Identity {
    /// The preset's name.
    pub preset: String,
    pub vendor: String,
    /// A filament's type ("PLA-CF"); empty for a printer.
    pub kind: String,
    /// The filament's or the model's name.
    pub name: String,
    /// It is one of the person's presets, made from one that says this;
    /// none for any other.
    pub parent: Option<f64>,
}

/// The key of a filament or a model: the case and spacing of its parts do
/// not count.
pub(super) fn key(of: Of, vendor: &str, kind: &str, name: &str) -> String {
    let low = |text: &str| collapse(text).to_ascii_lowercase();
    match of {
        Of::Filaments => format!(
            "{}|{}|{}",
            low(vendor),
            collapse(kind).to_ascii_uppercase(),
            low(name)
        ),
        Of::Machines => format!("{}|{}", low(vendor), low(name)),
    }
}

/// Where an amount comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::api) enum Source {
    /// The preset's, with none of yours for it.
    Preset,
    /// Set by hand in one of your presets.
    OwnPreset,
    /// Your default rate.
    Default,
    /// Yours for the filament or the model.
    All,
    /// Yours for the preset alone.
    PresetOnly,
}

/// What applies, and why.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::api) struct Resolved {
    pub amount: f64,
    /// What the preset says.
    pub preset: f64,
    pub source: Source,
    /// Yours that would have applied but for the preset's own.
    pub shadowed: Option<f64>,
}

impl Resolved {
    pub(in crate::api) fn yours(&self) -> bool {
        matches!(
            self.source,
            Source::Default | Source::All | Source::PresetOnly
        )
    }
}

/// One amount of yours.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Entry {
    /// The preset it is for alone; none for the filament or the model.
    pub preset: Option<String>,
    pub vendor: String,
    pub kind: String,
    pub name: String,
    pub amount: f64,
    /// When it was set, in seconds since 1970; 0 for not known.
    updated: i64,
    /// What else the file says of it.
    extra: Map<String, Value>,
}

impl Entry {
    fn key(&self, of: Of) -> String {
        key(of, &self.vendor, &self.kind, &self.name)
    }
}

/// The amounts of a kind.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Table {
    pub entries: Vec<Entry>,
    /// Those of a scope this version does not know, as they were.
    strange: Vec<Value>,
}

/// Every cost of yours.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::api) struct Own {
    filaments: Table,
    machines: Table,
    pub(super) default_rate: Option<f64>,
    default_updated: i64,
    default_extra: Map<String, Value>,
    pub(super) pricing: Pricing,
    pricing_extra: Map<String, Value>,
    version: i64,
    extra: Map<String, Value>,
}

/// An amount there can be.
pub(super) fn fits(amount: f64) -> bool {
    amount.is_finite() && amount >= 0.0
}

fn words(from: &Map<String, Value>, key: &str) -> String {
    (from.get(key).and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned()
}

fn seconds(from: &Map<String, Value>) -> i64 {
    (from.get("updated").and_then(Value::as_i64)).unwrap_or(0)
}

/// What `from` has beside `known`.
pub(super) fn beside(from: &Map<String, Value>, known: &[&str]) -> Map<String, Value> {
    (from.iter())
        .filter(|(key, _)| !known.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

impl Table {
    fn read(of: Of, list: Option<&Value>) -> Result<Self, String> {
        let [_, wide, named, amount] = of.words();
        let mut table = Self::default();
        let list = match list {
            None => return Ok(table),
            Some(Value::Array(list)) => list,
            Some(_) => return Err("not a cost file".into()),
        };
        for item in list {
            let Some(fields) = item.as_object() else {
                continue;
            };
            let Some(value) = (fields.get(amount).and_then(Value::as_f64)).filter(|v| fits(*v))
            else {
                continue;
            };
            let scope = words(fields, "scope");
            if !["", wide, "preset"].contains(&scope.as_str()) {
                table.strange.push(item.clone());
                continue;
            }
            let kind = match of {
                Of::Filaments => "type",
                Of::Machines => "vendor",
            };
            let entry = Entry {
                preset: (scope == "preset").then(|| words(fields, "preset")),
                vendor: words(fields, "vendor"),
                kind: match of {
                    Of::Filaments => words(fields, "type"),
                    Of::Machines => String::new(),
                },
                name: words(fields, named),
                amount: value,
                updated: seconds(fields),
                extra: beside(
                    fields,
                    &["scope", "preset", "vendor", kind, named, amount, "updated"],
                ),
            };
            if entry.preset.as_deref().unwrap_or(&entry.name).is_empty() {
                continue;
            }
            // Of two for the same, written by hand, the later one counts.
            let same = (table.entries.iter_mut()).find(|known| match &entry.preset {
                Some(_) => known.preset == entry.preset,
                None => known.preset.is_none() && known.key(of) == entry.key(of),
            });
            match same {
                Some(known) => *known = entry,
                None => table.entries.push(entry),
            }
        }
        Ok(table)
    }

    fn json(&self, of: Of) -> Value {
        let [_, wide, named, amount] = of.words();
        let own = self.entries.iter().map(|entry| {
            let mut fields = entry.extra.clone();
            let mut put = |key: &str, value: Value| {
                fields.insert(key.to_owned(), value);
            };
            put(
                "scope",
                json!(if entry.preset.is_some() {
                    "preset"
                } else {
                    wide
                }),
            );
            if let Some(preset) = &entry.preset {
                put("preset", json!(preset));
            }
            put("vendor", json!(entry.vendor));
            if of == Of::Filaments {
                put("type", json!(entry.kind));
            }
            put(named, json!(entry.name));
            put(amount, json!(entry.amount));
            if entry.updated != 0 {
                put("updated", json!(entry.updated));
            }
            Value::Object(fields)
        });
        own.chain(self.strange.iter().cloned()).collect()
    }

    fn for_preset(&self, preset: &str) -> Option<&Entry> {
        (self.entries.iter()).find(|entry| entry.preset.as_deref() == Some(preset))
    }

    fn for_all(&self, of: Of, key: &str) -> Option<&Entry> {
        (self.entries.iter()).find(|entry| entry.preset.is_none() && entry.key(of) == key)
    }
}

impl Own {
    /// Those of a file: none for one that is not there, and why for one
    /// that cannot be read.
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(text) => Self::read(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn read(text: &[u8]) -> Result<Self, String> {
        let root: Value = serde_json::from_slice(text).map_err(|e| e.to_string())?;
        let root = root.as_object().ok_or("not a cost file")?;
        let mut own = Self {
            filaments: Table::read(Of::Filaments, root.get("filament"))?,
            machines: Table::read(Of::Machines, root.get("machine"))?,
            version: (root.get("version").and_then(Value::as_i64)).unwrap_or(0),
            extra: beside(
                root,
                &[
                    "version",
                    "filament",
                    "machine",
                    "machine_default",
                    "pricing",
                ],
            ),
            ..Self::default()
        };
        if let Some(default) = root.get("machine_default").and_then(Value::as_object)
            && let Some(rate) = default.get("rate_per_h").and_then(Value::as_f64)
            && fits(rate)
        {
            own.default_rate = Some(rate);
            own.default_updated = seconds(default);
            own.default_extra = beside(default, &["rate_per_h", "updated"]);
        }
        if let Some(pricing) = root.get("pricing").and_then(Value::as_object) {
            own.pricing = Pricing::read(pricing);
            own.pricing_extra = beside(pricing, &super::pricing::KEYS);
        }
        Ok(own)
    }

    pub(super) fn json(&self) -> Value {
        let mut root = self.extra.clone();
        root.insert("version".into(), json!(self.version.max(VERSION)));
        root.insert("filament".into(), self.filaments.json(Of::Filaments));
        root.insert("machine".into(), self.machines.json(Of::Machines));
        if let Some(rate) = self.default_rate {
            let mut default = self.default_extra.clone();
            default.insert("rate_per_h".into(), json!(rate));
            if self.default_updated != 0 {
                default.insert("updated".into(), json!(self.default_updated));
            }
            root.insert("machine_default".into(), Value::Object(default));
        }
        let mut pricing = self.pricing_extra.clone();
        pricing.extend(self.pricing.json());
        root.insert("pricing".into(), Value::Object(pricing));
        Value::Object(root)
    }

    /// Writes them, whole or not at all. A file there that cannot be read
    /// is kept beside it as `.unreadable`.
    pub(super) fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        if Self::open(path).is_err() && path.is_file() {
            let mut aside = path.as_os_str().to_owned();
            aside.push(".unreadable");
            std::fs::copy(path, aside).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(&self.json()).map_err(|e| e.to_string())?;
        crate::api::menu::write_whole(path, format!("{text}\n").as_bytes())
    }

    /// The amounts of a kind.
    pub(super) fn table(&self, of: Of) -> &Table {
        match of {
            Of::Filaments => &self.filaments,
            Of::Machines => &self.machines,
        }
    }

    fn table_mut(&mut self, of: Of) -> &mut Table {
        match of {
            Of::Filaments => &mut self.filaments,
            Of::Machines => &mut self.machines,
        }
    }

    /// Yours for a filament or a model.
    pub(super) fn for_all(&self, of: Of, id: &Identity) -> Option<f64> {
        let key = key(of, &id.vendor, &id.kind, &id.name);
        (self.table(of).for_all(of, &key)).map(|entry| entry.amount)
    }

    /// Yours for a preset alone.
    pub(super) fn for_preset(&self, of: Of, preset: &str) -> Option<f64> {
        (self.table(of).for_preset(preset)).map(|entry| entry.amount)
    }

    /// Sets yours for what `id` names, for its preset alone where
    /// `preset_only`, or takes it away (`None`). Whether that changed
    /// anything.
    pub(super) fn set(
        &mut self,
        of: Of,
        id: &Identity,
        preset_only: bool,
        amount: Option<f64>,
    ) -> Result<bool, String> {
        let named = if preset_only { &id.preset } else { &id.name };
        if collapse(named).is_empty() {
            return Err("there is no name to keep the amount by".into());
        }
        let wanted = key(of, &id.vendor, &id.kind, &id.name);
        let entries = &mut self.table_mut(of).entries;
        let at = entries.iter().position(|entry| match &entry.preset {
            Some(preset) => preset_only && *preset == id.preset,
            None => !preset_only && entry.key(of) == wanted,
        });
        let Some(amount) = amount else {
            return Ok(at.map(|at| entries.remove(at)).is_some());
        };
        if !fits(amount) {
            return Err(format!("{amount} is not an amount of 0 or more"));
        }
        if at.is_some_and(|at| entries[at].amount == amount) {
            return Ok(false);
        }
        let entry = Entry {
            preset: preset_only.then(|| id.preset.clone()),
            vendor: collapse(&id.vendor),
            kind: collapse(&id.kind),
            name: collapse(&id.name),
            amount,
            updated: crate::api::preset_files::now(),
            extra: at.map(|at| entries[at].extra.clone()).unwrap_or_default(),
        };
        match at {
            Some(at) => entries[at] = entry,
            None => entries.push(entry),
        }
        Ok(true)
    }

    /// Sets your default rate, or takes it away.
    pub(super) fn set_default_rate(&mut self, rate: Option<f64>) -> Result<bool, String> {
        if let Some(rate) = rate.filter(|rate| !fits(*rate)) {
            return Err(format!("{rate} is not an amount of 0 or more"));
        }
        if self.default_rate == rate {
            return Ok(false);
        }
        self.default_rate = rate;
        self.default_updated = rate.map_or(0, |_| crate::api::preset_files::now());
        Ok(true)
    }

    /// Whether both price every print alike: fees and markup do not count.
    pub(super) fn slices_like(&self, other: &Self) -> bool {
        self.filaments == other.filaments
            && self.machines == other.machines
            && self.default_rate == other.default_rate
    }

    /// What applies to a preset that says `amount` itself.
    pub(in crate::api) fn resolve(&self, of: Of, id: &Identity, amount: f64) -> Resolved {
        let with = |applied: f64, source: Source, shadowed: Option<f64>| Resolved {
            amount: applied,
            preset: amount,
            source,
            shadowed,
        };
        if let Some(only) = self
            .for_preset(of, &id.preset)
            .filter(|_| !id.preset.is_empty())
        {
            return with(only, Source::PresetOnly, None);
        }
        let all = self.for_all(of, id).filter(|_| !id.name.is_empty());
        let default = self.default_rate.filter(|_| of == Of::Machines);
        if id
            .parent
            .is_some_and(|parent| (parent - amount).abs() >= 1e-6)
        {
            return with(amount, Source::OwnPreset, all.or(default));
        }
        match (all, default) {
            (Some(all), _) => with(all, Source::All, None),
            (None, Some(default)) => with(default, Source::Default, None),
            (None, None) => with(amount, Source::Preset, None),
        }
    }
}

#[cfg(test)]
#[path = "own_tests.rs"]
mod tests;
