//! The labels recessed into both faces of every pair of pieces, so that
//! they can be told apart (SplitToVolume.cpp `place_labels`,
//! SplitLabels.cpp).
//!
//! The text has a small font of strokes of its own: every stroke stays two
//! lines of a 0.4 mm nozzle wide at any size.

use std::f64::consts::PI;

use edge_clip::Join;
use edge_geom::{ExPolygon, Point2, Polygon, UNITS_PER_MM, scaled};
use edge_mesh::{
    Mesh, Transform,
    primitives::{FlatRegion, prism},
};

use crate::{
    Error, Plan, Warning, cross,
    dowels::MaterialDepth,
    outline::{self, Sides, any_holds, units},
    pieces::on_plane,
    section::{u_axis, v_axis},
};

/// How far the recess reaches out of its face: a cut may move a plane a
/// little off the corners, and it must still open there.
const OUTSIDE: f64 = 0.2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelStyle {
    /// The pair's code, "X1.2".
    #[default]
    Code,
    /// Which pair it is, from 1.
    Number,
    /// That number as dots.
    Pattern,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelOptions {
    pub enabled: bool,
    pub style: LabelStyle,
    /// How tall the text is, its stroke included, and the least it is made
    /// where a face is small (mm).
    pub height: f64,
    pub least_height: f64,
    pub depth: f64,
    /// The narrowest stroke or dot.
    pub least_stroke: f64,
    /// Kept from the outline, and from every dowel's hole.
    pub margin: f64,
    pub dowel_clearance: f64,
}

impl Default for LabelOptions {
    fn default() -> Self {
        Self {
            enabled: false,
            style: LabelStyle::Code,
            height: 6.0,
            least_height: 4.0,
            depth: 0.6,
            least_stroke: 0.8,
            margin: 1.5,
            dowel_clearance: 2.0,
        }
    }
}

/// A label on one piece. The two of a pair are at one place and say the
/// same, each laid out as seen from outside its own piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Label {
    pub mate: usize,
    pub piece: usize,
    /// What it says; as dots, the number they stand for is `pattern`.
    pub text: String,
    pub pattern: Option<usize>,
    pub centre: [f64; 3],
    /// Out of the piece.
    pub normal: [f64; 3],
    pub up: [f64; 3],
    /// The way it reads, seen from outside.
    pub right: [f64; 3],
    pub height: f64,
    pub width: f64,
    pub stroke: f64,
    pub depth: f64,
}

type Strokes = &'static [&'static [[f64; 2]]];

