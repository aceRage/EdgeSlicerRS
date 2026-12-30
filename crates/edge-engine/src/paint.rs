//! Colours painted onto parts, applied to what each filament prints.

use std::collections::BTreeMap;

use edge_clip::ClipError;
use edge_config::{ConfigError, Settings};
use edge_extrusion::Flow;
use edge_geom::ExPolygon;
use edge_paint::{Lines, PaintSettings, Share, Shell, depth};
use edge_slice::LayerRegions;
use rayon::prelude::*;

/// What the profile says of how a painted part is shared out, as
/// [`PaintSettings`], with a note for each thing it asks that is not
/// done. `outer` and `inner` are the outer and inner walls as laid at the
/// layer height, and `classic` whether walls are classic. `painted` says
/// whether anything is painted: what is only read for paint
/// (`interlocking_beam`) is read then, and the notes are only of use
/// then.
///
/// `others` are the settings and the outer and inner walls of the other
/// regions the painted object has. The widest band and the widest outer
/// wall any region has hold for the whole object, and the notch goes by the
/// narrowest inner wall. What is too small to print goes by the region
/// that asks for most; the reference takes the region made last, whichever
/// that is (`compute_layer_color_stat`).
pub(crate) fn settings(
    settings: &Settings,
    (outer, inner): (&Flow, &Flow),
    others: &[(&Settings, Flow, Flow)],
    classic: bool,
    painted: bool,
) -> Result<Asked, ConfigError> {
    let mut notes = Vec::new();
    let (top, bottom) = shells([settings])?;
    let regions = || {
        std::iter::once((settings, outer, inner))
            .chain((others.iter()).map(|(settings, outer, inner)| (*settings, outer, inner)))
    };
    let mut widest = outer;
    for (_, outer, _) in regions() {
        if outer.width > widest.width {
            widest = outer;
        }
    }
    let lines = lines(regions().map(|(settings, outer, _)| (settings, outer)))?;

    // How deep a colour reaches (`multi_material_segmentation_by_painting`).
    let mode_text = settings.text("paint_depth_mode").unwrap_or("unlimited");
    let mode = match depth::Mode::parse(mode_text) {
        Some(mode) => mode,
        None => {
            notes.push(format!(
                "paint_depth_mode \"{mode_text}\": not known; painted colours go as deep as the part, as with \"unlimited\""
            ));
            depth::Mode::Unlimited
        }
    };
    let walls = settings.integer("paint_depth_walls")?.unwrap_or(3);
    let mm = settings.float("paint_depth_mm")?.unwrap_or(0.0);
    let configured_notch = settings
        .float("mmu_segmented_region_interlocking_depth")?
        .unwrap_or(0.0);
    let solid_interfaces = settings
        .flag("paint_depth_solid_interfaces")?
        .unwrap_or(true);
    let infill_override = settings.flag("paint_infill_override")?.unwrap_or(true);
    let mut band = 0.0_f32;
    let (outer_width, wall_stack) = (
        widest.width as f32,
        widest.width as f32 + widest.spacing as f32,
    );
    let mut inner_spacing = 0.0_f32;
    for (_, outer, inner) in regions() {
        let (width, spacing) = (outer.width as f32, outer.spacing as f32);
        let inner = inner.spacing as f32;
        let mut theirs = depth::band_mm(mode, walls, mm, width, spacing, inner);
        if classic {
            theirs = depth::band_classic_floor_mm(theirs, width, spacing);
        }
        band = band.max(theirs);
        if inner > 0.0 && (inner_spacing <= 0.0 || inner < inner_spacing) {
            inner_spacing = inner;
        }
    }
    let mut interlocking = if mode == depth::Mode::Unlimited {
        0.0
    } else {
        depth::interlocking_mm(mode, configured_notch, inner_spacing)
    };
    if classic {
        interlocking = depth::classic_notch_cap_mm(interlocking, band, wall_stack);
    }
    let beam = painted && settings.flag("interlocking_beam")? == Some(true);
    let bounded = mode != depth::Mode::Unlimited;
    Ok(Asked {
        paint: PaintSettings {
            top,
            bottom,
            lines,
            // Set by whoever knows which nozzle each prints from
            // ([`lines`]).
            colours: BTreeMap::new(),
            classic,
            // Set for each object by [`run_scale`].
            run_scale: 1.0,
            // Set by the plate, which knows whether it stands on one.
            bed: None,
            depth: depth::Depth {
                band,
                interlocking,
                min_claim_width: outer_width,
                normal: if bounded { band } else { 0.0 },
                wall_stack,
                beam,
            },
        },
        shells_apart: painted && bounded && solid_interfaces,
        fills: infill_override || !bounded,
        notes,
    })
}

