use edge_config::Value;

use super::*;

fn settings(of: &[(&str, &str)]) -> Settings {
    let mut settings = Settings::default();
    for (key, value) in of {
        settings.insert(*key, Value::One((*value).to_owned()));
    }
    settings
}

fn limits(of: &[(&str, &str)], accepted: &Accepted) -> HeadLimits {
    let settings = settings(of);
    let dev = Dev::read(&settings, accepted.developer).unwrap();
    HeadLimits::read(&settings, &dev, accepted).unwrap()
}

fn refused(limits: &HeadLimits) -> &str {
    limits.refusal.as_deref().unwrap_or_default()
}

const DEVELOPER: Accepted = Accepted {
    heads: BTreeSet::new(),
    any_head: false,
    developer: true,
};

/// The figures of the reference's own test (test_curved_tops.cpp, "head
/// limits come from the head model only").
#[test]
fn a_head_allows_what_the_reference_has_it_allow() {
    let of = |model: &str| limits(&[("printer_model", model)], &Accepted::default());
    let x1 = of("Bambu Lab X1 Carbon");
    let cc = of("Elegoo Centauri Carbon");
    for (limits, verified) in [(&x1, [1.8, 10.3, 0.44]), (&cc, [2.37, 20.0, 0.61])] {
        assert_eq!(limits.refusal, None);
        assert!((limits.rise - 2.0).abs() < 1e-9 && (limits.slope - 20.0).abs() < 1e-9);
        let of = [
            limits.verified_rise,
            limits.verified_angle,
            limits.verified_contact,
        ];
        assert_eq!(of, verified);
    }
    assert_eq!([15.0, 35.0].map(|asked| cc.angle(asked)), [15.0, 20.0]);
    for model in ["Bambu Lab X1E", "Snapmaker U1", "Bambu Lab H2D"] {
        let limits = of(model);
        assert!(
            limits.needs_accepting && refused(&limits).contains("is an estimate"),
            "{model}"
        );
        assert!(
            refused(&limits).contains("only on: Bambu Lab X1 Carbon and Elegoo Centauri Carbon.")
        );
    }
    for model in ["Elegoo Centauri Carbon 2", ""] {
        let limits = of(model);
        assert!(!limits.needs_accepting && limits.head.is_none(), "{model}");
        assert!(refused(&limits).starts_with("EdgeSlicer has no print head clearance data"));
    }
}

#[test]
fn an_unchecked_head_is_used_only_once_its_very_values_are_accepted() {
    let u1 = [
        ("printer_model", "Snapmaker U1"),
        ("printer_settings_id", "Mine"),
    ];
    let key = limits(&u1, &Accepted::default()).key;
    assert_eq!(
        key,
        "Mine|Snapmaker U1|snapmaker-u1|lowest 4.00|protrusion 0.00|angle 0.0|contact 0.00"
    );
    let accepted = Accepted {
        heads: BTreeSet::from([key]),
        ..Accepted::default()
    };
    let limits_of = limits(&u1, &accepted);
    assert_eq!((limits_of.refusal.as_ref(), limits_of.rise), (None, 3.5));
    assert!(
        limits_of
            .source
            .ends_with("not checked by a curved print (risk accepted)")
    );
    // Another preset, or another value of the head: asked again.
    for other in [
        ("printer_settings_id", "Other"),
        ("head_nozzle_protrusion", "3"),
    ] {
        let mut of = u1.to_vec();
        of.push(other);
        assert!(limits(&of, &accepted).needs_accepting, "{other:?}");
    }
    let any = Accepted {
        any_head: true,
        ..Accepted::default()
    };
    assert_eq!(limits(&u1, &any).refusal, None);
    // Of a printer nothing is known of there is nothing to accept.
    assert!(
        limits(&[("printer_model", "Some printer")], &any)
            .refusal
            .is_some()
    );
    // The setting of that name in a project accepts nothing.
    let mut of = u1.to_vec();
    of.push(("curved_tops_accept_unverified", "1"));
    assert!(limits(&of, &Accepted::default()).needs_accepting);
}

#[test]
fn the_users_own_protrusion_makes_a_head_with_a_careful_angle() {
    let any = Accepted {
        any_head: true,
        ..Accepted::default()
    };
    let own = |more: &[(&str, &str)]| {
        let mut of = vec![
            ("printer_model", "Some printer"),
            ("head_nozzle_protrusion", "3"),
        ];
        of.extend(more);
        limits(&of, &any)
    };
    let auto = own(&[]);
    assert_eq!((auto.rise, auto.slope), (2.5, 10.0));
    assert!((own(&[("head_max_surface_angle", "14")]).slope - 14.0).abs() < 1e-9);
    // Never past the ceiling.
    assert!((own(&[("head_max_surface_angle", "45")]).slope - 20.0).abs() < 1e-9);
    // A protrusion of no more than the margin leaves nothing.
    assert!(refused(&own(&[("head_nozzle_protrusion", "0.5")])).contains("leaves no room"));
    // A verified head with a value of the user's is verified no more.
    let x1 = [
        ("printer_model", "Bambu Lab X1 Carbon"),
        ("head_nozzle_protrusion", "3"),
    ];
    let x1 = limits(&x1, &Accepted::default());
    assert!(x1.needs_accepting && x1.verified_rise == 0.0);
}

