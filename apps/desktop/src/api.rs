//! What the page can ask for, by name, with JSON in and JSON out. Nothing
//! here knows about Tauri: the window and the `--serve` mode both come
//! through [`Session::call`].
//!
//! A window holds several projects at once, as the reference's project
//! strip does (ProjectStrip.cpp, ProjectSessions.hpp): each has its file,
//! the plate it is on, the presets chosen for it, a slice of each plate
//! and where its Preview was left. One of them is the active one; a call
//! that names no project means that one. A slice runs on a thread of its
//! own for its project, so another project can be looked at, or sliced,
//! meanwhile.
//!
//! What the 3D views ask for is in [`scene`]. Its meshes and moves are too
//! large for JSON and are answered as bytes, through
//! [`Session::call_bytes`], which is `call` in every other way.

mod agent;
mod all_printers;
mod ams_sync;
mod arrange;
mod arrangement;
mod bake;
mod bambu_account;
mod bambu_ams;
mod bambu_lan;
mod bambu_objects;
mod bambu_store;
mod bringing;
mod calib;
mod clearances;
mod clipboard;
mod compare;
mod costs;
mod custom_models;
mod device;
mod edit;
mod emboss;
mod export;
mod facts;
mod filament_sync;
mod filaments;
mod file_colours;
mod flushing;
mod gcode_file;
mod gcode_pictures;
mod home;
mod image_fill;
mod image_objects;
mod image_trace;
mod layout;
mod library;
mod masses;
mod matching;
mod max_flow;
mod measure;
mod memory;
mod menu;
mod mesh;
mod mixed;
mod mobile_hub;
mod multiace_device;
mod multiace_preflight;
mod multiace_sync;
mod nozzles;
mod older_projects;
mod paint;
mod plate_towers;
mod prefs;
mod preset_files;
mod presets;
mod reloading;
mod reopening;
mod save;
mod scene;
mod sculpting;
mod sent;
mod setup;
mod shaping;
mod svg;
mod texture;
mod ticks;
mod touching;
mod zipped;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use edge_config::Settings;
use edge_engine::{
    BedType, Chosen, Gcode, Library, Model, Overrides, PlateInfo, Shelf, Sliced, Stage, Watcher,
};
use edge_extrusion::Role;
use edge_gcode::role_name;
use edge_geom::{Point2, unscaled};
use serde_json::{Value, json};

/// The most projects a window can be set to keep open (ProjectSessions.hpp
/// `max_max_open`): each one stays loaded, slices included. What it is set
/// to is [`State::max_open`].
pub const MAX_OPEN: usize = 16;

/// What a project that has no file yet goes by.
const UNTITLED: &str = "Untitled";

/// The longest note of where a Preview was left that is kept.
const LONGEST_VIEW: usize = 4096;

/// One window's worth of state: where the profiles are, the open projects.
pub struct Session {
    state: Mutex<State>,
    /// A model named when the app was started, for the page to open.
    startup: Option<PathBuf>,
    /// Whether each call is noted on standard error (`EDGE_DESKTOP_TRACE`).
    traced: bool,
    /// What the 3D views' calls keep between them.
    scene: scene::Cache,
    /// The slices that can be set against each other.
    compared: Mutex<compare::Store>,
    /// How little memory is asked about while slicing, in bytes.
    memory_floor: AtomicU64,
    /// What the head's room on a plate goes by, for the drags on it.
    rooms: Mutex<clearances::Rooms>,
    /// The plates' prime towers as last reckoned.
    plate_towers: Mutex<plate_towers::Towers>,
    /// Which nozzles a plate's filaments are kept off, as last worked out.
    arrangement: Mutex<Option<arrangement::Kept>>,
    /// What the objects weigh, as it was last summed.
    masses: Mutex<masses::Store>,
    /// The trees of the meshes last looked at for where they meet.
    touching: Mutex<touching::Store>,
    /// The painting tool that is open, and what it keeps of each mesh.
    paint: paint::Cache,
    /// "Cut"'s curved previews: the copy's parts made ready for them, the
    /// one under way (to stop), the last made.
    cut_preview: Mutex<edit::Previews>,
    /// The plates last written for Bambu Connect, by the URL that hands
    /// them over, until it is opened.
    handing: Mutex<Option<(String, print_history::Sending)>>,
    /// What writes the list of the sends, and the copies of the G-code.
    sent_list: sent::Sent,
    sent_folders: Arc<sent::Folders>,
    /// The mesh operation under way and the last result ("Simplify").
    mesh_jobs: Mutex<mesh::Jobs>,
    split_jobs: Mutex<split_to_fit::Jobs>,
    step: Mutex<step::Held>,
    /// The files being brought in, while they are asked about.
    bringing: Mutex<bringing::Held>,
    /// The fonts the Text tool offers, found once a run, and those read.
    fonts: Mutex<emboss::Fonts>,
    /// The SVG tool's last drawing.
    svg: svg::Last,
    /// The picture "Image to object" has open.
    image_objects: image_objects::Last,
    /// The features of the meshes "Measure" and "Assemble" looked at last.
    surfaces: measure::Known,
    /// Which triangles touch which, of the meshes "Lay on face" was over.
    around: edge_engine::Neighbours,
    /// What is known of the recent projects' files.
    recent_files: Arc<home::Looks>,
    /// The model files of Home's Library.
    library: Arc<library::Library>,
    /// The same for "Edit".
    looks: shaping::Known,
    /// The part that is being sculpted.
    hands: sculpting::Known,
    /// The layers of texture that were laid flat last.
    flats: texture::Known,
    /// "Bake fins..." or "Bake stabilizers..." under way, to stop it.
    baking: Mutex<Option<Arc<Work>>>,
    /// The picture chosen last for "Apply image fill".
    image_fill: image_fill::Chosen,
    /// The pictures of the file whose colours are asked about.
    seen: file_colours::Seen,
    /// The printers' connections and the files being sent to them.
    hosts: Hosts,
    /// Bambu Lab printers on the LAN, through the UltraNet bridge.
    bambu: bambu_lan::Bambu,
    /// The Snapmaker account.
    snapmaker: snapmaker_account::Snapmaker,
    /// The hub phones connect to.
    mobile_hub: mobile_hub::MobileHub,
    /// The weights being taken off the spools of the Spool Manager.
    spools: spoolman::Taking,
    /// What each printer's Device page has.
    /// Shared with the threads that ask the printers of "Printers".
    devices: Arc<device::Devices>,
    /// The language the page is shown in and the calls compose in.
    language: Mutex<Arc<i18n::Catalog>>,
    /// The processes last looked up for a printer's nozzles.
    offers: Mutex<nozzles::Offers>,
    plates: Mutex<nozzles::Plates>,
}

/// Sending to printers: each printer's connection, kept between runs, and
/// the upload queue.
struct Hosts {
    kept: Mutex<crate::hosts::kept::Kept>,
    queue: crate::hosts::queue::Queue,
    timeouts: crate::hosts::Timeouts,
    /// The multiACE print being checked, and the last one started.
    preflights: multiace_preflight::Preflights,
}

struct State {
    library: Option<Library>,
    shelves: HashMap<String, Arc<Shelf>>,
    /// Each vendor's printer models, read once and kept.
    catalogue: HashMap<String, Arc<Vec<edge_engine::PrinterModel>>>,
    /// What is kept between runs: the printers added, what was last used.
    store: store::Store,
    /// The person's own presets, and where they are kept.
    users: presets::Users,
    /// The open projects, in the order the strip shows them. Never empty.
    projects: Vec<Project>,
    /// The id of the project shown.
    active: u32,
    next_id: u32,
    /// How many filaments have been added with a colour of the reference's
    /// palette: the next takes the next colour, in whichever project, as
    /// the reference's counter runs for the whole window (Plater.cpp
    /// `get_next_color_for_filament`).
    next_colour: usize,
    /// "Align to Y axis" as set beside the Arrange button, with the
    /// printer it was set for; none for the printer's own
    /// ([`arrange`]).
    arrange_align: Option<(String, bool)>,
    /// Whether backups a run before this one left (Preferences'
    /// "Auto-Backup") are still to be offered back or let go: until they
    /// are, this run writes none of its own over them ([`prefs`]).
    backups_left: bool,
    /// Whether the favourites were followed through the vendors' renames
    /// this run (FavoriteFilamentsUI.cpp `fav_migrate_once`), by kind.
    favorites_migrated: [bool; 2],
    /// What the last max flowrate result saved changed, for its "Undo".
    max_flow_undo: Option<max_flow::Undo>,
    /// What "Copy" or "Cut" took last ([`clipboard`]).
    clipboard: Option<edge_engine::Copied>,
    /// Your own prices, rates and fees ("Costs").
    costs: costs::Held,
}

/// One open project.
struct Project {
    id: u32,
    /// What the strip shows it as.
    name: String,
    /// Its model as it stands; none for one that is new and empty.
    file: Option<Arc<File>>,
    /// Its model as it was opened: it is unsaved once the two differ.
    opened: Option<Arc<File>>,
    /// The edits made to its model, to take back, and those taken back.
    history: edit::History,
    /// What its plates have been through ("Print history"), outside undo.
    prints: print_history::Prints,
    /// Its own fees and markup ("Costs"), outside undo as well.
    pricing: costs::Kept,
    /// The plate it is on, by number; none for a file without plates.
    plate: Option<u32>,
    choices: Choices,
    /// The choices it was opened with: it is unsaved once they differ.
    baseline: Choices,
    /// Prepare or Preview, whichever it was last on.
    tab: &'static str,
    /// Where its Preview was left, as the page noted it.
    view: Value,
    /// Counts its slices, so a late answer is not taken for a new one.
    run: u64,
    /// Counts the changes to what it would be sliced with.
    changed: u64,
    /// Its slice, running or last run.
    work: Option<Arc<Work>>,
    /// The plates sliced, by number; 0 for a file without plates.
    results: BTreeMap<u32, Arc<Done>>,
    /// Of a G-code file opened to be looked at ([`gcode_file`]): what it
    /// holds of each plate, 0 for a bare `.gcode`; empty for any other.
    printed: BTreeMap<u32, Arc<gcode_file::Printed>>,
    /// Why a plate's slice failed, for the plates that did.
    failures: BTreeMap<u32, String>,
    /// What stands on each plate looked at, seen from above.
    footprints: HashMap<u32, Arc<Vec<Footprint>>>,
    /// The filament colours and flushing volumes kept with the printer it
    /// first got, for a model read later that has no settings of its own
    /// (PresetBundle.cpp `load_selections`): colours, matrix, vector.
    remembered: Option<printers::Lists>,
    /// The calibration it was made for, which each slice changes from
    /// layer to layer (`calib.rs`); let go when a model is added to it,
    /// as the reference's `load_files` lets it go. Not saved.
    calibration: Option<edge_engine::calib::CalibParams>,
    /// The filaments (interface, print) the support's top Z distance was
    /// kept for when setting it to 0 was offered: not asked again while
    /// the project is open.
    kept_gaps: BTreeSet<settings::Pair>,
    /// The processes last taken off nozzles they no longer fit: told until
    /// the nozzles are next set.
    dropped: Vec<nozzles::Dropped>,
    /// The plate's process last put in the place of one made for another
    /// nozzle size: told while the project is on it.
    replaced: Option<nozzles::Replaced>,
    /// The values of its file that were put to the installed presets' when
    /// it was opened, until they are kept or it is opened anew.
    put_back: Option<older_projects::PutBack>,
    /// Whether to say that it asks for the minimum layer time pause, which
    /// is no more; until that is put aside.
    removed_pause: bool,
    /// What of its G-code did not come with the installed profiles, as it
    /// was opened; until that is put aside.
    own_code: Option<Value>,
    /// The process settings the last change of printer took along.
    taken: printers::taken::Taken,
    /// The bed its model is laid out for: the printer's, from when it is
    /// first asked for ([`Session::on_its_bed`]).
    bed: Option<[f64; 4]>,
}

/// A project's model as it stands at one moment: as it was opened, or as
/// an edit left it. An edit makes another; this one is never changed, so
/// a slice that is running, and every step of the undo history, keeps the
/// one it has.
struct File {
    /// What it was opened from; none for one put together in the window.
    path: Option<PathBuf>,
    /// Its plates; empty for a bare model or a project without plates,
    /// which is sliced whole.
    plates: Vec<PlateInfo>,
    /// The filaments all of it prints in, by number from 1.
    used: Vec<usize>,
    /// The settings a project was saved with.
    settings: Option<Arc<Settings>>,
    /// The plates, the objects and where each copy stands.
    model: Model,
}

impl File {
    /// A model with what the page lists of it read off.
    fn of(model: Model) -> Self {
        Self {
            path: model.path().map(Path::to_owned),
            plates: model.plate_list(),
            used: model.filaments(),
            settings: model.settings().cloned(),
            model,
        }
    }

    /// What it goes by where a file is named: its own, else the name of a
    /// project that has none.
    fn named(&self) -> PathBuf {
        self.path.clone().unwrap_or_else(|| UNTITLED.into())
    }
}

/// The word a kind of preset goes by in the calls.
fn kind_word(kind: edge_config::Kind) -> &'static str {
    match kind {
        edge_config::Kind::Process => "process",
        edge_config::Kind::Filament => "filament",
        _ => "printer",
    }
}

/// What a project is sliced with, as chosen in its sidebar.
#[derive(Clone, Debug, Default, PartialEq)]
struct Choices {
    /// Presets chosen here, rather than the project's own settings.
    from_presets: bool,
    vendor: Option<String>,
    machine: Option<String>,
    process: Option<String>,
    /// A preset for filament 1, filament 2 and so on.
    filaments: Vec<String>,
    bed_type: Option<String>,
    /// The process settings set over the preset, each by the reference's
    /// name for it and as the pages show its value ([`settings`]).
    over: BTreeMap<String, String>,
    /// Each filament's own settings set over its preset, filament 1's
    /// first; nothing after the last filament with any.
    filament_over: Vec<BTreeMap<String, String>>,
    /// The printer settings set over its preset; an extruder's own as
    /// `key#n`, n from 0.
    printer_over: BTreeMap<String, String>,
    /// The presets kept inside the project ("Preset Inside Project"):
    /// read from its file, saved here, written with it. Each project has
    /// its own; they are found after the vendor's and the person's.
    inside: Vec<edge_engine::InsidePreset>,
    /// Where the flushing multiplier comes from.
    flushing: flushing::Multiplier,
    /// The size and flow of each nozzle, as set here.
    nozzles: nozzles::Nozzles,
}

impl Choices {
    /// Whether two sets of choices slice alike. Presets that are picked
    /// but not in use (the project's own settings are) do not count.
    fn settle_as(&self, other: &Choices) -> bool {
        let over = |choices: &Choices| {
            (
                choices.bed_type.clone(),
                choices.over.clone(),
                choices.filament_over.clone(),
                choices.printer_over.clone(),
                choices.nozzles.clone(),
            )
        };
        match (self.from_presets, other.from_presets) {
            (false, false) => over(self) == over(other),
            _ => self == other,
        }
    }

    fn json(&self) -> Value {
        // The four settings the page set before it had the process
        // pages, still told apart for what asks for them by these names.
        let number = |key: &str| {
            let value = self.over.get(key)?;
            let whole = value.parse::<u64>().ok().map(Value::from);
            whole.or_else(|| value.parse::<f64>().ok().map(Value::from))
        };
        json!({
            "source": if self.from_presets { "presets" } else { "project" },
            "vendor": self.vendor,
            "machine": self.machine,
            "process": self.process,
            "filaments": self.filaments,
            "bed_type": self.bed_type,
            // Those chosen here for each nozzle; the file's own are in `settled`.
            "nozzle_processes": self.nozzles.processes(),
            "nozzle_set": self.nozzles.told(),
            "layer_height": number("layer_height"),
            "first_layer_height": number("initial_layer_print_height"),
            "wall_loops": number("wall_loops"),
            "closing_radius": number("slice_closing_radius"),
            "over": self.over,
            "filament_over": self.filament_over,
            "printer_over": self.printer_over,
            "inside": self.inside.iter().map(|preset| json!({
                "kind": kind_word(preset.kind),
                "name": preset.name,
                "inherits": preset.inherits,
            })).collect::<Vec<_>>(),
        })
    }
}

/// A finished slice, and its G-code or why there is none.
struct Done {
    /// This slice's own number (`crossing`).
    number: u64,
    sliced: Sliced,
    gcode: Result<Gcode, String>,
    model: PathBuf,
    /// How the bed surface was settled when none was chosen.
    bed_type: BedType,
    /// Of a calibration's print: Preview's view of what it varies.
    view: Option<&'static str>,
    /// Whether its G-code says what its filament and the printer cost.
    prices: bool,
    /// What those are looked up by among your own costs, and what its fees
    /// count.
    named: costs::Named,
    counts: costs::Counts,
}

/// One object on a plate seen from above: its outline in mm where the
/// file puts it, and how high it stands.
struct Footprint {
    name: String,
    outline: Vec<[f64; 2]>,
    /// The least and greatest x and y.
    extent: [f64; 4],
    height: f64,
}

/// One slice of a project, as its thread and the calls share it.
struct Work {
    progress: Mutex<Progress>,
    cancel: AtomicBool,
    /// Whether it waits for an answer, as memory ran low.
    memory: memory::Guard,
}

#[derive(Clone, Default)]
struct Progress {
    run: u64,
    /// idle, slicing, done, failed or cancelled.
    state: &'static str,
    /// What is being done now.
    label: &'static str,
    /// How many of the steps have started, out of `STEPS`.
    step: usize,
    /// The plate being sliced, and which of how many it is.
    plate: Option<u32>,
    at: usize,
    of: usize,
    error: Option<String>,
}

/// Reading the model, the engine's stages, and writing the G-code.
const STEPS: usize = Stage::ALL.len() + 2;

struct Watch<'a>(&'a Work);

impl Watcher for Watch<'_> {
    fn stage(&self, stage: Stage) {
        let mut progress = lock(&self.0.progress);
        progress.label = stage.label();
        progress.step = 2 + Stage::ALL.iter().position(|s| *s == stage).unwrap_or(0);
    }

    fn cancelled(&self) -> bool {
        let called_off = || self.0.cancel.load(Ordering::Relaxed);
        while self.0.memory.waits() && !called_off() {
            std::thread::sleep(Duration::from_millis(50));
        }
        called_off()
    }
}

/// A lock that a panic elsewhere does not take away: what it guards is
/// plain data, still good to read.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn text<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn needed<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    text(args, key).ok_or_else(|| format!("{key} was not given"))
}

/// A whole number the call must carry.
fn whole(args: &Value, key: &str) -> Result<u64, String> {
    args.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("{key} was not given"))
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The system's language from the environment, for when the page gives
/// none: `LC_ALL`, `LC_MESSAGES`, then `LANG`, as the C library reads them.
fn system_language() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty() && value != "C" && value != "POSIX")
}

/// The profiles that came with the app (`tools/package.py`): in a Mac
/// bundle's `Resources`, else beside the program. The other resources
/// (fonts, calibration models, HMS texts) are found from them.
fn profiles_packed(program: &Path) -> Option<PathBuf> {
    let beside = program.parent()?;
    [
        beside.join("../Resources/resources/profiles"),
        beside.join("resources/profiles"),
    ]
    .into_iter()
    .find(|dir| dir.is_dir())
}

/// The profiles that came with the app, else those this build was made
/// beside, when they are still there: the reference's, in the repository.
fn profiles_beside() -> Option<PathBuf> {
    let packed = std::env::current_exe()
        .ok()
        .and_then(|program| profiles_packed(&program));
    let dir = packed.unwrap_or_else(|| {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/EdgeSlicer/resources/profiles")
    });
    // Windows would answer with a `\\?\` path, which its shell does not open.
    match dir.is_dir() {
        true if cfg!(windows) => Some(std::path::absolute(&dir).unwrap_or(dir)),
        true => Some(dir.canonicalize().unwrap_or(dir)),
        false => None,
    }
}

/// Two spellings of one file are one project: separators and, on Windows,
/// case do not count (ProjectSessions.hpp `normalized_path`).
fn normalized(path: &str, case_insensitive: bool) -> String {
    let mut out: String = path
        .chars()
        .map(|c| match c {
            '\\' => '/',
            c if case_insensitive => c.to_ascii_lowercase(),
            c => c,
        })
        .collect();
    while out.len() > 1 && out.ends_with('/') {
        out.pop();
    }
    out
}

/// What a file is shown as: its name without the folder and the last
/// extension (ProjectSessions.hpp `name_from_path`).
fn name_from_path(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(dot) if dot > 0 => name[..dot].to_owned(),
        _ => name.to_owned(),
    }
}

/// The slot a project is kept under for its plate.
fn slot(plate: Option<u32>) -> u32 {
    plate.unwrap_or(0)
}

/// The bed as the box around the corners of `printable_area`, each "XxY".
fn bed_of(settings: &Settings) -> Option<[f64; 4]> {
    let mut extent: Option<[f64; 4]> = None;
    for corner in settings.texts("printable_area")? {
        let (x, y) = corner.split_once('x')?;
        let (x, y): (f64, f64) = (x.trim().parse().ok()?, y.trim().parse().ok()?);
        let [min_x, min_y, max_x, max_y] = extent.unwrap_or([x, y, x, y]);
        extent = Some([min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y)]);
    }
    extent
}

/// How high a printer's settings let it print, in mm.
fn height_of(settings: &Settings) -> Option<f64> {
    settings.float("printable_height").ok().flatten()
}

mod crossing;
mod head_risk;
mod held;
pub mod i18n;
mod print_history;
mod print_host;
mod printers;
mod rack_request;
mod settings;
mod snapmaker_account;
mod split_to_fit;
mod spoolman;
mod step;
mod store;
mod towers;

/// The build plates the engine knows the bed temperature of, each with the
/// name the reference shows it by (PrintConfig.cpp `curr_bed_type`).
const PLATES: [(&str, &str); 6] = [
    ("Cool Plate", "Smooth Cool Plate"),
    ("Engineering Plate", "Engineering Plate"),
    ("High Temp Plate", "Smooth High Temp Plate"),
    ("Textured PEI Plate", "Textured PEI Plate"),
    ("Textured Cool Plate", "Textured Cool Plate"),
    ("Supertack Plate", "Cool Plate (SuperTack)"),
];

/// What a build plate is called, by its name in the settings.
fn plate_label(name: &str) -> &str {
    (PLATES.iter())
        .find(|(value, _)| *value == name)
        .map_or(name, |(_, label)| label)
}

/// A Snapmaker U1's plates, as the reference names them there
/// (`enum_labels_u1`).
const PLATES_U1: [(&str, &str); 4] = [
    ("Textured PEI Plate", "Textured PEI Plate"),
    ("High Temp Plate", "Smooth PEI Plate"),
    ("Graphic Effect Plate", "Graphic Effect Plate"),
    ("Cool Plate", "Cool Plate"),
];

/// A U1 that takes every plate (`enum_labels_ex`).
const PLATES_U1_ALL: [(&str, &str); 7] = [
    ("Cool Plate", "Smooth Cool Plate"),
    ("Engineering Plate", "Engineering Plate"),
    ("High Temp Plate", "Smooth PEI Plate"),
    ("Textured PEI Plate", "Textured PEI Plate"),
    ("Textured Cool Plate", "Textured Cool Plate"),
    ("Supertack Plate", "Cool Steel Plate"),
    ("Graphic Effect Plate", "Graphic Effect Plate"),
];

