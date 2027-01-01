use edge_config::mixed::{DEFINITIONS, Mixed};
use edge_config::variants::{self, Flow};
use edge_config::{Kind, Reads, Settings, Value};

use crate::missing_filaments::Has;
use crate::nozzle_set::NozzleFlows;
use crate::{Failure, Loaded};

/// The presets to slice with, each by the name it goes by and with
/// everything it inherits.
#[derive(Clone, Debug, Default)]
pub struct Chosen {
    pub machine: Option<(String, Settings)>,
    pub process: Option<(String, Settings)>,
    /// A preset for filament 1, filament 2 and so on. One alone serves
    /// every filament; a filament past the last named takes the last.
    pub filaments: Vec<(String, Settings)>,
}

impl Chosen {
    /// The bed of the printer a project is sliced for: the one set by
    /// hand, else the printer preset's, else the project's own.
    pub(crate) fn bed(
        &self,
        overrides: &Overrides,
        project: Option<&Settings>,
    ) -> Option<crate::Bed> {
        [Some(&overrides.settings)]
            .into_iter()
            .chain([self.machine.as_ref().map(|(_, preset)| preset), project])
            .flatten()
            .find_map(crate::Bed::in_settings)
    }
}

/// What the person slicing sets over the presets and the project.
#[derive(Clone, Debug, Default)]
pub struct Overrides {
    /// Layer height in mm.
    pub layer_height: Option<f64>,
    /// First layer height in mm.
    pub first_layer_height: Option<f64>,
    /// `slice_closing_radius` in mm; 0 turns it off.
    pub closing_radius: Option<f64>,
    /// Number of walls.
    pub wall_loops: Option<usize>,
    /// Which build plate is on the printer, e.g. "Textured PEI Plate".
    pub bed_type: Option<String>,
    /// Any other setting, by its name and in the text a profile gives it
    /// in: these replace what the presets and the project say. A height
    /// or a radius given above comes before one given here.
    pub settings: Settings,
    /// What is set for one filament alone: `filaments[n]` holds filament
    /// n + 1's own values, each the one entry of a setting that has a
    /// value for every filament (`nozzle_temperature`, `fan_max_speed`).
    /// Only that entry changes; every other filament keeps what it had.
    pub filaments: Vec<Settings>,
    /// What is set for one extruder alone, likewise: `extruders[n]` holds
    /// extruder n + 1's own entry of the printer's lists with a value for
    /// each extruder (`retraction_length`, `nozzle_diameter`).
    pub extruders: Vec<Settings>,
    /// What is changed of single nozzles' processes, over the project's own
    /// changes (`nozzle_process_edits`).
    pub nozzle_edits: crate::NozzleEdits,
    /// The calibration the project was made for, which the slice changes
    /// from layer to layer ([`crate::calib`]); none for any other print.
    pub calibration: Option<crate::calib::CalibParams>,
    /// What the user accepted of curved tops on a head no curved print has
    /// checked, and whether a developer's overrides act.
    pub curved_tops: crate::tops::limits::Accepted,
    /// Where the vendor profiles are (the reference's `resources/profiles`):
    /// on a printer with nozzles of two sizes each nozzle prints with a
    /// process of its own size, picked from them (`crate::nozzle_process`).
    pub profiles: Option<std::path::PathBuf>,
    /// The person's own processes that are named for a nozzle
    /// (`nozzle_process_presets`), whole, by their names.
    pub own_processes: Vec<(String, Settings)>,
    /// The settings as the project and the presets hold them, not as they
    /// are sliced with: the project's nozzle sizes stay beside the
    /// printer's, and no nozzle gets a process of its own
    /// ([`crate::settled`], for what is saved or shown).
    pub as_set: bool,
}

