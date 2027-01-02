//! What the person should look at before printing, that does not stop a
//! slice: parts of an object its walls leave out or lay bolder than the
//! model has them (ThinFeatures.cpp), and support laid through the object it
//! holds up (Support/SupportOverlapCheck.cpp). Nothing of the print is laid
//! any differently for them.

use edge_clip::ClipError;
use edge_extrusion::ExtrusionPath;
use edge_geom::{Coord, ExPolygon, Point2, scaled, unscaled};
use edge_perimeter::{Spot, Thin};
use rayon::prelude::*;

pub use crate::resin_wells::ResinWells;

/// Less length than this in an object is not worth a word, in mm
/// (`thin_feature_min_total_length`).
const WORTH_SAYING: f64 = 5.0;

/// A layer's supports count as inside the object from this much of them, in
/// mm² (`MIN_AREA_MM2`), so far inside its outline, in mm (`INSET_MM`).
const INSIDE_FROM: f64 = 0.05;
const INSET: f64 = 0.005;

/// Whose edge a skirt or brim was shortened at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// What the left of two nozzles reaches, the right one, or each its own.
    Left,
    Right,
    Each,
    /// What the head of the filament reaches, on a printer with one for each.
    Tool,
    /// The part of the bed kept free for a copy.
    Copy,
}

impl Edge {
    /// `nozzles`, from 0, are those it was shortened for; `heads` whether the
    /// printer has one for each filament.
    pub(crate) fn of(nozzles: &std::collections::BTreeSet<usize>, heads: bool) -> Self {
        match (heads, nozzles.len(), nozzles.contains(&0)) {
            (true, ..) => Self::Tool,
            (_, 1, true) => Self::Left,
            (_, 1, false) => Self::Right,
            _ => Self::Each,
        }
    }
}

