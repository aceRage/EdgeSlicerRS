//! Resin rim (`resin_well_mode` at "lower_highest", `resin_rim_layers`,
//! `resin_rim_wall_loops`): an object's last layers print walls alone, and
//! the layer under them is its top surface, so that resin can be poured
//! into the tray that makes. A port of the reference as it was at
//! cff428bd5b (PrintObject.cpp `make_perimeters`, `validate_resin_rim`,
//! `shell_layer_count`; Layer.cpp `make_perimeters`; LayerRegion.cpp
//! `make_perimeters`). It has wells since, told apart by a mode and cut in
//! any flat top (ResinWells.cpp): those are not here yet, and
//! [`note`] says so.
//!
//! A plate is sliced as one here, so what the reference marks on a layer of
//! an object (`Layer::resin_rim`) is a region: what of an object lies on
//! its rim's layers is taken out of its region into one of its own
//! ([`split`]), with the walls the rim gets and no fill. Tops and shells are
//! then told by outlines without the rims.
//!
//! The reference stops with a message naming the object where a rim would
//! not hold: these are its messages.

use std::collections::BTreeMap;

use edge_clip::Join;
use edge_config::Settings;
use edge_geom::{Coord, ExPolygon};
use edge_perimeter::Perimeters;
use rayon::prelude::*;

use crate::{Failure, layer_heights::LayerHeights, regions::Regions};

/// Set over a rim's region and nowhere else, to the number of its walls. Not
/// a setting of the reference's: it keeps the region apart from its
/// object's where that asks for the same walls.
const MARK: &str = "resin_rim";

/// The rim's walls, where `key` is a rim's region.
pub(crate) fn loops_of(regions: &Regions, key: usize) -> Option<usize> {
    regions.own(key)?.overrides.get(MARK)?.parse().ok()
}

/// What is not a rim: no wells asked for.
const OFF: &str = "off";
/// The one mode of `resin_well_mode` followed so far, as the rim it was
/// before it had a name.
const LOWERED: &str = "lower_highest";
/// How deep a well is where its depth is 0 (ResinWells.hpp
/// `DEFAULT_DEPTH`).
const DEFAULT_DEPTH: usize = 3;

/// The settings of resin wells: a part's, a modifier's or a height range's
/// are the reference's too, but a rim is a whole object's here.
pub(crate) const KEYS: [&str; 3] = [MODE, DEPTH, "resin_rim_wall_loops"];
const MODE: &str = "resin_well_mode";
const DEPTH: &str = "resin_rim_layers";

/// How many layers of a rim `settings` ask for.
pub(crate) fn asked(settings: &Settings) -> Result<usize, edge_config::ConfigError> {
    if settings.text(MODE) != Some(LOWERED) {
        return Ok(0);
    }
    Ok(settings
        .integer(DEPTH)?
        .and_then(|layers| usize::try_from(layers).ok())
        .filter(|layers| *layers > 0)
        .unwrap_or(DEFAULT_DEPTH))
}

/// What of `mode` is not done, and what is made in its place.
fn undone(mode: &str) -> Option<&'static str> {
    match mode {
        OFF => None,
        LOWERED => Some(
            "made as the resin rim it was before: the last layers of the whole object are walls \
             alone, and an object that cannot have that is refused",
        ),
        _ => Some("not followed yet; the print is made as if it were \"off\""),
    }
}

/// What the plate's resin wells are not.
pub(crate) fn note(settings: &Settings) -> Option<String> {
    let mode = match settings.unnoted(MODE)? {
        edge_config::Value::One(mode) => mode,
        edge_config::Value::Many(modes) => modes.first()?,
    };
    Some(format!("{MODE} \"{mode}\": {}", undone(mode)?))
}

/// The same of each object that has a mode of its own.
pub(crate) fn object_notes(plate: &Settings, own: &[crate::OwnObject]) -> Vec<String> {
    let of_plate = plate.text(MODE).unwrap_or(OFF);
    own.iter()
        .filter_map(|object| {
            let (_, mode) = (object.settings.iter().rev()).find(|(key, _)| key == MODE)?;
            let undone = undone(mode).filter(|_| mode != of_plate)?;
            Some(format!(
                "{MODE} \"{mode}\" of object \"{}\": {undone}",
                object.name
            ))
        })
        .collect()
}

