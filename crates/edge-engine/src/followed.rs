//! What the engine does with a set of settings, answered before anything
//! is sliced with them: which of them it reads, what it says it does not
//! do of what they ask, and whether it would refuse them.
//!
//! Nothing here is a list of settings. The answer is found by doing the
//! work: a small block is sliced with the settings and written out as
//! G-code, as any model would be, while every setting asked for by name
//! is noted ([`edge_config::Reads`]). A setting no stage asked for
//! changes nothing in a print, whatever it is set to; one that was asked
//! for is followed, as far as the notes the stages themselves give say.

use std::collections::BTreeSet;

use edge_3mf::Body;
use edge_config::{Reads, Settings};
use edge_mesh::{Mesh, primitives};

use crate::{Chosen, Failure, Loaded, Overrides, Unwatched};

/// The engine's own account of a set of settings.
#[derive(Clone, Debug, Default)]
pub struct Followed {
    /// Every setting a slice with these asked for by name, set or not.
    pub read: BTreeSet<String>,
    /// What the settings ask for that is not done, each with what is done
    /// instead: the notes a slice gives ([`crate::Sliced::notes`]). Each
    /// starts with the name of the setting it is about.
    pub notes: Vec<String>,
    /// Why a slice with these settings stops, when it does: a value the
    /// engine refuses. What was read up to there is still in `read`.
    pub refused: Option<String>,
}

impl Followed {
    /// The notes about one setting: those that start with its name.
    pub fn notes_on<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> {
        self.notes.iter().map(String::as_str).filter(move |note| {
            note.strip_prefix(key)
                .is_some_and(|rest| rest.starts_with([' ', ':']))
        })
    }
}

/// The block that is sliced to find out: 12 mm square and 2.4 mm high, in
/// one filament (`filament`, from 1). Large enough for walls, fill, a top
/// and a bottom, small enough to take a few milliseconds.
pub(crate) fn block(project: Option<&Settings>, filament: usize) -> Loaded {
    let (min, max) = ([0.0; 3], [12.0, 12.0, 2.4]);
    Loaded {
        pictures: Default::default(),
        bodies: vec![Body {
            solid: Mesh::from_triangle_soup(primitives::cuboid(min, max)),
            negative: None,
            filament,
            // So that the plate's filaments for features are read.
            given: false,
            of_object: None,
            part: None,
            object: None,
            cut: None,
            negative_cut: None,
        }],
        painted: Vec::new(),
        fuzzy_painted: Vec::new(),
        settings: project.cloned(),
        unread: Vec::new(),
        custom_gcode: None,
        own: Vec::new(),
        objects: Vec::new(),
        middles: Vec::new(),
        turns: Vec::new(),
        labels: Vec::new(),
        negatives: Vec::new(),
        brim_ears: Vec::new(),
        parts: Vec::new(),
        plate: 0,
        first_layer_sequence: Vec::new(),
        plate_name: String::new(),
        plate_settings: Default::default(),
        bounds: (min, max),
        placed: false,
        lone: false,
        on_bed: false,
    }
}

/// Makes the block as much taller as a resin rim and the whole top shell it
/// needs under it (`crate::resin_rim`): that the block is too low for them
/// says nothing of a model.
pub(crate) fn make_room_for_a_rim(job: &mut crate::Job) -> Result<(), Failure> {
    let rim = crate::resin_rim::asked(&job.settings)?;
    if rim == 0 {
        return Ok(());
    }
    let shell = (job.settings.integer("top_shell_layers")?).map_or(0, |layers| layers.max(0));
    let layers = rim as f64 + shell as f64;
    let thickness = job.settings.float("top_shell_thickness")?.unwrap_or(0.0);
    let more = (layers * job.layer_height.0 + thickness.max(0.0)).min(100.0) as f32;
    let (min, mut max) = job.loaded.bounds;
    max[2] += more;
    job.loaded.bounds = (min, max);
    for body in &mut job.loaded.bodies {
        body.solid = Mesh::from_triangle_soup(primitives::cuboid(min, max));
    }
    Ok(())
}

/// What the engine does with the settings a model would be sliced with:
/// the presets chosen, what is set over them, and a project's own
/// settings under both, exactly as [`crate::prepare`] takes them.
pub fn followed(chosen: &Chosen, overrides: &Overrides, project: Option<&Settings>) -> Followed {
    followed_in(chosen, overrides, project, 1)
}

