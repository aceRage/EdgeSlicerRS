//! What was sent to a printer, from every project (GUI/GcodeArchive.cpp):
//! "Print History" of the Home tab. Each plate's own list stays in its
//! project (`print_history.rs`); this one is the computer's.
//!
//! Two things, which the reference has as one:
//! - the list: what, when, to which printer, how long, how much, with a
//!   small cover. In the data folder, `sent/list.jsonl`, one line for each
//!   send, and `sent/covers`. The latest 100, unless "Prints to keep" says
//!   otherwise;
//! - copies of the G-code, kept once "Store G-Code Files" is on, in a folder
//!   the person may choose, and only so many: the oldest copies go, their
//!   entries stay. (The reference records nothing while that is off, and
//!   deletes the entry with its file.)
//!
//! Nothing here holds up a send or makes one fail: the list is written by
//! one thread, the copies by another, each after the plate has gone. What
//! went wrong is kept to be told ([`Sent::problem`]).
//!
//! The list only ever grows by whole lines, so several windows and copies of
//! the app can write at once. A line this build cannot read, of a newer one
//! or broken, is left as it is and passed over. Only taking entries off
//! writes the file again, with the others held off meanwhile.
//!
//! No address, serial number, access code or key is put down: a printer is
//! its name, and where that is one of those, its model.

use std::{
    collections::{HashMap, HashSet},
    fs::{File, OpenOptions, TryLockError},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{Session, i18n::tr, lock, prefs};

/// "Store G-Code Files", "Storage folder" and how many files to keep, by
/// the reference's keys (Preferences.cpp "G-Code Archive").
pub(super) const STORES: &str = "ultra_gcode_archive";
pub(super) const FOLDER: &str = "ultra_gcode_archive_dir";
pub(super) const MOST: &str = "ultra_gcode_archive_max";
/// "Prints to keep": how long the list gets, 0 for no end. This app's own.
pub(super) const LENGTH: &str = "print_history_max";

/// The form of a line that this build writes and reads.
const FORM: u64 = 1;
/// How long the others are waited for before the list is written.
const PATIENCE: Duration = Duration::from_secs(10);
/// The largest cover that is kept, in bytes.
const LARGEST_COVER: usize = 512 << 10;

/// A filament that was used.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Film {
    /// `#RRGGBB`, as the project has it.
    pub(super) colour: String,
    pub(super) kind: String,
    pub(super) grams: f64,
}

/// Where a copy of the G-code was put: this app's own file, by a name that
/// holds the entry's id.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Kept {
    pub(super) folder: PathBuf,
    pub(super) file: String,
    pub(super) bytes: u64,
}

/// One send. What is not known is empty, or 0.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Entry {
    pub(super) id: String,
    /// Seconds since 1970, and how far the clock here was from UTC then, in
    /// minutes.
    pub(super) time: i64,
    pub(super) offset: i32,
    /// The project's name, and its file when it had one.
    pub(super) project: String,
    pub(super) path: Option<String>,
    /// The plates that went, by number, and the name of a single one.
    pub(super) plates: Vec<u32>,
    pub(super) plate_name: String,
    pub(super) printer: String,
    pub(super) model: String,
    /// The reference's word for the way, and what was done
    /// (`PrintAction::key`).
    pub(super) connection: String,
    pub(super) action: String,
    /// The file's name as the printer has it.
    pub(super) file: String,
    pub(super) seconds: u32,
    pub(super) grams: f64,
    pub(super) filaments: Vec<Film>,
    pub(super) kept: Option<Kept>,
}

