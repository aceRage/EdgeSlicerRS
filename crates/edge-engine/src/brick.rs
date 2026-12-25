//! Brick layers (`offset_layers`): every other wall, counted inward from the
//! one beside the outer wall, stands half a layer higher than the layer, so
//! that the seams between layers do not line up from wall to wall and a pull
//! upwards has no one plane to part. After PerimeterGenerator.cpp
//! `offset_layers_apply`.
//!
//! The first layer lies flat on the bed and the last one flat on top, which
//! is what the two layers next to them are for: the raised walls of the
//! second layer fill the half layer under them as well, and those of the
//! last but one the half that is left to its top. The reference raises the
//! walls of those two layers as well, so that the first is laid half a layer
//! above the bed and then filled under once more, and the last stands half a
//! layer out of the top over a half that nothing fills. It also counts a
//! raft's layers for the first and not for the last.

use edge_3mf::Body;
use edge_config::{ConfigError, Settings};
use edge_extrusion::Brick;
use edge_geom::{Point2, scaled};
use edge_perimeter::Perimeters;

/// The fewest layers an object has raised walls with
/// (`number_of_layers >= 4`).
const FEWEST: usize = 4;

/// How the raised walls of layer `index` are laid, of an object that has
/// `count` layers.
fn course(index: usize, count: usize) -> Brick {
    if count < FEWEST || index == 0 || index + 1 >= count {
        return Brick::FLAT;
    }
    if index + 2 == count {
        // From half up the layer to its top.
        return Brick {
            raise: 0.0,
            flow: 0.5,
        };
    }
    Brick {
        raise: 0.5,
        // Down to the flat first layer.
        flow: if index == 1 { 1.5 } else { 1.0 },
    }
}

/// One object of a group: where it stands and how many layers it has.
struct Standing {
    min: Point2,
    max: Point2,
    layers: usize,
    /// Its walls stay in their layer.
    flat: bool,
}

impl Standing {
    fn holds(&self, at: Point2) -> bool {
        (self.min.x..=self.max.x).contains(&at.x) && (self.min.y..=self.max.y).contains(&at.y)
    }

    fn area(&self) -> i128 {
        (self.max.x - self.min.x) as i128 * (self.max.y - self.min.y) as i128
    }
}

/// The objects `bodies` are parts of, cut at `planes`.
fn standing(bodies: &[Body], planes: &[f64], flat: &dyn Fn(&Body) -> bool) -> Vec<Standing> {
    let mut found: Vec<(Option<usize>, Standing, f64)> = Vec::new();
    for body in bodies {
        let Some((min, max)) = body.solid.bounds() else {
            continue;
        };
        let corner = |at: [f32; 3]| Point2 {
            x: scaled(at[0].into()),
            y: scaled(at[1].into()),
        };
        let (min, max, top) = (corner(min), corner(max), f64::from(max[2]));
        match found.iter_mut().find(|(object, ..)| *object == body.object) {
            Some((_, own, height)) => {
                own.min = Point2 {
                    x: own.min.x.min(min.x),
                    y: own.min.y.min(min.y),
                };
                own.max = Point2 {
                    x: own.max.x.max(max.x),
                    y: own.max.y.max(max.y),
                };
                *height = height.max(top);
            }
            None => found.push((
                body.object,
                Standing {
                    min,
                    max,
                    layers: 0,
                    flat: flat(body),
                },
                top,
            )),
        }
    }
    (found.into_iter())
        .map(|(_, own, top)| Standing {
            layers: planes.partition_point(|plane| *plane < top),
            ..own
        })
        .collect()
}

