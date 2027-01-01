//! The nozzles fitted in a project's printer, over the ones its preset is
//! made for: the tiles of the Printer section and what a tile's menu sets
//! (the reference's Widgets/NozzleStrip.cpp, NozzleStripModel.cpp,
//! ExtruderSettingsDialog.cpp).
//!
//! - A size is the project's (`nozzle_diameter_override`, 0 for the
//!   preset's own); the printer preset stays. Where every nozzle comes to
//!   one size the printer has a preset for, that preset is chosen instead
//!   (Plater.cpp `follow_nozzle_sizes_with_printer_variant`).
//! - A flow is the nozzle's (`nozzle_volume_type`), and each filament
//!   prints at the flow of the nozzle it is on (`filament_volume_type`).
//!   Where filaments are shared out over the nozzles while slicing and
//!   the nozzles differ, that is known only then, and left to the engine.
//!
//! - A process is the nozzle's (`nozzle_process_presets`, a preset's name):
//!   any made for its size, a vendor's or one of the person's own, whatever
//!   its layer height (PresetBundle.cpp `nozzle_process_candidates`). With
//!   none chosen it prints with the plate's, or where that is made for
//!   another size with the one the slice picks
//!   ([`edge_engine::NozzleProcesses`]). So is another size's in its rack
//!   (`nozzle_slot_process_presets`).
//!
//! - A rack's nozzles are the project's (`extruder_rack_nozzle_override`):
//!   a size and a flow for each slot. The page has a tile for each, and
//!   the extruder's own flow is that of the first nozzle of its size. One
//!   the printer reports that its presets have no values for stays in the
//!   rack, with no filament put on it.
//!
//! All are kept with the printer, as its flushing multiplier is.
//! - Single settings of one nozzle's process are the project's alone
//!   (`nozzle_process_edits`; its pages: `settings::nozzle_page`).
//!
//! - The plate's process is one for the finest nozzle, or for the size they
//!   all have where that is not the printer preset's: one made for another
//!   size is replaced as soon as it is looked at, and said, with the
//!   engine's choice ([`edge_engine::plate_replacement`], PresetBundle.cpp
//!   `replace_incompatible_plate_process`). What was set over it goes with
//!   it, and both come back once the sizes are the preset's again (the
//!   reference leaves the finer nozzle's process there).
//!
//! **Differs** from the reference: on a toolchanger whose nozzles differ in
//! flow it prints every filament at Standard flow unless they are mapped
//! by hand in a dialog of their own (PrintConfig.hpp
//! `slice_sync_target_filament_volume_type`).
//!
//! **Differs** too: a process that no longer fits its nozzle is taken off
//! and said, where the reference puts another in its place
//! (PresetBundle.cpp `prune_nozzle_processes`); the one picked for the
//! size prints then. And choosing one can be undone.

use std::path::PathBuf;

use edge_config::{Settings, Value as Setting};
use edge_engine::{
    NozzleChoice, NozzleEdits, NozzleOffer, NozzleProcesses, OwnProcess, RackPlace, nozzle_id,
    rack_size_id, set_nozzles,
};
use serde_json::{Value, json};

use super::settings::Basis;
use super::{Choices, Project, Session, State, i18n, lock, needed, printers, settings};

/// What is set of them, by the reference's names.
pub(super) const KEYS: [&str; 7] = [
    "nozzle_diameter_override",
    "nozzle_volume_type",
    "filament_volume_type",
    RACKS,
    PROCESSES,
    SLOTS,
    EDITS,
];

/// The sizes in each nozzle's rack, "0.4,0.4,0.6"; "" for the printer's own
/// (the reference's "Rack nozzles in this project").
const RACKS: &str = "extruder_rack_nozzle_override";

/// The process each nozzle prints with, by its preset's name; "" for the
/// one picked for its size, or the plate's.
const PROCESSES: &str = "nozzle_process_presets";

/// The process each other size of a rack prints with: "T2:0.6" and the
/// preset's name on the next line (NozzleProcess.cpp
/// `serialize_nozzle_slot_process_names`).
const SLOTS: &str = "nozzle_slot_process_presets";

/// Single settings changed of one nozzle's process (`NozzleEdits`).
const EDITS: &str = "nozzle_process_edits";

/// What a step of the history calls it (Tab.cpp `create_tool_selector`;
/// the reference has no such step).
const STEP: &str = "Process per nozzle";

const STANDARD: &str = "Standard";
const HIGH_FLOW: &str = "High Flow";
/// The kind of nozzle for 2.85 mm filament (the H3C's eighth place).
const THICK: &str = "TPU285";

/// What is set of a project's nozzles; none of a kind where the project's
/// own is in force.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Nozzles {
    /// Each nozzle's size in mm, 0 for the printer preset's.
    sizes: Option<Vec<f64>>,
    /// Each nozzle's flow by the reference's name for it, "" for the
    /// printer preset's.
    flows: Option<Vec<String>>,
    /// Each nozzle's rack ([`RACKS`]).
    racks: Option<Vec<String>>,
    /// Each nozzle's process ([`PROCESSES`]), then those of the racks' other
    /// sizes ([`SLOTS`]); empty for none chosen.
    processes: Option<Vec<String>>,
    /// What is changed of single nozzles' processes, as a project holds it
    /// ([`EDITS`]). Of the project alone, never kept with the printer
    /// (PresetBundle.cpp `nozzle_process_edits_stored`).
    edits: Option<Vec<String>>,
}

/// The processes a step of the history carries.
#[derive(Clone, Debug, Default)]
pub(super) struct Processes {
    /// The printer they were chosen on.
    machine: Option<String>,
    /// What was chosen there.
    processes: Option<Vec<String>>,
    /// The changes the choice let go of, by the nozzle they were for.
    edits: Vec<(String, Settings)>,
}

/// A process taken off its nozzle as it no longer fits it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Dropped {
    nozzle: String,
    process: String,
}

/// The processes last looked up, with what they were looked up for: reading
/// a vendor's takes hundreds of files.
pub(super) type Offers = Option<(Asked, Vec<NozzleOffer>)>;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Asked {
    profiles: PathBuf,
    nozzles: NozzleProcesses,
    /// The person's own processes.
    own: Vec<OwnProcess>,
    /// The vendor's that go with the printer.
    offered: Vec<String>,
}

/// A process put in the place of the plate's, which was made for another
/// nozzle size.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Replaced {
    by: edge_engine::ProcessReplacement,
    /// What was set over the one it took the place of.
    over: std::collections::BTreeMap<String, String>,
}

impl Replaced {
    /// The process that stands aside and what was set over it.
    pub(super) fn aside(&self) -> (String, std::collections::BTreeMap<String, String>) {
        (self.by.from.clone(), self.over.clone())
    }

    /// What was set over `process`, where that is the one that stands aside.
    pub(super) fn set_aside(
        &mut self,
        process: Option<&str>,
    ) -> Option<&mut std::collections::BTreeMap<String, String>> {
        (process == Some(self.by.from.as_str())).then_some(&mut self.over)
    }
}

/// The last look for one ([`Session::plate_replacement`]): what it was
/// looked up for and what was found, as it can take reading every process
/// of a vendor.
pub(super) type Plates = Option<(Looked, Option<edge_engine::ProcessReplacement>)>;

/// The settings that decide whether the plate's process fits and what
/// takes its place (edge-engine `nozzle_process.rs`).
const DECIDES: [&str; 8] = [
    "print_settings_id",
    "inherits_group",
    "print_compatible_printers",
    "compatible_printers",
    "printer_model",
    "nozzle_diameter",
    "layer_height",
    "single_extruder_multi_material",
];

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Looked {
    profiles: PathBuf,
    /// Of the settings, [`DECIDES`].
    settings: Vec<Option<Setting>>,
    nozzle: f64,
    own: Vec<OwnProcess>,
    hidden: std::collections::BTreeSet<String>,
}

/// Two sizes that are one (ToolSlots.cpp `same_nozzle_diameter`).
fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

fn numbers(settings: Option<&Settings>, key: &str) -> Vec<f64> {
    settings
        .and_then(|settings| settings.floats(key).ok().flatten())
        .unwrap_or_default()
        .into_iter()
        .map(|number| number.unwrap_or(0.0))
        .collect()
}

