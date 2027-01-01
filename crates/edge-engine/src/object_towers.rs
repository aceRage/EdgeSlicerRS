//! A prime tower for each copy that changes filament, printed object by
//! object (`prime_tower_per_object`): which copies get one, and where it
//! stands beside its copy, decided from the model alone before anything is
//! sliced (Print.cpp `object_towers_requested`,
//! `object_towers_unsupported_reason`, `plan_object_towers`).
//!
//! The copies are taken in the project's order, at most
//! [`MOST`] of those in more than one filament. A tower stands where the
//! person dragged it (`prime_tower_offset_x`, `_y`, from the middle of the
//! copy to the tower's front left corner) if that is clear, and else on the
//! side of its copy that is farthest from the others; a copy that has no
//! room for one is printed without. The copy and its tower are then cleared
//! by the head as one ([`crate::sequential::order`]).

use edge_config::Settings;
use edge_gcode::TowerVisit;
use edge_geom::{Coord, ExPolygon, Point2, Polygon, scaled, unscaled};
use edge_tower::{Block, Change, Ground, Tower, TowerLayer, TowerSettings};

use crate::Failure;
use crate::pipeline::Entry;
use crate::sequential::{Copy, grown, unit};

/// At most this many towers a plate (Print.hpp `max_object_towers`).
pub(crate) const MOST: usize = 4;

/// Whether a plate of several copies printed object by object, in
/// `filaments` filaments, asks for a tower to each (Print.cpp
/// `object_towers_requested`, PrintConfig.cpp `keeps_object_prime_towers`).
/// Smooth timelapse, which has a tower of its own, is refused before
/// ([`crate::sequential::validate`]).
pub(crate) fn requested(settings: &Settings, filaments: usize) -> Result<bool, Failure> {
    Ok(settings.flag("prime_tower_per_object")? == Some(true)
        && settings.flag("enable_prime_tower")? == Some(true)
        && crate::sequential::by_object(settings)
        && settings.text("timelapse_type") != Some("1")
        && settings.flag("spiral_mode")? != Some(true)
        && settings
            .texts("filament_diameter")
            .map_or(0, <[String]>::len)
            > 1
        && filaments > 1)
}

/// What the towers are sized by, on a plate that prints in `used` filaments,
/// from 1.
pub(crate) fn settings_for(
    settings: &Settings,
    plate: usize,
    used: &[usize],
) -> Result<TowerSettings, Failure> {
    let view = crate::nozzle_process::tower_view(settings, used)?;
    let place = match crate::pipeline::groups_onto_nozzles(settings) {
        true => settings,
        false => view.as_ref().unwrap_or(settings),
    };
    let mut tower = TowerSettings::from_settings(place, plate)?;
    tower.several();
    // What it does without is said once they are laid.
    settle(&mut tower, &mut Vec::new());
    Ok(tower)
}

/// What a mixed colour laid in thinner layers has its objects told.
pub(crate) const SUBLAYERS: &str = "Prime tower per object does not work with mixed colour \
     sublayers. The objects print without prime towers.";

/// Why such a plate gets none, in the reference's words, where something it
/// is set to does not go together with them (Print.cpp
/// `object_towers_unsupported_reason`); mixed colours' own layers are known
/// only once sliced ([`SUBLAYERS`]).
pub(crate) fn hindered(settings: &Settings) -> Result<Option<&'static str>, Failure> {
    let on = |key: &str| -> Result<bool, Failure> { Ok(settings.flag(key)? == Some(true)) };
    if on("dithering_local_z_mode")? {
        return Ok(Some(
            "Prime tower per object does not work with Local-Z dithering. The objects print \
             without prime towers.",
        ));
    }
    let nozzles = settings.floats("nozzle_diameter")?.unwrap_or_default();
    if on("handle_hotend_as_extruder")? && nozzles.iter().any(|size| *size != nozzles[0]) {
        return Ok(Some(
            "Prime tower per object does not work with mixed nozzle diameters on this printer. \
             The objects print without prime towers.",
        ));
    }
    if settings.flag("use_relative_e_distances")? == Some(false) {
        return Ok(Some(
            "Prime tower per object needs relative extruder addressing. The objects print \
             without prime towers.",
        ));
    }
    if on("ooze_prevention")? && on("single_extruder_multi_material")? {
        return Ok(Some(
            "Prime tower per object does not work with ooze prevention on a single-extruder \
             multi-material printer. The objects print without prime towers.",
        ));
    }
    Ok(None)
}

/// How far, in mm, an object's supports and raft reach past its outline on
/// the bed, from its settings (`text`) alone: what a tower beside it keeps
/// clear of before anything is sliced (WipeTower.cpp
/// `object_support_reach`, aceRage/EdgeSlicer#1765).
pub(crate) fn support_reach<'a>(text: &dyn Fn(&str) -> Option<&'a str>) -> f64 {
    // What normal supports keep round an overhang and the grid they are laid
    // on; tree branches lean out about as far.
    const MARGIN: f64 = 2.0;
    let number = |key: &str| {
        text(key)
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let supports = matches!(text("enable_support"), Some("1" | "true"))
        || number("enforce_support_layers") > 0.0;
    let raft = number("raft_layers") > 0.0;
    if !supports && !raft {
        return 0.0;
    }
    let tree = text("support_type").is_some_and(|kind| kind.starts_with("tree"));
    let round = match supports {
        true if tree => MARGIN,
        true => number("support_expansion").max(0.0) + MARGIN,
        false => 0.0,
    };
    let under = match raft {
        true => number("raft_expansion").max(0.0),
        false => 0.0,
    };
    number("raft_first_layer_expansion").max(0.0) + round.max(under)
}

/// What a copy's tower depends on besides where the copy stands.
#[derive(Clone, Debug, Default)]
pub(crate) struct Wish {
    /// Whether its object has one (`object_prime_tower`).
    pub wanted: bool,
    /// The filaments it prints in, from 0, by the model.
    pub filaments: Vec<usize>,
    pub layer_height: f64,
    /// How wide its brim is, in mm; 0 without one.
    pub brim: f64,
    /// How far its supports and raft are thought to reach ([`support_reach`]).
    pub reach: f64,
    /// `prime_tower_offset_x`, `prime_tower_offset_y`; 0 and 0 leave the
    /// place to the planner.
    pub offset: [f64; 2],
    /// The hull of the copy and its supports, for a tower that would stand
    /// in them ([`Plan::in_supports`]).
    pub propped: Option<Polygon>,
}

impl Wish {
    /// What the copy has round it on the bed, in mm: its brim, or its
    /// supports or raft where they reach farther.
    fn foot(&self) -> f64 {
        match self.propped {
            Some(_) => self.brim,
            None => self.brim.max(self.reach),
        }
    }
}

/// Where a copy's tower goes.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    /// The copy, by its place among those given.
    pub copy: usize,
    /// The tower's front left corner, in mm; none where it has no room.
    pub at: Option<[f64; 2]>,
    /// The ground it is thought to take there, brim included.
    pub outline: Polygon,
    /// Where it was dragged to, when it can't stand there.
    pub asked: Option<[f64; 2]>,
    pub size: edge_tower::Size,
    pub height: f64,
    /// How far past it a skirt reaches that goes round it, in mm.
    pub skirt: f64,
    /// The middle of its copy's box, which it is dragged from.
    pub middle: [f64; 2],
}

