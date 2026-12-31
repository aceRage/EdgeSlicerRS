//! "Max flowrate": what its dialog says while the values are typed
//! (calib_dlg.cpp `MaxVolumetricSpeed_Test_Dlg`), the tests made, kept in
//! the data folder (MaxFlowTest.cpp, `max_flow_tests.json`), and "Save max
//! flowrate result", which makes of the height a printed wall fails at the
//! filament's flow for that layer height (MaxFlowResultDialog.cpp).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use edge_config::{Kind, Settings, user, user::ToSave, variants::Flow};
use edge_engine::calib::{
    CalibParams,
    max_flow::{self, MaxFlowResult, MaxFlowTest},
};
use serde_json::{Value, json};

use super::{
    Choices, Session, State,
    i18n::{fill, tr},
    lock,
    presets::{Level, inside_of},
    printers,
    settings::{
        Book,
        flow_curves::{line_area, short},
    },
};

/// The list of tests in the data folder, and how many it keeps.
const FILE: &str = "max_flow_tests.json";
const KEPT: usize = 20;

/// A test made, so that its result can be saved once it is printed
/// (`MaxFlowTestRecord`).
#[derive(Clone, Debug, PartialEq)]
struct Record {
    /// Seconds since 1970.
    time: i64,
    /// The filament preset it was made with, and the printer preset.
    filament: String,
    printer: String,
    flow: Flow,
    test: MaxFlowTest,
}

impl Record {
    fn json(&self) -> Value {
        let test = &self.test;
        json!({
            "time": self.time, "filament": self.filament, "printer": self.printer,
            "flow_type": self.flow.name(), "nozzle": test.nozzle_diameter,
            "layer_height": test.layer_height, "line_width": test.line_width,
            "mm3_per_mm": test.mm3_per_mm, "start": test.start, "end": test.end,
            "step": test.step, "height": test.height, "reachable": test.reachable,
            "capped": test.capped,
        })
    }

    /// None for what is no test: the rest of the list is still read.
    fn read(value: &Value) -> Option<Self> {
        let number = |key: &str| value.get(key).and_then(Value::as_f64);
        let text = |key: &str| value.get(key).and_then(Value::as_str);
        let test = MaxFlowTest {
            nozzle_diameter: number("nozzle")?,
            layer_height: number("layer_height")?,
            line_width: number("line_width")?,
            mm3_per_mm: number("mm3_per_mm")?,
            start: number("start")?,
            end: number("end")?,
            step: number("step")?,
            height: number("height")?,
            reachable: number("reachable").unwrap_or(0.0),
            capped: value.get("capped").and_then(Value::as_bool) == Some(true),
        };
        let time = value.get("time").and_then(Value::as_i64)?;
        let filament = text("filament")?;
        (test.valid() && test.layer_height > 0.0 && !filament.is_empty()).then(|| Self {
            time,
            filament: filament.to_owned(),
            printer: text("printer").unwrap_or_default().to_owned(),
            flow: match text("flow_type") {
                Some("high_flow") => Flow::HighFlow,
                _ => Flow::Standard,
            },
            test,
        })
    }
}

/// The tests in a data folder, the newest first; none where there is no
/// list, or it is not one.
fn records(dir: &Path) -> Vec<Record> {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    let list: Value = serde_json::from_str(&text).unwrap_or_default();
    let tests = list.get("tests").and_then(Value::as_array);
    tests
        .map(|tests| tests.iter().filter_map(Record::read).collect())
        .unwrap_or_default()
}

fn remember(dir: &Path, record: Record) -> Result<(), String> {
    let mut all = records(dir);
    all.insert(0, record);
    all.truncate(KEPT);
    let tests: Vec<Value> = all.iter().map(Record::json).collect();
    let text = format!("{:#}\n", json!({ "version": 1, "tests": tests }));
    user::write_whole(&dir.join(FILE), text.as_bytes()).map_err(|error| error.to_string())
}

