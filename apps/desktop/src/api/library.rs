//! The Library of the Home tab (GUI/HomePanel.cpp `library_*`): the model
//! files in the folders the person picked. What is found and kept is
//! `edge-library`'s; here are the calls of the page.
//!
//! The scan runs on a thread of its own and the page asks how far it is.
//! Covers are made as they are asked for, two at a time, and not at all
//! while another tab is shown. No folder is there until one is added:
//! nothing is looked through unasked.
//!
//! The page names a file by its id, and only the index says which file that
//! is.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    time::{Duration, UNIX_EPOCH},
};

use edge_library::{
    Covers, Entry, Folder, FolderState, Group, Index, Listing, Progress, Query, Reach, Sort,
    folders_from_json, folders_to_json, leaf,
};
use serde_json::{Value, json};

use super::{Session, home::now, lock, needed};

/// The calls answered here.
pub(super) const JSON: [&str; 9] = [
    "library_state",
    "library_files",
    "library_scan",
    "library_folder_add",
    "library_folder_set",
    "library_folder_remove",
    "library_hide",
    "library_unhide",
    "library_rest",
];
pub(super) const BYTES: [&str; 1] = ["library_cover"];

/// Where the settings keep the folders and the hidden files, each a list in
/// one text, as the reference does (`LIBRARY_FOLDERS_KEY`).
const FOLDERS: &str = "home_library_folders";
const HIDDEN: &str = "home_library_hidden";
/// How old the last scan may be when the Library is looked at again
/// (`LIBRARY_STALE_S`).
const STALE: i64 = 120;
/// The most cards answered in one call.
const MOST: usize = 400;
/// The longest tag.
const LONGEST: usize = 80;
/// How many covers are made at a time, how long one is waited for, and how
/// many bytes of them are kept.
const MAKERS: usize = 2;
const PATIENCE: Duration = Duration::from_secs(20);
const MOST_COVERS: u64 = 256 << 20;

/// What is known of the Library, and what is being done for it.
#[derive(Debug, Default)]
pub(super) struct Library {
    shelf: Mutex<Shelf>,
    covers: Makers,
}

#[derive(Debug, Default)]
struct Shelf {
    /// Whether the kept index was read.
    loaded: bool,
    index: Arc<Index>,
    /// What the files are listed by, and the list.
    listed: Option<(Terms, Arc<Listing>)>,
    scanning: bool,
    /// The folders changed while a scan ran: it is done again.
    again: bool,
    progress: Progress,
    /// Why the index could not be kept.
    problem: Option<String>,
}

/// The folders and the hidden files as the settings have them, and the day.
#[derive(Clone, Debug, Default, PartialEq)]
struct Terms {
    folders: String,
    hidden: String,
    day: i64,
}

impl Terms {
    fn folders(&self) -> Vec<Folder> {
        folders_from_json(&serde_json::from_str(&self.folders).unwrap_or_default())
    }

    fn hidden(&self) -> Vec<String> {
        serde_json::from_str(&self.hidden).unwrap_or_default()
    }
}

/// The places there are for making covers.
#[derive(Debug, Default)]
struct Makers {
    busy: Mutex<usize>,
    free: Condvar,
    /// Goes up when the page looks at something else: what was asked for
    /// before is not begun any more.
    turn: AtomicU64,
    /// Ends the STEP files at work.
    stop: Mutex<Arc<AtomicBool>>,
}

/// A place taken, given back however the work ends.
struct Place<'a>(&'a Makers);

impl Drop for Place<'_> {
    fn drop(&mut self) {
        *lock(&self.0.busy) -= 1;
        self.0.free.notify_one();
    }
}

impl Makers {
    /// Waits for a place; none once the page looks at something else.
    fn place(&self, turn: u64) -> Option<Place<'_>> {
        let mut busy = lock(&self.busy);
        while *busy >= MAKERS && self.turn.load(Relaxed) == turn {
            busy = (self.free.wait(busy)).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        (self.turn.load(Relaxed) == turn).then(|| {
            *busy += 1;
            Place(self)
        })
    }

    fn rest(&self) {
        let _busy = lock(&self.busy);
        self.turn.fetch_add(1, Relaxed);
        std::mem::take(&mut *lock(&self.stop)).store(true, Relaxed);
        self.free.notify_all();
    }
}

/// A path of the index as the system writes it.
fn native(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\")
    } else {
        path.to_owned()
    }
}

fn seconds() -> i64 {
    i64::try_from(now()).unwrap_or_default()
}

/// Whether the file is still the one the index knows.
fn unchanged(entry: &Entry) -> bool {
    std::fs::metadata(native(&entry.path)).is_ok_and(|facts| {
        let changed = (facts.modified().ok())
            .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
            .map(|since| since.as_millis() as i64);
        facts.len() == entry.bytes && changed.is_none_or(|changed| changed == entry.changed)
    })
}

