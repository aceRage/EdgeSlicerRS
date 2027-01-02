//! The list of what was sent, and the copies of the G-code.

use super::*;

fn entry(id: u32, time: i64) -> Entry {
    Entry {
        id: format!("{id:012x}"),
        time,
        offset: 60,
        project: "Harbour boat".into(),
        path: Some("/models/Harbour boat.3mf".into()),
        plates: vec![2],
        plate_name: "Small ones".into(),
        printer: "Workshop U1".into(),
        model: "Snapmaker U1".into(),
        connection: "snapmaker_lan".into(),
        action: "sent_started".into(),
        file: "boat.gcode".into(),
        seconds: 9120,
        grams: 47.5,
        filaments: vec![Film {
            colour: "#FF8040".into(),
            kind: "PLA".into(),
            grams: 47.5,
        }],
        kept: None,
    }
}

const WAIT: Duration = Duration::from_secs(30);

/// Sends `entry` with a copy of `text`, and waits for both.
fn send(sent: &Sent, data: &Path, entry: Entry, text: &[u8], store: Option<&Store>) {
    sent.note(Gone {
        shelf: Shelf::in_data(data),
        entry,
        cover: Some(b"\x89PNG\r\n\x1a\nsmall".to_vec()),
        carried: store.map(|store| (Carried::Text(Arc::new(text.to_vec())), store.clone())),
        most: usize::MAX,
    });
    assert!(sent.settled(WAIT));
}

fn there(entry: &Entry) -> bool {
    entry.kept.as_ref().is_some_and(Kept::is_there)
}

#[test]
fn an_entry_reads_back_as_it_was_written() {
    let mut whole = entry(1, 1_790_000_000);
    let folder = std::env::temp_dir();
    whole.kept = Some(Kept {
        file: copy_name(&whole, ".gcode"),
        folder,
        bytes: 12,
    });
    assert_eq!(Entry::of(whole.line().as_bytes()), Some(whole.clone()));
    assert_eq!(
        whole.kept.unwrap().file,
        "20260921-151320_Workshop_U1_boat-000000000001.gcode"
    );
}

/// What a list names is only ever a file this app names so itself.
#[test]
fn a_list_that_was_tampered_with_names_no_other_file() {
    let folder = super::super::shown(&std::env::temp_dir());
    let kept = |folder: &str, file: &str| {
        Kept::of(
            &json!({ "folder": folder, "file": file, "bytes": 3 }),
            "000000000001",
        )
    };
    assert!(kept(&folder, "a-000000000001.gcode").is_some());
    assert!(kept(&folder, "a-000000000001.gcode.3mf").is_some());
    for file in [
        "a-000000000002.gcode",
        "letter.txt",
        "../a-000000000001.gcode",
        "..\\a-000000000001.gcode",
        "b/a-000000000001.gcode",
        "a-000000000001.txt",
        "",
    ] {
        assert!(kept(&folder, file).is_none(), "{file}");
    }
    assert!(kept("here", "a-000000000001.gcode").is_none());
    // An id becomes a file's name too.
    let line = entry(1, 5).line().replace("000000000001", "../../../etc");
    assert_eq!(Entry::of(line.as_bytes()), None);
}

#[test]
fn lines_that_cannot_be_read_are_passed_over_and_stay() {
    let data = tempfile::tempdir().unwrap();
    let shelf = Shelf::in_data(data.path());
    assert_eq!(shelf.read(), Ok(Found::default()));
    shelf.add(&entry(1, 10)).unwrap();
    // A newer build's, one that is no JSON, and one broken off in the middle.
    let newer = br#"{"v":2,"id":"000000000009","time":5,"what":"more"}"#;
    let mut bytes = std::fs::read(shelf.list()).unwrap();
    for line in [&newer[..], b"\xff\xfe nothing", b"{\"v\":1,\"id\":\"0000"] {
        bytes.extend(line);
        bytes.push(b'\n');
    }
    bytes.pop();
    std::fs::write(shelf.list(), &bytes).unwrap();
    shelf.add(&entry(2, 20)).unwrap();
    let found = shelf.read().unwrap();
    assert_eq!(found.entries, [entry(1, 10), entry(2, 20)]);
    assert_eq!(found.unread, 3);

    shelf
        .remove(&HashSet::from(["000000000001".into()]))
        .unwrap();
    let left = std::fs::read(shelf.list()).unwrap();
    let has = |line: &[u8]| left.windows(line.len()).any(|part| part == line);
    assert!(has(newer) && has(b"\xff\xfe nothing"));
    assert!(!has(b"000000000001"), "what was deleted is gone for good");
    assert_eq!(shelf.read().unwrap().entries, [entry(2, 20)]);
}

