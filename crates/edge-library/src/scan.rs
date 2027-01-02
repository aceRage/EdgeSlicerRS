//! Looking for the files (LibraryIndex.cpp `scan`).
//!
//! Each folder is walked on a thread of its own and the new 3MF files are
//! read by a few more. The caller's thread only waits for them, so a disk
//! that hangs is given up after a while and a stop is heard at once. What is
//! found does not depend on which thread was quicker.

use std::{
    collections::{HashMap, HashSet},
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

use edge_3mf::Label;

use crate::{
    folder::{Folder, leaf, owner, within},
    index::{Entry, FolderState, Index, Reach, file_type},
};

/// What something in a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// A model, its length and when it was written (milliseconds since 1970).
    Model {
        bytes: u64,
        changed: i64,
    },
    Link,
    /// Anything the Library has no use for.
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub kind: Kind,
}

/// Where the files are: the computer's disks, or a test's.
pub trait Disk: Send + Sync + 'static {
    /// Tells `each` what is in the folder `dir`, and what of it could not be
    /// seen, until it says no. Fails where the folder cannot be opened.
    fn list(&self, dir: &str, each: &mut dyn FnMut(io::Result<Item>) -> bool) -> io::Result<()>;
    /// What the 3MF at `path` says of itself.
    fn label(&self, path: &str) -> Result<Label, edge_3mf::Error>;
}

/// The computer's own disks. Nothing is ever written there.
#[derive(Clone, Copy, Debug, Default)]
pub struct Real;

fn item(found: &std::fs::DirEntry) -> io::Result<Item> {
    let name = (found.file_name().into_string())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    let kind = found.file_type()?;
    let kind = if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Folder
    } else if kind.is_file() && file_type(&name).is_some() {
        let facts = found.metadata()?;
        let since = |time: std::time::SystemTime| match time.duration_since(UNIX_EPOCH) {
            Ok(since) => since.as_millis() as i64,
            Err(before) => -(before.duration().as_millis() as i64),
        };
        Kind::Model {
            bytes: facts.len(),
            changed: facts.modified().map_or(0, since),
        }
    } else {
        Kind::Other
    };
    Ok(Item { name, kind })
}

impl Disk for Real {
    fn list(&self, dir: &str, each: &mut dyn FnMut(io::Result<Item>) -> bool) -> io::Result<()> {
        for found in std::fs::read_dir(dir)? {
            if !each(found.and_then(|found| item(&found))) {
                break;
            }
        }
        Ok(())
    }

    fn label(&self, path: &str) -> Result<Label, edge_3mf::Error> {
        edge_3mf::label(Path::new(path))
    }
}

/// How far a scan goes.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The most files of all folders together.
    pub files: usize,
    /// How many folders deep.
    pub depth: usize,
    /// How many 3MF files are read at a time.
    pub readers: usize,
    /// How long a disk may say nothing before it counts as not there.
    pub patience: Duration,
}

impl Default for Limits {
    /// The reference's `ScanLimits`.
    fn default() -> Self {
        Self {
            files: 100_000,
            depth: 16,
            readers: 4,
            patience: Duration::from_secs(30),
        }
    }
}

/// How far a scan has come.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Files found.
    pub files: usize,
    /// 3MF files read, of those that are new or changed.
    pub read: usize,
    pub of: usize,
}

/// How often the waiting thread looks up, and how often it says how far
/// things are.
const TICK: Duration = Duration::from_millis(50);
const SAY: Duration = Duration::from_millis(100);

/// What a walk shares with the thread that waits for it.
#[derive(Debug, Default)]
struct Pulse {
    /// Moves with everything the disk answers.
    beats: AtomicU64,
    files: AtomicUsize,
    over: AtomicBool,
}

struct File {
    path: String,
    bytes: u64,
    changed: i64,
}

#[derive(Default)]
struct Walk {
    files: Vec<File>,
    /// The folders, and files, that could not be read.
    unread: Vec<String>,
    links: usize,
    deep: usize,
    limited: bool,
}

