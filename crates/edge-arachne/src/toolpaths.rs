//! The walls of one region, from its outline to finished lines
//! (`WallToolPaths`, WallToolPaths.cpp): the outline is prepared, cut
//! into its skeleton and walled, and the pieces of wall that come out
//! are joined end to end, the ones too short to print dropped, and the
//! points nobody would miss taken out.

use edge_clip::ClipError;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled};
use edge_medial::MedialError;

use crate::skeleton::Skeleton;
use crate::{ExtrusionLine, VariableWidthLines, beading, prepare, stitch};

/// How much the plastic a line lays may change where a point is taken
/// out of it, in scaled units squared over 1000
/// (`meshfix_maximum_extrusion_area_deviation`).
const MAX_EXTRUSION_AREA_DEVIATION: i64 = 2_000_000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Clip(#[from] ClipError),
    #[error(transparent)]
    Diagram(#[from] MedialError),
}

/// What the walls of a region are made to (`WallToolPaths`'s arguments
/// and `WallToolPathsParams`). The lengths in mm are held in single
/// precision, as the reference holds them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// The outer wall's width, and the others', in scaled units.
    pub bead_width_0: Coord,
    pub bead_width_x: Coord,
    /// How many walls, at most.
    pub inset_count: usize,
    /// How far the outer wall is moved in.
    pub wall_0_inset: Coord,
    pub layer_height: f64,
    /// The narrowest line laid, in mm (`min_bead_width` of the nozzle).
    pub min_bead_width: f32,
    /// The thinnest part that gets a line, in mm (`min_feature_size`).
    pub min_feature_size: f32,
    /// The narrowest line a part thinner than a wall is printed with, in
    /// mm, below `min_bead_width` (`thin_feature_line_width`); 0 for no
    /// other than that. Unlike it, it does not move where a wall is made
    /// two.
    pub thin_bead_width: f32,
    /// The thinnest part that gets a line, in mm, below
    /// `min_feature_size` (`thin_feature_min_size`); 0 for that.
    pub thin_feature_size: f32,
    /// The narrowest line an odd number of lines may have before the
    /// middle one is made two, and the narrowest one added between an even
    /// number, in mm (`min_odd_wall_line_width`,
    /// `min_even_wall_line_width`); 0 for `min_bead_width`.
    pub min_odd_wall_width: f32,
    pub min_even_wall_width: f32,
    /// A loose line down a middle shorter than this many of its own
    /// widths is dropped (`min_length_factor`).
    pub min_length_factor: f32,
    /// The length a change in the number of lines is spread over, in mm.
    pub wall_transition_length: f32,
    /// The angle of a wedge above which the number of lines changes
    /// along it, in degrees.
    pub wall_transition_angle: f32,
    /// How much a line's width may change to save two changes in number
    /// close together, in mm.
    pub wall_transition_filter_deviation: f32,
    /// Over how many of the innermost lines a change in width is shared.
    pub wall_distribution_count: i32,
    pub is_top_or_bottom_layer: bool,
    /// The last line laid at all is not dropped as too short: it is all
    /// there is of the outline.
    pub keep_last_printed_line: bool,
    /// Points nearer each other than this may be merged, and how far
    /// that may move the line.
    pub wall_maximum_resolution: Coord,
    pub wall_maximum_deviation: Coord,
}

/// The reference's `scaled<coord_t>(float)`: divided in single precision
/// and cut to a whole number.
fn scaled_f32(mm: f32) -> Coord {
    (mm / 1e-6f32) as Coord
}

/// The narrowest spacing of a thin part's lines, in mm, where `floor` is
/// asked for, `usual` is the narrowest there is otherwise and the layer is
/// so high: never above `usual`, and never one whose line would be
/// narrower than the layer is tall, a line's width being its spacing and
/// h (1 - π/4) (FineDetail.cpp `effective_thin_bead_width`).
fn thin_bead_width(floor: f32, usual: f32, layer_height: f64) -> f64 {
    let as_tall = layer_height.max(0.0) * 0.25 * std::f64::consts::PI;
    f64::from(floor).max(as_tall).min(f64::from(usual))
}

