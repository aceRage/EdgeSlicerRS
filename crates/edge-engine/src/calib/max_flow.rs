//! "Max flowrate": the numbers of one test, and what is made of its result
//! (src/libslic3r/MaxFlowTest.cpp). The test is a wall of one line, printed
//! as a vase, whose flow rises with the height; where the wall starts to
//! fail is the most the filament flows at that layer height, which goes
//! into the filament as a row of its flow by layer height.

use edge_config::{Settings, Value, variants::Flow};
use edge_gcode::FlowTable;

use super::{
    Failure, bed_box, filament_number, first_number, line_mm3_per_mm, nozzle_diameter, width,
    written,
};

/// The model's width, its straights along it, and its height, mm.
const MODEL_WIDTH: f64 = 180.0;
const STRAIGHT: f64 = 140.0;
const MODEL_HEIGHT: f64 = 280.0;

/// Taken off the flow a wall fails at, in percent: "the first bad
/// millimetre is easy to miss, and spools, temperature and long prints
/// vary".
pub const DEFAULT_MARGIN: f64 = 10.0;

/// One test (`MaxFlowTest`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaxFlowTest {
    pub nozzle_diameter: f64,
    pub layer_height: f64,
    pub line_width: f64,
    /// The plastic of a mm of the wall, with the flow ratios: what turns a
    /// flow into a speed.
    pub mm3_per_mm: f64,
    /// As asked for, mm³/s; the step for each mm of height.
    pub start: f64,
    pub end: f64,
    pub step: f64,
    /// The most the printer reaches with this wall, mm³/s; 0 is not known.
    pub reachable: f64,
    /// The tower's, mm.
    pub height: f64,
    /// It ends where the printer reaches its limit, before `end`.
    pub capped: bool,
}

impl MaxFlowTest {
    /// The outer wall's speed at a height, in whole mm/s as the G-code sets
    /// it (GCode.cpp `process_layer`).
    pub fn speed_at(&self, z: f64) -> f64 {
        if self.mm3_per_mm > 0.0 {
            (self.start / self.mm3_per_mm + z * (self.step / self.mm3_per_mm)).round()
        } else {
            0.0
        }
    }

    pub fn flow_at(&self, z: f64) -> f64 {
        self.speed_at(z) * self.mm3_per_mm
    }

    /// Of the last full layer: a vase fades the flow of the very last out.
    pub fn top_flow(&self) -> f64 {
        self.flow_at((self.height - self.layer_height).max(0.0))
    }

    pub fn valid(&self) -> bool {
        self.mm3_per_mm > 0.0 && self.start > 0.0 && self.step > 0.0 && self.height > 0.0
    }
}

/// The nozzle a test is printed with.
pub fn nozzle(settings: &Settings) -> Result<f64, Failure> {
    let nozzle = nozzle_diameter(settings)?;
    Ok(if nozzle > 0.0 { nozzle } else { 0.4 })
}

/// The layer height a test is printed in where none is set, and the
/// highest it can be.
pub fn default_layer_height(nozzle_diameter: f64) -> f64 {
    nozzle_diameter * 0.8
}

/// The lowest a test can be printed in: the printer's, or 0.04 mm for a
/// 0.4 mm nozzle where it names none.
pub fn min_layer_height(settings: &Settings) -> Result<f64, Failure> {
    let nozzle = nozzle(settings)?;
    let smallest = first_number(settings, "min_layer_height")?.filter(|height| *height > 0.0);
    Ok(smallest
        .unwrap_or(0.1 * nozzle)
        .min(default_layer_height(nozzle)))
}

/// The width of the outer wall these settings print, mm: what a row's speed
/// is shown for (`process_outer_wall_line_width`).
pub fn outer_wall_width(settings: &Settings, nozzle: f64) -> Result<f64, Failure> {
    for key in ["outer_wall_line_width", "line_width"] {
        let width = width(settings, key, nozzle)?;
        if width > 0.0 {
            return Ok(width);
        }
    }
    Ok(edge_extrusion::Flow::auto_width(nozzle))
}