/// The outer wall that what is laid in one filament has, from the settings
/// and the outer walls of its `regions`: the widest, and what is too small
/// to print by the region that asks for most (`compute_layer_color_stat`).
pub(crate) fn lines<'a>(
    regions: impl IntoIterator<Item = (&'a Settings, &'a Flow)>,
) -> Result<Lines, ConfigError> {
    let (mut gaps_filled, mut small) = (true, 0.0_f64);
    let mut widest: Option<&Flow> = None;
    for (settings, outer) in regions {
        let fills = settings
            .floats("gap_infill_speed")?
            .and_then(|speeds| speeds.first().copied().flatten())
            .is_none_or(|speed| speed > 0.0);
        gaps_filled &= fills;
        small = small.max(if fills {
            0.25 * outer.width
        } else {
            0.5 * (outer.width + 0.7 * outer.spacing)
        });
        if widest.is_none_or(|widest| outer.width > widest.width) {
            widest = Some(outer);
        }
    }
    let wall_width = widest.map_or(0, Flow::scaled_width);
    let wall_spacing = widest.map_or(0, Flow::scaled_spacing);
    Ok(Lines {
        wall_width,
        wall_spacing,
        keeps: wall_width + wall_spacing,
        small: edge_geom::scaled(small),
        gaps_filled,
    })
}

/// What an object's settings ask of the colours painted on it.
pub(crate) struct Asked {
    pub(crate) paint: PaintSettings,
    /// Whether each filament's share is to be a shell of its own
    /// (`PrintObject::has_bounded_paint_depth` with
    /// `paint_depth_solid_interfaces`): so with a bounded depth, unless the
    /// setting is off.
    pub(crate) shells_apart: bool,
    /// Whether paint colours the sparse infill behind it: always with an
    /// unlimited depth, and else unless `paint_infill_override` is off
    /// (PrintApply.cpp `paint_sparse_infill`).
    pub(crate) fills: bool,
    pub(crate) notes: Vec<String>,
}

/// The narrowest part of a layer walls laid with `params` go round: classic
/// ones lay nothing where the outer wall does not fit, or with
/// `detect_thin_wall` a third of the nozzle; Arachne's have no such bound to
/// speak of.
pub(crate) fn narrowest(
    params: &edge_perimeter::Params,
) -> Result<Option<edge_paint::Least>, edge_extrusion::FlowError> {
    if params.arachne.is_some() {
        return Ok(None);
    }
    if params.thin_walls {
        let width = edge_geom::scaled(params.outer.nozzle_diameter / 3.0);
        return Ok(Some(edge_paint::Least {
            width,
            narrow: width,
            short: 0.0,
        }));
    }
    let (narrow, short) = params.narrow_loops()?;
    Ok(Some(edge_paint::Least {
        width: params.outer.scaled_width(),
        narrow: narrow.scaled_width(),
        short,
    }))
}

/// What is said of an object whose colours were shared out anew
/// (`edge_paint::refit`).
pub(crate) fn refitted(name: &str) -> String {
    format!(
        "colour painted on \"{name}\": where it, or what is left between it, is narrower than \
         a line of the nozzle it prints from, it is laid in the filament beside it; \
         wall_generator \"arachne\" lays narrower lines"
    )
}

/// The shells behind a top and above a bottom face that paint is carried
/// through on an object with `regions`: a count and a thickness, the larger
/// taken face by face over the layers as they lie
/// (`compute_layer_color_stat`, `effective_shell_layers_by_thickness`), or
/// the layers asked for with `top_color_penetration_layers` and
/// `bottom_color_penetration_layers`. The most any region asks for holds
/// for the whole object; the reference takes the most of the regions that
/// have something on the layer.
pub(crate) fn shells<'a>(
    regions: impl IntoIterator<Item = &'a Settings>,
) -> Result<(Shell, Shell), ConfigError> {
    let (mut top, mut bottom) = (Shell::default(), Shell::default());
    for settings in regions {
        let lay = |most: &mut Shell, keys: [&str; 3], default: i64| -> Result<(), ConfigError> {
            let [through, layers, thickness] = keys;
            let through = settings.integer(through)?.unwrap_or(0);
            if through > 0 {
                most.penetration = most.penetration.max(through as usize);
                return Ok(());
            }
            let layers = settings.integer(layers)?.unwrap_or(default).max(0);
            let thick = settings.float(thickness)?.unwrap_or(0.0);
            // No thickness makes a shell of a region that has none.
            if layers > 0 {
                most.layers = most.layers.max(layers as usize);
                most.thickness = most.thickness.max(thick);
            }
            Ok(())
        };
        lay(
            &mut top,
            [
                "top_color_penetration_layers",
                "top_shell_layers",
                "top_shell_thickness",
            ],
            4,
        )?;
        lay(
            &mut bottom,
            [
                "bottom_color_penetration_layers",
                "bottom_shell_layers",
                "bottom_shell_thickness",
            ],
            3,
        )?;
    }
    Ok((top, bottom))
}

/// A project saved before paint depth was a mode of its own kept it as
/// `mmu_segmented_region_max_width`, nothing for no bound: one above
/// nothing is taken as that many millimetres, and the old setting set to
/// nothing (PrintConfig.cpp, `handle_legacy_composite`).
pub(crate) fn migrate_legacy_depth(project: &mut Settings) {
    use edge_config::Value;
    if project.get("paint_depth_mode").is_some() {
        return;
    }
    let Ok(Some(width)) = project.float("mmu_segmented_region_max_width") else {
        return;
    };
    if width > 0.0 {
        project.insert("paint_depth_mode", Value::One("millimeters".to_owned()));
        project.insert("paint_depth_mm", Value::One(width.to_string()));
        project.insert("mmu_segmented_region_max_width", Value::One("0".to_owned()));
    }
}