fn texts(settings: Option<&Settings>, key: &str) -> Vec<String> {
    settings
        .and_then(|settings| settings.texts(key))
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

fn many<T: ToString>(items: &[T]) -> Setting {
    Setting::Many(items.iter().map(T::to_string).collect())
}

impl Nozzles {
    /// What a project that comes to a printer takes: what was last set on
    /// it, else its preset's.
    pub(super) fn of_printer(state: &State, machine: &str) -> Self {
        let kept = state.store.data.printers.get(machine);
        let list = |text: Option<&String>| -> Vec<String> {
            text.map(|text| text.split(',').map(str::to_owned).collect())
                .unwrap_or_default()
        };
        let sizes = list(kept.and_then(|kept| kept.nozzle_diameter_override.as_ref()))
            .iter()
            .map(|size| size.parse::<f64>().ok().filter(|size| plausible(*size)))
            .map(|size| size.unwrap_or(0.0))
            .collect();
        let flows = list(kept.and_then(|kept| kept.nozzle_volume_type.as_ref()));
        let racks = (kept.and_then(|kept| kept.extruder_rack_nozzle_override.as_ref()))
            .map(|text| text.split(';').map(str::to_owned).collect())
            .unwrap_or_default();
        let processes = (kept.and_then(|kept| kept.nozzle_process_presets.as_ref()))
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        Self {
            sizes: Some(sizes),
            flows: Some(flows),
            racks: Some(racks),
            processes: Some(processes),
            edits: Some(Vec::new()),
        }
    }

    /// These with the changes to single nozzles' processes that `before`
    /// had, for the nozzles that keep their process: a project taken to
    /// another printer keeps what was set of it.
    pub(super) fn keeping_edits(mut self, before: &Self, project: Option<&Settings>) -> Self {
        let chosen = |of: &Self, nozzle: usize| {
            let names = match &of.processes {
                Some(names) => names.clone(),
                None => texts(project, PROCESSES),
            };
            split(names).0.get(nozzle).cloned().unwrap_or_default()
        };
        let had = before.edits_over(project);
        let mut edits = NozzleEdits::default();
        for (nozzle, id) in (0..).map(|nozzle| (nozzle, nozzle_id(nozzle))).take(32) {
            if let Some(own) = had.get(&id)
                && chosen(before, nozzle) == chosen(&self, nozzle)
            {
                edits.put(&id, own.clone());
            }
        }
        self.edits = Some(edits.stored());
        self
    }

    /// The changes to single nozzles' processes: those made here, else the
    /// project's own.
    pub(super) fn edits_over(&self, project: Option<&Settings>) -> NozzleEdits {
        match &self.edits {
            Some(edits) => NozzleEdits::read(edits),
            None => project.map(NozzleEdits::of).unwrap_or_default(),
        }
    }

    pub(super) fn edits_in(&self, basis: &Basis) -> NozzleEdits {
        self.edits_over(basis.project.as_deref())
    }

    pub(super) fn set_edits(&mut self, edits: &NozzleEdits) {
        self.edits = Some(edits.stored());
    }

    /// The sizes, flows and racks set here, for the page to tell one state
    /// from the next.
    pub(super) fn told(&self) -> Value {
        json!([self.sizes, self.flows, self.racks])
    }

    /// The processes chosen here, those of a rack's sizes after their names.
    pub(super) fn processes(&self) -> &[String] {
        self.processes.as_deref().unwrap_or_default()
    }

    /// Their names alone.
    pub(super) fn process_names(&self) -> impl Iterator<Item = &str> {
        (self.processes.iter().flatten()).map(|name| {
            name.split_once('\n')
                .map_or(name.as_str(), |(_, name)| name)
        })
    }

    /// Whether anything of it is set here.
    pub(super) fn is_set(&self) -> bool {
        self.sizes.is_some()
            || self.flows.is_some()
            || self.racks.is_some()
            || self.processes.is_some()
            || self.edits.is_some()
    }

    /// The settings it comes to, put over the presets and the project. A
    /// printer of one nozzle has its flow alone, and what neither it nor
    /// the project says is left unsaid.
    pub(super) fn over(&self, choices: &Choices, basis: &Basis, settings: &mut Settings) {
        let project = basis.project.as_deref();
        let holds = |key: &str| project.is_some_and(|project| project.get(key).is_some());
        let set = Set::placed(choices, basis);
        // Tools a filament was put on are a toolchanger's: left and right
        // are chosen otherwise (PresetBundle.cpp `full_fff_config`,
        // `supports_filament_nozzle_assignment`).
        if set.as_ref().is_none_or(|set| set.sides || set.alone())
            && holds("filament_nozzle_assignment")
        {
            settings.insert("filament_nozzle_assignment", many::<String>(&[]));
        }
        if self.sizes.is_some() {
            let sizes = set.as_ref().map(|set| set.own.clone()).unwrap_or_default();
            // As the reference stores no size of the project's own.
            if sizes.iter().any(|size| *size > 0.0) {
                settings.insert("nozzle_diameter_override", many(&sizes));
            } else if holds("nozzle_diameter_override") {
                settings.insert("nozzle_diameter_override", many(&["0"]));
            }
        }
        if self.flows.is_some() {
            let any = Set::any(choices, basis);
            let flows = any.as_ref().map(|set| set.flows.clone());
            let flows = flows.unwrap_or_else(|| vec![STANDARD.to_owned()]);
            let raised = flows.iter().any(|flow| flow != STANDARD);
            if raised || holds("nozzle_volume_type") {
                settings.insert("nozzle_volume_type", many(&flows));
            }
            let filaments = match &any {
                Some(set) => set.high_flow(basis),
                None => Some(vec![false; basis.filaments.max(1)]),
            };
            if let Some(filaments) = filaments
                && (raised || holds("filament_volume_type"))
            {
                let of = |high| if high { "high_flow" } else { "standard" };
                let filaments: Vec<&str> = filaments.into_iter().map(of).collect();
                settings.insert("filament_volume_type", many(&filaments));
            }
        }
        if self.racks.is_some() {
            let racks = set.as_ref().map(|set| set.racks.clone());
            let racks = racks.unwrap_or_default();
            if racks.iter().any(|rack| !rack.is_empty()) {
                settings.insert(RACKS, many(&racks));
            } else if holds(RACKS) {
                settings.insert(RACKS, many::<String>(&[]));
            }
        }
        if self.edits.is_some() {
            let mut edits = self.edits_in(basis);
            // Those for nozzles the printer has not got wait for one that
            // has (PresetBundle.cpp `prune_nozzle_processes` drops them).
            edits.keep_to(
                (set.as_ref())
                    .filter(|set| !set.alone())
                    .map_or(0, |set| set.preset.len()),
            );
            if !edits.is_empty() || holds(EDITS) {
                settings.insert(EDITS, many(&edits.stored()));
            }
        }
        if self.processes.is_some() {
            let (processes, slots) =
                set.map_or_else(Default::default, |set| (set.processes, set.slots));
            if !slots.is_empty() || holds(SLOTS) {
                settings.insert(SLOTS, many(&slots));
            }
            // None chosen is stored as an empty list (PresetBundle.cpp
            // `nozzle_process_stored`).
            if processes.iter().any(|name| !name.is_empty()) {
                settings.insert(PROCESSES, many(&processes));
            } else if holds(PROCESSES) {
                settings.insert(PROCESSES, many::<String>(&[]));
            }
        }
    }
}

/// A size a nozzle can have (NozzleOverride.cpp `plausible_size`).
fn plausible(size: f64) -> bool {
    size > 0.05 && size < 3.0
}

/// The nozzles of a printer, as they stand in a project.
#[derive(Clone)]
struct Set {
    /// The printer preset's sizes.
    preset: Vec<f64>,
    /// The project's own, 0 where the preset's is in force.
    own: Vec<f64>,
    flows: Vec<String>,
    /// The process chosen for each, "" for none.
    processes: Vec<String>,
    /// Those of the racks' other sizes ([`SLOTS`]).
    slots: Vec<String>,
    /// Each nozzle's rack as the project has it, "" for the printer's own.
    racks: Vec<String>,
    /// Left and right (Bambu's two-nozzle printers) rather than numbered.
    sides: bool,
    /// Whether High Flow can be chosen.
    high: bool,
}

impl Set {
    /// Those of a printer with several; none for one with one, or with one
    /// nozzle all its filaments go through.
    fn of(choices: &Choices, basis: &Basis) -> Option<Self> {
        Self::any(choices, basis).filter(|set| set.preset.len() > 1)
    }

    /// Those of a printer whose filaments have places to be put on: several
    /// nozzles, or one extruder with a rack (the H3C, the P3C;
    /// `filament_single_rack_supported`).
    fn placed(choices: &Choices, basis: &Basis) -> Option<Self> {
        let holds = numbers(basis.printer(), "extruder_max_nozzle_count");
        let rack = holds.first().is_some_and(|holds| *holds >= 2.0);
        Self::any(choices, basis).filter(|set| set.preset.len() > 1 || rack)
    }

    /// Whether the rack can have a place for 2.85 mm filament: the printer
    /// names one, or the project's rack has one.
    fn thick(&self, basis: &Basis) -> bool {
        basis.printer().is_some_and(edge_engine::has_thick_places)
            || (self.places(basis).iter().flatten()).any(|place| place.kind == THICK)
    }

    /// One extruder with a rack.
    fn alone(&self) -> bool {
        self.preset.len() == 1
    }

    /// Those of a printer with one, too.
    fn any(choices: &Choices, basis: &Basis) -> Option<Self> {
        let project = basis.project.as_deref();
        let printer = basis.printer()?;
        let preset = numbers(Some(printer), "nozzle_diameter");
        let shared = printer
            .flag("single_extruder_multi_material")
            .ok()
            .flatten();
        if preset.is_empty() || preset.len() > 1 && shared == Some(true) {
            return None;
        }
        let set = &choices.nozzles;
        let mut own =
            (set.sizes.clone()).unwrap_or_else(|| numbers(project, "nozzle_diameter_override"));
        own.resize(preset.len(), 0.0);
        for (own, preset) in own.iter_mut().zip(&preset) {
            if same(*own, *preset) || !plausible(*own) {
                *own = 0.0;
            }
        }
        let usual = texts(Some(printer), "default_nozzle_volume_type");
        let mut flows = (set.flows.clone()).unwrap_or_else(|| texts(project, "nozzle_volume_type"));
        flows.resize(preset.len(), String::new());
        for (nozzle, flow) in flows.iter_mut().enumerate() {
            if flow.is_empty() {
                let usual = usual.get(nozzle).filter(|usual| !usual.is_empty());
                *flow = usual.map_or(STANDARD, String::as_str).to_owned();
            }
        }
        let chosen = (set.processes.clone()).unwrap_or_else(|| all_processes(project));
        let (mut processes, slots) = split(chosen);
        processes.resize(preset.len(), String::new());
        let mut racks = (set.racks.clone()).unwrap_or_else(|| texts(project, RACKS));
        racks.resize(preset.len(), String::new());
        let lists = texts(Some(printer), "extruder_variant_list");
        let kinds: std::collections::BTreeSet<&str> = (lists.iter())
            .flat_map(|list| list.split(','))
            .map(str::trim)
            .filter(|kind| !kind.is_empty())
            .collect();
        let declared = texts(Some(printer), "printer_flow_support");
        Some(Self {
            own,
            flows,
            processes,
            slots,
            racks,
            // PrintConfig.cpp `support_different_extruders`.
            sides: preset.len() == 2 && kinds.len() > 1,
            high: if declared.iter().all(String::is_empty) {
                edge_config::variants::offers_high_flow(&lists)
            } else {
                declared.iter().any(|flow| flow == "high_flow")
            },
            preset,
        })
    }

    /// The nozzle size the plate's process has to be for; none where the
    /// printer preset's are in force ([`edge_engine::plate_nozzle`]).
    fn plate(&self) -> Option<f64> {
        let mut sizes = Settings::default();
        sizes.insert("nozzle_diameter", many(&self.preset));
        sizes.insert("nozzle_diameter_override", many(&self.own));
        edge_engine::plate_nozzle(&sizes).ok().flatten()
    }

    /// What each nozzle's rack holds; empty for one without a rack.
    fn places(&self, basis: &Basis) -> Vec<Vec<RackPlace>> {
        let mut read = Settings::default();
        for key in [
            "extruder_max_nozzle_count",
            "default_nozzle_volume_type",
            "extruder_rack_nozzle_diameter",
        ] {
            if let Some(value) = basis.printer().and_then(|printer| printer.get(key)) {
                read.insert(key, value.clone());
            }
        }
        // What a Hybrid extruder holds, as Bambu Studio counts it.
        let project = basis.project.as_deref();
        if let Some(counts) = project.and_then(|project| project.get("extruder_nozzle_stats")) {
            read.insert("extruder_nozzle_stats", counts.clone());
        }
        let sizes: Vec<f64> = (0..self.preset.len()).map(|at| self.size(at)).collect();
        read.insert("nozzle_diameter", many(&sizes));
        read.insert("nozzle_volume_type", many(&self.flows));
        read.insert(RACKS, many(&self.racks));
        edge_engine::rack_places(&read)
    }

    fn choice(&self) -> NozzleChoice {
        match self.sides {
            true => NozzleChoice::Sides,
            false => NozzleChoice::Tools(self.preset.len()),
        }
    }

    /// The place in the rack of nozzle `nozzle`, whose places are `places`,
    /// that `filament` (from 0) on that nozzle prints from: the slot it is
    /// put on, or the only one of its size and flow. None where the slice
    /// picks among several (NozzleStripModel.cpp
    /// `place_nozzle_strip_filaments` shows the first of them).
    fn place_of(
        &self,
        basis: &Basis,
        places: &[RackPlace],
        nozzle: usize,
        filament: usize,
    ) -> Option<usize> {
        let project = basis.project.as_deref();
        let pin = |project| edge_engine::rack_pins(project, filament + 1).pop();
        let (size, slot) = project.and_then(pin).unwrap_or_default();
        if slot > 0 {
            return Some(slot - 1);
        }
        let kind = project
            .and_then(|project| edge_engine::kind_pins(project, filament + 1).pop())
            .flatten();
        let size = if size > 0.0 { size } else { self.size(nozzle) };
        let thick = (numbers(project, "filament_diameter").get(filament)).is_some_and(|d| *d > 2.5);
        let takes = basis
            .printer()
            .map_or_else(Vec::new, |printer| edge_engine::rack_kinds(printer, nozzle));
        let mut fit = (places.iter().enumerate()).filter(|(_, place)| {
            let usual = takes.contains(&place.kind) || place.kind == self.flows[nozzle];
            (if thick { place.kind == THICK } else { usual })
                && (thick || same(place.size, size))
                && kind.is_none_or(|kind| kind == place.kind)
        });
        let (place, _) = fit.next()?;
        fit.next().is_none().then_some(place)
    }

    /// The flows a nozzle can be given, and those it has.
    fn offered(&self) -> Vec<String> {
        let mut flows = vec![STANDARD.to_owned()];
        if self.high {
            flows.push(HIGH_FLOW.to_owned());
        }
        for flow in &self.flows {
            if !flows.contains(flow) {
                flows.push(flow.clone());
            }
        }
        flows
    }

    /// The nozzle, from 1, each filament was put on by hand, else 0.
    fn by_hand(&self, basis: &Basis) -> Vec<usize> {
        let filaments = basis.filaments.max(1);
        match basis.project.as_deref() {
            Some(project) => set_nozzles(project, self.choice(), filaments),
            None => vec![0; filaments],
        }
    }

    fn size(&self, nozzle: usize) -> f64 {
        if self.own[nozzle] > 0.0 {
            self.own[nozzle]
        } else {
            self.preset[nozzle]
        }
    }

    /// The nozzle, from 0, each filament prints from; none for all of them
    /// where that is worked out while slicing.
    fn of_filaments(&self, basis: &Basis) -> Option<Vec<usize>> {
        let project = basis.project.as_deref();
        let mode = project.and_then(|project| project.text("filament_map_mode"));
        // PrintConfig.hpp `FilamentMapMode`.
        if self.sides && !matches!(mode, Some("Manual" | "Nozzle Manual")) {
            return None;
        }
        // What `process_extruder` reads.
        let mut read = Settings::default();
        for key in ["filament_map", "filament_nozzle_assignment"] {
            if let Some(value) = project.and_then(|project| project.get(key)) {
                read.insert(key, value.clone());
            }
        }
        if let Some(lists) = basis
            .printer()
            .and_then(|printer| printer.get("extruder_variant_list"))
        {
            read.insert("extruder_variant_list", lists.clone());
        }
        read.insert(
            "filament_diameter",
            many(&vec!["1.75"; basis.filaments.max(1)]),
        );
        Some(
            (0..basis.filaments.max(1))
                .map(|filament| {
                    edge_config::variants::process_extruder(&read, self.preset.len(), filament)
                })
                .collect(),
        )
    }

    /// Whether each filament prints at High Flow: as its nozzle does
    /// (BambuFlowSupport.cpp `slicing_flow_of_nozzle`), in a rack the place
    /// or the kind it is kept to. None where the slice shares the filaments
    /// out over nozzles that differ.
    fn high_flow(&self, basis: &Basis) -> Option<Vec<bool>> {
        let high = |flow: &str| matches!(flow, HIGH_FLOW | "E3D High Flow");
        let filaments = basis.filaments.max(1);
        let places = self.places(basis);
        let on = self.of_filaments(basis);
        let by_hand = self.by_hand(basis);
        let project = basis.project.as_deref();
        let pins = project.map(|project| edge_engine::rack_pins(project, filaments));
        let kinds = project.map(|project| edge_engine::kind_pins(project, filaments));
        (0..filaments)
            .map(|filament| {
                let nozzles: Vec<usize> = match (&on, by_hand.get(filament)) {
                    (Some(on), _) => vec![on[filament]],
                    (None, Some(side)) if *side > 0 => vec![side - 1],
                    _ => (0..self.preset.len()).collect(),
                };
                let (size, slot) = pins.as_ref().map_or((0.0, 0), |pins| pins[filament]);
                let kind = kinds.as_ref().and_then(|kinds| kinds[filament]);
                let mut flows = nozzles.into_iter().flat_map(|nozzle| {
                    let rack = &places[nozzle];
                    if let Some(place) = slot.checked_sub(1).and_then(|slot| rack.get(slot)) {
                        return vec![high(place.kind)];
                    }
                    let held: Vec<bool> = (rack.iter())
                        .filter(|place| size == 0.0 || same(place.size, size))
                        .filter(|place| kind.is_none_or(|kind| kind == place.kind))
                        .map(|place| high(place.kind))
                        .collect();
                    match held.is_empty() {
                        true => vec![high(&self.flows[nozzle])],
                        false => held,
                    }
                });
                let first = flows.next()?;
                flows.all(|flow| flow == first).then_some(first)
            })
            .collect()
    }

    /// A tile's label ("T1", "L") and what it is called ("T1", "Left").
    fn names(&self, nozzle: usize) -> (String, String) {
        match (self.sides, nozzle) {
            (true, 0) => ("L".into(), i18n::tr("Left")),
            (true, _) => ("R".into(), i18n::tr("Right")),
            (false, _) => {
                let name = format!("T{}", nozzle + 1);
                (name.clone(), name)
            }
        }
    }
}

/// What a filament map, a side and a tool assignment mean on a printer:
/// they are for another only where this is the same (NozzleProcess.cpp
/// `filament_routing_layout`).
pub(super) fn layout(printer: &Settings) -> (usize, Vec<String>, bool) {
    let shared = printer.flag("single_extruder_multi_material").ok();
    (
        printer.texts("nozzle_diameter").map_or(0, <[String]>::len),
        texts(Some(printer), "extruder_max_nozzle_count"),
        shared.flatten() == Some(true),
    )
}

/// How a filament is put on a nozzle of the project's printer by hand;
/// none on a printer with one.
pub(super) fn choice(choices: &Choices, basis: &Basis) -> Option<NozzleChoice> {
    Set::placed(choices, basis).map(|set| set.choice())
}

/// Whether nozzle `nozzle` (from 1) has the size, the kind (or both in one
/// place), or the slot a filament is to be pinned to in its rack.
pub(super) fn in_rack(
    choices: &Choices,
    basis: &Basis,
    nozzle: usize,
    size: f64,
    slot: usize,
    kind: Option<&str>,
) -> Result<(), String> {
    if size == 0.0 && slot == 0 && kind.is_none() {
        return Ok(());
    }
    let places = Set::placed(choices, basis).map(|set| set.places(basis));
    let rack = (places.unwrap_or_default().into_iter())
        .nth(nozzle.wrapping_sub(1))
        .unwrap_or_default();
    let there = match slot {
        0 => (rack.iter())
            .filter(|place| size == 0.0 || same(place.size, size))
            .any(|place| kind.is_none_or(|kind| kind == place.kind)),
        slot => slot <= rack.len(),
    };
    there
        .then_some(())
        .ok_or_else(|| format!("nozzle {nozzle} has no such place in a rack"))
}

/// A size in the page's list: "0.4".
fn shown(size: f64) -> String {
    format!("{}", (size * 1000.0).round() / 1000.0)
}

/// One nozzle in the summary: "0.4", or "0.6 HF" where its flow is not the
/// standard one (NozzleStripModel.cpp `strip_nozzle_text`,
/// `nozzle_flow_short`).
fn nozzle_text(size: f64, flow: &str) -> String {
    let short = match flow {
        "High Flow" => " HF",
        "TPU High Flow" => " TPU",
        THICK => " TPU285",
        "E3D High Flow" => " E3D",
        _ => "",
    };
    format!("{}{short}", shown(size))
}

/// What an extruder holds, for [`summary`].
enum Held {
    /// A nozzle of its own.
    One(String),
    /// The nozzles of its rack, one text for each.
    Rack(Vec<String>),
}

/// The nozzles in one line, for the sidebar's "Nozzles" line while it is
/// folded (NozzleStripModel.cpp `nozzle_strip_summary`): "L 0.4 · R 6 ×
/// 0.4", "T1-T4 0.4", "T1, T3-T4 0.4 · T2 0.6", a mixed rack "R 5 × 0.4,
/// 1 × 0.6 HF". Numbered tools with the same nozzle share an entry, also
/// where they are not neighbours; a side ("L", "R") has its own. `names`
/// is empty for one extruder alone, which has no name to show.
fn summary(names: &[String], numbered: bool, held: &[Held]) -> String {
    struct Part {
        tools: Vec<usize>,
        text: String,
        joins: bool,
    }
    let mut parts: Vec<Part> = Vec::new();
    for (tool, held) in held.iter().enumerate() {
        let (text, joins) = match held {
            Held::One(text) => (text.clone(), numbered),
            Held::Rack(nozzles) => {
                let mut kinds: Vec<(&str, usize)> = Vec::new();
                for nozzle in nozzles {
                    match kinds.iter_mut().find(|(text, _)| text == nozzle) {
                        Some((_, count)) => *count += 1,
                        None => kinds.push((nozzle, 1)),
                    }
                }
                let each: Vec<String> = (kinds.iter())
                    .map(|(text, count)| format!("{count} × {text}"))
                    .collect();
                let text = match each.is_empty() {
                    true => "-".to_owned(),
                    false => each.join(", "),
                };
                (text, false)
            }
        };
        match (parts.iter_mut()).find(|part| joins && part.joins && part.text == text) {
            Some(part) => part.tools.push(tool),
            None => parts.push(Part {
                tools: vec![tool],
                text,
                joins,
            }),
        }
    }
    let lines: Vec<String> = (parts.iter())
        .map(|part| {
            // Runs of neighbours are one range (`collapse_nozzle_strip_labels`).
            let runs: Vec<String> = (part.tools)
                .chunk_by(|a, b| a + 1 == *b)
                .filter_map(|run| {
                    let (first, last) = (names.get(run[0])?, names.get(*run.last()?)?);
                    Some(match run.len() {
                        1 => first.clone(),
                        _ => format!("{first}-{last}"),
                    })
                })
                .collect();
            match runs.is_empty() {
                true => part.text.clone(),
                false => format!("{} {}", runs.join(", "), part.text),
            }
        })
        .collect();
    lines.join(" · ")
}

impl Session {
    /// The sizes the model a project is on has presets for.
    fn variants(&self, choices: &Choices) -> Vec<(f64, String)> {
        let (Some(vendor), Some(machine), true) =
            (&choices.vendor, &choices.machine, choices.from_presets)
        else {
            return Vec::new();
        };
        let Some((model, _)) = self.located(vendor, machine) else {
            return Vec::new();
        };
        (model.machines.iter())
            .filter_map(|preset| Some((preset.variant.parse().ok()?, preset.variant.clone())))
            .collect()
    }

    /// The nozzles of a project for the Printer section (in `settled`):
    /// `tiles`, each with `label`, `name`, `size` in mm, `own` (the
    /// project's size, not the preset's), `flow`, and `filaments` (from 1)
    /// that print from it; the `sizes` and `flows` a tile offers; and
    /// `automatic`, whether filaments are put on nozzles while slicing;
    /// `sides`, whether they are left and right; and `by_hand`, the nozzle
    /// (from 1) each filament was put on by hand, else 0.
    /// `plate` is the size the plate's process has to be for where it is
    /// not the printer preset's, else null.
    /// Null for a printer with one nozzle.
    ///
    /// Each tile has a `process`: the `name` it prints with (null: the
    /// printer has none for its size, which a slice refuses), whether that
    /// is the `plate`'s, the one `picked` for its size, whether it was
    /// `chosen`, and what can be: the vendor's (`choices`), the person's
    /// (`user`), those kept `inside` the project, and the `favorites` among
    /// them. `layers` is the layer height of one chosen where that is not the
    /// plate's; the nozzle `lays` such layers if there is a finer one,
    /// else the plate's all the same. `mixed` says that the nozzles are of
    /// more than one size, or not of the preset's, and `by_hand_only` that
    /// no process but the plate's is printed until each filament is put on
    /// a nozzle by hand (with a rack), or with `mixed` nothing at all.
    ///
    /// A tile's `rack` is null for a nozzle that is the only one of its
    /// extruder, else `holds`, how many it can, `sizes` and `kinds`, those
    /// in it by slot, `takes`, the kinds a place may be of, and `filaments`,
    /// by slot those that print from it as far as that is known before
    /// slicing. `pins` says
    /// what of a rack each filament is pinned to: `size` and `kind` ("" for
    /// none) or `slot` (0 for none).
    pub(super) fn nozzles_json(&self, choices: &Choices, basis: &Basis) -> Value {
        let Some(set) = Set::placed(choices, basis) else {
            return Value::Null;
        };
        let on = set.of_filaments(basis);
        let by_hand = set.by_hand(basis);
        let count = set.preset.len();
        // NozzleOverride.cpp `nozzle_size_choices`.
        let mut sizes: Vec<f64> = vec![0.2, 0.4, 0.6, 0.8];
        sizes.extend(self.variants(choices).iter().map(|(size, _)| *size));
        sizes.extend(set.preset.iter().copied());
        sizes.extend((0..count).map(|nozzle| set.size(nozzle)));
        sizes.sort_by(f64::total_cmp);
        sizes.dedup_by(|a, b| same(*a, *b));
        let flows = set.offered();
        let edits = choices.nozzles.edits_in(basis);
        let holds = numbers(basis.printer(), "extruder_max_nozzle_count");
        let places = set.places(basis);
        let held: Vec<Held> = (0..count)
            .map(|nozzle| match holds.get(nozzle) {
                Some(holds) if *holds >= 2.0 => Held::Rack(
                    (places[nozzle].iter())
                        .map(|place| nozzle_text(place.size, place.kind))
                        .collect(),
                ),
                _ => Held::One(nozzle_text(set.size(nozzle), &set.flows[nozzle])),
            })
            .collect();
        sizes.extend(places.iter().flatten().map(|place| place.size));
        sizes.sort_by(f64::total_cmp);
        sizes.dedup_by(|a, b| same(*a, *b));
        // The filaments of each place, where that is known before slicing.
        let known = |nozzle: usize| -> Vec<Vec<usize>> {
            let mut on_place = vec![Vec::new(); places[nozzle].len()];
            for filament in 0..basis.filaments.max(1) {
                let here = match &on {
                    Some(on) => on.get(filament) == Some(&nozzle),
                    None => count == 1 || by_hand.get(filament) == Some(&(nozzle + 1)),
                };
                let place = here
                    .then(|| set.place_of(basis, &places[nozzle], nozzle, filament))
                    .flatten();
                if let Some(on) = place.and_then(|place| on_place.get_mut(place)) {
                    on.push(filament + 1);
                }
            }
            on_place
        };
        let rack = |nozzle: usize| {
            let holds = holds.get(nozzle).map_or(1, |holds| *holds as usize);
            let sizes: Vec<String> = places[nozzle].iter().map(|at| shown(at.size)).collect();
            let kinds: Vec<&str> = places[nozzle].iter().map(|at| at.kind).collect();
            let takes = basis
                .printer()
                .map(|printer| edge_engine::rack_kinds(printer, nozzle));
            (holds > 1).then(|| {
                json!({
                    "holds": holds, "sizes": sizes, "kinds": kinds, "takes": takes,
                    "filaments": known(nozzle),
                })
            })
        };
        let pins: Vec<Value> = basis
            .project
            .as_deref()
            .map(|project| {
                let count = basis.filaments.max(1);
                let kinds = edge_engine::kind_pins(project, count);
                edge_engine::rack_pins(project, count)
                    .into_iter()
                    .zip(kinds)
            })
            .into_iter()
            .flatten()
            .map(|((size, slot), kind)| {
                let size = if size > 0.0 {
                    shown(size)
                } else {
                    String::new()
                };
                json!({ "size": size, "slot": slot, "kind": kind.unwrap_or_default() })
            })
            .collect();
        // Null where it cannot be said (no profiles): said when slicing.
        let found = self.nozzle_offers(choices, basis).ok().flatten();
        let plate = match choices.from_presets {
            true => choices.process.clone(),
            false => (basis.project.as_deref())
                .and_then(|project| project.text("print_settings_id"))
                .map(str::to_owned),
        };
        let slot_names: Vec<String> = (set.slots.iter())
            .map(|slot| {
                slot.split_once('\n')
                    .map_or("", |(_, name)| name)
                    .to_owned()
            })
            .collect();
        let process_kind = edge_config::Kind::Process;
        let hidden = self.hidden_processes();
        let finest = (0..count)
            .map(|at| set.size(at))
            .fold(f64::INFINITY, f64::min);
        let plate_layers = settings::overrides(choices, basis)
            .settings
            .float("layer_height")
            .ok()
            .flatten()
            .or_else(|| {
                let (under, _) = basis.flows();
                under.float("layer_height").ok().flatten()
            });
        // The nozzles, then the other sizes of their racks.
        let places: Vec<(usize, f64)> = (found.as_ref())
            .map(|(nozzles, _)| nozzles.rack.clone())
            .unwrap_or_default();
        let none = String::new();
        let size_of = |place: usize| match place.checked_sub(count) {
            None => set.size(place),
            Some(at) => places[at].1,
        };
        let named = |place: usize| match place.checked_sub(count) {
            None => &set.processes[place],
            Some(at) => {
                let id = rack_size_id(places[at].0, places[at].1);
                (set.slots.iter())
                    .position(|slot| slot.split_once('\n').is_some_and(|(own, _)| own == id))
                    .map_or(&none, |at| &slot_names[at])
            }
        };
        let process = |nozzle: usize| -> Value {
            let Some(offer) = (found.as_ref()).and_then(|(_, offers)| offers.get(nozzle)) else {
                return Value::Null;
            };
            let named = named(nozzle);
            let chosen = offer.choices.contains(named) || offer.own.contains(named);
            let (inside, user): (Vec<&String>, Vec<&String>) =
                (offer.own.iter()).partition(|name| !self.is_users(process_kind, name));
            // One hidden in the Process manager is listed while chosen.
            let system: Vec<String> = (offer.choices.iter())
                .filter(|name| *name == named || !hidden.contains(*name))
                .cloned()
                .collect();
            let mine: Vec<String> = user.iter().map(|name| (*name).clone()).collect();
            let layers = chosen
                .then(|| self.layers_of(choices, basis, named))
                .flatten()
                .filter(|own| plate_layers.is_some_and(|plate| (own - plate).abs() > 1e-4));
            json!({
                "name": match (chosen, offer.plates) {
                    (true, _) => Some(named),
                    (false, true) => plate.as_ref(),
                    (false, false) => offer.picked.as_ref(),
                },
                "plate": offer.plates && !chosen,
                "picked": offer.picked,
                "chosen": chosen,
                "favorites": self.favorite_presets(process_kind, &system, &mine),
                "inside": inside,
                "user": user,
                "choices": system,
                "layers": layers,
                "lays": layers.is_some() && size_of(nozzle) > finest + 1e-3,
            })
        };
        let tiles: Vec<Value> = (0..count)
            .map(|nozzle| {
                let (label, name) = set.names(nozzle);
                // Shared out while slicing: those kept on it are known.
                let filaments: Vec<usize> = match &on {
                    Some(on) => on.iter().map(|on| on + 1).collect::<Vec<_>>(),
                    None => by_hand.clone(),
                }
                .iter()
                .enumerate()
                .filter(|(_, on)| **on == nozzle + 1)
                .map(|(filament, _)| filament + 1)
                .collect();
                json!({
                    "label": label,
                    "name": name,
                    "size": shown(set.size(nozzle)),
                    "own": set.own[nozzle] > 0.0,
                    "flow": set.flows[nozzle],
                    "filaments": filaments,
                    "rack": rack(nozzle),
                    "process": process(nozzle),
                    "edited": edits.get(&nozzle_id(nozzle)).is_some(),
                })
            })
            .collect();
        // The other sizes of the racks, each printing with a process of its
        // own.
        let rack_sizes: Vec<Value> = (places.iter().enumerate())
            .map(|(at, (on, size))| {
                let (label, name) = set.names(*on);
                json!({
                    "nozzle": on + 1,
                    "label": label,
                    "name": name,
                    "size": shown(*size),
                    "process": process(count + at),
                })
            })
            .collect();
        let names: Vec<String> = match set.alone() {
            true => Vec::new(),
            false => (0..count).map(|nozzle| set.names(nozzle).0).collect(),
        };
        json!({
            "tiles": tiles,
            "summary": summary(&names, !set.sides, &held),
            "rack_sizes": rack_sizes,
            "sizes": sizes.iter().map(|size| shown(*size)).collect::<Vec<_>>(),
            "flows": flows,
            "automatic": on.is_none(),
            "sides": set.sides,
            "alone": set.alone(),
            "thick": set.thick(basis),
            "by_hand": by_hand,
            "pins": pins,
            "plate": set.plate(),
            "mixed": found.as_ref().is_some_and(|(asked, _)| asked.mixed),
            "by_hand_only": found.as_ref().is_some_and(|(asked, _)| asked.by_hand_only),
        })
    }

    /// The flow of a printer's one nozzle (in `settled`, `nozzle_flow`): its
    /// `flow`, the `flows` it can have and the nozzle in short, `summary`.
    /// Null for a printer with several.
    pub(super) fn flow_json(choices: &Choices, basis: &Basis) -> Value {
        Set::any(choices, basis)
            .filter(|set| set.preset.len() == 1)
            .map_or(Value::Null, |set| {
                let summary = nozzle_text(set.size(0), &set.flows[0]);
                json!({ "flow": set.flows[0], "flows": set.offered(), "summary": summary })
            })
    }

    /// The layer height of a process that can be chosen for a nozzle.
    fn layers_of(&self, choices: &Choices, basis: &Basis, name: &str) -> Option<f64> {
        let project = basis.project.as_deref();
        let (vendor, _) = self.vendors_printer(choices, project)?;
        let shelf = self.shelf(&vendor).ok()?;
        let kind = edge_config::Kind::Process;
        let process = (self.resolve_in(&shelf, kind, name, &choices.inside)).ok()?;
        process.float("layer_height").ok().flatten()
    }

    /// The preset of a printer's model for nozzles of `size`.
    pub(super) fn variant_of_size(&self, vendor: &str, machine: &str, size: f64) -> Option<String> {
        let (model, _) = self.located(vendor, machine)?;
        (model.machines.iter())
            .find(|preset| preset.variant.parse().is_ok_and(|own| same(own, size)))
            .map(|preset| preset.name.clone())
    }

    /// A project's choices with processes made for its nozzles, the plate's
    /// and each nozzle's own, and what they are laid over: what is shown
    /// and sliced. Those that were not are changed in the project.
    pub(super) fn fitted(
        &self,
        id: u32,
        choices: Choices,
        file: Option<&super::File>,
    ) -> Result<(Choices, Basis), String> {
        let basis = self.basis(&choices, file)?;
        let (choices, basis) = match self.fit_plate_process(id, &choices, &basis) {
            Some(next) => {
                let basis = self.basis(&next, file)?;
                (next, basis)
            }
            None => (choices, basis),
        };
        let choices = self.fit_nozzle_processes(id, choices, &basis);
        Ok((choices, basis))
    }

    /// The process for the plate instead of the one it has, where that is
    /// made for another nozzle size than the project has fitted.
    fn plate_replacement(
        &self,
        choices: &Choices,
        basis: &Basis,
        nozzle: f64,
    ) -> Option<edge_engine::ProcessReplacement> {
        let profiles = self.profiles()?;
        // As the file or the presets have it, not as the engine changes it.
        let overrides = edge_engine::Overrides {
            profiles: None,
            ..settings::overrides(choices, basis)
        };
        let settled =
            edge_engine::settled(&basis.chosen, &overrides, basis.project.as_deref()).ok()?;
        let own = match choices.from_presets {
            true => self.persons_processes(choices, None),
            false => Vec::new(),
        };
        let looked = Looked {
            settings: (DECIDES.iter())
                .map(|key| settled.get(key).cloned())
                .collect(),
            profiles,
            nozzle,
            own,
            hidden: self.hidden_processes(),
        };
        if let Some((last, found)) = &*lock(&self.plates)
            && *last == looked
        {
            return found.clone();
        }
        let hidden = |name: &str| looked.hidden.contains(name);
        let found = edge_engine::plate_replacement(
            &settled,
            nozzle,
            &looked.profiles,
            &looked.own,
            &hidden,
        )
        .ok()
        .flatten();
        *lock(&self.plates) = Some((looked, found.clone()));
        found
    }

    /// Puts a process made for the nozzles in the place of the plate's
    /// that is not ([`plate_replacement`]), noting it in the project, and
    /// answers the choices then; none where nothing changes. Once the
    /// nozzles are as they were before, the process that was replaced comes
    /// back with what was set over it. A project sliced with its own
    /// settings stays on them: the engine lays the process over them, and
    /// it is said here.
    ///
    /// [`plate_replacement`]: Self::plate_replacement
    fn fit_plate_process(&self, id: u32, choices: &Choices, basis: &Basis) -> Option<Choices> {
        let set = Set::of(choices, basis)?;
        let before = {
            let state = lock(&self.state);
            state.projects[state.index_of(id)?].replaced.clone()
        };
        let plate = set.plate();
        // With the preset's sizes any process may be chosen: one is looked
        // for only where the one there was put or picked for others.
        let wanted = match (plate, &before) {
            (Some(nozzle), _) => Some(nozzle),
            (None, Some(_)) if choices.from_presets => set.preset.first().copied(),
            (None, _) => None,
        };
        let found = wanted.and_then(|nozzle| self.plate_replacement(choices, basis, nozzle));
        let mut next = choices.clone();
        let mut replaced = None;
        if let Some(mut by) = found {
            let over = choices.over.clone();
            let back = (before.as_ref()).filter(|was| same(was.by.made_for, by.nozzle));
            if !choices.from_presets {
                replaced = Some(Replaced { by, over });
            } else if let Some(was) = back {
                next.process = Some(was.by.from.clone());
                next.over.clone_from(&was.over);
                // Said where something the person did goes.
                if choices.process.as_ref() != Some(&was.by.to) || !over.is_empty() {
                    by.to.clone_from(&was.by.from);
                    replaced = Some(Replaced { by, over });
                }
            } else {
                next.process = Some(by.to.clone());
                next.over.clear();
                replaced = Some(match before {
                    // From one finer nozzle to the next: the first is what
                    // comes back.
                    Some(was) if was.by.to == by.from && over.is_empty() => {
                        by.from = was.by.from;
                        by.made_for = was.by.made_for;
                        Replaced { by, over: was.over }
                    }
                    _ => Replaced { by, over },
                });
            }
        } else if choices.from_presets {
            // It fits. What was replaced for these nozzles can still come
            // back, and is still said.
            let told = |was: &Replaced| {
                choices.process.as_ref() == Some(&was.by.to)
                    && wanted.is_some_and(|nozzle| same(nozzle, was.by.nozzle))
            };
            if plate.is_some() || before.as_ref().is_none_or(told) {
                return None;
            }
        }
        let mut state = lock(&self.state);
        let at = state.index_of(id)?;
        let project = &mut state.projects[at];
        // Changed since it was looked at: looked at again when next asked.
        if project.choices != *choices {
            return None;
        }
        project.replaced = replaced;
        if next == *choices {
            return None;
        }
        // What a project starts with is not a change to it.
        if project.baseline == project.choices {
            project.baseline = next.clone();
        }
        project.choices = next.clone();
        project.forget();
        Some(next)
    }

    /// The vendor and the preset of a project's printer; for one on the
    /// settings of its file, of the printer added that it names.
    fn vendors_printer(
        &self,
        choices: &Choices,
        project: Option<&Settings>,
    ) -> Option<(String, String)> {
        if choices.from_presets {
            return choices.vendor.clone().zip(choices.machine.clone());
        }
        let text = |key: &str| project.and_then(|project| project.text(key));
        let model = text("printer_model")?;
        let found = (self.installed().into_iter()).find(|added| added.model == model)?;
        let named = text("printer_settings_id").unwrap_or_default();
        let system = self.system_printer(named);
        let machine = match found.machines.iter().any(|preset| preset.name == system) {
            true => named.to_owned(),
            false => found.machines.first()?.name.clone(),
        };
        Some((found.vendor, machine))
    }

    /// The person's processes that can be chosen, and those kept inside the
    /// project, whole.
    fn persons_processes(&self, choices: &Choices, project: Option<&Settings>) -> Vec<OwnProcess> {
        let kind = edge_config::Kind::Process;
        let Some((vendor, machine)) = self.vendors_printer(choices, project) else {
            return Vec::new();
        };
        let Ok(shelf) = self.shelf(&vendor) else {
            return Vec::new();
        };
        let users = self.users();
        let inside = &choices.inside;
        let names: std::collections::BTreeSet<&str> = (users
            .of(kind)
            .filter(|preset| preset.visible))
        .map(|preset| preset.name.as_str())
        .chain(
            (inside.iter().filter(|preset| preset.kind == kind)).map(|preset| preset.name.as_str()),
        )
        .filter(|name| !shelf.knows(kind, name))
        .collect();
        let made_for = |settings: &Settings| -> Vec<String> {
            (texts(Some(settings), "compatible_printers").into_iter())
                .filter(|printer| !printer.is_empty())
                .map(|printer| self.system_printer(&printer))
                .collect()
        };
        (names.into_iter())
            .filter_map(|name| {
                let settings = self.resolve_in(&shelf, kind, name, inside).ok()?;
                let mut printers = made_for(&settings);
                if printers.is_empty()
                    && let Some(parent) = settings.text("inherits")
                    && let Ok(parent) = self.resolve_in(&shelf, kind, parent, inside)
                {
                    printers = made_for(&parent);
                }
                Some(OwnProcess {
                    name: name.to_owned(),
                    fits: self.fits_in(&shelf, kind, name, &machine, inside),
                    settings,
                    printers,
                })
            })
            .collect()
    }

    /// The person's processes named for the nozzles of a project, whole, as
    /// the slice is given them ([`edge_engine::Overrides::own_processes`]).
    pub(super) fn nozzles_own_processes(
        &self,
        choices: &Choices,
        project: Option<&Settings>,
    ) -> Vec<(String, Settings)> {
        let kind = edge_config::Kind::Process;
        let mut names = match &choices.nozzles.processes {
            Some(names) => names.clone(),
            None => all_processes(project),
        };
        for name in &mut names {
            if let Some((_, process)) = name.split_once('\n') {
                *name = process.to_owned();
            }
        }
        names.retain(|name| !name.is_empty());
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Vec::new();
        }
        let Some((vendor, _)) = self.vendors_printer(choices, project) else {
            return Vec::new();
        };
        let Ok(shelf) = self.shelf(&vendor) else {
            return Vec::new();
        };
        (names.into_iter())
            .filter(|name| !shelf.knows(kind, name))
            .filter_map(|name| {
                let settings = self.resolve_in(&shelf, kind, &name, &choices.inside).ok()?;
                Some((name, settings))
            })
            .collect()
    }

    /// What each nozzle can print with; none on a printer with one.
    fn nozzle_offers(
        &self,
        choices: &Choices,
        basis: &Basis,
    ) -> Result<Option<(NozzleProcesses, Vec<NozzleOffer>)>, String> {
        if Set::placed(choices, basis).is_none() {
            return Ok(None);
        }
        let Some(profiles) = self.profiles() else {
            return Err("there are no profiles to look in".into());
        };
        let overrides = settings::overrides(choices, basis);
        let settled = edge_engine::settled(&basis.chosen, &overrides, basis.project.as_deref())
            .map_err(|error| error.to_string())?;
        let Some(nozzles) = NozzleProcesses::of(&settled).map_err(|error| error.to_string())?
        else {
            return Ok(None);
        };
        let project = basis.project.as_deref();
        let offered = match self.vendors_printer(choices, project) {
            Some((vendor, machine)) => (self
                .shelf(&vendor)?
                .processes_for(&self.system_printer(&machine)))
            .into_iter()
            .map(str::to_owned)
            .collect(),
            None => Vec::new(),
        };
        let asked = Asked {
            profiles,
            nozzles,
            own: self.persons_processes(choices, project),
            offered,
        };
        if let Some((last, offers)) = &*lock(&self.offers)
            && *last == asked
        {
            return Ok(Some((asked.nozzles, offers.clone())));
        }
        let offers = (asked.nozzles)
            .offers(&asked.profiles, &asked.own, &|name| {
                asked.offered.iter().any(|offered| offered == name)
            })
            .map_err(|error| error.to_string())?;
        let nozzles = asked.nozzles.clone();
        *lock(&self.offers) = Some((asked, offers.clone()));
        Ok(Some((nozzles, offers)))
    }

    /// The choices without the processes of nozzles they no longer fit
    /// (another size or printer since, or a preset that is gone), and
    /// those; `None` when all fit.
    pub(super) fn fitting(
        &self,
        choices: &Choices,
        basis: &Basis,
    ) -> Option<(Choices, Vec<Dropped>)> {
        let set = Set::placed(choices, basis)?;
        if set.processes.iter().all(String::is_empty) && set.slots.is_empty() {
            return None;
        }
        let (nozzles, offers) = self.nozzle_offers(choices, basis).ok().flatten()?;
        let mut kept = set.processes.clone();
        let mut dropped = Vec::new();
        for (nozzle, name) in kept.iter_mut().enumerate() {
            let fits = (offers.get(nozzle))
                .is_some_and(|offer| offer.choices.contains(name) || offer.own.contains(name));
            if !name.is_empty() && !fits {
                dropped.push(Dropped {
                    nozzle: set.names(nozzle).1,
                    process: std::mem::take(name),
                });
            }
        }
        // Those of a rack's sizes, where it still holds them.
        let ids: Vec<String> = (nozzles.rack.iter())
            .map(|(on, size)| rack_size_id(*on, *size))
            .collect();
        for slot in &set.slots {
            let (id, name) = slot.split_once('\n').unwrap_or_default();
            let offer = (ids.iter().position(|own| own == id))
                .and_then(|at| offers.get(nozzles.sizes.len() + at));
            if offer.is_some_and(|offer| {
                offer
                    .choices
                    .iter()
                    .chain(&offer.own)
                    .any(|own| own == name)
            }) {
                kept.push(slot.clone());
            } else {
                dropped.push(Dropped {
                    nozzle: id.to_owned(),
                    process: name.to_owned(),
                });
            }
        }
        if dropped.is_empty() {
            return None;
        }
        let mut next = choices.clone();
        next.nozzles.processes = Some(stored(kept));
        Some((next, dropped))
    }

    /// Takes the processes off nozzles they no longer fit ([`fitting`]),
    /// noting each in the project, and answers the choices then.
    ///
    /// [`fitting`]: Self::fitting
    pub(super) fn fit_nozzle_processes(&self, id: u32, choices: Choices, basis: &Basis) -> Choices {
        let Some((next, dropped)) = self.fitting(&choices, basis) else {
            return choices;
        };
        let mut state = lock(&self.state);
        let Some(at) = state.index_of(id) else {
            return next;
        };
        let project = &mut state.projects[at];
        // Changed since it was looked at: looked at again when next asked.
        if project.choices != choices {
            return choices;
        }
        project.choices = next.clone();
        project.dropped = dropped;
        project.forget();
        keep_processes(&mut state, at);
        next
    }

    /// Lets go of every process chosen for a nozzle and every change to one
    /// ("Reset choices", "Use one process"; Tab.cpp `use_one_process`).
    /// Answers the project.
    pub(super) fn nozzle_processes_reset(&self, args: &Value) -> Result<Value, String> {
        let id = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].id
        };
        self.processes_put(id, Vec::new(), None)
    }

    /// Puts the processes chosen in a project, as a step that can be taken
    /// back, and keeps them with its printer. The changes made to the
    /// process of the nozzle they were chosen for, of every one with none
    /// given, go with it (PresetBundle.cpp `set_nozzle_process`).
    fn processes_put(
        &self,
        id: u32,
        processes: Vec<String>,
        nozzle: Option<&str>,
    ) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let at = state
            .index_of(id)
            .ok_or_else(|| format!("there is no project {id}"))?;
        let project = &mut state.projects[at];
        let before = project.choices.nozzles.processes.clone();
        let processes = Some(stored(processes));
        let mut edits = project.nozzle_edits();
        let going: Vec<(String, Settings)> = (edits.ids())
            .filter(|id| nozzle.is_none_or(|nozzle| *id == nozzle))
            .filter_map(|id| Some((id.to_owned(), edits.get(id)?.clone())))
            .collect();
        if before != processes || !going.is_empty() {
            for (id, _) in &going {
                edits.put(id, Settings::default());
            }
            let step = Processes {
                machine: printers::machine_of(project),
                processes: before,
                edits: going,
            };
            super::edit::push_nozzle_step(project, STEP, step);
            project.choices.nozzles.processes = processes;
            project.choices.nozzles.set_edits(&edits);
            project.dropped.clear();
            project.forget();
            keep_processes(&mut state, at);
        }
        Ok(state.projects[at].detail())
    }

    /// Sets one nozzle (`nozzle`, from 1) of a project: its `size` in mm,
    /// its `flow`, or both; or its `process`, by the preset's name, "" for
    /// the one picked for its size, with `size` that of what prints from
    /// this other size in its rack. Or every nozzle's size and flow at once
    /// (`nozzles`, a list in their order; the `rack` of one that has one),
    /// as the "Extruder settings" window gives them: one after another they
    /// could be all alike on the way, which picks another preset. Answers
    /// the project.
    pub(super) fn nozzle_set(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.choices.clone(), project.file.clone())
        };
        let basis = self.basis(&choices, file.as_deref())?;
        let mut set = Set::any(&choices, &basis).ok_or("the printer has one nozzle")?;
        let count = set.preset.len();
        if let Some(all) = args.get("nozzles") {
            let all = (all.as_array())
                .filter(|all| all.len() == count && count > 1)
                .ok_or_else(|| format!("nozzles is not a list of {count}"))?;
            let mut next = choices.nozzles.clone();
            for (nozzle, change) in all.iter().enumerate() {
                if let Some(rack) = change.get("rack") {
                    Self::rack_put(&mut next, &mut set, &basis, nozzle, rack, false)?;
                }
                Self::nozzle_put(&mut next, &mut set, &basis, nozzle, change)?;
            }
            return self.nozzles_fit(id, &choices, &basis, next, &set);
        }
        let holds = numbers(basis.printer(), "extruder_max_nozzle_count");
        let racked = holds.first().is_some_and(|holds| *holds >= 2.0) && args.get("rack").is_some();
        if count == 1 && args.get("flow").is_none() && args.get("process").is_none() && !racked {
            return Err("the printer has one nozzle".into());
        }
        let nozzle = (args.get("nozzle").and_then(Value::as_u64))
            .and_then(|number| usize::try_from(number).ok())
            .filter(|number| (1..=count).contains(number))
            .ok_or_else(|| format!("nozzle is not a number from 1 to {count}"))?
            - 1;
        if let Some(process) = args.get("process") {
            let process = process.as_str().ok_or("process is not a name")?;
            let Some((nozzles, mut offers)) = self.nozzle_offers(&choices, &basis)? else {
                return Err("the printer has one nozzle".into());
            };
            // Of the nozzle, or with a size of that other size in its rack.
            let size = args.get("size").and_then(Value::as_f64);
            let size = size.filter(|size| !same(*size, set.size(nozzle)));
            let place = match size {
                None => nozzle,
                Some(size) => (nozzles.rack.iter())
                    .position(|(on, own)| *on == nozzle && same(*own, size))
                    .map(|at| nozzles.sizes.len() + at)
                    .ok_or_else(|| format!("the rack holds no {size} mm nozzle"))?,
            };
            let offered = offers.swap_remove(place);
            let named = process.to_owned();
            if !named.is_empty()
                && !offered.choices.contains(&named)
                && !offered.own.contains(&named)
            {
                return Err(format!(
                    "\"{process}\" is not one of the processes for nozzle {}",
                    nozzle + 1
                ));
            }
            let mut processes = set.processes;
            let mut slots = set.slots;
            let tool = match size {
                None => {
                    process.clone_into(&mut processes[nozzle]);
                    nozzle_id(nozzle)
                }
                Some(size) => {
                    let tool = rack_size_id(nozzle, size);
                    slots.retain(|slot| slot.split_once('\n').is_none_or(|(own, _)| own != tool));
                    if !process.is_empty() {
                        slots.push(format!("{tool}\n{process}"));
                        slots.sort();
                    }
                    tool
                }
            };
            processes.extend(slots);
            return self.processes_put(id, processes, Some(&tool));
        }
        let mut next = choices.nozzles.clone();
        if let Some(rack) = args.get("rack") {
            Self::rack_put(&mut next, &mut set, &basis, nozzle, rack, false)?;
        }
        Self::nozzle_put(&mut next, &mut set, &basis, nozzle, args)?;
        self.nozzles_fit(id, &choices, &basis, next, &set)
    }

    /// Puts one nozzle's `size`, its `flow` or both into `next`, and into
    /// `set`, which the nozzle after it is set over. A size beside a `rack`
    /// is the rack's to say.
    fn nozzle_put(
        next: &mut Nozzles,
        set: &mut Set,
        basis: &Basis,
        nozzle: usize,
        change: &Value,
    ) -> Result<(), String> {
        if let Some(size) = change.get("size").filter(|_| change.get("rack").is_none()) {
            let size = (size.as_f64())
                .or_else(|| size.as_str()?.parse().ok())
                .filter(|size| plausible(*size))
                .ok_or_else(|| format!("{size} is no nozzle size"))?;
            // A rack set here that has not got the size: the places of the
            // size before take it.
            let places = set.places(basis).swap_remove(nozzle);
            let before = set.size(nozzle);
            set.own[nozzle] = if same(size, set.preset[nozzle]) {
                0.0
            } else {
                size
            };
            next.sizes = Some(set.own.clone());
            if !set.racks[nozzle].is_empty() && !places.iter().any(|at| same(at.size, size)) {
                let sizes: Vec<RackPlace> = (places.iter())
                    .map(|at| RackPlace {
                        size: if same(at.size, before) { size } else { at.size },
                        kind: at.kind,
                    })
                    .collect();
                set.racks[nozzle] = edge_engine::rack_text(&sizes, &set.flows[nozzle]);
                next.racks = Some(set.racks.clone());
            }
        }
        if change.get("flow").is_some() {
            let flow = needed(change, "flow")?;
            let offered = flow == STANDARD || (flow == HIGH_FLOW && set.high);
            if !offered && set.flows[nozzle] != flow {
                return Err(format!("the printer has no {flow} nozzle"));
            }
            flow.clone_into(&mut set.flows[nozzle]);
            next.flows = Some(set.flows.clone());
        }
        Ok(())
    }

    /// Puts the nozzles `next` on a project, whose printer follows them.
    fn nozzles_fit(
        &self,
        id: u32,
        choices: &Choices,
        basis: &Basis,
        mut next: Nozzles,
        set: &Set,
    ) -> Result<Value, String> {
        let count = set.preset.len();
        // All of one size the printer has a preset for: that preset, with
        // no size of the project's own. Not from a preset with changes,
        // nor one of the person's own.
        let sizes = Set::placed(
            &Choices {
                nozzles: next.clone(),
                ..choices.clone()
            },
            basis,
        )
        .map(|set| (0..count).map(|at| set.size(at)).collect::<Vec<f64>>())
        .unwrap_or_default();
        let one = sizes.first().copied().unwrap_or(0.0);
        if sizes.iter().all(|size| same(*size, one))
            && set.preset.iter().any(|preset| !same(*preset, one))
            && choices.printer_over.is_empty()
            && self.is_vendors(choices)
            && let Some((_, variant)) =
                (self.variants(choices).into_iter()).find(|(size, _)| same(*size, one))
        {
            next.sizes = Some(Vec::new());
            self.nozzles_put(id, next.clone())?;
            self.printer_select(&json!({ "project": id, "variant": variant }))?;
        }
        self.nozzles_put(id, next)?;
        let (choices, file) = {
            let state = lock(&self.state);
            let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
            let project = &state.projects[at];
            (project.choices.clone(), project.file.clone())
        };
        // A process no longer made for the nozzles is changed at once.
        self.fitted(id, choices, file.as_deref())?;
        let state = lock(&self.state);
        let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
        Ok(state.projects[at].detail())
    }

    /// Puts the sizes in a nozzle's rack, by slot, those left empty as 0 or
    /// null. The extruder's own size stays one of them, else becomes the
    /// first; its flow is that of the first nozzle of its size
    /// (NozzleStripModel.cpp `nozzle_strip_edit_set_rack`). `reported`: the
    /// printer has them, so one of a kind its presets have no values for
    /// is taken too (no filament is put on it when slicing).
    fn rack_put(
        next: &mut Nozzles,
        set: &mut Set,
        basis: &Basis,
        nozzle: usize,
        rack: &Value,
        reported: bool,
    ) -> Result<(), String> {
        let holds = numbers(basis.printer(), "extruder_max_nozzle_count");
        let holds = holds.get(nozzle).map_or(1, |holds| *holds as usize);
        if holds < 2 {
            return Err(format!("nozzle {} has no rack", nozzle + 1));
        }
        // Each a size, of the extruder's own flow, or a size and a kind,
        // "0.4:High Flow", "0.4:TPU285".
        let thick = set.thick(basis);
        let takes = basis
            .printer()
            .map_or_else(Vec::new, |printer| edge_engine::rack_kinds(printer, nozzle));
        let own_kind = edge_engine::rack_place(&format!("1:{}", set.flows[nozzle]), STANDARD)
            .map_or(STANDARD, |place| place.kind);
        let held = set.places(basis).swap_remove(nozzle);
        let mut sizes: Vec<RackPlace> = Vec::new();
        for size in rack.as_array().ok_or("rack is not a list")? {
            let text = match size {
                Value::Null => continue,
                Value::String(text) => text.clone(),
                size => size.to_string(),
            };
            if text.parse() == Ok(0.0) {
                continue;
            }
            match edge_engine::rack_place(&text, own_kind) {
                Some(place) if plausible(place.size) => {
                    let taken = reported
                        || takes.contains(&place.kind)
                        || thick && place.kind == THICK
                        || held.iter().any(|held| held.kind == place.kind);
                    if place.kind != own_kind && !taken {
                        return Err(format!("the rack takes no {} nozzle here", place.kind));
                    }
                    sizes.push(place);
                }
                _ => return Err(format!("{size} is no nozzle size")),
            }
        }
        // The extruder's own size is that of a nozzle for usual filament.
        let usual_one = |place: &RackPlace| takes.contains(&place.kind) || place.kind == own_kind;
        let first = (sizes.iter())
            .find(|place| usual_one(place))
            .ok_or("an extruder needs a nozzle")?
            .size;
        if sizes.len() > holds {
            return Err(format!("the rack holds {holds} nozzles"));
        }
        let mut own = set.own.clone();
        let mut size = set.size(nozzle);
        if !(sizes.iter()).any(|at| usual_one(at) && same(at.size, size)) {
            // One nozzle's size is its preset's.
            if set.alone() {
                return Err(format!(
                    "the rack needs a {} mm nozzle, the printer's size; \"Diameter\" changes that",
                    shown(size)
                ));
            }
            size = first;
            own[nozzle] = if same(size, set.preset[nozzle]) {
                0.0
            } else {
                size
            };
        }
        next.sizes = Some(own.clone());
        set.own = own;
        let flow = (sizes.iter())
            .find(|at| usual_one(at) && same(at.size, size))
            .map_or(own_kind, |at| at.kind);
        if flow != own_kind {
            flow.clone_into(&mut set.flows[nozzle]);
            next.flows = Some(set.flows.clone());
        }
        // What the printer's own comes to is not written.
        let mut plain = set.clone();
        plain.racks[nozzle].clear();
        let usual = plain.places(basis).swap_remove(nozzle);
        let is_usual = usual.len() == sizes.len()
            && (usual.iter().zip(&sizes)).all(|(a, b)| same(a.size, b.size) && a.kind == b.kind);
        let mut racks = set.racks.clone();
        racks[nozzle] = if is_usual {
            String::new()
        } else {
            edge_engine::rack_text(&sizes, flow)
        };
        set.racks.clone_from(&racks);
        next.racks = Some(racks);
        Ok(())
    }

    /// Whether the printer chosen is a vendor's, not the person's own nor
    /// one kept in the project.
    fn is_vendors(&self, choices: &Choices) -> bool {
        choices.machine.as_deref().is_some_and(|machine| {
            choices.from_presets
                && !self.is_users(edge_config::Kind::Machine, machine)
                && !self.is_inside_printer(machine, &choices.inside)
        })
    }

    /// Puts nozzles in a project and keeps them with its printer.
    fn nozzles_put(&self, id: u32, nozzles: Nozzles) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let at = state
            .index_of(id)
            .ok_or_else(|| format!("there is no project {id}"))?;
        let project = &mut state.projects[at];
        if project.choices.nozzles != nozzles {
            project.choices.nozzles = nozzles.clone();
            project.dropped.clear();
            project.forget();
        }
        let detail = project.detail();
        if let Some(machine) = printers::machine_of(project) {
            let list = |items: Vec<String>, none: &str| {
                (items.iter().any(|item| item != none && !item.is_empty())).then(|| items.join(","))
            };
            printers::keep(&mut state, |data| {
                let kept = data.printers.entry(machine).or_default();
                if let Some(sizes) = &nozzles.sizes {
                    let sizes = sizes.iter().map(f64::to_string).collect();
                    kept.nozzle_diameter_override = list(sizes, "0");
                }
                if let Some(flows) = &nozzles.flows {
                    kept.nozzle_volume_type = list(flows.clone(), STANDARD);
                }
                if let Some(racks) = &nozzles.racks {
                    kept.extruder_rack_nozzle_override =
                        (racks.iter().any(|rack| !rack.is_empty())).then(|| racks.join(";"));
                }
            });
        }
        Ok(detail)
    }
}

