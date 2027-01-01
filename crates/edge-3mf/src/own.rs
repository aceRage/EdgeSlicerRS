//! Settings set on an object, a part or a height range of an object, as the
//! reference keeps them with the model (`ModelObject::config`,
//! `ModelVolume::config`, `ModelObject::layer_config_ranges`) and writes them
//! (bbs_3mf.cpp `_add_model_config_file_to_archive`: a `<metadata>` for each
//! key of an object's or a part's config; `_add_layer_config_ranges_file_to_archive`:
//! `Metadata/layer_config_ranges.xml`).
//!
//! What a file held is in [`ObjectKept`] and [`PartKept`], read by
//! [`ObjectKept::settings`], [`PartKept::settings`] and
//! [`ObjectKept::layer_ranges`] (what a slice reads); the edits here change
//! it there, so the writer writes what is set as it writes what was read,
//! and a slice reads it as it reads a file's.

use std::sync::Arc;

use edge_mesh::Transform;

use crate::ImageRecipe;
use crate::height_pattern::HeightPattern;
use crate::kept::{Entry, LayerRange, ObjectKept, PartKept};

/// Sets `key` among `entries` in place, or adds it after the last
/// metadata (before what is not metadata, such as `mesh_stat`); none takes
/// it away.
fn set_in(entries: &mut Vec<Entry>, key: &str, value: Option<&str>) {
    // What a file said of it that was not read is of no account now.
    entries.retain(|entry| {
        (entry.key()).is_none_or(|unread| {
            edge_config::unread(unread).is_none() || edge_config::stands_for(unread) != key
        })
    });
    let at = entries.iter().position(|entry| entry.key() == Some(key));
    match (at, value) {
        (Some(at), Some(value)) => {
            entries[at] = Entry::Meta {
                key: key.to_owned(),
                value: value.to_owned(),
            };
        }
        (Some(at), None) => {
            entries.remove(at);
        }
        (None, Some(value)) => {
            let at = entries
                .iter()
                .rposition(|entry| matches!(entry, Entry::Meta { .. }))
                .map_or(0, |at| at + 1);
            entries.insert(
                at,
                Entry::Meta {
                    key: key.to_owned(),
                    value: value.to_owned(),
                },
            );
        }
        (None, None) => {}
    }
}

impl ObjectKept {
    /// What an object that no file held keeps, once something is set on
    /// it here.
    pub fn made_here() -> ObjectKept {
        ObjectKept::default()
    }

    /// The object with one of its own settings set (`value`, as the
    /// reference writes it) or taken away (none).
    pub fn with_own_setting(&self, key: &str, value: Option<&str>) -> ObjectKept {
        let mut object = self.clone();
        set_in(&mut object.entries, key, value);
        object
    }

    /// The object with these height ranges, written as the reference
    /// writes them; none takes them all away.
    pub fn with_height_ranges(&self, ranges: &[LayerRange]) -> ObjectKept {
        let mut object = self.clone();
        object.layer_ranges = (!ranges.is_empty()).then(|| written(ranges));
        object
    }

    /// The object's records of "Color Pattern...", whose bands are among
    /// its height ranges.
    pub fn height_patterns(&self) -> &[HeightPattern] {
        &self.height_patterns
    }

    /// The object with these records of "Color Pattern..."; its ranges stay
    /// as they are.
    pub fn with_height_patterns(&self, patterns: Vec<HeightPattern>) -> ObjectKept {
        ObjectKept {
            height_patterns: patterns,
            ..self.clone()
        }
    }

    /// What "Image to object..." made the object from.
    pub fn image_recipe(&self) -> Option<&Arc<ImageRecipe>> {
        self.image_recipe.as_ref()
    }

    /// The object as one that "Image to object..." made, or not.
    pub fn with_image_recipe(&self, recipe: Option<Arc<ImageRecipe>>) -> ObjectKept {
        ObjectKept {
            image_recipe: recipe,
            ..self.clone()
        }
    }

    /// What an object made anew in this one's place has of it: the
    /// settings set for it alone. What goes by a height, a layer or a
    /// place in the file is left behind.
    pub fn remade(&self) -> ObjectKept {
        ObjectKept {
            entries: self.entries.clone(),
            ..ObjectKept::default()
        }
    }

    /// The object's variable layer height profile
    /// (`Metadata/layer_heights_profile.txt`, read as bbs_3mf.cpp
    /// `_extract_layer_heights_profile_config_from_archive` reads it):
    /// pairs of a height in the object and the layer height there. None
    /// where it has none, or one the reference would not read (fewer than
    /// six numbers, or an odd count).
    pub fn layer_height_profile(&self) -> Option<Vec<f64>> {
        let values: Vec<f64> = self
            .layer_heights
            .as_deref()?
            .split(';')
            .map(|value| value.trim().parse::<f64>().unwrap_or(0.0))
            .collect();
        (values.len() > 4 && values.len().is_multiple_of(2)).then_some(values)
    }

    /// The brim ears put on it (`Metadata/brim_ear_points.txt`, read as
    /// bbs_3mf.cpp `_extract_brim_ear_points_from_archive` reads it): each
    /// one's place in the object and its radius, four numbers apart by
    /// spaces.
    pub fn brim_ears(&self) -> Vec<[f64; 4]> {
        let Some(values) = self.brim_points.as_deref() else {
            return Vec::new();
        };
        let values: Vec<f64> = values
            .split_whitespace()
            .map(|value| value.parse().unwrap_or(0.0))
            .collect();
        values.as_chunks::<4>().0.to_vec()
    }

