//! What is shown of the index: sorted, filtered and searched
//! (`resources/web/home/home.js`, `libGroups`, `libMatchesExcept`).

use std::{
    cmp::{Ordering, Reverse},
    collections::{HashMap, HashSet},
};

use crate::{
    folder::{Folder, leaf},
    index::{Entry, Index},
};

/// What files are told apart by, in the order the filters show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Category,
    Vendor,
    License,
    Designer,
    Type,
    /// By the folder's path.
    Folder,
    /// When a file was first found: `week`, `month`, `year` or `older`.
    Added,
}

impl Group {
    pub const ALL: [Self; 7] = [
        Self::Category,
        Self::Vendor,
        Self::License,
        Self::Designer,
        Self::Type,
        Self::Folder,
        Self::Added,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Category => "category",
            Self::Vendor => "vendor",
            Self::License => "license",
            Self::Designer => "designer",
            Self::Type => "type",
            Self::Folder => "folder",
            Self::Added => "added",
        }
    }

    pub fn of(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|group| group.key() == key)
    }
}

/// The ages a file is sorted into, and the days each ends after.
const AGES: [(&str, i64); 4] = [
    ("week", 7),
    ("month", 30),
    ("year", 365),
    ("older", i64::MAX),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    /// Last written first.
    #[default]
    Newest,
    Oldest,
    /// Last found first.
    Added,
    Name,
    Largest,
}

impl Sort {
    pub fn of(key: &str) -> Option<Self> {
        Some(match key {
            "newest" => Self::Newest,
            "oldest" => Self::Oldest,
            "added" => Self::Added,
            "name" => Self::Name,
            "size" => Self::Largest,
            _ => return None,
        })
    }
}

/// What is asked for.
#[derive(Clone, Debug, Default)]
pub struct Query {
    /// Looked for in a file's name, title, designer, tags, folder and the
    /// names of its plates, without regard to case.
    pub text: String,
    /// The values picked. One of each group named has to be a file's; a
    /// value no file has is not looked at.
    pub picked: Vec<(Group, String)>,
    pub sort: Sort,
}

/// One value of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub name: String,
    /// How many files have it, of those the text and the other groups leave.
    pub files: usize,
    pub picked: bool,
}

/// The answer to a [`Query`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The rows found, in order.
    pub rows: Vec<u32>,
    /// The values of each group of [`Group::ALL`] among all files, by name,
    /// those without one last.
    pub groups: [Vec<Value>; 7],
}

/// A file as it is listed.
#[derive(Clone, Debug)]
pub struct Row {
    /// Its place among the index's entries.
    pub entry: usize,
    /// The values it has, by group: places in `Listing::values`.
    values: [u32; 7],
    /// All that is searched, in small letters.
    text: String,
    /// Its place by name.
    rank: u32,
    changed: i64,
    added: i64,
    bytes: u64,
}

/// The files that are shown: those of folders still listed, without the
/// hidden ones. Tags are those the folders have now, so that a change of
/// them shows before the next scan.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    rows: Vec<Row>,
    values: [Vec<String>; 7],
    ids: HashMap<String, u32>,
    /// How many files are hidden.
    pub hidden: usize,
}

/// Numbers in names by their value, letters without their case, and names
/// alike in that by their bytes.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (x, y) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    // A number without the noughts before it, and where it ends.
    let number = |text: &[u8], from: usize| {
        let end = (from..text.len())
            .find(|at| !text[*at].is_ascii_digit())
            .unwrap_or(text.len());
        let start = (from..end - 1).find(|at| text[*at] != b'0');
        (start.unwrap_or(end - 1), end)
    };
    while i < x.len() && j < y.len() {
        if x[i].is_ascii_digit() && y[j].is_ascii_digit() {
            let ((from, end), (from2, end2)) = (number(x, i), number(y, j));
            let order = (end - from)
                .cmp(&(end2 - from2))
                .then_with(|| x[from..end].cmp(&y[from2..end2]));
            if order.is_ne() {
                return order;
            }
            (i, j) = (end, end2);
            continue;
        }
        let order = x[i].to_ascii_lowercase().cmp(&y[j].to_ascii_lowercase());
        if order.is_ne() {
            return order;
        }
        i += 1;
        j += 1;
    }
    (x.len() - i).cmp(&(y.len() - j)).then_with(|| a.cmp(b))
}

