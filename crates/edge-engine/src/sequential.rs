//! Printing object by object (`print_sequence` "by object"): whether the
//! copies on the plate can be printed one after another without the
//! print head striking one already printed, and the order that allows it
//! (Print.cpp `sequential_print_clearance_valid`), and what else the mode
//! refuses (Print.cpp `validate`).
//!
//! Each copy's outline across the bed, grown by half the head's radius
//! (`extruder_clearance_radius`; a Bambu Lab printer's
//! `extruder_clearance_max_radius`), may not meet another's grown alike,
//! nor its own outline an excluded area of the bed. Each copy printed
//! before another may be no taller than the head reaches below the lid
//! (`extruder_clearance_height_to_lid`), and no taller than its rods
//! (`extruder_clearance_height_to_rod`) where a later copy stands level
//! with what reaches above the rods across the bed; the last is held to
//! the printer's height. The copies are put in the order the project lists
//! them, but a copy that reaches above the rods goes after every copy
//! level with that part of it, and one taller than the lid goes last.

use edge_clip::Join;
use edge_config::Settings;
use edge_geom::{ExPolygon, Point2, Polygon, convex_hull, scaled, unscaled};
use edge_mesh::Mesh;

use crate::Failure;

/// Print.hpp `MAX_OUTER_NOZZLE_DIAMETER`: how far apart copies all lower
/// than the nozzle are kept, in mm.
const MAX_OUTER_NOZZLE_DIAMETER: f64 = 4.0;

/// One copy on the plate, as the check takes it.
pub(crate) struct Copy<'a> {
    /// Its object's name, for what is said of it.
    pub name: &'a str,
    /// Its printed parts where it stands, in mm.
    pub mesh: &'a Mesh,
    /// How far its raft lifts it off the bed, in mm.
    pub(crate) lift: f64,
    /// How much larger it is printed across the bed than it was placed, and
    /// about where, in mm (`crate::shrinkage`).
    pub(crate) grown: (f64, [f64; 2]),
}

/// Whether the plate prints object by object.
pub(crate) fn by_object(settings: &Settings) -> bool {
    settings.text("print_sequence") == Some("by object")
}

/// The head's radius (PrintConfig.cpp `sequential_clearance_radius`): a
/// Bambu Lab printer's `extruder_clearance_max_radius` where it has one,
/// else `extruder_clearance_radius`.
fn clearance_radius(settings: &Settings) -> Result<f64, Failure> {
    let max = settings
        .float("extruder_clearance_max_radius")?
        .unwrap_or(0.0);
    let bambu = settings
        .text("printer_model")
        .is_some_and(|model| model.starts_with("Bambu Lab"));
    if bambu && max > 0.0 {
        return Ok(max);
    }
    Ok(settings.float("extruder_clearance_radius")?.unwrap_or(0.0))
}

/// How far a skirt round each copy asks the copies to stand off each other
/// beyond the clearance, in mm (Print.cpp `Print::object_skirt_offset`).
fn object_skirt_offset(
    settings: &Settings,
    short: bool,
    nozzle_height: f64,
    brim: f64,
) -> Result<f64, Failure> {
    let skirt = edge_adhesion::AdhesionSettings::from_settings(settings)?;
    if skirt.skirt_loops == 0 || !skirt.skirt_per_object {
        return Ok(0.0);
    }
    let most = |key: &str| -> Result<f64, Failure> {
        Ok((settings
            .floats(key)?
            .unwrap_or_default()
            .into_iter()
            .flatten())
        .fold(0.0, f64::max))
    };
    let reach = skirt_reach(settings)?;
    Ok(if short {
        reach
    } else if skirt.shield || skirt.skirt_height as f64 * most("max_layer_height")? > nozzle_height
    {
        // "The head has to pass beside the whole width of a skirt this
        // tall, which stands outside the object's brim": all its loops that
        // are printed above the first layer.
        let loops = match skirt.single_loop_above_first {
            true => {
                reach - skirt_reach_of(settings, skirt.skirt_loops)? + skirt_reach_of(settings, 1)?
            }
            false => reach,
        };
        brim + loops
    } else {
        (reach - clearance_radius(settings)? / 2.0).max(0.0)
    })
}

/// The widest brim among `copies`, each its outline across the bed and how
/// tall it is, as far as that is known before the slice, with the gap it keeps
/// (Print.cpp `object_skirt_offset`, `widest_brim`; Brim.cpp
/// `estimated_brim_width`, which leaves out how well the filament sticks: an
/// automatic brim is twice as wide for PETG, and is counted so here).
pub(crate) fn widest_brim<'a>(
    settings: &edge_adhesion::AdhesionSettings,
    copies: impl Iterator<Item = (&'a Polygon, f64)>,
) -> f64 {
    use edge_adhesion::{BrimKind, Footing};
    let width = match settings.brim {
        BrimKind::Outer | BrimKind::OuterAndInner | BrimKind::Ears => settings.brim_width,
        BrimKind::Auto => copies
            .map(|(outline, height)| {
                let footprint = [ExPolygon {
                    contour: outline.clone(),
                    holes: Vec::new(),
                }];
                let footing = Footing {
                    footprint: &footprint,
                    height,
                    own: None,
                    outline: None,
                    ears: &[],
                    materials: &[],
                    groups: &[],
                };
                edge_adhesion::auto_width(&footing, settings)
            })
            .fold(0.0, f64::max),
        _ => 0.0,
    };
    if width > 0.0 {
        width + settings.brim_object_gap
    } else {
        0.0
    }
}