/// Something to look at before printing.
#[derive(Clone, Debug, PartialEq)]
pub enum Warning {
    Thin(ThinNotice),
    /// What became of the resin wells the object called `name` asks for
    /// (PrintObject.cpp `warn_resin_wells`).
    ResinWells {
        name: String,
        wells: ResinWells,
    },
    /// Support laid inside the object called `name` on so many layers, the
    /// lowest at `from` mm (`support_overlap::Report`).
    SupportInside {
        name: String,
        layers: usize,
        from: f64,
    },
    /// The object called `name` is printed without supports, and needs them.
    NeedsSupport {
        name: String,
        why: edge_support::Need,
    },
    /// The object called `name` stands `gap` mm over the bed
    /// (PrintObject.cpp `floating_gap`).
    Floats {
        name: String,
        gap: f64,
    },
    /// What is laid as support beside the object called `name`, or is not.
    Beside {
        name: String,
        what: crate::BesideNotice,
    },
    /// `modifiers`, each in quotes, of the object called `name` do nothing
    /// ([`crate::Idle`]).
    IdleModifiers {
        name: String,
        modifiers: String,
        why: crate::Idle,
    },
    /// Supports painted on, or an enforcer, with supports off.
    PaintWithoutSupports,
    /// Two walls and a filled pattern on organic trees.
    TreeWalls,
    /// Infill of the object called `name` laid many times over at every
    /// crossing.
    Crossing {
        name: String,
    },
    /// Counterbore holes bridged in part, and that in loops.
    BridgedInLoops,
    /// Filaments of different diameters on one prime tower.
    Diameters,
    /// The setting `key` is more, or less, than the printer does well.
    Motion {
        of: Motion,
        key: &'static str,
    },
    /// Precise walls with an order of walls they do not work with.
    PreciseWall,
    /// A Type 1 prime tower on a printer whose G-code for a change of
    /// filament never asks for the flush (GCode/RequiredPlaceholders.cpp).
    FlushNotAskedFor,
    /// What the plate is made of and a filament do not go together
    /// (FilamentHotBedNozzleRules.cpp).
    Plate(Grip),
    /// The object called `name` has layers of varying height, and a mix laid
    /// in thinner ones.
    UnevenMix {
        name: String,
    },
    /// The object called `name` is so tall and so close to one printed
    /// after it that the gantry may hit it.
    BesideTheGantry {
        name: String,
    },
    /// Filaments, from 1, that wear out the nozzle fitted.
    SoftNozzle(Vec<usize>),
    /// A line of the custom G-code `key` that reads as one of the slicer's
    /// own.
    Reserved {
        key: &'static str,
        line: String,
    },
    /// The support interface temperature is not one recommended for the
    /// filament it is printed in.
    InterfaceTemperature {
        temperature: i64,
        filament: usize,
        low: i64,
        high: i64,
    },
    /// Filaments, from 1, that soften at the bed's temperature or below.
    Softens(Vec<usize>),
    /// Sparse infill of many short turns laid at an acceleration that may
    /// make the printer vibrate.
    Vibrates(edge_gcode::Vibrates),
    /// The head stays with objects that have auxiliary fan speeds of their
    /// own for so many tenths of a second on average, too short for the fan.
    ShortFanVisits(u32),
    /// What the check of the head over a curved top or over layers laid with
    /// Z contouring found ([`crate::tops`]).
    Head(String),
    /// Parts that place seams that could not be followed to the letter.
    PreciseSeam(edge_gcode::SeamTroubles),
    /// The copy `name` has no prime tower of its own, or not where it was
    /// dragged to.
    OwnTower {
        name: String,
        why: crate::object_towers::Trouble,
    },
    /// The plate has no prime tower for each object, for what it is set to.
    NoOwnTowers(&'static str),
    /// Why tools are not primed in the infill, which the plate asks for
    /// (PrimeIntoModel.cpp `prime_into_model_refusal_text`).
    NotPrimed(&'static str),
    /// Of `changes` changes of tool without a tower `missed` start without
    /// enough priming, `excluded` of them for `exclude_object` (GCode.cpp
    /// `prime_into_model_notice`).
    ShortPrimes {
        changes: usize,
        missed: usize,
        excluded: usize,
    },
    /// The brims of the objects `names` end at an edge.
    BrimCut {
        names: Vec<String>,
        at: Edge,
    },
    /// The skirt does.
    SkirtCut {
        at: Edge,
    },
    /// One skirt round everything is out of every nozzle's reach.
    SkirtPerObject,
    /// Filaments print from left and right nozzles of different sizes.
    LeftAndRight,
    /// The nozzle rack holds nozzles of different sizes.
    MixedRack,
    /// Filaments print from two sizes of one of two extruders' rack.
    TwoSizesOnOneRack,
}

/// What of its motion a printer is asked too much of.
/// How a filament holds on to a plate it is not made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// Too weakly on the smooth plate.
    Weak,
    /// TPU, too strongly on the smooth plate.
    Strong,
    /// Hardly on the graphic effect plate.
    Slips,
}

impl Grip {
    fn text(self) -> &'static str {
        match self {
            Self::Weak => {
                "Note: Filament may not adhere well to the smooth PEI plate on the first layer. Apply glue before printing."
            }
            Self::Strong => {
                "Note: Filament may stick too strongly to the smooth PEI plate. Apply glue to protect the plate and ease part removal."
            }
            Self::Slips => {
                "Note: Low adhesion to the graphic effect plate may cause failure. Use a different filament instead."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    LowJerk,
    Jerk,
    Deviation,
    Acceleration,
    Travel,
}

impl Warning {
    /// ObjectFilamentOverrides.cpp `object_aux_fan_visits_too_short`.
    pub(crate) fn short_fan_visits(visits: edge_gcode::FanVisits) -> Option<Self> {
        (visits.average())
            .filter(|seconds| *seconds < 3.0)
            .map(|seconds| Self::ShortFanVisits((seconds * 10.0).round() as u32))
    }

    /// The same said of another object.
    pub(crate) fn of(mut self, other: String) -> Self {
        match &mut self {
            Self::Thin(notice) => notice.name = other,
            Self::ResinWells { name, .. }
            | Self::SupportInside { name, .. }
            | Self::NeedsSupport { name, .. }
            | Self::Floats { name, .. }
            | Self::Beside { name, .. }
            | Self::IdleModifiers { name, .. }
            | Self::Crossing { name }
            | Self::UnevenMix { name }
            | Self::OwnTower { name, .. } => *name = other,
            _ => {}
        }
        self
    }
}

impl Motion {
    fn text(self) -> &'static str {
        match self {
            Self::LowJerk => {
                "Setting the jerk speed too low could lead to artifacts on curved surfaces"
            }
            Self::Jerk => {
                "The jerk setting exceeds the printer's maximum jerk (machine_max_jerk_x/machine_max_jerk_y).\n\
                 Orca will automatically cap the jerk speed to ensure it doesn't surpass the printer's capabilities.\n\
                 You can adjust the maximum jerk setting in your printer's configuration to get higher speeds."
            }
            Self::Deviation => {
                "Junction deviation setting exceeds the printer's maximum value (machine_max_junction_deviation).\n\
                 Orca will automatically cap the junction deviation to ensure it doesn't surpass the printer's capabilities.\n\
                 You can adjust the machine_max_junction_deviation value in your printer's configuration to get higher limits."
            }
            Self::Acceleration => {
                "The acceleration setting exceeds the printer's maximum acceleration (machine_max_acceleration_extruding).\n\
                 Orca will automatically cap the acceleration speed to ensure it doesn't surpass the printer's capabilities.\n\
                 You can adjust the machine_max_acceleration_extruding value in your printer's configuration to get higher speeds."
            }
            Self::Travel => {
                "The travel acceleration setting exceeds the printer's maximum travel acceleration (machine_max_acceleration_travel).\n\
                 Orca will automatically cap the travel acceleration speed to ensure it doesn't surpass the printer's capabilities.\n\
                 You can adjust the machine_max_acceleration_travel value in your printer's configuration to get higher speeds."
            }
        }
    }
}

/// What of an object is thinner than its walls can follow
/// (`ThinFeatureSummary`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThinNotice {
    pub name: String,
    /// What gets no line, and what a line wider than itself.
    pub skipped: ThinKind,
    pub widened: ThinKind,
    /// `fine_detail` at fine text would print it thinner, and so would
    /// `detect_thin_wall`.
    pub finer_helps: bool,
    pub thin_walls_help: bool,
}

/// One of the two (`ThinFeatureKind`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThinKind {
    /// How many there are: what lies one over another on the layers in turn
    /// is one.
    pub count: usize,
    /// How long they are, all layers together, in mm.
    pub length: f64,
    /// How narrow the narrowest is, in mm.
    pub from: f64,
    /// The widest that gets no line, or the widest line laid, in mm.
    pub limit: f64,
    /// The top of the layer the longest piece of the largest one is on.
    pub at: f64,
}

