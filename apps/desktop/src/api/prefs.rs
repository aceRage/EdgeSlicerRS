//! Preferences (Preferences.cpp `PreferencesDialog`): the settings of the
//! reference's dialog that mean something in this app, by its keys and
//! in its words, kept in the app's own settings (`settings.json`, the
//! `app` section, as the reference keeps them in `EdgeSlicer.conf`'s),
//! with the reference's defaults (AppConfig.cpp `set_defaults`).
//!
//! The dialog is described here once, as the menu bar is (`menu.rs`):
//! its pages, their sections and each setting's label, tooltip, kind and
//! value. The page draws it (`ui/prefs.js`) and does what each one says;
//! the session does what is its (the recent projects, the printer's
//! remembered presets, the backups). Settings of the reference's dialog
//! that belong to what is not built are not shown (UI_PARITY.md,
//! section 18).

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::{Session, i18n::tr, lock};

/// The calls answered here.
pub(super) const JSON: [&str; 7] = [
    "preferences",
    "preference_set",
    "backup_write",
    "backup_list",
    "backup_restore",
    "backup_clear",
    "autosave_due",
];

/// What a setting takes.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    /// On or off, kept as "true" / "false" (AppConfig `set_bool`).
    Flag,
    /// One of these: the value kept, its label (a message id) and what is
    /// written after the label as it is (" (mm, g)").
    Choice(&'static [(&'static str, &'static str, &'static str)]),
    /// A number from `least` to `most`; `whole` for a whole one; `unit`
    /// a message id written after the field.
    Number {
        least: f64,
        most: f64,
        whole: bool,
        unit: &'static str,
    },
    /// A part of one, shown in percent: from `least` to 1.
    Percent { least: f64 },
    /// Words of the person's own, at most so many letters.
    Text(usize),
    /// A folder, by its whole path; empty for the usual one.
    Folder,
}

/// One setting.
#[derive(Clone, Copy, Debug)]
pub struct Pref {
    pub key: &'static str,
    pub label: &'static str,
    pub tip: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    /// Shown under the setting it goes with, set in by a step ("every").
    pub under: Option<&'static str>,
}

const fn flag(key: &'static str, label: &'static str, tip: &'static str, on: bool) -> Pref {
    Pref {
        key,
        label,
        tip,
        kind: Kind::Flag,
        default: if on { "true" } else { "false" },
        under: None,
    }
}

/// An option of the realistic view, shown under it.
const fn within_realistic(
    key: &'static str,
    label: &'static str,
    tip: &'static str,
    on: bool,
) -> Pref {
    let mut own = flag(key, label, tip, on);
    own.under = Some("opengl_realistic_mode");
    own
}

/// The view types Preview has, by the reference's names for them in
/// `preview_default_view_type` (GCodeViewer.cpp `view_type_config_map`),
/// with the page's own names for them, which are message ids.
pub const VIEW_TYPES: [(&str, &str); 15] = [
    ("feature_type", "Line Type"),
    ("color_print", "Filament"),
    ("speed", "Speed"),
    ("actual_speed", "Actual Speed"),
    ("acceleration", "Acceleration"),
    ("jerk", "Jerk"),
    ("height", "Layer Height"),
    ("width", "Line Width"),
    ("volumetric_flow_rate", "Flow"),
    ("actual_volumetric_flow_rate", "Actual Flow"),
    ("layer_time_linear", "Layer Time"),
    ("layer_time_logarithmic", "Layer Time (log)"),
    ("fan_speed", "Fan Speed"),
    ("temperature", "Temperature"),
    ("pressure_advance", "Pressure Advance"),
];

const VIEW_CHOICES: [(&str, &str, &str); 17] = [
    ("auto", "Automatic", ""),
    ("last", "Last used", ""),
    ("feature_type", "Line Type", ""),
    ("color_print", "Filament", ""),
    ("speed", "Speed", ""),
    ("actual_speed", "Actual Speed", ""),
    ("acceleration", "Acceleration", ""),
    ("jerk", "Jerk", ""),
    ("height", "Layer Height", ""),
    ("width", "Line Width", ""),
    ("volumetric_flow_rate", "Flow", ""),
    ("actual_volumetric_flow_rate", "Actual Flow", ""),
    ("layer_time_linear", "Layer Time", ""),
    ("layer_time_logarithmic", "Layer Time (log)", ""),
    ("fan_speed", "Fan Speed", ""),
    ("temperature", "Temperature", ""),
    ("pressure_advance", "Pressure Advance", ""),
];

/// A section of a page, which folds: the reference's id for it (this app's
/// own for one it has not), its title and its settings.
pub struct Section {
    pub id: &'static str,
    pub title: &'static str,
    pub prefs: &'static [Pref],
}

