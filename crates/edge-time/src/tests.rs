use super::*;

fn klipper(acceleration: f64, top_speed: f64) -> Limits {
    Limits {
        flavor: Flavor::Klipper,
        max_speed: [top_speed, top_speed, 20.0, 60.0],
        max_acceleration: [20_000.0, 20_000.0, 500.0, 5_000.0],
        max_extruding: acceleration,
        max_retracting: 5_000.0,
        max_travel: acceleration,
        jerk: [5.0, 5.0, 3.0, 2.5],
        ..Limits::default()
    }
}

fn close(found: f64, expected: f64) -> bool {
    (found - expected).abs() < 1e-6
}

#[test]
fn a_long_move_speeds_up_cruises_and_slows_down() {
    // 100 mm at 100 mm/s with 1000 mm/s²: 5 mm and 0.1 s to speed up, the
    // same to stop, 90 mm at speed between.
    let limits = klipper(1000.0, 500.0);
    for model in [Model::Reference, Model::Klipper] {
        let estimate = estimate("G1 X100 F6000\n", &limits, model);
        assert!(
            close(estimate.seconds, 1.1),
            "{model:?}: {}",
            estimate.seconds
        );
        assert_eq!(estimate.by_line.len(), 1);
    }
    // At the speed alone it would be a second.
}

#[test]
fn a_move_that_climbs_as_it_extrudes_is_timed_along_its_slope() {
    // The way up a scarf seam: the nozzle rises as it lays. 100 mm
    // along and 0.2 mm up is a move 0.2 µm longer than the same laid
    // flat, at the same speed; and so is the way down, which says its
    // height and stays at it.
    let limits = klipper(1000.0, 500.0);
    for model in [Model::Reference, Model::Klipper] {
        let seconds = |gcode: &str| estimate(gcode, &limits, model).seconds;
        let flat = seconds("G1 X100 E5 F6000\n");
        let up = seconds("G1 X100 Z0.2 E5 F6000\n");
        assert!(close(flat, 1.1), "{model:?}: {flat}");
        assert!(up > flat && up - flat < 1e-5, "{model:?}: {up}");
        let down = seconds("G1 Z0.2 F600\nG92 X0\nG1 X100 Z0.2 E5 F6000\n");
        let lift = seconds("G1 Z0.2 F600\n");
        assert!(
            (down - lift - flat).abs() < 0.02,
            "{model:?}: {down} {lift}"
        );
        // A steep climb is held to what the Z axis can do: at 20 mm/s,
        // 10 mm up takes half a second and more, however fast it is
        // asked to go along.
        let steep = seconds("G1 X10 Z10 E1 F6000\n");
        assert!(steep > 0.5 && steep < 1.0, "{model:?}: {steep}");
        assert!(steep > 2.0 * seconds("G1 X10 E1 F6000\n"));
    }
}

#[test]
fn klipper_holds_a_short_moves_peak_to_the_cruise_ratio() {
    // 10 mm, too short to reach 200 mm/s at 1000 mm/s². Flat out it would
    // peak at 100 mm/s in the middle: 0.2 s. With half the move to be
    // spent cruising, Klipper peaks at 70.7 mm/s: 2.5 mm up, 5 mm along,
    // 2.5 mm down.
    let limits = klipper(1000.0, 500.0);
    let ratio = |ratio: &str| {
        let gcode =
            format!("SET_VELOCITY_LIMIT ACCEL=1000 MINIMUM_CRUISE_RATIO={ratio}\nG1 X10 F12000\n");
        estimate(&gcode, &limits, Model::Klipper).seconds
    };
    assert!(close(ratio("0"), 0.2), "{}", ratio("0"));
    let peak = 5000f64.sqrt();
    let expected = 2.0 * 2.5 / (peak / 2.0) + 5.0 / peak;
    assert!(
        close(ratio("0.5"), expected),
        "{} against {expected}",
        ratio("0.5")
    );
    // A half is also what a printer has when the file says nothing.
    assert!(close(
        estimate("M204 S1000\nG1 X10 F12000\n", &limits, Model::Klipper).seconds,
        expected
    ));
    // The older way of saying it comes to the same.
    let legacy = "SET_VELOCITY_LIMIT ACCEL=1000 ACCEL_TO_DECEL=500\nG1 X10 F12000\n";
    assert!(close(
        estimate(legacy, &limits, Model::Klipper).seconds,
        expected
    ));
    // The reference's estimator does not know of it.
    let reference = estimate(
        "SET_VELOCITY_LIMIT ACCEL=1000 MINIMUM_CRUISE_RATIO=0.5\nG1 X10 F12000\n",
        &limits,
        Model::Reference,
    );
    assert!(close(reference.seconds, 0.2), "{}", reference.seconds);
}

