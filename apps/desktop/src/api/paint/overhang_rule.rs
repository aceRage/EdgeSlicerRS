//! "Threshold Angle", "Threshold Overlap" and "Simulate Auto Supports" of
//! "Support Painting": which faces automatic supports would hold up, as the
//! one angle a level slope needs for it (Support/SupportOverhangHighlight.cpp,
//! GLGizmoFdmSupports.cpp `current_rule`, `highlight_rule_description`).
//!
//! The generators go by the layers, not by an angle: they hold up what
//! sticks out past the layer below by more than an offset, which depends on
//! the kind of support, the layer height and the outer wall's width. The
//! rule turns that offset into the angle.

use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_engine::ModelObject;
use serde_json::{Value, json};

use super::super::{
    Session, i18n,
    settings::items::{global, laid_over},
    whole,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The threshold angle, a degree more, so that it is held up too.
    Angle,
    /// Normal supports with the angle at 0: how much of the outer wall must
    /// rest on the layer below.
    Overlap,
    /// Tree supports with the angle at 0: 30°, whatever the overlap.
    Tree,
}

/// `SupportOverhangRule`.
#[derive(Clone, Debug)]
struct Rule {
    enabled: bool,
    auto: bool,
    tree: bool,
    source: Source,
    threshold_angle: f64,
    /// The angle the generator goes by; nothing for [`Source::Overlap`].
    angle: f64,
    /// The overlap in mm and in percent of the outer wall.
    overlap: f64,
    outer_wall: f64,
    layer_height: f64,
}

/// The width of the outer wall's line, on the nozzle its filament prints
/// from.
fn outer_wall(settings: &Settings, filaments: usize) -> Result<f64, ConfigError> {
    let nozzles: Vec<f64> = (settings.floats("nozzle_diameter")?.unwrap_or_default())
        .into_iter()
        .flatten()
        .collect();
    let number = |key: &str| -> Result<usize, ConfigError> {
        Ok((settings.integer(key)?)
            .and_then(|filament| usize::try_from(filament).ok())
            .unwrap_or(0))
    };
    let wall = match number("outer_wall_filament")? {
        0 => number("wall_filament")?,
        outer => outer,
    };
    let filament = if (1..=filaments.max(1)).contains(&wall) {
        wall - 1
    } else {
        0
    };
    // More filaments than nozzles: the one the grouping has it on.
    let grouped = (settings.texts("filament_map"))
        .filter(|_| nozzles.len() > 1 && filaments > nozzles.len())
        .and_then(|map| {
            map.get(filament)?
                .trim()
                .parse::<usize>()
                .ok()?
                .checked_sub(1)
        });
    let nozzle = (nozzles.get(grouped.unwrap_or(filament)))
        .or(nozzles.first())
        .copied()
        .unwrap_or(0.4);
    let set = |key: &str| -> Result<Option<f64>, ConfigError> {
        Ok((settings.float_or_percent(key)?)
            .map(|width| width.resolve(nozzle))
            .filter(|width| *width > 0.0))
    };
    Ok(match set("outer_wall_line_width")? {
        Some(width) => width,
        None => set("line_width")?.unwrap_or(edge_extrusion::Flow::auto_width(nozzle)),
    })
}

impl Rule {
    fn of(settings: &Settings, filaments: usize) -> Result<Rule, ConfigError> {
        let kind = settings.text("support_type").unwrap_or("normal(auto)");
        let enabled = settings.flag("enable_support")?.unwrap_or(false);
        let tree = kind.starts_with("tree");
        let outer_wall = outer_wall(settings, filaments)?;
        let threshold_angle = settings.float("support_threshold_angle")?.unwrap_or(30.0);
        let (source, angle) = if threshold_angle > 0.0 {
            (Source::Angle, (threshold_angle + 1.0).min(89.0))
        } else if tree {
            (Source::Tree, 30.0)
        } else {
            (Source::Overlap, 0.0)
        };
        Ok(Rule {
            enabled,
            auto: enabled && kind.ends_with("(auto)"),
            tree,
            source,
            threshold_angle,
            angle,
            overlap: (settings.float_or_percent("support_threshold_overlap")?)
                .unwrap_or(FloatOrPercent::Percent(50.0))
                .resolve(outer_wall),
            outer_wall,
            layer_height: settings.float("layer_height")?.unwrap_or(0.2),
        })
    }

    /// How far a layer may stick out past one of `height` below it.
    fn offset(&self, height: f64) -> f64 {
        match self.source {
            Source::Overlap => self.outer_wall - self.overlap,
            Source::Angle | Source::Tree => height / self.angle.to_radians().tan(),
        }
    }

