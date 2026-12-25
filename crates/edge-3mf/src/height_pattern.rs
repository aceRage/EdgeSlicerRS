//! "Color Pattern...": bands of an object by height, made as height ranges
//! (libslic3r's HeightColourPattern.cpp). The ranges are what a slice
//! reads; the record kept beside them, in
//! `Metadata/edgeslicer_height_patterns.json`, is what they were made
//! from, so that they can be made again or taken away as one.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// What a gap between two bands prints with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GapUse {
    /// The object's own filament: no range is made for the gap.
    #[default]
    Object,
    /// The sequence's filaments, one a gap, by a count of their own.
    Sequence,
    /// One filament.
    Fixed,
}

impl GapUse {
    pub fn of(number: i64) -> Option<GapUse> {
        match number {
            0 => Some(GapUse::Object),
            1 => Some(GapUse::Sequence),
            2 => Some(GapUse::Fixed),
            _ => None,
        }
    }

    pub fn number(self) -> i64 {
        match self {
            GapUse::Object => 0,
            GapUse::Sequence => 1,
            GapUse::Fixed => 2,
        }
    }
}

/// The gap between two bands: its height, nothing for none, and what it
/// prints with (the filament for [`GapUse::Fixed`] alone, else 0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Gap {
    pub height: f64,
    pub uses: GapUse,
    pub filament: usize,
}

/// A height range a pattern made, as it made it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub low: f64,
    pub high: f64,
    /// From 1.
    pub filament: usize,
    pub layer_height: f64,
    /// Whether it is a gap's.
    pub gap: bool,
}

/// A pattern of an object: heights in mm from the object's bottom, as they
/// were typed, and the ranges made of them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeightPattern {
    /// Its number among the object's, from 1.
    pub id: u32,
    pub start: f64,
    pub band: f64,
    /// Between two bands of one pass over the sequence.
    pub gap: Gap,
    /// Between two passes.
    pub sequence_gap: Gap,
    /// How many passes, 0 up to the object's top.
    pub repeat: usize,
    /// The bands' filaments in turn, from 1.
    pub sequence: Vec<usize>,
    /// Whether every edge is moved to a layer's.
    pub snap: bool,
    pub made: Vec<Band>,
}

impl HeightPattern {
    /// The pattern with its filaments renumbered by `map`.
    pub(crate) fn with_filaments(&self, map: &dyn Fn(usize) -> usize) -> HeightPattern {
        let map = |filament: usize| match filament {
            0 => 0,
            filament => map(filament).max(1),
        };
        let mut pattern = self.clone();
        (pattern.sequence.iter_mut()).for_each(|filament| *filament = map(*filament));
        (pattern.made.iter_mut()).for_each(|band| band.filament = map(band.filament));
        pattern.gap.filament = map(pattern.gap.filament);
        pattern.sequence_gap.filament = map(pattern.sequence_gap.filament);
        pattern
    }
}

/// The patterns of a file by their object's place in the list, from 1
/// (`height_patterns_from_json`): of a file that is not one none, and none
/// of a record that describes no pattern.
pub(crate) fn read(text: &str) -> BTreeMap<usize, Vec<HeightPattern>> {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return BTreeMap::new();
    };
    if root["version"].as_i64() != Some(1) {
        return BTreeMap::new();
    }
    let mut found = BTreeMap::new();
    for object in root["objects"].as_array().into_iter().flatten() {
        let Some(at) = object["object"].as_u64().filter(|at| *at > 0) else {
            continue;
        };
        let mut patterns: Vec<HeightPattern> = Vec::new();
        for record in object["patterns"].as_array().into_iter().flatten() {
            if let Some(pattern) = pattern_of(record)
                && patterns.iter().all(|held| held.id != pattern.id)
            {
                patterns.push(pattern);
            }
        }
        if !patterns.is_empty() {
            found.insert(at as usize, patterns);
        }
    }
    found
}

