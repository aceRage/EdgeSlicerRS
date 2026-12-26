//! "Compare Slices" (SliceCompare/SliceCompareFrame.cpp, Snapshot.cpp
//! `SnapshotStore`): the last slices of the session, and G-code files opened
//! to be set against them, by twos.
//!
//! A slice is kept as it ends, whatever becomes of its project; what is
//! kept of it (`edge_engine::compare::Snapshot`) is worked out on the
//! slice's own thread once it is done, or by the first who asks for it.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use edge_engine::compare::{
    Height, Snapshot, Spent, biggest_change, features_apart, layers_apart, lines_apart,
    settings_apart,
};
use serde_json::{Value, json};

use super::{Done, Session, i18n, lock, needed, shown, slot, whole};

pub(super) const JSON: [&str; 3] = ["compare_list", "compare_open", "compare"];
pub(super) const BYTES: [&str; 1] = ["compare_lines"];

/// How many slices are kept (Snapshot.cpp `SnapshotStore::add`), and how
/// many files.
const KEPT: usize = 8;

/// How the bytes of a layer's lines start.
const LINES: &[u8; 4] = b"EDGC";

pub(super) struct Kept {
    id: u32,
    /// What the page calls it by.
    about: Value,
    /// Whether it is a file's.
    file: bool,
    snapshot: OnceLock<Arc<Snapshot>>,
    /// The slice, until its snapshot is made.
    from: Mutex<Option<Arc<Done>>>,
}

impl Kept {
    /// Works out what is kept, unless that was done.
    pub fn ready(&self) {
        self.snapshot();
    }

    fn snapshot(&self) -> Arc<Snapshot> {
        let make = || {
            let done = lock(&self.from).take();
            let made = done.as_deref().and_then(|done| {
                let gcode = done.gcode.as_ref().ok()?;
                let path = edge_engine::read_toolpath(&gcode.text);
                let settings = &done.sliced.settings;
                let seconds = gcode.summary.seconds;
                Some(Snapshot::of(&path, &gcode.text, settings, seconds))
            });
            Arc::new(made.unwrap_or_default())
        };
        self.snapshot.get_or_init(make).clone()
    }
}

/// The slices and the files that can be compared, the newest first.
#[derive(Default)]
pub(super) struct Store {
    last: u32,
    kept: Vec<Arc<Kept>>,
}

impl Store {
    fn add(
        &mut self,
        about: Value,
        from: Option<Arc<Done>>,
        snapshot: OnceLock<Arc<Snapshot>>,
    ) -> Arc<Kept> {
        self.last += 1;
        let kept = Arc::new(Kept {
            id: self.last,
            about,
            file: from.is_none(),
            snapshot,
            from: Mutex::new(from),
        });
        self.kept.insert(0, kept.clone());
        let mut seen = 0;
        self.kept.retain(|one| {
            seen += usize::from(one.file == kept.file);
            one.file != kept.file || seen <= KEPT
        });
        kept
    }
}

/// A file's G-code: its own, or that of the first plate of a sliced file.
fn gcode_of(path: &Path) -> Result<Vec<u8>, String> {
    let name = shown(path);
    if !path.is_file() {
        return Err(format!("File not found: {name}"));
    }
    let project = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("3mf"));
    if !project {
        return std::fs::read(path).map_err(|error| format!("{name}: {error}"));
    }
    let plates = edge_engine::plate_gcodes(path)
        .map_err(|_| format!("Unable to open 3mf archive: {name}"))?;
    (plates.into_values().next()).ok_or_else(|| format!("No plate gcode found in 3mf: {name}"))
}

impl Session {
    /// A plate's slice has ended: it can be compared from now on. The
    /// reference calls it by its plate, its printer and the time.
    pub(super) fn compare_keep(
        &self,
        project: u32,
        name: &str,
        plate: Option<u32>,
        done: Arc<Done>,
    ) -> Option<Arc<Kept>> {
        done.gcode.as_ref().ok()?;
        let at = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
            .map_or(0, |since| since.as_millis() as u64);
        let about = json!({
            "project": project,
            "name": name,
            "plate": slot(plate).max(1),
            "printer": done.sliced.settings.text("printer_settings_id"),
            "at": at,
        });
        Some(lock(&self.compared).add(about, Some(done), OnceLock::new()))
    }

    fn compare_kept(&self, args: &Value, which: &str) -> Result<Arc<Snapshot>, String> {
        let id = whole(args, which)?;
        let store = lock(&self.compared);
        let kept = (store.kept.iter())
            .find(|kept| u64::from(kept.id) == id)
            .cloned();
        // Making it takes a while; the others need not wait.
        drop(store);
        Ok(kept.ok_or("This slice is no longer kept.")?.snapshot())
    }

