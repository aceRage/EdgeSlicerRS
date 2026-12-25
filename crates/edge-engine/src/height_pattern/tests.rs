//! The reference's own examples (tests/libslic3r/test_height_colour_pattern.cpp,
//! test_height_pattern_input.cpp), and the pattern on a model.

use super::*;

fn grid(height: f64, first: f64) -> PatternGrid {
    let mut tops = vec![first];
    while tops[tops.len() - 1] < height - 1e-6 {
        tops.push(rounded(tops[tops.len() - 1] + 0.2).min(height));
    }
    PatternGrid {
        layer_height: 0.2,
        tops,
        height,
    }
}

fn gap(height: f64, uses: GapUse, filament: usize) -> Gap {
    Gap {
        height,
        uses,
        filament,
    }
}

fn example() -> HeightPattern {
    HeightPattern {
        start: 2.0,
        band: 10.0,
        gap: gap(10.0, GapUse::Object, 0),
        sequence_gap: gap(10.0, GapUse::Object, 0),
        repeat: 1,
        sequence: vec![1, 2, 3],
        snap: true,
        ..HeightPattern::default()
    }
}

fn made(pattern: &HeightPattern, grid: &PatternGrid) -> Expansion {
    expand_pattern(pattern, grid, 5).expect("a pattern")
}

fn heights(expansion: &Expansion) -> Vec<(f64, f64, usize)> {
    (expansion.made.iter())
        .map(|band| (band.low, band.high, band.filament))
        .collect()
}

#[test]
fn bands_and_gaps_go_up_the_object_on_its_layers() {
    let out = made(&example(), &grid(60.0, 0.2));
    assert_eq!(
        heights(&out),
        [(2.0, 12.0, 1), (22.0, 32.0, 2), (42.0, 52.0, 3)]
    );
    assert!(!out.clipped && !out.cut_off);
    // A first layer of 0.25 moves every edge.
    let out = made(&example(), &grid(60.0, 0.25));
    assert_eq!(heights(&out)[0], (2.05, 12.05, 1));
    // Halfway between two layers goes up; without snapping nothing moves.
    let mut typed = example();
    typed.start = 2.1;
    assert_eq!(made(&typed, &grid(60.0, 0.2)).made[0].low, 2.2);
    typed.snap = false;
    assert_eq!(made(&typed, &grid(60.0, 0.2)).made[0].low, 2.1);
    typed.gap.height = 0.0;
    let out = made(&typed, &grid(60.0, 0.2));
    assert_eq!(out.made[0].high, out.made[1].low);
}

#[test]
fn a_pattern_ends_with_the_object() {
    let mut pattern = example();
    pattern.repeat = 0;
    assert_eq!(made(&pattern, &grid(60.0, 0.2)).bands, 3);
    let out = made(&pattern, &grid(48.0, 0.2));
    assert!(out.clipped && !out.cut_off);
    assert_eq!(out.made[2].high, 48.0);
    // 5 filaments 3 times are 15 bands, of which 17 mm hold 9.
    pattern.sequence = vec![4, 2, 1, 3, 5];
    (pattern.start, pattern.band, pattern.repeat) = (0.0, 1.0, 3);
    (pattern.gap.height, pattern.sequence_gap.height) = (1.0, 1.0);
    let out = made(&pattern, &grid(60.0, 0.2));
    assert_eq!((out.bands, out.planned, out.cut_off), (15, 15, false));
    let out = made(&pattern, &grid(17.0, 0.2));
    assert_eq!((out.bands, out.cut_off, out.last_filament), (9, true, 3));
    // Bands thinner than a layer are left out.
    pattern.band = 0.05;
    assert!(made(&pattern, &grid(60.0, 0.2)).dropped > 0);
}

