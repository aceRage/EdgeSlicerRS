//! Values of the reference's own tests (tests/libslic3r/test_image_fill.cpp)
//! where it has them, else worked out by hand.

use super::super::png::tests::picture;
use super::*;

const HERE: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];
const UP: [f64; 3] = [0.0, 0.0, 1.0];
const RED: Rgb = [1.0, 0.0, 0.0];
const GREEN: Rgb = [0.0, 1.0, 0.0];
const BLUE: Rgb = [0.0, 0.0, 1.0];
const BLACK: Rgb = [0.0; 3];
const WHITE: Rgb = [1.0; 3];
const TWO: [(usize, Rgb); 2] = [(1, BLACK), (2, WHITE)];

/// Red, green and blue side by side.
fn bands() -> Option<Arc<Pixels>> {
    let file = picture(3, &[[255, 0, 0], [0, 255, 0], [0, 0, 255]]);
    Some(Arc::new(Pixels::read(&file).unwrap()))
}

fn laid(line: &str, high: [f64; 3], to_plate: &Matrix) -> Laid {
    let params = Params::read(line).unwrap();
    Laid::new(params, bands(), None, ([0.0; 3], high), to_plate).unwrap()
}

fn line(points: &[(f64, f64)]) -> Vec<Point2> {
    points
        .iter()
        .map(|(x, y)| Point2::from_mm(*x, *y))
        .collect()
}

/// So many samples of one colour each, `apart` mm from one another.
fn in_row(apart: f32, colours: impl IntoIterator<Item = Option<Rgb>>) -> Vec<Sample> {
    (colours.into_iter().enumerate())
        .map(|(at, colour)| Sample {
            at: [f64::from(at as f32 * apart), 0.0],
            along: at as f32 * apart,
            colour,
        })
        .collect()
}

#[test]
fn a_line_has_the_colours_it_goes_over() {
    let own = laid("v=1;axis=2", [9.0, 3.0, 0.0], &HERE);
    let all = samples(
        &line(&[(0.0, 1.5), (9.0, 1.5)]),
        1.0,
        |a, b| (b[0] - a[0]).hypot(b[1] - a[1]),
        |[x, y], _| own.colour([x, y, 0.0], UP),
    );
    assert_eq!(all.len(), 10);
    assert_eq!(
        [1, 4, 7].map(|at: usize| all[at].colour),
        [RED, GREEN, BLUE].map(Some)
    );
    assert_eq!((all[4].along, all[9].along), (4.0, 9.0));
}

#[test]
fn a_gradient_goes_from_one_stop_to_the_next() {
    let own = Params::read("v=1;g=1;gd=0;ga=0,0,0;gb=0.5,0,0;gc=1,1,1;g3=1").unwrap();
    let own = Laid::new(own, None, None, ([0.0; 3], [10.0, 1.0, 1.0]), &HERE).unwrap();
    let at = |x: f64| own.colour([x, 0.5, 1.0], UP).unwrap();
    assert_eq!(
        [at(0.0), at(5.0), at(10.0)],
        [BLACK, [0.5, 0.0, 0.0], WHITE]
    );
    assert_eq!(at(7.5), [0.75, 0.5, 0.5]);
}