impl Listing {
    /// Lists `index` as of `now`, in seconds since 1970. `hidden`: the paths
    /// of the hidden files.
    pub fn new(index: &Index, folders: &[Folder], hidden: &HashSet<String>, now: i64) -> Self {
        let mut out = Self::default();
        let by_path: HashMap<&str, &Folder> = (folders.iter())
            .map(|folder| (folder.path.as_str(), folder))
            .collect();
        let mut places: [HashMap<&str, u32>; 7] = Default::default();
        // What is compared of a name, in small letters once for all.
        let mut names = Vec::new();
        for (at, entry) in index.entries.iter().enumerate() {
            let Some(folder) = by_path.get(entry.root.as_str()) else {
                continue;
            };
            if hidden.contains(&entry.path) {
                out.hidden += 1;
                continue;
            }
            // The person's own word goes before the file's.
            let license = [&folder.license, &entry.label.license]
                .into_iter()
                .find(|license| !license.is_empty())
                .map_or("", String::as_str);
            let age = now.saturating_sub(entry.added) / 86_400;
            let age = AGES
                .iter()
                .find(|(_, days)| age < *days)
                .unwrap_or(&AGES[3]);
            let of: [&str; 7] = [
                &folder.category,
                &folder.vendor,
                license,
                &entry.label.designer,
                entry.kind(),
                &folder.path,
                age.0,
            ];
            let mut values = [0; 7];
            for (group, value) in of.into_iter().enumerate() {
                let next = places[group].len() as u32;
                values[group] = *places[group].entry(value).or_insert_with(|| {
                    out.values[group].push(value.to_owned());
                    next
                });
            }
            out.ids.insert(entry.id(), out.rows.len() as u32);
            out.rows.push(Row {
                entry: at,
                values,
                text: searched(entry, folder, license),
                rank: 0,
                changed: entry.changed,
                added: entry.added,
                bytes: entry.bytes,
            });
            names.push((entry.title().to_lowercase(), out.rows.len() - 1));
        }
        names.sort_by(|(a, i), (b, j)| natural(a, b).then(i.cmp(j)));
        for (rank, (_, row)) in names.into_iter().enumerate() {
            out.rows[row].rank = rank as u32;
        }
        out
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn row(&self, row: u32) -> Option<&Row> {
        self.rows.get(row as usize)
    }

    /// The row of the file with this id: none for one that is not shown.
    pub fn by_id(&self, id: &str) -> Option<&Row> {
        self.ids.get(id).and_then(|row| self.row(*row))
    }

    /// What `row` is under `group`.
    pub fn value(&self, row: &Row, group: Group) -> &str {
        &self.values[group as usize][row.values[group as usize] as usize]
    }

    pub fn find(&self, query: &Query) -> Found {
        // Every word has to be there, in any order; the C++ looks for the
        // whole text as it was typed.
        let text = query.text.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        let mut picked: [Vec<bool>; 7] =
            std::array::from_fn(|group| vec![false; self.values[group].len()]);
        for (group, name) in &query.picked {
            let group = *group as usize;
            if let Some(at) = self.values[group].iter().position(|value| value == name) {
                picked[group][at] = true;
            }
        }
        let asked: Vec<usize> = (0..7)
            .filter(|group| picked[*group].contains(&true))
            .collect();
        let mut files: [Vec<usize>; 7] =
            std::array::from_fn(|group| vec![0; self.values[group].len()]);
        let mut rows = Vec::new();
        for (at, row) in self.rows.iter().enumerate() {
            // The groups that leave it out. One alone still counts it, as
            // what picking its value there as well would bring.
            let mut out = asked
                .iter()
                .filter(|group| !picked[**group][row.values[**group] as usize]);
            let (first, second) = (out.next(), out.next());
            if second.is_some() || !words.iter().all(|word| row.text.contains(word)) {
                continue;
            }
            match first {
                Some(group) => files[*group][row.values[*group] as usize] += 1,
                None => {
                    rows.push(at as u32);
                    for (files, value) in files.iter_mut().zip(row.values) {
                        files[value as usize] += 1;
                    }
                }
            }
        }
        let of = |row: &u32| &self.rows[*row as usize];
        match query.sort {
            Sort::Newest => rows.sort_by_key(|row| (Reverse(of(row).changed), of(row).rank)),
            Sort::Oldest => rows.sort_by_key(|row| (of(row).changed, of(row).rank)),
            Sort::Added => rows.sort_by_key(|row| (Reverse(of(row).added), of(row).rank)),
            Sort::Name => rows.sort_by_key(|row| of(row).rank),
            Sort::Largest => rows.sort_by_key(|row| (Reverse(of(row).bytes), of(row).rank)),
        }
        let groups = std::array::from_fn(|group| {
            let mut values: Vec<Value> = (self.values[group].iter().enumerate())
                .map(|(at, name)| Value {
                    name: name.clone(),
                    files: files[group][at],
                    picked: picked[group][at],
                })
                .collect();
            let age = |name: &str| AGES.iter().position(|(age, _)| *age == name);
            values.sort_by(|a, b| match Group::ALL[group] {
                Group::Added => age(&a.name).cmp(&age(&b.name)),
                Group::Folder => natural(leaf(&a.name), leaf(&b.name)).then(a.name.cmp(&b.name)),
                _ => (a.name.is_empty().cmp(&b.name.is_empty()))
                    .then_with(|| natural(&a.name, &b.name)),
            });
            values
        });
        Found { rows, groups }
    }
}

/// All a file is found by, a line for each.
fn searched(entry: &Entry, folder: &Folder, license: &str) -> String {
    let label = &entry.label;
    let mut text = String::new();
    for part in [
        entry.name(),
        &label.title,
        &label.designer,
        &folder.category,
        &folder.vendor,
        license,
        leaf(&folder.path),
    ] {
        text.push_str(part);
        text.push('\n');
    }
    // The folder as it is shown, with the one it is in.
    if !entry.inside().is_empty() {
        text.pop();
        text.push('/');
        text.push_str(entry.inside());
        text.push('\n');
    }
    text.push_str(&label.plates.join("\n"));
    text.to_lowercase()
}

#[cfg(test)]
mod tests {
    use edge_3mf::Label;