#[test]
fn each_kind_of_gap_prints_with_what_it_is_given() {
    let mut pattern = example();
    pattern.gap = gap(10.0, GapUse::Fixed, 4);
    let out = made(&pattern, &grid(60.0, 0.2));
    let filaments: Vec<usize> = out.made.iter().map(|band| band.filament).collect();
    assert_eq!(filaments, [1, 4, 2, 4, 3]);
    assert_eq!(out.bands, 3);
    // Two passes: nothing between them while that gap is the object's.
    pattern.repeat = 2;
    assert_eq!(made(&pattern, &grid(200.0, 0.2)).made.len(), 10);
    // Each kind goes through the sequence by itself.
    pattern.start = 0.0;
    pattern.band = 2.0;
    pattern.gap = gap(1.0, GapUse::Sequence, 0);
    pattern.sequence_gap = gap(3.0, GapUse::Sequence, 0);
    for sequence in [vec![1, 2, 3], vec![1, 2, 3, 4], vec![2, 4, 1, 3, 5]] {
        pattern.sequence = sequence;
        let out = made(&pattern, &grid(400.0, 0.2));
        assert_eq!(out.made.len(), 2 * out.bands - 1);
        for three in out.made.windows(3).filter(|three| three[1].gap) {
            assert_ne!(three[1].filament, three[0].filament);
            assert_ne!(three[1].filament, three[2].filament);
        }
    }
    pattern.sequence = vec![1, 2, 3];
    let out = made(&pattern, &grid(400.0, 0.2));
    let gaps: Vec<usize> = [1, 3, 5].map(|at| out.made[at].filament).to_vec();
    assert_eq!(gaps, [3, 1, 2]);
    // With two it is at least not the band below it.
    pattern.sequence = vec![1, 2];
    let out = made(&pattern, &grid(100.0, 0.2));
    assert!((out.made.windows(2)).all(|two| !two[1].gap || two[0].filament != two[1].filament));
}

#[test]
fn what_makes_nothing_says_why() {
    type Change = fn(&mut HeightPattern);
    let cases: [(Change, PatternProblem); 9] = [
        (|p| p.sequence.clear(), PatternProblem::NoSequence),
        (|p| p.sequence[0] = 0, PatternProblem::FilamentsStartAtOne),
        (|p| p.sequence[0] = 6, PatternProblem::NoFilament(6, 5)),
        (|p| p.band = 0.0, PatternProblem::NoBandHeight),
        (|p| p.band = f64::NAN, PatternProblem::NoBandHeight),
        (|p| p.gap.height = -1.0, PatternProblem::GapBelowZero),
        (|p| p.start = -1.0, PatternProblem::StartBelowZero),
        (
            |p| p.gap.uses = GapUse::Fixed,
            PatternProblem::NoGapFilament,
        ),
        (|p| p.start = 70.0, PatternProblem::NothingFits),
    ];
    for (change, problem) in cases {
        let mut pattern = example();
        change(&mut pattern);
        assert_eq!(expand_pattern(&pattern, &grid(60.0, 0.2), 5), Err(problem));
    }
}

#[test]
fn layers_are_counted_on_the_objects_own() {
    let grid = grid(60.0, 0.25);
    assert_eq!(grid.start_of(0.0), 0.0);
    assert_eq!(grid.start_of(2.0), 0.45);
    assert_eq!(grid.start_of(1e9), 60.0);
}

#[test]
fn the_changes_are_the_bands_and_what_lies_between() {
    let band = |low, high, filament| Band {
        low,
        high,
        filament,
        layer_height: 0.2,
        gap: false,
    };
    let spaced = [band(2.0, 12.0, 2), band(22.0, 32.0, 3), band(42.0, 52.0, 2)];
    assert_eq!(
        pattern_changes(&spaced, 60.0, 1),
        [[1, 2], [2, 1], [1, 3], [3, 1], [1, 2], [2, 1]]
    );
    let ends = [band(0.0, 10.0, 2), band(50.0, 60.0, 3)];
    assert_eq!(pattern_changes(&ends, 60.0, 1), [[2, 1], [1, 3]]);
    let touching = [band(0.0, 10.0, 2), band(10.0, 20.0, 3), band(20.0, 30.0, 3)];
    assert_eq!(pattern_changes(&touching, 30.0, 1), [[2, 3]]);
    assert!(pattern_changes(&[], 30.0, 1).is_empty());
}

