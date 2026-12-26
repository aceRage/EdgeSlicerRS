//! How far a curved top may go: what the print head allows, what the user
//! accepted, and what a developer lets it pass (the first part of the
//! reference's CurvedTops.cpp).
//!
//! The head comes down beside plastic already laid, so nothing is assumed.
//! Where the head is not known there are no curved tops; where no curved
//! print has checked it, only once the user has accepted that, which comes
//! with the slice ([`Accepted`]) and is never read from a preset or a
//! project; and the `curved_tops_dev_*` settings do nothing unless the
//! caller says Developer mode is on.

use std::collections::BTreeSet;
use std::sync::Arc;

use edge_config::{ConfigError, Settings, range_of};
use edge_head::Head;
use edge_head::clearance::{OwnValues, verified_printers};

/// Taken off the height of the head's lowest part, in mm.
const CLEARANCE_MARGIN: f64 = 0.5;
/// Taken off the angle of the nozzle's side, in degrees.
const FLANK_MARGIN: f64 = 5.0;
/// The steepest surface whatever the head or the user says, in degrees.
const ANGLE_CEILING: f64 = 20.0;
/// How high over its tip the nozzle still counts as flat, in mm.
const LAND_TOLERANCE: f64 = 0.1;
/// Added to the head's reach where supports are looked for, in mm.
const REACH_MARGIN: f64 = 0.5;
/// How fast a curved line is laid at most, in mm/s.
const SPEED_CAP: f64 = 40.0;
/// How high over the highest curved point the ways between go, in mm.
const SAFE_LIFT: f64 = 1.0;
/// The steepest surface with a nozzle nobody measured, where the user names
/// no angle, in degrees.
const OWN_AUTO_ANGLE: f64 = 10.0;

pub(super) fn mm(v: f64) -> String {
    format!("{v:.2}")
}

pub(super) fn deg(v: f64) -> String {
    format!("{v:.1}")
}

/// What the user has accepted and what is switched on for a slice. None of
/// it is ever read from a preset, a project or G-code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accepted {
    /// The head values no curved print has checked that the user accepted
    /// the risk of, by [`HeadLimits::key`].
    pub heads: BTreeSet<String>,
    /// Every head, for this slice (`--curved-tops-accept-unverified`).
    pub any_head: bool,
    /// Developer mode: the `curved_tops_dev_*` settings act
    /// (`--curved-tops-dev-overrides`).
    pub developer: bool,
}

/// The limits a developer moved, for finding the real ones by test prints
/// (`CurvedTopsDevOverrides`).
#[derive(Clone, Debug, PartialEq)]
pub struct Dev {
    /// Whether they are in force: some are set, and Developer mode is on.
    pub active: bool,
    pub angle_ceiling: f64,
    /// 0 where the head's own counts.
    pub lowest_part: f64,
    pub clearance_margin: f64,
    pub flank_margin: f64,
    pub land_tolerance: f64,
    pub reach_margin: f64,
    pub speed_cap: f64,
    pub wipe_speed_cap: f64,
    pub safe_lift: f64,
    pub contact_warning_only: bool,
    pub multiple_objects: bool,
    pub by_object: bool,
    pub multi_filament: bool,
    pub supports_in_reach: bool,
    pub material_beside: bool,
    pub z_contouring: bool,
    pub raft: bool,
    pub variable_layer_height: bool,
    pub tall_skirt: bool,
    pub unverified_head: bool,
    pub nozzle_tolerance_unrecorded: bool,
    /// What is set, as it is said.
    pub set: Vec<String>,
    /// What was set to something it can't be.
    pub mended: Vec<String>,
}

