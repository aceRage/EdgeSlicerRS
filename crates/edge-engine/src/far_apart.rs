//! Filaments too far apart in temperature to be printed together.
//!
//! The reference's command line writes nothing for a plate that prints in
//! both (Snapmaker_Orca.cpp, `CLI_FILAMENTS_DIFFERENT_TEMP`; Print.cpp
//! `check_multi_filaments_compatibility`). [`crate::slice`] does not refuse
//! it: the desktop app has a preference that lets such a plate through.

use std::fmt;

use edge_arrange::{HIGH_TEMP, LOW_TEMP, filament_temp_type};
use edge_config::Settings;

/// Filaments of one plate, each by its number from 1 and its type, of which
/// some are printed hot and others go soft at such a heat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FarApart {
    pub hot: Vec<(usize, String)>,
    pub cold: Vec<(usize, String)>,
}

/// Whether some of `used`, filaments by number from 1, are too far apart in
/// temperature to be printed together, by their types as the reference has
/// them. One of a type it does not know is neither.
pub fn far_apart(settings: &Settings, used: &[usize]) -> Option<FarApart> {
    let types = settings.texts("filament_type")?;
    let of = |kind: i32| -> Vec<(usize, String)> {
        (used.iter())
            .filter_map(|filament| {
                // A list too short counts by its first, as everywhere.
                let name = types.get(filament.wrapping_sub(1)).or(types.first())?;
                (filament_temp_type(name) == kind).then(|| (*filament, name.to_string()))
            })
            .collect()
    };
    let (hot, cold) = (of(HIGH_TEMP), of(LOW_TEMP));
    (!hot.is_empty() && !cold.is_empty()).then_some(FarApart { hot, cold })
}

impl fmt::Display for FarApart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let named = |filaments: &[(usize, String)]| {
            let all: Vec<String> = (filaments.iter())
                .map(|(number, kind)| format!("{number} ({kind})"))
                .collect();
            all.join(", ")
        };
        write!(
            f,
            "cannot print filaments with a large difference of temperature together, which may block or damage \
             the extruder and nozzle: {} printed hot, {} not",
            named(&self.hot),
            named(&self.cold)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(types: &str, used: &[usize]) -> Option<String> {
        let settings = Settings::from_json(&format!(r#"{{"filament_type": [{types}]}}"#)).unwrap();
        far_apart(&settings, used).map(|apart| apart.to_string())
    }

    #[test]
    fn a_hot_and_a_cold_filament_are_too_far_apart() {
        let types = r#""PLA", "ABS", "PETG", "TPU", "PLA-CF", "Mystery""#;
        let said = of(types, &[1, 2, 4]).unwrap();
        assert!(
            said.ends_with("2 (ABS) printed hot, 1 (PLA), 4 (TPU) not"),
            "{said}"
        );
        // One that goes with either, one nobody knows, and one the plate does
        // not print in say nothing.
        assert_eq!(of(types, &[2, 3, 6]), None);
        assert_eq!(of(types, &[1, 3, 4, 5]), None);
        assert_eq!(of(types, &[1]), None);
    }
}
