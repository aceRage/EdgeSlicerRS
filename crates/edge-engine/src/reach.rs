//! What each nozzle of a printer of two reaches (the Bambu Lab H2D, H2C
//! and X2D: `extruder_printable_area`, `extruder_printable_height`), which
//! filaments that keeps off a nozzle, and the check that no finished line
//! is given to a nozzle that cannot reach it (ExtruderAreas.cpp; Print.cpp
//! `extruder_reach_error`, `prime_tower_reach_error`; PrintObject.cpp
//! `detect_extruder_geometric_unprintables`).
//!
//! On purpose not as the reference:
//!
//! - A filament is kept off a nozzle by the lines it lays, supports among
//!   them. The reference goes by the regions' outlines and by all filaments
//!   a region names, laid there or not.
//! - It refuses a plate where every nozzle is kept from some object of a
//!   filament's by the object's whole outline; here by the filament's own
//!   lines, so that a wide object whose left is in one filament and whose
//!   right is in another is printed.
//! - The finished print is looked through once more
//!   ([`Reach::check_plan`]), and refused where a line lies out of reach.

//!
//! Brims and skirts are held to a nozzle's reach as the reference has them
//! since aceRage/EdgeSlicer#1665 (BrimSkirtReach.cpp): the filaments are
//! grouped again for a brim no filament that may lay it reaches
//! ([`Demand`]), a skirt is laid by a filament that reaches it
//! (`crate::reach_skirts`), and what still sticks out is cut. So are those of
//! a printer with a head for each filament ([`Reach::of_heads`]), and where
//! its second head lays a copy, at the part of the bed kept free for it.

use std::collections::BTreeSet;

use edge_config::Settings;
use edge_extrusion::{ExtrusionLoop, ExtrusionPath, Role};
use edge_geom::{Point2, unscaled};

use crate::Failure;

/// What a line's edge may lie over the border by, in mm: outlines and
/// widths are rounded.
const ROUNDING: f64 = 0.005;

/// How far the prime tower's box, an estimate, may lie over the border, in
/// mm (Print.cpp `prime_tower_reach_error`, `slack_mm`).
const TOWER_SLACK: f64 = 0.5;

/// Where each nozzle reaches and how high it prints.
#[derive(Clone, Debug)]
pub(crate) struct Reach {
    /// Each extruder's area, the whole bed for a missing or degenerate one.
    areas: Vec<Vec<[f64; 2]>>,
    /// Its height, the printer's for one of no limit of its own.
    heights: Vec<f64>,
    /// The filaments (from 0) whose rack pin only one extruder can take:
    /// giving them to the other is no way out (ToolSlots.cpp
    /// `tied_to_rack_nozzle`).
    tied: BTreeSet<usize>,
}

/// How far the middle of a line of a skirt, brim or support may lie outside
/// what its nozzle reaches, in mm (BrimSkirtReach.hpp
/// `BRIM_SKIRT_REACH_TOLERANCE`, SupportFilament.cpp
/// `SUPPORT_REACH_TOLERANCE_XY`).
pub(crate) const AROUND_SLACK: f64 = 0.1;

/// What an automatic grouping goes by of where nozzles reach.
#[derive(Clone, Debug, Default)]
pub(crate) struct Barred {
    /// For each extruder the filaments (from 0) kept off it: those that
    /// print there what cannot be laid otherwise.
    pub lines: Vec<BTreeSet<i32>>,
    /// The brims not every nozzle reaches.
    pub demands: Vec<Demand>,
}

/// What one copy's brim asks of the grouping: a filament that may lay it on
/// a nozzle that reaches all of it (BrimSkirtReach.hpp `ReachDemand`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Demand {
    /// Per nozzle: whether it reaches all of it.
    pub reached_by: Vec<bool>,
    /// The filaments (from 0) the object itself prints on the first layer,
    /// or the one chosen for its brim.
    pub own: BTreeSet<i32>,
    /// Every filament that may turn out to lay it. Never too few: the brim
    /// counts as out of reach only when none of these is on a nozzle that
    /// reaches it.
    pub may_lay: BTreeSet<i32>,
}

impl Demand {
    /// Whether the grouping `map`, each filament's extruder from 1, has one
    /// of them where the brim is reached (`ReachDemand::met`).
    pub(crate) fn met(&self, map: &[i32]) -> bool {
        self.may_lay.iter().any(|filament| {
            let on = map.get(*filament as usize).map_or(-1, |on| on - 1);
            (usize::try_from(on).ok())
                .and_then(|on| self.reached_by.get(on).copied())
                .unwrap_or(true)
        })
    }
}

/// For each of two nozzles the filaments (from 0) to keep off it, over
/// `hard`, those that cannot be there at all, for the brims in `demands`
/// (ToolOrdering.cpp `steer_grouping_to_reach`): a brim's own filaments are
/// wished off the nozzle that does not reach it. A filament wished off both
/// stays free: of its brims one is cut whichever nozzle it is on.
pub(crate) fn kept_off_for(
    demands: &[Demand],
    hard: &[BTreeSet<i32>],
) -> Option<Vec<BTreeSet<i32>>> {
    let mut limits = hard.to_vec();
    let mut wishes = vec![BTreeSet::new(); 2];
    if limits.len() != 2 {
        return None;
    }
    for demand in demands {
        let [left, right] = demand.reached_by[..] else {
            continue;
        };
        if left == right {
            continue;
        }
        let off = usize::from(left);
        let free = |filament: &&i32| !hard[1 - off].contains(*filament);
        wishes[off].extend(demand.own.iter().filter(free));
    }
    for off in 0..2 {
        limits[off].extend(wishes[off].difference(&wishes[1 - off]));
    }
    Some(limits)
}

