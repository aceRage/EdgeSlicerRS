use std::sync::Arc;

use super::*;
use crate::{airbrush::Record, raycast::Tree};

/// A block of 20 x 20 x 10 mm with its corner at the origin, its faces in
/// squares of 1 mm.
fn block() -> Arc<Mesh> {
    let mut mesh = Mesh::default();
    let mut corners: FxHashMap<[i32; 3], u32> = FxHashMap::default();
    let size = [20, 20, 10];
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for (side, far) in [(0, false), (size[axis], true)] {
            for i in 0..size[u] {
                for j in 0..size[v] {
                    let mut at = |du: i32, dv: i32| {
                        let mut p = [0; 3];
                        (p[axis], p[u], p[v]) = (side, i + du, j + dv);
                        *corners.entry(p).or_insert_with(|| {
                            mesh.vertices.push(p.map(|c| c as f32));
                            mesh.vertices.len() as u32 - 1
                        })
                    };
                    let [a, b, c, d] = [at(0, 0), at(1, 0), at(1, 1), at(0, 1)];
                    mesh.triangles.extend(if far {
                        [[a, b, c], [a, c, d]]
                    } else {
                        [[a, c, b], [a, d, c]]
                    });
                }
            }
        }
    }
    Arc::new(mesh)
}

fn surface() -> Surface {
    let mesh = block();
    let tree = Arc::new(Tree::new(&mesh));
    Surface::new(mesh, tree)
}

fn stops(list: &[(u8, f32)]) -> Vec<Stop> {
    (list.iter())
        .map(|&(filament, at)| Stop { filament, at })
        .collect()
}

/// A field filled from nothing.
fn filled(surface: &Surface, recipe: &Recipe) -> Field {
    let mut field = Field::default();
    let changed = field.fill(surface, recipe, Under::Held, &mut None).unwrap();
    assert_eq!(changed.len(), field.len());
    field
}

/// How much of each slot's filament there is at a point of a face.
fn at(field: &Field, p: [f64; 3], facing: u8) -> Weights {
    field
        .cell(field.key_of(p, facing))
        .copied()
        .unwrap_or_default()
}

const TOP: u8 = 4;
const BACK: u8 = 2;

fn along_x(list: &[(u8, f32)]) -> Recipe {
    Recipe {
        stops: stops(list),
        start: [2.0, 10.0, 10.0],
        end: [18.0, 10.0, 10.0],
        ..Recipe::default()
    }
}

/// The recipe of the reference's own test, as its `to_string` writes it.
#[test]
fn a_recipe_is_written_and_read_as_the_reference_does() {
    let recipe = Recipe {
        kind: Kind::Marble,
        stops: stops(&[(3, 1.0), (0, 0.0), (2, 0.4)]),
        start: [1.5, -2.0, 3.0],
        end: [4.0, 5.0, 6.0],
        up: [0.0, 0.6, 0.8],
        scale: 12.5,
        contrast: 1.5,
        octaves: 5,
        amount: 0.2,
        seed: 777,
        opacity: 0.75,
        near: None,
    };
    let recipe = recipe.sound().unwrap();
    let text = "kind=marble;stops=0@0,2@0.4,3@1;start=1.5,-2,3;end=4,5,6;up=0,0.6,0.8;scale=12.5;contrast=1.5;octaves=5;amount=0.2;seed=777;opacity=0.75";
    assert_eq!(recipe.written(), text);
    assert_eq!(Recipe::read(text).as_ref(), Some(&recipe));
    let near = Recipe {
        near: Some(Near {
            radius: 4.0,
            hardness: 0.3,
            facing: [0.0, -1.0, 0.0],
        }),
        ..recipe
    };
    let brushed = format!("{text};area=brush;radius=4;hardness=0.3;facing=0,-1,0");
    assert_eq!(near.written(), brushed);
    assert_eq!(Recipe::read(&brushed), Some(near));

    assert_eq!(Recipe::read("kind=bogus;stops=1@0,2@1"), None);
    assert_eq!(Recipe::read("kind=noise;stops=1@0"), None);
    assert_eq!(Recipe::read("stops=1@0,2@1"), None);
    assert_eq!(Recipe::read("kind=noise;stops=1@0,2@1;scale=wide"), None);
    let many = "kind=noise;stops=1@0,2@0.1,3@0.2,4@0.3,5@0.4,6@0.5,7@0.6;scale=9000";
    let many = Recipe::read(many).unwrap();
    assert_eq!((many.stops.len(), many.scale), (MAX_STOPS, 500.0));
}

