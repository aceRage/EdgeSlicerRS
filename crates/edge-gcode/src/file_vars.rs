//! What templates are told of the file and of the filament laid so far:
//! the time, the model's name, the ground the bed's mesh is probed on, the
//! plastic each filament has laid (`extruded_volume`, `extruded_weight`) and
//! how far it is pulled back (`e_retracted`, `e_restart_extra`), which a
//! template may also set.
//!
//! Ported from GCode.cpp (`PlaceholderParserIntegration`,
//! `placeholder_parser_process`, `_do_export`), PlaceholderParser.cpp
//! (`update_timestamp`), PrintBase.cpp (`update_object_placeholders`) and
//! Extruder.cpp (`set_retracted`, `extruded_volume`).

use edge_geom::Point2;
use edge_template::{TemplateError, Value, Variables};

use crate::{GcodeError, ObjectLabel, Writer};

/// The entries `e_retracted` and `e_restart_extra` have, whatever is printed
/// with (libslic3r.h `MAXIMUM_EXTRUDER_NUMBER`).
const EXTRUDERS: usize = 64;

/// The lists a template may set (`output_config`).
const OUTPUTS: [&str; 2] = ["e_retracted", "e_restart_extra"];

/// What a template that names any of these is told anew each time.
const LIVE: [&str; 4] = [
    "e_retracted",
    "e_restart_extra",
    "extruded_volume",
    "extruded_weight",
];

/// What of a template's own doing outlasts it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keep {
    /// The filaments' retraction, where it sets that.
    Outputs,
    /// Everything it sets.
    All,
}

/// `year`, `month`, `day`, `hour`, `minute`, `second` and `timestamp`, from
/// the time the file says it was made at (`2026-11-10 at 07:21:37`), in the
/// same time zone as there: UTC, where the reference's are the computer's
/// own time.
pub(crate) fn time(variables: &mut Variables, made: &str) {
    let numbers: Vec<i64> = (made.split(|c: char| !c.is_ascii_digit()))
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    let &[year, month, day, hour, minute, second] = numbers.as_slice() else {
        return;
    };
    for (name, number) in [
        ("year", year),
        ("month", month),
        ("day", day),
        ("hour", hour),
        ("minute", minute),
        ("second", second),
    ] {
        variables.set(name, Value::Int(number));
    }
    variables.set(
        "timestamp",
        Value::text(format!(
            "{year}{month:02}{day:02}-{hour:02}{minute:02}{second:02}"
        )),
    );
}

/// How many objects and copies are on the plate, and the file's name, which
/// is the first object's without what follows its last dot. Nothing where
/// the copies are not known.
pub(crate) fn copies(variables: &mut Variables, labels: &[ObjectLabel]) {
    let Some(first) = labels.first() else {
        return;
    };
    let objects = labels.iter().filter(|label| label.copy == 0).count();
    variables.set("num_objects", Value::Int(objects as i64));
    variables.set("num_instances", Value::Int(labels.len() as i64));
    if first.name.is_empty() {
        return;
    }
    variables.set("first_object_name", Value::text(&first.name));
    let file = first.name.rsplit('/').next().unwrap_or_default();
    let base = file.rsplit_once('.').map_or(file, |(base, _)| base);
    variables.set("input_filename_base", Value::text(base));
    variables.set("input_filename", Value::text(format!("{base}.gcode")));
}