impl Library {
    /// The list of the files, made again when something of it changed.
    fn listing(&self, terms: &Terms) -> (Arc<Index>, Arc<Listing>) {
        let mut shelf = lock(&self.shelf);
        if let Some((was, listing)) = &shelf.listed
            && was == terms
        {
            return (shelf.index.clone(), listing.clone());
        }
        let hidden: HashSet<String> = terms.hidden().into_iter().collect();
        let listing = Listing::new(&shelf.index, &terms.folders(), &hidden, seconds());
        let listing = Arc::new(listing);
        shelf.listed = Some((terms.clone(), listing.clone()));
        (shelf.index.clone(), listing)
    }

    /// Reads the kept index, the first time.
    fn load(&self, data: Option<&PathBuf>) {
        let mut shelf = lock(&self.shelf);
        if !shelf.loaded {
            shelf.loaded = true;
            if let Some(data) = data {
                shelf.index = Arc::new(Index::load(data).0);
            }
        }
    }

    /// Scans `folders` on a thread of its own; where one runs already,
    /// after it. `folders` is asked for again each time.
    fn scan(
        self: &Arc<Self>,
        data: Option<PathBuf>,
        folders: impl Fn() -> Option<Vec<Folder>> + Send + 'static,
    ) {
        {
            let mut shelf = lock(&self.shelf);
            if shelf.scanning {
                shelf.again = true;
                return;
            }
            shelf.scanning = true;
            shelf.progress = Progress::default();
        }
        let library = self.clone();
        std::thread::spawn(move || {
            loop {
                // None once the application is closing.
                let Some(folders) = folders() else { return };
                let before = lock(&library.shelf).index.clone();
                let never = AtomicBool::new(false);
                let index = edge_library::scan(&folders, &before, seconds(), &never, |at| {
                    lock(&library.shelf).progress = at;
                });
                let index = Arc::new(index.unwrap_or_default());
                let kept = data.as_ref().map_or(Ok(()), |data| index.save(data));
                let mut shelf = lock(&library.shelf);
                shelf.index = index.clone();
                shelf.listed = None;
                shelf.problem = kept.err();
                if std::mem::take(&mut shelf.again) {
                    shelf.progress = Progress::default();
                    continue;
                }
                shelf.scanning = false;
                drop(shelf);
                if let Some(data) = &data {
                    Covers::new(data, MOST_COVERS).tidy(&index);
                }
                return;
            }
        });
    }
}

/// The word the page has for how much of a folder could be seen.
fn reach(state: &FolderState) -> &'static str {
    match state.reach {
        Reach::Whole => "whole",
        Reach::Part => "part",
        Reach::Offline => "offline",
    }
}

impl Session {
    fn library_terms(&self) -> Terms {
        let state = lock(&self.state);
        let text = |key: &str| state.store.data.prefs.get(key).cloned().unwrap_or_default();
        Terms {
            folders: text(FOLDERS),
            hidden: text(HIDDEN),
            day: seconds() / 86_400,
        }
    }

    fn library_data(&self) -> Option<PathBuf> {
        lock(&self.state).store.dir().map(PathBuf::from)
    }

    fn library_keep(&self, key: &str, value: &Value) -> Result<(), String> {
        lock(&self.state).store.change(|data| {
            data.prefs.insert(key.to_owned(), value.to_string());
        })
    }

    fn library_look(self: &Arc<Self>) {
        let session = Arc::downgrade(self);
        (self.library).scan(self.library_data(), move || {
            Some(session.upgrade()?.library_terms().folders())
        });
    }

    /// The file with this id, while it is listed.
    fn library_entry(&self, args: &Value) -> Result<Entry, String> {
        let id = needed(args, "id")?;
        let (index, listing) = self.library.listing(&self.library_terms());
        (listing
            .by_id(id)
            .map(|row| index.entries[row.entry].clone()))
        .ok_or_else(|| format!("{id} is not in the Library"))
    }

    /// A file of the Library the window may show in the system's file
    /// manager.
    pub fn library_file(&self, id: &str) -> Result<PathBuf, String> {
        let entry = self.library_entry(&json!({ "id": id }))?;
        Ok(native(&entry.path).into())
    }