/// Some lines of one filament on one layer.
pub(crate) struct Laid<'a> {
    /// From 0.
    pub filament: usize,
    /// The top of the layer, in mm above the bed.
    pub top: f64,
    pub loops: &'a [ExtrusionLoop],
    pub paths: &'a [ExtrusionPath],
}

/// How much of the bed all of a printer's nozzles reach, for arranging
/// clear of the rest ("Avoid nozzle reach zones").
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Common {
    /// All of it.
    Whole,
    /// A rectangle, in mm: arranging takes that for the bed
    /// (Arrange.cpp `clip_bed_to_nozzle_reach`).
    Within([f64; 4]),
    /// Another shape: these are the bed's other parts, which nothing is to
    /// stand on (`nozzle_reach_blockers`; there only for a shape no bed can
    /// be made of, the arranger here taking rectangles alone).
    Round(Vec<edge_geom::Polygon>),
}

/// What each nozzle (from 0) alone reaches of the printer's bed, nozzles
/// that reach nothing alone left out (ExtruderAreas.cpp, `only`).
pub(crate) fn alone(
    settings: &Settings,
) -> Result<Vec<(usize, Vec<edge_geom::ExPolygon>)>, Failure> {
    let (Some(reach), Some(bed)) = (Reach::of(settings)?, crate::Bed::in_settings(settings)) else {
        return Ok(Vec::new());
    };
    let bed = whole([bed.min[0], bed.min[1], bed.max[0], bed.max[1]]);
    let areas = reach.regions()?;
    let mut alone = Vec::new();
    for (nozzle, area) in areas.iter().enumerate() {
        let others: Vec<_> = (areas.iter().enumerate())
            .filter(|(other, _)| *other != nozzle)
            .flat_map(|(_, area)| area.iter().cloned())
            .collect();
        let own = edge_clip::difference(&edge_clip::intersection(area, &bed)?, &others)?;
        if !own.is_empty() {
            alone.push((nozzle, own));
        }
    }
    Ok(alone)
}

/// What all nozzles reach of `bed` (from its corner to the other, in mm).
pub(crate) fn common(settings: &Settings, bed: [f64; 4]) -> Result<Common, Failure> {
    let Some(reach) = Reach::of(settings)?.filter(|_| has_reach_zones(settings)) else {
        return Ok(Common::Whole);
    };
    let bed = whole(bed);
    let shared = edge_clip::intersection(&reach.shared()?, &bed)?;
    let rest = edge_clip::difference(&bed, &shared)?;
    if rest.is_empty() {
        return Ok(Common::Whole);
    }
    if let [one] = shared.as_slice()
        && one.holes.is_empty()
    {
        let across = |of: fn(&Point2) -> i64| {
            let of = one.contour.points.iter().map(of);
            (of.clone().min().unwrap_or(0), of.max().unwrap_or(0))
        };
        let ((left, right), (front, back)) = (across(|p| p.x), across(|p| p.y));
        let corner = |p: &Point2| (p.x == left || p.x == right) && (p.y == front || p.y == back);
        if one.contour.points.iter().all(corner) {
            return Ok(Common::Within([left, front, right, back].map(unscaled)));
        }
    }
    Ok(Common::Round(
        rest.into_iter().map(|part| part.contour).collect(),
    ))
}

/// Whether some of the printer's bed is out of one of its nozzles' reach,
/// so that "Avoid nozzle reach zones" is offered (GLCanvas3D.cpp
/// `_render_arrange_menu`).
pub fn has_reach_zones(settings: &Settings) -> bool {
    alone(settings).is_ok_and(|alone| !alone.is_empty())
}

/// A bed as a region.
fn whole(bed: [f64; 4]) -> [edge_geom::ExPolygon; 1] {
    [edge_geom::ExPolygon {
        contour: edge_geom::Polygon {
            points: vec![
                Point2::from_mm(bed[0], bed[1]),
                Point2::from_mm(bed[2], bed[1]),
                Point2::from_mm(bed[2], bed[3]),
                Point2::from_mm(bed[0], bed[3]),
            ],
        },
        holes: Vec::new(),
    }]
}

impl Reach {
    /// None where every nozzle reaches all the others do: a printer of one
    /// nozzle, or one that names no areas (the U1).
    pub(crate) fn of(settings: &Settings) -> Result<Option<Self>, Failure> {
        let point = |text: &str| -> Option<[f64; 2]> {
            let (x, y) = text.trim().split_once('x')?;
            Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
        };
        let polygon = |text: &str| -> Vec<[f64; 2]> { text.split(',').filter_map(point).collect() };
        let bed: Vec<[f64; 2]> = (settings.texts("printable_area").unwrap_or_default().iter())
            .filter_map(|p| point(p))
            .collect();
        let mut areas: Vec<Vec<[f64; 2]>> = (settings
            .texts("extruder_printable_area")
            .unwrap_or_default()
            .iter())
        .flat_map(|text| text.split('#'))
        .map(polygon)
        .filter(|area| !area.is_empty())
        .collect();
        // One entry of two rectangles is two areas
        // (ExtruderAreas.cpp `split_merged_extruder_areas`).
        if areas.len() == 1 && areas[0].len() == 8 {
            let second = areas[0].split_off(4);
            areas.push(second);
        }
        let nozzles = settings.texts("nozzle_diameter").map_or(0, <[String]>::len);
        if areas.len() < 2 || bed.len() < 3 || nozzles < 2 {
            return Ok(None);
        }
        // A missing or degenerate area is the whole bed.
        let areas: Vec<Vec<[f64; 2]>> = (areas.into_iter())
            .map(|area| if area.len() >= 3 { area } else { bed.clone() })
            .collect();
        let printer = settings.float("printable_height")?.unwrap_or(0.0);
        let own = settings
            .floats("extruder_printable_height")?
            .unwrap_or_default();
        let heights: Vec<f64> = (0..areas.len())
            .map(|e| {
                (own.get(e).copied().flatten())
                    .filter(|h| h.is_finite() && *h > 0.0)
                    .unwrap_or(printer)
            })
            .collect();
        let alike = areas.iter().all(|area| *area == areas[0])
            && heights.iter().all(|h| (h - heights[0]).abs() < 1e-6);
        Ok((!alike).then(|| Self {
            areas,
            heights,
            tied: crate::rack::tied(settings),
        }))
    }

