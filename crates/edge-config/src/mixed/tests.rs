//! Values are those of the reference's own tests (test_mixed_filament.cpp,
//! test_mixed_sublayer.cpp) or worked out by hand from MixedFilament.cpp.

use super::*;

fn over(text: &str, loaded: usize) -> Mixed {
    Mixed::parse(text, loaded)
}

/// The filament of the first layers, all 0.2 thick.
fn layers(mixed: &Mixed, number: usize, count: usize) -> Vec<usize> {
    (0..count)
        .map(|layer| mixed.at(number, place(layer)))
        .collect()
}

fn place(layer: usize) -> Place {
    Place {
        layer,
        print_z: 0.2 * (layer + 1) as f64,
        height: 0.2,
    }
}

fn settings(pairs: &[(&str, &str)]) -> Settings {
    let mut settings = Settings::default();
    settings.insert("filament_diameter", Value::Many(vec!["1.75".to_owned(); 3]));
    for (key, value) in pairs {
        settings.insert(*key, Value::One((*value).to_owned()));
    }
    settings
}

#[test]
fn a_row_is_written_as_the_reference_writes_it() {
    let plain = "1,2,1,1,50,0,g,w,m2,z0,xa0,xb0,d0,o0,u1";
    assert_eq!(over("1,2,1,50", 2).text(), plain);
    assert_eq!(over(plain, 2).text(), plain);
    let full = "1,2,1,1,50,0,g123,w40/30/30,m0,z4,xa0.02,xb-0.01,d0,o0,u7,sm1,so1,cm2,\
                r1/0.8500/0.1500,rp1,12,21";
    assert_eq!(over(full, 3).text(), full);
    let curve = "1,2,1,1,50,0,g,w,m2,z0,xa0,xb0,d0,o0,u3,r1/0.2000/0.2000,rc0:0.2_0.5:0.8_1:0.2";
    assert_eq!(over(curve, 2).text(), curve);
    let stops = "1,2,1,1,50,0,g,w,m2,z0,xa0,xb0,d0,o0,u1,sm3,r1/0.9900/0.0100,\
                 rs1:0:0.1_2:0.4:0.6_3:0.9:1,rk1~0:1_0.5:0.25_1:0";
    assert_eq!(over(stops, 3).text(), stops);
}

#[test]
fn rows_that_name_filaments_not_loaded_are_left_out() {
    let text = "1,2,1,50;1,4,1,50;1,1,1,50;x,2,1,50;1,2,1,1,50,0,g124,m0;1,2,1,1,50,0,14;2,3,1,50";
    let mixed = over(text, 3);
    assert_eq!((mixed.count(), mixed.dropped().len()), (5, 5));
    assert_eq!(mixed.made_of(5), [2, 3]);
    assert_eq!(over("1,2,1,50", 1).count(), 1);
}

#[test]
fn rows_that_are_off_have_no_number() {
    let mixed = over("1,2,1,50;1,3,0,50;2,3,1,1,50,0,d1;2,3,1,25", 3);
    let numbers: Vec<(usize, i32)> = mixed.numbered().map(|(n, row)| (n, row.mix_b)).collect();
    assert_eq!(numbers, [(4, 50), (5, 25)]);
    assert_eq!(mixed.count(), 5);
    assert_eq!(mixed.row(6), None);
    assert!(mixed.text().contains("2,3,0,1,50,0,g,w,m2,z0,xa0,xb0,d1"));
}