/// Why a plate cannot be printed as it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum InTheWay {
    /// The object of this name stands on ground the printer keeps clear.
    Excluded(String),
    /// Too close to one listed before it.
    TooClose(String),
    /// Taller than the head clears where it comes in the order.
    TooTall(String),
    /// Something the plate is set to.
    Setting(&'static str),
    /// A skirt or draft shield round the whole plate, as tall as the first
    /// when the next copy starts, where no more than the second fits under
    /// the head, in mm.
    Skirt(f64, f64),
}

impl std::fmt::Display for InTheWay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Excluded(name) => write!(
                f,
                "{name} is too close to exclusion area, there may be collisions when printing."
            ),
            Self::TooClose(name) => write!(
                f,
                "{name} is too close to others, and collisions may be caused."
            ),
            Self::TooTall(name) => {
                write!(f, "{name} is too tall, and collisions will be caused.")
            }
            Self::Setting(why) => f.write_str(why),
            Self::Skirt(tall, fits) => write!(
                f,
                "Printing by object, the head would hit the skirt or draft shield around the \
                 plate: it is {tall:.2} mm tall when the next object starts, and only {fits:.2} \
                 mm fit under the head. Set Skirt type to Per object, lower the skirt or turn \
                 off the draft shield, or print by layer."
            ),
        }
    }
}

/// Across the bed: `points` in mm as one hull.
pub(crate) fn hull_of(points: impl Iterator<Item = (f64, f64)>) -> Polygon {
    convex_hull(points.map(|(x, y)| Point2::from_mm(x, y)))
}

impl Copy<'_> {
    /// Its outline across the bed as it is printed.
    fn outline(&self) -> Polygon {
        hull_of((self.mesh.vertices.iter()).map(|v| (f64::from(v[0]), f64::from(v[1]))))
    }

    /// Its outline as it was placed, not made larger for its plastic to
    /// shrink: whether copies clear one another goes by that (Print.cpp
    /// takes the hull of the model), so that copies arranged with just the
    /// room they need are not refused for a filament that shrinks.
    pub(crate) fn placed(&self) -> Polygon {
        let (across, middle) = self.grown;
        let at = |v: &[f32; 3], c: usize| middle[c] + (f64::from(v[c]) - middle[c]) / across;
        hull_of((self.mesh.vertices.iter()).map(|v| (at(v, 0), at(v, 1))))
    }

    /// How tall it is, without what lifts it.
    pub(crate) fn tall(&self) -> f64 {
        (self.mesh.bounds()).map_or(0.0, |(lo, hi)| f64::from(hi[2]) - f64::from(lo[2]))
    }

    /// How far over the bed it ends (`PrintObject::print_z_max`).
    pub(crate) fn top(&self) -> f64 {
        self.mesh.bounds().map_or(0.0, |_| self.lift + self.tall())
    }
}

/// A copy and its own prime tower as the head has to clear them: the hull
/// of both (Print.cpp `object_tower_unit`).
pub(crate) fn unit(copy: Polygon, tower: Option<&Polygon>) -> Polygon {
    match tower {
        Some(tower) => convex_hull(copy.points.into_iter().chain(tower.points.iter().copied())),
        None => copy,
    }
}

