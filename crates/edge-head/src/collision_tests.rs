use super::*;

/// 0.5 mm wide at the tip and 45 degrees up from there to 2 mm, and a
/// block 10 mm wide 3 mm up.
fn head() -> Head {
    Head::read(
        r#"{ "schema": "edgeslicer.head_clearance.v1", "id": "t", "printer_models": ["T"],
             "nozzle": { "profile": [[0, 0.5], [2, 2.5]] },
             "boxes": [{ "name": "block", "min": [-5, -5, 3], "max": [5, 5, 9] }] }"#,
    )
    .unwrap()
}

fn go(kind: Kind, x: f64, y: f64, z: f64, layer: u32) -> Move {
    Move {
        kind,
        to: [x, y, z],
        width: 0.4,
        layer,
    }
}

/// Lines along x, 0.4 mm apart, from `y` on: `lines` of them, `long`.
fn sheet(moves: &mut Vec<Move>, x: f64, y: f64, long: f64, lines: usize, z: f64, layer: u32) {
    for line in 0..lines {
        let y = y + 0.4 * line as f64;
        moves.push(go(Kind::Travel, x, y, z, layer));
        moves.push(go(Kind::Extrude, x + long, y, z, layer));
    }
}

fn found(moves: &[Move], curved: Option<Curved>) -> Report {
    let allowed = Allowed {
        curved,
        ..Allowed::default()
    };
    check(moves, &head(), &allowed, &|| false).unwrap()
}

#[test]
fn level_layers_are_met_by_nothing() {
    let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 0.2, 0)];
    for layer in 0..5 {
        sheet(
            &mut moves,
            0.0,
            0.0,
            10.0,
            20,
            0.2 * f64::from(layer + 1),
            layer,
        );
    }
    let report = found(&moves, None);
    assert_eq!((report.hits, report.deepest), (0, 0.0));
    assert!(report.moves > 150 && report.nearest.is_none());
    // Nothing laid, nothing to check; and one stopped says nothing.
    assert_eq!(
        check(&moves[..1], &head(), &Allowed::default(), &|| false),
        None
    );
    assert_eq!(
        check(&moves.repeat(30), &head(), &Allowed::default(), &|| true),
        None
    );
}

#[test]
fn a_way_over_a_ridge_is_met_by_the_nozzle_as_deep_as_the_ridge_is_high() {
    let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 0.2, 0)];
    sheet(&mut moves, 0.0, 0.0, 10.0, 10, 0.2, 0);
    // A line across, 0.35 mm higher.
    moves.push(go(Kind::Travel, 5.0, 0.0, 0.55, 1));
    moves.push(go(Kind::Extrude, 5.0, 3.6, 0.55, 1));
    moves.push(go(Kind::Travel, 0.0, 1.8, 2.0, 1));
    let clear = moves.len();
    moves.push(go(Kind::Travel, 0.0, 1.8, 0.2, 1));
    moves.push(go(Kind::Travel, 10.0, 1.8, 0.2, 1));
    let report = found(&moves[..clear], None);
    assert_eq!(report.hits, 0);
    let report = found(&moves, None);
    assert_eq!((report.hits, report.first.len()), (1, 1));
    let hit = &report.first[0];
    assert!((hit.depth - 0.35).abs() < 1e-6 && !hit.extrudes && &*hit.part == "nozzle");
    assert!((hit.at[0] - 5.0).abs() < 1.0 && hit.layer == 1);
    // Both the flat of the tip and the side of the nozzle go through it.
    assert_eq!((report.parts[0].moves, report.parts[1].moves), (1, 1));
    assert!(report.parts[1].deepest < 0.35);
}

#[test]
fn a_tower_beside_reaches_the_block_and_the_gap_over_a_lower_one_is_told() {
    let tower = |high: f64| {
        let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 0.2, 0)];
        for layer in 0..(high / 0.2).round() as u32 {
            sheet(
                &mut moves,
                0.0,
                0.0,
                1.0,
                3,
                0.2 * f64::from(layer + 1),
                layer,
            );
        }
        moves.push(go(Kind::Travel, 0.5, 0.4, 20.0, 99));
        moves.push(go(Kind::Travel, 4.8, 0.4, 20.0, 99));
        moves.push(go(Kind::Travel, 4.8, 0.4, 0.4, 99));
        moves
    };
    let curved = Some(Curved {
        from_layer: 99,
        slope: 10.0,
        nozzle_contact: 0.4,
    });
    let report = found(&tower(4.0), curved);
    assert_eq!((report.hits, &*report.first[0].part), (1, "block"));
    // It stands 4 mm high and the block came down to 3.4 mm.
    assert!((report.deepest - 0.6).abs() < 1e-5);
    assert!((report.nearest.unwrap().gap + 0.6).abs() < 1e-5);
    let report = found(&tower(3.0), curved);
    assert_eq!(report.hits, 0);
    let nearest = report.nearest.unwrap();
    assert!((nearest.gap - 0.4).abs() < 1e-5 && &*nearest.part == "block");
}

