use std::{collections::BTreeMap, io::ErrorKind, sync::Mutex};

use super::*;

/// A disk made up of paths, that can be told to fail.
#[derive(Default)]
struct Fake {
    /// Each file's length and date.
    files: Mutex<BTreeMap<String, (u64, i64)>>,
    links: Vec<String>,
    /// Folders that cannot be opened, that break off after their first
    /// item, and that never answer; files the disk fails to give.
    shut: Mutex<Vec<String>>,
    torn: Mutex<Vec<String>>,
    hung: Vec<String>,
    bad: Mutex<Vec<String>>,
    /// The files read, in no order.
    read: Mutex<Vec<String>>,
}

impl Fake {
    fn of(paths: &[&str]) -> Self {
        let files = paths.iter().map(|path| ((*path).to_owned(), (1, 1)));
        Self {
            files: Mutex::new(files.collect()),
            ..Self::default()
        }
    }

    fn set(&self, path: &str, facts: (u64, i64)) {
        self.files.lock().unwrap().insert(path.into(), facts);
    }

    fn reads(&self) -> Vec<String> {
        let mut read = std::mem::take(&mut *self.read.lock().unwrap());
        read.sort();
        read
    }
}

fn has(list: &[String], path: &str) -> bool {
    list.iter().any(|one| one == path)
}

impl Disk for Fake {
    fn list(&self, dir: &str, each: &mut dyn FnMut(io::Result<Item>) -> bool) -> io::Result<()> {
        if has(&self.hung, dir) {
            std::thread::sleep(Duration::from_secs(5));
        }
        if has(&self.shut.lock().unwrap(), dir) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let mut items = BTreeMap::new();
        for (path, (bytes, changed)) in &*self.files.lock().unwrap() {
            let Some(rest) = path
                .strip_prefix(dir)
                .and_then(|rest| rest.strip_prefix('/'))
            else {
                continue;
            };
            let (name, kind) = match rest.split_once('/') {
                Some((name, _)) => (name, Kind::Folder),
                None if file_type(rest).is_some() => (
                    rest,
                    Kind::Model {
                        bytes: *bytes,
                        changed: *changed,
                    },
                ),
                None => (rest, Kind::Other),
            };
            items.insert(name.to_owned(), kind);
        }
        for link in &self.links {
            if let Some(name) = link.strip_prefix(&format!("{dir}/")) {
                items.insert(name.to_owned(), Kind::Link);
            }
        }
        if items.is_empty() {
            return Err(ErrorKind::NotFound.into());
        }
        let torn = has(&self.torn.lock().unwrap(), dir);
        // Backwards: a disk has no order of its own.
        for (name, kind) in items.into_iter().rev() {
            if !each(Ok(Item { name, kind })) {
                break;
            }
            if torn {
                each(Err(ErrorKind::TimedOut.into()));
                break;
            }
        }
        Ok(())
    }

    fn label(&self, path: &str) -> Result<Label, edge_3mf::Error> {
        self.read.lock().unwrap().push(path.to_owned());
        if has(&self.bad.lock().unwrap(), path) {
            return Err(edge_3mf::Error::Io(ErrorKind::TimedOut.into()));
        }
        match leaf(path) {
            "broken.3mf" => Err(edge_3mf::Error::Archive("no".into())),
            "panics.3mf" => panic!("a fault in the reading"),
            name => Ok(Label {
                title: format!("T {name}"),
                ..Label::default()
            }),
        }
    }
}

const QUICK: Limits = Limits {
    files: 100,
    depth: 4,
    readers: 3,
    patience: Duration::from_millis(200),
};