/// The box of the picture is the part's before it is turned, scaled and moved.
#[test]
fn a_turned_scaled_or_mirrored_part_takes_its_picture_along() {
    let box_ = [9.0, 3.0, 2.0];
    // A quarter turn, twice as large, 100 mm along x.
    let turned = [
        [0.0, -2.0, 0.0, 100.0],
        [2.0, 0.0, 0.0, 0.0],
        [0.0, 0.0, 2.0, 0.0],
    ];
    let own = laid("v=1;axis=2", box_, &turned);
    let at = |y: f64| own.colour([97.0, y, 4.0], UP).unwrap();
    assert_eq!([at(1.0), at(9.0), at(17.0)], [RED, GREEN, BLUE]);
    let mirrored = [
        [-1.0, 0.0, 0.0, 9.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let own = laid("v=1;axis=2", box_, &mirrored);
    let at = |x: f64| own.colour([x, 1.0, 2.0], UP).unwrap();
    assert_eq!([at(1.0), at(4.0), at(8.0)], [BLUE, GREEN, RED]);
    assert!(own.lands([1.0, 1.0, 2.0], UP));
}

/// A slope of a part scaled more one way than another: square to it on the
/// plate is square to it on the part.
#[test]
fn what_is_square_to_a_surface_stays_so() {
    let flatter = [
        [4.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let own = laid("v=1", [1.0; 3], &flatter);
    // Rises 1 in 1 on the part, 1 in 4 on the plate.
    let way = own.way([-1.0, 0.0, 4.0]);
    assert!((way[0] + 0.5f32.sqrt()).abs() < 1e-6 && (way[2] - 0.5f32.sqrt()).abs() < 1e-6);
}

#[test]
fn a_picture_lands_on_what_faces_it() {
    let box_ = [10.0; 3];
    let sides = [[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], UP, [0.0, 0.0, -1.0]];
    let on = |line: &str| {
        let own = laid(line, box_, &HERE);
        sides.map(|way| own.lands([9.0, 5.0, 5.0], way))
    };
    assert_eq!(on("v=1;axis=2"), [false, false, true, false]);
    assert_eq!(on("v=1;axis=2;an=1"), [false, false, false, true]);
    assert_eq!(on("v=1;axis=2;pf=1"), [false, false, true, true]);
    assert_eq!(on("v=1;axis=2;pf=2"), [true; 4]);
    assert_eq!(on("v=1;proj=3"), [true; 4]);
    // Round z, at a place out along x.
    assert_eq!(on("v=1;proj=1;axis=2"), [true, false, false, false]);
}

#[test]
fn round_and_boxed_pictures_find_their_side() {
    let round = laid("v=1;proj=1;axis=2", [10.0; 3], &HERE);
    let at = |x: f64, y: f64| round.colour([x, y, 5.0], UP);
    // Half way round is +x, a quarter -y.
    assert_eq!(
        [at(9.0, 5.0), at(5.0, 1.0), at(5.0, 9.0)],
        [GREEN, RED, BLUE].map(Some)
    );
    assert_eq!(at(5.0, 5.0), None, "on the axis");
    let along = |line: &str, way: [f64; 3]| laid(line, [9.0; 3], &HERE).colour([1.0; 3], way);
    assert_eq!(along("v=1;proj=3", [0.0, 1.0, 0.0]), Some(RED));
    assert_eq!(along("v=1;proj=3;bm=1", [0.0, 1.0, 0.0]), Some(BLUE));
    assert_eq!(along("v=1;proj=3;bm=1", [0.0, -1.0, 0.0]), Some(RED));
    assert_eq!(along("v=1;proj=3", [0.0; 3]), None);
    assert_eq!(
        along("v=1;proj=2", UP),
        None,
        "a print has no such coordinates"
    );
}

#[test]
fn a_picture_is_moved_turned_scaled_and_tiled() {
    let at = |line: &str, x: f64| laid(line, [9.0; 3], &HERE).colour([x, 4.5, 9.0], UP);
    assert_eq!(at("v=1;pu=0.333", 4.5), Some(RED));
    assert_eq!(
        [at("v=1;su=0.5", 4.5), at("v=1;su=0.5", 1.0)],
        [Some(GREEN), None]
    );
    assert_eq!(at("v=1;su=0.5;pt=1", 1.0), Some(BLUE));
    assert_eq!(
        [at("v=1;pr=180", 1.0), at("v=1;fu=1", 1.0)],
        [Some(BLUE); 2]
    );
}

/// A part that was cut keeps its piece of the picture (`bx`, `fr`).
#[test]
fn the_parts_own_box_goes_before_the_rows() {
    let part = Params::read("v=1;bx=0,0,0,18,3,2;fr=1,0,0,9,0,1,0,0,0,0,1,0").unwrap();
    let row = Params::read("v=1;axis=2").unwrap();
    let own = Laid::new(
        row,
        bands(),
        Some(&part),
        ([0.0; 3], [9.0, 3.0, 2.0]),
        &HERE,
    )
    .unwrap();
    // 1 mm along the piece is 10 of 18 along the whole.
    let at = |x: f64| own.colour([x, 1.0, 2.0], UP).unwrap();
    assert_eq!([at(1.0), at(8.0)], [GREEN, BLUE]);
}

#[test]
fn a_flat_part_has_no_picture() {
    let flat = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0; 4]];
    assert!(Laid::new(Params::default(), None, None, ([0.0; 3], [1.0; 3]), &flat).is_none());
}

#[test]
fn one_colour_is_one_run_and_grey_is_shared_out() {
    let all = runs(&in_row(0.4, [Some(WHITE); 20]), &TWO, 0.4, None);
    assert_eq!(
        all,
        [Run {
            from: 0.0,
            to: 19.0 * 0.4,
            filament: 2
        }]
    );
    let grey = runs(&in_row(0.4, [Some([0.5; 3]); 40]), &TWO, 0.0, None);
    assert_eq!(grey.len(), 40, "every other one");
}

#[test]
fn darker_bands_have_more_of_the_dark_filament() {
    let shades = (0..240).map(|at| Some([1.0 - (at / 30) as f32 / 7.0; 3]));
    let all = runs(&in_row(1.0, shades), &TWO, 0.0, None);
    let dark: Vec<usize> = (0..8)
        .map(|band| {
            let within = |at: &usize| {
                let along = *at as f32;
                (all.iter()).any(|run| run.filament == 1 && run.from <= along && along <= run.to)
            };
            (band * 30..(band + 1) * 30).filter(within).count()
        })
        .collect();
    assert!(
        dark.is_sorted() && dark[0] == 0 && dark[7] == 30,
        "{dark:?}"
    );
}

#[test]
fn a_run_shorter_than_the_line_is_wide_joins_its_neighbour() {
    let light = |at: usize| at == 10 || (30..=34).contains(&at);
    let row = in_row(
        1.0,
        (0..40).map(|at| Some(if light(at) { WHITE } else { BLACK })),
    );
    let all = runs(&row, &TWO, 2.0, None);
    let expected = [(0.0, 29.0, 1), (30.0, 34.0, 2), (35.0, 39.0, 1)];
    assert_eq!(
        all,
        expected.map(|(from, to, filament)| Run { from, to, filament })
    );
    assert_eq!(ends(&all), [29.5, 34.5]);
}

#[test]
fn where_the_picture_does_not_reach_is_the_parts_own_filament() {
    let mut row = in_row(
        0.4,
        (0..30).map(|at| (!(10..20).contains(&at)).then_some(WHITE)),
    );
    let kinds = |all: Vec<Run>| all.iter().map(|run| run.filament).collect::<Vec<_>>();
    let colours = [WHITE, WHITE, GREEN, BLUE];
    let bare = Bare {
        at: &|_| 3,
        colours: &colours,
    };
    // Painted in two under the picture.
    let two = Bare {
        at: &|[x, _]| if x < 6.0 { 3 } else { 4 },
        colours: &colours,
    };
    assert_eq!(kinds(runs(&row, &TWO, 0.4, None)), [2]);
    assert_eq!(kinds(runs(&row, &TWO, 0.4, Some(&two))), [2, 3, 4, 2]);
    let all = runs(&row, &TWO, 0.4, Some(&bare));
    assert_eq!((all[1].from, all[1].to), (4.0, 19.0 * 0.4));
    assert_eq!(kinds(all), [2, 3, 2]);
    for sample in &mut row {
        sample.colour = None;
    }
    assert_eq!(kinds(runs(&row, &TWO, 0.4, Some(&bare))), [3]);
    for (at, sample) in row.iter_mut().enumerate() {
        sample.colour = (at != 15).then_some(WHITE);
    }
    assert_eq!(kinds(runs(&row, &TWO, 1.0, Some(&bare))), [2]);
}

#[test]
fn a_line_is_cut_where_it_is_told_and_nothing_of_it_is_lost() {
    let bent = line(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]);
    let pieces = cut(&bent, &[4.0, 10.0, 12.5]);
    let expected = [
        line(&[(0.0, 0.0), (4.0, 0.0)]),
        line(&[(4.0, 0.0), (10.0, 0.0)]),
        line(&[(10.0, 0.0), (10.0, 2.5)]),
        line(&[(10.0, 2.5), (10.0, 10.0)]),
    ];
    assert_eq!(pieces, expected);
    let pieces = cut(&bent, &[5.0, 5.0, 40.0]);
    assert_eq!(
        pieces.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 0, 3, 0]
    );
    assert_eq!(cut(&bent, &[]), [bent]);
}

