//! What is known of the files, and its copy in the data folder.

use std::path::{Path, PathBuf};

use edge_3mf::Label;
use serde_json::{Value, json};

use crate::folder::{leaf, within};

/// The index's place under the data folder.
pub const INDEX: &str = "library/index.json";
/// The form it is written in. One of a later form is not read.
const VERSION: u64 = 1;

/// The type a file is listed as, none for one the Library does not list
/// (`file_type`). A sliced `.gcode.3mf` is a 3MF.
pub fn file_type(name: &str) -> Option<&'static str> {
    let ending = &name.as_bytes()[name.rfind('.')? + 1..];
    [
        ("3mf", "3mf"),
        ("stl", "stl"),
        ("step", "step"),
        ("stp", "step"),
        ("obj", "obj"),
        ("amf", "amf"),
    ]
    .into_iter()
    .find(|(known, _)| ending.eq_ignore_ascii_case(known.as_bytes()))
    .map(|(_, kind)| kind)
}

/// The id a file goes by, the same on every run: FNV-1a of its path
/// (`entry_id`).
pub fn file_id(path: &str) -> String {
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

/// A file of the Library.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    /// The folder of the Library it belongs to.
    pub root: String,
    pub bytes: u64,
    /// When it was last written, in milliseconds since 1970.
    pub changed: i64,
    /// When it was first found, in seconds since 1970.
    pub added: i64,
    /// What a 3MF says of itself; empty for a mesh.
    pub label: Label,
    /// Whether it was looked into, if there is anything to look into: not
    /// where the disk failed, and then it is tried again.
    pub read: bool,
    /// Whether it is listed from an earlier scan, because this one could not
    /// see where it is.
    pub stale: bool,
}

impl Entry {
    pub fn id(&self) -> String {
        file_id(&self.path)
    }

    pub fn name(&self) -> &str {
        leaf(&self.path)
    }

    pub fn kind(&self) -> &'static str {
        file_type(self.name()).unwrap_or_default()
    }

    /// What it is called: its title, else its name without the ending.
    pub fn title(&self) -> &str {
        if !self.label.title.is_empty() {
            return &self.label.title;
        }
        let name = self.name();
        let stem = name.rfind('.').map_or(name, |dot| &name[..dot]);
        let end = stem.len().checked_sub(".gcode".len());
        match end.and_then(|at| stem.split_at_checked(at)) {
            Some((stem, end)) if self.kind() == "3mf" && end.eq_ignore_ascii_case(".gcode") => stem,
            _ => stem,
        }
    }

    /// The folder it is in.
    pub fn dir(&self) -> &str {
        match self.path.rfind('/') {
            Some(0) => "/",
            Some(at) => &self.path[..at],
            None => "",
        }
    }

    /// That folder as seen from the Library's; empty for the same.
    pub fn inside(&self) -> &str {
        let dir = self.dir();
        if !within(dir, &self.root) {
            return "";
        }
        dir[self.root.len()..].trim_start_matches('/')
    }
}

/// How much of a folder could be seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Whole,
    /// Some of it could not be read; the files last seen there are kept.
    Part,
    /// None of it: not plugged in, not connected, gone, or not allowed. Its
    /// files are those of the last scan.
    Offline,
}

/// What the last scan says of a folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderState {
    pub path: String,
    pub reach: Reach,
    pub files: usize,
    /// Places in it that could not be read.
    pub unread: usize,
    /// Links in it, which are not followed.
    pub links: usize,
    /// Folders in it that were too deep to go into.
    pub deep: usize,
    /// Whether the limit on files left some of it out.
    pub limited: bool,
}

/// The files of the Library, in the order of its folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Index {
    /// When they were last looked for, in seconds since 1970; 0 for never.
    pub scanned: i64,
    pub entries: Vec<Entry>,
    pub folders: Vec<FolderState>,
}

/// What became of the kept index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    Read,
    /// There is none yet.
    None,
    /// It cannot be read, and why: a new scan makes another.
    Broken(String),
    /// A later version of the application wrote it.
    Newer,
}

