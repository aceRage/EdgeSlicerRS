//! Random settings: a project is sliced over and over by both slicers,
//! each time with a few of its process settings changed at random, and
//! what comes out differently is listed with the settings it takes.
//!
//! The settings, their kinds, ranges and choices are those the desktop
//! app draws its pages from, which `tools/make_settings_pages.py` reads
//! out of the reference's source. A value is drawn near the one the
//! project has, so that most draws are something a person might print.
//!
//! What is not a finding:
//! - a difference the project has with its own settings already;
//! - a setting this engine says it does not follow (a `note:` that names
//!   it): it is taken out of the draw, and counted.
//!
//! With [`Draw::Each`] nothing is drawn: every other choice of each setting
//! that has choices, and each switch turned, is one case of its own, of the
//! process, the filament and the printer alike. A project's own difference
//! then counts again where a choice makes it larger or smaller by more than
//! [`MOVED`], and so does a choice that changes one slicer's file and not the
//! other's. [`Draw::Numbers`] is the same for what has a number: one case
//! each, at a value well off the project's ([`well_off`]) or the one named
//! (`--settings wall_loops=4`).
//!
//! A case with a difference is made smaller: each change that the
//! difference does not need is put back. The same seed draws the same
//! cases at any number of jobs.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs::{self, File},
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::{Map, Value};

use crate::{
    Failure,
    judge::{Finding, Judged, Tolerance, differences, planted, told_otherwise},
};

const PAGES: &str = include_str!("../../../apps/desktop/src/api/settings_pages.json");
const SETTINGS: &str = "Metadata/project_settings.config";

/// Left out of every draw: they change the file's name, its comments or
/// its labels, or run a program, and nothing of the print.
const LEFT_OUT: [&str; 6] = [
    "exclude_object",
    "exclude_object_tolerance",
    "gcode_add_line_number",
    "gcode_comments",
    "gcode_label_objects",
    "post_process",
];

/// In a project made to show certain numbers (`tools/make_number_parts.py`):
/// those, one KEY=VALUE a line.
const SHOWN: &str = "Metadata/parity_numbers.txt";

/// A slicer that has not answered by now is stuck.
const PATIENCE: Duration = Duration::from_secs(120);

pub struct Batch {
    pub projects: Vec<PathBuf>,
    pub reference: PathBuf,
    pub engine: PathBuf,
    pub draw: Draw,
    /// The case to run alone, if one is named.
    pub only: Option<usize>,
    /// The settings drawn from; all of them, where none is named. With
    /// "=" and a value after it, the value to try with [`Draw::Numbers`].
    pub settings: Vec<String>,
    pub jobs: usize,
    pub work: PathBuf,
    /// Whether to leave the cases that differ in `work`.
    pub keep: bool,
}

/// Which cases a batch has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Draw {
    /// So many, drawn from `seed`, with at most `most` settings changed.
    Random {
        cases: usize,
        seed: u64,
        most: usize,
    },
    /// Every choice of every setting that has choices, one at a time.
    Each,
    /// Every number once, at another value.
    Numbers,
}

impl Draw {
    fn within(self) -> Tolerance {
        match self {
            Draw::Random { .. } => Tolerance::LOOSE,
            Draw::Each | Draw::Numbers => Tolerance::CLOSE,
        }
    }

    /// Whether settings are changed one at a time, each case held against
    /// the project as it is.
    fn alone(self) -> bool {
        !matches!(self, Draw::Random { .. })
    }
}

/// How much further off than the project as it is, as a share of the
/// reference's, one choice may be before it counts.
const MOVED: f64 = 0.02;

/// SplitMix64: small, and the same everywhere.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.roll() % n.max(1) as u64) as usize
    }

    fn between(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * (self.roll() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        &from[self.below(from.len())]
    }
}

/// The settings, and the groups they are shown in.
struct Pages {
    options: Map<String, Value>,
    groups: Vec<Vec<String>>,
}