/// How the lengths runs of colour are filtered by are scaled for an
/// object printed with `filaments` (counting from 1): by the finest of
/// their nozzles (MultiMaterialSegmentation.cpp
/// `mm_segmentation_finest_nozzle`, `mm_segmentation_run_filter_scale`).
/// The reference takes the object's extruders, every filament any of
/// its regions prints with; here they are the filament the object is
/// made of and those painted on it.
pub(crate) fn run_scale(
    settings: &Settings,
    filaments: impl IntoIterator<Item = usize>,
) -> Result<f32, ConfigError> {
    let nozzles: Vec<f64> = settings
        .floats("nozzle_diameter")?
        .unwrap_or_default()
        .into_iter()
        .flatten()
        .collect();
    let tools = crate::nozzle_process::extruders_of(settings, nozzles.len());
    let finest = filaments
        .into_iter()
        .filter_map(|filament| {
            (tools.get(filament.saturating_sub(1)))
                .and_then(|tool| nozzles.get(*tool))
                .or(nozzles.first())
                .copied()
        })
        .filter(|nozzle| *nozzle > 0.0)
        .fold(0.0, |finest: f64, nozzle| {
            if finest == 0.0 {
                nozzle
            } else {
                finest.min(nozzle)
            }
        });
    Ok(edge_paint::run_filter_scale(finest))
}