impl Dev {
    const NONE: Dev = Dev {
        active: false,
        angle_ceiling: ANGLE_CEILING,
        lowest_part: 0.0,
        clearance_margin: CLEARANCE_MARGIN,
        flank_margin: FLANK_MARGIN,
        land_tolerance: LAND_TOLERANCE,
        reach_margin: REACH_MARGIN,
        speed_cap: SPEED_CAP,
        wipe_speed_cap: SPEED_CAP,
        safe_lift: SAFE_LIFT,
        contact_warning_only: false,
        multiple_objects: false,
        by_object: false,
        multi_filament: false,
        supports_in_reach: false,
        material_beside: false,
        z_contouring: false,
        raft: false,
        variable_layer_height: false,
        tall_skirt: false,
        unverified_head: false,
        nozzle_tolerance_unrecorded: false,
        set: Vec::new(),
        mended: Vec::new(),
    };

    /// Those of an object's settings. With Developer mode off none is in
    /// force, and which there were is kept to be said.
    pub fn read(settings: &Settings, developer: bool) -> Result<Dev, ConfigError> {
        let mut dev = Dev::NONE;
        let (mut set, mut mended) = (Vec::new(), Vec::new());
        // Up to three decimals ("25", "0.15").
        let short = |v: f64| {
            let text = format!("{v:.3}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        for (key, limit, name, unit) in [
            (
                "curved_tops_dev_angle_ceiling",
                &mut dev.angle_ceiling,
                "angle ceiling",
                " deg",
            ),
            (
                "curved_tops_dev_head_lowest_part",
                &mut dev.lowest_part,
                "lowest head part",
                " mm",
            ),
            (
                "curved_tops_dev_clearance_margin",
                &mut dev.clearance_margin,
                "clearance margin",
                " mm",
            ),
            (
                "curved_tops_dev_flank_margin",
                &mut dev.flank_margin,
                "flank margin",
                " deg",
            ),
            (
                "curved_tops_dev_land_tolerance",
                &mut dev.land_tolerance,
                "land tolerance",
                " mm",
            ),
            (
                "curved_tops_dev_reach_margin",
                &mut dev.reach_margin,
                "reach margin",
                " mm",
            ),
            (
                "curved_tops_dev_speed_cap",
                &mut dev.speed_cap,
                "curved speed cap",
                " mm/s",
            ),
            (
                "curved_tops_dev_wipe_speed_cap",
                &mut dev.wipe_speed_cap,
                "wipe speed cap",
                " mm/s",
            ),
            (
                "curved_tops_dev_safe_lift",
                &mut dev.safe_lift,
                "travel/exit lift",
                " mm",
            ),
        ] {
            let Some(asked) = settings.float(key)? else {
                continue;
            };
            if !asked.is_finite() {
                mended.push(format!(
                    "Developer override {name} is not a number; the built-in {}{unit} is used.",
                    short(*limit)
                ));
                continue;
            }
            let range = range_of(key);
            let (min, max) = range.map_or((None, None), |range| (range.min, range.max));
            let (min, max) = (min.unwrap_or(f64::MIN), max.unwrap_or(f64::MAX));
            let value = asked.clamp(min, max);
            if value != asked {
                mended.push(format!(
                    "Developer override {name} {}{unit} is outside {} to {}; {}{unit} is used.",
                    short(asked),
                    short(min),
                    short(max),
                    short(value)
                ));
            }
            if (value - *limit).abs() > 1e-9 {
                *limit = value;
                set.push(format!("{name} {}{unit}", short(value)));
            }
        }
        for (key, limit, name) in [
            (
                "curved_tops_dev_contact_warning_only",
                &mut dev.contact_warning_only,
                "head contact is a warning only",
            ),
            (
                "curved_tops_dev_allow_multiple_objects",
                &mut dev.multiple_objects,
                "allow several objects or copies",
            ),
            (
                "curved_tops_dev_allow_by_object",
                &mut dev.by_object,
                "allow by-object sequence",
            ),
            (
                "curved_tops_dev_allow_multi_filament",
                &mut dev.multi_filament,
                "allow several filaments or a prime tower",
            ),
            (
                "curved_tops_dev_allow_supports_in_reach",
                &mut dev.supports_in_reach,
                "allow supports within reach",
            ),
            (
                "curved_tops_dev_allow_material_beside",
                &mut dev.material_beside,
                "allow material beside the surface (the lowest curved layers pass through the \
                 walls beside the surface; expect nozzle contact)",
            ),
            (
                "curved_tops_dev_allow_z_contouring",
                &mut dev.z_contouring,
                "allow Z contouring",
            ),
            ("curved_tops_dev_allow_raft", &mut dev.raft, "allow raft"),
            (
                "curved_tops_dev_allow_variable_layer_height",
                &mut dev.variable_layer_height,
                "allow variable layer height",
            ),
            (
                "curved_tops_dev_allow_tall_skirt",
                &mut dev.tall_skirt,
                "allow draft shield or tall skirt",
            ),
            (
                "curved_tops_dev_allow_unverified_head",
                &mut dev.unverified_head,
                "allow unverified or missing head data",
            ),
            (
                "curved_tops_dev_nozzle_tolerance_unrecorded",
                &mut dev.nozzle_tolerance_unrecorded,
                "apply the nozzle contact tolerance without a printed record",
            ),
        ] {
            if settings.flag(key)? == Some(true) {
                *limit = true;
                set.push(name.to_owned());
            }
        }
        if set.is_empty() && mended.is_empty() {
            return Ok(Dev::NONE);
        }
        if !developer {
            if set.is_empty() {
                set.push("an override value that is not valid".to_owned());
            }
            return Ok(Dev { set, ..Dev::NONE });
        }
        Ok(Dev {
            active: true,
            set,
            mended,
            ..dev
        })
    }

    /// What is said where they are in force.
    pub fn in_force(&self) -> Option<String> {
        self.active.then(|| {
            format!(
                "Curved tops developer overrides active: {}. The safety limits these replace were \
                 not verified on a print. Watch the print.",
                self.set.join("; ")
            )
        })
    }

    /// What is said where some are set and none is in force.
    pub fn ignored(&self) -> Option<String> {
        (!self.active && !self.set.is_empty()).then(|| {
            format!(
                "The developer overrides in this project were ignored (Developer mode is off): {}.",
                self.set.join("; ")
            )
        })
    }
}

/// What the head allows a curved top (`CurvedTopsHeadLimits`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadLimits {
    pub head: Option<Arc<Head>>,
    /// How much a surface may rise, in mm: past that the head's body would
    /// meet its high part while the tip prints the low one.
    pub rise: f64,
    /// The steepest slope the nozzle's side clears, in degrees.
    pub slope: f64,
    pub angle_ceiling: f64,
    pub clearance_margin: f64,
    /// What has been printed with it: how much of a rise, how steep, how
    /// deep the nozzle went, and when. 0 where nothing is recorded.
    pub verified_rise: f64,
    pub verified_angle: f64,
    pub verified_contact: f64,
    pub verified_on: String,
    /// Where these come from.
    pub source: String,
    /// Why there are no curved tops with it.
    pub refusal: Option<String>,
    /// What the user has to accept for this head, and whether that is what
    /// is missing.
    pub key: String,
    pub needs_accepting: bool,
}