/// Whether an entry's id is one of ours: twelve digits. It becomes part of
/// the names of files.
fn is_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Entry {
    fn line(&self) -> String {
        json!({
            "v": FORM,
            "id": self.id, "time": self.time, "offset": self.offset,
            "project": self.project, "path": self.path,
            "plates": self.plates, "plate_name": self.plate_name,
            "printer": self.printer, "model": self.model,
            "connection": self.connection, "action": self.action, "file": self.file,
            "seconds": self.seconds, "grams": self.grams,
            "filaments": (self.filaments.iter())
                .map(|film| json!({ "colour": film.colour, "type": film.kind, "grams": film.grams }))
                .collect::<Vec<_>>(),
            "copy": self.kept.as_ref().map(|kept| json!({
                "folder": super::shown(&kept.folder), "file": kept.file, "bytes": kept.bytes,
            })),
        })
        .to_string()
    }

    /// None for a line that is broken or of another form.
    fn of(line: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value["v"].as_u64() != Some(FORM) {
            return None;
        }
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        let small = |value: &Value| (value.as_u64()).and_then(|it| u32::try_from(it).ok());
        let id = text(&value["id"]);
        let time = value["time"].as_i64()?;
        if !is_id(&id) {
            return None;
        }
        let list = |key: &str| value[key].as_array().cloned().unwrap_or_default();
        Some(Self {
            time,
            offset: (value["offset"].as_i64())
                .and_then(|it| i32::try_from(it).ok())
                .unwrap_or_default(),
            project: text(&value["project"]),
            path: (value["path"].as_str())
                .filter(|path| !path.is_empty())
                .map(str::to_owned),
            plates: list("plates").iter().filter_map(small).collect(),
            plate_name: text(&value["plate_name"]),
            printer: text(&value["printer"]),
            model: text(&value["model"]),
            connection: text(&value["connection"]),
            action: text(&value["action"]),
            file: text(&value["file"]),
            seconds: small(&value["seconds"]).unwrap_or_default(),
            grams: value["grams"].as_f64().unwrap_or_default(),
            filaments: (list("filaments").iter())
                .map(|film| Film {
                    colour: text(&film["colour"]),
                    kind: text(&film["type"]),
                    grams: film["grams"].as_f64().unwrap_or_default(),
                })
                .collect(),
            kept: Kept::of(&value["copy"], &id),
            id,
        })
    }
}

impl Kept {
    /// Only a file of a name this app gives for the entry `id`: whatever
    /// else a changed list names is never opened, shown or deleted.
    fn of(value: &Value, id: &str) -> Option<Self> {
        let folder = PathBuf::from(value["folder"].as_str()?);
        let file = value["file"].as_str()?.to_owned();
        let plain = Path::new(&file).file_name()? == file.as_str() && !file.contains(['/', '\\']);
        let ours = ENDINGS
            .iter()
            .any(|ending| file.ends_with(&format!("-{id}{ending}")));
        (plain && ours && folder.is_absolute()).then_some(Self {
            folder,
            file,
            bytes: value["bytes"].as_u64()?,
        })
    }

    pub(super) fn path(&self) -> PathBuf {
        self.folder.join(&self.file)
    }

    /// What the copy is called until it is whole.
    fn part(&self) -> String {
        format!("{}.part", self.file)
    }

    /// Takes away what a copy that was broken off left, a day later.
    fn sweep(&self) {
        let part = self.folder.join(self.part());
        let old = (std::fs::metadata(&part).ok())
            .and_then(|facts| facts.modified().ok()?.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(86_400));
        if old {
            let _ = std::fs::remove_file(part);
        }
    }

    /// Whether the file there is the one this app wrote: one that was changed
    /// since is the person's.
    pub(super) fn is_there(&self) -> bool {
        std::fs::symlink_metadata(self.path())
            .is_ok_and(|facts| facts.is_file() && facts.len() == self.bytes)
    }
}

/// What the file that went is: the G-code's text, a sliced file that is
/// nobody else's once it went, or one that stays where it is.
pub(super) enum Carried {
    Text(Arc<Vec<u8>>),
    Ours(Held),
    Theirs(PathBuf),
}

/// A second name of a file that is deleted once it went, in a folder of its
/// own, which goes with this.
pub(super) struct Held(PathBuf);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        if let Some(folder) = self.0.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

const ENDINGS: [&str; 2] = [".gcode.3mf", ".gcode"];