/// The processes a project names, for its nozzles and for its racks' sizes.
fn all_processes(project: Option<&Settings>) -> Vec<String> {
    let mut all = texts(project, PROCESSES);
    all.extend(texts(project, SLOTS));
    all
}

/// The nozzles' processes and those of their racks' sizes ("T2:0.6" and the
/// name on the next line), which are held in one list.
fn split(processes: Vec<String>) -> (Vec<String>, Vec<String>) {
    (processes.into_iter()).partition(|name| !name.contains('\n'))
}

/// The processes as they are held: none at all where none is chosen.
fn stored(processes: Vec<String>) -> Vec<String> {
    match processes.iter().all(String::is_empty) {
        true => Vec::new(),
        false => processes,
    }
}

/// Keeps the processes of a project's nozzles with its printer.
fn keep_processes(state: &mut State, at: usize) {
    let project = &state.projects[at];
    let processes = project.choices.nozzles.processes.clone();
    if let Some(machine) = printers::machine_of(project) {
        printers::keep(state, |data| {
            let kept = data.printers.entry(machine).or_default();
            kept.nozzle_process_presets = processes
                .filter(|processes| !processes.is_empty())
                .and_then(|processes| serde_json::to_string(&processes).ok());
        });
    }
}

/// Puts back the processes a step of the history carries, on the printer
/// they were chosen on, and answers what was there; on another they stay
/// in the step.
pub(super) fn swap_processes(state: &mut State, at: usize, step: Processes) -> Processes {
    let project: &mut Project = &mut state.projects[at];
    if printers::machine_of(project) != step.machine {
        return step;
    }
    let was = std::mem::replace(&mut project.choices.nozzles.processes, step.processes);
    let mut edits = project.nozzle_edits();
    let had = (step.edits.into_iter())
        .map(|(id, own)| {
            let now = edits.get(&id).cloned().unwrap_or_default();
            edits.put(&id, own);
            (id, now)
        })
        .collect();
    project.choices.nozzles.set_edits(&edits);
    project.dropped.clear();
    project.forget();
    keep_processes(state, at);
    Processes {
        machine: step.machine,
        processes: was,
        edits: had,
    }
}

