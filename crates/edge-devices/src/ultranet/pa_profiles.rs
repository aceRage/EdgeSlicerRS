//! A Bambu Lab printer's own flow dynamics results, "PA Profile" of a slot:
//! its answer to `extrusion_cali_get` (DeviceManager.cpp l.5728).

use serde_json::Value;

/// One result kept on the printer (`PACalibResult`).
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// `cali_idx`: what a slot names it by.
    pub index: i64,
    pub name: String,
    /// The filament it was measured with ("GFA00").
    pub filament: String,
    pub k: f64,
    /// The extruder it is of, where the printer says one.
    pub extruder: Option<i64>,
    /// The second letter of `nozzle_id` ("HS00-0.4"): 'S' standard, 'H'
    /// high flow.
    pub flow: Option<char>,
}

/// The last list, for the nozzle size it was asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profiles {
    /// How many answers there were: a question waits for the next.
    pub answers: u64,
    pub diameter: Option<f64>,
    pub list: Vec<Profile>,
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.trim().parse().ok())
}

impl Profiles {
    /// Takes an answer; one that failed has no list. A result the reference
    /// calls invalid (`check_pa_result_validation`) is left out.
    pub fn read(&mut self, print: &Value) {
        self.answers += 1;
        self.diameter = number(&print["nozzle_diameter"]);
        let failed = print["result"] == "fail";
        self.list = (print["filaments"].as_array().into_iter().flatten())
            .filter(|_| !failed)
            .filter_map(|one| {
                Some(Profile {
                    index: one["cali_idx"].as_i64()?,
                    name: one["name"].as_str()?.to_owned(),
                    filament: one["filament_id"].as_str()?.to_owned(),
                    k: number(&one["k_value"]).filter(|k| (0.0..=10.0).contains(k))?,
                    extruder: one["extruder_id"].as_i64(),
                    flow: one["nozzle_id"].as_str().and_then(|id| id.chars().nth(1)),
                })
            })
            .collect();
    }
}