/// Something else in the list's place: said, and the send goes on.
#[test]
fn a_list_that_cannot_be_written_is_said_and_no_more() {
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(data.path().join("sent").join("list.jsonl")).unwrap();
    let store = Store {
        folder: data.path().join("copies"),
        most: 5,
    };
    let sent = Sent::default();
    send(&sent, data.path(), entry(1, 10), b"G1", Some(&store));
    assert!(sent.problem().unwrap().contains("list.jsonl"));
    assert!(!store.folder.exists(), "no copy that nothing names");

    // A copy that cannot be made leaves the entry as it is.
    let other = tempfile::tempdir().unwrap();
    let store = Store {
        folder: other.path().join("file"),
        most: 5,
    };
    std::fs::write(&store.folder, "in the way").unwrap();
    send(&sent, other.path(), entry(2, 20), b"G1", Some(&store));
    let found = Shelf::in_data(other.path()).read().unwrap();
    assert_eq!(found.entries.len(), 1);
    assert!(!there(&found.entries[0]));
    assert!(sent.problem().is_some());
    assert_eq!(std::fs::read(&store.folder).unwrap(), b"in the way");
}

/// Two copies of the app, each with threads of its own, and one that deletes.
#[test]
fn writers_at_once_lose_nothing() {
    let data = tempfile::tempdir().unwrap();
    let shelf = Shelf::in_data(data.path());
    for id in 0..20 {
        shelf.add(&entry(id, 1)).unwrap();
    }
    std::thread::scope(|scope| {
        for writer in 1..=4 {
            let shelf = shelf.clone();
            scope.spawn(move || {
                for at in 0..50 {
                    shelf.add(&entry(writer * 1000 + at, 2)).unwrap();
                }
            });
        }
        scope.spawn(|| {
            for id in 0..20 {
                shelf
                    .remove(&HashSet::from([format!("{id:012x}")]))
                    .unwrap();
            }
        });
    });
    let found = shelf.read().unwrap();
    assert_eq!((found.entries.len(), found.unread), (200, 0));
    let ids: HashSet<String> = found.entries.into_iter().map(|entry| entry.id).collect();
    assert_eq!(ids.len(), 200);
}

#[test]
fn the_limit_takes_the_oldest_copies_and_nothing_else() {
    let data = tempfile::tempdir().unwrap();
    let store = Store {
        folder: data.path().join("copies"),
        most: 2,
    };
    std::fs::create_dir_all(&store.folder).unwrap();
    // The person's own files, one of them named like a copy.
    let own = ["mine.gcode", "20260101-000000_U1_boat-00000000000f.gcode"];
    for name in own {
        std::fs::write(store.folder.join(name), "mine").unwrap();
    }
    let sent = Sent::default();
    // The list's order is not the order of the times.
    for (id, time) in [(1, 30), (2, 10), (3, 20)] {
        let text = format!("G-code of {id}");
        send(
            &sent,
            data.path(),
            entry(id, time),
            text.as_bytes(),
            Some(&store),
        );
    }
    let shelf = Shelf::in_data(data.path());
    let all = || shelf.read().unwrap().entries;
    assert_eq!(
        all().iter().map(there).collect::<Vec<_>>(),
        [true, false, true]
    );
    assert!(
        shelf.cover("000000000002").is_file(),
        "the entry keeps its cover"
    );
    let kept = all()[0].kept.clone().unwrap();
    assert_eq!(std::fs::read(kept.path()).unwrap(), b"G-code of 1");

    // A copy the person changed is theirs: not counted, and never deleted.
    std::fs::write(kept.path(), "changed by hand").unwrap();
    for (id, time) in [(4, 40), (5, 50)] {
        send(&sent, data.path(), entry(id, time), b"G1", Some(&store));
    }
    assert_eq!(all().len(), 5);
    assert_eq!(
        all().iter().map(there).collect::<Vec<_>>(),
        [false, false, false, true, true]
    );
    assert_eq!(std::fs::read(kept.path()).unwrap(), b"changed by hand");
    for name in own {
        assert_eq!(std::fs::read(store.folder.join(name)).unwrap(), b"mine");
    }
    assert_eq!(sent.problem(), None);
}

