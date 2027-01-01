use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

use crate::{
    ConfigError,
    legacy::{self, Source},
};

/// A setting exactly as the reference slicer serialises it: every value is
/// text, either alone or as a list with one entry per extruder or filament.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    One(String),
    Many(Vec<String>),
}

/// A length given outright in mm or as a percentage of some other length,
/// which the setting's meaning decides (a line width is a percentage of the
/// nozzle diameter, for instance).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloatOrPercent {
    Value(f64),
    Percent(f64),
}

impl FloatOrPercent {
    pub fn resolve(self, whole: f64) -> f64 {
        match self {
            Self::Value(value) => value,
            Self::Percent(percent) => whole * percent / 100.0,
        }
    }
}

/// Flat key to value settings, ordered by key so output is deterministic.
#[derive(Clone, Debug, Default)]
pub struct Settings(BTreeMap<String, Value>, Option<Reads>);

/// Two sets of settings are equal when they hold the same values,
/// whoever is noting what is read from them.
impl PartialEq for Settings {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

impl Eq for Settings {}

/// The names of the settings asked for by name from the [`Settings`] it
/// was given to ([`Settings::noted_by`]), whether they were there or not.
/// What only goes through all of them ([`Settings::iter`], as the list of
/// settings at the end of a G-code file does) asks for none.
#[derive(Clone, Debug, Default)]
pub struct Reads(Arc<Mutex<BTreeSet<String>>>);

impl Reads {
    /// The names asked for so far, in order.
    pub fn keys(&self) -> BTreeSet<String> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn note(&self, key: &str) {
        let mut keys = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !keys.contains(key) {
            keys.insert(key.to_owned());
        }
    }
}

impl Settings {
    /// From here on every setting asked for by name is noted in `reads`,
    /// in these settings and in every copy made of them afterwards.
    pub fn noted_by(&mut self, reads: &Reads) {
        self.1 = Some(reads.clone());
    }

    /// Where what is asked for by name is noted ([`Settings::noted_by`]).
    pub fn reads(&self) -> Option<&Reads> {
        self.1.as_ref()
    }

    /// The value under `key`, noted as asked for when anyone is noting.
    fn value(&self, key: &str) -> Option<&Value> {
        if let Some(reads) = &self.1 {
            reads.note(key);
        }
        self.0.get(key)
    }

    /// Parses a JSON object of strings and string lists. Numbers and booleans
    /// are accepted and kept as their text; nested structures are rejected.
    /// Settings under the names and values of Bambu Studio or of an older
    /// version are read as today's ([`crate::renamed`] does the same for an
    /// object's own).
    pub fn from_json(text: &str) -> Result<Self, String> {
        Self::read_json(text, Source::File)
    }

    /// A preset that comes with the reference, whose files the reference
    /// reads a little otherwise (`SystemPresetTowerKeysScope`).
    pub(crate) fn from_shipped_json(text: &str) -> Result<Self, String> {
        Self::read_json(text, Source::Shipped)
    }

    fn read_json(text: &str, source: Source) -> Result<Self, String> {
        let json: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let serde_json::Value::Object(object) = json else {
            return Err("top level is not an object".into());
        };
        let mut settings = BTreeMap::new();
        for (key, value) in object {
            let value = match value {
                serde_json::Value::Array(items) => Value::Many(
                    items
                        .into_iter()
                        .map(|item| {
                            scalar(item).ok_or_else(|| format!("{key} holds a nested value"))
                        })
                        .collect::<Result<_, _>>()?,
                ),
                other => {
                    Value::One(scalar(other).ok_or_else(|| format!("{key} is not text or a list"))?)
                }
            };
            let value = match POINTS.contains(&key.as_str()) {
                true => points(value),
                false => value,
            };
            settings.insert(key, value);
        }
        Ok(Self(legacy::read_all(settings, source), None))
    }

    pub fn to_json(&self) -> String {
        let object: serde_json::Map<String, serde_json::Value> = self
            .0
            .iter()
            .map(|(key, value)| {
                let value = match value {
                    Value::One(text) => serde_json::Value::from(text.as_str()),
                    Value::Many(items) => serde_json::Value::from(items.as_slice()),
                };
                (key.clone(), value)
            })
            .collect();
        serde_json::to_string_pretty(&object).expect("strings always serialise")
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.value(key)
    }