/// The values are those of the reference's own functions, compiled alone.
#[test]
fn the_noise_and_the_patterns_are_the_references() {
    let close = |ours: f32, theirs: f32| assert!((ours - theirs).abs() < 5e-6, "{ours} {theirs}");
    let cases: [(V3, [f32; 7]); 3] = [
        (
            [1.37, -2.91, 0.73],
            [
                0.352_125_3,
                0.481_878_1,
                0.331_058_3,
                0.438_591_5,
                0.0,
                0.355_279_1,
                0.716_306_7,
            ],
        ),
        (
            [12.5, 7.25, -3.6],
            [
                0.290_637_3,
                0.283_451,
                0.400_829_9,
                0.0,
                1.0,
                0.0,
                0.066_998_2,
            ],
        ),
        (
            [0.2, 0.4, 31.9],
            [
                0.509_861_4,
                0.539_641_8,
                0.225_717_9,
                0.339_740_1,
                0.0,
                0.321_893_6,
                0.818_397,
            ],
        ),
    ];
    for (p, [value, layered, spot, of_kinds @ ..]) in cases {
        close(value_noise(p, 9), value);
        close(layered_noise(p, 4, 1), layered);
        close(nearest_spot(p, 3), spot);
        let kinds = [Kind::Noise, Kind::Speckle, Kind::Camo, Kind::Marble];
        for (kind, expected) in kinds.into_iter().zip(of_kinds) {
            let recipe = Recipe {
                kind,
                scale: 4.0,
                seed: 9,
                up: [0.0, 0.6, 0.8],
                contrast: 1.5,
                amount: 0.6,
                ..Recipe::default()
            };
            close(pattern(&recipe, p), expected);
        }
    }
}

#[test]
fn stops_beside_a_point_share_it_and_hard_ones_have_a_band_each() {
    let three = stops(&[(2, 0.0), (3, 0.5), (4, 1.0)]);
    let first = |t, hard| {
        let [a, b, c, ..] = shares(&three, t, hard);
        [a, b, c]
    };
    assert_eq!(first(0.25, false), [0.5, 0.5, 0.0]);
    assert_eq!(first(-1.0, false), [1.0, 0.0, 0.0]);
    assert_eq!(first(2.0, false), [0.0, 0.0, 1.0]);
    assert_eq!(first(0.1, true), [1.0, 0.0, 0.0]);
    assert_eq!(first(0.5, true), [0.0, 1.0, 0.0]);
    assert_eq!(first(1.0, true), [0.0, 0.0, 1.0]);
}

/// Over the top of the block it is straight; down its side 10 mm to the edge
/// and 5 down, not the 11.2 through the air.
#[test]
fn distances_go_over_the_surface() {
    let surface = surface();
    let reach = Reach::new(&surface, [10.0, 10.0, 10.0]);
    let far = |p: V3| {
        let facet = surface.tree.closest(p.map(f64::from)).unwrap();
        reach.at(&surface.mesh, facet, p)
    };
    assert!((far([10.0, 15.0, 10.0]) - 5.0).abs() < 1e-4);
    assert!((far([10.0, 20.0, 5.0]) - 15.0).abs() < 0.6);
}

#[test]
fn a_linear_gradient_goes_from_one_filament_to_the_other() {
    let surface = surface();
    let recipe = along_x(&[(2, 0.0), (3, 1.0)]);
    let mut field = filled(&surface, &recipe);
    assert_eq!(field.slots(), [2, 3]);
    assert_eq!(at(&field, [1.0, 10.0, 10.0], TOP)[..2], [255, 0]);
    assert_eq!(at(&field, [19.0, 10.0, 10.0], TOP)[..2], [0, 255]);
    let middle = at(&field, [10.0, 10.0, 10.0], TOP);
    for weight in &middle[..2] {
        assert!(weight.abs_diff(128) <= 6, "{middle:?}");
    }
    assert_eq!(field.recipe(), Some(recipe.clone()));
    assert_eq!(Field::from_bytes(&field.to_bytes()), Some(field.clone()));

    // A click is no direction, and changes nothing.
    let dot = Recipe {
        end: recipe.start,
        stops: stops(&[(5, 0.0), (6, 1.0)]),
        ..recipe
    };
    let before = field.clone();
    let unfilled = field.fill(&surface, &dot, Under::Held, &mut None);
    assert_eq!(unfilled, Err(Unfilled::Direction));
    assert_eq!(field, before);

    // Its recipe goes with the filaments' numbers: 2 is gone, 3 is 2.
    field.record = Record::default();
    field.renumber(&|filament| if filament == 3 { 2 } else { 0 }, &[], &[]);
    assert_eq!(field.recipe().unwrap().stops, stops(&[(0, 0.0), (2, 1.0)]));
}