/// The build plates to choose from for a printer, whether there is a
/// choice at all, and the one in force when none is chosen: as the
/// reference's sidebar fills its "Bed type" list (Plater.cpp
/// `Sidebar::update_presets`). A printer that is not Bambu's, not a U1 and
/// does not say it takes several plates has its own default and no choice.
fn bed_types(printer: &Settings, vendor: Option<&str>, chosen: Option<&str>) -> Value {
    let plates = plates_for(printer, vendor);
    // A profile gives its default by name or by its number in the
    // reference's list (PrintConfig.hpp `BedType`), as `prepare` reads it.
    let default = match printer.text("default_bed_type").map(str::trim) {
        Some("1") => Some("Cool Plate"),
        Some("2") => Some("Engineering Plate"),
        Some("3") => Some("High Temp Plate"),
        Some("4") => Some("Textured PEI Plate"),
        Some("5") => Some("Textured Cool Plate"),
        Some("6") => Some("Graphic Effect Plate"),
        Some("7") => Some("Supertack Plate"),
        Some(name) if name.ends_with("Plate") => Some(name),
        _ => None,
    };
    let in_force = chosen
        .or(printer.text("curr_bed_type"))
        .or(default)
        .unwrap_or("Cool Plate");
    json!({
        "enabled": plates.enabled,
        "in_force": in_force,
        "choices": plates
            .offered
            .iter()
            .map(|(value, label)| json!({ "value": value, "label": label }))
            .collect::<Vec<_>>(),
    })
}

/// The plates a printer's "Bed type" list offers, and whether there is a
/// choice among them.
struct Plates {
    enabled: bool,
    /// A Snapmaker U1, which has plates of its own.
    u1: bool,
    /// The printer says it takes every plate (`support_multi_bed_types`).
    several: bool,
    offered: &'static [(&'static str, &'static str)],
}

impl Plates {
    /// Whether a plate may have this bed type of its own on the printer
    /// (PlateBedTypes.cpp `allowed_bed_types`): any, on a Bambu printer or
    /// one that takes several; a U1's own four on a U1; none on the rest.
    fn takes(&self, bed: &str) -> bool {
        match (self.enabled, self.u1 && !self.several) {
            (false, _) => false,
            (true, true) => matches!(
                bed,
                "Textured PEI Plate" | "High Temp Plate" | "Graphic Effect Plate" | "Cool Plate"
            ),
            (true, false) => true,
        }
    }
}

fn plates_for(printer: &Settings, vendor: Option<&str>) -> Plates {
    let model = printer.text("printer_model").unwrap_or_default();
    let name = printer.text("printer_settings_id").unwrap_or_default();
    let is_u1 = [model, name]
        .iter()
        .any(|text| text.contains("Snapmaker") && text.contains("U1"));
    let several = matches!(
        printer.text("support_multi_bed_types"),
        Some("1") | Some("true")
    );
    let is_bambu = vendor == Some("BBL") || model.starts_with("Bambu Lab");
    let offered: &'static [(&'static str, &'static str)] = match (is_u1, several) {
        (true, false) => &PLATES_U1,
        (true, true) => &PLATES_U1_ALL,
        (false, _) => &PLATES,
    };
    Plates {
        enabled: is_bambu || several || is_u1,
        u1: is_u1,
        several,
        offered,
    }
}

impl Project {
    fn new(id: u32, name: String) -> Self {
        Self {
            id,
            name,
            file: None,
            opened: None,
            history: edit::History::default(),
            prints: print_history::Prints::default(),
            pricing: costs::Kept::default(),
            plate: None,
            choices: Choices {
                from_presets: true,
                ..Choices::default()
            },
            baseline: Choices {
                from_presets: true,
                ..Choices::default()
            },
            tab: "prepare",
            view: json!({}),
            run: 0,
            changed: 0,
            work: None,
            results: BTreeMap::new(),
            printed: BTreeMap::new(),
            failures: BTreeMap::new(),
            footprints: HashMap::new(),
            remembered: None,
            calibration: None,
            kept_gaps: BTreeSet::new(),
            dropped: Vec::new(),
            replaced: None,
            put_back: None,
            removed_pause: false,
            own_code: None,
            taken: printers::taken::Taken::default(),
            bed: None,
        }
    }

    /// Whether what was chosen for it, or done to its model, since it was
    /// opened would be lost.
    fn dirty(&self) -> bool {
        let edited = match (&self.file, &self.opened) {
            (Some(now), Some(opened)) => !Arc::ptr_eq(now, opened),
            (None, None) => false,
            _ => true,
        };
        edited
            || self.prints.unsaved()
            || self.pricing.unsaved()
            || !self.choices.settle_as(&self.baseline)
    }

    /// New, empty and untouched: opening a file takes its place.
    fn blank(&self) -> bool {
        // An empty model that only took what was kept with its printer
        // (its colours) is still empty.
        let empty = self
            .file
            .as_ref()
            .is_none_or(|file| file.path.is_none() && file.model.objects().is_empty());
        empty && !self.dirty()
    }

    /// Nothing is in it: no file, or a model without objects or plates,
    /// which only holds what was kept with its printer (its colours).
    fn empty(&self) -> bool {
        self.file
            .as_ref()
            .is_none_or(|file| file.model.objects().is_empty() && file.plates.is_empty())
            && !self.preview_only()
    }

    /// A G-code file, or a sliced file without objects: there is nothing
    /// to prepare in it (Plater.hpp `only_gcode_mode`,
    /// `using_exported_file`).
    fn preview_only(&self) -> bool {
        !self.printed.is_empty()
    }

    /// Whether there is something in Preview of a plate.
    fn has_print(&self, plate: Option<u32>) -> bool {
        let plate = slot(plate);
        self.results.contains_key(&plate) || self.printed.contains_key(&plate)
    }

    fn slicing(&self) -> bool {
        self.work
            .as_ref()
            .is_some_and(|work| lock(&work.progress).state == "slicing")
    }

    /// The slots of the plates that hold something to print.
    fn sliceable(&self) -> Vec<Option<u32>> {
        match &self.file {
            None => Vec::new(),
            Some(_) if self.empty() || self.preview_only() => Vec::new(),
            Some(file) if file.plates.is_empty() => vec![None],
            Some(file) => file
                .plates
                .iter()
                .filter(|plate| !plate.filaments.is_empty())
                .map(|plate| Some(plate.id))
                .collect(),
        }
    }

    /// Puts a file in it, on the file's first plate and with nothing sliced.
    fn load(&mut self, file: Arc<File>) {
        self.name = name_from_path(&shown(&file.named()));
        // Plate 1, as the engine takes when none is named; else the first.
        self.plate = file
            .plates
            .iter()
            .find(|plate| plate.id == 1)
            .or(file.plates.first())
            .map(|plate| plate.id);
        self.choices.from_presets = file.settings.is_none();
        // The presets the file keeps inside it are this project's alone
        // (PresetBundle.cpp `load_project_embedded_presets`); those of the
        // project it replaces go (`reset_project_embedded_presets`).
        self.choices.inside = file.model.inside_presets().0;
        // A model without settings of its own takes the colours and
        // flushing volumes kept with the printer, as the reference's
        // project settings hold them when a model is added.
        let file = match &self.remembered {
            Some(lists) => {
                let mut model = file.model.clone();
                if lists.give(&mut model) {
                    Arc::new(File {
                        path: file.path.clone(),
                        ..File::of(model)
                    })
                } else {
                    file
                }
            }
            None => file,
        };
        // A project's own bed type is in force until another is chosen
        // for it: the one that went with the printer the empty project
        // was on is not a choice made for this file. Nor are its nozzles.
        if file.settings.is_some() {
            self.choices.bed_type = None;
            self.choices.nozzles = nozzles::Nozzles::default();
        }
        self.dropped.clear();
        self.replaced = None;
        // Where a project's objects stand is on the bed of its own printer.
        self.bed = file.settings.as_deref().and_then(bed_of);
        self.baseline = self.choices.clone();
        self.prints = print_history::Prints::of(&file.model);
        // A model put into a new project leaves that its fees.
        let own = file.model.pricing();
        if own.is_some() || file.settings.is_some() {
            self.pricing = costs::Kept::of(own);
        }
        self.opened = Some(file.clone());
        self.file = Some(file);
        self.history = edit::History::default();
        self.tab = "prepare";
        self.view = json!({});
        self.footprints.clear();
        self.forget();
    }

    /// Lets go of every slice: what it would be sliced with has changed.
    fn forget(&mut self) {
        self.changed += 1;
        if let Some(work) = &self.work {
            work.cancel.store(true, Ordering::Relaxed);
        }
        self.results.clear();
        self.failures.clear();
    }

    /// How many filaments it has: as many as its settings describe, at
    /// least the highest anything prints in (`Model::filament_count`).
    fn filament_count(&self) -> usize {
        self.file
            .as_ref()
            .map_or(1, |file| file.model.filament_count())
    }

    /// One line of the strip.
    fn tile(&self) -> Value {
        let sliceable = self.sliceable();
        json!({
            "id": self.id,
            "name": self.name,
            "path": self.file.as_ref().and_then(|file| file.path.as_deref()).map(shown),
            "dirty": self.dirty(),
            "empty": self.empty(),
            "preview_only": self.preview_only(),
            "plate": self.plate,
            "tab": self.tab,
            // Counts the edits to its model, for what is drawn of it.
            "revision": self.history.revision(),
            "changed": self.changed,
            "slicing": self.slicing(),
            // Asked or told while it is sliced, as memory runs low.
            "memory": (self.work.as_ref().filter(|_| self.slicing()))
                .map_or(Value::Null, |work| work.memory.said()),
            "run": self.run,
            "plates_with_objects": sliceable.len(),
            "plates_sliced": sliceable
                .iter()
                .filter(|plate| self.results.contains_key(&slot(**plate)))
                .count(),
            // What was put to the presets' values as it was opened.
            "put_back": self.put_back.as_ref().map(older_projects::PutBack::said),
            "removed_pause": self.removed_pause.then(older_projects::removed_pause),
            "own_code": &self.own_code,
        })
    }