    /// [`Reach::of`] a printer with a head for each filament, three of them
    /// or more, each at its own (the Sovol M1D's right head goes from 60 mm
    /// on; Print.cpp `fixed_tool_areas`). Where a second head lays a copy,
    /// what the first reaches of the part of the bed the mode leaves free
    /// (`print_mode_copy_exclude_area`, `_mirror_`), whatever the printer
    /// says of its heads.
    pub(crate) fn of_heads(settings: &Settings) -> Result<Option<Self>, Failure> {
        let one = settings.flag("single_extruder_multi_material")? == Some(true);
        let heads = Self::of(settings)?.filter(|reach| !one && reach.areas.len() > 2);
        let Some(mode) = edge_config::PrintMode::of(settings)?.filter(|mode| mode.copies()) else {
            return Ok(heads);
        };
        let print = edge_gcode::PrintSettings::from_settings(settings)?;
        let Some(free) = (print.bed).and_then(|bed| mode.free_bed(settings, bed)) else {
            return Ok(heads);
        };
        let free = whole(free);
        let (own, height) = match &heads {
            Some(heads) => (
                edge_clip::intersection(&heads.area(mode.head())?, &free)?,
                heads.heights.get(mode.head()).copied().unwrap_or(0.0),
            ),
            None => (
                free.to_vec(),
                settings.float("printable_height")?.unwrap_or(0.0),
            ),
        };
        let Some(area) = (own.iter()).max_by(|a, b| a.area_mm2().total_cmp(&b.area_mm2())) else {
            return Err(format!(
                "{} mode leaves no part of the bed free that the first head reaches",
                mode.name()
            )
            .into());
        };
        Ok(Some(Self {
            areas: vec![
                (area.contour.points.iter())
                    .map(|p| [unscaled(p.x), unscaled(p.y)])
                    .collect(),
            ],
            heights: vec![height],
            tied: BTreeSet::new(),
        }))
    }

    /// What each nozzle reaches.
    fn regions(&self) -> Result<Vec<Vec<edge_geom::ExPolygon>>, Failure> {
        let region = |area: &Vec<[f64; 2]>| {
            let points = area.iter().map(|[x, y]| Point2::from_mm(*x, *y));
            Ok(edge_clip::union_ex(&[edge_geom::ExPolygon {
                contour: edge_geom::Polygon {
                    points: points.collect(),
                },
                holes: Vec::new(),
            }])?)
        };
        self.areas.iter().map(region).collect()
    }

    /// What every nozzle reaches (ExtruderAreas.cpp, `shared`).
    pub(crate) fn shared(&self) -> Result<Vec<edge_geom::ExPolygon>, Failure> {
        let mut shared: Option<Vec<edge_geom::ExPolygon>> = None;
        for area in self.regions()? {
            shared = Some(match shared {
                Some(shared) => edge_clip::intersection(&shared, &area)?,
                None => area,
            });
        }
        Ok(shared.unwrap_or_default())
    }

    /// Whether `extruder` (from 0) reaches every one of `points` with
    /// `half` mm round it. One the printer names no area for does.
    fn holds(&self, extruder: usize, mut points: impl Iterator<Item = Point2>, half: f64) -> bool {
        (self.areas.get(extruder)).is_none_or(|area| {
            points.all(|p| inside(area, [unscaled(p.x), unscaled(p.y)], ROUNDING - half))
        })
    }

    /// Whether the middle of a line of a skirt or brim through `points`
    /// stays where `extruder` (from 0) reaches (BrimSkirtReach.cpp
    /// `NozzleReach::reaches`).
    pub(crate) fn comes_to(&self, extruder: usize, points: &[Point2]) -> bool {
        self.holds(extruder, points.iter().copied(), -AROUND_SLACK)
    }

    /// How many nozzles there are to tell apart.
    pub(crate) fn nozzles(&self) -> usize {
        self.areas.len()
    }

    /// Whether every nozzle does.
    pub(crate) fn all_come_to(&self, points: &[Point2]) -> bool {
        (0..self.areas.len()).all(|extruder| self.comes_to(extruder, points))
    }

    /// What of a region 1 m round the origin `extruder` does not reach.
    pub(crate) fn beyond(&self, extruder: usize) -> Result<Vec<edge_geom::ExPolygon>, Failure> {
        let own = self.area(extruder)?;
        let far = whole([-1000.0, -1000.0, 1000.0, 1000.0]);
        Ok(edge_clip::difference(&far, &own)?)
    }

    /// `line` as far as `extruder` reaches it with its edge, `width` mm
    /// wide: what is left of it, piece by piece the way it goes
    /// (BrimSkirtReach.cpp `cut_line_to_area`). A loop is given with its
    /// first point again at its end, which is no end of a piece where the
    /// nozzle reaches it.
    pub(crate) fn cut(&self, extruder: usize, line: &[Point2], width: f64) -> Vec<Vec<Point2>> {
        let Some(area) = self.areas.get(extruder) else {
            return vec![line.to_vec()];
        };
        let mut left: Vec<Vec<Point2>> = Vec::new();
        for ends in line.windows(2) {
            let Some([from, to]) = within(area, ends, width / 2.0) else {
                continue;
            };
            match left.last_mut() {
                Some(piece) if piece.last() == Some(&from) => piece.push(to),
                _ => left.push(vec![from, to]),
            }
        }
        if left.len() > 1
            && line.first() == line.last()
            && left[0].first() == line.first()
            && left.last().and_then(|piece| piece.last()) == line.last()
            && let Some(mut last) = left.pop()
        {
            last.extend(left[0].drain(1..));
            left[0] = last;
        }
        left
    }