#[test]
fn a_square_corner_is_taken_at_the_square_corner_velocity() {
    // Two long moves at right angles: both planners pass the corner at
    // 5 mm/s, so the time is that of a move from rest to 5 mm/s and one
    // from 5 mm/s to rest.
    let limits = klipper(1000.0, 500.0);
    let gcode = "SET_VELOCITY_LIMIT ACCEL=1000 MINIMUM_CRUISE_RATIO=0\nG1 X100 F6000\nG1 Y100\n";
    // One leg: up to 100 mm/s (0.1 s, 5 mm), down to 5 mm/s (0.095 s,
    // 4.9875 mm), the rest at speed.
    let leg = 0.1 + 0.095 + (100.0 - 5.0 - 4.9875) / 100.0;
    for model in [Model::Reference, Model::Klipper] {
        let estimate = estimate(gcode, &limits, model);
        assert!(
            close(estimate.seconds, 2.0 * leg),
            "{model:?}: {}",
            estimate.seconds
        );
        assert!(close(estimate.by_line[1], leg) && close(estimate.by_line[2], leg));
    }
}

#[test]
fn waits_and_tool_changes_are_counted_where_they_are_written() {
    let limits = Limits {
        tool_change_time: 5.0,
        ..klipper(1000.0, 500.0)
    };
    let gcode = "G1 X100 F6000\nG4 P1500\nG1 X0\nT0\nT1\nG1 X100\n";
    for model in [Model::Reference, Model::Klipper] {
        let estimate = estimate(gcode, &limits, model);
        // Each move stops for what follows it. The first tool is in
        // hand already; the second takes its time.
        assert!(
            close(estimate.seconds, 3.0 * 1.1 + 1.5 + 5.0),
            "{model:?}: {}",
            estimate.seconds
        );
        assert!(close(estimate.by_line[1], 1.5));
        assert_eq!(estimate.by_line[3], 0.0);
        assert!(close(estimate.by_line[4], 5.0));
        let elapsed = estimate.elapsed();
        assert!(close(elapsed[5], estimate.seconds) && close(elapsed[0], 1.1));
    }
}

#[test]
fn relative_moves_arcs_and_comments_are_read() {
    let limits = klipper(1000.0, 500.0);
    // The same 100 mm, said as two relative moves that run on.
    let relative = "G91 ; relative\nG1 X50 F6000 ; half\nG1 X50\n; nothing\n";
    for model in [Model::Reference, Model::Klipper] {
        let estimate = estimate(relative, &limits, model);
        assert!(
            close(estimate.seconds, 1.1),
            "{model:?}: {}",
            estimate.seconds
        );
        assert_eq!(estimate.by_line.len(), 4);
    }
    // A quarter circle of 10 mm radius is 15.7 mm of path: more than the
    // 14.1 mm straight across, in more time.
    let arc = estimate(
        "G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0\n",
        &limits,
        Model::Klipper,
    );
    let straight = estimate("G1 X10 Y0 F600\nG1 X0 Y10\n", &limits, Model::Klipper);
    assert!(arc.seconds > straight.seconds);
    assert!(
        (arc.by_line[1] - std::f64::consts::FRAC_PI_2).abs() < 0.05,
        "{}",
        arc.by_line[1]
    );
}

#[test]
fn a_file_with_nothing_to_time_takes_no_time() {
    let estimate = estimate(
        "; only a comment\nM104 S200\n",
        &Limits::default(),
        Model::Reference,
    );
    assert_eq!(estimate.seconds, 0.0);
    assert_eq!(estimate.by_line, [0.0, 0.0]);
    assert_eq!(
        super::estimate("", &Limits::default(), Model::Klipper).seconds,
        0.0
    );
}

#[test]
fn limits_are_read_from_a_printer_profile() {
    let settings = edge_config::Settings::from_json(
        r#"{"gcode_flavor": "klipper", "machine_max_speed_x": ["500", "200"],
            "machine_max_acceleration_extruding": ["20000", "20000"],
            "machine_max_acceleration_z": ["500", "200"], "machine_max_jerk_x": ["9", "9"],
            "machine_tool_change_time": "5"}"#,
    )
    .unwrap();
    let limits = Limits::from_settings(&settings).unwrap();
    assert_eq!(limits.flavor, Flavor::Klipper);
    assert_eq!(limits.own_model(), Model::Klipper);
    assert_eq!(
        (limits.max_speed[0], limits.max_extruding),
        (500.0, 20_000.0)
    );
    assert_eq!((limits.max_acceleration[2], limits.jerk[0]), (500.0, 9.0));
    assert_eq!(limits.tool_change_time, 5.0);
    assert_eq!(
        Limits::from_settings(&edge_config::Settings::default())
            .unwrap()
            .own_model(),
        Model::Reference
    );
}

