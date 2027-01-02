//! What the writer does otherwise where one tool prints everything, or two
//! heads print the same at once ([`edge_config::PrintMode`], Sovol M1D): the
//! start G-code takes up the tool and runs the firmware's macro for a copy,
//! and nothing changes the tool after it.
//!
//! Ported from GCode.cpp (`_do_export`, `set_extruder`, `process_layer`,
//! `GCodeOutputStream::write`) and PrintMode.cpp.

use edge_config::{ConfigError, PrintMode, Settings};
use edge_template::Value;

use crate::{GcodeError, Writer};

/// A tool that is hot in the mode, with its temperatures in °C.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeHeat {
    pub tool: usize,
    pub first_layer: f64,
    pub other_layers: f64,
}

/// The print's mode, as the writer needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct ModePrint {
    pub mode: PrintMode,
    /// The head that prints, then the one that lays the copy.
    pub heats: Vec<ModeHeat>,
    /// Klipper's name for the copying head's part fan.
    pub fan: Option<String>,
}

impl ModePrint {
    pub(crate) fn of(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let Some(mode) = PrintMode::of(settings)? else {
            return Ok(None);
        };
        let first_layer = settings.floats("nozzle_temperature_initial_layer")?;
        let other_layers = settings.floats("nozzle_temperature")?;
        // The copy is laid with what its own slot holds, at that filament's
        // temperature; with the printing one's where the project names none
        // for the slot.
        let heat = |tool: usize| {
            let own = |values: &Option<Vec<Option<f64>>>| {
                let values = values.as_deref().unwrap_or_default();
                (values.get(tool).or(values.get(mode.filament)))
                    .or(values.first())
                    .copied()
                    .flatten()
                    .unwrap_or(0.0)
            };
            ModeHeat {
                tool,
                first_layer: own(&first_layer),
                other_layers: own(&other_layers),
            }
        };
        let mut heats = vec![heat(mode.head())];
        if mode.copies() {
            heats.push(heat(mode.tool));
        }
        Ok(Some(Self {
            mode,
            heats,
            fan: mode.copy_fan(settings),
        }))
    }
}

/// The line that sets the copying head's part fan as `line` sets the
/// printing one's (`print_mode_fan_repeat_line`): `M106 S`, and `M107`.
/// `M106 P` is another fan's.
pub(crate) fn fan_repeated(line: &[u8], fan: &str) -> Option<String> {
    let line = line.trim_ascii_start();
    let share = if let Some(rest) = line.strip_prefix(b"M107") {
        if !(rest.first()).is_none_or(|next| next.is_ascii_whitespace() || *next == b';') {
            return None;
        }
        0.0
    } else {
        let rest = line.strip_prefix(b"M106 S")?;
        let end = (rest.iter())
            .position(|byte| !(byte.is_ascii_digit() || *byte == b'.'))
            .unwrap_or(rest.len());
        let speed: f64 = std::str::from_utf8(&rest[..end]).ok()?.parse().ok()?;
        (speed.clamp(0.0, 255.0) * 100.0 / 255.0).round() / 100.0
    };
    Some(format!("SET_FAN_SPEED FAN={fan} SPEED={share}\n"))
}

/// The first place in `text`, a print's layers, that a move ends at outside
/// `bed` (min x, min y, max x, max y): what a template of the printer's or
/// the plate's own does counts too. The head that lays the copy, or the
/// copy itself, is there.
pub(crate) fn leaves(text: &[u8], [x0, y0, x1, y1]: [f64; 4]) -> Option<[f64; 2]> {
    // How far past it the middle of a line may lie, as in the reference
    // (BrimSkirtReach.hpp `BRIM_SKIRT_REACH_TOLERANCE`): a round skirt is not
    // round to the thousandth. Half a thousandth more is what rounding adds.
    const SLACK: f64 = 0.1005;
    let mut at = [None::<f64>; 2];
    let mut relative = false;
    for line in text.split(|byte| *byte == b'\n') {
        let line = line.trim_ascii_start();
        if !line.starts_with(b"G") {
            continue;
        }
        let line = String::from_utf8_lossy(line);
        let code = line.split(';').next().unwrap_or_default();
        let mut words = code.split_ascii_whitespace();
        match words.next() {
            Some("G90") => relative = false,
            Some("G91") => relative = true,
            Some("G0" | "G1" | "G2" | "G3") => {
                let mut moved = false;
                for word in words {
                    let axis = match word.as_bytes()[0] {
                        b'X' => 0,
                        b'Y' => 1,
                        _ => continue,
                    };
                    let Some(value) = word.get(1..).and_then(|value| value.parse::<f64>().ok())
                    else {
                        continue;
                    };
                    moved = true;
                    at[axis] = match (relative, at[axis]) {
                        (false, _) => Some(value),
                        (true, Some(from)) => Some(from + value),
                        (true, None) => None,
                    };
                }
                if !moved {
                    continue;
                }
                let out = |value: Option<f64>, low: f64, high: f64| {
                    value.is_some_and(|value| value < low - SLACK || value > high + SLACK)
                };
                if out(at[0], x0, x1) || out(at[1], y0, y1) {
                    return Some(at.map(|value| value.unwrap_or(0.0)));
                }
            }
            _ => {}
        }
    }
    None
}

