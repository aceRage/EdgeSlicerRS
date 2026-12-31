//! The objects of the jobs this app sent to Bambu Lab printers
//! (GUI/SkipObjects.cpp, the "skip index"). Such a printer says which of
//! them it has skipped, by their numbers, but neither their names nor where
//! they lie: that only the file knows. So a little of each file sent is
//! kept, for a week, whether the file itself is or not.
//!
//! It is about something that cannot be undone, and a printer names what it
//! prints by a name that any program may use. So a file of this app's is
//! what runs only while all of this holds: it is the first print of that
//! name since it was sent, the printer counts as many layers as the file
//! has, and no other file of that name went there. What is not known is not
//! guessed.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::{live::Job, machine::Machine};
use crate::{device::parts::Point, hosts::kept::write_whole};

/// One plate sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentJob {
    /// What it is told from the others by; given when it is added.
    pub id: String,
    pub dev_id: String,
    /// The name the printer was given.
    pub name: String,
    /// From 1.
    pub plate: u32,
    /// Seconds since 1970.
    pub time: u64,
    /// It was started as well, and not only stored on the printer.
    pub started: bool,
    pub labelled: bool,
    /// How many layers the file has.
    pub layers: Option<u32>,
    pub bed: Option<[Point; 2]>,
    pub parts: Vec<SentPart>,
    /// The first print of it, by the printer's number for that (`job_id`);
    /// "" for a printer that gives none. Found out later, not given.
    pub print: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentPart {
    pub number: i64,
    pub name: String,
    pub outline: Vec<Point>,
}

/// SkipObjects.hpp `INDEX_MAX_AGE_S`.
const AGE: u64 = 7 * 24 * 60 * 60;
const MOST: usize = 60;
/// A printer skips objects of a plate with 64 at most: of more, one is kept
/// to tell that there are more.
const PARTS: usize = 65;
const NAME: usize = 200;

/// The file is read or written for no longer than another copy of the app
/// takes for it.
const TURN: Duration = Duration::from_secs(2);
/// A printer whose connection was lost for longer may have begun something
/// else: it heats and measures its bed for minutes before the first layers.
const GAP: Duration = Duration::from_secs(120);
/// The reports of one start may name it piece by piece.
const BEGINS: Duration = Duration::from_secs(60);

/// What became of the search for the job a printer is on.
#[derive(Clone, Debug, PartialEq)]
pub enum Search {
    Found(Arc<SentJob>),
    /// Several that differ go by its name.
    Unclear,
    /// It is not the first print of that name since, or that is not known.
    Later,
    /// The printer counts other layers than the file has.
    Other,
    /// The printer has not said yet how many layers it has.
    Waits,
    None,
}

/// What a printer says it is doing, as far as it says which print that is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub job: Job,
    pub plate: Option<u32>,
    /// `Machine::print`.
    pub print: u64,
    /// The layer it is at, and how many there are, where it said so of
    /// this print.
    pub layer: Option<i64>,
    pub layers: Option<i64>,
    pub is_on: bool,
}

impl From<&Machine> for Heard {
    fn from(m: &Machine) -> Self {
        Self {
            job: Job {
                subtask: m.subtask.clone(),
                gcode_file: m.gcode_file.clone(),
                id: m.job_id.clone(),
            },
            plate: m.plate,
            print: m.print,
            layer: m.layer.filter(|_| m.told.layer),
            layers: m.total_layers.filter(|_| m.told.total_layers),
            is_on: m.printing(),
        }
    }
}

