//! What a user has to accept before curved tops run on a print head that no
//! curved print has checked (Plater.cpp
//! `confirm_curved_tops_head_before_slice`). Whoever asks keeps the answer
//! where no preset, project or G-code reaches it, and hands it to the slice
//! ([`Accepted::heads`]); without it the tops are printed flat.

use edge_config::{ConfigError, Settings};

use super::limits::{Accepted, Dev, HeadLimits};
use crate::Model;

/// Head values to be accepted, once for a printer preset and these values.
#[derive(Clone, Debug, PartialEq)]
pub struct Risk {
    /// What is accepted ([`Accepted::heads`]): with another value it is
    /// another.
    pub key: String,
    /// The printer's preset, or its model where it has none.
    pub printer: String,
    /// Whether the values are the user's own; else EdgeSlicer's estimate.
    pub own: bool,
    /// How far the nozzle stands below the lowest other part, how much a
    /// curved surface may rise, both in mm, and how steep it may be, in
    /// degrees.
    pub lowest: f64,
    pub rise: f64,
    pub angle: f64,
}

impl Risk {
    /// What there is to accept with a print's settings; nothing where a
    /// curved print has checked the head, where it is accepted, or where
    /// there are no curved tops with it whatever is accepted.
    pub fn of(settings: &Settings, accepted: &Accepted) -> Result<Option<Self>, ConfigError> {
        let limits = HeadLimits::read(settings, &Dev::read(settings, false)?, accepted)?;
        let Some(head) = limits.head.as_ref().filter(|_| limits.needs_accepting) else {
            return Ok(None);
        };
        let asked = settings.float("curved_tops_max_angle")?.unwrap_or(15.0);
        let preset = settings.text("printer_settings_id").unwrap_or_default();
        Ok(Some(Risk {
            printer: match preset {
                "" => settings.text("printer_model").unwrap_or_default(),
                preset => preset,
            }
            .to_owned(),
            own: head.own.is_some(),
            lowest: head.lowest_part(),
            rise: limits.rise,
            angle: limits.angle(asked),
            key: limits.key,
        }))
    }
}

impl Model {
    /// Whether curved tops are on for the whole print or for anything in
    /// it.
    pub fn has_curved_tops(&self, settings: &Settings) -> bool {
        let on = |own: &[(String, String)]| {
            (own.iter()).any(|(key, value)| key == "curved_tops_enabled" && value == "1")
        };
        settings.flag("curved_tops_enabled").ok().flatten() == Some(true)
            || self.objects().iter().any(|object| {
                on(&object.settings())
                    || (object.layer_ranges().iter()).any(|range| on(&range.settings))
                    || (object.shape().parts().iter()).any(|part| on(&part.settings()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(more: &str) -> Settings {
        Settings::from_json(&format!("{{{more}}}")).unwrap()
    }

    /// Asked for a head no curved print has checked, until these very
    /// values are accepted.
    #[test]
    fn a_head_is_accepted_with_its_values() {
        let u1 = r#""printer_model": "Snapmaker U1", "printer_settings_id": "My U1""#;
        let risk = Risk::of(&settings(u1), &Accepted::default());
        let risk = risk.unwrap().unwrap();
        assert_eq!((risk.printer.as_str(), risk.own), ("My U1", false));
        assert!(risk.rise > 0.0 && risk.rise < risk.lowest, "{risk:?}");
        assert_eq!(risk.angle, 15.0);

        let mut accepted = Accepted::default();
        accepted.heads.insert(risk.key.clone());
        assert_eq!(Risk::of(&settings(u1), &accepted).unwrap(), None);
        // Another preset of the same printer, or the user's own values.
        let other = r#""printer_model": "Snapmaker U1", "printer_settings_id": "Her U1""#;
        assert!(Risk::of(&settings(other), &accepted).unwrap().is_some());
        let own = format!(r#"{u1}, "head_nozzle_protrusion": "3""#);
        let own = Risk::of(&settings(&own), &accepted).unwrap().unwrap();
        assert!(own.own && own.key != risk.key, "{own:?}");
    }

    /// Nothing is asked where a curved print has checked the head, nor
    /// where nothing is known of it.
    #[test]
    fn nothing_is_asked_where_there_is_nothing_to_accept() {
        for model in ["Bambu Lab X1 Carbon", "Some printer"] {
            let settings = settings(&format!(r#""printer_model": "{model}""#));
            assert_eq!(Risk::of(&settings, &Accepted::default()).unwrap(), None);
        }
    }
}