/// What "Undo" puts back: the preset as it was, and what the open projects
/// had set over it.
#[derive(Clone, Debug)]
pub(super) struct Undo {
    name: String,
    /// The project it is kept in, when it is one inside a project.
    inside: Option<u32>,
    own: Settings,
    over: Vec<(u32, usize, BTreeMap<String, String>)>,
}

/// What a project has set over a filament of its own, by the project and the
/// filament's place, before and with a result in it.
type Over = (
    u32,
    usize,
    BTreeMap<String, String>,
    BTreeMap<String, String>,
);

/// A flow with its unit, as the dialog writes it.
fn flow_text(flow: f64) -> String {
    format!("{} mm³/s", short(flow, 1))
}

/// "Generic PLA @U1" as "Generic PLA Max Flow @U1": "the same filament on
/// another printer needs a preset of its own" (`calibrated_name`).
fn calibrated_name(stock: &str) -> String {
    match stock.find('@') {
        None | Some(0) => format!("{stock} Max Flow"),
        Some(at) => format!("{} Max Flow {}", stock[..at].trim(), &stock[at..]),
    }
}

fn not_saved(name: &str) -> String {
    fill(&tr("%1% could not be saved."), &[&name])
}

/// What the start dialog says of the printer (`update_reach`), and whether
/// the start is too high for it. Nothing where the printer names no limits.
fn reach(test: &MaxFlowTest) -> (String, bool) {
    let low = test.top_flow() < test.start + test.step;
    if test.reachable <= 0.0 {
        return (String::new(), low);
    }
    let said = if low {
        tr("At %1% mm layers this printer reaches about %2% mm³/s. Choose a lower start.")
    } else if test.capped {
        tr("At %1% mm layers this printer reaches about %2% mm³/s. The test stops there.")
    } else {
        tr("At %1% mm layers this printer reaches about %2% mm³/s.")
    };
    let (height, flow) = (
        format!("{:.2}", test.layer_height),
        format!("{:.0}", test.reachable),
    );
    (fill(&said, &[&height, &flow]), low)
}

/// Whether the printer can print a wall in this layer height, as the
/// dialog's field is checked (`read_layer_height`).
fn layer_height_fits(settings: &Settings, height: f64) -> Result<bool, String> {
    let nozzle = max_flow::nozzle(settings).map_err(|e| e.to_string())?;
    let lowest = max_flow::min_layer_height(settings).map_err(|e| e.to_string())?;
    let highest = max_flow::default_layer_height(nozzle);
    Ok((lowest - 1e-6..=highest + 1e-6).contains(&height))
}

/// The test planned, refused as `on_start` refuses it: a layer height the
/// nozzle or the printer cannot print, a start the printer does not reach.
pub(super) fn checked(params: &CalibParams, settings: &Settings) -> Result<MaxFlowTest, String> {
    // 0 is none given: the nozzle's own.
    let height = params.max_flow_layer_height;
    if height != 0.0 && !layer_height_fits(settings, height)? {
        let nozzle = max_flow::nozzle(settings).map_err(|e| e.to_string())?;
        let lowest = max_flow::min_layer_height(settings).map_err(|e| e.to_string())?;
        let highest = max_flow::default_layer_height(nozzle);
        let [lowest, highest] = [lowest, highest].map(|height| format!("{height:.2}"));
        return Err(fill(
            &tr("The layer height must be between %1% and %2% mm."),
            &[&lowest, &highest],
        ));
    }
    let test = max_flow::plan(settings, [params.start, params.end, params.step], height)
        .map_err(|e| e.to_string())?;
    match reach(&test) {
        (said, true) if !said.is_empty() => Err(said),
        _ => Ok(test),
    }
}

/// A preset a result can be saved to, as it stands.
struct Target {
    name: String,
    settings: Settings,
    /// A vendor's, which is not written: its result makes one of the
    /// person's.
    stock: bool,
}

/// What the dialog holds.
struct Asked {
    record: Record,
    height: Option<f64>,
    top: bool,
    margin: Option<f64>,
}

impl Asked {
    fn result(&self) -> Option<MaxFlowResult> {
        if self.top {
            return max_flow::result(&self.record.test, None, 0.0);
        }
        max_flow::result(&self.record.test, Some(self.height?), self.margin?)
    }
}