/// The smaller of the two that are set.
fn smaller_set(a: f64, b: f64) -> f64 {
    match (a > 0.0, b > 0.0) {
        (true, true) => a.min(b),
        (true, false) => a,
        _ => b,
    }
}

/// The speed the wall reaches on straights of `straight` mm, mm/s; 0 is not
/// known. The slowest of the axes' top speed, the speed half of a straight
/// is printed at with the outer wall's acceleration, and the extruder
/// motor's (`max_flow_test_limits`, `max_flow_test_speed`).
fn reached_speed(settings: &Settings, straight: f64, mm3_per_mm: f64) -> Result<f64, Failure> {
    let front =
        |key: &str| -> Result<f64, Failure> { Ok(first_number(settings, key)?.unwrap_or(0.0)) };
    let process = edge_config::variants::process_for(settings, 0);
    let of_process =
        |key: &str| -> Result<f64, Failure> { Ok(first_number(&process, key)?.unwrap_or(0.0)) };
    // A process default of 0 leaves the acceleration to the printer: then
    // the outer wall's own is not written either.
    let mut acceleration = match of_process("default_acceleration")? {
        default if default > 0.0 => match of_process("outer_wall_acceleration")? {
            wall if wall > 0.0 => wall,
            _ => default,
        },
        _ => 0.0,
    };
    for key in [
        "machine_max_acceleration_extruding",
        "machine_max_acceleration_x",
        "machine_max_acceleration_y",
    ] {
        acceleration = smaller_set(acceleration, front(key)?);
    }
    let mut speed = smaller_set(front("machine_max_speed_x")?, front("machine_max_speed_y")?);
    if acceleration > 0.0 && straight > 0.0 {
        // From and back to a standstill in a quarter of the straight each:
        // half of it is left at full speed to judge.
        speed = smaller_set(speed, (2.0 * acceleration * 0.25 * straight).sqrt());
    }
    let extruder = front("machine_max_speed_e")?;
    if extruder > 0.0 && mm3_per_mm > 0.0 {
        let diameter = Some(filament_number(settings, "filament_diameter", 0)?);
        let diameter = diameter.filter(|own| *own > 0.0).unwrap_or(1.75);
        let area = 0.25 * std::f64::consts::PI * diameter * diameter;
        speed = smaller_set(speed, extruder * area / mm3_per_mm);
    }
    Ok(speed)
}

/// The test as it is printed with these settings, by filament 1
/// (`plan_max_flow_test`). A `layer_height` of 0 is the one it has where
/// none is set.
pub fn plan(
    settings: &Settings,
    [start, end, step]: [f64; 3],
    layer_height: f64,
) -> Result<MaxFlowTest, Failure> {
    let nozzle = nozzle(settings)?;
    let default = default_layer_height(nozzle);
    // Typed as "0.32", the default stays the exact default.
    let layer_height = if layer_height > 0.0 && (layer_height - default).abs() > 1e-6 {
        layer_height
    } else {
        default
    };
    let line_width = nozzle * 1.75;
    let mut mm3_per_mm = line_mm3_per_mm(line_width, layer_height)
        * filament_number(settings, "filament_flow_ratio", 0)?;
    // It multiplies every flow. 1 in nearly every process.
    if let Some(ratio) = settings.float("print_flow_ratio")?
        && ratio > 0.0
    {
        mm3_per_mm *= ratio;
    }
    let mut test = MaxFlowTest {
        nozzle_diameter: nozzle,
        layer_height,
        line_width,
        mm3_per_mm,
        start,
        end,
        step,
        reachable: 0.0,
        height: ((end - start + 1.0) / step).min(MODEL_HEIGHT),
        capped: false,
    };
    // On a small bed the model is narrowed to the bed less 10 mm, and the
    // straights with it.
    let narrowed = match bed_box(settings) {
        Ok([left, _, right, _]) => ((right - left - 10.0) / MODEL_WIDTH).clamp(0.1, 1.0),
        Err(_) => 1.0,
    };
    test.reachable = reached_speed(settings, STRAIGHT * narrowed, mm3_per_mm)? * mm3_per_mm;
    if test.reachable > 0.0 && start + test.height * step > test.reachable {
        test.height = ((test.reachable - start) / step).max(0.0);
        // The last millimetre above `end` is only a margin: losing part of
        // it is no cap.
        test.capped = test.reachable < end;
    }
    Ok(test)
}