impl Heard {
    /// The names it goes by.
    fn names(&self) -> Vec<String> {
        let is_plate = |name: &str| {
            let name = name.rsplit('/').next().unwrap_or_default();
            name.starts_with("plate_") && name.ends_with(".gcode")
        };
        [&self.job.subtask, &self.job.gcode_file]
            .into_iter()
            .filter(|name| !is_plate(name))
            .map(|name| key(name))
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// The printer's own number for the print, where it gives one.
    fn id(&self) -> &str {
        match self.job.id.as_str() {
            "0" => "",
            id => id,
        }
    }

    fn fits(&self, dev_id: &str, sent: &SentJob) -> bool {
        let plate = self.plate.or_else(|| self.job.plate());
        sent.dev_id == dev_id
            && sent.is_kept()
            && self.names().contains(&key(&sent.name))
            && plate.is_none_or(|plate| plate == sent.plate)
    }
}

/// The print a printer is on.
struct On {
    heard: Heard,
    since: Instant,
    at: Instant,
}

impl On {
    /// Whether `now`, which has another number, is this print all the same:
    /// the connection was lost for a moment, or its start is told piece by
    /// piece. None: not known yet.
    fn goes_on(&self, now: &Heard) -> Option<bool> {
        let was = &self.heard;
        let is_id = was.id() == now.id() || was.id().is_empty() || now.id().is_empty();
        if was.names() != now.names() || self.at.elapsed() > GAP {
            return Some(false);
        }
        if self.since.elapsed() < BEGINS {
            return Some(true);
        }
        match (was.layer.unwrap_or(0), now.layer) {
            _ if !is_id => Some(false),
            (_, None) => None,
            (was, Some(now)) => Some(was > 0 && now >= was),
        }
    }
}

#[derive(Default)]
pub struct SentJobs {
    file: Option<PathBuf>,
    /// The file as it was when it was read: when it was written, its length.
    seen: Option<Option<(SystemTime, u64)>>,
    /// The newest last.
    jobs: Vec<Arc<SentJob>>,
    /// What each printer is on.
    on: HashMap<String, On>,
    /// The number of the last print there was when a plate was sent, by its
    /// entry; and until there is one, by printer and name.
    after: HashMap<String, u64>,
    begins: HashMap<(String, String), u64>,
    /// The number each entry's print has now.
    ties: HashMap<String, u64>,
}

/// A name as the printer and this app may each spell it (`name_key`): no
/// folder, no extension, no capitals, none of the characters a name on a
/// printer cannot have.
fn key(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.to_lowercase();
    let stem = [".gcode.3mf", ".3mf", ".gcode"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(&name);
    let plain = |c: &char| !"<>[]:/\\|?*\"".contains(*c);
    stem.chars().filter(plain).collect::<String>().trim().into()
}

fn now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |past| past.as_secs())
}

/// No other entry has it, in this copy of the app or in another.
fn new_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let past = SystemTime::now().duration_since(UNIX_EPOCH);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (past, own) = (past.map_or(0, |p| p.as_nanos()), std::process::id());
    format!("{past:x}-{own:x}-{next:x}")
}

fn cut(name: &mut String) {
    if name.len() > NAME {
        name.truncate(
            (0..=NAME)
                .rev()
                .find(|at| name.is_char_boundary(*at))
                .unwrap_or(0),
        );
    }
}

impl SentJob {
    fn is_kept(&self) -> bool {
        self.time >= now().saturating_sub(AGE)
    }

    fn json(&self) -> Value {
        let parts: Vec<Value> = (self.parts.iter())
            .map(|p| json!({ "number": p.number, "name": p.name, "outline": p.outline }))
            .collect();
        json!({
            "dev_id": self.dev_id, "name": self.name, "plate": self.plate, "time": self.time,
            "started": self.started, "labelled": self.labelled, "bed": self.bed, "parts": parts,
            "id": self.id, "layers": self.layers, "print": self.print,
        })
    }

    fn read(said: &Value) -> Option<Self> {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let point = |value: &Value| Some([value.get(0)?.as_f64()?, value.get(1)?.as_f64()?]);
        let parts = said["parts"].as_array()?.iter().map(|part| {
            let outline = part["outline"].as_array().into_iter().flatten();
            Some(SentPart {
                number: part["number"].as_i64()?,
                name: text(&part["name"])?,
                outline: outline.filter_map(point).collect(),
            })
        });
        Some(Self {
            id: text(&said["id"])?,
            layers: said["layers"].as_u64().and_then(|n| n.try_into().ok()),
            print: text(&said["print"]),
            dev_id: text(&said["dev_id"])?,
            name: text(&said["name"])?,
            plate: said["plate"].as_u64()?.try_into().ok()?,
            time: said["time"].as_u64()?,
            started: said["started"].as_bool()?,
            labelled: said["labelled"].as_bool()?,
            bed: point(&said["bed"][0])
                .zip(point(&said["bed"][1]))
                .map(|(a, b)| [a, b]),
            parts: parts.collect::<Option<_>>()?,
        })
    }
}

