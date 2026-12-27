//! The flush length of a filament swapped on a U1 with multiACE, told to
//! multiACE from the project's flushing volumes
//! (`multiace_purge_from_flush_volumes`; GCode/MultiAcePurge.cpp).
//!
//! There a tool is a slot of a filament changer, and `physical_extruder_map`
//! names the head it prints on. A change to a tool swaps what its head holds:
//! the tool that printed last on that head. The flushing volume of the pair,
//! as a length of the new filament, goes before the change G-code as
//! `ACE_SET_PURGE LENGTH=`, and `ACE_SET_PURGE RESET=1` after the change puts
//! the printer's own length back. Nothing is written for a head's first tool,
//! one it holds already, or a pair that flushes nothing.

use std::collections::BTreeMap;

use edge_config::{ConfigError, Settings};

use crate::settings::PrintSettings;

/// The longest flush multiACE takes, in mm of filament.
const LONGEST: f64 = 200.0;

/// Written after the change.
pub(crate) const RESET: &str = "ACE_SET_PURGE RESET=1\n";

/// The head of every tool, on a printer with more tools than heads that is
/// told flush lengths; empty on any other (PrintConfig.cpp
/// `virtual_tool_count`).
pub(crate) fn heads(settings: &Settings) -> Result<Vec<usize>, ConfigError> {
    if settings.flag("multiace_purge_from_flush_volumes")? != Some(true)
        || settings.flag("single_extruder_multi_material")? == Some(true)
    {
        return Ok(Vec::new());
    }
    let nozzles = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
    let heads: Vec<usize> = (settings.texts("physical_extruder_map").unwrap_or_default())
        .iter()
        .map_while(|head| head.trim().parse().ok())
        .collect();
    Ok(match nozzles > 1 && heads.len() > nozzles {
        true => heads,
        false => Vec::new(),
    })
}

/// Which tool each head printed with last.
#[derive(Clone, Debug, Default)]
pub(crate) struct Held(BTreeMap<usize, usize>);

impl Held {
    /// A change to `tool`, the print's first one too: the line that goes
    /// before it, where its head held another.
    pub(crate) fn change(&mut self, tool: usize, settings: &PrintSettings) -> Option<String> {
        let head = *settings.ace_heads.get(tool)?;
        let from = self.0.insert(head, tool).filter(|from| *from != tool)?;
        let length = length(volume(&settings.flush_volumes, from, tool), settings)?;
        Some(format!("ACE_SET_PURGE LENGTH={length}\n"))
    }
}

/// What is flushed from one tool to another. A pair past the table takes
/// the most it has, as the prime tower does.
fn volume(volumes: &[f64], from: usize, to: usize) -> f64 {
    let count = (volumes.len() as f64).sqrt().round() as usize;
    match from < count && to < count {
        true => volumes.get(from * count + to).copied().unwrap_or(0.0),
        false => volumes.iter().copied().fold(0.0, f64::max),
    }
}

/// Whole millimetres of filament, at least one: a length of 0 would ask for
/// multiACE's own.
fn length(volume: f64, settings: &PrintSettings) -> Option<u32> {
    let diameter = settings.filament_diameter;
    if !(volume > 0.0 && diameter > 0.0) {
        return None;
    }
    let area = std::f64::consts::PI * diameter * diameter / 4.0;
    Some((volume / area).round().clamp(1.0, LONGEST) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP: &str = r#""nozzle_diameter": ["0.4", "0.4"],
        "physical_extruder_map": ["0", "1", "0", "1"]"#;

    fn on(rest: &str) -> Vec<usize> {
        heads(&Settings::from_json(&format!("{{{MAP}{rest}}}")).unwrap()).unwrap()
    }

    #[test]
    fn only_a_printer_of_more_tools_than_heads_that_asks_for_it_is_told() {
        let ask = r#", "multiace_purge_from_flush_volumes": "1""#;
        assert_eq!(on(ask), [0, 1, 0, 1]);
        assert!(on("").is_empty());
        let one = format!(r#"{ask}, "single_extruder_multi_material": "1""#);
        assert!(on(&one).is_empty());
        let plain = r#"{"multiace_purge_from_flush_volumes": "1",
            "nozzle_diameter": ["0.4", "0.4"], "physical_extruder_map": ["0", "1"]}"#;
        assert!(
            heads(&Settings::from_json(plain).unwrap())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_swap_on_a_head_flushes_what_the_head_held() {
        let mut volumes = vec![0.0; 16];
        // From tool 0 to 2, both of head 0: 240.53 mm³ are 100 mm of a
        // 1.75 mm filament; back again far more than multiACE takes.
        volumes[2] = 240.53;
        volumes[8] = 1000.0;
        // Tool 1 to 3 on head 1: nearly nothing.
        volumes[7] = 0.1;
        let settings = PrintSettings {
            ace_heads: vec![0, 1, 0, 1],
            flush_volumes: volumes,
            filament_diameter: 1.75,
            ..PrintSettings::default()
        };
        let mut held = Held::default();
        let mut told = |tool| held.change(tool, &settings);
        assert_eq!(told(0), None);
        // Head 1 is empty still, whatever tool 0 left on head 0.
        assert_eq!(told(1), None);
        assert_eq!(told(2).unwrap(), "ACE_SET_PURGE LENGTH=100\n");
        assert_eq!(told(1), None);
        assert_eq!(told(2), None);
        assert_eq!(told(0).unwrap(), "ACE_SET_PURGE LENGTH=200\n");
        assert_eq!(told(3).unwrap(), "ACE_SET_PURGE LENGTH=1\n");
        // Nothing to flush from 3 to 1.
        assert_eq!(told(1), None);
        // No such tool.
        assert_eq!(told(9), None);
    }

    #[test]
    fn a_pair_past_the_table_flushes_the_most_of_it() {
        let volumes = [0.0, 30.0, 50.0, 0.0];
        assert_eq!(volume(&volumes, 1, 0), 50.0);
        assert_eq!(volume(&volumes, 0, 5), 50.0);
        assert_eq!(volume(&[], 0, 1), 0.0);
    }
}
