//! What a print must not have for a curved top (the guards of the
//! reference's `apply_curved_tops`): each is a refusal in its words, in
//! its order, and the part is then printed as with the feature off.

use super::limits::Dev;

/// What the guards look at. All of it is of the plate and the object as
/// they are sliced, not as they are set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Print {
    pub layers: usize,
    /// More than one object or copy on the plate.
    pub not_alone: bool,
    pub by_object: bool,
    pub z_contouring: bool,
    pub spiral: bool,
    pub raft: bool,
    pub variable_layer_height: bool,
    pub several_filaments: bool,
    /// A prime tower for a timelapse, with one filament too.
    pub smooth_tower: bool,
    pub local_z: bool,
    /// Layers of more than one height within one.
    pub sub_layers: bool,
    pub several_nozzle_sizes: bool,
    /// A draft shield, or a skirt of more than one layer.
    pub tall_skirt: bool,
}

impl Print {
    /// Why no top of this print is curved. What a developer may switch off
    /// is what guards against a collision; what guards against a file that
    /// can't come out right stays.
    pub fn refusal(&self, dev: &Dev) -> Option<&'static str> {
        [
            (
                self.not_alone && !dev.multiple_objects,
                "there is more than one object or copy on the plate (curved tops handles one \
                 object for now).",
            ),
            (
                self.by_object && !dev.by_object,
                "the plate prints by object; curved tops needs the by-layer sequence.",
            ),
            (
                self.z_contouring && !dev.z_contouring,
                "Z contouring is on for it as well; curved tops and Z contouring do not run on \
                 the same object.",
            ),
            (self.spiral, "spiral vase mode is on."),
            (self.raft && !dev.raft, "it has a raft."),
            (
                self.variable_layer_height && !dev.variable_layer_height,
                "it has a variable layer height.",
            ),
            (
                self.several_filaments && !dev.multi_filament,
                "the plate uses more than one filament (curved tops handles one filament and no \
                 prime tower for now).",
            ),
            (
                self.smooth_tower && !dev.multi_filament,
                "the smooth timelapse adds a prime tower to the plate.",
            ),
            (self.local_z, "local-Z dithering is on."),
            (
                self.sub_layers,
                "it has a sub-layer plan (local Z or mixed-colour sub-layers).",
            ),
            (
                self.several_nozzle_sizes,
                "the plate mixes nozzle diameters (adaptive layer merge).",
            ),
            (
                self.tall_skirt && !dev.tall_skirt,
                "it has a draft shield or a skirt taller than one layer.",
            ),
        ]
        .into_iter()
        .find_map(|(met, why)| met.then_some(why))
    }

    /// Whether it has too few layers for a curved top.
    pub fn too_low(&self) -> Option<&'static str> {
        (self.layers < 3).then_some("it has fewer than three layers.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edge_config::{Settings, Value};

    type Has = fn(&mut Print);

    #[test]
    fn each_of_them_refuses_and_only_its_own_override_lifts_it() {
        let cases: [(Has, &str, Option<&str>); 12] = [
            (
                |p| p.not_alone = true,
                "more than one object",
                Some("allow_multiple_objects"),
            ),
            (|p| p.by_object = true, "by object", Some("allow_by_object")),
            (
                |p| p.z_contouring = true,
                "Z contouring",
                Some("allow_z_contouring"),
            ),
            (|p| p.spiral = true, "spiral vase", None),
            (|p| p.raft = true, "raft", Some("allow_raft")),
            (
                |p| p.variable_layer_height = true,
                "variable layer height",
                Some("allow_variable_layer_height"),
            ),
            (
                |p| p.several_filaments = true,
                "one filament",
                Some("allow_multi_filament"),
            ),
            (
                |p| p.smooth_tower = true,
                "smooth timelapse",
                Some("allow_multi_filament"),
            ),
            (|p| p.local_z = true, "local-Z", None),
            (|p| p.sub_layers = true, "sub-layer", None),
            (|p| p.several_nozzle_sizes = true, "nozzle diameters", None),
            (
                |p| p.tall_skirt = true,
                "draft shield",
                Some("allow_tall_skirt"),
            ),
        ];
        let dev = |keys: &[&str], developer: bool| {
            let mut settings = Settings::default();
            for key in keys {
                settings.insert(format!("curved_tops_dev_{key}"), Value::One("1".to_owned()));
            }
            Dev::read(&settings, developer).unwrap()
        };
        let all: Vec<&str> = cases.iter().filter_map(|case| case.2).collect();
        let none = dev(&[], true);
        let plain = Print {
            layers: 3,
            ..Print::default()
        };
        assert_eq!((plain.refusal(&none), plain.too_low()), (None, None));
        for (has, why, own) in cases {
            let mut print = plain;
            has(&mut print);
            assert!(
                print.refusal(&none).is_some_and(|said| said.contains(why)),
                "{why}"
            );
            // With all the others lifted it still refuses.
            let others: Vec<&str> = (all.iter().copied())
                .filter(|key| Some(*key) != own)
                .collect();
            assert!(print.refusal(&dev(&others, true)).is_some(), "{why}");
            assert_eq!(
                print.refusal(&dev(&all, true)).is_none(),
                own.is_some(),
                "{why}"
            );
            // And with Developer mode off nothing lifts it.
            assert!(print.refusal(&dev(&all, false)).is_some(), "{why}");
        }
        assert!(Print { layers: 2, ..plain }.too_low().is_some());
    }
}
