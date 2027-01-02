//! The Home tab (GUI/HomePanel.cpp, `resources/web/home`): "Recent", the
//! projects last opened or saved, with their covers and what each file says
//! of itself.
//!
//! The list itself is the session's and is answered at once. Whatever needs
//! the files is asked on threads of their own and waited for only a moment:
//! a network drive that does not answer holds up neither the window nor the
//! files of another disk, and is asked once, not again with every look. (The
//! reference asks for the dates on its main thread too, MainFrame.cpp
//! `get_recent_projects`, and its window can hang there.)
//!
//! The page names only files of the list; any other path is refused.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, mpsc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use edge_3mf::Glance;
use serde_json::{Value, json};

use super::{Session, lock, name_from_path, normalized, shown};

/// The calls answered here.
pub(super) const JSON: [&str; 3] = ["home_recent", "home_recent_check", "home_recent_find"];
pub(super) const BYTES: [&str; 1] = ["home_cover"];

/// How long an answer waits for the files before it says which are still
/// being asked; and how long a picture is waited for.
const MOMENT: Duration = Duration::from_millis(250);
const PICTURE: Duration = Duration::from_secs(10);
/// The most files looked at in one call: more than a window shows.
const MOST: usize = 60;
/// The most threads that wait for files at a time.
const MOST_WAITING: usize = 64;
/// How long the answer of a slow disk holds before it is asked again.
const REST: Duration = Duration::from_secs(20);

/// What is known of a file.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seen {
    here: bool,
    /// When it was last written, in seconds since 1970, and its length.
    saved: Option<u64>,
    bytes: u64,
    /// Whether it was looked into, and what it says of itself: none for a
    /// model, or a file that is broken.
    read: bool,
    says: Option<Glance>,
}

#[derive(Debug, Default)]
struct Look {
    /// Since when it is being asked; none while it is not.
    since: Option<Instant>,
    seen: Option<Seen>,
    /// Until when that is good enough: set where the answer was slow.
    rests: Option<Instant>,
}

/// The files looked at, by path.
#[derive(Debug, Default)]
pub(super) struct Looks {
    of: Mutex<HashMap<String, Look>>,
    done: Condvar,
}

fn seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|since| since.as_secs())
}

pub(super) fn now() -> u64 {
    seconds(SystemTime::now()).unwrap_or_default()
}

fn is_3mf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"))
}

/// Asks the disk. What was read of the file before holds while its date and
/// length are the same.
fn look_at(path: &Path, before: Option<Seen>, says: bool) -> Seen {
    let Some(found) = std::fs::metadata(path).ok().filter(|it| it.is_file()) else {
        return Seen::default();
    };
    let saved = found.modified().ok().and_then(seconds);
    let same = before.filter(|was| was.saved == saved && was.bytes == found.len());
    let (read, known) = same.map_or((false, None), |was| (was.read, was.says));
    let now = says && !read;
    Seen {
        here: true,
        saved,
        bytes: found.len(),
        read: read || says,
        says: if now && is_3mf(path) {
            edge_3mf::glance(path).ok()
        } else {
            known
        },
    }
}