/// The dialog's pages and their sections, as the reference has them
/// (Preferences.cpp `create_page_general` on), as far as they are built.
pub static PAGES: [(&str, &[Section]); 6] = [
    (
        "General",
        &[
            Section {
                id: "general.language",
                title: "Language and region",
                prefs: &[Pref {
                    key: "use_inches",
                    label: "Units",
                    tip: "Units",
                    kind: Kind::Choice(&[
                        ("0", "Metric", " (mm, g)"),
                        ("1", "Imperial", " (in, oz)"),
                    ]),
                    default: "0",
                    under: None,
                }],
            },
            Section {
                id: "general.startup",
                title: "Startup",
                prefs: &[
                    Pref {
                        key: "default_page",
                        label: "Default Page",
                        tip: "Set the page opened on startup.",
                        kind: Kind::Choice(&[("0", "Home", ""), ("1", "Prepare", "")]),
                        default: "0",
                        under: None,
                    },
                    flag(
                        "use_12h_time_format",
                        "Use 12-hour time format",
                        "Show clock times (estimated finish time, recent project dates) in 12-hour format with AM/PM instead of 24-hour format.",
                        false,
                    ),
                    flag(
                        super::reopening::REOPEN,
                        "Reopen the open projects at the next start",
                        "When EdgeSlicer closes with several projects in the project strip, they come back at the next start as they were, unsaved changes included.",
                        false,
                    ),
                ],
            },
            Section {
                id: "general.appearance",
                title: "Appearance",
                prefs: &[
                    Pref {
                        key: "dark_color_mode",
                        label: "Enable Dark mode",
                        tip: "Enable dark mode",
                        // The reference's own default is light ("0"); here none is
                        // kept until it is set, and the page follows the system's.
                        kind: Kind::Flag,
                        default: "",
                        under: None,
                    },
                    Pref {
                        // ui/prefs.js `textFactor`, at once; the reference's tooltip
                        // goes on about a restart (TextSize.hpp).
                        key: "text_size",
                        label: "Text size",
                        tip: "Makes the text of EdgeSlicer smaller or larger. Rows and buttons that hold text follow, icons keep their size.",
                        kind: Kind::Choice(&[
                            ("80", "80", "%"),
                            ("90", "90", "%"),
                            ("95", "95", "%"),
                            ("100", "%d%% (default)", ""),
                            ("110", "110", "%"),
                            ("120", "120", "%"),
                        ]),
                        default: "100",
                        under: None,
                    },
                    Pref {
                        // The page's own colours for each: ui/gl/colour-sets.js.
                        key: "ui_color_set",
                        label: "Color set",
                        tip: "Colors of the color scales of the sliced preview (speed, flow, layer time, etc.), the axes, the two-color pairs of the measure, assembly and cut tools, and the brushes and overhang highlight of the painting tools (supports, seam, fuzzy skin, etc.).\nThe colorblind friendly sets keep these colors easier to tell apart:\nGreen-weak: deuteranopia and deuteranomaly\nRed-weak: protanopia and protanomaly\nBlue-weak: tritanopia and tritanomaly",
                        kind: Kind::Choice(&[
                            ("default", "Default", ""),
                            ("deutan", "Colorblind friendly (Green-weak)", ""),
                            ("protan", "Colorblind friendly (Red-weak)", ""),
                            ("tritan", "Colorblind friendly (Blue-weak)", ""),
                        ]),
                        default: "default",
                        under: None,
                    },
                    Pref {
                        // ui/page-rail.js. The reference's tooltip goes on to say when
                        // a floating section has the tabs instead, which there is none
                        // of here.
                        key: "settings_pages",
                        label: "Settings pages",
                        tip: "How the sidebar shows the pages of the process, object and plate settings (Quality, Strength, Speed...).\nText tabs: tabs with names above the settings.\nIcons beside the sidebar: small icons that stick out of the sidebar into the 3D view, which leaves more room for the settings. Point at an icon to see its name.",
                        kind: Kind::Choice(&[
                            ("tabs", "Text tabs", ""),
                            ("icons", "Icons beside the sidebar", ""),
                        ]),
                        default: "tabs",
                        under: None,
                    },
                ],
            },
        ],
    ),
    (
        "3D View",
        &[
            Section {
                id: "view.camera",
                title: "Camera and mouse",
                prefs: &[
                    Pref {
                        key: "camera_navigation_style",
                        label: "Camera style",
                        tip: "Select camera navigation style.\nDefault: LMB+move for rotation, RMB/MMB+move for panning.\nTouchpad: Alt+move for rotation, Shift+move for panning.",
                        kind: Kind::Choice(&[("0", "Default", ""), ("1", "Touchpad", "")]),
                        default: "0",
                        under: None,
                    },
                    Pref {
                        key: "camera_orbit_mult",
                        label: "Orbit speed multiplier",
                        tip: "Multiplies the orbit speed for finer or coarser camera movement.",
                        kind: Kind::Number {
                            least: 0.05,
                            most: 2.0,
                            whole: false,
                            unit: "",
                        },
                        default: "1.0",
                        under: None,
                    },
                    flag(
                        "zoom_to_mouse",
                        "Zoom to mouse position",
                        "Zoom in towards the mouse pointer's position in the 3D view, rather than the 2D window center.",
                        false,
                    ),
                    flag(
                        "use_free_camera",
                        "Use free camera",
                        "If enabled, use free camera. If not enabled, use constrained camera.",
                        false,
                    ),
                    flag(
                        "swap_mouse_buttons",
                        "Swap pan and rotate mouse buttons",
                        "If enabled, swaps the left and right mouse buttons pan and rotate functions.",
                        false,
                    ),
                    flag(
                        "reverse_mouse_wheel_zoom",
                        "Reverse mouse zoom",
                        "If enabled, reverses the direction of zoom with mouse wheel.",
                        false,
                    ),
                ],
            },
            Section {
                id: "view.selection",
                title: "Selection and tool panels",
                prefs: &[
                    // Preferences.cpp `create_item_gizmo_panel_opacity`.
                    Pref {
                        key: "gizmo_panel_opacity",
                        label: "Gizmo panel opacity",
                        tip: "Background opacity of the tool panels on the 3D view. Lower values let you see the model behind a docked panel. Applies immediately.",
                        kind: Kind::Percent { least: 0.3 },
                        default: "1.00",
                        under: None,
                    },
                    flag(
                        "bottom_referenced_z",
                        "Bottom-referenced Z position",
                        "Show and edit the Move panel's Z as the height of the object's bottom above the bed (world coordinates), instead of the object center.",
                        false,
                    ),
                    flag(
                        "hide_other_plates_on_move",
                        "Hide other plates while moving",
                        "While the Move tool is open, show only the plate you are working on. The other plates and their objects come back when the Move tool closes, and a plate you drag onto reappears when you release.",
                        false,
                    ),
                ],
            },
            Section {
                id: "view.preview",
                title: "G-code preview",
                prefs: &[
                    Pref {
                        key: "preview_default_view_type",
                        label: "Default preview view type",
                        tip: "The color scheme the sliced preview opens with.\nAutomatic: Filament for multi material prints, Line Type for single material ones.\nLast used: the view type you selected last.\nAny other value always opens that view type.\nYou can still switch the view type in the preview afterwards.",
                        kind: Kind::Choice(&VIEW_CHOICES),
                        default: "auto",
                        under: None,
                    },
                    flag(
                        "preview_dim_previous_layers",
                        "Dim lower layers in the G-code preview",
                        "When scrubbing the layer slider in the sliced preview, render the layers below the current one darkened so that only the layer being viewed is shown at full brightness.",
                        false,
                    ),
                    Pref {
                        key: "preview_dim_previous_layers_brightness",
                        label: "Dimmed layer brightness",
                        tip: "How brightly the dimmed layers are rendered when \"Dim lower layers\" is on: 99% is barely darkened, 0% renders them black.",
                        kind: Kind::Number {
                            least: 0.0,
                            most: 99.0,
                            whole: true,
                            unit: "%",
                        },
                        default: "40",
                        under: Some("preview_dim_previous_layers"),
                    },
                ],
            },
            // Anti-aliasing is part of the page's canvas and always on.
            Section {
                id: "view.rendering",
                title: "Rendering quality",
                prefs: &[
                    Pref {
                        key: "opengl_fps_cap",
                        label: "FPS cap",
                        tip: "Limits viewport frame rate to reduce GPU load and power usage.\nSet to 0 for unlimited frame rate.",
                        kind: Kind::Number {
                            least: 0.0,
                            most: 240.0,
                            whole: true,
                            unit: "FPS (0 = unlimited)",
                        },
                        default: "0",
                        under: None,
                    },
                    flag(
                        "opengl_show_fps_overlay",
                        "Show FPS overlay",
                        "Displays current viewport FPS in the top-right corner.",
                        false,
                    ),
                ],
            },
            Section {
                id: "view.realistic",
                title: "Realistic view",
                prefs: &[
                    flag(
                        "opengl_realistic_mode",
                        "Realistic view",
                        "Renders the objects of the 3D view more realistically, with the options below. Also in View > Realistic View.",
                        false,
                    ),
                    within_realistic(
                        "opengl_realistic_phong",
                        "Phong shading",
                        "Uses Phong shading inside realistic view.",
                        true,
                    ),
                    // These two are off in the reference (AppConfig.cpp
                    // `set_defaults`), where turning the realistic view on is then
                    // hardly seen: on here, so that it shows what it is for.
                    within_realistic(
                        "opengl_phong_ssao",
                        "SSAO ambient occlusion",
                        "Applies SSAO in realistic view.",
                        true,
                    ),
                    within_realistic(
                        "opengl_phong_basic_plate_shadows",
                        "Shadows",
                        "Renders cast shadows on the plate, other objects, and each object onto itself in realistic view.",
                        true,
                    ),
                ],
            },
        ],
    ),
    (
        "Projects & Files",
        &[
            Section {
                id: "projects.opening",
                title: "Opening projects",
                prefs: &[
                    Pref {
                        key: super::bringing::LOAD_BEHAVIOUR,
                        label: "Load Behaviour",
                        tip: "Should printer/filament/process settings be loaded when opening a .3mf? \"Load Geometry Only\" adds the models without their object settings; \"Load Geometry With Object Settings\" adds the models and keeps the settings set on each object, part and modifier.",
                        kind: Kind::Choice(&[
                            ("load_all", "Load All", ""),
                            ("ask_when_relevant", "Ask When Relevant", ""),
                            ("always_ask", "Always Ask", ""),
                            ("load_geometry_only", "Load Geometry Only", ""),
                            (
                                "load_geometry_with_settings",
                                "Load Geometry With Object Settings",
                                "",
                            ),
                        ]),
                        default: "ask_when_relevant",
                        under: None,
                    },
                    flag(
                        super::printers::keeping::KEEP_PRINTER,
                        "Keep my printer when opening project files",
                        "When opening a project made for another printer, switch back to the last printer you selected or sliced with, instead of the printer embedded in the file.",
                        true,
                    ),
                    flag(
                        super::bringing::AUTO_DROP,
                        "Auto-Drop imported models",
                        "Imported models start with Auto-Drop on, so they rest on the build plate. When off, they start with Auto-Drop off and keep the Z position stored in the file. Each object's Auto-Drop can be changed later from its right-click menu.",
                        true,
                    ),
                    // Preferences.cpp l.2795.
                    flag(
                        super::step::ASKS,
                        "Show the step mesh parameter setting dialog.",
                        "If enabled,a parameter settings dialog will appear during STEP file import.",
                        true,
                    ),
                ],
            },
            Section {
                id: "projects.warnings",
                title: "Warnings when loading",
                prefs: &[flag(
                    "no_warn_when_modified_gcodes",
                    "No warnings when loading 3MF with modified G-code",
                    "No warnings when loading 3MF with modified G-code",
                    false,
                )],
            },
            Section {
                id: "projects.recent",
                title: "Project strip and recent files",
                prefs: &[
                    Pref {
                        key: OPEN_PROJECTS,
                        label: "Maximum open projects",
                        tip: "How many projects the project strip keeps open (2 to 16, 8 by default). Each one stays loaded, sliced results included, so more open projects use more memory. At the limit you are asked which one to close.",
                        kind: Kind::Number {
                            least: 2.0,
                            most: super::MAX_OPEN as f64,
                            whole: true,
                            unit: "",
                        },
                        default: "8",
                        under: None,
                    },
                    Pref {
                        key: "max_recent_count",
                        label: "Maximum recent files",
                        tip: "Maximum count of recent files",
                        kind: Kind::Number {
                            least: 0.0,
                            most: 10000.0,
                            whole: true,
                            unit: "",
                        },
                        default: "18",
                        under: None,
                    },
                    flag(
                        "recent_models",
                        "Add model files (stl/step) to recent file list.",
                        "Add model files (stl/step) to recent file list.",
                        false,
                    ),
                ],
            },
            Section {
                id: "projects.saving",
                title: "Saving and backup",
                prefs: &[
                    flag(
                        "autosave_switch",
                        "Auto-Save project",
                        "Periodically save the project to its own file. Only projects that have already been saved once are auto-saved.",
                        false,
                    ),
                    Pref {
                        key: "autosave_interval",
                        label: "every",
                        tip: "The period of auto-save in seconds.",
                        kind: Kind::Number {
                            least: 1.0,
                            most: 86_400.0,
                            whole: true,
                            unit: "Second",
                        },
                        default: "300",
                        under: Some("autosave_switch"),
                    },
                    flag(
                        "backup_switch",
                        "Auto-Backup",
                        "Backup your project periodically for restoring from the occasional crash.",
                        true,
                    ),
                    Pref {
                        key: "backup_interval",
                        label: "every",
                        tip: "The period of backup in seconds.",
                        kind: Kind::Number {
                            least: 1.0,
                            most: 86_400.0,
                            whole: true,
                            unit: "Second",
                        },
                        default: "10",
                        under: Some("backup_switch"),
                    },
                ],
            },
            Section {
                id: "projects.folders",
                title: "Folders",
                prefs: &[
                    flag(
                        super::zipped::CLEANS,
                        "Delete extracted ZIP files automatically",
                        "Files you open from a ZIP are extracted to a local folder. When this is on, extraction folders older than the number of days below are deleted in the background at startup and after a ZIP is opened. Folders used by the open project are never deleted.",
                        true,
                    ),
                    Pref {
                        key: super::zipped::DAYS,
                        label: "Delete after",
                        tip: "How old an extraction folder must be before it is deleted automatically (1 to 3650 days).",
                        kind: Kind::Number {
                            least: 1.0,
                            most: 3650.0,
                            whole: true,
                            unit: "days",
                        },
                        default: "30",
                        under: Some(super::zipped::CLEANS),
                    },
                ],
            },
        ],
    ),
    (
        "Slicing & Presets",
        &[
            Section {
                id: "slicing.slicing",
                title: "Slicing",
                prefs: &[
                    flag(
                        "auto_slice_after_change",
                        "Auto slice after changes",
                        "If enabled, EdgeSlicer slices again by itself whenever a slicing-related setting changes.",
                        false,
                    ),
                    Pref {
                        key: "auto_slice_change_delay_seconds",
                        label: "Delay",
                        tip: "Delay in seconds before auto slicing starts, allowing multiple edits to be grouped. Use 0 to slice immediately.",
                        kind: Kind::Number {
                            least: 0.0,
                            most: 86_400.0,
                            whole: true,
                            unit: "Second",
                        },
                        default: "0",
                        under: Some("auto_slice_after_change"),
                    },
                    // Preferences.cpp l.2931; nothing here slices for a phone.
                    flag(
                        LOW_MEMORY,
                        "Warn when memory is low during slicing",
                        "When the PC is nearly out of free memory during slicing, pause and ask whether to continue. Turn this off to keep slicing without asking (a notice is still shown). The trade-off: if the PC really runs out of memory, the slicer may freeze or crash and unsaved work can be lost.",
                        true,
                    ),
                    flag(
                        "auto_arrange",
                        "Auto arrange plate after cloning",
                        "Auto arrange plate after object cloning",
                        true,
                    ),
                    flag(
                        ASKS_SIZE,
                        "Show options when adding a primitive",
                        "If enabled, a dialog asks for the dimensions of a primitive shape before it is added.",
                        true,
                    ),
                    flag(
                        VIBRATES,
                        "Warn when infill can make the printer vibrate",
                        "After slicing, show a notice when Gyroid, Honeycomb or 3D Honeycomb sparse infill prints at 10000 mm/s² or more, which can make the printer vibrate and get noisy. It is advice only and never stops a slice or a print.",
                        true,
                    ),
                    flag(
                        MIXING,
                        "Allow high/low temperature filament mixing",
                        "If enabled, allows printing with both high-temperature and low-temperature filaments simultaneously.",
                        false,
                    ),
                ],
            },
            Section {
                id: "slicing.flushing",
                title: "Flushing volumes",
                prefs: &[
                    flag(
                        "auto_calculate",
                        "Flushing volumes: Auto-calculate every time the color changed.",
                        "If enabled, auto-calculate every time the color changed.",
                        true,
                    ),
                    flag(
                        "auto_calculate_when_filament_change",
                        "Flushing volumes: Auto-calculate every time when the filament is changed.",
                        "If enabled, auto-calculate every time when filament is changed",
                        true,
                    ),
                ],
            },
            Section {
                id: "slicing.presets",
                title: "Presets",
                prefs: &[
                    flag(
                        "remember_printer_config",
                        "Remember printer configuration",
                        "If enabled, Orca will remember and switch filament/process configuration for each printer automatically.",
                        true,
                    ),
                    flag(
                        "remember_print_action",
                        "Remember last print action",
                        "If enabled, EdgeSlicer will remember the last selected option in the print button's dropdown (for example Print, Print plate, Export plate sliced file, or Export G-code file) and restore it on the next startup and when the printer or preset changes, when the current printer still offers it.",
                        false,
                    ),
                    flag(
                        super::presets::HIDES_GENERIC,
                        "Hide generic filaments when the printer has its own",
                        "Leave a generic library filament (\"<name> @System\") out of the sidebar filament lists and Apply All when the printer has its own preset of the same filament installed, so the printer's tuned preset is the one you pick. The filament you have selected always stays in the list, and the Filament settings tab still lists every preset.",
                        true,
                    ),
                    flag(
                        super::printers::last_process::PREFERS_LAST,
                        "Prefer Last Used Print Profile",
                        "When a project's print profile is not available, pick the profile you last used at the same layer height instead of the first compatible one.",
                        true,
                    ),
                ],
            },
            Section {
                id: "slicing.cost",
                title: "Cost",
                prefs: &[
                    flag(
                        PRICES,
                        "Include costs in exported G-code",
                        "Write your costs into G-code you export or send to a printer, and into the settings of an exported 3MF with G-code: the filament prices (the \"; filament cost\" and \"; total filament cost\" lines, filament_cost) and the machine rate (time_cost). Off by default, so a file you share does not tell anyone what you pay for filament or charge per hour; the rest of the file is the same either way. With it off, the cost of a G-code opened on its own reads \"not in file\"; projects and sliced plates still show their cost here.",
                        false,
                    ),
                    Pref {
                        key: CURRENCY,
                        label: "Currency symbol",
                        tip: "Shown before every price and cost (filament prices, machine rates, the cost after slicing). A label only: prices are never converted. Leave it empty for plain numbers.",
                        kind: Kind::Text(8),
                        default: "$",
                        under: None,
                    },
                ],
            },
        ],
    ),
    (
        "Printers & Network",
        &[
            Section {
                id: "devices.spoolman",
                title: "Spool Manager",
                prefs: &[
                    flag(
                        super::spoolman::ENABLED,
                        "Enable Spoolman integration",
                        "Connect to a self-hosted Spoolman server for spool inventory and filament-usage tracking.",
                        false,
                    ),
                    Pref {
                        key: super::spoolman::ADDRESS,
                        label: "Server URL",
                        tip: "Spoolman server address, e.g. http://10.0.0.5:7912",
                        kind: Kind::Text(300),
                        default: "",
                        under: Some(super::spoolman::ENABLED),
                    },
                    Pref {
                        key: super::spoolman::DEDUCT,
                        label: "Deduct filament usage when sending a print",
                        tip: "After a job is sent to the printer, subtract the sliced filament weight from the spools bound to each slot in the Spool Manager.",
                        kind: Kind::Flag,
                        default: "true",
                        under: Some(super::spoolman::ENABLED),
                    },
                ],
            },
            // This app's own: in the reference the list ends with its files.
            Section {
                id: "devices.history",
                title: "Print History",
                prefs: &[Pref {
                    key: super::sent::LENGTH,
                    label: "Prints to keep",
                    tip: "How many prints the Print History keeps. When a new one takes the count past this, the oldest are taken off. A print whose copy of the G-code is still kept stays until that is deleted.",
                    kind: Kind::Choice(&[
                        ("50", "50", ""),
                        ("100", "100", ""),
                        ("250", "250", ""),
                        ("1000", "1000", ""),
                        ("0", "Unlimited", ""),
                    ]),
                    default: "100",
                    under: None,
                }],
            },
            // What is sent is on Print History either way; these are about the
            // copies.
            Section {
                id: "devices.archive",
                title: "G-Code Archive",
                prefs: &[
                    flag(
                        super::sent::STORES,
                        "Store G-Code Files",
                        "Keep a copy of every G-code file this PC sends to a printer - from here or from the phone - together with which printer it went to, so it can be sent again later without opening the project.",
                        false,
                    ),
                    Pref {
                        key: super::sent::FOLDER,
                        label: "Storage folder",
                        tip: "Where the copies are kept. The default is a gcode_archive folder inside the data folder; the folder is created the first time a file is stored.",
                        kind: Kind::Folder,
                        default: "",
                        under: Some(super::sent::STORES),
                    },
                    // The reference deletes the entry with its file, and says so.
                    Pref {
                        key: super::sent::MOST,
                        label: "Maximum Retention",
                        tip: "How many stored files to keep. When a new file takes the count past this, the oldest ones are deleted. The prints stay on the list.",
                        kind: Kind::Number {
                            least: 1.0,
                            most: 10_000.0,
                            whole: true,
                            unit: "files",
                        },
                        default: "100",
                        under: Some(super::sent::STORES),
                    },
                ],
            },
        ],
    ),
    (
        "Apps & Advanced",
        &[Section {
            id: "advanced.develop",
            title: "Develop mode",
            prefs: &[Pref {
                key: "developer_mode",
                label: "Develop mode",
                tip: "Develop mode",
                kind: Kind::Flag,
                default: "false",
                under: None,
            }],
        }],
    ),
];