impl Carried {
    fn ending(&self) -> &'static str {
        match self {
            Self::Text(_) => ".gcode",
            _ => ".gcode.3mf",
        }
    }

    /// A file the send deletes: held by another name beside its folder,
    /// which takes no time. None when it cannot be.
    pub(super) fn passing(path: &Path) -> Option<Self> {
        let mut beside = path.parent()?.as_os_str().to_owned();
        beside.push("-sent");
        let beside = PathBuf::from(beside);
        std::fs::create_dir_all(&beside).ok()?;
        let held = Held(beside.join(path.file_name()?));
        std::fs::hard_link(path, &held.0)
            .or_else(|_| std::fs::copy(path, &held.0).map(|_| ()))
            .ok()?;
        Some(Self::Ours(held))
    }

    fn path(&self) -> Option<&Path> {
        match self {
            Self::Text(_) => None,
            Self::Ours(held) => Some(&held.0),
            Self::Theirs(path) => Some(path),
        }
    }

    fn bytes(&self) -> u64 {
        match (self, self.path()) {
            (Self::Text(text), _) => text.len() as u64,
            (_, Some(path)) => std::fs::metadata(path).map_or(0, |facts| facts.len()),
            _ => 0,
        }
    }

    /// The whole file under its name, or nothing: written beside it first.
    /// Never over a file that is there.
    fn write(&self, kept: &Kept) -> Result<(), String> {
        let path = kept.path();
        let failed = |error: std::io::Error| format!("{}: {error}", path.display());
        std::fs::create_dir_all(&kept.folder).map_err(failed)?;
        if path.exists() {
            return Err(format!("{} is there already", path.display()));
        }
        let beside = kept.folder.join(kept.part());
        let written = match (self, self.path()) {
            (Self::Text(text), _) => std::fs::write(&beside, text.as_slice()),
            (_, Some(from)) => std::fs::copy(from, &beside).map(|_| ()),
            _ => Ok(()),
        };
        written
            .and_then(|()| std::fs::rename(&beside, &path))
            .map_err(|error| {
                let _ = std::fs::remove_file(&beside);
                failed(error)
            })
    }
}

/// Letters that every system takes in a file's name (`sanitize`).
fn safe(text: &str, most: usize) -> String {
    let text: String = (text.chars())
        .map(|c| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' => c,
            _ => '_',
        })
        .take(most)
        .collect();
    text.trim_matches(['.', '_']).to_owned()
}

/// `20261005-160322_Workshop-U1_boat_plate_1-0123456789ab.gcode`: when,
/// where, what, and the entry's own id, so that no two are ever the same.
fn copy_name(entry: &Entry, ending: &str) -> String {
    let stem = (ENDINGS.iter())
        .find_map(|ending| entry.file.strip_suffix(ending))
        .unwrap_or(&entry.file);
    let when = chrono::DateTime::from_timestamp(entry.time + i64::from(entry.offset) * 60, 0)
        .map(|at| at.format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_default();
    let words = [when, safe(&entry.printer, 40), safe(stem, 80)];
    let words: Vec<String> = words.into_iter().filter(|word| !word.is_empty()).collect();
    format!("{}-{}{ending}", words.join("_"), entry.id)
}

/// Where the copies go and how many stay.
#[derive(Clone, Debug)]
pub(super) struct Store {
    pub(super) folder: PathBuf,
    pub(super) most: usize,
}

/// The list in a data folder.
#[derive(Clone, Debug)]
pub(super) struct Shelf(PathBuf);

/// What a list holds: its entries as they were written, and how many lines
/// this build could not read.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Found {
    pub(super) entries: Vec<Entry>,
    pub(super) unread: usize,
}

impl Shelf {
    pub(super) fn in_data(data: &Path) -> Self {
        Self(data.join("sent"))
    }

    fn list(&self) -> PathBuf {
        self.0.join("list.jsonl")
    }

    pub(super) fn cover(&self, id: &str) -> PathBuf {
        self.0.join("covers").join(format!("{id}.png"))
    }

    fn failed(&self, error: &std::io::Error) -> String {
        format!("{}: {error}", self.list().display())
    }