/// What a printed wall says of the filament (`MaxFlowResult`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaxFlowResult {
    /// The wall was good to the top: the filament may take more.
    pub at_least: bool,
    /// Where the wall starts to fail, or at the top of a good one, mm³/s.
    pub failed: f64,
    /// With the margin off, which a wall that never failed does not need.
    pub saved: f64,
}

/// The result of a wall that fails `failure` mm from the bed, or of one good
/// to the top where that is none, with `margin` percent taken off. None for
/// a height the wall does not have.
pub fn result(test: &MaxFlowTest, failure: Option<f64>, margin: f64) -> Option<MaxFlowResult> {
    if !test.valid() {
        return None;
    }
    let (failed, saved) = match failure {
        None => (test.top_flow(), test.top_flow()),
        Some(height) => {
            // Half a millimetre over the top is a ruler, not another tower.
            if !(height > 0.0 && height <= test.height + 0.5 && (0.0..100.0).contains(&margin)) {
                return None;
            }
            let failed = test.flow_at(height.min(test.height));
            (failed, failed * (1.0 - 0.01 * margin))
        }
    };
    // One decimal, never up.
    let saved = (saved * 10.0 + 1e-6).floor() / 10.0;
    (saved > 0.0).then_some(MaxFlowResult {
        at_least: failure.is_none(),
        failed,
        saved,
    })
}

const TABLES: &str = "filament_adaptive_flow_table";
pub const ADAPTIVE: &str = "filament_adaptive_volumetric_speed";
const SUPPORT: &str = "filament_flow_support";
pub const MOST: &str = "filament_max_volumetric_speed";

/// What saving a row writes of a filament.
pub const WRITES: [&str; 4] = [TABLES, ADAPTIVE, SUPPORT, MOST];

/// Where a preset's lists hold the values of a flow
/// (`get_preset_flow_variant_idx`): the first where it has none of it.
fn place(filament: &Settings, flow: Flow) -> usize {
    (edge_config::variants::flows_of(filament).iter())
        .position(|own| own == flow.name())
        .unwrap_or(0)
}

/// The preset's number for a flow.
fn number(filament: &Settings, key: &str, flow: Flow) -> Option<f64> {
    let all = list(filament, key);
    all.get(place(filament, flow))
        .or(all.first())?
        .trim()
        .parse()
        .ok()
}

fn list(filament: &Settings, key: &str) -> Vec<String> {
    filament
        .texts(key)
        .map(<[String]>::to_vec)
        .unwrap_or_default()
}

/// The flow of the filament preset's row at this layer height, when its own
/// table has one (`filament_flow_row`).
pub fn row(filament: &Settings, flow: Flow, layer_height: f64) -> Option<f64> {
    // Standard's rows are not a High Flow nozzle's.
    let flows = edge_config::variants::flows_of(filament);
    if flow == Flow::HighFlow && !flows.iter().any(|own| own == flow.name()) {
        return None;
    }
    let table = FlowTable::read(list(filament, TABLES).get(place(filament, flow))?);
    table.find(layer_height).map(|row| table.rows()[row][1])
}

/// The filament preset's max volumetric speed (`filament_max_flow`).
pub fn most(filament: &Settings, flow: Flow) -> f64 {
    number(filament, MOST, flow).unwrap_or(0.0)
}

/// The filament preset's flow ratio.
pub fn flow_ratio(filament: &Settings, flow: Flow) -> f64 {
    number(filament, "filament_flow_ratio", flow).unwrap_or(1.0)
}