/// How many projects stay open (ProjectStrip.cpp `CFG_MAX_OPEN`).
pub(super) const OPEN_PROJECTS: &str = "project_strip_max_open";

/// Whether a generic shape's dimensions are asked for before it is added
/// (AppConfig.cpp).
pub(super) const ASKS_SIZE: &str = "enable_primitive_size_dialog";

/// Whether a plate may print in filaments of high and of low temperature
/// (Plater.cpp `get_filament_temp_mixing_state`).
pub(super) const MIXING: &str = "allow_filament_temp_mixing";

/// Settings asked about before they are turned on: the title and the
/// question (Preferences.cpp `create_item_checkbox`'s `confirm_cb`).
const ASKED: [(&str, &str, &str); 1] = [(
    MIXING,
    "High and Low Temperature Material Mixing Risk",
    "Mixing materials with significantly different printing temperatures may result in:\n· Extruder clogging\n· Nozzle damage\n· Layer adhesion issues\n\nDo you want to enable this feature?",
)];

/// Whether infill that makes the printer vibrate is warned of
/// (InfillVibration.hpp `INFILL_VIBRATION_WARN_CONFIG_KEY`).
pub(super) const VIBRATES: &str = "warn_infill_vibration";

/// Whether running out of memory while slicing is asked about
/// (MemoryGuardPolicy.hpp `MEMORY_GUARD_WARN_CONFIG_KEY`).
pub(super) const LOW_MEMORY: &str = "warn_low_memory_slicing";