/// "Curved tops has been checked by a print only on: …"
fn only_on_verified_printers() -> String {
    let models = verified_printers();
    let Some((last, others)) = models.split_last() else {
        return String::new();
    };
    let list = if others.is_empty() {
        (*last).to_owned()
    } else {
        format!("{} and {last}", others.join(", "))
    };
    format!(" Curved tops has been checked by a print only on: {list}.")
}

impl HeadLimits {
    /// Those of the printer of these settings.
    pub fn read(settings: &Settings, dev: &Dev, accepted: &Accepted) -> Result<Self, ConfigError> {
        let model = settings.text("printer_model").unwrap_or_default();
        let own = OwnValues::read(settings)?;
        let head = Head::of(model, own);
        let key = head.as_ref().map_or_else(String::new, |head| {
            let lowest = head.lowest_part();
            format!(
                "{}|{model}|{}|lowest {}|protrusion {}|angle {}|contact {}",
                settings.text("printer_settings_id").unwrap_or_default(),
                head.id,
                if lowest.is_finite() {
                    mm(lowest)
                } else {
                    "-".to_owned()
                },
                mm(own.protrusion),
                deg(own.max_angle),
                mm(own.nozzle_contact),
            )
        });
        let accepted = accepted.any_head || (!key.is_empty() && accepted.heads.contains(&key));
        Ok(HeadLimits {
            key,
            ..Self::of(head, model, dev, accepted)
        })
    }