    /// The value under `key`, not noted as asked for ([`Settings::noted_by`]):
    /// for looking at a setting to say that it is not followed, which is
    /// no reading of it for the print.
    pub fn unnoted(&self, key: &str) -> Option<&Value> {
        self.0.get(key)
    }

    pub fn insert(&mut self, key: impl Into<String>, value: Value) -> Option<Value> {
        let key = key.into();
        self.set_since(&key);
        self.0.insert(key, value)
    }

    /// What was not read of a file under one of Bambu Studio's names
    /// ([`crate::legacy`]) is of no account once `key`, which it stands
    /// for, is set.
    fn set_since(&mut self, key: &str) {
        if legacy::unread(key).is_some() {
            return;
        }
        let gone: Vec<String> = (self.unread())
            .filter(|unread| legacy::stands_for(unread) == key)
            .map(str::to_owned)
            .collect();
        for unread in gone {
            self.0.remove(&unread);
        }
    }

    /// The keys of what was not read.
    fn unread(&self) -> impl Iterator<Item = &str> {
        (self.0.range(legacy::UNREAD.to_owned()..))
            .map(|(key, _)| key.as_str())
            .take_while(|key| key.starts_with(legacy::UNREAD))
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        self.0.remove(key)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// Copies every setting this one lacks from `parent`, except `skip` keys.
    pub fn inherit(&mut self, parent: &Settings, skip: impl Fn(&str) -> bool) {
        let set: Vec<&str> = (parent.unread())
            .filter(|unread| self.0.contains_key(legacy::stands_for(unread)))
            .collect();
        for (key, value) in &parent.0 {
            if !skip(key) && !self.0.contains_key(key) && !set.contains(&key.as_str()) {
                self.0.insert(key.clone(), value.clone());
            }
        }
    }

    /// Takes every setting from `other`, replacing those already present.
    pub fn overlay(&mut self, other: &Settings) {
        if self.unread().next().is_some() {
            other.0.keys().for_each(|key| self.set_since(key));
        }
        for (key, value) in &other.0 {
            self.0.insert(key.clone(), value.clone());
        }
    }

    /// A single value. A list of one is that one, as a printer's preset may
    /// write a value that is no list (the H2D's
    /// `"enable_long_retraction_when_cut": ["2"]`): Config.cpp
    /// `load_from_json` joins a list's entries before the setting reads them.
    /// None for a longer list.
    pub fn text(&self, key: &str) -> Option<&str> {
        match self.value(key)? {
            Value::One(text) => Some(text),
            Value::Many(items) => match items.as_slice() {
                [text] => Some(text),
                _ => None,
            },
        }
    }

    /// A setting's entries; a single value reads as a one-entry list.
    pub fn texts(&self, key: &str) -> Option<&[String]> {
        Some(match self.value(key)? {
            Value::One(text) => std::slice::from_ref(text),
            Value::Many(items) => items,
        })
    }

    pub fn float(&self, key: &str) -> Result<Option<f64>, ConfigError> {
        let Some(value) = self.value(key) else {
            return Ok(None);
        };
        // A list of one is that one (Config.cpp `load_from_json` joins a
        // list's entries before the setting reads them).
        let text = match value {
            Value::One(text) => text,
            Value::Many(items) => match items.as_slice() {
                [text] => text,
                _ => return Err(bad(key, "a list", "a single number")),
            },
        };
        parse_float(key, text).map(Some)
    }

    /// A whole number, such as a count of walls.
    pub fn integer(&self, key: &str) -> Result<Option<i64>, ConfigError> {
        let Some(text) = self.first(key) else {
            return Ok(None);
        };
        match text.trim().parse() {
            Ok(number) => Ok(Some(number)),
            // "75%" of a whole number is 75, as the reference reads it.
            Err(_) => plain_percent(key, text)
                .filter(|number| number.fract() == 0.0)
                .map(|number| Some(number as i64))
                .ok_or_else(|| bad(key, text, "a whole number")),
        }
    }

    /// An on/off setting, stored as `1` or `0`.
    pub fn flag(&self, key: &str) -> Result<Option<bool>, ConfigError> {
        match self.first(key).map(str::trim) {
            None => Ok(None),
            Some("1" | "true") => Ok(Some(true)),
            Some("0" | "false") => Ok(Some(false)),
            Some(other) => Err(bad(key, other, "1 or 0")),
        }
    }

    /// A number with an optional trailing `%`.
    pub fn float_or_percent(&self, key: &str) -> Result<Option<FloatOrPercent>, ConfigError> {
        let Some(text) = self.first(key) else {
            return Ok(None);
        };
        let text = text.trim();
        Ok(Some(match text.strip_suffix('%') {
            Some(percent) => FloatOrPercent::Percent(parse_float(key, percent)?),
            None => FloatOrPercent::Value(parse_float(key, text)?),
        }))
    }

    /// Whether each hotend of the printer's rack keeps a filament of its own
    /// and counts as an extruder (PrintConfig.cpp `hotend_as_extruder`: the
    /// H3C and P3C): `handle_hotend_as_extruder`, or one extruder with a
    /// rack.
    pub fn hotends_as_extruders(&self) -> Result<bool, ConfigError> {
        let one = (self.texts("nozzle_diameter")).is_some_and(|nozzles| nozzles.len() == 1);
        let rack = (self.floats("extruder_max_nozzle_count")?)
            .and_then(|counts| counts.first().copied().flatten())
            .is_some_and(|count| count > 1.0);
        Ok(self.flag("handle_hotend_as_extruder")? == Some(true) || (one && rack))
    }

    /// Whether changes flush fast: `prime_volume_mode` "Fast" on a printer
    /// that can, elsewhere it is "Default" (PrintConfig.cpp
    /// `effective_prime_volume_mode`).
    pub fn flushes_fast(&self) -> bool {
        let can = self.first("support_fast_purge_mode").map(str::trim);
        let asked = self.first("prime_volume_mode").map(str::trim);
        asked == Some("Fast") && matches!(can, Some("1" | "true"))
    }

    /// What a flush is multiplied by on a printer of one nozzle:
    /// [`Self::flush_multiplier_on`] the first.
    pub fn flush_multiplier(&self) -> Option<f64> {
        self.flush_multiplier_on(0)
    }

    /// What a flush into `nozzle` (from 0) is multiplied by: its own of
    /// `flush_multiplier_fast` where changes flush fast, the first for a
    /// nozzle the list does not reach, else `flush_multiplier`, a list of
    /// one in some projects (PrintConfig.cpp `effective_flush_multiplier`).
    /// None where it is not set or cannot be read.
    pub fn flush_multiplier_on(&self, nozzle: usize) -> Option<f64> {
        let entry = |key: &str, at: usize| {
            let list = self.floats(key).ok().flatten()?;
            list.get(at).or(list.first()).copied().flatten()
        };
        let fast = entry("flush_multiplier_fast", nozzle).filter(|_| self.flushes_fast());
        fast.or_else(|| entry("flush_multiplier", 0))
    }

    /// The value itself, or the first entry of a per-extruder list.
    fn first(&self, key: &str) -> Option<&str> {
        self.texts(key)?.first().map(String::as_str)
    }

    /// Per-extruder or per-filament numbers. An entry of `nil` means "not
    /// overridden here" and reads as `None`. Several may stand in one
    /// text, with commas between (`ConfigOptionFloats::deserialize`; the
    /// Creality K1's `"0,0"`).
    pub fn floats(&self, key: &str) -> Result<Option<Vec<Option<f64>>>, ConfigError> {
        let Some(items) = self.texts(key) else {
            return Ok(None);
        };
        items
            .iter()
            .flat_map(|item| item.split(','))
            .map(|item| {
                if item.trim() == "nil" {
                    Ok(None)
                } else {
                    parse_float(key, item).map(Some)
                }
            })
            .collect::<Result<_, _>>()
            .map(Some)
    }
}

/// The settings that are lists of points (`coPoints` in PrintConfig.cpp, and
/// one Bambu Studio has besides).
const POINTS: [&str; 9] = [
    "bed_exclude_area",
    "bed_heat_soak_area",
    "extruder_offset",
    "head_wrap_detect_zone",
    "print_mode_copy_exclude_area",
    "print_mode_mirror_exclude_area",
    "printable_area",
    "start_end_points",
    "wrapping_exclude_area",
];

/// A list of points, each an entry of its own: several may stand in one
/// text with commas between (`ConfigOptionPoints::deserialize`), as the bed
/// of the Creality SPARKX i7 and i8 does, and what is kept free of the
/// Qidi X-Max 4's.
fn points(value: Value) -> Value {
    let apart = |text: &str| -> Vec<String> {
        (text.split(',').map(|point| point.trim().to_owned())).collect()
    };
    match value {
        Value::One(text) if text.contains(',') => Value::Many(apart(&text)),
        Value::Many(items) if items.iter().any(|item| item.contains(',')) => {
            Value::Many(items.iter().flat_map(|item| apart(item)).collect())
        }
        other => other,
    }
}

fn scalar(value: serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        _ => None,
    }
}

/// Settings `handle_legacy` drops when their value holds a `%`.
pub(crate) const LEGACY_PERCENT: [&str; 7] = [
    "initial_layer_print_height",
    "initial_layer_speed",
    "internal_solid_infill_speed",
    "top_surface_speed",
    "support_interface_speed",
    "outer_wall_speed",
    "support_object_xy_distance",
];

/// Every setting the reference declares as a plain number or list of
/// them (`coFloat`, `coFloats`, `coInt`, `coInts`, and the per-axis and
/// per-filament ones it makes of them), one to a line, sorted.
const PLAIN_NUMBERS: &str = include_str!("plain_numbers.txt");

/// Whether the reference reads `key` as a plain number.
pub fn plain_number(key: &str) -> bool {
    PLAIN_NUMBERS
        .lines()
        .collect::<Vec<_>>()
        .binary_search(&key)
        .is_ok()
}

/// The plain numbers the reference declares as decimals (`coFloat`,
/// `coFloats`, and those made of them), one to a line, sorted: a template
/// reads such a setting as a decimal even where it is written as a whole
/// number, so `21 / 2` is 10.5 there, not 10 (PlaceholderParser.cpp, a
/// `ConfigOptionFloats` read with `set_d`).
const FLOAT_NUMBERS: &str = include_str!("float_numbers.txt");

/// Whether the reference reads `key` as a decimal number. Asked for every
/// setting each time a filament's or a region's template names are made,
/// so the list is read once.
pub fn float_number(key: &str) -> bool {
    static FLOATS: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
        std::sync::OnceLock::new();
    FLOATS
        .get_or_init(|| FLOAT_NUMBERS.lines().collect())
        .contains(key)
}

/// A plain number written with a `%` after it, as some profiles write
/// speeds: the reference reads the number and ignores the rest, so "50%"
/// is 50 (Config.cpp `deserialize_float_value`, for whole numbers the
/// stream's `>>`). Only for a setting that takes no percentage; one that
/// does is read by [`Settings::float_or_percent`].
fn plain_percent(key: &str, text: &str) -> Option<f64> {
    let number = text.trim().strip_suffix('%')?.trim_end();
    plain_number(key)
        .then(|| number.parse::<f64>().ok())
        .flatten()
        .filter(|number| number.is_finite())
}

fn parse_float(key: &str, text: &str) -> Result<f64, ConfigError> {
    match text.trim().parse::<f64>() {
        Ok(number) if number.is_finite() => Ok(number),
        _ => plain_percent(key, text).ok_or_else(|| bad(key, text, "a number")),
    }
}

fn bad(key: &str, found: &str, expected: &'static str) -> ConfigError {
    ConfigError::BadValue {
        key: key.into(),
        found: found.into(),
        expected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_of_one_is_that_one() {
        let settings =
            Settings::from_json(r#"{"one": "2", "listed": ["2"], "more": ["2", "3"], "none": []}"#)
                .unwrap();
        assert_eq!(settings.text("one"), Some("2"));
        assert_eq!(settings.text("listed"), Some("2"));
        assert_eq!(settings.text("more"), None);
        assert_eq!(settings.text("none"), None);
    }

    #[test]
    fn json_round_trips_and_keeps_text_exact() {
        let source = r#"{"layer_height": "0.20", "nozzle_diameter": ["0.4", "0.6"], "count": 3, "on": true}"#;
        let settings = Settings::from_json(source).unwrap();
        assert_eq!(settings.text("layer_height"), Some("0.20"));
        assert_eq!(settings.text("count"), Some("3"));
        assert_eq!(settings.text("on"), Some("true"));
        assert_eq!(settings.texts("nozzle_diameter").unwrap(), ["0.4", "0.6"]);
        assert_eq!(Settings::from_json(&settings.to_json()).unwrap(), settings);
    }

    #[test]
    fn a_flush_is_multiplied_by_the_fast_figure_where_the_printer_flushes_fast() {
        let read = |rest: &str| {
            Settings::from_json(&format!(
                r#"{{"flush_multiplier": ["0.3"], "flush_multiplier_fast": ["1.2", "1.4"]{rest}}}"#
            ))
            .unwrap()
            .flush_multiplier()
        };
        let can = r#", "support_fast_purge_mode": "1""#;
        let fast = r#", "prime_volume_mode": "Fast""#;
        assert_eq!(read(&format!("{can}{fast}")), Some(1.2));
        // Not asked for, or on a printer that cannot.
        assert_eq!(read(can), Some(0.3));
        assert_eq!(read(fast), Some(0.3));
        assert_eq!(Settings::from_json("{}").unwrap().flush_multiplier(), None);
        // Each nozzle by its own, one past the list by the first; the plain
        // one is every nozzle's.
        let on = |rest: &str| {
            let json = format!(
                r#"{{"flush_multiplier": "0.3", "flush_multiplier_fast": ["1.2", "1.4"]{rest}}}"#
            );
            let settings = Settings::from_json(&json).unwrap();
            [0, 1, 2].map(|nozzle| settings.flush_multiplier_on(nozzle))
        };
        assert_eq!(
            on(&format!("{can}{fast}")),
            [Some(1.2), Some(1.4), Some(1.2)]
        );
        assert_eq!(on(can), [Some(0.3); 3]);
    }

    #[test]
    fn points_in_one_text_are_a_list_of_them() {
        let settings = Settings::from_json(
            r#"{"printable_area": "0x0,260x0,260x260,0x260", "extruder_offset": "0x2",
                "bed_exclude_area": ["0x0, 16x0, 16x13", "0x13"], "thumbnails": "48x48/PNG, 300x300/PNG"}"#,
        )
        .unwrap();
        assert_eq!(
            settings.texts("printable_area").unwrap(),
            ["0x0", "260x0", "260x260", "0x260"]
        );
        assert_eq!(
            settings.texts("bed_exclude_area").unwrap(),
            ["0x0", "16x0", "16x13", "0x13"]
        );
        // One point is one, and what is no list of points stays as it is.
        assert_eq!(settings.text("extruder_offset"), Some("0x2"));
        assert_eq!(settings.text("thumbnails"), Some("48x48/PNG, 300x300/PNG"));
    }

    #[test]
    fn rejects_shapes_presets_never_use() {
        assert!(Settings::from_json("[]").is_err());
        assert!(Settings::from_json(r#"{"a": {"b": "c"}}"#).is_err());
        assert!(Settings::from_json(r#"{"a": [["b"]]}"#).is_err());
        assert!(Settings::from_json(r#"{"a": null}"#).is_err());
    }

    #[test]
    fn numbers_parse_strictly() {
        let settings = Settings::from_json(
            r#"{"h": "0.2", "pct": "50%", "temps": ["210", "nil"], "list": ["1", "2"], "one": "7"}"#,
        )
        .unwrap();
        assert_eq!(settings.float("h").unwrap(), Some(0.2));
        assert_eq!(settings.float("missing").unwrap(), None);
        assert!(settings.float("pct").is_err());
        assert!(settings.float("list").is_err());
        assert_eq!(
            settings.floats("temps").unwrap(),
            Some(vec![Some(210.0), None])
        );
        assert_eq!(settings.floats("one").unwrap(), Some(vec![Some(7.0)]));
    }

    #[test]
    fn typed_values_read_scalars_and_first_list_entries() {
        let settings = Settings::from_json(
            r#"{"wall_loops": "3", "overlap": "15%", "width": ["0.42", "0.6"], "arc": "1", "bad": "x"}"#,
        )
        .unwrap();
        assert_eq!(settings.integer("wall_loops").unwrap(), Some(3));
        assert_eq!(
            settings.float_or_percent("overlap").unwrap(),
            Some(FloatOrPercent::Percent(15.0))
        );
        assert_eq!(
            settings.float_or_percent("width").unwrap(),
            Some(FloatOrPercent::Value(0.42))
        );
        assert_eq!(settings.flag("arc").unwrap(), Some(true));
        assert_eq!(settings.flag("missing").unwrap(), None);
        // As shipped presets write some of them.
        let shipped = Settings::from_json(
            r#"{"printable_height": ["1010"], "wall": ["1", "2"], "rate": "0,20", "nils": "nil, 3"}"#,
        )
        .unwrap();
        assert_eq!(shipped.float("printable_height").unwrap(), Some(1010.0));
        assert!(shipped.float("wall").is_err());
        assert_eq!(
            shipped.floats("rate").unwrap(),
            Some(vec![Some(0.0), Some(20.0)])
        );
        assert_eq!(shipped.floats("nils").unwrap(), Some(vec![None, Some(3.0)]));
        assert!(settings.integer("overlap").is_err() && settings.flag("bad").is_err());
        assert_eq!(FloatOrPercent::Percent(150.0).resolve(0.4), 0.6);
        assert_eq!(FloatOrPercent::Value(0.5).resolve(0.4), 0.5);
    }

    #[test]
    fn what_is_asked_for_by_name_is_noted() {
        let mut settings =
            Settings::from_json(r#"{"a": "1", "b": ["2", "3"], "c": "4", "d": "5"}"#).unwrap();
        // Nobody noting: nothing is kept, and nothing changes.
        assert_eq!(settings.text("a"), Some("1"));
        let reads = Reads::default();
        settings.noted_by(&reads);
        assert!(reads.keys().is_empty());
        assert_eq!(settings.float("a").unwrap(), Some(1.0));
        assert_eq!(settings.texts("b").unwrap().len(), 2);
        assert_eq!(settings.flag("missing").unwrap(), None);
        // Going through all of them asks for none by name, nor does
        // looking at one unnoted.
        assert_eq!(settings.iter().count(), 4);
        assert!(settings.unnoted("d").is_some());
        // A copy is noted with what it was copied from.
        let copy = settings.clone();
        assert_eq!(copy.integer("c").unwrap(), Some(4));
        let keys: Vec<String> = reads.keys().into_iter().collect();
        assert_eq!(keys, ["a", "b", "c", "missing"]);
        // Who is noting is no part of what the settings are.
        assert_eq!(settings, Settings::from_json(&settings.to_json()).unwrap());
    }

    #[test]
    fn overlay_replaces_and_adds() {
        let mut base = Settings::from_json(r#"{"a": "1", "b": "1"}"#).unwrap();
        base.overlay(&Settings::from_json(r#"{"b": "2", "c": "2"}"#).unwrap());
        assert_eq!(
            base.to_json(),
            Settings::from_json(r#"{"a": "1", "b": "2", "c": "2"}"#)
                .unwrap()
                .to_json()
        );
    }

    #[test]
    fn inherit_fills_gaps_only() {
        let mut child = Settings::from_json(r#"{"a": "child", "name": "c"}"#).unwrap();
        let parent =
            Settings::from_json(r#"{"a": "parent", "b": "parent", "name": "p", "x": "p"}"#)
                .unwrap();
        child.inherit(&parent, |key| key == "x");
        assert_eq!(child.text("a"), Some("child"));
        assert_eq!(child.text("b"), Some("parent"));
        assert_eq!(child.text("name"), Some("c"));
        assert_eq!(child.get("x"), None);
    }

    /// The switch some 130 of the library's profiles still carry.
    #[test]
    fn the_old_switch_for_turning_solid_fill_is_a_template() {
        let read = |json: &str| {
            let settings = Settings::from_json(json).unwrap();
            assert_eq!(settings.get("rotate_solid_infill_direction"), None);
            settings
                .text("solid_infill_rotate_template")
                .map(str::to_owned)
        };
        let is = |text: &str| Some(text.to_owned());
        assert_eq!(
            read(r#"{"rotate_solid_infill_direction": "1"}"#),
            is("0,90")
        );
        assert_eq!(read(r#"{"rotate_solid_infill_direction": "0"}"#), is("0"));
        assert_eq!(
            read(
                r#"{"rotate_solid_infill_direction": "1", "solid_infill_rotate_template": "+30"}"#
            ),
            is("+30")
        );
        assert_eq!(read("{}"), None);
        // Set on an object, a part or a range of heights as well.
        let pair = |key: &str, value: &str| (key.to_owned(), value.to_owned());
        let old = pair("rotate_solid_infill_direction", "1");
        let new = pair("solid_infill_rotate_template", "0,90");
        let other = pair("wall_loops", "3");
        assert_eq!(
            legacy::renamed(vec![old.clone(), other.clone()]).0,
            [new, other.clone()]
        );
        let set = pair("solid_infill_rotate_template", "+30");
        assert_eq!(legacy::renamed(vec![set.clone(), old]).0, [set]);
    }

    /// The reference's three ways with a "%" after a number.
    #[test]
    fn percentages_read_as_the_reference_reads_them() {
        let read = |json: &str| Settings::from_json(json).unwrap();
        // One of the old settings that took a percentage: dropped, so
        // the inherited value stands (`handle_legacy`).
        let old = read(
            r#"{"support_interface_speed": ["50%"], "outer_wall_speed": "80%",
                "support_object_xy_distance": "60%", "initial_layer_print_height": "0.2"}"#,
        );
        assert_eq!(old.get("support_interface_speed"), None);
        assert_eq!(old.get("outer_wall_speed"), None);
        assert_eq!(old.get("support_object_xy_distance"), None);
        assert_eq!(old.float("initial_layer_print_height").unwrap(), Some(0.2));
        let mut child = read(r#"{"support_interface_speed": ["100%"]}"#);
        child.inherit(&read(r#"{"support_interface_speed": ["60"]}"#), |_| false);
        assert_eq!(
            child.floats("support_interface_speed").unwrap(),
            Some(vec![Some(60.0)])
        );
        // Any other plain number: the number, whatever follows it.
        let plain = read(
            r#"{"bridge_speed": ["50%", "30"], "sparse_infill_speed": "100 %",
                "overhang_fan_speed": ["75%"], "additional_cooling_fan_speed": ["80%"]}"#,
        );
        assert_eq!(
            plain.floats("bridge_speed").unwrap(),
            Some(vec![Some(50.0), Some(30.0)])
        );
        assert_eq!(plain.float("sparse_infill_speed").unwrap(), Some(100.0));
        assert_eq!(plain.integer("overhang_fan_speed").unwrap(), Some(75));
        assert_eq!(
            plain.integer("additional_cooling_fan_speed").unwrap(),
            Some(80)
        );
        // A number or a percentage keeps its percentage.
        let either = read(r#"{"small_perimeter_speed": ["50%"], "wipe_speed": "80%"}"#);
        assert_eq!(
            either.float_or_percent("small_perimeter_speed").unwrap(),
            Some(FloatOrPercent::Percent(50.0))
        );
        assert_eq!(
            either.float_or_percent("wipe_speed").unwrap(),
            Some(FloatOrPercent::Percent(80.0))
        );
        // And is not quietly read as a plain number: asked for as one,
        // a percentage is refused, so that a stage reading it wrongly
        // is found out.
        assert!(either.float("wipe_speed").is_err());
        assert!(
            read(r#"{"sparse_infill_density": "15%"}"#)
                .float("sparse_infill_density")
                .is_err()
        );
        assert!(
            read(r#"{"bridge_speed": "fast"}"#)
                .floats("bridge_speed")
                .is_err()
        );
    }
}
