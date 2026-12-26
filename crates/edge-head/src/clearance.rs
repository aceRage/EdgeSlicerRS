//! What is known of a print head's shape round the tip of its nozzle, and
//! so what it can pass over and beside (the reference's HeadClearance.cpp;
//! the files are its `resources/head_clearance`, after PancakeSlicer's head
//! envelopes, AGPL-3.0).
//!
//! Where nothing is known there is no head: no guess is made in its place.

use std::sync::{Arc, LazyLock};

use edge_config::{ConfigError, Settings};
use serde_json::Value;

/// A box of the head, in mm from the nozzle's tip.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub name: String,
    pub min: [f64; 3],
    pub max: [f64; 3],
    /// It reaches over the whole printer in x (a gantry).
    pub spans_x: bool,
    pub estimated: bool,
}

/// What has been printed curved with a head, and on which printers.
#[derive(Clone, Debug, PartialEq)]
pub struct Verified {
    pub printer_models: Vec<String>,
    pub rise: f64,
    pub angle: f64,
    /// How deep the nozzle went through printed plastic in a clean print;
    /// 0 where that is not recorded.
    pub nozzle_contact: f64,
    pub on: String,
}

/// A print head: the nozzle's outline, and boxes for the rest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    pub id: String,
    pub name: String,
    pub source: String,
    pub printer_models: Vec<String>,
    pub calibrated: bool,
    /// How wide the nozzle is at each height over its tip: (height, radius).
    pub nozzle: Vec<(f64, f64)>,
    pub parts: Vec<Part>,
    pub verified: Option<Verified>,
    /// Set where the user's own values from the printer preset are in it.
    pub own: Option<OwnValues>,
    /// Its nozzle's outline is the common one, for want of a file.
    pub generic: bool,
}

/// What the user said of the head in the printer preset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OwnValues {
    /// How far the nozzle sticks out of the head (`head_nozzle_protrusion`);
    /// 0 where nothing is said.
    pub protrusion: f64,
    /// The steepest surface it may follow; 0 where that is left open.
    pub max_angle: f64,
    /// `head_nozzle_contact_record`.
    pub nozzle_contact: f64,
    /// How far the head reaches round the nozzle.
    pub radius: f64,
}

impl OwnValues {
    /// Those of a printer's settings (`head_user_values`).
    pub fn read(settings: &Settings) -> Result<Self, ConfigError> {
        let number = |key: &str| -> Result<f64, ConfigError> {
            Ok((settings.float(key)?)
                .filter(|n| n.is_finite())
                .unwrap_or(0.0))
        };
        let radius = [
            number("extruder_clearance_max_radius")?,
            number("extruder_clearance_radius")?,
        ];
        Ok(OwnValues {
            protrusion: number("head_nozzle_protrusion")?.max(0.0),
            max_angle: number("head_max_surface_angle")?.max(0.0),
            nozzle_contact: number("head_nozzle_contact_record")?.clamp(0.0, 1.0),
            radius: radius.into_iter().find(|r| *r > 0.0).unwrap_or(40.0),
        })
    }
}

impl Head {
    /// How high over the tip the nozzle's underside is at `r` from its axis;
    /// infinite beyond its outline.
    pub fn underside(&self, r: f64) -> f64 {
        let r = r.abs();
        let Some(first) = self.nozzle.first() else {
            return f64::INFINITY;
        };
        if r <= first.1 {
            return 0.0;
        }
        for pair in self.nozzle.windows(2) {
            let ((h0, r0), (h1, r1)) = (pair[0], pair[1]);
            if r <= r1 {
                return if r1 - r0 < 1e-9 {
                    h0
                } else {
                    h0 + (h1 - h0) * (r - r0) / (r1 - r0)
                };
            }
        }
        f64::INFINITY
    }

    /// The widest the nozzle's outline goes.
    pub fn nozzle_radius(&self) -> f64 {
        self.nozzle.last().map_or(0.0, |last| last.1)
    }

    /// How high the lowest of the head's other parts is over the tip.
    pub fn lowest_part(&self) -> f64 {
        (self.parts.iter().map(|part| part.min[2])).fold(f64::INFINITY, f64::min)
    }

    /// The steepest slope, in degrees, the nozzle's side clears, its
    /// outline up to `land` over the tip left out.
    pub fn flank_angle(&self, land: f64) -> f64 {
        let Some(first) = self.nozzle.first() else {
            return 0.0;
        };
        (self.nozzle.iter())
            .filter(|(h, r)| *h > land && r - first.1 > 0.0)
            .map(|(h, r)| h.atan2(r - first.1).to_degrees())
            .fold(90.0, f64::min)
    }

