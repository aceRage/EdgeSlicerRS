//! The least and the greatest value a setting may have.
//!
//! `reference_ranges.txt` is what the reference declares of them, of the
//! settings whose values it looks at before it slices (PrintConfig.cpp
//! `validate`, "Out of range validation of numeric values";
//! tools/make_ranges.py).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use crate::{Settings, Value};

/// How near to a limit still counts as on it (Config.cpp
/// `ConfigOptionDef::is_value_valid`, four digits).
const NEAR: f64 = 1e-4;

/// What must be more than nothing, whatever least value it is declared with
/// (PrintConfig.cpp `validate`, before the ranges). Not the toolhead's
/// clearances, which the reference's command line refuses at nothing too: a
/// shipped printer has them so (Blocks), the reference's window slices for
/// it, and nothing but printing object by object goes by them. Nor a
/// filament's flow ratio, which only a filament the plate prints must have
/// (Print.cpp `Print::validate`; edge-engine `refusal`).
const ABOVE_ZERO: [&str; 4] = [
    "bridge_flow",
    "initial_layer_print_height",
    "internal_bridge_flow",
    "layer_height",
];

/// What must be at least so much there, declared with less.
const AT_LEAST: [(&str, f64); 2] = [("filament_diameter", 1.0), ("nozzle_diameter", 0.005)];

/// What a project of Bambu Studio has for "as the rest is" or "worked out",
/// below what the reference declares. Its window slices such a project; only
/// its command line refuses it.
const OF_BAMBU: [(&str, f64); 5] = [
    ("raft_first_layer_expansion", -1.0),
    ("solid_infill_filament", 0.0),
    ("sparse_infill_filament", 0.0),
    ("tree_support_wall_count", -1.0),
    ("wall_filament", 0.0),
];

/// What one setting's values may be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// Whether `min` itself is not one of them.
    pub above: bool,
    /// Whether it holds a value for each filament or nozzle.
    pub list: bool,
}

/// A value that is not one its setting may have.
#[derive(Clone, Debug, PartialEq)]
pub struct OutOfRange {
    pub key: String,
    /// All of the setting, as its file has it.
    pub value: String,
    pub range: Range,
}

impl Range {
    /// Whether `value` is one of them.
    pub fn holds(&self, value: f64) -> bool {
        if self.above && self.min.is_some_and(|min| value <= min) {
            return false;
        }
        // Nothing below 0 is as good as 0.
        if self.min == Some(0.0) && value < 0.0 {
            return false;
        }
        let near = |limit: Option<f64>| limit.is_some_and(|limit| (value - limit).abs() < NEAR);
        near(self.min)
            || near(self.max)
            || self.min.is_none_or(|min| min <= value) && self.max.is_none_or(|max| value <= max)
    }

    /// Whether every number in `value` is one of them. A percentage goes by
    /// its number, as the reference has it, whatever it is a share of; an
    /// entry left to the printer's own ("nil") is none, and what is no
    /// number at all is for whoever reads the setting to refuse.
    fn holds_all(&self, value: &Value) -> bool {
        let entries: Vec<&str> = match value {
            Value::One(text) if self.list => text.split(',').collect(),
            Value::One(text) => vec![text],
            Value::Many(texts) if self.list => texts.iter().map(String::as_str).collect(),
            Value::Many(texts) => texts.iter().map(String::as_str).take(1).collect(),
        };
        entries
            .into_iter()
            .filter_map(|text| text.trim().trim_end_matches('%').trim().parse().ok())
            .all(|number| self.holds(number))
    }
}

/// `[0, 2]`, `[0, ∞)` where there is no greatest, `(0, 2]` without the 0.
impl std::fmt::Display for Range {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.min {
            Some(min) if self.above => write!(f, "({min}, ")?,
            Some(min) => write!(f, "[{min}, ")?,
            None => write!(f, "(-∞, ")?,
        }
        match self.max {
            Some(max) => write!(f, "{max}]"),
            None => write!(f, "∞)"),
        }
    }
}

