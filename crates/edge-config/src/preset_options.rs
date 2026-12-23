//! Which settings each kind of preset of the reference holds.
//!
//! A preset there holds every setting of its kind, a default where its file
//! names none (Preset.cpp `print_options`, `filament_options`,
//! `printer_options`), so choosing one leaves nothing of what the preset
//! before it said. `preset_options.txt` lists them
//! (tools/make_preset_options.py), but for what the reference keeps for the
//! project whatever presets it has (PresetBundle.cpp `s_project_options`:
//! the filaments' colours, the flushing volumes, the nozzles' flows).

use crate::{Kind, Settings};

/// The settings a preset of `kind` holds, by name; none for a printer's
/// model, which is no preset.
pub fn preset_options(kind: Kind) -> impl Iterator<Item = &'static str> {
    let word = match kind {
        Kind::Process => "process",
        Kind::Filament => "filament",
        Kind::Machine => "printer",
        Kind::MachineModel => "model",
    };
    include_str!("preset_options.txt")
        .lines()
        .filter_map(move |line| line.strip_prefix(word)?.strip_prefix(' '))
}

impl Settings {
    /// Lets go of every setting a preset of `kind` holds, as one chosen in
    /// its place does with those it does not name itself.
    pub fn without_preset(&mut self, kind: Kind) {
        for key in preset_options(kind) {
            self.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_holds_its_own_settings() {
        let holds = |kind: Kind, key: &str| preset_options(kind).any(|own| own == key);
        for (kind, own) in [
            (Kind::Process, "sparse_infill_pattern"),
            (Kind::Process, "ooze_prevention"),
            (Kind::Filament, "nozzle_temperature"),
            (Kind::Machine, "machine_start_gcode"),
            // A machine limit, and an extruder's own.
            (Kind::Machine, "machine_max_speed_x"),
            (Kind::Machine, "retraction_length"),
        ] {
            assert!(holds(kind, own), "{own}");
            let others = [Kind::Process, Kind::Filament, Kind::Machine];
            assert!(
                (others.into_iter().filter(|other| *other != kind)).all(|other| !holds(other, own)),
                "{own}"
            );
        }
        // The project's, whatever presets it has.
        for key in [
            "filament_colour",
            "flush_volumes_matrix",
            "flush_multiplier",
            "nozzle_volume_type",
            "nozzle_diameter_override",
            "wipe_tower_x",
            "curr_bed_type",
        ] {
            let kinds = [Kind::Process, Kind::Filament, Kind::Machine];
            assert!(kinds.into_iter().all(|kind| !holds(kind, key)), "{key}");
        }
        assert_eq!(preset_options(Kind::MachineModel).count(), 0);
    }
}
