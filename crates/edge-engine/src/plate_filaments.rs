//! The filaments a plate will print in, told before it is sliced: what a
//! filament that cannot be printed, or not beside another, is looked for
//! among (Plater.cpp `collect_used_filament_slots_on_plate`,
//! SupportActivity.hpp).
//!
//! The reference counts the tower's and the brim's filament whether or not
//! there is one of either; here a tower or a brim that is off names none.

use edge_3mf::PartKind;
use edge_config::Settings;

use super::{Model, ModelObject};
use crate::features::{Features, KEYS, number};

/// Settings of an object, a part or a range over those around it.
struct Over<'a> {
    own: &'a [(String, String)],
    around: Option<&'a Over<'a>>,
    plate: &'a Settings,
}

impl Over<'_> {
    fn text(&self, key: &str) -> Option<&str> {
        (self.own.iter().find(|(own, _)| own == key))
            .map(|(_, value)| value.as_str())
            .or_else(|| match self.around {
                Some(around) => around.text(key),
                None => self.plate.text(key),
            })
    }

    fn above_none(&self, key: &str) -> bool {
        self.text(key).is_some_and(|value| number(value) > 0)
    }

    fn is_on(&self, key: &str) -> bool {
        self.text(key).is_some_and(|value| {
            !matches!(
                value.trim(),
                "" | "0" | "off" | "none" | "disabled" | "no_brim"
            )
        })
    }

    /// The filaments of its supports, by what of them there is: add-ons
    /// (stabilizers, fins) print in the supports' own, never in their
    /// interface's.
    fn supports(&self, used: &mut Vec<usize>) {
        let supports = self.above_none("enable_support")
            || self.above_none("raft_layers")
            || self.above_none("enforce_support_layers");
        let more = [
            "stabilizer_supports",
            "support_fins",
            "support_fin_walls",
            "brim_fins",
        ];
        let named = |key| self.text(key).map_or(0, number);
        if supports || more.iter().any(|key| self.is_on(key)) {
            used.push(named("support_filament"));
        }
        if supports {
            used.push(named("support_interface_filament"));
        }
    }
}

impl Model {
    /// The filaments what is printable on `plate` (all there is, without
    /// plates) prints in with `settings`, the whole print's, by number from
    /// 1, in order: those of its parts and their colours, of the features
    /// that name one, and of its supports, its prime tower and its brim.
    pub fn filaments_printed(&self, plate: Option<u32>, settings: &Settings) -> Vec<usize> {
        let count = crate::mixed::numbers(settings);
        let on = plate.and_then(|id| self.plates.iter().find(|held| held.id == id));
        let there = |object: &&ModelObject| {
            (object.copies.iter())
                .any(|copy| copy.printable && on.is_none_or(|plate| plate.order.contains(&copy.id)))
        };
        let of_plate = Features::of_plate(settings).within(count).used();
        let mut used = Vec::new();
        let mut brims = false;
        for object in self.objects.iter().filter(there) {
            let own = object.settings();
            let whole = Over {
                own: &own,
                around: None,
                plate: settings,
            };
            whole.supports(&mut used);
            brims |= whole.is_on("brim_type");
            let named = |settings: &[(String, String)], used: &mut Vec<usize>| {
                used.extend(
                    (settings.iter())
                        .filter(|(key, _)| KEYS.contains(&key.as_str()))
                        .map(|(_, value)| number(value)),
                );
            };
            named(&own, &mut used);
            for range in object.layer_ranges() {
                let there = Over {
                    own: &range.settings,
                    around: Some(&whole),
                    plate: settings,
                };
                there.supports(&mut used);
                named(&range.settings, &mut used);
                let given = range.settings.iter().filter(|(key, _)| key == "extruder");
                used.extend(given.map(|(_, value)| number(value)));
            }
            for part in &object.shape.parts {
                if !matches!(part.kind, PartKind::Normal | PartKind::Modifier) {
                    continue;
                }
                named(&part.settings(), &mut used);
                if part.kind == PartKind::Modifier {
                    used.extend(part.own_filament);
                    continue;
                }
                let paint = part.paint.iter().flat_map(|paint| paint.iter());
                used.extend(paint.map(|facet| usize::from(facet.filament)));
                match crate::missing_filaments::given(
                    part.own_filament,
                    object.filament,
                    Some(count),
                ) {
                    Some(filament) => used.push(filament),
                    None => used.extend(&of_plate),
                }
            }
        }
        if !used.is_empty() {
            let named = |key| settings.text(key).map_or(0, number);
            if settings.flag("enable_prime_tower").ok().flatten() == Some(true) {
                used.push(named("wipe_tower_filament"));
            }
            if brims {
                used.push(named("brim_filament_id"));
            }
        }
        used.retain(|filament| (1..=count).contains(filament));
        crate::mixed::loaded_of(settings, used)
    }
}