    /// Everything the page shows of it.
    fn detail(&self) -> Value {
        let file = self.file.as_deref();
        let settings = file.and_then(|file| file.settings.as_deref());
        let named = |key: &str| settings.and_then(|settings| settings.text(key));
        let plates: Vec<Value> = file
            .map(|file| {
                file.plates
                    .iter()
                    .map(|plate| {
                        let held = file
                            .model
                            .plates()
                            .iter()
                            .find(|held| held.id() == plate.id);
                        let own = held.map(|held| held.settings()).unwrap_or_default();
                        json!({
                            "id": plate.id,
                            "name": plate.name,
                            "filaments": plate.filaments,
                            "objects": plate.objects,
                            "sliced": self.has_print(Some(plate.id)),
                            "failed": self.failures.get(&plate.id),
                            "locked": held.is_some_and(|held| held.locked()),
                            // For its history's icon: green once it was sent.
                            "was_sent": self.prints.was_sent(held.map(|held| held.key())),
                            // What it sets for itself ("Customize current
                            // plate"), and whether it sets anything
                            // (PartPlate.cpp `render_icons`,
                            // `has_plate_settings`).
                            "own": edit::plate_settings_json(&own),
                            "customized": own != edge_engine::PlateSettings::default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut detail = self.tile();
        let more = json!({
            "file": file
                .and_then(|file| file.path.as_deref())
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy()),
            "plates": plates,
            // A file without plates is sliced whole, under plate 0.
            "sliced": self.has_print(self.plate),
            "failed": self.failures.get(&slot(self.plate)),
            "has_settings": settings.is_some(),
            // The filaments all of it prints in, by number from 1.
            "used": file.map_or(vec![1], |file| file.used.clone()),
            "filament_count": self.filament_count(),
            // Each filament's colour; none for a model with no settings
            // whose filaments were never changed.
            // Those of its mixed filaments come after, by number.
            "colours": file.and_then(|file| {
                file.model.underlying().map(|_| mixed::colours(&file.model))
            }),
            "mixed": file.map_or_else(Vec::new, |file| mixed::listed(&file.model)),
            // The nozzle each was put on by hand, and the map made of it: when
            // it changes, the nozzles' tiles do.
            "placed": file.and_then(|file| file.model.underlying()).map(|held| {
                [
                    "filament_nozzle_assignment", "filament_side_pin", "filament_map_mode",
                    "filament_map", "filament_rack_nozzle_diameter", "filament_rack_nozzle_slot",
                    "filament_volume_map",
                ]
                    .map(|key| held.get(key).map(|value| edge_config::serialized(key, value)))
            }),
            // The presets the file names itself as saved with.
            "saved": {
                "printer": named("printer_settings_id"),
                "process": named("print_settings_id"),
                "filaments": settings.and_then(|settings| settings.texts("filament_settings_id")),
            },
            "choices": self.choices.json(),
            "view": self.view,
            "edit": self.history.marks(),
            "status": status_of(self),
        });
        if let (Some(detail), Value::Object(more)) = (detail.as_object_mut(), more) {
            detail.extend(more);
        }
        detail
    }
}

fn status_of(project: &Project) -> Value {
    let progress = match &project.work {
        Some(work) => lock(&work.progress).clone(),
        None => Progress {
            state: "idle",
            ..Progress::default()
        },
    };
    json!({
        "project": project.id,
        "run": progress.run,
        "state": progress.state,
        "label": progress.label,
        "step": progress.step,
        "steps": STEPS,
        "plate": progress.plate,
        "at": progress.at,
        "of": progress.of,
        "error": progress.error,
    })
}

impl State {
    fn index_of(&self, id: u32) -> Option<usize> {
        self.projects.iter().position(|project| project.id == id)
    }

    fn active_index(&self) -> usize {
        self.index_of(self.active).unwrap_or(0)
    }

    /// The project a call is about: the one it names, else the active one.
    fn target(&self, args: &Value) -> Result<usize, String> {
        match args.get("project").filter(|id| !id.is_null()) {
            None => Ok(self.active_index()),
            Some(id) => id
                .as_u64()
                .and_then(|id| self.index_of(u32::try_from(id).ok()?))
                .ok_or_else(|| format!("there is no project {id}")),
        }
    }

    /// The project holding this file, whichever way its path is spelled.
    fn holding(&self, path: &Path) -> Option<u32> {
        let key = normalized(&shown(path), cfg!(windows));
        self.projects
            .iter()
            .find(|project| {
                project
                    .file
                    .as_ref()
                    .and_then(|file| file.path.as_deref())
                    .is_some_and(|held| normalized(&shown(held), cfg!(windows)) == key)
            })
            .map(|project| project.id)
    }

    /// "Untitled", then "Untitled 2", "Untitled 3": the lowest number no
    /// open project shows (ProjectSessions.hpp `next_untitled_name`).
    fn untitled(&self) -> String {
        let taken = |name: &str| self.projects.iter().any(|project| project.name == name);
        if !taken(UNTITLED) {
            return UNTITLED.to_owned();
        }
        (2..)
            .map(|number| format!("{UNTITLED} {number}"))
            .find(|name| !taken(name))
            .expect("some number is free")
    }

    /// A new project right after the active one, shown at once, on the
    /// printer of the project it was started from.
    fn add(&mut self, name: String) -> usize {
        let from = self.active_index();
        let mut project = Project::new(self.next_id, name);
        self.next_id += 1;
        let started_from = &self.projects[from].choices;
        // The bed type goes with the printer: the one the project it was
        // started from is on, or for one sliced with its own settings the
        // one last used with that printer.
        let bed_type = if started_from.from_presets {
            started_from.bed_type.clone()
        } else {
            started_from
                .machine
                .as_ref()
                .and_then(|machine| self.store.data.printers.get(machine))
                .and_then(|kept| kept.bed_type.clone())
        };
        project.choices = Choices {
            from_presets: true,
            vendor: started_from.vendor.clone(),
            machine: started_from.machine.clone(),
            process: started_from.process.clone(),
            filaments: started_from.filaments.clone(),
            bed_type,
            ..Choices::default()
        };
        let machine = project.choices.machine.clone();
        if let Some(machine) = &machine {
            project.choices.flushing = flushing::Multiplier::of_printer(self, machine);
            project.choices.nozzles = nozzles::Nozzles::of_printer(self, machine);
        }
        project.baseline = project.choices.clone();
        self.active = project.id;
        self.projects.insert(from + 1, project);
        // A new project starts with what was kept with its printer, as the
        // reference's project settings do.
        if let Some(machine) = machine {
            printers::give_remembered(self, from + 1, &machine);
        }
        from + 1
    }

    /// How many projects stay open ("Maximum open projects").
    fn max_open(&self) -> usize {
        prefs::number(&self.store.data.prefs, prefs::OPEN_PROJECTS)
            .map_or(MAX_OPEN, |most| most as usize)
            .clamp(2, MAX_OPEN)
    }

    /// The strip: every open project in order, and which is shown.
    fn listing(&self) -> Value {
        json!({
            "active": self.active,
            "max_open": self.max_open(),
            "projects": self.projects.iter().map(Project::tile).collect::<Vec<_>>(),
        })
    }

    /// The strip, with something more to say about the call just answered.
    fn listing_with(&self, more: Value) -> Value {
        let mut listing = self.listing();
        if let (Some(listing), Value::Object(more)) = (listing.as_object_mut(), more) {
            listing.extend(more);
        }
        listing
    }
}

/// Reads a model file for a project: its plates, what each holds and the
/// settings it was saved with.
fn read(path: &Path) -> Result<File, String> {
    Ok(File::of(
        Model::open_in_window(path).map_err(|e| e.to_string())?,
    ))
}

/// What stands on a plate, seen from above, where the model has it.
fn footprints(file: &File, plate: Option<u32>) -> Result<Vec<Footprint>, String> {
    // An empty plate has nothing standing on it, which is no fault.
    let empty = |id| {
        let plates = file.model.plate_list();
        (plates.iter()).any(|plate| plate.id == id && plate.objects.is_empty())
    };
    if file.model.objects().is_empty() || plate.is_some_and(empty) {
        return Ok(Vec::new());
    }
    let loaded = match file.model.place(plate) {
        Ok(loaded) => loaded,
        Err(error) => {
            // All the file has on the plate may stand wholly off it.
            let bed = (file.settings.as_deref()).and_then(edge_engine::Bed::in_settings);
            let strays = plate.map_or(0, |id| file.model.strays(bed.as_ref(), id).len());
            return match strays {
                0 => Err(error.to_string()),
                _ => Ok(Vec::new()),
            };
        }
    };
    // A project's objects each by itself; a bare model is one.
    let solids: Vec<_> = match loaded.objects.as_slice() {
        [] => loaded.bodies.iter().map(|body| &body.solid).collect(),
        objects => objects.iter().collect(),
    };
    let names = match loaded.objects.as_slice() {
        [] => &[],
        _ => loaded.labels.as_slice(),
    };
    let mm = |units| (unscaled(units) * 1e3).round() / 1e3;
    Ok(solids
        .iter()
        .enumerate()
        .filter_map(|(at, solid)| {
            let (low, high) = solid.bounds()?;
            let hull = edge_geom::convex_hull(
                solid
                    .vertices
                    .iter()
                    .map(|vertex| Point2::from_mm(vertex[0].into(), vertex[1].into())),
            );
            Some(Footprint {
                name: names
                    .get(at)
                    .map_or(String::new(), |label| label.name.clone()),
                outline: hull
                    .points
                    .iter()
                    .map(|point| [mm(point.x), mm(point.y)])
                    .collect(),
                extent: [low[0].into(), low[1].into(), high[0].into(), high[1].into()],
                height: f64::from(high[2]),
            })
        })
        .collect())
}

/// Why a plate was not sliced, in the page's language where the engine
/// tells what it refused, with the settings called what their pages do.
fn refused(error: &edge_engine::Failure) -> String {
    match error.downcast_ref::<edge_engine::Refusal>() {
        Some(refusal) => refusal.said_in(&i18n::tr, &settings::label),
        None => error.to_string(),
    }
}

/// Slices one plate of a model as it stands and writes its G-code.
fn slice_plate(
    file: &File,
    plate: Option<u32>,
    chosen: &Chosen,
    overrides: &Overrides,
    prices: bool,
    named: &costs::Named,
    work: &Work,
) -> Result<Done, edge_engine::Failure> {
    let loaded = file.model.place_for(plate, chosen, overrides)?;
    // A calibration's own for this plate ("PA Pattern" draws round the
    // handles standing on it).
    let placed;
    let overrides = match &overrides.calibration {
        Some(calibration) => {
            placed = Overrides {
                calibration: Some(calibration.on_plate(&file.model, plate)),
                ..overrides.clone()
            };
            &placed
        }
        None => overrides,
    };
    let job = edge_engine::prepare(loaded, chosen, overrides)?;
    let bed_type = job.bed_type.clone();
    let sliced = edge_engine::slice(job, &Watch(work))?;
    {
        let mut progress = lock(&work.progress);
        progress.label = "Writing G-code";
        progress.step = STEPS;
    }
    let gcode = sliced
        .gcode_with(&edge_engine::timestamp(), prices)
        .map_err(|e| e.to_string());
    Ok(Done {
        view: (overrides.calibration.as_ref())
            .and_then(|calibration| calib::view(calibration.mode)),
        number: crossing::next_slice(),
        sliced,
        gcode,
        model: file.named(),
        bed_type,
        prices,
        named: named.clone(),
        counts: costs::Counts::of(&file.model, plate),
    })
}

/// A number the person set over the presets, or none to leave it to them.
fn over(args: &Value, key: &str, least: f64) -> Result<Option<Option<f64>>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => match value.as_f64() {
            Some(number) if number.is_finite() && number >= least => Ok(Some(Some(number))),
            _ => Err(format!("{key} cannot be {value}")),
        },
    }
}

/// What the person is told of an excluded bed area that a project came with
/// and that says nothing (Plater.cpp l.16918).
fn excluded_notice() -> Value {
    let wrong = i18n::tr(
        "The excluded bed area is invalid. It must be a simple, non-self-intersecting polygon.",
    );
    let gone = i18n::tr(
        "The invalid area has been removed, so please define it again using a valid polygon.",
    );
    json!({ "title": i18n::tr("Error"), "text": format!("{wrong}\n{gone}") })
}

impl Session {
    /// A session that keeps its settings where this user's are kept. A
    /// test build keeps them for the run only, so no test reads or
    /// writes the settings of whoever runs it.
    pub fn new(startup: Option<PathBuf>) -> Self {
        let settings = if cfg!(test) {
            None
        } else {
            store::default_dir()
        };
        Self::with_settings(startup, settings)
    }

    /// A session that keeps its settings in `settings`, or with none for
    /// the run only. The profiles are those `EDGE_PROFILES` names, else
    /// the folder last chosen, else the ones beside this build.
    pub fn with_settings(startup: Option<PathBuf>, settings: Option<PathBuf>) -> Self {
        let kept = crate::hosts::kept::Kept::open(settings.clone());
        // Bambu Lab access codes: the system's store in the real app, read
        // only when one is needed (`crate::secrets`); `EDGE_SECRETS` says
        // otherwise, and a test build never has the system's.
        let bambu = bambu_lan::Bambu::new(
            bambu_lan::Bambu::found(settings.as_deref()),
            settings.clone(),
            crate::ultranet::client::Timeouts::default(),
            crate::secrets::open(crate::secrets::Kind::chosen(), settings.as_deref()),
        );
        let snapmaker = snapmaker_account::Snapmaker::open(settings.clone());
        let mobile_hub = mobile_hub::MobileHub::new(settings.clone());
        let users = presets::Users::open(settings.as_deref());
        let costs = costs::Held::open(settings.clone());
        let store = store::Store::open(settings);
        let backups_left = prefs::left_behind(&store);
        // The language kept; until one is (the first run), English, and
        // the page's first call (`language`) chooses from the system's.
        let language = store
            .data
            .language
            .as_deref()
            .and_then(i18n::find)
            .map_or_else(i18n::english, i18n::catalog);
        let dir = std::env::var_os("EDGE_PROFILES")
            .map(PathBuf::from)
            .or_else(|| {
                let chosen = store.data.profiles_dir.as_ref().map(PathBuf::from);
                chosen.filter(|dir| dir.is_dir())
            })
            .or_else(profiles_beside);
        Self {
            state: Mutex::new(State {
                library: dir.map(Library::new),
                shelves: HashMap::new(),
                catalogue: HashMap::new(),
                store,
                users,
                // The project a window starts with.
                projects: vec![Project::new(1, UNTITLED.to_owned())],
                active: 1,
                next_id: 2,
                next_colour: 0,
                arrange_align: None,
                backups_left,
                favorites_migrated: [false; 2],
                max_flow_undo: None,
                clipboard: None,
                costs,
            }),
            startup,
            traced: std::env::var_os("EDGE_DESKTOP_TRACE").is_some(),
            scene: scene::Cache::default(),
            compared: Mutex::default(),
            memory_floor: AtomicU64::new(memory::floor()),
            rooms: Mutex::default(),
            plate_towers: Mutex::default(),
            arrangement: Mutex::default(),
            masses: Mutex::default(),
            touching: Mutex::default(),
            paint: paint::Cache::default(),
            cut_preview: Mutex::default(),
            fonts: Mutex::default(),
            svg: svg::Last::default(),
            image_objects: image_objects::Last::default(),
            surfaces: measure::Known::default(),
            around: edge_engine::Neighbours::default(),
            recent_files: Arc::default(),
            library: Arc::default(),
            sent_list: sent::Sent::default(),
            sent_folders: Arc::default(),
            looks: shaping::Known::default(),
            hands: sculpting::Known::default(),
            flats: texture::Known::default(),
            baking: Mutex::new(None),
            image_fill: image_fill::Chosen::default(),
            seen: file_colours::Seen::default(),
            handing: Mutex::default(),
            mesh_jobs: Mutex::default(),
            split_jobs: Mutex::default(),
            step: Mutex::default(),
            bringing: Mutex::default(),
            hosts: Hosts {
                kept: Mutex::new(kept),
                queue: crate::hosts::queue::Queue::default(),
                timeouts: crate::hosts::Timeouts::default(),
                preflights: multiace_preflight::Preflights::default(),
            },
            bambu,
            snapmaker,
            mobile_hub,
            spools: spoolman::Taking::default(),
            devices: Arc::default(),
            language: Mutex::new(language),
            offers: Mutex::default(),
            plates: Mutex::default(),
        }
    }

    /// A session whose bridge is a test's (`ultranet::mock`), with short
    /// waits.
    #[cfg(test)]
    pub(crate) fn with_bridge(
        settings: Option<PathBuf>,
        launcher: crate::ultranet::client::Launcher,
        timeouts: crate::ultranet::client::Timeouts,
    ) -> Self {
        let secrets = crate::secrets::open(crate::secrets::Kind::File, settings.as_deref());
        Self::with_bridge_and_secrets(settings, launcher, timeouts, secrets)
    }

    /// The same, its access codes in `secrets`.
    #[cfg(test)]
    pub(crate) fn with_bridge_and_secrets(
        settings: Option<PathBuf>,
        launcher: crate::ultranet::client::Launcher,
        timeouts: crate::ultranet::client::Timeouts,
        secrets: Box<dyn crate::secrets::Secrets>,
    ) -> Self {
        let mut session = Self::with_settings(None, settings.clone());
        session.bambu = bambu_lan::Bambu::new(launcher, settings, timeouts, secrets);
        session
    }

    /// Answers the page. An error is a sentence to show as it is.
    pub fn call(self: &Arc<Self>, name: &str, args: &Value) -> Result<Value, String> {
        let language = lock(&self.language).clone();
        let answer = i18n::with(language, || {
            self.answer(name, args).map(|answer| self.with_bias(answer))
        });
        if self.traced && !matches!(name, "status" | "projects" | "print_queue") {
            match &answer {
                Ok(_) => eprintln!("call {name}: ok"),
                Err(error) => eprintln!("call {name}: {error}"),
            }
        }
        answer
    }

    /// An answer that shows a project's mixed filaments, with the colours their
    /// bias gives them. Whether it is used, and on what nozzles, is told by the
    /// settings a slice reads, which a project alone does not know.
    fn with_bias(&self, mut answer: Value) -> Value {
        let within = match &answer["project"] {
            project if project["mixed"].is_array() => Some(project["id"].as_u64()),
            _ if answer["mixed"].is_array() => None,
            project if answer["colours"].is_array() => Some(project.as_u64()),
            _ => return answer,
        };
        let id = within.unwrap_or_else(|| answer["id"].as_u64());
        let (choices, file) = {
            let state = lock(&self.state);
            let at = id.and_then(|id| state.index_of(id as u32));
            let Some(project) = at.map(|at| &state.projects[at]) else {
                return answer;
            };
            let Some(file) = project.file.clone() else {
                return answer;
            };
            if !mixed::any_bias(&file.model) {
                return answer;
            }
            (project.choices.clone(), file)
        };
        let bias = mixed::Bias::of(self.sliced_with(&choices, Some(&file)).as_ref());
        if !bias.is_used() {
            return answer;
        }
        let colours = json!(mixed::colours_with(&file.model, &bias));
        let give = |shown: &mut Value| {
            if shown["colours"].is_array() {
                shown["colours"] = colours.clone();
            }
            if shown["mixed"].is_array() {
                shown["mixed"] = json!(mixed::listed_with(&file.model, &bias));
            }
        };
        give(&mut answer);
        for part in ["project", "scene"] {
            if let Some(part) = answer.get_mut(part).filter(|part| part.is_object()) {
                give(part);
            }
        }
        answer
    }

    /// Answers the page with bytes: a mesh, or a stretch of a print's
    /// moves, in the layouts [`scene`] writes out. An error is a sentence
    /// to show as it is.
    pub fn call_bytes(self: &Arc<Self>, name: &str, args: &Value) -> Result<Vec<u8>, String> {
        let language = lock(&self.language).clone();
        let answer = i18n::with(language, || match name {
            name if scene::BYTES.contains(&name) => self.scene_bytes(name, args),
            name if compare::BYTES.contains(&name) => self.compare_bytes(name, args),
            name if touching::BYTES.contains(&name) => self.touching_bytes(name, args),
            name if paint::BYTES.contains(&name) => self.paint_bytes(name, args),
            name if edit::BYTES.contains(&name) => self.edit_bytes(name, args),
            name if mesh::BYTES.contains(&name) => self.mesh_bytes(name, args),
            name if texture::BYTES.contains(&name) => self.texture_bytes(name, args),
            name if image_objects::BYTES.contains(&name) => self.image_objects_bytes(args),
            name if sculpting::BYTES.contains(&name) => self.sculpt_bytes(name, args),
            name if home::BYTES.contains(&name) => self.home_bytes(args),
            name if library::BYTES.contains(&name) => self.library_bytes(args),
            name if sent::BYTES.contains(&name) => self.sent_cover(args),
            other => Err(format!(
                "there is no call named {other} that answers in bytes"
            )),
        });
        if self.traced {
            match &answer {
                Ok(bytes) => eprintln!("call {name}: {} bytes", bytes.len()),
                Err(error) => eprintln!("call {name}: {error}"),
            }
        }
        answer
    }

    fn answer(self: &Arc<Self>, name: &str, args: &Value) -> Result<Value, String> {
        if let Some(crossing) = self.crossing_first(name, args) {
            return Ok(json!({ "crossing": crossing }));
        }
        match name {
            "crossing" => Ok(self.crossing(args).unwrap_or_default()),
            // `build`: which nightly this is, in a packaged one (tools/package.py).
            "startup" => Ok(
                json!({ "model": self.startup.as_deref().map(shown), "build": option_env!("EDGE_BUILD") }),
            ),
            "language" => self.language(args),
            "language_set" => self.language_set(args),
            "layout" => Ok(self.layout()),
            "layout_set" => self.layout_set(args),
            "library" => self.library(),
            "set_profiles" => {
                let dir = PathBuf::from(needed(args, "dir")?);
                if !dir.is_dir() {
                    return Err(format!("{} is not a folder", dir.display()));
                }
                let mut state = lock(&self.state);
                // Kept for the next run; if it cannot be, it is said and
                // the folder is not changed.
                let chosen = shown(&dir);
                state
                    .store
                    .change(|data| data.profiles_dir = Some(chosen))?;
                state.library = Some(Library::new(dir));
                state.shelves.clear();
                state.catalogue.clear();
                drop(state);
                self.library()
            }
            "printers" => self.printers(args),
            "printer_catalogue" => self.printer_catalogue(),
            "printer_cover" => self.printer_cover(args),
            "printers_save" => self.printers_save(args),
            "printers_default" => self.printers_default(args),
            "printer_select" => {
                let answer = self.printer_select(args)?;
                self.with_notice(args, answer)
            }
            "kept_printer" => self.kept_printer(args),
            "machines" => {
                let shelf = self.shelf(needed(args, "vendor")?)?;
                Ok(json!({ "machines": shelf.machines() }))
            }
            "presets" => self.presets_for(args),
            "user_presets" => Ok(self.user_presets()),
            "presets_reload" => Ok(self.presets_reload()),
            "preset_check" => self.preset_check(args),
            "preset_save" => self.preset_save(args),
            "preset_rename" => self.preset_rename(args),
            "preset_delete" => self.preset_delete(args),
            "preset_changes" => {
                let book = settings::Book::of(args)?;
                self.preset_changes(args, book)
            }
            "preset_compare" => self.preset_compare(args),
            "preset_transfer" => self.preset_transfer(args),
            "preset_import" => self.preset_import(args),
            "preset_export" => self.preset_export(args),
            "filament_selection" => self.filament_selection(args),
            "filament_selection_save" => self.filament_selection_save(args),
            "filament_manager" => self.filament_manager(args),
            "filament_enable" => self.filament_enable(args),
            "process_enable" => self.process_enable(args),
            "favorite_toggle" => self.favorite_toggle(args),
            "filament_manager_check_name" => self.filament_manager_check_name(args),
            "filament_manager_rename" => self.filament_manager_rename(args),
            "filament_manager_delete" => self.filament_manager_delete(args),
            "filament_family" => self.filament_family(args),
            "filament_family_choices" => self.filament_family_choices(args),
            "filament_family_add" => self.filament_family_add(args),
            "filament_family_delete" => self.filament_family_delete(args),
            "favorites" => Ok(json!({ "favs": self.favorites_of(setup::manager_kind(args)) })),
            "create_printer_choices" => self.create_printer_choices(),
            "create_printer_models" => self.create_printer_models(args),
            "create_printer_presets" => self.create_printer_presets(args),
            "create_printer_check" => self.create_printer_check(args),
            "create_printer_bed_file" => self.create_printer_bed_file(args),
            "create_printer" => self.create_printer(args),
            "create_filament_choices" => self.create_filament_choices(),
            "create_filament_presets" => self.create_filament_presets(args),
            "create_filament" => self.create_filament(args),

            "projects" => Ok(lock(&self.state).listing()),
            "project" => {
                let state = lock(&self.state);
                Ok(state.projects[state.target(args)?].detail())
            }
            "clip_copy" => self.clip_copy(args),
            "project_new" => Ok(self.project_new()),
            "calibrate" => self.calibrate(args),
            "calib_vfa_check" => self.calib_vfa_check(args),
            "max_flow_plan" => self.max_flow_plan(args),
            "max_flow_tests" => self.max_flow_tests(args),
            "max_flow_result" => self.max_flow_result(args),
            "max_flow_save" => self.max_flow_save(args),
            "max_flow_undo" => self.max_flow_undo(args),
            "calibrated" => self.calibrated(args),
            "calibrated_save" => self.calibrated_save(args),
            "calib_printer" => self.calib_printer(),
            "calib_stringing" => self.calib_stringing(args),
            "project_open" => {
                let path = Path::new(needed(args, "path")?);
                let answer = self.project_open(path, args)?;
                // A project file opened is the latest of the recent ones.
                if answer.get("id").is_some() && answer.get("already").is_none() {
                    self.note_recent(path);
                }
                Ok(answer)
            }
            "project_select" => {
                let mut state = lock(&self.state);
                let at = state.target(&json!({ "project": whole(args, "id")? }))?;
                state.active = state.projects[at].id;
                Ok(state.listing())
            }
            "project_cycle" => {
                // The project `step` places on from the one shown, round
                // the ends (ProjectSessions.hpp `neighbour_id`).
                let step = args
                    .get("step")
                    .and_then(Value::as_i64)
                    .ok_or("step was not given")?;
                let mut state = lock(&self.state);
                let count = state.projects.len() as i64;
                let to = (state.active_index() as i64 + step).rem_euclid(count);
                state.active = state.projects[to as usize].id;
                Ok(state.listing())
            }
            "project_move" => {
                let mut state = lock(&self.state);
                let from = state.target(&json!({ "project": whole(args, "id")? }))?;
                let to = whole(args, "index")? as usize;
                if to >= state.projects.len() {
                    return Err(format!(
                        "there is no place {to} in the strip; it holds {}",
                        state.projects.len()
                    ));
                }
                let project = state.projects.remove(from);
                state.projects.insert(to, project);
                Ok(state.listing())
            }
            "project_close" => self.project_close(args),
            "project_covers" => self.project_covers(args),
            "project_save" => {
                let answer = self.project_save(args)?;
                if let Some(path) = answer.get("path").and_then(Value::as_str)
                    && answer["saved"] == json!(true)
                {
                    self.note_recent(Path::new(path));
                    if let Some(id) = answer["id"].as_u64().and_then(|id| u32::try_from(id).ok()) {
                        self.drop_backup(id);
                    }
                }
                Ok(answer)
            }
            "unsaved" => Ok(self.unsaved()),
            "project_keep_values" => self.keep_values(args),
            "object_facts" => self.object_facts(args),
            "zip_list" => self.zip_list(args),
            "zip_take" => self.zip_take(args),
            "zip_clear" => {
                self.clear_unzipped();
                Ok(Value::Null)
            }
            "config_from_gcode" => self.config_from_gcode(args),
            "project_removed_pause_seen" => self.removed_pause_seen(args),
            "project_own_code_seen" => self.own_code_seen(args),
            "project_set" => {
                let before = {
                    let state = lock(&self.state);
                    let project = &state.projects[state.target(args)?];
                    (project.id, project.choices.clone())
                };
                let mut answer = self.project_set(args)?;
                if args.get("filaments").is_some() && args.get("initial").is_none() {
                    self.flush_after_filaments(before.0, &before.1);
                    let state = lock(&self.state);
                    answer = state.projects[state.target(args)?].detail();
                }
                // Another printer may not take a plate's own bed type.
                if ["source", "vendor", "machine"]
                    .iter()
                    .any(|key| args.get(key).is_some())
                {
                    self.with_notice(args, answer)
                } else {
                    Ok(answer)
                }
            }

            "process_pages" => Ok(Self::settings_pages(settings::Book::Process)),
            "process" => self.settings(args, settings::Book::Process),
            "process_set" => self.settings_set(args, settings::Book::Process),
            "settings_pages" => Ok(Self::settings_pages(settings::Book::of(args)?)),
            "settings" => self.settings(args, settings::Book::of(args)?),
            "settings_set" => self.settings_set(args, settings::Book::of(args)?),
            "settled" => self.settled(args),
            "held" => self.held(args),
            "nozzle_set" => self.nozzle_set(args),
            "nozzle_sync" => self.nozzle_sync(args),
            "nozzle_processes_reset" => self.nozzle_processes_reset(args),
            "plate_view" => self.plate_view(args),
            "slice" => self.slice(args),
            "curved_tops_risk" => self.curved_tops_risk(args),
            "curved_tops_accept" => self.curved_tops_accept(args),
            "arrange_options" => self.arrange_options(args),
            "arrange_options_set" => self.arrange_options_set(args),
            "arrange_options_reset" => self.arrange_options_reset(args),
            "cancel" => {
                let state = lock(&self.state);
                if let Some(work) = &state.projects[state.target(args)?].work {
                    work.cancel.store(true, Ordering::Relaxed);
                }
                Ok(Value::Null)
            }
            "memory_continue" => self.memory_continue(args),
            "status" => {
                let state = lock(&self.state);
                Ok(status_of(&state.projects[state.target(args)?]))
            }
            "summary" => {
                let (shown, plate) = self.shown(args)?;
                let (vibrates, own, project) = {
                    let state = lock(&self.state);
                    let project = &state.projects[state.target(args)?];
                    (
                        prefs::on(&state.store.data.prefs, prefs::VIBRATES),
                        state.costs.own.clone(),
                        project.pricing.now(),
                    )
                };
                let (mut answer, counts) = match shown {
                    scene::Shown::Sliced(done) => {
                        (summary(&done, plate, vibrates, &own), done.counts)
                    }
                    // Nothing stands on the plate of a file to look at.
                    scene::Shown::File(printed) => {
                        (printed.summary(plate), costs::Counts::default())
                    }
                };
                costs::price(&mut answer["gcode"], counts, &own, &project);
                Ok(answer)
            }
            "layer" => {
                let index = whole(args, "index")? as usize;
                layer(&self.done(args)?.0.sliced, index)
            }
            "export" => {
                let (done, plate) = match self.shown(args)? {
                    (scene::Shown::Sliced(done), plate) => (done, plate),
                    // A file opened is written again as it is.
                    (scene::Shown::File(printed), _) => {
                        let path = Path::new(needed(args, "path")?);
                        menu::write_whole(path, &printed.text)?;
                        let bytes = printed.text.len();
                        return Ok(json!({ "path": shown(path), "bytes": bytes, "notes": [] }));
                    }
                };
                let (text, notes) = gcode_pictures::Drawn::of(args)?.put(&done, plate)?;
                let path = Path::new(needed(args, "path")?);
                let sending = self.sending(
                    args,
                    &[(plate, done.clone())],
                    &print_history::Way::file(path),
                )?;
                // Whole or not at all.
                menu::write_whole(path, &text)?;
                self.sent(sending, None);
                Ok(json!({ "path": shown(path), "bytes": text.len(), "notes": notes }))
            }
            name if gcode_pictures::JSON.contains(&name) => self.gcode_pictures(args),
            name if menu::JSON.contains(&name) => self.menu_json(name, args),
            "custom_models" => self.custom_model_list(),
            name if home::JSON.contains(&name) => self.home_json(name, args),
            name if library::JSON.contains(&name) => self.library_json(name, args),
            name if sent::JSON.contains(&name) => self.sent_json(name, args),
            "custom_model_save" => self.custom_model_save(args),
            "folder" => Ok(json!({ "path": shown(&self.folder_named(needed(args, "name")?)?) })),
            name if export::JSON.contains(&name) => self.export_json(name, args),
            name if prefs::JSON.contains(&name) => self.prefs_json(name, args),
            name if costs::JSON.contains(&name) => self.costs_json(name, args),
            name if spoolman::JSON.contains(&name) => self.spoolman_json(name, args),
            name if reopening::JSON.contains(&name) => self.reopening_json(name),
            name if edit::ears::JSON.contains(&name) => self.ears_json(name, args),
            name if towers::JSON.contains(&name) => self.object_towers(args),
            name if plate_towers::JSON.contains(&name) => self.plate_towers(args),
            "arrangement" => self.arrangement(args),
            "arrangement_due" => self.arrangement_due(args),
            name if clearances::JSON.contains(&name) => self.clearances(args),
            name if edit::primitives::JSON.contains(&name) => self.primitives_json(name, args),
            name if settings::flow_curves::JSON.contains(&name) => {
                self.flow_curves_json(name, args)
            }
            name if settings::nozzle_table::JSON.contains(&name) => {
                self.filament_nozzle_table(args)
            }
            name if settings::color_pattern::JSON.contains(&name) => {
                self.color_pattern_json(name, args)
            }
            name if settings::gcode_box::JSON.contains(&name) => self.gcode_box_json(name, args),
            name if settings::support_groups::JSON.contains(&name) => {
                self.support_groups_json(name, args)
            }
            name if settings::support_sets::JSON.contains(&name) => {
                self.support_sets_json(name, args)
            }
            "tower_defaults" => self.tower_defaults(args),
            name if edit::JSON.contains(&name) => self.edit_json(name, args),
            name if mesh::JSON.contains(&name) => self.mesh_json(name, args),
            name if split_to_fit::JSON.contains(&name) => self.split_to_fit_json(name, args),
            name if step::JSON.contains(&name) => self.step_json(name, args),
            name if bringing::JSON.contains(&name) => self.bring_json(name, args),
            name if emboss::JSON.contains(&name) => self.emboss_json(name, args),
            name if svg::JSON.contains(&name) => self.svg_json(name, args),
            name if measure::JSON.contains(&name) => self.measure_json(name, args),
            name if shaping::JSON.contains(&name) => self.shape_json(name, args),
            name if sculpting::JSON.contains(&name) => self.sculpt_json(name, args),
            name if texture::JSON.contains(&name) => self.texture_json(name, args),
            name if image_fill::JSON.contains(&name) => self.image_fill_json(name, args),
            name if image_objects::JSON.contains(&name) => self.image_objects_json(name, args),
            name if image_trace::JSON.contains(&name) => self.image_trace_json(name, args),
            name if bake::JSON.contains(&name) => self.bake_json(name, args),
            "item_settings" | "item_needs" | "layer_profile" | "object_table" => {
                self.items_json(name, args)
            }
            name if ticks::JSON.contains(&name) => self.ticks_json(name, args),
            name if filaments::JSON.contains(&name) => self.filaments_json(name, args),
            name if print_host::JSON.contains(&name) => self.print_host_json(name, args),
            name if multiace_preflight::JSON.contains(&name) => {
                self.multiace_preflight_json(name, args)
            }
            name if print_history::JSON.contains(&name) => self.print_history_json(name, args),
            name if bambu_lan::JSON.contains(&name) => self.bambu_lan_json(name, args),
            name if bambu_store::JSON.contains(&name) => self.bambu_store_json(name, args),
            name if bambu_account::JSON.contains(&name) => self.bambu_account_json(name, args),
            name if snapmaker_account::JSON.contains(&name) => {
                self.snapmaker_account_json(name, args)
            }
            name if device::JSON.contains(&name) => self.device_json(name, args),
            name if mobile_hub::JSON.contains(&name) => self.mobile_hub_json(name, args),
            "all_printers" => self.all_printers(args),
            name if scene::JSON.contains(&name) => self.scene_json(name, args),
            name if compare::JSON.contains(&name) => self.compare_json(name, args),
            name if masses::JSON.contains(&name) => self.masses_call(name, args),
            name if paint::JSON.contains(&name) => self.paint_json(name, args),
            name if scene::BYTES.contains(&name)
                || compare::BYTES.contains(&name)
                || touching::BYTES.contains(&name) =>
            {
                Err(format!("{name} answers in bytes, not in JSON"))
            }
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The language the page is shown in, and its table (`language`).
    /// At the first run none is kept, and it is chosen as the reference
    /// chooses it (GUI_App.cpp `load_language`): the system's language,
    /// which the page gives (`system`, its preferred languages, the first
    /// of which is the system's), where the reference has a catalog for
    /// it; else English. It is kept from then on, as the reference keeps
    /// the system's in `app_config` at once. Unlike the reference, a
    /// system language with no catalog is not kept: the reference keeps
    /// it and shows the bare message ids, not even the English catalog's
    /// wording; here it is English.
    fn language(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let kept = state.store.data.language.as_deref().and_then(i18n::find);
        let language = match kept {
            Some(language) => language,
            None => {
                let system = args
                    .get("system")
                    .and_then(Value::as_array)
                    .and_then(|tags| tags.first())
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(system_language);
                let language = system
                    .as_deref()
                    .and_then(i18n::of_system)
                    .or_else(|| i18n::find(i18n::ENGLISH))
                    .expect("English is in the list");
                // Kept if it can be; if not, the page is still shown in it.
                let _ = state
                    .store
                    .change(|data| data.language = Some(language.code.to_owned()));
                language
            }
        };
        drop(state);
        Ok(self.language_answer(language))
    }

    /// Changes the language and keeps it (`language_set`), as
    /// Preferences' "Language" does; the answer is `language`'s.
    fn language_set(&self, args: &Value) -> Result<Value, String> {
        let code = needed(args, "language")?;
        let language = i18n::LANGUAGES
            .iter()
            .find(|language| language.code == code)
            .ok_or_else(|| format!("there is no language {code}"))?;
        lock(&self.state)
            .store
            .change(|data| data.language = Some(language.code.to_owned()))?;
        Ok(self.language_answer(language))
    }

    fn language_answer(&self, language: &'static i18n::Language) -> Value {
        let catalog = i18n::catalog(language);
        *lock(&self.language) = catalog.clone();
        let languages: Vec<Value> = i18n::LANGUAGES
            .iter()
            .map(|language| json!({ "code": language.code, "name": language.name }))
            .collect();
        json!({
            "language": catalog.code,
            "catalog": language.catalog,
            "search": i18n::search_words(catalog.clone()),
            "languages": languages,
            "table": i18n::table_json(language),
        })
    }

    fn library(&self) -> Result<Value, String> {
        let state = lock(&self.state);
        Ok(match &state.library {
            None => json!({ "dir": null, "vendors": [] }),
            Some(library) => json!({
                "dir": shown(library.dir()),
                "vendors": library.vendors().map_err(|e| e.to_string())?,
            }),
        })
    }

    /// A vendor's presets, read once and kept. They are read with the
    /// session free to answer other calls.
    fn shelf(&self, vendor: &str) -> Result<Arc<Shelf>, String> {
        let library = {
            let state = lock(&self.state);
            if let Some(shelf) = state.shelves.get(vendor) {
                return Ok(shelf.clone());
            }
            state
                .library
                .clone()
                .ok_or("no profiles folder has been chosen")?
        };
        let shelf = Arc::new(library.shelf(vendor).map_err(|e| e.to_string())?);
        let mut state = lock(&self.state);
        // Kept, unless another folder of profiles was chosen meanwhile.
        if state.library.as_ref().map(Library::dir) == Some(library.dir()) {
            return Ok(state
                .shelves
                .entry(vendor.to_owned())
                .or_insert(shelf)
                .clone());
        }
        Ok(shelf)
    }

    /// File > New project and the strip's "+": a new, empty project next to
    /// the one shown (ProjectStrip.cpp `new_project`). One that is itself
    /// new and untouched is simply started again; at the most a window
    /// keeps, nothing is added and the answer says so.
    fn project_new(&self) -> Value {
        let mut state = lock(&self.state);
        let shown = state.active_index();
        if state.projects[shown].blank() {
            state.projects[shown].tab = "prepare";
            let id = state.active;
            return state.listing_with(json!({ "id": id }));
        }
        if state.projects.len() >= state.max_open() {
            return state.listing_with(json!({ "full": true }));
        }
        let name = state.untitled();
        let at = state.add(name);
        let id = state.projects[at].id;
        state.listing_with(json!({ "id": id }))
    }

    /// File > Open project and the strip's folder button (ProjectStrip.cpp
    /// `open_project`): a file that is open already is shown; a new,
    /// untouched project takes the file itself; otherwise it goes in a new
    /// project next to the one shown, unless the window is full.
    fn project_open(&self, path: &Path, args: &Value) -> Result<Value, String> {
        if gcode_file::is_gcode(path) {
            return self.gcode_open(path);
        }
        // Before the file is read, which may take a while, and again after.
        let place = |state: &mut State| -> Option<Value> {
            if let Some(id) = state.holding(path) {
                state.active = id;
                return Some(state.listing_with(json!({ "id": id, "already": true })));
            }
            let blank = state.projects[state.active_index()].blank();
            (!blank && state.projects.len() >= state.max_open())
                .then(|| state.listing_with(json!({ "full": true })))
        };
        if let Some(answer) = place(&mut lock(&self.state)) {
            return Ok(answer);
        }
        // Read and asked about before (bringing.rs), or read now; with
        // `questions`, what there is to ask is answered first.
        let mut brought = match args.get("brought").and_then(Value::as_u64) {
            Some(id) => self.brought(id)?,
            None if args.get("questions").and_then(Value::as_bool) == Some(true) => {
                match self.bring_to_open(path, args)? {
                    Ok(brought) => brought,
                    Err(ask) => return Ok(json!({ "bring": ask })),
                }
            }
            None => bringing::Brought::as_it_is(path, self.open_model(path, args)?),
        };
        let notice = brought.notice.take();
        let (model, changed) = brought.opened()?;
        let printed = self.gcode_within(path, &model)?;
        if !printed.is_empty() {
            return self.gcode_place(path, model, printed);
        }
        // Only for a person looking at it, who is told and can keep them.
        let told = args.get("brought").is_some()
            || args.get("questions").and_then(Value::as_bool) == Some(true);
        let removed_pause = told && model.asks_for_the_removed_pause();
        // Of the file as it is, before any of it is put to the presets'.
        let own_code = told.then(|| self.code_of_its_own(&model)).flatten();
        let (model, put_back) = match told {
            true => self.caught_up(model),
            false => (model, None),
        };
        let mut model = model;
        let crossed = model.drop_invalid_excluded();
        let (file, repaired) = self.with_flushing_read(File::of(model))?;
        let file = Arc::new(file);
        let unzipped = self.is_unzipped(path);
        let mut state = lock(&self.state);
        if let Some(answer) = place(&mut state) {
            return Ok(answer);
        }
        let shown = state.active_index();
        let at = if state.projects[shown].blank() {
            shown
        } else {
            state.add(String::new())
        };
        state.projects[at].load(file);
        let id = state.projects[at].id;
        state.projects[at].put_back = put_back;
        state.projects[at].removed_pause = removed_pause;
        state.projects[at].own_code = own_code;
        if changed {
            state.projects[at].opened = None;
        }
        if unzipped {
            // Named as its file is, and saved where the person says.
            let project = &mut state.projects[at];
            if let Some(file) = project.file.take() {
                project.file = Some(Arc::new(File {
                    path: None,
                    ..File::of(file.model.clone())
                }));
            }
            project.opened = None;
        }
        let mut notices: Vec<Value> = notice.into_iter().collect();
        if repaired || crossed {
            // It differs from its file now.
            state.projects[at].opened = None;
        }
        if repaired {
            // New projects on its printer start with the volumes as they are.
            printers::remember(&mut state, at, &json!({ "colours": true }));
            notices.push(flushing::notice());
        }
        if crossed {
            notices.push(excluded_notice());
        }
        Ok(match bringing::together(notices) {
            Some(notice) => state.listing_with(json!({ "id": id, "notice": notice })),
            None => state.listing_with(json!({ "id": id })),
        })
    }

    /// A backup opened as a project of its own (Preferences' "Auto-Backup"):
    /// named as it was, its changes unsaved, the project file it was
    /// opened from (if any) the one it is saved to; on the presets it was
    /// on, as any project opened again.
    fn open_backup(
        &self,
        backup: &Path,
        origin: Option<PathBuf>,
        name: String,
    ) -> Result<u32, String> {
        let (read, _) = self.with_flushing_read(read(backup)?)?;
        let mut model = read.model.clone();
        if let Some(origin) = &origin {
            model.saved_as(origin);
        }
        let file = Arc::new(File {
            path: origin.clone(),
            ..File::of(model)
        });
        let mut state = lock(&self.state);
        let shown = state.active_index();
        let at = if state.projects[shown].blank() {
            shown
        } else {
            state.add(String::new())
        };
        let project = &mut state.projects[at];
        project.load(file);
        // Unsaved, as it was when it was backed up.
        project.opened = None;
        if !name.is_empty() {
            project.name = name;
        }
        let id = project.id;
        drop(state);
        // Where it cannot, it is still back, on its own settings.
        let _ = self.stand_on_presets(id);
        Ok(id)
    }

    /// Closes a project (ProjectStrip.cpp `close_project`). One with
    /// choices that would be lost, or one that is slicing, is not closed
    /// until the call says to (`discard`, `stop`): the answer asks instead.
    /// The next project is shown in its place, else the one before; the
    /// last one leaves a new, empty project behind, so there is always one.
    fn project_close(&self, args: &Value) -> Result<Value, String> {
        let flag = |key: &str| args.get(key).and_then(Value::as_bool).unwrap_or(false);
        let mut state = lock(&self.state);
        let at = state.target(&json!({ "project": whole(args, "id")? }))?;
        let project = &state.projects[at];
        let ask = if project.dirty() && !flag("discard") {
            Some("unsaved")
        } else if project.slicing() && !flag("stop") {
            Some("slicing")
        } else {
            None
        };
        if let Some(ask) = ask {
            let name = project.name.clone();
            return Ok(state.listing_with(json!({ "closed": false, "ask": ask, "name": name })));
        }
        let mut closed = state.projects.remove(at);
        closed.forget();
        if state.projects.is_empty() {
            let fresh = Project::new(state.next_id, UNTITLED.to_owned());
            state.next_id += 1;
            state.active = fresh.id;
            state.projects.push(fresh);
        } else if state.active == closed.id {
            let next = at.min(state.projects.len() - 1);
            state.active = state.projects[next].id;
        }
        Ok(state.listing_with(json!({ "closed": true })))
    }

    /// Sets what is chosen for a project: the plate it is on, the tab it
    /// shows, where its Preview is, and what it is sliced with. A change to
    /// the last lets go of its slices, as the reference's do.
    fn project_set(&self, args: &Value) -> Result<Value, String> {
        let mut state = lock(&self.state);
        let at = state.target(args)?;
        let project = &mut state.projects[at];
        let mut choices = project.choices.clone();
        let named = |key: &str| -> Option<Option<String>> {
            args.get(key).map(|value| {
                value
                    .as_str()
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
            })
        };
        match text(args, "source") {
            None => {}
            Some("presets") => choices.from_presets = true,
            Some("project") => {
                let has_settings = project
                    .file
                    .as_ref()
                    .is_some_and(|file| file.settings.is_some());
                if !has_settings {
                    return Err("the model has no settings of its own".into());
                }
                choices.from_presets = false;
                choices.flushing = flushing::Multiplier::Own;
                choices.nozzles = nozzles::Nozzles::default();
                if let Some(own) = project.taken.own() {
                    choices.over.clone_from(own);
                }
            }
            Some(other) => return Err(format!("source cannot be {other}")),
        }
        if let Some(vendor) = named("vendor") {
            choices.vendor = vendor;
        }
        if let Some(machine) = named("machine") {
            choices.machine = machine;
        }
        if let Some(process) = named("process") {
            // Another process is picked for its own layer height: one set by
            // hand does not go over it as the other settings do
            // (NozzleProcess.cpp `process_switch_carries_option`).
            if choices.process.is_some() && choices.process != process {
                choices.over.remove("layer_height");
            }
            choices.process = process;
        }
        if let Some(bed_type) = named("bed_type") {
            choices.bed_type = bed_type;
        }
        if let Some(filaments) = args.get("filaments") {
            choices.filaments = filaments
                .as_array()
                .ok_or("filaments is not a list")?
                .iter()
                .map(|name| name.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or("filaments is not a list of names")?;
        }
        // Four process settings by the names they had before the process
        // pages; every one of them is set with `process_set`.
        for (name, key, least) in [
            ("layer_height", "layer_height", f64::MIN_POSITIVE),
            (
                "first_layer_height",
                "initial_layer_print_height",
                f64::MIN_POSITIVE,
            ),
            ("closing_radius", "slice_closing_radius", 0.0),
            ("wall_loops", "wall_loops", 0.0),
        ] {
            match over(args, name, least)? {
                None => {}
                Some(None) => {
                    choices.over.remove(key);
                }
                Some(Some(value)) => {
                    if name == "wall_loops" && value.fract() != 0.0 {
                        return Err("wall_loops is not a whole number".into());
                    }
                    choices.over.insert(key.to_owned(), format!("{value}"));
                }
            }
        }
        let plate = match args.get("plate").filter(|plate| !plate.is_null()) {
            None => None,
            Some(plate) => {
                let ids: Vec<u32> = project
                    .file
                    .iter()
                    .flat_map(|file| file.plates.iter().map(|plate| plate.id))
                    .collect();
                let id = plate
                    .as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .filter(|id| ids.contains(id))
                    .ok_or_else(|| match ids.as_slice() {
                        [] => format!("there is no plate {plate}; the project has no plates"),
                        ids => format!(
                            "there is no plate {plate}; the project has plates {}",
                            ids.iter()
                                .map(u32::to_string)
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    })?;
                Some(id)
            }
        };
        let tab = match text(args, "tab") {
            None => None,
            Some("prepare") => Some("prepare"),
            Some("preview") => Some("preview"),
            Some(other) => return Err(format!("tab cannot be {other}")),
        };
        let view = match args.get("view") {
            None => None,
            Some(view) if view.is_object() && view.to_string().len() <= LONGEST_VIEW => {
                Some(view.clone())
            }
            Some(_) => return Err("view is not a short note".into()),
        };
        // Nothing is changed unless all of it can be.
        if let Some(plate) = plate {
            project.plate = Some(plate);
        }
        if let Some(tab) = tab {
            project.tab = tab;
        }
        if let Some(view) = view {
            project.view = view;
        }
        // Another printer brings its flushing multiplier and nozzles.
        if choices.from_presets
            && let Some(machine) = &choices.machine
            && printers::machine_of(project).as_deref() != Some(machine)
        {
            let machine = machine.clone();
            choices.flushing = flushing::Multiplier::of_printer(&state, &machine);
            let before = &state.projects[at];
            choices.nozzles = nozzles::Nozzles::of_printer(&state, &machine)
                .keeping_edits(&before.choices.nozzles, before.underlying());
        }
        let project = &mut state.projects[at];
        if !choices.settle_as(&project.choices) {
            project.forget();
        }
        if choices.machine != project.choices.machine {
            project.dropped.clear();
            project.replaced = None;
        }
        if !choices.from_presets {
            project.taken = printers::taken::Taken::default();
        }
        project.choices = choices;
        // The choices a project starts with are not a change to it.
        if args.get("initial").and_then(Value::as_bool) == Some(true) {
            project.baseline = project.choices.clone();
        }
        let detail = project.detail();
        printers::remember(&mut state, at, args);
        let picked = (args.get("process").is_some()).then(|| state.projects[at].choices.clone());
        drop(state);
        if let Some(choices) = picked {
            self.last_process(&choices);
        }
        Ok(detail)
    }

    /// The print sequence a project's plates follow unless they set their
    /// own: set by hand, else the process preset's, or without one the
    /// project's own, else the reference's default.
    fn print_sequence(&self, id: u32) -> Result<String, String> {
        let (choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(&json!({ "project": id }))?];
            (project.choices.clone(), project.file.clone())
        };
        if let Some(own) = choices.over.get("print_sequence") {
            return Ok(own.clone());
        }
        let basis = self.basis(&choices, file.as_deref()).ok();
        let chosen = basis
            .as_ref()
            .and_then(|basis| basis.chosen.process.as_ref());
        let preset =
            chosen.and_then(|(_, process)| process.text("print_sequence").map(str::to_owned));
        let project = file
            .as_ref()
            .filter(|_| chosen.is_none())
            .and_then(|file| file.settings.as_ref())
            .and_then(|settings| settings.text("print_sequence").map(str::to_owned));
        Ok(preset.or(project).unwrap_or_else(|| "by layer".into()))
    }

    /// A project's model on the bed of the printer `choices` give it
    /// ([`edit::follow_bed`]). It is asked for with the printer read, by
    /// whoever shows, edits or slices it.
    fn on_its_bed(
        &self,
        id: u32,
        choices: &Choices,
        printer: Option<&Settings>,
    ) -> Option<Arc<File>> {
        let mut state = lock(&self.state);
        let at = state.index_of(id)?;
        let project = &mut state.projects[at];
        // Not for a printer that is not its any more.
        if let Some(bed) = printer.and_then(bed_of)
            && project.choices.settle_as(choices)
        {
            edit::follow_bed(project, bed);
        }
        project.file.clone()
    }

    /// After another printer is chosen for a project: its objects keep
    /// their place about the middle of their plates, and each plate's own bed
    /// type the printer does not take is taken away, and the answer says
    /// so in the reference's words (Plater.cpp `normalize_bed_types`).
    fn with_notice(&self, args: &Value, mut answer: Value) -> Result<Value, String> {
        let (id, choices, file, revision) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let revision = project.history.revision();
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                revision,
            )
        };
        let Some((_, printer)) = self.printer_of(&choices, file.as_deref())? else {
            return Ok(answer);
        };
        self.on_its_bed(id, &choices, Some(&printer));
        let vendor = choices.vendor.as_deref().filter(|_| choices.from_presets);
        let plates = plates_for(&printer, vendor);
        let mut state = lock(&self.state);
        let Some(at) = state.index_of(id) else {
            return Ok(answer);
        };
        let project = &mut state.projects[at];
        let reset = edit::reset_bed_types(project, |bed| plates.takes(bed));
        if project.history.revision() == revision {
            return Ok(answer);
        }
        let text = if plates.enabled {
            "The selected printer does not have some of the plates' bed types.\nThose bed type overrides were reset to the global bed type."
        } else {
            "The selected printer does not support multiple bed types.\nBed type overrides were reset to the global bed type."
        };
        let detail = project.detail();
        if let (Some(answer), Some(detail)) = (answer.as_object_mut(), detail.as_object()) {
            // An answer that is a project's is that project as it now is.
            if answer.contains_key("choices") {
                answer.extend(detail.clone());
            }
            if reset {
                answer.insert(
                    "notice".into(),
                    json!({ "title": i18n::tr("Plate bed types reset"), "text": i18n::tr(text) }),
                );
            }
        }
        Ok(answer)
    }

    /// The printer's settings a project would be sliced with and where
    /// they come from: the preset chosen, or the project's own.
    fn printer_of(
        &self,
        choices: &Choices,
        file: Option<&File>,
    ) -> Result<Option<(&'static str, Arc<Settings>)>, String> {
        // How high it prints and what it keeps clear may be set over its
        // preset; where a second head lays a copy of the project, that
        // one's part of the bed is kept clear instead (Plater.cpp
        // `set_bed_shape`).
        let over = |settings: Arc<Settings>| {
            let set: Vec<_> = (["printable_height", "bed_exclude_area"].into_iter())
                .filter_map(|key| Some((key, choices.printer_over.get(key)?)))
                .collect();
            let copy = (file.and_then(|file| file.settings.as_deref()))
                .and_then(|project| edge_engine::kept_for_a_copy(&settings, project));
            if set.is_empty() && copy.is_none() {
                return settings;
            }
            let mut settings = (*settings).clone();
            for (key, value) in set {
                settings.insert(key, edge_config::Value::One(value.clone()));
            }
            if let Some(area) = copy {
                settings.insert("bed_exclude_area", edge_config::Value::Many(area));
            }
            Arc::new(settings)
        };
        if !choices.from_presets {
            return Ok(file
                .and_then(|file| file.settings.clone())
                .map(|settings| ("project", over(settings))));
        }
        let (Some(vendor), Some(machine)) = (&choices.vendor, &choices.machine) else {
            return Ok(None);
        };
        // A name that is not among the vendor's is no printer yet: it is
        // said when slicing is asked for.
        let chosen = self
            .choose_presets(vendor, Some(machine), None, &[], &choices.inside)
            .ok();
        Ok(chosen
            .and_then(|chosen| chosen.machine)
            .map(|(_, settings)| ("preset", over(Arc::new(settings)))))
    }

    /// Where the vendors' profiles are; none where there are none.
    fn profiles(&self) -> Option<PathBuf> {
        (lock(&self.state).library.as_ref()).map(|library| library.dir().to_path_buf())
    }

    /// What a project would be sliced with, as far as can be said before
    /// slicing: the printer (for the sidebar and the Device tab), and the
    /// values of the process settings that can be set over the presets.
    fn settled(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, file) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (project.id, project.choices.clone(), project.file.clone())
        };
        // Null while a preset chosen is not found: said when slicing.
        let fitted = self.fitted(id, choices.clone(), file.as_deref()).ok();
        let (choices, basis) = match fitted {
            Some((choices, basis)) => (choices, Some(basis)),
            None => (choices, None),
        };
        let printer = self.printer_of(&choices, file.as_deref())?;
        let process: Option<Arc<Settings>> = if !choices.from_presets {
            file.as_ref().and_then(|file| file.settings.clone())
        } else {
            match (&choices.vendor, &choices.process) {
                (Some(vendor), Some(process)) => self
                    .choose_presets(vendor, None, Some(process), &[], &choices.inside)
                    .ok()
                    .and_then(|chosen| chosen.process)
                    .map(|(_, settings)| Arc::new(settings)),
                _ => None,
            }
        };
        let printer = printer.map(|(source, settings)| {
            let text = |key: &str| settings.text(key).filter(|text| !text.is_empty());
            let number = |key: &str| settings.float(key).ok().flatten();
            let vendor = choices.vendor.as_deref().filter(|_| choices.from_presets);
            json!({
                "source": source,
                "name": if choices.from_presets { choices.machine.as_deref() } else { text("printer_settings_id") },
                "vendor": vendor,
                "model": text("printer_model"),
                "variant": text("printer_variant"),
                "nozzle_diameter": settings.texts("nozzle_diameter"),
                "bed": bed_of(&settings),
                // With the bed, what the scene is drawn anew for.
                "excluded": settings.texts("bed_exclude_area").map(|points| points.join(",")),
                "height": number("printable_height"),
                "gcode_flavor": text("gcode_flavor"),
                // Where the printer is, when its preset says: nothing is
                // sent there. A key or a password is never passed on, only
                // whether there is one.
                "host_type": text("host_type"),
                "print_host": text("print_host"),
                "print_host_webui": text("print_host_webui"),
                "has_api_key": text("printhost_apikey").is_some(),
                // Tools that multiACE feeds: their spools are read from it.
                "virtual_tools": print_host::has_virtual_tools(&settings),
                "bed_types": bed_types(&settings, vendor, choices.bed_type.as_deref()),
            })
        });
        let process = process.map(|settings| {
            let number = |key: &str| settings.float(key).ok().flatten();
            json!({
                "name": if choices.from_presets { choices.process.as_deref() } else { settings.text("print_settings_id") },
                "layer_height": number("layer_height"),
                "first_layer_height": number("initial_layer_print_height"),
                "wall_loops": number("wall_loops"),
                "closing_radius": number("slice_closing_radius"),
            })
        });
        let mut nozzles =
            (basis.as_ref()).map_or(Value::Null, |basis| self.nozzles_json(&choices, basis));
        if !nozzles.is_null() {
            let state = lock(&self.state);
            let project = state.index_of(id).map(|at| &state.projects[at]);
            nozzles["dropped"] = project.map_or(json!([]), nozzles::dropped_json);
            nozzles["replaced"] = project.map_or(Value::Null, nozzles::replaced_json);
        }
        let flow = (basis.as_ref()).map_or(Value::Null, |basis| Self::flow_json(&choices, basis));
        Ok(
            json!({ "printer": printer, "process": process, "nozzles": nozzles, "nozzle_flow": flow }),
        )
    }

    /// A plate seen from above, for Prepare: the bed of the printer chosen
    /// and the outline of each object on it. A bare model is shown in the
    /// middle of the bed, where slicing puts it.
    fn plate_view(&self, args: &Value) -> Result<Value, String> {
        let (id, choices, file, plate, known) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let plate = match args.get("plate").and_then(Value::as_u64) {
                Some(plate) => u32::try_from(plate).ok(),
                None => project.plate,
            };
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                plate,
                project.footprints.get(&slot(plate)).cloned(),
            )
        };
        let printer = self.printer_of(&choices, file.as_deref())?;
        let bed = printer.as_ref().and_then(|(_, settings)| bed_of(settings));
        // The corners of a bed that is no box.
        let shape = (printer.as_ref())
            .filter(|(_, settings)| edge_engine::BedEdge::in_settings(settings).is_some())
            .map(|(_, settings)| scene::bed_shape(settings));
        let height = printer
            .as_ref()
            .and_then(|(_, settings)| settings.float("printable_height").ok().flatten());
        let objects = match (&file, known) {
            (None, _) => Arc::new(Vec::new()),
            (Some(_), Some(known)) => known,
            (Some(file), None) => {
                let found = Arc::new(footprints(file, plate)?);
                let mut state = lock(&self.state);
                // Kept for the project, if it is still open on this file.
                if let Some(at) = state.index_of(id) {
                    let project = &mut state.projects[at];
                    if project
                        .file
                        .as_ref()
                        .is_some_and(|held| Arc::ptr_eq(held, file))
                    {
                        project.footprints.insert(slot(plate), found.clone());
                    }
                }
                found
            }
        };
        // A model without settings that nothing has been put anywhere in
        // has no place of its own: the middle of the bed.
        let bare = file
            .as_ref()
            .is_some_and(|file| file.settings.is_none() && !file.model.placed());
        let extent = objects.iter().map(|object| object.extent).reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        let (dx, dy) = match (bare, bed, extent) {
            (true, Some(bed), Some(extent)) => (
                (bed[0] + bed[2]) / 2.0 - (extent[0] + extent[2]) / 2.0,
                (bed[1] + bed[3]) / 2.0 - (extent[1] + extent[3]) / 2.0,
            ),
            _ => (0.0, 0.0),
        };
        let mm = |value: f64| (value * 1e3).round() / 1e3;
        let objects: Vec<Value> = objects
            .iter()
            .map(|object| {
                let outline: Vec<f64> = object
                    .outline
                    .iter()
                    .flat_map(|point| [mm(point[0] + dx), mm(point[1] + dy)])
                    .collect();
                let [x0, y0, x1, y1] = object.extent;
                json!({
                    "name": object.name,
                    "outline": outline,
                    "box": [mm(x0 + dx), mm(y0 + dy), mm(x1 + dx), mm(y1 + dy)],
                    "height": mm(object.height),
                })
            })
            .collect();
        Ok(json!({
            "project": id,
            "plate": plate,
            "bed": bed,
            "shape": shape,
            "height": height,
            "objects": objects,
        }))
    }