/// The thinnest part that gets a line, and how wide that line is at least
/// (WallToolPaths.cpp `widening_limits`), where one line is made two at
/// `split_at` of a line more than one.
fn widening_limits(params: &Params, split_at: f64) -> (Coord, Coord) {
    let cut = |mm: f64| (mm / 1e-6) as Coord;
    let thinnest_part = if params.thin_feature_size > 0.0 {
        let least = params.thin_feature_size.min(params.min_feature_size);
        cut(f64::from(least))
    } else {
        scaled_f32(params.min_feature_size)
    };
    let mut narrowest_line = if params.thin_bead_width > 0.0 {
        cut(thin_bead_width(
            params.thin_bead_width,
            params.min_bead_width,
            params.layer_height,
        ))
    } else {
        scaled_f32(params.min_bead_width)
    };
    // One line wider than the point where it is made two would be wider
    // than the two that follow it.
    if params.thin_bead_width > 0.0 || params.min_odd_wall_width > 0.0 {
        let split = (1.0 + split_at) * params.bead_width_0 as f64;
        narrowest_line = narrowest_line.min(split as Coord);
    }
    (thinnest_part, narrowest_line)
}

/// A length in single precision, as spacing and height make a width: the
/// reference's flow for these spacings.
fn width_of(params: &Params, spacing: Coord) -> f64 {
    let (spacing, height) = ((spacing as f64 * 1e-6) as f32, params.layer_height as f32);
    f64::from((f64::from(spacing) + f64::from(height) * (1.0 - 0.25 * std::f64::consts::PI)) as f32)
}

/// How much more than a line it takes for the middle one of an odd number
/// to be made two.
fn split_middle_at(params: &Params) -> f64 {
    let own = if params.min_odd_wall_width > 0.0 {
        params.min_odd_wall_width
    } else {
        params.min_bead_width
    };
    let least = scaled_f32(own) as f64 * 1e-6;
    (2.0 * least / width_of(params, params.bead_width_0) - 1.0).clamp(0.01, 0.99)
}