/// The part of the bed to probe, `first_layer` (min x, min y, max x, max y)
/// and `adaptive_bed_mesh_margin` round it held to what the probe reaches,
/// and how many points at `bed_mesh_probe_distance` that takes.
pub(crate) fn bed_mesh(variables: &mut Variables, first_layer: [f64; 4]) {
    let point = |name: &str, other: f64| -> [f64; 2] {
        let text = match variables.list(name) {
            Some(both) => (both.iter().map(Value::to_string))
                .collect::<Vec<_>>()
                .join(","),
            None => (variables.value(name)).map_or(String::new(), |value| value.to_string()),
        };
        let mut both = text.split([',', 'x']).map(|part| part.trim().parse());
        match (both.next(), both.next()) {
            (Some(Ok(x)), Some(Ok(y))) => [x, y],
            _ => [other; 2],
        }
    };
    let least = point("bed_mesh_min", -99999.0);
    let most = point("bed_mesh_max", 99999.0);
    let apart = point("bed_mesh_probe_distance", 50.0);
    let margin = (variables.value("adaptive_bed_mesh_margin"))
        .and_then(|value| value.to_string().trim().parse::<f64>().ok())
        .unwrap_or(0.0);
    let from = [0, 1].map(|axis| least[axis].max(first_layer[axis] - margin));
    let to = [0, 1].map(|axis| most[axis].min(first_layer[axis + 2] + margin));
    // Points, not the stretches between them.
    let mut points = [0, 1].map(|axis| {
        let stretches = ((to[axis] - from[axis]) / apart[axis].max(1.0)).ceil();
        (stretches as i64 + 1).max(3)
    });
    // Three points each way at the least, so never the six or fewer the
    // reference keeps "lagrange" for; Klipper's bicubic needs four.
    let algorithm = if points[0] * points[1] <= 6 {
        "lagrange"
    } else {
        "bicubic"
    };
    let klipper = (variables.value("gcode_flavor"))
        .is_some_and(|flavor| flavor.to_string().trim() == "klipper");
    if algorithm == "bicubic" && klipper {
        points = points.map(|count| count.max(4));
    }
    let pair = |[x, y]: [f64; 2]| vec![Value::Float(x), Value::Float(y)];
    variables.set_list("adaptive_bed_mesh_min", pair(from));
    variables.set_list("adaptive_bed_mesh_max", pair(to));
    variables.set_list(
        "bed_mesh_probe_count",
        points.map(Value::Int).into_iter().collect(),
    );
    variables.set("bed_mesh_algo", Value::text(algorithm));
}