impl Looks {
    /// Looks at `paths`, waits for at most `within`, and answers what is
    /// known of each, and whether it is still being asked. One that is
    /// overdue already is not waited for. `says`: also what the files say.
    fn look(
        self: &Arc<Self>,
        paths: &[String],
        says: bool,
        within: Duration,
        ask: fn(&Path, Option<Seen>, bool) -> Seen,
    ) -> Vec<(Option<Seen>, bool)> {
        let until = Instant::now() + within;
        let mut of = lock(&self.of);
        let mut waiting: usize = of.values().filter(|look| look.since.is_some()).count();
        for path in paths {
            let look = of.entry(path.clone()).or_default();
            let rests = look.rests.is_some_and(|until| Instant::now() < until)
                && (look.seen.as_ref()).is_some_and(|seen| seen.read || !seen.here || !says);
            if look.since.is_some() || rests || waiting >= MOST_WAITING {
                continue;
            }
            look.since = Some(Instant::now());
            waiting += 1;
            let (looks, path, before) = (self.clone(), path.clone(), look.seen.clone());
            std::thread::spawn(move || {
                // Whatever a broken file does to the reading of it, the
                // path is free to be asked again.
                let seen = std::panic::catch_unwind(|| ask(Path::new(&path), before, says))
                    .unwrap_or_default();
                let mut of = lock(&looks.of);
                let look = of.entry(path).or_default();
                let slow = (look.since.take()).is_some_and(|since| since.elapsed() > MOMENT);
                look.rests = slow.then(|| Instant::now() + REST);
                look.seen = Some(seen);
                looks.done.notify_all();
            });
        }
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let due = |path: &String| {
                (of.get(path).and_then(|look| look.since))
                    .is_some_and(|since| since.elapsed() < within)
            };
            if left.is_zero() || !paths.iter().any(due) {
                break;
            }
            of = match self.done.wait_timeout(of, left) {
                Ok((of, _)) => of,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        (paths.iter())
            .map(|path| {
                of.get(path).map_or((None, false), |look| {
                    (look.seen.clone(), look.since.is_some())
                })
            })
            .collect()
    }

    /// The files of `paths` that are known to be gone, for the menu.
    pub(super) fn gone(self: &Arc<Self>, paths: &[String]) -> Vec<bool> {
        (self.look(paths, false, MOMENT, look_at).into_iter())
            .map(|(seen, _)| seen.is_some_and(|seen| !seen.here))
            .collect()
    }

    /// Whether a file is being asked for longer than an answer waits.
    fn overdue(&self, path: &str) -> bool {
        (lock(&self.of).get(path).and_then(|look| look.since))
            .is_some_and(|since| since.elapsed() > MOMENT)
    }
}

/// The folder a file is in, as it is read: from the person's own folder on,
/// and with the parts set apart.
fn folder_of(path: &Path, home: Option<&Path>) -> String {
    let Some(folder) = path.parent() else {
        return String::new();
    };
    let inside = home
        .and_then(|home| folder.strip_prefix(home).ok())
        .filter(|rest| !rest.as_os_str().is_empty());
    let Some(inside) = inside else {
        return shown(folder);
    };
    let parts: Vec<String> = (inside.components())
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join(" / ")
}

fn json_of(seen: &Seen) -> Value {
    let mut out = json!({ "here": seen.here, "saved": seen.saved });
    if let Some(says) = &seen.says {
        out["printer"] = json!(says.printer);
        out["process"] = json!(says.process);
        out["nozzles"] = json!(says.nozzles);
        out["objects"] = json!(says.objects);
        out["plates"] = json!(
            (says.plates.iter())
                .map(|(number, name)| json!({
                    "plate": number, "name": name, "picture": says.pictures.contains(number),
                }))
                .collect::<Vec<_>>()
        );
        out["filaments"] = json!(
            (says.filaments.iter())
                .map(|(colour, kind)| json!({ "colour": colour, "type": kind }))
                .collect::<Vec<_>>()
        );
        out["cover"] = json!(says.cover.is_some());
    }
    out
}

impl Session {
    /// The listed path `args` names (`path`).
    fn listed(&self, args: &Value) -> Result<String, String> {
        let path = super::needed(args, "path")?;
        let state = lock(&self.state);
        (state.store.data.recent_projects.iter())
            .find(|kept| *kept == path)
            .cloned()
            .ok_or_else(|| format!("{path} is not among the recent projects"))
    }

    /// A recent project's file the window may show in the system's file
    /// manager.
    pub fn recent_file(&self, path: &str) -> Result<PathBuf, String> {
        self.listed(&json!({ "path": path })).map(PathBuf::from)
    }

    /// `home_recent`: `{ recent: [{ path, name, folder, opened, project }] }`,
    /// the last opened first; `opened` in seconds since 1970, when it is
    /// known, and `project` the open project that is the file. Nothing is
    /// asked of a disk.
    fn home_recent(&self) -> Value {
        let home = std::env::home_dir();
        let state = lock(&self.state);
        let open: HashMap<String, u32> = (state.projects.iter())
            .filter_map(|project| {
                let path = project.file.as_ref()?.path.as_ref()?;
                Some((normalized(&shown(path), cfg!(windows)), project.id))
            })
            .collect();
        let data = &state.store.data;
        let recent: Vec<Value> = (data.recent_projects.iter())
            .map(|path| {
                json!({
                    "path": path,
                    "name": name_from_path(path),
                    "folder": folder_of(Path::new(path), home.as_deref()),
                    "opened": data.recent_opened.get(path),
                    "project": open.get(&normalized(path, cfg!(windows))),
                })
            })
            .collect();
        json!({ "recent": recent })
    }