/// How far each copy is grown to tell whether they clear one another, in
/// mm, and how far of that a skirt round each asks for (Print.cpp
/// `object_tower_unit_distance`).
pub(crate) fn distance(copies: &[Copy<'_>], settings: &Settings) -> Result<(f64, f64), Failure> {
    let placed: Vec<(Polygon, f64)> = (copies.iter())
        .map(|copy| (copy.placed(), copy.top()))
        .collect();
    distance_of(&placed, settings)
}

/// The same from each copy's outline and how far over the bed it ends.
pub(crate) fn distance_of(
    copies: &[(Polygon, f64)],
    settings: &Settings,
) -> Result<(f64, f64), Failure> {
    let nozzle_height = settings.float("nozzle_height")?.unwrap_or(2.5);
    // `Print::is_all_objects_are_short`.
    let short = copies.iter().all(|(_, top)| *top < nozzle_height);
    let brim = widest_brim(
        &edge_adhesion::AdhesionSettings::from_settings(settings)?,
        copies.iter().map(|(outline, top)| (outline, *top)),
    );
    let skirt = object_skirt_offset(settings, short, nozzle_height, brim)?;
    Ok((
        if short {
            (0.5 * MAX_OUTER_NOZZLE_DIAMETER).max(skirt) - 0.1
        } else {
            0.5 * clearance_radius(settings)? + skirt - 0.1
        },
        skirt,
    ))
}

/// `outline` grown by `by` mm.
pub(crate) fn grown(outline: Polygon, by: f64) -> Result<Vec<ExPolygon>, Failure> {
    let outline = [ExPolygon {
        contour: outline,
        holes: Vec::new(),
    }];
    let join = Join::Round {
        tolerance: scaled(0.1),
    };
    Ok(edge_clip::offset(&outline, scaled(by), join)?)
}

/// How far a skirt round each copy reaches from what it goes round, in mm;
/// 0 without one.
pub(crate) fn skirt_reach(settings: &Settings) -> Result<f64, Failure> {
    let skirt = edge_adhesion::AdhesionSettings::from_settings(settings)?;
    if skirt.skirt_loops == 0 || !skirt.skirt_per_object {
        return Ok(0.0);
    }
    skirt_reach_of(settings, skirt.skirt_loops)
}

/// The same of a skirt of `loops` loops.
fn skirt_reach_of(settings: &Settings, loops: usize) -> Result<f64, Failure> {
    let skirt = edge_adhesion::AdhesionSettings::from_settings(settings)?;
    let flow = skirt.skirt_flow(settings.float("initial_layer_print_height")?.unwrap_or(0.2))?;
    Ok(skirt.skirt_distance + flow.width + (loops - 1) as f64 * flow.spacing)
}

/// What the check knows of one copy (`print_instance_info`).
pub(crate) struct Info {
    /// Its outline grown by the clearance, and its box across the bed.
    pub grown: Vec<ExPolygon>,
    pub min_y: i64,
    pub max_y: i64,
    pub height: f64,
    /// Across the bed, where it reaches above the rods (`above_rod_y_range`).
    pub above_rod: Option<(i64, i64)>,
}

/// One copy, with its own prime tower where it has one, as the head has to
/// clear it.
pub(crate) struct Unit {
    pub name: String,
    /// Across the bed as it is printed, and as it was placed
    /// ([`Copy::placed`]).
    pub outline: Polygon,
    pub placed: Polygon,
    /// How far over the bed it ends, in mm.
    pub top: f64,
    /// What of it reaches above the rods, from front to back in mm.
    pub above: Option<(f64, f64)>,
}

/// What the check finds.
pub(crate) struct Judged {
    pub infos: Vec<Info>,
    /// Those whose outline meets another's.
    pub meets: Vec<bool>,
    /// The order they are printed in and how high each may stand in it.
    pub order: Vec<usize>,
    pub allowed: Vec<f64>,
    pub refused: Vec<InTheWay>,
}

/// Whether `units`, in the project's order, can be printed one after another
/// (Print.cpp `sequential_print_clearance_valid`): for the slice, and for
/// Prepare to show before it ([`crate::Model::clearances`]).
pub(crate) fn judge(units: Vec<Unit>, settings: &Settings) -> Result<Judged, Failure> {
    let limits = Heights::of(settings)?;
    let placed: Vec<(Polygon, f64)> = (units.iter())
        .map(|unit| (unit.placed.clone(), unit.top))
        .collect();
    let (distance, _) = distance_of(&placed, settings)?;
    let points = settings.texts("bed_exclude_area").unwrap_or_default();
    let excluded = crate::excluded::areas(&crate::excluded::points(points))?;
    let mut refused = Vec::new();
    let mut infos: Vec<Info> = Vec::with_capacity(units.len());
    let mut names = Vec::with_capacity(units.len());
    let mut meets = vec![false; units.len()];
    for (at, unit) in units.into_iter().enumerate() {
        let outline = vec![ExPolygon {
            contour: unit.outline,
            holes: Vec::new(),
        }];
        let grown = grown(unit.placed, distance)?;
        if !excluded.is_empty() && !edge_clip::intersection(&excluded, &outline)?.is_empty() {
            refused.push(InTheWay::Excluded(unit.name.clone()));
        }
        for (other, info) in infos.iter().enumerate() {
            if !edge_clip::intersection(&info.grown, &grown)?.is_empty() {
                if !meets[at] {
                    refused.push(InTheWay::TooClose(unit.name.clone()));
                }
                (meets[at], meets[other]) = (true, true);
            }
        }
        let (min_y, max_y) = deep(&grown);
        infos.push(Info {
            grown,
            min_y,
            max_y,
            height: unit.top,
            above_rod: unit.above.map(|(lo, hi)| (scaled(lo), scaled(hi))),
        });
        names.push(unit.name);
    }
    let (order, allowed) = settle(&infos, &limits);
    for &at in &order {
        if allowed[at] < infos[at].height {
            refused.push(InTheWay::TooTall(names[at].clone()));
        }
    }
    Ok(Judged {
        infos,
        meets,
        order,
        allowed,
        refused,
    })
}

/// The order the copies are printed in, by their place in `copies`
/// (which is the project's order, object by object and each one's copies
/// in theirs), or the reference's words for why they cannot be printed
/// one after another (Print.cpp `sequential_print_clearance_valid`).
/// `towers` are the outlines of those copies' own prime towers that have
/// one, by the copies' places: a copy and its tower are cleared as one.
pub(crate) fn order(
    copies: &[Copy<'_>],
    towers: &[Option<Polygon>],
    settings: &Settings,
) -> Result<Vec<usize>, Failure> {
    let rod = Heights::of(settings)?.rod;
    let units = (copies.iter().enumerate())
        .map(|(at, copy)| {
            let tower = towers.get(at).and_then(Option::as_ref);
            Unit {
                name: copy.name.to_owned(),
                outline: unit(copy.outline(), tower),
                placed: unit(copy.placed(), tower),
                top: copy.top(),
                above: above(copy, tower, rod),
            }
        })
        .collect();
    let judged = judge(units, settings)?;
    if judged.refused.is_empty() {
        Ok(judged.order)
    } else {
        let said: Vec<String> = judged.refused.iter().map(InTheWay::to_string).collect();
        Err(said.join("\n").into())
    }
}

/// The copies, by their places in `copies`, that reach above the rods and
/// stand within the gantry's depth of one printed after them, on a printer
/// whose gantry spans the bed at that height (Print.cpp
/// `sequential_print_clearance_valid`, its `rod_warning`): Bambu Studio
/// refuses such a plate. A warning, which changes nothing.
pub(crate) fn beside_the_gantry(
    settings: &Settings,
    copies: &[Copy<'_>],
    towers: &[Option<Polygon>],
    order: &[usize],
) -> Result<Vec<usize>, Failure> {
    if settings.text("printer_structure") != Some("i3") {
        return Ok(Vec::new());
    }
    let rod = Heights::of(settings)?.rod;
    let reach = settings
        .float("extruder_clearance_dist_to_rod")?
        .unwrap_or(40.0);
    // The same slack the clearance itself is judged with.
    let slack = 0.1;
    let mut close = Vec::new();
    for (at, &copy) in order.iter().enumerate() {
        let Some((low, high)) = above(
            &copies[copy],
            towers.get(copy).and_then(Option::as_ref),
            rod,
        ) else {
            continue;
        };
        let (low, high) = (low + slack - reach, high - slack + reach);
        let near = order[at + 1..].iter().any(|&later| {
            let (from, to) = (copies[later].placed().points.iter())
                .map(|point| unscaled(point.y))
                .fold((f64::MAX, f64::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
            high.min(to) - low.max(from) > 0.0
        });
        if near {
            close.push(copy);
        }
    }
    Ok(close)
}

/// From the front to the back of the bed, in mm, what of a copy and its
/// prime tower reaches above `rod` mm; none where nothing does.
fn above(copy: &Copy<'_>, tower: Option<&Polygon>, rod: f64) -> Option<(f64, f64)> {
    // Any triangle with a corner above the rods counts whole.
    let mut above: Option<(f64, f64)> = None;
    for triangle in &copy.mesh.triangles {
        let corners = triangle.map(|v| copy.mesh.vertices[v as usize]);
        if (corners.iter()).all(|c| copy.lift + f64::from(c[2]) <= rod) {
            continue;
        }
        for corner in corners {
            let y = f64::from(corner[1]);
            above = Some(above.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))));
        }
    }
    beside(above, tower)
}

/// The same with the copy's own prime tower, which is never taller but may
/// stand in front of or behind it.
pub(crate) fn beside(above: Option<(f64, f64)>, tower: Option<&Polygon>) -> Option<(f64, f64)> {
    let (mut lo, mut hi) = above?;
    for corner in tower.into_iter().flat_map(|tower| &tower.points) {
        lo = lo.min(unscaled(corner.y));
        hi = hi.max(unscaled(corner.y));
    }
    Some((lo, hi))
}

/// How high what is printed may stand beside the head, in mm.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Heights {
    /// Under the rods, which run across the bed (`extruder_clearance_height_to_rod`).
    pub rod: f64,
    /// Under the lid (`extruder_clearance_height_to_lid`).
    pub lid: f64,
    /// Where nothing comes after it (`printable_height`).
    pub printable: f64,
}

impl Heights {
    pub(crate) fn of(settings: &Settings) -> Result<Self, Failure> {
        let height = |key: &str, else_: f64| -> Result<f64, Failure> {
            Ok(settings.float(key)?.unwrap_or(else_))
        };
        Ok(Self {
            rod: height("extruder_clearance_height_to_rod", 40.0)?,
            lid: height("extruder_clearance_height_to_lid", 120.0)?,
            printable: height("printable_height", 100.0)?,
        })
    }
}

/// From the front to the back of the bed: the least and greatest y.
pub(crate) fn deep(regions: &[ExPolygon]) -> (i64, i64) {
    (regions.iter())
        .flat_map(|region| &region.contour.points)
        .fold((i64::MAX, i64::MIN), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        })
}