fn ranges() -> &'static BTreeMap<&'static str, Range> {
    static RANGES: OnceLock<BTreeMap<&'static str, Range>> = OnceLock::new();
    RANGES.get_or_init(|| {
        (include_str!("reference_ranges.txt").lines())
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| {
                let mut words = line.split(' ');
                let (key, kind) = (words.next()?, words.next()?);
                let mut limit = || words.next().and_then(|word| word.parse().ok());
                let (min, max) = (limit(), limit());
                let more = AT_LEAST.iter().find(|(own, _)| *own == key);
                let range = Range {
                    min: more.map(|(_, least)| *least).or(min),
                    max,
                    above: ABOVE_ZERO.contains(&key),
                    list: kind.trim_end_matches('?').ends_with('s'),
                };
                Some((key, range))
            })
            .collect()
    })
}

/// What the values of `key` may be; none where the reference sets no limit
/// or does not look.
pub fn range_of(key: &str) -> Option<Range> {
    ranges().get(key).copied()
}

/// `value` as `key`'s, where it is not one that may be.
pub fn out_of_range(key: &str, value: &Value) -> Option<OutOfRange> {
    let bambus = |own: &&(&str, f64)| {
        own.0 == key && matches!(value, Value::One(text) if text.trim().parse() == Ok(own.1))
    };
    if OF_BAMBU.iter().any(|own| bambus(&own)) {
        return None;
    }
    let range = range_of(key).filter(|range| !range.holds_all(value))?;
    Some(OutOfRange {
        key: key.to_owned(),
        value: match value {
            Value::One(text) => text.clone(),
            Value::Many(texts) => texts.join(","),
        },
        range,
    })
}

impl Settings {
    /// Every setting with a value it may not have, by name. Looking is no
    /// reading of them for the print ([`Settings::noted_by`]).
    pub fn out_of_range(&self) -> Vec<OutOfRange> {
        self.iter()
            .filter_map(|(key, value)| out_of_range(key, value))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(text: &str) -> Vec<String> {
        let settings = Settings::from_json(text).unwrap();
        (settings.out_of_range().iter())
            .map(|out| format!("{} {} {}", out.key, out.value, out.range))
            .collect()
    }

    #[test]
    fn a_value_past_its_limits_is_found() {
        assert_eq!(
            refused(
                r#"{"outer_wall_speed": ["-5"], "sparse_infill_density": "150%",
                "filament_flow_ratio": ["1", "2.5"], "layer_height": "0.2"}"#
            ),
            [
                "filament_flow_ratio 1,2.5 [0, 2]",
                "outer_wall_speed -5 [1, ∞)",
                "sparse_infill_density 150% [0, 100]",
            ]
        );
    }

    #[test]
    fn special_values_are_let_through() {
        // "nil" leaves it to the printer, -1 is the tower's own width of
        // brim, a percentage goes by its number, a list may be empty, and
        // near a limit is on it.
        assert!(
            refused(
                r#"{"filament_retraction_length": ["nil", "0.8"], "prime_tower_brim_width": "-1",
                "outer_wall_line_width": "105%", "filament_flow_ratio": [],
                "filament_density": [""], "print_flow_ratio": "2.00005"}"#
            )
            .is_empty()
        );
        assert_eq!(refused(r#"{"prime_tower_brim_width": "-2"}"#).len(), 1);
    }

    #[test]
    fn what_a_bambu_project_leaves_open_is_let_through() {
        assert_eq!(
            refused(
                r#"{"raft_first_layer_expansion": "-1", "wall_filament": "0",
                "tree_support_wall_count": "-2"}"#
            ),
            ["tree_support_wall_count -2 [0, 2]"]
        );
    }

    #[test]
    fn what_must_be_more_than_nothing_is_not_nothing() {
        assert_eq!(
            refused(
                r#"{"bridge_flow": "0", "filament_flow_ratio": ["1", "0"], "layer_height": "0",
                "filament_diameter": ["0.4"], "print_flow_ratio": "0", "sparse_infill_density": "0%"}"#
            ),
            [
                "bridge_flow 0 (0, 2]",
                "filament_diameter 0.4 [1, ∞)",
                "layer_height 0 (0, ∞)",
                "print_flow_ratio 0 [0.01, 2]",
            ]
        );
        assert!(
            (ABOVE_ZERO.iter())
                .all(|key| range_of(key).is_some_and(|range| range.min == Some(0.0)))
        );
        assert!(AT_LEAST.iter().all(|(key, _)| range_of(key).is_some()));
    }

    #[test]
    fn the_defaults_are_all_within_their_limits() {
        assert_eq!(crate::reference_defaults().out_of_range(), []);
        assert!(ranges().len() > 400, "{}", ranges().len());
    }
}