impl Pages {
    /// Those of `presets`: the process, the filament, the printer.
    fn read(presets: &[&str], named: &[String]) -> Result<Pages, Failure> {
        let pages: Value = serde_json::from_str(PAGES)?;
        let mut options = Map::new();
        for preset in presets {
            let own = pages[preset]["options"].as_object().ok_or("no options")?;
            for (key, option) in own {
                options.entry(key).or_insert_with(|| option.clone());
            }
        }
        let usable = |key: &str| {
            !LEFT_OUT.contains(&key)
                && options.get(key).is_some_and(|option| {
                    !matches!(option["type"].as_str(), Some("string" | "strings") | None)
                })
        };
        if let Some(key) = named.iter().find(|key| !usable(key)) {
            let kinds = presets.join(" or ");
            return Err(format!("{key} is not a {kinds} setting to draw a value for").into());
        }
        let mut groups = Vec::new();
        for group in (presets.iter())
            .flat_map(|preset| pages[preset]["pages"].as_array().into_iter().flatten())
            .flat_map(|page| page["groups"].as_array().into_iter().flatten())
        {
            let keys: Vec<String> = (group["lines"].as_array().into_iter().flatten())
                .flat_map(|line| line["keys"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .filter(|key| usable(key) && (named.is_empty() || named.iter().any(|n| n == key)))
                .map(str::to_owned)
                .collect();
            if !keys.is_empty() {
                groups.push(keys);
            }
        }
        if groups.is_empty() {
            return Err("the settings pages list no groups".into());
        }
        Ok(Pages { options, groups })
    }
}

/// A setting, what the project has it at, and what it is changed to.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    key: String,
    from: String,
    to: String,
}

/// What `settings` has `key` at: its first value, where it is a list.
fn held(settings: &Map<String, Value>, option: &Value, key: &str) -> String {
    let value = match settings.get(key) {
        Some(Value::Array(values)) => values.first(),
        other => other,
    };
    value
        .and_then(Value::as_str)
        .or_else(|| option["default"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// A number as a setting is written: no more digits than it needs.
fn written(value: f64) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

/// Another value for a setting now at `now`, if it has one.
fn draw(key: &str, option: &Value, now: &str, filaments: usize, dice: &mut Dice) -> Option<String> {
    let kind = option["type"].as_str()?;
    if kind == "bool" {
        return Some(if now == "1" { "0" } else { "1" }.to_owned());
    }
    if kind == "enum" {
        let others: Vec<&str> = (option["values"].as_array()?.iter())
            .filter_map(Value::as_str)
            .filter(|value| *value != now)
            .collect();
        return (!others.is_empty()).then(|| (*dice.pick(&others)).to_owned());
    }
    let low = option["min"].as_f64().unwrap_or(0.0);
    let high = option["max"].as_f64().unwrap_or(f64::MAX);
    let percent = now.ends_with('%') || kind == "percent";
    let value: f64 = now.trim_end_matches('%').parse().ok()?;
    let new = if key.ends_with("_filament") {
        dice.below(filaments + 1) as f64
    } else if dice.below(6) == 0 && low.abs() < 1e3 {
        // The least it can be, which is often "off".
        low
    } else if kind == "int" {
        match value.abs() {
            v if v < 1.0 => 1.0 + dice.below(5) as f64,
            v if v < 20.0 => value + *dice.pick(&[-2.0, -1.0, 1.0, 2.0, 3.0]),
            _ => (value * dice.between(0.5, 1.6)).round(),
        }
    } else if percent && high <= 100.0 {
        5.0 * dice.below((high / 5.0) as usize + 1) as f64
    } else if value != 0.0 {
        let new = value * dice.between(0.5, 1.6);
        // As many digits as a person would type.
        let step = 10f64.powf(new.abs().log10().floor() - 1.0);
        (new / step).round() * step
    } else {
        let (from, to) = match option["unit"].as_str().unwrap_or_default() {
            unit if unit.starts_with("mm/s²") || unit.starts_with("mm/s^2") => (500.0, 8000.0),
            unit if unit.starts_with("mm/s") => (10.0, 150.0),
            "°" => (5.0, 90.0),
            "s" => (1.0, 15.0),
            _ if percent => (5.0, 100.0),
            _ => (0.1, 1.0),
        };
        let new = dice.between(from, to);
        if to > 1.0 {
            new.round()
        } else {
            (new * 20.0).round() / 20.0
        }
    };
    let mut new = written(new.clamp(low, high.max(low)));
    if percent {
        new.push('%');
    }
    (new != now).then_some(new)
}

/// The changes of one case. Every other one is drawn from one group of
/// the pages, with the group's switch, its first setting, among them:
/// most settings do nothing until another is on.
fn case(
    pages: &Pages,
    settings: &Map<String, Value>,
    filaments: usize,
    most: usize,
    dice: &mut Dice,
) -> Vec<Change> {
    let wanted = 1 + dice.below(most);
    let group = (dice.below(2) == 0).then(|| dice.pick(&pages.groups));
    let mut changes: Vec<Change> = Vec::new();
    for turn in 0..wanted * 4 {
        if changes.len() == wanted {
            break;
        }
        let from = group.unwrap_or_else(|| dice.pick(&pages.groups));
        let key = if turn == 0 && group.is_some() {
            &from[0]
        } else {
            dice.pick(from)
        };
        if changes.iter().any(|change| change.key == *key) {
            continue;
        }
        let option = &pages.options[key];
        let now = held(settings, option, key);
        if let Some(to) = draw(key, option, &now, filaments, dice) {
            changes.push(Change {
                key: key.clone(),
                from: now,
                to,
            });
        }
    }
    changes
}

/// Every choice there is but the one the project has, each a case.
fn each(pages: &Pages, settings: &Map<String, Value>) -> Vec<Vec<Change>> {
    let mut seen = BTreeSet::new();
    let mut cases = Vec::new();
    for key in pages
        .groups
        .iter()
        .flatten()
        .filter(|key| seen.insert(*key))
    {
        let option = &pages.options[key];
        let now = held(settings, option, key);
        let choices: Vec<&str> = match option["type"].as_str() {
            // Both for one of a filament's own that is left to the printer.
            Some("bool") => vec!["0", "1"],
            Some("enum") => (option["values"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .collect(),
            _ => continue,
        };
        cases.extend(choices.into_iter().filter(|to| *to != now).map(|to| {
            vec![Change {
                key: key.clone(),
                from: now.clone(),
                to: to.to_owned(),
            }]
        }));
    }
    cases
}

/// A value for a number that is well off `now`, and still one that a person
/// might print with: half as much again, or six tenths of it where that is
/// more than the setting takes; for one that is off, something that turns it
/// on. None for what is no number, and for one that has no other value.
fn well_off(key: &str, option: &Value, now: &str, filaments: usize) -> Option<String> {
    let kind = option["type"].as_str()?;
    if !matches!(kind, "int" | "float" | "percent" | "float_or_percent") {
        return None;
    }
    let value: f64 = now.trim_end_matches('%').trim().parse().ok()?;
    if key.ends_with("_filament") {
        return (filaments > 1).then(|| if value == 2.0 { "1" } else { "2" }.to_owned());
    }
    let low = option["min"].as_f64().unwrap_or(f64::MIN);
    let high = option["max"].as_f64().unwrap_or(f64::MAX);
    let percent = now.ends_with('%') || kind == "percent";
    let unit = option["unit"].as_str().unwrap_or_default();
    // Less than nothing is "as another setting has it", but for an angle.
    let new = if value == 0.0 || (value < 0.0 && !(unit == "°" && value != -1.0)) {
        match unit {
            _ if percent => 50.0,
            _ if unit.starts_with("mm/s²") => 3000.0,
            _ if unit.starts_with("mm/s") => 40.0,
            _ if unit.starts_with("mm³/s") => 5.0,
            "mm³" => 20.0,
            "mm²" => 10.0,
            "°" => 30.0,
            "s" => 5.0,
            "%" => 50.0,
            "℃" | "°C" => 60.0,
            _ if kind == "int" => 2.0,
            _ => 0.4,
        }
    } else if matches!(unit, "℃" | "°C") {
        value + 10.0
    } else if key.ends_with("line_width") && !percent {
        // Twice the nozzle is the widest there is.
        value * 1.2
    } else if kind == "int" && (1.0..10.0).contains(&value) {
        value + 2.0
    } else if value * 1.5 <= high {
        value * 1.5
    } else {
        value * 0.6
    };
    let new = new.clamp(low, high.max(low));
    let mut new = written(if kind == "int" { new.round() } else { new });
    if percent {
        new.push('%');
    }
    (new != now).then_some(new)
}

/// Every number well off what the project has, each a case; `named` gives
/// the values to try by hand.
fn numbers(
    pages: &Pages,
    settings: &Map<String, Value>,
    filaments: usize,
    named: &BTreeMap<String, String>,
) -> Vec<Vec<Change>> {
    let mut seen = BTreeSet::new();
    (pages.groups.iter().flatten())
        .filter(|key| seen.insert(*key))
        .filter_map(|key| {
            let option = &pages.options[key];
            let mut now = held(settings, option, key);
            // A filament that leaves it to the printer has the printer's.
            let of = option["of"]
                .as_str()
                .filter(|_| now.is_empty() || now == "nil");
            let from = of.and_then(|of| Some((of, pages.options.get(of)?)));
            if let Some((of, theirs)) = from {
                now = held(settings, theirs, of);
            }
            let to = match named.get(key) {
                Some(value) => Some(value.clone()).filter(|value| *value != now),
                None => well_off(key, option, &now, filaments),
            }?;
            Some(vec![Change {
                key: key.clone(),
                from: now,
                to,
            }])
        })
        .collect()
}

/// The settings and values of a project's [`SHOWN`].
fn shown(text: &str) -> BTreeMap<String, String> {
    (text.lines().filter_map(|line| line.split_once('=')))
        .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

/// A project read once and written again with settings changed.
struct Project {
    name: String,
    path: PathBuf,
    settings: Map<String, Value>,
    filaments: usize,
    /// The numbers it was made to show and the values that show them.
    shows: Option<BTreeMap<String, String>>,
}

impl Project {
    fn open(path: &Path) -> Result<Project, Failure> {
        let mut text = String::new();
        let mut archive = zip::ZipArchive::new(File::open(path)?)?;
        (archive.by_name(SETTINGS))
            .map_err(|_| format!("{} has no settings of its own", path.display()))?
            .read_to_string(&mut text)?;
        let shows = match archive.by_name(SHOWN) {
            Ok(mut entry) => {
                let mut text = String::new();
                entry.read_to_string(&mut text)?;
                Some(shown(&text))
            }
            Err(_) => None,
        };
        let settings: Map<String, Value> = serde_json::from_str(&text)?;
        let filaments = (settings.get("filament_colour").and_then(Value::as_array))
            .map_or(1, |colours| colours.len().max(1));
        Ok(Project {
            name: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: path.to_owned(),
            settings,
            filaments,
            shows,
        })
    }

    fn write(&self, changes: &[Change], to: &Path) -> Result<(), Failure> {
        let mut settings = self.settings.clone();
        for change in changes {
            // A list has a value for each nozzle or filament: all of them.
            let value = match settings.get(&change.key) {
                Some(Value::Array(values)) => {
                    Value::Array(vec![change.to.clone().into(); values.len().max(1)])
                }
                _ => change.to.clone().into(),
            };
            settings.insert(change.key.clone(), value);
        }
        let mut from = zip::ZipArchive::new(File::open(&self.path)?)?;
        let mut out = zip::ZipWriter::new(File::create(to)?);
        for index in 0..from.len() {
            let entry = from.by_index_raw(index)?;
            if entry.name()? == SETTINGS {
                drop(entry);
                out.start_file(SETTINGS, zip::write::SimpleFileOptions::default())?;
                out.write_all(&serde_json::to_vec_pretty(&settings)?)?;
            } else {
                out.raw_copy_file(entry)?;
            }
        }
        out.finish()?;
        Ok(())
    }
}

/// How a slicer answered.
enum Answer {
    Sliced(Box<Judged>),
    /// It wrote no file and said why.
    Refused(String),
    /// It was killed by the system, or was stuck.
    Crashed(String),
}

/// Runs a slicer that should write `produces`; its words go to `log`.
fn ask(command: &mut Command, log: &Path, produces: &Path) -> Result<Answer, Failure> {
    let _ = fs::remove_file(produces);
    let output = File::create(log)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .spawn()?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > PATIENCE {
            child.kill()?;
            child.wait()?;
            return Ok(Answer::Crashed(format!(
                "no answer in {} s",
                PATIENCE.as_secs()
            )));
        }
        thread::sleep(Duration::from_millis(5));
    };
    if status.success() && produces.is_file() {
        let text = fs::read_to_string(produces)?;
        return Ok(Answer::Sliced(Box::new(Judged::new(&text))));
    }
    if status.code().is_none() {
        return Ok(Answer::Crashed(status.to_string()));
    }
    Ok(Answer::Refused(reason(
        &String::from_utf8_lossy(&fs::read(log)?),
        &status.to_string(),
    )))
}

/// The line of a log that says why nothing was written.
fn reason(log: &str, status: &str) -> String {
    let lines = || log.lines().map(str::trim).filter(|line| !line.is_empty());
    let line = lines()
        .find(|line| line.starts_with("error: "))
        .or_else(|| lines().rfind(|line| line.contains("[error]")))
        .or_else(|| lines().next_back())
        .unwrap_or("no word of why");
    // Without the reference's time, thread and level.
    let said = line
        .rsplit_once("[error]")
        .map_or(line, |(_, said)| said)
        .trim_start_matches("error: ")
        .trim();
    let short: String = said.chars().take(200).collect();
    format!("{short} ({status})")
}

/// The settings this engine's log says it does not follow.
fn noted(log: &str) -> BTreeSet<&str> {
    log.lines()
        .filter_map(|line| line.strip_prefix("note: "))
        .filter_map(|note| note.split([' ', ':', ',']).next())
        .collect()
}

/// What came of one case.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    /// Nothing was left to change, once what is not followed was out.
    Empty,
    Same,
    /// Both files are those of the project with its own settings.
    NoEffect,
    BothRefuse,
    Differs(Vec<Finding>),
    OnlyHereRefused(String),
    OnlyThereRefused(String),
    Crash(String),
}

impl Outcome {
    /// Whether `other`, of the same case with less changed, still shows
    /// what this one does.
    fn shown_by(&self, other: &Outcome) -> bool {
        match (self, other) {
            (Outcome::Differs(a), Outcome::Differs(b)) => {
                a.iter().any(|a| b.iter().any(|b| a.what == b.what))
            }
            (Outcome::OnlyHereRefused(a), Outcome::OnlyHereRefused(b))
            | (Outcome::OnlyThereRefused(a), Outcome::OnlyThereRefused(b))
            | (Outcome::Crash(a), Outcome::Crash(b)) => a == b,
            _ => false,
        }
    }

    fn is_finding(&self) -> bool {
        !matches!(
            self,
            Outcome::Empty | Outcome::Same | Outcome::NoEffect | Outcome::BothRefuse
        )
    }
}

/// What is known of a project sliced with its own settings.
#[derive(Clone, Debug, Default)]
struct Known {
    /// How far each amount is off, by what it is ([`Finding::gap`]).
    gaps: BTreeMap<String, f64>,
    /// [`Judged::commands`] of the reference's file and of this engine's.
    commands: Option<(u64, u64)>,
    /// And [`Judged::others`] of both.
    others: Option<(BTreeSet<String>, BTreeSet<String>)>,
}

struct Slicers<'a> {
    batch: &'a Batch,
    /// Settings found not to be followed, on the way.
    unfollowed: Mutex<BTreeSet<String>>,
    /// How many times the reference was run.
    asked: AtomicUsize,
}

impl Slicers<'_> {
    fn ours(&self, dir: &Path) -> Result<Answer, Failure> {
        ask(
            Command::new(&self.batch.engine)
                .arg("slice")
                .arg(dir.join("case.3mf"))
                .args(["--threads", "2", "--gcode"])
                .arg(dir.join("edge.gcode")),
            &dir.join("edge.log"),
            &dir.join("edge.gcode"),
        )
    }

    fn theirs(&self, dir: &Path) -> Result<Answer, Failure> {
        self.asked.fetch_add(1, Ordering::Relaxed);
        let out = dir.join("reference");
        ask(
            Command::new(&self.batch.reference)
                .current_dir(dir)
                .arg("--datadir")
                .arg(dir.join("reference-data"))
                .args([
                    "--no-hub",
                    "--no-thumbnails",
                    "--debug",
                    "2",
                    "--slice",
                    "1",
                    "--outputdir",
                ])
                .arg(&out)
                .arg(dir.join("case.3mf")),
            &dir.join("reference.log"),
            &out.join("plate_1.gcode"),
        )
    }

    /// Slices the project with `changes` in both. Changes this engine
    /// says it does not follow are taken out of `changes` first.
    fn compare(
        &self,
        project: &Project,
        changes: &mut Vec<Change>,
        known: &Known,
        dir: &Path,
    ) -> Result<Outcome, Failure> {
        fs::create_dir_all(dir)?;
        let ours = loop {
            project.write(changes, &dir.join("case.3mf"))?;
            let ours = self.ours(dir)?;
            let log = String::from_utf8_lossy(&fs::read(dir.join("edge.log"))?).into_owned();
            let noted = noted(&log);
            let before = changes.len();
            changes.retain(|change| {
                let follows = !noted.contains(change.key.as_str());
                if !follows {
                    self.unfollowed.lock().unwrap().insert(change.key.clone());
                }
                follows
            });
            if changes.is_empty() && before > 0 {
                return Ok(Outcome::Empty);
            }
            if changes.len() == before {
                break ours;
            }
        };
        Ok(match (self.theirs(dir)?, ours) {
            (Answer::Crashed(why), _) => Outcome::Crash(format!("the reference: {why}")),
            (_, Answer::Crashed(why)) => Outcome::Crash(format!("this engine: {why}")),
            (Answer::Refused(_), Answer::Refused(_)) => Outcome::BothRefuse,
            (Answer::Refused(why), _) => Outcome::OnlyThereRefused(why),
            (_, Answer::Refused(why)) => Outcome::OnlyHereRefused(why),
            (Answer::Sliced(theirs), Answer::Sliced(ours)) => {
                let mut found = differences(&theirs, &ours, self.batch.draw.within());
                found.retain(|finding| {
                    (known.gaps.get(&finding.what)).is_none_or(|gap| {
                        self.batch.draw.alone() && (finding.gap - gap).abs() > MOVED
                    })
                });
                let changed = known.commands.map_or((false, false), |(there, here)| {
                    (theirs.commands != there, ours.commands != here)
                });
                let one_sided = match changed {
                    (true, false) => Some("the reference"),
                    (false, true) => Some("this engine"),
                    _ => None,
                };
                if let Some((there, here)) = &known.others {
                    found.extend(told_otherwise(
                        &(&theirs.others - there),
                        &(&ours.others - here),
                    ));
                }
                if let Some(slicer) = one_sided.filter(|_| found.is_empty()) {
                    found.push(Finding {
                        what: format!("only {slicer} prints otherwise"),
                        detail: "too little to tell more".into(),
                        gap: 0.0,
                    });
                }
                if known.commands.is_some() && changed == (false, false) {
                    Outcome::NoEffect
                } else if found.is_empty() {
                    Outcome::Same
                } else {
                    Outcome::Differs(found)
                }
            }
        })
    }

    /// Runs a case and, where it shows something, puts back every change
    /// that showing it does not take.
    fn run(
        &self,
        project: &Project,
        mut changes: Vec<Change>,
        known: &Known,
        dir: &Path,
    ) -> Result<(Vec<Change>, Outcome), Failure> {
        let mut outcome = self.compare(project, &mut changes, known, dir)?;
        if outcome.is_finding() {
            let (mut index, alone) = (0, changes.len() < 2);
            while changes.len() > 1 && index < changes.len() {
                let mut fewer = changes.clone();
                fewer.remove(index);
                let less = self.compare(project, &mut fewer, known, dir)?;
                if outcome.shown_by(&less) {
                    (changes, outcome) = (fewer, less);
                } else {
                    index += 1;
                }
            }
            if self.batch.keep && !alone {
                // What is left in the folder is the last one tried.
                self.compare(project, &mut changes, known, dir)?;
            }
        }
        Ok((changes, outcome))
    }
}

/// A case that ran, by its number.
struct Ran {
    number: usize,
    project: usize,
    changes: Vec<Change>,
    outcome: Outcome,
}

pub fn run(batch: &Batch) -> Result<(), Failure> {
    let presets: &[&str] = match batch.draw.alone() {
        false => &["process"],
        true => &["process", "filament", "printer"],
    };
    let mut values = BTreeMap::new();
    let mut named = Vec::new();
    for setting in &batch.settings {
        let (key, value) = match setting.split_once('=') {
            Some((key, value)) if batch.draw == Draw::Numbers => (key, Some(value)),
            _ => (setting.as_str(), None),
        };
        named.push(key.to_owned());
        values.extend(value.map(|value| (key.to_owned(), value.to_owned())));
    }
    let pages = Pages::read(presets, &named)?;
    let projects: Vec<Project> = (batch.projects.iter())
        .map(|path| Project::open(path))
        .collect::<Result<_, _>>()?;
    let slicers = Slicers {
        batch,
        unfollowed: Mutex::new(BTreeSet::new()),
        asked: AtomicUsize::new(0),
    };
    let started = Instant::now();

    // Each project as it is: what differs already is not a finding, and
    // the judge is tried on mistakes made on purpose.
    let none = Known::default();
    // One made to show some numbers that this printer cannot print is None.
    let as_it_is =
        |index: usize, project: &Project| -> Result<Option<(Vec<Finding>, Known)>, Failure> {
            let dir = batch.work.join(format!("project-{index}"));
            let found = match slicers.compare(project, &mut Vec::new(), &none, &dir)? {
                Outcome::Same => Vec::new(),
                Outcome::Differs(found) => found,
                Outcome::BothRefuse if project.shows.is_some() => return Ok(None),
                other => return Err(format!("{} as it is: {other:?}", project.name).into()),
            };
            let text = fs::read_to_string(dir.join("edge.gcode"))?;
            let right = Judged::new(&text);
            for (name, spoiled) in planted(&text) {
                if differences(&right, &Judged::new(&spoiled), batch.draw.within()).is_empty() {
                    let name = format!("{}: {name}", project.name);
                    return Err(format!("{name}, planted on purpose, was not found").into());
                }
            }
            let there = Judged::new(&fs::read_to_string(dir.join("reference/plate_1.gcode"))?);
            let known = Known {
                gaps: (found.iter()).map(|f| (f.what.clone(), f.gap)).collect(),
                commands: (batch.draw.alone()).then_some((there.commands, right.commands)),
                others: (batch.draw.alone()).then(|| (there.others, right.others.clone())),
            };
            if !batch.keep {
                let _ = fs::remove_dir_all(&dir);
            }
            Ok(Some((found, known)))
        };
    let (next, answers) = (AtomicUsize::new(0), Mutex::new(BTreeMap::new()));
    thread::scope(|scope| {
        for _ in 0..batch.jobs.clamp(1, projects.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(project) = projects.get(index) else {
                        return;
                    };
                    let answer = as_it_is(index, project).map_err(|error| error.to_string());
                    answers.lock().unwrap().insert(index, answer);
                }
            });
        }
    });
    let answers: Vec<Option<(Vec<Finding>, Known)>> =
        (answers.into_inner().unwrap().into_values()).collect::<Result<_, _>>()?;
    let mut known = Vec::new();
    println!(
        "mistakes planted in each project's own G-code: all found\n\nwith their own settings:"
    );
    let mut refused = BTreeSet::new();
    for (index, (project, answer)) in projects.iter().zip(answers).enumerate() {
        let Some((found, own)) = answer else {
            println!("  {}: refused by both, left out", project.name);
            refused.insert(index);
            known.push(Known::default());
            continue;
        };
        println!(
            "  {}: {}",
            project.name,
            if found.is_empty() {
                "no difference".to_owned()
            } else {
                format!("{}; left out below", listed(&found))
            }
        );
        known.push(own);
    }

