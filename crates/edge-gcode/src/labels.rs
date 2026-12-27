//! Each copy on the plate labelled in the file so a printer can cancel it
//! while printing, as the reference labels them (GCode.cpp
//! `set_object_info`, `process_layer`, `instance_name`,
//! `_encode_label_ids_to_base64`; GCodeWriter.cpp
//! `add_object_change_labels`).
//!
//! A copy's moves on a layer are put between a start and a stop: on a
//! Bambu Lab printer `M624` and `M625` with comments naming its number,
//! on Klipper `EXCLUDE_OBJECT_START` and `_END` by name, on Marlin and
//! RepRapFirmware `M486 S<n>` and `M486 S-1`. Klipper, Marlin and
//! RepRapFirmware are told every copy before the print starts. The start
//! and the stop are written with the first travel or extrusion after
//! them, so the retraction before a copy's first travel stays outside it,
//! as there.
//!
//! A Bambu Lab printer skips a copy by dropping its blocks (`M624` to
//! `M625`) whole, so whatever a block changes for what comes after it is
//! lost with it: how far the filament is pulled back, the head's height,
//! a change of filament. On a plate of several copies in several filaments,
//! or with a prime tower, the blocks are kept neutral ([`Neutral`]).

use edge_extrusion::{ExtrusionLoop, ExtrusionPath};
use edge_geom::{Point2, unscaled};
use edge_template::stream_double;

use crate::settings::{Labelling, ObjectLabel, Plate};

/// GCode.cpp `sanitize_instance_name`: each run of the characters
/// `[ !@#$%^&*()=+[]{};:",']` made one underscore, and one underscore
/// at either end taken off.
pub(crate) fn sanitize(name: &str) -> String {
    const ODD: &str = " !@#$%^&*()=+[]{};:\",'";
    let mut out = String::with_capacity(name.len());
    let mut in_run = false;
    for c in name.chars() {
        if ODD.contains(c) {
            if !in_run {
                out.push('_');
            }
            in_run = true;
        } else {
            out.push(c);
            in_run = false;
        }
    }
    if out.starts_with('_') {
        out.remove(0);
    }
    if out.ends_with('_') {
        out.pop();
    }
    out
}

/// GCode.cpp `get_instance_name`: `<object>_id_<n>_copy_<m>`.
pub(crate) fn instance_name(label: &ObjectLabel) -> String {
    sanitize(&format!(
        "{}_id_{}_copy_{}",
        sanitize(&label.name),
        label.object,
        label.copy
    ))
}

