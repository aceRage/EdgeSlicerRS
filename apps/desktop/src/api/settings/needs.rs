//! What a change of a process setting brings with it: the settings that
//! need one another, as the reference puts them right after an edit. Some
//! it changes by itself, some with a notice, some it asks about ("Change
//! these settings automatically?"). A port of
//!
//! - `ConfigManipulation::update_print_fff_config`, `check_layer_height`,
//!   `offer_support_top_z_zero`, `check_support_interlock_matching` and
//!   `check_support_interlock_interface_layers`
//!   (src/slic3r/GUI/ConfigManipulation.cpp), and
//! - the process settings' part of `Tab::on_value_change`
//!   (src/slic3r/GUI/Tab.cpp), with `FineDetail::changes_for_edit`
//!   (src/libslic3r/FineDetail.cpp).
//!
//! The reference shows its dialogs one after another while it changes the
//! settings. Here nothing waits: [`settle`] is given the answers there are
//! so far and comes back with the next question, or with every change to
//! make. The page asks, and makes the same call again with one answer
//! more, so an edit is made whole or not at all.
//!
//! Where the reference is plainly mistaken this does what it is for:
//!
//! - turning the prime tower off with a smooth timelapse asks once (the
//!   reference has the same block twice, and asks twice);
//! - vase mode is asked about with fin walls and brim fins on too, which
//!   its `Print::validate` refuses with a vase, and Yes turns them off;
//! - the question about turning a fill ends once with "Are you sure you
//!   want to enable this option?", not twice.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::Settings;

use super::rules::{Config, MULTILINE_INFILL};
use super::tr;
use crate::api::i18n::fill;

/// Whose settings are edited: the whole print's (`is_global_config`), or
/// one object's, part's or height range's, where a few questions are
/// notices and the change is made.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Global,
    Item,
}

/// A dialog of the reference's: its words and its buttons. One without
/// `no` only tells what is changed.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Question {
    pub title: String,
    pub text: String,
    pub yes: String,
    pub no: Option<String>,
}

impl Question {
    pub(super) fn json(&self, key: &str) -> serde_json::Value {
        serde_json::json!({
            "key": key,
            "title": self.title,
            "text": self.text,
            "yes": self.yes,
            "no": self.no,
        })
    }
}

/// Said when both are on (Plater.cpp `notify_vhl_dithering_conflict`).
fn subdivided_and_variable() -> String {
    tr("Cannot enable both Variable Layer Height and Subdivide Mix Layer.")
}

/// What "Variable layer height" says when it is opened while mixed layers
/// are subdivided; nothing otherwise.
pub(super) fn variable_heights_notice(settled: &Settings) -> Option<String> {
    Config(settled)
        .on("dithering_local_z_mode")
        .then(subdivided_and_variable)
}

/// Whether an object of the model has layers of its own heights.
pub(super) fn adaptive(file: Option<&crate::api::File>) -> bool {
    file.is_some_and(|file| {
        (file.model.objects().iter()).any(|object| object.layer_height_profile().is_some())
    })
}

/// The filaments the plate shown prints with these settings.
pub(super) fn prints(
    file: Option<&crate::api::File>,
    plate: Option<u32>,
    settled: &Settings,
) -> Vec<usize> {
    file.map(|file| file.model.filaments_printed(plate, settled))
        .unwrap_or_default()
}

/// An interface filament and the print's: a pair the top Z distance was
/// kept for (`TopZZeroPromptMemory`), not asked about again.
pub(crate) type Pair = (i64, i64);

/// What an edit comes from and is judged by.
pub(super) struct Edit<'a> {
    pub key: &'a str,
    /// The settings with the edit made, over the reference's defaults.
    pub settled: Settings,
    pub scope: Scope,
    /// How many filaments the project has.
    pub filaments: usize,
    /// The support style the preset itself stores, which is left alone.
    pub preset_style: Option<String>,
    pub declined: &'a BTreeSet<Pair>,
    /// Whether an object has layers of its own heights ("Variable layer
    /// height").
    pub adaptive: bool,
    /// The filaments the plate shown prints, by number from 1: a layer
    /// height is held to the finest of their nozzles. None known: to the
    /// limits of all of the printer's.
    pub prints: Vec<usize>,
}