/// The list ends: the entries written first go, with their covers. One whose
/// copy is there, or may be, stays; so does a line that cannot be read.
#[test]
fn the_list_keeps_so_many_prints() {
    let data = tempfile::tempdir().unwrap();
    let shelf = Shelf::in_data(data.path());
    let store = Store {
        folder: data.path().join("copies"),
        most: 1,
    };
    let sent = Sent::default();
    let put = |id: u32, copied: bool, most: usize| {
        sent.note(Gone {
            shelf: shelf.clone(),
            // The clock went back for one: the order written counts.
            entry: entry(id, if id == 6 { 10 } else { 50 }),
            cover: Some(b"\x89PNG\r\n\x1a\nsmall".to_vec()),
            carried: copied.then(|| (Carried::Text(Arc::new(b"G1".to_vec())), store.clone())),
            most,
        });
        assert!(sent.settled(WAIT));
        assert_eq!(sent.problem(), None);
    };
    let ids = || -> Vec<u64> {
        (shelf.read().unwrap().entries.iter())
            .map(|entry| u64::from_str_radix(&entry.id, 16).unwrap())
            .collect()
    };
    let mut away = entry(1, 1);
    away.kept = Some(Kept {
        folder: data.path().join("a disk that is not there"),
        file: copy_name(&away, ".gcode"),
        bytes: 2,
    });
    shelf.add(&away).unwrap();
    std::fs::write(
        shelf.list(),
        [
            std::fs::read(shelf.list()).unwrap(),
            b"not one of ours\n".to_vec(),
        ]
        .concat(),
    )
    .unwrap();
    put(2, true, 3);
    put(3, false, 3);
    assert_eq!(ids(), [1, 2, 3]);
    put(4, false, 3);
    put(5, false, 3);
    put(6, false, 3);
    assert_eq!(ids(), [1, 2, 4, 5, 6]);
    assert!(!shelf.cover(&entry(3, 0).id).exists());
    assert!(shelf.cover(&entry(4, 0).id).is_file());
    assert_eq!(shelf.read().unwrap().unread, 1);
    // The copy of 2 makes way for that of 7, and its entry may go.
    put(7, true, 3);
    assert_eq!(ids(), [1, 5, 6, 7]);
    // With no end, nothing goes.
    put(8, false, usize::MAX);
    assert_eq!(ids(), [1, 5, 6, 7, 8]);
}

/// The sliced file is deleted as soon as the printer has it.
#[test]
fn a_file_that_is_deleted_after_the_send_is_copied_all_the_same() {
    let data = tempfile::tempdir().unwrap();
    let folder = data.path().join("passing");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("boat.gcode.3mf");
    std::fs::write(&file, b"PK").unwrap();
    let store = Store {
        folder: data.path().join("copies"),
        most: 2,
    };
    // One that did not go leaves nothing behind.
    drop(Carried::passing(&file).unwrap());
    assert!(!data.path().join("passing-sent").exists());
    let carried = Carried::passing(&file).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    let sent = Sent::default();
    sent.note(Gone {
        shelf: Shelf::in_data(data.path()),
        entry: entry(1, 1),
        cover: None,
        carried: Some((carried, store)),
        most: usize::MAX,
    });
    assert!(sent.settled(WAIT));
    let kept = Shelf::in_data(data.path()).read().unwrap().entries[0]
        .kept
        .clone();
    let kept = kept.unwrap();
    assert!(kept.file.ends_with(".gcode.3mf"));
    assert_eq!(std::fs::read(kept.path()).unwrap(), b"PK");
    assert!(!data.path().join("passing-sent").exists());
}