fn pattern_of(record: &Value) -> Option<HeightPattern> {
    let number = |key: &str| record[key].as_f64().unwrap_or(0.0);
    let filament = |value: &Value| value.as_u64().map(|id| id as usize);
    let gap = |height: &str, uses: &str, with: &str| {
        Some(Gap {
            height: number(height),
            uses: GapUse::of(record[uses].as_i64().unwrap_or(0))?,
            filament: filament(&record[with]).unwrap_or(0),
        })
    };
    let mut made = (record["generated"].as_array()?.iter())
        .map(|band| {
            Some(Band {
                low: band["lo"].as_f64()?,
                high: band["hi"].as_f64()?,
                filament: filament(&band["extruder"])?,
                layer_height: band["layer_height"].as_f64()?,
                gap: band["gap"].as_bool().unwrap_or(false),
            })
        })
        .collect::<Option<Vec<Band>>>()?;
    let sequence = (record["sequence"].as_array()?.iter())
        .map(filament)
        .collect::<Option<Vec<usize>>>()?;
    let inner = gap("gap_h", "gap_mode", "gap_filament")?;
    // A record of before the two gaps had the one between all its bands.
    let sequence_gap = if record.get("seq_gap_h").is_some() {
        gap("seq_gap_h", "seq_gap_mode", "seq_gap_filament")?
    } else {
        if inner.uses != GapUse::Object {
            (made.iter_mut().skip(1).step_by(2)).for_each(|band| band.gap = true);
        }
        inner
    };
    let mut repeat = record["repeat"].as_u64().unwrap_or(0) as usize;
    if sequence.is_empty() || made.is_empty() || sequence_gap.height < 0.0 {
        return None;
    }
    // One of before then counted bands and not passes.
    if record["repeat_seq"].as_bool() != Some(true) {
        repeat = repeat.div_ceil(sequence.len());
    }
    let id = u32::try_from(record["id"].as_u64()?).ok()?;
    // Another direction than up is not made yet, there or here.
    let up = record["axis"].as_i64().unwrap_or(0) == 0;
    (id > 0 && up).then(|| HeightPattern {
        id,
        start: number("start_z"),
        band: number("band_h"),
        gap: inner,
        sequence_gap,
        repeat,
        sequence,
        snap: record["snap_to_layers"].as_bool().unwrap_or(true),
        made,
    })
}

/// The file's text for the patterns of the objects at these places
/// (`height_patterns_to_json`).
pub(crate) fn written(objects: &[(usize, &[HeightPattern])]) -> String {
    let objects: Vec<Value> = (objects.iter())
        .map(|(at, patterns)| {
            let patterns: Vec<Value> = patterns.iter().map(record_of).collect();
            json!({ "object": at, "patterns": patterns })
        })
        .collect();
    let root = json!({ "version": 1, "objects": objects });
    // One space a level where serde_json has two; no text in it has lines.
    let lines: Vec<String> = (format!("{:#}", sorted(root)).lines())
        .map(|line| {
            let bare = line.trim_start_matches(' ');
            format!("{}{bare}", " ".repeat((line.len() - bare.len()) / 2))
        })
        .collect();
    lines.join("\n")
}

/// Every object's keys in order, as the reference's JSON has them.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let map: BTreeMap<String, Value> = map.into_iter().collect();
            let map: Map<String, Value> = (map.into_iter())
                .map(|(key, value)| (key, sorted(value)))
                .collect();
            Value::Object(map)
        }
        Value::Array(list) => list.into_iter().map(sorted).collect(),
        value => value,
    }
}