/// What becomes of an edit once every question is answered.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    /// The settings to change with it, the edited one among them where
    /// the answer took it back.
    pub changes: BTreeMap<String, String>,
    /// The filaments a No was given for.
    pub declined: Option<Pair>,
}

struct Pass<'a> {
    edit: Edit<'a>,
    answers: std::slice::Iter<'a, bool>,
    outcome: Outcome,
}

type Asked = Result<(), Question>;

/// The changes an edit brings, or the question to ask next. `answers`:
/// those given so far, in the order asked (a notice's is not read).
pub(super) fn settle<'a>(edit: Edit<'a>, answers: &'a [bool]) -> Result<Outcome, Question> {
    let mut pass = Pass {
        edit,
        answers: answers.iter(),
        outcome: Outcome::default(),
    };
    pass.value_changed()?;
    // Each change the reference makes sends it round again.
    for _ in 0..4 {
        let before = pass.outcome.changes.clone();
        pass.config_changed()?;
        if pass.outcome.changes == before {
            break;
        }
    }
    Ok(pass.outcome)
}

/// A number as C's `%g` writes one of these.
fn short(number: f64) -> String {
    format!("{}", (number * 1e6).round() / 1e6)
}

const EPSILON: f64 = 1e-4;

impl Pass<'_> {
    fn config(&self) -> Config<'_> {
        Config(&self.edit.settled)
    }

    fn on(&self, key: &str) -> bool {
        self.config().on(key)
    }

    fn number(&self, key: &str) -> f64 {
        self.config().number(key)
    }

    fn whole(&self, key: &str) -> i64 {
        self.config().whole(key)
    }

    fn is(&self, key: &str, value: &str) -> bool {
        self.config().is(key, value)
    }

    fn set(&mut self, key: &str, value: &str) {
        if self.is(key, value) {
            return;
        }
        self.edit
            .settled
            .insert(key.to_owned(), edge_config::deserialized(value));
        self.outcome
            .changes
            .insert(key.to_owned(), value.to_owned());
    }

    fn put(&mut self, question: Question) -> Result<bool, Question> {
        self.answers.next().copied().ok_or(question)
    }

    /// A notice: its one button is OK.
    fn tell(&mut self, title: &str, text: String) -> Asked {
        self.put(Question {
            title: title.to_owned(),
            text,
            yes: tr("OK"),
            no: None,
        })
        .map(|_| ())
    }

    fn ask(&mut self, title: &str, text: String) -> Result<bool, Question> {
        self.ask_with(title, text, tr("Yes"), tr("No"))
    }

    fn ask_with(
        &mut self,
        title: &str,
        text: String,
        yes: String,
        no: String,
    ) -> Result<bool, Question> {
        self.put(Question {
            title: title.to_owned(),
            text,
            yes,
            no: Some(no),
        })
    }

    /// Tab.cpp `Tab::on_value_change`.
    fn value_changed(&mut self) -> Asked {
        let warning = tr("Warning");
        match self.edit.key {
            "fine_detail" => {
                // A named level shows its values in the raw settings.
                if let Some((line, feature)) = self.named_detail() {
                    self.set_percent("thin_feature_line_width", line);
                    self.set_percent("thin_feature_min_size", feature);
                }
            }
            key @ ("thin_feature_line_width" | "thin_feature_min_size") => {
                if let Some((line, feature)) = self.named_detail() {
                    let named = if key == "thin_feature_line_width" {
                        line
                    } else {
                        feature
                    };
                    if self.number(key) != named {
                        self.set("fine_detail", "custom");
                    }
                }
            }
            // "A stored depth of 0 is from when it meant off; choosing a
            // mode shows the depth it is cut with."
            "resin_well_mode"
                if !self.is("resin_well_mode", "off") && self.number("resin_rim_layers") <= 0.0 =>
            {
                self.set("resin_rim_layers", "3");
            }
            "enable_prime_tower" => {
                let tower = self.on("enable_prime_tower");
                if !tower
                    && self.is("timelapse_type", "1")
                    && !self.ask(
                        &warning,
                        tr(
                            "A prime tower is required for smooth timelapse. There may be flaws on the model without prime tower. Are you sure you want to disable prime tower?",
                        ),
                    )?
                {
                    self.set("enable_prime_tower", "1");
                }
                if tower
                    && self.on("precise_z_height")
                    && !self.ask(
                        &warning,
                        tr(
                            "Enabling both precise Z height and the prime tower may cause the size of prime tower to increase. Do you still want to enable?",
                        ),
                    )?
                {
                    self.set("enable_prime_tower", "0");
                }
            }
            "timelapse_type" if self.is("timelapse_type", "1") => {
                if self.on("wipe_tower_no_sparse_layers") {
                    self.tell(
                        &warning,
                        tr(
                            "Smooth timelapse needs a prime tower on every layer, which is not compatible with \"No sparse layers\". \"No sparse layers\" has been turned off.",
                        ),
                    )?;
                    self.set("wipe_tower_no_sparse_layers", "0");
                }
                if !self.on("enable_prime_tower")
                    && self.ask(
                        &warning,
                        tr(
                            "A prime tower is required for smooth timelapse. There may be flaws on the model without prime tower. Do you want to enable prime tower?",
                        ),
                    )?
                {
                    self.set("enable_prime_tower", "1");
                }
            }
            "wipe_tower_no_sparse_layers"
                if self.on("wipe_tower_no_sparse_layers") && self.is("timelapse_type", "1") =>
            {
                self.tell(
                    &warning,
                    tr(
                        "\"No sparse layers\" is not compatible with smooth timelapse, which needs a prime tower on every layer. Timelapse has been switched to traditional mode.",
                    ),
                )?;
                self.set("timelapse_type", "0");
            }
            "print_sequence"
                if self.is("print_sequence", "by object") && self.is("printer_structure", "i3") =>
            {
                let text = format!(
                    "{}\n\n{}",
                    tr(
                        "Timelapse is not supported because Print sequence is set to \"By object\"."
                    ),
                    tr("Still print by object?")
                );
                if !self.ask(&warning, text)? {
                    self.set("print_sequence", "by layer");
                }
            }
            "support_interface_filament" | "wall_filament" => self.offer_no_gap()?,
            "support_interface_interlock" | "support_filament_matching" => {
                self.interlock_or_matching()?;
                if self.edit.key == "support_interface_interlock" {
                    self.interlock_layers()?;
                }
            }
            "support_interface_interlock_layers" => self.interlock_layers()?,
            "make_overhang_printable" if self.on("make_overhang_printable") => {
                let text = format!(
                    "{}\n\n{}",
                    tr(
                        "Enabling this option will modify the model's shape. If your print requires precise dimensions or is part of an assembly, it's important to double-check whether this change in geometry impacts the functionality of your print."
                    ),
                    tr("Are you sure you want to enable this option?")
                );
                if !self.ask_with(&warning, text, tr("Enable"), tr("Cancel"))? {
                    self.set("make_overhang_printable", "0");
                }
            }
            "sparse_infill_rotate_template"
                if !self.is("sparse_infill_rotate_template", "")
                    && !self.config().among(
                        "sparse_infill_pattern",
                        &["rectilinear", "line", "zigzag", "crosszag", "lockedzag"],
                    ) =>
            {
                let text = tr(
                    "Infill patterns are typically designed to handle rotation automatically to ensure proper printing and achieve their intended effects (e.g., Gyroid, Cubic). Rotating the current sparse infill pattern may lead to insufficient support. Please proceed with caution and thoroughly check for any potential printing issues.Are you sure you want to enable this option?",
                );
                if !self.ask_with(&warning, text, tr("Enable"), tr("Cancel"))? {
                    self.set("sparse_infill_rotate_template", "");
                }
            }
            "layer_height" | "initial_layer_print_height" => {
                self.layer_height()?;
                self.subdivided_layer_height()?;
            }
            // The two settings under "Subdivide Mixing Layers" go with it.
            "dithering_local_z_mode" if self.edit.scope == Scope::Global => {
                let on = self.on("dithering_local_z_mode");
                if on {
                    self.set("dithering_local_z_infill", "1");
                } else {
                    self.set("dithering_local_z_whole_objects", "0");
                    self.set("dithering_local_z_infill", "0");
                }
                if on && self.number("layer_height") <= 0.1 + EPSILON {
                    self.tell(
                        &tr("Configuration Conflict"),
                        tr(
                            "The current layer height is 0.1 mm or below. Enabling Subdivide Mixing Layers may cause the subdivided layer height to fall outside the printer's supported range. This could affect print quality.",
                        ),
                    )?;
                }
                if on && self.edit.adaptive {
                    self.tell(&warning, subdivided_and_variable())?;
                }
            }
            // Orca turns overhang walls on with supports, unasked.
            "enable_support" if self.edit.scope == Scope::Global && self.on("enable_support") => {
                self.set("detect_overhang_wall", "1");
            }
            _ => {}
        }
        Ok(())
    }

    /// The line and feature floors of a named level of fine detail, in
    /// percent (FineDetail.hpp).
    fn named_detail(&self) -> Option<(f64, f64)> {
        match self.config().text("fine_detail") {
            "balanced" => Some((60.0, 0.0)),
            "fine_text" => Some((45.0, 15.0)),
            _ => None,
        }
    }

    fn set_percent(&mut self, key: &str, percent: f64) {
        if self.number(key) != percent {
            self.set(key, &format!("{}%", short(percent)));
        }
    }

    /// `ConfigManipulation::offer_support_top_z_zero`, with the rules of
    /// libslic3r/Support/SupportInterfaceRules.hpp.
    fn offer_no_gap(&mut self) -> Asked {
        let interface = self.whole("support_interface_filament");
        let print = [self.whole("wall_filament"), self.whole("extruder")]
            .into_iter()
            .find(|filament| *filament > 0)
            .unwrap_or(1);
        let supports = self.on("enable_support") || self.whole("raft_layers") > 0;
        if !supports
            || self.number("support_top_z_distance") <= 0.0
            || self.on("support_filament_matching")
            || interface <= 0
            || interface == print
            || self.edit.declined.contains(&(interface, print))
        {
            return Ok(());
        }
        let material = usize::try_from(interface - 1)
            .ok()
            .and_then(|at| self.edit.settled.texts("filament_is_support")?.get(at))
            .is_some_and(|text| matches!(text.trim(), "1" | "true"));
        let mut text = tr(
            "The support interface uses a different filament. Set the top Z distance to 0 for a soluble/breakaway-style interface?",
        );
        if material {
            text.push('\n');
            text.push_str(&tr(
                "The interface filament is a support material, so 0 interface spacing, the interlaced rectilinear pattern and no independent support layer height are set as well.",
            ));
        }
        text.push_str("\n\n");
        text.push_str(&tr(
            "Yes - Set the top Z distance to 0\nNo  - Keep the current distance (not asked again for these filaments)",
        ));
        if self.ask(&tr("Suggestion"), text)? {
            self.set("support_top_z_distance", "0");
            if material {
                self.set("support_interface_spacing", "0");
                self.set("support_interface_pattern", "rectilinear_interlaced");
                self.set("independent_support_layer_height", "0");
            }
        } else {
            self.outcome.declined = Some((interface, print));
        }
        Ok(())
    }

    /// `ConfigManipulation::check_support_interlock_matching`.
    fn interlock_or_matching(&mut self) -> Asked {
        if !self.on("support_interface_interlock") || !self.on("support_filament_matching") {
            return Ok(());
        }
        let interlock = self.edit.key == "support_interface_interlock";
        // The interlock's row is hidden while the interface shares the
        // body's filament: no question about a switch not shown.
        let interface = self.whole("support_interface_filament");
        if !interlock && (interface == 0 || interface == self.whole("support_filament")) {
            return Ok(());
        }
        let (text, keeps) = if interlock {
            (
                tr(
                    "Interlock and support filament matching cannot run together. Turn off matching and keep interlock?",
                ),
                tr(
                    "Yes - Turn off support filament matching and keep interlock\nNo  - Keep support filament matching and turn interlock off",
                ),
            )
        } else {
            (
                tr(
                    "Support filament matching and interlock cannot run together. Turn off interlock and keep matching?",
                ),
                tr(
                    "Yes - Turn off interlock and keep support filament matching\nNo  - Keep interlock and turn support filament matching off",
                ),
            )
        };
        let keep = self.ask(&tr("Warning"), format!("{text}\n\n{keeps}"))?;
        let off = if keep == interlock {
            "support_filament_matching"
        } else {
            "support_interface_interlock"
        };
        self.set(off, "0");
        Ok(())
    }

    /// `ConfigManipulation::check_support_interlock_interface_layers`.
    fn interlock_layers(&mut self) -> Asked {
        let needed = 1 + self.whole("support_interface_interlock_layers").clamp(2, 4);
        let top = self.whole("support_interface_top_layers");
        if !self.on("support_interface_interlock") || top >= needed {
            return Ok(());
        }
        let bottom = self.whole("support_interface_bottom_layers");
        let raise_bottom = bottom > 0 && bottom < needed;
        let mut text = fill(
            &tr(
                "Interlock needs %1% interface layers: the top layer that touches the model and %2% woven layers. Raise Top interface layers from %3% to %1%?",
            ),
            &[&needed, &(needed - 1), &top],
        );
        if raise_bottom {
            text.push('\n');
            text.push_str(&fill(
                &tr("Bottom interface layers are raised from %1% to %2% as well."),
                &[&bottom, &needed],
            ));
        }
        text.push_str("\n\n");
        text.push_str(&tr(
            "Yes - Raise the interface layers\nNo  - Turn the interlock off",
        ));
        if self.ask(&tr("Warning"), text)? {
            self.set("support_interface_top_layers", &needed.to_string());
            if raise_bottom {
                self.set("support_interface_bottom_layers", &needed.to_string());
            }
        } else {
            self.set("support_interface_interlock", "0");
        }
        Ok(())
    }

    /// `ConfigManipulation::check_layer_height`, with the limits of
    /// `layer_height_limits_for_nozzles` (libslic3r/NozzleProcess.cpp).
    fn layer_height(&mut self) -> Asked {
        let key = self.edit.key;
        let first = key == "initial_layer_print_height";
        let Some(limits) = edge_engine::height_limits(&self.edit.settled, &self.edit.prints) else {
            return Ok(());
        };
        let (least, most) = (limits.least, limits.most);
        let height = self.number(key);
        let warning = tr("Warning");
        if least > EPSILON && height < EPSILON {
            let text = if first {
                tr("Initial layer height is too small. It will be set to the minimum (%g mm).")
            } else {
                tr("Layer height is too small. It will be set to the minimum (%g mm).")
            };
            self.tell(&warning, fill(&text, &[&short(least)]))?;
            self.set(key, &short(least));
            return Ok(());
        }
        let to = if most > EPSILON && height > most + EPSILON {
            most
        } else if least > EPSILON && height < least - EPSILON {
            least
        } else {
            return Ok(());
        };
        let outside = if let Some((size, filament)) = limits.rack {
            // The limit is the rack nozzle's, which the printer's settings
            // do not list.
            let nozzle = fill(
                &tr("the %g mm rack nozzle of filament %u"),
                &[&short(size), &filament],
            );
            let said = if first {
                tr(
                    "Initial layer height is outside what %s can print, this may cause printing quality issues.",
                )
            } else {
                tr(
                    "Layer height is outside what %s can print, this may cause printing quality issues.",
                )
            };
            fill(&said, &[&nozzle])
        } else if first {
            tr(
                "Initial layer height is outside the limits set in Printer Settings -> Extruder -> Layer height limits, this may cause printing quality issues.",
            )
        } else {
            tr(
                "Layer height is outside the limits set in Printer Settings -> Extruder -> Layer height limits, this may cause printing quality issues.",
            )
        };
        let offer = fill(
            &tr("Adjust it to the limit (%g mm) automatically?"),
            &[&short(to)],
        );
        if self.ask_with(
            &warning,
            format!("{outside}\n\n{offer}"),
            tr("Adjust"),
            tr("Ignore"),
        )? {
            self.set(key, &short(to));
        }
        Ok(())
    }

    /// The notice about a thin layer that is subdivided, where its height
    /// is within the printer's limits (Tab.cpp, after `check_layer_height`).
    fn subdivided_layer_height(&mut self) -> Asked {
        let height = self.number("layer_height");
        let within = |key: &str, limit: fn(f64, f64) -> f64, ok: fn(f64, f64) -> bool| {
            (self.edit.settled.texts(key).unwrap_or_default().iter())
                .filter_map(|text| text.trim().parse::<f64>().ok())
                .reduce(limit)
                .is_none_or(|limit| limit <= EPSILON || ok(height, limit))
        };
        let within = within("min_layer_height", f64::min, |height, least| {
            height >= least - EPSILON
        }) && within("max_layer_height", f64::max, |height, most| {
            height <= most + EPSILON
        });
        if self.edit.key == "layer_height"
            && self.edit.scope == Scope::Global
            && within
            && self.on("dithering_local_z_mode")
            && height <= 0.1 + EPSILON
        {
            self.tell(
                &tr("Configuration Conflict"),
                tr(
                    "Subdivide Mixing Layers is enabled. At a layer height of 0.1 mm or below, the subdivided layer height may fall outside the printer's supported range. This could affect print quality.",
                ),
            )?;
        }
        Ok(())
    }

    /// `ConfigManipulation::update_print_fff_config`, in its order.
    fn config_changed(&mut self) -> Asked {
        let warning = tr("Warning");
        let global = self.edit.scope == Scope::Global;

        if self.number("layer_height") < EPSILON {
            self.tell(&warning, tr("Too small layer height.\nReset to 0.2."))?;
            self.set("layer_height", "0.2");
        }
        for key in ["ironing_spacing", "support_ironing_spacing"] {
            // PrintConfig.hpp `IRONING_SPACING_MIN`.
            if self.number(key) < 0.05 {
                self.tell(&warning, tr("Too small ironing spacing.\nReset to 0.1."))?;
                self.set(key, "0.1");
            }
        }
        if self.number("initial_layer_print_height") < EPSILON {
            self.tell(
                &warning,
                tr(
                    "Zero initial layer height is invalid.\n\nThe first layer height will be reset to 0.2.",
                ),
            )?;
            self.set("initial_layer_print_height", "0.2");
        }
        for key in ["xy_hole_compensation", "xy_contour_compensation"] {
            if self.number(key).abs() > 2.0 {
                self.tell(
                    &warning,
                    tr(
                        "This setting is only used for model size tunning with small value in some cases.\nFor example, when model size has small error and hard to be assembled.\nFor large size tuning, please use model scale function.\n\nThe value will be reset to 0.",
                    ),
                )?;
                self.set(key, "0");
            }
        }
        // The auto circle compensation takes the place of the fixed ones.
        if self.on("enable_circle_compensation") {
            for key in ["xy_hole_compensation", "xy_contour_compensation"] {
                if self.number(key) != 0.0 {
                    self.set(key, "0");
                }
            }
        }
        if self.number("elefant_foot_compensation") > 1.0 {
            self.tell(
                &warning,
                tr(
                    "Too large elephant foot compensation is unreasonable.\nIf really have serious elephant foot effect, please check other settings.\nFor example, whether bed temperature is too high.\n\nThe value will be reset to 0.",
                ),
            )?;
            self.set("elefant_foot_compensation", "0");
        }

        self.vase()?;

        if self.on("alternate_extra_wall")
            && self.is("ensure_vertical_shell_thickness", "ensure_all")
        {
            let mut text = tr(
                "Alternate extra wall does't work well when ensure vertical shell thickness is set to All.",
            );
            let yes = if global {
                text.push_str("\n\n");
                text.push_str(&tr(
                    "Change these settings automatically?\nYes - Change ensure vertical shell thickness to Moderate and enable alternate extra wall\nNo  - Don't use alternate extra wall",
                ));
                self.ask(&warning, text)?
            } else {
                self.tell(&warning, text)?;
                true
            };
            if yes {
                self.set("ensure_vertical_shell_thickness", "ensure_moderate");
            } else {
                self.set("alternate_extra_wall", "0");
            }
        }

        // A cone wall is the second tower's.
        let bambu = self.config().text("printer_model").starts_with("Bambu Lab");
        if global
            && (bambu || self.is("wipe_tower_type", "type1"))
            && self.is("wipe_tower_wall_type", "cone")
        {
            let text = if bambu {
                tr(
                    "Bambu Lab printers do not support a cone prime tower wall.\nReset to Rectangle.",
                )
            } else {
                tr(
                    "The Type 1 wipe tower does not support a cone prime tower wall.\nReset to Rectangle.",
                )
            };
            self.tell(&warning, text)?;
            self.set("wipe_tower_wall_type", "rectangle");
        }

        // A style the support type has not, unless the preset stores it.
        if self.on("enable_support") {
            let tree = self.config().text("support_type").starts_with("tree");
            let style = self.config().text("support_style").to_owned();
            let suits = match style.as_str() {
                "grid" | "snug" => !tree,
                "tree_slim" | "tree_strong" | "tree_hybrid" | "organic" => tree,
                _ => true,
            };
            if !suits && self.edit.preset_style.as_deref() != Some(style.as_str()) {
                self.set("support_style", "default");
            }
        }
        for key in [
            "support_filament",
            "support_interface_filament",
            "brim_filament_id",
            "obj_override_filament",
        ] {
            if self.whole(key) > self.edit.filaments as i64 {
                self.set(key, "0");
            }
        }

        let height = self.number("layer_height");
        let start = self.config().text("seam_slope_start_height");
        let start = if start.ends_with('%') {
            self.number("seam_slope_start_height") * height / 100.0
        } else {
            self.number("seam_slope_start_height")
        };
        if !self.is("seam_slope_type", "none") && start >= height {
            self.tell(
                &warning,
                tr("seam_slope_start_height need to be smaller than layer_height.\nReset to 0."),
            )?;
            self.set("seam_slope_start_height", "0");
        }
        let skin = self.number("skin_infill_depth");
        if self.number("infill_lock_depth") > skin {
            self.tell(
                &warning,
                tr("Lock depth should smaller than skin depth.\nReset to 50% of skin depth."),
            )?;
            self.set("infill_lock_depth", &short(skin / 2.0));
        }

        let width = |key: &str| {
            let text = self.config().text(key);
            (self.number(key), text.ends_with('%'))
        };
        if self.on("offset_layers")
            && ((self.number("initial_layer_print_height") - height).abs() > EPSILON
                || width("top_surface_line_width") != width("outer_wall_line_width")
                || self.on("spiral_mode"))
        {
            let text = format!(
                "{}\n\n{}",
                tr(
                    "Offset layers is experimental and requires: first layer height equal to layer height, top surface line width equal to outer wall line width, and spiral mode off."
                ),
                tr(
                    "Change these settings automatically?\nYes - Adjust the settings and enable offset layers\nNo  - Keep the settings and disable offset layers"
                )
            );
            if self.ask(&warning, text)? {
                let height = self.config().text("layer_height").to_owned();
                self.set("initial_layer_print_height", &height);
                let wall = self.config().text("outer_wall_line_width").to_owned();
                self.set("top_surface_line_width", &wall);
                self.set("spiral_mode", "0");
            } else {
                self.set("offset_layers", "0");
            }
        }

        if !self.is("fuzzy_skin_mode", "displacement") && !self.is("wall_generator", "arachne") {
            let text = format!(
                "{}\n\n{}",
                tr(
                    "Both [Extrusion] and [Combined] modes of Fuzzy Skin require the Arachne Wall Generator to be enabled."
                ),
                tr(
                    "Change these settings automatically?\nYes - Enable Arachne Wall Generator\nNo  - Disable Arachne Wall Generator and set [Displacement] mode of the Fuzzy Skin"
                )
            );
            if self.ask(&warning, text)? {
                self.set("wall_generator", "arachne");
            } else {
                self.set("fuzzy_skin_mode", "displacement");
            }
        }

        // What `toggle_print_fff_options` changes while it toggles.
        if self.number("max_volumetric_extrusion_rate_slope") > 0.0 {
            self.set("enable_arc_fitting", "0");
        }
        let segment = "max_volumetric_extrusion_rate_slope_segment_length";
        if self.number(segment) < 0.5 {
            self.set(segment, "1");
        }
        if self.number("sparse_infill_density") > 0.0
            && !self
                .config()
                .among("sparse_infill_pattern", &MULTILINE_INFILL)
        {
            self.set("fill_multiline", "1");
        }
        if self.on("overhang_reverse_internal_only")
            && self.number("overhang_reverse_threshold") != 0.0
        {
            self.set("overhang_reverse_threshold", "0%");
        }
        Ok(())
    }

    /// Vase mode and the settings that do not suit a vase
    /// (`show_spiral_mode_settings_dialog`).
    fn vase(&mut self) -> Asked {
        if !self.on("spiral_mode") || vase_misfits(&self.edit.settled).is_empty() {
            return Ok(());
        }
        let mut text = vase_words(&self.edit.settled);
        let warning = tr("Warning");
        let yes = if self.edit.scope == Scope::Global {
            text.push_str("\n\n");
            text.push_str(&tr(
                "Change these settings automatically?\nYes - Change these settings and enable spiral mode automatically\nNo  - Give up using spiral mode this time",
            ));
            self.ask(&warning, text)?
        } else {
            self.tell(&warning, text)?;
            true
        };
        if yes {
            for (key, value) in VASE {
                self.set(key, value);
            }
        } else {
            self.set("spiral_mode", "0");
        }
        Ok(())
    }
}