#[test]
fn ironing_is_left_to_the_block() {
    let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 0.5, 0)];
    sheet(&mut moves, 0.0, 0.0, 10.0, 5, 0.5, 0);
    moves.push(go(Kind::Travel, 0.0, 0.8, 0.5, 0));
    let last = moves.len();
    moves.push(go(Kind::Iron, 10.0, 0.8, 0.2, 0));
    assert_eq!(found(&moves, None).hits, 0);
    moves[last].kind = Kind::Extrude;
    assert_eq!(found(&moves, None).hits, 1);
}

#[test]
fn the_followed_surface_beside_a_line_is_only_allowed_under_the_tip_of_one_laying() {
    // Six lines side by side down a slope of 20 degrees, by a nozzle whose
    // side clears that.
    let mut head = head();
    head.nozzle = vec![(0.0, 0.5), (2.0, 1.0)];
    let down = 0.4 * 20f64.to_radians().tan();
    let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 2.0, 0)];
    for line in 0..6 {
        let (y, z) = (0.4 * f64::from(line), 2.0 - down * f64::from(line));
        moves.push(go(Kind::Travel, 0.0, y, 4.0, 1));
        moves.push(go(Kind::Travel, 0.0, y, z, 1));
        moves.push(Move {
            width: 0.5,
            ..go(Kind::Extrude, 10.0, y, z, 1)
        });
        moves.push(go(Kind::Travel, 10.0, y, 4.0, 1));
    }
    let hits = |from_layer: u32, slope: f64| {
        let curved = Curved {
            from_layer,
            slope,
            nozzle_contact: 0.0,
        };
        let allowed = Allowed {
            curved: Some(curved),
            ..Allowed::default()
        };
        let report = check(&moves, &head, &allowed, &|| false).unwrap();
        let laying = report.first.iter().filter(|hit| hit.extrudes).count();
        (laying, report.hits - laying)
    };
    // Each line but the first meets the one before, and so does the way
    // down to it, which nothing is allowed.
    assert_eq!(hits(1, 0.0), (5, 5));
    assert_eq!(hits(1, 20.0), (0, 5));
    // The surface that is followed is less steep than what lies there.
    assert_eq!(hits(1, 5.0), (5, 5));
    // The layers under the curved ones are allowed nothing.
    assert_eq!(hits(2, 20.0), (5, 5));
}

#[test]
fn what_the_nozzle_may_touch_is_no_hit_but_told_and_only_for_it() {
    // A flat 0.3 mm higher than the line laid beside and over its edge.
    let beside = |kind: Kind, high: f64| {
        let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 0.2, 0)];
        sheet(&mut moves, 0.0, 0.0, 10.0, 10, 0.2, 0);
        sheet(&mut moves, 0.0, 0.0, 10.0, 4, 0.2 + high, 0);
        moves.push(go(Kind::Travel, 0.0, 1.6, 3.0, 1));
        moves.push(go(Kind::Travel, 0.0, 1.6, 0.2, 1));
        moves.push(go(kind, 10.0, 1.6, 0.2, 1));
        moves
    };
    let allows = |nozzle_contact: f64| {
        Some(Curved {
            from_layer: 1,
            slope: 0.0,
            nozzle_contact,
        })
    };
    // The way down onto the line, and the line.
    assert_eq!(found(&beside(Kind::Extrude, 0.3), allows(0.0)).hits, 2);
    let report = found(&beside(Kind::Extrude, 0.3), allows(0.305));
    assert_eq!((report.hits, report.tolerated), (0, 2));
    assert!((report.tolerated_deepest - 0.3).abs() < 1e-6);
    assert_eq!(found(&beside(Kind::Wipe, 0.3), allows(0.305)).hits, 0);
    // A way over it is never allowed.
    assert_eq!(found(&beside(Kind::Travel, 0.3), allows(0.305)).hits, 1);
    // Just deeper than allowed.
    assert_eq!(found(&beside(Kind::Extrude, 0.32), allows(0.305)).hits, 2);
}

#[test]
fn a_wall_higher_than_allowed_is_not_ploughed_however_shallow_the_nozzles_side_is_in_it() {
    // 1.2 mm high, 1.4 mm off: the nozzle's side is 0.9 mm up there.
    let mut moves = vec![go(Kind::Travel, 0.0, 0.0, 1.4, 0)];
    moves.push(go(Kind::Extrude, 10.0, 0.0, 1.4, 0));
    moves.push(go(Kind::Travel, 0.0, 1.55, 5.0, 1));
    moves.push(go(Kind::Travel, 0.0, 1.55, 0.2, 1));
    moves.push(go(Kind::Extrude, 10.0, 1.55, 0.2, 1));
    let curved = Curved {
        from_layer: 1,
        slope: 0.0,
        nozzle_contact: 0.6,
    };
    let report = found(&moves, Some(curved));
    assert!(report.deepest < 0.6 && report.parts[1].moves > 0);
    assert_eq!((report.tolerated, report.hits), (0, 2));
}