/// The order the copies can be printed in (their own where none can), and
/// how high each may stand in it, in mm.
pub(crate) fn settle(infos: &[Info], limits: &Heights) -> (Vec<usize>, Vec<f64>) {
    let n = infos.len();
    let tolerance = scaled(0.1);
    // Whether what of `tall` reaches above the rods is level across the
    // bed with where the head goes printing `other`.
    let overlaps = |tall: usize, other: usize| {
        let Some((lo, hi)) = infos[tall].above_rod else {
            return false;
        };
        let low = (lo + tolerance).max(infos[other].min_y);
        let high = (hi - tolerance).min(infos[other].max_y);
        high - low > 0
    };
    // At most one copy may need the last place, which alone is held to
    // the printer's height; the rest to the lid.
    let last: Vec<usize> = (0..n).filter(|at| infos[*at].height > limits.lid).collect();
    let mut solved: Option<Vec<usize>> = None;
    if last.len() <= 1 {
        let last = last.first().copied();
        // An edge b -> a: b is printed before a.
        let mut after: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut waiting = vec![0usize; n];
        let mut infeasible = false;
        'tall: for a in 0..n {
            if Some(a) == last || infos[a].above_rod.is_none() {
                continue;
            }
            for b in (0..n).filter(|b| *b != a) {
                if !overlaps(a, b) {
                    continue;
                }
                if Some(b) == last {
                    infeasible = true;
                    break 'tall;
                }
                after[b].push(a);
                waiting[a] += 1;
            }
        }
        if !infeasible {
            // Kahn's sort, ties broken by place in the list.
            let mut ready: Vec<usize> = (0..n)
                .filter(|at| Some(*at) != last && waiting[*at] == 0)
                .collect();
            let mut order = Vec::with_capacity(n);
            while !ready.is_empty() {
                let next = ready.remove(0);
                order.push(next);
                for &then in &after[next] {
                    waiting[then] -= 1;
                    if waiting[then] == 0 {
                        let at = ready.partition_point(|x| *x < then);
                        ready.insert(at, then);
                    }
                }
            }
            if let Some(last) = last {
                order.push(last);
            }
            if order.len() == n {
                solved = Some(order);
            }
        }
    }
    let order = solved.unwrap_or_else(|| (0..n).collect());
    // Each copy no taller than allowed where it comes.
    let mut allowed = vec![limits.lid; n];
    for (k, &at) in order.iter().enumerate() {
        if k + 1 == n {
            allowed[at] = limits.printable;
        }
        if let Some((lo, hi)) = infos[at].above_rod {
            let (low, high) = (lo + tolerance, hi - tolerance);
            if order[k + 1..]
                .iter()
                .any(|&later| low.max(infos[later].min_y) < high.min(infos[later].max_y))
            {
                allowed[at] = limits.rod;
            }
        }
    }
    (order, allowed)
}

