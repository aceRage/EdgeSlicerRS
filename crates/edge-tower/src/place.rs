//! Where the tower goes when its saved place no longer fits it, as the
//! reference's command line puts it before slicing (Snapmaker_Orca.cpp,
//! "the stored (or default) tower position may not fit the tower these
//! plates need"; PartPlate.cpp `estimate_wipe_tower_polygon`, Orca #16728):
//! the tower's size is estimated from the settings before anything is
//! sliced (WipeTowerEstimate.cpp `estimate_wipe_tower_footprint`), its
//! place held a millimetre and its brim inside the bed, and a place more
//! than 5 mm out moved 15 mm and its brim in, onto free ground nearest the
//! saved place where the objects leave some.
//!
//! Worked in single precision where the reference works in it.

use edge_clip::ClipError;
use edge_config::{ConfigError, FloatOrPercent, Settings};
use edge_geom::{ExPolygon, Point2, Polygon, convex_hull, scaled, unscaled};

use crate::{BedEdge, TowerSettings, least_depth};

/// How far inside the bed a tower placed by hand has to stand, and one
/// placed by the slicer (libslic3r.h `WIPE_TOWER_MARGIN`,
/// `WIPE_TOWER_AUTO_MARGIN`).
const MARGIN: f32 = 1.0;
const AUTO_MARGIN: f32 = 15.0;
/// A place this far out of bounds or less is taken as dropped just past
/// them, and only pulled back onto them (`estimate_wipe_tower_polygon`).
const TOLERANCE: f32 = 5.0;

/// What the tower's place is judged against.
#[derive(Clone, Debug)]
pub struct Ground {
    /// The bed, as min x, min y, max x, max y in mm.
    pub bed: [f64; 4],
    /// The filaments the plate prints in, counting from 0.
    pub filaments: Vec<usize>,
    /// The size of the nozzle each of them prints from, where one extruder's
    /// rack holds nozzles of two sizes they print from; else empty.
    pub nozzles: Vec<f64>,
    /// The thinnest layer the plate's objects are sliced at, and the
    /// first layer's height.
    pub layer_height: f64,
    pub first_layer_height: f64,
    /// The tallest object, in mm.
    pub height: f64,
    /// How many times as much the tower's worst layer holds as one layer
    /// of the finest object's ([`crate::purge_factor`]); 1 where the
    /// objects' layers do not differ.
    pub purge_factor: f64,
}

/// A tower moved.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    pub x: f64,
    pub y: f64,
    /// Whether it had to go onto an object, for want of free ground.
    pub onto_objects: bool,
}

/// The tower's size as estimated before slicing, in mm: width, depth and
/// the brim's real width (WipeTowerEstimate.cpp
/// `estimate_wipe_tower_footprint`).
fn footprint(
    settings: &Settings,
    tower: &TowerSettings,
    ground: &Ground,
) -> Result<Option<(f32, f32, f32)>, ConfigError> {
    let count = ground.filaments.len();
    if count < 2 && !(count == 1 && tower.idle) || ground.layer_height <= 0.0 {
        return Ok(None);
    }
    let number = |key: &str, default: f64| -> Result<f64, ConfigError> {
        Ok(settings
            .floats(key)?
            .and_then(|values| values.first().copied().flatten())
            .unwrap_or(default))
    };
    let first_layer = ground.first_layer_height;
    let layer = if first_layer > 0.0 {
        ground.layer_height.min(first_layer)
    } else {
        ground.layer_height
    } as f32;
    let type1 = tower.bambu_tower;
    let width = tower.width as f32;
    // Type1 spaces its rows by Bambu Studio's prime_tower_infill_gap where
    // the project gives one (WipeTowerEstimate.cpp; the tower itself, this
    // fork's WipeTower.cpp, does not read it).
    let spacing = match settings.float_or_percent("prime_tower_infill_gap")? {
        Some(FloatOrPercent::Percent(gap) | FloatOrPercent::Value(gap)) if type1 => {
            (gap / 100.0) as f32
        }
        _ => (tower.extra_spacing * 1.0) as f32,
    };
    let nozzle = tower.nozzle_diameter as f32;
    let height = ground.height as f32;
    let rib = match tower.wall {
        crate::Wall::Ribs { width, extra, .. } => Some((width as f32, extra as f32)),
        crate::Wall::Box | crate::Wall::Cone { .. } => None,
    };
    // Bambu Studio's prime_tower_line_width (Type1 only; 0 is from the nozzle).
    let set_width = if type1 {
        number("prime_tower_line_width", 0.0)?.max(0.0) as f32
    } else {
        0.0
    };
    // A rack of two sizes on one extruder has a block for each and each
    // nozzle's own line width, the finest's for the structure
    // (WipeTowerEstimate.cpp, "PR-C").
    let two_sizes = type1 && ground.nozzles.len() == count && count > 1;
    let own_width = |size: f64| match crate::type1::rack_line_width(size as f32) {
        Some(width) => width,
        None if set_width > 0.0 => set_width,
        None => size as f32 * 1.25,
    };
    let line_width = match two_sizes {
        true => own_width(ground.nozzles.iter().copied().fold(f64::MAX, f64::min)),
        false => set_width,
    };
    let pw = if line_width > 0.0 {
        line_width
    } else {
        nozzle * 1.25
    };
    // One volume for each change, on a printer of two nozzles for each
    // filament, and no less than the largest of the filaments' least purges
    // (WipeTowerEstimate.cpp, aceRage/EdgeSlicer#1265). The tower itself
    // lays `prime_volume` whatever they are, there as here, so a
    // `prime_volume` below them is given more ground than it needs; the
    // estimate is kept the reference's, which decides where the tower goes.
    let least = |filament: usize| {
        (tower.minimal_purge.get(filament))
            .or(tower.minimal_purge.first())
            .copied()
            .unwrap_or(0.0)
    };
    let purge = (ground.filaments.iter())
        .map(|filament| least(*filament))
        .fold(tower.prime_volume, f64::max);
    let two_nozzles = settings.texts("nozzle_diameter").map_or(0, <[String]>::len) == 2;
    let purges = if two_nozzles { count } else { count - 1 };
    let mut volume = (purge * purges as f64) as f32;
    let semm_flush = tower.purge_in_tower;
    if semm_flush {
        volume = semm_flush_volume(tower, count);
    }
    // Objects of different layer heights: each purge grows by what the
    // worst layer holds more, and a row is added for each change beyond one
    // layer's, which the tower rounds up on its own (`mixed_rows`).
    let factor = ground.purge_factor;
    let mixed = factor > 1.0 + 1e-9;
    let mut mixed_rows = 0.0f32;
    if mixed {
        if semm_flush && count > 2 {
            volume *= 2.0 * (count - 1) as f32 / count as f32;
        }
        volume = (f64::from(volume) * factor) as f32;
        mixed_rows =
            ((factor - 1.0) * purges.max(1) as f64 - 1e-6).ceil() as f32 * pw * spacing.max(1.0);
    }
    let grown = |volume: f32| match mixed {
        true => (f64::from(volume) * factor) as f32,
        false => volume,
    };
    let min_depth = stands(type1, height);
    let (w, depth) = if count < 2 {
        // Nothing to purge: the least that stands at this height.
        match rib {
            Some((rib_width, extra)) => {
                let side = rib_side(type1, min_depth, min_depth, rib_width, extra, height);
                (side, side)
            }
            None => (width, min_depth),
        }
    } else if type1 {
        let purges: Vec<f32> = (ground.filaments.iter())
            .map(|filament| {
                let own = settings
                    .floats("filament_prime_volume")
                    .ok()
                    .flatten()
                    .and_then(|volumes| {
                        volumes
                            .get(*filament)
                            .or(volumes.first())
                            .copied()
                            .flatten()
                    })
                    .unwrap_or(tower.prime_volume);
                let own = if settings.text("prime_volume_mode") == Some("Saving") {
                    15.0
                } else {
                    own as f32
                };
                // With the flush in the tower as well, the largest into
                // the filament from another of these.
                let flushed = (ground.filaments.iter())
                    .filter(|from| tower.flush_into_tower && *from != filament)
                    .filter_map(|from| tower.flushed_on(*from, *filament, 0))
                    .fold(0.0, f32::max);
                grown(own + flushed)
            })
            .collect();
        // Each filament's block: its own category, or for 0 the one Bambu's
        // presets give its type (WipeTowerEstimate.cpp, through
        // `WipeTower::adhesiveness_category`), so that PLA and PETG, or PLA
        // and a support for it, are estimated in blocks of their own. A list
        // too short reads its first entry (`ConfigOptionVector::get_at`).
        let at = |key: &str, filament: usize| -> Option<String> {
            settings
                .texts(key)
                .and_then(|all| all.get(filament).or(all.first()).cloned())
        };
        let categories: Vec<i64> = (ground.filaments.iter())
            .map(|filament| {
                let configured = at("filament_adhesiveness_category", *filament)
                    .and_then(|text| text.trim().parse().ok())
                    .unwrap_or(0);
                let material = at("filament_type", *filament).unwrap_or_default();
                let support = at("filament_is_support", *filament).is_some_and(|flag| flag == "1");
                i64::from(crate::type1::adhesiveness_category(
                    configured, &material, support,
                ))
            })
            .collect();
        // On a printer of two nozzles the filament leaving a nozzle is rammed
        // on the tower too: a layer crosses (nozzles used - 1) times, charged
        // to the longest ramming (WipeTowerEstimate.cpp, `filament_change_length`
        // by the project's `filament_map`).
        let dual = settings.texts("nozzle_diameter").map_or(0, <[String]>::len) == 2;
        let mut ramming = 0.0f32;
        let mut longest = 0;
        let length = |filament: usize| {
            at("filament_change_length", filament)
                .and_then(|text| text.trim().parse::<f32>().ok())
                .unwrap_or(0.0)
        };
        if dual {
            let mut nozzles = std::collections::BTreeSet::new();
            for (i, filament) in ground.filaments.iter().enumerate() {
                nozzles.insert(
                    at("filament_map", *filament)
                        .and_then(|text| text.trim().parse::<i64>().ok())
                        .unwrap_or(1),
                );
                if length(*filament) > length(ground.filaments[longest]) {
                    longest = i;
                }
            }
            if nozzles.len() > 1 {
                ramming = grown(length(ground.filaments[longest]) * (nozzles.len() - 1) as f32);
            }
        }
        if ramming > 0.0 || two_sizes {
            let estimates: Vec<crate::type1::PurgeEstimate> = (purges.iter().enumerate())
                .map(|(i, purge)| crate::type1::PurgeEstimate {
                    prime_volume: *purge,
                    category: categories[i] as i32,
                    // From a rack each filament leaves its nozzle once a layer.
                    filament_change_length: match two_sizes {
                        true => grown(length(ground.filaments[i])),
                        false if i == longest => ramming,
                        false => 0.0,
                    },
                    nozzle_diameter: if two_sizes {
                        ground.nozzles[i] as f32
                    } else {
                        0.0
                    },
                    line_width: if two_sizes {
                        own_width(ground.nozzles[i])
                    } else {
                        0.0
                    },
                    filament_diameter: at("filament_diameter", ground.filaments[i])
                        .and_then(|text| text.trim().parse().ok())
                        .unwrap_or(1.75),
                    ..crate::type1::PurgeEstimate::default()
                })
                .collect();
            match rib {
                Some((rib_width, extra)) => {
                    let side = crate::type1::estimate_rib_tower_bbox_side(
                        &estimates, width, layer, nozzle, spacing, rib_width, extra, height,
                        line_width,
                    );
                    (side, side)
                }
                None => (
                    width,
                    (crate::type1::estimate_tower_blocks_depth(
                        &estimates, width, layer, nozzle, spacing, line_width, height,
                    ) + mixed_rows)
                        .max(min_depth + pw),
                ),
            }
        } else {
            let blocks = |width: f32| blocks_depth(&purges, &categories, width, layer, pw, spacing);
            match rib {
                Some((rib_width, extra)) => {
                    let square = align_ceil((blocks(width) * width).sqrt(), pw);
                    let side = rib_side(type1, square, blocks(square), rib_width, extra, height);
                    (side, side)
                }
                None => (width, (blocks(width) + mixed_rows).max(min_depth + pw)),
            }
        }
    } else if let Some(bands) = Bands::of(settings, tower, ground)? {
        match rib {
            Some((rib_width, extra)) => {
                let square = align_ceil((bands.depth(width, layer, spacing) * width).sqrt(), pw);
                let depth = bands.depth(square, layer, spacing);
                let side = rib_side(type1, square, depth, rib_width, extra, height);
                (side, side)
            }
            None => (
                width,
                (bands.depth(width, layer, spacing) + mixed_rows).max(min_depth),
            ),
        }
    } else {
        let spread = match rib {
            Some((rib_width, extra)) => {
                let square = if volume > 1e-4 {
                    (volume / layer * spacing).sqrt()
                } else {
                    min_depth
                };
                let side = rib_side(type1, square, square, rib_width, extra, height);
                (side, side)
            }
            None => {
                let mut depth = volume / (layer * width);
                // The flushing volumes already hold the spacing.
                if !semm_flush {
                    depth *= spacing;
                }
                (width, (depth + mixed_rows).max(min_depth))
            }
        };
        // The rows the tower really lays, where a change purges the prime
        // volume. What the flushing volumes ask of a change is not known
        // before slicing and stays spread over the tower.
        let rows = match !semm_flush && volume > 1e-4 {
            true => planned(settings, tower, ground, factor),
            false => None,
        };
        match rows {
            // The volume holds a purge more than a layer usually makes:
            // that room stays.
            Some((w, depth)) if two_nozzles => (spread.0.max(w), spread.1.max(depth)),
            Some((w, depth)) if rib.is_some() => (w, depth),
            Some((w, depth)) => (w, depth.max(min_depth)),
            None => spread,
        }
    };
    // The brim as it is laid, in whole loops (WipeTower.cpp
    // `estimate_brim_real_width`); "auto" (-1) by the tower's height.
    let mut brim = number("prime_tower_brim_width", 3.0)? as f32;
    if brim < 0.0 {
        brim = if height < 100.0 {
            height / 100.0 * 8.0
        } else {
            8.0
        };
    }
    if brim > 0.0 {
        let laid = if first_layer > 0.0 {
            first_layer
        } else {
            ground.layer_height
        } as f32;
        let spacing = pw - laid * (1.0 - std::f32::consts::FRAC_PI_4);
        if spacing > 1e-4 {
            let loops = ((brim + spacing / 2.0) / spacing) as i32;
            brim = loops as f32 * spacing + if type1 { spacing / 2.0 } else { 0.0 };
        }
    }
    // A run-in starts outside the tower: its room is the brim's.
    let run_in = match type1 {
        true => crate::type1::run_in_room(settings, &ground.filaments, f64::from(pw))?,
        false => tower.interfaces.reserve(&ground.filaments, f64::from(pw)),
    } as f32;
    brim = brim.max(run_in);
    // Ribs that are not rounded end in square corners, which a mitred brim
    // reaches past by more than its width (`square_rib_brim_reach`).
    if matches!(tower.wall, crate::Wall::Ribs { rounded: false, .. }) {
        brim *= std::f32::consts::SQRT_2;
    }
    Ok(Some((w, depth, brim)))
}