fn record_of(pattern: &HeightPattern) -> Value {
    let made: Vec<Value> = (pattern.made.iter())
        .map(|band| {
            let mut made = json!({
                "lo": band.low,
                "hi": band.high,
                "extruder": band.filament,
                "layer_height": band.layer_height,
            });
            if band.gap {
                made["gap"] = json!(true);
            }
            made
        })
        .collect();
    json!({
        "id": pattern.id,
        "start_z": pattern.start,
        "band_h": pattern.band,
        "gap_h": pattern.gap.height,
        "gap_mode": pattern.gap.uses.number(),
        "gap_filament": pattern.gap.filament,
        "seq_gap_h": pattern.sequence_gap.height,
        "seq_gap_mode": pattern.sequence_gap.uses.number(),
        "seq_gap_filament": pattern.sequence_gap.filament,
        "repeat": pattern.repeat,
        "repeat_seq": true,
        "sequence": pattern.sequence,
        "snap_to_layers": pattern.snap,
        "generated": made,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern() -> HeightPattern {
        HeightPattern {
            id: 2,
            start: 2.0,
            band: 1.5,
            gap: Gap {
                height: 0.5,
                uses: GapUse::Fixed,
                filament: 3,
            },
            sequence_gap: Gap::default(),
            repeat: 2,
            sequence: vec![1, 2],
            snap: true,
            made: vec![
                Band {
                    low: 2.0,
                    high: 3.4,
                    filament: 1,
                    layer_height: 0.2,
                    gap: false,
                },
                Band {
                    low: 3.4,
                    high: 4.0,
                    filament: 3,
                    layer_height: 0.2,
                    gap: true,
                },
            ],
        }
    }

    #[test]
    fn a_record_is_written_as_the_references_and_read_back() {
        let text = written(&[(3, &[pattern()])]);
        let start = "{\n \"objects\": [\n  {\n   \"object\": 3,\n   \"patterns\": [\n    {\n     \"band_h\": 1.5,\n     \"gap_filament\": 3,\n     \"gap_h\": 0.5,\n     \"gap_mode\": 2,\n     \"generated\": [\n      {\n       \"extruder\": 1,\n       \"hi\": 3.4,\n";
        assert!(text.starts_with(start), "{text}");
        assert!(text.ends_with(" ],\n \"version\": 1\n}"), "{text}");
        assert_eq!(read(&text), BTreeMap::from([(3, vec![pattern()])]));
    }

    /// Before the two gaps a record had one, and counted bands.
    #[test]
    fn an_older_record_is_read_as_the_reference_does() {
        let text = r#"{ "version": 1, "objects": [{ "object": 1, "patterns": [{
            "id": 1, "start_z": 0, "band_h": 2, "gap_h": 1, "gap_mode": 2, "gap_filament": 3,
            "repeat": 5, "sequence": [1, 2], "generated": [
                { "lo": 0, "hi": 2, "extruder": 1, "layer_height": 0.2 },
                { "lo": 2, "hi": 3, "extruder": 3, "layer_height": 0.2 },
                { "lo": 3, "hi": 5, "extruder": 2, "layer_height": 0.2 } ] }] }] }"#;
        let read = read(text);
        let pattern = &read[&1][0];
        assert_eq!(pattern.repeat, 3);
        assert_eq!(pattern.sequence_gap, pattern.gap);
        let gaps: Vec<bool> = pattern.made.iter().map(|band| band.gap).collect();
        assert_eq!(gaps, [false, true, false]);
    }

    #[test]
    fn what_describes_no_pattern_is_passed_over() {
        assert!(read("nothing").is_empty());
        assert!(read(r#"{ "version": 2, "objects": [] }"#).is_empty());
        let mut bad = pattern();
        bad.sequence.clear();
        let good = pattern();
        let text = written(&[(1, &[bad, good.clone(), good.clone()])]);
        assert_eq!(read(&text), BTreeMap::from([(1, vec![good])]));
    }

    #[test]
    fn a_deleted_filament_moves_the_others_down() {
        let down = pattern().with_filaments(&|filament| filament.max(2) - 1);
        assert_eq!(down.sequence, [1, 1]);
        assert_eq!(down.gap.filament, 2);
        assert_eq!(down.sequence_gap.filament, 0);
        assert_eq!(down.made[1].filament, 2);
    }
}