#[test]
fn ironing_is_timed_as_the_moves_it_is() {
    // Ironing is written as ordinary extruding moves under a name of
    // its own, slow and with next to nothing fed: 100 mm at 30 mm/s
    // with 1000 mm/s² is 0.45 mm and 0.03 s to speed up, the same to
    // stop, and 99.1 mm at speed between.
    let limits = klipper(1000.0, 500.0);
    let ironing = ";TYPE:Ironing\n;WIDTH:0.402\nG1 X100 E0.12 F1800\n";
    let expected = 0.06 + 99.1 / 30.0;
    for model in [Model::Reference, Model::Klipper] {
        let found = estimate(ironing, &limits, model).seconds;
        assert!(close(found, expected), "{model:?}: {found}");
        // The name changes nothing: the same move under another takes
        // as long.
        let top = ironing.replace("Ironing", "Top surface");
        assert!(close(estimate(&top, &limits, model).seconds, found));
    }
    // A sweep of short lines and the turns between them is the sum of
    // its moves, each begun and ended at the speed the corner allows.
    let sweep = ";TYPE:Ironing\nG1 X10 E0.01 F1800\nG1 Y0.15 E0.0002\nG1 X0 E0.01\n";
    for model in [Model::Reference, Model::Klipper] {
        let found = estimate(sweep, &limits, model);
        assert_eq!(found.by_line.len(), 4);
        assert!(found.seconds > 20.15 / 30.0 && found.seconds < 20.15 / 30.0 + 0.2);
    }
}

/// A planner that only keeps what it is told to do: each move as the
/// line it came from, how far it goes (x, y, z, e) and how fast.
#[derive(Default)]
struct Told {
    moves: Vec<(usize, [f64; 4], f64)>,
}

impl Planner for &mut Told {
    fn go(&mut self, line: usize, delta: [f64; 4], feed: f64) {
        self.moves.push((line, delta, feed));
    }
    fn rest(&mut self, _line: usize, _extra: f64) {}
    fn set(&mut self, _what: reader::Set) {}
    fn finish(self, lines: usize) -> Vec<f64> {
        vec![0.0; lines]
    }
}

/// The moves a file is read as, for a firmware and a planner.
fn told(gcode: &str, flavor: Flavor, model: Model) -> Vec<(usize, [f64; 4], f64)> {
    let limits = Limits {
        flavor,
        ..Limits::default()
    };
    let mut told = Told::default();
    reader::read(gcode, &limits, model, &mut told);
    told.moves
}

/// Where a run of moves ends up, and how far it went across the bed.
fn summed(moves: &[(usize, [f64; 4], f64)]) -> ([f64; 4], f64) {
    let mut at = [0.0; 4];
    let mut length = 0.0;
    for (_, delta, _) in moves {
        for axis in 0..4 {
            at[axis] += delta[axis];
        }
        length += delta[0].hypot(delta[1]);
    }
    (at, length)
}

#[test]
fn the_reference_cuts_an_arc_as_the_files_firmware_would() {
    // A quarter circle of 10 mm radius, counter-clockwise from (10, 0)
    // to (0, 10), feeding 1 mm of filament at 10 mm/s.
    let quarter = "G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0 E1\n";
    let arc = 10.0 * std::f64::consts::FRAC_PI_2;
    // Chords within 0.0125 mm of the arc: each spans twice the angle
    // whose cosine is 1 - 0.0125/10, a tenth of a radian, so 16 of them.
    for flavor in [Flavor::Klipper, Flavor::Other] {
        let moves = told(quarter, flavor, Model::Reference);
        let cut = &moves[1..];
        assert_eq!(cut.len(), 16, "{flavor:?}");
        assert!(
            cut.iter()
                .all(|(line, _, feed)| *line == 1 && *feed == 10.0)
        );
        let (end, length) = summed(cut);
        assert!(close(end[0], -10.0) && close(end[1], 10.0) && close(end[3], 1.0));
        assert!(length < arc && arc - length < 0.01, "{length}");
        // Every chord is as long as the next, and feeds as much.
        for (_, delta, _) in cut {
            assert!((delta[0].hypot(delta[1]) - length / 16.0).abs() < 1e-3);
            assert!((delta[3] - 1.0 / 16.0).abs() < 1e-9);
        }
    }
    // Marlin 2 cuts by length: no chord further than 0.02 mm from the
    // arc, 50 moves a second at least, so 0.2 mm each at this speed.
    let moves = told(quarter, Flavor::Marlin2, Model::Reference);
    let cut = &moves[1..];
    assert_eq!(cut.len(), 79);
    let (end, length) = summed(cut);
    assert!(close(end[0], -10.0) && close(end[1], 10.0));
    assert!((end[3] - 1.0).abs() < 1e-6);
    assert!(length < arc && arc - length < 0.001, "{length}");
    // Faster, the moves are longer: 1.265 mm, the most that stays
    // within 0.02 mm of the arc.
    let fast = told(
        "G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0 F12000\n",
        Flavor::Marlin2,
        Model::Reference,
    );
    assert_eq!(fast.len() - 1, 13);
    assert!(fast[1..].iter().all(|(_, _, feed)| *feed == 200.0));

    // Clockwise the long way round between the same two points.
    let moves = told(
        "G1 X10 Y0 F600\nG2 X0 Y10 I-10 J0\n",
        Flavor::Klipper,
        Model::Reference,
    );
    let (end, length) = summed(&moves[1..]);
    assert!(close(end[0], -10.0) && close(end[1], 10.0));
    assert!((length - 3.0 * arc).abs() < 0.05, "{length}");
}

