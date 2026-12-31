//! The objects of the jobs this app sent to Bambu Lab printers
//! (GUI/SkipObjects.cpp, the "skip index"). Such a printer says which of
//! them it has skipped, by their numbers, but neither their names nor where
//! they lie: that only the file knows. So a little of each file sent is
//! kept, for a week, whether the file itself is or not.
//!
//! It is about something that cannot be undone. Where two files of one name
//! went to a printer and it is not known which one runs, neither is taken.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::live::Job;
use crate::{device::parts::Point, hosts::kept::write_whole};

/// One plate sent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SentJob {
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
    pub bed: Option<[Point; 2]>,
    pub parts: Vec<SentPart>,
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

/// What became of the search for the job a printer is on.
#[derive(Clone, Debug, PartialEq)]
pub enum Search {
    Found(Arc<SentJob>),
    /// Several that differ go by its name.
    Unclear,
    None,
}

#[derive(Default)]
pub struct SentJobs {
    file: Option<PathBuf>,
    is_read: bool,
    /// The newest last.
    jobs: Vec<Arc<SentJob>>,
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

impl SentJob {
    fn json(&self) -> Value {
        let parts: Vec<Value> = (self.parts.iter())
            .map(|p| json!({ "number": p.number, "name": p.name, "outline": p.outline }))
            .collect();
        json!({
            "dev_id": self.dev_id, "name": self.name, "plate": self.plate, "time": self.time,
            "started": self.started, "labelled": self.labelled, "bed": self.bed, "parts": parts,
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

    /// Read when first asked for. One that cannot be read is as none: it
    /// says nothing that cannot be done without.
    fn read(&mut self) {
        if std::mem::replace(&mut self.is_read, true) {
            return;
        }
        let kept = (self.file.as_ref()).and_then(|file| std::fs::read(file).ok());
        let kept: Value = kept
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let jobs = kept["jobs"].as_array().into_iter().flatten();
        self.jobs = jobs.filter_map(SentJob::read).map(Arc::new).collect();
    }

    fn write(&mut self) {
        let oldest = now().saturating_sub(AGE);
        self.jobs.retain(|job| job.time >= oldest);
        let over = self.jobs.len().saturating_sub(MOST);
        self.jobs.drain(..over);
        if let Some(file) = &self.file {
            let jobs: Vec<Value> = self.jobs.iter().map(|job| job.json()).collect();
            // Unwritten, it is known until the app ends.
            let _ = write_whole(file, json!({ "jobs": jobs }).to_string().as_bytes(), true);
        }
    }

    /// A plate goes to the printer to be printed now: whatever went there
    /// before by that name is not what will run, even when it is not known
    /// how the sending ended.
    pub fn starts(&mut self, dev_id: &str, name: &str) {
        self.read();
        let (before, name) = (self.jobs.len(), key(name));
        (self.jobs).retain(|job| job.dev_id != dev_id || key(&job.name) != name);
        if self.jobs.len() != before {
            self.write();
        }
    }

    /// The printer has these now.
    pub fn add(&mut self, jobs: impl IntoIterator<Item = SentJob>) {
        self.read();
        let time = now();
        (self.jobs).extend(
            jobs.into_iter()
                .map(|job| Arc::new(SentJob { time, ..job })),
        );
        self.write();
    }

    /// The one the printer is on (`match_index`); `plate` as it says.
    pub fn of(&mut self, dev_id: &str, job: &Job, plate: Option<u32>) -> Search {
        self.read();
        let is_plate = |name: &str| {
            let name = name.rsplit('/').next().unwrap_or_default();
            name.starts_with("plate_") && name.ends_with(".gcode")
        };
        let names: Vec<String> = [&job.subtask, &job.gcode_file]
            .into_iter()
            .filter(|name| !is_plate(name))
            .map(|name| key(name))
            .filter(|name| !name.is_empty())
            .collect();
        let plate = plate.or_else(|| job.plate());
        let mut fits = self.jobs.iter().rev().filter(|sent| {
            sent.dev_id == dev_id
                && names.contains(&key(&sent.name))
                && plate.is_none_or(|plate| plate == sent.plate)
        });
        let Some(newest) = fits.next() else {
            return Search::None;
        };
        // One only stored may be the one started at the printer, or not.
        let same = |other: &Arc<SentJob>| other.parts == newest.parts;
        if newest.started || fits.all(same) {
            Search::Found(newest.clone())
        } else {
            Search::Unclear
        }
    }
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
            bed: Some([[0.0, 0.0], [256.0, 256.0]]),
            parts: vec![SentPart {
                number,
                name: "Cube".into(),
                outline: vec![[1.5, 2.0], [3.0, 4.0]],
            }],
            time: 0,
        }
    }

    fn on(name: &str, gcode_file: &str) -> Job {
        Job {
            subtask: name.into(),
            gcode_file: gcode_file.into(),
            id: String::new(),
        }
    }

    fn number(search: Search) -> Option<i64> {
        match search {
            Search::Found(job) => Some(job.parts[0].number),
            _ => None,
        }
    }

    #[test]
    fn the_job_is_found_by_its_name_and_plate_and_after_a_restart() {
        let folder = tempfile::tempdir().unwrap();
        let mut jobs = SentJobs::new(Some(folder.path().into()));
        jobs.add([
            sent("Two: Boats", 1, true, 7),
            sent("Two: Boats", 2, true, 8),
        ]);
        let mut jobs = SentJobs::new(Some(folder.path().into()));
        let plate_2 = on("two boats", "/data/Metadata/plate_2.gcode");
        assert_eq!(number(jobs.of("P", &plate_2, None)), Some(8));
        assert_eq!(
            number(jobs.of("P", &on("Two Boats.gcode.3mf", ""), Some(1))),
            Some(7)
        );
        assert_eq!(jobs.of("Q", &plate_2, None), Search::None);
        assert_eq!(jobs.of("P", &on("Boats", ""), None), Search::None);
        assert_eq!(
            jobs.of("P", &on("", "/data/Metadata/plate_1.gcode"), None),
            Search::None
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let kept = std::fs::metadata(folder.path().join("sent-objects.json")).unwrap();
            assert_eq!(kept.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn which_of_two_of_one_name_runs_is_not_guessed() {
        let mut jobs = SentJobs::new(None);
        jobs.add([sent("a", 1, true, 1)]);
        jobs.add([sent("a", 1, false, 1)]);
        assert_eq!(
            number(jobs.of("P", &on("a", ""), None)),
            Some(1),
            "they are the same"
        );
        jobs.add([sent("a", 1, false, 2)]);
        assert_eq!(jobs.of("P", &on("a", ""), None), Search::Unclear);
        // Sent anew to be printed, the others are not what runs, however
        // the sending ends.
        jobs.starts("P", "a");
        assert_eq!(jobs.of("P", &on("a", ""), None), Search::None);
        jobs.add([sent("a", 1, true, 3)]);
        assert_eq!(number(jobs.of("P", &on("a", ""), None)), Some(3));
    }

    #[test]
    fn so_many_are_kept_and_for_a_week() {
        let mut jobs = SentJobs::new(None);
        jobs.add((0..100).map(|n| sent(&format!("n{n}"), 1, true, n)));
        assert_eq!(jobs.jobs.len(), MOST);
        jobs.jobs[0] = Arc::new(sent("old", 1, true, 1));
        jobs.add([]);
        assert_eq!(jobs.jobs.len(), MOST - 1);
    }
}