impl ThinKind {
    fn worth_saying(&self) -> bool {
        self.count > 0 && self.length >= WORTH_SAYING
    }
}

impl Warning {
    /// The warning in the words `tr` has for each of the reference's.
    pub fn said_in(&self, tr: &dyn Fn(&str) -> String) -> String {
        match self {
            Self::Thin(notice) => notice.said_in(tr),
            Self::ResinWells { name, wells } => {
                let said = wells.notice(tr).unwrap_or_default();
                match name.is_empty() {
                    true => said,
                    false => format!("{name}: {said}"),
                }
            }
            Self::SupportInside { name, layers, from } => fill(
                &tr(
                    "Object %1%: support overlaps the model on %2% layer(s) from a height of %3% mm. \
                     The support prints inside the part there; please check those layers in the preview.",
                ),
                &[
                    name,
                    &layers.to_string(),
                    &((from * 100.0).round() / 100.0).to_string(),
                ],
            ),
            Self::NeedsSupport { name, why } => {
                let why = tr(match why {
                    edge_support::Need::Floating => "floating regions",
                    edge_support::Need::Cantilever => "floating cantilever",
                });
                let words = tr(
                    "It seems object %s has %s. Please re-orient the object or enable support generation.",
                );
                words.replacen("%s", name, 1).replacen("%s", &why, 1)
            }
            Self::Floats { name, gap } => fill(
                &tr(
                    "%1% floats %2% mm above the bed. It needs supports under it, or turn Auto-Drop on \
                     to put it on the bed.",
                ),
                &[name, &format!("{gap:.2}")],
            ),
            Self::Beside { name, what } => {
                let (words, more) = what.text();
                let word = what.word().map(tr);
                let all: Vec<&str> = std::iter::once(name.as_str())
                    .chain(more.iter().map(String::as_str))
                    .chain(word.as_deref())
                    .collect();
                fill(&tr(words), &all)
            }
            Self::IdleModifiers {
                name,
                modifiers,
                why,
            } => fill(&tr(why.text()), &[modifiers, name]),
            Self::PaintWithoutSupports => {
                tr("Support enforcers are used but support is not enabled. Please enable support.")
            }
            Self::TreeWalls => tr(
                "For Organic supports, two walls are supported only with the Hollow/Default base pattern.",
            ),
            Self::Crossing { name } => fill(
                &tr(
                    "The sparse infill of the object %1% uses the Crossing strategy with more than 3 lines. \
                     Its lines overlap over a large area at every crossing, which can over-extrude there \
                     and make the nozzle scrape the infill. Use the Non-crossing strategy or fewer lines.",
                ),
                &[name],
            ),
            Self::UnevenMix { name } => fill(
                &tr(
                    "\"%1%\" uses both mixed color sublayer and variable layer height, which may affect print quality.",
                ),
                &[name],
            ),
            Self::BridgedInLoops => tr(
                "Partially bridged counterbore holes do not print well with the Contour Concentric and Spiral Inset external bridge patterns in most cases: \
                 the loops run along the open side of each strip and leave small gaps. Auto, Rectilinear or One-way Rectilinear suit them better.",
            ),
            Self::LeftAndRight => tr(
                "Experimental: this print uses left and right nozzles of different diameters. Bambu firmware support for \
                 this is not confirmed. Do a small test print first and watch the first layers.",
            ),
            Self::MixedRack => tr(
                "Experimental: this printer's nozzle rack holds nozzles of different diameters. Each filament prints with the \
                 rack nozzle size set for it. Bambu firmware support for this is not confirmed.",
            ),
            Self::TwoSizesOnOneRack => tr(
                "This plate uses two nozzle diameters on the same extruder rack. H2C firmware currently refuses to change \
                 nozzle diameter during a print. Split the plate by nozzle diameter or print the objects separately.",
            ),
            Self::Diameters => tr(
                "Different filament diameters may not work well when the prime tower is enabled. \
                 It's very experimental, so please proceed with caution.",
            ),
            // On one line, with the setting it is about.
            Self::Motion { of, key } => {
                format!("{key}: {}", tr(of.text()).replace('\n', " "))
            }
            Self::PreciseWall => tr(
                "The precise wall option will be ignored for outer-inner or inner-outer-inner wall sequences.",
            ),
            Self::FlushNotAskedFor => {
                let words = tr("%1%: this printer's %2% does not use the %3% placeholder, so %4%.");
                let words = words
                    .replacen("%1%", &tr("Wipe tower type"), 1)
                    .replacen("%2%", &tr("Change filament G-code"), 1)
                    .replacen("%3%", "flush_length", 1)
                    .replacen("%4%", &tr("Type 1 purges only the prime volume at a filament change and colours may bleed"), 1);
                format!("{words} {}", tr("Compare it with the system printer's in Printer settings > Machine G-code (Compare with system, and Review update when one is offered), or add the placeholder yourself."))
            }
            Self::Plate(grip) => tr(grip.text()),
            Self::BesideTheGantry { name } => tr(
                "%1% is tall and close to an object printed after it. The printer's gantry may hit it. Move them further apart, or print it last.",
            )
            .replacen("%1%", name, 1),
            Self::SoftNozzle(filaments) => of_filaments(
                "The filament is too hard for the current nozzle. Please use a harder nozzle or a softer filament to avoid nozzle wear.",
                filaments,
                tr,
            ),
            // Tab.cpp `validate_custom_gcode`, on one line.
            Self::Reserved { key, line } => {
                let words = tr("Following line %s contains reserved keywords.\n\
                     Please remove it, or will beat G-code visualization and printing time estimation.");
                let words = words.replace('\n', " ");
                format!("{key}: {}", words.replacen("%s", &format!("\"{line}\""), 1))
            }
            Self::InterfaceTemperature {
                temperature,
                filament,
                low,
                high,
            } => fill(
                &tr(
                    "The support interface temperature %1%%2% is outside the recommended range of %3%: %4%-%5%%2%.",
                ),
                &[
                    &temperature.to_string(),
                    "°C",
                    &format!("filament {filament}"),
                    &low.to_string(),
                    &high.to_string(),
                ],
            ),
            // Plater.cpp `get_slice_warning_string`.
            Self::Softens(filaments) => of_filaments(
                "The current hot bed temperature is relatively high. The nozzle may be clogged when printing this filament in a closed enclosure. Please open the front door and/or remove the upper glass.",
                filaments,
                tr,
            ),
            // ObjectFilamentOverrides.cpp `object_filament_override_notice_text`.
            Self::ShortFanVisits(tenths) => fill(
                &tr(
                    "Auxiliary fan overrides change the fan for object visits of %1% s on average. The fan takes a \
                     few seconds to change speed, so it may not reach the set speed. Print by object for a steady fan.",
                ),
                &[&format!("{:.1}", f64::from(*tenths) / 10.0)],
            ),
            // InfillVibration.cpp `InfillVibrationCheck::message`.
            Self::Head(said) => said.clone(),
            Self::Vibrates(found) => {
                let patterns: Vec<String> = (found.patterns())
                    .map(|pattern| tr(pattern.name()))
                    .collect();
                fill(
                    &tr(
                        "%1% infill at %2% mm/s² can make the printer vibrate and get noisy. Set the sparse infill \
                         acceleration below %3% mm/s², or use the %4% pattern.",
                    ),
                    &[
                        &patterns.join(", "),
                        &found.acceleration.to_string(),
                        &edge_gcode::VIBRATES_FROM.to_string(),
                        &tr("Cross Hatch"),
                    ],
                )
            }
            Self::OwnTower { name, why } => why.said_in(name, tr),
            Self::NoOwnTowers(why) | Self::NotPrimed(why) => tr(why),
            Self::ShortPrimes {
                changes,
                missed,
                excluded,
            } => {
                let [changes, missed, excluded] =
                    [changes, missed, excluded].map(ToString::to_string);
                match excluded.as_str() {
                    "0" => fill(
                        &tr(
                            "%1% of %2% tool changes start without enough priming, because their \
                             layers have too little infill or support for it. To prime every \
                             change, turn on the prime tower.",
                        ),
                        &[&missed, &changes],
                    ),
                    _ => fill(
                        &tr(
                            "%1% of %2% tool changes start without enough priming, %3% of them \
                             because \"Exclude objects\" is on: a tool then primes only in the \
                             object that it prints next. Turn it off to prime more of them, or \
                             turn on the prime tower to prime all.",
                        ),
                        &[&missed, &changes, &excluded],
                    ),
                }
            }
            // GCode.cpp `warn_cut_to_reach`: at most three names.
            Self::BrimCut { names, at } => {
                let mut all = names[..names.len().min(3)].join(", ");
                if names.len() > 3 {
                    let more = (names.len() - 3).to_string();
                    all += &fill(&tr(" and %1% more"), &[&more]);
                }
                let words = match at {
                    Edge::Left => "Brim of %1% shortened at the edge of the left nozzle's reach.",
                    Edge::Right => "Brim of %1% shortened at the edge of the right nozzle's reach.",
                    Edge::Each => "Brim of %1% shortened at the edge of each nozzle's reach.",
                    Edge::Tool | Edge::Copy => {
                        "Brim of %1% shortened at the edge of its tool's reach."
                    }
                };
                fill(&tr(words), &[&all])
            }
            Self::SkirtCut { at } => tr(match at {
                Edge::Left => "Skirt shortened at the edge of the left nozzle's reach.",
                Edge::Right => "Skirt shortened at the edge of the right nozzle's reach.",
                Edge::Each => "Skirt shortened at the edge of each nozzle's reach.",
                Edge::Tool => "Skirt shortened at the edge of its tool's reach.",
                Edge::Copy => {
                    "Skirt shortened at the edge of the area Copy and Mirror modes keep free."
                }
            }),
            Self::SkirtPerObject => {
                tr("Skirt laid per object: no nozzle reaches around the whole plate.")
            }
            // SeamPlacer.cpp `precise_seam_warning_message`.
            Self::PreciseSeam(found) => {
                let said: Vec<String> = [
                    (
                        found.several,
                        "multiple intersections with a perimeter detected",
                    ),
                    (
                        found.through,
                        "modifier fully crosses the printable perimeter",
                    ),
                    (
                        found.hollow,
                        "modifier shape is not solid (has holes inside) and was ignored",
                    ),
                    (
                        found.around,
                        "perimeter is fully contained inside modifier and was ignored",
                    ),
                ]
                .into_iter()
                .filter(|(so, _)| *so)
                .map(|(_, text)| tr(text))
                .collect();
                format!(
                    "{}: {}. {}",
                    tr("Precise Seam"),
                    said.join("; "),
                    tr("Seam placement may differ from expected.")
                )
            }
        }
    }
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said_in(&|text| text.to_owned()))
    }
}