    /// `library_state`: `{ folders: [{ path, shown, name, recursive, category,
    /// vendor, license, scanned, reach, files, unread, links, deep, limited
    /// }], files, hidden, scanning, progress: { files, read, of }, scanned,
    /// problem }`. `look?`: the Library is being looked at, so a scan is
    /// begun where the last is older than two minutes.
    fn library_state(self: &Arc<Self>, args: &Value) -> Value {
        self.library.load(self.library_data().as_ref());
        let terms = self.library_terms();
        let folders = terms.folders();
        if args.get("look").and_then(Value::as_bool) == Some(true) {
            let (scanned, scanning) = {
                let shelf = lock(&self.library.shelf);
                (shelf.index.scanned, shelf.scanning)
            };
            let age = seconds() - scanned;
            if !scanning && !folders.is_empty() && !(0..=STALE).contains(&age) {
                self.library_look();
            }
        }
        let (index, listing) = self.library.listing(&terms);
        let shelf = lock(&self.library.shelf);
        let folders: Vec<Value> = (folders.iter())
            .map(|folder| {
                let state = index.folders.iter().find(|state| state.path == folder.path);
                let known = state.cloned().unwrap_or_default();
                json!({
                    "path": folder.path, "shown": native(&folder.path),
                    "name": leaf(&folder.path), "recursive": folder.recursive,
                    "category": folder.category, "vendor": folder.vendor,
                    "license": folder.license, "scanned": state.is_some(),
                    "reach": reach(&known), "files": known.files, "unread": known.unread,
                    "links": known.links, "deep": known.deep, "limited": known.limited,
                })
            })
            .collect();
        json!({
            "folders": folders, "files": listing.len(), "hidden": listing.hidden,
            "scanning": shelf.scanning, "scanned": index.scanned, "problem": shelf.problem,
            "progress": {
                "files": shelf.progress.files, "read": shelf.progress.read, "of": shelf.progress.of,
            },
        })
    }