/// A slicing setting's value and where it came from.
pub type Sourced = (f64, &'static str);

/// How the build plate was settled when none was named.
#[derive(Clone, Debug, PartialEq)]
pub enum BedType {
    /// Named by the person, or by the project, or no printer to need one.
    Settled,
    /// The printer's own default plate, by this name.
    PrinterDefault(String),
    /// The reference's default, Cool Plate.
    Assumed,
}

/// Everything a slice needs, settled.
pub struct Job {
    pub loaded: Loaded,
    /// Whether the model came with settings of its own.
    pub is_project: bool,
    /// Whether it stands where it was put by hand ([`Loaded::placed`]).
    pub placed: bool,
    /// The project's settings under the presets', completed with the
    /// reference's defaults when there is a printer profile.
    pub settings: Settings,
    pub layer_height: Sourced,
    pub first_layer_height: Sourced,
    pub closing_radius: Sourced,
    pub wall_loops: Option<usize>,
    pub bed_type: BedType,
    /// Things settled here that the person should know of, as sentences.
    pub remarks: Vec<String>,
    /// [`Overrides::calibration`].
    pub calibration: Option<crate::calib::CalibParams>,
    /// [`Overrides::curved_tops`].
    pub(crate) curved_tops: crate::tops::limits::Accepted,
    /// Where filaments are put on other tools than their own ("Print on
    /// nozzle"), the tool of each of the project's filaments, both from 0:
    /// the job's filament numbers are then the tools' (`crate::tool_space`).
    pub tools: Option<Vec<usize>>,
    /// Where the grouping decides which filaments print at High Flow, the
    /// settings for that; `settings` are then Standard flow's.
    pub(crate) high_flow: Option<crate::by_flow::HighFlow>,
    /// Only to see what the settings do ([`crate::followed`]): what is
    /// refused for what stands on the plate, or for the nozzle or filament
    /// that prints it (`crate::refusal`), says nothing of them.
    pub(crate) trial: bool,
    /// Whether this slice only shares the filaments out over two nozzles
    /// that lay a part differently (`again`): the map comes of it, by object
    /// too (FilamentMapDecision.cpp `decide_filament_map`).
    pub(crate) sharing: bool,
    /// Where only the grouping settles which nozzle each filament, and so
    /// with which process, prints: what the job is made from again once it
    /// has ([`Again`]). `settings` are then the plate's process for all.
    pub(crate) again: Option<Box<Again>>,
    /// To go no further than the supports, and there make this of them a
    /// solid ([`crate::Model::bake`]).
    pub(crate) bake: Option<edge_support::Bake>,
}

/// What a job was made from, to make it anew with its filaments' nozzles
/// known ([`Again::on_nozzles`]).
pub(crate) struct Again {
    loaded: Loaded,
    chosen: Chosen,
    overrides: Overrides,
}

impl Again {
    /// The job with each filament put on its nozzle of `map` (extruders
    /// from 1), as if by hand, and the way of grouping the project asks for,
    /// which its file goes on saying.
    pub(crate) fn on_nozzles(self, map: &[u32]) -> Result<(Job, String), Failure> {
        let Self {
            mut loaded,
            chosen,
            overrides,
        } = self;
        let mode = ([&loaded.plate_settings, &overrides.settings].into_iter())
            .chain(&loaded.settings)
            .find_map(|settings| settings.text("filament_map_mode"))
            .unwrap_or("Auto For Flush")
            .to_owned();
        // A plate's own settings lie over all others.
        let own = &mut loaded.plate_settings;
        own.insert("filament_map_mode", Value::One("Manual".into()));
        own.insert(
            "filament_map",
            Value::Many(map.iter().map(u32::to_string).collect()),
        );
        Ok((prepare_once(loaded, &chosen, &overrides)?, mode))
    }
}

/// Each filament's flow (`filament_volume_type`): as set by hand, else on
/// one of Bambu's printers its nozzle's ([`project_flows`]), else as the
/// project has it, else standard for all. A filament past the list's end
/// prints at standard flow, as in the reference (PrintConfig.cpp
/// `get_config_idx`).
fn flows(
    overrides: &Overrides,
    project: Option<&Settings>,
    of_nozzles: Option<&Vec<Flow>>,
) -> Result<Vec<Flow>, Failure> {
    if let Some(flows) = of_nozzles {
        return Ok(flows.clone());
    }
    let given = [Some(&overrides.settings), project]
        .into_iter()
        .flatten()
        .find_map(|settings| settings.texts("filament_volume_type"));
    Ok(match given {
        Some(texts) => Flow::list(texts)?,
        None => Vec::new(),
    })
}

/// The flows of the nozzles an opened project has fitted, or of those set
/// over it, for each of `filaments` filaments
/// ([`crate::nozzle_set::nozzle_flows`]); none where the filaments' flows are
/// set by hand, and where the printer chosen over the project's is another
/// model, whose nozzles the project does not know (PresetBundle.cpp
/// `follow_nozzle_overrides`).
fn project_flows(
    chosen: &Chosen,
    overrides: &Overrides,
    project: Option<&Settings>,
    plate: &Settings,
    filaments: usize,
) -> Option<NozzleFlows> {
    let fitted = ["nozzle_volume_type", "extruder_rack_nozzle_override"]
        .iter()
        .any(|key| overrides.settings.get(key).is_some());
    if project.is_none() && !fitted {
        return None;
    }
    if overrides.settings.get("filament_volume_type").is_some() {
        return None;
    }
    let machine = chosen.machine.as_ref().map(|(_, machine)| machine);
    let model = |settings: &Settings| settings.text("printer_model").map(str::to_owned);
    let other = (machine.zip(project)).is_some_and(|(machine, own)| model(machine) != model(own));
    if other && !fitted {
        return None;
    }
    let texts = |key: &str| {
        // A plate grouped by hand has a map of its own, over everything.
        ([
            Some(plate),
            Some(&overrides.settings),
            machine,
            project.filter(|_| !other),
        ]
        .into_iter())
        .flatten()
        .find_map(|settings| settings.texts(key))
        .unwrap_or_default()
    };
    crate::nozzle_set::nozzle_flows(texts, filaments)
}

/// Sets entry `index` of a setting with a value for each filament or
/// extruder. A list too short to have that entry is first made long
/// enough with its first value, which is what a filament past its end reads
/// ([`edge_gcode::PrintSettings::for_filament`]), and so is one shorter than
/// `count`, which is how many there are: no other entry reads anything new.
/// Nothing here is noted as read: the list is not asked for,
/// only set.
pub(crate) fn set_entry(
    settings: &mut Settings,
    key: &str,
    index: usize,
    count: usize,
    value: &Value,
) {
    let own = match value {
        Value::One(text) => text.clone(),
        Value::Many(texts) => texts.first().cloned().unwrap_or_default(),
    };
    let mut list = match settings.remove(key) {
        Some(Value::Many(list)) => list,
        Some(Value::One(text)) => vec![text],
        None => match edge_config::reference_defaults().texts(key) {
            Some(list) => list.to_vec(),
            None => Vec::new(),
        },
    };
    if list.is_empty() {
        list.push(own.clone());
    }
    while list.len() < count.max(index + 1) {
        let first = list.first().cloned().unwrap_or_default();
        list.push(first);
    }
    list[index] = own;
    settings.insert(key, Value::Many(list));
}

/// Layer height, first layer height and closing radius, each from the first
/// of: the person, the process preset or without one the project's settings,
/// default.
fn slice_settings(
    overrides: &Overrides,
    preset: Option<&Settings>,
    project: Option<&Settings>,
) -> Result<[Sourced; 3], Failure> {
    let pick = |flag: Option<f64>, key: &str| -> Result<Option<Sourced>, Failure> {
        if let Some(value) = flag {
            return Ok(Some((value, "command line")));
        }
        for (settings, source) in [
            (Some(&overrides.settings), "set by hand"),
            (preset, "process preset"),
            (project.filter(|_| preset.is_none()), "project settings"),
        ] {
            if let Some(value) = settings
                .map(|settings| settings.float(key))
                .transpose()?
                .flatten()
            {
                return Ok(Some((value, source)));
            }
        }
        Ok(None)
    };
    let layer = pick(overrides.layer_height, "layer_height")?.unwrap_or((0.2, "default"));
    let first = pick(overrides.first_layer_height, "initial_layer_print_height")?
        .unwrap_or((layer.0, "layer height"));
    // 0.049 is the reference's default for slice_closing_radius.
    let closing =
        pick(overrides.closing_radius, "slice_closing_radius")?.unwrap_or((0.049, "default"));
    if !(layer.0 > 0.0 && first.0 > 0.0) {
        return Err("layer heights must be positive".into());
    }
    if closing.0.is_nan() || closing.0 < 0.0 {
        return Err("closing radius cannot be negative".into());
    }
    Ok([layer, first, closing])
}

/// The project's own settings that come over the presets.
const FLUSH_KEYS: [&str; 3] = [
    "flush_volumes_matrix",
    "flush_volumes_vector",
    "flush_multiplier",
];

/// The project's mixed filaments, where any has a number: those set for the
/// job, or the project's own.
fn mixed_of(project: Option<&Settings>, overrides: &Overrides) -> Option<Mixed> {
    let project = project?;
    let text = (overrides.settings.text(DEFINITIONS)).or_else(|| project.text(DEFINITIONS))?;
    let mixed = Mixed::parse(text, crate::missing_filaments::project_loads(project)?);
    (!mixed.is_empty()).then_some(mixed)
}

/// What each preset inherits, as the reference names it in a project
/// (PresetBundle.cpp `full_fff_config`): the process, each filament, the
/// printer; "" for a vendor's own. None where no preset is chosen, or
/// where neither a preset nor the project says anything.
fn inherits_group(settings: &Settings, chosen: &Chosen, described: usize) -> Option<Vec<String>> {
    if chosen.process.is_none() && chosen.machine.is_none() && chosen.filaments.is_empty() {
        return None;
    }
    let of = |(_, preset): &(String, Settings)| -> String {
        // Only a vendor's preset says that it can be chosen.
        if preset.text("instantiation").is_some() || preset.text("from") == Some("system") {
            return String::new();
        }
        preset.text("inherits").unwrap_or_default().to_owned()
    };
    let held = settings.texts("inherits_group").unwrap_or_default();
    let kept = |at: usize| held.get(at).cloned().unwrap_or_default();
    let filaments = if chosen.filaments.is_empty() {
        crate::regions::filaments_in(settings)
    } else {
        described
    };
    let mut group = vec![chosen.process.as_ref().map_or_else(|| kept(0), of)];
    for filament in 0..filaments {
        let named = (chosen.filaments.get(filament)).or(chosen.filaments.last());
        group.push(match named {
            Some(preset) => of(preset),
            // The last entry is the printer's.
            None if filament + 2 < held.len() => kept(filament + 1),
            None => String::new(),
        });
    }
    group.push(match &chosen.machine {
        Some(preset) => of(preset),
        None if held.len() > 1 => kept(held.len() - 1),
        None => String::new(),
    });
    (!held.is_empty() || group.iter().any(|parent| !parent.is_empty())).then_some(group)
}

/// Settles what a model is sliced with: the project's own settings, then
/// the presets chosen over them, then what the person set.
///
/// Where the grouping alone settles which nozzle a filament prints from and
/// the nozzles have processes of their own, the job shares the filaments out
/// first and is made again then (`crate::slice`).
pub fn prepare(loaded: Loaded, chosen: &Chosen, overrides: &Overrides) -> Result<Job, Failure> {
    let nozzles = |settings: &Settings| {
        (settings.unnoted("nozzle_diameter"))
            .is_some_and(|value| matches!(value, Value::Many(sizes) if sizes.len() == 2))
    };
    let several = !overrides.as_set
        && (chosen.machine.iter().map(|(_, preset)| preset))
            .chain([&overrides.settings])
            .chain(&loaded.settings)
            .any(nozzles);
    let kept = several.then(|| loaded.clone());
    let mut job = prepare_once(loaded, chosen, overrides)?;
    if crate::nozzle_process::take_unsettled(&mut job.settings) {
        let loaded = kept.ok_or("which nozzle each filament prints from cannot be settled")?;
        job.again = Some(Box::new(Again {
            loaded,
            chosen: chosen.clone(),
            overrides: overrides.clone(),
        }));
    }
    Ok(job)
}

/// [`prepare`], once.
fn prepare_once(
    mut loaded: Loaded,
    chosen: &Chosen,
    overrides: &Overrides,
) -> Result<Job, Failure> {
    // As they are where they are wanted to save or to show.
    if overrides.as_set {
        return prepare_named(loaded, chosen, overrides);
    }
    let (settled, mut notes) = crate::unknown_names::settle(&mut loaded, chosen, overrides);
    let (chosen, overrides) = match &settled {
        Some((chosen, overrides)) => (chosen, overrides),
        None => (chosen, overrides),
    };
    let mut job = prepare_named(loaded, chosen, overrides)?;
    notes.append(&mut job.remarks);
    job.remarks = notes;
    Ok(job)
}

/// [`prepare_once`], with every choice by a name that is known.
fn prepare_named(loaded: Loaded, chosen: &Chosen, overrides: &Overrides) -> Result<Job, Failure> {
    // The plate's process made for another nozzle size than the project
    // has: one for its size, chosen as the reference's window does.
    let replaced = match overrides.as_set {
        true => None,
        false => crate::nozzle_process::replaced(loaded.settings.as_ref(), chosen, overrides)?,
    };
    let (chosen, replaced) = match &replaced {
        Some((chosen, note)) => (chosen, Some(note.as_str())),
        None => (chosen, None),
    };
    let most =
        mixed_of(loaded.settings.as_ref(), overrides).map_or(usize::MAX, |mixed| mixed.loaded());
    let described = (loaded.bodies.iter().map(|body| body.filament.min(most)))
        .chain([chosen.filaments.len()])
        .chain(loaded.settings.as_ref().map(edge_config::filaments::count))
        .max()
        .unwrap_or(1);
    let of_nozzles = project_flows(
        chosen,
        overrides,
        loaded.settings.as_ref(),
        &loaded.plate_settings,
        described,
    );
    let all = |flow: Flow| Some(vec![flow; described]);
    match of_nozzles {
        None => prepare_at(loaded, chosen, overrides, None, replaced),
        Some(NozzleFlows::Known(flows)) => {
            prepare_at(loaded, chosen, overrides, Some(flows), replaced)
        }
        // As they are where they are wanted to save or to show.
        Some(NozzleFlows::SharedOut) if overrides.as_set => {
            prepare_at(loaded, chosen, overrides, None, replaced)
        }
        // Which nozzle a filament prints from is worked out from the sliced
        // layers: the settings are made for both flows, and those of the
        // nozzle it lands on are taken then (`crate::by_flow`).
        Some(NozzleFlows::SharedOut) => {
            let (project, own) = (loaded.settings.clone(), loaded.own.clone());
            let job = prepare_at(loaded, chosen, overrides, all(Flow::Standard), replaced)?;
            let again = Loaded {
                settings: project,
                own,
                ..job.loaded
            };
            let high = prepare_at(again, chosen, overrides, all(Flow::HighFlow), replaced)?;
            let landed = crate::by_flow::HighFlow::new(
                (&high.settings, high.remarks),
                (&job.settings, &job.remarks),
            );
            Ok(Job {
                loaded: high.loaded,
                high_flow: Some(landed),
                ..job
            })
        }
    }
}

/// [`prepare`], for filaments that print at the flows of their nozzles where
/// `of_nozzles` says those; `replaced` is what there is to say of a process
/// put in the plate's place.
fn prepare_at(
    mut loaded: Loaded,
    chosen: &Chosen,
    overrides: &Overrides,
    of_nozzles: Option<Vec<Flow>>,
    replaced: Option<&str>,
) -> Result<Job, Failure> {
    let mut project_settings = loaded.settings.take();
    let flows = flows(overrides, project_settings.as_ref(), of_nozzles.as_ref())?;
    // A project saved by the reference's application may hold its
    // filaments' flow variants side by side, and one of Bambu Studio's its
    // filaments' values for each kind of nozzle; one entry per filament
    // here. The latter's go by the nozzles fitted, or as set by hand, and
    // not by a `filament_volume_type` in the file, as in the reference's
    // window: Standard where neither says High Flow.
    let mut filled = Vec::new();
    if let Some(project) = &mut project_settings {
        // What it is too old to say, as its presets have it.
        if let Some(profiles) = overrides.profiles.as_deref().filter(|_| !loaded.lone) {
            let (printer, process) = (chosen.machine.is_none(), chosen.process.is_none());
            filled = crate::project_fill::fill(project, profiles, printer, process);
        }
        variants::unpack_flow_variants(project, &flows);
        let said = overrides.settings.get("filament_volume_type").is_some();
        let own: &[Flow] = if of_nozzles.is_some() || said {
            &flows
        } else {
            &[]
        };
        variants::unpack_nozzle_variants(project, own);
        crate::paint::migrate_legacy_depth(project);
        // Not over a process preset named for it, which has the surfaces'
        // filaments as its own.
        crate::features::keep_legacy(project, chosen.process.is_some(), &mut loaded.own);
    }
    // A bare model may hold its filaments' colours, and is no project yet.
    let is_project = project_settings.is_some() && !loaded.lone;
    let placed = loaded.placed;
    let [layer_height, first_layer_height, closing_radius] = slice_settings(
        overrides,
        chosen.process.as_ref().map(|(_, settings)| settings),
        project_settings.as_ref(),
    )?;
    // What is given a filament the project does not have prints in one it
    // has, before anything counts the filaments. A model that says nothing
    // of its filaments has as many as it prints in.
    let named = chosen.filaments.len();
    // The project's mixed filaments are numbered after its own ones.
    let mixed = mixed_of(project_settings.as_ref(), overrides);
    if let Some(mixed) = mixed.as_ref().filter(|mixed| named > mixed.loaded()) {
        return Err(format!(
            "the project's mixed filaments are numbered after the {} it loads, and {named} \
             filament presets were named: name no more than it has, or remove the mixed \
             filaments; no G-code was written",
            mixed.loaded()
        )
        .into());
    }
    let has = match (&mixed, &project_settings) {
        (Some(mixed), _) => Some(Has::of(mixed.loaded(), mixed)),
        (None, Some(project)) => {
            crate::missing_filaments::project_loads(project).map(|own| Has::from(own.max(named)))
        }
        _ => None,
    };
    let missing = (has.as_ref()).map(|has| crate::missing_filaments::settle(&mut loaded, has));
    // The highest-numbered filament anything is printed in.
    let filaments = loaded
        .bodies
        .iter()
        .map(|body| body.filament)
        .max()
        .unwrap_or(1);
    // Every filament a mixed one can be made of is there with it.
    let filaments = mixed.as_ref().map_or(filaments, Mixed::loaded);
    let mut remarks: Vec<String> = replaced.into_iter().map(str::to_owned).collect();
    remarks.extend(filled);
    remarks.extend(missing.unwrap_or_default());
    remarks.extend(loaded.unread.iter().cloned());
    // As many filaments as the model prints in or presets were named for.
    let described = filaments.max(named);
    let filament = chosen.filaments.last().map(|(last, _)| {
        if named == 1 && filaments > 1 {
            remarks.push(format!(
                "the model prints in {filaments} filaments; the filament preset \"{last}\" is used for all of them"
            ));
        } else if named < filaments {
            remarks.push(format!(
                "the model prints in {filaments} filaments and {named} filament presets were chosen; \"{last}\" is used for the rest"
            ));
        }
        let presets: Vec<(&str, &Settings)> = (chosen.filaments.iter())
            .map(|(name, preset)| (name.as_str(), preset))
            .collect();
        let (settings, notes) = variants::for_filaments(&presets, described, &flows);
        remarks.extend(notes);
        settings
    });
    // What the project holds of its own beside the presets, as the
    // reference's `project_config`: the flushing volumes and their
    // multiplier, which its "Flushing volumes" dialog sets, come over the
    // presets (PresetBundle.cpp `full_fff_config`), where a printer's
    // profile gives a multiplier of its own.
    let own: Vec<(&str, Value)> = FLUSH_KEYS
        .iter()
        .filter_map(|key| {
            let held = project_settings.as_ref()?.get(key)?.clone();
            Some((*key, held))
        })
        .collect();
    let holds_its_own = loaded.lone && own.iter().any(|(key, _)| *key == "flush_multiplier");
    // A project that names its filaments' colours but holds no flushing
    // volumes: the reference's command line works them out from the
    // colours and takes the printer's multiplier (Snapmaker_Orca.cpp
    // l.3853, "compute the flush volume"), so what a change purges is what
    // that colour needs and not the 4 × 4 default of 280 mm³.
    let colours_only = project_settings
        .as_ref()
        .and_then(crate::flush::colours_without_matrix);
    let from_colours = colours_only.is_some();
    // Later sources replace earlier ones: project, then the presets named.
    let mut settings = project_settings.unwrap_or_default();
    // A preset in the reference holds every setting of its kind, a default
    // where its file names none (Preset.cpp, `edge_config::preset_options`),
    // so nothing of the project's shows through it: a U1's project moved to
    // a P1S would keep `ooze_prevention` on, which a Bambu printer is
    // refused with. The reference's command line lays the file's settings
    // over the project's instead (Snapmaker_Orca.cpp `update_full_config`);
    // its application is followed.
    for (kind, named) in [
        (Kind::Machine, chosen.machine.is_some()),
        (Kind::Filament, !chosen.filaments.is_empty()),
        (Kind::Process, chosen.process.is_some()),
    ] {
        if named {
            settings.without_preset(kind);
        }
    }
    for preset in [
        chosen.machine.as_ref().map(|(_, preset)| preset),
        filament.as_ref(),
        chosen.process.as_ref().map(|(_, preset)| preset),
    ]
    .into_iter()
    .flatten()
    {
        settings.overlay(preset);
    }
    for (key, held) in own {
        settings.insert(key, held);
    }
    if let Some(colours) = colours_only {
        let minimums = crate::flush::min_flush_volumes(&settings);
        let support: Vec<bool> = settings
            .texts("filament_is_support")
            .unwrap_or_default()
            .iter()
            .map(|on| on.trim() == "1")
            .collect();
        let matrix = crate::flush::calculated(&colours, &minimums, &support);
        settings.insert(
            "flush_volumes_matrix",
            Value::Many(matrix.iter().map(|volume| format!("{volume}")).collect()),
        );
    }
    // The printer's multiplier with those, and where there is no project
    // (Snapmaker_Orca.cpp l.4107); a project otherwise keeps its own, and
    // with no printer chosen either there is none to take. A lone model is
    // no project, but one it holds is what was set for it.
    if !holds_its_own && (from_colours || (!is_project && chosen.machine.is_some())) {
        let multiplier = crate::flush::printer_multiplier(&settings);
        settings.insert("flush_multiplier", Value::One(format!("{multiplier}")));
    }
    // Before what is set by hand: a sparse infill's filament chosen on the
    // process page leaves the solid infill in the one shown beside it, as
    // the reference's application, whose process is always complete, does.
    crate::features::solid_follows_sparse(&mut settings);
    // What was set by hand comes over all of them.
    settings.overlay(&overrides.settings);
    if !overrides.nozzle_edits.is_empty() {
        let mut edits = crate::NozzleEdits::of(&settings);
        edits.overlay(&overrides.nozzle_edits);
        settings.insert(crate::nozzle_edits::KEY, Value::Many(edits.stored()));
    }
    // The process's values go by each filament's flow too, where the
    // project says it and the presets came over the project's settings.
    if !flows.is_empty() && (of_nozzles.is_some() || settings.get("filament_volume_type").is_none())
    {
        settings.insert(
            "filament_volume_type",
            Value::Many(flows.iter().map(|flow| flow.name().to_owned()).collect()),
        );
    }
    let volumes = |key: &str| -> Vec<f64> {
        (settings
            .floats(key)
            .ok()
            .flatten()
            .unwrap_or_default()
            .into_iter())
        .map(|value| value.unwrap_or(0.0))
        .collect()
    };
    if crate::flush::out_of_place(
        &volumes("flush_volumes_matrix"),
        volumes("nozzle_diameter").len(),
    ) {
        remarks.push(
            "the project's flushing volumes flush a filament into itself, so they were saved out of place (a Bambu Studio project for two nozzles, opened in an earlier EdgeSlicer) and some changes may flush too little: recalculate the flushing volumes"
                .to_owned(),
        );
    }
    let filaments = crate::regions::filaments_in(&settings);
    if let Some(matrix) = crate::flush::filled_out(
        &volumes("flush_volumes_matrix"),
        &volumes("flush_volumes_vector"),
        volumes("nozzle_diameter").len(),
        filaments,
        crate::flush::by_colour(&settings),
    ) {
        remarks.push(format!(
            "the project's flushing volumes are not for all of its {filaments} filaments: the changes they leave out are worked out from the filaments' colours, and by each filament's own volumes (flush_volumes_vector, 140 mm³ out and in where it has none) where a colour is not known"
        ));
        settings.insert(
            "flush_volumes_matrix",
            Value::Many(matrix.iter().map(|volume| format!("{volume}")).collect()),
        );
    }
    // A printer laid out per extruder and nozzle variant: each extruder's
    // own variant's values.
    remarks.extend(variants::for_extruders(&mut settings));
    // The size each nozzle has in this project; as the project has it where
    // the settings are wanted to save or to show.
    if !overrides.as_set {
        remarks.extend(crate::nozzle_set::settle(&mut settings)?);
        if of_nozzles.is_some() || crate::nozzle_set::declares_flows(chosen, overrides, &settings) {
            crate::nozzle_set::declare_flows(&mut settings);
        }
    }
    // The presets are named in the file, as the reference names them, for
    // whoever reads it back.
    if let Some((name, process)) = &chosen.process {
        settings.insert("print_settings_id", Value::One(name.clone()));
        // The printers it suits are the process preset's own list, as the
        // reference's `full_fff_config` makes `print_compatible_printers`
        // (PresetBundle.cpp l.4456), not what the project's file had for
        // the presets it was saved with.
        let suits = process
            .texts("compatible_printers")
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        settings.insert("print_compatible_printers", Value::Many(suits));
    }
    if let Some((name, _)) = &chosen.machine {
        settings.insert("printer_settings_id", Value::One(name.clone()));
    }
    if let Some(last_chosen @ (last, _)) = chosen.filaments.last() {
        let names = (0..described)
            .map(|filament| {
                chosen
                    .filaments
                    .get(filament)
                    .map_or(last, |(name, _)| name)
            })
            .cloned()
            .collect();
        settings.insert("filament_settings_id", Value::Many(names));
        // Each filament preset's own id (its `filament_id`), as
        // `full_fff_config` makes `filament_ids` (PresetBundle.cpp l.4547):
        // what a Bambu printer's AMS is matched by (`tray_info_idx`).
        let ids = (0..described)
            .map(|filament| {
                let (_, preset) = chosen.filaments.get(filament).unwrap_or(last_chosen);
                preset.text("filament_id").unwrap_or_default().to_owned()
            })
            .collect();
        settings.insert("filament_ids", Value::Many(ids));
    }
    if let Some(group) = inherits_group(&settings, chosen, described) {
        settings.insert("inherits_group", Value::Many(group));
    }
    let mut bed_type = BedType::Settled;
    if let Some(bed) = &overrides.bed_type {
        settings.insert("curr_bed_type", Value::One(bed.clone()));
    } else if settings.get("curr_bed_type").is_none()
        && settings.get("machine_start_gcode").is_some()
    {
        // The printer's own default plate, which a profile gives by name
        // or by its number in the reference's list (PrintConfig.hpp
        // `BedType`); failing that, the reference's default.
        let plate = match settings.text("default_bed_type").map(str::trim) {
            Some("1") => Some("Cool Plate"),
            Some("2") => Some("Engineering Plate"),
            Some("3") => Some("High Temp Plate"),
            Some("4") => Some("Textured PEI Plate"),
            Some("5") => Some("Textured Cool Plate"),
            Some("6") => Some("Graphic Effect Plate"),
            Some("7") => Some("Supertack Plate"),
            Some(name) if name.ends_with("Plate") => Some(name),
            _ => None,
        }
        .map(str::to_owned);
        let plate = match plate {
            Some(plate) => {
                bed_type = BedType::PrinterDefault(plate.clone());
                plate
            }
            None => {
                bed_type = BedType::Assumed;
                "Cool Plate".into()
            }
        };
        settings.insert("curr_bed_type", Value::One(plate));
    }
    // What the plate sets for itself comes over everything else, as the
    // reference lays a plate's config over the whole one before it slices
    // (BackgroundSlicingProcess.cpp `apply`: `new_config.apply(*plate->config())`).
    if !loaded.plate_settings.is_empty() {
        if loaded.plate_settings.get("curr_bed_type").is_some() {
            bed_type = BedType::Settled;
        }
        settings.overlay(&loaded.plate_settings);
    }
    // Nozzles of two sizes: what each nozzle and filament prints with, from
    // a process of the nozzle's own size. Before the reference's defaults
    // fill the rest in, as the reference's command line fills its config
    // from the project's settings alone: a per-nozzle setting the project
    // does not hold is not laid out per nozzle.
    // A rack pin on an automatic filament map: the pinned filament on an
    // extruder that can take its pin before its walls are laid with that
    // pin's size (`crate::rack::settle_automatic`, rule P).
    crate::rack::settle_automatic(&mut settings);
    if !overrides.as_set {
        remarks.extend(crate::nozzle_process::fill(
            &mut settings,
            overrides.profiles.as_deref(),
            &overrides.own_processes,
        )?);
    }
    // What a printer's profile leaves unsaid is as the reference has it
    // by default, so a model sliced with named presets comes out as the
    // same model in a project would.
    if settings.get("machine_start_gcode").is_some() {
        // Before the table, which has one filament's colour.
        edge_config::filaments::fill_colours(&mut settings);
        let mut complete = edge_config::reference_defaults().clone();
        complete.overlay(&settings);
        settings = complete;
    }
    // One filament's or one extruder's own value, over whatever the list
    // came to.
    let nozzles = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
    let filaments = crate::grouping::filament_count(&settings);
    for (own, count) in [
        (&overrides.extruders, nozzles),
        (&overrides.filaments, filaments),
    ] {
        for (index, values) in own.iter().enumerate() {
            for (key, value) in values.iter() {
                set_entry(&mut settings, key, index, count, value);
            }
        }
    }
    if let Some(has) = &has {
        remarks.extend(crate::missing_filaments::said(&settings, &loaded, has));
        // Not where the settings are wanted to save or to show.
        if !overrides.as_set {
            crate::missing_filaments::settle_plate(&mut settings, has);
        }
    }
    // Vase mode forces its settings over everything, what was set by
    // hand too, as the reference's command line normalizes the config
    // after taking its options (`crate::spiral`).
    crate::spiral::normalize(&mut settings)?;
    // What a filament prints with on the nozzle it prints from, over what
    // it was set to by hand too, as in the reference (`Print::apply`).
    if !overrides.as_set {
        remarks.extend(crate::nozzle_values::of_filaments(&mut settings));
    }
    let wall_loops = overrides
        .wall_loops
        .filter(|_| !matches!(crate::spiral::on(&settings), Ok(true)));
    // Last, with every setting that names a filament in place.
    let tools = if overrides.as_set {
        None
    } else {
        crate::tool_space::place(&mut loaded, &mut settings, &mut remarks)?
    };
    Ok(Job {
        loaded,
        is_project,
        placed,
        settings,
        layer_height,
        first_layer_height,
        closing_radius,
        wall_loops,
        bed_type,
        remarks,
        calibration: overrides.calibration.clone(),
        curved_tops: overrides.curved_tops.clone(),
        tools,
        high_flow: None,
        trial: false,
        sharing: false,
        again: None,
        bake: None,
    })
}

/// [`prepare`], with every setting asked for by name from here to the
/// end of the slice noted in `reads`: by `prepare` itself, which looks
/// in the presets, the project and what is set over them for the layer
/// heights, and by every stage that is given the job's settings after.
/// What `reads` holds once the G-code is written is what the print
/// depended on; a setting that is not there changed nothing in it.
pub fn prepare_noted(
    mut loaded: Loaded,
    chosen: &Chosen,
    overrides: &Overrides,
    reads: &Reads,
) -> Result<Job, Failure> {
    let noted = |settings: &Settings| {
        let mut settings = settings.clone();
        settings.noted_by(reads);
        settings
    };
    let named = |preset: &(String, Settings)| (preset.0.clone(), noted(&preset.1));
    let chosen = Chosen {
        machine: chosen.machine.as_ref().map(named),
        process: chosen.process.as_ref().map(named),
        filaments: chosen.filaments.iter().map(named).collect(),
    };
    let overrides = Overrides {
        settings: noted(&overrides.settings),
        ..overrides.clone()
    };
    if let Some(settings) = &mut loaded.settings {
        settings.noted_by(reads);
    }
    let mut job = prepare(loaded, &chosen, &overrides)?;
    job.settings.noted_by(reads);
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A person's own preset is named with the one it inherits, a vendor's
    /// is not, and one not chosen stays as the project has it.
    #[test]
    fn what_the_presets_inherit_is_in_the_settings() {
        let preset = |text: &str| Settings::from_json(text).unwrap();
        let own = |parent: &str| preset(&format!(r#"{{"inherits": "{parent}"}}"#));
        let system = preset(r#"{"inherits": "base", "instantiation": "true"}"#);
        let mut project = preset(r#"{"filament_diameter": ["1.75", "1.75"]}"#);
        let group = |settings: &Settings, chosen: &Chosen| inherits_group(settings, chosen, 2);
        let mut chosen = Chosen::default();
        assert_eq!(group(&project, &chosen), None);
        chosen.process = Some(("0.20mm".into(), system.clone()));
        assert_eq!(group(&project, &chosen), None);
        chosen.process = Some(("Mine".into(), own("0.20mm")));
        assert_eq!(group(&project, &chosen).unwrap(), ["0.20mm", "", "", ""]);
        project.insert(
            "inherits_group",
            Value::Many(["p", "a", "b", "m"].map(str::to_owned).to_vec()),
        );
        assert_eq!(group(&project, &chosen).unwrap(), ["0.20mm", "a", "b", "m"]);
        chosen.filaments = vec![
            ("PLA".into(), system.clone()),
            ("My PLA".into(), own("PLA")),
        ];
        chosen.process = Some(("0.20mm".into(), system));
        assert_eq!(group(&project, &chosen).unwrap(), ["", "", "PLA", "m"]);
    }

    /// A project with a setting of each kind and two of its own, under
    /// presets of `kinds` that name none of them.
    fn under_presets(kinds: &[Kind], overrides: &Overrides) -> Settings {
        let cube =
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]));
        let mut loaded = crate::load::lone(std::path::Path::new("cube.3mf"), cube).unwrap();
        loaded.settings = Some(
            Settings::from_json(
                r##"{"ooze_prevention": "1", "layer_height": "0.12", "sparse_infill_density": "44%",
                    "slice_closing_radius": "0.2", "filament_cost": ["99"], "fan_kickstart": "3",
                    "retract_after_wipe": ["7%"], "filament_colour": ["#112233"],
                    "wipe_tower_x": ["12"]}"##,
            )
            .unwrap(),
        );
        let of = |kind: Kind| {
            let json = match kind {
                Kind::Machine => {
                    r#"{"machine_start_gcode": "G28", "nozzle_diameter": ["0.4"],
                        "printable_area": ["0x0", "200x0", "200x200", "0x200"]}"#
                }
                Kind::Filament => r#"{"filament_type": ["PLA"]}"#,
                _ => r#"{"wall_loops": "2"}"#,
            };
            (kinds.contains(&kind))
                .then(|| ("a preset".to_owned(), Settings::from_json(json).unwrap()))
        };
        let chosen = Chosen {
            machine: of(Kind::Machine),
            process: of(Kind::Process),
            filaments: of(Kind::Filament).into_iter().collect(),
        };
        let job = prepare(loaded, &chosen, overrides).unwrap();
        let mut settings = job.settings;
        settings.insert("sliced at", Value::One(job.layer_height.0.to_string()));
        settings.insert("closed by", Value::One(job.closing_radius.0.to_string()));
        settings
    }

    #[test]
    fn what_a_preset_leaves_out_is_not_the_projects() {
        let all = [Kind::Machine, Kind::Filament, Kind::Process];
        let settings = under_presets(&all, &Overrides::default());
        // The reference's defaults, as a preset's own there.
        for (key, default) in [
            ("ooze_prevention", "0"),
            ("sparse_infill_density", "20%"),
            ("fan_kickstart", "0"),
            ("sliced at", "0.2"),
            ("closed by", "0.049"),
        ] {
            assert_eq!(settings.text(key), Some(default), "{key}");
        }
        for key in ["filament_cost", "retract_after_wipe"] {
            let default = edge_config::reference_defaults().get(key);
            assert!(default.is_some(), "{key}");
            assert_eq!(settings.get(key), default, "{key}");
        }
        // The project's own, whatever presets it has.
        let texts = |key: &str| settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("filament_colour"), ["#112233"]);
        assert_eq!(texts("wipe_tower_x"), ["12"]);
    }

    #[test]
    fn a_preset_takes_the_place_of_its_own_kind_alone() {
        let process = under_presets(&[Kind::Process], &Overrides::default());
        assert_eq!(process.get("sparse_infill_density"), None);
        assert_eq!(process.text("sliced at"), Some("0.2"));
        assert_eq!(process.texts("filament_cost").unwrap(), ["99"]);
        assert_eq!(process.text("fan_kickstart"), Some("3"));
        let machine = under_presets(&[Kind::Machine], &Overrides::default());
        assert_eq!(machine.text("sparse_infill_density"), Some("44%"));
        assert_eq!(machine.text("sliced at"), Some("0.12"));
        assert_eq!(machine.text("fan_kickstart"), Some("0"));
        let filament = under_presets(&[Kind::Filament], &Overrides::default());
        assert_eq!(filament.get("filament_cost"), None);
        assert_eq!(filament.flag("ooze_prevention").unwrap(), Some(true));
        let none = under_presets(&[], &Overrides::default());
        assert_eq!(none.text("closed by"), Some("0.2"));
    }

    #[test]
    fn what_is_set_by_hand_comes_over_a_preset() {
        let overrides = Overrides {
            settings: Settings::from_json(
                r#"{"sparse_infill_density": "33%", "layer_height": "0.16"}"#,
            )
            .unwrap(),
            ..Overrides::default()
        };
        let settings = under_presets(&[Kind::Process], &overrides);
        assert_eq!(settings.text("sparse_infill_density"), Some("33%"));
        assert_eq!(settings.text("sliced at"), Some("0.16"));
    }

    #[test]
    fn a_project_with_colours_and_no_flushing_volumes_has_them_worked_out() {
        let project = |matrix: &[&str]| {
            let cube = edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                [0.0; 3], [10.0; 3],
            ));
            let mut loaded = crate::load::lone(std::path::Path::new("cube.3mf"), cube).unwrap();
            let mut settings = Settings::default();
            let many =
                |items: &[&str]| Value::Many(items.iter().map(|s| (*s).to_owned()).collect());
            settings.insert("filament_colour", many(&["#FFFFFF", "#202020"]));
            settings.insert("filament_diameter", many(&["1.75", "1.75"]));
            // The A1 mini's: 92 mm³ less 18 mm retracted at the cut, 48.
            settings.insert("nozzle_volume", Value::One("92".into()));
            settings.insert("enable_long_retraction_when_cut", Value::One("2".into()));
            settings.insert("long_retractions_when_cut", many(&["0"]));
            settings.insert("filament_long_retractions_when_cut", many(&["1", "1"]));
            settings.insert(
                "filament_retraction_distances_when_cut",
                many(&["18", "18"]),
            );
            if !matrix.is_empty() {
                settings.insert("flush_volumes_matrix", many(matrix));
            }
            loaded.settings = Some(settings);
            let job = prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
            let read = |key: &str| job.settings.texts(key).map(<[String]>::to_vec);
            let said = (job.remarks.iter()).any(|remark| remark.contains("flushing volumes"));
            (read("flush_volumes_matrix"), read("flush_multiplier"), said)
        };
        // What the reference's command line wrote for this project.
        let (matrix, multiplier, _) = project(&[]);
        assert_eq!(matrix.unwrap(), ["0", "117", "557", "0"]);
        assert_eq!(multiplier.unwrap(), ["1"]);
        // One the project holds is kept.
        let (matrix, multiplier, said) = project(&["0", "5", "6", "0"]);
        assert_eq!(matrix.unwrap(), ["0", "5", "6", "0"]);
        assert_eq!((multiplier, said), (None, false));
        // One saved before the second filament was added flushes it all the
        // same, and says so.
        let (matrix, _, said) = project(&["0"]);
        assert_eq!(matrix.unwrap(), ["0", "280", "280", "0"]);
        assert!(said);
    }

    #[test]
    fn the_printers_flush_multiplier_is_taken_where_no_project_holds_one() {
        // The shipped Kobra X flushes 0.7 of the volumes, the X1C names no
        // multiplier.
        let multiplier =
            |vendor: &str, machine: &str, held: Option<&str>, lone: bool, set: &str| {
                let profiles = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../reference/EdgeSlicer/resources/profiles");
                let vendor = edge_config::Vendor::open(&profiles, vendor).unwrap();
                let machine = (
                    machine.to_owned(),
                    (vendor.resolve(edge_config::Kind::Machine, machine)).unwrap(),
                );
                let cube = edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                    [0.0; 3], [10.0; 3],
                ));
                let mut loaded = crate::load::lone(std::path::Path::new("cube.stl"), cube).unwrap();
                loaded.settings = held.map(|json| Settings::from_json(json).unwrap());
                loaded.lone = lone;
                let chosen = Chosen {
                    machine: Some(machine),
                    ..Chosen::default()
                };
                let overrides = Overrides {
                    settings: Settings::from_json(set).unwrap(),
                    ..Overrides::default()
                };
                let settings = prepare(loaded, &chosen, &overrides).unwrap().settings;
                settings.float("flush_multiplier").unwrap()
            };
        let on_kobra = |held: Option<&str>, lone: bool, set: &str| {
            multiplier("Anycubic", "Anycubic Kobra X 0.4 nozzle", held, lone, set)
        };
        let kobra = |project: Option<&str>, set: &str| on_kobra(project, project.is_none(), set);
        assert_eq!(kobra(None, "{}"), Some(0.7));
        assert_eq!(kobra(None, r#"{"flush_multiplier": "0.5"}"#), Some(0.5));
        let colours = r##""filament_colour": ["#FFFFFF", "#202020"]"##;
        let matrix = r#""flush_volumes_matrix": ["0", "5", "6", "0"]"#;
        let no_volumes = format!("{{{colours}}}");
        assert_eq!(kobra(Some(&no_volumes), "{}"), Some(0.7));
        // A project with volumes keeps its own multiplier, or the default 1.
        let whole = format!("{{{colours}, {matrix}}}");
        assert_eq!(kobra(Some(&whole), "{}"), Some(1.0));
        let whole = format!(r#"{{{colours}, {matrix}, "flush_multiplier": "0.4"}}"#);
        assert_eq!(kobra(Some(&whole), "{}"), Some(0.4));
        // A lone model is no project, but what it holds is kept as well:
        // only one that holds none has the printer's.
        assert_eq!(on_kobra(Some(&whole), true, "{}"), Some(0.4));
        let volumes = format!("{{{colours}, {matrix}}}");
        assert_eq!(on_kobra(Some(&volumes), true, "{}"), Some(0.7));
        let x1c = multiplier("BBL", "Bambu Lab X1 Carbon 0.4 nozzle", None, true, "{}");
        assert_eq!(x1c, Some(1.0));
        // With neither a project nor a printer nothing is settled.
        let cube =
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]));
        let bare = crate::load::lone(std::path::Path::new("cube.stl"), cube).unwrap();
        let bare = prepare(bare, &Chosen::default(), &Overrides::default()).unwrap();
        assert!(bare.settings.get("flush_multiplier").is_none());
        // One out of its bounds is not taken.
        let printer = |value: &str| {
            let json = format!(r#"{{"printer_flush_multiplier": "{value}"}}"#);
            crate::flush::printer_multiplier(&Settings::from_json(&json).unwrap())
        };
        assert_eq!(
            [printer("3.5"), printer("-1"), printer("0")],
            [1.0, 1.0, 0.0]
        );
    }

    /// Two blocks side by side, the second in filament 2, with the U1's
    /// shipped presets: PLA Matte for filament 1 and PETG-CF for filament
    /// 2, each with a standard and a high-flow value of most settings.
    fn two_filaments_on_the_u1(overrides: &Overrides) -> Result<Job, Failure> {
        let profiles = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles");
        let vendor = edge_config::Vendor::open(&profiles, "Snapmaker").unwrap();
        let preset = |kind, name: &str| (name.to_owned(), vendor.resolve(kind, name).unwrap());
        use edge_config::Kind;
        let chosen = Chosen {
            machine: Some(preset(Kind::Machine, "Snapmaker U1 (0.4 nozzle)")),
            process: Some(preset(
                Kind::Process,
                "0.20mm Standard @Snapmaker U1 (0.4 nozzle)",
            )),
            filaments: vec![
                preset(Kind::Filament, "Snapmaker PLA Matte @U1"),
                preset(Kind::Filament, "Snapmaker PETG-CF @U1 0.4 nozzle"),
            ],
        };
        let block = |x: f32| {
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                [x, 0.0, 0.0],
                [x + 10.0, 10.0, 1.0],
            ))
        };
        let mut loaded = crate::load::lone(std::path::Path::new("two.3mf"), block(0.0)).unwrap();
        loaded.bodies.push(edge_3mf::Body {
            solid: block(20.0),
            negative: None,
            filament: 2,
            given: true,
            of_object: None,
            part: None,
            object: None,
            cut: None,
            negative_cut: None,
        });
        loaded.bounds = ([0.0; 3], [30.0, 10.0, 1.0]);
        prepare(loaded, &chosen, overrides)
    }

    #[test]
    fn each_filament_takes_its_own_presets_values_into_the_gcode() {
        let job = two_filaments_on_the_u1(&Overrides::default()).unwrap();
        let texts = |key: &str| job.settings.texts(key).unwrap().to_vec();
        // Not filament 1's high-flow 220 and 0.99.
        assert_eq!(texts("nozzle_temperature"), ["215", "255"]);
        assert_eq!(texts("filament_flow_ratio"), ["1", "0.95"]);
        assert_eq!(texts("filament_max_volumetric_speed"), ["22", "12"]);
        assert_eq!(texts("fan_max_speed"), ["100", "40"]);
        assert!(job.remarks.iter().all(|remark| !remark.contains("high")));
        let sliced = crate::slice(job, &crate::Unwatched).unwrap();
        let text =
            String::from_utf8(sliced.gcode("1970-01-01 at 00:00:01 UTC").unwrap().text).unwrap();
        let heats = |tool: &str| -> Vec<String> {
            (text.lines())
                .filter(|line| line.starts_with("M104 ") || line.starts_with("M109 "))
                .filter(|line| line.split_whitespace().any(|word| word == tool))
                .filter_map(|line| line.split_whitespace().find(|word| word.starts_with('S')))
                .filter(|word| *word != "S0")
                .map(str::to_owned)
                .collect()
        };
        let (t0, t1) = (heats("T0"), heats("T1"));
        assert!(t0.contains(&"S215".to_owned()), "{t0:?}");
        assert!(t1.contains(&"S255".to_owned()), "{t1:?}");
        assert!(!t1.contains(&"S220".to_owned()), "{t1:?}");
    }

    #[test]
    fn a_filament_set_to_high_flow_takes_its_presets_high_flow_values() {
        let overrides = Overrides {
            settings: Settings::from_json(r#"{"filament_volume_type": ["standard", "high_flow"]}"#)
                .unwrap(),
            ..Overrides::default()
        };
        let job = two_filaments_on_the_u1(&overrides).unwrap();
        let texts = |key: &str| job.settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("nozzle_temperature"), ["215", "260"]);
        assert_eq!(texts("filament_flow_ratio"), ["1", "1.01"]);
        // And the process's.
        let speeds = [0, 1].map(|filament| {
            let print = edge_gcode::PrintSettings::for_filament(&job.settings, filament).unwrap();
            (print.outer_wall_speed, print.inner_wall_speed)
        });
        assert_eq!(speeds, [(200.0, 300.0), (500.0, 600.0)]);
        assert!(job.remarks.is_empty(), "{:?}", job.remarks);
        let wrong = Overrides {
            settings: Settings::from_json(r#"{"filament_volume_type": ["fast"]}"#).unwrap(),
            ..Overrides::default()
        };
        // A flow that is not one is the setting's default, as in the reference,
        // and that is said.
        let job = two_filaments_on_the_u1(&wrong).unwrap();
        let texts = |key: &str| job.settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("nozzle_temperature"), ["215", "255"]);
        let said = "filament_volume_type: the value \"fast\" was not recognized, \
                    \"standard\" is used instead";
        assert_eq!(job.remarks, [said]);
    }

    /// Two cubes in two filaments on Bambu's H2D, from a project with its own
    /// settings laid out as Bambu Studio's are; `plate` is what the plate
    /// says for itself. Each filament's outer wall speed and temperature,
    /// and the notes about flow.
    fn on_the_h2d(nozzles: [&str; 2], mode: &str, plate: &str) -> ([(f64, String); 2], usize) {
        let profiles = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/resources/profiles");
        let vendor = edge_config::Vendor::open(&profiles, "BBL").unwrap();
        let mut project = Settings::default();
        for (kind, name) in [
            (edge_config::Kind::Machine, "Bambu Lab H2D 0.4 nozzle"),
            (edge_config::Kind::Process, "0.20mm Standard @BBL H2D"),
        ] {
            project.overlay(&vendor.resolve(kind, name).unwrap());
        }
        project.overlay(
            &Settings::from_json(&format!(
                r##"{{"nozzle_volume_type": ["{}", "{}"], "filament_map_mode": "{mode}",
                    "filament_map": ["2", "1"], "filament_volume_type": ["standard"],
                    "filament_colour": ["#FF0000", "#00FF00"], "filament_type": ["PLA", "PLA"],
                    "filament_diameter": ["1.75", "1.75"], "filament_self_index": ["1", "1", "2", "2"],
                    "filament_extruder_variant": ["Direct Drive Standard", "Direct Drive High Flow",
                        "Direct Drive Standard", "Direct Drive High Flow"],
                    "nozzle_temperature": ["220", "230", "240", "250"]}}"##,
                nozzles[0], nozzles[1]
            ))
            .unwrap(),
        );
        let block = |x: f32| {
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                [x, 0.0, 0.0],
                [x + 10.0, 10.0, 1.0],
            ))
        };
        let mut loaded = crate::load::lone(std::path::Path::new("two.3mf"), block(0.0)).unwrap();
        let second = crate::load::lone(std::path::Path::new("two.3mf"), block(20.0)).unwrap();
        loaded.bodies.extend(second.bodies);
        loaded.bodies[1].filament = 2;
        loaded.bounds = ([0.0; 3], [30.0, 10.0, 1.0]);
        loaded.settings = Some(project);
        loaded.plate_settings = Settings::from_json(plate).unwrap();
        let job = prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
        let noted = |remark: &&String| remark.starts_with("nozzle_volume_type");
        let notes = job.remarks.iter().filter(noted).count();
        let of = |filament: usize| {
            let print = edge_gcode::PrintSettings::for_filament(&job.settings, filament).unwrap();
            let heat = job.settings.texts("nozzle_temperature").unwrap()[filament].clone();
            (print.outer_wall_speed, heat)
        };
        ([of(0), of(1)], notes)
    }

    #[test]
    fn a_bambu_project_prints_at_the_flow_of_its_nozzles() {
        let said = |speeds: [(f64, &str); 2]| speeds.map(|(speed, heat)| (speed, heat.to_owned()));
        const BOTH: [&str; 2] = ["High Flow", "High Flow"];
        const RIGHT: [&str; 2] = ["Standard", "High Flow"];
        let auto = "Auto For Flush";
        // Whatever nozzle a filament lands on is a High Flow one; the file's
        // own "standard" says nothing against it.
        assert_eq!(
            on_the_h2d(BOTH, auto, "{}"),
            (said([(500.0, "230"), (500.0, "250")]), 0)
        );
        // By hand: filament 1 is on the right, the second on the left.
        let by_hand = said([(500.0, "230"), (200.0, "240")]);
        assert_eq!(on_the_h2d(RIGHT, "Manual", "{}"), (by_hand, 0));
        // The plate's own map goes before the project's.
        let plate = r#"{"filament_map_mode": "Manual", "filament_map": ["1", "2"]}"#;
        assert_eq!(
            on_the_h2d(RIGHT, auto, plate),
            (said([(200.0, "220"), (500.0, "250")]), 0)
        );
        // Shared out while slicing over nozzles that differ: Standard flow's
        // until the grouping says which nozzle (`crate::by_flow`).
        let shared = said([(200.0, "220"), (200.0, "240")]);
        assert_eq!(on_the_h2d(RIGHT, auto, "{}"), (shared.clone(), 0));
        assert_eq!(on_the_h2d(["Standard"; 2], auto, "{}"), (shared, 0));
    }

    /// A project Bambu Studio 2.9.1 saved for an H3C, in four filaments with
    /// two kinds of nozzle each: 45 lists of eight entries, the second
    /// filament's volumetric speed 6 where the list's second entry is the
    /// first filament's High Flow 40.
    #[test]
    fn a_bambu_projects_filaments_read_their_own_standard_values() {
        let file = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer/tests/data/bambu_compat_3mf/h3c_cube_bs291.3mf");
        let of = |stale: Option<&str>| {
            // The file has settings and no body.
            let mut project = edge_3mf::Project::open(&file).unwrap().settings.unwrap();
            if let Some(flow) = stale {
                project.insert("filament_volume_type", Value::Many(vec![flow.into(); 4]));
            }
            let packed = project.clone();
            let cube = edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                [0.0; 3], [10.0; 3],
            ));
            let mut loaded = crate::load::lone(std::path::Path::new("cube.3mf"), cube).unwrap();
            loaded.settings = Some(project);
            let job = prepare(loaded, &Chosen::default(), &Overrides::default()).unwrap();
            (packed, job.settings)
        };
        let (packed, read) = of(None);
        let speeds = |settings: &Settings| {
            settings
                .texts("filament_max_volumetric_speed")
                .unwrap()
                .to_vec()
        };
        assert_eq!(
            speeds(&packed),
            ["25", "40", "6", "6", "25", "40", "25", "40"]
        );
        assert_eq!(speeds(&read), ["25", "6", "25", "25"]);
        let mut lists = 0;
        for (key, value) in packed.iter() {
            let Value::Many(items) = value else { continue };
            if !edge_config::filaments::is_per_filament(key)
                || items.len() != 8
                || key == "filament_self_index"
            {
                continue;
            }
            let own: Vec<String> = items.iter().step_by(2).cloned().collect();
            assert_eq!(read.texts(key).unwrap(), own, "{key}");
            lists += 1;
        }
        assert_eq!(lists, 45);
        // What the file says of the flows is not asked: the nozzle is.
        assert_eq!(speeds(&of(Some("high_flow")).1), ["25", "6", "25", "25"]);
    }

    #[test]
    fn a_filament_or_an_extruder_set_alone_changes_its_own_entry_only() {
        let cube =
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid([0.0; 3], [10.0; 3]));
        let loaded = crate::load::lone(std::path::Path::new("cube.3mf"), cube).unwrap();
        let settings = |json: &str| Settings::from_json(json).unwrap();
        let chosen = Chosen {
            machine: Some((
                "printer".into(),
                settings(
                    r#"{"retraction_length": ["0.8", "0.9"], "nozzle_diameter": ["0.4", "0.4"]}"#,
                ),
            )),
            process: None,
            filaments: vec![
                (
                    "one".into(),
                    settings(r#"{"nozzle_temperature": ["210"], "fan_max_speed": ["100"]}"#),
                ),
                (
                    "two".into(),
                    settings(r#"{"nozzle_temperature": ["230"], "fan_max_speed": ["90"]}"#),
                ),
            ],
        };
        let overrides = Overrides {
            filaments: vec![
                Settings::default(),
                settings(r#"{"nozzle_temperature": "245"}"#),
            ],
            extruders: vec![settings(r#"{"retraction_length": "1.5"}"#)],
            ..Overrides::default()
        };
        let job = prepare(loaded, &chosen, &overrides).unwrap();
        let texts = |key: &str| job.settings.texts(key).unwrap().to_vec();
        assert_eq!(texts("nozzle_temperature"), ["210", "245"]);
        assert_eq!(texts("fan_max_speed"), ["100", "90"]);
        assert_eq!(texts("retraction_length"), ["1.5", "0.9"]);
        // A list shorter than the entry set is made long enough with what
        // the filaments past its end read already.
        let mut short = settings(r#"{"fan_min_speed": ["20", "30"]}"#);
        set_entry(&mut short, "fan_min_speed", 3, 0, &Value::One("50".into()));
        assert_eq!(
            short.texts("fan_min_speed").unwrap(),
            ["20", "30", "20", "50"]
        );
        // One value for all of them stays that of the others.
        let mut one = settings(r#"{"fan_min_speed": ["20"]}"#);
        set_entry(&mut one, "fan_min_speed", 0, 3, &Value::One("50".into()));
        assert_eq!(one.texts("fan_min_speed").unwrap(), ["50", "20", "20"]);
    }
}