fn tall() -> (Model, u64) {
    let bed = Bed {
        min: [0.0, 0.0],
        max: [200.0, 200.0],
    };
    let mut model = Model::new();
    (model.add_primitive(Some(&bed), None, "Cube", Some(&[10.0, 10.0, 120.0]))).expect("a cube");
    let object = model.objects()[0].id();
    (model, object)
}

fn hand(low: f64, high: f64, filament: usize) -> LayerRange {
    range_of(&Band {
        low,
        high,
        filament,
        layer_height: 0.2,
        gap: false,
    })
}

#[test]
fn a_pattern_is_one_thing_among_the_ranges() {
    let (mut model, object) = tall();
    let ranges = |model: &Model| model.objects()[0].layer_ranges();
    let hand_made = vec![hand(5.0, 7.0, 3), hand(100.0, 110.0, 3)];
    model
        .set_height_ranges(None, object, hand_made)
        .expect("ranges");
    let mut pattern = example();
    pattern.gap = gap(10.0, GapUse::Fixed, 4);
    let grid = grid(120.0, 0.2);
    let bands = made(&pattern, &grid).made;
    assert_eq!(pattern_clashes(&ranges(&model), &bands, None), [[5.0, 7.0]]);
    let id = model
        .set_height_pattern(None, object, pattern.clone(), bands)
        .expect("a pattern");
    assert_eq!(id, 1);
    // The five of the pattern, and the one it does not touch.
    assert_eq!(ranges(&model).len(), 6);
    let held = model.objects()[0].height_patterns()[0].clone();
    assert!(pattern_clashes(&ranges(&model), &held.made, Some(&held)).is_empty());
    let owned = |model: &Model| {
        let patterns = model.objects()[0].height_patterns();
        (ranges(model).iter())
            .filter(|range| pattern_owns(patterns, range))
            .count()
    };
    assert_eq!(owned(&model), 5);

    // By hand: band 2 another filament, band 3 gone and another over its
    // place, a gap another layer height.
    let mut changed = ranges(&model);
    changed[1].settings[1].1 = "0.1".into();
    changed[2].settings[0].1 = "4".into();
    changed[4] = hand(43.0, 50.0, 1);
    model
        .set_height_ranges(None, object, changed)
        .expect("ranges");
    let edits: Vec<_> = (pattern_edits(&ranges(&model), &held).iter())
        .map(|(number, _, edit)| (*number, *edit))
        .collect();
    assert_eq!(
        edits,
        [
            (None, HandEdit::Settings),
            (Some(2), HandEdit::Filament(4)),
            (Some(3), HandEdit::Gone)
        ]
    );
    assert_eq!(owned(&model), 2);
    let health = PatternHealth::of(&ranges(&model), &held, 3, 0.16);
    assert!(health.modified && health.stale);
    assert_eq!(health.missing, [4]);
    model
        .reset_height_pattern_bands(None, object, id)
        .expect("reset");
    assert!(PatternHealth::of(&ranges(&model), &held, 5, 0.2).is_well());
    assert_eq!(ranges(&model).len(), 6);

    // Made again with fewer bands, its old ranges go with it.
    pattern.id = id;
    pattern.sequence = vec![2];
    let bands = made(&pattern, &grid).made;
    model
        .set_height_pattern(None, object, pattern, bands)
        .expect("a pattern");
    assert_eq!(ranges(&model).len(), 2);
    assert_eq!(model.objects()[0].height_patterns().len(), 1);

    let mut loose = model.clone();
    loose
        .remove_height_pattern(None, object, id, false)
        .expect("detached");
    assert_eq!(ranges(&loose).len(), 2);
    assert!(loose.objects()[0].height_patterns().is_empty());
    model
        .remove_height_pattern(None, object, id, true)
        .expect("removed");
    assert_eq!(ranges(&model).len(), 1);
    assert!(model.remove_height_pattern(None, object, id, true).is_err());
}