/// A send is through at once, however long the copy takes.
#[test]
fn a_slow_disk_holds_up_neither_the_send_nor_the_list() {
    let data = tempfile::tempdir().unwrap();
    let sent = Sent::default();
    let (go, held) = channel::<()>();
    sent.copies.give(Box::new(move || {
        let _ = held.recv();
    }));
    let store = Store {
        folder: data.path().join("copies"),
        most: 2,
    };
    for id in 1..=3 {
        sent.note(Gone {
            shelf: Shelf::in_data(data.path()),
            entry: entry(id, 1),
            cover: None,
            carried: Some((Carried::Text(Arc::new(vec![b'G'; 9])), store.clone())),
            most: usize::MAX,
        });
    }
    assert!(sent.listed(WAIT));
    assert!(!sent.settled(Duration::from_millis(50)));
    assert_eq!(Shelf::in_data(data.path()).read().unwrap().entries.len(), 3);
    go.send(()).unwrap();
    assert!(sent.settled(WAIT));
}

#[test]
fn a_cover_is_a_small_picture() {
    let png = super::super::printers::base64(b"\x89PNG\r\n\x1a\n1");
    let of = |args: Value| cover_of(&args, 2);
    assert!(of(json!({ "covers": { "2": png } })).is_some());
    assert!(of(json!({ "pictures": { "2": { "small": png } } })).is_some());
    assert!(of(json!({ "covers": { "1": png } })).is_none());
    assert!(of(json!({ "covers": { "2": "R0lGODlh" } })).is_none());
    assert!(of(json!({})).is_none());
}

#[test]
fn the_preferences_are_read_as_they_are_set() {
    let data = tempfile::tempdir().unwrap();
    let session = Session::with_settings(None, Some(data.path().to_owned()));
    let session = Arc::new(session);
    let set = |key: &str, value: &str| {
        session.call("preference_set", &json!({ "key": key, "value": value }))
    };
    assert!(session.sent_store().is_none(), "off until it is turned on");
    assert_eq!(session.sent_most(), 100);
    set(LENGTH, "250").unwrap();
    assert_eq!(session.sent_most(), 250);
    set(LENGTH, "0").unwrap();
    assert_eq!(session.sent_most(), usize::MAX);
    assert!(set(LENGTH, "3").is_err());
    set(STORES, "true").unwrap();
    let store = session.sent_store().unwrap();
    assert_eq!(store.most, 100);
    assert_eq!(store.folder, data.path().join("gcode_archive"));
    assert!(!store.folder.exists());
    assert!(set(FOLDER, "copies").is_err());
    let chosen = data.path().join("elsewhere");
    set(FOLDER, &chosen.to_string_lossy()).unwrap();
    set(MOST, "0").unwrap();
    let store = session.sent_store().unwrap();
    assert_eq!((store.most, store.folder), (1, chosen));
    let told = session.call("preferences", &json!({})).unwrap();
    assert_eq!(
        told["folders"][FOLDER],
        super::super::shown(&data.path().join("gcode_archive"))
    );
}