/// `text`, and the filaments it is said of.
fn of_filaments(text: &str, filaments: &[usize], tr: &dyn Fn(&str) -> String) -> String {
    let filaments: Vec<String> = filaments.iter().map(usize::to_string).collect();
    let (text, label) = (tr(text), tr("Filament(s):"));
    format!("{text} {label} {}", filaments.join(&tr(", ")))
}

/// `text` with its `%1%` and on filled in.
pub(crate) fn fill(text: &str, with: &[&str]) -> String {
    (with.iter().enumerate()).fold(text.to_owned(), |text, (at, with)| {
        text.replace(&format!("%{}%", at + 1), with)
    })
}

impl ThinNotice {
    /// ThinFeatures.cpp `thin_feature_notice`.
    fn said_in(&self, tr: &dyn Fn(&str) -> String) -> String {
        let mm = |value: f64| format!("{value:.2}");
        let (wide, out) = (&self.widened, &self.skipped);
        let (says_wide, says_out) = (wide.worth_saying(), out.worth_saying());
        let mut text = format!("{}: ", self.name);
        let count = out.count.to_string();
        if says_wide {
            text += &match wide.count {
                1 => fill(
                    &tr("1 thin feature (%1% mm) was printed wider than the model, at %2% mm"),
                    &[&mm(wide.from), &mm(wide.limit)],
                ),
                many => fill(
                    &tr(
                        "%1% thin features (down to %2% mm) were printed wider than the model, at %3% mm",
                    ),
                    &[&many.to_string(), &mm(wide.from), &mm(wide.limit)],
                ),
            };
            if says_out {
                text += &match out.count {
                    1 => fill(
                        &tr("; 1 thinner than %1% mm was skipped"),
                        &[&mm(out.limit)],
                    ),
                    _ => fill(
                        &tr("; %1% thinner than %2% mm were skipped"),
                        &[&count, &mm(out.limit)],
                    ),
                };
            }
        } else {
            text += &match out.count {
                1 => fill(
                    &tr("1 thin feature thinner than %1% mm was not printed"),
                    &[&mm(out.limit)],
                ),
                _ => fill(
                    &tr("%1% thin features thinner than %2% mm were not printed"),
                    &[&count, &mm(out.limit)],
                ),
            };
        }
        text.push('.');
        if self.finer_helps {
            text.push(' ');
            text += &tr(match self.thin_walls_help {
                true => {
                    "Set Fine detail to Fine text, or turn on Detect thin wall, to print them thinner."
                }
                false => "Set Fine detail to Fine text to print them thinner.",
            });
        }
        let largest = if says_out { out } else { wide };
        text.push(' ');
        text += &fill(&tr("Largest at Z %1% mm."), &[&mm(largest.at)]);
        text
    }
}