/// Whether the filament preset has one row and no other: it then applies at
/// every layer height.
pub fn is_only_row(filament: &Settings, flow: Flow) -> bool {
    (list(filament, TABLES).get(place(filament, flow)))
        .is_some_and(|table| FlowTable::read(table).rows().len() == 1)
}

/// Writes the row of a layer height into a filament preset, for the flow it
/// was printed at (`save_filament_flow_row`): the High Flow values are added
/// to one that has none, and one that followed a fit starts from the fit's
/// rows, so that other layer heights keep their limit. `set_most` makes it
/// the max volumetric speed too. False, and nothing changed, for a row no
/// table can have.
pub fn save_row(
    filament: &mut Settings,
    flow: Flow,
    test: &MaxFlowTest,
    saved: f64,
    set_most: bool,
) -> bool {
    if !FlowTable::default().set(test.layer_height, saved) {
        return false;
    }
    let mut support = edge_config::variants::flows_of(filament);
    if flow == Flow::HighFlow && !support.iter().any(|own| own == flow.name()) {
        support.push(flow.name().to_owned());
    }
    let at = (support.iter())
        .position(|own| own == flow.name())
        .unwrap_or(0);
    let entry = |key: &str| list(filament, key).get(at).cloned().unwrap_or_default();
    let on = matches!(entry(ADAPTIVE).trim(), "1" | "true");
    let mut table = FlowTable::read(&entry(TABLES));
    if table.rows().is_empty() && on {
        // Without a fit it is one row at this very height, set below.
        table = FlowTable::of_filament(
            &entry("volumetric_speed_coefficients"),
            0.0,
            test.layer_height,
            test.line_width,
            test.nozzle_diameter,
        );
    }
    table.set(test.layer_height, saved);
    let mut put = |key: &str, value: String, blank: &str, least: usize| {
        let mut all = list(filament, key);
        let fill = match key {
            MOST => all.first().cloned().unwrap_or_else(|| value.clone()),
            _ => blank.to_owned(),
        };
        let count = all.len().max(at + 1).max(least);
        all.resize(count, fill);
        all[at] = value;
        filament.insert(key, Value::Many(all));
    };
    put(TABLES, table.to_string(), "", 0);
    put(ADAPTIVE, "1".to_owned(), "0", 0);
    if set_most {
        put(MOST, written(saved), "", support.len());
    }
    filament.insert(SUPPORT, Value::Many(support));
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // The values and what is expected of them are the reference's own
    // tests' (tests/libslic3r/test_max_flow_test.cpp).
    fn printer(changed: &str) -> Settings {
        let mut settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.4"], "min_layer_height": ["0.08"],
                "machine_max_speed_x": ["500", "200"], "machine_max_speed_y": ["500", "200"],
                "machine_max_speed_e": ["30", "25"],
                "machine_max_acceleration_extruding": ["20000", "20000"],
                "machine_max_acceleration_x": ["20000", "20000"],
                "machine_max_acceleration_y": ["20000", "20000"],
                "default_acceleration": ["10000"], "outer_wall_acceleration": ["5000"],
                "filament_flow_ratio": ["0.98"], "filament_max_volumetric_speed": ["12"],
                "filament_diameter": ["1.75"],
                "printable_area": ["0x0", "256x0", "256x256", "0x256"]}"#,
        )
        .unwrap();
        let changed = Settings::from_json(changed).unwrap();
        for (key, value) in changed.iter() {
            settings.insert(key, value.clone());
        }
        settings
    }

    fn planned(changed: &str, numbers: [f64; 3], layer_height: f64) -> MaxFlowTest {
        plan(&printer(changed), numbers, layer_height).unwrap()
    }

    fn near(a: f64, b: f64, within: f64) {
        assert!((a - b).abs() <= within, "{a} is not {b}");
    }

    #[test]
    fn the_test_of_the_nozzles_own_layer_height_keeps_its_numbers() {
        let test = planned("{}", [5.0, 20.0, 0.5], 0.0);
        let mm3 = line_mm3_per_mm(0.7, 0.32) * 0.98;
        near(test.layer_height, 0.32, 1e-12);
        near(test.mm3_per_mm, mm3, 1e-12);
        near(test.height, 32.0, 1e-12);
        assert!(!test.capped);
        let typed = planned("{}", [5.0, 20.0, 0.5], 0.32);
        assert_eq!(typed.layer_height.to_bits(), test.layer_height.to_bits());
        near(
            test.speed_at(10.0),
            (5.0 / mm3 + 10.0 * (0.5 / mm3)).round(),
            0.0,
        );
        near(test.flow_at(10.0), 10.0, 0.5 * mm3 + 1e-9);
        near(test.top_flow(), 21.0 - 0.5 * 0.32, 0.5 * mm3 + 1e-9);
        // The process's flow ratio multiplies every flow.
        let more = planned(r#"{"print_flow_ratio": "1.1"}"#, [5.0, 20.0, 0.5], 0.0);
        near(more.mm3_per_mm, mm3 * 1.1, 1e-12);
        // The model is no higher than this.
        near(planned("{}", [1.0, 40.0, 0.1], 0.0).height, 280.0, 0.0);
    }

    #[test]
    fn the_test_stops_where_the_printer_does() {
        let thin = |changed: &str| planned(changed, [5.0, 40.0, 0.5], 0.08);
        let speed = |test: MaxFlowTest| test.reachable / test.mm3_per_mm;
        let own = thin("{}");
        near(speed(own), 500.0, 1e-6);
        near(own.reachable, 26.8, 0.3);
        assert!(own.capped);
        near(own.top_flow(), own.reachable, 0.1);
        assert!(own.speed_at(own.height) <= 500.0);
        // Only the margin above the end is out of reach.
        let close = planned("{}", [5.0, own.reachable - 0.3, 0.5], 0.08);
        assert!(!close.capped && close.speed_at(close.height) <= 500.0);
        assert!(close.top_flow() >= close.end);
        // Half of a 140 mm straight at full speed.
        let slow = r#"{"outer_wall_acceleration": ["2000"]}"#;
        near(speed(thin(slow)), (2000.0f64 * 70.0).sqrt(), 1e-6);
        // The process leaves the acceleration to the printer.
        let none = r#"{"outer_wall_acceleration": ["2000"], "default_acceleration": ["0"]}"#;
        near(speed(thin(none)), 500.0, 1e-6);
        // A narrow bed narrows the model and its straights.
        let narrow = r#"{"printable_area": ["0x0", "100x0", "100x100", "0x100"]}"#;
        near(speed(thin(narrow)), (5000.0f64 * 35.0).sqrt(), 1e-6);
        // The extruder's own top speed.
        let extruder = planned(r#"{"machine_max_speed_e": ["5"]}"#, [5.0, 40.0, 0.5], 0.0);
        let area = 0.25 * std::f64::consts::PI * 1.75 * 1.75;
        near(extruder.reachable, 5.0 * area, 1e-5);
        // Nothing above the start is reached: no test.
        assert!(!planned("{}", [30.0, 40.0, 0.5], 0.08).valid());

        near(min_layer_height(&printer("{}")).unwrap(), 0.08, 1e-9);
        let unnamed = printer(r#"{"min_layer_height": ["0"]}"#);
        near(min_layer_height(&unnamed).unwrap(), 0.04, 1e-9);
    }

    #[test]
    fn the_height_measured_is_the_flow_there() {
        let test = planned("{}", [5.0, 20.0, 0.5], 0.2);
        let ten = result(&test, Some(10.0), 10.0).unwrap();
        assert!(!ten.at_least);
        near(ten.failed, 10.0, 0.1);
        assert!(ten.saved <= ten.failed * 0.9);
        near(ten.saved, ten.failed * 0.9, 0.1);
        near(
            result(&test, Some(10.0), 0.0).unwrap().saved,
            ten.failed,
            0.1,
        );
        // A good wall says "at least", and needs no margin.
        let top = result(&test, None, 10.0).unwrap();
        assert!(top.at_least);
        near(top.saved, test.top_flow(), 0.1);
        for height in [0.0, -1.0, test.height + 1.0, f64::NAN] {
            assert_eq!(result(&test, Some(height), 10.0), None, "{height}");
        }
        assert_eq!(result(&test, Some(10.0), 100.0), None);
        assert_eq!(result(&test, Some(10.0), f64::NAN), None);
    }

    fn texts(settings: &Settings, key: &str) -> Vec<String> {
        settings.texts(key).unwrap().to_vec()
    }

    #[test]
    fn a_result_writes_one_row_of_one_flow() {
        let test = |layer_height: f64| MaxFlowTest {
            line_width: 0.42,
            ..planned("{}", [5.0, 20.0, 0.5], layer_height)
        };
        let mut both = printer(
            r#"{"filament_flow_support": ["standard", "high_flow"],
                "filament_adaptive_flow_table": ["0.08=5 0.2=9", "0.2=20"],
                "filament_adaptive_volumetric_speed": ["0", "0"],
                "filament_max_volumetric_speed": ["12", "24"]}"#,
        );
        assert_eq!(row(&both, Flow::HighFlow, 0.2), Some(20.0));
        assert_eq!(row(&both, Flow::HighFlow, 0.08), None);
        assert_eq!(most(&both, Flow::HighFlow), 24.0);
        assert!(save_row(
            &mut both,
            Flow::HighFlow,
            &test(0.12),
            15.5,
            false
        ));
        assert_eq!(texts(&both, TABLES), ["0.08=5 0.2=9", "0.12=15.5 0.2=20"]);
        assert_eq!(texts(&both, ADAPTIVE), ["0", "1"]);
        assert_eq!(texts(&both, MOST), ["12", "24"]);
        assert!(save_row(&mut both, Flow::Standard, &test(0.2), 14.0, true));
        assert_eq!(texts(&both, TABLES)[0], "0.08=5 0.2=14");
        assert_eq!(texts(&both, MOST), ["14", "24"]);
        let before = both.clone();
        assert!(!save_row(&mut both, Flow::Standard, &test(0.2), 0.0, true));
        assert_eq!(both, before);

        // One without High Flow values gets them.
        let mut standard = printer(
            r#"{"filament_flow_support": ["standard"], "filament_adaptive_flow_table": ["0.2=9"]}"#,
        );
        assert_eq!(row(&standard, Flow::HighFlow, 0.2), None);
        assert!(save_row(
            &mut standard,
            Flow::HighFlow,
            &test(0.2),
            22.0,
            true
        ));
        assert_eq!(texts(&standard, SUPPORT), ["standard", "high_flow"]);
        assert_eq!(texts(&standard, TABLES), ["0.2=9", "0.2=22"]);
        assert_eq!(texts(&standard, MOST), ["12", "22"]);

        // One that follows a fit keeps it at the other layer heights.
        let mut fitted = printer(
            r#"{"volumetric_speed_coefficients": ["0 0 0 0 0 9"],
                "filament_adaptive_volumetric_speed": ["1"]}"#,
        );
        assert!(save_row(
            &mut fitted,
            Flow::Standard,
            &test(0.2),
            7.0,
            false
        ));
        assert_eq!(
            texts(&fitted, TABLES),
            ["0.08=9 0.12=9 0.16=9 0.2=7 0.24=9 0.28=9"]
        );
        // A table that was off, and the fit with it, starts empty.
        let mut off = printer(r#"{"volumetric_speed_coefficients": ["0 0 0 0 0 9"]}"#);
        assert!(save_row(&mut off, Flow::Standard, &test(0.2), 7.0, false));
        assert_eq!(texts(&off, TABLES), ["0.2=7"]);
        assert!(is_only_row(&off, Flow::Standard) && !is_only_row(&fitted, Flow::Standard));
    }
}