/// Turns the prime tower off for a plate whose several copies are printed
/// object by object, and says whether it was on: the reference turns the
/// setting itself off (PrintConfig.cpp `normalize_fdm_2`, from
/// PrintApply.cpp). The caller counts copies, as the reference does since
/// aceRage/EdgeSlicer#1075. Smooth timelapse, which keeps the tower
/// there, is refused before this ([`validate`]).
pub(crate) fn tower_off(settings: &mut Settings) -> Result<bool, Failure> {
    let on = settings.flag("enable_prime_tower")? == Some(true);
    if on {
        settings.insert("enable_prime_tower", edge_config::Value::One("0".into()));
    }
    Ok(on)
}

/// What printing object by object refuses besides the clearances
/// (Print.cpp `validate`), and the order the copies are printed in, by
/// their place in `copies`; none for a plate printed layer by layer, which
/// is refused only where a copy stands on an excluded area of the bed.
pub(crate) fn validate(
    settings: &Settings,
    copies: &[Copy<'_>],
    towers: &[Option<Polygon>],
    calibration: bool,
) -> Result<Option<Vec<usize>>, Failure> {
    if !by_object(settings) {
        // Print.cpp `layered_print_cleareance_valid`: the first one alone.
        for copy in copies {
            if crate::excluded::meets(settings, copy.outline())? {
                return Err(InTheWay::Excluded(copy.name.to_owned()).to_string().into());
            }
        }
        return Ok(None);
    }
    if let Some(why) = smooth_timelapse(settings) {
        return Err(why.into());
    }
    let order = order(copies, towers, settings)?;
    // The prime tower is not refused: the reference's refusal is switched
    // off (`#if 0`) and it turns the tower off instead where several
    // copies are printed (`normalize_fdm_2`), as `crate::pipeline` does.
    if calibration {
        return Err(
            "a calibration print is printed layer by layer; print_sequence \"by object\" \
             is not done for one; no G-code was written"
                .into(),
        );
    }
    // A shield round everything goes up with the first copy, and the head
    // would then have to pass over it to the next. A skirt round each copy
    // is told from the next by [`object_skirt_offset`].
    let tops: Vec<f64> = order.iter().map(|&at| copies[at].top()).collect();
    if let Some(why) = skirt_in_the_way(settings, &tops)? {
        return Err(why.to_string().into());
    }
    Ok(Some(order))
}

/// Why no plate is printed object by object with a smooth timelapse.
pub(crate) fn smooth_timelapse(settings: &Settings) -> Option<&'static str> {
    (settings.text("timelapse_type") == Some("1")).then_some(
        "Smooth mode of timelapse is not supported when \"by object\" sequence is enabled.",
    )
}

