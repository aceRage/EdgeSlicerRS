//! How wide each feature of a region is laid where its filaments print
//! from nozzles of two sizes: a line's width goes by the nozzle of the
//! filament that lays it (PrintRegion.cpp `PrintRegion::flow`,
//! LayerRegion.cpp `LayerRegion::flow` and `bridging_flow`).
//!
//! The settings of such a region name them in lists of their own
//! ([`KEYS`]), an entry for each [`Feature`], which are never a file's:
//! `edge-engine`'s `nozzle_features` writes them where it works out a
//! region. Without them every feature goes by the first nozzle.

use edge_config::{ConfigError, FloatOrPercent, Settings, Value};

use crate::LineWidths;

/// What of a region has a filament of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    OuterWall,
    InnerWall,
    SparseInfill,
    /// Solid fill inside the part and bridges over sparse fill. What works
    /// out where surfaces are goes by this one for the bottoms too, as the
    /// reference does.
    SolidInfill,
    TopSurface,
    /// Bottom surfaces and bridges over air.
    BottomSurface,
}

impl Feature {
    pub const ALL: [Self; 6] = [
        Self::OuterWall,
        Self::InnerWall,
        Self::SparseInfill,
        Self::SolidInfill,
        Self::TopSurface,
        Self::BottomSurface,
    ];
}

const NOZZLES: &str = "feature_nozzle_diameter";
const FIRST_LAYER: &str = "feature_initial_layer_line_width";
const GENERAL: &str = "feature_line_width";
const BRIDGES: &str = "feature_bridge_line_width";
const SOLID: &str = "feature_internal_solid_infill_line_width";

/// The settings that hold them.
pub const KEYS: [&str; 5] = [NOZZLES, FIRST_LAYER, GENERAL, BRIDGES, SOLID];

/// One feature's widths, as a setting's text gives them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureTexts {
    /// The size of the nozzle that lays it, in mm.
    pub nozzle: String,
    pub initial_layer_line_width: String,
    pub line_width: String,
    pub bridge_line_width: String,
    /// How wide solid fill comes from that nozzle; read for the bottoms.
    pub solid_infill_line_width: String,
}

/// Puts `texts`, one for each of [`Feature::ALL`], into a region's settings.
pub fn set_feature_lines(settings: &mut Settings, texts: &[FeatureTexts; 6]) {
    let list = |of: fn(&FeatureTexts) -> &String| {
        Value::Many(texts.iter().map(|own| of(own).clone()).collect())
    };
    settings.insert(NOZZLES, list(|own| &own.nozzle));
    settings.insert(FIRST_LAYER, list(|own| &own.initial_layer_line_width));
    settings.insert(GENERAL, list(|own| &own.line_width));
    settings.insert(BRIDGES, list(|own| &own.bridge_line_width));
    settings.insert(SOLID, list(|own| &own.solid_infill_line_width));
}

/// The widths each feature falls back on, its nozzle and how wide it is
/// laid as a bridge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FeatureLines {
    widths: [LineWidths; 6],
    bridges: [FloatOrPercent; 6],
    /// How wide bottom surfaces are laid.
    pub bottom: FloatOrPercent,
}

impl FeatureLines {
    /// Those of a region whose features print from nozzles of two sizes;
    /// none for any other.
    pub fn from_settings(settings: &Settings) -> Result<Option<Self>, ConfigError> {
        let Some(nozzles) = settings.floats(NOZZLES)? else {
            return Ok(None);
        };
        let bad = |key: &str| ConfigError::BadValue {
            key: key.into(),
            found: settings.texts(key).unwrap_or_default().join(","),
            expected: "a width for each feature",
        };
        let widths = |key: &str| -> Result<[FloatOrPercent; 6], ConfigError> {
            let mut own = [FloatOrPercent::Value(0.0); 6];
            let texts = settings.texts(key).unwrap_or_default();
            if texts.len() != own.len() {
                return Err(bad(key));
            }
            for (own, text) in own.iter_mut().zip(texts) {
                *own = read_width(text).ok_or_else(|| bad(key))?;
            }
            Ok(own)
        };
        let (first, general) = (widths(FIRST_LAYER)?, widths(GENERAL)?);
        let mut own = [LineWidths {
            line_width: general[0],
            initial_layer_line_width: first[0],
            nozzle_diameter: 0.0,
        }; 6];
        for (at, own) in own.iter_mut().enumerate() {
            *own = LineWidths {
                line_width: general[at],
                initial_layer_line_width: first[at],
                nozzle_diameter: (nozzles.get(at).copied().flatten())
                    .filter(|nozzle| *nozzle > 0.0)
                    .ok_or_else(|| bad(NOZZLES))?,
            };
        }
        Ok(Some(Self {
            widths: own,
            bridges: widths(BRIDGES)?,
            bottom: widths(SOLID)?[Feature::BottomSurface as usize],
        }))
    }

    pub fn of(&self, feature: Feature) -> LineWidths {
        self.widths[feature as usize]
    }

    /// `bridge_line_width` as `feature`'s nozzle lays it, in mm; none where
    /// it is not set.
    pub fn bridge(&self, feature: Feature) -> Option<f64> {
        let nozzle = self.of(feature).nozzle_diameter;
        Some(self.bridges[feature as usize].resolve(nozzle)).filter(|width| *width > 0.0)
    }
}

fn read_width(text: &str) -> Option<FloatOrPercent> {
    let text = text.trim();
    let number = |text: &str| {
        (text.trim().parse::<f64>().ok()).filter(|width| width.is_finite() && *width >= 0.0)
    };
    match text.strip_suffix('%') {
        Some(percent) => number(percent).map(FloatOrPercent::Percent),
        None => number(text).map(FloatOrPercent::Value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_feature_goes_by_its_own_nozzle() {
        let mut settings = Settings::default();
        assert_eq!(FeatureLines::from_settings(&settings).unwrap(), None);
        let own = |nozzle: &str, bridge: &str| FeatureTexts {
            nozzle: nozzle.into(),
            initial_layer_line_width: "125%".into(),
            line_width: "0".into(),
            bridge_line_width: bridge.into(),
            solid_infill_line_width: "0.82".into(),
        };
        let texts = [
            own("0.4", "0"),
            own("0.4", "50%"),
            own("0.8", "50%"),
            own("0.8", "0.6"),
            own("0.4", "0"),
            own("0.8", "0"),
        ];
        set_feature_lines(&mut settings, &texts);
        let lines = FeatureLines::from_settings(&settings).unwrap().unwrap();
        assert_eq!(lines.of(Feature::InnerWall).nozzle_diameter, 0.4);
        let sparse = lines.of(Feature::SparseInfill);
        assert_eq!(sparse.nozzle_diameter, 0.8);
        assert_eq!(sparse.initial_layer_line_width.resolve(0.8), 1.0);
        assert_eq!(lines.bridge(Feature::OuterWall), None);
        assert_eq!(lines.bridge(Feature::InnerWall), Some(0.2));
        assert_eq!(lines.bridge(Feature::SparseInfill), Some(0.4));
        assert_eq!(lines.bridge(Feature::SolidInfill), Some(0.6));
        assert_eq!(lines.bottom, FloatOrPercent::Value(0.82));
        settings.insert(GENERAL, Value::Many(vec!["0".into(); 5]));
        assert!(FeatureLines::from_settings(&settings).is_err());
    }
}