fn join(dir: &str, name: &str) -> String {
    let between = if dir.ends_with('/') { "" } else { "/" };
    format!("{dir}{between}{name}")
}

/// Walks the folder `at` of `folders`; fails where not even it can be
/// listed. Each folder's files come before the folders in it, both by name,
/// so the same files are left out whenever there are too many.
fn walk(
    disk: &dyn Disk,
    folders: &[Folder],
    at: usize,
    limits: Limits,
    pulse: &Pulse,
) -> io::Result<Walk> {
    let root = &folders[at];
    let mut out = Walk::default();
    let mut next = vec![(root.path.clone(), 0)];
    while let Some((dir, depth)) = next.pop() {
        if pulse.over.load(Relaxed) {
            break;
        }
        // The files right in a folder that is listed by itself are its own.
        let mine = owner(folders, &dir) == Some(at);
        let (mut files, mut inside) = (Vec::new(), Vec::new());
        let mut whole = true;
        let listed = disk.list(&dir, &mut |item| {
            pulse.beats.fetch_add(1, Relaxed);
            match item {
                Ok(Item { name, kind }) => match kind {
                    Kind::Folder if root.recursive => inside.push(name),
                    // Names a Mac gives to what it keeps beside a file on
                    // another system's disk.
                    Kind::Model { bytes, changed } if mine && !name.starts_with("._") => {
                        files.push((name, bytes, changed));
                    }
                    Kind::Link => out.links += 1,
                    _ => {}
                },
                // Gone between being listed and being looked at.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => whole = false,
            }
            !pulse.over.load(Relaxed)
        });
        pulse.beats.fetch_add(1, Relaxed);
        match listed {
            Err(error) if depth == 0 => return Err(error),
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => whole = false,
            Ok(()) => {}
        }
        if !whole {
            out.unread.push(dir.clone());
        }
        files.sort_unstable();
        let room = limits.files - out.files.len();
        out.limited = files.len() > room;
        out.files.extend(
            files
                .into_iter()
                .take(room)
                .map(|(name, bytes, changed)| File {
                    path: join(&dir, &name),
                    bytes,
                    changed,
                }),
        );
        pulse.files.store(out.files.len(), Relaxed);
        if out.limited {
            break;
        }
        inside.sort_unstable();
        for name in inside.into_iter().rev() {
            // Folders programs keep for themselves (".git", "@eaDir",
            // "$RECYCLE.BIN").
            if name.starts_with(['.', '@', '$']) {
                continue;
            }
            let path = join(&dir, &name);
            let another = |folder: &Folder| folder.recursive && folder.path == path;
            if folders.iter().any(another) {
                continue;
            }
            if depth + 1 >= limits.depth {
                out.deep += 1;
                continue;
            }
            next.push((path, depth + 1));
        }
    }
    Ok(out)
}

/// Ends what is still running when the scan is left, however it is left.
struct Over(Vec<Arc<Pulse>>);

impl Drop for Over {
    fn drop(&mut self) {
        for pulse in &self.0 {
            pulse.over.store(true, Relaxed);
        }
    }
}

/// The next answer, a moment without one, or the end of them all.
fn hear<T>(from: &Receiver<T>) -> Result<Option<T>, ()> {
    match from.recv_timeout(TICK) {
        Ok(answer) => Ok(Some(answer)),
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(RecvTimeoutError::Disconnected) => Err(()),
    }
}

