//! Which walls are light enough for a dark flush in the sparse fill behind
//! them to show through, and the solid band that keeps it from them
//! (`flush_light_wall_protection`; LightWallProtection.cpp).

use edge_config::{ConfigError, Settings, mixed::Mixed};
use edge_geom::{Coord, ExPolygon};
use edge_infill::band;
use edge_perimeter::Perimeters;
use edge_tower::TowerSettings;
use rayon::prelude::*;

use crate::Failure;
use crate::features::Features;

/// Whether the changes of a plate printed in `filaments` filaments, with a
/// tower for all of it, purge into the sparse fill
/// (`plate_flushes_into_infill`).
pub(crate) fn flushes(
    settings: &Settings,
    plate: usize,
    filaments: usize,
) -> Result<bool, Failure> {
    if filaments < 2 || settings.flag("spiral_mode")? == Some(true) {
        return Ok(false);
    }
    let tower = TowerSettings::from_settings(settings, plate)?;
    Ok(tower.bambu_tower || tower.purge_in_tower)
}

/// How bright a colour is, from 0 to 1; none where the text is no colour
/// (`filament_color_brightness`).
fn brightness(colour: &str) -> Option<f64> {
    let hex = colour.trim().strip_prefix('#')?;
    if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [r, g, b, _] = crate::flush::rgba(colour);
    let [r, g, b] = [r, g, b].map(|part| f64::from(part) / 255.0);
    Some(0.2126 * r + 0.7152 * g + 0.0722 * b)
}

/// The colours a region's walls are seen in.
pub(crate) struct Colours<'a> {
    own: &'a [String],
    mixed: &'a Mixed,
}

impl<'a> Colours<'a> {
    pub(crate) fn of(plate: &'a Settings, mixed: &'a Mixed) -> Self {
        Self {
            own: plate.texts("filament_colour").unwrap_or_default(),
            mixed,
        }
    }

    /// Whether `filament` is as bright as `least`: a mixed one by the colour
    /// it mixes to, and a picture, which has no one colour, not.
    fn light(&self, filament: usize, walls: usize, least: f64) -> bool {
        let picture =
            |row: &edge_config::mixed::Row| row.turns == edge_config::mixed::Turns::Picture;
        let bright = match self.mixed.row(filament) {
            Some(row) if picture(row) => None,
            Some(_) => (self.mixed.colour(filament, self.own, walls))
                .as_deref()
                .and_then(brightness),
            None => (filament.checked_sub(1))
                .and_then(|at| self.own.get(at))
                .and_then(|own| brightness(own)),
        };
        bright.is_some_and(|bright| bright > least - 1e-4)
    }
}

/// How deep, in mm, the band behind a region's walls is, 0 for none: where
/// the region's object flushes into its sparse fill and protects light walls,
/// the region has both, and its walls, inner and outer, are light
/// (`light_wall_band_depths`). `set` are the region's settings.
pub(crate) fn depth(
    set: &Settings,
    features: &Features,
    walls: usize,
    density: f64,
    colours: &Colours<'_>,
) -> Result<f64, ConfigError> {
    let on = |key: &str| -> Result<bool, ConfigError> { Ok(set.flag(key)? == Some(true)) };
    if walls == 0
        || density <= 0.0
        || !on("flush_light_wall_protection")?
        || !on("flush_into_infill")?
    {
        return Ok(0.0);
    }
    let depth = set.float("flush_light_wall_depth")?.unwrap_or(0.8);
    let least = match set.float_or_percent("flush_light_wall_brightness")? {
        Some(
            edge_config::FloatOrPercent::Percent(own) | edge_config::FloatOrPercent::Value(own),
        ) => 0.01 * own,
        None => 0.85,
    };
    let light = |filament: usize| colours.light(filament, walls, least);
    let behind_light = light(features.outer_wall()) && light(features.wall);
    Ok(if behind_light { depth.max(0.0) } else { 0.0 })
}