    use super::*;

    const DAY: i64 = 86_400;

    fn entry(path: &str, root: &str, changed: i64, added: i64, bytes: u64) -> Entry {
        Entry {
            path: path.into(),
            root: root.into(),
            changed,
            added,
            bytes,
            ..Entry::default()
        }
    }

    fn library() -> (Index, Vec<Folder>) {
        let mut entries = vec![
            entry("/m/part10.stl", "/m", 30, 100 * DAY, 5),
            entry("/m/sub/Part9.stl", "/m", 10, 99 * DAY, 9),
            entry("/s/lid.3mf", "/s", 20, 60 * DAY, 7),
            entry("/gone/x.stl", "/gone", 40, 0, 1),
        ];
        entries[2].label = Label {
            title: "Älid".into(),
            license: "BY".into(),
            plates: vec!["Hinge".into()],
            ..Label::default()
        };
        let mut folders = vec![Folder::new("/m"), Folder::new("/s")];
        folders[0].category = "Tests".into();
        folders[0].license = "Personal".into();
        (
            Index {
                entries,
                ..Index::default()
            },
            folders,
        )
    }

    fn paths(index: &Index, listing: &Listing, query: &Query) -> Vec<String> {
        (listing.find(query).rows.iter())
            .map(|row| {
                index.entries[listing.row(*row).unwrap().entry]
                    .name()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn files_are_listed_in_the_order_asked_for() {
        let (index, folders) = library();
        let listing = Listing::new(&index, &folders, &HashSet::new(), 100 * DAY);
        // A folder no longer listed has no files here.
        assert_eq!(listing.len(), 3);
        for (sort, expected) in [
            ("newest", ["part10.stl", "lid.3mf", "Part9.stl"]),
            ("oldest", ["Part9.stl", "lid.3mf", "part10.stl"]),
            ("added", ["part10.stl", "Part9.stl", "lid.3mf"]),
            ("name", ["Part9.stl", "part10.stl", "lid.3mf"]),
            ("size", ["Part9.stl", "lid.3mf", "part10.stl"]),
        ] {
            let sort = Sort::of(sort).unwrap();
            let query = Query {
                sort,
                ..Query::default()
            };
            assert_eq!(paths(&index, &listing, &query), expected, "{sort:?}");
        }
        assert_eq!(Sort::of("x"), None);
        assert_eq!(natural("a007b", "A7b"), "a007b".cmp("A7b"));
    }

    #[test]
    fn a_search_looks_in_all_that_is_said_of_a_file() {
        let (index, folders) = library();
        let listing = Listing::new(&index, &folders, &HashSet::new(), 0);
        for (text, expected) in [
            ("älID", &["lid.3mf"][..]),
            ("hinge", &["lid.3mf"]),
            (" personal ", &["part10.stl", "Part9.stl"]),
            ("m/sub", &["Part9.stl"]),
            ("sub personal", &["Part9.stl"]),
            ("personal nothing", &[]),
            ("nothing", &[]),
        ] {
            let query = Query {
                text: text.into(),
                ..Query::default()
            };
            assert_eq!(paths(&index, &listing, &query), expected, "{text}");
        }
    }

    #[test]
    fn each_group_counts_what_the_others_leave() {
        let (index, folders) = library();
        let listing = Listing::new(&index, &folders, &HashSet::new(), 100 * DAY);
        let picked = vec![
            (Group::Type, "stl".into()),
            (Group::Folder, "/unknown".into()),
        ];
        let found = listing.find(&Query {
            picked,
            ..Query::default()
        });
        assert_eq!(found.rows.len(), 2);
        let group = |group: Group| -> Vec<(&str, usize)> {
            (found.groups[group as usize].iter())
                .map(|value| (value.name.as_str(), value.files))
                .collect()
        };
        assert_eq!(group(Group::Type), [("3mf", 1), ("stl", 2)]);
        assert_eq!(group(Group::Category), [("Tests", 2), ("", 0)]);
        assert_eq!(group(Group::License), [("BY", 0), ("Personal", 2)]);
        assert_eq!(group(Group::Added), [("week", 2), ("year", 0)]);
        assert!(found.groups[Group::Type as usize][1].picked);
        for group in Group::ALL {
            assert_eq!(Group::of(group.key()), Some(group));
        }
    }

    #[test]
    fn a_hidden_file_is_left_out_and_counted() {
        let (index, folders) = library();
        let hidden = HashSet::from(["/m/part10.stl".to_owned(), "/gone/x.stl".to_owned()]);
        let listing = Listing::new(&index, &folders, &hidden, 0);
        assert_eq!((listing.len(), listing.hidden), (2, 1));
        assert!(listing.by_id(&index.entries[0].id()).is_none());
        let lid = listing.by_id(&index.entries[2].id()).unwrap();
        assert_eq!((lid.entry, listing.value(lid, Group::License)), (2, "BY"));
    }
}