fn whole(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or_default()
}

fn count(value: &Value, key: &str) -> usize {
    usize::try_from(whole(value, key)).unwrap_or_default()
}

fn yes(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or_default()
}

fn text(value: &Value, key: &str) -> String {
    let text = value.get(key).and_then(Value::as_str);
    text.unwrap_or_default().to_owned()
}

fn entry_to_json(entry: &Entry) -> Value {
    let mut out = json!({
        "path": entry.path, "root": entry.root, "bytes": entry.bytes,
        "changed": entry.changed, "added": entry.added, "read": entry.read,
    });
    // Most files are meshes, which say nothing.
    let label = &entry.label;
    for (key, value) in [
        ("title", &label.title),
        ("designer", &label.designer),
        ("license", &label.license),
    ] {
        if !value.is_empty() {
            out[key] = json!(value);
        }
    }
    if !label.plates.is_empty() {
        out["plates"] = json!(label.plates);
    }
    for (key, value) in [
        ("sliced", label.sliced),
        ("cover", label.cover),
        ("stale", entry.stale),
    ] {
        if value {
            out[key] = json!(true);
        }
    }
    out
}

fn entry_from_json(kept: &Value) -> Option<Entry> {
    let path = text(kept, "path");
    file_type(leaf(&path))?;
    let plates = kept.get("plates").and_then(Value::as_array);
    Some(Entry {
        root: text(kept, "root"),
        bytes: kept
            .get("bytes")
            .and_then(Value::as_u64)
            .unwrap_or_default(),
        changed: whole(kept, "changed"),
        added: whole(kept, "added"),
        label: Label {
            title: text(kept, "title"),
            designer: text(kept, "designer"),
            license: text(kept, "license"),
            plates: (plates.into_iter().flatten())
                .map(|name| name.as_str().unwrap_or_default().to_owned())
                .collect(),
            sliced: yes(kept, "sliced"),
            cover: yes(kept, "cover"),
        },
        read: yes(kept, "read"),
        stale: yes(kept, "stale"),
        path,
    })
}

fn folder_to_json(folder: &FolderState) -> Value {
    let reach = match folder.reach {
        Reach::Whole => "whole",
        Reach::Part => "part",
        Reach::Offline => "offline",
    };
    json!({
        "path": folder.path, "reach": reach, "files": folder.files, "unread": folder.unread,
        "links": folder.links, "deep": folder.deep, "limited": folder.limited,
    })
}

fn folder_from_json(kept: &Value) -> FolderState {
    FolderState {
        path: text(kept, "path"),
        reach: match &*text(kept, "reach") {
            "part" => Reach::Part,
            "offline" => Reach::Offline,
            _ => Reach::Whole,
        },
        files: count(kept, "files"),
        unread: count(kept, "unread"),
        links: count(kept, "links"),
        deep: count(kept, "deep"),
        limited: yes(kept, "limited"),
    }
}

impl Index {
    fn place(data: &Path) -> PathBuf {
        data.join(INDEX)
    }

