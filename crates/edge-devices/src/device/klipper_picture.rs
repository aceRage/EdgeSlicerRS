//! The picture of the file a Klipper printer is on: the preview the slicer
//! wrote into the G-code, which Moonraker takes out of it and names among
//! the file's details, which are read with the printer's state anyway. The
//! picture is fetched when somebody looks, once for each new file, and once
//! more when a file is printed again (it may have been sent anew under its
//! name).

use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

/// How often a picture is asked for that cannot be had.
const TRIES: u32 = 3;
/// A larger picture (as base64) is fetched again rather than kept: the hub
/// is to run on a small computer.
const KEPT: usize = 1 << 20;

#[derive(Default)]
struct Job {
    file: String,
    on_job: bool,
    /// Another number, another picture: also after this program was
    /// started again, as a phone keeps pictures by it.
    number: u64,
    /// Where the printer has it.
    path: Option<String>,
    picture: Option<String>,
    failures: u32,
}

/// The pictures of the printers' jobs, by printer.
#[derive(Default)]
pub struct Pictures(Mutex<HashMap<String, Job>>);

impl Pictures {
    fn jobs(&self) -> MutexGuard<'_, HashMap<String, Job>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number of the picture of `file`, which `printer` is on; `path`
    /// is where it says it has it, if it says so just now.
    pub fn of(&self, printer: &str, file: &str, on_job: bool, path: Option<String>) -> Option<u64> {
        let mut jobs = self.jobs();
        if file.is_empty() {
            jobs.remove(printer);
            return None;
        }
        let job = jobs.entry(printer.to_owned()).or_default();
        if job.file != file || (on_job && !job.on_job) {
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = now.map_or(0, |past| past.as_millis() as u64);
            *job = Job {
                file: file.to_owned(),
                number: now.max(job.number + 1),
                ..Job::default()
            };
        }
        job.on_job = on_job;
        if path.is_some() {
            job.path = path;
        }
        job.path.as_ref().map(|_| job.number)
    }

    /// Picture `number`, a `data:` URL; `fetch` gets it from its path.
    pub fn picture(
        &self,
        printer: &str,
        number: u64,
        fetch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Option<String> {
        let path = {
            let jobs = self.jobs();
            let job = jobs.get(printer).filter(|job| job.number == number)?;
            if job.picture.is_some() {
                return job.picture.clone();
            }
            job.path.clone().filter(|_| job.failures < TRIES)?
        };
        let answer = fetch(&path);
        let mut jobs = self.jobs();
        if let Some(job) = jobs.get_mut(printer).filter(|job| job.number == number) {
            match &answer {
                Ok(picture) if picture.len() <= KEPT => job.picture = Some(picture.clone()),
                Ok(_) => {}
                Err(_) => job.failures += 1,
            }
        }
        answer.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_picture_is_fetched_once_for_each_file_and_each_start_of_it() {
        let pictures = Pictures::default();
        let of = |file: &str, on_job| pictures.of("a", file, on_job, Some(format!("{file}.png")));
        assert_eq!(of("", false), None);
        let first = of("cube.gcode", true).unwrap();
        for on_job in [true, true, false, false] {
            assert_eq!(of("cube.gcode", on_job), Some(first));
        }
        // An answer without the file's details changes nothing.
        assert_eq!(pictures.of("a", "cube.gcode", false, None), Some(first));
        // Printed again, then another file.
        let again = of("cube.gcode", true).unwrap();
        let other = of("boat.gcode", true).unwrap();
        assert!(first < again && again < other);
        let fetched = Cell::new(0);
        let get = |number| {
            pictures.picture("a", number, |path| {
                fetched.set(fetched.get() + 1);
                Ok(path.to_owned())
            })
        };
        assert_eq!(get(other).as_deref(), Some("boat.gcode.png"));
        assert_eq!(get(other).as_deref(), Some("boat.gcode.png"));
        assert_eq!((get(first), get(0)), (None, None));
        assert_eq!(fetched.get(), 1);
        assert!(
            pictures
                .picture("b", other, |_| Ok(String::new()))
                .is_none()
        );
    }

    #[test]
    fn one_that_cannot_be_had_is_not_asked_for_without_end() {
        let pictures = Pictures::default();
        assert_eq!(pictures.of("a", "x.gcode", true, None), None);
        let number = pictures.of("a", "x.gcode", true, Some("p".into())).unwrap();
        let tried = Cell::new(0);
        for _ in 0..10 {
            let got = pictures.picture("a", number, |_| {
                tried.set(tried.get() + 1);
                Err("HTTP 404".into())
            });
            assert!(got.is_none());
        }
        assert_eq!(tried.get(), TRIES);
    }

    #[test]
    fn a_large_picture_is_not_kept() {
        let pictures = Pictures::default();
        let number = pictures.of("a", "x", true, Some("p".into())).unwrap();
        let get = |size| pictures.picture("a", number, |_| Ok("x".repeat(size)));
        assert_eq!(get(KEPT + 1).unwrap().len(), KEPT + 1);
        assert_eq!(get(5).unwrap().len(), 5);
        assert_eq!(get(9).unwrap().len(), 5);
    }
}