/// A character's strokes, 4 wide and 6 tall.
fn glyph(c: char) -> Option<Strokes> {
    const ZERO: Strokes = &[&[
        [1.0, 0.0],
        [3.0, 0.0],
        [4.0, 1.0],
        [4.0, 5.0],
        [3.0, 6.0],
        [1.0, 6.0],
        [0.0, 5.0],
        [0.0, 1.0],
        [1.0, 0.0],
    ]];
    Some(match c.to_ascii_uppercase() {
        '0' | 'O' => ZERO,
        '1' => &[
            &[[1.0, 5.0], [2.0, 6.0], [2.0, 0.0]],
            &[[1.0, 0.0], [3.0, 0.0]],
        ],
        '2' => &[&[
            [0.0, 5.0],
            [1.0, 6.0],
            [3.0, 6.0],
            [4.0, 5.0],
            [4.0, 4.0],
            [0.0, 0.0],
            [4.0, 0.0],
        ]],
        '3' => &[
            &[
                [0.0, 5.0],
                [1.0, 6.0],
                [3.0, 6.0],
                [4.0, 5.0],
                [4.0, 4.0],
                [3.0, 3.0],
                [1.0, 3.0],
            ],
            &[
                [3.0, 3.0],
                [4.0, 2.0],
                [4.0, 1.0],
                [3.0, 0.0],
                [1.0, 0.0],
                [0.0, 1.0],
            ],
        ],
        '4' => &[&[[3.0, 0.0], [3.0, 6.0], [0.0, 2.0], [4.0, 2.0]]],
        '5' => &[&[
            [4.0, 6.0],
            [0.0, 6.0],
            [0.0, 3.0],
            [3.0, 3.0],
            [4.0, 2.0],
            [4.0, 1.0],
            [3.0, 0.0],
            [0.0, 0.0],
        ]],
        '6' => &[&[
            [4.0, 6.0],
            [1.0, 6.0],
            [0.0, 5.0],
            [0.0, 1.0],
            [1.0, 0.0],
            [3.0, 0.0],
            [4.0, 1.0],
            [4.0, 2.0],
            [3.0, 3.0],
            [0.0, 3.0],
        ]],
        '7' => &[&[[0.0, 6.0], [4.0, 6.0], [1.0, 0.0]]],
        '8' => &[&[
            [1.0, 3.0],
            [0.0, 4.0],
            [0.0, 5.0],
            [1.0, 6.0],
            [3.0, 6.0],
            [4.0, 5.0],
            [4.0, 4.0],
            [3.0, 3.0],
            [1.0, 3.0],
            [0.0, 2.0],
            [0.0, 1.0],
            [1.0, 0.0],
            [3.0, 0.0],
            [4.0, 1.0],
            [4.0, 2.0],
            [3.0, 3.0],
        ]],
        '9' => &[&[
            [0.0, 0.0],
            [3.0, 0.0],
            [4.0, 1.0],
            [4.0, 5.0],
            [3.0, 6.0],
            [1.0, 6.0],
            [0.0, 5.0],
            [0.0, 4.0],
            [1.0, 3.0],
            [4.0, 3.0],
        ]],
        '-' => &[&[[0.5, 3.0], [3.5, 3.0]]],
        'A' => &[
            &[[0.0, 0.0], [0.0, 4.0], [2.0, 6.0], [4.0, 4.0], [4.0, 0.0]],
            &[[0.0, 3.0], [4.0, 3.0]],
        ],
        'B' => &[
            &[
                [0.0, 0.0],
                [0.0, 6.0],
                [3.0, 6.0],
                [4.0, 5.0],
                [4.0, 4.0],
                [3.0, 3.0],
                [0.0, 3.0],
            ],
            &[[3.0, 3.0], [4.0, 2.0], [4.0, 1.0], [3.0, 0.0], [0.0, 0.0]],
        ],
        'C' => &[&[
            [4.0, 6.0],
            [1.0, 6.0],
            [0.0, 5.0],
            [0.0, 1.0],
            [1.0, 0.0],
            [4.0, 0.0],
        ]],
        'D' => &[&[
            [0.0, 0.0],
            [0.0, 6.0],
            [2.0, 6.0],
            [4.0, 4.0],
            [4.0, 2.0],
            [2.0, 0.0],
            [0.0, 0.0],
        ]],
        'E' => &[
            &[[4.0, 6.0], [0.0, 6.0], [0.0, 0.0], [4.0, 0.0]],
            &[[0.0, 3.0], [3.0, 3.0]],
        ],
        'F' => &[
            &[[4.0, 6.0], [0.0, 6.0], [0.0, 0.0]],
            &[[0.0, 3.0], [3.0, 3.0]],
        ],
        'G' => &[&[
            [4.0, 5.0],
            [3.0, 6.0],
            [1.0, 6.0],
            [0.0, 5.0],
            [0.0, 1.0],
            [1.0, 0.0],
            [3.0, 0.0],
            [4.0, 1.0],
            [4.0, 3.0],
            [2.0, 3.0],
        ]],
        'H' => &[
            &[[0.0, 0.0], [0.0, 6.0]],
            &[[4.0, 0.0], [4.0, 6.0]],
            &[[0.0, 3.0], [4.0, 3.0]],
        ],
        'I' => &[
            &[[1.0, 0.0], [3.0, 0.0]],
            &[[2.0, 0.0], [2.0, 6.0]],
            &[[1.0, 6.0], [3.0, 6.0]],
        ],
        'J' => &[&[[4.0, 6.0], [4.0, 1.0], [3.0, 0.0], [1.0, 0.0], [0.0, 1.0]]],
        'K' => &[
            &[[0.0, 0.0], [0.0, 6.0]],
            &[[4.0, 6.0], [0.0, 2.0]],
            &[[1.4, 3.4], [4.0, 0.0]],
        ],
        'L' => &[&[[0.0, 6.0], [0.0, 0.0], [4.0, 0.0]]],
        'M' => &[&[[0.0, 0.0], [0.0, 6.0], [2.0, 3.0], [4.0, 6.0], [4.0, 0.0]]],
        'N' => &[&[[0.0, 0.0], [0.0, 6.0], [4.0, 0.0], [4.0, 6.0]]],
        'P' => &[&[
            [0.0, 0.0],
            [0.0, 6.0],
            [3.0, 6.0],
            [4.0, 5.0],
            [4.0, 4.0],
            [3.0, 3.0],
            [0.0, 3.0],
        ]],
        'Q' => &[
            &[
                [1.0, 0.0],
                [3.0, 0.0],
                [4.0, 1.0],
                [4.0, 5.0],
                [3.0, 6.0],
                [1.0, 6.0],
                [0.0, 5.0],
                [0.0, 1.0],
                [1.0, 0.0],
            ],
            &[[2.5, 1.5], [4.0, 0.0]],
        ],
        'R' => &[
            &[
                [0.0, 0.0],
                [0.0, 6.0],
                [3.0, 6.0],
                [4.0, 5.0],
                [4.0, 4.0],
                [3.0, 3.0],
                [0.0, 3.0],
            ],
            &[[2.0, 3.0], [4.0, 0.0]],
        ],
        'S' => &[&[
            [4.0, 5.0],
            [3.0, 6.0],
            [1.0, 6.0],
            [0.0, 5.0],
            [0.0, 4.0],
            [1.0, 3.0],
            [3.0, 3.0],
            [4.0, 2.0],
            [4.0, 1.0],
            [3.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
        ]],
        'T' => &[&[[0.0, 6.0], [4.0, 6.0]], &[[2.0, 6.0], [2.0, 0.0]]],
        'U' => &[&[
            [0.0, 6.0],
            [0.0, 1.0],
            [1.0, 0.0],
            [3.0, 0.0],
            [4.0, 1.0],
            [4.0, 6.0],
        ]],
        'V' => &[&[[0.0, 6.0], [2.0, 0.0], [4.0, 6.0]]],
        'W' => &[&[[0.0, 6.0], [1.0, 0.0], [2.0, 3.0], [3.0, 0.0], [4.0, 6.0]]],
        'X' => &[&[[0.0, 0.0], [4.0, 6.0]], &[[0.0, 6.0], [4.0, 0.0]]],
        'Y' => &[
            &[[0.0, 6.0], [2.0, 3.0], [4.0, 6.0]],
            &[[2.0, 3.0], [2.0, 0.0]],
        ],
        'Z' => &[&[[0.0, 6.0], [4.0, 6.0], [0.0, 0.0], [4.0, 0.0]]],
        _ => return None,
    })
}

fn dot(x: f64, y: f64, side: f64) -> Polygon {
    let half = 0.5 * side;
    outline::rectangle([[x - half, y - half], [x + half, y + half]]).contour
}

/// The text's shapes about the origin, `height` tall with its strokes, and
/// how wide it is. A character the font has not is a gap.
pub fn label_text_shapes(
    text: &str,
    height: f64,
    stroke: f64,
) -> Result<(Vec<ExPolygon>, f64), Error> {
    if text.is_empty() || height <= 0.0 || stroke <= 0.0 || stroke >= height {
        return Ok((Vec::new(), 0.0));
    }
    let tall = height - stroke;
    let wide = 0.6 * tall;
    let gap = stroke.max(0.15 * height);
    let mut lines: Vec<Vec<Point2>> = Vec::new();
    let mut shapes: Vec<Polygon> = Vec::new();
    let mut x = 0.0;
    for (index, c) in text.chars().enumerate() {
        if index > 0 {
            x += gap;
        }
        if c == '.' {
            shapes.push(dot(x + 0.5 * stroke, 0.5 * stroke, stroke));
            x += stroke;
            continue;
        }
        for line in glyph(c).unwrap_or_default() {
            lines.push(
                line.iter()
                    .map(|[px, py]| {
                        Point2::from_mm(
                            x + 0.5 * stroke + wide / 4.0 * px,
                            0.5 * stroke + tall / 6.0 * py,
                        )
                    })
                    .collect(),
            );
        }
        x += wide + stroke;
    }
    let drawn = edge_clip::thicken_round(
        lines.iter().map(Vec::as_slice),
        scaled(0.5 * stroke),
        scaled(0.01),
    )?;
    for region in drawn {
        shapes.push(region.contour);
        shapes.extend(region.holes);
    }
    let mut out = edge_clip::union(&shapes)?;
    let (dx, dy) = (scaled(-0.5 * x), scaled(-0.5 * height));
    for region in &mut out {
        for ring in std::iter::once(&mut region.contour).chain(&mut region.holes) {
            for p in &mut ring.points {
                p.x += dx;
                p.y += dy;
            }
        }
    }
    Ok((out, x))
}

/// A number (1 to 255) as dots, three by three about the origin, and how
/// wide they are: the one at the top left always there, to show which way
/// is up, the others the number's bits.
pub fn label_pattern_shapes(number: usize, stroke: f64) -> Result<(Vec<ExPolygon>, f64), Error> {
    if stroke <= 0.0 {
        return Ok((Vec::new(), 0.0));
    }
    let size = 5.0 * stroke;
    let dots: Vec<Polygon> = (0..9)
        .filter(|&at| at == 0 || (number >> (at - 1)) & 1 != 0)
        .map(|at| {
            let (row, column) = ((at / 3) as f64, (at % 3) as f64);
            let from = 0.5 * stroke - 0.5 * size;
            dot(
                from + column * 2.0 * stroke,
                -from - row * 2.0 * stroke,
                stroke,
            )
        })
        .collect();
    Ok((edge_clip::union(&dots)?, size))
}

fn shapes_of(label: &Label) -> Result<Vec<ExPolygon>, Error> {
    let (shapes, _) = match label.pattern {
        Some(number) => label_pattern_shapes(number, label.stroke)?,
        None => label_text_shapes(&label.text, label.height, label.stroke)?,
    };
    Ok(shapes)
}

/// The label's outlines on its face, two points a line, to be drawn.
pub fn label_lines(label: &Label) -> Result<Vec<[f64; 3]>, Error> {
    Ok(outline::lines(&shapes_of(label)?, |[x, y]| {
        std::array::from_fn(|a| label.centre[a] + x * label.right[a] + y * label.up[a])
    }))
}

/// The label as what is taken out of its piece, closed, from a little
/// outside the face to its depth; None for one with nothing to it.
pub fn label_mesh(label: &Label) -> Result<Option<Mesh>, Error> {
    let shapes = shapes_of(label)?;
    if shapes.is_empty() || label.depth <= 0.0 {
        return Ok(None);
    }
    let ring = |ring: &Polygon| -> Vec<[f32; 2]> {
        ring.points
            .iter()
            .map(|p| [p.x, p.y].map(|x| (x as f64 / UNITS_PER_MM) as f32))
            .collect()
    };
    let regions: Vec<FlatRegion> = shapes
        .iter()
        .map(|region| {
            (
                ring(&region.contour),
                region.holes.iter().map(ring).collect(),
            )
        })
        .collect();
    let Some(solid) = prism(&regions, -label.depth as f32, OUTSIDE as f32) else {
        return Ok(None);
    };
    // Right, up and out are a right-handed set, so it stays right side out.
    let placed = Transform {
        rows: [label.right, label.up, label.normal, label.centre],
    };
    let mut out = Mesh::default();
    out.append(&solid, &placed);
    Ok(Some(out))
}

/// Where a label may be, by how far from every outline.
struct Places {
    sides: Sides,
    at: Vec<([f64; 2], f64)>,
}

impl Places {
    fn new(region: &[ExPolygon]) -> Option<Self> {
        let [lo, hi] = outline::extents(region)?;
        let sides = Sides::of(region);
        let step = (outline::area(region) / 3000.0).sqrt().max(0.25);
        let mut at = Vec::new();
        let mut y = lo[1] + 0.5 * step;
        while y < hi[1] {
            let mut x = lo[0] + 0.5 * step;
            while x < hi[0] {
                if any_holds(region, [x, y]) {
                    at.push(([x, y], sides.distance([x, y])));
                }
                x += step;
            }
            y += step;
        }
        let middle = [0, 1].map(|a| 0.5 * (lo[a] + hi[a]));
        // The clearance in whole µm, so that near ties go to the middle:
        // the reference compares them within 1e-3, which is no order.
        let off = |p: [f64; 2]| (p[0] - middle[0]).hypot(p[1] - middle[1]);
        at.sort_by(|(a, ca), (b, cb)| {
            let whole = |c: &f64| (c * 1e3).round();
            whole(cb)
                .total_cmp(&whole(ca))
                .then(off(*a).total_cmp(&off(*b)))
        });
        Some(Self { sides, at })
    }

    /// The first place a box `wide` by `tall` goes, up to 400 tried.
    fn find(&self, size: [f64; 2], holds: &dyn Fn([f64; 2]) -> bool) -> Option<[f64; 2]> {
        let half = size.map(|s| 0.5 * s);
        self.at
            .iter()
            .take_while(|(_, clear)| *clear >= half[0].min(half[1]))
            .take(400)
            .find(|(p, clear)| {
                let lo = [p[0] - half[0], p[1] - half[1]];
                let hi = [p[0] + half[0], p[1] + half[1]];
                (*clear >= half[0].hypot(half[1]) || !self.sides.reach_into(lo, hi))
                    && [*p, lo, hi, [lo[0], hi[1]], [hi[0], lo[1]]]
                        .into_iter()
                        .all(holds)
            })
            .map(|(p, _)| *p)
    }
}

/// A label on each piece of every pair, on the pair's largest patch, clear
/// of its outline and of the dowels, with material behind it on both sides:
/// as tall as asked, else smaller, else as dots, else none, and said so.
pub(crate) fn place(
    plan: &mut Plan,
    options: &LabelOptions,
    depth: &MaterialDepth,
    stop: &dyn Fn() -> Result<(), Error>,
) -> Result<(), Error> {
    const ROUND: usize = 32;
    if options.depth <= 0.0 || options.height <= 0.0 {
        return Ok(());
    }
    for index in 0..plan.mates.len() {
        stop()?;
        let mate = &plan.mates[index];
        let Some(patch) = mate.patches.first() else {
            continue;
        };
        let face = &plan.faces[mate.face];
        let plane = plan.planes[face.plane];
        let (u, v) = (u_axis(plane.axis), v_axis(plane.axis));
        let mut region = edge_clip::offset(
            std::slice::from_ref(patch),
            -units(options.margin),
            Join::MITER,
        )?;
        let holes: Vec<ExPolygon> = face
            .sites
            .iter()
            .map(|&site| {
                let site = &plan.sites[site];
                // Sides round the circle, not inside it.
                let r = (site.footprint + options.dowel_clearance) / (PI / ROUND as f64).cos();
                let points = (0..ROUND)
                    .map(|k| {
                        let turn = 2.0 * PI * k as f64 / ROUND as f64;
                        Point2::from_mm(site.at[u] + r * turn.cos(), site.at[v] + r * turn.sin())
                    })
                    .collect();
                ExPolygon {
                    contour: Polygon { points },
                    holes: Vec::new(),
                }
            })
            .collect();
        if !holes.is_empty() && !region.is_empty() {
            region = edge_clip::difference(&region, &edge_clip::union_ex(&holes)?)?;
        }
        let Some(places) = Places::new(&region) else {
            plan.warnings.push(Warning::NoLabel { mate: index });
            continue;
        };
        let need = options.depth + 0.4;
        let holds = |p: [f64; 2]| {
            let p = on_plane(plane.axis, plane.at, p);
            [true, false]
                .into_iter()
                .all(|up| depth.along(p, plane.axis, up) >= need)
        };
        // Up is up the plate, or away from the front on a level plane.
        let up_axis = if plane.axis == 2 { 1 } else { 2 };
        let find = |wide: f64, tall: f64| {
            let size = if v == up_axis {
                [wide, tall]
            } else {
                [tall, wide]
            };
            places.find(size, &holds)
        };

        let text = match options.style {
            LabelStyle::Number => (index + 1).to_string(),
            _ => mate.code.clone(),
        };
        let mut found = None;
        if options.style != LabelStyle::Pattern {
            let least = options.least_height.min(options.height);
            let mut tall = options.height;
            while tall >= least - 1e-9 && found.is_none() {
                let stroke = options.least_stroke.max(0.14 * tall);
                let (shapes, wide) = label_text_shapes(&text, tall, stroke)?;
                if shapes.is_empty() {
                    break;
                }
                found = find(wide, tall).map(|at| (at, wide, tall, stroke, None));
                tall -= 0.5;
            }
        }
        if found.is_none() {
            // As large as the text where dots are the choice.
            let large = options.height / 5.0;
            let wanted = options.style == LabelStyle::Pattern && large > options.least_stroke;
            for stroke in wanted
                .then_some(large)
                .into_iter()
                .chain([options.least_stroke])
            {
                // Dots tell 255 pairs apart; more would read as another's.
                if stroke <= 0.0 || index + 1 > 255 {
                    break;
                }
                let size = 5.0 * stroke;
                if let Some(at) = find(size, size) {
                    found = Some((at, size, size, stroke, Some(index + 1)));
                    break;
                }
            }
        }
        let Some((at, width, height, stroke, pattern)) = found else {
            plan.warnings.push(Warning::NoLabel { mate: index });
            continue;
        };
        if pattern.is_none() && height < options.height - 1e-6 {
            plan.warnings.push(Warning::LabelSmaller {
                mate: index,
                height,
            });
        }
        if pattern.is_some() && options.style != LabelStyle::Pattern {
            plan.warnings.push(Warning::LabelPattern { mate: index });
        }
        let mut up = [0.0; 3];
        up[up_axis] = 1.0;
        for (piece, out) in [(mate.below, 1.0), (mate.above, -1.0)] {
            let mut normal = [0.0; 3];
            normal[plane.axis] = out;
            plan.pieces[piece].labels.push(plan.labels.len());
            plan.labels.push(Label {
                mate: index,
                piece,
                text: text.clone(),
                pattern,
                centre: on_plane(plane.axis, plane.at, at),
                normal,
                up,
                right: cross(up, normal),
                height,
                width,
                stroke,
                depth: options.depth,
            });
        }
        let last = plan.labels.len();
        plan.mates[index].labels = vec![last - 2, last - 1];
    }
    Ok(())
}