#[test]
fn what_a_developer_moved_counts_only_in_developer_mode_and_within_its_range() {
    let of = [
        ("printer_model", "Snapmaker U1"),
        ("curved_tops_dev_angle_ceiling", "25"),
        ("curved_tops_dev_clearance_margin", "9"),
        ("curved_tops_dev_allow_unverified_head", "1"),
    ];
    let off = Dev::read(&settings(&of), false).unwrap();
    assert_eq!(
        (off.active, off.angle_ceiling, off.unverified_head),
        (false, 20.0, false)
    );
    assert!(off.in_force().is_none());
    assert_eq!(
        off.ignored().unwrap(),
        "The developer overrides in this project were ignored (Developer mode is off): angle \
         ceiling 25 deg; clearance margin 5 mm; allow unverified or missing head data."
    );
    assert!(limits(&of, &Accepted::default()).needs_accepting);
    let on = Dev::read(&settings(&of), true).unwrap();
    assert_eq!((on.angle_ceiling, on.clearance_margin), (25.0, 5.0));
    assert_eq!(
        on.mended,
        ["Developer override clearance margin 9 mm is outside 0 to 5; 5 mm is used."]
    );
    assert!(on.in_force().is_some() && on.ignored().is_none());
    // 4 mm less the 5 mm.
    assert!(refused(&limits(&of, &DEVELOPER)).contains("leaves no room"));
    // Nothing set is nothing to say, in either mode.
    let none = Dev::read(&settings(&[("curved_tops_dev_safe_lift", "1")]), true).unwrap();
    assert_eq!(
        (none.active, none.ignored(), none.in_force()),
        (false, None, None)
    );
}

#[test]
fn a_printer_nothing_is_known_of_needs_a_developers_own_figure() {
    let of = |more: &[(&str, &str)]| {
        let mut of = vec![
            ("printer_model", "Some printer"),
            ("curved_tops_dev_allow_unverified_head", "1"),
        ];
        of.extend(more);
        limits(&of, &DEVELOPER)
    };
    assert!(refused(&of(&[])).contains("needs the lowest head part"));
    let low = [("curved_tops_dev_head_lowest_part", "0.4")];
    assert!(refused(&of(&low)).contains("leaves no room"));
    let enough = of(&[("curved_tops_dev_head_lowest_part", "3")]);
    assert_eq!(
        (enough.refusal.as_ref(), enough.rise, enough.slope),
        (None, 2.5, 20.0)
    );
}

#[test]
fn the_nozzle_may_go_no_deeper_than_was_printed_cleanly() {
    let of = |model: &str, asked: &str, developer: bool| {
        let settings = settings(&[
            ("printer_model", model),
            ("curved_tops_nozzle_tolerance", asked),
            ("curved_tops_dev_nozzle_tolerance_unrecorded", "1"),
        ]);
        let dev = Dev::read(&settings, developer).unwrap();
        let any = Accepted {
            any_head: true,
            developer,
            ..Accepted::default()
        };
        let head = HeadLimits::read(&settings, &dev, &any).unwrap();
        NozzleTolerance::read(&settings, &head, &dev).unwrap()
    };
    let used = |of: &NozzleTolerance| (of.used, of.note.is_some());
    assert_eq!(used(&of("Bambu Lab X1 Carbon", "0.4", false)), (0.4, false));
    let capped = of("Bambu Lab X1 Carbon", "0.6", false);
    assert_eq!(used(&capped), (0.44, true));
    assert!(capped.note.unwrap().contains("capped at 0.44 mm"));
    // No print of it recorded: none.
    assert_eq!(used(&of("Snapmaker U1", "0.4", false)), (0.0, true));
    assert_eq!(used(&of("Snapmaker U1", "0", false)), (0.0, false));
    assert_eq!(used(&of("Snapmaker U1", "0.4", true)), (0.4, true));
}

#[test]
fn the_head_reaches_as_far_as_its_lower_parts() {
    let head = Head::of(
        "Bambu Lab X1 Carbon",
        OwnValues::read(&Settings::default()).unwrap(),
    );
    let head = head.unwrap();
    // The nozzle alone, the sock's corner, and the front's.
    assert!((reach(&head, 0.0) - 0.3).abs() < 1e-9);
    assert!((reach(&head, 1.0) - 1.18).abs() < 1e-9);
    assert!((reach(&head, 2.6) - 12f64.hypot(12.0)).abs() < 1e-9);
    assert!((reach(&head, 5.1) - 35f64.hypot(40.0)).abs() < 1e-9);
    let u1 = Head::of(
        "Snapmaker U1",
        OwnValues::read(&Settings::default()).unwrap(),
    )
    .unwrap();
    assert!(reach(&u1, 26.1).is_infinite());
}