#[test]
fn a_spiral_lift_is_read_as_one_rising_turn() {
    // As both slicers write it: no X or Y, so it ends where it starts,
    // 0.6 mm up, round a centre 1.217 mm away.
    let lift = "G1 X50 Y50 Z0.2 F6000\nG17\nG3 Z0.8 I-0.089 J1.214 P1 F15343\n";
    let radius = 0.089f64.hypot(1.214);
    let around = std::f64::consts::TAU * radius;
    for (model, flavor) in [
        (Model::Reference, Flavor::Klipper),
        (Model::Reference, Flavor::Marlin2),
        (Model::Klipper, Flavor::Klipper),
    ] {
        let moves = told(lift, flavor, model);
        let cut = &moves[1..];
        assert!(cut.len() > 5, "{model:?}: {} moves", cut.len());
        let (end, length) = summed(cut);
        assert!(end[0].abs() < 1e-5 && end[1].abs() < 1e-5, "{model:?}");
        assert!((end[2] - 0.6).abs() < 1e-6, "{model:?}: {end:?}");
        assert!(
            length < around && around - length < 0.3,
            "{model:?}: {length}"
        );
        // It climbs evenly on the way.
        let rise = 0.6 / cut.len() as f64;
        assert!(
            cut.iter()
                .all(|(_, delta, _)| (delta[2] - rise).abs() < 1e-6)
        );
    }
    // Klipper cuts it into moves a millimetre long, as near as a whole
    // number of them comes: seven for 7.67 mm.
    assert_eq!(told(lift, Flavor::Klipper, Model::Klipper).len() - 1, 7);
}

#[test]
fn klipper_cuts_an_arc_into_millimetre_moves() {
    let quarter = "G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0 E1\n";
    let moves = told(quarter, Flavor::Klipper, Model::Klipper);
    // 15.7 mm of arc: 15 moves.
    let cut = &moves[1..];
    assert_eq!(cut.len(), 15);
    let (end, length) = summed(cut);
    assert!(close(end[0], -10.0) && close(end[1], 10.0) && close(end[3], 1.0));
    let arc = 10.0 * std::f64::consts::FRAC_PI_2;
    assert!(length < arc && arc - length < 0.01, "{length}");
    // An arc shorter than a millimetre is one straight move.
    let short = told(
        "G1 X10 Y0 F600\nG3 X9.95 Y0.998 I-10 J0\n",
        Flavor::Klipper,
        Model::Klipper,
    );
    assert_eq!(short.len() - 1, 1);
    // A speed factor applies to an arc as to any move.
    let slowed = told(
        "M220 S50\nG1 X10 Y0 F600\nG3 X0 Y10 I-10 J0\n",
        Flavor::Klipper,
        Model::Klipper,
    );
    assert!(slowed.iter().all(|(_, _, feed)| *feed == 5.0));
}

#[test]
fn an_arc_with_no_centre_is_not_run() {
    // Neither planner moves for an arc that does not say where its
    // centre is, nor takes its feed rate; the next move goes from where
    // the nozzle still is, at the speed set before.
    let gcode = "G1 X10 Y0 F600\nG3 X0 Y10 F6000\nG1 X20 Y0\n";
    for model in [Model::Reference, Model::Klipper] {
        let moves = told(gcode, Flavor::Klipper, model);
        assert_eq!(moves.len(), 2, "{model:?}");
        assert_eq!(moves[1], (2, [10.0, 0.0, 0.0, 0.0], 10.0));
    }
    // Given as a radius, the reference runs it; Klipper refuses.
    let by_radius = "G1 X10 Y0 F600\nG3 X0 Y10 R10\n";
    let moves = told(by_radius, Flavor::Klipper, Model::Reference);
    let (end, length) = summed(&moves[1..]);
    assert!((end[0] + 10.0).abs() < 1e-5 && (end[1] - 10.0).abs() < 1e-5);
    assert!((length - 10.0 * std::f64::consts::FRAC_PI_2).abs() < 0.01);
    assert_eq!(told(by_radius, Flavor::Klipper, Model::Klipper).len(), 1);
    // A negative radius is the long way round.
    let long = told(
        "G1 X10 Y0 F600\nG3 X0 Y10 R-10\n",
        Flavor::Klipper,
        Model::Reference,
    );
    let (_, length) = summed(&long[1..]);
    assert!((length - 30.0 * std::f64::consts::FRAC_PI_2).abs() < 0.05);
    // Klipper has no arcs while moves are relative; the reference does.
    let relative = "G1 X10 Y0 F600\nG91\nG3 X-10 Y10 I-10 J0\n";
    assert_eq!(told(relative, Flavor::Klipper, Model::Klipper).len(), 1);
    assert_eq!(told(relative, Flavor::Klipper, Model::Reference).len(), 17);
    // An arc of under a micron is nothing to the reference.
    let speck = "G1 X10 Y0 F600\nG3 X10.0002 Y0.0002 I0.0001 J0.0001\n";
    assert_eq!(told(speck, Flavor::Klipper, Model::Reference).len(), 1);
}