/// One object of a plate and its rim.
pub(crate) struct Rim {
    name: String,
    /// The layer under the rim, the object's top surface, by index.
    floor: usize,
    loops: usize,
    /// The object's outline on each layer of the rim, all of them the
    /// floor's.
    outline: Vec<Vec<ExPolygon>>,
    /// The floor's outline grown a hair, to tell by a point on it what is
    /// this object's.
    around: Vec<ExPolygon>,
}

/// What of a plate a rim is told by.
pub(crate) struct Plate<'a> {
    pub(crate) planes: &'a [f64],
    pub(crate) heights: &'a LayerHeights,
    pub(crate) making: edge_slice::Making,
    pub(crate) own: &'a [crate::OwnObject],
    pub(crate) bodies: &'a [edge_3mf::Body],
    pub(crate) body_keys: &'a [usize],
    pub(crate) settings: &'a Settings,
    /// The walls asked for over the settings, if any.
    pub(crate) wall_loops: Option<usize>,
    /// The first layers as they were before they were shrunk against
    /// elephant foot.
    pub(crate) modelled: &'a [Vec<ExPolygon>],
    /// The name of the object at a place on the plate.
    pub(crate) name: &'a dyn Fn(usize) -> String,
}

impl Plate<'_> {
    /// Which of the plate's objects `body` is of; none for a bare model's.
    fn place_of(&self, body: &edge_3mf::Body) -> Option<usize> {
        let own = || body.part.map(|(own, _)| self.own[own].object);
        body.object.or_else(own)
    }
}

fn refusal(name: &str, reason: &str) -> Failure {
    format!("Object {name}: {reason}").into()
}

const INVALID_SHAPE: &str = "Resin rim needs one flat, continuous top without holes, steps or \
                             material changes across the rim and floor.";
const NO_FLOOR: &str = "Resin rim needs a printable floor above the first layer. Reduce the rim \
                        height or wall count.";

/// Takes the rim of each object that has one out of its region into one of
/// its own, layer by layer, and says which objects have one.
pub(crate) fn split(
    layers: &mut [edge_slice::LayerRegions],
    plate: &Plate<'_>,
    regions: &mut Regions,
) -> Result<Vec<Rim>, Failure> {
    let mut objects: Vec<Option<usize>> = Vec::new();
    for body in plate.bodies {
        let object = plate.place_of(body);
        if !objects.contains(&object) {
            objects.push(object);
        }
    }
    let mut rims = Vec::new();
    for object in objects {
        // Its own settings over the plate's: both are an object's alone.
        let own = object.and_then(|at| plate.own.iter().find(|own| own.object == at));
        let settings = match own {
            Some(own) => crate::regions::laid_over(
                plate.settings,
                (own.settings.iter())
                    .filter(|(key, _)| crate::regions::scope(key) != crate::regions::Scope::Plate)
                    .map(|(key, value)| (key, value)),
            ),
            None => plate.settings.clone(),
        };
        let rim_layers = asked(&settings)?;
        if rim_layers == 0 {
            continue;
        }
        let name = match own {
            Some(own) => own.name.clone(),
            None => (plate.name)(object.unwrap_or(0)),
        };
        rims.push(take_out(
            layers, plate, regions, &settings, object, name, rim_layers,
        )?);
    }
    Ok(rims)
}

/// A region's key, what of its area is the object's and what is not.
type Shared = (usize, Vec<ExPolygon>, Vec<ExPolygon>);