    fn of(head: Option<Arc<Head>>, model: &str, dev: &Dev, accepted: bool) -> Self {
        let mut out = HeadLimits {
            angle_ceiling: dev.angle_ceiling,
            clearance_margin: dev.clearance_margin,
            ..HeadLimits::default()
        };
        let unverified = dev.active && dev.unverified_head;
        let Some(head) = head else {
            // Never a guess: no data and no values of the user's, no curved
            // tops.
            let mut refusal = format!(
                "EdgeSlicer has no print head clearance data for the printer model \"{model}\". \
                 To use curved tops on this printer, measure how far the nozzle tip stands below \
                 the lowest other part of the print head and enter it as \"Nozzle protrusion\" in \
                 Printer settings > Basic information > Head clearance.{}",
                only_on_verified_printers()
            );
            if unverified && dev.lowest_part <= 0.0 {
                refusal += " The developer override for missing head data needs the lowest head \
                            part above the tip.";
            } else if unverified && dev.lowest_part - dev.clearance_margin <= 0.0 {
                refusal += " The developer override leaves no room: the lowest head part is not \
                            above the clearance margin.";
            } else if unverified {
                // The angle has only the ceiling, and nothing can check
                // the file.
                out.rise = dev.lowest_part - dev.clearance_margin;
                out.slope = dev.angle_ceiling;
                out.source = "no head data: developer override values, not checked".to_owned();
                return out;
            }
            out.refusal = Some(refusal);
            return out;
        };
        out.source = match &head.own {
            Some(own) => format!(
                "{} (nozzle protrusion {} mm from the printer settings)",
                head.name,
                mm(own.protrusion)
            ),
            None if head.calibrated => head.name.clone(),
            None => format!("{} (an estimate, not a measurement)", head.name),
        };
        let lowest = if dev.lowest_part > 0.0 {
            dev.lowest_part
        } else {
            head.lowest_part()
        };
        if lowest.is_finite() {
            out.rise = lowest - dev.clearance_margin;
        }
        out.slope = (head.flank_angle(dev.land_tolerance) - dev.flank_margin)
            .clamp(0.0, dev.angle_ceiling.max(0.0));
        if let Some(own) = &head.own {
            // The user's angle, but never past what the outline or the
            // ceiling allows.
            let wanted = if own.max_angle > 0.0 {
                own.max_angle
            } else if head.generic {
                OWN_AUTO_ANGLE
            } else {
                out.slope
            };
            out.slope = out.slope.min(wanted);
            out.verified_contact = own.nozzle_contact;
            out.verified_on = "your value in the printer settings".to_owned();
        }
        // A head with the user's values in it has no record: what was
        // printed was checked with other numbers.
        let verified = head.verified_for(model).filter(|_| head.own.is_none());
        if let Some(verified) = verified {
            out.verified_rise = verified.rise;
            out.verified_angle = verified.angle;
            out.verified_contact = verified.nozzle_contact;
            out.verified_on.clone_from(&verified.on);
        }
        let name = &head.name;
        out.refusal = if !lowest.is_finite() {
            Some(format!(
                "the print head data for {model} ({name}) has no head parts above the nozzle, so \
                 the room for a curved surface is unknown."
            ))
        } else if out.rise <= 0.0 {
            Some(format!(
                "the print head data for {model} ({name}) leaves no room for a curved surface: \
                 its lowest part is {} mm above the nozzle tip.",
                mm(lowest)
            ))
        } else if out.slope <= 0.0 {
            Some(format!(
                "the nozzle outline in the print head data for {model} ({name}) clears no slope."
            ))
        } else if verified.is_none() && !accepted && !unverified {
            out.needs_accepting = true;
            let why = if head.own.is_some() {
                format!(
                    "the print head values for {model} ({}) have not been checked by a curved \
                     print, and the risk has not been accepted for this printer yet.",
                    out.source
                )
            } else {
                format!(
                    "the print head data for {model} ({name}) is an estimate that no curved print \
                     has checked yet."
                )
            };
            Some(format!(
                "{why} To use curved tops on it anyway, check the values in Printer settings > \
                 Basic information > Head clearance, then press Slice and accept the risk once \
                 for this printer (command line: --curved-tops-accept-unverified).{}",
                only_on_verified_printers()
            ))
        } else {
            None
        };
        if out.refusal.is_none() && verified.is_none() {
            out.source += if accepted {
                ", not checked by a curved print (risk accepted)"
            } else {
                ", no curved print checked it (developer override)"
            };
        }
        out.head = Some(head);
        out
    }