/// The plate's towers, in the project's order of the copies.
#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub towers: Vec<Placed>,
    /// What stands on the bed, for a tower laid larger than it was thought
    /// to be: the copies as they were placed, how far they are grown to
    /// tell whether they clear one another, and the ground there is.
    hulls: Vec<Polygon>,
    distance: f64,
    bed: Bed,
    /// What each copy's own tower keeps off: its hull, with its supports
    /// where they are counted ([`Wish::propped`]).
    kept_off: Vec<Polygon>,
    /// The copies printed without the tower asked for, or whose tower is not
    /// where it was dragged: which copy, and why.
    pub warnings: Vec<(usize, Trouble)>,
}

/// Why a copy has no tower of its own, or not where it was dragged to.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// The plate has [`MOST`] already.
    TooMany,
    /// It cannot stand where it was dragged to, and stands elsewhere.
    MovedAside,
    NoRoom,
    /// There is room only where the skirt round it would leave the plate.
    SkirtOff,
    /// There is room only where it leaves no order to print the copies in.
    NoOrder,
    /// It came out larger than planned, and meets something.
    Larger,
    /// It could not be laid.
    NotLaid(String),
}

impl Trouble {
    /// In the reference's words (Print.cpp `plan_object_towers`,
    /// `_make_object_wipe_towers`).
    pub(crate) fn said_in(&self, name: &str, tr: &dyn Fn(&str) -> String) -> String {
        let most = MOST.to_string();
        let (text, more) = match self {
            Self::TooMany => (
                "%1% prints without a prime tower: at most %2% prime towers are made per plate.",
                most.as_str(),
            ),
            Self::MovedAside => (
                "The prime tower of %1% is not clear where it was moved to (off the bed, too \
                 close to an object, or outside what every nozzle reaches), so it is placed \
                 automatically.",
                "",
            ),
            Self::NoRoom => (
                "%1% prints without a prime tower: there is no room for one beside it.",
                "",
            ),
            Self::SkirtOff => (
                "%1% prints without a prime tower: the skirt around the tower would leave the \
                 plate. Move the object away from the edge, or turn off the skirt.",
                "",
            ),
            Self::NoOrder => (
                "%1% prints without a prime tower: there is no room for one beside it that \
                 keeps a print order (the object is taller than the X rod clearance, and a \
                 tower in front of or behind it would reach the other objects). Move the \
                 objects apart in Y, or drag its tower beside it.",
                "",
            ),
            Self::Larger => (
                "%1% prints without a prime tower: the tower came out larger than planned and \
                 would be too close to other objects.",
                "",
            ),
            Self::NotLaid(why) => ("%1% prints without a prime tower: %2%", why.as_str()),
        };
        crate::warnings::fill(&tr(text), &[name, more])
    }
}

impl Plan {
    /// Each of `count` copies' tower's outline, where it has one.
    pub(crate) fn outlines(&self, count: usize) -> Vec<Option<Polygon>> {
        let mut outlines = vec![None; count];
        for tower in self.towers.iter().filter(|tower| tower.at.is_some()) {
            outlines[tower.copy] = Some(tower.outline.clone());
        }
        outlines
    }

    /// The hull of copy and supports for each of `wishes` whose tower would
    /// stand in what holds its own copy up: `supports` are each copy's lines.
    /// Whether any does. The reference plans before there are supports and
    /// prints that copy without a tower (Print.cpp `support_in_object_tower`).
    pub(crate) fn in_supports(
        &self,
        supports: &[Vec<Vec<Point2>>],
        wishes: &mut [Wish],
    ) -> Result<bool, Failure> {
        let mut any = false;
        for tower in self.towers.iter().filter(|tower| tower.at.is_some()) {
            let lines = &supports[tower.copy];
            let near = edge_clip::offset(
                &[ExPolygon {
                    contour: tower.outline.clone(),
                    holes: Vec::new(),
                }],
                scaled(0.4),
                edge_clip::Join::Miter { limit: 3.0 },
            )?;
            if !edge_clip::clip_lines(lines, &near)?.is_empty() {
                let hull = self.hulls[tower.copy].points.iter();
                let all = hull.chain(lines.iter().flatten()).copied();
                wishes[tower.copy].propped = Some(edge_geom::convex_hull(all));
                any = true;
            }
        }
        Ok(any)
    }