/// What an object's walls left out or widened, layer by layer: `layers` in
/// their order, `top` how high each one's top is (`summarize_thin_features`).
/// Nothing where it is not worth a word.
pub(crate) fn thin(
    name: &str,
    layers: &[Vec<Thin>],
    top: &dyn Fn(usize) -> f64,
) -> Result<Option<ThinNotice>, ClipError> {
    let all = || layers.iter().flatten();
    let from = |narrowest: &dyn Fn(&Thin) -> f64| {
        (all().map(narrowest))
            .filter(|from| *from > 0.0)
            .reduce(f64::min)
            .unwrap_or(0.0)
    };
    let notice = ThinNotice {
        name: name.to_owned(),
        skipped: ThinKind {
            from: from(&|thin| thin.skipped_from),
            ..stacked(layers, &|thin| &thin.skipped, top)?
        },
        widened: ThinKind {
            from: from(&|thin| thin.widened_from),
            ..stacked(layers, &|thin| &thin.widened, top)?
        },
        finer_helps: all().any(|thin| thin.finer_helps),
        thin_walls_help: all().any(|thin| thin.thin_walls_help),
    };
    Ok((notice.skipped.worth_saying() || notice.widened.worth_saying()).then_some(notice))
}

type Box2 = [Coord; 4];

