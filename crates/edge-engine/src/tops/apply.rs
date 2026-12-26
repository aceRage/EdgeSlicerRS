//! The block laid over the flat print: its lines at the heights of the
//! model's surface, and the print under it made ready (the rest of the
//! reference's `apply_curved_tops`, as PrintObject.cpp `contour_z` calls
//! and reports it).

use std::sync::Arc;

use edge_config::Settings;
use edge_contour::{Curved, LayerProfiles, Profile};
use edge_extrusion::{ExtrusionPath, Flow, Role};
use edge_geom::{ExPolygon, Point2, scaled};
use edge_infill::Surface;
use edge_mesh::Mesh;
use edge_perimeter::Perimeters;

use crate::Failure;

use super::guards::Print;
use super::limits::{Accepted, Dev, HeadLimits, NozzleTolerance, deg, mm};
use super::paths::{self, Pattern, With};
use super::plan::{Asked, Flat, NEAR, Plan, Stop, length, plan, sections};
use super::surface::Model;
use super::under::{self, Part, clear, round};

/// A curved line's heights are taken this far apart at most, in mm.
const STEP: f64 = 0.5;

/// What is cut no wider than this holds no line, in mm.
const HAIR: f64 = 0.01;

/// What a region's lines are laid with.
pub(crate) struct Region {
    pub wall: Flow,
    pub top: Flow,
    /// Its solid fill, on each layer.
    pub solid: Vec<Flow>,
    /// How many solid layers its tops ask for (`top_shell_layers`), and how
    /// thick they are to be, in mm (`top_shell_thickness`).
    pub shells: usize,
    pub thickness: f64,
    pub ironed: bool,
}

/// The print as it is flat.
pub(crate) struct Printed<'a> {
    /// The object's own settings.
    pub settings: &'a Settings,
    pub accepted: &'a Accepted,
    pub guards: Print,
    /// The object's name.
    pub name: &'a str,
    /// Its parts as one, where they stand, the bed at 0.
    pub mesh: Mesh,
    /// The bounds of what is cut out of it, which the mesh does not show.
    pub carved: Vec<([f32; 3], [f32; 3])>,
    pub height: f64,
    /// How far a raft lifts it, in mm.
    pub lift: f64,
    /// The smallest nozzle on the printer, in mm.
    pub nozzle: f64,
    /// The top of each layer.
    pub tops: Vec<f64>,
    pub outlines: Vec<&'a [ExPolygon]>,
    /// By region, then by layer.
    pub regions: Vec<Region>,
    pub shares: &'a [Vec<Vec<ExPolygon>>],
    pub surfaces: &'a [Vec<Vec<Surface>>],
    /// The supports' lines on each layer, and the ground they stand on.
    pub supports: &'a [Vec<ExtrusionPath>],
    pub islands: &'a [Vec<ExPolygon>],
}

/// What the block is laid into, by region, then by layer.
pub(crate) struct Lines<'a> {
    pub walls: &'a mut [Vec<Perimeters>],
    pub fills: &'a mut [Vec<Vec<ExtrusionPath>>],
    pub profiles: &'a mut Vec<Vec<LayerProfiles>>,
}

/// A block that was laid, for the check of the finished file.
#[derive(Clone, Debug)]
pub(crate) struct Block {
    pub name: String,
    pub settings: Settings,
    /// The steepest it goes, in degrees.
    pub slope: f64,
}

/// What came of it.
#[derive(Default)]
pub(crate) struct Outcome {
    pub notes: Vec<String>,
    pub block: Option<Block>,
}