fn look(disk: &Arc<Fake>, folders: &[Folder], previous: &Index, now: i64, limits: Limits) -> Index {
    scan_on(
        disk,
        folders,
        previous,
        now,
        limits,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap()
}

fn paths(index: &Index) -> Vec<&str> {
    index
        .entries
        .iter()
        .map(|entry| entry.path.as_str())
        .collect()
}

#[test]
fn a_second_scan_reads_only_what_changed() {
    let disk = Arc::new(Fake::of(&[
        "/m/b.3mf",
        "/m/a.3mf",
        "/m/broken.3mf",
        "/m/note.txt",
        "/m/sub/c.stl",
        "/m/.git/d.stl",
        "/m/@eaDir/e.stl",
        "/m/._a.3mf",
        "/m/panics.3mf",
    ]));
    let folders = [Folder::new("/m")];
    let first = look(&disk, &folders, &Index::default(), 10, QUICK);
    let all = [
        "/m/a.3mf",
        "/m/b.3mf",
        "/m/broken.3mf",
        "/m/panics.3mf",
        "/m/sub/c.stl",
    ];
    assert_eq!(paths(&first), all);
    assert_eq!(first.entries[0].title(), "T a.3mf");
    assert!(
        first
            .entries
            .iter()
            .all(|entry| entry.read && entry.added == 10 && !entry.stale)
    );
    assert_eq!(
        (first.folders[0].reach, first.folders[0].files),
        (Reach::Whole, 5)
    );
    assert_eq!(disk.reads().len(), 4);

    // Nothing changed: nothing is opened, not even a broken file.
    let second = look(&disk, &folders, &first, 20, QUICK);
    assert_eq!((second.scanned, disk.reads().len()), (20, 0));
    assert_eq!(second.entries, first.entries);

    // Another date, another length, a new file and one that is gone.
    disk.set("/m/a.3mf", (1, 2));
    disk.set("/m/b.3mf", (2, 1));
    disk.set("/m/new.3mf", (1, 1));
    disk.files.lock().unwrap().remove("/m/sub/c.stl");
    let third = look(&disk, &folders, &second, 30, QUICK);
    assert_eq!(disk.reads(), ["/m/a.3mf", "/m/b.3mf", "/m/new.3mf"]);
    let added: Vec<i64> = third.entries.iter().map(|entry| entry.added).collect();
    assert_eq!(
        (paths(&third)[3], added),
        ("/m/new.3mf", vec![10, 10, 10, 30, 10])
    );
}

#[test]
fn what_cannot_be_read_takes_no_files_with_it() {
    let disk = Arc::new(Fake::of(&[
        "/m/a.stl",
        "/m/one/b.stl",
        "/m/two/c.stl",
        "/m/two/d.3mf",
        "/s/e.stl",
    ]));
    let folders = [Folder::new("/m"), Folder::new("/s")];
    let first = look(&disk, &folders, &Index::default(), 1, QUICK);

    // One folder in it is shut, and another breaks off half way.
    disk.shut.lock().unwrap().push("/m/one".into());
    disk.torn.lock().unwrap().push("/m/two".into());
    let second = look(&disk, &folders, &first, 2, QUICK);
    assert_eq!(second.entries.len(), 5);
    assert_eq!(
        (second.folders[0].reach, second.folders[0].unread),
        (Reach::Part, 2)
    );
    let stale = |index: &Index| -> Vec<String> {
        let stale = index.entries.iter().filter(|entry| entry.stale);
        stale.map(|entry| entry.path.clone()).collect()
    };
    assert_eq!(stale(&second), ["/m/one/b.stl", "/m/two/c.stl"]);
    assert_eq!(second.folders[1].reach, Reach::Whole);

    // The whole of it is not there, over two scans.
    disk.shut.lock().unwrap().push("/m".into());
    let third = look(&disk, &folders, &second, 3, QUICK);
    let third = look(&disk, &folders, &third, 4, QUICK);
    assert_eq!(
        (third.folders[0].reach, third.folders[0].files),
        (Reach::Offline, 4)
    );
    assert_eq!(stale(&third).len(), 4);

    // All is back, and nothing is new.
    disk.shut.lock().unwrap().clear();
    disk.torn.lock().unwrap().clear();
    disk.reads();
    let last = look(&disk, &folders, &third, 5, QUICK);
    assert_eq!((last.entries, disk.reads().len()), (first.entries, 0));
}

#[test]
fn a_file_the_disk_fails_to_give_is_asked_for_again() {
    let disk = Arc::new(Fake::of(&["/m/a.3mf"]));
    let folders = [Folder::new("/m")];
    let first = look(&disk, &folders, &Index::default(), 1, QUICK);
    disk.set("/m/a.3mf", (2, 2));
    disk.bad.lock().unwrap().push("/m/a.3mf".into());
    let second = look(&disk, &folders, &first, 2, QUICK);
    // What it said before holds until then.
    assert_eq!(
        (second.entries[0].title(), second.entries[0].read),
        ("T a.3mf", false)
    );
    disk.bad.lock().unwrap().clear();
    disk.reads();
    let third = look(&disk, &folders, &second, 3, QUICK);
    assert!(third.entries[0].read);
    assert_eq!(disk.reads().len(), 1);
}

#[test]
fn a_file_under_two_folders_is_the_deepers() {
    let disk = Arc::new(Fake::of(&["/m/a.stl", "/m/in/b.stl", "/m/in/deep/c.stl"]));
    let mut folders = [Folder::new("/m"), Folder::new("/m/in")];
    let roots = |index: &Index| -> Vec<(String, String)> {
        let mut all: Vec<_> = index
            .entries
            .iter()
            .map(|entry| (entry.path.clone(), entry.root.clone()))
            .collect();
        all.sort();
        all
    };
    let of = |roots: [&str; 3]| {
        ["/m/a.stl", "/m/in/b.stl", "/m/in/deep/c.stl"]
            .into_iter()
            .zip(roots)
            .map(|(path, root)| (path.to_owned(), root.to_owned()))
            .collect::<Vec<_>>()
    };
    let index = look(&disk, &folders, &Index::default(), 1, QUICK);
    assert_eq!(roots(&index), of(["/m", "/m/in", "/m/in"]));
    folders[1].recursive = false;
    let index = look(&disk, &folders, &index, 1, QUICK);
    assert_eq!(roots(&index), of(["/m", "/m/in", "/m"]));
    // So it is while the disk is away, whatever folder each was in before.
    disk.shut
        .lock()
        .unwrap()
        .extend(["/m".into(), "/m/in".into()]);
    folders[1].recursive = true;
    let index = look(&disk, &folders, &index, 1, QUICK);
    assert_eq!(roots(&index), of(["/m", "/m/in", "/m/in"]));
    let index = look(&disk, &folders[..1], &index, 1, QUICK);
    assert_eq!(roots(&index), of(["/m", "/m", "/m"]));
}

#[test]
fn limits_are_said() {
    let disk = Arc::new(Fake::of(&[
        "/a/1.stl",
        "/a/2.stl",
        "/a/b/3.stl",
        "/s/4.stl",
    ]));
    let folders = [Folder::new("/a"), Folder::new("/s")];
    let limited = |files| {
        let index = look(
            &disk,
            &folders,
            &Index::default(),
            1,
            Limits { files, ..QUICK },
        );
        let said: Vec<_> = (index.folders.iter())
            .map(|at| (at.files, at.limited))
            .collect();
        (said, index.entries.len())
    };
    assert_eq!(limited(1), (vec![(1, true), (0, true)], 1));
    assert_eq!(limited(2), (vec![(2, true), (0, true)], 2));
    assert_eq!(limited(3), (vec![(3, false), (0, true)], 3));
    assert_eq!(limited(4), (vec![(3, false), (1, false)], 4));

    let disk = Arc::new(Fake::of(&["/a/1/2/3.stl", "/a/1/2/3/4.stl"]));
    let index = look(
        &disk,
        &folders[..1],
        &Index::default(),
        1,
        Limits { depth: 3, ..QUICK },
    );
    assert_eq!(
        (paths(&index), index.folders[0].deep),
        (vec!["/a/1/2/3.stl"], 1)
    );
}

#[test]
fn a_disk_that_hangs_is_given_up_and_a_stop_is_heard_at_once() {
    let mut disk = Fake::of(&["/m/a.stl", "/s/b.stl", "/s/in/c.stl"]);
    let folders = [Folder::new("/m"), Folder::new("/s")];
    disk.hung.push("/s/in".into());
    let disk = Arc::new(disk);
    let previous = Index {
        entries: vec![Entry {
            path: "/s/in/c.stl".into(),
            root: "/s".into(),
            ..Entry::default()
        }],
        ..Index::default()
    };
    let begun = Instant::now();
    let index = look(&disk, &folders, &previous, 1, QUICK);
    assert!(begun.elapsed() < Duration::from_secs(3));
    assert_eq!(paths(&index), ["/m/a.stl", "/s/in/c.stl"]);
    assert_eq!(index.folders[1].reach, Reach::Offline);

    let stop = AtomicBool::new(false);
    let slow = Limits {
        patience: Duration::from_secs(60),
        ..QUICK
    };
    let begun = Instant::now();
    let stopped = scan_on(&disk, &folders, &previous, 1, slow, &stop, |at| {
        assert!(at.files <= 2);
        stop.store(true, Relaxed);
    });
    assert!(stopped.is_none() && begun.elapsed() < Duration::from_secs(3));
}

#[test]
fn links_are_counted_and_not_followed() {
    let mut disk = Fake::of(&["/m/a.stl"]);
    disk.links = vec!["/m/out.stl".into(), "/m/round".into()];
    let index = look(
        &Arc::new(disk),
        &[Folder::new("/m")],
        &Index::default(),
        1,
        QUICK,
    );
    assert_eq!((index.entries.len(), index.folders[0].links), (1, 2));
}

/// On the computer's own disk.
#[test]
fn real_folders_are_read_and_left_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let root = crate::folder::tidy(dir.path().to_str().unwrap());
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("far.stl"), "solid").unwrap();
    std::fs::create_dir_all(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub/Ä 1.STL"), "solid").unwrap();
    let mut zip = zip::ZipWriter::new(std::fs::File::create(dir.path().join("p.3mf")).unwrap());
    zip.start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
        .unwrap();
    let model = "<model><metadata name=\"Title\">Lid</metadata><resources/></model>";
    io::Write::write_all(&mut zip, model.as_bytes()).unwrap();
    zip.finish().unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path(), dir.path().join("sub/round")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("far.stl"), dir.path().join("far.stl"))
            .unwrap();
    }
    let seen = || {
        let mut all: Vec<_> = (std::fs::read_dir(dir.path()).unwrap())
            .chain(std::fs::read_dir(dir.path().join("sub")).unwrap())
            .map(|found| {
                // Asked of the file itself: what a folder's listing says of
                // a folder in it, Windows brings up to date only later.
                let path = found.unwrap().path();
                let facts = std::fs::symlink_metadata(&path).unwrap();
                (path, facts.modified().unwrap())
            })
            .collect();
        all.sort();
        all
    };
    let before = seen();
    let folders = [Folder::new(&root)];
    let index = scan(
        &folders,
        &Index::default(),
        5,
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        paths(&index),
        [format!("{root}/p.3mf"), format!("{root}/sub/Ä 1.STL")]
    );
    assert_eq!(
        (index.entries[0].title(), index.entries[1].bytes),
        ("Lid", 5)
    );
    assert!(index.entries[1].changed > 1_600_000_000_000);
    #[cfg(unix)]
    assert_eq!(index.folders[0].links, 2);
    assert_eq!(seen(), before);

    // A folder that is not there.
    let none = [Folder::new(&format!("{root}/none"))];
    let index = scan(&none, &index, 6, &AtomicBool::new(false), |_| {}).unwrap();
    assert_eq!(
        (index.entries.len(), index.folders[0].reach),
        (0, Reach::Offline)
    );
}