    /// Holds the others off the list, in this window or another copy of the
    /// app; none when they do not let go of it, or the disk has no locks.
    fn hold(&self) -> Option<File> {
        let file = (OpenOptions::new().create(true).truncate(false).write(true))
            .open(self.0.join("list.lock"))
            .ok()?;
        let until = Instant::now() + PATIENCE;
        loop {
            match file.try_lock() {
                Ok(()) => return Some(file),
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return None,
            }
        }
    }

    pub(super) fn read(&self) -> Result<Found, String> {
        let bytes = match std::fs::read(self.list()) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Found::default());
            }
            Err(error) => return Err(self.failed(&error)),
        };
        let mut read = Found::default();
        for line in bytes.split(|byte| *byte == b'\n') {
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match Entry::of(line) {
                Some(entry) => read.entries.push(entry),
                None => read.unread += 1,
            }
        }
        Ok(read)
    }

    /// Puts an entry at the end of the list. Without the hold it is put there
    /// all the same: a line at the end harms no other.
    pub(super) fn add(&self, entry: &Entry) -> Result<(), String> {
        let add = || {
            std::fs::create_dir_all(&self.0)?;
            let _held = self.hold();
            let mut file =
                (OpenOptions::new().create(true).read(true).append(true)).open(self.list())?;
            // A line that broke off in the middle does not take this one with
            // it.
            let mut line = Vec::new();
            if file.metadata()?.len() > 0 {
                let mut last = [0];
                file.seek(SeekFrom::End(-1))?;
                file.read_exact(&mut last)?;
                if last != *b"\n" {
                    line.push(b'\n');
                }
            }
            line.extend(entry.line().into_bytes());
            line.push(b'\n');
            file.write_all(&line)
        };
        add().map_err(|error| self.failed(&error))
    }

    /// Takes entries off, with their covers. Every other line stays byte for
    /// byte, those of a newer build as well.
    fn remove(&self, ids: &HashSet<String>) -> Result<(), String> {
        let _held = (self.hold()).ok_or("The list of prints is in use. Try again.")?;
        let list = self.list();
        let bytes = std::fs::read(&list).map_err(|error| self.failed(&error))?;
        let left: Vec<u8> = (bytes.split_inclusive(|byte| *byte == b'\n'))
            .filter(|line| Entry::of(line).is_none_or(|entry| !ids.contains(&entry.id)))
            .flatten()
            .copied()
            .collect();
        super::menu::write_whole(&list, &left)?;
        for id in ids {
            let _ = std::fs::remove_file(self.cover(id));
        }
        Ok(())
    }

    /// Takes the entries written first off until `most` are left. One whose
    /// copy of the G-code is there stays until that goes, or nothing would
    /// name the file; so does one whose folder cannot be looked into. The
    /// disk is asked before the others are held off: it may be slow.
    fn shorten(&self, most: usize) -> Result<(), String> {
        let entries = self.read()?.entries;
        let over = entries.len().saturating_sub(most);
        let ids: HashSet<String> = (entries[..over].iter())
            .filter(|entry| {
                (entry.kept.as_ref()).is_none_or(|kept| kept.folder.is_dir() && !kept.is_there())
            })
            .map(|entry| entry.id.clone())
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        self.remove(&ids)
    }

    /// Deletes the oldest copies in the folder until `most` are left
    /// (`enforce_retention`): only files an entry names as this app's own,
    /// and never the entry.
    fn limit(&self, store: &Store) -> Result<(), String> {
        let there: HashSet<String> = (std::fs::read_dir(&store.folder).into_iter().flatten())
            .filter_map(|file| file.ok()?.file_name().into_string().ok())
            .collect();
        let named = |entry: &Entry| {
            (entry.kept.as_ref())
                .filter(|kept| kept.folder == store.folder)
                .cloned()
        };
        let mut here = Vec::new();
        for entry in self.read()?.entries {
            let Some(kept) = named(&entry) else { continue };
            if there.contains(&kept.file) {
                if kept.is_there() {
                    here.push(entry);
                }
            } else if there.contains(&kept.part()) {
                kept.sweep();
            }
        }
        here.sort_by(|a, b| (a.time, &a.id).cmp(&(b.time, &b.id)));
        let over = here.len().saturating_sub(store.most.max(1));
        for kept in here[..over].iter().filter_map(|entry| entry.kept.as_ref()) {
            // Another copy of the app may have been quicker.
            if let Err(error) = std::fs::remove_file(kept.path())
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err(format!("{}: {error}", kept.path().display()));
            }
        }
        Ok(())
    }
}