    pub fn is_of(&self, printer_model: &str) -> bool {
        !printer_model.is_empty() && self.printer_models.iter().any(|m| m == printer_model)
    }

    /// What has been printed curved with it on this printer.
    pub fn verified_for(&self, printer_model: &str) -> Option<&Verified> {
        self.verified.as_ref().filter(|v| {
            self.is_of(printer_model) && v.printer_models.iter().any(|m| m == printer_model)
        })
    }

    /// Reads one of the files (`parse_head_clearance_json`): everything
    /// that is wrong with one is an error, none is mended.
    pub fn read(json: &str) -> Result<Head, String> {
        let root: Value = serde_json::from_str(json).map_err(|_| "not a JSON object")?;
        if !root.is_object() {
            return Err("not a JSON object".to_owned());
        }
        let text = |of: &Value, key: &str| of[key].as_str().unwrap_or_default().to_owned();
        let texts = |of: &Value| -> Vec<String> {
            (of.as_array().into_iter().flatten())
                .filter_map(|m| m.as_str().filter(|m| !m.is_empty()))
                .map(str::to_owned)
                .collect()
        };
        if text(&root, "schema") != SCHEMA {
            return Err(format!("schema is not {SCHEMA}"));
        }
        let id = text(&root, "id");
        if id.is_empty() {
            return Err("missing id".to_owned());
        }
        let wrong = |what: &str| Err(format!("{id}: {what}"));
        if !root["printer_models"].is_array() {
            return wrong("missing printer_models");
        }
        let mut head = Head {
            name: root["name"].as_str().unwrap_or(&id).to_owned(),
            source: text(&root, "source"),
            printer_models: texts(&root["printer_models"]),
            calibrated: root["calibrated"].as_bool().unwrap_or(false),
            id: id.clone(),
            ..Head::default()
        };
        if !root["nozzle"].is_object() {
            return wrong("missing nozzle");
        }
        let outline = root["nozzle"]["profile"].as_array();
        let Some(outline) = outline.filter(|outline| !outline.is_empty()) else {
            return wrong("nozzle.profile must be a non-empty array of [height, radius]");
        };
        for point in outline {
            let Some([h, r]) = numbers(point) else {
                return wrong("nozzle.profile entries must be [height, radius]");
            };
            if !(r > 0.0 && h >= 0.0) {
                return wrong("nozzle.profile needs height >= 0 and radius > 0");
            }
            match head.nozzle.last() {
                Some(last) if h <= last.0 => return wrong("nozzle.profile heights must increase"),
                Some(last) if r < last.1 => {
                    return wrong("nozzle.profile radii must not decrease");
                }
                None if h != 0.0 => {
                    return wrong("nozzle.profile must start at height 0 (the tip)");
                }
                _ => head.nozzle.push((h, r)),
            }
        }
        if !root["boxes"].is_null() && !root["boxes"].is_array() {
            return wrong("boxes must be an array");
        }
        for part in root["boxes"].as_array().into_iter().flatten() {
            let (Some(min), Some(max)) = (numbers(&part["min"]), numbers(&part["max"])) else {
                return wrong("every box needs min and max as [x, y, z]");
            };
            let part = Part {
                name: part["name"].as_str().unwrap_or("box").to_owned(),
                min,
                max,
                spans_x: part["spans_x"].as_bool().unwrap_or(false),
                estimated: part["estimated"].as_bool().unwrap_or(false),
            };
            if part.min[2] <= 0.0 {
                return wrong(&format!(
                    "box '{}' reaches the tip plane; the nozzle profile owns z <= 0",
                    part.name
                ));
            }
            // One that spans the printer says nothing of x.
            if (usize::from(part.spans_x)..3).any(|c| part.max[c] <= part.min[c]) {
                return wrong(&format!("box '{}' has an empty extent", part.name));
            }
            head.parts.push(part);
        }
        let curved = &root["curved_tops"];
        if !curved.is_null() {
            if !curved.is_object() {
                return wrong("curved_tops must be an object");
            }
            let models = &curved["verified_printer_models"];
            if !models.is_null() && !models.is_array() {
                return wrong("curved_tops.verified_printer_models must be an array");
            }
            let number = |key: &str| curved[key].as_f64().unwrap_or(0.0);
            let verified = Verified {
                printer_models: texts(models),
                rise: number("verified_rise_mm"),
                angle: number("verified_angle_deg"),
                nozzle_contact: number("verified_nozzle_contact_mm").max(0.0),
                on: text(curved, "verified_on"),
            };
            let said = verified.rise > 0.0 && verified.angle > 0.0;
            if !said || verified.printer_models.is_empty() {
                return wrong(
                    "curved_tops needs verified_printer_models, verified_rise_mm > 0 and \
                     verified_angle_deg > 0",
                );
            }
            if let Some(model) = verified.printer_models.iter().find(|m| !head.is_of(m)) {
                return wrong(&format!(
                    "curved_tops.verified_printer_models lists '{model}', which printer_models \
                     does not"
                ));
            }
            head.verified = Some(verified);
        }
        Ok(head)
    }

