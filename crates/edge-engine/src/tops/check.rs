//! The print head against the finished file, where it has curved layers or
//! some laid with Z contouring (GCode.cpp `check_head_clearance`). A file
//! with curved layers in which the head would meet plastic already laid is
//! never given out, unless a developer asked for just that; of a contoured
//! one it is said.

use edge_config::Settings;
use edge_head::Head;
use edge_head::clearance::OwnValues;
use edge_head::collision::{Allowed, Curved, Hit, Kind, Move, Report, check as meets};

use crate::{Failure, Warning};

use super::apply::Block;
use super::limits::{Accepted, Dev, HeadLimits, NozzleTolerance, mm};

/// What a tolerance is let through by, in mm: the plan keeps to it exactly,
/// the map of what is laid only as well as its cells do
/// (`CURVED_TOPS_NOZZLE_TOLERANCE_SLACK_MM`).
const SLACK: f64 = 0.005;
/// The longest straight move an arc is followed in, in mm.
const CHORD: f64 = 0.2;

/// What is said of a file that may be given out, or why it may not be.
pub(crate) fn check(
    text: &[u8],
    plate: &Settings,
    blocks: &[Block],
    accepted: &Accepted,
    contoured: bool,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Warning>, Failure> {
    let Some(first) = blocks.first() else {
        return match contoured {
            true => over_contours(text, plate, cancelled),
            false => Ok(None),
        };
    };
    let settings = &first.settings;
    let model = settings.text("printer_model").unwrap_or_default();
    let names = {
        let names: Vec<&str> = blocks.iter().map(|block| block.name.as_str()).collect();
        names.join(", ")
    };
    let devs = (blocks.iter())
        .map(|block| Dev::read(&block.settings, accepted.developer))
        .collect::<Result<Vec<_>, _>>()?;
    let every = |of: &dyn Fn(&Dev) -> bool| devs.iter().all(|dev| dev.active && of(dev));
    let Some(head) = Head::of(model, OwnValues::read(settings)?) else {
        if every(&|dev| dev.unverified_head) {
            return Ok(Some(Warning::Head(format!(
                "Curved tops (developer override): {names} has a curved top that was NOT checked \
                 for head contacts: there is no print head data for \"{model}\". Do not print it \
                 unattended."
            ))));
        }
        return Err(format!(
            "Curved tops: {} has a curved top but there is no print head data for \"{model}\" to \
             check it against. The G-code was not exported.",
            first.name
        )
        .into());
    };
    let moves = moves(text);
    let laid = moves.iter().filter(|step| step.kind == Kind::Extrude);
    let last = laid.map(|step| step.layer).max().unwrap_or(0);
    // The least any of them allows; none beside layers that are contoured.
    let mut tolerance = f64::INFINITY;
    for (block, dev) in blocks.iter().zip(&devs) {
        let limits = HeadLimits::read(&block.settings, dev, accepted)?;
        tolerance = tolerance.min(NozzleTolerance::read(&block.settings, &limits, dev)?.used);
    }
    if contoured || !tolerance.is_finite() {
        tolerance = 0.0;
    }
    let allowed = Allowed {
        curved: Some(Curved {
            from_layer: last,
            slope: blocks.iter().map(|block| block.slope).fold(0.0, f64::max),
            nozzle_contact: if tolerance > 0.0 {
                tolerance + SLACK
            } else {
                0.0
            },
        }),
        ..Allowed::default()
    };
    let Some(report) = meets(&moves, &head, &allowed, cancelled) else {
        if cancelled() {
            return Err(Box::new(crate::Cancelled));
        }
        // A file with a curved top always lays something: one no move could
        // be read from has not been checked.
        return Err(format!(
            "Curved tops: the moves of {names} could not be read back to check them. The G-code \
             was not exported."
        )
        .into());
    };
    let said = Said {
        report: &report,
        head: &head,
        names: &names,
        model,
        tolerance,
    };
    if report.hits == 0 {
        let within = said.tolerated();
        let active = devs.iter().any(|dev| dev.active);
        if !active && within.is_none() {
            return Ok(None);
        }
        let mut out = match active {
            true => "Curved tops head check (developer overrides active): ".to_owned(),
            false => "Curved tops head check: ".to_owned(),
        };
        out += within.as_deref().unwrap_or("no head contact found.");
        if let Some(nearest) = said.nearest() {
            out = format!("{out} {nearest}");
        }
        return Ok(Some(Warning::Head(out)));
    }
    if every(&|dev| dev.contact_warning_only) {
        return Ok(Some(Warning::Head(said.expected())));
    }
    Err(said.refusal().into())
}

/// Contacts in a file with Z contouring and no curved top.
fn over_contours(
    text: &[u8],
    plate: &Settings,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Warning>, Failure> {
    let model = plate.text("printer_model").unwrap_or_default();
    // No printer the head of which is not known is warned of.
    let Some(head) = Head::of(model, OwnValues::read(plate)?) else {
        return Ok(None);
    };
    let Some(report) = meets(&moves(text), &head, &Allowed::default(), cancelled) else {
        return match cancelled() {
            true => Err(Box::new(crate::Cancelled)),
            false => Ok(None),
        };
    };
    if report.hits == 0 {
        return Ok(None);
    }
    let mut out = format!(
        "Z contouring: {} moves would bring the print head into material that is already printed, \
         up to {} mm deep (head model: {}).",
        report.hits,
        mm(report.deepest),
        head.name
    );
    if !head.calibrated {
        out += " The head model is an estimate, not a measurement.";
    }
    out += &hits(&report, 3);
    out += "\nCheck the preview at these positions, raise Z hop, or lower the Z contouring range.";
    Ok(Some(Warning::Head(out)))
}

/// The first `most` contacts, a line each.
fn hits(report: &Report, most: usize) -> String {
    let line = |hit: &Hit| {
        format!(
            "\nLayer {}, X {} Y {} Z {}: {} during {}, {} mm.",
            hit.layer + 1,
            mm(hit.at[0]),
            mm(hit.at[1]),
            mm(hit.at[2]),
            hit.part,
            if hit.extrudes { "extrusion" } else { "travel" },
            mm(hit.depth)
        )
    };
    report.first.iter().take(most).map(line).collect()
}

struct Said<'a> {
    report: &'a Report,
    head: &'a Head,
    names: &'a str,
    model: &'a str,
    tolerance: f64,
}

impl Said<'_> {
    /// Contacts the tolerance allows, and how they stand beside what has
    /// been printed.
    fn tolerated(&self) -> Option<String> {
        let (moves, deepest) = (self.report.tolerated, self.report.tolerated_deepest);
        if moves == 0 {
            return None;
        }
        let mut out = format!(
            "The nozzle passes up to {} mm through printed material in {moves} moves (nozzle \
             contact tolerance {} mm); no other head part touches in those moves.",
            mm(deepest),
            mm(self.tolerance)
        );
        let (printed, on) = match (&self.head.own, self.head.verified_for(self.model)) {
            (Some(own), _) => (own.nozzle_contact, "your value in the printer settings"),
            (None, Some(verified)) => (verified.nozzle_contact, verified.on.as_str()),
            (None, None) => (0.0, ""),
        };
        if printed <= 0.0 {
            out += " No nozzle contact has been printed with this print head yet (developer \
                    override). Watch the first print.";
        } else if deepest > printed + SLACK {
            out += &format!(
                " That is deeper than has been printed on this printer so far ({} mm, {on}). \
                 Watch the first print.",
                mm(printed)
            );
        }
        Some(out)
    }

    fn nearest(&self) -> Option<String> {
        self.report.nearest.as_ref().map(|near| {
            format!(
                "Nearest head part over the curved layer: {}, {} mm above the printed material \
                 (tip at X {} Y {} Z {}).",
                near.part,
                mm(near.gap),
                mm(near.at[0]),
                mm(near.at[1]),
                mm(near.at[2])
            )
        })
    }

    /// Why the file is not given out.
    fn refusal(&self) -> String {
        let mut out = format!(
            "Curved tops: {} moves would bring the print head into material that is already \
             printed, up to {} mm deep (objects with curved tops: {}; head model: {}).",
            self.report.hits,
            mm(self.report.deepest),
            self.names,
            self.head.name
        );
        if !self.head.calibrated {
            out += " The head model is an estimate, not a measurement.";
        }
        if self.tolerance > 0.0 {
            out += &format!(
                " These are contacts deeper than the nozzle contact tolerance ({} mm) or by a \
                 head part other than the nozzle.",
                mm(self.tolerance)
            );
        }
        if let Some(within) = self.tolerated() {
            out += &format!(" Besides those: {within}");
        }
        out += &hits(self.report, 3);
        out + "\nThe G-code was not exported. Turn curved tops off for this object, or lower its \
               maximum angle or its number of curved layers."
    }

    /// A contact a developer asked to be warned of only.
    fn expected(&self) -> String {
        let mut out = format!(
            "EXPECTED CONTACT - do not print unattended. Curved tops (developer override, contact \
             is a warning only): {} moves bring the print head into material that is already \
             printed, up to {} mm deep (objects: {}; head model: {}). The G-code WAS exported.",
            self.report.hits,
            mm(self.report.deepest),
            self.names,
            self.head.name
        );
        let touched = self.report.parts.iter().filter(|part| part.moves > 0);
        let told: Vec<(bool, String)> = (touched)
            .map(|part| {
                let said = format!(
                    "{}: {} moves, up to {} mm",
                    part.part,
                    part.moves,
                    mm(part.deepest)
                );
                (&*part.part == "nozzle tip", said)
            })
            .collect();
        let list = |tip: bool| -> String {
            let those = told.iter().filter(|(is, _)| tip || !is);
            those
                .map(|(_, said)| said.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        };
        out += &format!("\nBy head part: {}.", list(true));
        out += &match list(false) {
            others if others.is_empty() => {
                "\nOnly the nozzle tip touched; no other head part did.".to_owned()
            }
            others => format!("\nNOT ONLY THE NOZZLE TIP: other head parts touched too: {others}."),
        };
        if let Some(within) = self.tolerated() {
            out += &format!("\nBesides those: {within}");
        }
        out += &hits(self.report, 5);
        if let Some(nearest) = self.nearest() {
            out += &format!("\n{nearest}");
        }
        out
    }
}

/// The moves of a file, from its first layer on. Arcs are followed in short
/// straight moves.
pub(super) fn moves(text: &[u8]) -> Vec<Move> {
    let mut out: Vec<Move> = Vec::new();
    let mut at = [0.0f64; 3];
    let mut fed = 0.0f64;
    let (mut apart, mut fed_apart) = (false, false);
    let mut layer: Option<u32> = None;
    let mut width = 0.0;
    let (mut irons, mut wipes) = (false, false);
    for line in text.split(|byte| *byte == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        let line = line.trim();
        if let Some(said) = line.strip_prefix(';') {
            let said = said.trim();
            if said == "LAYER_CHANGE" || said == "CHANGE_LAYER" {
                layer = Some(layer.map_or(0, |layer| layer + 1));
            } else if let Some(role) = after(said, &["TYPE:", "FEATURE:"]) {
                irons = role == "Ironing";
            } else if let Some(wide) = after(said, &["WIDTH:", "LINE_WIDTH:"]) {
                width = wide.parse().unwrap_or(width);
            } else if said == "WIPE_START" {
                wipes = true;
            } else if said == "WIPE_END" {
                wipes = false;
            }
            continue;
        }
        let code = line.split(';').next().unwrap_or_default();
        let mut words = code.split_ascii_whitespace();
        let Some(command) = words.next() else {
            continue;
        };
        let mut to = [None; 3];
        let (mut e, mut off, mut radius) = (None, [0.0; 2], None);
        for word in words {
            let (letter, value) = (word.as_bytes()[0], word.get(1..).unwrap_or_default());
            let Ok(value) = value.parse::<f64>() else {
                continue;
            };
            match letter.to_ascii_uppercase() {
                b'X' => to[0] = Some(value),
                b'Y' => to[1] = Some(value),
                b'Z' => to[2] = Some(value),
                b'E' => e = Some(value),
                b'I' => off[0] = value,
                b'J' => off[1] = value,
                b'R' => radius = Some(value),
                _ => {}
            }
        }
        let arc = match command {
            "G90" => {
                (apart, fed_apart) = (false, false);
                continue;
            }
            "G91" => {
                (apart, fed_apart) = (true, true);
                continue;
            }
            "M82" => {
                fed_apart = false;
                continue;
            }
            "M83" => {
                fed_apart = true;
                continue;
            }
            "G92" => {
                fed = e.unwrap_or(fed);
                for (at, to) in at.iter_mut().zip(to) {
                    *at = to.unwrap_or(*at);
                }
                continue;
            }
            "G0" | "G1" => None,
            "G2" => Some(true),
            "G3" => Some(false),
            _ => continue,
        };
        let from = at;
        for (at, to) in at.iter_mut().zip(to) {
            match to {
                Some(to) if apart => *at += to,
                Some(to) => *at = to,
                None => {}
            }
        }
        let feeds = match e {
            Some(e) if fed_apart => e,
            Some(e) => e - std::mem::replace(&mut fed, e),
            None => 0.0,
        };
        let goes = from != at || arc.is_some();
        let Some(layer) = layer.filter(|_| goes) else {
            continue;
        };
        let kind = match feeds {
            feeds if feeds > 0.0 && irons => Kind::Iron,
            feeds if feeds > 0.0 => Kind::Extrude,
            feeds if feeds < 0.0 || wipes => Kind::Wipe,
            _ => Kind::Travel,
        };
        if out.is_empty() {
            // Where the first layer finds the head.
            out.push(Move {
                kind: Kind::Travel,
                to: from,
                width,
                layer,
            });
        }
        let mut go = |to: [f64; 3]| {
            out.push(Move {
                kind,
                to,
                width,
                layer,
            });
        };
        if let Some(clockwise) = arc {
            along(from, at, off, radius, clockwise, &mut go);
        }
        go(at);
    }
    out
}

fn after<'a>(said: &'a str, tags: &[&str]) -> Option<&'a str> {
    tags.iter()
        .find_map(|tag| said.strip_prefix(tag))
        .map(str::trim)
}