    /// The index kept in the data folder `data`. One that is missing, broken
    /// or of a later version is an empty one: a scan fills it again.
    pub fn load(data: &Path) -> (Self, Kept) {
        let bytes = match std::fs::read(Self::place(data)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), Kept::None);
            }
            Err(error) => return (Self::default(), Kept::Broken(error.to_string())),
        };
        let kept: Value = match serde_json::from_slice(&bytes) {
            Ok(kept) => kept,
            Err(error) => return (Self::default(), Kept::Broken(error.to_string())),
        };
        match kept.get("version").and_then(Value::as_u64) {
            Some(VERSION) => {}
            Some(version) if version > VERSION => return (Self::default(), Kept::Newer),
            _ => return (Self::default(), Kept::Broken("no version".into())),
        }
        let list = |key: &str| kept.get(key).and_then(Value::as_array);
        let index = Self {
            scanned: whole(&kept, "scanned"),
            entries: (list("entries").into_iter().flatten())
                .filter_map(entry_from_json)
                .collect(),
            folders: (list("folders").into_iter().flatten())
                .map(folder_from_json)
                .collect(),
        };
        (index, Kept::Read)
    }

    /// Keeps the index in the data folder `data`, whole or not at all.
    pub fn save(&self, data: &Path) -> Result<(), String> {
        let kept = json!({
            "version": VERSION,
            "scanned": self.scanned,
            "entries": self.entries.iter().map(entry_to_json).collect::<Vec<_>>(),
            "folders": self.folders.iter().map(folder_to_json).collect::<Vec<_>>(),
        });
        edge_config::user::write_whole(&Self::place(data), kept.to_string().as_bytes())
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_its_type_its_title_and_its_place() {
        let types = [
            "a.3MF",
            "b.gcode.3mf",
            "c.Stp",
            "d.step",
            "e.obj",
            "f.amf",
            "g.STL",
        ];
        let kinds: Vec<_> = types.iter().map(|name| file_type(name).unwrap()).collect();
        assert_eq!(kinds, ["3mf", "3mf", "step", "step", "obj", "amf", "stl"]);
        for name in ["stl", "a.gcode", "a.stl.zip", "a.", "", "é"] {
            assert_eq!(file_type(name), None, "{name}");
        }
        // The published values of FNV-1a.
        assert_eq!(file_id(""), "cbf29ce484222325");
        assert_eq!(file_id("a"), "af63dc4c8601ec8c");

        let mut entry = Entry {
            path: "/m/x/y/Lid v2.gcode.3mf".into(),
            root: "/m".into(),
            ..Entry::default()
        };
        assert_eq!(
            (entry.title(), entry.inside(), entry.dir()),
            ("Lid v2", "x/y", "/m/x/y")
        );
        entry.label.title = "Lid".into();
        assert_eq!(entry.title(), "Lid");
        entry.root = "/".into();
        assert_eq!(entry.inside(), "m/x/y");
        entry = Entry {
            path: "/é.stl".into(),
            root: "/".into(),
            ..Entry::default()
        };
        assert_eq!((entry.title(), entry.inside(), entry.dir()), ("é", "", "/"));
    }

    #[test]
    fn the_kept_index_comes_back_and_a_bad_one_is_an_empty_one() {
        let data = tempfile::tempdir().unwrap();
        let load = || Index::load(data.path());
        assert_eq!(load(), (Index::default(), Kept::None));

        let label = Label {
            title: "Cog".into(),
            plates: vec![String::new(), "Two".into()],
            sliced: true,
            ..Label::default()
        };
        let index = Index {
            scanned: 7,
            entries: vec![
                Entry {
                    path: "/m/a.3mf".into(),
                    root: "/m".into(),
                    label,
                    read: true,
                    ..Entry::default()
                },
                Entry {
                    path: "/m/b.stl".into(),
                    bytes: 9,
                    changed: -5,
                    added: 3,
                    stale: true,
                    ..Entry::default()
                },
            ],
            folders: vec![FolderState {
                path: "/m".into(),
                reach: Reach::Part,
                files: 2,
                unread: 1,
                limited: true,
                ..FolderState::default()
            }],
        };
        index.save(data.path()).unwrap();
        assert_eq!(load(), (index, Kept::Read));

        let write = |text: &str| std::fs::write(data.path().join(INDEX), text).unwrap();
        write(r#"{ "version": 2, "entries": {} }"#);
        assert_eq!(load(), (Index::default(), Kept::Newer));
        for broken in ["", "{ \"version\": 1, ", "[]", "{}"] {
            write(broken);
            assert!(matches!(load(), (index, Kept::Broken(_)) if index == Index::default()));
        }
        // What is wrong in one entry takes no other with it.
        write(
            r#"{ "version": 1, "entries": [3, { "path": "/m/a.txt" }, { "path": "/m/c.obj" }], "folders": 1 }"#,
        );
        let (index, _) = load();
        assert_eq!(index.entries.len(), 1);
        Index::default().save(data.path()).unwrap();
        assert_eq!(load().1, Kept::Read);
    }
}