/// [`followed`], with the block printed in filament `filament` (from 1):
/// what is set for that filament alone is then what the slice uses, and
/// a value of it the engine refuses is found.
pub fn followed_in(
    chosen: &Chosen,
    overrides: &Overrides,
    project: Option<&Settings>,
    filament: usize,
) -> Followed {
    let reads = Reads::default();
    let mut notes = Vec::new();
    let sliced = (|| -> Result<(), Failure> {
        let block = block(project, filament.max(1));
        let mut job = crate::prepare_noted(block, chosen, overrides, &reads)?;
        // The block is put in the middle of the bed, as a bare model is:
        // a project's settings say nothing of where this one would be.
        job.is_project = false;
        job.trial = true;
        make_room_for_a_rim(&mut job)?;
        let sliced = crate::slice(job, &Unwatched)?;
        notes = sliced.gaps();
        sliced.gcode("")?;
        Ok(())
    })();
    Followed {
        read: reads.keys(),
        notes,
        refused: sliced.err().map(|error| error.to_string()),
    }
}

/// The settings a model would be sliced with, complete: a project's own
/// under the presets chosen, under what is set over them, with the
/// reference's defaults for whatever a printer's profile leaves unsaid.
/// What [`crate::prepare`] settles, without a model, and with the nozzle
/// sizes set in the project left beside the printer's
/// ([`Overrides::as_set`]).
pub fn settled(
    chosen: &Chosen,
    overrides: &Overrides,
    project: Option<&Settings>,
) -> Result<Settings, Failure> {
    let overrides = Overrides {
        as_set: true,
        ..overrides.clone()
    };
    crate::prepare(block(project, 1), chosen, &overrides).map(|job| job.settings)
}