impl SentJobs {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self {
            file: folder.map(|folder| folder.join("sent-objects.json")),
            ..Self::default()
        }
    }

    fn stamp(file: &Path) -> Option<(SystemTime, u64)> {
        let of = std::fs::metadata(file).ok()?;
        Some((of.modified().ok()?, of.len()))
    }

    /// Read when first asked for, and when another copy of the app wrote
    /// it. One that cannot be read is as none: it says nothing that cannot
    /// be done without.
    fn read(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        let stamp = Self::stamp(file);
        if self.seen == Some(stamp) {
            return;
        }
        self.seen = Some(stamp);
        let kept = std::fs::read(file).ok();
        let kept: Value = kept
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let jobs = kept["jobs"].as_array().into_iter().flatten();
        self.jobs = jobs.filter_map(SentJob::read).map(Arc::new).collect();
    }

    /// Changes what the file holds at this moment, one copy of the app
    /// after the other.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Arc<SentJob>>)) {
        let turn = self.file.as_ref().and_then(|file| turn(file));
        self.read();
        change(&mut self.jobs);
        self.jobs.retain(|job| job.is_kept());
        let over = self.jobs.len().saturating_sub(MOST);
        self.jobs.drain(..over);
        let there = |id: &String| self.jobs.iter().any(|job| job.id == *id);
        self.after.retain(|id, _| there(id));
        self.ties.retain(|id, _| there(id));
        // Unwritten, it is known until the app ends.
        if let (Some(file), Some(_turn)) = (&self.file, turn) {
            let jobs: Vec<Value> = self.jobs.iter().map(|job| job.json()).collect();
            let _ = write_whole(file, json!({ "jobs": jobs }).to_string().as_bytes(), true);
            self.seen = Some(Self::stamp(file));
        }
    }

    /// A plate goes to the printer to be printed now: whatever went there
    /// before by that name is not what will run, even when it is not known
    /// how the sending ended. `print`: the last one it began so far.
    pub fn starts(&mut self, dev_id: &str, name: &str, print: u64) {
        self.read();
        let name = key(name);
        let is_it = |job: &Arc<SentJob>| job.dev_id == dev_id && key(&job.name) == name;
        if self.jobs.iter().any(is_it) {
            self.change(|jobs| jobs.retain(|job| !is_it(job)));
        }
        self.begins.insert((dev_id.to_owned(), name), print);
    }

    /// The printer has these now; `print` as above.
    pub fn add(&mut self, jobs: impl IntoIterator<Item = SentJob>, print: u64) {
        let time = now();
        let mut new = Vec::new();
        for mut job in jobs {
            (job.id, job.time, job.print) = (new_id(), time, None);
            if job.parts.len() >= PARTS {
                job.parts.truncate(PARTS);
                for part in &mut job.parts {
                    part.outline.clear();
                }
            }
            job.parts.iter_mut().for_each(|part| cut(&mut part.name));
            // It may have begun before the sending was said to be done.
            let begun = (self.begins).get(&(job.dev_id.clone(), key(&job.name)));
            let after = begun.filter(|_| job.started).map_or(print, |begun| *begun);
            self.after.insert(job.id.clone(), after);
            new.push(Arc::new(job));
        }
        self.begins.retain(|(dev_id, name), _| {
            !new.iter()
                .any(|j| j.dev_id == *dev_id && key(&j.name) == *name)
        });
        self.change(|jobs| jobs.extend(new));
        let on: Vec<String> = self.on.keys().cloned().collect();
        on.iter().for_each(|dev_id| self.tie(dev_id));
    }

    /// The printer said something: which print it is on, when that is
    /// another one than before.
    pub fn heard(&mut self, dev_id: &str, now: Heard) {
        if !now.is_on {
            self.on.remove(dev_id);
            return;
        }
        let at = Instant::now();
        let mut since = at;
        if let Some(on) = self.on.get_mut(dev_id) {
            if on.heard.print == now.print {
                let is_same = (&on.heard.job, on.heard.plate) == (&now.job, now.plate);
                (on.heard, on.at) = (now, at);
                if !is_same {
                    self.tie(dev_id);
                }
                return;
            }
            match on.goes_on(&now) {
                // It says where it is within a moment.
                None => return,
                Some(true) => {
                    let (was, is) = (on.heard.print, now.print);
                    since = on.since;
                    for tie in self.ties.values_mut().filter(|tie| **tie == was) {
                        *tie = is;
                    }
                    let of = |id: &String| {
                        (self.jobs.iter()).any(|job| job.id == *id && job.dev_id == dev_id)
                    };
                    let waits = self.after.iter_mut().filter(|(id, _)| of(id));
                    for (_, after) in waits.filter(|(_, after)| **after >= was) {
                        *after = is;
                    }
                }
                Some(false) => {}
            }
        }
        let on = On {
            heard: now,
            since,
            at,
        };
        self.on.insert(dev_id.to_owned(), on);
        self.tie(dev_id);
    }

    /// Ties what was sent to the print that is its first.
    fn tie(&mut self, dev_id: &str) {
        self.read();
        let Some(on) = self.on.get(dev_id) else {
            return;
        };
        let (now, mut firsts) = (&on.heard, Vec::new());
        for job in self.jobs.iter().filter(|job| now.fits(dev_id, job)) {
            let tie = self.ties.get(&job.id);
            match &job.print {
                // The printer's number for it may come a little later.
                Some(id) if tie == Some(&now.print) => {
                    if id != now.id() && !now.id().is_empty() {
                        firsts.push(job.id.clone());
                    }
                }
                // Tied by the app before it was closed, or by another copy.
                Some(id) if tie.is_none() && !id.is_empty() && id == now.id() => {
                    self.ties.insert(job.id.clone(), now.print);
                }
                Some(_) => {}
                None if now.print > self.after.get(&job.id).copied().unwrap_or(0) => {
                    self.ties.insert(job.id.clone(), now.print);
                    firsts.push(job.id.clone());
                }
                None => {}
            }
        }
        if firsts.is_empty() {
            return;
        }
        let id = now.id().to_owned();
        self.change(|jobs| {
            for job in jobs.iter_mut().filter(|job| firsts.contains(&job.id)) {
                Arc::make_mut(job).print = Some(id.clone());
            }
        });
    }

    /// The one the printer is on (`match_index`).
    pub fn of(&mut self, dev_id: &str, now: &Heard) -> Search {
        self.tie(dev_id);
        let mut fits = (self.jobs.iter().rev()).filter(|sent| now.fits(dev_id, sent));
        let Some(newest) = fits.next() else {
            return Search::None;
        };
        // One only stored may be the one started at the printer, or not.
        let same =
            |other: &Arc<SentJob>| other.parts == newest.parts && other.layers == newest.layers;
        if !newest.started && !fits.all(same) {
            return Search::Unclear;
        }
        if self.ties.get(&newest.id) != Some(&now.print) {
            return match now.layer {
                None => Search::Waits,
                Some(_) => Search::Later,
            };
        }
        match (newest.layers, now.layers) {
            (None, _) => Search::Unclear,
            (_, None) => Search::Waits,
            (Some(sent), Some(says)) if i64::from(sent) != says => Search::Other,
            _ => Search::Found(newest.clone()),
        }
    }
}