/// How wide and deep a tower without bands is, from the rows its changes
/// take: each filament's from the one that makes it deepest, on the deeper
/// of the first and the other layers (WipeTower2.cpp `estimate_footprint`,
/// aceRage/EdgeSlicer#1795). `None` where no row fits between the walls.
fn planned(
    settings: &Settings,
    tower: &TowerSettings,
    ground: &Ground,
    factor: f64,
) -> Option<(f32, f32)> {
    let filaments = &ground.filaments;
    let line = crate::WIDTH_TO_NOZZLE * tower.nozzle_diameter;
    // A layer starts with the filament in hand; a cyclic order starts each
    // with the same one and changes to all of them.
    let changes = match settings.text("toolchange_ordering") == Some("cyclic") {
        true => filaments.len(),
        false => filaments.len() - 1,
    };
    let first = match ground.first_layer_height > 0.0 {
        true => ground.first_layer_height,
        false => ground.layer_height,
    };
    let depth_at = |width: f64| -> Option<f64> {
        let mut deepest = 0.0f64;
        for (height, first_layer) in [(first, true), (ground.layer_height, false)] {
            let mut depths = Vec::new();
            for (at, to) in filaments.iter().enumerate() {
                let least = (tower.minimal_purge.get(*to))
                    .or(tower.minimal_purge.first())
                    .copied()
                    .unwrap_or(0.0);
                let mut most = 0.0f64;
                for (_, from) in filaments.iter().enumerate().filter(|(i, _)| *i != at) {
                    let beads = tower.beads(Some(*from), *to);
                    if width - line - 2.0 * beads.ram <= 1e-4 {
                        return None;
                    }
                    let ram = tower.ramming.get(*from).copied().flatten();
                    let volume = tower.prime_volume.max(least);
                    let rows = tower.planned_by(width, height, first_layer, ram, volume, beads);
                    most = most.max(rows.depth());
                }
                depths.push(most);
            }
            depths.sort_by(|a, b| b.total_cmp(a));
            let layer = match factor > 1.0 {
                true => depths[0] * changes as f64 * factor,
                false => depths.iter().take(changes).sum(),
            };
            deepest = deepest.max(layer);
        }
        Some(deepest + line)
    };
    let width = tower.width;
    let depth = depth_at(width)?;
    if !matches!(tower.wall, crate::Wall::Ribs { .. }) {
        return Some((width as f32, depth as f32));
    }
    // The body squared, its rows planned again at that width, then the ribs.
    let side = f64::from(align_ceil((depth * width).sqrt() as f32, line as f32));
    let depth = depth_at(side)?;
    let shape = crate::Shape {
        span: side,
        blocks: depth - line,
        height: ground.height,
        line,
        wall: tower.wall,
        blocks32: (depth - line) as f32,
    };
    let wall = shape
        .wall(0.0, shape.blocks, shape.blocks32, Some(0.0))
        .ok()?;
    let across = |of: fn(&(f64, f64)) -> f64| {
        let (low, high) = (wall.iter().map(of)).fold((f64::MAX, f64::MIN), |(low, high), at| {
            (low.min(at), high.max(at))
        });
        (high - low) as f32
    };
    Some((across(|at| at.0), across(|at| at.1)))
}

/// The tower as estimated before slicing, in mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f64,
    pub depth: f64,
    /// The brim round it.
    pub brim: f64,
    /// How far it is turned ([`TowerSettings::turned`]), in degrees.
    pub turned: f64,
    /// How far a cone round it reaches on the bed from its middle, front
    /// and back, and to the sides; zeros for none.
    pub cone: [f64; 2],
}

/// How far the cone of a tower reaches ([`Size::cone`]).
pub fn cone_reach(width: f64, depth: f64, height: f64, angle: f64) -> [f64; 2] {
    let (radius, scale) = crate::cone_base(width, height, depth, angle);
    [radius, radius / scale]
}