    /// The head with the user's own values in it, which count before the
    /// file's estimates; what was printed with the file's head says nothing
    /// of it (`head_with_user_values`).
    fn with(file: Option<&Head>, printer_model: &str, own: OwnValues) -> Head {
        let low = own.protrusion;
        let radius = own.radius.max(5.0);
        let body = Part {
            name: "print head body (your nozzle protrusion)".to_owned(),
            min: [-radius, -radius, low],
            max: [radius, radius, low + 100.0],
            spans_x: false,
            estimated: false,
        };
        let mut head = if let Some(file) = file {
            let mut head = file.clone();
            head.id += "+user";
            head.name += ", with your nozzle protrusion";
            head.source += " Nozzle protrusion from the printer settings (the user's value).";
            for part in &mut head.parts {
                if part.estimated && part.min[2] < low {
                    // A measurement counts before an estimate below it.
                    let height = (part.max[2] - part.min[2]).max(0.1);
                    part.min[2] = low;
                    part.max[2] = part.max[2].max(low + height);
                }
            }
            if head.parts.iter().all(|part| part.min[2] > low) {
                head.parts.insert(0, body);
            }
            head
        } else {
            let model = Some(printer_model).filter(|model| !model.is_empty());
            Head {
                id: "user-head".to_owned(),
                name: format!("your head values for {}", model.unwrap_or("this printer")),
                source: "Printer settings: nozzle protrusion entered by the user; generic \
                         nozzle outline."
                    .to_owned(),
                printer_models: model.map(str::to_owned).into_iter().collect(),
                // The common brass nozzle.
                nozzle: vec![(0.0, 0.5), (1.0, 1.3), (2.0, 2.1), (4.0, 3.5)],
                parts: vec![body],
                generic: true,
                ..Head::default()
            }
        };
        head.calibrated = false;
        head.verified = None;
        head.own = Some(own);
        head
    }

    /// The head of a printer: the file that lists it, with what the preset
    /// says of it (`resolve_head_clearance`). None where neither knows.
    pub fn of(printer_model: &str, own: OwnValues) -> Option<Arc<Head>> {
        let file = SHIPPED.iter().find(|head| head.is_of(printer_model));
        if own.protrusion > 0.0 {
            let file = file.map(Arc::as_ref);
            Some(Arc::new(Head::with(file, printer_model, own)))
        } else {
            file.cloned()
        }
    }
}

/// The printers a curved top has been printed on, by name.
pub fn verified_printers() -> Vec<&'static str> {
    let mut models: Vec<&str> = (SHIPPED.iter())
        .filter_map(|head| Some((head, head.verified.as_ref()?)))
        .flat_map(|(head, v)| v.printer_models.iter().filter(|m| head.is_of(m)))
        .map(String::as_str)
        .collect();
    models.sort_unstable();
    models.dedup();
    models
}

/// As many numbers as asked for, and nothing else.
fn numbers<const N: usize>(of: &Value) -> Option<[f64; N]> {
    let of = of.as_array().filter(|of| of.len() == N)?;
    let numbers: Option<Vec<f64>> = of.iter().map(Value::as_f64).collect();
    numbers?.try_into().ok()
}

const SCHEMA: &str = "edgeslicer.head_clearance.v1";

/// The files, in the order of their names: the first that lists a printer
/// is its head.
const FILES: [(&str, &str); 4] = [
    ("bambu-h2d", include_str!("../heads/bambu-h2d.json")),
    ("bambu-x1", include_str!("../heads/bambu-x1.json")),
    (
        "elegoo-centauri-carbon",
        include_str!("../heads/elegoo-centauri-carbon.json"),
    ),
    ("snapmaker-u1", include_str!("../heads/snapmaker-u1.json")),
];

static SHIPPED: LazyLock<Vec<Arc<Head>>> = LazyLock::new(|| {
    (FILES.iter())
        .filter_map(|(_, json)| Head::read(json).ok().map(Arc::new))
        .collect()
});

#[cfg(test)]
#[path = "clearance_tests.rs"]
mod tests;