/// Why copies that end `tops` mm over the bed, in the order they are printed
/// in, are not printed so with a skirt or shield round them all: it goes up
/// with the first, and "only a skirt lower than the nozzle tip is long stays
/// clear of the head. The layers the last copy prints are laid as by layer, so
/// they don't count" (Print.cpp `by_object_combined_skirt_error`). Its height
/// by `skirt_height` is reckoned with the plate's layer height, not with an
/// object's own.
pub(crate) fn skirt_in_the_way(
    settings: &Settings,
    tops: &[f64],
) -> Result<Option<InTheWay>, Failure> {
    let skirt = edge_adhesion::AdhesionSettings::from_settings(settings)?;
    let there = skirt.skirt_loops > 0 && (skirt.shield || skirt.skirt_height > 0);
    let [before @ .., _] = tops else {
        return Ok(None);
    };
    if before.is_empty() || !there || skirt.skirt_per_object {
        return Ok(None);
    }
    let mut tall = before.iter().copied().fold(0.0, f64::max);
    if !skirt.shield {
        let first = settings.float("initial_layer_print_height")?.unwrap_or(0.2);
        let layer = settings.float("layer_height")?.unwrap_or(0.2);
        tall = tall.min(first + (skirt.skirt_height as f64 - 1.0) * layer);
    }
    let fits = settings.float("nozzle_height")?.unwrap_or(2.5);
    Ok((tall >= fits).then_some(InTheWay::Skirt(tall, fits)))
}

#[cfg(test)]
mod tests {
    use edge_mesh::primitives;

    use super::*;

    fn block(x: f32, y: f32, side: f32, height: f32) -> Mesh {
        Mesh::from_triangle_soup(primitives::cuboid(
            [x, y, 0.0],
            [x + side, y + side, height],
        ))
    }