impl Project {
    /// The settings its file carries.
    pub(super) fn underlying(&self) -> Option<&Settings> {
        (self.file.as_ref()).and_then(|file| file.model.underlying().map(|settings| &**settings))
    }

    /// The changes to single nozzles' processes.
    fn nozzle_edits(&self) -> NozzleEdits {
        self.choices.nozzles.edits_over(self.underlying())
    }
}

/// The nozzle's flow, and the filaments that print from it, from 1; none
/// while a slice shares them out.
pub(super) fn readers(
    choices: &Choices,
    basis: &Basis,
    nozzle: usize,
) -> Option<(String, Option<Vec<usize>>)> {
    let set = Set::of(choices, basis)?;
    let flow = set.flows.get(nozzle)?.clone();
    let filaments = set.of_filaments(basis).map(|on| {
        (on.iter().enumerate())
            .filter(|(_, on)| **on == nozzle)
            .map(|(filament, _)| filament + 1)
            .collect()
    });
    Some((flow, filaments))
}

/// What the page is told of the plate's process, where one was put in the
/// place of another (Plater.cpp `replace_incompatible_nozzle_processes`).
pub(super) fn replaced_json(project: &Project) -> Value {
    let on = |replaced: &&Replaced| {
        !project.choices.from_presets || project.choices.process.as_ref() == Some(&replaced.by.to)
    };
    (project.replaced.as_ref().filter(on)).map_or(Value::Null, |Replaced { by, .. }| {
        let why = i18n::fill(&i18n::tr("made for a %1% mm nozzle"), &[&shown(by.made_for)]);
        Value::String(i18n::fill(
            &i18n::tr("%1% process \"%2%\" was replaced by \"%3%\": %4%, not the %5% mm nozzle it prints with. The project's changes to it were dropped."),
            &[&i18n::tr("Plate"), &by.from, &by.to, &why, &shown(by.nozzle)],
        ))
    })
}

/// What the page is told of the processes taken off.
pub(super) fn dropped_json(project: &Project) -> Value {
    (project.dropped.iter())
        .map(|dropped| json!({ "nozzle": dropped.nozzle, "process": dropped.process }))
        .collect()
}

mod sync;
pub(super) use sync::{Synced, kind, swap_synced};

#[cfg(test)]
mod tests;
