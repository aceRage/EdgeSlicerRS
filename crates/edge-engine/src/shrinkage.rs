//! Parts made larger by what their plastic shrinks as it cools
//! (`filament_shrink` across the bed, `filament_shrinkage_compensation_z`
//! upwards), as the reference has it since Orca took it from PrusaSlicer:
//! baked into where each copy is placed, before anything is cut
//! (PrintApply.cpp `print_objects_from_model_object`), so that a plate
//! whose filaments shrink differently has none at all
//! (`Print::update_shrinkage_compensation`).

use edge_config::Settings;

use crate::Failure;

/// How much larger everything is printed, across the bed and upwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stretch {
    pub across: f64,
    pub up: f64,
}

const KEYS: [&str; 2] = ["filament_shrink", "filament_shrinkage_compensation_z"];

/// The stretch of a plate that prints in the filaments `used` (from 1), none
/// where it changes nothing, and what there is to say of it. Filaments that
/// all shrink alike need no look at which of them print.
pub(crate) fn stretch(
    settings: &Settings,
    used: impl FnOnce() -> Vec<usize>,
) -> Result<(Option<Stretch>, Option<String>), Failure> {
    let [across, up] = KEYS.map(|key| percents(settings, key));
    let (across, up) = (across?, up?);
    // One value stands for every filament that has none of its own.
    let of = |list: &[f64], filament: usize| -> f64 {
        (list.get(filament - 1).or(list.first()).copied()).unwrap_or(100.0)
    };
    let both = |filament: usize| (of(&across, filament), of(&up, filament));
    let count = across.len().max(up.len()).max(1);
    let shrinks = if (2..=count).all(|filament| both(filament) == both(1)) {
        both(1)
    } else {
        let mut used = used();
        used.sort_unstable();
        used.dedup();
        let first = used.first().map_or((100.0, 100.0), |first| both(*first));
        if used.iter().any(|filament| both(*filament) != first) {
            return Ok((
                None,
                Some(
                    "filament_shrink, filament_shrinkage_compensation_z: not used, as the \
                     filaments of this print do not shrink alike; parts come out smaller by \
                     what their plastic shrinks"
                        .into(),
                ),
            ));
        }
        first
    };
    let stretch = Stretch {
        across: 100.0 / shrinks.0,
        up: 100.0 / shrinks.1,
    };
    let still = stretch.across == 1.0 && stretch.up == 1.0;
    Ok(((!still).then_some(stretch), None))
}

/// A setting's percentages, one for each filament; an error where one is
/// no size to print anything at.
fn percents(settings: &Settings, key: &str) -> Result<Vec<f64>, Failure> {
    (settings.texts(key).unwrap_or_default().iter())
        .map(|value| {
            let text = value.trim();
            (text.trim_end_matches('%').trim().parse::<f64>().ok())
                .filter(|percent| percent.is_finite() && *percent > 0.0)
                .ok_or_else(|| format!("{key} \"{text}\": not a percentage above 0").into())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(across: &str, up: &str, used: &[usize]) -> (Option<Stretch>, Option<String>) {
        let settings = Settings::from_json(&format!(
            r#"{{"filament_shrink": {across}, "filament_shrinkage_compensation_z": {up}}}"#
        ))
        .unwrap();
        stretch(&settings, || used.to_vec()).unwrap()
    }

    #[test]
    fn a_plate_is_stretched_where_all_it_prints_in_shrinks_alike() {
        let whole = r#"["100%", "100%"]"#;
        assert_eq!(asked(whole, whole, &[1, 2]), (None, None));
        let (alike, said) = asked(r#"["80%", "80%"]"#, r#"["50", "50"]"#, &[1]);
        let wanted = Stretch {
            across: 1.25,
            up: 2.0,
        };
        assert_eq!((alike, said), (Some(wanted), None));
        // The second alone shrinks: only what is printed counts.
        let second = r#"["100%", "80%"]"#;
        assert_eq!(asked(second, whole, &[1]), (None, None));
        let of_second = asked(second, whole, &[2, 2]).0.unwrap();
        assert_eq!((of_second.across, of_second.up), (1.25, 1.0));
        let (none, said) = asked(second, whole, &[1, 2]);
        assert_eq!(none, None);
        assert!(said.unwrap().starts_with("filament_shrink"));
        // So do two that shrink alike across the bed and not upwards.
        assert!(asked(r#"["80%", "80%"]"#, second, &[1, 2]).1.is_some());
    }

    #[test]
    fn a_filament_that_shrinks_to_nothing_is_refused() {
        let settings = Settings::from_json(r#"{"filament_shrink": ["0%"]}"#).unwrap();
        assert!(stretch(&settings, Vec::new).is_err());
    }
}