/// Lays the top of the object curved where its settings ask for it; where
/// that can't be done it stays flat, and the notes say why.
pub(crate) fn apply(print: &Printed<'_>, lines: &mut Lines<'_>) -> Result<Outcome, Failure> {
    let settings = print.settings;
    if settings.flag("curved_tops_enabled")? != Some(true) {
        return Ok(Outcome::default());
    }
    let dev = Dev::read(settings, print.accepted.developer)?;
    let mut mended: Vec<String> = dev.ignored().into_iter().collect();
    if dev.active {
        mended.extend(dev.mended.iter().cloned());
    }
    let mut out = Outcome::default();
    match laid(print, &dev, lines) {
        Ok(Laid { slope, mut said }) => {
            said.append(&mut mended);
            out.notes.push(said.join("\n"));
            out.block = Some(Block {
                name: print.name.to_owned(),
                settings: settings.clone(),
                slope,
            });
        }
        Err(Stop::Refused(why)) => {
            let flat = format!(
                "Curved tops (experimental): {} is printed with flat top layers because {why}",
                print.name
            );
            mended.insert(0, flat);
            out.notes.push(mended.join("\n"));
        }
        Err(Stop::Failed(error)) => return Err(error.into()),
        Err(Stop::Unread(error)) => return Err(error.into()),
    }
    if let Some(force) = dev.in_force() {
        out.notes.push(format!("{force} (object {})", print.name));
    }
    Ok(out)
}

struct Laid {
    slope: f64,
    said: Vec<String>,
}

fn refuse<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Refused(why.into()))
}

fn laid(print: &Printed<'_>, dev: &Dev, out: &mut Lines<'_>) -> Result<Laid, Stop> {
    let settings = print.settings;
    let number = |key: &str, or: f64| -> Result<f64, Stop> {
        Ok(settings.float(key)?.filter(|v| v.is_finite()).unwrap_or(or))
    };
    // Read before anything is refused: they are followed, though not on a
    // part that is printed flat (`crate::followed`).
    let layers = number("curved_tops_layers", 3.0)?.max(1.0) as usize;
    let max_angle = number("curved_tops_max_angle", 15.0)?;
    let pattern = Pattern::read(settings);
    settings.float("curved_tops_nozzle_tolerance")?;
    if let Some(why) = print.guards.too_low() {
        return refuse(why);
    }
    let head = HeadLimits::read(settings, dev, print.accepted)?;
    if let Some(why) = &head.refusal {
        return refuse(why.clone());
    }
    if let Some(why) = print.guards.refusal(dev) {
        return refuse(why);
    }
    let last = print.tops.len() - 1;
    let on_top = |region: &usize| {
        let there = |shares: &Vec<Vec<ExPolygon>>| shares.get(last).is_some_and(|s| !s.is_empty());
        print.shares.get(*region).is_some_and(there)
    };
    let Some(region) = (0..print.regions.len()).find(on_top) else {
        return refuse("its top layer has nothing to print.");
    };
    let h = print.height;
    let nozzle = NozzleTolerance::read(settings, &head, dev)?;
    let asked = Asked {
        layers,
        height: h,
        max_angle,
        printable_height: number("printable_height", f64::INFINITY)? - print.lift,
        head: &head,
        dev,
        nozzle: &nozzle,
    };
    let model = Model::new(&print.mesh);
    let plan = {
        let (walls, fills) = (&*out.walls, &*out.fills);
        let lines = |layer: usize| -> Vec<Vec<Point2>> {
            let loops = walls.iter().flat_map(|walls| &walls[layer].loops);
            let lines = fills.iter().flat_map(|fills| &fills[layer]);
            loops
                .map(round)
                .chain(lines.map(|path| path.points.clone()))
                .collect()
        };
        let flat = Flat {
            tops: &print.tops,
            outlines: print.outlines.clone(),
            lines: &lines,
            supports: supports(print)?,
        };
        plan(&model, &flat, &asked)?
    };
    // The reference takes the model's parts as they are, and would lay the
    // block over the hole as well.
    if print.carved.iter().any(|hole| reaches(hole, &plan)) {
        return refuse(
            "a negative part cuts into the curved layers, which would not follow the hole.",
        );
    }
    let with = With {
        pattern,
        wall: print.regions[region].wall,
        fill: print.regions[region].top,
        // Contoured layers are checked with no tolerance at all.
        tolerance: if print.guards.z_contouring {
            0.0
        } else {
            nozzle.used
        },
        nozzle: print.nozzle,
        middle: paths::middle(print.outlines[last]),
    };
    let block = block(&model, &plan, &with, print, &asked)?;
    make_way(&model, &plan, print, region, &asked, out)?;

    if out.profiles.is_empty() {
        let none = vec![LayerProfiles::default(); print.tops.len()];
        *out.profiles = vec![none; out.fills.len()];
    }
    let fills = &mut out.fills[region][last];
    let part = 1 + fills.iter().map(ExtrusionPath::area).max().unwrap_or(0);
    let profiles = &mut out.profiles[region][last].paths;
    profiles.resize(fills.len(), None);
    for (index, (mut path, profile)) in block.lines.into_iter().enumerate() {
        path.in_turn = index > 0;
        path.part = part | ExtrusionPath::KEPT_WAY;
        fills.push(path);
        profiles.push(Some(Arc::new(profile)));
    }

    let mut said = vec![format!(
        "Curved tops on {}: {} surface(s), {layers} curved layers; rise {} mm of {} mm allowed, \
         steepest slope {} of {} degrees allowed; curved moves at most {:.0} mm/s. Print head \
         data: {}.",
        print.name,
        plan.surfaces,
        mm(plan.rise),
        mm(head.rise),
        deg(plan.slope),
        deg(head.angle(asked.max_angle)),
        dev.speed_cap,
        head.source
    )];
    if dev.active {
        said.push(format!(
            "Lowest curved bead at Z {} mm, highest curved point at Z {} mm, travels at Z {} mm.",
            mm(block.lowest),
            mm(plan.high),
            mm(plan.safe)
        ));
    }
    said.extend(plan.notes);
    if print.regions.iter().any(|region| region.ironed) {
        said.push("The curved surface is not ironed.".to_owned());
    }
    Ok(Laid {
        slope: plan.slope,
        said,
    })
}