/// A plate that went, to be put down.
pub(super) struct Gone {
    pub(super) shelf: Shelf,
    pub(super) entry: Entry,
    pub(super) cover: Option<Vec<u8>>,
    pub(super) carried: Option<(Carried, Store)>,
    /// How many entries the list keeps.
    pub(super) most: usize,
}

type Work = Box<dyn FnOnce() + Send>;

/// One thread that does one thing after another, and how much is waiting.
#[derive(Default)]
struct Worker {
    to: Mutex<Option<Sender<Work>>>,
    waiting: Arc<(Mutex<usize>, Condvar)>,
}

impl Worker {
    fn give(&self, work: Work) {
        let mut to = lock(&self.to);
        *lock(&self.waiting.0) += 1;
        let waiting = self.waiting.clone();
        let work: Work = Box::new(move || {
            // Whatever becomes of it, the next one is done.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            *lock(&waiting.0) -= 1;
            waiting.1.notify_all();
        });
        let sender = to.get_or_insert_with(|| {
            let (sender, receiver) = channel::<Work>();
            std::thread::spawn(move || receiver.into_iter().for_each(|work| work()));
            sender
        });
        let _ = sender.send(work);
    }

    /// Waits until all that was given is done, `within` at most: whether it
    /// is.
    fn settled(&self, within: Duration) -> bool {
        let waiting = lock(&self.waiting.0);
        (self.waiting.1)
            .wait_timeout_while(waiting, within, |waiting| *waiting > 0)
            .is_ok_and(|(waiting, _)| *waiting == 0)
    }
}

/// What a session writes of its sends.
#[derive(Default)]
pub(super) struct Sent {
    list: Worker,
    copies: Arc<Worker>,
    /// Why the list, and the last copy, could not be written.
    problems: Arc<Mutex<[Option<String>; 2]>>,
}

impl Sent {
    /// Puts a send down, on threads of its own.
    pub(super) fn note(&self, gone: Gone) {
        let Gone {
            shelf,
            mut entry,
            cover,
            carried,
            most,
        } = gone;
        let carried = carried.map(|(carried, store)| {
            let kept = Kept {
                file: copy_name(&entry, carried.ending()),
                folder: store.folder.clone(),
                bytes: carried.bytes(),
            };
            entry.kept = Some(kept.clone());
            (carried, kept, store)
        });
        let (copies, problems) = (self.copies.clone(), self.problems.clone());
        self.list.give(Box::new(move || {
            let done = shelf.add(&entry);
            let listed = done.is_ok();
            lock(&problems)[0] = done.err();
            if let Some(cover) = cover.filter(|_| listed) {
                let path = shelf.cover(&entry.id);
                let _ = path.parent().map(std::fs::create_dir_all);
                let _ = super::menu::write_whole(&path, &cover);
            }
            // A copy that nothing names would never be deleted.
            if !listed {
                return;
            }
            copies.give(Box::new(move || {
                if let Some((carried, kept, store)) = carried {
                    let done = carried.write(&kept).and_then(|()| shelf.limit(&store));
                    drop(carried);
                    lock(&problems)[1] = done.err();
                }
                // After the copies, whose entries stay with them. What cannot
                // be taken off now is by the next send.
                let _ = shelf.shorten(most);
            }));
        }));
    }

    /// What could not be written, and why: the list, else the last copy.
    pub(super) fn problem(&self) -> Option<String> {
        lock(&self.problems).iter().flatten().next().cloned()
    }