#[test]
fn an_arc_takes_the_time_of_its_length() {
    // A quarter circle of 10 mm radius at 10 mm/s: 15.7 mm, a little
    // over a second and a half however it is cut.
    let limits = klipper(1000.0, 500.0);
    let quarter = std::f64::consts::FRAC_PI_2;
    for model in [Model::Reference, Model::Klipper] {
        let arc = estimate("G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0\n", &limits, model);
        assert!(
            (arc.by_line[1] - quarter).abs() < 0.02,
            "{model:?}: {}",
            arc.by_line[1]
        );
        assert_eq!(arc.by_line.len(), 2);
    }
    let marlin = Limits {
        flavor: Flavor::Marlin2,
        ..limits
    };
    let arc = estimate(
        "G1 X10 Y0 F600\nG3 X0 Y10 I-10 J0\n",
        &marlin,
        Model::Reference,
    );
    assert!(
        (arc.by_line[1] - quarter).abs() < 0.02,
        "{}",
        arc.by_line[1]
    );
}

/// A pause set at a layer stops the head (GCodeProcessor.cpp, the
/// `PAUSE_PRINT` tag): the move before it slows to a stop, so a straight
/// line cut by a pause takes longer than the same line uncut. The pause
/// itself, and whatever the printer's macro for it does, takes no time
/// that a file can know.
#[test]
fn a_pause_set_at_a_layer_stops_the_head_there() {
    let limits = Limits {
        flavor: Flavor::Klipper,
        max_acceleration: [500.0; 4],
        jerk: [5.0; 4],
        ..Limits::default()
    };
    let through = "G1 X5 F6000\nG1 X10\nG1 X20\n";
    let paused = "G1 X5 F6000\nG1 X10\n;PAUSE_PRINT\nM600\n\nG1 X20\n";
    // A custom block is only its own moves.
    let custom = "G1 X5 F6000\nG1 X10\n;CUSTOM_GCODE\nM117 hi\nG1 X20\n";
    for model in [Model::Reference, Model::Klipper] {
        let plain = estimate(through, &limits, model).seconds;
        let stopped = estimate(paused, &limits, model).seconds;
        assert!(
            stopped > plain + 0.01,
            "{model:?}: {stopped} against {plain}"
        );
        assert!(close(estimate(custom, &limits, model).seconds, plain));
    }
}

#[test]
fn a_bambu_lab_file_is_timed_as_the_reference_times_it() {
    let bambu = Limits {
        bambu: true,
        load_time: 25.0,
        unload_time: 29.0,
        ..klipper(1000.0, 500.0)
    };
    let bambu = Limits {
        flavor: Flavor::Other,
        ..bambu
    };
    let timed = |text: &str, limits: &Limits| estimate(text, limits, Model::Reference).seconds;
    // Bed levelling: 260 s, once (GCodeProcessor.cpp `process_G29`); only
    // on a Bambu Lab printer, and `G29.1` is something else.
    assert!(close(timed("G29 A\nG29.1 Z0\nG29 A\n", &bambu), 260.0));
    let other = Limits {
        bambu: false,
        ..bambu
    };
    assert!(close(timed("G29 A\n", &other), 0.0));
    // Waiting for a warm chamber: 720 s above 40 °C.
    assert!(close(timed("M191 S45\nM191 S35\n", &other), 720.0));
    // On Klipper too; the nozzle and the bed take no time on either.
    let heats = "M190 S60\nM109 S220\nM191 S45\nM191 S35\n";
    assert!(close(
        estimate(heats, &other, Model::Klipper).seconds,
        720.0
    ));
    assert!(close(timed(heats, &other), 720.0));
    // Bambu's own tool commands take up no filament.
    assert!(close(timed("T1000\nT255\nT65535\n", &bambu), 0.0));
    // Homing is a move to 0 on the axes named: back the 100 mm the move
    // before went, the corner between taken at the jerk's speed.
    let homed = timed("G1 X100 Y0 F6000\nG28 X\n", &bambu);
    assert!(homed > 2.1 && homed <= 2.2, "{homed}");
    // The waits of the end G-code come after the print.
    let text = "; FEATURE: Custom\nM400 S2\n; FEATURE: Outer wall\nM400 S1\n; FEATURE: Custom\nM400 S180\n";
    assert!(close(timed(text, &bambu), 3.0));
    assert!(close(timed(text, &other), 183.0));
    // A pause, in a Bambu Lab printer's words, stops the head.
    assert!(close(timed("; PAUSE_PRINTING\n", &bambu), 0.0));
}

/// The first filament picked is loaded, whichever it is; every one after it
/// is unloaded and loaded (GCodeProcessor.cpp `process_T`,
/// `first_selection`). The A1's figures.
#[test]
fn the_first_filament_is_loaded_and_the_next_ones_changed() {
    let limits = Limits {
        flavor: Flavor::Other,
        load_time: 25.0,
        unload_time: 29.0,
        tool_change_time: 5.0,
        ..klipper(1000.0, 500.0)
    };
    for model in [Model::Reference, Model::Klipper] {
        let timed = |text: &str| estimate(text, &limits, model).by_line;
        for first in ["T0", "T1", "T3"] {
            assert_eq!(timed(first), [25.0], "{model:?} {first}");
            // Picked again it is in the nozzle already.
            assert_eq!(timed(&format!("{first}\n{first}\n"))[1], 0.0);
        }
        assert_eq!(timed("T0\nT1\nT1\nT0\n"), [25.0, 59.0, 0.0, 59.0]);
        assert_eq!(timed("T3\nT0\n"), [25.0, 59.0]);
    }
}

