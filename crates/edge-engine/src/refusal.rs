//! What the reference refuses to slice for its numbers alone: a setting past
//! its limits (PrintConfig.cpp `validate`), a part taller than the printer
//! and a line too thin or too wide for its layer and its nozzle (Print.cpp
//! `Print::validate`). Each would be a file that looks like any other and
//! prints badly, or runs the toolhead into something.

use edge_config::{OutOfRange, Settings, Value, range_of};
use edge_extrusion::{Feature, FeatureLines};

use crate::Failure;
use crate::regions::{Scope, scope};

/// A line may be so many times as wide as its nozzle and no wider
/// (libslic3r.h `MAX_LINE_WIDTH_MULTIPLIER`, and for the features
/// `MAX_FEATURE_WIDTH_TO_NOZZLE_RATIO`).
const WIDEST: f64 = 5.0;
const WIDEST_FEATURE: f64 = 2.0;
/// libslic3r.h `EPSILON`.
const EPSILON: f64 = 1e-4;

/// The kinds of G-code a printer may be given (PrintConfig.cpp
/// `gcode_flavor`, its `enum_values`). The reference knows eight more by
/// name (`smoothie`, `teacup`, `makerware`...) and offers none of them.
const FLAVORS: [&str; 5] = ["marlin", "klipper", "reprapfirmware", "repetier", "marlin2"];