fn bounds(shape: &ExPolygon) -> Box2 {
    let start = [Coord::MAX, Coord::MAX, Coord::MIN, Coord::MIN];
    (shape.contour.points.iter()).fold(start, |[x0, y0, x1, y1], at| {
        [x0.min(at.x), y0.min(at.y), x1.max(at.x), y1.max(at.y)]
    })
}

fn meet(a: &Box2, b: &Box2) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// Pieces over one another on layers in turn made one (`summarize_kind`).
fn stacked(
    layers: &[Vec<Thin>],
    of: &dyn Fn(&Thin) -> &Vec<Spot>,
    top: &dyn Fn(usize) -> f64,
) -> Result<ThinKind, ClipError> {
    struct Node<'a> {
        layer: usize,
        spot: &'a Spot,
        bounds: Box2,
        parent: usize,
    }
    fn root(nodes: &[Node<'_>], mut at: usize) -> usize {
        while nodes[at].parent != at {
            at = nodes[at].parent;
        }
        at
    }
    let mut nodes: Vec<Node<'_>> = Vec::new();
    let mut kind = ThinKind::default();
    let mut under = 0..0;
    for (layer, found) in layers.iter().enumerate() {
        let start = nodes.len();
        for spot in found.iter().flat_map(of) {
            let at = nodes.len();
            nodes.push(Node {
                layer,
                spot,
                bounds: bounds(&spot.shape),
                parent: at,
            });
            for below in under.clone() {
                if !meet(&nodes[below].bounds, &nodes[at].bounds) {
                    continue;
                }
                let (a, b) = (root(&nodes, below), root(&nodes, at));
                let shape = |at: usize| std::slice::from_ref(&nodes[at].spot.shape);
                if a != b && !edge_clip::intersection(shape(below), shape(at))?.is_empty() {
                    nodes[a.max(b)].parent = a.min(b);
                }
            }
            kind.length += spot.length;
            kind.limit = kind.limit.max(spot.limit);
        }
        under = start..nodes.len();
    }
    // How long each is, and its longest piece.
    let mut stacks = std::collections::BTreeMap::<usize, (f64, usize)>::new();
    for at in 0..nodes.len() {
        let (length, longest) = stacks.entry(root(&nodes, at)).or_insert((0.0, at));
        *length += nodes[at].spot.length;
        if nodes[at].spot.length > nodes[*longest].spot.length {
            *longest = at;
        }
    }
    kind.count = stacks.len();
    let largest = (stacks.values()).reduce(|a, b| if b.0 > a.0 { b } else { a });
    if let Some((_, longest)) = largest {
        kind.at = top(nodes[*longest].layer);
    }
    Ok(kind)
}