    pub(super) fn compare_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "compare_list" => Ok(self.compare_list()),
            "compare_open" => self.compare_open(args),
            "compare" => self.compare(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// The newest first: `{ id, project, name, plate, printer, at }` for a
    /// slice, `{ id, name, file }` for a file.
    fn compare_list(&self) -> Value {
        let store = lock(&self.compared);
        let kept = store.kept.iter().map(|kept| {
            let mut about = kept.about.clone();
            about["id"] = json!(kept.id);
            about
        });
        json!({ "kept": kept.collect::<Vec<_>>() })
    }

    /// "Browse...": reads a G-code file or a sliced file, `path`.
    fn compare_open(&self, args: &Value) -> Result<Value, String> {
        let path = Path::new(needed(args, "path")?);
        let text = gcode_of(path)?;
        let made = edge_engine::read_toolpath(&text);
        let settings = edge_engine::settings_in(&text).unwrap_or_default();
        let seconds = edge_engine::pace(&text, &made, &settings).map_or(0.0, |pace| pace.seconds);
        let snapshot = Snapshot::of(&made, &text, &settings, seconds);
        if snapshot.heights.is_empty() {
            return Err(format!("No extrusion moves found in: {}", shown(path)));
        }
        let about = json!({
            "name": path.file_stem().map(|stem| stem.to_string_lossy()),
            "file": shown(path),
        });
        let kept = lock(&self.compared).add(about, None, OnceLock::from(Arc::new(snapshot)));
        let mut list = self.compare_list();
        list["id"] = json!(kept.id);
        Ok(list)
    }

    /// Slice `a` against slice `b`: `{ stats, settings: [[key, a, b]],
    /// features: [{ feature, seconds, grams }], layers: [{ keys, z, seconds,
    /// grams, overlap, changed, marks }], biggest }`, each pair of figures
    /// `a`'s and `b`'s, and a layer's seconds and grams how much more `b`
    /// takes.
    fn compare(&self, args: &Value) -> Result<Value, String> {
        let (a, b) = (self.compare_kept(args, "a")?, self.compare_kept(args, "b")?);
        let both = |of: fn(&Snapshot) -> f64| [of(&a), of(&b)];
        let pairs = layers_apart(&a, &b);
        let two = |[a, b]: [Spent; 2], of: fn(&Spent) -> f64| [of(&a), of(&b)];
        let features: Vec<Value> = (features_apart(&a, &b).into_iter())
            .map(|(feature, spent)| {
                json!({
                    "feature": i18n::tr(feature.name()),
                    "seconds": two(spent, |spent| spent.seconds),
                    "grams": two(spent, |spent| spent.grams),
                })
            })
            .collect();
        let layers: Vec<Value> = (pairs.iter())
            .map(|pair| {
                let [of_a, of_b] =
                    [(&a, pair.keys[0]), (&b, pair.keys[1])].map(|(of, key)| of.heights.get(&key?));
                json!({
                    "keys": pair.keys,
                    "z": of_a.or(of_b).map(|height| (f64::from(height.z) * 1e3).round() / 1e3),
                    "seconds": pair.more.seconds,
                    "grams": pair.more.grams,
                    "overlap": pair.overlap,
                    "changed": pair.changed,
                    "marks": pair.marks.iter().map(|mark| mark.name()).collect::<Vec<_>>(),
                })
            })
            .collect();
        Ok(json!({
            "stats": {
                "seconds": both(|of| of.seconds),
                "grams": both(|of| of.filament.grams),
                "layers": both(|of| of.heights.len() as f64),
                "fastest": both(|of| of.fastest),
            },
            "settings": settings_apart(&a, &b),
            "features": features,
            "layers": layers,
            "biggest": biggest_change(&pairs),
        }))
    }

    /// The lines of a layer of both, `keys` as `compare` gives them: "EDGC",
    /// how many are the same, moved a little, of `a` alone and of `b` alone
    /// (u32), the corners of all of them (4 f32), then each line's ends
    /// (4 f32), little-endian.
    pub(super) fn compare_bytes(&self, name: &str, args: &Value) -> Result<Vec<u8>, String> {
        if name != "compare_lines" {
            return Err(format!("there is no call named {name}"));
        }
        let (a, b) = (self.compare_kept(args, "a")?, self.compare_kept(args, "b")?);
        let height = |of: &'_ Arc<Snapshot>, at: usize| -> Option<Height> {
            let key = i32::try_from(args["keys"][at].as_i64()?).ok()?;
            of.heights.get(&key).cloned()
        };
        let (a, b) = (height(&a, 0), height(&b, 1));
        let apart = lines_apart(a.as_ref(), b.as_ref());
        let sets = [&apart.both, &apart.moved, &apart.only[0], &apart.only[1]];
        let mut out = LINES.to_vec();
        for set in sets {
            out.extend((set.len() as u32).to_le_bytes());
        }
        let reach = (a.iter().chain(&b))
            .filter_map(|height| height.reach)
            .reduce(|[al, ah], [bl, bh]| {
                [
                    [al[0].min(bl[0]), al[1].min(bl[1])],
                    [ah[0].max(bh[0]), ah[1].max(bh[1])],
                ]
            })
            .unwrap_or_default();
        let lines = sets
            .into_iter()
            .flatten()
            .flat_map(|line| [line.from, line.to]);
        for value in reach.into_iter().chain(lines).flatten() {
            out.extend(value.to_le_bytes());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