/// Whether G-code says what its filament costs (Print.cpp
/// `set_gcode_filament_prices`).
pub(super) const PRICES: &str = "gcode_include_filament_prices";

/// What stands before every amount of money.
pub(super) const CURRENCY: &str = "cost_currency_symbol";

/// Kept by the page as it goes, not shown in the dialog: the view type
/// last picked (`preview_last_view_type`), the print button's last
/// action (the reference's `print_select_type`) and whether "Support
/// Painting" follows the support settings ("Simulate Auto Supports": `auto`
/// or `angle`), whether it shows what hangs over "By layer", what "Spread" is set to
/// (GLGizmoPainterBase.cpp `save_spread_settings`) and what the Move
/// tool's "Align" goes by (GizmoObjectManipulation.cpp `save_align_origin`), and which
/// faces "Lay on face" takes (GLGizmoFlatten.cpp `set_mode`), and which
/// sections of the dialog are folded (Preferences.cpp `PREF_SECTIONS_KEY`).
const KEPT_QUIETLY: [&str; 19] = [
    "preferences_sections",
    "preview_last_view_type",
    "print_action_last",
    "support_paint_highlight_mode",
    "support_paint_highlight_by_layer",
    "spread_paint_speed",
    "spread_paint_max_radius",
    "spread_paint_relative_to_seed",
    "spread_paint_keep_existing",
    "airbrush_brush",
    "airbrush_fill",
    "align_origin_x",
    "align_origin_y",
    "align_origin_z",
    "align_anchor_mode",
    "lay_on_face_mode",
    "move_snap_spin_fine",
    "move_snap_spin_coarse",
    "move_snap_spin_always_fine",
];