/// The ground of each region's band on each layer
/// (`PrintObject::prepare_light_wall_bands`), nothing where none has one.
/// `width` is how wide a region's sparse lines are on a layer.
pub(crate) fn grounds(
    depths: &[f64],
    walls_by: &[Vec<Perimeters>],
    width: &(dyn Fn(usize, usize) -> Result<Coord, Failure> + Sync),
) -> Result<Vec<Vec<Vec<ExPolygon>>>, Failure> {
    if depths.iter().all(|depth| *depth <= 0.0) {
        return Ok(Vec::new());
    }
    let count = walls_by.first().map_or(0, Vec::len);
    let by_layer = (0..count)
        .into_par_iter()
        .map(|index| {
            let has = |slot: usize| depths[slot] > 0.0 && !walls_by[slot][index].infill.is_empty();
            if !(0..walls_by.len()).any(has) {
                return Ok(vec![Vec::new(); walls_by.len()]);
            }
            // What the walls of the layer enclose, as one area where regions
            // share their walls: the depth counts from walls only.
            let inside: Vec<ExPolygon> = (walls_by.iter())
                .flat_map(|layers| {
                    let own = &layers[index];
                    match own.infill_no_overlap.is_empty() {
                        true => &own.infill,
                        false => &own.infill_no_overlap,
                    }
                })
                .cloned()
                .collect();
            let inside = band::enclosed(&inside)?;
            (0..walls_by.len())
                .map(|slot| {
                    if !has(slot) {
                        return Ok(Vec::new());
                    }
                    let fill = &walls_by[slot][index].infill;
                    let wide = width(slot, index)?;
                    Ok(band::ground(fill, &inside, depths[slot], wide)?)
                })
                .collect::<Result<Vec<_>, Failure>>()
        })
        .collect::<Result<Vec<_>, Failure>>()?;
    let mut by_slot = vec![Vec::with_capacity(count); walls_by.len()];
    for layer in by_layer {
        for (slot, own) in layer.into_iter().enumerate() {
            by_slot[slot].push(own);
        }
    }
    Ok(by_slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::regions::tests::two_cubes;

    #[test]
    fn a_colour_is_as_bright_as_it_looks() {
        for (colour, bright) in [
            ("#FFFFFF", Some(1.0)),
            ("#00FF00", Some(0.7152)),
            ("#000000FF", Some(0.0)),
            ("none", None),
            ("#FFF", None),
        ] {
            assert_eq!(brightness(colour), bright, "{colour}");
        }
    }

    #[test]
    fn a_mixed_filament_is_as_bright_as_its_mix() {
        let plate =
            Settings::from_json(r##"{"filament_colour": ["#FFFFFF", "#F0F0F0", "#000000"]}"##)
                .unwrap();
        let mixed = Mixed::parse("1,2,1,1,50;1,3,1,1,50", 3);
        let colours = Colours::of(&plate, &mixed);
        let light: Vec<bool> = (0..=6).map(|at| colours.light(at, 2, 0.85)).collect();
        assert_eq!(light, [false, true, true, false, true, false, false]);
    }

    #[test]
    fn both_kinds_of_wall_and_sparse_fill_are_asked_for() {
        let depth_with = |more: &str, walls: usize, density: f64| {
            let set = Settings::from_json(&format!(
                r##"{{"filament_colour": ["#FFFFFF", "#202020"], "flush_into_infill": "1",
                     "flush_light_wall_protection": "1", "wall_filament": "1"{more}}}"##
            ))
            .unwrap();
            let features = Features::of_part(&set, (None, &[]), (None, &[]));
            let mixed = Mixed::default();
            depth(&set, &features, walls, density, &Colours::of(&set, &mixed)).unwrap()
        };
        assert_eq!(depth_with("", 2, 15.0), 0.8);
        let deeper = r#", "flush_light_wall_depth": "1.5""#;
        assert_eq!(depth_with(deeper, 2, 15.0), 1.5);
        assert_eq!(depth_with("", 0, 15.0), 0.0);
        assert_eq!(depth_with("", 2, 0.0), 0.0);
        for dark in ["outer_wall_filament", "wall_filament"] {
            let dark = format!(r#", "outer_wall_filament": "1", "{dark}": "2""#);
            assert_eq!(depth_with(&dark, 2, 15.0), 0.0, "{dark}");
        }
    }

    /// The filaments (from 1) each cube's bands are laid in, and whether
    /// any of its sparse fill is in a filament not its own.
    fn bands(process: &str) -> [(Vec<usize>, bool); 2] {
        const SECOND: [(&str, &str); 3] = [
            ("wall_filament", "2"),
            ("sparse_infill_filament", "2"),
            ("solid_infill_filament", "2"),
        ];
        const PLATE: &str = r#"{"layer_height": "0.2", "initial_layer_print_height": "0.2",
            "enable_prime_tower": "1", "wipe_tower_x": "60", "wipe_tower_y": "60",
            "filament_diameter": ["1.75", "1.75"], "skirt_loops": "0", "#;
        let process = PLATE.replacen("\"skirt", &format!("{process}, \"skirt"), 1);
        let process = format!("{}}}", process.trim_end_matches([' ', ',']));
        let sliced = two_cubes(&[], &SECOND, Vec::new(), Vec::new(), &process);
        let mut out = [(Vec::new(), false), (Vec::new(), false)];
        for entry in &sliced.entries {
            let filament = sliced.slots[entry.filament];
            for path in &sliced.fills_by[entry.filament][entry.layer] {
                let Some(at) = path.points.first() else {
                    continue;
                };
                let cube = usize::from(edge_geom::unscaled(at.x) > 12.0);
                if path.is_band() && !out[cube].0.contains(&filament) {
                    out[cube].0.push(filament);
                }
                out[cube].1 |=
                    path.role == edge_extrusion::Role::SparseInfill && filament != cube + 1;
            }
        }
        out
    }

    #[test]
    fn a_light_wall_has_a_band_of_its_own_filament_and_a_dark_one_none() {
        const ON: &str = r##""filament_colour": ["#FFFFFF", "#202020"],
            "flush_into_infill": "1", "flush_light_wall_protection": "1""##;
        let light = || (vec![1], true);
        let [first, second] = bands(ON);
        assert_eq!(first, light());
        assert!(second.0.is_empty());
        // Nor is anything flushed into it where all else of the object takes
        // a flush.
        let all = format!(r#"{ON}, "flush_into_objects": "1""#);
        assert_eq!(bands(&all)[0].0, [1]);
        for (off, other) in [
            ("#FFFFFF", "#D0D0D0"),
            (
                r#""flush_light_wall_protection": "1""#,
                r#""flush_light_wall_protection": "0""#,
            ),
            (r#""flush_into_infill": "1""#, r#""flush_into_infill": "0""#),
        ] {
            assert!(bands(&ON.replace(off, other))[0].0.is_empty(), "{other}");
        }
        // Less bright is enough where that is what is asked.
        let least = ON.replace("#FFFFFF", "#D0D0D0");
        let least = format!(r#"{least}, "flush_light_wall_brightness": "80%""#);
        assert_eq!(bands(&least)[0], light());
    }
}