/// Whether what is cut out goes as high as the block over the same ground,
/// by its bounds.
fn reaches((low, high): &([f32; 3], [f32; 3]), plan: &Plan) -> bool {
    let within = |region: &ExPolygon| {
        region.extents().is_some_and(|(from, to)| {
            let to_there = |c: usize| scaled(low[c].into()) < [to.x, to.y][c];
            let from_there = |c: usize| [from.x, from.y][c] < scaled(high[c].into());
            (0..2).all(|c| to_there(c) && from_there(c))
        })
    };
    f64::from(high[2]) > plan.bottom + NEAR && plan.footprint.iter().any(within)
}

/// What the supports cover on each layer.
fn supports(print: &Printed<'_>) -> Result<Vec<(f64, Vec<ExPolygon>)>, Stop> {
    let mut out = Vec::new();
    for (index, top) in print.tops.iter().enumerate() {
        let mut covers = print.islands.get(index).cloned().unwrap_or_default();
        for path in print.supports.get(index).into_iter().flatten() {
            if path.points.len() >= 2 {
                let half = scaled(0.5 * path.flow.width.max(0.1));
                covers.extend(edge_clip::thicken([path.points.as_slice()], half)?);
            }
        }
        if !covers.is_empty() {
            out.push((*top, covers));
        }
    }
    Ok(out)
}

struct Made {
    lines: Vec<(ExtrusionPath, Profile)>,
    /// The lowest a line of it goes, in mm.
    lowest: f64,
}

/// `line` with points no more than [`STEP`] apart.
fn close(line: &[Point2]) -> Vec<Point2> {
    let mut out: Vec<Point2> = line.first().copied().into_iter().collect();
    for pair in line.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let run = [(b.x - a.x) as f64, (b.y - a.y) as f64];
        let steps = (run[0].hypot(run[1]) / scaled(STEP) as f64).ceil().max(1.0);
        for step in 1..=steps as usize {
            let along = step as f64 / steps;
            let at = Point2 {
                x: (a.x as f64 + run[0] * along).round() as i64,
                y: (a.y as f64 + run[1] * along).round() as i64,
            };
            if out.last() != Some(&at) {
                out.push(at);
            }
        }
    }
    out
}

