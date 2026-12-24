//! The flushing volumes in a sliced file whose prime tower took the flush
//! (`flush_into_prime_tower`) on a printer whose firmware flushes by the
//! volumes it reads there: they are written as zeros, or it would flush all
//! the same, and what they were beside them, for when the file is opened
//! again (bbs_3mf.cpp `add_tower_flush_real_values`,
//! `take_tower_flush_real_values`; Plater.cpp `export_3mf`).

use edge_config::{Settings, Value};

/// What is written as zeros (PrintConfig.cpp `tower_flush_zeroed_keys`).
pub const FLUSH_VOLUMES: [&str; 2] = ["flush_volumes_matrix", "flush_volumes_vector"];

/// What they were is kept as this and their name
/// (`tower_flush_real_value_key`).
const REAL: &str = "edge_tower_flush_real_";

fn zeros(value: &Value) -> Value {
    match value {
        Value::One(text) => Value::One(vec!["0"; text.split(',').count()].join(",")),
        Value::Many(all) => Value::Many(vec!["0".to_owned(); all.len()]),
    }
}

/// Writes the flushing volumes of `settings` as zeros, and what they were
/// beside them.
pub fn zero_flush_volumes(settings: &mut Settings) {
    for key in FLUSH_VOLUMES {
        if let Some(own) = settings.get(key).cloned() {
            settings.insert(key, zeros(&own));
            settings.insert(format!("{REAL}{key}"), own);
        }
    }
}

/// The settings with the flushing volumes a sliced file kept beside its
/// zeros; none where it kept none.
pub(crate) fn real_flush_volumes(settings: &Settings) -> Option<Settings> {
    let mut real = settings.clone();
    let mut found = false;
    for key in FLUSH_VOLUMES {
        if let Some(own) = real.remove(&format!("{REAL}{key}")) {
            real.insert(key, own);
            found = true;
        }
    }
    found.then_some(real)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flushing_volumes_are_zeros_and_come_back() {
        let json = r#"{"flush_volumes_matrix": ["0", "280", "140", "0"],
            "flush_volumes_vector": ["140", "140"], "flush_multiplier": "0.3"}"#;
        let own = Settings::from_json(json).unwrap();
        let mut sliced = own.clone();
        zero_flush_volumes(&mut sliced);
        let texts = |key: &str| sliced.texts(key).unwrap().join(",");
        assert_eq!(texts("flush_volumes_matrix"), "0,0,0,0");
        assert_eq!(texts("flush_volumes_vector"), "0,0");
        assert_eq!(
            texts("edge_tower_flush_real_flush_volumes_matrix"),
            "0,280,140,0"
        );
        let real = real_flush_volumes(&sliced).unwrap();
        assert!(real.iter().eq(own.iter()));
        assert!(real_flush_volumes(&own).is_none());
    }
}
