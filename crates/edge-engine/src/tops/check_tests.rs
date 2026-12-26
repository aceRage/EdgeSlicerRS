use super::*;

fn read(text: &str) -> Vec<Move> {
    moves(text.as_bytes())
}

#[test]
fn a_file_is_followed_from_its_first_layer_on() {
    let text = "G90\nM83\nG1 X1 Y1 Z5 E3\n;LAYER_CHANGE\n;TYPE:Top surface\n;WIDTH:0.42\n\
                G1 Z0.2\nG1 X5 Y1 E.5\nG1 X4 Y1 E-.1\n;WIPE_START\nG1 X3 Y1\n;WIPE_END\n\
                ;LAYER_CHANGE\n;TYPE:Ironing\nG1 X9 Y1 Z.4 E.01\nG1 X9 E-1\n";
    let kinds: Vec<(Kind, [f64; 3], u32)> = read(text)
        .iter()
        .map(|step| (step.kind, step.to, step.layer))
        .collect();
    assert_eq!(
        kinds,
        [
            (Kind::Travel, [1.0, 1.0, 5.0], 0),
            (Kind::Travel, [1.0, 1.0, 0.2], 0),
            (Kind::Extrude, [5.0, 1.0, 0.2], 0),
            (Kind::Wipe, [4.0, 1.0, 0.2], 0),
            (Kind::Wipe, [3.0, 1.0, 0.2], 0),
            (Kind::Iron, [9.0, 1.0, 0.4], 1),
        ]
    );
    assert_eq!(read(text)[2].width, 0.42);
}

/// The Bambu words for the same, places counted from the last one, and
/// filament counted up.
#[test]
fn every_way_of_writing_a_move_is_read() {
    let text = "M82\nG92 E10\n; CHANGE_LAYER\n; FEATURE: Outer wall\n; LINE_WIDTH: 0.5\n\
                G1 X2 Y0 E12\nG92 E0\nG1 X4 Y0 E1\nG91\nG1 X1 Z3\nG90\nG1 X0 Y0\n";
    let moves = read(text);
    let kinds: Vec<Kind> = moves.iter().skip(1).map(|step| step.kind).collect();
    assert_eq!(
        kinds,
        [Kind::Extrude, Kind::Extrude, Kind::Travel, Kind::Travel]
    );
    assert_eq!(moves[3].to, [5.0, 0.0, 3.0]);
    assert_eq!(moves[1].width, 0.5);
}

/// An arc goes round its middle, whichever way it is given, and never
/// further from it than a hair: the head is checked where it goes.
#[test]
fn an_arc_is_followed_round() {
    for (line, middle, way) in [
        ("G3 X-5 Y0 I-5 J0 E1", [0.0, 0.0], 1.0),
        ("G2 X-5 Y0 I-5 J0 E1", [0.0, 0.0], -1.0),
        ("G3 X0 Y5 R5 E1", [0.0, 0.0], 1.0),
        ("G2 X0 Y5 R5 E1", [5.0, 5.0], -1.0),
    ] {
        let moves = read(&format!("M83\nG1 X5 Y0 Z1\n;LAYER_CHANGE\n{line}\n"));
        assert!(moves.len() > 30, "{line}: {}", moves.len());
        for step in &moves {
            let off = (step.to[0] - middle[0]).hypot(step.to[1] - middle[1]);
            assert!((off - 5.0).abs() < 1e-6, "{line}: {:?}", step.to);
        }
        let turn = |a: [f64; 3], b: [f64; 3]| {
            (a[0] - middle[0]) * (b[1] - middle[1]) - (a[1] - middle[1]) * (b[0] - middle[0])
        };
        for pair in moves.windows(2) {
            assert!(turn(pair[0].to, pair[1].to) * way > 0.0, "{line}");
        }
    }
    let whole = read("G1 X5 Y0 Z1\n;LAYER_CHANGE\nG2 X5 Y0 I-5 J0 E1\n");
    assert!(whole.len() > 150, "{}", whole.len());
}

/// `FILE=… MODEL=… SLOPE=… cargo test -p edge-engine --lib a_file_by_hand -- --ignored --nocapture`
#[test]
#[ignore = "for looking at a file by hand"]
fn a_file_by_hand() {
    let text = std::fs::read(std::env::var("FILE").unwrap()).unwrap();
    let own = OwnValues::read(&edge_config::Settings::from_json("{}").unwrap()).unwrap();
    let head = Head::of(&std::env::var("MODEL").unwrap(), own).unwrap();
    let moves = moves(&text);
    let last = moves
        .iter()
        .filter(|m| m.kind == Kind::Extrude)
        .map(|m| m.layer)
        .max()
        .unwrap();
    let slope = std::env::var("SLOPE").unwrap().parse().unwrap();
    for nozzle_contact in [0.405, 0.0] {
        let allowed = Allowed {
            curved: Some(Curved {
                from_layer: last,
                slope,
                nozzle_contact,
            }),
            ..Allowed::default()
        };
        let report = meets(&moves, &head, &allowed, &|| false).unwrap();
        println!(
            "{} moves, {} hits {:.3}, {} tolerated {:.3}",
            report.moves, report.hits, report.deepest, report.tolerated, report.tolerated_deepest
        );
        for part in report.parts.iter().filter(|part| part.moves > 0) {
            println!("  {} {} {:.3}", part.part, part.moves, part.deepest);
        }
        for hit in report.first.iter().take(12) {
            println!("  {hit:?}");
        }
    }
}
