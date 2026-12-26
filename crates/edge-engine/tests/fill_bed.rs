//! "Fill bed with copies" on a model (Jobs/FillBedJob.cpp): how many copies
//! a plate gets, how far apart they stand and what they go round.

use edge_config::{Settings, Value};
use edge_engine::{ArrangeOptions, ArrangeScope, Bed, FillLayout, FillOptions, Mesh, Model};
use edge_mesh::primitives::cuboid;

const BED: Bed = Bed {
    min: [0.0, 0.0],
    max: [200.0, 100.0],
};

/// A 30 × 20 × 10 box standing on the first plate.
fn a_box() -> (tempfile::TempDir, Model, u64) {
    a_shape(cuboid([0.0; 3], [30.0, 20.0, 10.0]))
}

fn a_shape(soup: Vec<[[f32; 3]; 3]>) -> (tempfile::TempDir, Model, u64) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("box.stl");
    let mesh = Mesh::from_triangle_soup(soup);
    std::fs::write(&path, edge_mesh::stl::to_binary(&mesh)).unwrap();
    let mut model = Model::open(&path).unwrap();
    model.arrange(Some(&BED), None).unwrap();
    let copy = model.objects()[0].copies()[0].id();
    (dir, model, copy)
}

fn grid(gap: f64) -> FillOptions {
    FillOptions {
        gap,
        layout: FillLayout::Grid,
        edge: 5.0,
        ..FillOptions::default()
    }
}

/// The boxes of what stands on a plate, from its corner.
fn boxes(model: &Model, plate: u32) -> Vec<[f64; 4]> {
    let plate = model.plates().iter().find(|p| p.id() == plate).unwrap();
    (plate.copies().iter())
        .map(|copy| {
            let outline = model.outline(*copy).unwrap();
            let of = |axis: usize, pick: fn(f64, f64) -> f64, from: f64| {
                outline.iter().map(|p| p[axis]).fold(from, pick)
            };
            [
                of(0, f64::min, f64::MAX),
                of(1, f64::min, f64::MAX),
                of(0, f64::max, f64::MIN),
                of(1, f64::max, f64::MIN),
            ]
        })
        .collect()
}

/// How near the nearest two stand, by their boxes.
fn nearest(boxes: &[[f64; 4]]) -> f64 {
    let mut least = f64::MAX;
    for (k, a) in boxes.iter().enumerate() {
        for b in &boxes[k + 1..] {
            let x = (b[0] - a[2]).max(a[0] - b[2]);
            let y = (b[1] - a[3]).max(a[1] - b[3]);
            least = least.min(x.max(y));
        }
    }
    least
}

#[test]
fn a_grid_fills_the_plate_at_the_gap_asked_for() {
    let (_dir, mut model, copy) = a_box();
    let (own, options) = (Settings::default(), ArrangeOptions::default());
    let plan = model
        .fill_plan(&BED, &own, &options, &grid(3.0), copy, None)
        .unwrap();
    // 190 x 90 inside the margin: five of 33 by four of 23.
    assert_eq!((plan.copies, plan.exact), (5 * 4, true));
    let new = model
        .fill_bed(&BED, &own, &options, &grid(3.0), copy, None)
        .unwrap();
    assert_eq!(new.len(), 19);
    let stand = boxes(&model, 1);
    assert_eq!(stand.len(), 20);
    assert!((nearest(&stand) - 3.0).abs() < 1e-3, "{}", nearest(&stand));
    assert!(
        stand
            .iter()
            .all(|b| b[0] >= 4.999 && b[1] >= 4.999 && b[2] <= 195.001 && b[3] <= 95.001)
    );
    // Each an object of its own, numbered.
    assert_eq!(model.objects().len(), 20);
    assert!(model.objects()[1].name().ends_with(" 2"));
    // Full: nothing more, and nothing moved.
    let again = model
        .fill_bed(&BED, &own, &options, &grid(3.0), copy, None)
        .unwrap();
    assert_eq!((again.len(), boxes(&model, 1)), (0, stand));
}

/// "Avoid nozzle reach zones": copies filled in and objects arranged stand
/// where both nozzles reach, whatever shape that is.
#[test]
fn what_one_nozzle_alone_reaches_is_left_free() {
    let settings = |right: &str| {
        let mut own = Settings::default();
        let mut many = |key: &str, values: &[&str]| {
            let values = values.iter().map(|value| (*value).to_owned()).collect();
            own.insert(key, Value::Many(values));
        };
        many("nozzle_diameter", &["0.4", "0.4"]);
        many("printable_area", &["0x0", "200x0", "200x100", "0x100"]);
        many(
            "extruder_printable_area",
            &["0x0,170x0,170x100,0x100", right],
        );
        own
    };
    let avoiding = ArrangeOptions {
        avoid_reach: true,
        ..ArrangeOptions::default()
    };
    // The left side of what both reach goes up straight, or leans to the
    // bed's corner.
    for (right, foot, top) in [
        ("30x0,200x0,200x100,30x100", 30.0, 30.0),
        ("30x0,200x0,200x100,0x100", 30.0, 0.0),
    ] {
        let own = settings(right);
        let within = |boxes: &[[f64; 4]]| {
            boxes.iter().all(|b| {
                let left = foot + (top - foot) * b[1].clamp(0.0, 100.0) / 100.0;
                b[0] >= left - 1e-3 && b[2] <= 170.001
            })
        };
        for layout in [FillLayout::Grid, FillLayout::Compact] {
            let fill = FillOptions {
                layout,
                ..grid(3.0)
            };
            let filled = |options: &ArrangeOptions| {
                let (_dir, mut model, copy) = a_box();
                model
                    .fill_bed(&BED, &own, options, &fill, copy, None)
                    .unwrap();
                boxes(&model, 1)
            };
            let (free, all) = (filled(&avoiding), filled(&ArrangeOptions::default()));
            assert!(within(&free), "{right} {layout:?}: {free:?}");
            assert!(!within(&all), "{right} {layout:?}");
            assert!(free.len() >= 8 && free.len() < all.len(), "{}", free.len());
        }
        // Arranged: two plates of them now, each within.
        let (_dir, mut model, copy) = a_box();
        model
            .fill_bed(
                &BED,
                &own,
                &ArrangeOptions::default(),
                &grid(3.0),
                copy,
                None,
            )
            .unwrap();
        let all = ArrangeScope::All { leave: &[] };
        model
            .arrange_with(Some(&BED), Some(&own), &avoiding, all)
            .unwrap();
        assert!(model.plates().len() > 1);
        for plate in model.plates() {
            let stand = boxes(&model, plate.id());
            assert!(within(&stand), "{right}: {stand:?}");
        }
    }
}