    /// A U1's head: 72.5 mm across, rods 27.5 mm up, lid 140 mm.
    fn u1(extra: &str) -> Settings {
        Settings::from_json(&format!(
            r#"{{"print_sequence": "by object", "extruder_clearance_radius": "72.5",
                "extruder_clearance_height_to_rod": "27.5",
                "extruder_clearance_height_to_lid": "140", "printable_height": "270",
                "nozzle_height": "2.5"{extra}}}"#
        ))
        .unwrap()
    }

    fn said(copies: &[(&str, Mesh)], settings: &Settings) -> Result<Vec<usize>, String> {
        let copies: Vec<Copy<'_>> = copies
            .iter()
            .map(|(name, mesh)| Copy {
                name,
                mesh,
                lift: 0.0,
                grown: (1.0, [0.0; 2]),
            })
            .collect();
        order(&copies, &[], settings).map_err(|e| e.to_string())
    }

    #[test]
    fn copies_too_close_for_the_head_are_refused_by_name() {
        // 20 mm blocks 75 mm apart clear a head 72.5 mm across; 20 mm
        // apart they do not.
        let far = [
            ("A", block(20.0, 120.0, 20.0, 10.0)),
            ("B", block(115.0, 120.0, 20.0, 10.0)),
        ];
        assert_eq!(said(&far, &u1("")), Ok(vec![0, 1]));
        let near = [
            ("Left", block(100.0, 125.0, 20.0, 10.0)),
            ("Right", block(140.0, 125.0, 20.0, 10.0)),
        ];
        assert_eq!(
            said(&near, &u1("")),
            Err("Right is too close to others, and collisions may be caused.".into())
        );
        // All lower than the nozzle, they are kept 4 mm apart only.
        let flat = [
            ("Left", block(100.0, 125.0, 20.0, 2.0)),
            ("Right", block(125.0, 125.0, 20.0, 2.0)),
        ];
        assert_eq!(said(&flat, &u1("")), Ok(vec![0, 1]));
        // An excluded corner of the bed.
        let corner = r#", "bed_exclude_area": ["0x0", "50x0", "50x50", "0x50"]"#;
        assert_eq!(
            said(&[("A", block(40.0, 40.0, 20.0, 10.0))], &u1(corner)),
            Err("A is too close to exclusion area, there may be collisions when printing.".into())
        );
    }

    #[test]
    fn a_skirt_round_the_plate_ends_below_the_head() {
        let refused = |tops: &[f64], more: &str| {
            let settings = u1(&format!(r#", "skirt_loops": "2"{more}"#));
            skirt_in_the_way(&settings, tops).unwrap()
        };
        let shield = r#", "draft_shield": "enabled""#;
        // As tall as the tallest that is not the last.
        assert_eq!(
            refused(&[12.0, 20.0, 30.0], shield),
            Some(InTheWay::Skirt(20.0, 2.5))
        );
        assert_eq!(refused(&[2.0, 30.0], shield), None);
        assert_eq!(refused(&[30.0], shield), None);
        // One round each copy is told from the next by the clearance.
        let each = format!(r#"{shield}, "skirt_type": "perobject""#);
        assert_eq!(refused(&[20.0, 30.0], &each), None);
        // Of so many layers, the first 0.25 mm and the others 0.2.
        let layers = |count: usize| {
            let height = r#", "initial_layer_print_height": "0.25", "layer_height": "0.2""#;
            refused(
                &[20.0, 30.0],
                &format!(r#", "skirt_height": "{count}"{height}"#),
            )
        };
        assert_eq!(layers(12), None);
        assert!(matches!(layers(13), Some(InTheWay::Skirt(tall, _)) if (tall - 2.65).abs() < 1e-9));
    }

    #[test]
    fn a_shield_round_each_copy_asks_for_its_loops_and_the_brim() {
        let blocks = [
            block(20.0, 120.0, 20.0, 10.0),
            block(180.0, 120.0, 20.0, 10.0),
        ];
        let copies = blocks.each_ref().map(|mesh| Copy {
            name: "A",
            mesh,
            lift: 0.0,
            grown: (1.0, [0.0; 2]),
        });
        let asked = |loops: usize, more: &str| {
            let settings = u1(&format!(
                r#", "skirt_type": "perobject", "draft_shield": "enabled", "skirt_distance": "2",
                    "initial_layer_line_width": "0.5", "skirt_loops": "{loops}"{more}"#
            ));
            distance(&copies, &settings).unwrap().1
        };
        let bare = r#", "brim_type": "no_brim""#;
        let one = asked(1, bare);
        assert!((one - 2.5).abs() < 1e-9, "{one}");
        // Each loop beside the first, but not those of the first layer alone.
        let four = asked(4, bare);
        assert!((1.3..1.5).contains(&(four - one)), "{four}");
        let single = format!(r#"{bare}, "single_loop_draft_shield": "1""#);
        assert!((asked(4, &single) - one).abs() < 1e-9);
        // Outside the brim and its gap.
        let brim = r#", "brim_type": "outer_only", "brim_width": "5", "brim_object_gap": "0.1""#;
        assert!((asked(1, brim) - one - 5.1).abs() < 1e-9);
    }

    #[test]
    fn a_tall_copy_near_the_gantry_of_a_later_one_is_told_of() {
        // An A1's rod: 27 mm up, its far edge 56.5 mm behind the nozzle.
        let near = |y: f32, height: f32, structure: &str| {
            let meshes = [
                block(100.0, 50.0, 20.0, height),
                block(100.0, y, 20.0, 10.0),
            ];
            let copies: Vec<Copy<'_>> = (["Tall", "Low"].iter().zip(&meshes))
                .map(|(name, mesh)| Copy {
                    name,
                    mesh,
                    lift: 0.0,
                    grown: (1.0, [0.0; 2]),
                })
                .collect();
            let settings = u1(&format!(
                r#", "printer_structure": "{structure}", "extruder_clearance_dist_to_rod": "56.5""#
            ));
            beside_the_gantry(&settings, &copies, &[], &[0, 1]).unwrap()
        };
        // The tall one ends at 70 mm, so its rod reaches to 126.4.
        assert_eq!(near(126.0, 40.0, "i3"), [0]);
        assert!(near(127.0, 40.0, "i3").is_empty());
        // Under the rod, and on a printer whose rods are elsewhere.
        assert!(near(126.0, 20.0, "i3").is_empty());
        assert!(near(126.0, 40.0, "corexy").is_empty());
    }

    #[test]
    fn a_copy_on_an_excluded_area_is_refused_by_layer_too() {
        let corner = r#", "bed_exclude_area": ["0x0", "18x0", "18x28", "0x28"]"#;
        let mut settings = u1(corner);
        settings.insert("print_sequence", edge_config::Value::One("by layer".into()));
        let place = |x: f32| {
            let mesh = block(x, 10.0, 20.0, 10.0);
            let copy = Copy {
                name: "A",
                mesh: &mesh,
                lift: 0.0,
                grown: (1.0, [0.0; 2]),
            };
            validate(&settings, &[copy], &[], false).map_err(|err| err.to_string())
        };
        assert_eq!(place(18.5), Ok(None));
        assert_eq!(place(17.0), Err(InTheWay::Excluded("A".into()).to_string()));
    }

    #[test]
    fn a_copy_above_the_rods_goes_after_those_level_with_it() {
        // The tall one listed first is printed last.
        let copies = [
            ("Tall", block(40.0, 125.0, 15.0, 40.0)),
            ("Short", block(160.0, 122.0, 20.0, 5.0)),
        ];
        assert_eq!(said(&copies, &u1("")), Ok(vec![1, 0]));
        // Two above the rods, level with each other: one must come first.
        let two = [
            ("TallA", block(40.0, 125.0, 15.0, 40.0)),
            ("TallB", block(170.0, 125.0, 15.0, 40.0)),
        ];
        assert_eq!(
            said(&two, &u1("")),
            Err("TallA is too tall, and collisions will be caused.".into())
        );
        // Not level across the bed, both may be.
        let apart = [
            ("TallA", block(40.0, 20.0, 15.0, 40.0)),
            ("TallB", block(170.0, 200.0, 15.0, 40.0)),
        ];
        assert_eq!(said(&apart, &u1("")), Ok(vec![0, 1]));
        // Above the lid only the last may go, and no higher than the printer.
        let lid = [
            ("A", block(40.0, 20.0, 15.0, 150.0)),
            ("B", block(170.0, 200.0, 15.0, 150.0)),
        ];
        assert!(said(&lid, &u1("")).unwrap_err().contains("is too tall"));
        assert_eq!(said(&lid[..1], &u1("")), Ok(vec![0]));
    }

    #[test]
    fn what_printing_by_object_refuses() {
        let one = [("A", block(40.0, 20.0, 15.0, 10.0))];
        let copies: Vec<Copy<'_>> = one
            .iter()
            .map(|(name, mesh)| Copy {
                name,
                mesh,
                lift: 0.0,
                grown: (1.0, [0.0; 2]),
            })
            .collect();
        let refused = |extra: &str, calibration: bool| {
            validate(&u1(extra), &copies, &[], calibration)
                .err()
                .map(|e| e.to_string())
        };
        assert_eq!(refused("", false), None);
        assert_eq!(
            refused(r#", "timelapse_type": "1""#, false).as_deref(),
            Some(
                "Smooth mode of timelapse is not supported when \"by object\" sequence is enabled."
            )
        );
        // The prime tower is turned off for it, not refused.
        assert_eq!(refused(r#", "enable_prime_tower": "1""#, false), None);
        let mut with_tower = u1(r#", "enable_prime_tower": "1""#);
        assert!(tower_off(&mut with_tower).unwrap());
        assert_eq!(with_tower.flag("enable_prime_tower").unwrap(), Some(false));
        assert!(!tower_off(&mut with_tower).unwrap());
        assert!(refused("", true).is_some());
        let by_layer = Settings::from_json(r#"{"print_sequence": "by layer"}"#).unwrap();
        assert!(validate(&by_layer, &copies, &[], true).unwrap().is_none());
    }

    /// Two blocks, a tall one at x 20 listed first and a short one at
    /// x 120, sliced and written as `sequence` asks.
    fn two_blocks(sequence: &str) -> Result<String, String> {
        use crate::{Chosen, InstanceLabel, Loaded, Overrides, Unwatched};
        let (short, tall) = (block(120.0, 90.0, 20.0, 4.0), block(20.0, 90.0, 20.0, 8.0));
        let body = |solid: &Mesh| edge_3mf::Body {
            solid: solid.clone(),
            negative: None,
            filament: 1,
            given: true,
            of_object: None,
            part: None,
            object: None,
            cut: None,
            negative_cut: None,
        };
        let label = |object: usize, name: &str| InstanceLabel {
            object,
            copy: 0,
            name: name.into(),
            identify: object as u32 + 1,
        };
        let loaded = Loaded {
            pictures: Default::default(),
            bodies: vec![body(&tall), body(&short)],
            painted: Vec::new(),
            fuzzy_painted: Vec::new(),
            settings: None,
            unread: Vec::new(),
            own: Vec::new(),
            objects: vec![tall.clone(), short.clone()],
            middles: Vec::new(),
            sizes: Vec::new(),
            turns: Vec::new(),
            labels: vec![label(0, "Tall"), label(1, "Short")],
            brim_ears: Vec::new(),
            parts: Vec::new(),
            plate: 0,
            first_layer_sequence: Vec::new(),
            plate_name: String::new(),
            plate_settings: Default::default(),
            bounds: ([20.0, 90.0, 0.0], [140.0, 110.0, 8.0]),
            placed: true,
            lone: false,
            on_bed: false,
            custom_gcode: None,
        };
        let printer = Settings::from_json(
            r#"{"machine_start_gcode": "G28", "printable_area": ["0x0", "200x0", "200x200", "0x200"],
                "nozzle_diameter": ["0.4"], "printable_height": "200", "gcode_flavor": "klipper",
                "exclude_object": "1", "extruder_clearance_radius": "60",
                "extruder_clearance_height_to_rod": "6", "extruder_clearance_height_to_lid": "100"}"#,
        )
        .unwrap();
        let process = format!(r#"{{"print_sequence": "{sequence}"}}"#);
        let chosen = Chosen {
            machine: Some(("printer".into(), printer)),
            process: Some(("process".into(), Settings::from_json(&process).unwrap())),
            filaments: Vec::new(),
        };
        let job =
            crate::prepare(loaded, &chosen, &Overrides::default()).map_err(|e| e.to_string())?;
        let sliced = crate::slice(job, &Unwatched).map_err(|e| e.to_string())?;
        let gcode = sliced.gcode("now").map_err(|e| e.to_string())?;
        Ok(String::from_utf8(gcode.text).unwrap())
    }

    #[test]
    fn a_plate_is_printed_copy_by_copy_in_the_order_the_head_allows() {
        let text = two_blocks("by object").unwrap();
        // The tall block, listed first, reaches above the rods level with
        // the short one: the short is printed first, whole, then the tall.
        let starts: Vec<&str> = text
            .lines()
            .filter(|line| line.starts_with("EXCLUDE_OBJECT_START"))
            .collect();
        let short = starts.iter().filter(|line| line.contains("Short")).count();
        assert_eq!(short, 20);
        assert!(starts[..short].iter().all(|line| line.contains("Short")));
        assert!(starts[short..].iter().all(|line| line.contains("Tall")));
        assert_eq!(text.matches(";LAYER_CHANGE").count(), 20 + 40);
        // Layer by layer, they go together.
        let layered = two_blocks("by layer").unwrap();
        assert_eq!(layered.matches(";LAYER_CHANGE").count(), 40);
    }
}