impl Size {
    /// The ground it takes with its corner at `x`, `y`, `margin` mm round
    /// it and its brim (`placed_wipe_tower_footprint`,
    /// `estimated_compacted_wipe_tower_footprint`).
    pub fn outline(&self, (x, y): (f64, f64), margin: f64) -> Polygon {
        let by = self.brim + margin;
        let (left, front) = (-by, -by);
        let (right, back) = (self.width + by, self.depth + by);
        let mut corners = vec![(left, front), (right, front), (right, back), (left, back)];
        let [deep, wide] = self.cone;
        let round = deep > 0.0 && (2.0 * deep > self.depth || 2.0 * wide > self.width);
        if round {
            corners.extend((0..40).map(|step| {
                let (sin, cos) = (f64::from(step) * std::f64::consts::PI / 20.0).sin_cos();
                (
                    self.width / 2.0 + (wide + by) * cos,
                    self.depth / 2.0 + (deep + by) * sin,
                )
            }));
        }
        let (sin, cos) = self.turned.to_radians().sin_cos();
        let on_bed = |(a, b): (f64, f64)| {
            if self.turned == 0.0 {
                return Point2::from_mm(x + a, y + b);
            }
            Point2::from_mm(x + a * cos - b * sin, y + a * sin + b * cos)
        };
        let points: Vec<Point2> = corners.into_iter().map(on_bed).collect();
        match round {
            true => convex_hull(points),
            false => Polygon { points },
        }
    }

    /// The box round [`Self::outline`], as min x, min y, max x, max y.
    pub fn bounds(&self, at: (f64, f64)) -> [f64; 4] {
        let outline = self.outline(at, 0.0);
        crate::bounds((outline.points.iter()).map(|p| (unscaled(p.x), unscaled(p.y))))
    }
}

/// The tower as estimated before slicing; none where the plate has no tower
/// to size (one filament). What the reference checks a plate against before slicing
/// (Print.cpp `wipe_tower_data`, the estimate it falls back on).
pub fn estimated_size(
    settings: &Settings,
    tower: &TowerSettings,
    ground: &Ground,
) -> Result<Option<Size>, ConfigError> {
    Ok(
        footprint(settings, tower, ground)?.map(|(width, depth, brim)| Size {
            width: f64::from(width),
            depth: f64::from(depth),
            brim: f64::from(brim),
            turned: tower.turned,
            cone: cone_of(tower, width, depth, ground.height),
        }),
    )
}

/// [`Size::cone`] of a tower estimated `width` wide and `depth` deep under
/// objects `height` tall (`estimate_wipe_tower_first_layer_outline`).
fn cone_of(tower: &TowerSettings, width: f32, depth: f32, height: f64) -> [f64; 2] {
    match tower.wall {
        crate::Wall::Cone { angle } => {
            cone_reach(f64::from(width), f64::from(depth), height, angle)
        }
        _ => [0.0; 2],
    }
}

fn align_ceil(value: f32, base: f32) -> f32 {
    (value / base).ceil() * base
}

/// The least depth a tower as tall as `height` stands at: Bambu's has a
/// table of its own, 5 mm up to 5 mm tall, the other 20 mm for all up to
/// 100 (WipeTower.cpp `get_limit_depth_by_height`).
fn stands(type1: bool, height: f32) -> f32 {
    if type1 {
        crate::type1::limit_depth(height)
    } else {
        least_depth(f64::from(height)) as f32
    }
}

/// How wide a tower with ribs stands, ribs and all, as a square
/// (WipeTower.cpp `rib_footprint_side`).
fn rib_side(type1: bool, width: f32, depth: f32, rib_width: f32, extra: f32, height: f32) -> f32 {
    if width < 1e-4 || depth < 1e-4 {
        return 0.0;
    }
    let diagonal = (width * width + depth * depth).sqrt();
    let least = stands(type1, height);
    let mut length = diagonal;
    if depth + 1e-4 < least {
        length = length.max(least * 2f32.sqrt());
    }
    length = diagonal.max(length + extra);
    let rib = rib_width.min(width.min(depth) / 2.0);
    let per_side = ((length - diagonal) / 2.0 + rib / 2.0) / 2f32.sqrt();
    width.max(depth) + 2.0 * per_side
}

/// How deep a Bambu Lab tower's blocks are for one purge of each filament
/// (WipeTower.cpp `estimate_tower_blocks_depth`, with no ramming: a
/// two-nozzle printer's goes through `type1`'s).
fn blocks_depth(
    purges: &[f32],
    categories: &[i64],
    width: f32,
    layer: f32,
    pw: f32,
    spacing: f32,
) -> f32 {
    let line = width - 2.0 * pw;
    if purges.is_empty() || line <= 1e-4 {
        return 0.0;
    }
    let area = layer * (pw - layer * (1.0 - std::f32::consts::FRAC_PI_4));
    let gap = pw + (spacing - 1.0) * pw;
    // By category: its depth, its smallest purge and how many it holds.
    let mut blocks: Vec<(i64, f32, f32, usize)> = Vec::new();
    for (purge, category) in purges.iter().zip(categories) {
        let depth = (purge / area / line).ceil() * gap;
        match blocks.iter_mut().find(|block| block.0 == *category) {
            Some(block) => {
                block.1 += depth;
                block.2 = block.2.min(depth);
                block.3 += 1;
            }
            None => blocks.push((*category, depth, depth, 1)),
        }
    }
    blocks.sort_by_key(|block| block.0);
    let mut depth = pw;
    for (_, sum, least, count) in blocks {
        depth += if count == purges.len() {
            sum - least
        } else {
            sum
        };
    }
    depth
}

/// What one filament takes of its band of the printer's own tower, as
/// estimated before slicing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Share {
    category: i32,
    /// What it lays down when it is taken up, and what its ram lays when
    /// it is put away, in mm³; 0 for no ram.
    purge: f32,
    ram: f32,
    /// How wide its ramming lines are, in mm, and how far apart over that.
    ram_line: f32,
    ram_step: f32,
}

/// The bands of a tower with one to each kind of material, as estimated
/// before slicing (WipeTowerEstimate.cpp, its `type2_bands`).
#[derive(Clone, Debug, PartialEq)]
struct Bands {
    shares: Vec<Share>,
    line: f32,
    extra_flow: f32,
}

impl Bands {
    /// None where the tower has no bands.
    fn of(
        settings: &Settings,
        tower: &TowerSettings,
        ground: &Ground,
    ) -> Result<Option<Self>, ConfigError> {
        if !tower.material_blocks {
            return Ok(None);
        }
        let line = tower.nozzle_diameter as f32 * 1.25;
        let filaments = &ground.filaments;
        let rams = settings
            .texts("filament_ramming_parameters")
            .unwrap_or_default();
        let mut shares = Vec::with_capacity(filaments.len());
        for new in filaments {
            let mut share = Share {
                category: tower.kind(*new).category,
                purge: tower.prime_volume as f32,
                ram: 0.0,
                ram_line: line * tower.ram_width as f32,
                ram_step: 1.0,
            };
            if tower.purge_in_tower {
                // The largest flush into it from any other of them.
                let least = (tower.minimal_purge.get(*new))
                    .or(tower.minimal_purge.first())
                    .map_or(0.0, |least| *least as f32);
                share.purge = (filaments.iter())
                    .filter(|old| *old != new)
                    .filter_map(|old| tower.flush_in(*old, *new, 0, tower.filaments))
                    .map(|volume| (volume * tower.flush_multiplier) as f32)
                    .fold(least, f32::max);
            }
            if tower.single_nozzle {
                // "<width %> <step %> <speed for each quarter second>...".
                let own = rams.get(*new).or(rams.first());
                if let Some(own) = own.filter(|_| tower.printer_ramming) {
                    let mut numbers = Vec::new();
                    let plain = own.trim_matches('"');
                    let plain = plain.split('|').next().unwrap_or_default();
                    for word in plain.split_whitespace() {
                        numbers.push(word.parse::<f32>().map_err(|_| ConfigError::BadValue {
                            key: "filament_ramming_parameters".to_owned(),
                            found: own.clone(),
                            expected: "numbers",
                        })?);
                    }
                    share.ram_line = line * numbers.first().copied().unwrap_or(100.0) / 100.0;
                    share.ram_step = numbers.get(1).copied().unwrap_or(100.0) / 100.0;
                    share.ram = 0.25 * numbers.iter().skip(2).sum::<f32>();
                }
            } else {
                let own = tower.ramming.get(*new).or(tower.ramming.first());
                share.ram = own.copied().flatten().map_or(0.0, |ram| ram.volume as f32);
            }
            if ground.purge_factor > 1.0 + 1e-9 {
                let grown = |volume: f32| (f64::from(volume) * ground.purge_factor) as f32;
                (share.purge, share.ram) = (grown(share.purge), grown(share.ram));
            }
            shares.push(share);
        }
        let kinds = |share: &Share| share.category != shares[0].category;
        Ok(shares.iter().any(kinds).then_some(Self {
            line,
            extra_flow: tower.extra_flow as f32,
            shares,
        }))
    }