fn every() -> impl Iterator<Item = &'static Pref> {
    (PAGES.iter())
        .flat_map(|(_, sections)| sections.iter())
        .flat_map(|section| section.prefs)
}

/// The setting kept under `key`, if this app has it.
pub fn find(key: &str) -> Option<&'static Pref> {
    every().find(|pref| pref.key == key)
}

/// `value` as the setting keeps it, or why it cannot be.
pub fn checked(pref: &Pref, value: &Value) -> Result<String, String> {
    let text = match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Bool(on) => on.to_string(),
        Value::Number(number) => number.to_string(),
        _ => return Err(format!("{} cannot be {value}", pref.key)),
    };
    match pref.kind {
        Kind::Flag => match text.as_str() {
            "true" | "1" => Ok("true".into()),
            "false" | "0" => Ok("false".into()),
            _ => Err(format!("{} cannot be {text}", pref.key)),
        },
        Kind::Choice(choices) => choices
            .iter()
            .find(|(kept, ..)| *kept == text)
            .map(|(kept, ..)| (*kept).to_owned())
            .ok_or_else(|| format!("{} cannot be {text}", pref.key)),
        Kind::Number {
            least, most, whole, ..
        } => {
            let number: f64 = text
                .parse()
                .ok()
                .filter(|number: &f64| number.is_finite())
                .ok_or_else(|| tr("Invalid numeric."))?;
            if whole && number.fract() != 0.0 {
                return Err(tr("Invalid numeric."));
            }
            // Put within its range, as the reference's fields put it
            // (MainFrame.cpp `set_max_recent_count`, Preferences.cpp).
            let number = number.clamp(least, most);
            Ok(if whole {
                format!("{}", number as i64)
            } else {
                format!("{number}")
            })
        }
        Kind::Percent { least } => {
            let part: f64 = (text.parse().ok())
                .filter(|part: &f64| part.is_finite())
                .ok_or_else(|| tr("Invalid numeric."))?;
            Ok(format!("{:.2}", part.clamp(least, 1.0)))
        }
        Kind::Text(most) => Ok(text.chars().take(most).collect()),
        Kind::Folder if text.is_empty() || Path::new(&text).is_absolute() => Ok(text),
        Kind::Folder => Err(tr("Choose a folder by its whole path.")),
    }
}

