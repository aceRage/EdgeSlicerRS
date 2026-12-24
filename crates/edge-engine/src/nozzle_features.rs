//! What a region prints with where its features' filaments print from
//! nozzles of two sizes, 0.4 mm walls round 0.8 mm sparse fill: each
//! setting from the process of the nozzle that prints what it is about
//! (NozzleProcess.cpp `stamp_nozzle_line_widths`, `role_widths`,
//! `stamp_nozzle_region_values`, `region_key_role`), and each line's width
//! by the nozzle that lays it (PrintRegion.cpp `PrintRegion::flow`,
//! LayerRegion.cpp `LayerRegion::flow`; [`edge_extrusion::FeatureLines`]).
//!
//! Not as the reference: `bridge_line_width` for a wall over air is the
//! walls' nozzle's. The reference has one for a region, the solid fill's
//! nozzle's, and lays the walls over air as wide as that asks.

use std::borrow::Cow;
use std::collections::BTreeMap;

use edge_config::{Settings, Value};
use edge_extrusion::FeatureTexts;

use crate::features::Features;

/// What a region's nozzles change of the plate's settings.
#[derive(Debug, Default)]
pub(crate) struct Own {
    pub(crate) settings: BTreeMap<String, String>,
    /// Each feature's widths, where they are not all of one nozzle.
    pub(crate) lines: Option<[FeatureTexts; 6]>,
}

impl Own {
    pub(crate) fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.lines.is_none()
    }

    /// Whether `key` is another here than the plate's: from the nozzle of
    /// what it is about, or, for what each feature's lines are measured by
    /// ([`FeatureTexts`]), from that of any feature.
    pub(crate) fn has(
        &self,
        nozzle: &[BTreeMap<String, String>],
        features: &Features,
        key: &str,
    ) -> bool {
        let own = |filament: &usize| {
            (filament.checked_sub(1).and_then(|at| nozzle.get(at)))
                .is_some_and(|own| own.contains_key(key))
        };
        self.settings.contains_key(key) || LINES.contains(&key) && features.used().iter().any(own)
    }
}

/// The settings of [`FeatureTexts`].
const LINES: [&str; 5] = [
    "nozzle_diameter",
    "initial_layer_line_width",
    "line_width",
    "bridge_line_width",
    "internal_solid_infill_line_width",
];

/// What a region setting is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum About {
    Outer,
    Walls,
    Sparse,
    Solid,
    Top,
    Bottom,
    Ironing,
}

/// `region_key_role`, with the widths' roles of `role_widths`.
fn about(key: &str) -> About {
    match key {
        "outer_wall_line_width" => return About::Outer,
        // The inner walls' nozzle stands for the region where one does.
        "inner_wall_line_width"
        | "line_width"
        | "initial_layer_line_width"
        | "nozzle_diameter"
        | "only_one_wall_top"
        | "min_width_top_surface"
        | "top_bottom_infill_wall_overlap" => return About::Walls,
        "top_surface_line_width" => return About::Top,
        "infill_complete_top" => return About::Solid,
        _ => {}
    }
    let starts = |with: &[&str]| with.iter().any(|start| key.starts_with(start));
    if starts(&["ironing"]) {
        About::Ironing
    } else if starts(&["top_surface_"]) {
        About::Top
    } else if starts(&["bottom_surface_"]) {
        About::Bottom
    } else if starts(&["top_", "bottom_"]) || key.contains("solid") || key.contains("bridge") {
        About::Solid
    } else if key.contains("infill")
        || starts(&[
            "lightning_",
            "lateral_lattice",
            "gyroid",
            "fill_",
            "skin_",
            "skeleton_",
            "locked_",
            "adaptive_infill",
        ])
    {
        About::Sparse
    } else {
        About::Walls
    }
}

/// The widths a region's lines have, for which a 0 stands for `line_width`
/// (NozzleProcess.cpp `nozzle_line_width_keys`).
const WIDTHS: [&str; 7] = [
    "outer_wall_line_width",
    "inner_wall_line_width",
    "sparse_infill_line_width",
    "internal_solid_infill_line_width",
    "top_surface_line_width",
    "skin_infill_line_width",
    "skeleton_infill_line_width",
];

/// `nozzle` without the widths that the plate leaves to `line_width` where
/// the region sets that one itself: they are its width then, and not that
/// of the nozzle's process (PrintObject.cpp `region_config_from_model_volume`).
fn with_own_line_width<'a>(
    nozzle: &'a [BTreeMap<String, String>],
    plate: &Settings,
    overrides: &BTreeMap<String, String>,
) -> Cow<'a, [BTreeMap<String, String>]> {
    if !overrides.contains_key("line_width") {
        return Cow::Borrowed(nozzle);
    }
    let left = |key: &str| {
        (plate.texts(key).and_then(|texts| texts.first()))
            .and_then(|text| text.trim().trim_end_matches('%').parse::<f64>().ok())
            .is_none_or(|width| width == 0.0)
    };
    let mut nozzle = nozzle.to_vec();
    for key in WIDTHS.into_iter().filter(|key| left(key)) {
        for own in &mut nozzle {
            own.remove(key);
        }
    }
    Cow::Owned(nozzle)
}