#[test]
fn patterns_are_read_as_typed() {
    let read = |text: &str| {
        let mut row = Row::pair(1, 2, 50);
        row.set_pattern(text)
            .then(|| (row.pattern_text(), row.mix_b))
    };
    let is = |text: &str, mix: i32| Some((text.to_owned(), mix));
    assert_eq!(read("11111112,11121111"), is("11111112,11121111", 13));
    assert_eq!(read("1[10],[11]2"), is("1[10],[11]2", 25));
    assert_eq!(read("22[2]1"), is("2221", 75));
    assert_eq!(read("[10][10]1[10]2"), is("[10][10]1[10]2", 20));
    let wrong = "0 [0] [01] [00] [100] [ ] [] [1 1] 1, ,1 1,,2 , a (1) [1a] 1/2";
    for text in wrong.split(' ').chain(["", " "]) {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn a_pair_takes_turns_by_its_share() {
    assert_eq!(layers(&over("1,2,1,50", 2), 3, 4), [1, 2, 1, 2]);
    assert_eq!(layers(&over("1,2,1,25", 2), 3, 5), [1, 1, 1, 2, 1]);
    assert_eq!(layers(&over("1,2,1,67", 2), 3, 4), [1, 2, 2, 1]);
    assert_eq!(layers(&over("1,2,1,0", 2), 3, 3), [1, 1, 1]);
    assert_eq!(layers(&over("1,2,1,100", 2), 3, 3), [2, 2, 2]);
    assert_eq!(layers(&over("1,2,1,50", 2), 2, 2), [2, 2]);
}

#[test]
fn a_pattern_takes_turns_by_wall() {
    let mixed = over("1,2,1,1,50,0,12,21", 2);
    assert_eq!(layers(&mixed, 3, 2), [1, 2]);
    let wall = |layer: usize, depth: usize| mixed.at_wall(3, place(layer), depth);
    assert_eq!(
        [wall(0, 0), wall(1, 0), wall(0, 1), wall(1, 1)],
        [1, 2, 2, 1]
    );
    assert_eq!([wall(0, 3), wall(1, 3)], [2, 1]);
    assert!(mixed.is_grouped(3));

    let mixed = over("1,2,1,1,50,0,2,12", 2);
    assert_eq!(mixed.at(3, place(1)), 1);
    assert_eq!(mixed.at_wall(3, place(1), 0), 2);
    assert_eq!(mixed.at_wall(3, place(1), 2), 2);
}

#[test]
fn three_or_more_take_turns_by_weight() {
    let mixed = over("1,2,1,1,50,0,g123,w50/25/25,m0", 3);
    assert_eq!(layers(&mixed, 4, 5), [1, 2, 3, 1, 1]);
    // All of them where the row says "simple" too, which the reference takes for
    // the pair alone: it writes that only for a mix of three of Bambu Studio's.
    let mixed = over("1,2,1,1,50,0,g123,w50/30/20,m2", 3);
    assert_eq!(
        layers(&mixed, 4, 5),
        layers(&over("1,2,1,1,50,0,g123,w50/30/20,m0", 3), 4, 5)
    );
    assert_eq!(mixed.shares(4, None), [(1, 0.5), (2, 0.3), (3, 0.2)]);
    assert!(mixed.text().contains("m2"));
    assert_eq!(layers(&over("1,2,1,1,50,0,g123,m0", 3), 4, 4), [1, 2, 3, 1]);
    // Never more than 48 layers a turn: 97, 2 and 1 become 47, 1 and 1, less one.
    let long = in_turns(&[1, 2, 3], &[97, 2, 1]);
    assert_eq!(long.len(), 48);
    assert_eq!(long.iter().filter(|filament| **filament == 1).count(), 46);
}

#[test]
fn weights_make_a_hundred() {
    assert_eq!(read_percent("1/1/1"), [34, 33, 33]);
    assert_eq!(read_percent("2,2,3"), [29, 28, 43]);
    assert!(read_percent("1/1").is_empty());
    assert!(read_percent("0/0/0").is_empty());

    fn read_percent(text: &str) -> Vec<i32> {
        let row = Row::parse(&format!("1,2,1,1,50,0,g123,m0,w{}", text.replace(',', ".")));
        row.unwrap().weights
    }
}

#[test]
fn spread_layers_start_further_on_each_turn() {
    let text = "1,2,1,25";
    let mixed = Mixed::read(&settings(&[
        (DEFINITIONS, text),
        ("mixed_filament_advanced_dithering", "1"),
    ]));
    // A turn of four, one of them of filament 2, each turn starting three on.
    assert_eq!(
        layers(&mixed.unwrap(), 4, 12),
        [1, 1, 1, 2, 2, 1, 1, 1, 1, 2, 1, 1]
    );
}

#[test]
fn heights_go_by_the_bounds() {
    let mixed = Mixed::read(&settings(&[
        (DEFINITIONS, "1,2,1,25"),
        ("mixed_filament_gradient_mode", "1"),
    ]))
    .unwrap();
    // 0.13 of filament 1, then 0.07 of filament 2, over and over: the middle of
    // a layer 0.06 thick says which.
    let at = |print_z: f64| {
        mixed.at(
            4,
            Place {
                layer: 0,
                print_z,
                height: 0.06,
            },
        )
    };
    assert_eq!([at(0.06), at(0.12), at(0.18), at(0.24)], [1, 1, 2, 1]);
}

#[test]
fn a_gradient_goes_over_the_layers() {
    let mixed = over("1,2,1,1,50,0,r1/0.9/0.2", 2);
    assert!(mixed.is_gradient(3));
    // Of filament 1 .83 .69 .55 .41 .27 of a layer, whoever is owed most first.
    assert_eq!(mixed.over_layers(3, &[0.2; 5]), Some(vec![1, 1, 2, 2, 1]));
    assert_eq!(mixed.over_layers(1, &[0.2; 5]), None);
    assert!(!over("1,2,1,1,50,0,r1/0.8/0.82", 2).is_gradient(3));
}

#[test]
fn a_gradient_of_three_reaches_each() {
    let mixed = over("1,2,1,1,50,0,r1/0.99/0.01,rs1:0:0.2_2:0.4:0.6_3:0.8:1", 3);
    let picks = mixed.over_layers(4, &[0.2; 20]).unwrap();
    assert_eq!(picks[..4], [1; 4]);
    assert_eq!(picks[8..12], [2; 4]);
    assert_eq!(picks[16..], [3; 4]);
    assert_eq!(mixed.made_of(4), [1, 2, 3]);
    assert_eq!(mixed.row(4).unwrap().way, Way::Shared);
}

#[test]
fn made_of_names_only_what_is_laid() {
    assert_eq!(over("1,2,1,1,50,0,13", 3).made_of(4), [1, 3]);
    assert_eq!(over("1,2,1,1,50,0,1[10]", 10).made_of(11), [1, 10]);
    assert_eq!(over("1,2,1,1,50,0,g134,m0", 4).made_of(5), [1, 3, 4]);
    assert_eq!(over("1,2,1,1,50,0,g134,m2", 4).made_of(5), [1, 3, 4]);
    assert_eq!(over("1,2,1,50", 2).made_of(1), [1]);
}

#[test]
fn deleting_a_filament_takes_its_rows() {
    let mixed = over(
        "1,2,1,50;2,3,1,25;3,4,1,1,50,0,g34,w60/40;2,4,1,1,50,0,1214",
        4,
    );
    let without = |gone: usize| {
        move |old: usize| match old {
            _ if old == gone => None,
            _ if old > gone => Some(old - 1),
            _ => Some(old),
        }
    };
    let (left, numbers) = mixed.moved(3, without(1));
    let rows: Vec<(usize, usize)> = left.rows().iter().map(|row| (row.a, row.b)).collect();
    assert_eq!(rows, [(1, 2), (2, 3), (1, 3)]);
    let is = |numbers: &[usize]| -> Vec<Option<usize>> {
        numbers.iter().map(|n| (*n > 0).then_some(*n)).collect()
    };
    assert_eq!(numbers, is(&[0, 1, 2, 3, 0, 4, 5, 6]));
    assert_eq!(left.rows()[1].weights, [60, 40]);
    // A pattern still lays the same filaments, 2 and 4 before and 1 and 3 now.
    assert_eq!(layers(&left, 6, 4), [1, 3, 1, 3]);

    // Filament 3 becomes 2, which in a pattern stands for the second of the pair.
    let mixed = over("2,4,1,1,50,0,133", 4);
    let (left, _) = mixed.moved(3, without(1));
    assert_eq!(layers(&left, 4, 3), [1, 2, 2]);
    assert_eq!(over(&left.text(), 3), left);
}

#[test]
fn curves_are_smooth_and_stay_between_their_points() {
    let curve = Curve::through(&[(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)]);
    for up in [0.1f32, 0.25, 0.5, 0.9] {
        assert!((curve.at(up) - up).abs() < 1e-5);
    }
    let held = Curve::through(&[(0.2, 0.3), (0.6, 0.3), (0.9, 0.8)]);
    assert_eq!(held.points()[0], (0.0, 0.3));
    assert_eq!((held.at(0.4), held.at(0.95)), (0.3, 0.8));
}

#[test]
fn colours_mix_as_pigments() {
    // What filament_mixer_model.h gives, compiled.
    for (a, b, share, mixed) in [
        ([0, 33, 133], [252, 211, 0], 0.25, [2, 92, 91]),
        ([0, 33, 133], [252, 211, 0], 0.5, [47, 141, 56]),
        ([0, 33, 133], [252, 211, 0], 0.75, [119, 180, 28]),
        ([255, 255, 255], [224, 32, 32], 0.5, [248, 119, 139]),
        ([224, 32, 32], [32, 32, 224], 0.25, [165, 29, 64]),
        ([0, 0, 0], [255, 255, 255], 0.75, [164, 187, 212]),
        ([0, 193, 174], [237, 28, 36], 0.5, [124, 82, 88]),
    ] {
        assert_eq!(super::pigment::mix(a, b, share), mixed);
        assert_eq!(super::pigment::mix(a, b, 0.0), a);
        assert_eq!(super::pigment::mix(a, b, 1.0), b);
    }
    let colours = ["#002185", "#FCD300", "#002185"].map(str::to_owned);
    let colour = |rows: &str| over(rows, 3).colour(4, &colours, 2);
    let is = |hex: &str| Some(hex.to_owned());
    assert_eq!(colour("1,2,1,50"), is("#2F8D38"));
    assert_eq!(colour("1,2,1,25"), is("#025C5B"));
    // One in four of the second again, by a pattern and by weights.
    assert_eq!(colour("1,2,1,1,50,0,1112"), is("#025C5B"));
    // Two alike come out a little lighter, in the reference too.
    assert_eq!(colour("1,3,1,50"), is("#00218E"));
    // Of two walls each has its own group: as much of one as of the other.
    assert_eq!(colour("1,2,1,1,50,0,12,21"), is("#2F8D38"));
    assert_eq!(over("1,2,1,50", 3).colour(2, &colours, 2), None);
}

/// Each layer's passes as filaments and heights in thousandths of a millimetre.
fn laid(layers: &[(Vec<Part>, f64, bool)]) -> Vec<Vec<(usize, i64)>> {
    let mut owed = Owed::default();
    (layers.iter())
        .map(|(parts, height, ascending)| {
            let passes = share_out(parts, *height, *ascending, &mut owed);
            let all: f64 = passes.iter().map(|pass| pass.height).sum();
            assert!((all - height).abs() < 1e-12);
            (passes.iter())
                .map(|pass| (pass.filament, (pass.height * 1000.0).round() as i64))
                .collect()
        })
        .collect()
}

fn parts(shares: &[(usize, f64)]) -> Vec<Part> {
    (shares.iter())
        .map(|(filament, share)| Part {
            filament: *filament,
            share: *share,
            thinnest: 0.08,
        })
        .collect()
}

#[test]
fn a_layer_is_shared_out_as_the_reference_does() {
    // What `plan_mixed_ratio_layer` gives, compiled. A quarter of 0.2 mm is
    // less than the nozzle lays, so it comes every other layer.
    let quarter = parts(&[(1, 0.75), (3, 0.25)]);
    let layers: Vec<_> = (0..8)
        .map(|layer| (quarter.clone(), 0.2, layer == 7))
        .collect();
    let (whole, split) = (vec![(1, 200)], vec![(1, 100), (3, 100)]);
    assert_eq!(laid(&layers), vec![[whole, split]; 4].concat());
    let three = parts(&[(4, 0.5), (1, 0.3), (2, 0.2)]);
    let layers = [
        (0.2, false),
        (0.28, false),
        (0.2, false),
        (0.12, false),
        (0.28, true),
        (0.3, false),
    ]
    .map(|(height, ascending)| (three.clone(), height, ascending));
    assert_eq!(
        laid(&layers),
        [
            vec![(4, 200)],
            vec![(1, 168), (2, 112)],
            vec![(4, 200)],
            vec![(1, 120)],
            vec![(2, 119), (4, 161)],
            vec![(4, 152), (1, 148)],
        ]
    );
    // A gradient, all of one at the bottom and all of the other at the top.
    let layers: Vec<_> = (0..10)
        .map(|layer| {
            let up = f64::from(2 * layer + 1) / 20.0;
            let first = (1.2 - 1.4 * up).clamp(0.0, 1.0);
            (parts(&[(2, first), (1, 1.0 - first)]), 0.2, false)
        })
        .collect();
    assert_eq!(
        laid(&layers),
        [
            vec![(2, 200)],
            vec![(2, 200)],
            vec![(2, 200)],
            vec![(2, 110), (1, 90)],
            vec![(1, 86), (2, 114)],
            vec![(2, 86), (1, 114)],
            vec![(1, 200)],
            vec![(1, 112), (2, 88)],
            vec![(1, 200)],
            vec![(1, 200)],
        ]
    );
}

#[test]
fn a_row_says_what_share_each_filament_has() {
    // The reference's own cases (test_mixed_sublayer.cpp, "components of a row").
    let near = |got: Vec<(usize, f64)>, want: &[(usize, f64)]| {
        assert_eq!(got.len(), want.len(), "{got:?}");
        for (got, want) in got.iter().zip(want) {
            assert!(got.0 == want.0 && (got.1 - want.1).abs() < 1e-6, "{got:?}");
        }
    };
    let of = |row: Row, up| Mixed::parse("", 4).with_rows(vec![row]).shares(5, up);
    let pair = Row::pair(1, 3, 30);
    near(of(pair.clone(), None), &[(1, 0.7), (3, 0.3)]);
    let gradient = Row {
        gradient: true,
        ..pair.clone()
    };
    near(of(gradient.clone(), Some(0.25)), &[(1, 0.65), (3, 0.35)]);
    // All of one: the other stays listed, with nothing.
    let held = Row {
        curve: Curve::through(&[(0.0, 1.0), (0.5, 1.0), (1.0, 0.0)]),
        ..gradient
    };
    near(of(held, Some(0.25)), &[(1, 1.0), (3, 0.0)]);
    let stop = |filament, from, to| Stop { filament, from, to };
    let several = Row {
        gradient: true,
        stops: vec![stop(1, 0.0, 0.2), stop(2, 0.4, 0.6), stop(3, 0.8, 1.0)],
        stop_curves: vec![Curve::default(); 2],
        ..pair.clone()
    };
    near(of(several, Some(0.7)), &[(1, 0.0), (2, 0.5), (3, 0.5)]);
    let weighed = Row {
        ids: vec![1, 2, 4],
        weights: vec![50, 25, 25],
        turns: Turns::Cycle,
        ..pair.clone()
    };
    near(of(weighed, None), &[(1, 0.5), (2, 0.25), (4, 0.25)]);
    // Nothing of one of them, and a pattern, cannot be shared out.
    near(of(Row::pair(1, 3, 100), None), &[]);
    let mut pattern = pair;
    assert!(pattern.set_pattern("112"));
    near(of(pattern, None), &[]);
}

#[test]
fn a_row_goes_before_the_projects_settings() {
    let row = |way, gradient| Row {
        way,
        gradient,
        ..Row::pair(1, 2, 50)
    };
    let way = |own: Row, shared, split| {
        Mixed::parse("", 2)
            .with_rows(vec![own])
            .way(3, shared, split)
    };
    for own in [Way::Whole, Way::Split, Way::Shared] {
        assert_eq!(way(row(own, false), true, true), own);
    }
    assert_eq!(way(row(Way::AsSet, false), true, true), Way::Split);
    assert_eq!(way(row(Way::AsSet, true), true, false), Way::Shared);
    assert_eq!(way(row(Way::AsSet, true), false, false), Way::Split);
    assert_eq!(way(row(Way::AsSet, false), false, false), Way::Whole);
}

/// The thinner layers of `count` layers one after the other, in thousandths of a
/// millimetre.
fn split(
    row: &str,
    height: f64,
    up: Option<f64>,
    alone: bool,
    count: usize,
) -> Vec<Vec<(usize, i64)>> {
    split_as(row, height, up, alone, count, |how| how)
}

fn split_as(
    row: &str,
    height: f64,
    up: Option<f64>,
    alone: bool,
    count: usize,
    set: impl Fn(Splitting) -> Splitting,
) -> Vec<Vec<(usize, i64)>> {
    let mixed = Mixed::parse(row, 4);
    let how = set(Splitting {
        least: 0.04,
        most: 0.16,
        asked: [0.0; 2],
        direct: false,
    });
    let mut turn = Turn::default();
    (0..count)
        .map(|_| {
            (mixed.split_up(5, &how, height, up, alone, &mut turn).iter())
                .map(|pass| (pass.filament, (pass.height * 1000.0).round() as i64))
                .collect()
        })
        .collect()
}

/// Every value from the reference's own functions (PrintObjectSlice.cpp).
#[test]
fn a_layer_is_split_as_thick_as_the_mix_says() {
    let one = |row: &str, height| split(row, height, None, false, 1).remove(0);
    assert_eq!(one("1,2,1,50", 0.2), [(1, 100), (2, 100)]);
    assert_eq!(one("1,2,1,25", 0.2), [(1, 130), (2, 70)]);
    assert_eq!(one("1,2,1,10", 0.2), [(1, 148), (2, 52)]);
    assert_eq!(one("1,2,1,75", 0.2), [(1, 70), (2, 130)]);
    assert_eq!(one("1,2,1,33", 0.3), [(1, 90), (2, 60), (1, 90), (2, 60)]);
    // Too thin to be split.
    assert_eq!(one("1,2,1,50", 0.07).len(), 1);
    // By itself on the layer the thinner one is below.
    assert_eq!(split("1,2,1,25", 0.2, None, true, 1), [[(2, 70), (1, 130)]]);
    // Halves go on in turns: of an odd number of them the next begins with the
    // other.
    assert_eq!(
        split("1,2,1,50", 0.2, None, true, 2),
        [[(1, 100), (2, 100)]; 2]
    );
    let narrow = |how| Splitting { most: 0.08, ..how };
    let laid = split_as("1,2,1,40", 0.28, None, false, 1, narrow);
    assert_eq!(laid, [[(1, 50), (2, 44)].repeat(3)]);
}

#[test]
fn a_gradient_is_split_with_the_second_below() {
    let row = "1,2,1,1,50,0,r1/0.9/0.1";
    let at = |up| split(row, 0.2, Some(up), true, 1).remove(0);
    assert_eq!(at(0.0), [(2, 40), (1, 160)]);
    assert_eq!(at(0.5), [(2, 100), (1, 100)]);
    assert_eq!(at(0.75), [(2, 140), (1, 60)]);
}

#[test]
fn a_layer_is_split_as_thick_as_the_project_asks() {
    let as_asked = |height, asked| {
        let set = |how| Splitting { asked, ..how };
        split_as("1,2,1,25", height, None, true, 1, set).remove(0)
    };
    assert_eq!(as_asked(0.2, [0.08, 0.04]), [(1, 80), (2, 40), (1, 80)]);
    assert_eq!(as_asked(0.2, [0.1, 0.0]), [(1, 100), (2, 100)]);
    assert_eq!(as_asked(0.2, [0.05, 0.12]), [(1, 100), (2, 100)]);
    assert_eq!(as_asked(0.3, [0.12, 0.12]), [(1, 120), (2, 120), (1, 60)]);
    assert_eq!(as_asked(0.2, [0.3, 0.02]), [(1, 160), (2, 40)]);
}

#[test]
fn three_or_more_share_layers_two_at_a_time() {
    let pairs = |row: &str| -> Vec<Vec<usize>> {
        (split(row, 0.2, None, false, 8).into_iter())
            .map(|layer| {
                let mut own: Vec<usize> = layer.iter().map(|(filament, _)| *filament).collect();
                own.sort_unstable();
                own
            })
            .collect()
    };
    let (ab, ac, bc) = (vec![1, 2], vec![1, 3], vec![2, 3]);
    let laid = pairs("1,2,1,1,50,0,g123,w50/25/25,m0");
    let turn = [&ab, &ac, &bc, &ab, &ac, &bc, &ab, &ac].map(Vec::clone);
    assert_eq!(laid, turn);
    // No longer a turn than half the most thinner layers there may be.
    let laid = pairs("1,2,1,1,50,0,g123,w50/25/25,m0,z4");
    assert_eq!(laid[..4], [&ab, &ac, &ab, &ac].map(Vec::clone));
    let cd = vec![3, 4];
    let laid = pairs("1,2,1,1,50,0,g1234,w40/30/20/10,m0");
    assert_eq!(
        laid,
        [&ab, &cd, &ab, &ab, &ab, &cd, &ab, &ab].map(Vec::clone)
    );
}

#[test]
fn three_or_more_share_a_layer_and_owe_each_other() {
    let direct = |how| Splitting {
        direct: true,
        ..how
    };
    let laid = |row: &str, count| split_as(row, 0.2, None, true, count, direct);
    assert_eq!(
        laid("1,2,1,1,50,0,g123,w50/25/25,m0", 2),
        [[(1, 100), (2, 50), (3, 50)]; 2]
    );
    let row = "1,2,1,1,50,0,g123,w60/30/10,m0";
    let (even, more) = ([(1, 120), (2, 40), (3, 40)], [(1, 120), (2, 40), (2, 40)]);
    assert_eq!(laid(row, 4), [even, more, even, more]);
    let third = [
        [(1, 120), (2, 80)],
        [(1, 120), (2, 80)],
        [(1, 120), (3, 80)],
    ];
    assert_eq!(laid("1,2,1,1,50,0,g123,w60/30/10,m0,z2", 3), third);
}

/// The reference's own figures (test_mixed_filament.cpp).
#[test]
fn a_bias_is_the_second_filaments_above_nothing_and_the_firsts_below() {
    let with = |inset_a: f32, inset_b: f32| Row {
        inset_a,
        inset_b,
        ..Row::pair(1, 2, 50)
    };
    let seconds = [
        (0.0, 0.0),
        (0.0, 0.02),
        (0.02, 0.0),
        (-0.02, 0.0),
        (0.0, -0.02),
    ]
    .map(|(a, b)| with(a, b).apparent(0.4).1);
    assert_eq!(seconds, [50, 45, 55, 45, 55]);
    let set = |bias: f32| {
        let mut row = with(1.0, 1.0);
        row.set_bias(bias, 0.4);
        ([row.inset_a, row.inset_b], row.bias_within(0.4))
    };
    assert_eq!(set(0.06), ([0.0, 0.06], 0.06));
    assert_eq!(set(-0.06), ([0.06, 0.0], -0.06));
    assert_eq!(set(0.4), ([0.0, 0.35], 0.35));
    assert_eq!(set(-0.4), ([0.35, 0.0], -0.35));
    assert_eq!(set(0.00005), ([0.0, 0.0], 0.0));
    // A finer nozzle allows less.
    assert_eq!(with(0.0, 0.3).bias_within(0.2), 0.2);
    assert_eq!(with(0.0, 0.05).apparent(0.2), (75, 25));
}

/// A pair moved in by an eighth of its nozzle looks like that much less of the
/// one moved in; more than two, and an order by hand, look as without.
#[test]
fn a_bias_shows_in_the_colour() {
    let colours = ["#FF0000", "#FFFF00", "#0000FF"].map(str::to_owned);
    let of = |rows: &str| {
        let mixed = Mixed::parse(rows, 3);
        let plain = mixed.colour(4, &colours, 2).unwrap();
        (plain, mixed.colour_with_bias(4, &colours, 2, 0.4).unwrap())
    };
    let (plain, moved) = of("1,2,1,1,50,0,xb0.1");
    assert_ne!(plain, moved);
    let quarter = Mixed::parse("1,2,1,1,25", 3);
    assert_eq!(Some(moved), quarter.colour(4, &colours, 2));
    for same in [
        "1,2,1,1,50",
        "1,2,1,1,50,0,112,xb0.1",
        "1,2,1,1,50,0,g123,m0,xb0.1",
    ] {
        let (plain, moved) = of(same);
        assert_eq!(plain, moved, "{same}");
    }
}

/// `z`, the most thinner layers, holds the turns of three filaments short: with
/// 2 the same two share every layer, with 4 two pairs take turns, and from 6 on
/// all three do.
#[test]
fn a_rows_own_limit_holds_its_turns_short() {
    let how = Splitting {
        least: 0.04,
        most: 0.16,
        asked: [0.0; 2],
        direct: false,
    };
    let pairs = |limit: &str| -> Vec<Vec<usize>> {
        let mixed = over(&format!("1,2,1,1,50,0,g123,w50/25/25,m0{limit}"), 3);
        let mut turn = Turn::default();
        (0..4)
            .map(|_| {
                let passes = mixed.split_up(4, &how, 0.2, None, true, &mut turn);
                let mut made: Vec<usize> = passes.iter().map(|pass| pass.filament).collect();
                made.sort_unstable();
                made.dedup();
                made
            })
            .collect()
    };
    let (ab, ac, bc) = (vec![1, 2], vec![1, 3], vec![2, 3]);
    assert_eq!(pairs(",z2"), [&ab, &ab, &ab, &ab].map(Vec::clone));
    assert_eq!(pairs(",z4"), [&ab, &ac, &ab, &ac].map(Vec::clone));
    assert_eq!(pairs(",z6"), [&ab, &ac, &bc, &ab].map(Vec::clone));
    assert_eq!(pairs(""), pairs(",z6"));
}

/// Slabs of a mix one after the other as filaments and heights in thousandths
/// of a millimetre, and whether the order had to be another.
fn bands(
    shares: &[(usize, f64)],
    thinnest: f64,
    (height, under): (f64, f64),
    ascending: bool,
    count: usize,
) -> Vec<(Vec<(usize, i64)>, bool)> {
    let parts: Vec<Part> = (parts(shares).into_iter())
        .map(|part| Part { thinnest, ..part })
        .collect();
    let mut owed = Owed::default();
    (0..count)
        .map(|_| {
            let band = share_band(&parts, height, under, ascending, &mut owed);
            let passes = (band.passes.iter())
                .map(|pass| (pass.filament, (pass.height * 1000.0).round() as i64))
                .collect();
            (passes, band.turned)
        })
        .collect()
}

/// By hand from `plan_mixed_ratio_band`.
#[test]
fn a_slab_of_several_layers_is_shared_out_above_those_under_its_top_one() {
    // 0.8 mm nozzles, two layers of 0.2 mm: half of it each, and the next slab
    // goes on in the filament on top.
    let even = [(3, 0.5), (4, 0.5)];
    let split = |first, second| (vec![(first, 200), (second, 200)], false);
    assert_eq!(
        bands(&even, 0.16, (0.4, 0.2), false, 3),
        [split(3, 4), split(4, 3), split(3, 4)]
    );
    // A quarter is too thin and comes every other slab.
    assert_eq!(
        bands(&[(3, 0.75), (4, 0.25)], 0.16, (0.4, 0.2), false, 3),
        [
            (vec![(3, 400)], false),
            split(3, 4),
            (vec![(3, 400)], false)
        ]
    );
    // The first does not reach above the lower layer, the second does.
    let some = [(3, 0.4), (4, 0.6)];
    let turned = (vec![(4, 240), (3, 160)], true);
    assert_eq!(bands(&some, 0.16, (0.4, 0.2), true, 1), [turned]);
    // 0.6 mm nozzles, three layers of 0.12 mm: neither half reaches above the
    // two lower ones, so whole slabs take turns, and none is lost.
    let whole = |filament| (vec![(filament, 360)], false);
    assert_eq!(
        bands(&even, 0.12, (0.36, 0.24), false, 4),
        [whole(3), whole(4), whole(3), whole(4)]
    );
}