/// The settings as they stand: each one's kept value, else its default.
pub fn values(kept: &std::collections::BTreeMap<String, String>) -> Map<String, Value> {
    let mut out = Map::new();
    for pref in every() {
        let value = kept
            .get(pref.key)
            .cloned()
            .unwrap_or_else(|| pref.default.to_owned());
        out.insert(pref.key.into(), json!(value));
    }
    for key in KEPT_QUIETLY {
        if let Some(value) = kept.get(key) {
            out.insert(key.into(), json!(value));
        }
    }
    out
}

/// Whether a flag is on, from what is kept and its default.
pub fn on(kept: &std::collections::BTreeMap<String, String>, key: &str) -> bool {
    let value = kept
        .get(key)
        .map(String::as_str)
        .or_else(|| find(key).map(|pref| pref.default));
    matches!(value, Some("true" | "1"))
}

/// What a setting is, from what is kept and its default.
pub fn text(kept: &std::collections::BTreeMap<String, String>, key: &str) -> String {
    (kept.get(key).cloned())
        .or_else(|| find(key).map(|pref| pref.default.to_owned()))
        .unwrap_or_default()
}

/// A whole number setting, from what is kept and its default.
pub fn number(kept: &std::collections::BTreeMap<String, String>, key: &str) -> Option<u64> {
    kept.get(key)
        .map(String::as_str)
        .or_else(|| find(key).map(|pref| pref.default))
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| value as u64)
}