    /// How deep the tower is at `width` (WipeTower.cpp
    /// `estimate_tower_blocks_depth` with `type2`): each band its
    /// filaments' purges on rows of their own and their rams, once each,
    /// with a row to spare.
    fn depth(&self, width: f32, layer: f32, spacing: f32) -> f32 {
        let line = self.line;
        let area = |w: f32| layer * (w - layer * (1.0 - std::f32::consts::FRAC_PI_4));
        // By category: its depth, how many filaments, and the least any
        // of them takes twice.
        let mut bands: std::collections::BTreeMap<i32, (f32, usize, f32)> =
            std::collections::BTreeMap::new();
        for share in &self.shares {
            let row = width - line - 2.0 * share.ram_line;
            if row <= 1e-4 || area(line) <= 1e-4 || area(share.ram_line) <= 1e-4 {
                return 0.0;
            }
            let length = (share.purge / area(line) / self.extra_flow).max(0.0);
            let purge = ((length / row).floor() + 1.0) * line * self.extra_flow * spacing.max(1.0);
            let ram = if share.ram > 1e-4 {
                (share.ram / area(share.ram_line) / row).ceil().max(1.0)
                    * share.ram_line
                    * share.ram_step
                    * spacing
            } else {
                0.0
            };
            let band = bands
                .entry(share.category)
                .or_insert((0.0, 0, f32::INFINITY));
            band.0 += purge + ram;
            band.1 += 1;
            band.2 = band.2.min(purge.min(ram));
        }
        // The guard at the back of each band, and a row.
        let flow = self.extra_flow.max(1.0);
        let spare = (line * flow - 0.5 * line).max(0.0) + line * flow * spacing.max(1.0);
        bands
            .values()
            .fold(line, |depth, (band, filaments, least)| {
                // One that holds every filament but one never has every
                // purge and every ram on one layer.
                let twice = if filaments + 1 == self.shares.len() {
                    *least
                } else {
                    0.0
                };
                depth + band - twice + spare
            })
    }
}

/// What one nozzle's tower purges at most in a layer, as estimated
/// before slicing (WipeTower2.cpp `estimate_semm_flush_volume`): each
/// filament's largest flush to another, times the multiplier and at
/// least its least purge, summed, scaled to the filaments in use, and
/// cut to six tenths ("it's overshooting a bit").
fn semm_flush_volume(tower: &TowerSettings, count: usize) -> f32 {
    let matrix = &tower.flush_matrix;
    let n = ((matrix.len() as f64).sqrt() + 1e-9) as usize;
    if n == 0 {
        return 0.0;
    }
    let mut most = 0.0f32;
    for from in 0..n {
        let mut row = f32::MIN;
        for to in 0..n {
            let least = (tower.minimal_purge.get(to))
                .or(tower.minimal_purge.first())
                .copied()
                .unwrap_or(15.0) as f32;
            let volume = (matrix[from * n + to] as f32 * tower.flush_multiplier as f32).max(least);
            row = row.max(volume);
        }
        most += row;
    }
    most * count as f32 / n as f32 * 0.6
}

/// The box the tower may stand in: the bed, or on a printer of two
/// nozzles that each reach a strip of it the other does not (H2D, H2C,
/// X2D: `extruder_printable_area`), the part both reach, as every nozzle
/// purges into the tower (PartPlate.cpp `prime_tower_placement_box`, with
/// ExtruderAreas.cpp `compute_extruder_areas`). `bed` is min x, min y, max
/// x, max y in mm.
pub fn placement_box(settings: &Settings, bed: [f64; 4]) -> Result<[f64; 4], ClipError> {
    if settings.texts("nozzle_diameter").map_or(0, <[String]>::len) < 2 {
        return Ok(bed);
    }
    let point = |text: &str| -> Option<Point2> {
        let (x, y) = text.trim().split_once('x')?;
        Some(Point2::from_mm(
            x.trim().parse().ok()?,
            y.trim().parse().ok()?,
        ))
    };
    // Counter-clockwise, as the reference makes them.
    let region = |points: Vec<Point2>| {
        let mut contour = Polygon { points };
        if contour.signed_area_mm2() < 0.0 {
            contour.points.reverse();
        }
        ExPolygon {
            contour,
            holes: Vec::new(),
        }
    };
    let mut areas: Vec<Vec<Point2>> = (settings
        .texts("extruder_printable_area")
        .unwrap_or_default()
        .iter())
    .flat_map(|text| text.split('#'))
    .map(|text| text.split(',').filter_map(point).collect::<Vec<_>>())
    .filter(|area| !area.is_empty())
    .collect();
    // One entry of two rectangles is the two nozzles' areas
    // (`split_merged_extruder_areas`).
    if areas.len() == 1 && areas[0].len() == 8 {
        let second = areas[0].split_off(4);
        areas.push(second);
    }
    let printable_bed: Vec<Point2> = (settings.texts("printable_area").unwrap_or_default().iter())
        .filter_map(|text| point(text))
        .collect();
    if areas.len() < 2 || printable_bed.len() < 3 {
        return Ok(bed);
    }
    // A missing or degenerate area is the whole bed.
    let printable: Vec<ExPolygon> = (areas.into_iter())
        .map(|area| {
            region(if area.len() >= 3 {
                area
            } else {
                printable_bed.clone()
            })
        })
        .collect();
    let mut shared = vec![printable[0].clone()];
    for area in &printable[1..] {
        shared = edge_clip::intersection(&shared, std::slice::from_ref(area))?;
    }
    // A strip only one nozzle reaches, slivers of rounding left out.
    let mut exclusive = false;
    for (e, area) in printable.iter().enumerate() {
        let others: Vec<ExPolygon> = (printable.iter().enumerate())
            .filter(|(o, _)| *o != e)
            .map(|(_, area)| area.clone())
            .collect();
        let strip =
            edge_clip::difference(std::slice::from_ref(area), &edge_clip::union_ex(&others)?)?;
        let size: f64 = (strip.iter())
            .map(|region| {
                region.contour.signed_area_mm2().abs()
                    - region
                        .holes
                        .iter()
                        .map(|h| h.signed_area_mm2().abs())
                        .sum::<f64>()
            })
            .sum();
        exclusive |= size >= 1e-4;
    }
    let points = || {
        shared
            .iter()
            .flat_map(|region| region.contour.points.iter())
    };
    if !exclusive || points().next().is_none() {
        return Ok(bed);
    }
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in points() {
        let (x, y) = (unscaled(p.x), unscaled(p.y));
        lo = [lo[0].min(x), lo[1].min(y)];
        hi = [hi[0].max(x), hi[1].max(y)];
    }
    let lo = [bed[0].max(lo[0]), bed[1].max(lo[1])];
    let hi = [bed[2].min(hi[0]), bed[3].min(hi[1])];
    Ok(if lo[0] < hi[0] && lo[1] < hi[1] {
        [lo[0], lo[1], hi[0], hi[1]]
    } else {
        bed
    })
}

/// The place for the tower, when the one saved does not fit; none where
/// it does (`PartPlate::estimate_wipe_tower_polygon`).
/// `obstacles` gives each object's outline
/// on the bed, with its brim and a millimetre round it
/// (`PartPlate::wipe_tower_obstacles`), asked for only when the tower
/// is to be moved. `skirt` is how far out the skirt goes that is laid round
/// it all: the reference forgets it, and puts it off a round bed. On a printer of two nozzles the bed is the part both
/// reach ([`placement_box`]).
pub fn relocate(
    settings: &Settings,
    tower: &TowerSettings,
    ground: &Ground,
    skirt: f64,
    obstacles: impl FnOnce() -> Result<Vec<Polygon>, ClipError>,
) -> Result<Option<Moved>, PlaceError> {
    if !tower.enabled {
        return Ok(None);
    }
    let Some(takes) = Takes::of(settings, tower, ground)? else {
        return Ok(None);
    };
    place(settings, tower, ground.bed, skirt, &takes, obstacles)
}

/// Where the corner of a tower may be, so that [`relocate`] leaves it there:
/// min x, min y, max x, max y in mm, the edge of a bed that is no box apart.
#[derive(Clone, Debug)]
pub struct Room {
    pub corner: [f64; 4],
    reach: [f64; 4],
    edge: Option<BedEdge>,
    margin: f64,
}

/// A hair more than the bed's margin, for a place that is written rounded.
const HAIR: f64 = 0.01;

/// The [`Room`] a tower has, which one moved by hand is held in
/// (Selection.cpp `translate`, the wipe tower); none for a plate without one.
/// The reference takes the corner for the least the tower covers, so its brim
/// could be put over the bed's left and front edge; here all of it stays on.
pub fn room(
    settings: &Settings,
    tower: &TowerSettings,
    ground: &Ground,
    skirt: f64,
) -> Result<Option<Room>, PlaceError> {
    if !tower.enabled {
        return Ok(None);
    }
    let Some(takes) = Takes::of(settings, tower, ground)? else {
        return Ok(None);
    };
    let [left, front, right, back] = placement_box(settings, ground.bed)?;
    let margin = f64::from(MARGIN) + HAIR;
    let [x0, y0, x1, y1] = takes.reach;
    let (x, y) = (left + margin - x0, front + margin - y0);
    Ok(Some(Room {
        corner: [
            x,
            y,
            (right - margin - x1).max(x),
            (back - margin - y1).max(y),
        ],
        reach: takes.reach,
        edge: BedEdge::of(settings),
        margin: margin + skirt,
    }))
}

impl Room {
    /// The place nearest `at` for the corner, to a thousandth of a mm.
    pub fn hold(&self, at: [f64; 2]) -> [f64; 2] {
        let mut held: [f64; 2] =
            std::array::from_fn(|axis| at[axis].clamp(self.corner[axis], self.corner[axis + 2]));
        if let Some(edge) = &self.edge {
            let stands = std::array::from_fn(|side| self.reach[side] + held[side % 2]);
            let by = edge.pull_in(stands, self.margin);
            held = [held[0] + by[0], held[1] + by[1]];
        }
        held.map(|value| (value * 1e3).round() / 1e3)
    }
}