/// The thinnest part that gets a line, and the spacing of the line it gets,
/// in units (WallToolPaths.cpp `widening_limits`).
pub fn thinnest(params: &Params) -> (Coord, Coord) {
    widening_limits(params, split_middle_at(params))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walls {
    /// By depth, outermost first; depths with nothing are left out.
    pub toolpaths: Vec<VariableWidthLines>,
    /// What is left inside the innermost wall.
    pub inner_contour: Vec<ExPolygon>,
}

/// The walls of `outline` (`WallToolPaths::generate`).
pub fn generate(outline: &[ExPolygon], params: &Params) -> Result<Walls, Error> {
    if params.inset_count < 1 {
        return Ok(Walls {
            toolpaths: Vec::new(),
            inner_contour: outline.to_vec(),
        });
    }
    let small_area_length = params.bead_width_0 as f64 / 2.0;
    let transitioning_angle = f64::from(params.wall_transition_angle).to_radians();
    let discretization_step_size = scaled(0.8);

    let prepared = prepare::prepare(
        outline,
        params.wall_maximum_resolution,
        params.wall_maximum_deviation,
        small_area_length,
    )?;
    if prepared.is_empty() {
        return Ok(Walls::default());
    }

    let inner_width = width_of(params, params.bead_width_x);
    let wall_transition_length = scaled_f32(params.wall_transition_length);
    // Both have minimums of their own, the narrowest line's unless set.
    let least = |own: f32| {
        let own = if own > 0.0 {
            own
        } else {
            params.min_bead_width
        };
        scaled_f32(own) as f64 * 1e-6
    };
    // An odd number of lines: when the middle one is made two. An even
    // number: when one is added in the middle.
    let wall_split_middle_threshold = split_middle_at(params);
    let wall_add_middle_threshold =
        (least(params.min_even_wall_width) / inner_width).clamp(0.01, 0.99);
    let (thinnest_part, narrowest_line) = widening_limits(params, wall_split_middle_threshold);
    let max_bead_count = 2 * params.inset_count as Coord;
    let strategy = beading::make_strategy(
        params.bead_width_0,
        params.bead_width_x,
        wall_transition_length,
        transitioning_angle as f32,
        true,
        narrowest_line,
        thinnest_part,
        wall_split_middle_threshold,
        wall_add_middle_threshold,
        max_bead_count,
        params.wall_0_inset,
        params.wall_distribution_count,
        0.5,
    );
    let mut skeleton = Skeleton::new(
        &prepared,
        strategy.as_ref(),
        strategy.get_transitioning_angle(),
        discretization_step_size,
        scaled(100.0),
        scaled_f32(params.wall_transition_filter_deviation),
        wall_transition_length,
    )?;
    let mut toolpaths = skeleton.generate_toolpaths(false);

    stitch_toolpaths(&mut toolpaths, params.bead_width_x);
    remove_small_lines(&mut toolpaths, params);
    let inner_contour = separate_out_inner_contour(&mut toolpaths)?;
    for line in toolpaths.iter_mut().flatten() {
        line.simplify(
            params.wall_maximum_resolution * params.wall_maximum_resolution,
            params.wall_maximum_deviation * params.wall_maximum_deviation,
            MAX_EXTRUSION_AREA_DEVIATION,
        );
    }
    toolpaths.retain(|lines| !lines.is_empty());
    Ok(Walls {
        toolpaths,
        inner_contour,
    })
}

/// Joins the pieces of each depth's walls end to end, and closes the
/// ones that come round to where they began (`stitchToolPaths`).
fn stitch_toolpaths(toolpaths: &mut [VariableWidthLines], bead_width_x: Coord) {
    // Where a wall has no width its pieces may be a line's width apart,
    // and no more is bridged.
    let stitch_distance = bead_width_x - 1;
    for wall_lines in toolpaths.iter_mut() {
        let mut stitched = Vec::new();
        let mut closed = Vec::new();
        stitch::stitch(
            wall_lines,
            &mut stitched,
            &mut closed,
            stitch_distance,
            stitch::DEFAULT_SNAP_DISTANCE,
        );
        *wall_lines = stitched;
        for mut polygon in closed {
            let (Some(&front), Some(&back)) = (polygon.junctions.first(), polygon.junctions.last())
            else {
                continue;
            };
            // A closed wall ends on the point it began at.
            let apart = ((back.p.x - front.p.x) as f64).hypot((back.p.y - front.p.y) as f64);
            if front.p != back.p && apart < stitch_distance as f64 {
                polygon.junctions.push(front);
            }
            polygon.is_closed = true;
            wall_lines.push(polygon);
        }
    }
}

/// Whether `line`, round to its start again, is shorter than
/// `check_length` (`shorterThan`).
fn shorter_than(line: &ExtrusionLine, check_length: Coord) -> bool {
    let Some(mut p0) = line.junctions.last().map(|junction| junction.p) else {
        return true;
    };
    let mut length = 0;
    for junction in &line.junctions {
        length += crate::graph::length(p0, junction.p);
        if length >= check_length {
            return false;
        }
        p0 = junction.p;
    }
    true
}

/// Drops loose lines down a middle that are too short to be worth
/// starting (`removeSmallLines`).
fn remove_small_lines(toolpaths: &mut [VariableWidthLines], params: &Params) {
    // Lines of no width mark where the walls end.
    let is_printed = |line: &ExtrusionLine| line.junctions.iter().any(|j| j.w > 0);
    let mut printed = toolpaths
        .iter()
        .flatten()
        .filter(|line| is_printed(line))
        .count();
    for inset in toolpaths.iter_mut() {
        let mut index = 0;
        while index < inset.len() {
            let line = &inset[index];
            let min_width = line.get_minimal_width();
            let check_length = if params.is_top_or_bottom_layer {
                min_width / 2
            } else {
                (min_width as f32 * params.min_length_factor) as Coord
            };
            if line.is_odd && !line.is_closed && shorter_than(line, check_length) {
                if params.keep_last_printed_line && is_printed(line) {
                    // The only line of an outline nearly square or round
                    // is as long as its sides differ, which may be next
                    // to nothing: kept, as a dot where it is shorter than
                    // one (the length of `make_dot`'s open ring).
                    if printed == 1 {
                        let line = &mut inset[index];
                        let width = line.junctions.iter().map(|j| j.w).max().unwrap_or(0);
                        if line.get_length() < width * 5 / 8
                            && let (Some(a), Some(b)) =
                                (line.junctions.first(), line.junctions.last())
                        {
                            let middle = Point2 {
                                x: (a.p.x + b.p.x) / 2,
                                y: (a.p.y + b.p.y) / 2,
                            };
                            line.make_dot(middle, width);
                        }
                        index += 1;
                        continue;
                    }
                    printed -= 1;
                }
                // The last takes its place, and is looked at next.
                inset.swap_remove(index);
            } else {
                index += 1;
            }
        }
    }
}

/// Takes the walls of no width out of `toolpaths`: they mark where the
/// walls end, and closed ones are the outline of what is left inside
/// (`separateOutInnerContour`).
fn separate_out_inner_contour(
    toolpaths: &mut Vec<VariableWidthLines>,
) -> Result<Vec<ExPolygon>, ClipError> {
    let mut actual = Vec::new();
    let mut contour: Vec<Polygon> = Vec::new();
    for inset in toolpaths.drain(..) {
        if inset.is_empty() {
            continue;
        }
        // By the first junction of the last line that has one.
        let is_contour = inset
            .iter()
            .rev()
            .find_map(|line| line.junctions.first())
            .is_some_and(|junction| junction.w == 0);
        if is_contour {
            contour.extend(
                inset
                    .iter()
                    .filter(|line| !line.is_odd && line.is_closed)
                    .map(ExtrusionLine::to_polygon),
            );
        } else {
            actual.push(inset);
        }
    }
    *toolpaths = actual;
    // Pieces joined into walls are wound either way; what is inside one
    // and not inside another within it is the inside.
    edge_clip::union_even_odd(&contour)
}

#[cfg(test)]
mod tests {
    use edge_geom::Point2;

    use super::*;

    pub(crate) fn params(inset_count: usize) -> Params {
        Params {
            bead_width_0: 420_000,
            bead_width_x: 450_000,
            inset_count,
            wall_0_inset: 0,
            layer_height: 0.2,
            min_bead_width: 0.34,
            min_feature_size: 0.1,
            thin_bead_width: 0.0,
            thin_feature_size: 0.0,
            min_odd_wall_width: 0.0,
            min_even_wall_width: 0.0,
            min_length_factor: 0.5,
            wall_transition_length: 0.4,
            wall_transition_angle: 10.0,
            wall_transition_filter_deviation: 0.1,
            wall_distribution_count: 1,
            is_top_or_bottom_layer: false,
            keep_last_printed_line: false,
            wall_maximum_resolution: 500_000,
            wall_maximum_deviation: 25_000,
        }
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }
    }

    fn walls(shape: ExPolygon, inset_count: usize) -> Walls {
        generate(&[shape], &params(inset_count)).unwrap()
    }

    /// How wide the lines are half way along a fin so thick, in mm.
    fn across_a_fin(thick: f64, params: &Params) -> Vec<f64> {
        let made = generate(&[rect(0.0, 0.0, 20.0, thick)], params).unwrap();
        let mut found: Vec<f64> = (made.toolpaths.iter().flatten())
            .flat_map(|line| line.junctions.windows(2))
            .filter(|pair| {
                let (a, b) = (pair[0].p.x, pair[1].p.x);
                a.min(b) <= 10_000_000 && a.max(b) > 10_000_000
            })
            .map(|pair| pair[0].w as f64 * 1e-6)
            .collect();
        found.sort_by(f64::total_cmp);
        found
    }

    #[test]
    fn a_thin_part_gets_a_thinner_line_and_a_thick_one_the_same() {
        let off = params(2);
        // 60% of a 0.4 mm nozzle; 45% and parts down to 15%.
        let balanced = Params {
            thin_bead_width: 0.24,
            ..off
        };
        let text = Params {
            thin_bead_width: 0.18,
            thin_feature_size: 0.06,
            ..off
        };
        // As the reference's test has it (test_fine_detail.cpp, "what a fin
        // of 0.15 - 1.00 mm becomes on a 0.4 nozzle").
        for (thick, asked, wide) in [
            (0.05, &text, None),
            (0.07, &off, None),
            (0.07, &balanced, None),
            (0.07, &text, Some(0.18)),
            (0.12, &off, Some(0.34)),
            (0.12, &balanced, Some(0.24)),
            (0.12, &text, Some(0.18)),
            (0.21, &balanced, Some(0.24)),
            (0.21, &text, Some(0.21)),
            (0.30, &off, Some(0.34)),
            (0.30, &balanced, Some(0.30)),
            (0.30, &text, Some(0.30)),
        ] {
            let found = across_a_fin(thick, asked);
            assert_eq!(found.len(), usize::from(wide.is_some()), "{thick}");
            for (found, wide) in found.iter().zip(wide) {
                assert!((found - wide).abs() < 0.003, "{thick}: {found}, {wide}");
            }
        }
        for hundredths in (36..=120).step_by(4) {
            let thick = f64::from(hundredths) / 100.0;
            let usual = across_a_fin(thick, &off);
            assert!(!usual.is_empty());
            assert_eq!(across_a_fin(thick, &balanced), usual, "{thick}");
            assert_eq!(across_a_fin(thick, &text), usual, "{thick}");
        }
    }

    #[test]
    fn a_thin_line_is_never_narrower_than_its_layer_is_tall() {
        // On 0.28 mm layers a spacing of 0.18 mm would be a line 0.24 wide.
        let tall = Params {
            thin_bead_width: 0.18,
            layer_height: 0.28,
            ..params(2)
        };
        let found = across_a_fin(0.12, &tall);
        assert_eq!(found.len(), 1);
        let width = found[0] + 0.28 * (1.0 - 0.25 * std::f64::consts::PI);
        assert!((width - 0.28).abs() < 0.001, "{width}");
        // And one asked for wider than the usual narrowest is that.
        let wide = Params {
            thin_bead_width: 0.4,
            thin_feature_size: 0.2,
            ..params(2)
        };
        assert_eq!(across_a_fin(0.12, &wide), across_a_fin(0.12, &params(2)));
    }

    #[test]
    fn lines_are_made_two_and_added_by_minimums_of_their_own() {
        let odd = Params {
            min_odd_wall_width: 0.18,
            ..params(2)
        };
        // One line is made two where each has 0.18 mm, not 0.34.
        assert_eq!(across_a_fin(0.52, &params(2)).len(), 1);
        assert_eq!(across_a_fin(0.52, &odd).len(), 2);
        // A third line goes between two where there is room for 0.18 mm.
        let even = Params {
            min_even_wall_width: 0.18,
            ..params(2)
        };
        assert_eq!(across_a_fin(1.08, &params(2)).len(), 2);
        assert_eq!(across_a_fin(1.08, &even).len(), 3);
        assert_eq!(across_a_fin(0.52, &even).len(), 1);
    }

    #[test]
    fn the_only_line_of_a_small_outline_is_kept_as_a_dot() {
        // A stub 0.50 by 0.52 mm: one line down its middle, 0.02 mm long.
        let stub = [rect(0.0, 0.0, 0.5, 0.52)];
        let made = |keep_last_printed_line: bool, outline: &[ExPolygon]| {
            let params = Params {
                keep_last_printed_line,
                ..params(2)
            };
            generate(outline, &params).unwrap().toolpaths
        };
        assert_eq!(made(false, &stub), Vec::<VariableWidthLines>::new());
        let kept = made(true, &stub);
        assert_eq!((kept.len(), kept[0].len()), (1, 1));
        let dot = &kept[0][0];
        // A ring of an eighth of the line's width about the middle.
        for junction in &dot.junctions {
            let (x, y) = (junction.p.x - 250_000, junction.p.y - 260_000);
            let r = (x as f64).hypot(y as f64);
            assert!(
                (r - junction.w as f64 / 8.0).abs() < 20.0,
                "{r} {}",
                junction.w
            );
        }
        assert!(dot.junctions.len() >= 4);
        // Beside something else that is printed, it is dropped as before.
        let both = [stub[0].clone(), rect(5.0, 0.0, 15.0, 10.0)];
        assert_eq!(made(true, &both), made(false, &both));
    }

    #[test]
    fn a_square_gets_its_walls_at_full_width() {
        let walls = walls(rect(0.0, 0.0, 20.0, 20.0), 2);
        assert_eq!(walls.toolpaths.len(), 2);
        // One closed loop a depth, each as wide as set, the outer one's
        // middle 0.21 mm in and the inner one's 0.42 + 0.225.
        for (depth, (width, inset)) in [(420_000, 210_000), (450_000, 645_000)]
            .into_iter()
            .enumerate()
        {
            let lines = &walls.toolpaths[depth];
            assert_eq!(lines.len(), 1);
            let line = &lines[0];
            assert!(line.is_closed && !line.is_odd && line.inset_idx == depth);
            assert_eq!(line.junctions.first(), line.junctions.last());
            assert_eq!(line.junctions.len(), 5);
            assert!(line.junctions.iter().all(|j| j.w == width));
            assert!(line.junctions.iter().all(|j| {
                [j.p.x, j.p.y]
                    .iter()
                    .all(|&c| c == inset || c == 20_000_000 - inset)
            }));
        }
        // Inside the walls: 20 - 2 * (0.42 + 0.45) mm a side.
        let inside: f64 = walls.inner_contour.iter().map(ExPolygon::area_mm2).sum();
        assert!((inside - 18.26 * 18.26).abs() < 1e-3, "{inside}");

        // No walls asked for: the outline is the inside.
        let none = walls_of_none();
        assert!(none.toolpaths.is_empty());
        assert_eq!(none.inner_contour, [rect(0.0, 0.0, 20.0, 20.0)]);
    }

    fn walls_of_none() -> Walls {
        walls(rect(0.0, 0.0, 20.0, 20.0), 0)
    }

    #[test]
    fn a_strip_too_thin_for_two_walls_gets_one_line_as_wide_as_it_is() {
        let walls = walls(rect(0.0, 0.0, 20.0, 0.6), 2);
        assert_eq!(walls.toolpaths.len(), 1);
        let line = &walls.toolpaths[0][0];
        assert!(line.is_odd && !line.is_closed);
        assert!(
            line.junctions
                .iter()
                .all(|j| j.w == 600_000 && j.p.y == 300_000)
        );
        // From half its width in from one end to the same from the other.
        assert_eq!(line.get_length(), 19_400_000);
        assert!(walls.inner_contour.is_empty());
    }

    #[test]
    fn a_strip_between_gets_a_loop_and_a_line_down_the_middle() {
        let walls = walls(rect(0.0, 0.0, 20.0, 1.5), 2);
        assert_eq!(walls.toolpaths.len(), 2);
        let outer = &walls.toolpaths[0][0];
        assert!(outer.is_closed && outer.junctions.iter().all(|j| j.w == 420_000));
        // What the two sides of the loop leave: 1.5 - 2 * 0.42.
        let middle = &walls.toolpaths[1][0];
        assert!(middle.is_odd && !middle.is_closed);
        assert!(
            middle
                .junctions
                .iter()
                .all(|j| j.w == 660_000 && j.p.y == 750_000)
        );
        assert!(walls.inner_contour.is_empty());
    }

    #[test]
    fn a_wedge_changes_from_two_lines_to_one_along_its_length() {
        // 30 mm long, 1.6 mm wide at one end and 0.5 at the other.
        let wedge = ExPolygon {
            contour: Polygon {
                points: [(0.0, 0.0), (30.0, 0.55), (30.0, 1.05), (0.0, 1.6)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        };
        let walls = walls(wedge, 2);
        let all: Vec<&ExtrusionLine> = walls.toolpaths.iter().flatten().collect();
        assert!(!all.is_empty());
        // Widths change along the lines. Where one line becomes two
        // each starts at about three quarters of its full width (the
        // narrowest allowed sets where that happens, not a floor), and
        // none is wider than two lines' worth.
        let widths: Vec<Coord> = all
            .iter()
            .flat_map(|line| line.junctions.iter().map(|j| j.w))
            .collect();
        let (least, most) = (*widths.iter().min().unwrap(), *widths.iter().max().unwrap());
        assert!(
            least >= 300_000 && most <= 900_000 && most > least,
            "{least}..{most}"
        );
        // Everything laid is inside the wedge.
        assert!(
            all.iter()
                .flat_map(|line| &line.junctions)
                .all(|j| { (0..=30_000_000).contains(&j.p.x) && (0..=1_600_000).contains(&j.p.y) })
        );
        // The same again, the same.
        let again = generate(
            &[ExPolygon {
                contour: Polygon {
                    points: [(0.0, 0.0), (30.0, 0.55), (30.0, 1.05), (0.0, 1.6)]
                        .map(|(x, y)| Point2::from_mm(x, y))
                        .to_vec(),
                },
                holes: Vec::new(),
            }],
            &params(2),
        )
        .unwrap();
        assert_eq!(again, walls);
    }

    #[test]
    fn a_ring_is_walled_inside_and_out() {
        let mut ring = rect(0.0, 0.0, 20.0, 20.0);
        ring.holes.push(Polygon {
            points: [(5.0, 5.0), (5.0, 15.0), (15.0, 15.0), (15.0, 5.0)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        });
        let walls = walls(ring, 2);
        assert_eq!(walls.toolpaths.len(), 2);
        // An outer and an inner loop at each depth.
        assert!(walls.toolpaths.iter().all(|lines| lines.len() == 2));
        assert!(walls.toolpaths.iter().flatten().all(|line| line.is_closed));
        // The walls go round the hole's corners in arcs, 0.87 mm out,
        // so the inside has that much more at each than a square corner.
        let inside: f64 = walls.inner_contour.iter().map(ExPolygon::area_mm2).sum();
        let corners = 4.0 * 0.87 * 0.87 * (1.0 - std::f64::consts::FRAC_PI_4);
        let expected = 18.26 * 18.26 - 11.74 * 11.74 + corners;
        assert!(
            (inside - expected).abs() < 0.05,
            "{inside} against {expected}"
        );
    }
}