impl Writer<'_> {
    /// Fills in one of the profile's templates, told how things stand with
    /// the filaments, and takes up the retraction it says it left them with.
    pub(crate) fn filled(
        &mut self,
        name: &'static str,
        template: &str,
        keep: Keep,
    ) -> Result<String, GcodeError> {
        // The change G-code is told by its change.
        let place = name != "change_filament_gcode"
            && ["position", "zhop"]
                .iter()
                .any(|told| template.contains(told));
        let told = self.place();
        if place {
            self.tell_place(told);
        }
        let live = LIVE.iter().any(|live| template.contains(live));
        if live {
            self.tell_filaments();
        }
        let text = match keep {
            Keep::Outputs => edge_template::expand_outputs(
                template,
                &mut self.variables,
                &["position", OUTPUTS[0], OUTPUTS[1]],
            ),
            Keep::All => edge_template::expand_mut(template, &mut self.variables),
        };
        let text = text.map_err(|source| GcodeError::Template { name, source })?;
        if live {
            self.hear_filaments()
                .map_err(|source| GcodeError::Template { name, source })?;
        }
        if place {
            self.hear_place(told)
                .map_err(|source| GcodeError::Template { name, source })?;
        }
        Ok(text)
    }

    /// Where the writer has the nozzle, in the file's coordinates: 0, 0, 0
    /// before the first move, and where it was before a template that moves
    /// the head by itself (`GCodeWriter::get_position`).
    pub(crate) fn place(&self) -> [f64; 3] {
        let [x, y, z] = self.state.last_place;
        let [x, y] = match self.state.position {
            Some(at) => [self.gcode_x(at), self.gcode_y(at)],
            None => [x, y],
        };
        [x, y, self.state.height.unwrap_or(z)]
    }

    /// `position`, and in `zhop` how much of its height is a lift.
    fn tell_place(&mut self, at: [f64; 3]) {
        self.variables
            .set_list("position", at.map(Value::Float).into());
        let nominal = self.state.z + self.z_offset;
        let lift = match self.state.height {
            Some(height) => (height - nominal).max(0.0),
            None => 0.0,
        };
        self.variables.set("zhop", Value::Float(lift));
    }

    /// Takes up where the template says it left the nozzle.
    fn hear_place(&mut self, told: [f64; 3]) -> Result<(), TemplateError> {
        let list = self.variables.list("position").unwrap_or(&[]);
        let read: Option<Vec<f64>> = (list.iter())
            .map(|value| value.to_string().trim().parse().ok())
            .collect();
        let Some(&[x, y, z]) = read.as_deref() else {
            return Err(TemplateError {
                line: 1,
                message: "\"position\" must stay a list of three numbers".to_owned(),
            });
        };
        let same = (told.iter().zip([x, y, z])).all(|(a, b)| (a - b).abs() < 1e-6);
        if !same {
            let offset = self.settings.extruder_offset;
            self.state.position = Some(Point2 {
                x: edge_geom::scaled(x + offset[0]),
                y: edge_geom::scaled(y + offset[1]),
            });
            self.state.height = Some(z);
        }
        Ok(())
    }

    /// How far each filament is pulled back and what is pushed on more with
    /// it: with one nozzle for all of them, the one retraction.
    fn retractions(&self) -> Vec<(f64, f64)> {
        let state = &self.state;
        let now = match state.retracted {
            true => (state.retracted_length, state.restart_extra),
            false => (0.0, 0.0),
        };
        (state.parked.iter().enumerate())
            .map(|(filament, (retracted, length, extra))| {
                if filament == state.tool || self.settings.single_nozzle {
                    now
                } else if *retracted {
                    (*length, *extra)
                } else {
                    (0.0, 0.0)
                }
            })
            .collect()
    }

    /// `update_from_gcodewriter`.
    ///
    /// The plastic is the reference's count, which leaves out what the prime
    /// tower takes and what the printer's own G-code feeds. On one nozzle
    /// for several filaments it also leaves out what is pulled back at that
    /// moment ("FIXME" in Extruder.cpp `used_filament`), as if it had not
    /// been laid; not copied.
    fn tell_filaments(&mut self) {
        let laid: Vec<[f64; 2]> = (self.state.used.iter().zip(&self.state.apart))
            .zip(self.all)
            .map(|((used, apart), filament)| {
                let volume = used.1 - apart.1;
                let density = filament.filament_density.unwrap_or(0.0);
                [volume, volume * density * 0.001]
            })
            .collect();
        for (at, each, all) in [
            (0, "extruded_volume", "extruded_volume_total"),
            (1, "extruded_weight", "extruded_weight_total"),
        ] {
            let list: Vec<f64> = laid.iter().map(|laid| laid[at]).collect();
            let total = list.iter().fold(0.0, |sum, one| sum + one);
            self.variables
                .set_list(each, list.into_iter().map(Value::Float).collect());
            self.variables.set(all, Value::Float(total));
        }
        // Two nozzles that each hold one of several filaments are kept
        // count of apart (`two_nozzles`): not known by filament.
        if self.settings.plate.nozzles.is_some() {
            return;
        }
        let mut lists = [
            vec![Value::Float(0.0); EXTRUDERS],
            vec![Value::Float(0.0); EXTRUDERS],
        ];
        for (filament, (length, extra)) in self.retractions().into_iter().enumerate() {
            if filament < EXTRUDERS {
                lists[0][filament] = Value::Float(length);
                lists[1][filament] = Value::Float(extra);
            }
        }
        for (name, list) in OUTPUTS.into_iter().zip(lists) {
            self.variables.set_list(name, list);
        }
    }

    /// Takes up what the template set of `e_retracted` and
    /// `e_restart_extra` (Extruder.cpp `set_retracted`).
    fn hear_filaments(&mut self) -> Result<(), TemplateError> {
        if self.settings.plate.nozzles.is_some() {
            return Ok(());
        }
        let wrong = |message: String| TemplateError { line: 1, message };
        let read = |name: &str| -> Result<Vec<f64>, TemplateError> {
            let list = self.variables.list(name).unwrap_or(&[]);
            if list.len() != EXTRUDERS {
                return Err(wrong(format!("\"{name}\" must not be resized")));
            }
            (list.iter())
                .map(|value| match value.to_string().trim().parse::<f64>() {
                    Ok(number) if number >= -1e-4 => Ok(number),
                    _ => Err(wrong(format!(
                        "\"{name}\" is set to {value}, not a length of 0 mm or more"
                    ))),
                })
                .collect()
        };
        let (lengths, extras) = (read(OUTPUTS[0])?, read(OUTPUTS[1])?);
        for (filament, (length, extra)) in self.retractions().into_iter().enumerate() {
            let (Some(&asked), Some(&more)) = (lengths.get(filament), extras.get(filament)) else {
                break;
            };
            if (asked - length).abs() < 1e-4 && (more - extra).abs() < 1e-4 {
                continue;
            }
            let state = &mut self.state;
            let set = match asked > 1e-4 {
                true => (true, asked, if more < 1e-4 { 0.0 } else { more }),
                false => (false, 0.0, 0.0),
            };
            if filament == state.tool || self.settings.single_nozzle {
                (state.retracted, state.retracted_length, state.restart_extra) = set;
            } else {
                state.parked[filament] = set;
            }
            state.retraction_set = true;
        }
        Ok(())
    }
}