/// On how many layers support is laid inside the object it holds up, and the
/// top of the lowest (`support_overlap::check`), by object. `lines` are each
/// layer's, `owner` the object of each, `outlines` the layer's outlines and
/// `of` the object of an island. A layer of the raft has no outline.
pub(crate) fn support_inside(
    lines: &[Vec<ExtrusionPath>],
    owner: &[Vec<usize>],
    outlines: &[&[ExPolygon]],
    objects: usize,
    of: &(dyn Fn(Point2) -> usize + Sync),
) -> Result<Vec<Vec<usize>>, ClipError> {
    let by_layer: Vec<Vec<usize>> = (outlines.par_iter().enumerate())
        .map(|(index, islands)| {
            let (lines, owner) = (&lines[index], &owner[index]);
            if lines.is_empty() || islands.is_empty() {
                return Ok(Vec::new());
            }
            let mut mine: Vec<(Box2, Vec<&ExtrusionPath>)> =
                vec![([Coord::MAX, Coord::MAX, Coord::MIN, Coord::MIN], Vec::new()); objects];
            for (line, owner) in lines.iter().zip(owner) {
                let (edge, own) = &mut mine[*owner];
                for at in &line.points {
                    *edge = [
                        edge[0].min(at.x),
                        edge[1].min(at.y),
                        edge[2].max(at.x),
                        edge[3].max(at.y),
                    ];
                }
                own.push(line);
            }
            let mut inside = Vec::new();
            for (object, (edge, own)) in mine.iter().enumerate() {
                let near: Vec<ExPolygon> = (islands.iter())
                    .filter(|island| !own.is_empty() && meet(edge, &bounds(island)))
                    .filter(|island| {
                        (island.contour.points.first()).is_some_and(|at| of(*at) == object)
                    })
                    .cloned()
                    .collect();
                if near.is_empty() {
                    continue;
                }
                let near = edge_clip::offset(&near, -scaled(INSET), edge_clip::Join::MITER)?;
                let mut area = 0.0;
                for own in own.chunk_by(|a, b| a.flow.width == b.flow.width) {
                    let points: Vec<Vec<Point2>> =
                        own.iter().map(|line| line.points.clone()).collect();
                    let length: f64 = (edge_clip::clip_lines(&points, &near)?.iter())
                        .flat_map(|line| line.windows(2))
                        .map(|ends| {
                            let (a, b) = (ends[0], ends[1]);
                            unscaled(b.x - a.x).hypot(unscaled(b.y - a.y))
                        })
                        .sum();
                    area += length * (own[0].flow.width * 1000.0).round() * 0.001;
                }
                if area >= INSIDE_FROM {
                    inside.push(object);
                }
            }
            Ok(inside)
        })
        .collect::<Result<_, ClipError>>()?;
    let mut on = vec![Vec::new(); objects];
    for (layer, inside) in by_layer.iter().enumerate() {
        for object in inside {
            on[*object].push(layer);
        }
    }
    Ok(on)
}