/// Where a rack's hotends count as extruders (the H3C) each keeps its
/// filament: a change costs the swap, and loading only the first time
/// (GCodeProcessor.cpp `process_T`, `hotend_as_extruder`).
#[test]
fn a_hotend_that_holds_the_filament_is_only_swapped_to() {
    let settings = |rack: &str| {
        let json = format!(
            r#"{{"gcode_flavor": "marlin", "printer_model": "Bambu Lab H3C",
                "nozzle_diameter": ["0.4"], "extruder_max_nozzle_count": ["{rack}"],
                "machine_switch_extruder_time": "4", "machine_load_filament_time": "25",
                "machine_unload_filament_time": "29"}}"#
        );
        Limits::from_settings(&edge_config::Settings::from_json(&json).unwrap()).unwrap()
    };
    let timed = |text: &str, limits: &Limits| estimate(text, limits, Model::Reference).by_line;
    let rack = settings("8");
    assert_eq!(
        timed(
            "T0
T1
T0
T0
T1
",
            &rack
        ),
        [25.0, 29.0, 4.0, 0.0, 4.0]
    );
    // Filament 2 goes to filament 1's hotend, as the file says.
    let shared = "T0
T1
; NOZZLE_CHANGE_START OF1 NF2 ON1 NN1
T2
T0
";
    assert_eq!(timed(shared, &rack), [25.0, 29.0, 0.0, 54.0, 4.0]);
    // One hotend for all: unloaded and loaded each time.
    assert_eq!(
        timed(
            "T0
T1
T0
",
            &settings("1")
        ),
        [25.0, 54.0, 54.0]
    );
}

/// `M221 S` with no figure saves the soft endstops on a Bambu Lab printer
/// (X1, P1, A1 mini): the extruder's own limits still count after it.
#[test]
fn saving_the_soft_endstops_leaves_the_flow_alone() {
    let limits = Limits {
        flavor: Flavor::Other,
        jerk: [9.0, 9.0, 3.0, 3.0],
        ..klipper(1000.0, 500.0)
    };
    let moves = "M83\nG1 E-0.8 F1800\nG1 E0.8\nG1 E-0.8\nG1 E0.8\n";
    let timed = |text: &str| estimate(text, &limits, Model::Reference).seconds;
    let plain = timed(moves);
    let saved = format!("M221 S; push soft endstop status\nM221 Z0\nM221 R\n{moves}");
    assert!(close(timed(&saved), plain));
    // What reading it as 0 % comes to.
    assert!(timed(&format!("M221 S0\n{moves}")) < 0.9 * plain);
}

/// The H2D's change G-code only tells of its flush: `;VG1` pushes in the
/// firmware and `SYNC T` waits between the marks (GCodeProcessor.cpp
/// `process_virtual_flush_move`, `process_SYNC`). They count in the print's
/// time, and the file's moves are planned as without them.
#[test]
fn a_flush_in_the_firmware_takes_time_beside_the_moves() {
    let limits = Limits {
        flavor: Flavor::Other,
        bambu: true,
        ..klipper(1000.0, 500.0)
    };
    let text = "G1 X50 F6000\n;VG1 E4 F240\n; VFLUSH_START\n;VG1 E41.5 F498\n  ;VG1 E60 F600\n\
                ;VG1 E0 F623\nSYNC T15\nSYNC T-2\n; VFLUSH_END\nSYNC T100\nG1 X100\n";
    let bare = "G1 X50 F6000\n\n\n\n\n\n\n\n\n\nG1 X100\n";
    let bare = estimate(bare, &limits, Model::Reference);
    let timed = estimate(text, &limits, Model::Reference);
    // 1 s to push 4 mm back, 5 and 6 s of flushing, 15 s of waiting.
    assert!(close(timed.seconds - bare.seconds, 27.0));
    assert_eq!(timed.firmware.len(), 4);
    let without = timed.without_firmware();
    assert!(
        without
            .iter()
            .zip(&bare.by_line)
            .all(|(a, b)| close(*a, *b))
    );
}

#[test]
fn the_labels_a_printer_cancels_objects_by_take_no_time() {
    // Bambu Lab's, Klipper's and Marlin's, between two moves of a
    // printing object: the two moves are timed as if they met with
    // nothing between, Klipper not stopping for them as for a macro.
    let moves = "G1 X10 F6000\nG1 X20\n";
    let labelled = [
        "G1 X10 F6000\n; stop printing object, unique label id: 8\nM625\n\
         ; start printing object, unique label id: 9\nM624 AgAAAAAAAAA=\nG1 X20\n",
        "G1 X10 F6000\nEXCLUDE_OBJECT_END NAME=a_id_0_copy_0\n\
         EXCLUDE_OBJECT_START NAME=b_id_1_copy_0\nG1 X20\n",
        "G1 X10 F6000\nM486 S-1\nM486 S1\nG1 X20\n",
    ];
    let limits = klipper(1000.0, 500.0);
    let marlin = Limits {
        flavor: Flavor::Other,
        ..limits
    };
    for (limits, model) in [(&limits, Model::Klipper), (&marlin, Model::Reference)] {
        let plain = estimate(moves, limits, model).seconds;
        for text in labelled {
            let found = estimate(text, limits, model).seconds;
            assert!(
                close(found, plain),
                "{model:?} {text}: {found} against {plain}"
            );
        }
    }
}