    /// Whether the tower placed as `placed` may stand there as it came out,
    /// on the ground `laid`: where it is no larger than was thought, or on
    /// the bed and, as one with its copy, clear of every other copy and
    /// tower (Print.cpp `make_object_wipe_towers`).
    pub(crate) fn takes(&self, placed: &Placed, laid: &Polygon) -> Result<bool, Failure> {
        let ground = [ExPolygon {
            contour: laid.clone(),
            holes: Vec::new(),
        }];
        let thought = edge_clip::offset(
            &[ExPolygon {
                contour: placed.outline.clone(),
                holes: Vec::new(),
            }],
            scaled(0.5),
            edge_clip::Join::Miter { limit: 3.0 },
        )?;
        if edge_clip::difference(&ground, &thought)?.is_empty() {
            return Ok(true);
        }
        let own = [ExPolygon {
            contour: self.kept_off[placed.copy].clone(),
            holes: Vec::new(),
        }];
        if !self.bed.takes(laid, false)?
            || !self.bed.holds(&grown(laid.clone(), placed.skirt)?)?
            || meet(&ground, &own)?
        {
            return Ok(false);
        }
        let towers = self.outlines(self.hulls.len());
        let own = unit(self.hulls[placed.copy].clone(), Some(laid));
        let own = grown(own, self.distance)?;
        for (at, tower) in towers.iter().enumerate() {
            if at == placed.copy {
                continue;
            }
            let other = grown(unit(self.hulls[at].clone(), tower.as_ref()), self.distance)?;
            if meet(&own, &other)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// A box across the bed: its least and its greatest corner.
#[derive(Clone, Copy)]
struct Box2 {
    min: Point2,
    max: Point2,
}

impl Box2 {
    fn of(outline: &Polygon) -> Self {
        let start = Self {
            min: Point2 {
                x: Coord::MAX,
                y: Coord::MAX,
            },
            max: Point2 {
                x: Coord::MIN,
                y: Coord::MIN,
            },
        };
        outline.points.iter().fold(start, |b, p| Self {
            min: Point2 {
                x: b.min.x.min(p.x),
                y: b.min.y.min(p.y),
            },
            max: Point2 {
                x: b.max.x.max(p.x),
                y: b.max.y.max(p.y),
            },
        })
    }

    fn middle(&self) -> Point2 {
        Point2 {
            x: (self.min.x + self.max.x) / 2,
            y: (self.min.y + self.max.y) / 2,
        }
    }

    /// How far apart two are, in scaled units; 0 where they meet.
    fn apart(&self, other: &Self) -> f64 {
        let gap = |a: (Coord, Coord), b: (Coord, Coord)| (a.0 - b.1).max(b.0 - a.1).max(0) as f64;
        gap((self.min.x, self.max.x), (other.min.x, other.max.x))
            .hypot(gap((self.min.y, self.max.y), (other.min.y, other.max.y)))
    }
}

/// The places from `low` to `high` a tower is tried at along a side: the
/// middle, then outwards from it by 5 mm.
fn along(low: Coord, high: Coord) -> Vec<Coord> {
    let middle = (low + high) / 2;
    let mut places = vec![middle];
    let mut step = scaled(5.0);
    while middle - step >= low || middle + step <= high {
        if middle + step <= high {
            places.push(middle + step);
        }
        if middle - step >= low {
            places.push(middle - step);
        }
        step += scaled(5.0);
    }
    places
}

/// The ground towers may stand on.
#[derive(Clone, Debug, Default)]
struct Bed {
    /// The bed, and what of it is excluded.
    bed: Vec<ExPolygon>,
    excluded: Vec<ExPolygon>,
    /// What every nozzle reaches, on a printer of two that do not reach the
    /// same, 0.1 mm more all round.
    shared: Option<Vec<ExPolygon>>,
}

impl Bed {
    /// Whether all of `ground` is on the bed.
    fn holds(&self, ground: &[ExPolygon]) -> Result<bool, Failure> {
        Ok(edge_clip::difference(ground, &self.bed)?.is_empty())
    }

    fn of(settings: &Settings) -> Result<Self, Failure> {
        let corners = |texts: &[String]| -> Vec<Point2> {
            (texts.iter())
                .filter_map(|text| {
                    let (x, y) = text.trim().split_once('x')?;
                    Some(Point2::from_mm(
                        x.trim().parse().ok()?,
                        y.trim().parse().ok()?,
                    ))
                })
                .collect()
        };
        let points = settings.texts("bed_exclude_area").unwrap_or_default();
        let shared = match crate::reach::Reach::of(settings)? {
            Some(reach) => Some(edge_clip::offset(
                &reach.shared()?,
                scaled(0.1),
                edge_clip::Join::Miter { limit: 3.0 },
            )?)
            .filter(|shared| !shared.is_empty()),
            None => None,
        };
        Ok(Self {
            bed: edge_clip::union_ex(&[ExPolygon {
                contour: Polygon {
                    points: corners(settings.texts("printable_area").unwrap_or_default()),
                },
                holes: Vec::new(),
            }])?,
            excluded: crate::excluded::areas(&crate::excluded::points(points))?,
            shared,
        })
    }

    /// Whether `outline` may stand there, `every` nozzle's reach counted.
    fn takes(&self, outline: &Polygon, every: bool) -> Result<bool, Failure> {
        let outline = [ExPolygon {
            contour: outline.clone(),
            holes: Vec::new(),
        }];
        Ok(self.holds(&outline)?
            && (self.excluded.is_empty()
                || edge_clip::intersection(&self.excluded, &outline)?.is_empty())
            && match &self.shared {
                Some(shared) if every => edge_clip::difference(&outline, shared)?.is_empty(),
                _ => true,
            })
    }
}

/// Whether two units meet once both are grown.
fn meet(a: &[ExPolygon], b: &[ExPolygon]) -> Result<bool, Failure> {
    Ok(!edge_clip::intersection(a, b)?.is_empty())
}

/// Each other copy: its place, it and its tower as one, and that grown.
type Others = [(usize, Polygon, Vec<ExPolygon>)];

/// The skirt, which goes round the towers too: the combined one round
/// everything, one per object round a tower it would run into (Print.cpp
/// `plan_object_towers`, `skirt_reach_of`; aceRage/EdgeSlicer#1765).
struct SkirtRound {
    loops: usize,
    per_object: bool,
    distance: f64,
    spacing: f64,
    /// With a least length, that and how much filament 1 mm of skirt takes of
    /// each filament of the plate.
    least: Option<(f64, Vec<f64>)>,
    /// What each copy has round it on the bed.
    feet: Vec<f64>,
}

impl SkirtRound {
    fn of(settings: &Settings, wishes: &[Wish], height: f64) -> Result<Self, Failure> {
        let own = edge_adhesion::AdhesionSettings::from_settings(settings)?;
        let there = own.skirt_loops > 0 && (own.skirt_height > 0 || own.shield);
        let flow = own.skirt_flow(height)?;
        let least = match own.min_skirt_length > 0.0 {
            false => None,
            true => {
                let diameters = settings.floats("filament_diameter")?.unwrap_or_default();
                let ratios = settings.floats("filament_flow_ratio")?.unwrap_or_default();
                let of = |list: &[Option<f64>], at: usize, other: f64| {
                    (list.get(at).or(list.first()).copied().flatten()).unwrap_or(other)
                };
                let used: std::collections::BTreeSet<usize> = (wishes.iter())
                    .flat_map(|wish| wish.filaments.iter().copied())
                    .collect();
                let per_mm = (used.into_iter())
                    .map(|filament| {
                        let radius = of(&diameters, filament, 1.75) / 2.0;
                        let area = std::f64::consts::PI * radius * radius;
                        flow.mm3_per_mm() * of(&ratios, filament, 1.0) / area
                    })
                    .collect::<Vec<f64>>();
                Some((own.min_skirt_length, per_mm)).filter(|(_, per_mm)| !per_mm.is_empty())
            }
        };
        Ok(Self {
            loops: if there { own.skirt_loops } else { 0 },
            per_object: own.skirt_per_object,
            distance: own.skirt_distance,
            spacing: flow.spacing,
            least,
            feet: wishes.iter().map(Wish::foot).collect(),
        })
    }

    /// How far past `tower`, beside the copy of `hull` with `foot` mm round
    /// it, the skirt reaches; 0 where it does not go round the tower. The
    /// bed is convex, so a skirt stays on it that does round each part.
    fn past(
        &self,
        tower: &Polygon,
        hull: &Polygon,
        foot: f64,
        others: &Others,
    ) -> Result<f64, Failure> {
        if self.loops == 0 {
            return Ok(0.0);
        }
        let reach = self.distance + self.loops as f64 * self.spacing;
        let ground = [ExPolygon {
            contour: tower.clone(),
            holes: Vec::new(),
        }];
        let mut round = tower.points.clone();
        let mut joined = !self.per_object;
        let feet = |at: usize| self.feet.get(at).copied().unwrap_or(0.0);
        let units = std::iter::once((hull, foot))
            .chain((others.iter()).map(|(at, whole, _)| (whole, feet(*at))));
        for (unit, foot) in units {
            if self.per_object {
                if !meet(&grown(unit.clone(), foot + reach)?, &ground)? {
                    continue;
                }
                joined = true;
            }
            round.extend(unit.points.iter().copied());
        }
        let Some((least, per_mm)) = self.least.as_ref().filter(|_| joined) else {
            return Ok(if joined { reach } else { 0.0 });
        };
        // Loops more than asked for until each filament has laid its least.
        const MOST_LOOPS: usize = 1000;
        let length = edge_geom::convex_hull(round).perimeter_mm();
        let mut laid = vec![0.0; per_mm.len()];
        let mut distance = self.distance - 0.5 * self.spacing;
        let (mut left, mut filament, mut loops) = (self.loops, 0, 0);
        while left > 0 && loops < MOST_LOOPS {
            distance += self.spacing;
            laid[filament] += (length + std::f64::consts::TAU * distance) * per_mm[filament];
            if laid[filament] < *least {
                left = left.max(2);
            } else if filament + 1 < laid.len() {
                filament += 1;
            }
            left -= 1;
            loops += 1;
        }
        Ok(distance + 0.5 * self.spacing)
    }
}

/// Places the towers of `copies`, which `wishes` go with, on a plate whose
/// towers are laid by `tower` (Print.cpp `plan_object_towers`).
pub(crate) fn plan(
    settings: &Settings,
    tower: &TowerSettings,
    copies: &[Copy<'_>],
    wishes: &[Wish],
    first_layer_height: f64,
) -> Result<Plan, Failure> {
    let bed = Bed::of(settings)?;
    let box_of_bed = bed.bed.first().map_or([0.0; 4], |own| {
        let b = Box2::of(&own.contour);
        [b.min.x, b.min.y, b.max.x, b.max.y].map(unscaled)
    });
    let rod = settings
        .float("extruder_clearance_height_to_rod")?
        .unwrap_or(40.0);
    let (distance, skirt) = crate::sequential::distance(copies, settings)?;
    let skirt_round = SkirtRound::of(settings, wishes, first_layer_height)?;
    let scrape = edge_tower::type1::scrape_reach(settings)?;
    let hulls: Vec<Polygon> = copies.iter().map(Copy::placed).collect();
    let mut plan = Plan {
        hulls: hulls.clone(),
        kept_off: (wishes.iter().zip(&hulls))
            .map(|(wish, hull)| wish.propped.as_ref().unwrap_or(hull).clone())
            .collect(),
        distance,
        bed: bed.clone(),
        ..Plan::default()
    };
    let tall: Vec<bool> = copies.iter().map(|copy| copy.top() > rod).collect();
    let mut towers: Vec<Option<Polygon>> = vec![None; copies.len()];
    // Whether what stands in `band` across the bed, taller than the rods,
    // has to go up after `other` (the rule of `crate::sequential::order`,
    // the whole copy taken for what is above the rods).
    let after = |band: (Coord, Coord), other: &Polygon| -> bool {
        let other = Box2::of(other);
        let (near, reach) = (scaled(0.1), scaled(distance));
        let low = (band.0 + near).max(other.min.y - reach);
        let high = (band.1 - near).min(other.max.y + reach);
        high > low
    };
    let band = |hull: &Polygon, tower: Option<&Polygon>| -> (Coord, Coord) {
        let own = Box2::of(hull);
        match tower.map(Box2::of) {
            Some(tower) => (own.min.y.min(tower.min.y), own.max.y.max(tower.max.y)),
            None => (own.min.y, own.max.y),
        }
    };
    for (at, (copy, wish)) in copies.iter().zip(wishes).enumerate() {
        if !wish.wanted || wish.filaments.len() < 2 {
            continue;
        }
        if plan.towers.len() >= MOST {
            plan.warnings.push((at, Trouble::TooMany));
            continue;
        }
        let height = copy.tall();
        let ground = Ground {
            bed: box_of_bed,
            filaments: wish.filaments.clone(),
            // Not laid beside a rack of two sizes.
            nozzles: Vec::new(),
            layer_height: wish.layer_height,
            first_layer_height,
            height,
            purge_factor: 1.0,
        };
        let Some(size) = edge_tower::estimated_size(settings, tower, &ground)? else {
            continue;
        };
        // Between a tower and its copy: what a scrape on its side reaches
        // and a little air, and the copy's own brim and skirt.
        let gap = scaled((scrape + 2.0).max(3.0) + wish.foot() + skirt);
        let local = size.outline((0.0, 0.0), 0.0);
        let whole = wish.propped.as_ref().unwrap_or(&hulls[at]);
        let own = Box2::of(whole);
        let foot = Box2::of(&local);
        let kept_off = edge_clip::offset(
            &[ExPolygon {
                contour: local.clone(),
                holes: Vec::new(),
            }],
            gap - scaled(0.1),
            edge_clip::Join::Miter { limit: 3.0 },
        )?;
        let beside = [ExPolygon {
            contour: whole.clone(),
            holes: Vec::new(),
        }];
        // The other copies with their towers so far, plain and grown.
        let others: Vec<(usize, Polygon, Vec<ExPolygon>)> = (0..copies.len())
            .filter(|other| *other != at)
            .map(|other| {
                let whole = unit(hulls[other].clone(), towers[other].as_ref());
                let wide = grown(whole.clone(), distance)?;
                Ok((other, whole, wide))
            })
            .collect::<Result<_, Failure>>()?;
        // Whether a place clear across the bed was passed over because no
        // order of the copies would then do.
        let mut blocked = false;
        // Whether one clear in every other way was, because the skirt round
        // the tower would leave the bed.
        let mut skirt_off = false;
        // Whether a tower with its corner at `anchor` is clear, and then how
        // far it is from the nearest of the others.
        let mut clear_at = |anchor: Point2| -> Result<Option<(Polygon, f64)>, Failure> {
            let moved = |outline: &Polygon| Polygon {
                points: (outline.points.iter())
                    .map(|p| Point2 {
                        x: p.x + anchor.x,
                        y: p.y + anchor.y,
                    })
                    .collect(),
            };
            let outline = moved(&local);
            if !bed.takes(&outline, true)? {
                return Ok(None);
            }
            let wide: Vec<ExPolygon> = (kept_off.iter())
                .map(|own| ExPolygon {
                    contour: moved(&own.contour),
                    holes: Vec::new(),
                })
                .collect();
            if meet(&wide, &beside)? {
                return Ok(None);
            }
            let whole = unit(hulls[at].clone(), Some(&outline));
            let wide = grown(whole.clone(), distance)?;
            let mut far = f64::MAX;
            for (_, other, other_wide) in &others {
                if meet(&wide, other_wide)? {
                    return Ok(None);
                }
                far = far.min(Box2::of(&outline).apart(&Box2::of(other)));
            }
            // A copy above the rods goes up after every copy level with it.
            // A tower that makes two of them each wait for the other leaves
            // the plate no order at all.
            if tall[at] {
                let mine = band(&hulls[at], Some(&outline));
                for (other, theirs, _) in &others {
                    if tall[*other]
                        && after(band(&hulls[*other], towers[*other].as_ref()), &whole)
                        && after(mine, theirs)
                    {
                        blocked = true;
                        return Ok(None);
                    }
                }
            }
            let round = skirt_round.past(&outline, &hulls[at], wish.foot(), &others)?;
            if round > 0.0 && !bed.holds(&grown(outline.clone(), round)?)? {
                skirt_off = true;
                return Ok(None);
            }
            Ok(Some((outline, far)))
        };
        let mm = |p: Point2| [unscaled(p.x), unscaled(p.y)];
        let middle = Box2::of(&hulls[at]).middle();
        let mut placed: Option<(Point2, Polygon)> = None;
        let mut asked = None;
        if wish.offset.iter().any(|by| by.abs() > 1e-4) {
            let by = Point2::from_mm(wish.offset[0], wish.offset[1]);
            let anchor = Point2 {
                x: middle.x + by.x,
                y: middle.y + by.y,
            };
            match clear_at(anchor)? {
                Some((outline, _)) => placed = Some((anchor, outline)),
                None => {
                    asked = Some(mm(anchor));
                    plan.warnings.push((at, Trouble::MovedAside));
                }
            }
        }
        if placed.is_none() {
            // Right, left, behind and in front, slid along the side as far
            // as 5 mm of it still run beside the copy.
            let least = scaled(5.0);
            let up = along(
                own.min.y - foot.max.y + least,
                own.max.y - foot.min.y - least,
            );
            let across = along(
                own.min.x - foot.max.x + least,
                own.max.x - foot.min.x - least,
            );
            let (right, left) = (own.max.x + gap - foot.min.x, own.min.x - gap - foot.max.x);
            let (back, front) = (own.max.y + gap - foot.min.y, own.min.y - gap - foot.max.y);
            let anchors = ([right, left].into_iter())
                .flat_map(|x| up.iter().map(move |y| Point2 { x, y: *y }))
                .chain(
                    ([back, front].into_iter())
                        .flat_map(|y| across.iter().map(move |x| Point2 { x: *x, y })),
                );
            let mut best = -1.0;
            for anchor in anchors {
                let Some((outline, far)) = clear_at(anchor)? else {
                    continue;
                };
                if far > best + scaled(0.5) as f64 {
                    best = far;
                    placed = Some((anchor, outline));
                }
            }
        }
        if placed.is_none() {
            let why = match (skirt_off, blocked) {
                (true, _) => Trouble::SkirtOff,
                (false, true) => Trouble::NoOrder,
                (false, false) => Trouble::NoRoom,
            };
            plan.warnings.push((at, why));
        }
        let (anchor, outline) = placed.map_or((None, Polygon::default()), |(anchor, outline)| {
            (Some(mm(anchor)), outline)
        });
        let mut skirt = 0.0;
        if anchor.is_some() {
            skirt = skirt_round.past(&outline, &hulls[at], wish.foot(), &others)?;
            towers[at] = Some(outline.clone());
        }
        plan.towers.push(Placed {
            copy: at,
            at: anchor,
            outline,
            asked,
            size,
            height,
            skirt,
            middle: mm(middle),
        });
    }
    Ok(plan)
}

/// What one turn of a layer lays on a prime tower.
#[derive(Debug, Default)]
pub(crate) struct Part {
    pub lines: Vec<edge_extrusion::ExtrusionPath>,
    pub before: Vec<edge_extrusion::ExtrusionPath>,
    pub first_speed: (bool, bool),
    pub ram: Option<edge_tower::Rammed>,
    pub enter: Vec<Point2>,
    pub cool: Option<[Point2; 2]>,
    pub wipe: Option<edge_tower::Wipe>,
    pub laid: usize,
    pub visits: Vec<TowerVisit>,
}

/// A layer of a prime tower shared out among the turns of the print's: each
/// change's own block with the turn it starts, and once a layer the tower's
/// wall and fill, by the tool the tower says, or by the one in hand when
/// none arrives.
pub(crate) struct Parts<'a> {
    layer: &'a TowerLayer,
    blocks: std::slice::Iter<'a, Block>,
    finish: bool,
    /// Bambu's: the visits that change nothing (a smooth timelapse's wall, a
    /// layer with no change) go to the layer's first turn that may come to
    /// the tower, each change's to the turn it starts.
    visits: std::iter::Peekable<std::slice::Iter<'a, TowerVisit>>,
    bambu: bool,
    any_change: bool,
    begun: bool,
    /// How many of the layer's changes are made.
    made: usize,
}

impl<'a> Parts<'a> {
    /// `visits` are Bambu's tower's, none for the other one's; `any_change`
    /// says whether the layer changes tools.
    pub(crate) fn of(
        layer: &'a TowerLayer,
        visits: Option<&'a [TowerVisit]>,
        any_change: bool,
    ) -> Self {
        Self {
            layer,
            blocks: layer.changes.iter(),
            finish: true,
            visits: visits.unwrap_or_default().iter().peekable(),
            bambu: visits.is_some(),
            any_change,
            begun: false,
            made: 0,
        }
    }

    /// What the next turn lays, `switched` when it starts with a change made
    /// on the tower, and `ready` when the tower may be come to.
    pub(crate) fn turn(&mut self, switched: bool, ready: bool) -> Part {
        let laid_tower = self.layer;
        let mut part = Part::default();
        if ready && !std::mem::replace(&mut self.begun, true) {
            while let Some(visit) = self.visits.next_if(|visit| !visit.tool_change) {
                part.visits.push(visit.clone());
            }
        }
        if switched {
            if let Some(visit) = self.visits.next_if(|visit| visit.tool_change) {
                part.visits.push(visit.clone());
            }
            if let Some(block) = self.blocks.next() {
                part.lines.extend(block.lines.iter().cloned());
                part.ram = block.ram.clone();
                part.enter = block.enter.clone();
                part.cool = block.cool;
                part.wipe = block.wipe.clone();
                if part.wipe.is_some() {
                    part.laid = block.lines.len();
                }
                part.lines.extend(block.fill.iter().cloned());
            }
            if self.made == 0 {
                part.before.clone_from(&laid_tower.before);
                // The wall laid before the first change, by the tool
                // then put away.
                if laid_tower.finish_after.is_none()
                    && !self.bambu
                    && std::mem::take(&mut self.finish)
                {
                    part.before.extend(laid_tower.finish.iter().cloned());
                }
            }
            self.made += 1;
        }
        let mine_to_lay = (!self.any_change && ready)
            || (switched
                && laid_tower
                    .finish_after
                    .is_none_or(|after| after + 1 == self.made));
        if mine_to_lay && std::mem::take(&mut self.finish) {
            part.lines.extend(laid_tower.finish.iter().cloned());
            // A layer the tower lays move by move (WipeTower.cpp's).
            if !self.any_change
                && let Some(sparse) = &laid_tower.sparse
            {
                part.wipe = Some(sparse.clone());
                part.laid = part.lines.len();
            }
        }
        // Bambu's tower lays only what its visits say.
        if !part.visits.is_empty() {
            part.laid = part.lines.len();
        }
        part.first_speed = (
            laid_tower.first_speed > 0,
            self.made < laid_tower.first_speed,
        );
        part
    }
}

/// The turns of a copy: each layer it is on, by its place among the plate's,
/// and the filaments, from 0, that print there in their order.
pub(crate) type CopyTurns = Vec<(usize, Vec<usize>)>;

/// A copy's own tower as it is laid.
pub(crate) struct ObjectTower {
    /// The copy, by its place among the labels, and its name.
    pub copy: usize,
    pub name: String,
    pub at: [f64; 2],
    pub tower: Tower,
    /// How far it is turned about its corner, in degrees.
    pub turned: f64,
    /// The copy's turns; on a layer the tower alone is on, over the gap of a
    /// raft, the filament in hand.
    pub turns: CopyTurns,
    /// What each turn on one of the tower's layers lays there.
    pub entries: Vec<Entry>,
}

/// Where a copy's own prime tower stands.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnTower {
    /// The copy's name.
    pub name: String,
    /// The least and greatest x and y of its ground, its brim included.
    pub ground: [f64; 4],
    /// How many layers it is laid on, and how many changes of filament.
    pub layers: usize,
    pub changes: usize,
}

/// What the towers are laid by.
pub(crate) struct Laying<'a> {
    /// The settings the tower's own are read from
    /// (`crate::nozzle_process::tower_view`), and the plate's place.
    pub source: &'a Settings,
    pub plate: usize,
    pub tower: &'a TowerSettings,
    pub nozzles: Option<&'a edge_gcode::NozzleMap>,
    /// The top of every layer of the plate, and whether one of its layers
    /// makes one of the tower's.
    pub tops: &'a [f64],
    pub ladder: &'a edge_tower::Ladder,
    /// The region, by its place among those in use, that stands for a
    /// filament, from 0.
    pub slot: &'a dyn Fn(usize) -> usize,
}

/// Leaves out of what a plate's tower is laid by what a copy's has none of:
/// the flush laid in it, which stays with the chute, and anything a tower is
/// there for besides changes of filament. And its layers with no change are
/// all laid: with them left out (`wipe_tower_no_sparse_layers`) the head
/// would go down beside the copy, a few millimetres from it, as the
/// reference's does.
pub(crate) fn settle(tower: &mut TowerSettings, notes: &mut Vec<String>) {
    if std::mem::take(&mut tower.skip_sparse) {
        notes.push(
            "wipe_tower_no_sparse_layers: not done on a prime tower for each object, which \
             stands too close to its object for the head to go down to it; every layer is laid"
                .to_owned(),
        );
    }
    tower.flush_into_tower = false;
    tower.time_loops = None;
    tower.idle = false;
    tower.smooth = false;
    notes.extend(tower.unsupported.iter().cloned());
}

/// Lays the tower of the copy whose turns are `turns`, at `at`; none where it
/// changes no filament (Print.cpp `_make_wipe_tower` for one copy): from the
/// filament it begins with to its last change, without what a plate's ends
/// with, nor anything flushed into the print.
pub(crate) fn lay(
    laying: &Laying<'_>,
    copy: usize,
    at: [f64; 2],
    mut turns: CopyTurns,
) -> Result<Option<ObjectTower>, Failure> {
    let Some(start) = turns.first().and_then(|(_, order)| order.first()).copied() else {
        return Ok(None);
    };
    let mut settings = laying.tower.clone();
    [settings.x, settings.y] = at;
    if !settings.bambu_tower {
        // As the first filament's nozzle prints.
        let own = edge_config::variants::process_for(laying.source, start);
        let started = TowerSettings::from_settings(&own, laying.plate)?;
        settings.first_layer_speed = started.first_layer_speed;
        settings.infill_speed = started.infill_speed;
    }
    let count = turns.last().map_or(0, |(layer, _)| layer + 1);
    let mut changes: Vec<Vec<Change>> = vec![Vec::new(); count];
    let mut held = start;
    for (layer, order) in &turns {
        for &filament in order.iter() {
            if filament == held {
                continue;
            }
            let nozzle = laying.nozzles.map_or(0, |map| map.extruder(filament));
            changes[*layer].push(Change {
                ram: settings.ramming.get(held).copied().flatten(),
                volume: settings.wipe_volume_on(held, filament, nozzle),
                filament,
                old: Some(held),
            });
            held = filament;
        }
    }
    let Some(last) = changes.iter().rposition(|own| !own.is_empty()) else {
        return Ok(None);
    };
    let tops = &laying.tops[..count];
    let mut on: Vec<(f64, bool)> = tops.iter().map(|top| (*top, false)).collect();
    for (layer, _) in turns.iter().filter(|(layer, _)| *layer <= last) {
        on[*layer].1 = true;
    }
    laying.ladder.close_gaps(&mut on[..=last], |_| true);
    let stands = laying.ladder.stands(&on);
    let (mut tower, visits) = if settings.bambu_tower {
        let laid = crate::bambu_tower::plan(
            laying.source,
            laying.plate,
            &settings,
            &changes,
            &[],
            tops,
            &stands,
            start,
            laying.nozzles,
            None,
            None,
        )?;
        (laid.tower, Some(laid.visits))
    } else if (stands[..=last].iter()).all(|stand| *stand == edge_tower::Stand::Own) {
        let heights: Vec<f64> = (0..count)
            .map(|layer| tops[layer] - layer.checked_sub(1).map_or(0.0, |below| tops[below]))
            .collect();
        let tower = edge_tower::plan_changes(&changes, &heights, &settings)?;
        (tower, None)
    } else {
        let tower = edge_tower::plan_standing(&changes, tops, &stands, &settings)?;
        (tower, None)
    };
    // The print goes on after it: nothing is unloaded over it.
    for layer in &mut tower.layers {
        layer.final_purge = None;
    }
    // Its layers over the gap of a raft, by the filament in hand.
    let mut held = start;
    let mut all: CopyTurns = Vec::with_capacity(turns.len());
    let mut own = turns.drain(..).peekable();
    for (layer, (_, on)) in on.iter().enumerate() {
        if let Some((layer, order)) = own.next_if(|(own, _)| *own == layer) {
            held = order.last().copied().unwrap_or(held);
            all.push((layer, order));
        } else if *on {
            all.push((layer, vec![held]));
        }
    }
    drop(own);
    let turns = all;
    let mut held = start;
    let mut entries = Vec::new();
    for (layer, order) in turns.iter().filter(|(layer, _)| *layer <= last) {
        let mut parts = Parts::of(
            &tower.layers[*layer],
            visits.as_ref().map(|visits| visits[*layer].as_slice()),
            !changes[*layer].is_empty(),
        );
        for &filament in order {
            let part = parts.turn(filament != held, true);
            held = filament;
            entries.push(Entry {
                rise: None,
                layer: *layer,
                filament: (laying.slot)(filament),
                flushes: false,
                ahead: false,
                lines: part.lines,
                before: part.before,
                first_speed: part.first_speed,
                ram: part.ram,
                enter: part.enter,
                cool: part.cool,
                wipe: part.wipe,
                laid: part.laid,
                visits: part.visits,
            });
        }
    }
    Ok(Some(ObjectTower {
        copy,
        name: String::new(),
        at,
        turned: settings.turned,
        tower,
        turns,
        entries,
    }))
}

impl ObjectTower {
    /// Which of its entries the turn of `filament`, from 0, on `layer` is.
    pub(crate) fn turn(&self, layer: usize, filament: usize) -> Option<usize> {
        let first = self.entries.partition_point(|entry| entry.layer < layer);
        let at = (self.turns)
            .binary_search_by_key(&layer, |turn| turn.0)
            .ok()?;
        let nth = self.turns[at].1.iter().position(|own| *own == filament)?;
        (self.entries.get(first + nth))
            .filter(|entry| entry.layer == layer)
            .map(|_| first + nth)
    }