/// What a region whose features are in `features` prints with, `nozzle`
/// being what each filament's nozzle changes of the plate's settings
/// (`crate::nozzle_process::filament_overrides`) and `overrides` what the
/// region sets itself, which wins over it.
pub(crate) fn of_region(
    nozzle: &[BTreeMap<String, String>],
    plate: &Settings,
    features: &Features,
    overrides: &BTreeMap<String, String>,
) -> Own {
    let nozzle = &*with_own_line_width(nozzle, plate, overrides);
    let none = BTreeMap::new();
    let of =
        |filament: usize| (filament.checked_sub(1).and_then(|at| nozzle.get(at))).unwrap_or(&none);
    let used = features.used();
    let walls = of(features.wall);
    if used.iter().all(|filament| of(*filament) == walls) {
        return Own {
            settings: walls.clone(),
            lines: None,
        };
    }
    // Solid fill inside a part that is solid throughout goes with the
    // sparse, whichever process makes it so.
    let density = (overrides.get("sparse_infill_density"))
        .or_else(|| of(features.lines()[2]).get("sparse_infill_density"));
    let features = match density {
        Some(text) => {
            let mut settings = Settings::default();
            settings.insert("sparse_infill_density", Value::One(text.clone()));
            features.laid_by(&settings)
        }
        None => features.laid_by(plate),
    };
    let lines = features.lines();
    let ironing = features.ironing(edge_infill::IronedSurface::Top);
    let mut settings = BTreeMap::new();
    let keys = (used.iter()).flat_map(|filament| of(*filament).keys());
    for key in keys.collect::<std::collections::BTreeSet<_>>() {
        let filament = match about(key) {
            About::Outer => lines[0],
            About::Walls => lines[1],
            About::Sparse => lines[2],
            About::Solid => lines[3],
            About::Top => lines[4],
            About::Bottom => lines[5],
            About::Ironing => ironing,
        };
        if let Some(value) = of(filament).get(key) {
            settings.insert(key.clone(), value.clone());
        }
    }
    let text = |filament: usize, key: &str| -> String {
        (overrides.get(key))
            .or_else(|| of(filament).get(key))
            .cloned()
            .or_else(|| (plate.texts(key)).and_then(|texts| texts.first().cloned()))
            .unwrap_or_else(|| "0".to_owned())
    };
    let lines = lines.map(|filament| FeatureTexts {
        nozzle: text(filament, "nozzle_diameter"),
        initial_layer_line_width: text(filament, "initial_layer_line_width"),
        line_width: text(filament, "line_width"),
        bridge_line_width: text(filament, "bridge_line_width"),
        solid_infill_line_width: text(filament, "internal_solid_infill_line_width"),
    });
    let one = lines.iter().all(|own| *own == lines[1]);
    Own {
        settings,
        lines: (!one).then_some(lines),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        (pairs.iter())
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    /// Filament 1 from the plate's own 0.4 mm nozzle, filament 2 from the
    /// 0.8, whose process sets the rest.
    fn nozzles() -> [BTreeMap<String, String>; 2] {
        let wide = map(&[
            ("nozzle_diameter", "0.8"),
            ("line_width", "0.82"),
            ("initial_layer_line_width", "0.82"),
            ("outer_wall_line_width", "0.82"),
            ("inner_wall_line_width", "0.82"),
            ("sparse_infill_line_width", "0.83"),
            ("internal_solid_infill_line_width", "0.81"),
            ("top_surface_line_width", "0.8"),
            ("bridge_line_width", "0.7"),
            ("sparse_infill_pattern", "gyroid"),
            ("sparse_infill_density", "20%"),
            ("top_shell_layers", "3"),
            ("bridge_flow", "0.9"),
            ("top_surface_pattern", "concentric"),
            ("bottom_surface_pattern", "zig-zag"),
            ("wall_loops", "2"),
            ("ironing_type", "top"),
        ]);
        [BTreeMap::new(), wide]
    }

    fn plate() -> Settings {
        Settings::from_json(
            r#"{"nozzle_diameter": ["0.4", "0.8"], "line_width": "0.42",
                "initial_layer_line_width": "0.5", "bridge_line_width": "0",
                "internal_solid_infill_line_width": "0.42", "sparse_infill_density": "15%"}"#,
        )
        .unwrap()
    }

    /// A width the plate leaves at 0 is the `line_width` the object sets,
    /// not the width of the nozzle's process; one the plate sets is the
    /// nozzle's all the same, and a bridge's never goes by it.
    #[test]
    fn an_objects_line_width_is_what_a_width_of_0_means() {
        let mut plate = plate();
        plate.insert("inner_wall_line_width", Value::One("0".into()));
        plate.insert("outer_wall_line_width", Value::One("0.42".into()));
        let of = |pairs: &[(&str, &str)]| {
            let overrides = map(pairs);
            let features = Features::of(2, &overrides);
            of_region(&nozzles(), &plate, &features, &overrides).settings
        };
        assert_eq!(of(&[])["inner_wall_line_width"], "0.82");
        let set = of(&[("line_width", "0.7")]);
        assert!(!set.contains_key("inner_wall_line_width"));
        assert_eq!(set["outer_wall_line_width"], "0.82");
        assert_eq!(set["bridge_line_width"], "0.7");
    }

    fn own(overrides: &[(&str, &str)]) -> Own {
        let overrides = map(overrides);
        let features = Features::of(1, &overrides);
        of_region(&nozzles(), &plate(), &features, &overrides)
    }

    fn keys(own: &Own) -> Vec<&str> {
        own.settings.keys().map(String::as_str).collect()
    }

    #[test]
    fn each_setting_is_of_the_nozzle_that_prints_what_it_is_about() {
        let sparse = own(&[("sparse_infill_filament", "2")]);
        assert_eq!(
            keys(&sparse),
            [
                "sparse_infill_density",
                "sparse_infill_line_width",
                "sparse_infill_pattern"
            ]
        );
        let solid = own(&[("solid_infill_filament", "2")]);
        assert_eq!(
            keys(&solid),
            [
                "bridge_flow",
                "bridge_line_width",
                "internal_solid_infill_line_width",
                "top_shell_layers"
            ]
        );
        let top = own(&[("top_surface_filament", "2")]);
        // What irons is what laid the surface.
        assert_eq!(
            keys(&top),
            [
                "ironing_type",
                "top_surface_line_width",
                "top_surface_pattern"
            ]
        );
        let bottom = own(&[("bottom_surface_filament", "2")]);
        assert_eq!(keys(&bottom), ["bottom_surface_pattern"]);
        let nozzle = |own: &Own| {
            let lines = own.lines.as_ref().unwrap();
            lines.each_ref().map(|line| line.nozzle.clone())
        };
        assert_eq!(nozzle(&sparse), ["0.4", "0.4", "0.8", "0.4", "0.4", "0.4"]);
        assert_eq!(nozzle(&bottom), ["0.4", "0.4", "0.4", "0.4", "0.4", "0.8"]);
        let lines = bottom.lines.unwrap();
        assert_eq!(lines[5].solid_infill_line_width, "0.81");
        assert_eq!(lines[3].solid_infill_line_width, "0.42");
        assert_eq!(lines[5].initial_layer_line_width, "0.82");
        assert_eq!(lines[5].bridge_line_width, "0.7");
    }

    #[test]
    fn what_a_part_sets_itself_goes_before_any_nozzles() {
        let own = own(&[
            ("bottom_surface_filament", "2"),
            ("internal_solid_infill_line_width", "0.6"),
            ("bridge_line_width", "0.5"),
        ]);
        for line in own.lines.unwrap() {
            assert_eq!(line.solid_infill_line_width, "0.6");
            assert_eq!(line.bridge_line_width, "0.5");
        }
    }

    #[test]
    fn solid_fill_goes_with_the_sparse_where_that_nozzles_process_is_solid() {
        let mut nozzles = nozzles();
        nozzles[1].insert("sparse_infill_density".into(), "100%".into());
        let overrides = map(&[("sparse_infill_filament", "2")]);
        let features = Features::of(1, &overrides);
        let own = of_region(&nozzles, &plate(), &features, &overrides);
        assert_eq!(own.settings["internal_solid_infill_line_width"], "0.81");
        assert_eq!(own.settings["top_shell_layers"], "3");
        assert_eq!(own.lines.unwrap()[3].nozzle, "0.8");
    }

    #[test]
    fn features_all_on_one_nozzle_have_its_process_whole() {
        let overrides = map(&[("sparse_infill_filament", "1")]);
        let features = Features::of(2, &overrides);
        let both = of_region(&nozzles(), &plate(), &features, &overrides);
        assert!(both.lines.is_some());
        let one = of_region(&nozzles(), &plate(), &Features::all_in(2), &map(&[]));
        assert_eq!((&one.settings, &one.lines), (&nozzles()[1], &None));
        let plain = of_region(&nozzles(), &plate(), &Features::all_in(1), &map(&[]));
        assert!(plain.is_empty());
    }
}