/// The reference cuts a top surface's line at 1, 2, 3 and 4 mm here.
#[test]
fn a_change_does_not_come_earlier_the_more_there_are_before_it() {
    let row = in_row(1.0, (0..10).map(|at| Some([BLACK, WHITE][at / 2 % 2])));
    assert_eq!(ends(&runs(&row, &TWO, 1.0, None)), [1.5, 3.5, 5.5, 7.5]);
}

/// The outer wall of a 20 mm cube on a layer in 0.42 mm lines, with a picture
/// on it that goes from white to black in 240 steps, as the reference's
/// G-code has it. Its first grey is as far from the red as from the blue but
/// for the rounding; added up unfused it starts with 1.9 mm of the blue.
#[test]
fn a_grey_goes_to_the_filament_the_reference_gives_it() {
    let own: Vec<(usize, Rgb)> = [
        (1, [255, 255, 255]),
        (2, [224, 32, 32]),
        (3, [32, 32, 224]),
        (4, [240, 224, 0]),
    ]
    .map(|(filament, colour)| (filament, colour.map(|part: u8| f32::from(part) / 255.0)))
    .to_vec();
    let all = samples(
        &line(&[(19.79, 0.0), (0.21, 0.0)]),
        0.42,
        |a, b| (b[0] - a[0]).hypot(b[1] - a[1]),
        |[x, _], _| {
            let column = (x / 20.0 * 240.0).floor();
            Some([(255.0 - (column * 255.0 / 239.0).floor()) as f32 / 255.0; 3])
        },
    );
    let runs = runs(&all, &own, 0.42, None);
    let filaments: Vec<usize> = runs.iter().map(|run| run.filament).collect();
    assert_eq!(filaments, [2, 3, 4, 1]);
    for (end, theirs) in ends(&runs).into_iter().zip([3.541, 13.956, 17.705]) {
        assert!((end - theirs).abs() < 0.001, "{end} {theirs}");
    }
}