    /// `own`, a turn of its copy's, with what the tower's entry `at` lays.
    pub(crate) fn onto<'a>(
        &'a self,
        at: usize,
        own: edge_gcode::Layer<'a>,
    ) -> edge_gcode::Layer<'a> {
        let entry = &self.entries[at];
        let layer = &self.tower.layers[entry.layer];
        edge_gcode::Layer {
            tower_z: layer.z,
            ..entry.on_tower(layer.sides(self.turned), self.tower.banded, own)
        }
    }

    /// How it stands, for the writer.
    pub(crate) fn stands(&self) -> edge_gcode::OwnTower {
        edge_gcode::OwnTower {
            at: Point2::from_mm(self.at[0], self.at[1]),
            envelope: self.tower.envelope,
            turned: (self.tower.outline.as_ref())
                .filter(|outline| outline.degrees != 0.0)
                .map(|outline| (outline.degrees.to_radians(), outline.middle)),
            footprint: self.tower.footprint,
            mesh_bottom: self.tower.mesh_bottom,
        }
    }

    /// The ground it takes, its brim included, and its corners as the skirt
    /// goes round them.
    pub(crate) fn ground(&self) -> Option<(Polygon, Polygon)> {
        let square = |[left, front, right, back]: [f64; 4]| Polygon {
            points: [(left, front), (right, front), (right, back), (left, back)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        };
        match &self.tower.outline {
            Some(outline) => Some((outline.ground.clone(), outline.corners.clone())),
            None => {
                let ground = self.tower.footprint?;
                let corners = (self.tower.corners.clone()).unwrap_or_else(|| square(ground));
                Some((square(ground), corners))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_and_a_raft_reach_as_far_as_their_settings_let_them() {
        let reach = |set: &str| {
            let set = Settings::from_json(set).unwrap();
            support_reach(&|key| set.text(key))
        };
        for (set, expected) in [
            (r#"{"support_expansion": "5", "raft_expansion": "6"}"#, 0.0),
            (r#"{"enable_support": "1"}"#, 2.0),
            (
                r#"{"enforce_support_layers": "3", "support_expansion": "5"}"#,
                7.0,
            ),
            (r#"{"enable_support": "1", "support_expansion": "-3"}"#, 2.0),
            // Trees take no expansion.
            (
                r#"{"enable_support": "1", "support_expansion": "5", "support_type": "tree(auto)"}"#,
                2.0,
            ),
            (r#"{"raft_layers": "2", "raft_expansion": "1.5"}"#, 1.5),
            // The wider of both, and the first layer wider than the rest.
            (
                r#"{"raft_layers": "2", "raft_expansion": "1.5", "enable_support": "1",
                    "raft_first_layer_expansion": "3"}"#,
                5.0,
            ),
        ] {
            assert_eq!(reach(set), expected, "{set}");
        }
        // The brim where that is wider, and beside supports already laid
        // nothing for what they might have reached.
        let wish = |brim, reach| Wish {
            brim,
            reach,
            ..Wish::default()
        };
        assert_eq!([wish(5.0, 2.0).foot(), wish(1.0, 2.0).foot()], [5.0, 2.0]);
        let propped = Wish {
            propped: Some(Polygon::default()),
            ..wish(1.0, 2.0)
        };
        assert_eq!(propped.foot(), 1.0);
    }

    #[test]
    fn a_skirt_goes_round_the_towers_it_meets() {
        let square = |x: f64, y: f64, side: f64| Polygon {
            points: [(0.0, 0.0), (side, 0.0), (side, side), (0.0, side)]
                .map(|(dx, dy)| Point2::from_mm(x + dx, y + dy))
                .to_vec(),
        };
        let past = |set: &str, tower: &Polygon| {
            let set = Settings::from_json(&format!(
                r#"{{"skirt_distance": "4", "initial_layer_line_width": "0.5",
                    "filament_diameter": ["1.75", "1.75"]{set}}}"#
            ))
            .unwrap();
            let wishes = [Wish {
                filaments: vec![0, 1],
                ..Wish::default()
            }];
            let round = SkirtRound::of(&set, &wishes, 0.2).unwrap();
            let reach = round.past(tower, &square(0.0, 0.0, 20.0), 0.0, &[]);
            (reach.unwrap(), round.spacing)
        };
        let (near, far) = (square(23.0, 0.0, 30.0), square(40.0, 0.0, 30.0));
        assert_eq!(past(r#", "skirt_loops": "0""#, &near).0, 0.0);
        assert_eq!(
            past(r#", "skirt_loops": "2", "skirt_height": "0""#, &near).0,
            0.0
        );
        // One round everything, near or far.
        let (reach, spacing) = past(r#", "skirt_loops": "2""#, &far);
        assert!((reach - 4.0 - 2.0 * spacing).abs() < 1e-9, "{reach}");
        // One to each object only where it would run into the tower.
        let each = r#", "skirt_loops": "2", "skirt_type": "perobject""#;
        assert_eq!(past(each, &far).0, 0.0);
        assert!((past(each, &near).0 - reach).abs() < 1e-9);
        // The least length takes loops more, for each filament in turn.
        let least = |mm: u32| {
            let set = format!(r#", "skirt_loops": "2", "min_skirt_length": "{mm}""#);
            (past(&set, &near).0 - 4.0) / spacing
        };
        assert!((least(1) - 2.0).abs() < 1e-6, "{}", least(1));
        assert!(least(60) > 2.5 && least(200) > least(60) + 2.5);
    }
}