    /// Waits a little for the list to be written, as it is to be read.
    pub(super) fn listed(&self, within: Duration) -> bool {
        self.list.settled(within)
    }

    pub(super) fn settled(&self, within: Duration) -> bool {
        let until = Instant::now() + within;
        self.list.settled(within)
            && (self.copies).settled(until.saturating_duration_since(Instant::now()))
    }
}

/// The small covers the page drew, by plate: `covers`, `{ "2": PNG }`, or
/// the small ones of the `pictures` a sliced file is given. One that is no
/// picture is none.
pub(super) fn cover_of(args: &Value, plate: u32) -> Option<Vec<u8>> {
    let plate = plate.to_string();
    let drawn = [&args["covers"][&plate], &args["pictures"][&plate]["small"]];
    let bytes = super::export::from_base64(drawn.into_iter().find_map(Value::as_str)?).ok()?;
    (bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() <= LARGEST_COVER).then_some(bytes)
}

/// The same filament of several plates is one.
pub(super) fn together(films: impl IntoIterator<Item = Film>) -> Vec<Film> {
    let mut out: Vec<Film> = Vec::new();
    let mut at: HashMap<(String, String), usize> = HashMap::new();
    for film in films {
        let index = *at
            .entry((film.colour.clone(), film.kind.clone()))
            .or_insert_with(|| {
                out.push(Film {
                    grams: 0.0,
                    ..film.clone()
                });
                out.len() - 1
            });
        out[index].grams += film.grams;
    }
    out
}

/// Where the copies go unless another folder is chosen: `gcode_archive` in
/// the data folder, as the reference's.
pub(super) fn usual_folder(data: &Path) -> PathBuf {
    data.join("gcode_archive")
}

/// Which copies are there, by folder: asked on threads of their own, since a
/// folder may be on a disk that does not answer.
#[derive(Debug, Default)]
pub(super) struct Folders {
    of: Mutex<HashMap<PathBuf, Look>>,
    done: Condvar,
}

#[derive(Debug, Default)]
struct Look {
    asking: bool,
    /// The files that are there as this app wrote them.
    there: Option<HashSet<String>>,
}

impl Folders {
    /// The copies of `kept` that are there, and whether a folder is still
    /// being asked. What was known before holds until it answers.
    fn look(
        self: &Arc<Self>,
        kept: &[&Kept],
        within: Duration,
        ask: fn(&Path, &[Kept]) -> HashSet<String>,
    ) -> (HashSet<PathBuf>, bool) {
        let mut folders: HashMap<&Path, Vec<Kept>> = HashMap::new();
        for one in kept {
            folders.entry(&one.folder).or_default().push((*one).clone());
        }
        let mut of = lock(&self.of);
        for (folder, files) in &folders {
            let look = of.entry(folder.to_path_buf()).or_default();
            if look.asking {
                continue;
            }
            look.asking = true;
            let (folders, folder, files) = (self.clone(), folder.to_path_buf(), files.clone());
            std::thread::spawn(move || {
                let there = ask(&folder, &files);
                let look = Look {
                    asking: false,
                    there: Some(there),
                };
                lock(&folders.of).insert(folder, look);
                folders.done.notify_all();
            });
        }
        let busy = |of: &HashMap<PathBuf, Look>| {
            (folders.keys()).any(|folder| of.get(*folder).is_some_and(|look| look.asking))
        };
        let of = (self.done)
            .wait_timeout_while(of, within, |of| busy(of))
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
        let there = (folders.keys())
            .filter_map(|folder| Some((*folder, of.get(*folder)?.there.as_ref()?)))
            .flat_map(|(folder, files)| files.iter().map(|file| folder.join(file)))
            .collect();
        (there, busy(&of))
    }
}