/// Raises every other wall of the regions that ask for it. `settings` has
/// each region's own, as `walls_by` has their walls, by layer. Those of an
/// object that `flat` says so of one of its bodies are left as they are.
pub(crate) fn raise(
    settings: &[&Settings],
    bodies: &[Body],
    planes: &[f64],
    flat: &dyn Fn(&Body) -> bool,
    walls_by: &mut [Vec<Perimeters>],
) -> Result<(), ConfigError> {
    let mut objects = Vec::new();
    for (settings, layers) in settings.iter().zip(walls_by) {
        if !settings.flag("offset_layers")?.unwrap_or(false) {
            continue;
        }
        if objects.is_empty() {
            objects = standing(bodies, planes, flat);
        }
        for (index, walls) in layers.iter_mut().enumerate() {
            for wall in walls.loops.iter_mut().filter(|wall| wall.depth % 2 == 1) {
                let Some(at) = wall.polygon.points.first() else {
                    continue;
                };
                // Of one object inside another's box, the inner one's.
                let own = (objects.iter())
                    .filter(|object| object.holds(*at))
                    .min_by_key(|object| object.area());
                if own.is_some_and(|own| own.flat) {
                    continue;
                }
                let count = own.map_or(planes.len(), |own| own.layers);
                wall.brick = course(index, count);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is laid of one raised wall from the bed to the top, each layer
    /// from where the one under it ends: nothing is left out and nothing is
    /// laid twice.
    #[test]
    fn a_column_of_raised_walls_is_as_full_as_a_flat_one() {
        for count in [4, 5, 40] {
            let mut top = 0.0;
            for index in 0..count {
                let brick = course(index, count);
                let next = (index + 1) as f64 + brick.raise;
                assert!(
                    (next - top - brick.flow).abs() < 1e-9,
                    "layer {index} of {count}: {brick:?} from {top} to {next}"
                );
                top = next;
            }
            assert_eq!(top, count as f64);
        }
    }

    #[test]
    fn three_layers_are_too_few_to_raise() {
        assert!((0..3).all(|index| course(index, 3) == Brick::FLAT));
    }

    /// Each object is counted by itself, and only the walls an odd number
    /// in from the outside are raised.
    #[test]
    fn each_object_has_its_own_first_and_last_layers() {
        use edge_extrusion::{ExtrusionLoop, Flow, Role};
        use edge_geom::Polygon;
        use edge_mesh::{Mesh, primitives};

        let body = |x: f32, top: f32, object: usize| Body {
            solid: Mesh::from_triangle_soup(primitives::cuboid(
                [x, 0.0, 0.0],
                [x + 10.0, 10.0, top],
            )),
            negative: None,
            filament: 1,
            given: true,
            of_object: None,
            part: None,
            object: Some(object),
            cut: None,
            negative_cut: None,
        };
        let bodies = [body(0.0, 1.0, 0), body(20.0, 2.0, 1)];
        let planes: Vec<f64> = (0..10).map(|index| 0.1 + 0.2 * index as f64).collect();
        let wall = |x: f64, depth: usize| ExtrusionLoop {
            starts: None,
            polygon: Polygon {
                points: vec![Point2::from_mm(x + 1.0, 1.0)],
            },
            role: Role::Perimeter,
            is_hole: false,
            depth,
            flow: Flow::new(0.45, 0.2, 0.4).unwrap(),
            widths: Vec::new(),
            clockwise: false,
            circle_compensation: false,
            no_seam_gap: false,
            brick: Brick::FLAT,
        };
        let loops = || vec![wall(0.0, 0), wall(0.0, 1), wall(20.0, 1), wall(20.0, 2)];
        let layers = || -> Vec<Perimeters> {
            (0..10)
                .map(|_| Perimeters {
                    loops: loops(),
                    ..Perimeters::default()
                })
                .collect()
        };
        let read = |text| Settings::from_json(text).unwrap();
        let (on, off) = (read(r#"{"offset_layers": "1"}"#), read("{}"));
        let mut walls = [layers(), layers()];
        let none = |_: &Body| false;
        raise(&[&on, &off], &bodies, &planes, &none, &mut walls).unwrap();
        for (index, layer) in walls[0].iter().enumerate() {
            let bricks: Vec<Brick> = layer.loops.iter().map(|wall| wall.brick).collect();
            let own = |count| match index < count {
                true => course(index, count),
                false => Brick::FLAT,
            };
            assert_eq!(bricks[0], Brick::FLAT);
            assert_eq!(bricks[1], own(5), "layer {index}");
            assert_eq!(bricks[2], own(10), "layer {index}");
            assert_eq!(bricks[3], Brick::FLAT);
        }
        assert!((walls[1].iter().flat_map(|layer| &layer.loops)).all(|w| w.brick == Brick::FLAT));
    }
}