/// The points along an arc but its last.
fn along(
    from: [f64; 3],
    to: [f64; 3],
    off: [f64; 2],
    radius: Option<f64>,
    clockwise: bool,
    go: &mut impl FnMut([f64; 3]),
) {
    use std::f64::consts::TAU;
    let by = [to[0] - from[0], to[1] - from[1]];
    let middle = match radius {
        // The middle at that distance from both ends: left of the way for a
        // short arc against the clock.
        Some(radius) => {
            let across = by[0].hypot(by[1]);
            if across < 1e-9 {
                return;
            }
            let high = (radius * radius - 0.25 * across * across).max(0.0).sqrt();
            let side = if clockwise == (radius < 0.0) {
                high
            } else {
                -high
            };
            [
                from[0] + 0.5 * by[0] - side * by[1] / across,
                from[1] + 0.5 * by[1] + side * by[0] / across,
            ]
        }
        None => [from[0] + off[0], from[1] + off[1]],
    };
    let angle = |at: [f64; 3]| (at[1] - middle[1]).atan2(at[0] - middle[0]);
    let round = (from[0] - middle[0]).hypot(from[1] - middle[1]);
    let start = angle(from);
    let mut sweep = angle(to) - start;
    if clockwise {
        sweep = -sweep;
    }
    // Back to where it began is once round.
    if sweep <= 1e-9 {
        sweep += TAU;
    }
    let steps = (round * sweep / CHORD).ceil().clamp(1.0, 1e5);
    for step in 1..steps as usize {
        let share = step as f64 / steps;
        let turned = share * if clockwise { -sweep } else { sweep };
        go([
            middle[0] + round * (start + turned).cos(),
            middle[1] + round * (start + turned).sin(),
            from[2] + share * (to[2] - from[2]),
        ]);
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