/// A click grades over the part's whole height; a turned part grades along
/// what is up as printed.
#[test]
fn a_gradient_goes_along_the_height() {
    let surface = surface();
    let mut recipe = Recipe {
        kind: Kind::AlongZ,
        stops: stops(&[(0, 0.0), (2, 1.0)]),
        start: [10.0, 0.0, 0.0],
        end: [10.0, 0.0, 10.0],
        ..Recipe::default()
    };
    let field = filled(&surface, &recipe);
    assert_eq!(field.slots(), [2]);
    // Of 255, a tenth at 1 mm and nine at 9.
    assert!(at(&field, [10.0, 0.0, 1.0], 3)[0].abs_diff(26) <= 4);
    assert!(at(&field, [10.0, 0.0, 9.0], 3)[0].abs_diff(230) <= 4);
    recipe.end = recipe.start;
    assert_eq!(filled(&surface, &recipe).cells, field.cells);
    recipe.up = [1.0, 0.0, 0.0];
    let lying = filled(&surface, &recipe);
    assert!(at(&lying, [5.0, 5.0, 10.0], TOP)[0].abs_diff(64) <= 4);
}

/// 10 mm over the top and 1 down the side is 11 of 12.
#[test]
fn a_radial_gradient_reaches_round_the_edge() {
    let surface = surface();
    let recipe = Recipe {
        kind: Kind::Radial,
        stops: stops(&[(2, 0.0), (0, 1.0)]),
        start: [10.0, 10.0, 10.0],
        end: [10.0, 22.0, 10.0],
        ..Recipe::default()
    };
    let mut reach = None;
    let mut field = Field::default();
    field
        .fill(&surface, &recipe, Under::Held, &mut reach)
        .unwrap();
    assert!(at(&field, [10.0, 10.0, 10.0], TOP)[0] > 245);
    let over = at(&field, [10.0, 20.0, 9.0], BACK)[0];
    assert!((10..40).contains(&over), "{over}");
    assert_eq!(at(&field, [10.0, 20.0, 5.0], BACK)[0], 0);
    // The distances kept give the same again.
    let mut again = Field::default();
    again
        .fill(&surface, &recipe, Under::Held, &mut reach)
        .unwrap();
    assert_eq!(again, field);
}

#[test]
fn camouflage_has_one_filament_in_a_cell_and_a_seed_makes_another() {
    let surface = surface();
    let recipe = Recipe {
        kind: Kind::Camo,
        stops: stops(&[(2, 0.0), (3, 0.5), (4, 1.0)]),
        scale: 6.0,
        seed: 42,
        ..Recipe::default()
    };
    let field = filled(&surface, &recipe);
    let mut each = [0; 3];
    for weights in field.cells.values() {
        let on: Vec<usize> = (0..MAX_SLOTS).filter(|slot| weights[*slot] > 0).collect();
        assert_eq!((on.len(), weights[on[0]]), (1, 255));
        each[on[0]] += 1;
    }
    assert!(each.iter().filter(|cells| **cells > 0).count() >= 2);
    assert_eq!(filled(&surface, &recipe).to_bytes(), field.to_bytes());
    let other = Recipe { seed: 43, ..recipe };
    assert_ne!(filled(&surface, &other).cells, field.cells);
}

