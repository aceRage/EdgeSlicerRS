//! "Values per nozzle" of a filament: the table of every value it takes on
//! particular nozzles (FilamentNozzleValuesDialog.cpp), and the lines that
//! say them on its page (Tab.cpp `update_nozzle_values_note`). Kept in the
//! filament's text (`filament_nozzle_variants`), which the page sets as any
//! other setting: nothing is changed here.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use edge_engine::NozzleValue;

use super::{Book, Session, checked, flows, for_nozzles, lock, overrides, pages, preset_values};
use crate::api::i18n::{fill, tr};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 1] = ["filament_nozzle_table"];

/// The most nozzles a printer is offered lines for: a number past it in a
/// text is a slip, and no reason to list them all.
const TOOLS: usize = 64;

/// What is said of a value that cannot be kept for a nozzle
/// (ToolSlots.cpp `validate_filament_nozzle_value`); none where it can.
fn problem(key: &str, value: &str) -> Option<String> {
    let options = &pages(Book::Filament).options;
    let Some(option) = (options.get(key)).filter(|_| edge_engine::is_filament_nozzle_key(key))
    else {
        return Some(fill(
            &tr("\"%1%\" is not a filament value that can differ per nozzle"),
            &[&key],
        ));
    };
    if value.is_empty() {
        return Some(tr("no value"));
    }
    if value.contains([',', '|', ':', '\n', '\r']) {
        return Some(tr("a value cannot contain , | or :"));
    }
    if let Err(why) = checked(option, &value.into()) {
        return Some(why);
    }
    (!edge_engine::is_filament_nozzle_value(key, value))
        .then(|| fill(&tr("\"%1%\" is not a value of %2%"), &[&value, &key]))
}

/// A line of the table as the page has it.
fn line(row: &Value) -> Result<NozzleValue, String> {
    let text = |key: &str| row[key].as_str().unwrap_or_default().trim().to_owned();
    let tool = match &row["tool"] {
        Value::Null => None,
        tool => {
            let tool = tool.as_u64().and_then(|tool| usize::try_from(tool).ok());
            Some(
                tool.filter(|tool| (1..=TOOLS).contains(tool))
                    .ok_or("tool is not a number from 1")?,
            )
        }
    };
    let size = match &row["size"] {
        Value::Null => None,
        size => {
            let size = size.as_f64().filter(|size| *size > 0.0 && *size <= 5.0);
            Some(size.ok_or("size is not a nozzle's in mm")?)
        }
    };
    let high_flow = match row["flow"].as_str() {
        None => None,
        Some("standard") => Some(false),
        Some("high_flow") => Some(true),
        Some(_) => return Err("flow is standard, high_flow or null".into()),
    };
    Ok(NozzleValue {
        tool,
        size,
        high_flow,
        key: text("key"),
        value: text("value"),
    })
}

/// What is wrong with each line (`FilamentNozzleValuesDialog::validate`).
fn problems(lines: &[NozzleValue]) -> Vec<Option<String>> {
    // The lines above that are in order.
    let mut kept: Vec<&NozzleValue> = Vec::new();
    let mut wrong = Vec::with_capacity(lines.len());
    for line in lines {
        let again = |above: &&NozzleValue| above.key == line.key && above.same_nozzles(line);
        wrong.push(
            if line.tool.is_none() && line.size.is_none() && line.high_flow.is_none() {
                Some(tr("Choose a tool, a nozzle size or a flow type."))
            } else if line.key.is_empty() {
                Some(tr("Choose a setting."))
            } else if let Some(why) = problem(&line.key, &line.value) {
                Some(why)
            } else if kept.iter().any(again) {
                Some(tr(
                    "Another row already sets this setting for the same nozzle.",
                ))
            } else {
                kept.push(line);
                None
            },
        );
    }
    wrong
}

/// A setting's name in the table. The reference has the label alone
/// (`setting_label`), which leaves seven called "Fan speed": where several
/// share one, the line it stands on goes before it, the group too where
/// that is not enough, and else its own key after it.
fn names() -> BTreeMap<&'static str, String> {
    let book = pages(Book::Filament);
    let mut places: BTreeMap<&str, [String; 2]> = BTreeMap::new();
    for page in book.json["pages"].as_array().into_iter().flatten() {
        for group in page["groups"].as_array().into_iter().flatten() {
            for line in group["lines"].as_array().into_iter().flatten() {
                let word = |of: &Value, key: &str| of[key].as_str().map_or(String::new(), tr);
                let place = [word(group, "title"), word(line, "label")];
                let keys = line["keys"].as_array().into_iter().flatten();
                for key in keys.filter_map(Value::as_str) {
                    places.insert(key, place.clone());
                }
            }
        }
    }
    let mut names: BTreeMap<&str, String> = (book.options.iter())
        .map(|(key, option)| (key.as_str(), tr(&option.label)))
        .collect();
    let plain = names.clone();
    for step in 0..3 {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for name in names.values() {
            *seen.entry(name.clone()).or_default() += 1;
        }
        // "(10%, 25%)" says nothing by itself either.
        let vague = |name: &String| step < 2 && !name.starts_with(char::is_alphabetic);
        for (key, name) in (names.iter_mut()).filter(|(_, name)| seen[*name] > 1 || vague(name)) {
            let none = Default::default();
            let [group, line] = places.get(key).unwrap_or(&none);
            let before: Vec<&str> = match step {
                0 => vec![line],
                1 => vec![group, line],
                _ => {
                    *name = format!("{name} ({key})");
                    continue;
                }
            };
            let before = before.into_iter().filter(|word| !word.is_empty());
            let words: Vec<&str> = before.chain([plain[key].as_str()]).collect();
            *name = words.join(": ");
        }
    }
    names
}