/// Taking up both heads for a copy in the start G-code changes no filament
/// (PrintMode.cpp, GCodeProcessor's locked filament).
#[test]
fn a_print_with_a_copy_spends_no_time_on_changes() {
    let times = |mode: &str| {
        let settings = edge_config::Settings::from_json(&format!(
            r#"{{"gcode_flavor": "klipper", "nozzle_diameter": ["0.4", "0.4"],
                "machine_tool_change_time": "7", "machine_load_filament_time": "3",
                "machine_unload_filament_time": "2", "print_mode_support": "1",
                "print_mode": "{mode}"}}"#
        ))
        .unwrap();
        let limits = Limits::from_settings(&settings).unwrap();
        [
            limits.tool_change_time,
            limits.load_time,
            limits.unload_time,
        ]
    };
    assert_eq!(times("multi"), [7.0, 3.0, 2.0]);
    assert_eq!(times("mirror"), [0.0; 3]);
}

#[test]
fn the_accelerations_of_the_moves_are_those_set_held_to_the_printers() {
    let limits = Limits {
        flavor: Flavor::Marlin2,
        // The axes' own limits do not come into it.
        max_acceleration: [500.0; 4],
        max_extruding: 2_000.0,
        max_retracting: 0.0,
        max_travel: 3_000.0,
        ..Limits::default()
    };
    let accelerations = |gcode: &str, limits: &Limits| -> Vec<_> {
        (accelerations(gcode, limits).iter())
            .map(|now| (now.line, now.printing, now.retracting, now.travel))
            .collect()
    };
    let at = |line: usize, printing: f64, retracting: f64, travel: f64| {
        (line, printing, retracting, travel)
    };
    // Until the file sets any they are the printer's most, and Marlin's
    // 1500 for a retraction with no limit of its own.
    let gcode = "G1 X10 F6000\nM204 P900\nM204 T5000\nG1 X20 E1\nG1 X30 E2\n\
                 M204 P900\nG1 X40 E3\nM204 S1000 T800\nM204 P4000\n; X\nG1 E1\nM204 R700\n";
    assert_eq!(
        accelerations(gcode, &limits),
        [
            at(1, 2_000.0, 1_500.0, 3_000.0),
            at(4, 900.0, 1_500.0, 3_000.0),
            // Set again to what it is, nothing changes; "S" is for
            // printing and travel, and the last word counts.
            at(11, 2_000.0, 800.0, 1_000.0),
        ]
    );
    // Klipper's own command sets both.
    let klipper = klipper(20_000.0, 500.0);
    let found = accelerations(
        "SET_VELOCITY_LIMIT ACCEL=12000 VELOCITY=9\nG1 X10 F600\n",
        &klipper,
    );
    assert_eq!(found, [at(2, 12_000.0, 5_000.0, 12_000.0)]);
    assert!(accelerations("M204 S500\n", &limits).is_empty());
}

#[test]
fn jerk_and_pressure_advance_are_those_in_force() {
    let limits = Limits {
        flavor: Flavor::Marlin2,
        jerk: [9.0, 8.0, 3.0, 2.5],
        max_acceleration: [4_000.0, 4_000.0, 500.0, 0.0],
        ..Limits::default()
    };
    const XY: [bool; 4] = [true, true, false, true];
    const X: [bool; 4] = [true, false, true, true];
    const Z: [bool; 4] = [false, false, true, false];
    const E: [bool; 4] = [false, false, false, true];
    let gcode = "G1 X10 F6000\nM205 X5 E1\nM900 K0.04\nG1 X20 Y5 E1\n\
                 M205 J0.02\nM572 D0 S0.03\nG1 X30\n\
                 SET_PRESSURE_ADVANCE EXTRUDER=extruder ADVANCE=0.05\nG1 X40\n";
    let found = accelerations(gcode, &limits);
    let at = |line| found.iter().find(|now| now.line == line).unwrap();
    assert_eq!(found.len(), 4);
    assert_eq!(
        [XY, X, Z, E].map(|along| at(1).jerk(1_000.0, along)),
        [8.0, 9.0, 3.0, 2.5]
    );
    // Marlin's X is for both.
    assert_eq!(
        [XY, X, Z, E].map(|along| at(4).jerk(1_000.0, along)),
        [5.0, 5.0, 3.0, 1.0]
    );
    // A junction deviation stands for the jerk it comes to, at what the
    // axis can do.
    let by = |acceleration: f64| (0.02 * acceleration * 2.5_f64).sqrt();
    assert_eq!(at(7).jerk(1_000.0, XY), by(1_000.0));
    assert_eq!(at(7).jerk(1_000.0, Z), by(500.0));
    assert_eq!(
        [1, 4, 7, 9].map(|line| at(line).pressure_advance),
        [0.0, 0.04, 0.03, 0.05]
    );
    // Klipper has a square corner velocity, whatever deviation the profile
    // of the printer has.
    let klipper = Limits {
        junction_deviation: 0.02,
        ..klipper(20_000.0, 5_000.0)
    };
    let found = accelerations(
        "SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=7\nG1 X10 F600\n",
        &klipper,
    );
    assert_eq!(found[0].jerk(1_000.0, XY), 7.0);
}