    /// What `extruder` reaches.
    fn area(&self, extruder: usize) -> Result<Vec<edge_geom::ExPolygon>, Failure> {
        Ok(self
            .regions()?
            .into_iter()
            .nth(extruder)
            .unwrap_or_default())
    }

    /// Whether it prints as high as `top` mm.
    fn as_high(&self, extruder: usize, top: f64) -> bool {
        (self.heights.get(extruder)).is_none_or(|limit| *limit <= 0.0 || top <= limit + 0.01)
    }

    /// Whether `extruder` (from 0) can lay `path`, its layer's top at `top`
    /// mm. A support is judged by the middle of its line, as the reference
    /// does.
    pub(crate) fn lays(&self, extruder: usize, path: &ExtrusionPath, top: f64) -> bool {
        self.as_high(extruder, top)
            && match path.role {
                Role::Support | Role::SupportInterface | Role::SupportIroning => {
                    self.comes_to(extruder, &path.points)
                }
                _ => self.holds(extruder, path.points.iter().copied(), path.flow.width / 2.0),
            }
    }

    /// The same of a loop.
    pub(crate) fn lays_loop(&self, extruder: usize, line: &ExtrusionLoop, top: f64) -> bool {
        self.as_high(extruder, top)
            && self.holds(
                extruder,
                line.polygon.points.iter().copied(),
                line.flow.width / 2.0,
            )
    }

    /// Whether every nozzle can lay all of these.
    pub(crate) fn all_lay(
        &self,
        loops: &[ExtrusionLoop],
        paths: &[&ExtrusionPath],
        top: f64,
    ) -> bool {
        (0..self.areas.len()).all(|extruder| {
            (loops.iter()).all(|line| self.lays_loop(extruder, line, top))
                && (paths.iter()).all(|path| self.lays(extruder, path, top))
        })
    }

