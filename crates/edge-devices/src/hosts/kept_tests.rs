use super::*;

const U1: &str = "Snapmaker U1";
const U1_04: &str = "Snapmaker U1 (0.4 nozzle)";

fn device(kept: &Kept, name: &str, host: &str) -> Device {
    Device {
        id: kept.new_id(),
        name: name.into(),
        host_type: "octoprint".into(),
        print_host: host.into(),
        printer_model: U1.into(),
        ..Device::default()
    }
}

fn names(kept: &Kept, key: &str) -> Vec<String> {
    kept.devices(key).iter().map(|d| d.name.clone()).collect()
}

/// What an older build left: three presets of two printers, one key.
fn older(dir: &Path) {
    let entry = |printer: &str, host: &str| {
        json!({ "printer": printer, "host_type": "octoprint", "print_host": host,
            "print_host_webui": "", "printhost_cafile": "" })
    };
    std::fs::write(
        dir.join(OLD_FILE),
        json!({ "version": 1, "printers": [
            entry(U1_04, "10.0.0.9"),
            entry("Snapmaker U1 (0.6 nozzle)", "http://10.0.0.9/"),
            entry("My U1 in the garage", "http://anna:pw-1@10.0.0.10"),
        ] })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.join(OLD_SECRETS),
        json!({ U1_04: { "printhost_apikey": "key-a" } }).to_string(),
    )
    .unwrap();
}

#[test]
fn what_an_older_build_kept_becomes_devices() {
    let dir = tempfile::tempdir().unwrap();
    older(dir.path());
    let mut kept = Kept::open(Some(dir.path().to_owned()));
    assert_eq!(kept.all().count(), 3);
    assert!(kept.problem.is_none());
    for preset in [U1_04, "Snapmaker U1 (0.6 nozzle)", "My U1 in the garage"] {
        kept.adopt(preset, U1);
    }
    // Two presets at one address are one printer, with the key; the garage's
    // is the other. Each preset is still sent where it was.
    assert_eq!(names(&kept, U1), [U1_04, "My U1 in the garage"]);
    let first = kept.devices(U1)[0].clone();
    let garage = kept.devices(U1)[1].clone();
    assert_eq!(kept.chosen(U1, U1_04), Some(&first));
    assert_eq!(kept.chosen(U1, "Snapmaker U1 (0.6 nozzle)"), Some(&first));
    assert_eq!(kept.chosen(U1, "My U1 in the garage"), Some(&garage));
    assert_eq!(kept.old_held(&first).key.as_deref(), Some("key-a"));
    assert_eq!(garage.print_host, "http://10.0.0.10");
    assert_eq!(kept.old_held(&garage).login.as_deref(), Some("anna:pw-1"));

    // The new file says there are secrets and holds none.
    let plain = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(
        !plain.contains("key-a") && !plain.contains("pw-1"),
        "{plain}"
    );

    // Read again: the same, once.
    let mut again = Kept::open(Some(dir.path().to_owned()));
    assert_eq!(names(&again, U1), names(&kept, U1));
    // Once in the store, a secret leaves the older build's files; the
    // connection stays there for that build.
    again.moved(&first.id).unwrap();
    again.moved(&garage.id).unwrap();
    assert!(!dir.path().join(OLD_SECRETS).exists());
    let old = std::fs::read_to_string(dir.path().join(OLD_FILE)).unwrap();
    assert!(!old.contains("pw-1"), "{old}");
    assert!(old.contains("http://10.0.0.10"), "{old}");
    // Removed, it stays removed; one the older build adds later is found.
    again.remove(&garage.id).unwrap();
    let mut root: Value = serde_json::from_str(&old).unwrap();
    root["printers"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "printer": "Voron", "host_type": "octoprint", "print_host": "10.0.0.11" }));
    std::fs::write(dir.path().join(OLD_FILE), root.to_string()).unwrap();
    let last = Kept::open(Some(dir.path().to_owned()));
    assert_eq!(names(&last, U1), [U1_04]);
    assert_eq!(names(&last, "preset:Voron"), ["Voron"]);
}

/// Two presets that kept one address with different keys: neither key is
/// thrown away.
#[test]
fn two_connections_that_disagree_both_stay() {
    let dir = tempfile::tempdir().unwrap();
    older(dir.path());
    std::fs::write(
        dir.path().join(OLD_SECRETS),
        json!({ U1_04: { "printhost_apikey": "key-a" },
            "Snapmaker U1 (0.6 nozzle)": { "printhost_apikey": "key-b" } })
        .to_string(),
    )
    .unwrap();
    let mut kept = Kept::open(Some(dir.path().to_owned()));
    kept.adopt(U1_04, U1);
    kept.adopt("Snapmaker U1 (0.6 nozzle)", U1);
    let held: Vec<_> = (kept.devices(U1).iter())
        .map(|device| kept.old_held(device).key.unwrap())
        .collect();
    assert_eq!(held, ["key-a", "key-b"]);
    // Alike, the second is the first, and its copy of the key is gone too.
    let dir = tempfile::tempdir().unwrap();
    older(dir.path());
    std::fs::write(
        dir.path().join(OLD_SECRETS),
        json!({ U1_04: { "printhost_apikey": "key-a" },
            "Snapmaker U1 (0.6 nozzle)": { "printhost_apikey": "key-a" } })
        .to_string(),
    )
    .unwrap();
    let mut kept = Kept::open(Some(dir.path().to_owned()));
    kept.adopt(U1_04, U1);
    kept.adopt("Snapmaker U1 (0.6 nozzle)", U1);
    assert_eq!(kept.devices(U1).len(), 1);
    let id = kept.devices(U1)[0].id.clone();
    kept.moved(&id).unwrap();
    assert!(!dir.path().join(OLD_SECRETS).exists());
}