/// Settled settings ([`settled`]) with the flows a slice of them declares
/// for its process, so that `edge_config::variants::process_entry` says
/// which value each filament prints with, and a saved project the same when
/// it is sliced as it is.
pub fn with_flows(settled: &Settings, chosen: &Chosen, overrides: &Overrides) -> Settings {
    let mut settings = settled.clone();
    if crate::nozzle_set::declares_flows(chosen, overrides, settled) {
        crate::nozzle_set::declare_flows(&mut settings);
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A printer's settings in a few lines: what makes `prepare` fill in
    /// the reference's defaults, and a bed to stand the block on.
    fn printer() -> Settings {
        Settings::from_json(
            r#"{"machine_start_gcode": "G28", "printable_area": ["0x0", "200x0", "200x200", "0x200"],
                "nozzle_diameter": ["0.4"], "printable_height": "200"}"#,
        )
        .unwrap()
    }

    fn asked(process: &str) -> Followed {
        let chosen = Chosen {
            machine: Some(("printer".into(), printer())),
            process: Some(("process".into(), Settings::from_json(process).unwrap())),
            filaments: Vec::new(),
        };
        followed(&chosen, &Overrides::default(), None)
    }

    #[test]
    fn the_printers_a_process_suits_are_the_chosen_process_presets() {
        let process = r#"{"compatible_printers": ["Bambu Lab A1 mini 0.4 nozzle"]}"#;
        let chosen = Chosen {
            machine: Some(("printer".into(), printer())),
            process: Some(("process".into(), Settings::from_json(process).unwrap())),
            filaments: Vec::new(),
        };
        let file =
            Settings::from_json(r#"{"print_compatible_printers": ["Snapmaker U1 (0.4 nozzle)"]}"#)
                .unwrap();
        let settings = settled(&chosen, &Overrides::default(), Some(&file)).unwrap();
        assert_eq!(
            settings.texts("print_compatible_printers"),
            Some(&["Bambu Lab A1 mini 0.4 nozzle".to_owned()][..])
        );
        // A process preset that names none: none (the file's is not kept).
        let chosen = Chosen {
            process: Some(("process".into(), Settings::default())),
            ..chosen
        };
        let settings = settled(&chosen, &Overrides::default(), Some(&file)).unwrap();
        assert_eq!(settings.texts("print_compatible_printers"), Some(&[][..]));
        // No process preset chosen: the project's own, as it was.
        let chosen = Chosen {
            process: None,
            ..chosen
        };
        let settings = settled(&chosen, &Overrides::default(), Some(&file)).unwrap();
        assert_eq!(
            settings.texts("print_compatible_printers"),
            Some(&["Snapmaker U1 (0.4 nozzle)".to_owned()][..])
        );
    }

    #[test]
    fn what_a_slice_reads_is_told_from_what_it_never_asks_for() {
        let plain = asked("{}");
        assert_eq!(plain.refused, None);
        // Read by the stages that follow them, wherever they are.
        for key in [
            "layer_height",
            "wall_loops",
            "wall_generator",
            "seam_slope_type",
            "enable_arc_fitting",
            "top_shell_layers",
            "sparse_infill_density",
            "enable_support",
            "brim_type",
        ] {
            assert!(plain.read.contains(key), "{key} was not read");
        }
        // Known to the reference, written into the file's list of
        // settings with every other, and asked for by nothing.
        for key in ["hollow_interior", "timelapse_type"] {
            assert!(!plain.read.contains(key), "{key} was read");
        }
        // Nothing the block's settings ask for is left undone.
        assert!(
            plain.notes.iter().all(|note| !note.starts_with("zaa")),
            "{:?}",
            plain.notes
        );
    }

    #[test]
    fn a_photo_tower_that_is_not_printed_is_said() {
        // For the photos of a part in one filament a tower is laid on every
        // layer, but not where the printer has no G-code to take one. A raft
        // is laid, with supports or not.
        let asked_for = asked(
            r#"{"raft_layers": "3", "enable_support": "0",
                "timelapse_type": "1", "enable_prime_tower": "1"}"#,
        );
        assert_eq!(asked_for.refused, None);
        let said = |key| asked_for.notes_on(key).collect::<Vec<_>>();
        assert!(said("raft_layers").is_empty());
        assert_eq!(
            said("timelapse_type"),
            [
                "timelapse_type \"1\": no prime tower is printed for the photos of a print in one \
                 filament in vase mode, or by a printer without time_lapse_gcode"
            ]
        );
        let taken = asked(
            r#"{"time_lapse_gcode": "TIMELAPSE_TAKE_FRAME", "timelapse_type": "1",
                "enable_prime_tower": "1"}"#,
        );
        assert_eq!(taken.notes_on("timelapse_type").count(), 0);
        // Bambu's stands, and there is nothing to say.
        let bambus = asked(
            r#"{"raft_layers": "3", "wipe_tower_type": "type1",
                "timelapse_type": "1", "enable_prime_tower": "1"}"#,
        );
        assert_eq!(bambus.refused, None);
        assert_eq!(bambus.notes_on("timelapse_type").count(), 0);
        // Without a prime tower the reference lays none for the photos
        // either.
        let other = asked(
            r#"{"raft_layers": "3", "enable_support": "1",
                "timelapse_type": "1", "enable_prime_tower": "0"}"#,
        );
        assert_eq!(other.notes_on("raft_layers").count(), 0);
        assert_eq!(other.notes_on("timelapse_type").count(), 0);
    }

    #[test]
    fn a_setting_read_and_not_followed_has_its_note() {
        // Z contouring is followed, but not in vase mode, as in the
        // reference.
        let contoured = asked(r#"{"zaa_enabled": "1", "spiral_mode": "1"}"#);
        assert_eq!(contoured.refused, None);
        let said: Vec<&str> = contoured.notes_on("zaa_enabled").collect();
        assert_eq!(
            said,
            [
                "zaa_enabled \"1\": not with spiral_mode, as in the reference: top surfaces are laid flat"
            ]
        );
        let plain = asked(r#"{"zaa_enabled": "1"}"#);
        assert_eq!(plain.notes_on("zaa_enabled").count(), 0);
        assert!(plain.read.contains("zaa_min_z"));
        // Vase mode itself is followed: nothing is said of it.
        assert_eq!(contoured.notes_on("spiral_mode").count(), 0);
        // A note about another setting whose name starts the same way is
        // not this one's.
        assert_eq!(contoured.notes_on("zaa").count(), 0);
        assert_eq!(contoured.notes_on("layer_height").count(), 0);
    }

    #[test]
    fn a_value_the_engine_refuses_is_said_with_what_was_read() {
        let thin = asked(r#"{"elefant_foot_layers_density": "20%"}"#);
        let refused = thin.refused.expect("20% is outside 50% to 100%");
        assert!(refused.contains("elefant_foot_layers_density"), "{refused}");
        assert!(thin.read.contains("layer_height"));
    }

    #[test]
    fn what_is_set_by_hand_comes_over_the_preset_and_is_read() {
        let chosen = Chosen {
            machine: Some(("printer".into(), printer())),
            process: Some((
                "process".into(),
                Settings::from_json(r#"{"layer_height": "0.2", "wall_loops": "2"}"#).unwrap(),
            )),
            filaments: Vec::new(),
        };
        let overrides = Overrides {
            settings: Settings::from_json(r#"{"layer_height": "0.3", "wall_loops": "4"}"#).unwrap(),
            ..Overrides::default()
        };
        let job = crate::prepare(block(None, 1), &chosen, &overrides).unwrap();
        assert_eq!(job.layer_height, (0.3, "set by hand"));
        assert_eq!(job.settings.text("layer_height"), Some("0.3"));
        assert_eq!(job.settings.text("wall_loops"), Some("4"));
        // A height given outright still comes first.
        let outright = Overrides {
            layer_height: Some(0.1),
            ..overrides.clone()
        };
        let job = crate::prepare(block(None, 1), &chosen, &outright).unwrap();
        assert_eq!(job.layer_height, (0.1, "command line"));
        let answer = followed(&chosen, &overrides, None);
        assert_eq!(answer.refused, None);
        assert!(answer.read.contains("wall_loops"));
    }
}