/// The files among `files` that are in the folder as they were written.
fn in_folder(folder: &Path, files: &[Kept]) -> HashSet<String> {
    let there: HashSet<std::ffi::OsString> = (std::fs::read_dir(folder).into_iter().flatten())
        .filter_map(|file| Some(file.ok()?.file_name()))
        .collect();
    (files.iter())
        .filter(|kept| there.contains(std::ffi::OsStr::new(&kept.file)) && kept.is_there())
        .map(|kept| kept.file.clone())
        .collect()
}

/// The calls answered here.
pub(super) const JSON: [&str; 4] = ["sent_list", "sent_open", "sent_project", "sent_delete"];
pub(super) const BYTES: [&str; 1] = ["sent_cover"];

/// How long an answer waits for the list to be written and for the folders
/// of the copies.
const MOMENT: Duration = Duration::from_millis(250);

impl Session {
    /// `sent_list { last }`: the whole list, or the `last` so many of it, the
    /// latest first: `{ entries: [{ id, time, offset, project, plates,
    /// plate_name, printer, model, way, action, said, file, seconds, grams,
    /// filaments: [{ colour, type }], copy, source }], copies, unread,
    /// problem, waiting }`. `time` in seconds
    /// since 1970, `offset` the clock's from UTC then in minutes; `copy`
    /// whether its G-code is there, `source` whether its project had a file;
    /// `copies` whether copies are being kept, `unread` how many lines this
    /// build cannot read, `problem` what could not be written; `waiting` while
    /// something is still being written or a folder has not answered. No path
    /// is told. The whole list is in the order it was written.
    fn sent_list(&self, args: &Value) -> Result<Value, String> {
        let written = self.sent_list.listed(MOMENT);
        let mut found = match self.sent_shelf() {
            Some(shelf) => shelf.read()?,
            None => Found::default(),
        };
        if let Some(last) = args["last"].as_u64() {
            found.entries.reverse();
            found
                .entries
                .sort_by_key(|entry| std::cmp::Reverse(entry.time));
            found.entries.truncate(last as usize);
        }
        let kept: Vec<&Kept> = (found.entries.iter())
            .filter_map(|entry| entry.kept.as_ref())
            .collect();
        let (there, asking) = self.sent_folders.look(&kept, MOMENT, in_folder);
        let entries: Vec<Value> = (found.entries.iter())
            .map(|entry| {
                json!({
                    "id": entry.id, "time": entry.time, "offset": entry.offset,
                    "project": entry.project, "plates": entry.plates,
                    "plate_name": entry.plate_name, "printer": entry.printer,
                    "model": entry.model,
                    "way": super::print_history::connection_said(&entry.connection),
                    "action": entry.action,
                    "said": super::print_history::action_said(&entry.action),
                    "file": entry.file, "seconds": entry.seconds, "grams": entry.grams,
                    "filaments": (entry.filaments.iter())
                        .map(|film| json!({ "colour": film.colour, "type": film.kind }))
                        .collect::<Vec<_>>(),
                    "copy": (entry.kept.as_ref()).is_some_and(|kept| there.contains(&kept.path())),
                    "source": entry.path.is_some(),
                })
            })
            .collect();
        Ok(json!({
            "entries": entries,
            "copies": self.sent_store().is_some(),
            "unread": found.unread,
            "problem": self.sent_list.problem(),
            "waiting": asking || !written || !self.sent_list.settled(Duration::ZERO),
        }))
    }

    /// The entry `args` names by its `id`, and no other file than its own.
    fn sent_entry(&self, args: &Value) -> Result<(Shelf, Entry), String> {
        let id = super::needed(args, "id")?;
        let gone = || tr("This print is no longer on the list.");
        let shelf = self.sent_shelf().ok_or_else(gone)?;
        let entry = (shelf.read()?.entries.into_iter())
            .find(|entry| entry.id == id)
            .ok_or_else(gone)?;
        Ok((shelf, entry))
    }

    /// The copy of an entry's G-code, for Preview and for the window to show
    /// in the system's file manager.
    pub fn sent_file(&self, id: &str) -> Result<PathBuf, String> {
        let (_, entry) = self.sent_entry(&json!({ "id": id }))?;
        (entry.kept.filter(Kept::is_there))
            .map(|kept| kept.path())
            .ok_or_else(|| tr("The archived file is gone."))
    }