impl State {
    /// The slices made with a filament preset no longer hold.
    fn forget_filament(&mut self, name: &str) {
        for project in &mut self.projects {
            let choices = &project.choices;
            if choices.from_presets && choices.filaments.iter().any(|own| own == name) {
                project.forget();
            }
        }
    }
}

impl Session {
    fn max_flow_dir(&self) -> Option<PathBuf> {
        lock(&self.state).store.dir().map(Path::to_owned)
    }

    /// Keeps a test that was made, by filament 1 of these choices.
    pub(super) fn max_flow_made(
        &self,
        test: MaxFlowTest,
        choices: &Choices,
        settings: &Settings,
    ) -> Result<(), String> {
        let (Some(dir), Some(filament)) = (self.max_flow_dir(), choices.filaments.first()) else {
            return Ok(());
        };
        let high = settings
            .texts("filament_volume_type")
            .and_then(<[String]>::first)
            .is_some_and(|flow| flow.trim() == Flow::HighFlow.name());
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs() as i64);
        remember(
            &dir,
            Record {
                time,
                filament: filament.clone(),
                printer: choices.machine.clone().unwrap_or_default(),
                flow: if high { Flow::HighFlow } else { Flow::Standard },
                test,
            },
        )
    }

    /// `max_flow_plan`: what the start dialog shows for the values typed:
    /// the nozzle's own layer height to start with, and what the printer
    /// reaches, nothing while a value cannot be read.
    pub(super) fn max_flow_plan(&self, args: &Value) -> Result<Value, String> {
        let (_, settings) = self.calibration_settings()?;
        let nozzle = max_flow::nozzle(&settings).map_err(|e| e.to_string())?;
        let number = |key: &str| args.get(key).and_then(Value::as_f64);
        let default = max_flow::default_layer_height(nozzle);
        let said = match (
            number("start"),
            number("end"),
            number("step"),
            number("layer_height"),
        ) {
            (Some(start), Some(end), Some(step), Some(height))
                if start > 0.0 && step > 0.0 && layer_height_fits(&settings, height)? =>
            {
                let test = max_flow::plan(&settings, [start, end, step], height)
                    .map_err(|e| e.to_string())?;
                reach(&test).0
            }
            _ => String::new(),
        };
        Ok(json!({ "layer_height": format!("{default:.2}"), "reach": said }))
    }

    /// The filament presets a result can be saved to: those offered for the
    /// shown project's printer, and any a test was made with.
    fn max_flow_filaments(
        &self,
        choices: &Choices,
        records: &[Record],
        wanted: &str,
    ) -> Result<Vec<String>, String> {
        let (Some(vendor), Some(machine)) = (&choices.vendor, &choices.machine) else {
            return Err("choose a printer first: its filaments are the ones to save to".into());
        };
        let shelf = self.shelf(vendor)?;
        let offered = self.offered_in(&shelf, machine, &choices.inside);
        let mut names = offered.filaments;
        names.extend(offered.user_filaments);
        names.extend(offered.inside_filaments);
        for name in std::iter::once(wanted).chain(records.iter().map(|own| own.filament.as_str())) {
            let there = shelf.knows(Kind::Filament, name)
                || self.is_users(Kind::Filament, name)
                || inside_of(&choices.inside, Kind::Filament, name).is_some();
            if there && !names.iter().any(|own| own == name) {
                names.push(name.to_owned());
            }
        }
        Ok(names)
    }

    /// The one a test's result goes to at first (`select_test_filament`):
    /// the one the dialog was opened for, the test's own, or the project's;
    /// for a stock filament the preset its first result made, where "the
    /// next heights of that filament belong too".
    fn max_flow_filament(
        &self,
        choices: &Choices,
        names: &[String],
        wanted: &str,
        record: &Record,
    ) -> Option<String> {
        let shown = choices.filaments.first().map_or("", String::as_str);
        let has = |name: &str| names.iter().any(|own| own == name);
        let name = ([wanted, &record.filament, shown].into_iter())
            .find(|name| !name.is_empty() && has(name))?;
        let own = calibrated_name(name);
        let users = self.users();
        let parent = match users.get(Kind::Filament, &own) {
            Some(preset) => preset.inherits.as_deref(),
            None => inside_of(&choices.inside, Kind::Filament, &own)
                .and_then(|preset| preset.inherits.as_deref()),
        };
        let stock = !users.get(Kind::Filament, name).is_some();
        Some(if stock && has(&own) && parent == Some(name) {
            own
        } else {
            name.to_owned()
        })
    }

    /// The shown project's choices, and what the dialog was opened for:
    /// `slot`, the filament (from 1) whose page asked, or `wanted`, a name.
    fn max_flow_asked(&self, args: &Value) -> Result<(u32, Choices, String), String> {
        let state = lock(&self.state);
        let project = &state.projects[state.target(args)?];
        let choices = project.choices.clone();
        let slot = args.get("slot").and_then(Value::as_u64);
        let wanted = match args.get("wanted").and_then(Value::as_str) {
            Some(name) => name.to_owned(),
            None => slot
                .and_then(|slot| usize::try_from(slot).ok()?.checked_sub(1))
                .and_then(|slot| choices.filaments.get(slot).or(choices.filaments.last()))
                .cloned()
                .unwrap_or_default(),
        };
        Ok((project.id, choices, wanted))
    }

    fn max_flow_records(&self) -> Vec<Record> {
        self.max_flow_dir()
            .map(|dir| records(&dir))
            .unwrap_or_default()
    }

    /// `max_flow_tests`: the tests made and the filaments a result can go
    /// to, with the test shown first: the newest of the filament the dialog
    /// was opened for, else the newest.
    pub(super) fn max_flow_tests(&self, args: &Value) -> Result<Value, String> {
        let records = self.max_flow_records();
        if records.is_empty() {
            return Ok(json!({
                "tests": [],
                "none": tr("There is no max flowrate test to save yet. Start one with Calibration > Max flowrate and print it first."),
            }));
        }
        let (_, choices, wanted) = self.max_flow_asked(args)?;
        let names = self.max_flow_filaments(&choices, &records, &wanted)?;
        let first = (records.iter())
            .position(|own| !wanted.is_empty() && own.filament == wanted)
            .unwrap_or(0);
        Ok(json!({
            "tests": records.iter().map(|own| json!({
                "layer_height": short(own.test.layer_height, 3),
                "time": own.time,
                "high_flow": own.flow == Flow::HighFlow,
                "filament": own.filament,
                // Where its result goes when it is chosen.
                "goes_to": self.max_flow_filament(&choices, &names, &wanted, own),
            })).collect::<Vec<_>>(),
            "test": first,
            "wanted": wanted,
            "filaments": names,
            "margin": short(max_flow::DEFAULT_MARGIN, 0),
        }))
    }

    /// The test and what was measured of it, out of a call.
    fn max_flow_measured(&self, args: &Value) -> Result<Asked, String> {
        let at = args.get("test").and_then(Value::as_u64);
        let record = (self.max_flow_records().into_iter())
            .nth(
                at.and_then(|at| usize::try_from(at).ok())
                    .ok_or("test was not given")?,
            )
            .ok_or("there is no such test")?;
        let number = |key: &str| args.get(key).and_then(Value::as_f64);
        Ok(Asked {
            record,
            height: number("height"),
            top: args.get("top").and_then(Value::as_bool) == Some(true),
            margin: number("margin"),
        })
    }

    fn max_flow_target(&self, choices: &Choices, args: &Value) -> Result<Option<Target>, String> {
        let Some(name) = args.get("filament").and_then(Value::as_str) else {
            return Ok(None);
        };
        let vendor = choices.vendor.as_deref().ok_or("choose a printer first")?;
        let shelf = self.shelf(vendor)?;
        let inside = &choices.inside;
        let own = self.is_users(Kind::Filament, name)
            || (!shelf.knows(Kind::Filament, name)
                && inside_of(inside, Kind::Filament, name).is_some());
        Ok(Some(Target {
            name: name.to_owned(),
            settings: self.resolve_in(&shelf, Kind::Filament, name, inside)?,
            stock: !own,
        }))
    }

    /// The speed a flow is on the outer wall's line of the shown project
    /// (`update`): " (120 mm/s for a 0.42 mm line)", nothing where that is
    /// not known.
    fn max_flow_speed(&self, target: &Target, record: &Record, flow: f64) -> String {
        let Ok((_, settings)) = self.calibration_settings() else {
            return String::new();
        };
        let Ok(width) = max_flow::outer_wall_width(&settings, record.test.nozzle_diameter) else {
            return String::new();
        };
        let area = line_area(width, record.test.layer_height)
            * max_flow::flow_ratio(&target.settings, record.flow);
        if area <= 0.0 {
            return String::new();
        }
        fill(
            &tr(" (%1% mm/s for a %2% mm line)"),
            &[&short(flow / area, 0), &short(width, 2)],
        )
    }

    /// `max_flow_result`: what the dialog says of what was measured
    /// (`MaxFlowResultDialog::update`), and what "Save" would ask.
    pub(super) fn max_flow_result(&self, args: &Value) -> Result<Value, String> {
        let asked = self.max_flow_measured(args)?;
        let (_, choices, _) = self.max_flow_asked(args)?;
        let target = self.max_flow_target(&choices, args)?;
        let test = &asked.record.test;
        let flow = asked.record.flow;
        let mut answer = json!({
            "stock": target.as_ref().is_some_and(|own| own.stock),
            "name": target.as_ref().map(|own| calibrated_name(&own.name)),
        });
        let (Some(found), Some(target)) = (asked.result(), &target) else {
            answer["ok"] = json!(false);
            answer["text"] = json!(fill(
                &tr("This wall is %1% mm high."),
                &[&short(test.height, 1)],
            ));
            return Ok(answer);
        };
        let speed = self.max_flow_speed(target, &asked.record, found.saved);
        let (saved, failed) = (flow_text(found.saved), flow_text(found.failed));
        let text = if found.at_least {
            fill(&tr("Good up to at least %1%%2%"), &[&saved, &speed])
        } else {
            fill(
                &tr("Fails at %1%, saves %2%%3%"),
                &[&failed, &saved, &speed],
            )
        };
        let mut notes = Vec::new();
        if found.at_least {
            notes.push(if test.capped {
                tr("The printer was the limit here, not the filament, so the filament may take more.")
            } else {
                tr("The filament may take more. A test with a higher end shows how much.")
            });
        }
        // "Worth offering where the result is a flow limit for thick
        // layers, or where the old limit would hide it."
        let most = max_flow::most(&target.settings, flow);
        let nominal =
            (test.layer_height - max_flow::default_layer_height(test.nozzle_diameter)).abs() < 1e-6;
        let offered = most > 0.0
            && (found.saved > most + 0.05
                || (nominal && !found.at_least && found.saved < most - 0.05));
        if offered {
            let said = if found.saved > most {
                tr("Also raise Max volumetric speed to this (it is %1% and still applies)")
            } else {
                tr("Also lower Max volumetric speed to this (it is %1%)")
            };
            answer["most"] = json!(fill(&said, &[&flow_text(most)]));
        }
        let mut after = target.settings.clone();
        if max_flow::save_row(&mut after, flow, test, found.saved, false)
            && max_flow::is_only_row(&after, flow)
        {
            notes.push(tr(
                "As the only row it applies at every layer height. A second test at another height adds the next row.",
            ));
        }
        if let Some(old) = max_flow::row(&target.settings, flow, test.layer_height) {
            answer["replaces"] = json!(fill(
                &tr("%1% already has a row for %2% mm layers: %3%. Replace it with %4%?"),
                &[
                    &target.name,
                    &short(test.layer_height, 3),
                    &flow_text(old),
                    &saved,
                ],
            ));
        }
        answer["ok"] = json!(true);
        answer["text"] = json!(text);
        answer["note"] = json!(notes.join("\n"));
        Ok(answer)
    }

    /// `max_flow_save`: the row written into the filament
    /// (`MaxFlowResultDialog::save`). A preset of the person's is written
    /// where it is, and what an open project has set over it is changed
    /// with it, so that it does not hide the row; a stock one is left as it
    /// is and a new one made over it under `name`, which takes its place in
    /// the project shown. `most` makes it the max volumetric speed too.
    pub(super) fn max_flow_save(&self, args: &Value) -> Result<Value, String> {
        let asked = self.max_flow_measured(args)?;
        let (id, choices, _) = self.max_flow_asked(args)?;
        let target = self
            .max_flow_target(&choices, args)?
            .ok_or("filament was not given")?;
        let found = asked.result().ok_or("there is no result to save")?;
        let test = &asked.record.test;
        let flow = asked.record.flow;
        let most = args.get("most").and_then(Value::as_bool) == Some(true);
        let mut full = target.settings.clone();
        if !max_flow::save_row(&mut full, flow, test, found.saved, most) {
            return Err(not_saved(&target.name));
        }
        let row = |settings: &mut Settings| {
            max_flow::save_row(settings, Flow::Standard, test, found.saved, most);
        };
        let only = target.stock.then_some(id);
        let over = self.max_flow_over(&target.name, only, flow, &max_flow::WRITES, row)?;
        let wanted = args.get("name").and_then(Value::as_str).unwrap_or_default();
        let (name, undone) = self.keep_result(id, &choices, &target, &full, wanted, over)?;
        let said = if found.at_least {
            tr("Saved to %1%: at least %2% at %3% mm layers")
        } else {
            tr("Saved to %1%: %2% at %3% mm layers")
        };
        let project = self.project_shown(args)?;
        Ok(json!({
            "text": fill(&said, &[&name, &flow_text(found.saved), &short(test.layer_height, 3)]),
            "filament": name,
            "undo": undone,
            "project": project,
        }))
    }

    /// Writes a calibration's result into a filament preset
    /// (`MaxFlowResultDialog::save`, CalibrationWizard.cpp `save_preset`):
    /// `full` is the preset with it in. One of the person's is written where
    /// it is, with what the open projects have set over it (`over`), which
    /// "Undo" puts back; of a stock one a new preset is made over it under
    /// `name`, which takes its place in the project. The name of the preset
    /// it is in, and whether it can be undone.
    fn keep_result(
        &self,
        id: u32,
        choices: &Choices,
        target: &Target,
        full: &Settings,
        name: &str,
        over: Vec<Over>,
    ) -> Result<(String, bool), String> {
        let vendor = choices.vendor.as_deref().ok_or("choose a printer first")?;
        let machine = choices.machine.as_deref().ok_or("choose a printer first")?;
        let shelf = self.shelf(vendor)?;
        let mut undo = None;
        let name = if target.stock {
            let name = name.trim();
            let (level, message) = self.check_name_in(
                &shelf,
                Book::Filament,
                name,
                None,
                true,
                Some(machine),
                &choices.inside,
            );
            if level != Level::Ok {
                return Err(message.unwrap_or_default());
            }
            let parent = Some(target.name.clone());
            let mut own = self.own_over(&shelf, Book::Filament, full, parent.as_deref())?;
            self.for_its_printer(&mut own, full, machine);
            self.max_flow_users(name, self.to_save(&shelf, Kind::Filament, own, parent))
                .map_err(|error| format!("{}\n{error}", tr("create new preset failed.")))?;
            name.to_owned()
        } else {
            let own = self.max_flow_write(&shelf, id, choices, &target.name, full)?;
            undo = Some(Undo {
                name: target.name.clone(),
                inside: own.1.then_some(id),
                own: own.0,
                over: over
                    .iter()
                    .map(|(id, slot, before, _)| (*id, *slot, before.clone()))
                    .collect(),
            });
            target.name.clone()
        };
        let mut state = lock(&self.state);
        for (project, slot, _, after) in over {
            if let Some(at) = state.index_of(project)
                && let Some(own) = state.projects[at].choices.filament_over.get_mut(slot)
            {
                *own = after;
            }
        }
        if target.stock
            && let Some(at) = state.index_of(id)
        {
            for chosen in &mut state.projects[at].choices.filaments {
                if *chosen == target.name {
                    chosen.clone_from(&name);
                }
            }
            printers::remember(&mut state, at, &json!({ "filaments": true }));
        }
        state.forget_filament(&name);
        let undone = undo.is_some();
        state.max_flow_undo = undo;
        Ok((name, undone))
    }

    fn project_shown(&self, args: &Value) -> Result<Value, String> {
        let state = lock(&self.state);
        Ok(state.projects[state.target(args)?].detail())
    }

    /// `max_flow_undo`: what the last save into a preset changed, put back
    /// (`MaxFlowResultDialog::undo`).
    pub(super) fn max_flow_undo(&self, args: &Value) -> Result<Value, String> {
        let undo = lock(&self.state)
            .max_flow_undo
            .take()
            .ok_or("there is nothing to undo")?;
        let mut state = lock(&self.state);
        match undo.inside {
            Some(id) => {
                let at = state.index_of(id).ok_or("the project was closed")?;
                let inside = &mut state.projects[at].choices.inside;
                if let Some(own) = (inside.iter_mut())
                    .find(|own| own.kind == Kind::Filament && own.name == undo.name)
                {
                    own.own = undo.own;
                }
            }
            None => {
                let before = state.users.presets.clone();
                let presets = Arc::make_mut(&mut state.users.presets);
                let now = presets
                    .get(Kind::Filament, &undo.name)
                    .cloned()
                    .ok_or_else(|| not_saved(&undo.name))?;
                let back = ToSave {
                    own: undo.own,
                    inherits: now.inherits,
                    version: now.version.unwrap_or_default(),
                    base_id: Some(now.info.base_id).filter(|id| !id.is_empty()),
                };
                presets
                    .save(Kind::Filament, &undo.name, back)
                    .map_err(|error| error.to_string())?;
                state.forget_overtaken(&before);
            }
        }
        for (project, slot, before) in undo.over {
            if let Some(at) = state.index_of(project)
                && let Some(own) = state.projects[at].choices.filament_over.get_mut(slot)
            {
                *own = before;
            }
        }
        state.forget_filament(&undo.name);
        let project = state.projects[state.target(args)?].detail();
        Ok(json!({ "project": project }))
    }

    fn max_flow_users(&self, name: &str, preset: ToSave) -> Result<(), String> {
        let mut state = lock(&self.state);
        if state.users.dir.is_none() {
            return Err("there is no data folder to keep presets in".into());
        }
        let before = state.users.presets.clone();
        Arc::make_mut(&mut state.users.presets)
            .save(Kind::Filament, name, preset)
            .map_err(|error| error.to_string())?;
        state.forget_overtaken(&before);
        Ok(())
    }

    /// Writes a changed preset of the person's, or one kept inside the
    /// project, where it is: what it held before, and whether it is one
    /// inside.
    fn max_flow_write(
        &self,
        shelf: &edge_engine::Shelf,
        id: u32,
        choices: &Choices,
        name: &str,
        full: &Settings,
    ) -> Result<(Settings, bool), String> {
        let users = self.users();
        if let Some(mine) = users.get(Kind::Filament, name) {
            let own = self.own_over(shelf, Book::Filament, full, mine.inherits.as_deref())?;
            let mut save = self.to_save(shelf, Kind::Filament, own, mine.inherits.clone());
            if let Some(version) = &mine.version {
                save.version.clone_from(version);
            }
            self.max_flow_users(name, save)
                .map_err(|error| format!("{}\n{error}", not_saved(name)))?;
            return Ok((mine.own.clone(), false));
        }
        let kept =
            inside_of(&choices.inside, Kind::Filament, name).ok_or_else(|| not_saved(name))?;
        let own = self.own_over(shelf, Book::Filament, full, kept.inherits.as_deref())?;
        let mut state = lock(&self.state);
        let at = state
            .index_of(id)
            .ok_or_else(|| format!("there is no project {id}"))?;
        let inside = &mut state.projects[at].choices.inside;
        if let Some(preset) =
            (inside.iter_mut()).find(|own| own.kind == Kind::Filament && own.name == name)
        {
            preset.own = own;
        }
        Ok((kept.own.clone(), true))
    }

    /// What the open projects have set over a filament preset, before and
    /// with the result in it, of the settings it `writes` (`update_user_preset` changes the preset as it is
    /// edited too): only in what is set, and only where the filament prints
    /// at the test's flow. `only` is the project where it can be the one.
    ///
    /// A calibration's project keeps printing its test: the preset it stands
    /// on now limits the flow by the layer height, and where the test raised
    /// the max volumetric speed out of its way that limit is left out too.
    /// The reference puts the row into the test as well, which then prints
    /// no faster than the result it was saved with when it is sliced again.
    fn max_flow_over(
        &self,
        name: &str,
        only: Option<u32>,
        flow: Flow,
        writes: &[&str],
        row: impl Fn(&mut Settings),
    ) -> Result<Vec<Over>, String> {
        let projects: Vec<_> = {
            let state = lock(&self.state);
            (state.projects.iter())
                .filter(|project| only.is_none_or(|only| project.id == only))
                .map(|project| {
                    // Its own flow is that test's alone: another result is
                    // for the next test made of it.
                    let test = project.calibration.is_some() && writes.contains(&max_flow::MOST);
                    (
                        project.id,
                        test,
                        project.choices.clone(),
                        project.file.clone(),
                    )
                })
                .collect()
        };
        let mut out = Vec::new();
        for (id, test, choices, file) in projects {
            let slots: Vec<usize> = (choices.filament_over.iter().enumerate())
                .filter(|(slot, over)| {
                    (choices.filaments.get(*slot).or(choices.filaments.last()))
                        .is_some_and(|own| own == name)
                        && writes.iter().any(|key| over.contains_key(*key))
                })
                .map(|(slot, _)| slot)
                .collect();
            if test {
                for slot in slots {
                    let before = choices.filament_over[slot].clone();
                    if before.contains_key(max_flow::MOST)
                        && !before.contains_key(max_flow::ADAPTIVE)
                    {
                        let mut after = before.clone();
                        after.insert(max_flow::ADAPTIVE.to_owned(), "0".to_owned());
                        out.push((id, slot, before, after));
                    }
                }
                continue;
            }
            if slots.is_empty() || !choices.from_presets {
                continue;
            }
            let (choices, basis) = self.fitted(id, choices, file.as_deref())?;
            let set = super::settings::overrides(&choices, &basis);
            let settled = edge_engine::settled(&basis.chosen, &set, None)
                .map_err(|error| error.to_string())?;
            for slot in slots {
                let entry = |key: &str| {
                    let all = settled.texts(key)?;
                    all.get(slot).or(all.last()).cloned()
                };
                let high = entry("filament_volume_type")
                    .is_some_and(|own| own.trim() == Flow::HighFlow.name());
                if high != (flow == Flow::HighFlow) {
                    continue;
                }
                let mut one = Settings::default();
                for key in (writes.iter().copied()).chain(["volumetric_speed_coefficients"]) {
                    if let Some(value) = entry(key) {
                        one.insert(key, edge_config::Value::Many(vec![value]));
                    }
                }
                one.insert(
                    "filament_flow_support",
                    edge_config::Value::Many(vec![Flow::Standard.name().to_owned()]),
                );
                row(&mut one);
                let before = choices.filament_over[slot].clone();
                let mut after = before.clone();
                for (key, value) in &mut after {
                    if writes.contains(&key.as_str())
                        && let Some(now) = one.texts(key).and_then(<[String]>::first)
                    {
                        value.clone_from(now);
                    }
                }
                out.push((id, slot, before, after));
            }
        }
        Ok(out)
    }
}

mod calibrated;
#[cfg(test)]
mod tests;