/// What of `shares` is the object's whose outline on the layer is
/// `outline`: whole pieces as they are, and a piece another object has a
/// part of cut to it.
fn theirs(
    shares: &[(usize, Vec<ExPolygon>)],
    outline: &[ExPolygon],
) -> Result<Vec<Shared>, edge_clip::ClipError> {
    let grown = edge_clip::offset(outline, edge_geom::scaled(0.5), Join::MITER)?;
    shares
        .iter()
        .map(|(key, area)| {
            let (mut in_it, mut rest) = (Vec::new(), Vec::new());
            for piece in area {
                let one = std::slice::from_ref(piece);
                if edge_clip::intersection(one, outline)?.is_empty() {
                    rest.push(piece.clone());
                } else if edge_clip::difference(one, &grown)?.is_empty() {
                    in_it.push(piece.clone());
                } else {
                    in_it.extend(edge_clip::intersection(one, outline)?);
                    rest.extend(edge_clip::difference(one, outline)?);
                }
            }
            Ok((*key, in_it, rest))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn take_out(
    layers: &mut [edge_slice::LayerRegions],
    plate: &Plate<'_>,
    regions: &mut Regions,
    settings: &Settings,
    object: Option<usize>,
    name: String,
    rim_layers: usize,
) -> Result<Rim, Failure> {
    let refuse = |reason: &str| refusal(&name, reason);
    let on = |settings: &Settings, key: &str| settings.flag(key).ok().flatten() == Some(true);
    if on(plate.settings, "spiral_mode") {
        return Err(refuse(
            "Resin rim cannot be used in spiral vase mode. Turn off spiral vase or set Resin rim \
             height to 0.",
        ));
    }
    if on(settings, "zaa_enabled") || on(settings, "curved_tops_enabled") {
        return Err(refuse(
            "Turn off curved tops and Z contouring to print a resin rim.",
        ));
    }
    let bodies: Vec<edge_slice::Body<'_>> = (plate.bodies.iter())
        .filter(|body| plate.place_of(body) == object)
        .map(|body| edge_slice::Body {
            solid: &body.solid,
            negative: body.negative.as_ref(),
            filament: 1,
            cut: body.cuts(),
        })
        .collect();
    let cut = edge_slice::slice_regions(&bodies, plate.planes, plate.making)?;
    let count = (cut.iter())
        .rposition(|layer| !layer.regions.is_empty())
        .map_or(0, |last| last + 1);
    if rim_layers >= count {
        return Err(refuse(&format!(
            "Resin rim height ({rim_layers} layers) is as tall as the object ({count} layers). \
             Leave room for a solid floor below the rim."
        )));
    }
    let single = plate.body_keys.first().copied().unwrap_or(1);
    let shares_of = |shares: &[(usize, Vec<ExPolygon>)], whole: &[ExPolygon]| {
        if shares.is_empty() {
            vec![(single, whole.to_vec())]
        } else {
            shares.to_vec()
        }
    };
    // The object's share of a layer, region by region.
    let share = |layers: &[edge_slice::LayerRegions], index: usize| {
        let layer = &layers[index];
        theirs(
            &shares_of(&layer.by_filament, &layer.regions),
            &cut[index].regions,
        )
        .map(|shares| {
            (shares.into_iter())
                .filter(|(_, own, _)| !own.is_empty())
                .map(|(key, own, _)| (key, own))
                .collect::<Vec<_>>()
        })
    };
    // Its outline on a layer, before it is shrunk against elephant foot
    // (`Layer::lslices`).
    let outline = |layers: &[edge_slice::LayerRegions], index: usize| {
        let whole = match plate.modelled.get(index) {
            Some(whole) => whole.clone(),
            None => layers[index].regions.clone(),
        };
        theirs(&[(single, whole)], &cut[index].regions)
            .map(|mut shares| shares.pop().map_or(Vec::new(), |(_, own, _)| own))
    };

    let floor = count - 1 - rim_layers;
    let on_floor = share(layers, floor)?;
    let Some(&(key, _)) = on_floor.first().filter(|_| floor > 0) else {
        return Err(refuse(NO_FLOOR));
    };
    let theirs_set = (regions.own(key))
        .map(|region| region.settings.clone())
        .unwrap_or_else(|| std::sync::Arc::new(plate.settings.clone()));
    let whole = |key: &str| -> Result<usize, Failure> {
        Ok((theirs_set.integer(key)?)
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(0))
    };
    let wall_loops = match plate.wall_loops {
        Some(loops) => loops,
        None => whole("wall_loops")?,
    };
    let loops = match (settings.integer("resin_rim_wall_loops")?)
        .and_then(|loops| usize::try_from(loops).ok())
    {
        Some(loops) if loops > 0 => loops,
        _ => wall_loops,
    };
    let top_layers = whole("top_shell_layers")?;
    let top_density = theirs_set
        .float_or_percent("top_surface_density")?
        .map_or(1.0, |density| density.resolve(1.0));
    let replaced = theirs_set.text("sparse_infill_pattern") == Some("lockedzag")
        && on(&theirs_set, "infill_instead_top_bottom_surfaces");
    if wall_loops < 1 || top_layers < 1 || (top_density - 1.0).abs() > 1e-9 || replaced {
        return Err(refuse(
            "Resin rim requires wall loops, top shell layers and a 100% top surface. Do not \
             replace the shell with infill.",
        ));
    }
    if on(&theirs_set, "offset_layers") {
        return Err(refuse("Turn off offset layers to print a resin rim."));
    }
    let safe = |area: &[ExPolygon]| edge_clip::offset(area, crate::neighbours::SAFETY, Join::MITER);
    let beyond = |area: &[ExPolygon], held: &[ExPolygon]| -> Result<bool, Failure> {
        Ok(!edge_clip::difference(area, &safe(held)?)?.is_empty())
    };
    let floor_outline = outline(layers, floor)?;
    if beyond(&floor_outline, &outline(layers, floor - 1)?)? {
        return Err(refuse(
            "The resin rim floor must be supported across its whole outline. Reduce the rim \
             height.",
        ));
    }
    // As many layers as the shell has to have and as thick as it has to be.
    let thickness = theirs_set.float("top_shell_thickness")?.unwrap_or(0.0);
    let heights = plate.heights;
    let complete = |first: usize| {
        floor - first + 1 >= top_layers
            && heights.top_of(floor) - heights.bottom_of(first) >= thickness - 1e-4
    };
    let Some(first) = (0..=floor).rev().find(|first| complete(*first)) else {
        return Err(refuse(
            "The resin rim leaves too little height for the top shell. Reduce the rim height.",
        ));
    };
    for index in first..count {
        let own = outline(layers, index)?;
        let shares = share(layers, index)?;
        if own.len() != 1
            || !own[0].holes.is_empty()
            || beyond(&own, &floor_outline)?
            || beyond(&floor_outline, &own)?
            || shares.iter().any(|(of, _)| *of != key)
            || shares.is_empty()
        {
            return Err(refuse(INVALID_SHAPE));
        }
    }

    // LayerRegion.cpp `make_perimeters`: the walls asked for and no more,
    // no fill between them; and no gap where a loop closes (GCode.cpp
    // `extrude_loop`). Nothing is ironed (Fill.cpp `make_ironing`).
    let mut overrides = regions.overrides(key);
    let set = [
        ("wall_loops", loops.to_string()),
        ("only_one_wall_top", "0".to_owned()),
        ("only_one_wall_bottom", "0".to_owned()),
        ("alternate_extra_wall", "0".to_owned()),
        ("extra_perimeters_on_overhangs", "0".to_owned()),
        ("counterbore_hole_bridging", "none".to_owned()),
        ("gap_infill_speed", "0".to_owned()),
        ("ironing_type", "no ironing".to_owned()),
        ("seam_gap", "0".to_owned()),
        (MARK, loops.to_string()),
    ];
    overrides.extend(set.map(|(key, value)| (key.to_owned(), value)));
    let home = regions.home(key);
    let filament = regions.mix(key).unwrap_or(regions.filament(key));
    let rim = regions.key_in(plate.settings, filament, &overrides, home);
    // An object is told by its place among those with settings of their own.
    let of = (plate.bodies.iter())
        .find(|body| plate.place_of(body) == object)
        .and_then(|body| body.part);
    regions.met(rim, of.map(|(object, _)| object));

    let moved: BTreeMap<usize, usize> = BTreeMap::from([(key, rim)]);
    layers[floor + 1..count]
        .par_iter_mut()
        .zip(&cut[floor + 1..count])
        .try_for_each(|(layer, cut)| -> Result<(), edge_clip::ClipError> {
            let whole = &layer.regions;
            for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
                let mut made: Vec<(usize, Vec<ExPolygon>)> = Vec::new();
                for (key, own, rest) in theirs(&shares_of(shares, whole), &cut.regions)? {
                    for (key, area) in [(key, rest), (*moved.get(&key).unwrap_or(&key), own)] {
                        if !area.is_empty() {
                            match made.iter_mut().find(|(of, _)| *of == key) {
                                Some((_, all)) => all.extend(area),
                                None => made.push((key, area)),
                            }
                        }
                    }
                }
                made.sort_by_key(|(key, _)| *key);
                *shares = made;
            }
            Ok(())
        })?;
    // A layer that was all one region's is set down as that region's, now
    // that there are several.
    for layer in layers.iter_mut() {
        for shares in [&mut layer.by_filament, &mut layer.cut_by_filament] {
            if shares.is_empty() && !layer.regions.is_empty() {
                *shares = vec![(single, layer.regions.clone())];
            }
        }
    }
    let outline = (floor + 1..count)
        .map(|index| outline(layers, index))
        .collect::<Result<_, _>>()?;
    Ok(Rim {
        name,
        floor,
        loops,
        outline,
        around: edge_clip::offset(&floor_outline, edge_geom::scaled(0.01), Join::MITER)?,
    })
}

/// Whether a point lies in one of `outline`'s pieces, holes aside: a rim's
/// have none.
fn within(outline: &[ExPolygon], point: edge_geom::Point2) -> bool {
    outline.iter().any(|piece| {
        let points = &piece.contour.points;
        let mut inside = false;
        for (at, a) in points.iter().enumerate() {
            let b = &points[(at + 1) % points.len()];
            if (a.y > point.y) != (b.y > point.y) {
                let side = i128::from(b.x - a.x) * i128::from(point.y - a.y)
                    - i128::from(point.x - a.x) * i128::from(b.y - a.y);
                inside ^= (side > 0) == (b.y > a.y);
            }
        }
        inside
    })
}

impl Rim {
    /// Whether a line or an area that starts at `point` is this object's.
    fn holds(&self, point: Option<&edge_geom::Point2>) -> bool {
        point.is_some_and(|point| within(&self.around, *point))
    }

    /// Checks the walls laid: that the floor has something in it to fill,
    /// and that each layer of the rim has every wall asked for, all of
    /// them loops, round one opening (`validate_resin_rim`). `walls` is
    /// each region's, layer by layer, and `band` how wide a layer's walls
    /// are together in a region.
    pub(crate) fn check_walls(
        &self,
        walls: &[Vec<Perimeters>],
        band: &dyn Fn(usize, usize) -> Result<Coord, Failure>,
    ) -> Result<(), Failure> {
        let refuse = |reason: &str| Err(refusal(&self.name, reason));
        let here = |point: Option<&edge_geom::Point2>| self.holds(point);
        let filled = |area: &ExPolygon| here(area.contour.points.first());
        if !walls
            .iter()
            .any(|own| own[self.floor].infill.iter().any(filled))
        {
            return refuse(NO_FLOOR);
        }
        for (index, outline) in (self.floor + 1..).zip(&self.outline) {
            let mut seen = vec![false; self.loops];
            let mut around = None;
            for (slot, own) in walls.iter().enumerate() {
                let own = &own[index];
                if (own.gap_fill.iter().chain(&own.over_air)).any(|line| here(line.points.first()))
                {
                    return refuse(INVALID_SHAPE);
                }
                for wall in (own.loops.iter()).filter(|wall| here(wall.polygon.points.first())) {
                    if wall.is_hole || seen.get(wall.depth) != Some(&false) {
                        return refuse(INVALID_SHAPE);
                    }
                    seen[wall.depth] = true;
                    around = Some(slot);
                }
            }
            let fits = match around {
                Some(slot) if !seen.contains(&false) => {
                    edge_clip::offset(outline, -band(slot, index)?, Join::MITER)?.len() == 1
                }
                _ => false,
            };
            if !fits {
                return refuse(
                    "The requested resin rim walls do not fit around a continuous opening. \
                     Reduce the rim wall loops.",
                );
            }
        }
        Ok(())
    }

    /// Whether `point` is in the object, and if so the layer that is its top
    /// surface.
    pub(crate) fn floor_at(&self, point: edge_geom::Point2) -> Option<usize> {
        self.holds(Some(&point)).then_some(self.floor)
    }

    /// Checks the floor laid: that all of it is a top surface with lines in
    /// it (PrintObject.cpp `infill`). Both are each region's, layer by
    /// layer.
    pub(crate) fn check_floor(
        &self,
        surfaces: &[Vec<Vec<edge_infill::Surface>>],
        lines: &[Vec<Vec<edge_extrusion::ExtrusionPath>>],
    ) -> Result<(), Failure> {
        let here = |point: Option<&edge_geom::Point2>| self.holds(point);
        let topped = surfaces.iter().any(|surfaces| {
            let mut own = (surfaces[self.floor].iter())
                .filter(|surface| here(surface.area.contour.points.first()))
                .peekable();
            own.peek().is_some() && own.all(|surface| surface.kind == edge_infill::SurfaceKind::Top)
        });
        // In whatever region: one may lay the lines of another filled alike.
        let mut lines = lines.iter().flat_map(|lines| &lines[self.floor]);
        let complete = topped
            && lines.any(|line| {
                line.role == edge_extrusion::Role::TopSolidInfill && here(line.points.first())
            });
        if complete {
            return Ok(());
        }
        Err(refusal(
            &self.name,
            "The resin rim floor needs a complete top surface. Reduce the wall count or change \
             the top pattern.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use edge_extrusion::Role;
    use edge_mesh::{Mesh, primitives};

    use super::*;
    use crate::{Chosen, Loaded, Overrides, Sliced, Unwatched};

    const FAR: [f64; 2] = [-100.0, 100.0];

    /// The settings of the reference's own tests (tests/fff_print/
    /// test_resin_rim.cpp `rim_config`), and `more` over them.
    fn settings(more: &[(&str, &str)]) -> Settings {
        let mut settings = Settings::from_json(
            r#"{"layer_height": "0.2", "initial_layer_print_height": "0.2", "wall_loops": "2",
                "top_shell_layers": "4", "top_shell_thickness": "0", "top_surface_density": "100%",
                "sparse_infill_density": "15%", "resin_rim_layers": "3",
                "resin_well_mode": "lower_highest"}"#,
        )
        .unwrap();
        for (key, value) in more {
            settings.insert(*key, edge_config::Value::One((*value).to_owned()));
        }
        settings
    }

    fn slice(mesh: Mesh, more: &[(&str, &str)]) -> Result<Sliced, String> {
        let loaded: Loaded = crate::load::lone(std::path::Path::new("tray.stl"), mesh).unwrap();
        let printer = Settings::from_json(
            r#"{"machine_start_gcode": "G28", "before_layer_change_gcode": "G92 E0", "printable_area": ["-50x-50", "150x-50", "150x150", "-50x150"],
                "nozzle_diameter": ["0.4"], "printable_height": "200"}"#,
        )
        .unwrap();
        let chosen = Chosen {
            machine: Some(("printer".into(), printer)),
            process: Some(("process".into(), settings(more))),
            filaments: Vec::new(),
        };
        let job = crate::prepare(loaded, &chosen, &Overrides::default()).unwrap();
        crate::slice(job, &Unwatched).map_err(|error| error.to_string())
    }

    fn cube(x: f32, y: f32, z: f32) -> Mesh {
        Mesh::from_triangle_soup(primitives::cuboid([0.0; 3], [x, y, z]))
    }

    /// Whether anything of a role lies on a layer, from x `low` to `high`.
    fn has(sliced: &Sliced, layer: usize, role: Role, [low, high]: [f64; 2]) -> bool {
        (sliced.fills_by.iter()).any(|own| {
            own[layer].iter().any(|line| {
                line.role == role
                    && line.points.iter().all(|point| {
                        let x = edge_geom::unscaled(point.x);
                        x >= low && x <= high
                    })
            })
        })
    }

    /// Walls alone, `count` of them, on the layer.
    fn is_rim(sliced: &Sliced, layer: usize, count: usize) {
        for own in &sliced.fills_by {
            assert!(own[layer].is_empty(), "layer {layer}");
        }
        for own in &sliced.walls_by {
            assert!(own[layer].gap_fill.is_empty() && own[layer].infill.is_empty());
        }
        assert_eq!(walls(sliced, layer), count, "layer {layer}");
    }

    fn walls(sliced: &Sliced, layer: usize) -> usize {
        (sliced.walls_by.iter())
            .map(|own| own[layer].loops.len())
            .sum()
    }

    const BOTH: [&str; 2] = ["classic", "arachne"];

    #[test]
    fn a_rim_moves_the_whole_top_shell_below_layers_of_walls_alone() {
        for generator in BOTH {
            for (asked, count) in [("0", 2), ("3", 3)] {
                let sliced = slice(
                    cube(30.0, 30.0, 6.0),
                    &[
                        ("wall_generator", generator),
                        ("resin_rim_wall_loops", asked),
                        ("only_one_wall_top", "1"),
                        ("alternate_extra_wall", "1"),
                        ("ironing_type", "solid"),
                    ],
                )
                .unwrap();
                // 30 layers: the rim is 27 to 29, the top surface 26, and
                // the first solid layer of four 23.
                for layer in 27..30 {
                    is_rim(&sliced, layer, count);
                }
                assert!(has(&sliced, 26, Role::TopSolidInfill, FAR));
                assert!(has(&sliced, 26, Role::Ironing, FAR));
                assert_eq!(walls(&sliced, 26), 2);
                for layer in 23..27 {
                    assert!(!has(&sliced, layer, Role::SparseInfill, FAR), "{layer}");
                }
                assert!(has(&sliced, 22, Role::SparseInfill, FAR));
            }
        }
    }

    #[test]
    fn the_shell_under_a_rim_is_as_thick_as_asked_and_ironed_as_a_topmost_layer() {
        for generator in BOTH {
            let sliced = slice(
                cube(30.0, 30.0, 6.0),
                &[
                    ("wall_generator", generator),
                    ("top_shell_layers", "2"),
                    ("top_shell_thickness", "1"),
                    ("ironing_type", "topmost"),
                ],
            )
            .unwrap();
            assert!(has(&sliced, 26, Role::Ironing, FAR));
            assert!(!has(&sliced, 22, Role::SparseInfill, FAR));
            assert!(has(&sliced, 21, Role::SparseInfill, FAR));
        }
    }

    #[test]
    fn a_floor_one_top_shell_thick_may_reach_the_first_layer() {
        for bottoms in ["0", "3"] {
            for (layers, thickness) in [("4", "0"), ("1", "0.8")] {
                let sliced = slice(
                    cube(30.0, 30.0, 1.4),
                    &[
                        ("bottom_shell_layers", bottoms),
                        ("bottom_shell_thickness", "0"),
                        ("top_shell_layers", layers),
                        ("top_shell_thickness", thickness),
                    ],
                )
                .unwrap();
                for layer in 4..7 {
                    is_rim(&sliced, layer, 2);
                }
                assert!(has(&sliced, 3, Role::TopSolidInfill, FAR));
                for layer in 0..4 {
                    assert!(!has(&sliced, layer, Role::SparseInfill, FAR));
                }
            }
        }
        for more in [
            [("top_shell_layers", "5"), ("top_shell_thickness", "0")],
            [("top_shell_layers", "1"), ("top_shell_thickness", "1")],
        ] {
            let error = slice(cube(30.0, 30.0, 1.4), &more).err().unwrap();
            assert!(
                error.contains("too little height for the top shell"),
                "{error}"
            );
        }
    }

    #[test]
    fn a_rim_is_its_objects_alone() {
        let process = r#"{"layer_height": "0.2", "initial_layer_print_height": "0.2",
            "wall_loops": "2", "top_shell_layers": "4", "top_shell_thickness": "0",
            "ironing_type": "topmost"}"#;
        let sliced = crate::regions::tests::two_cubes(
            &[
                ("resin_well_mode", "lower_highest"),
                ("resin_rim_layers", "3"),
                ("resin_rim_wall_loops", "1"),
            ],
            &[],
            Vec::new(),
            Vec::new(),
            process,
        );
        // 50 layers; the second cube stands from x 15 to 25.
        let (first, second) = ([-1.0, 11.0], [14.0, 26.0]);
        for layer in 47..50 {
            assert_eq!(
                crate::regions::tests::loops_within(&sliced, layer, 14.0, 26.0),
                1
            );
            for role in [
                Role::TopSolidInfill,
                Role::SolidInfill,
                Role::SparseInfill,
                Role::Ironing,
            ] {
                assert!(!has(&sliced, layer, role, second));
            }
        }
        for role in [Role::TopSolidInfill, Role::Ironing] {
            assert!(has(&sliced, 49, role, first) && !has(&sliced, 46, role, first));
            assert!(has(&sliced, 46, role, second));
        }
        let gaps = sliced.gaps();
        assert!(
            !gaps.iter().any(|gap| gap.contains("resin_rim")),
            "{gaps:?}"
        );
    }

    #[test]
    fn a_rims_walls_close_whatever_the_seam_gap() {
        let sliced = slice(cube(30.0, 30.0, 6.0), &[("seam_gap", "2")]).unwrap();
        let gcode = String::from_utf8(sliced.gcode("").unwrap().text).unwrap();
        // Every run of extrusion above the floor ends where it began.
        let (mut at, mut z) = ([0.0_f64; 2], 0.0_f64);
        let mut runs: Vec<([f64; 2], [f64; 2])> = Vec::new();
        let mut printing = false;
        for line in gcode.lines() {
            let line = line.split(';').next().unwrap();
            if !(line.starts_with("G1 ") || line.starts_with("G0 ")) {
                continue;
            }
            let word = |letter: char| {
                (line.split_whitespace())
                    .find_map(|word| word.strip_prefix(letter)?.parse::<f64>().ok())
            };
            z = word('Z').unwrap_or(z);
            let to = [word('X').unwrap_or(at[0]), word('Y').unwrap_or(at[1])];
            if to == at {
                continue;
            }
            let lays = z > 5.5 && word('E').is_some_and(|e| e > 0.0);
            if lays && !printing {
                runs.push((at, to));
            }
            if lays {
                runs.last_mut().unwrap().1 = to;
            }
            (printing, at) = (lays, to);
        }
        assert_eq!(runs.len(), 6);
        for (from, to) in runs {
            let apart = (from[0] - to[0]).hypot(from[1] - to[1]);
            assert!(apart < 0.002, "{from:?} to {to:?}");
        }
    }

    #[test]
    fn a_rim_that_would_not_hold_is_refused_as_the_reference_refuses_it() {
        let plaque = || cube(30.0, 30.0, 6.0);
        let mut cap = primitives::cuboid([7.5, 7.5, 0.0], [22.5, 22.5, 5.2]);
        cap.extend(primitives::cuboid([0.0, 0.0, 5.2], [30.0, 30.0, 6.0]));
        type Case = (Mesh, &'static [(&'static str, &'static str)], &'static str);
        let cases: Vec<Case> = vec![
            (
                plaque(),
                &[("resin_rim_layers", "30")],
                "(30 layers) is as tall as the object (30 layers)",
            ),
            (plaque(), &[("spiral_mode", "1")], "spiral vase mode"),
            (plaque(), &[("zaa_enabled", "1")], "Turn off curved tops"),
            (plaque(), &[("top_shell_layers", "0")], "top shell layers"),
            (plaque(), &[("top_surface_density", "50%")], "100% top"),
            (plaque(), &[("wall_loops", "0")], "requires wall loops"),
            (plaque(), &[("offset_layers", "1")], "offset layers"),
            (
                plaque(),
                &[("resin_rim_layers", "28")],
                "too little height for the top shell",
            ),
            (
                plaque(),
                &[("resin_rim_layers", "29")],
                "above the first layer",
            ),
            (
                cube(4.0, 30.0, 6.0),
                &[("resin_rim_wall_loops", "6")],
                "esin rim walls do not fit",
            ),
            (
                Mesh::from_triangle_soup(cap),
                &[("top_shell_layers", "1"), ("bottom_shell_layers", "0")],
                "supported across its whole outline",
            ),
        ];
        for generator in BOTH {
            for (mesh, more, expected) in &cases {
                let more = [more, &[("wall_generator", generator)][..]].concat();
                let error = slice(mesh.clone(), &more).err().unwrap();
                assert!(error.starts_with("Object "), "{error}");
                assert!(error.contains(expected), "{more:?}: {error}");
            }
        }
    }

    #[test]
    fn a_tall_rim_is_followed_on_the_settings_pages_block() {
        for layers in ["3", "40"] {
            let chosen = Chosen {
                machine: None,
                process: Some(("process".into(), settings(&[("resin_rim_layers", layers)]))),
                filaments: Vec::new(),
            };
            let followed = crate::followed(&chosen, &Overrides::default(), None);
            assert_eq!(followed.refused, None);
            assert!(followed.read.contains("resin_rim_layers"));
            assert!(followed.read.contains("resin_rim_wall_loops"));
            assert_eq!(followed.notes_on("resin_rim_layers").count(), 0);
        }
    }

    #[test]
    fn a_rim_is_the_wells_that_lower_the_highest_tops() {
        let depth = |json: &str| asked(&Settings::from_json(json).unwrap()).unwrap();
        // The depth alone asks for nothing; 0 is the usual depth.
        assert_eq!(depth(r#"{"resin_rim_layers": "3"}"#), 0);
        assert_eq!(
            depth(r#"{"resin_rim_layers": "2", "resin_well_mode": "off"}"#),
            0
        );
        for (layers, lowered) in [("2", 2), ("0", 3)] {
            let json = format!(
                r#"{{"resin_rim_layers": "{layers}", "resin_well_mode": "lower_highest"}}"#
            );
            assert_eq!(depth(&json), lowered);
        }
        assert_eq!(asked(edge_config::reference_defaults()).unwrap(), 0);
    }

    #[test]
    fn what_wells_are_not_is_said() {
        let said = |mode: &str| {
            let json = format!(r#"{{"resin_well_mode": "{mode}"}}"#);
            crate::unfollowed::notes(&Settings::from_json(&json).unwrap(), 1)
        };
        assert_eq!(said("off"), Vec::<String>::new());
        for mode in ["seal", "lower_backdrop", "lower_all", "border"] {
            let notes = said(mode);
            assert_eq!(notes.len(), 1);
            assert!(notes[0].starts_with(&format!("resin_well_mode \"{mode}\": not followed")));
        }
        assert!(said("lower_highest")[0].contains("resin rim"));
        // A part's are the reference's, and not here.
        let on = |on: &str| crate::unfollowed_note("resin_well_mode", on);
        assert!(on("part \"a\" of \"b\"").is_some_and(|note| note.contains("not followed there")));
        assert_eq!(on("object \"b\"").or(on("an object")), None);
    }
}