    /// For each extruder the filaments that lay a line of `laid` where it
    /// does not reach.
    pub(crate) fn barred<'a>(&self, laid: impl Iterator<Item = Laid<'a>>) -> Vec<BTreeSet<i32>> {
        let mut barred = vec![BTreeSet::new(); self.areas.len()];
        for own in laid {
            for (extruder, set) in barred.iter_mut().enumerate() {
                let filament = own.filament as i32;
                if !set.contains(&filament)
                    && !((own.loops.iter()).all(|line| self.lays_loop(extruder, line, own.top))
                        && (own.paths.iter()).all(|path| self.lays(extruder, path, own.top)))
                {
                    set.insert(filament);
                }
            }
        }
        barred
    }

    /// Refuses a filament no nozzle can print all of (Print.cpp
    /// `extruder_reach_error`, on an automatic map).
    pub(crate) fn refuse_out_of_all(&self, barred: &[BTreeSet<i32>]) -> Result<(), Failure> {
        let Some((first, others)) = barred.split_first() else {
            return Ok(());
        };
        match (first.iter()).find(|f| others.iter().all(|set| set.contains(f))) {
            Some(filament) => Err(format!(
                "No nozzle can print everything filament {} is used for: some of it is outside \
                 what each nozzle can reach. Move the objects so that everything in this filament \
                 fits one nozzle's reach.; no G-code was written",
                filament + 1
            )
            .into()),
            None => Ok(()),
        }
    }

    /// Whether `extruder` reaches the prime tower's box.
    fn holds_tower(&self, extruder: usize, [x0, y0, x1, y1]: [f64; 4]) -> bool {
        (self.areas.get(extruder)).is_none_or(|area| {
            [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                .iter()
                .all(|corner| inside(area, *corner, TOWER_SLACK))
        })
    }

    /// Every filament prints on the prime tower: a nozzle that does not
    /// reach it takes none of `used`, where another does (Print.cpp
    /// `process`, before the tower).
    pub(crate) fn bar_for_tower(
        &self,
        tower: Option<[f64; 4]>,
        used: &[u32],
        sets: &mut [BTreeSet<i32>],
    ) {
        let Some(tower) = tower else {
            return;
        };
        let reaches: Vec<bool> = (0..sets.len())
            .map(|extruder| self.holds_tower(extruder, tower))
            .collect();
        if !reaches.contains(&true) {
            return;
        }
        for (set, reached) in sets.iter_mut().zip(reaches) {
            if !reached {
                set.extend(used.iter().map(|filament| *filament as i32));
            }
        }
    }

    /// Refuses a grouping that puts a filament on a nozzle its lines keep it
    /// off, as where the tower and a part leave it none, or on one that does
    /// not reach the tower. `map` is each filament's extruder from 1.
    pub(crate) fn check_grouped(
        &self,
        map: &[i32],
        used: &[u32],
        barred: &[BTreeSet<i32>],
        tower: Option<[f64; 4]>,
    ) -> Result<(), Failure> {
        let on = |filament: u32| -> Option<usize> {
            usize::try_from(map.get(filament as usize)? - 1).ok()
        };
        for extruder in 0..self.areas.len() {
            let own: Vec<u32> = (used.iter().copied())
                .filter(|filament| on(*filament) == Some(extruder))
                .collect();
            if !own.is_empty()
                && let Some(tower) = tower
            {
                self.check_tower(extruder, &own, tower)?;
            }
            if let Some(filament) = (own.iter())
                .find(|f| (barred.get(extruder)).is_some_and(|set| set.contains(&(**f as i32))))
            {
                return Err(self.out_of_reach(
                    *filament as usize,
                    extruder,
                    "some of what it prints",
                ));
            }
        }
        Ok(())
    }

    /// Refuses the prime tower's box where `extruder`, with `filaments` on
    /// it, does not reach (Print.cpp `prime_tower_reach_error`).
    pub(crate) fn check_tower(
        &self,
        extruder: usize,
        filaments: &[u32],
        tower: [f64; 4],
    ) -> Result<(), Failure> {
        let filaments: Vec<String> = filaments.iter().map(|f| (f + 1).to_string()).collect();
        match self.tower_refusal(extruder, tower) {
            Some(refusal) => Err(format!(
                "{}; no G-code was written",
                refusal.replace("%1%", &filaments.join(", "))
            )
            .into()),
            None => Ok(()),
        }
    }

    /// What is said of it, `%1%` for the filaments; none where `extruder`
    /// reaches it.
    pub(crate) fn tower_refusal(&self, extruder: usize, tower: [f64; 4]) -> Option<String> {
        if self.holds_tower(extruder, tower) {
            return None;
        }
        let [x0, y0, x1, y1] = self.bounds(extruder);
        Some(format!(
            "The prime tower is outside what the {} nozzle can reach (X:{x0:.0}-{x1:.0}, \
             Y:{y0:.0}-{y1:.0}), and filament %1% (assigned to that nozzle) prints on the tower. \
             Move the prime tower toward the middle of the plate, or change the filament \
             grouping.",
            self.name(extruder),
        ))
    }

    /// Refuses a part in a filament whose nozzle cannot reach it, with the
    /// reference's words (Print.cpp `extruder_reach_error`), where the map is
    /// the print's: one set by hand, and the plate's own for objects printed
    /// one after another, with what the pin rules move on it (review change
    /// R1, `crate::rack::pin_bars`). An automatic grouping keeps such
    /// filaments off the nozzle itself. `map` is each filament's extruder
    /// from 1.
    pub(crate) fn on_map(
        &self,
        map: &[i32],
        bodies: &[(u32, Vec<[f64; 2]>, f64, usize)],
    ) -> Result<(), Failure> {
        for (filament, points, top, object) in bodies {
            let Some(extruder) = (map.get(*filament as usize))
                .and_then(|e| usize::try_from(e - 1).ok())
                .filter(|e| *e < self.areas.len())
            else {
                continue;
            };
            let area = &self.areas[extruder];
            if !self.as_high(extruder, *top) || !points.iter().all(|p| inside(area, *p, 1e-6)) {
                let what = format!("object {}", object + 1);
                return Err(self.out_of_reach(*filament as usize, extruder, &what));
            }
        }
        Ok(())
    }

    /// The last look before the G-code is written: whether each entry of the
    /// plan is laid by a nozzle whose middle reaches all of it. `nozzle`
    /// tells each filament's extruder.
    pub(crate) fn check_plan(
        &self,
        plan: &[edge_gcode::Layer<'_>],
        nozzle: &dyn Fn(usize) -> usize,
    ) -> Result<(), Failure> {
        for layer in plan {
            let extruder = nozzle(layer.filament);
            let on = |points: &[Point2]| self.holds(extruder, points.iter().copied(), 0.0);
            // Skirt, brim and supports.
            let around = |points: &[Point2]| self.comes_to(extruder, points);
            let what = if !self.as_high(extruder, layer.z) {
                "what it prints on the highest layers"
            } else if !(layer.loops.iter()).all(|line| on(&line.polygon.points))
                || !layer.paths.iter().all(|path| on(&path.points))
            {
                "some of what it prints"
            } else if !layer.support.iter().all(|path| around(&path.points)) {
                "a support it prints"
            } else if !(layer.around.iter()).all(|line| around(&line.polygon.points)) {
                "the skirt or brim it prints (which can be turned off)"
            } else if !(layer.tower.iter()).all(|path| on(&path.points)) {
                "the prime tower"
            } else {
                continue;
            };
            return Err(self.out_of_reach(layer.filament, extruder, what));
        }
        Ok(())
    }

    /// `bed` as far as `extruder` reaches: what lifts, arcs and ways round
    /// are held to.
    pub(crate) fn bed_of(&self, extruder: usize, bed: [f64; 4]) -> [f64; 4] {
        if extruder >= self.areas.len() {
            return bed;
        }
        let own = self.bounds(extruder);
        [
            bed[0].max(own[0]),
            bed[1].max(own[1]),
            bed[2].min(own[2]),
            bed[3].min(own[3]),
        ]
    }

    fn name(&self, extruder: usize) -> String {
        match (self.areas.len(), extruder) {
            (2, 0) => "left".to_owned(),
            (2, _) => "right".to_owned(),
            _ => format!("nozzle {}", extruder + 1),
        }
    }

    fn bounds(&self, extruder: usize) -> [f64; 4] {
        (self.areas[extruder].iter()).fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[a, b, c, d], [x, y]| [a.min(*x), b.min(*y), c.max(*x), d.max(*y)],
        )
    }

    fn out_of_reach(&self, filament: usize, extruder: usize, what: &str) -> Failure {
        let name = self.name(extruder);
        let [x0, y0, x1, y1] = self.bounds(extruder);
        if self.areas.len() != 2 {
            return OutOfReach(format!(
                "Filament {} is printed with {name}, but {what} is outside what that nozzle can \
                 reach (X:{x0:.0}-{x1:.0}, Y:{y0:.0}-{y1:.0}, Z:0-{:.0}). Move the object into \
                 the area it reaches, or print it in a filament of another nozzle.; no G-code \
                 was written",
                filament + 1,
                self.heights[extruder],
            ))
            .into();
        }
        let or = match self.tied.contains(&filament) {
            true => "remove the filament's rack nozzle size",
            false => "assign the filament to the other nozzle",
        };
        OutOfReach(format!(
            "Filament {} is assigned to the {name} nozzle, but {what} is outside what that nozzle \
             can reach (X:{x0:.0}-{x1:.0}, Y:{y0:.0}-{y1:.0}, Z:0-{:.0}). Move the object into the \
             area the {name} nozzle reaches, or {or}.; no G-code was written",
            filament + 1,
            self.heights[extruder],
        ))
        .into()
    }
}