#[test]
fn each_move_is_told_with_how_fast_it_is_made() {
    // From rest to 100 mm/s at 1000 mm/s2 takes 5 mm, and as much to stop.
    let limits = |flavor| Limits {
        flavor,
        max_extruding: 1_000.0,
        max_travel: 1_000.0,
        minimum_cruise_ratio: 0.0,
        ..Limits::default()
    };
    let gcode = "; one\nG1 X100 F6000\nG4 P100\nG1 X104 E1\nG4 P100\nG1 E0 F600\n";
    for (flavor, model) in [
        (Flavor::Marlin2, Model::Reference),
        (Flavor::Klipper, Model::Klipper),
    ] {
        let limits = limits(flavor);
        let (told, moves) = estimate_speeds(gcode, &limits, model);
        assert_eq!(told, estimate(gcode, &limits, model), "{model:?}");
        let [long, short, back] = moves.as_slice() else {
            panic!("{moves:?}");
        };
        let near = |a: f32, b: f64| assert!((f64::from(a) - b).abs() < 1e-3, "{moves:?}");
        assert_eq!([long.line, short.line, back.line], [2, 4, 6]);
        for (value, wanted) in [
            (long.distance, 100.0),
            (long.entry, 0.0),
            (long.cruise, 100.0),
            (long.exit, 0.0),
            (long.reached, 5.0),
            (long.slowing, 95.0),
            // Too short to get there: up to the middle and down again.
            (short.distance, 4.0),
            (short.cruise, 4_000f64.sqrt()),
            (back.distance, 1.0),
        ] {
            near(value, wanted);
        }
    }
}

#[test]
fn klipper_travels_at_what_it_was_told() {
    // The profile's limit for travel is one only Marlin 2 and RepRapFirmware
    // can be told; Klipper has one acceleration for every move.
    let seconds = |flavor: &str, limit: &str| {
        let json = format!(
            r#"{{"gcode_flavor": "{flavor}", "machine_max_acceleration_extruding": ["20000"],
                "machine_max_acceleration_travel": ["{limit}"], "machine_max_jerk_x": ["9"],
                "machine_max_jerk_y": ["9"]}}"#
        );
        let settings = edge_config::Settings::from_json(&json).unwrap();
        let limits = Limits::from_settings(&settings).unwrap();
        let told = match flavor {
            "klipper" => "SET_VELOCITY_LIMIT ACCEL=10000",
            _ => "M204 T10000",
        };
        let gcode = format!("{told}\nG1 X50 F30000\nG1 Y50\n");
        estimate(&gcode, &limits, Model::Reference).seconds
    };
    assert_eq!(seconds("klipper", "1000"), seconds("klipper", "20000"));
    for flavor in ["marlin2", "reprapfirmware"] {
        assert!(seconds(flavor, "1000") > 1.5 * seconds(flavor, "20000"));
    }
}

#[test]
fn a_printer_that_tells_no_limits_takes_a_corner_at_the_usual_jerk() {
    // Volumic's profiles have every limit at 0. That is no machine that
    // stops at each corner of a round wall.
    let limits = |flavor: &str, jerk: &str| {
        let json = format!(
            r#"{{"gcode_flavor": "{flavor}", "machine_max_jerk_x": ["{jerk}", "{jerk}"],
                "machine_max_jerk_e": ["0"], "machine_max_acceleration_extruding": ["0"]}}"#
        );
        Limits::from_settings(&edge_config::Settings::from_json(&json).unwrap()).unwrap()
    };
    assert_eq!(limits("marlin", "0").jerk, [10.0, 10.0, 0.2, 2.5]);
    assert_eq!(limits("marlin", "7").jerk, [7.0, 10.0, 0.2, 2.5]);
    // Klipper's planner has a default of its own for one not told.
    assert_eq!(limits("klipper", "0").jerk, [0.0; 4]);
    // 72 mm/s round a corner of 5 degrees changes by 6.3 mm/s: taken without
    // slowing, and not from a stop as with a jerk of nothing.
    let round = "G1 X10 Y0 E0.3 F4320\nG1 X19.962 Y0.872 E0.6\nG1 X29.886 Y2.608 E0.9\n";
    let own = estimate(round, &limits("marlin", "0"), Model::Reference);
    let stops = Limits {
        jerk: [0.0; 4],
        ..limits("marlin", "0")
    };
    let stopping = estimate(round, &stops, Model::Reference);
    assert!(own.by_line[1] < 0.14, "{:?}", own.by_line);
    assert!(stopping.by_line[1] > 0.18, "{:?}", stopping.by_line);
}