#[test]
fn the_second_plate_is_filled_round_what_stands_there() {
    let (_dir, mut model, copy) = a_box();
    let (own, options) = (Settings::default(), ArrangeOptions::default());
    let second = model.add_plate(Some(&BED)).unwrap();
    let first = boxes(&model, 1);
    let two = model
        .clone_copies(Some(&BED), &[copy, copy], Some(second))
        .unwrap();
    let before = boxes(&model, second);
    for layout in [FillLayout::Grid, FillLayout::Compact] {
        let mut model = model.clone();
        let fill = FillOptions {
            layout,
            ..grid(2.0)
        };
        let plan = model
            .fill_plan(&BED, &own, &options, &fill, two[0], None)
            .unwrap();
        let new = model
            .fill_bed(&BED, &own, &options, &fill, two[0], None)
            .unwrap();
        let stand = boxes(&model, second);
        assert_eq!(boxes(&model, 1), first);
        assert_eq!(stand.len(), new.len() + 2);
        // The other object where it was, the rest clear of it and of each
        // other.
        assert!(stand.contains(&before[1]), "{layout:?}");
        assert!(nearest(&stand) > 1.99, "{layout:?}: {}", nearest(&stand));
        assert!(new.len() >= 10, "{layout:?}: {}", new.len());
        if plan.exact {
            assert_eq!(plan.copies, new.len() + 1);
        }
    }
}

#[test]
fn supports_and_a_kept_front_edge_leave_room() {
    // A table: its top hangs over all round.
    let mut table = cuboid([10.0, 8.0, 0.0], [20.0, 12.0, 8.0]);
    table.extend(cuboid([0.0, 0.0, 8.0], [30.0, 20.0, 10.0]));
    let (_dir, model, copy) = a_shape(table);
    let options = ArrangeOptions::default();
    let mut own = Settings::default();
    let plan = |own: &Settings, fill: FillOptions| {
        model
            .fill_plan(&BED, own, &options, &fill, copy, None)
            .unwrap()
    };
    assert_eq!(plan(&own, grid(3.0)).copies, 20);
    // 40 mm of the front: two rows of the four; turned, one of eight.
    let front = FillOptions {
        front: Some(40.0),
        rotate: true,
        ..grid(3.0)
    };
    assert_eq!(plan(&own, front).copies, 10);
    // With supports 6 mm are kept, unless that is not wanted.
    own.insert("enable_support", Value::One("1".into()));
    let kept = plan(&own, grid(3.0));
    assert_eq!((kept.clearance, kept.copies), (6.0, 5 * 3));
    let ignored = FillOptions {
        ignore_clearance: true,
        ..grid(3.0)
    };
    assert_eq!(plan(&own, ignored).copies, 20);
}

/// A round bed is filled to its edge in a grid too, and what would stand in
/// a corner of the box round it is left out (FillBedPack.cpp
/// `grid_for_rotation`).
#[test]
fn a_round_bed_is_filled_within_its_edge() {
    let corners = (0..72).map(|k| {
        let turn = f64::from(k) * std::f64::consts::PI / 36.0;
        format!("{:.4}x{:.4}", 100.0 * turn.cos(), 100.0 * turn.sin())
    });
    let mut own = Settings::default();
    own.insert("printable_area", Value::Many(corners.collect()));
    let bed = Bed {
        min: [-100.0; 2],
        max: [100.0; 2],
    };
    for layout in [FillLayout::Grid, FillLayout::Compact] {
        let (_dir, mut model, copy) = a_box();
        let fill = FillOptions {
            layout,
            ..grid(2.0)
        };
        model
            .fill_bed(&bed, &own, &ArrangeOptions::default(), &fill, copy, None)
            .unwrap();
        let boxes = boxes(&model, 1);
        // 95 mm of radius would hold 40 with nothing left over.
        assert!(
            (26..=40).contains(&boxes.len()),
            "{layout:?} {}",
            boxes.len()
        );
        let far = (boxes.iter())
            .map(|b| b[0].abs().max(b[2].abs()).hypot(b[1].abs().max(b[3].abs())))
            .fold(0.0, f64::max);
        assert!(far <= 95.01, "{layout:?}: {far}");
        assert!(nearest(&boxes) > 1.99, "{layout:?}");
    }
}