/// The refusal of something a nozzle that is to print it does not reach.
#[derive(Debug)]
pub(crate) struct OutOfReach(String);

impl std::fmt::Display for OutOfReach {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for OutOfReach {}

/// The part of a step from one of `ends` to the other that lies `in_by` mm
/// or more inside the convex polygon `area`, if there is one.
fn within(area: &[[f64; 2]], ends: &[Point2], in_by: f64) -> Option<[Point2; 2]> {
    let [from, to] = [ends[0], ends[1]].map(|p| [unscaled(p.x), unscaled(p.y)]);
    // How far along the step it comes in, and where it goes out.
    let (mut begins, mut stops) = (0.0f64, 1.0f64);
    let middle = (area.iter()).fold([0.0; 2], |[x, y], p| [x + p[0], y + p[1]]);
    let middle = middle.map(|sum| sum / area.len() as f64);
    for (a, b) in area.iter().zip(area.iter().cycle().skip(1)) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = dx.hypot(dy);
        if length == 0.0 {
            continue;
        }
        let depth = |p: [f64; 2]| (dx * (p[1] - a[1]) - dy * (p[0] - a[0])) / length;
        let turning = depth(middle).signum();
        let (near, far) = (depth(from) * turning - in_by, depth(to) * turning - in_by);
        if near < 0.0 && far < 0.0 {
            return None;
        }
        if near < 0.0 {
            begins = begins.max(near / (near - far));
        } else if far < 0.0 {
            stops = stops.min(near / (near - far));
        }
    }
    let at = |along: f64| {
        let along = |a: f64, b: f64| a + (b - a) * along;
        Point2::from_mm(along(from[0], to[0]), along(from[1], to[1]))
    };
    let part = [
        if begins > 0.0 { at(begins) } else { ends[0] },
        if stops < 1.0 { at(stops) } else { ends[1] },
    ];
    (begins < stops && part[0] != part[1]).then_some(part)
}