    // By project, every choice of it.
    let choices: Vec<(usize, Vec<Change>)> = match batch.draw {
        Draw::Random { .. } => Vec::new(),
        Draw::Each => (projects.iter().enumerate())
            .flat_map(|(index, project)| {
                (each(&pages, &project.settings).into_iter()).map(move |case| (index, case))
            })
            .collect(),
        Draw::Numbers => (projects.iter().enumerate())
            .filter(|(index, _)| !refused.contains(index))
            .flat_map(|(index, project)| {
                // One made to show some numbers is for those alone, unless
                // others are asked for.
                let own = project.shows.as_ref().filter(|_| batch.settings.is_empty());
                let values = own.unwrap_or(&values);
                let cases = numbers(&pages, &project.settings, project.filaments, values);
                (cases.into_iter())
                    .filter(move |case| {
                        own.is_none_or(|own| case.iter().all(|to| own.contains_key(&to.key)))
                    })
                    .map(move |case| (index, case))
            })
            .collect(),
    };
    let numbers: Vec<usize> = match batch.only {
        Some(number) => vec![number],
        None => (0..match batch.draw {
            Draw::Random { cases, .. } => cases,
            Draw::Each | Draw::Numbers => choices.len(),
        })
            .collect(),
    };
    let (next, ran) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let failed: Mutex<Option<String>> = Mutex::new(None);
    let work = || {
        while let Some(&number) = numbers.get(next.fetch_add(1, Ordering::Relaxed)) {
            if failed.lock().unwrap().is_some() {
                return;
            }
            let (index, changes) = match batch.draw {
                Draw::Random { seed, most, .. } => {
                    let mut dice = Dice(seed.wrapping_mul(0x1_0000_01b3) ^ number as u64);
                    dice.roll();
                    let index = number % projects.len();
                    let own = &projects[index];
                    let (settings, filaments) = (&own.settings, own.filaments);
                    (index, case(&pages, settings, filaments, most, &mut dice))
                }
                Draw::Each | Draw::Numbers => match choices.get(number) {
                    Some(choice) => choice.clone(),
                    None => continue,
                },
            };
            let project = &projects[index];
            let dir = batch.work.join(format!("case-{number}"));
            match slicers.run(project, changes, &known[index], &dir) {
                Ok((changes, outcome)) => {
                    if !(batch.keep && outcome.is_finding()) {
                        let _ = fs::remove_dir_all(&dir);
                    }
                    ran.lock().unwrap().push(Ran {
                        number,
                        project: index,
                        changes,
                        outcome,
                    });
                }
                Err(error) => {
                    *failed.lock().unwrap() = Some(format!("case {number}: {error}"));
                }
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..batch.jobs.clamp(1, numbers.len().max(1)) {
            scope.spawn(work);
        }
    });
    if let Some(error) = failed.into_inner().unwrap() {
        return Err(error.into());
    }
    let mut ran = ran.into_inner().unwrap();
    ran.sort_by_key(|ran| ran.number);
    print!("{}", report(&ran, &projects));
    let unfollowed = slicers.unfollowed.into_inner().unwrap();
    if !unfollowed.is_empty() {
        println!(
            "\ndrawn, but this engine says it does not follow them: {}",
            unfollowed.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    println!(
        "\n{}{:.0} s, the reference run {} times; --random-case N runs one case again",
        match batch.draw {
            Draw::Random { seed, .. } => format!("seed {seed}, "),
            Draw::Each | Draw::Numbers => String::new(),
        },
        started.elapsed().as_secs_f64(),
        slicers.asked.load(Ordering::Relaxed)
    );
    if batch.keep {
        println!("cases kept in {}", batch.work.display());
    }
    Ok(())
}

/// What the findings are in, the first few.
fn listed(found: &[Finding]) -> String {
    let mut out = (found.iter().take(6))
        .map(|finding| format!("{} ({})", finding.what, finding.detail))
        .collect::<Vec<_>>()
        .join(", ");
    if found.len() > 6 {
        write!(out, " and {} more", found.len() - 6).unwrap();
    }
    out
}

fn report(ran: &[Ran], projects: &[Project]) -> String {
    let count = |is: fn(&Outcome) -> bool| ran.iter().filter(|ran| is(&ran.outcome)).count();
    let tried: BTreeSet<&String> = (ran.iter())
        .flat_map(|ran| &ran.changes)
        .map(|change| &change.key)
        .collect();
    let mut out = String::new();
    writeln!(
        out,
        "\n{} cases: {} the same, {} differ, {} refused only here, {} refused only by the \
         reference, {} refused by both, {} crashed, {} with nothing left to compare; {} settings \
         compared",
        ran.len(),
        count(|o| matches!(o, Outcome::Same | Outcome::NoEffect)),
        count(|o| matches!(o, Outcome::Differs(_))),
        count(|o| matches!(o, Outcome::OnlyHereRefused(_))),
        count(|o| matches!(o, Outcome::OnlyThereRefused(_))),
        count(|o| matches!(o, Outcome::BothRefuse)),
        count(|o| matches!(o, Outcome::Crash(_))),
        count(|o| matches!(o, Outcome::Empty)),
        tried.len(),
    )
    .unwrap();
    // A choice that changes nothing was not tried on this project.
    let idle: Vec<String> = (ran.iter())
        .filter(|ran| ran.outcome == Outcome::NoEffect)
        .map(|ran| {
            let changes = ran.changes.iter().map(|c| format!("{} {}", c.key, c.to));
            let project = &projects[ran.project].name;
            format!("{} ({project})", changes.collect::<Vec<_>>().join(" + "))
        })
        .collect();
    if !idle.is_empty() {
        writeln!(
            out,
            "\nprinted alike by both whatever is chosen: {}",
            idle.join(", ")
        )
        .unwrap();
    }
    // Together by the settings they take, the most frequent first.
    let mut groups: BTreeMap<Vec<&str>, Vec<&Ran>> = BTreeMap::new();
    for ran in ran.iter().filter(|ran| ran.outcome.is_finding()) {
        let mut keys: Vec<&str> = ran.changes.iter().map(|c| c.key.as_str()).collect();
        keys.sort_unstable();
        groups.entry(keys).or_default().push(ran);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, cases)| std::cmp::Reverse(cases.len()));
    for (keys, cases) in groups {
        writeln!(out, "\n{}", keys.join(" + ")).unwrap();
        for case in cases {
            let changes: Vec<String> = (case.changes.iter())
                .map(|change| format!("{} {} -> {}", change.key, change.from, change.to))
                .collect();
            let what = match &case.outcome {
                Outcome::Differs(found) => listed(found),
                Outcome::OnlyHereRefused(why) => format!("refused only here: {why}"),
                Outcome::OnlyThereRefused(why) => format!("refused only by the reference: {why}"),
                Outcome::Crash(why) => format!("crash: {why}"),
                Outcome::Empty | Outcome::Same | Outcome::NoEffect | Outcome::BothRefuse => {
                    continue;
                }
            };
            writeln!(
                out,
                "  case {}, {}: {}\n    {what}",
                case.number,
                projects[case.project].name,
                changes.join("; ")
            )
            .unwrap();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_seed_draws_the_same_cases_within_range() {
        let pages = Pages::read(&["process"], &[]).unwrap();
        let settings = Map::new();
        let draw_all = || -> Vec<Vec<Change>> {
            (0..500u64)
                .map(|n| case(&pages, &settings, 2, 4, &mut Dice(n)))
                .collect()
        };
        let cases = draw_all();
        assert_eq!(cases, draw_all());
        let mut keys = BTreeSet::new();
        for change in cases.iter().flatten() {
            keys.insert(&change.key);
            assert_ne!(change.from, change.to, "{}", change.key);
            assert!(!LEFT_OUT.contains(&change.key.as_str()));
            let option = &pages.options[&change.key];
            // A number may be given choices too, and take others.
            if let ("enum", Some(values)) = (
                option["type"].as_str().unwrap(),
                option["values"].as_array(),
            ) {
                assert!(values.contains(&change.to.clone().into()), "{change:?}");
            }
            let number = change.to.trim_end_matches('%').parse::<f64>();
            if let (Ok(number), Some(low)) = (number, option["min"].as_f64()) {
                assert!(number >= low, "{change:?}");
            }
        }
        assert!(cases.iter().all(|case| (1..=4).contains(&case.len())));
        assert!(keys.len() > 250, "only {} settings drawn", keys.len());
    }

    #[test]
    fn every_other_choice_is_a_case_of_its_own() {
        let named = ["wall_loops", "brim_type", "z_hop_types", "filament_wipe"].map(String::from);
        let pages = Pages::read(&["process", "filament", "printer"], &named).unwrap();
        let settings: Map<String, Value> =
            serde_json::from_str(r#"{"brim_type": "no_brim", "z_hop_types": ["Normal Lift"]}"#)
                .unwrap();
        let cases = each(&pages, &settings);
        assert!(
            cases
                .iter()
                .all(|case| case.len() == 1 && case[0].from != case[0].to)
        );
        let of = |key: &str| cases.iter().filter(|case| case[0].key == key).count();
        // A number has no choices; of seven brims and four lifts one is held,
        // and the filament leaves its wipe to the printer.
        assert_eq!(named.each_ref().map(|key| of(key)), [0, 6, 3, 2]);
    }

    #[test]
    fn a_part_says_which_numbers_it_shows() {
        let own = shown("wall_loops=4\r\nseam_gap = 40%\n\n");
        let pairs: Vec<_> = own.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        assert_eq!(pairs, [("seam_gap", "40%"), ("wall_loops", "4")]);
    }

    #[test]
    fn every_number_is_tried_once_well_off_what_it_was() {
        let presets = ["process", "filament", "printer"];
        let pages = Pages::read(&presets, &[]).unwrap();
        let settings: Map<String, Value> = serde_json::from_str(
            r#"{"wall_loops": "2", "outer_wall_line_width": "0.42", "sparse_infill_density": "15%",
                "bottom_surface_density": "100%", "skirt_start_angle": "-135", "brim_type": "no_brim",
                "nozzle_temperature": ["220", "220"], "slow_down_layers": "0", "z_hop": ["0.4"],
                "filament_z_hop": ["nil"], "wall_filament": "1", "initial_layer_fan_speed": ["-1"]}"#,
        )
        .unwrap();
        let named = BTreeMap::from([("seam_gap".to_owned(), "40%".to_owned())]);
        let cases = numbers(&pages, &settings, 2, &named);
        assert!(cases.len() > 400, "{}", cases.len());
        let to = |key: &str| {
            let mut of = cases.iter().flatten().filter(|change| change.key == key);
            let change = of.next();
            assert!(of.next().is_none(), "{key} twice");
            change.map(|change| (change.from.as_str(), change.to.as_str()))
        };
        for (key, from, value) in [
            ("wall_loops", "2", "4"),
            ("outer_wall_line_width", "0.42", "0.504"),
            ("sparse_infill_density", "15%", "22.5%"),
            ("bottom_surface_density", "100%", "60%"),
            ("skirt_start_angle", "-135", "-180"),
            ("nozzle_temperature", "220", "230"),
            ("slow_down_layers", "0", "2"),
            ("filament_z_hop", "0.4", "0.6"),
            ("wall_filament", "1", "2"),
            ("initial_layer_fan_speed", "-1", "50"),
            ("seam_gap", "10%", "40%"),
        ] {
            assert_eq!(to(key), Some((from, value)), "{key}");
        }
        assert_eq!(to("brim_type"), None);
        for change in cases.iter().flatten() {
            let option = &pages.options[&change.key];
            let number: f64 = change.to.trim_end_matches('%').parse().unwrap();
            assert!(
                option["min"].as_f64().is_none_or(|low| number >= low),
                "{change:?}"
            );
        }
    }

    #[test]
    fn only_the_settings_named_are_drawn() {
        let pages = Pages::read(&["process"], &["wall_loops".into(), "brim_type".into()]).unwrap();
        for n in 0..50 {
            let case = case(&pages, &Map::new(), 1, 3, &mut Dice(n));
            assert!(!case.is_empty());
            assert!((case.iter()).all(|c| ["wall_loops", "brim_type"].contains(&c.key.as_str())));
        }
        assert!(Pages::read(&["process"], &["no_such_setting".into()]).is_err());
    }

    #[test]
    fn a_project_is_written_with_its_settings_changed_and_the_rest_kept() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.3mf"), dir.path().join("b.3mf"));
        let mut zip = zip::ZipWriter::new(File::create(&from).unwrap());
        for (name, text) in [
            ("3D/3dmodel.model", "<model/>"),
            (
                SETTINGS,
                r##"{"wall_loops": "2", "outer_wall_speed": ["60", "60"], "filament_colour": ["#FFF", "#000"]}"##,
            ),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let project = Project::open(&from).unwrap();
        assert_eq!(project.filaments, 2);
        let change = |key: &str, to: &str| Change {
            key: key.into(),
            from: String::new(),
            to: to.into(),
        };
        let changes = [change("wall_loops", "3"), change("outer_wall_speed", "45")];
        project.write(&changes, &to).unwrap();
        let written = Project::open(&to).unwrap();
        assert_eq!(written.settings["wall_loops"], "3");
        assert_eq!(
            written.settings["outer_wall_speed"],
            serde_json::json!(["45", "45"])
        );
        let mut model = String::new();
        zip::ZipArchive::new(File::open(&to).unwrap())
            .unwrap()
            .by_name("3D/3dmodel.model")
            .unwrap()
            .read_to_string(&mut model)
            .unwrap();
        assert_eq!(model, "<model/>");
    }

    #[test]
    fn logs_are_read_for_reasons_and_notes() {
        let log = "[2026-11-09 19:44:32.7] [0x1] [error]   run: too tall\nlast words\n";
        assert_eq!(reason(log, "exit 1"), "run: too tall (exit 1)");
        assert_eq!(
            reason("error: no such thing\n", "exit 1"),
            "no such thing (exit 1)"
        );
        let log = "note: raft_layers \"2\": not followed\nbed: x\nnote: a_key: set\n";
        assert_eq!(noted(log), BTreeSet::from(["raft_layers", "a_key"]));
    }
}