    /// Normal supports leave what is narrower than this unsupported.
    fn least_band(&self) -> f64 {
        if self.tree {
            0.0
        } else {
            0.2 * self.outer_wall
        }
    }

    /// A face flatter than this is held up, in degrees from level.
    fn effective(&self, height: f64) -> f64 {
        if height <= 0.0 {
            return self.angle;
        }
        let step = self.offset(height).max(self.least_band());
        if step <= 0.0 {
            return 90.0;
        }
        (height / step).atan().to_degrees()
    }

    fn described(&self, object: &ModelObject) -> String {
        let height = self.layer_height;
        let degrees = |angle: f64| format!("{angle:.1}");
        let kind = if self.tree {
            i18n::tr("Tree supports")
        } else {
            i18n::tr("Normal supports")
        };
        let past = figures(self.offset(height));
        let mut lines = vec![i18n::fill(
            &i18n::tr("Automatic supports hold up faces flatter than %1%° at %2% mm layers."),
            &[&degrees(self.effective(height)), &figures(height)],
        )];
        lines.push(match self.source {
            Source::Angle => i18n::fill(
                &i18n::tr(
                    "%1%, threshold angle %2%° (inclusive): each layer may stick out %3% mm past the layer below.",
                ),
                &[&kind, &figures(self.threshold_angle), &past],
            ),
            Source::Overlap => i18n::fill(
                &i18n::tr(
                    "%1%, threshold overlap %2% mm of a %3% mm outer wall: each layer may stick out %4% mm past the layer below, so the angle changes with the layer height.",
                ),
                &[
                    &kind,
                    &figures(self.overlap),
                    &figures(self.outer_wall),
                    &past,
                ],
            ),
            Source::Tree => i18n::fill(
                &i18n::tr(
                    "%1%, threshold angle 0: tree supports use 30°; the threshold overlap does not apply.",
                ),
                &[&kind],
            ),
        });
        if height > 0.0 && self.least_band() > self.offset(height) {
            lines.push(i18n::fill(
                &i18n::tr(
                    "Normal supports skip overhangs narrower than %1% mm, so a steeper threshold has no effect here.",
                ),
                &[&figures(self.least_band())],
            ));
        }
        // One angle shows the object's layer height; with others the answer
        // changes from layer to layer.
        let ranges = object.layer_ranges();
        let others = (object
            .layer_height_profile()
            .unwrap_or_default()
            .into_iter())
        .skip(1)
        .step_by(2)
        .chain(ranges.iter().filter_map(|range| {
            (range.settings.iter())
                .find(|(key, _)| key == "layer_height")
                .and_then(|(_, value)| value.trim().parse().ok())
                .filter(|height| *height > 0.0)
        }));
        let (low, high) = others.fold((height, height), |(low, high), other: f64| {
            (low.min(other), high.max(other))
        });
        let (from, to) = (self.effective(low), self.effective(high));
        if high - low > 1e-6 && (to - from).abs() > 0.05 {
            lines.push(i18n::fill(
                &i18n::tr(
                    "Variable layer height %1%-%2% mm: %3%°-%4%°. The highlight uses %5% mm.",
                ),
                &[
                    &figures(low),
                    &figures(high),
                    &degrees(from.min(to)),
                    &degrees(from.max(to)),
                    &figures(height),
                ],
            ));
        }
        if !self.enabled {
            lines.push(i18n::tr(
                "Supports are off for this object: this shows what automatic supports would hold up.",
            ));
        } else if !self.auto {
            lines.push(i18n::tr(
                "The support type is manual: only painted areas get support. This shows what automatic supports would hold up.",
            ));
        }
        lines.push(i18n::tr(
            "Not shown by a face angle: bridges, sharp tails, overhangs dropped for being small, supports from the build plate only and convex corners.",
        ));
        lines.join("\n")
    }
}