/// What a vase has, each as Yes sets it
/// (`show_spiral_mode_settings_dialog`).
const VASE: [(&str, &str); 14] = [
    ("wall_loops", "1"),
    ("top_shell_layers", "0"),
    ("sparse_infill_density", "0%"),
    ("enable_support", "0"),
    ("enforce_support_layers", "0"),
    ("detect_thin_wall", "0"),
    ("fine_detail", "off"),
    ("overhang_reverse", "0"),
    ("stabilizer_supports", "off"),
    ("support_fins", "off"),
    ("support_fin_walls", "off"),
    ("brim_fins", "off"),
    ("wall_direction", "auto"),
    ("timelapse_type", "0"),
];

/// What of [`VASE`] these settings have otherwise, as a vase has it.
pub(super) fn vase_misfits(settled: &Settings) -> Vec<(&'static str, &'static str)> {
    let config = Config(settled);
    let suits = |(key, value): &(&str, &str)| match value.trim_end_matches('%').parse::<f64>() {
        Ok(number) => config.number(key) == number && (number != 0.0 || !config.on(key)),
        Err(_) => config.is(key, value),
    };
    (VASE.into_iter()).filter(|pair| !suits(pair)).collect()
}

/// What a vase needs, in the words of the dialog.
pub(super) fn vase_words(settled: &Settings) -> String {
    let mut text = tr(
        "Spiral mode only works when wall loops is 1, support is disabled, top shell layers is 0, sparse infill density is 0 and timelapse type is traditional.",
    );
    text.push(' ');
    text.push_str(&tr("Side stabilizers and support fins must be off too."));
    if Config(settled).is("printer_structure", "i3") {
        text.push_str(&tr(
            " But machines with I3 structure will not generate timelapse videos.",
        ));
    }
    text
}

/// The answers a call brings: `answers`, "yes" or "no" for each question
/// so far.
pub(super) fn answers(args: &serde_json::Value) -> Result<Vec<bool>, String> {
    let Some(given) = args.get("answers").and_then(serde_json::Value::as_array) else {
        return Ok(Vec::new());
    };
    (given.iter())
        .map(|answer| match answer.as_str() {
            Some("yes") => Ok(true),
            Some("no") => Ok(false),
            _ => Err(format!("{answer} is not an answer: yes or no")),
        })
        .collect()
}

#[cfg(test)]
mod tests;