    /// The steepest surface that is curved where the user asks for `asked`.
    pub fn angle(&self, asked: f64) -> f64 {
        (asked.min(self.slope)).clamp(0.0, self.angle_ceiling.max(0.0))
    }
}

/// How far round the nozzle's axis any part of the head reaches that is
/// lower than `height` over its tip; infinite where a part that spans the
/// printer is (`curved_tops_head_reach_mm`).
pub(super) fn reach(head: &Head, height: f64) -> f64 {
    let mut reach = head.nozzle.first().map_or(0.0, |first| first.1);
    for pair in head.nozzle.windows(2) {
        let ((h0, r0), (h1, r1)) = (pair[0], pair[1]);
        if height >= h1 {
            reach = r1;
            continue;
        }
        if height > h0 {
            reach = r0 + (r1 - r0) * (height - h0) / (h1 - h0);
        }
        break;
    }
    for part in head.parts.iter().filter(|part| part.min[2] < height) {
        if part.spans_x {
            return f64::INFINITY;
        }
        for x in [part.min[0], part.max[0]] {
            for y in [part.min[1], part.max[1]] {
                reach = reach.max(x.hypot(y));
            }
        }
    }
    reach
}

/// How deep the nozzle, and nothing else, may go through plastic beside a
/// curved top (`curved_tops_nozzle_tolerance`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NozzleTolerance {
    /// 0 where it may not: also where no print with this head recorded it.
    pub used: f64,
    /// What is said where that is not what the setting asks for.
    pub note: Option<String>,
}

impl NozzleTolerance {
    pub fn read(settings: &Settings, head: &HeadLimits, dev: &Dev) -> Result<Self, ConfigError> {
        let asked = settings.float("curved_tops_nozzle_tolerance")?;
        let asked = asked
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let record = head.verified_contact;
        let over = asked > record + 1e-9;
        if asked <= 0.0 {
            return Ok(Self::default());
        }
        if dev.active && dev.nozzle_tolerance_unrecorded {
            let note = if !over {
                None
            } else if record > 0.0 {
                Some(format!(
                    "Developer override: nozzle contact tolerance {} mm applied, deeper than the \
                     {} mm printed cleanly with this print head.",
                    mm(asked),
                    mm(record)
                ))
            } else {
                Some(format!(
                    "Developer override: nozzle contact tolerance {} mm applied although no \
                     nozzle contact print is recorded for this print head.",
                    mm(asked)
                ))
            };
            return Ok(NozzleTolerance { used: asked, note });
        }
        let note = if record <= 0.0 {
            Some(format!(
                "Nozzle contact tolerance not applied: no contact print recorded for this print \
                 head (the setting asks for {} mm). The nozzle may not pass through printed \
                 material.",
                mm(asked)
            ))
        } else if over {
            Some(format!(
                "Nozzle contact tolerance capped at {} mm, the deepest nozzle contact printed \
                 cleanly with this print head ({}); the setting asks for {} mm.",
                mm(record),
                head.verified_on,
                mm(asked)
            ))
        } else {
            None
        };
        Ok(NozzleTolerance {
            used: asked.min(record),
            note,
        })
    }
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