/// Looks for the files in `folders` on the computer's disks: see [`scan_on`].
pub fn scan(
    folders: &[Folder],
    previous: &Index,
    now: i64,
    stop: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Option<Index> {
    scan_on(
        &Arc::new(Real),
        folders,
        previous,
        now,
        Limits::default(),
        stop,
        progress,
    )
}

/// Looks for the files in `folders` and answers the new index, none when it
/// was stopped. A file of `previous` with the same length and date is not
/// opened again. `now`: what a new file is first found at, in seconds since
/// 1970. `progress` is told how far it is ten times a second.
pub fn scan_on<D: Disk>(
    disk: &Arc<D>,
    folders: &[Folder],
    previous: &Index,
    now: i64,
    limits: Limits,
    stop: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Option<Index> {
    let mut said = Instant::now();
    let mut say = |at: Progress| {
        if said.elapsed() >= SAY {
            said = Instant::now();
            progress(at);
        }
    };
    let walks = walk_all(disk, folders, limits, stop, &mut |files| {
        say(Progress {
            files,
            ..Progress::default()
        });
    })?;
    let (mut index, todo) = merge(folders, walks, previous, now, limits);
    let files = index.entries.len();
    let of = todo.len();
    let todo: Vec<(usize, String)> = (todo.into_iter())
        .map(|at| (at, index.entries[at].path.clone()))
        .collect();
    read_all(disk, todo, limits, stop, &mut |read, at, label| {
        if let Some(label) = label {
            index.entries[at].label = label;
            index.entries[at].read = true;
        }
        say(Progress { files, read, of });
    })?;
    Some(index)
}

/// Walks all folders: what was found in each, none where it cannot be
/// reached. None for a scan that was stopped.
fn walk_all<D: Disk>(
    disk: &Arc<D>,
    folders: &[Folder],
    limits: Limits,
    stop: &AtomicBool,
    say: &mut dyn FnMut(usize),
) -> Option<Vec<Option<Walk>>> {
    let pulses: Vec<Arc<Pulse>> = folders.iter().map(|_| Arc::default()).collect();
    let _over = Over(pulses.clone());
    let all: Arc<[Folder]> = folders.into();
    let (tell, answers) = channel();
    for (at, pulse) in pulses.iter().enumerate() {
        let (disk, all, pulse, tell) = (disk.clone(), all.clone(), pulse.clone(), tell.clone());
        std::thread::spawn(move || {
            let _ = tell.send((at, walk(&*disk, &all, at, limits, &pulse).ok()));
        });
    }
    drop(tell);
    let mut walks: Vec<Option<Walk>> = folders.iter().map(|_| None).collect();
    // The walks still running: their last beat, and when it was seen.
    let mut running: HashMap<usize, (u64, Instant)> = (0..folders.len())
        .map(|at| (at, (0, Instant::now())))
        .collect();
    while !running.is_empty() {
        let answer = hear(&answers);
        if stop.load(Relaxed) {
            return None;
        }
        match answer {
            Ok(Some((at, walk))) => {
                if running.remove(&at).is_some() {
                    walks[at] = walk;
                }
            }
            Ok(None) => running.retain(|at, (beats, seen)| {
                let now = pulses[*at].beats.load(Relaxed);
                if now != *beats {
                    (*beats, *seen) = (now, Instant::now());
                }
                seen.elapsed() < limits.patience
            }),
            Err(()) => break,
        }
        say(pulses.iter().map(|pulse| pulse.files.load(Relaxed)).sum());
    }
    Some(walks)
}

/// The new index, and the entries whose files are to be read.
fn merge(
    folders: &[Folder],
    walks: Vec<Option<Walk>>,
    previous: &Index,
    now: i64,
    limits: Limits,
) -> (Index, Vec<usize>) {
    let before: HashMap<&str, &Entry> = (previous.entries.iter())
        .map(|entry| (entry.path.as_str(), entry))
        .collect();
    let mut index = Index {
        scanned: now,
        ..Index::default()
    };
    let mut todo = Vec::new();
    for (at, (folder, walk)) in folders.iter().zip(walks).enumerate() {
        let start = index.entries.len();
        let offline = walk.is_none();
        let walk = walk.unwrap_or_default();
        let mut state = FolderState {
            path: folder.path.clone(),
            unread: walk.unread.len(),
            links: walk.links,
            deep: walk.deep,
            limited: walk.limited,
            reach: match (offline, walk.unread.is_empty()) {
                (true, _) => Reach::Offline,
                (false, false) => Reach::Part,
                (false, true) => Reach::Whole,
            },
            files: 0,
        };
        let mut found = HashSet::new();
        for file in walk.files {
            let known = before.get(file.path.as_str());
            let same = known.is_some_and(|known| {
                known.read && known.bytes == file.bytes && known.changed == file.changed
            });
            // What is known of a file holds until it is read again.
            let label = known.map(|known| known.label.clone()).unwrap_or_default();
            let model = file_type(leaf(&file.path)) == Some("3mf");
            if model && !same {
                todo.push(index.entries.len());
            }
            if state.reach == Reach::Part {
                found.insert(file.path.clone());
            }
            index.entries.push(Entry {
                root: folder.path.clone(),
                bytes: file.bytes,
                changed: file.changed,
                added: known.map_or(now, |known| known.added),
                label,
                read: same || !model,
                stale: false,
                path: file.path,
            });
        }
        // The files last seen where nothing could be seen now.
        if state.reach != Reach::Whole {
            let unseen = |entry: &&Entry| {
                (offline || walk.unread.iter().any(|place| within(&entry.path, place)))
                    && within(&entry.path, &folder.path)
                    && !found.contains(&entry.path)
                    && owner(folders, entry.dir()) == Some(at)
            };
            index
                .entries
                .extend((previous.entries.iter()).filter(unseen).map(|entry| Entry {
                    root: folder.path.clone(),
                    stale: true,
                    ..entry.clone()
                }));
        }
        if index.entries.len() > limits.files {
            index.entries.truncate(limits.files);
            state.limited = true;
        }
        state.files = index.entries.len() - start;
        index.folders.push(state);
    }
    todo.retain(|at| *at < index.entries.len());
    (index, todo)
}

/// Reads the files of `todo`, and hands over what each says: none where the
/// disk failed. None for a scan that was stopped.
fn read_all<D: Disk>(
    disk: &Arc<D>,
    todo: Vec<(usize, String)>,
    limits: Limits,
    stop: &AtomicBool,
    each: &mut dyn FnMut(usize, usize, Option<Label>),
) -> Option<()> {
    let pulse = Arc::new(Pulse::default());
    let _over = Over(vec![pulse.clone()]);
    let (tell, answers) = channel();
    let (next, todo) = (Arc::new(AtomicUsize::new(0)), Arc::new(todo));
    for _ in 0..limits.readers.min(todo.len()) {
        let (disk, pulse, tell) = (disk.clone(), pulse.clone(), tell.clone());
        let (next, todo) = (next.clone(), todo.clone());
        std::thread::spawn(move || {
            while let Some((at, path)) = todo.get(next.fetch_add(1, Relaxed)) {
                // Whatever a broken file does to the reading of it, it is
                // one file that says nothing.
                let label = catch_unwind(AssertUnwindSafe(|| disk.label(path)));
                let label = match label {
                    Ok(Err(edge_3mf::Error::Io(_))) => None,
                    Ok(Ok(label)) => Some(label),
                    Ok(Err(_)) | Err(_) => Some(Label::default()),
                };
                if pulse.over.load(Relaxed) || tell.send((*at, label)).is_err() {
                    return;
                }
            }
        });
    }
    drop(tell);
    let (mut read, mut heard) = (0, Instant::now());
    loop {
        let answer = hear(&answers);
        if stop.load(Relaxed) {
            return None;
        }
        match answer {
            Ok(Some((at, label))) => {
                (read, heard) = (read + 1, Instant::now());
                each(read, at, label);
            }
            // What was not read is tried again by the next scan.
            Ok(None) if heard.elapsed() >= limits.patience => return Some(()),
            Ok(None) => {}
            Err(()) => return Some(()),
        }
    }
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