    /// What Preview shows of a project's plate, the one named or the one it
    /// is on: its slice, or what the file opened holds of it.
    fn shown(&self, args: &Value) -> Result<(scene::Shown, Option<u32>), String> {
        {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            if project.preview_only() {
                let plate = match args.get("plate").and_then(Value::as_u64) {
                    Some(plate) => u32::try_from(plate).ok(),
                    None => project.plate,
                };
                return (project.printed.get(&slot(plate)).cloned())
                    .map(|printed| (scene::Shown::File(printed), plate))
                    .ok_or_else(|| "the file holds nothing of this plate".into());
            }
        }
        let (done, plate) = self.done(args)?;
        Ok((scene::Shown::Sliced(done), plate))
    }

    /// The slice of a project's plate: the plate named, else the one it
    /// is on.
    fn done(&self, args: &Value) -> Result<(Arc<Done>, Option<u32>), String> {
        let state = lock(&self.state);
        let project = &state.projects[state.target(args)?];
        let plate = match args.get("plate").and_then(Value::as_u64) {
            Some(plate) => u32::try_from(plate).ok(),
            None => project.plate,
        };
        project
            .results
            .get(&slot(plate))
            .cloned()
            .map(|done| (done, plate))
            .ok_or_else(|| "nothing has been sliced yet".into())
    }