/// The lines of every layer of the block, each at the height of the surface
/// less the layers over it.
fn block(
    model: &Model<'_>,
    plan: &Plan,
    with: &With,
    print: &Printed<'_>,
    asked: &Asked<'_>,
) -> Result<Made, Stop> {
    let (h, layers, dev) = (asked.height, asked.layers, asked.dev);
    let base = print.tops.last().copied().unwrap_or_default();
    // The flat body's top under a point the surface is `at` over: the
    // highest layer that stays.
    let body = |at: f64| -> f64 {
        let under = print
            .tops
            .partition_point(|top| *top <= at - layers as f64 * h + NEAR);
        let top = under.checked_sub(1).map_or(0.0, |index| print.tops[index]);
        plan.cut.map_or(top, |cut| top.max(cut))
    };
    let mut made = Made {
        lines: Vec::new(),
        lowest: f64::INFINITY,
    };
    for (layer, area) in plan.areas.iter().enumerate() {
        let over = (layers - 1 - layer) as f64 * h;
        let role = match layer + 1 == layers {
            true => Role::TopSolidInfill,
            false => Role::SolidInfill,
        };
        for area in area {
            let lines = match paths::lines(area, layer, with) {
                Ok(lines) => lines,
                Err(paths::Failure::Clip(error)) => return Err(error.into()),
                // Never a curved layer with its wall and no fill.
                Err(paths::Failure::NoFill) => {
                    let layer = layer + 1;
                    return refuse(format!(
                        "the fill of curved layer {layer} could not be built."
                    ));
                }
            };
            for line in lines {
                let points = close(&line.points);
                if points.len() < 2 {
                    continue;
                }
                let mut surface: Vec<Option<f64>> =
                    points.iter().map(|p| model.height(*p)).collect();
                if let Some(cut) = plan.cut {
                    // Off the edge: as high as the nearest point before it
                    // that is on the surface, or after it.
                    let mut last = None;
                    for at in &mut surface {
                        last = at.or(last);
                        *at = last;
                    }
                    for at in surface.iter_mut().rev() {
                        last = at.or(last);
                        *at = last;
                    }
                    let rim = cut + (layers - layer) as f64 * h;
                    surface.iter_mut().for_each(|at| *at = at.or(Some(rim)));
                }
                let (mut heights, mut flow) = (Vec::new(), Vec::new());
                for at in surface {
                    let at = at.unwrap_or(plan.low);
                    let mut z = at - over;
                    if let Some(cut) = plan.cut {
                        z = z.max(cut + h);
                    }
                    // The lowest layer here fills the gap down to the body.
                    let down = (layers - layer) as f64 * h;
                    let lowest =
                        layer == 0 || plan.cut.is_some_and(|cut| at - down < cut + h - NEAR);
                    let share = if lowest {
                        ((z - body(at)) / h).clamp(1.0, 2.0)
                    } else {
                        1.0
                    };
                    made.lowest = made.lowest.min(z);
                    heights.push((z - base) as f32);
                    flow.push(share as f32);
                }
                let curved = Curved {
                    flow,
                    safe: plan.safe - base,
                    speed: dev.speed_cap,
                    wipe_speed: dev.wipe_speed_cap,
                    last: false,
                    comment: match (made.lines.is_empty(), dev.in_force()) {
                        (true, Some(force)) => overrides(dev, &force),
                        _ => String::new(),
                    },
                };
                let path = ExtrusionPath {
                    points: points.clone(),
                    role: if line.wall {
                        Role::ExternalPerimeter
                    } else {
                        role
                    },
                    flow: line.flow,
                    in_turn: false,
                    part: 0,
                };
                made.lines
                    .push((path, Profile::curved(points, heights, curved)));
            }
        }
    }
    let Some((path, profile)) = made.lines.pop() else {
        return refuse("no curved path could be built on its top surface.");
    };
    // Not as the reference, which looks at this only with a developer's
    // overrides in force: without, it lays a shallow dome that stands on the
    // bed at heights under it.
    let first = print.tops[0];
    if made.lowest < first - NEAR {
        return refuse(format!(
            "a curved move would reach Z {} mm, below the first layer (Z {} mm){}.",
            mm(made.lowest),
            mm(first),
            if dev.active {
                " (developer overrides cannot change this)"
            } else {
                ""
            }
        ));
    }
    let curved = Curved {
        last: true,
        ..profile.as_curved().cloned().unwrap_or_default()
    };
    let heights = profile.heights().to_vec();
    made.lines.push((
        path,
        Profile::curved(profile.points().to_vec(), heights, curved),
    ));
    Ok(made)
}