    /// The object with these brim ears, or with none, written as the
    /// reference writes them (`_add_brim_ear_points_file_to_archive`).
    pub fn with_brim_ears(&self, ears: &[[f64; 4]]) -> ObjectKept {
        let mut object = self.clone();
        let values: Vec<String> = (ears.iter().flatten())
            .map(|value| format!("{value:.6}"))
            .collect();
        object.brim_points = (!values.is_empty()).then(|| values.join(" "));
        object
    }

    /// The object with its mesh in other coordinates, `back` taking those to
    /// the ones it had, where it stands in the assembly view as it did.
    pub fn with_assembly_after(&self, back: &Transform) -> ObjectKept {
        let mut object = self.clone();
        for (placing, _) in object.assembly.iter_mut().flatten() {
            let numbers: Vec<f64> = (placing.split_ascii_whitespace())
                .filter_map(|number| number.parse().ok())
                .collect();
            let Ok(numbers) = <[f64; 12]>::try_from(numbers) else {
                continue;
            };
            let was = Transform {
                rows: std::array::from_fn(|r| std::array::from_fn(|c| numbers[3 * r + c])),
            };
            *placing = crate::write::transform_text(&back.then(&was));
        }
        object
    }

    /// The object with this layer height profile, or with none, written as
    /// the reference writes one (`%f` for each number,
    /// `_add_layer_height_profile_file_to_archive`).
    pub fn with_layer_height_profile(&self, profile: Option<&[f64]>) -> ObjectKept {
        let mut object = self.clone();
        object.layer_heights = profile.filter(|values| values.len() >= 4).map(|values| {
            values
                .iter()
                .map(|value| format!("{value:.6}"))
                .collect::<Vec<_>>()
                .join(";")
        });
        object
    }
}

impl PartKept {
    /// What a part that no file held keeps, once something is set on it
    /// here.
    pub fn made_here() -> PartKept {
        PartKept::default()
    }

    /// The part with one of its own settings set (`value`, as the
    /// reference writes it) or taken away (none).
    pub fn with_own_setting(&self, key: &str, value: Option<&str>) -> PartKept {
        let mut part = self.clone();
        set_in(&mut part.entries, key, value);
        part
    }
}

/// The inside of an `<object>` of `layer_config_ranges.xml`, as the
/// reference lays it out (Boost's XML, then every tag on a line of its own,
/// a range indented two, an option three), the writer putting the
/// `<object>` round it.
fn written(ranges: &[LayerRange]) -> String {
    let mut out = String::new();
    for range in ranges {
        out.push_str(&format!(
            "\n  <range min_z=\"{}\" max_z=\"{}\">",
            range.min_z, range.max_z
        ));
        for (key, value) in &range.settings {
            // What was not read of it goes back under its own name.
            let key = edge_config::unread(key).unwrap_or(key);
            out.push_str(&format!(
                "\n   <option opt_key=\"{}\">{}</option>",
                crate::write::escape(key),
                crate::write::escape(value)
            ));
        }
        out.push_str("\n  </range>");
    }
    out.push_str("\n ");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_written_as_the_reference_lays_them_out_and_read_back() {
        let ranges = vec![
            LayerRange {
                min_z: 0.0,
                max_z: 2.0,
                settings: vec![
                    ("extruder".into(), "0".into()),
                    ("layer_height".into(), "0.1".into()),
                ],
            },
            LayerRange {
                min_z: 2.0,
                max_z: 4.5,
                settings: vec![("sparse_infill_pattern".into(), "<gyroid & co>".into())],
            },
        ];
        let object = ObjectKept::made_here().with_height_ranges(&ranges);
        assert_eq!(
            object.layer_ranges.as_deref(),
            Some(
                "\n  <range min_z=\"0\" max_z=\"2\">\n   <option opt_key=\"extruder\">0</option>\n   <option opt_key=\"layer_height\">0.1</option>\n  </range>\n  <range min_z=\"2\" max_z=\"4.5\">\n   <option opt_key=\"sparse_infill_pattern\">&lt;gyroid &amp; co&gt;</option>\n  </range>\n "
            )
        );
        assert_eq!(object.layer_ranges(), ranges);
        assert_eq!(object.with_height_ranges(&[]).layer_ranges, None);
    }

    #[test]
    fn a_setting_is_set_in_place_added_after_the_metadata_and_taken_away() {
        let part = PartKept {
            entries: vec![
                Entry::Meta {
                    key: "name".into(),
                    value: "a".into(),
                },
                Entry::Meta {
                    key: "wall_loops".into(),
                    value: "2".into(),
                },
                Entry::Raw("<mesh_stat/>".into()),
            ],
            ..PartKept::default()
        };
        let set = part
            .with_own_setting("wall_loops", Some("5"))
            .with_own_setting("sparse_infill_density", Some("60%"));
        assert_eq!(
            set.settings(),
            vec![
                ("wall_loops".to_owned(), "5".to_owned()),
                ("sparse_infill_density".to_owned(), "60%".to_owned())
            ]
        );
        assert!(matches!(set.entries.last(), Some(Entry::Raw(_))));
        let back = set
            .with_own_setting("sparse_infill_density", None)
            .with_own_setting("wall_loops", Some("2"));
        assert_eq!(back, part);
        let object = ObjectKept::made_here().with_own_setting("wall_loops", Some("5"));
        assert_eq!(
            object.settings(),
            vec![("wall_loops".to_owned(), "5".to_owned())]
        );
    }
}