fn described(sections: &[Section]) -> Value {
    json!(
        sections
            .iter()
            .map(|section| json!({
                "id": section.id,
                "title": section.title,
                "items": section.prefs
                    .iter()
                    .map(|pref| {
                        let mut item = json!({
                            "key": pref.key,
                            "label": pref.label,
                            "tip": pref.tip,
                            "under": pref.under,
                            "ask": ASKED.iter().find(|asked| asked.0 == pref.key).map(|(_, title, text)| {
                                json!({ "title": title, "text": text })
                            }),
                        });
                        match pref.kind {
                            Kind::Flag => item["kind"] = json!("flag"),
                            Kind::Choice(choices) => {
                                item["kind"] = json!("choice");
                                item["options"] = json!(
                                    choices
                                        .iter()
                                        .map(|(value, label, after)| json!({ "value": value, "label": label, "after": after }))
                                        .collect::<Vec<_>>()
                                );
                            }
                            Kind::Number { least, most, whole, unit } => {
                                item["kind"] = json!("number");
                                item["least"] = json!(least);
                                item["most"] = json!(most);
                                item["whole"] = json!(whole);
                                item["unit"] = json!(unit);
                            }
                            Kind::Percent { least } => {
                                item["kind"] = json!("percent");
                                item["least"] = json!((least * 100.0).round());
                            }
                            Kind::Text(most) => {
                                item["kind"] = json!("text");
                                item["most"] = json!(most);
                            }
                            Kind::Folder => item["kind"] = json!("folder"),
                        }
                        item
                    })
                    .collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>()
    )
}

/// Whether a run before this one left backups behind.
pub(super) fn left_behind(store: &super::store::Store) -> bool {
    store
        .dir()
        .is_some_and(|dir| !list(&dir.join("backup")).is_empty())
}

/// A project as it is backed up: its id, name, the project file it was
/// opened from, its model, what was chosen for it, what its plates have
/// been through, and whether it has
/// unsaved changes.
type Backed = (
    u32,
    String,
    Option<String>,
    Option<std::sync::Arc<super::File>>,
    super::Choices,
    std::collections::BTreeMap<u64, edge_engine::PrintHistory>,
    super::costs::OwnPricing,
    bool,
);

/// A backup of a project: the project file, and beside it what it was.
fn backup_paths(dir: &Path, id: u32) -> (PathBuf, PathBuf) {
    (
        dir.join(format!("{id}.3mf")),
        dir.join(format!("{id}.json")),
    )
}

impl Session {
    /// Where backups are kept: `backup` beside the settings; none when
    /// nothing is kept beyond the run.
    fn backup_dir(&self) -> Option<PathBuf> {
        lock(&self.state).store.dir().map(|dir| dir.join("backup"))
    }

    /// A project saved: its backup, if any, goes.
    pub(super) fn drop_backup(&self, id: u32) {
        if let Some(dir) = self.backup_dir() {
            let (model, about) = backup_paths(&dir, id);
            let _ = std::fs::remove_file(model);
            let _ = std::fs::remove_file(about);
        }
    }

    pub(super) fn prefs_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            // The dialog: its pages, and every setting's value.
            "preferences" => {
                let state = lock(&self.state);
                Ok(json!({
                    "pages": (PAGES.iter())
                        .map(|(title, sections)| json!({ "title": title, "groups": described(sections) }))
                        .collect::<Vec<_>>(),
                    "values": values(&state.store.data.prefs),
                    // What an empty folder stands for.
                    "folders": {
                        super::sent::FOLDER: (state.store.dir())
                            .map(|data| super::shown(&super::sent::usual_folder(data))),
                    },
                    "view_types": VIEW_TYPES.iter().map(|(key, name)| json!({ "key": key, "name": name })).collect::<Vec<_>>(),
                }))
            }
            // One setting changed: `{ key, value }`; answers every value.
            "preference_set" => {
                let key = super::needed(args, "key")?;
                let value = args.get("value").ok_or("value was not given")?;
                let kept = match find(key) {
                    // A user and password in it are not kept in the settings.
                    Some(pref) if pref.key == super::spoolman::ADDRESS => {
                        self.keep_spoolman_address(&checked(pref, value)?)?
                    }
                    Some(pref) => checked(pref, value)?,
                    None if KEPT_QUIETLY.contains(&key) => value
                        .as_str()
                        .ok_or_else(|| format!("{key} cannot be {value}"))?
                        .to_owned(),
                    None => return Err(format!("there is no preference {key}")),
                };
                let mut state = lock(&self.state);
                let key = key.to_owned();
                state.store.change(|data| {
                    data.prefs.insert(key.clone(), kept.clone());
                    // Fewer recent files kept: the list is cut at once
                    // (MainFrame.cpp `set_max_recent_count`).
                    if key == "max_recent_count"
                        && let Ok(most) = kept.parse::<usize>()
                    {
                        data.recent_projects.truncate(most);
                        data.tidy_recent();
                    }
                })?;
                Ok(json!({ "values": values(&state.store.data.prefs) }))
            }
            "backup_write" => self.backup_write(),
            "backup_list" => self.backup_list(),
            "backup_restore" => self.backup_restore(),
            "backup_clear" => {
                if let Some(dir) = self.backup_dir() {
                    let _ = std::fs::remove_dir_all(&dir);
                }
                lock(&self.state).backups_left = false;
                Ok(json!({ "cleared": true }))
            }
            "autosave_due" => self.autosave_due(),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// "Auto-Backup" (`backup_switch`, every `backup_interval` seconds):
    /// each open project with unsaved changes is written to the backup
    /// folder as its project file, with what it was named and opened
    /// from; the backup of one that has none is taken away. Answers the
    /// projects backed up.
    fn backup_write(&self) -> Result<Value, String> {
        let Some(dir) = self.backup_dir() else {
            return Ok(json!({ "written": [] }));
        };
        let projects: Vec<Backed> = {
            let state = lock(&self.state);
            if !on(&state.store.data.prefs, "backup_switch") || state.backups_left {
                return Ok(json!({ "written": [] }));
            }
            state
                .projects
                .iter()
                .map(|project| {
                    (
                        project.id,
                        project.name.clone(),
                        project
                            .file
                            .as_ref()
                            .and_then(|file| file.path.as_deref())
                            .filter(|path| {
                                path.extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"))
                            })
                            .map(super::shown),
                        project.file.clone(),
                        project.choices.clone(),
                        project.prints.lists(),
                        project.pricing.now(),
                        project.dirty(),
                    )
                })
                .collect()
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut written = Vec::new();
        let ids: Vec<u32> = projects.iter().map(|(id, ..)| *id).collect();
        for (id, name, origin, file, choices, prints, pricing, dirty) in projects {
            let (model_path, about) = backup_paths(&dir, id);
            let Some(file) = file.filter(|file| dirty && !file.model.objects().is_empty()) else {
                let _ = std::fs::remove_file(&model_path);
                let _ = std::fs::remove_file(&about);
                continue;
            };
            let saving = self.saving(&choices, Some(&file))?;
            let mut model = file.model.clone();
            model.set_inside(choices.inside.clone());
            model.set_print_histories(prints);
            model.set_pricing(pricing.text());
            model
                .save(&model_path, &saving, None)
                .map_err(|error| error.to_string())?;
            let note = json!({ "name": name, "origin": origin });
            super::menu::write_whole(&about, note.to_string().as_bytes())?;
            written.push(id);
        }
        // Projects closed since: their backups go.
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let id = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .and_then(|stem| stem.parse::<u32>().ok());
            if id.is_some_and(|id| !ids.contains(&id)) {
                let _ = std::fs::remove_file(&path);
            }
        }
        Ok(json!({ "written": written }))
    }

    /// The backups left from a run that did not end as it should, for the
    /// question at the start ("Previous unsaved project detected, do you
    /// want to restore it?"): `{ backups: [{ name, origin }] }`.
    fn backup_list(&self) -> Result<Value, String> {
        let Some(dir) = self.backup_dir() else {
            return Ok(json!({ "backups": [] }));
        };
        // This run's own are not offered back to it.
        if !lock(&self.state).backups_left {
            return Ok(json!({ "backups": [] }));
        }
        Ok(json!({ "backups": list(&dir).into_iter().map(|(_, about)| about).collect::<Vec<_>>() }))
    }

    /// Opens every backup as a project of its own, named as it was and
    /// with its unsaved changes; one opened from a project file is saved
    /// to that file again. The backups then go.
    fn backup_restore(&self) -> Result<Value, String> {
        let Some(dir) = self.backup_dir() else {
            return Ok(json!({ "restored": [] }));
        };
        let mut restored = Vec::new();
        for (path, about) in list(&dir) {
            let origin = about["origin"].as_str().map(PathBuf::from);
            let name = about["name"].as_str().unwrap_or_default().to_owned();
            let id = self.open_backup(&path, origin, name)?;
            restored.push(id);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let mut state = lock(&self.state);
        state.backups_left = false;
        Ok(state.listing_with(json!({ "restored": restored })))
    }

    /// "Auto-Save project" (`autosave_switch`, every `autosave_interval`
    /// seconds): the projects due to be saved, those already saved once
    /// to a project file that have unsaved changes and are not slicing.
    /// The page saves each as "Save Project" does.
    fn autosave_due(&self) -> Result<Value, String> {
        let state = lock(&self.state);
        if !on(&state.store.data.prefs, "autosave_switch") {
            return Ok(json!({ "due": [] }));
        }
        let due: Vec<u32> = state
            .projects
            .iter()
            .filter(|project| project.dirty() && !project.slicing())
            .filter(|project| {
                project
                    .file
                    .as_ref()
                    .and_then(|file| file.path.as_deref())
                    .is_some_and(|path| {
                        path.extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"))
                    })
            })
            .map(|project| project.id)
            .collect();
        Ok(json!({ "due": due }))
    }
}

/// The backups in `dir`: each project file with what it was.
fn list(dir: &Path) -> Vec<(PathBuf, Value)> {
    let mut out: Vec<(u32, PathBuf, Value)> = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|ext| ext == "json") {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u32>().ok())
        else {
            continue;
        };
        let model = path.with_extension("3mf");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(about) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if model.is_file() {
            out.push((id, model, about));
        }
    }
    out.sort_by_key(|(id, ..)| *id);
    out.into_iter()
        .map(|(_, path, about)| (path, about))
        .collect()
}

#[cfg(test)]
mod tests;