/// The eight bytes of `value`, lowest first, in base 64 with padding
/// (GCode.cpp `encodeBase64`).
fn base64(value: u64) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = value.to_le_bytes();
    let mut out = String::with_capacity(12);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (at, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if at <= chunk.len() {
                out.push(ALPHABET[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A copy's outline across the bed from the corners of its mesh
/// (`PrintInstance::get_convex_hull_2d`): their convex hull, thinned by
/// Douglas-Peucker to `tolerance` mm round the closed outline, and each
/// corner rounded to 0.1 mm.
pub fn label_outline(corners: impl IntoIterator<Item = Point2>, tolerance: f64) -> Vec<Point2> {
    let hull = edge_geom::convex_hull(corners).points;
    let Some(&first) = hull.first() else {
        return Vec::new();
    };
    let mut closed = hull;
    closed.push(first);
    let mut thinned = crate::arc::douglas_peucker(&closed, edge_geom::scaled(tolerance) as f64);
    thinned.pop();
    let grid = edge_geom::scaled(0.1) as f64;
    let round = |v: i64| ((v as f64 / grid).round() * grid) as i64;
    thinned
        .into_iter()
        .map(|p| Point2 {
            x: round(p.x),
            y: round(p.y),
        })
        .collect()
}

/// The numbers of the plate's copies a Bambu Lab printer knows them by,
/// in order (GCode.cpp `m_label_objects_ids`).
pub(crate) fn sorted_numbers(labels: &[ObjectLabel]) -> Vec<u32> {
    let mut numbers: Vec<u32> = labels.iter().map(|label| label.identify).collect();
    numbers.sort_unstable();
    numbers
}

/// Blocks that leave the printer as they found it, run or dropped
/// (GCodeWriter.cpp `set_neutral_object_blocks`, GCode.cpp
/// `plan_sequential_object_blocks`): the filament as far pulled back, no
/// change of filament that a later copy counts on, and a height that is
/// named again after.
#[derive(Clone, Debug, Default)]
pub(crate) struct Neutral {
    pub on: bool,
    /// Objects have retractions of their own: a block may end further
    /// pulled back than it began, for the way to the next object, and is
    /// brought back to it (`m_object_blocks_both_ways`).
    pub both_ways: bool,
    /// Printing object by object, how far back the filament is at both
    /// ends of every block at least: the longest retraction among the
    /// copy's filaments. The blocks of one copy follow each other with no
    /// travel between, and may start in one filament and end in another.
    pub ends: f64,
    /// Printing object by object, the first of the copy's layers whose
    /// changes of filament go outside its blocks: the last with one. The
    /// next copy is written for the filament that one takes up; the
    /// changes before it matter to this copy alone and are skipped with it.
    pub outside_from: usize,
    /// On tools of their own, the filaments nothing before the block in
    /// hand has taken up. The change onto such a one goes outside the
    /// blocks too: a printer that dropped it would not have pulled the
    /// filament back when a later copy counts on it.
    pub unused: Vec<bool>,
    /// How far back the filament was as the block in hand started, and how
    /// high the head was, where known.
    pub start_retracted: f64,
    /// Of that, a change's extra still to be pushed on.
    pub start_extra: f64,
    pub start_height: Option<f64>,
    /// What the last block pulled back beyond the travel's retraction, to
    /// be pushed on again before the next starts.
    pub give_back: f64,
    /// The last block left the head at another height than it found it,
    /// with no lift to come that would name it: the next travel does.
    pub height_left: bool,
    /// The filament is changed inside the block: the copy's next one goes
    /// on in it.
    pub joined: bool,
}

impl Neutral {
    /// For a copy printed on its own, from filament `loaded` on:
    /// `layers` are the filaments of each of its layers in turn,
    /// `retraction` each filament's length. On tools of their own
    /// `at_change` gives how far a change leaves each pulled back; where
    /// they differ, every change goes outside the blocks: skipped from the
    /// middle on, one tool may be in hand where the other is written for.
    /// (`plan_sequential_object_blocks` reckons with one nozzle.)
    pub(crate) fn for_copy<'a>(
        loaded: usize,
        layers: impl IntoIterator<Item = &'a [usize]>,
        retraction: impl Fn(usize) -> f64,
        at_change: Option<&dyn Fn(usize) -> f64>,
    ) -> Self {
        let mut in_hand = loaded;
        let mut ends = retraction(loaded);
        let mut outside_from = 0;
        let mut alike = true;
        for (number, filaments) in layers.into_iter().enumerate() {
            for &filament in filaments {
                if filament != in_hand {
                    in_hand = filament;
                    outside_from = number;
                    ends = ends.max(retraction(filament));
                    alike &= at_change
                        .is_none_or(|length| (length(filament) - length(loaded)).abs() < 1e-4);
                }
            }
        }
        if !alike {
            outside_from = 0;
        }
        Self {
            on: true,
            ends,
            outside_from,
            ..Self::default()
        }
    }
}

/// What goes into the file as a copy starts and as it stops.
pub(crate) fn start_and_stop(
    how: Labelling,
    labels: &[ObjectLabel],
    copy: usize,
) -> (String, String) {
    let label = &labels[copy];
    match how {
        Labelling::Bambu => {
            let numbers = sorted_numbers(labels);
            let bit = numbers
                .iter()
                .position(|number| *number == label.identify)
                .unwrap_or(0);
            (
                format!(
                    "; start printing object, unique label id: {}\nM624 {}\n",
                    label.identify,
                    base64(1u64 << bit)
                ),
                format!(
                    "; stop printing object, unique label id: {}\nM625\n",
                    label.identify
                ),
            )
        }
        Labelling::Klipper => {
            let name = instance_name(label);
            (
                format!("EXCLUDE_OBJECT_START NAME={name}\n"),
                format!("EXCLUDE_OBJECT_END NAME={name}\n"),
            )
        }
        Labelling::Marlin | Labelling::RepRap => {
            (format!("M486 S{}\n", label.unique), "M486 S-1\n".to_owned())
        }
    }
}

/// The comments naming a copy where it starts and stops
/// (`gcode_label_objects`).
pub(crate) fn comments(label: &ObjectLabel) -> (String, String) {
    let named = format!("{} id:{} copy {}", label.name, label.object, label.copy);
    (
        format!("; printing object {named}\n"),
        format!("; stop printing object {named}\n"),
    )
}

/// Every copy as the firmware is told of it before the print starts
/// (GCode.cpp `set_object_info`): Klipper's name, middle and outline,
/// Marlin's and RepRapFirmware's number and name. Nothing for a Bambu
/// Lab printer, whose numbers are in the header.
pub(crate) fn definitions(how: Labelling, labels: &[ObjectLabel]) -> String {
    let mut out = String::new();
    for label in labels {
        let name = instance_name(label);
        match how {
            Labelling::Bambu => {}
            Labelling::Klipper => {
                let point = |p: &Point2| {
                    format!(
                        "[{},{}]",
                        stream_double(unscaled(p.x)),
                        stream_double(unscaled(p.y))
                    )
                };
                let mut corners: Vec<String> = label.hull.iter().map(point).collect();
                if let Some(first) = label.hull.first() {
                    corners.push(point(first));
                }
                out.push_str(&format!(
                    "EXCLUDE_OBJECT_DEFINE NAME={name} CENTER={},{} POLYGON=[{}]\n",
                    stream_double(label.centre[0]),
                    stream_double(label.centre[1]),
                    corners.join(",")
                ));
            }
            Labelling::Marlin => {
                out.push_str(&format!("M486 S{}\nM486 A{name}\nM486 S-1\n", label.unique));
            }
            Labelling::RepRap => {
                out.push_str(&format!("M486 S{} A\"{name}\"\nM486 S-1\n", label.unique));
            }
        }
    }
    out
}

/// Whether `point` is inside or on the convex outline `hull`, which runs
/// counter-clockwise.
fn in_hull(hull: &[Point2], point: Point2) -> bool {
    if hull.len() < 3 {
        return false;
    }
    (0..hull.len()).all(|at| {
        let (a, b) = (hull[at], hull[(at + 1) % hull.len()]);
        i128::from(b.x - a.x) * i128::from(point.y - a.y)
            - i128::from(b.y - a.y) * i128::from(point.x - a.x)
            >= 0
    })
}

fn hull_area(hull: &[Point2]) -> i128 {
    (0..hull.len())
        .map(|at| {
            let (a, b) = (hull[at], hull[(at + 1) % hull.len()]);
            i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)
        })
        .sum::<i128>()
        .abs()
}

/// The middle of a copy's box, in the toolpaths' units.
pub(crate) fn middle(label: &ObjectLabel) -> Point2 {
    Point2::from_mm(label.centre[0], label.centre[1])
}

/// The copy a point printed belongs to: of the copies whose outline holds
/// it, the smallest, so a copy stood inside another's outline is told
/// from it; failing all, the one whose outline is nearest, not whose
/// middle is: outlines are thinned, so a wall may lie just outside its
/// own, and a brim or a support does. Each copy's walls and fill lie over
/// its own outline, so this finds whose they are.
pub(crate) fn owner(labels: &[ObjectLabel], point: Point2) -> usize {
    let holding = (labels.iter().enumerate())
        .filter(|(_, label)| in_hull(&label.hull, point))
        .min_by_key(|(at, label)| (hull_area(&label.hull), *at))
        .map(|(at, _)| at);
    holding.unwrap_or_else(|| {
        (labels.iter().enumerate())
            .map(|(at, label)| (away(&label.hull, point), at))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map_or(0, |(_, at)| at)
    })
}

/// How far a point lies from a copy's outline, in units, squared; nothing
/// inside it.
fn away(hull: &[Point2], point: Point2) -> f64 {
    if in_hull(hull, point) {
        return 0.0;
    }
    (0..hull.len())
        .map(|at| {
            let (a, b) = (hull[at], hull[(at + 1) % hull.len()]);
            let (ex, ey) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (px, py) = ((point.x - a.x) as f64, (point.y - a.y) as f64);
            let long = ex * ex + ey * ey;
            let along = if long > 0.0 {
                ((px * ex + py * ey) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (px - along * ex).powi(2) + (py - along * ey).powi(2)
        })
        .fold(f64::INFINITY, f64::min)
}

impl Plate {
    /// The share of its plastic a loop of brim is laid with, where an object
    /// sets one: its object's (GCode.cpp `_extrude`, `brim_flow_ratio`, with
    /// the settings of the object whose brim is laid). A brim round several
    /// is the largest one's; there the one the head comes to first.
    pub(crate) fn brim_flow_of(&self, brim: &ExtrusionLoop) -> Option<f64> {
        if self.brim_flow.is_empty() {
            return None;
        }
        self.brim_flow.get(self.brim_of(brim)?).copied()
    }

    /// The copy a loop of brim is laid for: of several it goes round, the
    /// largest.
    pub(crate) fn brim_of(&self, brim: &ExtrusionLoop) -> Option<usize> {
        let round = (self.labels.iter().enumerate())
            .filter(|(_, label)| crate::inside::within(&brim.polygon, middle(label)))
            .max_by_key(|(at, label)| (hull_area(&label.hull), std::cmp::Reverse(*at)))
            .map(|(at, _)| at);
        match round {
            Some(at) => Some(at),
            None => self.nearest(*brim.polygon.points.first()?),
        }
    }

    /// The same of a stretch of brim cut out by the wall it lies nearest
    /// (`brim_filament_source`). The reference lays those with whichever
    /// object's settings it used last.
    pub(crate) fn brim_flow_at(&self, brim: &ExtrusionPath) -> Option<f64> {
        if self.brim_flow.is_empty() {
            return None;
        }
        self.brim_flow.get(self.brim_at(brim)?).copied()
    }

    /// The copy such a stretch is laid for.
    pub(crate) fn brim_at(&self, brim: &ExtrusionPath) -> Option<usize> {
        self.nearest(*brim.points.get(brim.points.len() / 2)?)
    }

    /// Whether the copy with a wall at a point has its outer walls laid
    /// before the inner ones on the bed ([`Plate::outer_first`]).
    pub(crate) fn outer_first_at(&self, wall: Point2) -> bool {
        self.outer_first.contains(&true)
            && (self.outer_first.get(owner(&self.labels, wall))).is_some_and(|first| *first)
    }

    /// The copy whose outline is nearest a point.
    fn nearest(&self, point: Point2) -> Option<usize> {
        (self.labels.iter().enumerate())
            .map(|(at, label)| (away(&label.hull, point), at))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            .map(|(_, at)| at)
    }
}

/// The copy a brim loop belongs to: the one copy it goes round; none for
/// a loop round several (a brim they share, which belongs to none of
/// them, GCode.cpp `generate_object_brim`) or for a skirt. A loop round
/// none (a brim inside a hole) is the copy it lies over.
pub(crate) fn brim_owner(labels: &[ObjectLabel], brim: &ExtrusionLoop) -> Option<usize> {
    let ring = &brim.polygon.points;
    let around: Vec<usize> = (labels.iter().enumerate())
        .filter(|(_, label)| crate::inside::within(&brim.polygon, middle(label)))
        .map(|(at, _)| at)
        .collect();
    match around.as_slice() {
        [one] => Some(*one),
        [] => ring.first().map(|first| owner(labels, *first)),
        _ => None,
    }
}

/// The order the copies in `present` are printed in on a layer (GCode.cpp
/// `process_layer`, `sort_print_object_instances`; ShortestPath.cpp
/// `chain_print_object_instances`): where the project has the copies, or
/// the middles of their boxes, chained as the reference chains them ([`edge_extrusion::chain_points`]). Without a
/// prime tower the chain runs through every copy on the plate, from
/// whichever end the reference's chaining leaves first, once for the
/// whole print (`print_object_instances_ordering`).
///
/// On a layer with a prime tower (`tower`, where it is set to stand) it
/// runs through every copy of each object printing on the layer, starts
/// from the tower and is taken backwards, so the copy nearest the tower
/// comes last, as the reference does since aceRage/EdgeSlicer#1041
/// (GCode.cpp `process_layer`, `wt_pos`, now scaled and with the plate's
/// origin). Before it the reference built its point from `wipe_tower_x`
/// and `_y` in millimetres taken as its own units, unscaled, and without
/// the plate's place among the others, so its chain started at the first
/// plate's corner instead.
///
/// `listed`, they are printed as the project lists them, object by object
/// and each one's copies in turn, tower or not (`print_order`
/// `as_obj_list`; GCode.cpp `sort_object_instances_by_model_order`): the
/// order the labels are given in.
pub(crate) fn order(
    labels: &[ObjectLabel],
    present: &[bool],
    tower: Option<Point2>,
    listed: bool,
) -> Vec<usize> {
    if listed {
        return (0..labels.len()).filter(|at| present[*at]).collect();
    }
    // The tower's chain runs through every copy of each object printing
    // on the layer; the plate's through every copy.
    let chained: Vec<usize> = match tower {
        Some(_) => (0..labels.len())
            .filter(|at| {
                (0..labels.len())
                    .any(|other| present[other] && labels[other].object == labels[*at].object)
            })
            .collect(),
        None => (0..labels.len()).collect(),
    };
    let points: Vec<[f64; 2]> = chained
        .iter()
        .map(|at| {
            let m = labels[*at].shift.unwrap_or_else(|| middle(&labels[*at]));
            [m.x as f64, m.y as f64]
        })
        .collect();
    let start = tower.map(|at| [at.x as f64, at.y as f64]);
    let mut ordered: Vec<usize> = edge_extrusion::chain_points(&points, start)
        .into_iter()
        .map(|at| chained[at])
        .collect();
    if tower.is_some() {
        ordered.reverse();
    }
    ordered.retain(|at| present[*at]);
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn label(name: &str, object: usize, identify: u32, centre: [f64; 2]) -> ObjectLabel {
        let [x, y] = centre;
        ObjectLabel {
            name: name.to_owned(),
            object,
            copy: 0,
            unique: object,
            identify,
            centre,
            shift: None,
            hull: vec![
                Point2::from_mm(x - 5.0, y - 5.0),
                Point2::from_mm(x + 5.0, y - 5.0),
                Point2::from_mm(x + 5.0, y + 5.0),
                Point2::from_mm(x - 5.0, y + 5.0),
            ],
            bounds: [x - 5.0, y - 5.0, 0.0, x + 5.0, y + 5.0, 10.0],
        }
    }

    /// Copies go in order by where the project has them, not by the middles
    /// of their boxes, which are elsewhere where one is turned.
    #[test]
    fn copies_go_in_order_by_where_the_project_has_them() {
        let boxes = [[10.0, 0.0], [50.0, 0.0], [30.0, 0.0]];
        let places = [[10.0, 0.0], [30.0, 0.0], [50.0, 0.0]];
        let row = |centres: [[f64; 2]; 3]| [0, 1, 2].map(|at| label("a", at, 1, centres[at]));
        let mut shifted = row(boxes);
        for (label, [x, y]) in shifted.iter_mut().zip(places) {
            label.shift = Some(Point2::from_mm(x, y));
        }
        let order = |labels: &[ObjectLabel]| order(labels, &[true; 3], None, false);
        assert_eq!(order(&shifted), order(&row(places)));
        assert_ne!(order(&shifted), order(&row(boxes)));
    }

    #[test]
    fn names_and_numbers_are_written_as_the_reference_writes_them() {
        assert_eq!(sanitize("MC Arms"), "MC_Arms");
        assert_eq!(sanitize(" (a) [b]; c"), "a_b_c");
        assert_eq!(
            instance_name(&label("MC Arms", 2, 9, [0.0; 2])),
            "MC_Arms_id_2_copy_0"
        );
        // The reference's file for one copy, numbered 8.
        assert_eq!(base64(1), "AQAAAAAAAAA=");
        assert_eq!(base64(1 << 9), "AAIAAAAAAAA=");
        let labels = [
            label("b", 1, 12, [10.0, 10.0]),
            label("a", 0, 8, [50.0, 10.0]),
        ];
        let (start, stop) = start_and_stop(Labelling::Bambu, &labels, 0);
        assert_eq!(
            start,
            "; start printing object, unique label id: 12\nM624 AgAAAAAAAAA=\n"
        );
        assert_eq!(stop, "; stop printing object, unique label id: 12\nM625\n");
        let (start, _) = start_and_stop(Labelling::Marlin, &labels, 1);
        assert_eq!(start, "M486 S0\n");
        assert_eq!(
            definitions(Labelling::RepRap, &labels[..1]),
            "M486 S1 A\"b_id_1_copy_0\"\nM486 S-1\n"
        );
        assert_eq!(
            definitions(Labelling::Klipper, &labels[..1]),
            "EXCLUDE_OBJECT_DEFINE NAME=b_id_1_copy_0 CENTER=10,10 POLYGON=[[5,5],[15,5],[15,15],[5,15],[5,5]]\n"
        );
    }

    #[test]
    fn each_point_and_brim_finds_its_copy_and_the_copies_their_order() {
        let labels = [
            label("a", 0, 1, [10.0, 10.0]),
            label("b", 1, 2, [40.0, 10.0]),
            label("c", 2, 3, [80.0, 10.0]),
        ];
        assert_eq!(owner(&labels, Point2::from_mm(41.0, 12.0)), 1);
        // Outside every outline: the nearest one, not the nearest middle.
        assert_eq!(owner(&labels, Point2::from_mm(70.0, 30.0)), 2);
        let mut long = label("long", 3, 4, [50.0, 50.0]);
        long.hull = [(0.0, 45.0), (100.0, 45.0), (100.0, 55.0), (0.0, 55.0)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec();
        let beside = [long, label("small", 4, 5, [107.0, 50.0])];
        assert_eq!(owner(&beside, Point2::from_mm(100.3, 50.0)), 0);
        assert_eq!(owner(&beside, Point2::from_mm(101.8, 50.0)), 1);
        // From the tower, taken backwards: the copy nearest the tower
        // last, wherever the tower stands (not from the first plate's
        // corner, where the reference's unscaled `wt_pos` started it
        // before aceRage/EdgeSlicer#1041).
        let all = [true; 3];
        assert_eq!(
            order(&labels, &all, Some(Point2::from_mm(100.0, 10.0)), false),
            [0, 1, 2]
        );
        assert_eq!(
            order(&labels, &all, Some(Point2::from_mm(0.0, 10.0)), false),
            [2, 1, 0]
        );
        let free = order(&labels, &[true, false, true], None, false);
        assert!(free == [0, 2] || free == [2, 0], "{free:?}");
        // As the project lists them, wherever the tower stands.
        let tower = Some(Point2::from_mm(0.0, 10.0));
        assert_eq!(order(&labels, &all, tower, true), [0, 1, 2]);
        assert_eq!(order(&labels, &[false, true, true], None, true), [1, 2]);
    }
}