/// Each layer of a painted object as colour is shared out over it: its
/// printed parts cut one by one, each with its cracks closed by itself,
/// then put together. As the reference has it
/// (MultiMaterialSegmentation.cpp, the start of `segmentation_by_painting`,
/// from the layer's regions as `PrintObjectSlice.cpp` cuts them part by
/// part): each piece is grown by ten times `SCALED_EPSILON`, a
/// micrometre, the pieces are united, islands and holes under 0.01 mm²
/// are dropped, and what is left is shrunk back. So two parts that
/// overlap or touch become one, and two that stand a few micrometres
/// apart keep the crack between them; the paint on the faces either side
/// of it colours the layer from there, as paint on the outside does, and
/// a part inside another keeps the colour painted on it.
///
/// Cutting the whole object as one mesh instead would fill such cracks
/// (they are far narrower than the closing radius) and leave only the
/// outside to share the layer out from.
///
/// Each is simplified by `simplify`, as the layers themselves are: paint cut
/// from the outline before that would leave steps of some micrometres in the
/// layer's edge wherever two colours meet, and tree supports are held up from
/// the corners of what hangs over.
///
/// Nothing is cut from `ends_at` up, where the object's own layers end
/// though the plate's go on.
pub(crate) fn outlines(
    object: &edge_3mf::Painted,
    ends_at: Option<f64>,
    planes: &[f64],
    making: edge_slice::Making,
    simplify: edge_geom::Coord,
    base: usize,
) -> Result<Vec<Vec<ExPolygon>>, ClipError> {
    /// Ten times the reference's `SCALED_EPSILON`, in scaled units.
    const MERGE: edge_geom::Coord = 1_000;
    /// The reference's `remove_small_and_small_holes` limit, in mm².
    const SMALL: f64 = 0.01;
    /// Five times `SCALED_EPSILON`, the reference's `expolygons_simplify`
    /// tolerance there.
    const SIMPLIFY: edge_geom::Coord = 500;
    let own = ends_at.map_or(planes.len(), |end| {
        planes.partition_point(|plane| *plane < end)
    });
    let parts = (object.parts.par_iter().enumerate())
        .map(|(at, part)| {
            edge_slice::slice_regions_by_object(
                &[edge_slice::Body {
                    solid: part,
                    negative: object.negative.as_ref(),
                    filament: base,
                    cut: (object.part_cuts.get(at)).map(|cut| (cut, object.negative_cut.as_ref())),
                }],
                &[object.object],
                &planes[..own],
                making,
                &[],
                simplify,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    (0..planes.len())
        .into_par_iter()
        .map(|layer| {
            let pieces: Vec<ExPolygon> = parts
                .iter()
                .filter_map(|part| part.get(layer))
                .flat_map(|part| part.regions.iter().cloned())
                .collect();
            if pieces.is_empty() {
                return Ok(Vec::new());
            }
            let mut merged = edge_clip::offset(&pieces, MERGE, edge_clip::Join::MITER)?;
            merged.retain(|piece| piece.area_mm2() >= SMALL);
            for piece in &mut merged {
                piece
                    .holes
                    .retain(|hole| hole.signed_area_mm2().abs() >= SMALL);
            }
            let shrunk = edge_clip::offset(&merged, -MERGE, edge_clip::Join::MITER)?;
            let mut simplified = edge_clip::simplify(&shrunk, SIMPLIFY)?;
            for piece in &mut simplified {
                drop_near_duplicates(&mut piece.contour);
                for hole in &mut piece.holes {
                    drop_near_duplicates(hole);
                }
                piece.holes.retain(|hole| !hole.points.is_empty());
            }
            simplified.retain(|piece| !piece.contour.points.is_empty());
            Ok(simplified)
        })
        .collect()
}

/// Takes out a corner closer than 0.01 mm to the one before it where the
/// outline barely turns there, by under 30 degrees seen from the corner
/// before: the reference's `remove_duplicates(MutablePolygon&, scaled_eps,
/// max_angle)` (MutablePolygon.cpp) as `segmentation_by_painting` calls
/// it. A ring left with under three corners is emptied.
fn drop_near_duplicates(ring: &mut edge_geom::Polygon) {
    const NEAR: i64 = 10_000;
    let cos_max_2 = (std::f64::consts::PI / 6.0).cos().powi(2);
    let points = &mut ring.points;
    if points.len() >= 3 {
        // From the second corner once round, the first staying, as the
        // reference's walk does: each corner is weighed against the last
        // one kept and the next one along.
        let count = points.len();
        let mut kept = Vec::with_capacity(count);
        kept.push(points[0]);
        for at in 1..count {
            let (prev, p, next) = (kept[kept.len() - 1], points[at], points[(at + 1) % count]);
            let v1 = ((p.x - prev.x) as f64, (p.y - prev.y) as f64);
            let v1_norm = v1.0 * v1.0 + v1.1 * v1.1;
            if v1_norm < (NEAR * NEAR) as f64 {
                let v2 = ((next.x - prev.x) as f64, (next.y - prev.y) as f64);
                let dot = v1.0 * v2.0 + v1.1 * v2.1;
                if dot * dot > cos_max_2 * v1_norm * (v2.0 * v2.0 + v2.1 * v2.1) {
                    continue;
                }
            }
            kept.push(p);
        }
        *points = kept;
    }
    if points.len() < 3 {
        points.clear();
    }
}

/// Which of `bodies` are painted parts of `object`, by their places; all of
/// its bodies where it is not known which.
pub(crate) fn painted_bodies(object: &edge_3mf::Painted, bodies: &[edge_3mf::Body]) -> Vec<usize> {
    let its: Vec<usize> = (bodies.iter().enumerate())
        .filter(|(_, body)| object.object.is_some() && body.object == object.object)
        .map(|(at, _)| at)
        .collect();
    if object.painted_parts.len() != its.len() {
        return its;
    }
    (its.into_iter().zip(&object.painted_parts))
        .filter(|(_, painted)| **painted)
        .map(|(at, _)| at)
        .collect()
}

/// Five times the reference's `EPSILON` (1e-4 mm), in scaled units.
const PAINT_OPENING: edge_geom::Coord = 500;
/// Ten times the reference's `EPSILON`, in scaled units.
const PAINT_MERGE: edge_geom::Coord = 1_000;

/// The region each colour goes to from each region it is painted over, by
/// the two; a pair that is missing goes to the colour's filament's own.
pub(crate) type Becomes = BTreeMap<(usize, usize), usize>;

/// Gives the painted areas of a layer to the filaments they are painted
/// for, and takes them from whichever had them: `painted` holds each
/// painted object's areas in turn. A layer that was all one filament's,
/// `base`, is first set down as that filament's.
///
/// What a filament keeps of what it had is opened by [`PAINT_OPENING`]
/// and what it is given is put together with it by a closing of
/// [`PAINT_MERGE`], as the reference does (PrintObjectSlice.cpp
/// `apply_mm_segmentation`). Painted areas are cut to the layer, whose
/// parts are each closed by themselves (`edge_slice`), so a crack between
/// two parts stays a crack when paint makes both sides one filament, and
/// is walled round, as in the reference. A colour goes, from each region it
/// is painted over, to the region the map beside its object's areas has for
/// the two, or else to its filament's own.
pub(crate) fn apply(
    layer: &mut LayerRegions,
    painted: &[(&[Share], &Becomes)],
    base: usize,
) -> Result<(), ClipError> {
    let regions = layer.regions.clone();
    // As cut they are the same until a later stage changes the one: then
    // what comes out is the same too.
    let both = layer.by_filament == layer.cut_by_filament;
    let shares = [&mut layer.by_filament, &mut layer.cut_by_filament];
    for shares in shares.into_iter().take(if both { 1 } else { 2 }) {
        if shares.is_empty() {
            *shares = vec![(base, regions.clone())];
        }
        let mut by_filament: BTreeMap<usize, Vec<ExPolygon>> = shares.drain(..).collect();
        let had = by_filament.clone();
        // What each filament keeps of what it had, and what it is given.
        let mut given: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
        let shared = (painted.iter())
            .flat_map(|(shares, becomes)| shares.iter().map(move |share| (share, *becomes)));
        for ((colour, area), becomes) in shared {
            let colour = usize::from(*colour);
            let area = edge_clip::intersection(area, &regions)?;
            if area.is_empty() {
                continue;
            }
            // Where each region it is painted over sends it. One place for
            // all, as nearly always, takes the area whole.
            let mut goes: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
            let mut stays = false;
            for (under, had) in &had {
                let to = becomes.get(&(*under, colour)).copied();
                // What the paint does not change is left alone.
                if to == Some(*under) {
                    stays = true;
                    continue;
                }
                let to = to.unwrap_or(colour);
                let own = edge_clip::intersection(&area, had)?;
                if !own.is_empty() {
                    goes.entry(to).or_default().extend(own);
                }
            }
            let goes = match goes.len() {
                0 => continue,
                1 if !stays => goes.into_keys().map(|to| (to, area.clone())).collect(),
                _ => goes,
            };
            let whole = (goes.len() == 1)
                .then(|| goes.keys().next().copied())
                .flatten();
            for (_, own) in given.iter_mut().filter(|(is, _)| Some(**is) != whole) {
                *own = edge_clip::difference(own, &area)?;
            }
            for (to, area) in goes {
                for (_, own) in by_filament.iter_mut().filter(|(is, _)| **is != to) {
                    *own = edge_clip::difference(own, &area)?;
                }
                let own = given.entry(to).or_default();
                own.extend(area);
                *own = edge_clip::union_ex(own)?;
            }
        }
        // What is left of a filament's own once paint is taken out of it
        // is opened by 5 `EPSILON`, as the reference filters it: the
        // painted areas do not match the layer's to the nanometre, and
        // taking one from the other leaves slits and slivers that would
        // otherwise be walled round (PrintObjectSlice.cpp
        // `apply_mm_segmentation`: "Filter out unprintable polygons
        // produced by subtraction"). What it is given is added after.
        for (filament, own) in by_filament.iter_mut() {
            if !given.keys().any(|colour| colour != filament) {
                continue;
            }
            *own = edge_clip::opening(own, PAINT_OPENING, edge_clip::Join::MITER)?;
        }
        // Put together by a closing of 10 `EPSILON`, as the reference
        // merges the pieces a region is given from several (`ByRegion`
        // `needs_merge`, `closing_ex(..., 10. * EPSILON)`): the pieces
        // were cut from outlines that meet only to within a hair, and
        // united as they are they would leave slits between them.
        for (colour, area) in given {
            let own = by_filament.entry(colour).or_default();
            if own.is_empty() {
                *own = area;
            } else {
                own.extend(area);
                *own = edge_clip::closing(own, PAINT_MERGE, edge_clip::Join::MITER)?;
            }
        }
        *shares = by_filament
            .into_iter()
            .filter(|(_, own)| !own.is_empty())
            .collect();
    }
    if both {
        (layer.cut_by_filament).clone_from(&layer.by_filament);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use edge_geom::{Point2, Polygon};

    use super::*;

    #[test]
    fn runs_are_scaled_by_the_nozzles_of_the_filaments_on_the_part() {
        // Filaments 1 and 2 print from the second nozzle, 3 from the first.
        let settings = Settings::from_json(
            r#"{"nozzle_diameter": ["0.2", "0.4"],
                "extruder_variant_list": ["Direct Drive Standard,Direct Drive High Flow",
                    "Direct Drive Standard,Direct Drive High Flow"],
                "filament_diameter": ["1.75", "1.75", "1.75"],
                "filament_map": ["2", "2", "1"]}"#,
        )
        .unwrap();
        assert_eq!(run_scale(&settings, [1, 2]).unwrap(), 1.0);
        assert_eq!(run_scale(&settings, [1, 3]).unwrap(), 0.5);
    }

    fn block(x0: f64, x1: f64) -> Vec<ExPolygon> {
        vec![ExPolygon {
            contour: Polygon {
                points: [(x0, 0.0), (x1, 0.0), (x1, 10.0), (x0, 10.0)]
                    .map(|(x, y)| Point2::from_mm(x, y))
                    .to_vec(),
            },
            holes: Vec::new(),
        }]
    }

    /// A painted object of two boxes side by side, `gap` mm apart.
    fn two_boxes(gap: f32) -> edge_3mf::Painted {
        let cube = |min: [f32; 3], max: [f32; 3]| {
            edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(min, max))
        };
        edge_3mf::Painted {
            name: String::new(),
            object: None,
            negative: None,
            facets: Vec::new(),
            parts: vec![
                cube([0.0, 0.0, 0.0], [10.0, 10.0, 1.0]),
                cube([10.0 + gap, 0.0, 0.0], [20.0, 10.0, 1.0]),
            ],
            painted_parts: Vec::new(),
            part_cuts: Vec::new(),
            negative_cut: None,
        }
    }

    #[test]
    fn parts_a_micrometre_apart_are_one_outline_and_wider_cracks_stay() {
        let touching = outlines(&two_boxes(0.001), None, &[0.5], 0.into(), 0, 1).unwrap();
        assert_eq!(touching[0].len(), 1);
        assert!((area(&touching[0]) - 200.0).abs() < 0.01);
        // Three micrometres is more than growing each side by one closes,
        // and the crack between the boxes is kept.
        let apart = outlines(&two_boxes(0.003), None, &[0.5], 0.into(), 0, 1).unwrap();
        assert_eq!(apart[0].len(), 2);
    }

    #[test]
    fn paint_is_cut_from_the_outline_the_layer_has() {
        // Round, 16 mm across with 288 sides: the corners stand 1.9 µm out
        // from the lines past them, so the layers, simplified by 2.5, have
        // every other one at most.
        let rim = |at: usize, z: f64| -> [f32; 3] {
            let turn = std::f64::consts::TAU * at as f64 / 288.0;
            [
                (8.0 * turn.cos()) as f32,
                (8.0 * turn.sin()) as f32,
                z as f32,
            ]
        };
        let mut soup = Vec::new();
        for at in 0..288 {
            let (a, b) = (rim(at, 0.0), rim(at + 1, 0.0));
            let (c, d) = (rim(at, 1.0), rim(at + 1, 1.0));
            soup.extend([[a, b, d], [a, d, c]]);
            soup.extend([[[0.0, 0.0, 0.0], b, a], [[0.0, 0.0, 1.0], c, d]]);
        }
        let mut object = two_boxes(1.0);
        object.parts = vec![edge_mesh::Mesh::from_triangle_soup(soup)];
        let layer = edge_slice::slice_regions_by_object(
            &[edge_slice::Body {
                solid: &object.parts[0],
                negative: None,
                filament: 1,
                cut: None,
            }],
            &[None],
            &[0.5],
            0,
            &[],
            2_500,
        )
        .unwrap();
        let count = |outline: &[ExPolygon]| outline[0].contour.points.len();
        assert!(
            count(&layer[0].regions) < 200,
            "{}",
            count(&layer[0].regions)
        );
        let painted = outlines(&object, None, &[0.5], 0.into(), 2_500, 1).unwrap();
        // Nothing of either lies outside the other: colours put side by side
        // have the layer's edge and no steps in it.
        for (one, other) in [
            (&layer[0].regions, &painted[0]),
            (&painted[0], &layer[0].regions),
        ] {
            let out = edge_clip::difference(one, other).unwrap();
            assert!(area(&out) < 1e-6, "{}", area(&out));
        }
        // As cut it is another outline, 0.05 mm² larger.
        let as_cut = outlines(&object, None, &[0.5], 0.into(), 0, 1).unwrap();
        assert_eq!(count(&as_cut[0]), 288);
        assert!(area(&as_cut[0]) - area(&painted[0]) > 0.03);
    }

    #[test]
    fn near_duplicate_corners_go_only_where_the_outline_runs_on() {
        let ring = |points: &[(f64, f64)]| Polygon {
            points: points.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
        };
        // A corner 5 µm along a straight edge goes; one 5 µm off at a
        // right angle to where the outline goes on stays, as does
        // everything 0.01 mm or more apart.
        let mut straight = ring(&[
            (0.0, 0.0),
            (5.0, 0.0),
            (5.005, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
        ]);
        drop_near_duplicates(&mut straight);
        assert_eq!(straight.points.len(), 4);
        let mut turning = ring(&[
            (0.0, 0.0),
            (5.0, 0.0),
            (5.0, 0.005),
            (10.0, 0.005),
            (10.0, 10.0),
        ]);
        drop_near_duplicates(&mut turning);
        assert_eq!(turning.points.len(), 5);
        let mut tiny = ring(&[(0.0, 0.0), (0.001, 0.0), (0.002, 0.0)]);
        drop_near_duplicates(&mut tiny);
        assert!(tiny.points.is_empty());
    }

    fn area(regions: &[ExPolygon]) -> f64 {
        regions.iter().map(ExPolygon::area_mm2).sum()
    }

    #[test]
    fn paint_moves_material_from_one_filament_to_another() {
        let own = BTreeMap::new();
        // A layer all in filament 1, a quarter of it painted for 3.
        let mut layer = LayerRegions {
            z: 0.1,
            regions: block(0.0, 20.0),
            by_filament: Vec::new(),
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        apply(&mut layer, &[(&[(3, block(15.0, 30.0))], &own)], 1).unwrap();
        let shares: Vec<(usize, f64)> = layer
            .by_filament
            .iter()
            .map(|(filament, own)| (*filament, area(own).round()))
            .collect();
        assert_eq!(shares, [(1, 150.0), (3, 50.0)]);
        // What is cut is what is printed so far, and is shared out alike.
        assert_eq!(layer.cut_by_filament, layer.by_filament);

        // Painted for the filament it already is, nothing moves; painted
        // over another's, that one gives way.
        apply(
            &mut layer,
            &[
                (&[(1, block(0.0, 5.0))], &own),
                (&[(1, block(15.0, 18.0))], &own),
            ],
            1,
        )
        .unwrap();
        let shares: Vec<(usize, f64)> = layer
            .by_filament
            .iter()
            .map(|(filament, own)| (*filament, area(own).round()))
            .collect();
        assert_eq!(shares, [(1, 180.0), (3, 20.0)]);
        // What a filament is given joins what it had.
        assert_eq!(layer.by_filament[0].1.len(), 1);

        // With nothing painted a layer is still set down as its filament's.
        let mut plain = LayerRegions {
            z: 0.3,
            regions: block(0.0, 20.0),
            by_filament: Vec::new(),
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        apply(&mut plain, &[], 2).unwrap();
        assert_eq!(plain.by_filament.len(), 1);
        assert_eq!(plain.by_filament[0].0, 2);
    }

    fn read(json: &str, classic: bool, painted: bool) -> (PaintSettings, Vec<String>) {
        let asked = read_all(json, classic, painted);
        (asked.paint, asked.notes)
    }

    fn read_all(json: &str, classic: bool, painted: bool) -> Asked {
        let outer = Flow::new(0.45, 0.1, 0.4).unwrap();
        let inner = Flow::new(0.45, 0.1, 0.4).unwrap();
        settings(
            &Settings::from_json(json).unwrap(),
            (&outer, &inner),
            &[],
            classic,
            painted,
        )
        .unwrap()
    }

    #[test]
    fn shells_and_small_areas_come_from_the_profile() {
        let (paint, notes) = read(
            r#"{"top_shell_layers": "5", "top_shell_thickness": "1.4",
                "bottom_shell_layers": "0", "bottom_shell_thickness": "1"}"#,
            false,
            true,
        );
        assert_eq!((paint.top.layers, paint.top.thickness), (5, 1.4));
        assert_eq!((paint.bottom.layers, paint.bottom.thickness), (0, 0.0));
        assert_eq!(paint.lines.small, edge_geom::scaled(0.1125));
        assert!(paint.lines.gaps_filled);
        assert!(!paint.depth.bounded());
        assert!(notes.is_empty(), "{notes:?}");

        let (paint, notes) = read(
            r#"{"gap_infill_speed": ["0"], "interlocking_beam": "1"}"#,
            false,
            true,
        );
        assert!(paint.lines.small > edge_geom::scaled(0.3));
        assert!(!paint.lines.gaps_filled);
        assert!(paint.depth.beam);
        assert!(notes.is_empty(), "{notes:?}");
        // Unpainted, the beam is not even read.
        let (paint, notes) = read(r#"{"interlocking_beam": "1"}"#, false, false);
        assert!(!paint.depth.beam);
        assert!(notes.is_empty());
    }

    #[test]
    fn a_bounded_depth_is_worked_out_from_the_walls() {
        // Unlimited, the default: nothing is bounded and no notch is cut,
        // whatever the notch is set to.
        let (paint, _) = read(
            r#"{"mmu_segmented_region_interlocking_depth": "0.3"}"#,
            false,
            true,
        );
        assert_eq!(paint.depth.band, 0.0);
        assert_eq!(paint.depth.interlocking, 0.0);
        // Three walls of 0.45 mm at 0.1 mm layers: the reference's 1.435675,
        // the notch at its default 0.1 mm.
        let (paint, notes) = read(
            r#"{"paint_depth_mode": "walls", "paint_depth_walls": "3",
                "mmu_segmented_region_interlocking_depth": "0.1"}"#,
            false,
            true,
        );
        assert!((f64::from(paint.depth.band) - 1.435675).abs() < 1e-5);
        assert_eq!(paint.depth.normal, paint.depth.band);
        assert!((f64::from(paint.depth.interlocking) - 0.1).abs() < 1e-6);
        assert!((f64::from(paint.depth.wall_stack) - 0.87854).abs() < 1e-5);
        assert!((f64::from(paint.depth.min_claim_width) - 0.45).abs() < 1e-6);
        assert!(notes.is_empty(), "{notes:?}");
        // A region of the object with wider walls takes the band and what is
        // too small further, whichever comes first; the notch stays with the
        // narrower inner wall.
        let walls = |width: f64| Flow::new(width, 0.1, 0.4).unwrap();
        let (narrow, wide) = (walls(0.45), walls(0.7));
        let own = Settings::from_json(
            r#"{"paint_depth_mode": "walls", "paint_depth_walls": "3",
                "mmu_segmented_region_interlocking_depth": "9"}"#,
        )
        .unwrap();
        let of = |first: &Flow, other: &Flow| {
            settings(&own, (first, first), &[(&own, *other, *other)], false, true)
                .unwrap()
                .paint
        };
        let (paint, turned) = (of(&narrow, &wide), of(&wide, &narrow));
        assert_eq!(paint, turned);
        let of_wide = 3.25 * wide.spacing + 2.0 * (wide.width - wide.spacing);
        assert!((f64::from(paint.depth.band) - of_wide).abs() < 1e-5);
        let notch = 0.25 * narrow.spacing;
        assert!((f64::from(paint.depth.interlocking) - notch).abs() < 1e-6);
        assert!((f64::from(paint.depth.min_claim_width) - 0.7).abs() < 1e-6);
        assert_eq!(paint.lines.small, edge_geom::scaled(0.175));
        assert_eq!(paint.lines.wall_width, wide.scaled_width());
        // Solid interfaces are forced with a bounded depth on paint, unless
        // turned off; never with an unlimited one.
        let forced = |json: &str, painted: bool| read_all(json, false, painted).shells_apart;
        assert!(forced(r#"{"paint_depth_mode": "walls"}"#, true));
        assert!(!forced(r#"{"paint_depth_mode": "walls"}"#, false));
        assert!(!forced(
            r#"{"paint_depth_mode": "walls", "paint_depth_solid_interfaces": "0"}"#,
            true
        ));
        assert!(!forced(r#"{}"#, true));
        // One wall with classic walls is floored at the wall stack, and the
        // notch then has no room.
        let (paint, _) = read(
            r#"{"paint_depth_mode": "walls", "paint_depth_walls": "1",
                "mmu_segmented_region_interlocking_depth": "0.1"}"#,
            true,
            true,
        );
        assert!((f64::from(paint.depth.band) - 0.87854).abs() < 1e-5);
        assert_eq!(paint.depth.interlocking, 0.0);
        // Millimetres as set, the notch as set.
        let (paint, notes) = read(
            r#"{"paint_depth_mode": "millimeters", "paint_depth_mm": "3",
                "mmu_segmented_region_interlocking_depth": "0.5",
                "paint_depth_solid_interfaces": "0", "paint_infill_override": "0"}"#,
            false,
            true,
        );
        assert_eq!(paint.depth.band, 3.0);
        assert_eq!(paint.depth.interlocking, 0.5);
        assert!(notes.is_empty(), "{notes:?}");
        // The fill behind the paint follows it, but where that is turned
        // off with a depth.
        let fills = |json: &str| read_all(json, false, true).fills;
        assert!(fills(r#"{}"#));
        assert!(fills(r#"{"paint_infill_override": "0"}"#));
        assert!(fills(r#"{"paint_depth_mode": "walls"}"#));
        assert!(!fills(
            r#"{"paint_depth_mode": "walls", "paint_infill_override": "0"}"#
        ));
    }

    #[test]
    fn paint_goes_through_the_most_layers_a_region_asks_for() {
        let of = |regions: &[&str]| {
            let regions: Vec<Settings> = (regions.iter())
                .map(|json| Settings::from_json(json).unwrap())
                .collect();
            shells(&regions).unwrap()
        };
        let shell = |layers, thickness, penetration| Shell {
            layers,
            thickness,
            penetration,
        };
        let five = r#"{"top_shell_layers": "5", "top_shell_thickness": "0.8",
            "bottom_shell_layers": "0", "bottom_shell_thickness": "2"}"#;
        assert_eq!(of(&[five]), (shell(5, 0.8, 0), shell(0, 0.0, 0)));
        // Layers of its own stand in the shell's place, more or fewer, and
        // where there is no shell.
        let own = r#"{"top_shell_layers": "5", "top_shell_thickness": "0.8",
            "top_color_penetration_layers": "3", "bottom_shell_layers": "0",
            "bottom_color_penetration_layers": "2"}"#;
        assert_eq!(of(&[own]), (shell(0, 0.0, 3), shell(0, 0.0, 2)));
        // Beside a region that has none, its shell counts too.
        assert_eq!(of(&[five, own]), (shell(5, 0.8, 3), shell(0, 0.0, 2)));
    }

    #[test]
    fn an_old_projects_region_width_becomes_a_depth_in_millimetres() {
        let mut old = Settings::from_json(r#"{"mmu_segmented_region_max_width": "2.5"}"#).unwrap();
        migrate_legacy_depth(&mut old);
        assert_eq!(old.text("paint_depth_mode"), Some("millimeters"));
        assert_eq!(old.float("paint_depth_mm").unwrap(), Some(2.5));
        assert_eq!(
            old.float("mmu_segmented_region_max_width").unwrap(),
            Some(0.0)
        );
        // Nothing, or a mode of its own, is left alone.
        let mut zero = Settings::from_json(r#"{"mmu_segmented_region_max_width": "0"}"#).unwrap();
        migrate_legacy_depth(&mut zero);
        assert_eq!(zero.text("paint_depth_mode"), None);
        let mut set = Settings::from_json(
            r#"{"mmu_segmented_region_max_width": "2", "paint_depth_mode": "walls"}"#,
        )
        .unwrap();
        migrate_legacy_depth(&mut set);
        assert_eq!(set.text("paint_depth_mode"), Some("walls"));
    }

    #[test]
    fn a_colour_goes_where_each_region_under_it_sends_it() {
        // Three regions side by side, all under one strip of colour 2: the
        // first gives it to a region of its own, the second overrides it,
        // the third has nothing to say.
        let layer = || LayerRegions {
            z: 0.1,
            regions: block(0.0, 9.0),
            by_filament: vec![
                (1, block(6.0, 9.0)),
                (70, block(0.0, 3.0)),
                (71, block(3.0, 6.0)),
            ],
            cut_by_filament: Vec::new(),
            open_chains: 0,
        };
        let becomes = Becomes::from([((70, 2), 80), ((71, 2), 71)]);
        let paint = [(2_u8, block(0.0, 9.0))];
        let mut painted = layer();
        apply(&mut painted, &[(&paint, &becomes)], 1).unwrap();
        let by: Vec<usize> = painted.by_filament.iter().map(|(key, _)| *key).collect();
        assert_eq!(by, [2, 71, 80]);
        // As cut it was all filament 1's, which says nothing of the colour.
        let cut: Vec<usize> = (painted.cut_by_filament.iter())
            .map(|(key, _)| *key)
            .collect();
        assert_eq!(cut, [2]);
        let area = |of: usize| -> f64 {
            (painted.by_filament.iter())
                .filter(|(key, _)| *key == of)
                .flat_map(|(_, own)| own.iter().map(ExPolygon::area_mm2))
                .sum()
        };
        let whole: f64 = block(0.0, 3.0).iter().map(ExPolygon::area_mm2).sum();
        for key in by {
            assert!(
                (area(key) - whole).abs() < 1e-3 * whole,
                "{key}: {}",
                area(key)
            );
        }
    }
}