/// What the file says of a developer's overrides before the block.
fn overrides(dev: &Dev, force: &str) -> String {
    let mut out = format!(";CURVED_TOPS_DEV_OVERRIDES_START\n; {force}\n");
    for set in &dev.set {
        out.push_str(&format!("; - {set}\n"));
    }
    out.push_str(";CURVED_TOPS_DEV_OVERRIDES_END\n");
    out
}

/// Takes the flat body's top away where the block goes, and makes what is
/// then its top solid.
fn make_way(
    model: &Model<'_>,
    plan: &Plan,
    print: &Printed<'_>,
    region: usize,
    asked: &Asked<'_>,
    out: &mut Lines<'_>,
) -> Result<(), Stop> {
    let (h, layers) = (asked.height, asked.layers as f64);
    // Where the surface lies less than a layer over the cut no curved layer
    // goes, and the flat one stays.
    let cover: &[ExPolygon] = match plan.cut {
        Some(_) => plan.areas.last().map_or(&[], Vec::as_slice),
        None => &plan.footprint,
    };
    let of = &print.regions[region];
    let thick = (of.thickness / h - NEAR).ceil().max(0.0) as usize;
    let shells = of.shells.max(thick);
    let solid = shells.saturating_sub(asked.layers).max(2) as f64;
    let above = |more: f64| -> Result<Vec<Vec<ExPolygon>>, Stop> {
        let at: Vec<f64> = (print.tops.iter())
            .map(|top| top + more * h - 0.5 * NEAR)
            .collect();
        let mut layers = sections(model, &at)?;
        for layer in &mut layers {
            // At the height of a ridge there is a cut, but nothing in it
            // that a line could lie on.
            layer.retain(|part| 2.0 * part.area_mm2() > HAIR * length(&part.contour.points));
        }
        Ok(layers)
    };
    let (over, higher) = (above(layers)?, above(layers + solid)?);
    for (index, top) in print.tops.iter().enumerate().skip(1) {
        if *top <= plan.bottom + NEAR {
            continue;
        }
        let mut gone = edge_clip::difference(&plan.footprint, &over[index])?;
        if plan.cut.is_some() {
            gone = edge_clip::intersection(&gone, cover)?;
        }
        if gone.is_empty() {
            continue;
        }
        for (walls, fills) in out.walls.iter_mut().zip(out.fills.iter_mut()) {
            clear(&mut walls[index], &mut fills[index], &gone)?;
        }
    }
    for (index, top) in print.tops.iter().enumerate().skip(1) {
        let under = match plan.cut {
            Some(cut) if *top <= cut + NEAR => {
                if *top <= cut - solid * h + NEAR {
                    continue;
                }
                edge_clip::difference(cover, &higher[index])?
            }
            _ => {
                let here = edge_clip::intersection(cover, &over[index])?;
                edge_clip::difference(&here, &higher[index])?
            }
        };
        if under.is_empty() {
            continue;
        }
        let mut parts: Vec<Part<'_>> = (out.walls.iter_mut())
            .zip(out.fills.iter_mut())
            .zip(
                print
                    .regions
                    .iter()
                    .zip(print.shares.iter().zip(print.surfaces)),
            )
            .map(|((walls, fills), (region, (shares, surfaces)))| Part {
                walls: &mut walls[index],
                fills: &mut fills[index],
                surfaces: &surfaces[index],
                outline: &shares[index],
                solid: region.solid[index],
            })
            .collect();
        under::solid(&mut parts, &under, index)?;
    }
    Ok(())
}