/// Half strength leaves half of what was there; a ninth filament is refused
/// while the eight are used, and takes the place of one that is not.
#[test]
fn a_fill_lays_over_what_is_there() {
    let surface = surface();
    let mut field = filled(&surface, &along_x(&[(2, 0.0), (2, 1.0)]));
    let glaze = Recipe {
        opacity: 0.5,
        ..along_x(&[(3, 0.0), (3, 1.0)])
    };
    // Shown on a field of its own first, it is the same.
    let mut shown = field.like(0.0);
    shown
        .fill(&surface, &glaze, Under::Other(&field), &mut None)
        .unwrap();
    field
        .fill(&surface, &glaze, Under::Held, &mut None)
        .unwrap();
    assert_eq!(shown.cells, field.cells);
    let half = at(&field, [10.0, 10.0, 10.0], TOP);
    assert!(half[0].abs_diff(128) <= 1 && half[1].abs_diff(128) <= 1);
    assert!(u32::from(half[0]) + u32::from(half[1]) <= 255);
    // On larger cells there are fewer of them, over the same colour.
    let mut coarse = field.like(1.0);
    coarse
        .fill(&surface, &glaze, Under::Other(&field), &mut None)
        .unwrap();
    assert!(coarse.len() < field.len() / 20);
    assert!(at(&coarse, [10.0, 10.0, 10.0], TOP)[1].abs_diff(192) <= 2);

    field.slots.extend(4..=9);
    let ninth = along_x(&[(12, 0.0), (13, 1.0)]);
    field
        .fill(&surface, &ninth, Under::Held, &mut None)
        .unwrap();
    assert_eq!(field.slots()[..4], [2, 3, 12, 13]);
    let key = *field.cells.keys().min().unwrap();
    field.cells.insert(key, [1; MAX_SLOTS]);
    let more = along_x(&[(1, 0.0), (1, 1.0)]);
    let unfilled = field.fill(&surface, &more, Under::Held, &mut None);
    assert_eq!(unfilled, Err(Unfilled::Filaments));
}

/// Round the drag alone, on the side that is seen; laid again it changes
/// nothing where it was whole.
#[test]
fn the_brushs_area_limits_a_fill() {
    let surface = surface();
    let mut recipe = Recipe {
        kind: Kind::Noise,
        near: Some(Near {
            radius: 3.0,
            hardness: 1.0,
            facing: [0.0, 0.0, 1.0],
        }),
        ..along_x(&[(2, 0.0), (3, 1.0)])
    };
    recipe.start[0] = 6.0;
    recipe.end[0] = 14.0;
    let mut field = filled(&surface, &recipe);
    let whole = |field: &Field, p| {
        let [a, b, ..] = at(field, p, TOP);
        u32::from(a) + u32::from(b) >= 254
    };
    assert!(whole(&field, [6.0, 10.0, 10.0]) && whole(&field, [10.0, 12.5, 10.0]));
    assert!(whole(&field, [16.5, 10.0, 10.0]));
    assert_eq!(at(&field, [10.0, 14.0, 10.0], TOP), [0; MAX_SLOTS]);
    assert_eq!(at(&field, [18.0, 10.0, 10.0], TOP), [0; MAX_SLOTS]);
    assert!(field.cells.keys().all(|key| key & 7 == u64::from(TOP)));
    assert_eq!(
        field.fill(&surface, &recipe, Under::Held, &mut None),
        Ok(Vec::new())
    );
    // A stroke of the brush goes over its own way without adding to it: a
    // glaze with a soft rim, in one go and in four with a way back.
    let glaze = |from: f32, to: f32| Recipe {
        opacity: 0.4,
        near: Some(Near {
            radius: 3.0,
            hardness: 0.2,
            facing: [0.0, 0.0, 1.0],
        }),
        start: [from, 10.0, 10.0],
        end: [to, 10.0, 10.0],
        ..recipe.clone()
    };
    let once = filled(&surface, &glaze(6.0, 14.0));
    let mut stroke = Field::default();
    let mut passed = Passed::default();
    for (from, to) in [(6.0, 6.0), (6.0, 11.0), (11.0, 14.0), (14.0, 8.0)] {
        let under = Under::Before(&mut passed);
        (stroke.fill(&surface, &glaze(from, to), under, &mut None)).unwrap();
    }
    assert_eq!(stroke.cells.len(), once.cells.len());
    for (key, weights) in &once.cells {
        let other = stroke.cell(*key).unwrap();
        assert!((0..2).all(|slot| weights[slot].abs_diff(other[slot]) <= 1));
    }
    // Seen from below there is nothing to lay it on.
    if let Some(near) = &mut recipe.near {
        near.facing = [0.0, 0.0, -1.0];
    }
    assert!(filled(&surface, &recipe).is_empty());
}