/// Why a plate is not sliced, in the reference's words where it has some.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// Values their settings may not have, each with what sets it where that
    /// is not the plate, its filaments or its printer.
    Values(Vec<(Option<String>, OutOfRange)>),
    /// A kind of G-code (`gcode_flavor`) neither program writes.
    Flavor(String),
    /// The flow ratio of a filament, from 1, that would lay nothing.
    FlowRatio(usize),
    /// The filament, from 1, that a printer whose tools print on any of its
    /// heads has no tool for, and how many tools it has.
    NoTool { filament: usize, tools: usize },
    /// Heads of several nozzle sizes on such a printer.
    ToolsOnUnlikeHeads,
    /// A prime tower where the filament is counted through, not from move
    /// to move.
    AbsoluteTower,
    /// The count of filament is not started again at each layer as it has
    /// to be, or is where it must not be.
    Reset { key: &'static str, why: BadReset },
    /// An object the printer is not high enough for, by name.
    TooHigh { name: String, why: TooHigh },
    Line {
        /// The setting, and what the reference calls it.
        key: &'static str,
        label: &'static str,
        /// How wide it is, in mm, for lines of layers `height` thick from a
        /// `nozzle` so wide.
        width: f64,
        height: f64,
        nozzle: f64,
        /// The filament that prints it, from 1.
        filament: usize,
        why: BadLine,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TooHigh {
    /// It fits, but not made larger by what its plastic shrinks.
    Stretched,
    Object,
    /// Its last layer alone ends above.
    LastLayer,
}

/// What is wrong with the `G92 E0` of the layers' own G-code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadReset {
    /// Not in capitals, which the firmware does not take.
    Case,
    Missing,
    /// There at all, where the filament is counted through.
    Counted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadLine {
    /// No wider than its layer is thick.
    Thin,
    /// Over [`WIDEST`] nozzles, and over [`WIDEST_FEATURE`].
    Wide,
    WideForNozzle,
    /// That, of supports any nozzle prints, the coarser ones too.
    WideForOne,
}

impl Refusal {
    /// It in the words `tr` has for each of the reference's, settings named
    /// as `label` has them, where it knows them.
    pub fn said_in(
        &self,
        tr: &dyn Fn(&str) -> String,
        label: &dyn Fn(&str) -> Option<String>,
    ) -> String {
        let named = |key: &str| match label(key) {
            Some(label) => format!("{label} ({key})"),
            None => key.to_owned(),
        };
        let filled = |text: &str, with: &[&str]| crate::warnings::fill(&tr(text), with);
        match self {
            Self::Values(values) => (values.iter())
                .map(|(whose, out)| {
                    let whose =
                        (whose.as_ref()).map_or(String::new(), |whose| format!("{whose}, "));
                    format!(
                        "{whose}{}: {}{}{}",
                        named(&out.key),
                        out.value,
                        tr(" not in range "),
                        out.range
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
            // The command line's words, and what it may be.
            Self::Flavor(flavor) => format!(
                "{}: {}{flavor} ({})",
                named("gcode_flavor"),
                tr("invalid value "),
                FLAVORS.join(", ")
            ),
            Self::FlowRatio(filament) => filled(
                "The flow ratio of filament %1% must be greater than 0.",
                &[&filament.to_string()],
            ),
            Self::NoTool { filament, tools } => filled(
                "Filament %1% has no tool on this printer: its profile has %2% tools (T0 to T%3%). \
                 Print with at most %2% filaments.",
                &[filament, tools, &(tools - 1)]
                    .map(ToString::to_string)
                    .each_ref()
                    .map(String::as_str),
            ),
            Self::ToolsOnUnlikeHeads => tr(
                "Tools T4 and up can print on any head, so this printer profile needs the same nozzle size on every head. \
                 Set all heads to one size, or use the printer profile without multiACE.",
            ),
            Self::AbsoluteTower => tr(
                "The Wipe Tower is currently only supported with the relative extruder addressing (use_relative_e_distances=1).",
            ),
            Self::Reset { key, why } => tr(match (why, *key == "layer_change_gcode") {
                (BadReset::Missing, _) => {
                    "Relative extruder addressing requires resetting the extruder position at each layer to prevent loss of floating point accuracy. Add \"G92 E0\" to layer_gcode."
                }
                (BadReset::Case, false) => {
                    "\"G92 E0\" was found in before_layer_change_gcode, but the G or E are not uppercase. Please change them to the exact uppercase \"G92 E0\"."
                }
                (BadReset::Case, true) => {
                    "\"G92 E0\" was found in layer_change_gcode, but the G or E are not uppercase. Please change them to the exact uppercase \"G92 E0\"."
                }
                (BadReset::Counted, false) => {
                    "\"G92 E0\" was found in before_layer_change_gcode, which is incompatible with absolute extruder addressing."
                }
                (BadReset::Counted, true) => {
                    "\"G92 E0\" was found in layer_change_gcode, which is incompatible with absolute extruder addressing."
                }
            }),
            Self::TooHigh { name, why } => match why {
                TooHigh::Stretched => filled(
                    "While the object %1% itself fits the build volume, it exceeds the maximum build volume height because of material shrinkage compensation.",
                    &[name],
                ),
                TooHigh::Object => filled(
                    "The object %1% exceeds the maximum build volume height.",
                    &[name],
                ),
                TooHigh::LastLayer => format!(
                    "{} {}",
                    filled(
                        "While the object %1% itself fits the build volume, its last layer exceeds the maximum build volume height.",
                        &[name],
                    ),
                    tr(
                        "You might want to reduce the size of your model or change current print settings and retry."
                    )
                ),
            },
            Self::Line {
                key,
                label,
                width,
                height,
                nozzle,
                filament,
                why,
            } => {
                let plain = |value: f64| format!("{}", (value * 1000.0).round() / 1000.0);
                match why {
                    BadLine::Thin => format!(
                        "{}: {} ({key}), {} mm <= {} mm",
                        tr("Too small line width"),
                        tr(label),
                        plain(*width),
                        plain(*height),
                    ),
                    BadLine::Wide => format!(
                        "{}: {} ({key}), {} mm > {WIDEST} x {} mm",
                        tr("Too large line width"),
                        tr(label),
                        plain(*width),
                        plain(*nozzle),
                    ),
                    BadLine::WideForOne => filled(
                        "Support line width %1% mm is too wide for the %2% mm nozzle of filament %3%. Support and support interface on \"Default\" print with whichever nozzle is active, this one included. Choose the filaments under Support filament (Support/raft base, Support/raft interface), or use a process for the %2% mm nozzle on Plate.",
                        &[&plain(*width), &plain(*nozzle), &filament.to_string()],
                    ),
                    BadLine::WideForNozzle => filled(
                        "Line width of %1% (%2% mm) is more than %3% x the diameter of the nozzle that prints it (filament %4%, nozzle %5% mm). Reduce the line width, or print this feature with a coarser nozzle.",
                        &[
                            &tr(label),
                            &format!("{width:.3}"),
                            &format!("{WIDEST_FEATURE:.1}"),
                            &filament.to_string(),
                            &format!("{nozzle:.2}"),
                        ],
                    ),
                }
            }
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said_in(&|text| text.to_owned(), &|_| None))
    }
}

impl std::error::Error for Refusal {}

/// Refuses a printer whose kind of G-code is none that is written: a file
/// in another's would look like any other. The reference's command line
/// refuses those it knows and does not offer (PrintConfig.cpp `validate`,
/// "--gcode-flavor"), and takes a name it does not know for the default,
/// `marlin`, without a word; its window slices with either.
pub(crate) fn check_flavor(settings: &Settings) -> Result<(), Failure> {
    match settings.text("gcode_flavor").map(str::trim) {
        Some(flavor) if !FLAVORS.contains(&flavor) => {
            Err(Refusal::Flavor(flavor.to_owned()).into())
        }
        _ => Ok(()),
    }
}

/// Refuses a job with a value its setting may not have, of the plate, its
/// filaments and its printer, or of an object, a part, a modifier or a
/// height range. The reference's command line looks at the first alone and
/// slices with an object's -5 mm/s, though what it is plainly for holds for
/// both; its window lets nobody type one in either.
///
/// `layer_height` and `first_layer_height` are those the slice goes by.
pub(crate) fn check_values(
    settings: &Settings,
    own: &[crate::OwnObject],
    layer_height: f64,
    first_layer_height: f64,
) -> Result<(), Failure> {
    let mut found: Vec<(Option<String>, OutOfRange)> = (settings.out_of_range().into_iter())
        // What the slice does not go by.
        .filter(|out| !matches!(&*out.key, "layer_height" | "initial_layer_print_height"))
        .map(|out| (None, out))
        .collect();
    for (key, height) in [
        ("layer_height", layer_height),
        ("initial_layer_print_height", first_layer_height),
    ] {
        if let Some(range) = range_of(key).filter(|range| !range.holds(height)) {
            let out = OutOfRange {
                key: key.to_owned(),
                value: format!("{height}"),
                range,
            };
            found.push((None, out));
        }
    }
    for object in own {
        let mut look = |whose: String, set: &[(String, String)], of: fn(&str) -> bool| {
            found.extend(
                (set.iter())
                    .filter(|(key, _)| of(key))
                    .filter_map(|(key, value)| {
                        edge_config::out_of_range(key, &Value::One(value.clone()))
                    })
                    .map(|out| (Some(whose.clone()), out)),
            );
        };
        let name = &object.name;
        look(format!("object \"{name}\""), &object.settings, |key| {
            scope(key) != Scope::Plate
        });
        for volume in &object.volumes {
            let whose = format!("\"{}\" of object \"{name}\"", volume.name);
            look(whose, &volume.settings, |key| scope(key) == Scope::Region);
        }
        for range in &object.ranges {
            let height = |z: f64| (z * 1000.0).round() / 1000.0;
            let (low, high) = (height(range.min_z), height(range.max_z));
            let whose = format!("height range {low}-{high} mm of object \"{name}\"");
            look(whose, &range.settings, |key| {
                key == "layer_height" || scope(key) == Scope::Region
            });
        }
    }
    match found.is_empty() {
        true => Ok(()),
        false => Err(Refusal::Values(found).into()),
    }
}

/// Refuses a plate with a filament among `used` (from 1) that would lay
/// nothing, by the project's number of it.
pub(crate) fn check_flow_ratios(
    settings: &Settings,
    used: impl IntoIterator<Item = usize>,
    names: crate::Names<'_>,
) -> Result<(), Failure> {
    let ratios = settings.floats("filament_flow_ratio")?.unwrap_or_default();
    let nothing = |filament: &usize| {
        let ratio = filament.checked_sub(1).and_then(|at| ratios.get(at));
        ratio.is_some_and(|ratio| ratio.is_some_and(|ratio| ratio <= 0.0))
    };
    match used.into_iter().find(nothing) {
        Some(filament) => Err(Refusal::FlowRatio(names.of(filament)).into()),
        None => Ok(()),
    }
}

/// How many tools a printer has whose tools print on any of its heads; none
/// where each head is one tool (PrintConfig.cpp `virtual_tool_count`).
fn tools_on_any_head(settings: &Settings) -> Result<Option<usize>, Failure> {
    let count = |key: &str| {
        settings.unnoted(key).map_or(0, |value| match value {
            Value::One(_) => 1,
            Value::Many(all) => all.len(),
        })
    };
    let (heads, tools) = (count("nozzle_diameter"), count("physical_extruder_map"));
    if heads < 2 || tools <= heads || settings.flag("single_extruder_multi_material")? == Some(true)
    {
        return Ok(None);
    }
    Ok(Some(tools))
}

/// Refuses a filament among `used` (from 1) that such a printer has no tool
/// for, and heads of several sizes on it: it picks the head itself, and the
/// lines are made for one size.
pub(crate) fn check_tools(
    settings: &Settings,
    used: impl IntoIterator<Item = usize>,
    names: crate::Names<'_>,
) -> Result<(), Failure> {
    let Some(tools) = tools_on_any_head(settings)? else {
        return Ok(());
    };
    if let Some(filament) = used.into_iter().find(|filament| *filament > tools) {
        let filament = names.of(filament);
        return Err(Refusal::NoTool { filament, tools }.into());
    }
    let sizes = settings.floats("nozzle_diameter")?.unwrap_or_default();
    let mut sizes = sizes.into_iter().flatten();
    let first = sizes.next().unwrap_or(0.0);
    match sizes.any(|size| (size - first).abs() > EPSILON) {
        true => Err(Refusal::ToolsOnUnlikeHeads.into()),
        false => Ok(()),
    }
}

/// Whether a line of G-code sets the count of filament to nothing, and
/// whether in the capitals firmware takes (Print.cpp `regex_g92e0`,
/// `regex_g92e0_correct`).
fn resets(line: &str) -> Option<bool> {
    let blank = |c: char| c == ' ' || c == '\t';
    let line = line.trim_end_matches('\r').trim_start_matches(blank);
    let g = line.chars().next().filter(|c| "gG".contains(*c))?;
    let rest = line[1..].strip_prefix("92")?.trim_start_matches(blank);
    let e = rest.chars().next().filter(|c| "eE".contains(*c))?;
    let rest = &rest[1..];
    let zeros = |text: &str| text.len() - text.trim_start_matches('0').len();
    let end = match rest.strip_prefix('0') {
        Some(after) => match after.strip_prefix('.') {
            Some(more) => 2 + zeros(more),
            None => 1,
        },
        None => match rest.strip_prefix('.').map(zeros) {
            Some(more) if more > 0 => 1 + more,
            _ => return None,
        },
    };
    let after = rest[end..].trim_start_matches(blank);
    (after.is_empty() || after.starts_with(';')).then_some(g == 'G' && e == 'E')
}

/// Refuses a prime tower with the filament counted through, and layers that
/// do not start its count again as the firmware needs (Print.cpp l.4235,
/// l.4728).
pub(crate) fn check_extrusion_reset(
    settings: &Settings,
    tower: bool,
    bambu: bool,
) -> Result<(), Failure> {
    let Some(relative) = settings.flag("use_relative_e_distances")? else {
        return Ok(());
    };
    if tower && !relative {
        return Err(Refusal::AbsoluteTower.into());
    }
    // Some shipped printers keep these as a list of one.
    let one = |key: &str| settings.texts(key)?.first().map(String::as_str);
    let found = ["before_layer_change_gcode", "layer_change_gcode"].map(|key| {
        let text = one(key).unwrap_or_default();
        let all: Vec<bool> = text.lines().filter_map(resets).collect();
        (key, !all.is_empty(), all.contains(&true))
    });
    let refused = |key, why| Err(Refusal::Reset { key, why }.into());
    if !relative {
        return match found.iter().find(|(_, any, _)| *any) {
            Some((key, ..)) => refused(key, BadReset::Counted),
            None => Ok(()),
        };
    }
    if let Some((key, ..)) = found.iter().find(|(_, any, right)| *any && !right) {
        return refused(key, BadReset::Case);
    }
    let needs = matches!(one("gcode_flavor"), Some("marlin" | "marlin2"));
    // Without a printer there is none whose firmware needs it: a model is
    // sliced by the reference's defaults, which leave the reset out.
    let printer = ["printer_settings_id", "printer_model"]
        .iter()
        .any(|key| one(key).is_some_and(|name| !name.trim().is_empty()));
    if needs && printer && !bambu && !found.iter().any(|(.., right)| *right) {
        return refused("before_layer_change_gcode", BadReset::Missing);
    }
    Ok(())
}

/// Refuses an object whose last layer ends above `limit`, the height the
/// printer prints to: `layers` are the bottom and top of each of its layers,
/// made larger by what its plastic shrinks, over a raft `lift` high, and
/// `bare` how high it stands there as it is, where it is made larger.
pub(crate) fn check_height(
    name: &str,
    layers: &[(f64, f64)],
    lift: f64,
    bare: Option<f64>,
    limit: f64,
) -> Result<(), Refusal> {
    let over = |z: f64| z > limit + EPSILON;
    let Some((_, top)) = layers.last().filter(|(_, top)| over(lift + top)) else {
        return Ok(());
    };
    let before = layers.len().checked_sub(2).map_or(0.0, |at| layers[at].1);
    let why = match bare {
        Some(bare) if !over(bare) => TooHigh::Stretched,
        _ if over(lift + 0.5 * (before + top)) => TooHigh::Object,
        _ => TooHigh::LastLayer,
    };
    let name = name.to_owned();
    Err(Refusal::TooHigh { name, why })
}

/// One width: 0 is worked out from the nozzle and always right. With
/// `feature` it is that of one feature, printed by one nozzle.
fn line_fault(width: f64, nozzle: f64, height: f64, feature: bool) -> Option<BadLine> {
    if width == 0.0 {
        None
    } else if width <= height {
        Some(BadLine::Thin)
    } else if width > nozzle * WIDEST {
        Some(BadLine::Wide)
    } else if feature && nozzle > 0.0 && width > nozzle * WIDEST_FEATURE + EPSILON {
        Some(BadLine::WideForNozzle)
    } else {
        None
    }
}

/// A width setting's value in mm from a nozzle so wide, 0 where it is not
/// set.
fn width_of(settings: &Settings, key: &str, nozzle: f64) -> Result<f64, Failure> {
    let set = settings.float_or_percent(key)?;
    Ok(set.map_or(0.0, |set| set.resolve(nozzle)))
}

/// Refuses the lines of a region, whose `settings` are its own, for layers
/// `height` thick: each feature's width against the nozzle that prints it.
/// `filaments` gives the filament of each, for the message.
pub(crate) fn check_region(
    settings: &Settings,
    height: f64,
    filaments: impl Fn(Feature) -> usize,
) -> Result<(), Failure> {
    use Feature::{BottomSurface, InnerWall, OuterWall, SolidInfill, SparseInfill, TopSurface};
    let by_feature = FeatureLines::from_settings(settings)?;
    let first = settings.floats("nozzle_diameter")?;
    let first = first.and_then(|all| all.first().copied().flatten());
    let zigzag = settings.text("sparse_infill_pattern") == Some("lockedzag");
    let roles = [
        ("inner_wall_line_width", "Inner wall", InnerWall),
        ("outer_wall_line_width", "Outer wall", OuterWall),
        ("sparse_infill_line_width", "Sparse infill", SparseInfill),
        (
            "internal_solid_infill_line_width",
            "Internal solid infill",
            SolidInfill,
        ),
        ("top_surface_line_width", "Top surface", TopSurface),
        // These size the bands of a locked zigzag and nothing else.
        ("skin_infill_line_width", "Skin line width", SparseInfill),
        (
            "skeleton_infill_line_width",
            "Skeleton line width",
            SparseInfill,
        ),
        (
            "internal_solid_infill_line_width",
            "Internal solid infill",
            BottomSurface,
        ),
    ];
    for (key, label, feature) in roles {
        if matches!(key, "skin_infill_line_width" | "skeleton_infill_line_width") && !zigzag {
            continue;
        }
        let lines = by_feature.as_ref().map(|lines| lines.of(feature));
        let Some(nozzle) = lines.map(|lines| lines.nozzle_diameter).or(first) else {
            continue;
        };
        let mut width = match (&by_feature, feature) {
            (Some(lines), BottomSurface) => lines.bottom.resolve(nozzle),
            (None, BottomSurface) => continue,
            _ => width_of(settings, key, nozzle)?,
        };
        if width == 0.0 {
            width = match lines {
                Some(lines) => lines.line_width.resolve(nozzle),
                None => width_of(settings, "line_width", nozzle)?,
            };
        }
        if let Some(why) = line_fault(width, nozzle, height, true) {
            return Err(Refusal::Line {
                key,
                label,
                width,
                height,
                nozzle,
                filament: filaments(feature),
                why,
            }
            .into());
        }
    }
    Ok(())
}

/// Refuses the lines of an object as a whole, and of its supports and its
/// raft: `settings` are the plate's with the object's own over them,
/// `finest` is the finest nozzle that prints any of it, `coarsest` how wide
/// the coarsest is, and `nozzle_of` the nozzle of a filament (from 1).
pub(crate) fn check_object(
    settings: &Settings,
    height: f64,
    finest: (usize, f64),
    coarsest: f64,
    nozzle_of: impl Fn(usize) -> Option<f64>,
) -> Result<(), Failure> {
    let refusal = |key, label, width, nozzle, filament, why| Refusal::Line {
        key,
        label,
        width,
        height,
        nozzle,
        filament,
        why,
    };
    let width = width_of(settings, "line_width", finest.1)?;
    if let Some(why) = line_fault(width, finest.1, height, false) {
        return Err(refusal("line_width", "Default", width, finest.1, finest.0, why).into());
    }
    let whole = |key: &str| settings.integer(key).map(|number| number.unwrap_or(0));
    let material = settings.flag("enable_support")? == Some(true) || whole("raft_layers")? > 0;
    let supported = material || whole("enforce_support_layers")? > 0;
    if !supported && !crate::beside::asked(settings) {
        return Ok(());
    }
    // What stands beside a part with no supports is laid in their body's.
    let dense = match supported {
        true => "support_interface_filament",
        false => "support_filament",
    };
    let filaments = ["support_filament", dense].map(whole);
    let [base, interface] = [
        filaments[0].as_ref().map_or(0, |own| *own),
        filaments[1].as_ref().map_or(0, |own| *own),
    ];
    // What is in no filament of its own any of the object's may print, and
    // counts as the first too.
    let any = (base <= 0 || interface <= 0).then_some(finest);
    let mut all = any
        .into_iter()
        .chain([base, interface].into_iter().filter_map(|own| {
            let own = usize::try_from(own).unwrap_or(0).max(1);
            Some((own, nozzle_of(own)?))
        }));
    let Some(first) = all.next() else {
        return Ok(());
    };
    let (filament, nozzle) = all.fold(first, |least, own| match own.1 < least.1 - EPSILON {
        true => own,
        false => least,
    });
    let mut width = width_of(settings, "support_line_width", nozzle)?;
    if width == 0.0 {
        width = width_of(settings, "line_width", nozzle)?;
    }
    let Some(mut why) = line_fault(width, nozzle, height, true) else {
        return Ok(());
    };
    if why == BadLine::WideForNozzle && any.is_some() && nozzle < coarsest - EPSILON {
        why = BadLine::WideForOne;
    }
    Err(refusal(
        "support_line_width",
        "Support",
        width,
        nozzle,
        filament,
        why,
    )
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tools that print on any head: as many filaments as tools, and one
    /// size of nozzle.
    #[test]
    fn a_printer_that_picks_the_head_itself_has_so_many_tools_and_one_size() {
        let checked = |sizes: &str, map: &str, shared: &str, used: &[usize]| {
            let settings = Settings::from_json(&format!(
                r#"{{"nozzle_diameter": [{sizes}], "physical_extruder_map": [{map}],
                    "single_extruder_multi_material": "{shared}"}}"#
            ))
            .unwrap();
            let names = crate::Names::default();
            check_tools(&settings, used.iter().copied(), names).map_err(|why| why.to_string())
        };
        let (alike, unlike) = (r#""0.4", "0.4""#, r#""0.4", "0.6""#);
        let four = r#""0", "1", "0", "1""#;
        assert_eq!(checked(alike, four, "0", &[1, 4]), Ok(()));
        assert_eq!(
            checked(alike, four, "0", &[1, 5]).unwrap_err(),
            "Filament 5 has no tool on this printer: its profile has 4 tools (T0 to T3). \
             Print with at most 4 filaments."
        );
        let refused = checked(unlike, four, "0", &[1]).unwrap_err();
        assert!(refused.starts_with("Tools T4 and up can print on any head"));
        // A tool of its own for each head, or one nozzle for them all.
        assert_eq!(checked(unlike, r#""0", "1""#, "0", &[1, 5]), Ok(()));
        assert_eq!(checked(unlike, four, "1", &[1, 5]), Ok(()));
    }
}