/// The page names an entry, never a file.
#[test]
fn the_page_gets_the_list_and_only_what_is_on_it() {
    let data = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(data.path().to_owned())));
    let call = |name: &str, args: Value| session.call(name, &args);
    let empty = call("sent_list", json!({})).unwrap();
    assert_eq!(
        (&empty["entries"], &empty["copies"]),
        (&json!([]), &json!(false))
    );
    session.keeps_copies();
    let store = session.sent_store().unwrap();
    let project = data.path().join("boat.3mf");
    std::fs::write(&project, "3mf").unwrap();
    let mut first = entry(1, 10);
    first.path = Some(super::super::shown(&project));
    send(
        &session.sent_list,
        data.path(),
        first,
        b"G1 X1",
        Some(&store),
    );
    send(&session.sent_list, data.path(), entry(2, 20), b"G1", None);
    let list = call("sent_list", json!({})).unwrap();
    let of = |key: &str| {
        let entries = list["entries"].as_array().unwrap();
        entries
            .iter()
            .map(|entry| entry[key].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(of("copy"), [true, false]);
    assert_eq!(of("said"), ["Sent and started", "Sent and started"]);
    assert_eq!(of("way"), ["Snapmaker LAN", "Snapmaker LAN"]);
    assert_eq!(
        (&list["copies"], &list["waiting"]),
        (&json!(true), &json!(false))
    );
    assert!(!list.to_string().contains("boat.3mf"), "no path is told");

    let last = call("sent_list", json!({ "last": 1 })).unwrap();
    assert_eq!(last["entries"].as_array().unwrap().len(), 1);
    assert_eq!(last["entries"][0]["id"], "000000000002", "the latest");

    let id = json!({ "id": "000000000001" });
    let open = call("sent_open", id.clone()).unwrap();
    assert_eq!(
        std::fs::read(open["path"].as_str().unwrap()).unwrap(),
        b"G1 X1"
    );
    assert_eq!(
        call("sent_project", id.clone()).unwrap()["path"],
        super::super::shown(&project)
    );
    let cover = session.call_bytes("sent_cover", &id).unwrap();
    assert!(cover.starts_with(b"\x89PNG"));
    for bad in [
        json!("000000000003"),
        json!(project),
        json!("../list"),
        json!(7),
    ] {
        let bad = json!({ "id": bad });
        for name in ["sent_open", "sent_project", "sent_delete"] {
            assert!(call(name, bad.clone()).is_err(), "{name} {bad}");
        }
        assert!(
            session
                .call_bytes("sent_cover", &bad)
                .unwrap_or_default()
                .is_empty()
        );
    }
    assert_eq!(
        call("sent_open", json!({ "id": "000000000002" })).unwrap_err(),
        "The archived file is gone."
    );
    assert_eq!(
        call("sent_project", json!({ "id": "000000000002" })).unwrap_err(),
        "File is missing"
    );

    let left = call("sent_delete", id.clone()).unwrap();
    assert_eq!(left["entries"].as_array().unwrap().len(), 1);
    assert!(!Path::new(open["path"].as_str().unwrap()).exists());
    assert!(project.exists());
    assert!(session.call_bytes("sent_cover", &id).unwrap().is_empty());
}

/// A folder on a disk that says nothing: the list is there at once, and says
/// that it is waiting.
#[test]
fn a_folder_that_does_not_answer_keeps_the_list_from_nobody() {
    let folders = Arc::new(Folders::default());
    let mut one = entry(1, 1);
    one.kept = Some(Kept {
        folder: std::env::temp_dir(),
        file: copy_name(&one, ".gcode"),
        bytes: 1,
    });
    let kept = one.kept.as_ref().unwrap();
    let slow = |_: &Path, files: &[Kept]| {
        std::thread::sleep(Duration::from_millis(400));
        files.iter().map(|kept| kept.file.clone()).collect()
    };
    let began = Instant::now();
    let (there, asking) = folders.look(&[kept], Duration::from_millis(20), slow);
    assert!(there.is_empty() && asking && began.elapsed() < Duration::from_millis(300));
    let (there, asking) = folders.look(&[kept], WAIT, slow);
    assert!(there.contains(&kept.path()) && !asking);
}

/// How long a list of 100 and one of 5,000 take to be read and told, whole
/// and as Recent asks for it when the app starts:
/// `cargo test --release -- --ignored --nocapture a_long_list`.
#[test]
#[ignore = "a measurement"]
fn a_long_list_is_read_quickly() {
    let data = tempfile::tempdir().unwrap();
    let session = Arc::new(Session::with_settings(None, Some(data.path().to_owned())));
    let shelf = Shelf::in_data(data.path());
    std::fs::create_dir_all(&shelf.0).unwrap();
    for count in [100, 100, 5000, 5000] {
        let lines: String = (0..count).map(|id| entry(id, 1).line() + "\n").collect();
        std::fs::write(shelf.list(), &lines).unwrap();
        let began = Instant::now();
        session.call("sent_list", &json!({ "last": 4 })).unwrap();
        println!("the last four in {:?}", began.elapsed());
        let began = Instant::now();
        let list = session.call("sent_list", &json!({})).unwrap();
        let listed = began.elapsed();
        let began = Instant::now();
        shelf.add(&entry(9999, 1)).unwrap();
        println!(
            "{} entries, {} kB: told in {listed:?}, one more added in {:?}",
            list["entries"].as_array().unwrap().len(),
            lines.len() / 1000,
            began.elapsed()
        );
    }
}