    /// `library_files`: the files `{ text?, picked?: { group: [value] },
    /// sort?, from?, count? }` asks for: `{ total, of, cards: [{ id, path,
    /// name, title, kind, place, bytes, changed, plates: [name], designer,
    /// category, vendor, license, sliced, cover, stale }], groups: { group:
    /// [{ value, files, picked }] } }`. `cards` are those from `from` on.
    fn library_files(&self, args: &Value) -> Result<Value, String> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
        let number = |key: &str| {
            (args.get(key).and_then(Value::as_u64)).and_then(|number| usize::try_from(number).ok())
        };
        let sort = match text("sort") {
            "" => Sort::default(),
            sort => Sort::of(sort).ok_or_else(|| format!("there is no order named {sort}"))?,
        };
        let mut picked = Vec::new();
        for (group, values) in args
            .get("picked")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            let group = Group::of(group).ok_or_else(|| format!("there is no group {group}"))?;
            let values = values
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str);
            picked.extend(values.map(|value| (group, value.to_owned())));
        }
        let (index, listing) = self.library.listing(&self.library_terms());
        let query = Query {
            text: text("text").to_owned(),
            picked,
            sort,
        };
        let found = listing.find(&query);
        let count = number("count").unwrap_or(MOST).min(MOST);
        let cards: Vec<Value> = (found.rows.iter())
            .skip(number("from").unwrap_or(0))
            .take(count)
            .filter_map(|row| listing.row(*row))
            .map(|row| {
                let entry = &index.entries[row.entry];
                let place = match entry.inside() {
                    "" => leaf(&entry.root).to_owned(),
                    inside => format!("{} / {}", leaf(&entry.root), inside.replace('/', " / ")),
                };
                json!({
                    "id": entry.id(), "path": native(&entry.path), "name": entry.name(),
                    "title": entry.title(), "kind": entry.kind(), "place": place,
                    "bytes": entry.bytes, "changed": entry.changed.div_euclid(1000),
                    "plates": entry.label.plates, "designer": entry.label.designer,
                    "category": listing.value(row, Group::Category),
                    "vendor": listing.value(row, Group::Vendor),
                    "license": listing.value(row, Group::License),
                    "sliced": entry.label.sliced, "stale": entry.stale,
                    // A mesh's is drawn, if it can be.
                    "cover": entry.kind() != "3mf" || entry.label.cover,
                })
            })
            .collect();
        let groups: serde_json::Map<String, Value> = (Group::ALL.iter().zip(&found.groups))
            .map(|(group, values)| {
                let values: Vec<Value> = (values.iter())
                    .map(|value| {
                        json!({
                            "value": value.name, "files": value.files, "picked": value.picked,
                        })
                    })
                    .collect();
                (group.key().to_owned(), json!(values))
            })
            .collect();
        Ok(json!({
            "total": found.rows.len(), "of": listing.len(), "cards": cards, "groups": groups,
        }))
    }

    /// Changes the folders, and scans them where that changes the files.
    fn library_folders(
        self: &Arc<Self>,
        scan: bool,
        change: impl FnOnce(&mut Vec<Folder>) -> Result<(), String>,
    ) -> Result<Value, String> {
        let mut folders = self.library_terms().folders();
        change(&mut folders)?;
        // Tidy and each once, the way they are read.
        let folders = folders_from_json(&folders_to_json(&folders));
        self.library_keep(FOLDERS, &folders_to_json(&folders))?;
        // What was kept is read before a scan writes over it.
        self.library.load(self.library_data().as_ref());
        if scan {
            self.library_look();
        }
        Ok(self.library_state(&json!({})))
    }

    pub(super) fn library_json(
        self: &Arc<Self>,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        match name {
            "library_state" => Ok(self.library_state(args)),
            "library_files" => self.library_files(args),
            // `library_scan`: looks again now.
            "library_scan" => self.library_folders(true, |_| Ok(())),
            // `library_folder_add`: `{ path }`, a folder the person picked.
            "library_folder_add" => {
                let path = PathBuf::from(needed(args, "path")?);
                if !path.is_absolute() || !path.is_dir() {
                    return Err(format!("{} is not a folder", path.display()));
                }
                let path = path.to_str().ok_or("the folder's name cannot be read")?;
                self.library_folders(true, |folders| {
                    folders.push(Folder::new(path));
                    Ok(())
                })
            }
            // `library_folder_set`: `{ path, recursive?, category?, vendor?,
            // license? }`.
            "library_folder_set" => {
                let path = needed(args, "path")?;
                let recursive = args.get("recursive").and_then(Value::as_bool);
                self.library_folders(recursive.is_some(), |folders| {
                    let folder = (folders.iter_mut())
                        .find(|folder| folder.path == path)
                        .ok_or_else(|| format!("{path} is not a folder of the Library"))?;
                    folder.recursive = recursive.unwrap_or(folder.recursive);
                    for (key, tag) in [
                        ("category", &mut folder.category),
                        ("vendor", &mut folder.vendor),
                        ("license", &mut folder.license),
                    ] {
                        if let Some(text) = args.get(key).and_then(Value::as_str) {
                            *tag = text.trim().chars().take(LONGEST).collect();
                        }
                    }
                    Ok(())
                })
            }
            // `library_folder_remove`: `{ path }`. The folder itself stays.
            "library_folder_remove" => {
                let path = needed(args, "path")?;
                self.library_folders(true, |folders| {
                    folders.retain(|folder| folder.path != path);
                    Ok(())
                })
            }
            // `library_hide`: `{ id }` is not shown any more.
            "library_hide" => {
                let entry = self.library_entry(args)?;
                let mut hidden = self.library_terms().hidden();
                hidden.push(entry.path);
                self.library_keep(HIDDEN, &json!(hidden))?;
                Ok(self.library_state(&json!({})))
            }
            // `library_unhide`: all hidden files are shown again.
            "library_unhide" => {
                self.library_keep(HIDDEN, &json!([]))?;
                Ok(self.library_state(&json!({})))
            }
            // `library_rest`: the Library is not looked at any more; no
            // further cover is made.
            _ => {
                self.library.covers.rest();
                Ok(Value::Null)
            }
        }
    }

    /// `library_cover`: the picture of the file `id`, or of its `plate?`;
    /// empty when it has none.
    pub(super) fn library_bytes(self: &Arc<Self>, args: &Value) -> Result<Vec<u8>, String> {
        let entry = self.library_entry(args)?;
        let plate =
            (args.get("plate").and_then(Value::as_u64)).and_then(|plate| u32::try_from(plate).ok());
        let covers = self
            .library_data()
            .map(|data| Covers::new(&data, MOST_COVERS));
        if plate.is_none()
            && let Some(kept) = covers.as_ref().and_then(|covers| covers.kept(&entry))
        {
            return Ok(kept);
        }
        // Where the file is cannot be reached: it is not asked for.
        if entry.stale {
            return Ok(Vec::new());
        }
        let (say, hear) = mpsc::channel();
        let (library, turn) = (self.library.clone(), self.library.covers.turn.load(Relaxed));
        std::thread::spawn(move || {
            let Some(_place) = library.covers.place(turn) else {
                let _ = say.send(None);
                return;
            };
            let stop = lock(&library.covers.stop).clone();
            let path = PathBuf::from(native(&entry.path));
            let picture = std::panic::catch_unwind(|| match plate {
                Some(plate) => edge_3mf::cover_of(&path, Some(plate)).ok().flatten(),
                None => edge_library::cover(&path, entry.kind(), &stop),
            });
            let picture = picture.ok().flatten().unwrap_or_default();
            // A file that failed, or changed meanwhile, is tried again.
            if let Some(covers) =
                covers.filter(|_| plate.is_none() && !stop.load(Relaxed) && unchanged(&entry))
            {
                let _ = covers.keep(&entry, &picture);
            }
            let _ = say.send(Some(picture));
        });
        match hear.recv_timeout(PATIENCE) {
            Ok(Some(picture)) => Ok(picture),
            Ok(None) => Err("the Library is not looked at any more".into()),
            Err(_) => Err("the picture is still being made".into()),
        }
    }
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