fn mm(size: f64) -> String {
    super::plain((size * 1e4).round() / 1e4)
}

/// The nozzles a line is for, in words.
fn nozzles(line: &NozzleValue) -> String {
    let tool = line.tool.map(|tool| format!("T{tool}"));
    let size = line.size.map(|size| format!("{} mm", mm(size)));
    let flow = line.high_flow.map(|high| match high {
        true => tr("High flow"),
        false => tr("Standard flow"),
    });
    let words: Vec<String> = [tool, size, flow].into_iter().flatten().collect();
    words.join(" ")
}

impl Session {
    /// A filament's values for particular nozzles: as lines of the table
    /// with what is wrong with each, as they are set or as the page has them
    /// (`rows`), the text they make, and what a line can be for.
    pub(in crate::api) fn filament_nozzle_table(&self, args: &Value) -> Result<Value, String> {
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
        let asked = Self::asked(args, Book::Filament, filaments)?;
        let (choices, basis) = self.fitted(id, choices, file.as_deref())?;
        let set = overrides(&choices, &basis);
        let settled = edge_engine::settled(&basis.chosen, &set, basis.project.as_deref())
            .unwrap_or_else(|_| set.settings.clone());
        let preset = preset_values(asked, &choices, &basis);
        let text = for_nozzles::text(asked, &choices, &preset);
        let (kept, dropped) = edge_engine::filament_nozzle_values(&text);
        let lines = match args["rows"].as_array() {
            Some(rows) => rows.iter().map(line).collect::<Result<Vec<_>, _>>()?,
            None => kept,
        };
        let wrong = problems(&lines);

        // The usual sizes, the printer's, its rack's and those named.
        let printers: Vec<f64> = (settled.floats("nozzle_diameter").ok().flatten())
            .unwrap_or_default()
            .into_iter()
            .flatten()
            .collect();
        let racks = edge_engine::rack_places(&settled);
        let mut sizes: Vec<f64> = ([0.2, 0.4, 0.6, 0.8].into_iter())
            .chain(printers.iter().copied())
            .chain(racks.iter().flatten().map(|place| place.size))
            .chain(lines.iter().filter_map(|line| line.size))
            .collect();
        sizes.sort_by(f64::total_cmp);
        sizes.dedup_by(|a, b| (*a - *b).abs() < 0.001);
        // Tab.cpp `printer_tool_labels`; a text may name one the printer has
        // not.
        let most = (lines.iter().filter_map(|line| line.tool)).max();
        let most = most.unwrap_or(0).min(TOOLS).max(printers.len());
        let tools: Vec<String> = (0..most)
            .map(|tool| match printers.get(tool) {
                Some(size) => {
                    let name = format!("T{}", tool + 1);
                    let side = flows::nozzle_side(&settled, tool, printers.len());
                    let side = side.map_or_else(String::new, |side| format!(" ({side})"));
                    format!("{name}{side} {} mm", mm(*size))
                }
                None => format!("T{} {}", tool + 1, tr("(not on this printer)")),
            })
            .collect();
        // By label, as they are listed; one a line names that is none of
        // them is kept, so that no line changes unseen.
        let names = names();
        let mut keys: Vec<(String, &str)> = (names.iter())
            .filter(|(key, _)| edge_engine::goes_by_nozzle(key))
            .map(|(key, name)| (name.clone(), *key))
            .collect();
        for line in &lines {
            if !line.key.is_empty() && !keys.iter().any(|(_, key)| *key == line.key) {
                let name = names.get(line.key.as_str()).unwrap_or(&line.key);
                keys.push((name.clone(), &line.key));
            }
        }
        keys.sort_by_key(|(label, key)| (label.to_lowercase(), *key));

        // Those said on the page: a line for each kind of nozzle.
        let mut said: Vec<(&NozzleValue, Vec<String>)> = Vec::new();
        for (line, _) in (lines.iter().zip(&wrong)).filter(|(_, wrong)| wrong.is_none()) {
            let name = names.get(line.key.as_str()).unwrap_or(&line.key);
            let words = format!("{name} {}", line.value);
            match said.iter_mut().find(|(first, _)| first.same_nozzles(line)) {
                Some((_, all)) => all.push(words),
                None => said.push((line, vec![words])),
            }
        }
        let unused: Vec<String> = (lines.iter().zip(&wrong))
            .filter_map(|(line, wrong)| Some((line, wrong.as_ref()?)))
            .map(|(line, wrong)| format!("{}: {}: {wrong}", nozzles(line), line.key))
            .chain(dropped.iter().cloned())
            .collect();
        Ok(json!({
            "text": edge_engine::filament_nozzle_text(&lines),
            "was": text,
            "rows": (lines.iter().zip(&wrong)).map(|(line, wrong)| json!({
                "tool": line.tool,
                "size": line.size,
                "flow": line.high_flow.map(|high| if high { "high_flow" } else { "standard" }),
                "key": line.key,
                "value": line.value,
                "error": wrong,
            })).collect::<Vec<_>>(),
            "ok": wrong.iter().all(Option::is_none),
            "dropped": dropped,
            "tools": tools,
            "sizes": sizes.iter().map(|size| json!({ "size": size, "label": format!("{} mm", mm(*size)) })).collect::<Vec<_>>(),
            "keys": keys.iter().map(|(label, key)| json!({ "key": key, "label": label })).collect::<Vec<_>>(),
            "said": said.iter().map(|(line, values)| json!({ "nozzles": nozzles(line), "values": values })).collect::<Vec<_>>(),
            "unused": unused,
        }))
    }
}

#[cfg(test)]
mod tests;