impl Takes {
    /// What a tower takes as it is reckoned before slicing.
    fn of(
        settings: &Settings,
        tower: &TowerSettings,
        ground: &Ground,
    ) -> Result<Option<Self>, PlaceError> {
        let Some((w, depth, brim)) = footprint(settings, tower, ground)? else {
            return Ok(None);
        };
        // Nor may the nozzle leave the bed where it scrapes on its side.
        let brim = brim.max(crate::type1::scrape_reach(settings)? as f32);
        let size = Size {
            width: f64::from(w),
            depth: f64::from(depth),
            brim: f64::from(brim),
            turned: tower.turned,
            cone: cone_of(tower, w, depth, ground.height),
        };
        let box_of = (tower.turned == 0.0 && size.cone == [0.0; 2]).then_some([w, depth, brim]);
        Ok(Some(Self {
            reach: size.bounds((0.0, 0.0)),
            shape: size.outline((0.0, 0.0), 0.0).points,
            box_of,
        }))
    }
}

/// The place for a tower that came out larger than it was estimated
/// ([`relocate`]) and does not fit the bed where it was put; none where it
/// does. The estimate knows neither how a picture's or a gradient's
/// filaments go from layer to layer nor how a layer's flush comes out, and
/// a tower twice as deep hung over a round bed's edge. The reference leaves
/// it there.
pub fn relocate_laid(
    settings: &Settings,
    tower: &TowerSettings,
    laid: &crate::Tower,
    bed: [f64; 4],
    skirt: f64,
    obstacles: impl FnOnce() -> Result<Vec<Polygon>, ClipError>,
) -> Result<Option<Moved>, PlaceError> {
    let (Some(ground), Some(corners)) = (laid.footprint, &laid.corners) else {
        return Ok(None);
    };
    // Judged by the middles of its outermost lines, as the bed is.
    let edge = BedEdge::of(settings);
    let over = |p: &Point2| {
        let (x, y) = (unscaled(p.x), unscaled(p.y));
        let [left, front, right, back] = bed;
        x < left
            || y < front
            || x > right
            || y > back
            || (edge.as_ref()).is_some_and(|edge| edge.within([x, y]) < skirt)
    };
    if !corners.points.iter().any(over) {
        return Ok(None);
    }
    let scrape = crate::type1::scrape_reach(settings)?;
    let ground = [
        ground[0] - scrape,
        ground[1] - scrape,
        ground[2] + scrape,
        ground[3] + scrape,
    ];
    let [x0, y0, x1, y1] = [
        ground[0] - tower.x,
        ground[1] - tower.y,
        ground[2] - tower.x,
        ground[3] - tower.y,
    ];
    let takes = Takes {
        reach: [x0, y0, x1, y1],
        shape: [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
            .map(|(x, y)| Point2::from_mm(x, y))
            .to_vec(),
        box_of: None,
    };
    place(settings, tower, bed, skirt, &takes, obstacles)
}

/// What ground a tower takes, by its corner.
struct Takes {
    /// The box round it, as min x, min y, max x, max y.
    reach: [f64; 4],
    shape: Vec<Point2>,
    /// Width, depth and brim of one that is a box square to the bed.
    box_of: Option<[f32; 3]>,
}

fn place(
    settings: &Settings,
    tower: &TowerSettings,
    bed: [f64; 4],
    skirt: f64,
    takes: &Takes,
    obstacles: impl FnOnce() -> Result<Vec<Polygon>, ClipError>,
) -> Result<Option<Moved>, PlaceError> {
    let [bx0, by0, bx1, by1] = placement_box(settings, bed)?.map(|value| value as f32);
    // How far it reaches each way from its corner, which it is turned about
    // (`wipe_tower_rotated_extents`), and where the corner may go to be
    // `margin` mm inside the bed.
    let reach = takes.reach;
    let within = |margin: f32| {
        if let Some([w, depth, brim]) = takes.box_of {
            let margin = margin + brim;
            return [
                bx0 + margin,
                by0 + margin,
                bx1 - w - margin,
                by1 - depth - margin,
            ];
        }
        let margin = f64::from(margin);
        [
            bx0 + (margin - reach[0]) as f32,
            by0 + (margin - reach[1]) as f32,
            bx1 - (margin + reach[2]) as f32,
            by1 - (margin + reach[3]) as f32,
        ]
    };
    let [x_lo, y_lo, x_hi, y_hi] = within(MARGIN);
    let (x_hi, y_hi) = (x_hi.max(x_lo), y_hi.max(y_lo));
    let [mut x_lo_c, mut y_lo_c, mut x_hi_c, mut y_hi_c] = within(AUTO_MARGIN);
    if x_lo_c > x_hi_c {
        (x_lo_c, x_hi_c) = (x_lo, x_hi);
    }
    if y_lo_c > y_hi_c {
        (y_lo_c, y_hi_c) = (y_lo, y_hi);
    }
    let (saved_x, saved_y) = (tower.x as f32, tower.y as f32);
    let replace_x = saved_x < x_lo - TOLERANCE || saved_x > x_hi + TOLERANCE;
    let replace_y = saved_y < y_lo - TOLERANCE || saved_y > y_hi + TOLERANCE;
    let mut x = if replace_x {
        saved_x.clamp(x_lo_c, x_hi_c)
    } else {
        saved_x.clamp(x_lo, x_hi)
    };
    let mut y = if replace_y {
        saved_y.clamp(y_lo_c, y_hi_c)
    } else {
        saved_y.clamp(y_lo, y_hi)
    };
    // The box still allows corners that a round bed does not have, nor one
    // with corners cut off. The reference pulls the tower in from them last,
    // onto an object where one stands in its way; here the search for free
    // ground knows of the edge.
    let edge = BedEdge::of(settings);
    let margin_there = f64::from(MARGIN) + skirt;
    let mut pulled_in = false;
    if let Some(edge) = &edge {
        let corner = [f64::from(x), f64::from(y)];
        let stands = [0, 1, 2, 3].map(|side| reach[side] + corner[side % 2]);
        let by = edge.pull_in(stands, margin_there);
        pulled_in = by != [0.0; 2];
        x += by[0] as f32;
        y += by[1] as f32;
    }
    let mut onto_objects = false;
    if replace_x || replace_y || pulled_in {
        let mut obstacles = obstacles()?;
        if let Some(edge) = &edge {
            // A hair less, or a place at the edge is none.
            obstacles.extend(edge.beyond(margin_there - 1e-3));
        }
        // Clear of every object where there is room: the place found, or
        // the clear one nearest the saved place.
        let shape = &takes.shape;
        let at = |x: f32, y: f32| Point2::from_mm(f64::from(x), f64::from(y));
        let placed = at(x, y);
        if nearest_clear([placed, placed], shape, &obstacles, placed)?.is_none() {
            let saved = at(saved_x, saved_y);
            let clear = match nearest_clear(
                [at(x_lo_c, y_lo_c), at(x_hi_c, y_hi_c)],
                shape,
                &obstacles,
                saved,
            )? {
                Some(clear) => Some(clear),
                None => nearest_clear([at(x_lo, y_lo), at(x_hi, y_hi)], shape, &obstacles, saved)?,
            };
            match clear {
                Some(clear) => {
                    x = unscaled(clear.x) as f32;
                    y = unscaled(clear.y) as f32;
                }
                None => onto_objects = true,
            }
        }
    }
    if x == saved_x && y == saved_y {
        return Ok(None);
    }
    Ok(Some(Moved {
        x: f64::from(x),
        y: f64::from(y),
        onto_objects,
    }))
}

/// What can go wrong placing the tower.
#[derive(Debug, thiserror::Error)]
pub enum PlaceError {
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Clip(#[from] ClipError),
}

/// Of the places for the tower's corner inside `bounds` (two corners),
/// the one nearest `target` where `shape`, set there, meets none of
/// `obstacles`, each taken as its convex hull; none where every one does
/// (WipeTowerEstimate.cpp `nearest_clear_wipe_tower_anchor`).
fn nearest_clear(
    bounds: [Point2; 2],
    shape: &[Point2],
    obstacles: &[Polygon],
    target: Point2,
) -> Result<Option<Point2>, ClipError> {
    let tower = convex_hull(shape.iter().copied());
    // The corners that put the tower on a convex obstacle: the hull of
    // the differences of their corners.
    let blocked: Vec<ExPolygon> = obstacles
        .iter()
        .map(|obstacle| {
            let points = obstacle.points.iter().flat_map(|o| {
                tower.points.iter().map(move |f| Point2 {
                    x: o.x - f.x,
                    y: o.y - f.y,
                })
            });
            ExPolygon {
                contour: convex_hull(points),
                holes: Vec::new(),
            }
        })
        .filter(|blocked| blocked.contour.points.len() >= 3)
        .collect();
    // Grown by a hair, so bounds pinned to one coordinate still have an area.
    let hair = scaled(1e-4).max(1);
    let (low, high) = (bounds[0], bounds[1]);
    let area = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 {
                    x: low.x - hair,
                    y: low.y - hair,
                },
                Point2 {
                    x: high.x + hair,
                    y: low.y - hair,
                },
                Point2 {
                    x: high.x + hair,
                    y: high.y + hair,
                },
                Point2 {
                    x: low.x - hair,
                    y: high.y + hair,
                },
            ],
        },
        holes: Vec::new(),
    };
    let clear = edge_clip::difference(&[area], &blocked)?;
    let mut nearest: Option<(f64, Point2)> = None;
    for region in &clear {
        if inside(region, target) {
            return Ok(Some(target));
        }
        for ring in region.rings() {
            let count = ring.points.len();
            for index in 0..count {
                let (a, b) = (ring.points[index], ring.points[(index + 1) % count]);
                let closest = closest_on(a, b, target);
                let distance = ((closest.x - target.x) as f64).hypot((closest.y - target.y) as f64);
                if nearest.is_none_or(|(least, _)| distance < least) {
                    nearest = Some((distance, closest));
                }
            }
        }
    }
    Ok(nearest.map(|(_, point)| point))
}