impl Writer<'_> {
    /// What follows the start G-code in place of a change to the first tool,
    /// which the start G-code has taken up (`set_extruder`): the filament's
    /// own start G-code and a note of the tool; for a slot of the right head,
    /// the change G-code ahead of them and a wait for its temperature after.
    pub(crate) fn start_in_mode(&mut self, own: &ModePrint) -> Result<(), GcodeError> {
        let s = self.settings;
        let (mode, filament) = (own.mode, self.state.tool);
        let slot = !mode.copies() && mode.tool != 0;
        let named = format!(";T{}\n", mode.head());
        (self.variables).set("current_extruder", Value::Int(mode.head() as i64));
        if slot {
            if let Some(template) = &s.change_filament_gcode {
                let v = &mut self.variables;
                v.set("previous_extruder", Value::Int(0));
                v.set("next_extruder", Value::Int(mode.tool as i64));
                self.custom("change_filament_gcode", template)?;
            }
            self.out.extend_from_slice(named.as_bytes());
        }
        if let Some(template) = &s.filament_start_gcode {
            self.variables
                .set("filament_extruder_id", Value::Int(filament as i64));
            self.custom("filament_start_gcode", template)?;
        }
        if slot {
            let wait = self.nozzle_waited_for(filament);
            self.out.extend_from_slice(wait.as_bytes());
        } else {
            self.out.extend_from_slice(named.as_bytes());
        }
        self.advance()?;
        Ok(())
    }

    /// The nozzles' temperatures from the second layer on, each tool that is
    /// hot named (`process_layer`, "Transition from 1st to 2nd layer").
    pub(crate) fn mode_temperatures(&mut self, own: &ModePrint) {
        for heat in &own.heats {
            if heat.other_layers > 0.0 && heat.other_layers != heat.first_layer {
                let line = self.heat_tool(heat.other_layers, heat.tool, false, "");
                self.out.extend_from_slice(line.as_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copying_heads_fan_follows() {
        let said = |line: &str| fan_repeated(line.as_bytes(), "fan1");
        let at = |share: &str| Some(format!("SET_FAN_SPEED FAN=fan1 SPEED={share}\n"));
        assert_eq!(said("M106 S255\n"), at("1"));
        assert_eq!(said("M106 S127\n"), at("0.5"));
        assert_eq!(said("  M106 S0 ; off\n"), at("0"));
        assert_eq!(said("M106 S38.25\n"), at("0.15"));
        assert_eq!(said("M106 S999\n"), at("1"));
        assert_eq!(said("M107\n"), at("0"));
        assert_eq!(said("M107;off\n"), at("0"));
        for other in [
            "M106 P2 S255\n",
            "M1070\n",
            "M106\n",
            "; M106 S3\n",
            "G1 X1\n",
        ] {
            assert_eq!(said(other), None, "{other}");
        }
    }

    #[test]
    fn a_move_into_the_copys_part_is_found() {
        let bed = [0.0, 0.0, 178.0, 300.0];
        let found = |text: &str| leaves(text.as_bytes(), bed);
        assert_eq!(
            found("G1 X178 Y300 F600\nG1 E1\nG1 Z5\n; G1 X200\nM204 X500\n"),
            None
        );
        // The reference's own skirts stand out by as little.
        assert_eq!(found("G1 X10 Y20\nG0 X178.1\n"), None);
        assert_eq!(found("G1 X10 Y20\nG0 X178.11\n"), Some([178.11, 20.0]));
        assert_eq!(
            found("G1 X10 Y20\nG3 X170 Y-1 I1 J1\n"),
            Some([170.0, -1.0])
        );
        // After G91 by how far, from where it was.
        let raised = "G1 X170 Y20\nG91\nG1 X5 Z2\nG1 X5\nG90\nG1 X1 Y1\n";
        assert_eq!(found(raised), Some([180.0, 20.0]));
        assert_eq!(found("G91\nG1 X500\nG90\nG1 X5 Y5\n"), None);
    }
}