    /// `home_recent_check`: what is known of `paths`, each `{ here, saved,
    /// printer, process, nozzles, objects, plates: [{ plate, name, picture }],
    /// filaments: [{ colour, type }], cover }`, none for one not known yet;
    /// `waiting`, the paths still being asked, to be asked about again.
    fn home_recent_check(&self, args: &Value) -> Result<Value, String> {
        let asked: Vec<&str> = (args.get("paths").and_then(Value::as_array))
            .ok_or("paths was not given")?
            .iter()
            .filter_map(Value::as_str)
            .take(MOST)
            .collect();
        let paths: Vec<String> = {
            let state = lock(&self.state);
            (state.store.data.recent_projects.iter())
                .filter(|path| asked.contains(&path.as_str()))
                .cloned()
                .collect()
        };
        let seen = self.recent_files.look(&paths, true, MOMENT, look_at);
        let mut files = serde_json::Map::new();
        let mut waiting = Vec::new();
        for (path, (seen, busy)) in paths.into_iter().zip(seen) {
            if let Some(seen) = &seen {
                files.insert(path.clone(), json_of(seen));
            }
            // The menu asks only whether a file is there.
            if busy || seen.is_none_or(|seen| seen.here && !seen.read) {
                waiting.push(path);
            }
        }
        Ok(json!({ "files": files, "waiting": waiting }))
    }

    /// `home_recent_find`: the project listed as `path` is now at `to`; its
    /// entry keeps its place and goes by that file from now on.
    fn home_recent_find(&self, args: &Value) -> Result<Value, String> {
        let path = self.listed(args)?;
        let to = PathBuf::from(super::needed(args, "to")?);
        if !to.is_file() {
            return Err(format!("{} is not there", to.display()));
        }
        if is_3mf(Path::new(&path)) && !is_3mf(&to) {
            return Err(format!("{} is not a project file", to.display()));
        }
        let to = shown(&to);
        let key = normalized(&to, cfg!(windows));
        let mut state = lock(&self.state);
        state.store.change(|data| {
            let opened = data.recent_opened.remove(&path);
            data.recent_projects
                .retain(|kept| *kept == path || normalized(kept, cfg!(windows)) != key);
            for kept in &mut data.recent_projects {
                if *kept == path {
                    kept.clone_from(&to);
                }
            }
            if let Some(opened) = opened {
                data.recent_opened.insert(to.clone(), opened);
            }
            data.tidy_recent();
        })?;
        drop(state);
        Ok(self.home_recent())
    }

    pub(super) fn home_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "home_recent" => Ok(self.home_recent()),
            "home_recent_check" => self.home_recent_check(args),
            _ => self.home_recent_find(args),
        }
    }

    /// `home_cover`: the picture of `path`, or of its `plate?`; empty when it
    /// has none.
    pub(super) fn home_bytes(&self, args: &Value) -> Result<Vec<u8>, String> {
        let path = self.listed(args)?;
        let plate =
            (args.get("plate").and_then(Value::as_u64)).and_then(|plate| u32::try_from(plate).ok());
        if self.recent_files.overdue(&path) {
            return Err(format!("{path} does not answer"));
        }
        let (say, hear) = mpsc::channel();
        let file = PathBuf::from(&path);
        std::thread::spawn(move || {
            let _ = say.send(edge_3mf::cover_of(&file, plate));
        });
        match hear.recv_timeout(PICTURE) {
            Ok(Ok(picture)) => Ok(picture.unwrap_or_default()),
            Ok(Err(error)) => Err(format!("{path}: {error}")),
            Err(_) => Err(format!("{path} does not answer")),
        }
    }
}

#[cfg(test)]
#[path = "home_tests.rs"]
mod tests;