/// The point of the segment from `a` to `b` nearest `p`.
fn closest_on(a: Point2, b: Point2, p: Point2) -> Point2 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let length = dx * dx + dy * dy;
    if length == 0.0 {
        return a;
    }
    let t = ((((p.x - a.x) as f64) * dx + ((p.y - a.y) as f64) * dy) / length).clamp(0.0, 1.0);
    Point2 {
        x: a.x + (t * dx).round() as i64,
        y: a.y + (t * dy).round() as i64,
    }
}

/// Whether `p` is inside the region, on its edge included.
fn inside(region: &ExPolygon, p: Point2) -> bool {
    let crossings = |ring: &Polygon| {
        let count = ring.points.len();
        let mut odd = false;
        for index in 0..count {
            let (a, b) = (ring.points[index], ring.points[(index + 1) % count]);
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < x {
                    odd = !odd;
                }
            }
            if closest_on(a, b, p) == p {
                return true;
            }
        }
        odd
    };
    crossings(&region.contour)
        && !region.holes.iter().any(|hole| {
            let count = hole.points.len();
            (0..count).all(|index| {
                closest_on(hole.points[index], hole.points[(index + 1) % count], p) != p
            }) && crossings(hole)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground() -> Ground {
        Ground {
            bed: [0.0, 0.0, 256.0, 256.0],
            filaments: vec![0, 1],
            nozzles: Vec::new(),
            layer_height: 0.2,
            first_layer_height: 0.2,
            height: 6.0,
            purge_factor: 1.0,
        }
    }

    fn square(x: f64, y: f64, side: f64) -> Polygon {
        Polygon {
            points: [(x, y), (x + side, y), (x + side, y + side), (x, y + side)]
                .map(|(x, y)| Point2::from_mm(x, y))
                .to_vec(),
        }
    }

    fn tower(json: &str) -> (Settings, TowerSettings) {
        let settings = Settings::from_json(json).unwrap();
        let tower = TowerSettings::from_settings(&settings, 0).unwrap();
        (settings, tower)
    }

    #[test]
    fn a_tower_that_fits_stays_where_it_was_put() {
        let (settings, tower) = tower(
            r#"{"enable_prime_tower": "1", "prime_tower_width": "35", "wipe_tower_x": ["15"],
                "wipe_tower_y": ["220"], "single_extruder_multi_material": "1",
                "purge_in_prime_tower": "0", "wipe_tower_wall_type": "rib"}"#,
        );
        assert_eq!(
            relocate(&settings, &tower, &ground(), 0.0, || Ok(Vec::new())).unwrap(),
            None
        );
    }

    #[test]
    fn the_estimate_has_a_band_for_each_kind() {
        // What the reference reserves for a U1 plate of PLA and PETG by
        // turns on tools that ram, with material blocks: "wipe tower clamped
        // to ..., size {30, 50.2}". Without them three changes, each a row
        // of ram and 18 that purge, 0.6 mm apart, and the wall's line.
        let depth = |blocks: &str| {
            let (settings, tower) = tower(&format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_width": "30", "prime_volume": "45",
                    "single_extruder_multi_material": "0", "purge_in_prime_tower": "0",
                    "nozzle_diameter": ["0.4", "0.4", "0.4", "0.4"],
                    "filament_diameter": ["1.75", "1.75", "1.75", "1.75"],
                    "filament_type": ["PLA", "PETG", "PLA", "PETG"],
                    "filament_multitool_ramming": ["1", "1", "1", "1"],
                    "filament_multitool_ramming_volume": ["0.5", "0.5", "0.5", "0.5"],
                    "filament_multitool_ramming_flow": ["20", "20", "20", "20"],
                    "wipe_tower_extra_spacing": "120%",
                    "wipe_tower_material_blocks": "{blocks}",
                    "wipe_tower_wall_type": "rectangle"}}"#
            ));
            let ground = Ground {
                filaments: vec![0, 1, 2, 3],
                height: 8.0,
                ..ground()
            };
            estimated_size(&settings, &tower, &ground)
                .unwrap()
                .unwrap()
                .depth
        };
        assert!((depth("1") - 50.2).abs() < 1e-3, "{}", depth("1"));
        assert!((depth("0") - 34.7).abs() < 1e-3, "{}", depth("0"));
    }

    #[test]
    fn the_estimate_holds_a_least_purge_for_each_change() {
        // WipeTowerEstimate.cpp: one filament fewer than the plate prints
        // in, each purging the larger of prime_volume and the largest of
        // their least purges, 200 mm³ in rows 32.5 mm long at 0.2 mm: 68 of
        // them and the wall's line. On a printer of two nozzles as many as
        // there are filaments, spread over the tower, where that is more.
        let depth = |nozzles: &str| {
            let (settings, tower) = tower(&format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_width": "35", "prime_volume": "45",
                    "single_extruder_multi_material": "0", "nozzle_diameter": [{nozzles}],
                    "wipe_tower_wall_type": "rectangle",
                    "filament_minimal_purge_on_wipe_tower": ["15", "200"]}}"#
            ));
            estimated_size(&settings, &tower, &ground())
                .unwrap()
                .unwrap()
                .depth
        };
        let rows = 68.0 * 0.5 + 0.5;
        assert!(
            (depth(r#""0.4""#) - rows).abs() < 1e-4,
            "{}",
            depth(r#""0.4""#)
        );
        assert!((depth(r#""0.4", "0.4""#) - 400.0 / 7.0).abs() < 1e-4);
        assert!((depth(r#""0.4", "0.4", "0.4", "0.4""#) - rows).abs() < 1e-4);
    }

    #[test]
    fn a_square_ribs_brim_reaches_past_its_corner() {
        let size = |rounded: &str| {
            let (settings, tower) = tower(&format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_width": "35", "prime_volume": "45",
                    "single_extruder_multi_material": "0", "nozzle_diameter": ["0.4"],
                    "prime_tower_brim_width": "4", "wipe_tower_rib_width": "8",
                    "wipe_tower_wall_type": "rib", "wipe_tower_fillet_wall": "{rounded}"}}"#
            ));
            estimated_size(&settings, &tower, &ground())
                .unwrap()
                .unwrap()
        };
        let (square, round) = (size("0"), size("1"));
        assert!((square.brim / round.brim - 2f64.sqrt()).abs() < 1e-6);
        // Purged in rows 32.5 mm long the body is 8 mm deep; made square it
        // is 17 mm wide, and its ribs reach past that to both sides.
        for size in [square, round] {
            assert!((size.width - size.depth).abs() < 1.5, "{size:?}");
            assert!(size.width > 17.0 + 4.0 && size.width < 40.0, "{size:?}");
        }
    }

    #[test]
    fn a_run_in_from_outside_is_given_room() {
        let brim = |more: &str| {
            let (settings, tower) = tower(&format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_brim_width": "3",
                    "nozzle_diameter": ["0.4"], "filament_type": ["PLA", "PETG"],
                    "filament_tower_interface_pre_extrusion_dist": ["10", "12"]{more}}}"#
            ));
            let size = estimated_size(&settings, &tower, &ground()).unwrap();
            size.unwrap().brim
        };
        let run_in = r#", "wipe_tower_interface_run_in": "1""#;
        assert!(brim("") < 4.0);
        assert_eq!(brim(run_in), 12.25);
        // Not where it cannot be: the wall closed.
        assert!(brim(&format!(r#"{run_in}, "wipe_tower_wall_gap": "0""#)) < 4.0);
        // On Bambu's tower too, by the material; and by the nozzle on a
        // printer with several, with its own interface switch on or not.
        let bambus = format!(r#"{run_in}, "wipe_tower_type": "type1""#);
        assert_eq!(brim(&bambus), 12.25);
        let by_nozzle = format!(r#"{bambus}, "wipe_tower_run_in_trigger": "nozzle_change""#);
        assert!(brim(&by_nozzle) < 4.0);
    }

    #[test]
    fn a_bambu_tower_is_sized_for_the_changes_that_join_a_layer() {
        // Two objects of two filaments each at 0.2 and 0.12 mm: two changes
        // on one layer of the tower. What the reference reserves on an X1C
        // and an H2D ("Mixed layer heights: prime tower estimated ...").
        let size = |json: &str| {
            let (settings, tower) = tower(json);
            let ground = Ground {
                layer_height: 0.12,
                purge_factor: 2.0,
                ..ground()
            };
            estimated_size(&settings, &tower, &ground).unwrap().unwrap()
        };
        let Size { width, depth, .. } = size(
            r#"{"enable_prime_tower": "1", "prime_tower_infill_gap": "150%",
                "printer_model": "Bambu Lab X1 Carbon",
                "prime_tower_width": "35", "nozzle_diameter": ["0.4"],
                "single_extruder_multi_material": "1", "purge_in_prime_tower": "0",
                "wipe_tower_wall_type": "rib", "filament_type": ["PLA", "PLA"]}"#,
        );
        assert!((width - 41.1569).abs() < 1e-3, "{width}");
        assert!((depth - 41.1569).abs() < 1e-3, "{depth}");
        let Size { width, depth, .. } = size(
            r#"{"enable_prime_tower": "1", "prime_tower_infill_gap": "150%",
                "printer_model": "Bambu Lab H2D",
                "prime_tower_width": "60", "nozzle_diameter": ["0.4", "0.4"],
                "single_extruder_multi_material": "0", "purge_in_prime_tower": "0",
                "filament_map": ["2", "2"], "wipe_tower_wall_type": "rectangle",
                "filament_type": ["PLA", "PLA"]}"#,
        );
        assert!((width - 60.0).abs() < 1e-3, "{width}");
        assert!((depth - 22.25).abs() < 1e-3, "{depth}");
    }

    #[test]
    fn a_turned_or_coned_tower_is_placed_by_what_it_covers() {
        let plain = Size {
            width: 30.0,
            depth: 20.0,
            brim: 3.0,
            turned: 0.0,
            cone: [0.0; 2],
        };
        assert_eq!(plain.bounds((10.0, 10.0)), [7.0, 7.0, 43.0, 33.0]);
        // A quarter turn puts it on the left of its corner.
        let turned = Size {
            turned: 90.0,
            ..plain
        };
        let own = turned.bounds((50.0, 10.0));
        for (own, by_hand) in own.iter().zip([27.0, 7.0, 53.0, 43.0]) {
            assert!((own - by_hand).abs() < 1e-5, "{own} {by_hand}");
        }
        // A cone reaching 26.8 mm front and back.
        let cone = Size {
            cone: [26.8, 9.5],
            ..plain
        };
        let own = cone.bounds((0.0, 0.0));
        for (own, by_hand) in own.iter().zip([-3.0, 10.0 - 29.8, 33.0, 10.0 + 29.8]) {
            assert!((own - by_hand).abs() < 1e-5, "{own} {by_hand}");
        }

        // At its corner in the bed's left a turned one is off the bed, and
        // is moved in, where the same one square to the bed stays.
        let read = |angle: &str| {
            tower(&format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_width": "35",
                    "wipe_tower_x": ["15"], "wipe_tower_y": ["100"], "prime_volume": "45",
                    "filament_diameter": ["1.75", "1.75"], "nozzle_diameter": ["0.4"],
                    "prime_tower_brim_width": "3", "wipe_tower_rotation_angle": "{angle}"}}"#
            ))
        };
        let (settings, square) = read("0");
        let place = |settings: &Settings, tower: &TowerSettings| {
            relocate(settings, tower, &ground(), 0.0, || Ok(Vec::new())).unwrap()
        };
        assert_eq!(place(&settings, &square), None);
        let (settings, turned) = read("90");
        let moved = place(&settings, &turned).unwrap();
        let size = (estimated_size(&settings, &turned, &ground()).unwrap()).unwrap();
        let [left, _, _, _] = size.bounds((moved.x, moved.y));
        assert!((left - f64::from(AUTO_MARGIN)).abs() < 1e-3, "{left}");
    }

    #[test]
    fn a_tower_made_deeper_by_its_flush_is_moved_onto_the_bed() {
        // The Centauri Carbon's twotone cube purging in the tower with the
        // flush from filament 1 to 2 doubled and the multiplier at 0.5:
        // the reference moves it from 15, 220 to 15, 192.194.
        let json = r#"{"enable_prime_tower": "1", "prime_tower_width": "35", "wipe_tower_x": ["15"],
            "wipe_tower_y": ["220"], "single_extruder_multi_material": "1",
            "purge_in_prime_tower": "1", "wipe_tower_wall_type": "rib", "wipe_tower_rib_width": "8",
            "wipe_tower_extra_rib_length": "0", "flush_volumes_matrix": ["0", "836", "228", "0"],
            "flush_multiplier": "0.5", "filament_minimal_purge_on_wipe_tower": ["15", "15"],
            "prime_tower_brim_width": "3", "nozzle_diameter": ["0.4"], "prime_volume": "45"}"#;
        let (settings, tower) = tower(json);
        let moved = relocate(&settings, &tower, &ground(), 0.0, || Ok(Vec::new()))
            .unwrap()
            .unwrap();
        assert_eq!(moved.x, 15.0);
        assert!((moved.y - 192.194).abs() < 1e-3, "{moved:?}");
        // An object where it would go: the nearest clear place.
        let moved = relocate(&settings, &tower, &ground(), 0.0, || {
            Ok(vec![square(0.0, 150.0, 100.0)])
        })
        .unwrap()
        .unwrap();
        assert!(moved.x > 100.0 && !moved.onto_objects, "{moved:?}");
    }

    #[test]
    fn a_tower_laid_deeper_than_reckoned_is_moved_onto_the_bed() {
        let round: Vec<String> = (0..72)
            .map(|step| {
                let (sin, cos) = (f64::from(step) * 5.0).to_radians().sin_cos();
                format!("\"{:.4}x{:.4}\"", 130.0 * cos, 130.0 * sin)
            })
            .collect();
        let json = |bed: &str| {
            format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_width": "60",
                    "wipe_tower_x": ["-100"], "wipe_tower_y": ["20"],
                    "nozzle_diameter": ["0.4"], "printable_area": [{bed}]}}"#
            )
        };
        let bed = [-130.0, -130.0, 130.0, 130.0];
        // 60 mm wide and `deep` with a brim of 3 mm, laid where it was put.
        let laid = |at: (f64, f64), deep: f64| {
            let (x, y) = (at.0 - 3.0, at.1 - 3.0);
            let (right, back) = (at.0 + 63.0, at.1 + deep + 3.0);
            crate::Tower {
                footprint: Some([x, y, right, back]),
                corners: Some(Polygon {
                    points: [(x, y), (right, y), (right, back), (x, back)]
                        .map(|(x, y)| Point2::from_mm(x, y))
                        .to_vec(),
                }),
                ..crate::Tower::default()
            }
        };
        let moved = |json: &str, deep: f64, obstacles: Vec<Polygon>| {
            let (settings, tower) = tower(json);
            let laid = laid((tower.x, tower.y), deep);
            relocate_laid(&settings, &tower, &laid, bed, 0.0, || Ok(obstacles)).unwrap()
        };
        let square_bed = json(r#""-130x-130", "130x-130", "130x130", "-130x130""#);
        assert_eq!(moved(&square_bed, 100.0, Vec::new()), None);
        // 23 mm over the back: 15 mm and its brim inside it.
        let there = moved(&square_bed, 130.0, Vec::new()).unwrap();
        assert!((there.x + 100.0).abs() < 1e-3, "{there:?}");
        assert!((there.y - (130.0 - 15.0 - 133.0)).abs() < 1e-3, "{there:?}");
        // On the round one 60 mm fit, and 100 do not: every corner is on it.
        let round = json(&round.join(","));
        assert_eq!(moved(&round, 50.0, Vec::new()), None);
        let there = moved(&round, 100.0, Vec::new()).unwrap();
        for (x, y) in [(-3.0, -3.0), (63.0, -3.0), (63.0, 103.0), (-3.0, 103.0)] {
            let from = (there.x + x).hypot(there.y + y);
            assert!(from < 130.0, "{there:?} {from}");
        }
        // Nor onto what stands there.
        let part = square(-20.0, -60.0, 60.0);
        let beside = moved(&round, 100.0, vec![part]).unwrap();
        assert!(!beside.onto_objects && beside.x + 63.0 <= -20.0 + 1e-3);
    }

    /// On a round bed the tower goes where the bed is, clear of the parts
    /// and with room for the skirt (the reference pulls it in last, onto
    /// whatever stands there).
    /// Wherever a person lets go of a tower, [`relocate`] leaves it where it is
    /// then held.
    #[test]
    fn a_tower_held_to_the_bed_is_not_moved_again() {
        let round: Vec<String> = (0..72)
            .map(|k| {
                let turn = f64::from(k) * std::f64::consts::PI / 36.0;
                let (x, y) = (128.0 + 100.0 * turn.cos(), 128.0 + 100.0 * turn.sin());
                format!("\"{x:.4}x{y:.4}\"")
            })
            .collect();
        for (area, skirt) in [(round.join(","), 6.0), (String::new(), 0.0)] {
            for (turned, wall) in [("0", "rectangle"), ("30", "rib"), ("0", "cone")] {
                let of = |at: [f64; 2]| {
                    let area = match area.as_str() {
                        "" => String::new(),
                        area => format!(r#", "printable_area": [{area}]"#),
                    };
                    tower(&format!(
                        r#"{{"enable_prime_tower": "1", "prime_tower_width": "35",
                            "wipe_tower_x": ["{}"], "wipe_tower_y": ["{}"],
                            "wipe_tower_rotation_angle": "{turned}", "wipe_tower_wall_type": "{wall}",
                            "prime_volume": "45", "nozzle_diameter": ["0.4"],
                            "filament_diameter": ["1.75", "1.75"], "prime_tower_brim_width": "3"
                            {area}}}"#,
                        at[0], at[1]
                    ))
                };
                let bed = match area.is_empty() {
                    true => ground(),
                    false => Ground {
                        bed: [28.0, 28.0, 228.0, 228.0],
                        ..ground()
                    },
                };
                for wished in [[-90.0, 40.0], [500.0, 500.0], [128.0, -7.0], [100.0, 110.0]] {
                    let (settings, tower) = of(wished);
                    let room = room(&settings, &tower, &bed, skirt).unwrap().unwrap();
                    let held = room.hold(wished);
                    let (settings, tower) = of(held);
                    let moved = relocate(&settings, &tower, &bed, skirt, || Ok(Vec::new()));
                    assert!(moved.unwrap().is_none(), "{wished:?} {held:?} {turned}");
                    if wished == [100.0, 110.0] {
                        assert_eq!(held, wished);
                    }
                }
            }
        }
    }

    #[test]
    fn on_a_round_bed_a_tower_is_moved_clear_of_the_edge_and_the_parts() {
        let corners: Vec<String> = (0..72)
            .map(|k| {
                let turn = f64::from(k) * std::f64::consts::PI / 36.0;
                format!("\"{:.4}x{:.4}\"", 100.0 * turn.cos(), 100.0 * turn.sin())
            })
            .collect();
        let (settings, tower) = tower(&format!(
            r#"{{"enable_prime_tower": "1", "prime_tower_width": "35", "wipe_tower_x": ["15"],
                "wipe_tower_y": ["220"], "prime_volume": "45", "nozzle_diameter": ["0.4"],
                "filament_diameter": ["1.75", "1.75"], "prime_tower_brim_width": "3",
                "printable_area": [{}]}}"#,
            corners.join(",")
        ));
        let bed = Ground {
            bed: [-100.0, -100.0, 100.0, 100.0],
            ..ground()
        };
        let size = estimated_size(&settings, &tower, &bed).unwrap().unwrap();
        let far = |moved: Moved| {
            let [x0, y0, x1, y1] = size.bounds((moved.x, moved.y));
            x0.abs().max(x1.abs()).hypot(y0.abs().max(y1.abs()))
        };
        let moved = relocate(&settings, &tower, &bed, 6.0, || Ok(Vec::new()))
            .unwrap()
            .unwrap();
        assert!((80.0..=93.1).contains(&far(moved)), "{moved:?}");
        // A part of 60 mm where it would stand.
        let part = square(-20.0, 20.0, 60.0);
        let moved = relocate(&settings, &tower, &bed, 6.0, || Ok(vec![part]))
            .unwrap()
            .unwrap();
        assert!(!moved.onto_objects && far(moved) <= 93.1, "{moved:?}");
        let [x0, y0, x1, y1] = size.bounds((moved.x, moved.y));
        assert!(
            x1 <= -19.99 || x0 >= 39.99 || y1 <= 19.99 || y0 >= 79.99,
            "{moved:?}"
        );
    }

    /// Rack nozzles of two sizes on one extruder: a block for each, its lines
    /// 0.8 mm wide, and every filament rams as it leaves its nozzle
    /// (WipeTowerEstimate.cpp, "PR-C"). At 0.2 mm a line of 0.8 mm holds
    /// 0.2 x (0.8 - 0.2 x 0.2146) = 0.1514 mm³ a millimetre: 45 mm³ over
    /// rows of 33.4 mm take 9 of them.
    #[test]
    fn a_rack_of_two_sizes_is_estimated_a_block_for_each() {
        let (settings, tower) = tower(
            r#"{"enable_prime_tower": "1", "prime_tower_width": "35", "wipe_tower_type": "type1",
                "printer_model": "Bambu Lab H3C", "nozzle_diameter": ["0.4"],
                "handle_hotend_as_extruder": "1", "filament_diameter": ["1.75", "1.75"],
                "filament_type": ["PLA", "PLA"], "filament_prime_volume": ["45", "45"],
                "filament_change_length": ["0", "0"], "prime_tower_infill_gap": "100%",
                "wipe_tower_wall_type": "rectangle", "prime_tower_line_width": "0.5"}"#,
        );
        let depth = |nozzles: Vec<f64>| {
            let on = Ground {
                nozzles,
                height: 1.0,
                ..ground()
            };
            estimated_size(&settings, &tower, &on)
                .unwrap()
                .unwrap()
                .depth
        };
        // Two blocks of 9 rows behind the structure's own line.
        let two = depth(vec![0.4, 0.6]);
        assert!((two - (18.0 * 0.8 + 0.8)).abs() < 0.81, "{two}");
        assert!(two > depth(Vec::new()) + 0.5, "{two}");
    }

    #[test]
    fn bambus_tower_estimates_a_block_per_kind_of_filament() {
        // PLA, PLA, Support For PLA and PLA on an A1 with no category set:
        // the support filament takes a block of its own, by its type, so the
        // tower is 45.5 mm deep, not 34.25, and the reference moves it from
        // 220 to 256 - 45.5 - 15 - 3.428 = 192.072 (b_a1_foursup_rect).
        let (settings, tower) = tower(
            r#"{"enable_prime_tower": "1", "printer_model": "Bambu Lab A1",
                "prime_tower_width": "35", "wipe_tower_x": ["15"], "wipe_tower_y": ["220"],
                "filament_type": ["PLA", "PLA", "PLA", "PLA"],
                "filament_is_support": ["0", "0", "1", "0"],
                "filament_prime_volume": ["45", "45", "45", "45"],
                "nozzle_diameter": ["0.4"], "prime_tower_brim_width": "3",
                "prime_tower_infill_gap": "150%"}"#,
        );
        let four = Ground {
            filaments: vec![0, 1, 2, 3],
            height: 6.2,
            ..ground()
        };
        let Size { depth, .. } = estimated_size(&settings, &tower, &four).unwrap().unwrap();
        assert!((depth - 45.5).abs() < 1e-4, "{depth}");
        let moved = relocate(&settings, &tower, &four, 0.0, || Ok(Vec::new()))
            .unwrap()
            .unwrap();
        assert!((moved.y - 192.072).abs() < 1e-3, "{moved:?}");
    }

    #[test]
    fn a_tower_the_nozzle_scrapes_on_stays_clear_of_the_beds_edge() {
        let at = |brim: &str, more: &str| {
            let (settings, tower) = tower(&format!(
                r#"{{"enable_prime_tower": "1", "printer_model": "Bambu Lab A1",
                    "wipe_tower_x": ["1.5"], "wipe_tower_y": ["100"],
                    "filament_type": ["PLA", "PLA"], "nozzle_diameter": ["0.4"],
                    "prime_tower_brim_width": "{brim}"{more}}}"#
            ));
            relocate(&settings, &tower, &ground(), 0.0, || Ok(Vec::new()))
                .unwrap()
                .map(|moved| moved.x)
        };
        let scrape = r#", "prime_tower_side_scrape": "1""#;
        assert_eq!(at("0", ""), None);
        assert!(at("0", scrape).is_some_and(|x| x >= 2.2));
        // The brim's room is the scrape's too.
        assert_eq!(at("3", ""), at("3", scrape));
        // The other tower has none.
        let other = r#", "prime_tower_side_scrape": "1", "printer_model": "Snapmaker U1""#;
        let other = Settings::from_json(&format!("{{{}}}", &other[2..])).unwrap();
        assert_eq!(crate::type1::scrape_reach(&other).unwrap(), 0.0);
    }

    #[test]
    fn a_two_nozzle_tower_estimates_the_ramming_too() {
        // Two PLAs priming 150 mm³ each on the two nozzles of an H2D: one 4
        // mm ramming a layer as well, a line of 1.25 mm depth, so 22.75 mm
        // in all, where both on one nozzle come to 21.5 (28 rows of 59 mm
        // at 0.75 mm, the smaller purge left out, behind a 0.5 mm line).
        let json = |map: &str| {
            format!(
                r#"{{"enable_prime_tower": "1", "printer_model": "Bambu Lab H2D",
                    "prime_tower_width": "60", "filament_type": ["PLA", "PLA"],
                    "nozzle_diameter": ["0.4", "0.4"], "filament_map": {map},
                    "filament_prime_volume": ["150", "150"],
                    "filament_change_length": ["4", "4"], "prime_tower_brim_width": "3",
                    "prime_tower_infill_gap": "150%"}}"#
            )
        };
        let two = Ground {
            filaments: vec![0, 1],
            height: 4.0,
            ..ground()
        };
        let depth = |map: &str| {
            let (settings, tower) = tower(&json(map));
            estimated_size(&settings, &tower, &two)
                .unwrap()
                .unwrap()
                .depth
        };
        let (across, within) = (depth(r#"["1", "2"]"#), depth(r#"["1", "1"]"#));
        assert!((across - 22.75).abs() < 1e-4, "{across}");
        assert!((within - 21.5).abs() < 1e-4, "{within}");
    }

    #[test]
    fn a_tower_for_the_photos_alone_is_as_small_as_its_height_allows() {
        // One filament purges nothing: only Bambu's tower stands for it,
        // and only in a smooth timelapse (WipeTowerEstimate.cpp).
        let size = |kind: &str, smooth: &str, spiral: &str, wall: &str, height: f64| {
            let (settings, tower) = tower(&format!(
                r#"{{"enable_prime_tower": "1", "prime_tower_width": "35",
                    "wipe_tower_type": "{kind}", "timelapse_type": "{smooth}",
                    "spiral_mode": "{spiral}", "wipe_tower_wall_type": "{wall}"}}"#
            ));
            let ground = Ground {
                filaments: vec![0],
                height,
                ..ground()
            };
            estimated_size(&settings, &tower, &ground).unwrap()
        };
        assert_eq!(size("type2", "1", "0", "rectangle", 9.0), None);
        assert_eq!(size("type1", "0", "0", "rectangle", 9.0), None);
        assert_eq!(size("type1", "1", "1", "rectangle", 9.0), None);
        // `WipeTower::get_limit_depth_by_height`: 5 mm deep up to 5 mm
        // tall, 20 mm at 100 mm, in between in proportion.
        let low = size("type1", "1", "0", "rectangle", 4.0).unwrap();
        let tall = size("type1", "1", "0", "rectangle", 100.0).unwrap();
        assert!((low.depth - 5.0).abs() < 0.01, "{low:?}");
        assert!((tall.depth - 20.0).abs() < 0.01, "{tall:?}");
        // Behind ribs it is a square of that depth, ribs aside.
        let ribs = size("type1", "1", "0", "rib", 100.0).unwrap();
        assert!(
            ribs.width >= 20.0 && (ribs.width - ribs.depth).abs() < 0.01,
            "{ribs:?}"
        );
        assert!(ribs.width < 35.0, "{ribs:?}");
    }
}