    /// Starts slicing a project on a thread of its own and comes straight
    /// back; `status` says how it is going. One plate (the one named, else
    /// the one the project is on), or with `all` every plate that holds
    /// something and is not sliced yet, one after another.
    fn slice(self: &Arc<Self>, args: &Value) -> Result<Value, String> {
        let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
        let (id, file, choices, plates, calibration) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let file = (project.file.clone())
                .filter(|_| !project.empty())
                .ok_or("the project is empty: there is nothing to slice")?;
            let sliceable = project.sliceable();
            let plates: Vec<Option<u32>> = if all {
                sliceable
                    .into_iter()
                    .filter(|plate| !project.results.contains_key(&slot(*plate)))
                    .collect()
            } else {
                let plate = match args.get("plate").and_then(Value::as_u64) {
                    Some(plate) => u32::try_from(plate).ok(),
                    None => project.plate,
                };
                if !sliceable.contains(&plate) {
                    return Err(match plate {
                        Some(plate) => format!("plate {plate} has nothing printable on it"),
                        None => "the project has plates; none was named".into(),
                    });
                }
                vec![plate]
            };
            if plates.is_empty() {
                return Err("every plate that holds something is sliced already".into());
            }
            (
                project.id,
                file,
                project.choices.clone(),
                plates,
                project.calibration.clone(),
            )
        };
        // A plate with an object reaching over its edge is not sliced
        // until the object is wholly on it or off it (Plater.cpp
        // `validate_current_plate`, whose words these are).
        let printer = self.printer_of(&choices, Some(&file))?;
        let printer = printer.as_ref().map(|(_, printer)| printer);
        let bed = printer
            .and_then(|printer| bed_of(printer))
            .map(edge_engine::Bed::of);
        let edge = printer.and_then(|printer| edge_engine::BedEdge::in_settings(printer));
        let height = printer.and_then(|printer| height_of(printer));
        let plates: Vec<Option<u32>> = plates
            .into_iter()
            .filter(|plate| {
                !edit::over_the_edge(&file, bed.as_ref(), edge.as_ref(), height, *plate)
            })
            .collect();
        if plates.is_empty() {
            return Err(i18n::tr(edit::OVER_THE_EDGE));
        }
        self.last_used(&choices, file.settings.as_deref());
        self.last_process(&choices);
        // The presets are found before anything starts, so a name that
        // is not there is said at once.
        // Nobody may have looked at the nozzles since one was changed.
        let (choices, basis) = self.fitted(id, choices, Some(&file))?;
        // Nor is one whose filaments do not go together or on the build
        // plate, or lay nothing (`held.rs`).
        let mixing = prefs::on(&lock(&self.state).store.data.prefs, prefs::MIXING);
        let held = held::by_filaments(&choices, &basis, &file, mixing).plates;
        let first = plates.first().map(|plate| slot(*plate));
        let plates: Vec<Option<u32>> = plates
            .into_iter()
            .filter(|plate| !held.contains_key(&slot(*plate)))
            .collect();
        if plates.is_empty() {
            let said = first.and_then(|first| held.get(&first).cloned());
            return Err(said.unwrap_or_default());
        }
        // Nor is anything with curved tops on a print head no curved print
        // has checked, until that is accepted (`head_risk.rs`).
        let accepted = head_risk::accepted(&lock(&self.state).store.data);
        if let Some(risk) = head_risk::outstanding(&choices, &basis, &file, &accepted) {
            return Err(head_risk::question(&risk));
        }
        let mut overrides = settings::overrides(&choices, &basis);
        overrides.curved_tops = accepted;
        if let Some(different) = self.different_settings(&choices, Some(&file))? {
            (overrides.settings).insert("different_settings_to_system", different);
        }
        // The ironing flow test named after its filament (`calib.rs`).
        let file = self.name_ironing_tests(
            id,
            file,
            calibration.as_ref(),
            &basis.chosen,
            &overrides,
            bed.as_ref(),
        )?;
        // Your own costs, before they are laid over the presets'.
        let named = self.costs_named(&choices, &basis, &overrides)?;
        overrides.calibration = calibration;
        let chosen = basis.chosen;

        let (work, run, prices) = {
            let mut state = lock(&self.state);
            let prices = prefs::on(&state.store.data.prefs, prefs::PRICES);
            if prices {
                named.lay_over(&state.costs.own, &mut overrides);
            }
            let asks = prefs::on(&state.store.data.prefs, prefs::LOW_MEMORY);
            let at = state
                .index_of(id)
                .ok_or_else(|| format!("there is no project {id}"))?;
            let project = &mut state.projects[at];
            // One that was called off may still be winding down; its
            // answer is no longer wanted, so a new one may start.
            let running = project.work.as_ref().is_some_and(|work| {
                !work.cancel.load(Ordering::Relaxed) && lock(&work.progress).state == "slicing"
            });
            if running {
                return Err("a slice is already running".into());
            }
            project.run += 1;
            let work = Arc::new(Work {
                progress: Mutex::new(Progress {
                    run: project.run,
                    state: "slicing",
                    label: "Reading the model",
                    step: 1,
                    plate: plates[0],
                    at: 0,
                    of: plates.len(),
                    error: None,
                }),
                cancel: AtomicBool::new(false),
                memory: memory::Guard::default(),
            });
            memory::watch(
                work.clone(),
                self.memory_floor.load(Ordering::Relaxed),
                asks,
            );
            for plate in &plates {
                project.results.remove(&slot(*plate));
                project.failures.remove(&slot(*plate));
            }
            project.work = Some(work.clone());
            (work, project.run, prices)
        };

        let session = self.clone();
        // What the slice says is said in the call's language.
        let language = i18n::current();
        std::thread::spawn(move || {
            i18n::with(language, || {
                let mut errors: Vec<String> = Vec::new();
                let mut cancelled = false;
                let mut compared = Vec::new();
                for (at, plate) in plates.iter().enumerate() {
                    {
                        let mut progress = lock(&work.progress);
                        progress.label = "Reading the model";
                        progress.step = 1;
                        progress.plate = *plate;
                        progress.at = at;
                    }
                    let outcome =
                        slice_plate(&file, *plate, &chosen, &overrides, prices, &named, &work);
                    if work.cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    let outcome = match outcome {
                        Ok(done) => Ok(Arc::new(done)),
                        Err(error) => {
                            let error = with_a_way_out(refused(&error));
                            errors.push(match (plate, plates.len()) {
                                (Some(plate), 2..) => format!("Plate {plate}: {error}"),
                                _ => error.clone(),
                            });
                            Err(error)
                        }
                    };
                    // Kept before it is said to be done, and only while this
                    // is still the project's slice and was not called off (an
                    // edit calls it off with the session locked, so what is
                    // kept here is never of a model that has changed since).
                    // The two locks are never held together.
                    let mut state = lock(&session.state);
                    if work.cancel.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    let project =
                        state
                            .index_of(id)
                            .map(|at| &mut state.projects[at])
                            .filter(|project| {
                                project
                                    .work
                                    .as_ref()
                                    .is_some_and(|current| Arc::ptr_eq(current, &work))
                            });
                    match (project, outcome) {
                        (Some(project), Ok(done)) => {
                            compared.push((project.name.clone(), *plate, done.clone()));
                            project.results.insert(slot(*plate), done);
                        }
                        (Some(project), Err(error)) => {
                            project.failures.insert(slot(*plate), error);
                        }
                        (None, _) => {}
                    }
                }
                let compared: Vec<_> = (compared.into_iter())
                    .filter_map(|(name, plate, done)| session.compare_keep(id, &name, plate, done))
                    .collect();
                let mut progress = lock(&work.progress);
                if cancelled {
                    progress.state = "cancelled";
                } else if errors.is_empty() {
                    progress.state = "done";
                    progress.at = plates.len();
                } else {
                    progress.state = "failed";
                    progress.error = Some(errors.join("\n"));
                }
                drop(progress);
                // Nobody waits for these.
                compared.iter().for_each(|kept| kept.ready());
            })
        });
        Ok(json!({ "project": id, "run": run }))
    }
}

/// Why a plate was not sliced, with what helps where objects printed one
/// after the other stand in one another's way (Plater.cpp l.31095, which
/// says it of every plate printed by object).
fn with_a_way_out(why: String) -> String {
    let near = "is too close to others, and collisions may be caused.";
    match why.contains(near) {
        true => format!("{why}\n{}", way_out()),
        false => why,
    }
}

/// What helps objects printed one after the other that stand too close.
fn way_out() -> String {
    i18n::tr("Print By Object: \nSuggest to use auto-arrange to avoid collisions when printing.")
        .replace(" \n", " ")
}

/// The features in the order the reference's legend lists them: that of
/// its roles (libvgcode `EGCodeExtrusionRole`).
const LEGEND: [Role; 18] = [
    Role::Perimeter,
    Role::ExternalPerimeter,
    Role::OverhangPerimeter,
    Role::SparseInfill,
    Role::SolidInfill,
    Role::TopSolidInfill,
    Role::Ironing,
    Role::BridgeInfill,
    Role::GapFill,
    Role::Skirt,
    Role::Support,
    Role::SupportInterface,
    Role::PrimeTower,
    Role::BottomSurface,
    Role::InternalBridge,
    Role::Brim,
    Role::OverSupportPerimeter,
    Role::BottomOverSupport,
];

/// The project's filament, from 1, that a slice's filament `slot` (from 1)
/// is ([`edge_engine::Sliced::tools`]).
pub(crate) fn filament_of(sliced: &edge_engine::Sliced, slot: usize) -> usize {
    edge_engine::Names::new(sliced.tools.as_deref()).of(slot)
}

fn summary(done: &Done, plate: Option<u32>, vibrates: bool, own: &costs::Own) -> Value {
    let sliced = &done.sliced;
    let print = &sliced.print;
    // The features in the print, without copying a line of it.
    let mut present: Vec<&'static str> = Vec::new();
    // The narrowest and the widest line of the walls, fill, supports,
    // skirt and brim, for colouring by width.
    let mut widths: Option<(f64, f64)> = None;
    {
        let loops = sliced
            .walls_by
            .iter()
            .flatten()
            .flat_map(|layer| &layer.loops)
            .chain(sliced.around.iter().flatten())
            .map(|line| (line.role, Some(line.flow.width)));
        let paths = sliced
            .fills_by
            .iter()
            .flatten()
            .flatten()
            .chain(sliced.supports.iter().flatten())
            .map(|line| (line.role, Some(line.flow.width)));
        let tower = sliced
            .tower
            .layers
            .iter()
            .any(|layer| !layer.finish.is_empty())
            .then_some((Role::PrimeTower, None));
        let mut seen = [false; LEGEND.len()];
        for (role, width) in loops.chain(paths).chain(tower) {
            let name = role_name(role);
            if let Some(at) = LEGEND.iter().position(|known| role_name(*known) == name) {
                seen[at] = true;
            }
            if let Some(width) = width {
                let (least, most) = widths.unwrap_or((width, width));
                widths = Some((least.min(width), most.max(width)));
            }
        }
        for (role, seen) in LEGEND.iter().zip(seen) {
            if seen {
                present.push(role_name(*role));
            }
        }
    }

    // Three kinds of thing to say, kept apart: what is wrong with this
    // print, what was settled for the person, and what the settings ask
    // for that this engine does not do yet.
    let sentence = |phrase: &str| {
        let mut letters = phrase.chars();
        letters.next().map_or(String::new(), |first| {
            let end = if phrase.ends_with('.') { "" } else { "." };
            format!("{}{}{end}", first.to_uppercase(), letters.as_str())
        })
    };
    let mut problems: Vec<String> = Vec::new();
    // The reference shows this over the preview and leaves it to the person
    // (GLCanvas3D.cpp `_set_warning_notification`, PartPlate.hpp
    // `is_slice_result_valid`).
    if let Some(conflict) = &sliced.conflict {
        problems.push(conflict.said_as(&i18n::tr(edge_engine::Conflict::MESSAGE)));
    }
    // The reference shows this over the preview and leaves it to the person.
    problems.extend(
        sliced
            .empty_layers
            .iter()
            .map(|empty| empty.said_as(i18n::tr)),
    );
    if print.machine_start_gcode.is_none() {
        problems.push(
            "No printer was chosen: the G-code has a generic start and end, and is only good for looking at."
                .to_owned(),
        );
    }
    problems.extend(sliced.without_a_tool().map(|filament| {
        format!(
            "Filament {filament} is used, but the printer has {} tools; T{} is written, as the C++ \
             slicer writes it, and the printer may not accept it.",
            print.tools,
            filament - 1
        )
    }));
    problems.extend(sliced.open_outlines.iter().map(ToString::to_string));
    problems.extend((sliced.warnings.iter()).map(|warning| warning.said_in(&i18n::tr)));
    let skipped: usize = sliced
        .walls_by
        .iter()
        .flatten()
        .map(|layer| layer.gaps_skipped)
        .sum();
    if skipped > 0 {
        problems.push(format!(
            "{skipped} gap(s) between walls were left empty; their centre line could not be worked out."
        ));
    }
    let mut remarks: Vec<String> = sliced
        .remarks
        .iter()
        .map(|remark| sentence(remark))
        .collect();
    for warning in done.gcode.iter().flat_map(|gcode| &gcode.warnings) {
        let said = warning.said_in(&i18n::tr);
        match warning {
            // Shown unless Preferences has it off (InfillVibration.cpp
            // `slicing_warning_switched_off`).
            edge_engine::Warning::Vibrates(_) if vibrates => problems.push(said),
            edge_engine::Warning::Vibrates(_) => {}
            // What the reference shows once a plate is sliced
            // (`SlicingPreciseSeamWarning`, `SlicingHeadCollision`,
            // `SlicingCurvedTopsHeadCheck`).
            edge_engine::Warning::PreciseSeam(_)
            | edge_engine::Warning::Head(_)
            | edge_engine::Warning::ShortFanVisits(_) => {
                problems.push(said);
            }
            // A warm bed under a soft filament, as most PLA on textured PEI
            // has it: found out by the reference's window too, which does
            // not show it.
            edge_engine::Warning::Softens(_) => {}
            // The reference's window finds the others out and does not show
            // them; its remote slicing tells them.
            _ => remarks.push(said),
        }
    }
    match &done.bed_type {
        BedType::Settled => {}
        BedType::PrinterDefault(plate) => remarks.push(format!(
            "No bed surface was chosen; the printer's own default, {plate}, sets the bed temperature."
        )),
        BedType::Assumed => remarks.push(
            "No bed surface was chosen; Cool Plate is assumed for the bed temperature.".to_owned(),
        ),
    }
    let mut gaps: Vec<String> = Vec::new();
    if let Some(pattern) = &sliced.infill.unsupported_pattern {
        gaps.push(format!(
            "sparse_infill_pattern \"{pattern}\": grid is used in its place"
        ));
    }
    gaps.extend(sliced.notes().cloned());
    // What was set and never asked for changes nothing in the print: it is not
    // said with it. The settings pages mark such a setting.

    let gcode = match &done.gcode {
        Err(error) => json!({ "error": error }),
        Ok(gcode) => {
            let summary = &gcode.summary;
            // With what the printer's own G-code flushes and draws, as the
            // file says it.
            let used = summary.filament_mm3 + summary.templates_mm3;
            let share = used / summary.filament_mm3.max(1e-9);
            json!({
                "bytes": gcode.text.len(),
                "filament_m": summary.filament_mm / 1e3 * share,
                "grams": print.filament_density.map(|density| used / 1e3 * density),
                "travel_m": summary.travel_mm / 1e3,
                "minutes": summary.seconds / 60.0,
                "timed": summary.timed.map(|model| match model {
                    edge_gcode::TimeModel::Klipper => "klipper",
                    edge_gcode::TimeModel::Reference => "acceleration",
                }),
                "retractions": summary.retractions,
                "tool_changes": summary.tool_changes,
                "slowed_layers": summary.slowed_layers,
                "costs": costs::of_plate(summary, &sliced.settings, |slot| filament_of(sliced, slot), Some((&done.named, own))),
            })
        }
    };
    let timings = sliced.timings;
    let ms = |time: std::time::Duration| time.as_secs_f64() * 1e3;
    let heights = (0..sliced.layers.len())
        .map(|index| sliced.height_of(index))
        .fold(None, |range: Option<(f64, f64)>, height| {
            let (least, most) = range.unwrap_or((height, height));
            Some((least.min(height), most.max(height)))
        });
    let round = |range: Option<(f64, f64)>| {
        range.map(|(least, most)| [(least * 1e3).round() / 1e3, (most * 1e3).round() / 1e3])
    };
    json!({
        "plate": plate,
        "widths": round(widths),
        "heights": round(heights),
        "model": done.model.file_name().map(|name| name.to_string_lossy()),
        "stem": done.model.file_stem().map(|name| name.to_string_lossy()),
        "layers": sliced.layers.len(),
        "layer_height": sliced.layer_height,
        "first_layer_height": sliced.first_layer_height,
        "bed": print.bed,
        "printer_ready": print.machine_start_gcode.is_some(),
        "view": done.view,
        "filaments": sliced.used,
        // Their numbers in the project, where they are put on other tools
        // and the G-code goes by the tools'.
        "filament_numbers": sliced.used.iter()
            .map(|slot| filament_of(sliced, *slot)).collect::<Vec<_>>(),
        "colours": sliced.settings.texts("filament_colour"),
        "roles": present,
        "problems": problems,
        "remarks": remarks,
        "gaps": gaps,
        "gcode": gcode,
        "ms": {
            "layers": ms(timings.slice),
            "walls": ms(timings.perimeters),
            "supports": ms(timings.supports),
            "surfaces": ms(timings.surfaces),
            "fill": ms(timings.fill),
        },
    })
}