    /// `sent_delete`: takes an entry off, with its cover and its copy of the
    /// G-code. Where a copy is there and cannot be deleted, both stay.
    fn sent_delete(&self, args: &Value) -> Result<Value, String> {
        let (shelf, entry) = self.sent_entry(args)?;
        if let Some(kept) = entry.kept.as_ref().filter(|kept| kept.is_there()) {
            std::fs::remove_file(kept.path())
                .map_err(|error| format!("{}: {error}", kept.path().display()))?;
        }
        shelf.remove(&HashSet::from([entry.id]))?;
        self.sent_list(&json!({}))
    }

    /// `sent_open` and `sent_project` answer `{ path }`, what is to be opened:
    /// the copy of the G-code, or the project it came from.
    pub(super) fn sent_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "sent_list" => self.sent_list(args),
            "sent_delete" => self.sent_delete(args),
            "sent_open" => {
                let path = self.sent_file(super::needed(args, "id")?)?;
                Ok(json!({ "path": super::shown(&path) }))
            }
            _ => {
                let (_, entry) = self.sent_entry(args)?;
                let path = entry.path.filter(|path| Path::new(path).is_file());
                let path = path.ok_or_else(|| tr("File is missing"))?;
                Ok(json!({ "path": path }))
            }
        }
    }

    /// `sent_cover`: the small picture of an entry, empty when it has none.
    pub(super) fn sent_cover(&self, args: &Value) -> Result<Vec<u8>, String> {
        let id = super::needed(args, "id")?;
        let shelf = self.sent_shelf().filter(|_| is_id(id));
        Ok(shelf
            .and_then(|shelf| std::fs::read(shelf.cover(id)).ok())
            .unwrap_or_default())
    }

    /// The list's place; none when nothing is kept beyond the run.
    pub(super) fn sent_shelf(&self) -> Option<Shelf> {
        lock(&self.state).store.dir().map(Shelf::in_data)
    }

    /// How many prints the list keeps.
    pub(super) fn sent_most(&self) -> usize {
        match prefs::number(&lock(&self.state).store.data.prefs, LENGTH) {
            Some(0) => usize::MAX,
            most => most.map_or(100, |most| most as usize),
        }
    }

    /// Where copies of the G-code go; none while they are not wanted.
    pub(super) fn sent_store(&self) -> Option<Store> {
        let state = lock(&self.state);
        let data = state.store.dir()?;
        let kept = &state.store.data.prefs;
        if !prefs::on(kept, STORES) {
            return None;
        }
        let chosen = prefs::text(kept, FOLDER);
        Some(Store {
            folder: match chosen.is_empty() {
                true => usual_folder(data),
                false => PathBuf::from(chosen),
            },
            most: prefs::number(kept, MOST).map_or(100, |most| most as usize),
        })
    }

    /// As the app closes: the sends that are still being put down are waited
    /// for, a few seconds at most.
    pub fn sends_noted(&self) {
        let _ = self.sent_list.settled(Duration::from_secs(5));
    }
}

#[cfg(test)]
impl Session {
    /// The sends put down so far, with what each copy holds.
    pub(super) fn sends(&self) -> Vec<(Entry, Option<Vec<u8>>)> {
        assert!(self.sent_list.settled(Duration::from_secs(60)));
        assert_eq!(self.sent_list.problem(), None);
        let found = self.sent_shelf().unwrap().read().unwrap();
        (found.entries.into_iter())
            .map(|entry| {
                let copy = (entry.kept.as_ref()).map(|kept| std::fs::read(kept.path()).unwrap());
                (entry, copy)
            })
            .collect()
    }

    /// "Store G-Code Files" turned on.
    pub(super) fn keeps_copies(self: &Arc<Self>) {
        self.call("preference_set", &json!({ "key": STORES, "value": true }))
            .unwrap();
    }
}

#[cfg(test)]
#[path = "sent_tests.rs"]
mod tests;