/// This copy's turn at the file, until it is dropped; None when another
/// does not give it back.
fn turn(file: &Path) -> Option<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let _ = file.parent().map(std::fs::create_dir_all);
    let lock = options.open(file.with_extension("lock")).ok()?;
    let until = Instant::now() + TURN;
    while let Err(why) = lock.try_lock() {
        if matches!(why, std::fs::TryLockError::Error(_)) || Instant::now() > until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Some(lock)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(name: &str, plate: u32, started: bool, number: i64) -> SentJob {
        SentJob {
            dev_id: "P".into(),
            name: name.into(),
            plate,
            started,
            labelled: true,
            layers: Some(120),
            bed: Some([[0.0, 0.0], [256.0, 256.0]]),
            parts: vec![SentPart {
                number,
                name: "Cube".into(),
                outline: vec![[1.5, 2.0], [3.0, 4.0]],
            }],
            ..SentJob::default()
        }
    }

    /// The printer is on its print of this number.
    fn on(print: u64, name: &str, gcode_file: &str) -> Heard {
        Heard {
            job: Job {
                subtask: name.into(),
                gcode_file: gcode_file.into(),
                id: String::new(),
            },
            print,
            layer: Some(3),
            layers: Some(120),
            is_on: true,
            ..Heard::default()
        }
    }

    fn with_id(id: &str, heard: Heard) -> Heard {
        let job = Job {
            id: id.into(),
            ..heard.job
        };
        Heard { job, ..heard }
    }

    /// What is found when the printer says this.
    fn now(jobs: &mut SentJobs, heard: &Heard) -> Search {
        jobs.heard("P", heard.clone());
        jobs.of("P", heard)
    }

    fn number(search: Search) -> Option<i64> {
        match search {
            Search::Found(job) => Some(job.parts[0].number),
            _ => None,
        }
    }

    /// As if it had not said anything for so long.
    fn quiet(jobs: &mut SentJobs, dev_id: &str, seconds: u64) {
        let past = Duration::from_secs(seconds);
        let on = jobs.on.get_mut(dev_id).unwrap();
        on.at = on.at.checked_sub(past).unwrap();
        on.since = on.since.checked_sub(past.max(BEGINS)).unwrap();
    }

    #[test]
    fn the_job_is_found_by_its_name_and_plate_and_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let mut jobs = SentJobs::new(Some(folder.path().into()));
        let two = [
            sent("Two: Boats", 1, true, 7),
            sent("Two: Boats", 2, true, 8),
        ];
        jobs.add(two, 4);
        let plate_2 = with_id("77", on(5, "two boats", "/data/Metadata/plate_2.gcode"));
        assert_eq!(number(now(&mut jobs, &plate_2)), Some(8));
        assert_eq!(jobs.of("Q", &plate_2), Search::None);
        // The app is closed and opened: it is known by the printer's number.
        let mut jobs = SentJobs::new(Some(folder.path().into()));
        assert_eq!(
            number(now(
                &mut jobs,
                &Heard {
                    print: 1,
                    ..plate_2
                }
            )),
            Some(8)
        );
        let plate_1 = Heard {
            plate: Some(1),
            ..with_id("78", on(2, "Two Boats.gcode.3mf", ""))
        };
        assert_eq!(number(now(&mut jobs, &plate_1)), Some(7));
        for other in [
            on(3, "Boats", ""),
            on(4, "", "/data/Metadata/plate_1.gcode"),
        ] {
            assert_eq!(now(&mut jobs, &other), Search::None);
        }
        // One the printer has no number for is not known again.
        jobs.add([sent("c", 1, true, 9)], 4);
        assert_eq!(number(now(&mut jobs, &on(5, "c", ""))), Some(9));
        let mut jobs = SentJobs::new(Some(folder.path().into()));
        assert_eq!(now(&mut jobs, &on(1, "c", "")), Search::Later);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in ["sent-objects.json", "sent-objects.lock"] {
                let kept = std::fs::metadata(folder.path().join(file)).unwrap();
                assert_eq!(kept.permissions().mode() & 0o777, 0o600, "{file}");
            }
        }
    }

    #[test]
    fn which_of_two_of_one_name_runs_is_not_guessed() {
        let mut jobs = SentJobs::new(None);
        jobs.add([sent("a", 1, true, 1)], 0);
        jobs.add([sent("a", 1, false, 1)], 0);
        assert_eq!(
            number(now(&mut jobs, &on(1, "a", ""))),
            Some(1),
            "they are the same"
        );
        jobs.add([sent("a", 1, false, 2)], 1);
        assert_eq!(now(&mut jobs, &on(2, "a", "")), Search::Unclear);
        // Sent anew to be printed, the others are not what runs, however
        // the sending ends.
        jobs.starts("P", "a", 2);
        assert_eq!(now(&mut jobs, &on(2, "a", "")), Search::None);
        // It began before the sending was said to be done.
        jobs.heard("P", on(3, "a", ""));
        jobs.add([sent("a", 1, true, 3)], 3);
        assert_eq!(number(jobs.of("P", &on(3, "a", ""))), Some(3));
    }

    /// Any program may send a file of the same name, and the printer's own
    /// screen may start one that lies there.
    #[test]
    fn only_the_first_print_of_the_name_is_ours() {
        let mut jobs = SentJobs::new(None);
        jobs.add([sent("a", 1, true, 1)], 4);
        assert_eq!(
            now(&mut jobs, &on(4, "a", "")),
            Search::Later,
            "from before"
        );
        let ended = Heard {
            is_on: false,
            ..on(4, "a", "")
        };
        jobs.heard("P", ended.clone());
        jobs.heard("P", on(5, "b", ""));
        quiet(&mut jobs, "P", 60);
        assert_eq!(number(now(&mut jobs, &on(6, "a", ""))), Some(1));
        // As many layers as the file has, or it is another.
        for (layers, wanted) in [(None, Search::Waits), (Some(121), Search::Other)] {
            let other = Heard {
                layers,
                ..on(6, "a", "")
            };
            assert_eq!(now(&mut jobs, &other), wanted);
        }
        jobs.heard("P", ended);
        assert_eq!(now(&mut jobs, &on(7, "a", "")), Search::Later);
        // A file that does not say how many it has is not vouched for.
        let silent = SentJob {
            layers: None,
            ..sent("s", 1, true, 1)
        };
        jobs.add([silent], 7);
        assert_eq!(now(&mut jobs, &on(8, "s", "")), Search::Unclear);
    }

    /// A lost connection gives a print another number.
    #[test]
    fn a_print_goes_on_after_a_short_silence_and_is_unknown_after_a_long_one() {
        let begun = |layer: i64| {
            let mut jobs = SentJobs::new(None);
            jobs.add([sent("a", 1, true, 1)], 0);
            let now = Heard {
                layer: Some(layer),
                ..on(1, "a", "")
            };
            jobs.heard("P", now);
            jobs
        };
        let again = |layer| Heard {
            layer,
            ..on(2, "a", "")
        };
        let mut jobs = begun(30);
        quiet(&mut jobs, "P", 90);
        assert_eq!(now(&mut jobs, &again(None)), Search::Waits);
        assert_eq!(number(now(&mut jobs, &again(Some(31)))), Some(1));
        for (at, quiet_for, says) in [(30, 90, 2), (30, 600, 31), (0, 90, 1)] {
            let mut jobs = begun(at);
            quiet(&mut jobs, "P", quiet_for);
            assert_eq!(
                now(&mut jobs, &again(Some(says))),
                Search::Later,
                "{at} {says}"
            );
        }
        // Another number of the printer's own: another print.
        let mut jobs = begun(30);
        jobs.heard("P", with_id("5", on(1, "a", "")));
        quiet(&mut jobs, "P", 90);
        let other = with_id("6", again(Some(31)));
        assert_eq!(now(&mut jobs, &other), Search::Later);
    }

    #[test]
    fn so_many_are_kept_and_for_a_week() {
        let mut jobs = SentJobs::new(None);
        jobs.add((0..100).map(|n| sent(&format!("n{n}"), 1, true, n)), 0);
        assert_eq!(jobs.jobs.len(), MOST);
        // Not found any more either, before anything is written.
        assert_eq!(number(now(&mut jobs, &on(1, "n99", ""))), Some(99));
        let last = jobs.jobs.last_mut().unwrap();
        Arc::make_mut(last).time -= AGE + 1;
        assert_eq!(jobs.of("P", &on(1, "n99", "")), Search::None);
        jobs.add([], 0);
        assert_eq!(jobs.jobs.len(), MOST - 1);
    }

    #[test]
    fn a_plate_of_too_many_objects_takes_little_room() {
        let mut jobs = SentJobs::new(None);
        let mut many = sent("a", 1, true, 1);
        many.parts[0].name = "\u{fc}".repeat(500);
        many.parts = vec![many.parts[0].clone(); 3000];
        jobs.add([many], 0);
        let Search::Found(kept) = now(&mut jobs, &on(1, "a", "")) else {
            panic!("it is there")
        };
        assert_eq!(kept.parts.len(), PARTS);
        let is_small = |part: &SentPart| part.name.len() == NAME && part.outline.is_empty();
        assert!(kept.parts.iter().all(is_small));
    }

    /// The app is open twice, and both send.
    #[test]
    fn two_copies_of_the_app_share_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let copy = || SentJobs::new(Some(folder.path().into()));
        let (mut one, mut other) = (copy(), copy());
        one.add([sent("a", 1, true, 1)], 0);
        assert_eq!(number(now(&mut other, &on(1, "a", ""))), Some(1));
        other.add([sent("b", 1, true, 2)], 1);
        one.add([sent("c", 1, true, 3)], 0);
        std::thread::scope(|scope| {
            for name in ["d", "e"] {
                scope.spawn(move || {
                    let mut jobs = copy();
                    for at in 0..10 {
                        jobs.add([sent(&format!("{name}{at}"), 1, true, at)], 0);
                    }
                });
            }
        });
        other.heard("P", on(9, "x", ""));
        other.tie("P");
        assert_eq!(other.jobs.len(), 23);
        // While another holds it, it is not written, but known.
        let held = turn(&folder.path().join("sent-objects.json")).unwrap();
        one.add([sent("f", 1, true, 6)], 9);
        assert!(one.jobs.iter().any(|job| job.name == "f"));
        drop(held);
        other.tie("P");
        assert_eq!(other.jobs.len(), 23);
    }
}