#[test]
fn devices_of_a_model_are_added_changed_picked_and_removed() {
    let dir = tempfile::tempdir().unwrap();
    let mut kept = Kept::open(Some(dir.path().to_owned()));
    assert_eq!(kept.chosen(U1, "A"), None);
    let left = device(&kept, "Left bay", "10.0.0.9");
    kept.put(U1, left.clone()).unwrap();
    let right = device(&kept, "", "10.0.0.10:7125");
    assert_ne!(left.id, right.id);
    kept.put(U1, right.clone()).unwrap();
    // One address, once in a list, however it is typed.
    for same in ["10.0.0.9/", "HTTP://10.0.0.9".to_lowercase().as_str()] {
        let twice = device(&kept, "Again", same);
        assert!(kept.put(U1, twice).unwrap_err().contains("already"));
    }
    assert!(kept.put(U1, device(&kept, "None", " ")).is_err());
    // The same address is another model's own affair.
    let other = device(&kept, "Other", "10.0.0.9");
    kept.put("Voron 2.4", other).unwrap();

    // The first until one is used; every preset of the model then has it.
    assert_eq!(kept.chosen(U1, "A").unwrap().id, left.id);
    assert_eq!(kept.last_used(U1), None);
    kept.used(U1, "A", &right.id).unwrap();
    let mut kept = Kept::open(Some(dir.path().to_owned()));
    assert_eq!(kept.chosen(U1, "B").unwrap().id, right.id);
    assert_eq!(kept.chosen(U1, "B").unwrap().shown(), "10.0.0.10:7125");
    assert!(kept.last_used(U1).unwrap().last_used > 0);

    let renamed = Device {
        name: "Right bay".into(),
        ..right.clone()
    };
    kept.put(U1, renamed).unwrap();
    assert_eq!(names(&kept, U1), ["Left bay", "Right bay"]);
    assert!(kept.last_used(U1).unwrap().last_used > 0);
    let onto = Device {
        print_host: "10.0.0.9".into(),
        ..right.clone()
    };
    assert!(kept.put(U1, onto).is_err());

    kept.remove(&right.id).unwrap();
    assert_eq!(kept.last_used(U1), None);
    assert_eq!(kept.chosen(U1, "B").unwrap().id, left.id);
    assert_eq!(kept.find(&right.id), None);
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [FILE]);
}

#[test]
fn an_address_is_kept_without_its_user_and_password() {
    let split = |typed: &str| {
        let (address, login) = split_login(typed);
        assert_eq!(with_login(&address, login.as_deref()), typed.trim());
        (address, login)
    };
    assert_eq!(split("10.0.0.9"), ("10.0.0.9".into(), None));
    assert_eq!(
        split("https://anna:p@ss@octopi.local/x/"),
        ("https://octopi.local/x/".into(), Some("anna:p@ss".into()))
    );
    assert_eq!(
        split("anna:pw@octopi"),
        ("octopi".into(), Some("anna:pw".into()))
    );
    // An `@` after the host is the path's.
    assert_eq!(
        split("http://octopi/a@b"),
        ("http://octopi/a@b".into(), None)
    );
    assert_eq!(
        normal_address("HTTP".to_lowercase().as_str()),
        "http://http"
    );
    assert_eq!(
        normal_address("Octopi.local/"),
        normal_address("http://a:b@octopi.local")
    );
}

#[test]
fn an_unreadable_file_is_said_and_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    older(dir.path());
    std::fs::write(dir.path().join(FILE), "{ nope").unwrap();
    let mut kept = Kept::open(Some(dir.path().to_owned()));
    assert!(
        kept.problem
            .as_deref()
            .is_some_and(|said| said.contains(FILE))
    );
    // Not written over by what is taken over from the older build.
    assert_eq!(
        std::fs::read_to_string(dir.path().join(FILE)).unwrap(),
        "{ nope"
    );
    kept.put("P", device(&kept, "x", "h")).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("print_host_devices.unreadable.json")).unwrap(),
        "{ nope"
    );
    assert!(kept.problem.is_none());
    // An older build's file that cannot be read breaks nothing.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(OLD_FILE), "[1, 2]").unwrap();
    let kept = Kept::open(Some(dir.path().to_owned()));
    assert_eq!(kept.all().count(), 0);
    assert!(kept.problem.is_some());
}