/// One layer's lines: feature, width in mm, filament, whether closed, and
/// the points as x, y, x, y in mm.
fn layer(sliced: &Sliced, index: usize) -> Result<Value, String> {
    if index >= sliced.layers.len() {
        return Err(format!(
            "there is no layer {index}; there are {}",
            sliced.layers.len()
        ));
    }
    // To the micrometre: finer than a screen shows and a third the text.
    let mm = |units| (unscaled(units) * 1e3).round() / 1e3;
    let strokes: Vec<Value> = sliced
        .strokes(index)
        .iter()
        .map(|stroke| {
            let points: Vec<f64> = stroke
                .points
                .iter()
                .flat_map(|point| [mm(point.x), mm(point.y)])
                .collect();
            json!({
                "r": role_name(stroke.role),
                "w": (stroke.width * 1e3).round() / 1e3,
                "f": stroke.filament,
                "c": stroke.closed,
                "p": points,
            })
        })
        .collect();
    Ok(json!({
        "index": index,
        "z": (sliced.top_of(index) * 1e3).round() / 1e3,
        "height": sliced.height_of(index),
        "strokes": strokes,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: &str = "tests/data/support_corpus/twopart_groups.3mf";
    const THREE_PLATES: &str = "tests/mcbrim_test.3mf";
    const BARE: &str = "resources/handy_models/OrcaToleranceTest.stl";
    const MACHINE: &str = "Snapmaker U1 (0.4 nozzle)";

    /// A packaged app reads what came with it, wherever it is put.
    #[test]
    fn a_packaged_app_has_its_profiles_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let mac = dir.path().join("EdgeSlicerRS.app/Contents");
        let windows = dir.path().join("EdgeSlicerRS");
        for (program, profiles) in [
            (
                mac.join("MacOS/edge-desktop"),
                mac.join("Resources/resources/profiles"),
            ),
            (
                windows.join("EdgeSlicerRS.exe"),
                windows.join("resources/profiles"),
            ),
        ] {
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            assert_eq!(profiles_packed(&program), None);
            std::fs::create_dir_all(&profiles).unwrap();
            let found = profiles_packed(&program).unwrap();
            assert_eq!(
                found.canonicalize().unwrap(),
                profiles.canonicalize().unwrap()
            );
        }
    }

    fn reference(path: &str) -> String {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../reference/EdgeSlicer")
            .join(path)
            .to_string_lossy()
            .into_owned()
    }

    fn ask(session: &Arc<Session>, name: &str, args: Value) -> Value {
        session
            .call(name, &args)
            .unwrap_or_else(|error| panic!("{name} {args}: {error}"))
    }

    fn refused(session: &Arc<Session>, name: &str, args: Value) -> String {
        session
            .call(name, &args)
            .expect_err("the call should be refused")
    }

    fn open(session: &Arc<Session>, path: &str) -> u64 {
        ask(session, "project_open", json!({ "path": reference(path) }))["id"]
            .as_u64()
            .unwrap()
    }

    /// The strip as it reads: each project's name, the shown one starred.
    fn strip(session: &Arc<Session>) -> Vec<String> {
        let listing = ask(session, "projects", Value::Null);
        listing["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|project| {
                let star = if project["id"] == listing["active"] {
                    "*"
                } else {
                    ""
                };
                format!("{}{star}", project["name"].as_str().unwrap())
            })
            .collect()
    }

    fn wait(session: &Arc<Session>, project: u64) -> Value {
        loop {
            let status = ask(session, "status", json!({ "project": project }));
            if status["state"] != "slicing" {
                return status;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// The project's entry in the strip once `is` holds of it.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn entry(session: &Arc<Session>, project: u64, is: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..12_000 {
            let listing = ask(session, "projects", Value::Null);
            let entries = listing["projects"].as_array().unwrap();
            let one = entries.iter().find(|one| one["id"] == project).unwrap();
            if is(one) {
                return one.clone();
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("it never came");
    }

    /// Memory runs low while a plate is sliced (Plater.cpp `reslice`): the
    /// slice waits for an answer, once, and goes on or stops by it.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn a_slice_that_runs_out_of_memory_waits_for_an_answer() {
        let session = Arc::new(Session::new(None));
        let project = open(&session, THREE_PLATES);
        choose_presets(&session, project, 4);
        session.memory_floor.store(u64::MAX, Ordering::Relaxed);
        let of = json!({ "project": project });
        let asked = |one: &Value| one["memory"]["title"] == "Memory Usage Warning";
        ask(&session, "slice", of.clone());
        let one = entry(&session, project, asked);
        assert_eq!(one["memory"]["ok"], "Yes, Continue");
        // It waits.
        std::thread::sleep(std::time::Duration::from_millis(300));
        let at = ask(&session, "status", of.clone());
        std::thread::sleep(std::time::Duration::from_millis(700));
        let waits = ask(&session, "status", of.clone());
        assert_eq!(
            (&waits["state"], &waits["step"]),
            (&json!("slicing"), &at["step"])
        );
        // "No, Stop".
        ask(&session, "cancel", of.clone());
        assert_eq!(wait(&session, project)["state"], "cancelled");
        assert_eq!(entry(&session, project, |_| true)["memory"], Value::Null);

        // "Yes, Continue": to the end, and not asked again of that slice. An
        // answer to the one before does nothing.
        ask(&session, "slice", of.clone());
        let one = entry(&session, project, asked);
        let run = one["run"].as_u64().unwrap();
        let answer = |run: u64| json!({ "project": project, "run": run, "quiet": true });
        ask(&session, "memory_continue", answer(run - 1));
        assert!(asked(&entry(&session, project, |_| true)));
        ask(&session, "memory_continue", answer(run));
        assert_eq!(entry(&session, project, |_| true)["memory"], Value::Null);
        assert_eq!(wait(&session, project)["state"], "done");

        // With "Don't ask again" it is only said, and the slice goes on.
        let values = ask(&session, "preferences", Value::Null)["values"].clone();
        assert_eq!(values["warn_low_memory_slicing"], "false");
        ask(&session, "slice", of.clone());
        let one = entry(&session, project, |one| !one["memory"].is_null());
        assert!(one["memory"]["notice"].is_string(), "{one}");
        assert_eq!(wait(&session, project)["state"], "done");

        // With enough left nothing is said.
        session.memory_floor.store(1, Ordering::Relaxed);
        ask(&session, "slice", of);
        assert_eq!(wait(&session, project)["state"], "done");
        assert_eq!(entry(&session, project, |_| true)["memory"], Value::Null);
    }

    /// The printer's usual process and filament, chosen for a project as
    /// the page chooses them when it is opened.
    fn choose_presets(session: &Arc<Session>, project: u64, filaments: usize) -> Value {
        let presets = ask(
            session,
            "presets",
            json!({ "vendor": "Snapmaker", "machine": MACHINE }),
        );
        let filament = presets["filaments"][0].as_str().unwrap();
        ask(
            session,
            "project_set",
            json!({
                "project": project, "source": "presets", "vendor": "Snapmaker",
                "machine": MACHINE, "process": presets["processes"][0],
                "filaments": vec![filament; filaments], "initial": true,
            }),
        )
    }

    #[test]
    fn a_wall_thinner_than_its_line_is_among_the_problems() {
        // A block 10 mm wide, and beside it a wall 0.25 mm thick.
        let corners = |[x0, y0]: [f64; 2], [x1, y1]: [f64; 2]| {
            [0, 1, 2, 3, 4, 5, 6, 7].map(|at: usize| {
                let x = if matches!(at % 4, 1 | 2) { x1 } else { x0 };
                let y = if at % 4 > 1 { y1 } else { y0 };
                format!("vertex {x} {y} {}", if at > 3 { 4 } else { 0 })
            })
        };
        let faces = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        let mut stl = "solid thin\n".to_owned();
        for corners in [
            corners([0.0, 0.0], [10.0, 10.0]),
            corners([12.0, 0.0], [12.25, 10.0]),
        ] {
            for face in faces {
                let [a, b, c] = face.map(|at: usize| &corners[at]);
                stl +=
                    &format!("facet normal 0 0 0\nouter loop\n{a}\n{b}\n{c}\nendloop\nendfacet\n");
            }
        }
        stl += "endsolid thin\n";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("thin.stl");
        std::fs::write(&path, stl).unwrap();
        let session = Arc::new(Session::with_settings(None, None));
        let id = ask(
            &session,
            "project_open",
            json!({ "path": path.to_string_lossy() }),
        )["id"]
            .as_u64()
            .unwrap();
        choose_presets(&session, id, 1);
        ask(&session, "slice", json!({}));
        let status = wait(&session, id);
        assert_eq!(status["state"], "done", "{status}");
        let summary = ask(&session, "summary", Value::Null);
        let problems = summary["problems"].as_array().unwrap();
        assert!(
            (problems.iter()).any(|said| {
                let said = said.as_str().unwrap();
                said.contains("thin feature") && said.contains("Fine detail")
            }),
            "{problems:?}"
        );
    }

    #[test]
    fn the_language_is_chosen_from_the_systems_kept_and_changed() {
        let dir = tempfile::tempdir().unwrap();
        let start = || Arc::new(Session::with_settings(None, Some(dir.path().to_path_buf())));
        let session = start();
        // The first run: the system's language, where there is a catalog.
        let answer = ask(
            &session,
            "language",
            json!({ "system": ["de-AT", "en-US"] }),
        );
        assert_eq!(answer["language"], "de_DE");
        assert_eq!(answer["catalog"], "de");
        assert_eq!(
            answer["table"]["messages"]["Lay on face"],
            "Auf Fläche legen"
        );
        let names: Vec<&str> = answer["languages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|language| language["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), 20);
        assert_eq!(&names[..3], ["Catalan", "中文(繁体)", "中文(简体)"]);
        assert!(names.contains(&"English") && names.contains(&"Deutsch"));
        // What a call composes is in it.
        let said = refused(&session, "language_set", json!({ "language": "xx" }));
        assert_eq!(said, "there is no language xx");
        let said = refused(&session, "print_send", json!({ "name": "a.gcode" }));
        assert!(!said.is_empty());
        // Kept: the next run is in German whatever the system says.
        drop(session);
        let session = start();
        let answer = ask(&session, "language", json!({ "system": ["fr-FR"] }));
        assert_eq!(answer["language"], "de_DE");
        // Changed in the app, and kept.
        let answer = ask(&session, "language_set", json!({ "language": "zh_CN" }));
        assert_eq!(answer["language"], "zh_CN");
        assert_eq!(answer["table"]["language"], "zh_CN");
        drop(session);
        let session = start();
        let answer = ask(&session, "language", json!({}));
        assert_eq!(answer["language"], "zh_CN");
        // English is a language like the others: its table is the en
        // catalog's.
        let answer = ask(&session, "language_set", json!({ "language": "en_GB" }));
        assert_eq!(answer["table"]["messages"]["Lay on face"], "Lay on Face");
        let kept = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
        assert!(kept.contains("\"language\": \"en_GB\""), "{kept}");
    }

    #[test]
    fn a_system_language_without_a_catalog_is_english() {
        let dir = tempfile::tempdir().unwrap();
        let session = Arc::new(Session::with_settings(None, Some(dir.path().to_path_buf())));
        let answer = ask(
            &session,
            "language",
            json!({ "system": ["fi-FI", "de-DE"] }),
        );
        assert_eq!(answer["language"], "en_GB");
        // A message composed by a call in German, and the same in English.
        ask(&session, "language_set", json!({ "language": "de_DE" }));
        let german = i18n::with(i18n::catalog(i18n::find("de").unwrap()), || {
            i18n::tr("Plate bed types reset")
        });
        assert_eq!(german, "Druckbetttypen der Druckplatten zurückgesetzt");
        let said = session
            .call(
                "process_set",
                &json!({ "key": "layer_height", "value": "thin" }),
            )
            .unwrap_err();
        assert!(said.contains("Ungültige Zahl."), "{said}");
    }

    #[test]
    fn a_project_is_opened_sliced_looked_through_and_exported() {
        let session = Arc::new(Session::new(None));
        // A window starts with one project, new and empty.
        assert_eq!(strip(&session), ["Untitled*"]);
        assert!(session.call("summary", &Value::Null).is_err());
        assert!(refused(&session, "slice", json!({})).contains("empty"));
        // The file takes its place.
        let id = open(&session, SMALL);
        assert_eq!(id, 1);
        assert_eq!(strip(&session), ["twopart_groups*"]);
        let opened = ask(&session, "project", Value::Null);
        assert_eq!(opened["has_settings"], true);
        assert_eq!(opened["used"], json!([1]));
        assert_eq!(opened["file"], "twopart_groups.3mf");
        assert_eq!(opened["choices"]["source"], "project");
        assert_eq!(opened["dirty"], false);
        assert_eq!(opened["sliced"], false);
        assert_eq!(opened["status"]["state"], "idle");

        ask(&session, "slice", json!({}));
        let status = wait(&session, id);
        assert_eq!(status["state"], "done", "{status}");
        assert_eq!(status["step"], status["steps"]);

        let summary = ask(&session, "summary", Value::Null);
        assert_eq!(summary["layers"], 60);
        assert!(summary["gcode"]["filament_m"].as_f64().unwrap() > 0.5);
        // Its deck reaches far out with no supports under it, and that is
        // all there is to say; what the profile asks for and is not
        // done is listed apart, and may be nothing: this project's one
        // such setting, loops in narrow solid areas, is followed now.
        assert_eq!(
            summary["problems"],
            json!(["It seems object assembly has floating cantilever. \
                 Please re-orient the object or enable support generation."])
        );
        assert!(summary["gaps"].is_array());
        let roles = summary["roles"].as_array().unwrap();
        assert!(roles.contains(&json!("Outer wall")) && roles.contains(&json!("Bridge")));
        // In the reference's order: the inner wall is listed first.
        assert_eq!(roles[0], "Inner wall");
        let [narrow, wide] =
            [&summary["widths"][0], &summary["widths"][1]].map(|w| w.as_f64().unwrap());
        assert!(
            0.1 < narrow && narrow <= wide && wide < 2.0,
            "{narrow} {wide}"
        );
        // The thinnest and the thickest layer: the first is the thicker.
        assert_eq!(summary["heights"][0], summary["layer_height"]);
        assert_eq!(summary["heights"][1], summary["first_layer_height"]);

        let layer = ask(&session, "layer", json!({ "index": 3 }));
        let strokes = layer["strokes"].as_array().unwrap();
        assert!(!strokes.is_empty());
        assert!(
            strokes
                .iter()
                .all(|stroke| stroke["p"].as_array().unwrap().len() >= 4)
        );
        assert!(session.call("layer", &json!({ "index": 60 })).is_err());
        assert!(session.call("layer", &json!({})).is_err());

        let out = std::env::temp_dir().join(format!("edge-desktop-{}.gcode", std::process::id()));
        let written = ask(&session, "export", json!({ "path": out }));
        let text = std::fs::read(&out).unwrap();
        std::fs::remove_file(&out).unwrap();
        assert_eq!(written["bytes"], text.len());
        assert!(text.starts_with(b"; HEADER_BLOCK_START"));

        // The strip's tick: every plate that holds something is sliced.
        let tile = &ask(&session, "projects", Value::Null)["projects"][0];
        assert_eq!(tile["plates_with_objects"], 1);
        assert_eq!(tile["plates_sliced"], 1);
        assert_eq!(tile["slicing"], false);
        // There is nothing left for "Slice all" to do.
        assert!(refused(&session, "slice", json!({ "all": true })).contains("already"));
    }

    #[test]
    fn a_bare_model_is_sliced_with_presets_picked_from_the_lists() {
        let session = Arc::new(Session::new(None));
        let library = ask(&session, "library", Value::Null);
        assert!(
            library["vendors"]
                .as_array()
                .unwrap()
                .contains(&json!("Snapmaker"))
        );
        let machines = ask(&session, "machines", json!({ "vendor": "Snapmaker" }));
        assert!(
            machines["machines"]
                .as_array()
                .unwrap()
                .contains(&json!(MACHINE))
        );

        // A file that is not there is said, and opens nothing.
        let missing = refused(
            &session,
            "project_open",
            json!({ "path": reference("tests/no_such_model.stl") }),
        );
        assert!(missing.contains("no_such_model"), "{missing}");
        assert_eq!(strip(&session), ["Untitled*"]);

        let id = open(&session, BARE);
        let opened = ask(&session, "project", Value::Null);
        assert_eq!(opened["has_settings"], false);
        assert_eq!(opened["choices"]["source"], "presets");
        assert_eq!(opened["plates"], json!([]));
        // It has no settings of its own to go back to.
        assert!(
            refused(&session, "project_set", json!({ "source": "project" }))
                .contains("no settings")
        );
        // A preset that is not there is said before anything starts.
        ask(
            &session,
            "project_set",
            json!({ "vendor": "Snapmaker", "machine": "no such" }),
        );
        assert!(session.call("slice", &json!({})).is_err());
        assert_eq!(ask(&session, "status", Value::Null)["state"], "idle");

        choose_presets(&session, id, 1);
        ask(&session, "slice", json!({}));
        let status = wait(&session, id);
        assert_eq!(status["state"], "done", "{status}");
        let summary = ask(&session, "summary", Value::Null);
        assert_eq!(summary["printer_ready"], true);
        assert!(summary["bed"].is_array());
        // No bed surface was chosen, which is said; one chosen is not.
        let said = |summary: &Value| {
            summary["remarks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|remark| remark.as_str().unwrap().contains("bed surface"))
        };
        assert!(said(&summary), "{}", summary["remarks"]);

        // A plate of several filaments, with a preset for each and a bed
        // chosen, in a project of its own beside the first.
        let project = open(&session, THREE_PLATES);
        assert_eq!(strip(&session), ["OrcaToleranceTest", "mcbrim_test*"]);
        let opened = ask(&session, "project_set", json!({ "plate": 2 }));
        let used = opened["plates"][1]["filaments"].as_array().unwrap();
        assert!(used.len() > 1, "{used:?}");
        let highest = opened["filament_count"].as_u64().unwrap() as usize;
        assert!(highest >= used.len());
        choose_presets(&session, project, highest);
        ask(
            &session,
            "project_set",
            json!({ "bed_type": "Textured PEI Plate" }),
        );
        ask(&session, "slice", json!({}));
        let status = wait(&session, project);
        assert_eq!(status["state"], "done", "{status}");
        assert_eq!(status["plate"], 2);
        let summary = ask(&session, "summary", Value::Null);
        assert_eq!(summary["plate"], 2);
        assert!(!said(&summary), "{}", summary["remarks"]);
        assert!(summary["gcode"]["tool_changes"].as_u64().unwrap() > 0);
        // More filaments than the printer has tools is a problem with this print.
        assert!(
            summary["problems"]
                .as_array()
                .unwrap()
                .iter()
                .any(|problem| problem.as_str().unwrap().contains("tools"))
        );
        // The first project still has its own slice.
        let first = ask(&session, "summary", json!({ "project": id }));
        assert_eq!(first["model"], "OrcaToleranceTest.stl");
        // Only plate 2 of the second is sliced.
        assert!(session.call("summary", &json!({ "plate": 1 })).is_err());
    }

    #[test]
    fn projects_are_opened_side_by_side_switched_reordered_and_closed() {
        let session = Arc::new(Session::new(None));
        let small = open(&session, SMALL);
        let bare = open(&session, BARE);
        // A file goes in a new project right after the one shown.
        assert_eq!(strip(&session), ["twopart_groups", "OrcaToleranceTest*"]);
        // Open already: its own project is shown, and no second one made.
        let again = ask(
            &session,
            "project_open",
            json!({ "path": reference(SMALL) }),
        );
        assert_eq!(again["already"], true);
        assert_eq!(again["id"], small);
        assert_eq!(strip(&session), ["twopart_groups*", "OrcaToleranceTest"]);

        // A new project goes next to the one shown.
        let untitled = ask(&session, "project_new", json!({}))["id"]
            .as_u64()
            .unwrap();
        assert_eq!(
            strip(&session),
            ["twopart_groups", "Untitled*", "OrcaToleranceTest"]
        );
        // One that is new and untouched is simply started again.
        assert_eq!(ask(&session, "project_new", json!({}))["id"], untitled);
        assert_eq!(strip(&session).len(), 3);
        // Touched, it stays, and the next one is numbered.
        let touched = ask(&session, "project_set", json!({ "bed_type": "Cool Plate" }));
        assert_eq!(touched["dirty"], true);
        ask(&session, "project_new", json!({}));
        let all = [
            "twopart_groups",
            "Untitled",
            "Untitled 2*",
            "OrcaToleranceTest",
        ];
        assert_eq!(strip(&session), all);

        // Next and previous go round the ends.
        ask(&session, "project_cycle", json!({ "step": 1 }));
        assert_eq!(strip(&session)[3], "OrcaToleranceTest*");
        ask(&session, "project_cycle", json!({ "step": 1 }));
        assert_eq!(strip(&session)[0], "twopart_groups*");
        ask(&session, "project_cycle", json!({ "step": -1 }));
        assert_eq!(strip(&session)[3], "OrcaToleranceTest*");
        assert!(refused(&session, "project_cycle", json!({})).contains("step"));
        ask(&session, "project_select", json!({ "id": untitled }));
        assert_eq!(strip(&session)[1], "Untitled*");
        assert!(refused(&session, "project_select", json!({ "id": 99 })).contains("no project 99"));
        assert!(refused(&session, "project", json!({ "project": 99 })).contains("no project 99"));

        // Dragged to another place in the strip.
        ask(&session, "project_move", json!({ "id": small, "index": 3 }));
        assert_eq!(
            strip(&session),
            [
                "Untitled*",
                "Untitled 2",
                "OrcaToleranceTest",
                "twopart_groups"
            ]
        );
        ask(&session, "project_move", json!({ "id": bare, "index": 0 }));
        assert_eq!(
            strip(&session),
            [
                "OrcaToleranceTest",
                "Untitled*",
                "Untitled 2",
                "twopart_groups"
            ]
        );
        assert!(
            refused(&session, "project_move", json!({ "id": bare, "index": 4 }))
                .contains("no place 4")
        );
        assert!(
            refused(&session, "project_move", json!({ "id": 99, "index": 0 }))
                .contains("no project")
        );

        // What was chosen for a project would be lost: closing it asks.
        let asked = ask(&session, "project_close", json!({ "id": untitled }));
        assert_eq!(asked["closed"], false);
        assert_eq!(asked["ask"], "unsaved");
        assert_eq!(asked["name"], "Untitled");
        assert_eq!(strip(&session).len(), 4);
        // Closing the one shown shows the next one.
        let closed = ask(
            &session,
            "project_close",
            json!({ "id": untitled, "discard": true }),
        );
        assert_eq!(closed["closed"], true);
        assert_eq!(
            strip(&session),
            ["OrcaToleranceTest", "Untitled 2*", "twopart_groups"]
        );
        // One out of sight goes and nothing on screen changes.
        ask(&session, "project_close", json!({ "id": bare }));
        assert_eq!(strip(&session), ["Untitled 2*", "twopart_groups"]);
        // The last in the strip gives way to the one before it.
        ask(&session, "project_select", json!({ "id": small }));
        ask(&session, "project_close", json!({ "id": small }));
        assert_eq!(strip(&session), ["Untitled 2*"]);
        assert!(refused(&session, "project_close", json!({ "id": small })).contains("no project"));
        // The last project of all leaves a new, empty one: there is always one.
        let listing = ask(&session, "projects", Value::Null);
        let last = listing["active"].clone();
        let left = ask(&session, "project_close", json!({ "id": last }));
        assert_eq!(left["closed"], true);
        assert_eq!(strip(&session), ["Untitled*"]);
        assert_ne!(left["active"], last);
        assert_eq!(left["projects"][0]["empty"], true);
    }

    #[test]
    fn a_window_keeps_no_more_projects_than_it_may() {
        // "Maximum open projects": eight until it is set.
        const MOST: usize = 8;
        let session = Arc::new(Session::new(None));
        for _ in 1..MOST {
            ask(&session, "project_set", json!({ "wall_loops": 3 }));
            assert!(
                ask(&session, "project_new", json!({}))
                    .get("full")
                    .is_none()
            );
        }
        let names = strip(&session);
        assert_eq!(names.len(), MOST);
        assert_eq!(names[MOST - 1], format!("Untitled {MOST}*"));
        // The last one is untouched, so a file may still take its place.
        let small = open(&session, SMALL);
        assert_eq!(strip(&session)[MOST - 1], "twopart_groups*");
        // Now the window is full: nothing more is added, and it says so.
        let full = ask(&session, "project_new", json!({}));
        assert_eq!(full["full"], true);
        assert_eq!(full["max_open"], MOST);
        let full = ask(&session, "project_open", json!({ "path": reference(BARE) }));
        assert_eq!(full["full"], true);
        assert_eq!(strip(&session).len(), MOST);
        // A file open already is still shown.
        ask(&session, "project_select", json!({ "id": 1 }));
        let shown = ask(
            &session,
            "project_open",
            json!({ "path": reference(SMALL) }),
        );
        assert_eq!(shown["active"], small);
        // With one closed there is room, and its number is free again.
        let third = ask(&session, "projects", Value::Null)["projects"][2].clone();
        assert_eq!(third["name"], "Untitled 3");
        ask(
            &session,
            "project_close",
            json!({ "id": third["id"], "discard": true }),
        );
        ask(&session, "project_new", json!({}));
        let names = strip(&session);
        assert_eq!(names.len(), MOST);
        assert_eq!(names[MOST - 1], "Untitled 3*");
        // One more may be open, or only two: those open stay.
        let most = |count: u32| {
            let args = json!({ "key": "project_strip_max_open", "value": count.to_string() });
            ask(&session, "preference_set", args);
        };
        most(9);
        ask(&session, "project_set", json!({ "wall_loops": 3 }));
        assert!(
            ask(&session, "project_open", json!({ "path": reference(BARE) }))
                .get("full")
                .is_none()
        );
        assert_eq!(strip(&session).len(), 9);
        most(1);
        let full = ask(&session, "project_new", json!({}));
        assert_eq!(
            (&full["full"], &full["max_open"]),
            (&json!(true), &json!(2))
        );
        assert_eq!(strip(&session).len(), 9);
    }

    #[test]
    fn one_project_slices_while_another_is_looked_at() {
        let session = Arc::new(Session::new(None));
        let small = open(&session, SMALL);
        let plates = open(&session, THREE_PLATES);
        ask(&session, "slice", json!({ "project": small }));
        assert_eq!(wait(&session, small)["state"], "done");

        // Every plate of the second, one after another, out of sight of
        // the first.
        ask(&session, "project_select", json!({ "id": small }));
        ask(&session, "slice", json!({ "project": plates, "all": true }));
        let status = ask(&session, "status", json!({ "project": plates }));
        assert_eq!(status["state"], "slicing");
        assert_eq!(status["of"], 3);
        assert!(
            refused(&session, "slice", json!({ "project": plates })).contains("already running")
        );
        // The first is looked through meanwhile, and sliced again.
        let listing = ask(&session, "projects", Value::Null);
        assert_eq!(listing["projects"][1]["slicing"], true);
        assert_eq!(listing["projects"][0]["slicing"], false);
        assert_eq!(ask(&session, "summary", Value::Null)["layers"], 60);
        assert!(
            !ask(&session, "layer", json!({ "index": 0 }))["strokes"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(ask(&session, "status", Value::Null)["state"], "done");
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, small)["state"], "done");
        assert_eq!(ask(&session, "summary", Value::Null)["layers"], 60);

        let status = wait(&session, plates);
        assert_eq!(status["state"], "done", "{status}");
        assert_eq!(status["at"], 3);
        let tile = &ask(&session, "projects", Value::Null)["projects"][1];
        assert_eq!(tile["plates_with_objects"], 3);
        assert_eq!(tile["plates_sliced"], 3);
        let detail = ask(&session, "project", json!({ "project": plates }));
        for plate in detail["plates"].as_array().unwrap() {
            assert_eq!(plate["sliced"], true);
            let summary = ask(
                &session,
                "summary",
                json!({ "project": plates, "plate": plate["id"] }),
            );
            assert_eq!(summary["plate"], plate["id"]);
            assert_eq!(summary["model"], "mcbrim_test.3mf");
        }

        // A slice called off leaves nothing behind, and another may start
        // at once.
        ask(
            &session,
            "project_set",
            json!({ "project": plates, "layer_height": 0.28 }),
        );
        ask(&session, "slice", json!({ "project": plates, "plate": 3 }));
        ask(&session, "cancel", json!({ "project": plates }));
        assert_eq!(wait(&session, plates)["state"], "cancelled");
        assert!(
            session
                .call("summary", &json!({ "project": plates, "plate": 3 }))
                .is_err()
        );
        ask(&session, "slice", json!({ "project": plates, "plate": 3 }));
        // Closing one that is slicing asks first, then stops it.
        let asked = ask(
            &session,
            "project_close",
            json!({ "id": plates, "discard": true }),
        );
        assert_eq!(asked["ask"], "slicing");
        let closed = ask(
            &session,
            "project_close",
            json!({ "id": plates, "discard": true, "stop": true }),
        );
        assert_eq!(closed["closed"], true);
        assert_eq!(strip(&session), ["twopart_groups*"]);
        assert_eq!(ask(&session, "summary", Value::Null)["layers"], 60);
    }

    #[test]
    fn what_is_chosen_for_a_project_stays_with_it() {
        let session = Arc::new(Session::new(None));
        let small = open(&session, SMALL);
        let plates = open(&session, THREE_PLATES);
        let opened = ask(&session, "project", Value::Null);
        assert_eq!(opened["plate"], 1);
        assert_eq!(opened["tab"], "prepare");
        assert_eq!(opened["plates"].as_array().unwrap().len(), 3);

        // The plate, the tab and where Preview was left are the project's
        // own, and no change to it.
        let view = json!({ "type": "Filament", "layers": { "2": 17 } });
        let set = ask(
            &session,
            "project_set",
            json!({ "plate": 2, "tab": "preview", "view": view }),
        );
        assert_eq!(
            (&set["plate"], &set["tab"], &set["view"]),
            (&json!(2), &json!("preview"), &view)
        );
        assert_eq!(set["dirty"], false);
        let other = ask(&session, "project", json!({ "project": small }));
        assert_eq!(other["tab"], "prepare");
        assert_eq!(other["view"], json!({}));
        // What cannot be set is said, and none of the call is taken.
        let no_plate = refused(
            &session,
            "project_set",
            json!({ "tab": "prepare", "plate": 9 }),
        );
        assert!(no_plate.contains("plates 1, 2, 3"), "{no_plate}");
        assert_eq!(ask(&session, "project", Value::Null)["tab"], "preview");
        for bad in [
            json!({ "tab": "device" }),
            json!({ "view": "top" }),
            json!({ "view": { "note": "x".repeat(LONGEST_VIEW) } }),
            json!({ "source": "other" }),
            json!({ "layer_height": -1 }),
            json!({ "layer_height": 0 }),
            json!({ "wall_loops": 1.5 }),
            json!({ "closing_radius": "wide" }),
            json!({ "filaments": "PLA" }),
            json!({ "project": small, "plate": 99 }),
        ] {
            assert!(session.call("project_set", &bad).is_err(), "{bad}");
        }

        // A change to what it is sliced with lets go of its slices, and
        // marks it; taken back, the mark goes.
        ask(&session, "slice", json!({ "project": small }));
        assert_eq!(wait(&session, small)["state"], "done");
        let kept = ask(
            &session,
            "project_set",
            json!({ "project": small, "tab": "preview" }),
        );
        assert_eq!(kept["sliced"], true);
        let changed = ask(
            &session,
            "project_set",
            json!({ "project": small, "layer_height": 0.3 }),
        );
        assert_eq!(changed["dirty"], true);
        assert_eq!(changed["sliced"], false);
        assert_eq!(changed["choices"]["layer_height"], 0.3);
        assert!(
            session
                .call("summary", &json!({ "project": small }))
                .is_err()
        );
        // What was set over the settings is sliced with.
        ask(&session, "slice", json!({ "project": small }));
        assert_eq!(wait(&session, small)["state"], "done");
        let summary = ask(&session, "summary", json!({ "project": small }));
        assert_eq!(summary["layer_height"], 0.3);
        assert!(summary["layers"].as_u64().unwrap() < 60);
        let back = ask(
            &session,
            "project_set",
            json!({ "project": small, "layer_height": null }),
        );
        assert_eq!(back["dirty"], false);
        assert_eq!(back["sliced"], false);

        // Presets picked while the project's own settings are in use
        // change nothing; in use, they do, unless they are what it
        // starts with.
        let picked = ask(
            &session,
            "project_set",
            json!({ "vendor": "Snapmaker", "machine": MACHINE }),
        );
        assert_eq!(picked["dirty"], false);
        assert_eq!(
            ask(&session, "project_set", json!({ "source": "presets" }))["dirty"],
            true
        );
        assert_eq!(
            ask(&session, "project_set", json!({ "source": "project" }))["dirty"],
            false
        );
        // A new project is on the printer of the one it was started from.
        let fresh = ask(&session, "project_new", json!({}))["id"]
            .as_u64()
            .unwrap();
        let fresh = ask(&session, "project", json!({ "project": fresh }));
        assert_eq!(fresh["choices"]["source"], "presets");
        assert_eq!(fresh["choices"]["machine"], MACHINE);
        assert_eq!(fresh["dirty"], false);
        assert_eq!(fresh["empty"], true);
        let initial = choose_presets(&session, fresh["id"].as_u64().unwrap(), 1);
        assert_eq!(initial["dirty"], false);
        assert_eq!(
            ask(&session, "project", json!({ "project": plates }))["plate"],
            2
        );
    }

    #[test]
    fn a_plate_is_seen_from_above_and_its_printer_described() {
        let session = Arc::new(Session::new(None));
        // Nothing chosen: nothing can be said.
        let nothing = ask(&session, "settled", json!({}));
        assert_eq!(
            nothing,
            json!({ "printer": null, "process": null, "nozzles": null, "nozzle_flow": null })
        );
        assert_eq!(ask(&session, "plate_view", json!({}))["bed"], Value::Null);

        // An empty project shows the bed of the printer chosen.
        choose_presets(&session, 1, 1);
        let empty = ask(&session, "plate_view", json!({}));
        let bed: Vec<f64> = empty["bed"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap())
            .collect();
        assert!(
            bed[2] - bed[0] > 200.0 && bed[3] - bed[1] > 200.0,
            "{bed:?}"
        );
        assert_eq!(empty["objects"], json!([]));
        let settled = ask(&session, "settled", json!({}));
        let printer = &settled["printer"];
        assert_eq!(printer["source"], "preset");
        assert_eq!(printer["name"], MACHINE);
        assert_eq!(printer["vendor"], "Snapmaker");
        assert_eq!(printer["model"], "Snapmaker U1");
        assert_eq!(printer["bed"], empty["bed"]);
        assert!(printer["height"].as_f64().unwrap() > 200.0);
        assert_eq!(printer["gcode_flavor"], "klipper");
        // The preset names no address, and nothing is made up.
        assert_eq!(printer["print_host"], Value::Null);
        assert_eq!(printer["has_api_key"], false);
        // A U1's plates, by the names the reference gives them there.
        let plates = &printer["bed_types"];
        assert_eq!(plates["enabled"], true);
        assert_eq!(plates["in_force"], "Textured PEI Plate");
        assert!(
            plates["choices"]
                .as_array()
                .unwrap()
                .contains(&json!({ "value": "High Temp Plate", "label": "Smooth PEI Plate" }))
        );
        // Its Graphic Effect Plate too, which has bed temperatures of its own.
        assert_eq!(
            plates["choices"][2],
            json!({ "value": "Graphic Effect Plate", "label": "Graphic Effect Plate" })
        );
        assert_eq!(settled["process"]["layer_height"], 0.2);
        assert!(settled["process"]["wall_loops"].as_f64().unwrap() >= 1.0);

        // A bare model stands in the middle of that bed, as it is sliced.
        open(&session, BARE);
        assert_eq!(strip(&session), ["OrcaToleranceTest*"]);
        let view = ask(&session, "plate_view", json!({}));
        let objects = view["objects"].as_array().unwrap();
        assert_eq!(objects.len(), 1);
        let numbers = |value: &Value| -> Vec<f64> {
            value
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect()
        };
        let extent = numbers(&objects[0]["box"]);
        assert!(((extent[0] + extent[2]) / 2.0 - (bed[0] + bed[2]) / 2.0).abs() < 0.01);
        assert!(((extent[1] + extent[3]) / 2.0 - (bed[1] + bed[3]) / 2.0).abs() < 0.01);
        let outline = numbers(&objects[0]["outline"]);
        assert!(outline.len() >= 6 && outline.len() % 2 == 0);
        for point in outline.chunks(2) {
            assert!(extent[0] - 0.01 <= point[0] && point[0] <= extent[2] + 0.01);
            assert!(extent[1] - 0.01 <= point[1] && point[1] <= extent[3] + 0.01);
        }
        assert!(objects[0]["height"].as_f64().unwrap() > 1.0);

        // A project's plate: each object where the project puts it, on
        // the project's own bed, whichever plate it is.
        let project = open(&session, THREE_PLATES);
        let detail = ask(&session, "project", Value::Null);
        for plate in detail["plates"].as_array().unwrap() {
            let view = ask(&session, "plate_view", json!({ "plate": plate["id"] }));
            assert_eq!(view["plate"], plate["id"]);
            let bed = numbers(&view["bed"]);
            let objects = view["objects"].as_array().unwrap();
            assert_eq!(objects.len(), plate["objects"].as_array().unwrap().len());
            for (object, name) in objects.iter().zip(plate["objects"].as_array().unwrap()) {
                assert_eq!(&object["name"], name);
                let extent = numbers(&object["box"]);
                assert!(
                    bed[0] <= extent[0] && extent[2] <= bed[2],
                    "plate {}",
                    plate["id"]
                );
                assert!(
                    bed[1] <= extent[1] && extent[3] <= bed[3],
                    "plate {}",
                    plate["id"]
                );
            }
        }
        let own = ask(&session, "settled", json!({}));
        assert_eq!(own["printer"]["source"], "project");
        assert_eq!(own["printer"]["name"], detail["saved"]["printer"]);
        assert_eq!(own["process"]["name"], detail["saved"]["process"]);
        assert!(
            session
                .call("plate_view", &json!({ "project": project, "plate": 9 }))
                .is_err()
        );

        // A preset that says where its printer is has it shown; one that
        // takes one plate only has no choice of plate.
        let fresh = ask(&session, "project_new", json!({}))["id"].clone();
        ask(
            &session,
            "project_set",
            json!({ "project": fresh, "vendor": "Volumic", "machine": "SH65 Stage 2 (0.4 nozzle)" }),
        );
        let there = ask(&session, "settled", json!({ "project": fresh }));
        assert_eq!(there["printer"]["print_host"], "192.168.0.60");
        assert_eq!(there["printer"]["bed_types"]["enabled"], false);
        assert_eq!(there["process"], Value::Null);
    }

    #[test]
    fn two_spellings_of_a_file_are_one_project() {
        assert_eq!(
            normalized("C:\\Prints\\Cube.3mf", true),
            "c:/prints/cube.3mf"
        );
        assert_eq!(
            normalized("C:\\Prints\\Cube.3mf", false),
            "C:/Prints/Cube.3mf"
        );
        assert_eq!(normalized("/prints/cube.3mf/", false), "/prints/cube.3mf");
        assert_eq!(normalized("/", false), "/");
        assert_eq!(name_from_path("C:\\Prints\\Cube.3mf"), "Cube");
        assert_eq!(name_from_path("/prints/plate.gcode.3mf"), "plate.gcode");
        assert_eq!(name_from_path("/prints/.hidden"), ".hidden");
        assert_eq!(name_from_path("bare"), "bare");
    }

    #[test]
    fn every_feature_in_the_legend_has_a_colour_on_the_page() {
        // Ironing stands where the reference's legend has it, after the
        // top surface, in the reference's colour for it (libvgcode
        // `DEFAULT_EXTRUSION_ROLES_COLORS`: 255, 140, 105).
        let at = |role: Role| LEGEND.iter().position(|known| *known == role).unwrap();
        assert_eq!(at(Role::Ironing), at(Role::TopSolidInfill) + 1);
        let page = include_str!("../ui/app.js");
        assert!(page.contains("'Ironing': '#ff8c69'"));
        for role in LEGEND {
            let named = format!("'{}': '#", role_name(role));
            assert!(page.contains(&named), "no colour for {}", role_name(role));
        }
    }

    /// A sliced plate on a U1 whose connection is a mock U1's address.
    fn u1_session(
        setup: crate::hosts::mock::U1Setup,
        key: Option<&str>,
    ) -> (
        Arc<Session>,
        crate::hosts::mock::Printer,
        Arc<Mutex<crate::hosts::mock::U1State>>,
    ) {
        let (printer, shared) = crate::hosts::mock::u1(setup);
        let session = Arc::new(Session::new(None));
        let id = open(&session, SMALL);
        choose_presets(&session, id, 1);
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        let mut typed = json!({ "host_type": "octoprint", "print_host": printer.address() });
        if let Some(key) = key {
            typed["apikey"] = json!(key);
        }
        ask(&session, "print_host_set", typed);
        (session, printer, shared)
    }

    fn queue_done(session: &Arc<Session>) -> Value {
        loop {
            let queue = ask(session, "print_queue", json!({}));
            if queue["busy"] == false {
                return queue;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// "Sync Filament Information" against a U1 with PLA in toolheads 1 and 3,
    /// PETG in 2 and nothing in 4.
    #[test]
    fn a_project_takes_the_filaments_of_a_u1s_toolheads() {
        use crate::hosts::mock::U1Setup;
        let (printer, shared) = crate::hosts::mock::u1(U1Setup::default());
        let session = Arc::new(Session::new(None));
        let asked = |session: &Arc<Session>| ask(session, "filament_sync", json!({}));
        // On its own settings a project takes nothing: only its colours
        // would change, and PETG be printed as the PLA there was.
        let id = open(&session, SMALL);
        assert!(
            asked(&session)["problem"]
                .as_str()
                .unwrap()
                .contains("its own settings")
        );
        let before = ask(&session, "project", json!({}));
        let sync = json!({ "op": "sync", "filaments": [{ "preset": null, "colour": "#FF0000" }] });
        assert!(session.call("filament_edit", &sync).is_err());
        assert_eq!(
            ask(&session, "project", json!({}))["colours"],
            before["colours"]
        );
        choose_presets(&session, id, 2);
        assert!(asked(&session)["problem"].is_string());
        ask(
            &session,
            "print_host_set",
            json!({ "host_type": "octoprint", "print_host": printer.address() }),
        );
        let told = asked(&session);
        let heads = told["toolheads"].as_array().unwrap();
        let empty: Vec<bool> = heads.iter().map(|head| head["empty"] == true).collect();
        assert_eq!(empty, [false, false, false, true]);
        assert!(
            heads[1]["preset"]
                .as_str()
                .unwrap()
                .starts_with("Generic PETG"),
            "{told}"
        );
        assert_eq!(told["mapping"].as_array().unwrap().len(), 2);
        let as_held =
            |at: usize| json!({ "preset": heads[at]["preset"], "colour": heads[at]["colour"] });
        let of = |session: &Arc<Session>| -> (Vec<Value>, Value) {
            let project = ask(session, "project", json!({}));
            let colours = project["colours"].as_array().unwrap().clone();
            (colours, project["choices"]["filaments"].clone())
        };
        // Each filament from its toolhead, and the one that is left added.
        ask(
            &session,
            "filament_edit",
            json!({ "op": "sync", "filaments": [as_held(2), as_held(1), as_held(0)] }),
        );
        let (colours, presets) = of(&session);
        assert_eq!(colours, ["#0000FF", "#00FF00", "#FF0000"]);
        assert_eq!(presets[1], heads[1]["preset"]);
        // The toolheads as they are, fewer than there were filaments.
        ask(
            &session,
            "filament_edit",
            json!({ "op": "sync", "override": true, "filaments": [as_held(1)] }),
        );
        assert_eq!(of(&session).0, ["#00FF00"]);
        ask(&session, "undo", json!({}));
        assert_eq!(of(&session).0.len(), 3);
        // Nothing was asked of the printer but what it holds.
        let shared = shared.lock().unwrap();
        assert!(shared.scripts.is_empty() && shared.targets.is_empty());
    }

    /// A filament only the raft is laid in is on no object, but the G-code
    /// changes to it: the printer is told which toolhead it is on.
    #[test]
    fn a_filament_of_the_raft_alone_is_given_its_toolhead() {
        use crate::hosts::mock::U1Setup;
        let (printer, shared) = crate::hosts::mock::u1(U1Setup::default());
        let session = Arc::new(Session::new(None));
        let id = open(&session, SMALL);
        choose_presets(&session, id, 2);
        for (key, value) in [
            ("raft_layers", 2),
            ("support_filament", 2),
            ("support_interface_filament", 2),
        ] {
            ask(
                &session,
                "process_set",
                json!({ "key": key, "value": value, "answers": ["yes", "yes"] }),
            );
        }
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        let (done, _) = session.done(&json!({})).unwrap();
        let gcode = String::from_utf8_lossy(&done.gcode.as_ref().unwrap().text);
        assert!(gcode.contains("\nT0\n") && gcode.contains("\nT1\n"));
        ask(
            &session,
            "print_host_set",
            json!({ "host_type": "octoprint", "print_host": printer.address() }),
        );
        let heads = ask(&session, "printer_toolheads", json!({}));
        for filament in heads["filaments"].as_array().unwrap() {
            assert_eq!(filament["used"], true, "{heads}");
        }
        // Left without a toolhead, it is refused before anything is sent.
        let missing = ask(&session, "printer_toolheads", json!({ "mapping": [0, -1] }));
        assert!(missing["problem"].is_string(), "{missing}");
        ask(
            &session,
            "print_send",
            json!({ "name": "raft", "start": true, "options": { "mapping": [0, 2] } }),
        );
        assert_eq!(queue_done(&session)["jobs"][0]["said"], "Completed");
        let script = shared.lock().unwrap().scripts.join("\n");
        assert!(
            script.contains("SET_PRINT_EXTRUDER_MAP CONFIG_EXTRUDER=1 MAP_EXTRUDER=2")
                && script.contains("SET_PRINT_USED_EXTRUDERS EXTRUDERS=0,2\n"),
            "{script}"
        );
    }

    /// The tools a G-code changes to, and those a U1 was told a toolhead
    /// for: (tool, toolhead).
    fn tools_and_heads(gcode: &str, script: &str) -> (Vec<usize>, Vec<(usize, usize)>) {
        let mut tools: Vec<usize> = (gcode.lines())
            .filter_map(|line| line.strip_prefix('T')?.trim().parse().ok())
            .collect();
        tools.sort_unstable();
        tools.dedup();
        let heads = (script.lines())
            .filter_map(|line| line.strip_prefix("SET_PRINT_EXTRUDER_MAP CONFIG_EXTRUDER="))
            .map(|line| line.split_once(" MAP_EXTRUDER=").unwrap())
            .map(|(tool, head)| (tool.parse().unwrap(), head.parse().unwrap()))
            .collect();
        (tools, heads)
    }

    /// Filaments put on other tools, one of them only a raft's or only a
    /// change's at a layer: the printer is told of exactly the tools the
    /// G-code names, and what is said names the project's filaments.
    #[test]
    fn a_u1_is_told_of_the_tools_the_g_code_names() {
        use crate::hosts::mock::U1Setup;
        for raft in [true, false] {
            let (printer, shared) = crate::hosts::mock::u1(U1Setup::default());
            let session = Arc::new(Session::new(None));
            let id = open(&session, if raft { SMALL } else { BARE });
            choose_presets(&session, id, 3);
            let put = |filament: usize, nozzle: usize| {
                ask(
                    &session,
                    "filament_edit",
                    json!({ "op": "nozzle", "filament": filament, "nozzle": nozzle }),
                );
            };
            for _ in 0..if raft { 1 } else { 2 } {
                ask(&session, "filament_edit", json!({ "op": "add" }));
            }
            // The parts are in filaments 1 and 2, or all in 1.
            if raft {
                let object = ask(&session, "scene", json!({}))["objects"][0].clone();
                ask(
                    &session,
                    "scene_edit",
                    json!({ "op": "part_filament", "object": object["id"],
                        "parts": [object["part_list"][1]["id"]], "filament": 2 }),
                );
            }
            put(1, 3);
            put(2, 1);
            if raft {
                put(3, 2);
                for key in [
                    "raft_layers",
                    "support_filament",
                    "support_interface_filament",
                ] {
                    ask(
                        &session,
                        "process_set",
                        json!({ "key": key, "value": 3, "answers": ["yes", "yes"] }),
                    );
                }
            } else {
                ask(&session, "slice", json!({}));
                assert_eq!(wait(&session, id)["state"], "done");
                let tops = ask(&session, "toolpath", Value::Null)["layers"]["z"].clone();
                ask(
                    &session,
                    "layer_code_set",
                    json!({ "kind": "filament", "extruder": 2, "print_z": tops[4] }),
                );
            }
            ask(&session, "slice", json!({}));
            assert_eq!(wait(&session, id)["state"], "done");
            let (done, _) = session.done(&json!({})).unwrap();
            let gcode = String::from_utf8_lossy(&done.gcode.as_ref().unwrap().text).into_owned();
            ask(
                &session,
                "print_host_set",
                json!({ "host_type": "octoprint", "print_host": printer.address() }),
            );
            // Filament 2 is on tool 1.
            let missing = ask(
                &session,
                "printer_toolheads",
                json!({ "mapping": [-1, 1, 2] }),
            );
            assert_eq!(
                missing["problem"],
                "Filament 2 has no toolhead; every filament the file uses needs one."
            );
            ask(
                &session,
                "print_send",
                json!({ "name": "moved", "start": true, "options": {} }),
            );
            assert_eq!(queue_done(&session)["jobs"][0]["said"], "Completed");
            let script = shared.lock().unwrap().scripts.join("\n");
            let (tools, heads) = tools_and_heads(&gcode, &script);
            assert_eq!(tools, if raft { vec![0, 1, 2] } else { vec![0, 2] });
            let own: Vec<(usize, usize)> = tools.iter().map(|tool| (*tool, *tool)).collect();
            assert_eq!(heads, own, "{script}");
        }
    }

    /// A plate on a tool only multiACE can load (T4 and up) has no toolhead
    /// to be mapped to; it goes to the changer's inbox as it was sliced.
    #[test]
    fn a_plate_for_multiace_goes_to_its_inbox_as_sliced() {
        use crate::hosts::mock::{Got, Printer, U1Setup, u1};
        let (printer, shared) = u1(U1Setup::default());
        let inbox = Printer::start(
            Box::new(|_: &Got, _: &[Got]| (200, r#"{"ok":true}"#.into())),
            None,
        );
        let session = Arc::new(Session::new(None));
        let id = open(&session, SMALL);
        let machine = "Snapmaker U1 (0.4 nozzle) multiACE";
        let presets = ask(
            &session,
            "presets",
            json!({ "vendor": "Snapmaker", "machine": machine }),
        );
        ask(
            &session,
            "project_set",
            json!({
                "project": id, "source": "presets", "vendor": "Snapmaker",
                "machine": machine, "process": presets["processes"][0],
                "filaments": vec![presets["filaments"][0].clone(); 5], "initial": true,
            }),
        );
        let object = ask(&session, "scene", json!({}))["objects"][0].clone();
        ask(
            &session,
            "scene_edit",
            json!({ "op": "part_filament", "object": object["id"],
                "parts": [object["part_list"][0]["id"]], "filament": 5 }),
        );
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        ask(
            &session,
            "print_host_set",
            json!({ "host_type": "octoprint", "print_host": printer.address() }),
        );
        assert_eq!(ask(&session, "print_host", json!({}))["multiace"], true);
        let send = |more: Value| {
            let mut args = json!({ "name": "part.gcode" });
            for (key, value) in more.as_object().unwrap() {
                args[key] = value.clone();
            }
            args
        };
        let said = refused(&session, "print_send", send(json!({ "start": true })));
        assert_eq!(
            said,
            "Filament 5 prints on tool T4, which only multiACE can load: use \"Send to multiACE\"."
        );
        ask(
            &session,
            "print_send",
            send(json!({ "multiace": inbox.address() })),
        );
        let job = queue_done(&session)["jobs"][0].clone();
        assert_eq!(job["said"], "Completed", "{job}");
        assert!(job["page"].as_str().unwrap().ends_with("/multiace/"));
        let file = inbox.got()[1].form().remove(0).2;
        assert!(String::from_utf8_lossy(&file).contains("\nT4\n"));
        assert!(shared.lock().unwrap().scripts.is_empty());
    }

    /// A plain U1 with a filament more than toolheads: the fifth goes to a
    /// toolhead like the others, which the printer is told of, as the
    /// reference sends it (RemoteSend.cpp `prepare_snapmaker`).
    #[test]
    fn a_fifth_filament_on_a_plain_u1_is_put_on_a_toolhead() {
        use crate::hosts::mock::{U1Setup, u1};
        let (printer, shared) = u1(U1Setup::default());
        let session = Arc::new(Session::new(None));
        let id = open(&session, SMALL);
        choose_presets(&session, id, 5);
        let object = ask(&session, "scene", json!({}))["objects"][0].clone();
        ask(
            &session,
            "scene_edit",
            json!({ "op": "part_filament", "object": object["id"],
                "parts": [object["part_list"][0]["id"]], "filament": 5 }),
        );
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        ask(
            &session,
            "print_host_set",
            json!({ "host_type": "octoprint", "print_host": printer.address() }),
        );
        let heads = ask(&session, "printer_toolheads", json!({}));
        assert_eq!(heads["problem"], Value::Null, "{heads}");
        assert_eq!(heads["filaments"][4]["used"], true, "{heads}");
        assert!(heads["mapping"][4].as_i64().unwrap() >= 0, "{heads}");
        ask(
            &session,
            "print_send",
            json!({ "name": "part.gcode", "start": true, "options": { "mapping": [0, -1, -1, -1, 2] } }),
        );
        let job = queue_done(&session)["jobs"][0].clone();
        assert_eq!(job["said"], "Completed", "{job}");
        let scripts = shared.lock().unwrap().scripts.clone();
        assert!(
            scripts[0].starts_with(
                "SET_PRINT_EXTRUDER_MAP CONFIG_EXTRUDER=0 MAP_EXTRUDER=0\nSET_PRINT_EXTRUDER_MAP CONFIG_EXTRUDER=4 MAP_EXTRUDER=2\nSET_PRINT_USED_EXTRUDERS EXTRUDERS=0,2\n"
            ),
            "{scripts:?}"
        );
    }

    /// A toolhead whose nozzle the plate was not sliced for is sent nothing,
    /// also not "all the same".
    #[test]
    fn a_u1_with_another_nozzle_is_sent_nothing() {
        use crate::hosts::mock::U1Setup;
        let (session, _printer, shared) = u1_session(
            U1Setup {
                nozzles: [(0.4, ""), (0.4, ""), (0.6, ""), (0.4, "")],
                ..U1Setup::default()
            },
            None,
        );
        let heads = ask(&session, "printer_toolheads", json!({}));
        assert_eq!(heads["toolheads"][2]["nozzle"], 0.6);
        assert_eq!(heads["problem"], Value::Null, "{heads}");
        assert_ne!(heads["mapping"][0], 2);
        let said = refused(
            &session,
            "print_send",
            json!({ "name": "a", "start": true, "options": { "mapping": [2], "force": true } }),
        );
        assert!(
            said.starts_with("Filament 1 was sliced for a 0.4 mm nozzle, but toolhead 3 has a 0.6"),
            "{said}"
        );
        assert!(shared.lock().unwrap().scripts.is_empty());
        assert_eq!(ask(&session, "print_queue", json!({}))["jobs"], json!([]));
    }

    /// The nozzles set in the project are the ones the printer has to have:
    /// a filament sliced for a 0.6 mm nozzle over a 0.4 mm preset goes to
    /// the toolhead with one.
    #[test]
    fn a_nozzle_of_the_projects_own_is_looked_for_on_the_u1() {
        use crate::hosts::mock::U1Setup;
        let (session, _printer, shared) = u1_session(
            U1Setup {
                nozzles: [(0.4, ""), (0.4, ""), (0.6, ""), (0.4, "")],
                ..U1Setup::default()
            },
            None,
        );
        let id = ask(&session, "projects", json!({}))["active"]
            .as_u64()
            .unwrap();
        let sizes = ["0.6", "0.4", "0.4", "0.4"].map(|size| json!({ "size": size }));
        ask(&session, "nozzle_set", json!({ "nozzles": sizes }));
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");
        let heads = ask(&session, "printer_toolheads", json!({}));
        assert_eq!(heads["mapping"][0], 2, "{heads}");
        assert_eq!(heads["problem"], Value::Null, "{heads}");
        let said = refused(
            &session,
            "print_send",
            json!({ "name": "a", "start": true, "options": { "mapping": [0], "force": true } }),
        );
        assert!(
            said.starts_with("Filament 1 was sliced for a 0.6 mm nozzle, but toolhead 1 has a 0.4"),
            "{said}"
        );
        assert!(shared.lock().unwrap().scripts.is_empty());
    }

    #[test]
    fn a_plate_goes_to_a_u1_and_prints_to_the_end() {
        use crate::hosts::mock::U1Setup;
        let (session, printer, shared) = u1_session(U1Setup::default(), None);
        let host = ask(&session, "print_host", json!({}));
        assert_eq!(
            (host["toolheads"].clone(), host["status"].clone()),
            (json!(true), json!(true))
        );
        // Before: idle.
        let status = ask(&session, "printer_status", json!({}));
        assert_eq!(
            (status["online"].clone(), status["said"].clone()),
            (json!(true), json!("Idle"))
        );
        // What the toolheads hold, and the reference's first offer for the
        // plate's one filament.
        let heads = ask(&session, "printer_toolheads", json!({}));
        assert_eq!(heads["toolheads"].as_array().unwrap().len(), 4);
        assert_eq!(heads["toolheads"][1]["type"], "PETG");
        assert_eq!(heads["filaments"][0]["used"], true);
        assert_eq!(
            heads["mapping"].as_array().unwrap().len(),
            heads["filaments"].as_array().unwrap().len()
        );
        assert_eq!(heads["problem"], Value::Null);
        // The empty fourth toolhead is refused before anything is sent ...
        let checked = ask(&session, "printer_toolheads", json!({ "mapping": [3] }));
        assert_eq!(
            checked["problem"],
            "Toolhead 4 is empty: load it or pick another."
        );
        let name = ask(&session, "print_send_name", json!({}))["name"]
            .as_str()
            .unwrap()
            .to_owned();
        let said = refused(
            &session,
            "print_send",
            json!({ "name": name, "start": true, "options": { "mapping": [3] } }),
        );
        assert_eq!(said, "Toolhead 4 is empty: load it or pick another.");
        assert!(shared.lock().unwrap().files.is_empty(), "nothing was sent");
        // ... and sent when the person says so; here to toolhead 2, with
        // the preferences ticked.
        let sent = ask(
            &session,
            "print_send",
            json!({ "name": name, "start": true, "options": {
                "mapping": [1], "bed_level": true, "flow_calibrate": true, "unload_at_end": false } }),
        );
        assert!(sent["id"].is_u64());
        let queue = queue_done(&session);
        let job = &queue["jobs"][0];
        assert_eq!(job["said"], "Completed", "{queue}");
        assert_eq!(job["message"], "The print was started.");
        assert_eq!(
            shared.lock().unwrap().scripts,
            [
                "SET_PRINT_EXTRUDER_MAP CONFIG_EXTRUDER=0 MAP_EXTRUDER=1\nSET_PRINT_USED_EXTRUDERS EXTRUDERS=1\nSET_PRINT_PREFERENCES BED_LEVEL=1 FLOW_CALIBRATE=1 TIME_LAPSE_CAMERA=0"
            ]
        );
        assert!(
            printer
                .asked()
                .last()
                .unwrap()
                .starts_with("POST /printer/print/start?filename=")
        );
        // Device follows it to the end.
        let mut seen = Vec::new();
        loop {
            let status = ask(&session, "printer_status", json!({}));
            seen.push((
                status["said"].as_str().unwrap().to_owned(),
                status["percent"].as_u64().unwrap(),
            ));
            assert_eq!(status["filename"], name.as_str());
            if status["state"] == "complete" {
                break;
            }
            assert!(status["left"].as_u64().unwrap() > 0);
            assert!(seen.len() < 10, "{seen:?}");
        }
        assert_eq!(seen.last().unwrap(), &("Finished".to_owned(), 100));
        assert_eq!(seen[0], ("Printing".to_owned(), 25));
        // A second "Upload and Print" while it prints: refused, said in the
        // queue, nothing sent.
        shared.lock().unwrap().state = "printing".into();
        let files_before = shared.lock().unwrap().files.clone();
        ask(
            &session,
            "print_send",
            json!({ "name": "second.gcode", "start": true, "options": { "mapping": [0] } }),
        );
        let queue = queue_done(&session);
        let job = queue["jobs"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(job["said"], "Error");
        assert!(
            job["message"]
                .as_str()
                .unwrap()
                .starts_with("Error uploading to print host:\nThe printer is busy"),
            "{job}"
        );
        assert_eq!(shared.lock().unwrap().files, files_before);
    }

    #[test]
    fn a_u1_that_is_not_there_is_said_to_be_offline() {
        use crate::hosts::mock::U1Setup;
        let (session, printer, _) = u1_session(U1Setup::default(), None);
        drop(printer);
        std::thread::sleep(std::time::Duration::from_millis(150));
        let status = ask(&session, "printer_status", json!({}));
        assert_eq!(status["online"], false);
        assert_eq!(status["said"], "Offline");
        assert!(
            status["error"]
                .as_str()
                .unwrap()
                .starts_with("Could not connect"),
            "{status}"
        );
        let said = refused(&session, "printer_toolheads", json!({}));
        assert!(said.starts_with("Could not connect"), "{said}");
        let said = refused(
            &session,
            "print_send",
            json!({ "name": "a.gcode", "start": true }),
        );
        assert!(said.starts_with("Could not connect"), "{said}");
    }

    /// The key typed for a printer reaches the printer and nothing else:
    /// every answer and every error of every call the page can make about
    /// printers is read for it.
    #[test]
    fn no_answer_to_the_page_holds_the_key() {
        use crate::hosts::mock::U1Setup;
        const SECRET: &str = "s3cr3t-key-value-7741";
        // The right key, then a wrong one: the printer refuses it.
        for (wanted, given) in [(SECRET, SECRET), ("another-key", SECRET)] {
            let (session, printer, _) = u1_session(
                U1Setup {
                    key: Some(wanted),
                    ..U1Setup::default()
                },
                Some(given),
            );
            let mut answers = Vec::new();
            let mut record = |name: &str, args: Value| {
                let text = match session.call(name, &args) {
                    Ok(answer) => answer.to_string(),
                    Err(error) => error,
                };
                answers.push(format!("{name}: {text}"));
            };
            record("print_host", json!({}));
            record("print_host_test", json!({}));
            record("print_host_test", json!({ "apikey": "typed-but-not-kept" }));
            record("print_send_name", json!({}));
            record("printer_toolheads", json!({}));
            record("printer_status", json!({}));
            record("printer_files", json!({}));
            record("printer_file_print", json!({ "name": "nothing.gcode" }));
            record("printer_file_delete", json!({ "name": "nothing.gcode" }));
            record("print_send", json!({ "name": "a.gcode", "start": false }));
            record(
                "print_send",
                json!({ "name": "b.gcode", "start": true, "options": { "mapping": [0] } }),
            );
            let _ = queue_done(&session);
            record("print_queue", json!({}));
            record(
                "print_host_set",
                json!({ "print_host_webui": format!("http://{}/ui", printer.address()) }),
            );
            record("print_host_set", json!({ "forget": true }));
            for answer in &answers {
                assert!(!answer.contains(SECRET), "{answer}");
                assert!(!answer.contains("typed-but-not-kept"), "{answer}");
            }
            if wanted != given {
                assert!(answers.iter().any(|a| a.contains("401")), "{answers:?}");
            }
            // The printer did get it, as a header.
            assert!(
                printer
                    .got()
                    .iter()
                    .any(|got| got.header("X-Api-Key") == Some(given))
            );
            assert!(printer.got().iter().all(|got| !got.url.contains(SECRET)));
        }
    }

    #[test]
    fn a_plate_is_sent_to_a_printer_as_it_is_exported() {
        use crate::hosts::mock::{Got, Printer};
        // A U1's Moonraker on 127.0.0.1, which wants a key.
        let printer = Printer::start(
            Box::new(|got: &Got, _: &[Got]| {
                if got.header("X-Api-Key") != Some("k-123") {
                    return (
                        401,
                        json!({ "error": { "code": 401, "message": "Unauthorized" } }).to_string(),
                    );
                }
                match got.url.as_str() {
                    "/server/info" => (200, json!({ "result": {} }).to_string()),
                    "/access/info" => (
                        200,
                        json!({ "result": { "login_required": false } }).to_string(),
                    ),
                    "/server/files/upload" => (201, json!({ "result": {} }).to_string()),
                    _ => (404, "{}".into()),
                }
            }),
            None,
        );
        let session = Arc::new(Session::new(None));
        let id = open(&session, SMALL);
        choose_presets(&session, id, 1);
        ask(&session, "slice", json!({}));
        assert_eq!(wait(&session, id)["state"], "done");

        // The U1's preset has no address: nothing can be sent yet.
        let host = ask(&session, "print_host", json!({}));
        assert_eq!(host["printer"], MACHINE);
        assert_eq!(host["from"], "preset");
        assert_eq!(host["connection"]["host_type"], "octoprint");
        assert_eq!(host["route"], "snapmaker");
        assert_eq!(host["can_send"], false);
        assert!(host["offers"]["unload"].is_object());

        // "Test" what is typed, before it is saved.
        let typed =
            json!({ "host_type": "octoprint", "print_host": printer.address(), "apikey": "wrong" });
        let tested = ask(&session, "print_host_test", typed);
        assert_eq!(tested["ok"], false);
        assert_eq!(
            tested["message"],
            "Could not connect to Moonraker: HTTP 401: Unauthorized\n\nNote: Moonraker version at least 1.1.0 is required."
        );
        let host = ask(
            &session,
            "print_host_set",
            json!({ "host_type": "octoprint", "print_host": format!("http://{}", printer.address()), "apikey": "k-123" }),
        );
        assert_eq!(host["from"], "kept");
        assert_eq!(host["can_send"], true);
        assert_eq!(host["connection"]["has_api_key"], true);
        assert_eq!(host["device_url"], format!("http://{}/", printer.address()));
        assert!(
            !host.to_string().contains("k-123"),
            "the key is never answered"
        );
        // The served page may frame that printer's page, and nothing else.
        assert_eq!(
            session.frame_origins(),
            [format!("http://{}", printer.address())]
        );
        let tested = ask(&session, "print_host_test", json!({}));
        assert_eq!(
            tested,
            json!({ "ok": true, "message": "Connection to Moonraker works correctly." })
        );

        let name = ask(&session, "print_send_name", json!({}))["name"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(
            name.starts_with("twopart_groups") && name.ends_with(".gcode"),
            "{name}"
        );
        let sent = ask(
            &session,
            "print_send",
            json!({ "name": name, "start": false }),
        );
        let job = sent["id"].clone();
        let queue = loop {
            let queue = ask(&session, "print_queue", json!({}));
            if queue["busy"] == false {
                break queue;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        assert_eq!(queue["jobs"][0]["id"], job);
        assert_eq!(queue["jobs"][0]["said"], "Completed", "{queue}");
        assert_eq!(
            queue["jobs"][0]["host"],
            format!("http://{}/", printer.address())
        );

        // The bytes the printer received are those "Export G-code file"
        // writes for the plate.
        let out =
            std::env::temp_dir().join(format!("edge-desktop-send-{}.gcode", std::process::id()));
        ask(&session, "export", json!({ "path": out }));
        let exported = std::fs::read(&out).unwrap();
        std::fs::remove_file(&out).unwrap();
        let upload = printer
            .got()
            .into_iter()
            .find(|got| got.url == "/server/files/upload")
            .unwrap();
        let file = upload
            .form()
            .into_iter()
            .find(|(name, _, _)| name == "file")
            .unwrap();
        assert_eq!(file.1.as_deref(), Some(name.as_str()));
        assert!(file.2 == exported, "the file sent is the file exported");

        // Back to the preset's connection.
        let host = ask(&session, "print_host_set", json!({ "forget": true }));
        assert_eq!(host["from"], "preset");
        assert_eq!(host["connection"]["has_api_key"], false);
        assert!(session.frame_origins().is_empty());
    }

    mod creality;
    mod devices;
    mod flashforge;
}