/// Each thing to look at said once, however many copies of an object there
/// are, thin parts before supports, object by object.
pub(crate) fn once_each(mut found: Vec<(usize, Warning)>) -> Vec<Warning> {
    found.sort_by_key(|(object, warning)| {
        (matches!(warning, Warning::SupportInside { .. }), *object)
    });
    let mut said = std::collections::BTreeSet::new();
    (found.into_iter())
        // Wells that all worked out are nothing to look at.
        .filter(|(_, warning)| match warning {
            Warning::ResinWells { wells, .. } => wells.notice(&|text| text.to_owned()).is_some(),
            _ => true,
        })
        .filter(|(object, warning)| said.insert((*object, warning.to_string())))
        .map(|(_, warning)| warning)
        .collect()
}

#[cfg(test)]
mod tests {
    use edge_extrusion::{Flow, Role};
    use edge_geom::Polygon;

    use super::*;

    fn block(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn skipped(x: f64, length: f64) -> Spot {
        Spot {
            shape: block(x, 0.0, x + 0.3, length),
            length,
            limit: 0.42,
        }
    }

    #[test]
    fn what_stands_on_several_layers_is_one_feature() {
        let layer = |spots: Vec<Spot>| {
            vec![Thin {
                skipped: spots,
                skipped_from: 0.3,
                finer_helps: true,
                thin_walls_help: true,
                ..Thin::default()
            }]
        };
        // A rib on three layers, one beside it on the last alone.
        let layers = [
            layer(vec![skipped(0.0, 2.0)]),
            layer(vec![skipped(0.0, 3.0)]),
            layer(vec![skipped(0.0, 2.0), skipped(5.0, 1.0)]),
        ];
        let top = |index: usize| 0.2 * (index + 1) as f64;
        let notice = thin("part", &layers, &top).unwrap().unwrap();
        assert_eq!(notice.skipped.count, 2);
        assert!((notice.skipped.length - 8.0).abs() < 1e-9);
        assert_eq!(
            Warning::Thin(notice).to_string(),
            "part: 2 thin features thinner than 0.42 mm were not printed. Set Fine detail to \
             Fine text, or turn on Detect thin wall, to print them thinner. Largest at Z 0.40 mm."
        );
        // Less than 5 mm in all is not worth a word.
        assert_eq!(thin("part", &layers[..1], &top).unwrap(), None);
        // Nor is it said again for a copy.
        let said = Warning::SupportInside {
            name: "part".to_owned(),
            layers: 2,
            from: 9.8500001,
        };
        assert!(
            said.to_string()
                .contains("2 layer(s) from a height of 9.85 mm.")
        );
        let twice = vec![(1, said.clone()), (0, said.clone()), (1, said)];
        assert_eq!(once_each(twice).len(), 2);
    }

    #[test]
    fn supports_inside_their_own_object_are_told() {
        let line = |x0: f64, x1: f64| ExtrusionPath {
            points: [x0, x1].map(|x| Point2::from_mm(x, 5.0)).to_vec(),
            role: Role::Support,
            flow: Flow::new(0.4, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        };
        // Two objects side by side.
        let islands = [block(0.0, 0.0, 10.0, 10.0), block(20.0, 0.0, 30.0, 10.0)];
        let of = |at: Point2| usize::from(at.x > scaled(15.0));
        let on = |lines: Vec<ExtrusionPath>, owner: Vec<usize>| {
            let outlines: [&[ExPolygon]; 2] = [&[], &islands];
            let lines = [lines.clone(), lines];
            let owner = [owner.clone(), owner];
            support_inside(&lines, &owner, &outlines, 2, &of).unwrap()
        };
        // 2 mm into its own, and as far into the other's, which is that
        // one's affair.
        let nowhere = [Vec::<usize>::new(), Vec::new()];
        assert_eq!(on(vec![line(8.0, 15.0)], vec![0]), [vec![1], vec![]]);
        assert_eq!(on(vec![line(8.0, 15.0)], vec![1]), nowhere);
        // Up to it, and a tenth of a millimetre in: less than counts.
        assert_eq!(on(vec![line(10.0, 15.0)], vec![0]), nowhere);
        assert_eq!(on(vec![line(9.9, 15.0)], vec![0]), nowhere);
    }
}