/// Whether `p` lies in the convex polygon `area` (either winding) or
/// within `tolerance` of it. A polygon that is not convex holds nothing.
fn inside(area: &[[f64; 2]], p: [f64; 2], tolerance: f64) -> bool {
    let n = area.len();
    let twice_area: f64 = (0..n)
        .map(|i| {
            let (a, b) = (area[i], area[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if n < 3 || twice_area == 0.0 {
        return false;
    }
    let turning = twice_area.signum();
    for i in 0..n {
        let (a, b, c) = (area[i], area[(i + 1) % n], area[(i + 2) % n]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        // Every corner turns the way the whole does.
        let turn = dx * (c[1] - b[1]) - dy * (c[0] - b[0]);
        if turn * turning < 0.0 {
            return false;
        }
        let length = dx.hypot(dy);
        if length == 0.0 {
            continue;
        }
        // How far p lies on the inner side of the edge.
        let depth = (dx * (p[1] - a[1]) - dy * (p[0] - a[0])) / length * turning;
        if depth < -tolerance {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_extrusion::{Flow, Role};

    fn printer(areas: &str, heights: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"nozzle_diameter": ["0.4", "0.4"],
                "printable_area": ["0x0", "350x0", "350x320", "0x320"], "printable_height": "325",
                "extruder_printable_area": {areas}, "extruder_printable_height": {heights}}}"#
        ))
        .unwrap()
    }

    fn h2d() -> Reach {
        let areas = r#"["0x0,325x0,325x320,0x320", "25x0,350x0,350x320,25x320"]"#;
        Reach::of(&printer(areas, r#"["320", "325"]"#))
            .unwrap()
            .unwrap()
    }

    fn path(from: [f64; 2], to: [f64; 2]) -> ExtrusionPath {
        let mut path = ExtrusionPath {
            points: Vec::new(),
            role: Role::SparseInfill,
            flow: Flow::new(0.4, 0.2, 0.4).unwrap(),
            in_turn: false,
            part: 0,
        };
        path.points = [from, to].map(|[x, y]| Point2::from_mm(x, y)).to_vec();
        path
    }

    fn sets(left: &[i32], right: &[i32]) -> Vec<BTreeSet<i32>> {
        [left, right]
            .map(|own| own.iter().copied().collect())
            .to_vec()
    }

    /// Which filaments each nozzle is barred from by one line of each.
    fn barred(lines: &[(usize, f64, ExtrusionPath)]) -> Vec<BTreeSet<i32>> {
        h2d().barred(lines.iter().map(|(filament, top, path)| Laid {
            filament: *filament,
            top: *top,
            loops: &[],
            paths: std::slice::from_ref(path),
        }))
    }

    #[test]
    fn points_inside_a_rectangle_either_way_round() {
        let square = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        let back: Vec<[f64; 2]> = square.iter().rev().copied().collect();
        for area in [&square[..], &back[..]] {
            assert!(inside(area, [5.0, 5.0], 0.0));
            assert!(inside(area, [10.0, 5.0], 0.0));
            assert!(!inside(area, [10.2, 5.0], 0.0));
            assert!(inside(area, [10.2, 5.0], 0.5));
            // Half a line's width from the border it is still inside.
            assert!(inside(area, [9.79, 5.0], -0.2));
            assert!(!inside(area, [9.9, 5.0], -0.2));
        }
    }

    #[test]
    fn a_printer_whose_nozzles_reach_the_same_bars_nothing() {
        let same = r#"["0x0,350x0,350x320,0x320", "0x0,350x0,350x320,0x320"]"#;
        assert!(
            Reach::of(&printer(same, r#"["325", "325"]"#))
                .unwrap()
                .is_none()
        );
        assert!(Reach::of(&printer("[]", "[]")).unwrap().is_none());
        // Of other heights alone they do not (the X2D's 261 and 256 mm).
        assert!(
            Reach::of(&printer(same, r#"["320", "325"]"#))
                .unwrap()
                .is_some()
        );
        // Two rectangles in one entry.
        let merged = r#"["0x0,325x0,325x320,0x320,25x0,350x0,350x320,25x320"]"#;
        let merged = Reach::of(&printer(merged, r#"["320", "325"]"#))
            .unwrap()
            .unwrap();
        assert_eq!(merged.areas, h2d().areas);
    }

    /// The Sovol M1D: seven tools, the right head's six from 60 mm on.
    #[test]
    fn a_printer_with_a_head_for_each_filament_has_them_checked() {
        let of = |rest: &str| {
            Reach::of_heads(
                &Settings::from_json(&format!(
                    r#"{{"nozzle_diameter": ["0.4", "0.4", "0.4"], "printable_height": "350",
                        "printable_area": ["0x0", "360x0", "360x300", "0x300"],
                        "extruder_printable_area": ["0x0,300x0,300x300,0x300",
                            "60x0,360x0,360x300,60x300", "60x0,360x0,360x300,60x300"]{rest}}}"#
                ))
                .unwrap(),
            )
            .unwrap()
        };
        let reach = of("").unwrap();
        let bed = [0.0, 0.0, 360.0, 300.0];
        assert_eq!(reach.bed_of(0, bed), [0.0, 0.0, 300.0, 300.0]);
        assert_eq!(reach.bed_of(2, bed), [60.0, 0.0, 360.0, 300.0]);
        // Where the second head lays a copy, the first has what that leaves
        // it, whatever the heads reach.
        let copy = |mode: &str| {
            of(&format!(
                r#", "print_mode_support": "1", "print_mode": "{mode}", "print_mode_tool": "1",
                    "print_mode_copy_exclude_area": ["178x0", "360x0", "360x300", "178x300"],
                    "print_mode_mirror_exclude_area": ["0x0"]"#
            ))
            .unwrap()
        };
        assert_eq!(copy("copy").nozzles(), 1);
        assert_eq!(copy("copy").bed_of(0, bed), [0.0, 0.0, 178.0, 300.0]);
        // As before in Single, or where the printer names no part.
        for mode in ["single", "mirror"] {
            assert_eq!(copy(mode).bed_of(0, bed), [0.0, 0.0, 300.0, 300.0]);
        }
        // One nozzle for all filaments goes by none of them; nor do Bambu's
        // two, which have their own checks.
        assert!(of(r#", "single_extruder_multi_material": "1""#).is_none());
        let areas = r#"["0x0,325x0,325x320,0x320", "25x0,350x0,350x320,25x320"]"#;
        let two = printer(areas, r#"["320", "325"]"#);
        assert!(Reach::of_heads(&two).unwrap().is_none());
    }

    #[test]
    fn lines_keep_a_filament_off_the_nozzle_that_does_not_reach_them() {
        let across = |x: f64, to: f64| path([x, 100.0], [to, 100.0]);
        // The left nozzle goes to 325 mm, the right one starts at 25; a
        // line is 0.2 mm wider than its middle on either side.
        let found = barred(&[
            (0, 1.0, across(25.2, 324.8)),
            (1, 1.0, across(25.1, 100.0)),
            (2, 1.0, across(200.0, 324.9)),
            (3, 320.0, across(100.0, 200.0)),
            (4, 320.2, across(100.0, 200.0)),
        ]);
        assert_eq!(found, sets(&[2, 4], &[1]));
    }

    #[test]
    fn a_filament_on_both_sides_is_refused() {
        let reach = h2d();
        assert!(reach.refuse_out_of_all(&sets(&[1], &[0])).is_ok());
        let said = reach.refuse_out_of_all(&sets(&[0, 1], &[1])).unwrap_err();
        assert!(
            said.to_string()
                .starts_with("No nozzle can print everything filament 2 is")
        );
    }

    #[test]
    fn the_tower_keeps_every_filament_off_a_nozzle_that_does_not_reach_it() {
        let reach = h2d();
        let tower = |x: f64| Some([x, 100.0, x + 30.0, 130.0]);
        let barred = |x: f64| {
            let mut own = sets(&[], &[]);
            reach.bar_for_tower(tower(x), &[0, 2], &mut own);
            own
        };
        assert_eq!(barred(150.0), sets(&[], &[]));
        assert_eq!(barred(300.0), sets(&[0, 2], &[]));
        assert_eq!(barred(5.0), sets(&[], &[0, 2]));
        // Half a millimetre over, as it is an estimate.
        assert_eq!(barred(295.5), sets(&[], &[]));
        // Filament 1 has to go left and the tower right.
        let said = reach.check_grouped(&[1, 2], &[0, 1], &sets(&[], &[0]), tower(300.0));
        assert!(
            said.unwrap_err()
                .to_string()
                .contains("filament 1 (assigned to that nozzle)")
        );
        let said = reach.check_grouped(&[2, 2], &[0, 1], &sets(&[], &[0]), tower(300.0));
        assert!(
            said.unwrap_err()
                .to_string()
                .contains("Filament 1 is assigned to the right")
        );
        assert!(
            reach
                .check_grouped(&[1, 2], &[0, 1], &sets(&[], &[0]), None)
                .is_ok()
        );
    }

    /// Filaments 1 and 2 (0 and 1) each with a brim only the left nozzle
    /// reaches.
    #[test]
    fn a_brim_keeps_its_filaments_off_the_nozzle_that_does_not_reach_it() {
        let demand = |reached: [bool; 2], own: &[i32], may_lay: &[i32]| Demand {
            reached_by: reached.to_vec(),
            own: own.iter().copied().collect(),
            may_lay: may_lay.iter().copied().collect(),
        };
        let left = demand([true, false], &[0], &[0, 1]);
        assert!(left.met(&[1, 2]));
        assert!(left.met(&[2, 1]));
        assert!(!left.met(&[2, 2]));
        // One no nozzle is told for is not known to be out of reach.
        assert!(left.met(&[2]));
        let free = sets(&[], &[]);
        assert_eq!(
            kept_off_for(std::slice::from_ref(&left), &free),
            Some(sets(&[], &[0]))
        );
        // Not where the filament cannot be on the left one, nor for brims at
        // both ends of the plate.
        assert_eq!(
            kept_off_for(std::slice::from_ref(&left), &sets(&[0], &[])),
            Some(sets(&[0], &[]))
        );
        let right = demand([false, true], &[0, 1], &[0, 1]);
        assert_eq!(kept_off_for(&[left, right], &free), Some(sets(&[1], &[])));
        let neither = demand([false, false], &[0], &[0]);
        assert_eq!(kept_off_for(&[neither], &free), Some(free));
    }

    /// The left nozzle reaches to X = 325 mm: a line's middle may lie 0.1
    /// mm beyond, and one that is cut ends half its width before.
    #[test]
    fn a_skirt_is_cut_where_its_nozzle_stops() {
        let reach = h2d();
        let points = |of: &[[f64; 2]]| -> Vec<Point2> {
            of.iter().map(|[x, y]| Point2::from_mm(*x, *y)).collect()
        };
        assert!(reach.comes_to(0, &points(&[[325.09, 10.0], [100.0, 10.0]])));
        assert!(!reach.comes_to(0, &points(&[[325.2, 10.0], [100.0, 10.0]])));
        // A loop round the edge: one piece, through its first point.
        let round = points(&[
            [300.0, 50.0],
            [340.0, 50.0],
            [340.0, 100.0],
            [300.0, 100.0],
            [300.0, 50.0],
        ]);
        assert_eq!(
            reach.cut(0, &round, 0.5),
            [points(&[
                [324.75, 100.0],
                [300.0, 100.0],
                [300.0, 50.0],
                [324.75, 50.0]
            ])]
        );
        // The right one reaches all of it.
        assert_eq!(reach.cut(1, &round, 0.5), std::slice::from_ref(&round));
        // In and out again: two pieces.
        let twice = points(&[[330.0, 50.0], [300.0, 60.0], [330.0, 70.0], [300.0, 80.0]]);
        assert_eq!(reach.cut(0, &twice, 0.0).len(), 2);
        assert!(
            reach
                .cut(0, &points(&[[330.0, 0.0], [340.0, 9.0]]), 0.5)
                .is_empty()
        );
    }

    #[test]
    fn what_all_nozzles_reach_is_a_bed_of_its_own() {
        let bed = |areas: &[&str], width: u32| {
            let mut own = Settings::default();
            let mut many = |key: &str, values: Vec<String>| {
                own.insert(key, edge_config::Value::Many(values));
            };
            many("nozzle_diameter", vec!["0.4".into(); areas.len()]);
            many(
                "printable_area",
                [
                    "0x0",
                    &format!("{width}x0"),
                    &format!("{width}x320"),
                    "0x320",
                ]
                .map(str::to_owned)
                .to_vec(),
            );
            many(
                "extruder_printable_area",
                areas.iter().map(|area| (*area).to_owned()).collect(),
            );
            let common = common(&own, [0.0, 0.0, f64::from(width), 320.0]).unwrap();
            assert_eq!(has_reach_zones(&own), common != Common::Whole);
            common
        };
        let (left, right) = ("0x0,325x0,325x320,0x320", "25x0,350x0,350x320,25x320");
        // The H2D, and one whose nozzles reach the same.
        assert_eq!(
            bed(&[left, right], 350),
            Common::Within([25.0, 0.0, 325.0, 320.0])
        );
        assert_eq!(bed(&[left, left], 325), Common::Whole);
        // The H2C's right one leaves a corner alone.
        let Common::Round(rest) = bed(&[left, "25x0,350x0,350x320,0x320"], 345) else {
            panic!("a slanted side is no rectangle");
        };
        let areas: Vec<f64> = rest
            .iter()
            .map(|part| part.signed_area_mm2().abs())
            .collect();
        assert_eq!(rest.len(), 2, "{rest:?}");
        assert!((areas.iter().sum::<f64>() - (25.0 * 320.0 / 2.0 + 20.0 * 320.0)).abs() < 0.1);
    }

    #[test]
    fn the_bed_of_a_nozzle_is_what_it_reaches() {
        let bed = [0.0, 0.0, 350.0, 320.0];
        assert_eq!(h2d().bed_of(0, bed), [0.0, 0.0, 325.0, 320.0]);
        assert_eq!(h2d().bed_of(1, bed), [25.0, 0.0, 350.0, 320.0]);
    }
}