/// A number to three figures, with no zeros after them (`%.3g`).
fn figures(value: f64) -> String {
    if value == 0.0 || !value.is_finite() {
        return "0".into();
    }
    let whole = value.abs().log10().floor() as i32 + 1;
    let decimals = usize::try_from(3 - whole).unwrap_or(0);
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// The settings an object is held up by: the process, with the object's own
/// over it.
fn settings_of(object: &ModelObject, global: &Settings) -> Settings {
    let mut settings = global.clone();
    // An object's own filament lays all its walls, unless it says who does
    // (PrintObject.cpp `apply_to_print_region_config`).
    if let Some(filament) = object.filament().filter(|filament| *filament > 0) {
        settings.insert(
            "wall_filament",
            edge_config::Value::One(filament.to_string()),
        );
        settings.insert("outer_wall_filament", edge_config::Value::One("0".into()));
    }
    let own: Vec<(String, String)> = (object.settings().iter())
        .filter(|(key, value)| key != "wall_filament" || value.trim() != "0")
        .cloned()
        .collect();
    laid_over(&settings, &own)
}

/// The angle, in degrees from level, an object's tree supports go by, with
/// the angle and overlap `given` in place of its settings'; none where it
/// has normal ones.
pub(super) fn tree_angle(
    object: &ModelObject,
    global: &Settings,
    filaments: usize,
    given: Option<(f64, f64)>,
) -> Result<Option<f64>, String> {
    let mut settings = settings_of(object, global);
    if let Some((angle, _)) = given {
        let angle = edge_config::Value::One(angle.to_string());
        settings.insert("support_threshold_angle", angle);
    }
    let rule = Rule::of(&settings, filaments).map_err(|error| error.to_string())?;
    Ok(rule.tree.then_some(rule.angle))
}

impl Session {
    /// What automatic supports would hold up of an object: `overhang_rule
    /// { project, object, angle, overlap }`. With `angle` (degrees) and
    /// `overlap` (percent) given, by those; without, by the settings in
    /// force for the object ("Simulate Auto Supports"). Answers the
    /// `angle` and `overlap` gone by, the angle from level a face is held
    /// up under (`effective`), whether the overlap counts (`by_overlap`),
    /// and in words where they are from (`source`) and what they do
    /// (`rule`).
    /// `overhang_angles`: the angle a face must be flatter than to be held
    /// up, by each object's settings, for the highlight of "Show Overhang"
    /// (3DScene.cpp `get_support_normal_z`).
    pub(super) fn overhang_angles(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (global, filaments) = global(self, stage.id)?;
        let objects = (stage.file.iter())
            .flat_map(|file| file.model.objects())
            .map(|object| {
                let rule = Rule::of(&settings_of(object, &global), filaments)
                    .map_err(|error| error.to_string())?;
                let angle = rule.effective(rule.layer_height).clamp(0.0, 89.0);
                Ok(json!({ "object": object.id(), "angle": angle }))
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(json!({ "objects": objects }))
    }

    pub(super) fn overhang_rule(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let id = whole(args, "object")?;
        let file = stage.file.as_ref().ok_or("the project has no objects")?;
        let object = (file.model.objects().iter())
            .find(|object| object.id() == id)
            .ok_or_else(|| format!("there is no object {id}"))?;
        let own = object.settings();
        let (global, filaments) = global(self, stage.id)?;
        let mut settings = settings_of(object, &global);
        let given = |key: &str| args.get(key).and_then(Value::as_f64);
        let sets = |key: &str| own.iter().any(|(own, _)| own == key);
        let source = match (given("angle"), given("overlap")) {
            (Some(angle), Some(overlap)) => {
                let angle = angle.round().clamp(0.0, 90.0);
                let overlap = overlap.round().clamp(0.0, 100.0);
                settings.insert(
                    "support_threshold_angle",
                    edge_config::Value::One(angle.to_string()),
                );
                settings.insert(
                    "support_threshold_overlap",
                    edge_config::Value::One(format!("{overlap}%")),
                );
                i18n::tr("Preview values, not saved to the settings")
            }
            _ => match (
                sets("support_threshold_angle"),
                sets("support_threshold_overlap"),
            ) {
                (true, true) => i18n::tr("From this object's settings"),
                (true, false) => {
                    i18n::tr("Angle from this object's settings, overlap from the process")
                }
                (false, true) => {
                    i18n::tr("Angle from the process, overlap from this object's settings")
                }
                (false, false) => i18n::tr("From the process settings"),
            },
        };
        let rule = Rule::of(&settings, filaments).map_err(|error| error.to_string())?;
        let overlap = match settings.float_or_percent("support_threshold_overlap") {
            Ok(Some(FloatOrPercent::Percent(share))) => share,
            _ if rule.outer_wall > 0.0 => 100.0 * rule.overlap / rule.outer_wall,
            _ => 50.0,
        };
        Ok(json!({
            "angle": rule.threshold_angle,
            "overlap": overlap,
            "effective": rule.effective(rule.layer_height).clamp(0.0, 90.0),
            "by_overlap": rule.source == Source::Overlap,
            "source": source,
            "rule": rule.described(object),
        }))
    }
}
