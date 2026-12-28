//! Which nozzle of a printer with a left and a right one each filament of a
//! plate prints from, arranged for that plate ("Filament arrangement...",
//! PartPlate.cpp `set_manual_filament_map`), and which nozzle a filament is
//! to be kept off there (FilamentMapDecision.cpp `filaments_to_keep_off`).
//!
//! A plate arranged has "Manual" and a side for every filament among its
//! own settings, where the reference's projects have them, and what it was
//! arranged for beside them (`edgeslicer_dual_nozzle_confirm`,
//! BambuDualNozzleSync.cpp `Confirmation`). The slice goes by its map alone.
//!
//! What a nozzle is kept off is asked of the check the slice itself makes of
//! a map set by hand (`crate::reach`), so that no arrangement proposed is
//! refused afterwards for it. On purpose not as the reference:
//!
//! - It foresees the walls, the fill and the paint by regions cut from the
//!   model; here a part's whole outline counts for each filament of it, and
//!   a painted facet for the filament it is painted for.
//! - It foresees supports by the overhangs of the regions, grown by a margin.
//!   Here a plate whose supports may stick out of what a nozzle reaches is
//!   sliced with everything on that nozzle ([`kept_off_with_supports`]): the
//!   slice refuses such a support only there, since one that names no
//!   filament goes to any on the other nozzle.
//! - It keeps filaments off for a brim too. Here a brim is cut where the
//!   nozzle does not reach, as on any map set by hand, and refuses nothing.
//! - A filament pinned to a nozzle of the rack is kept off the side that
//!   does not have it, as on an automatic map (`crate::rack::pin_bars`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use edge_config::{Settings, Value};

use crate::{Failure, Job, Model, reach::Reach};

const MODE: &str = "filament_map_mode";
const MAPS: &str = "filament_maps";
const CONFIRMED: &str = "edgeslicer_dual_nozzle_confirm";

/// What a plate prints with, and which of its filaments (from 1) belong off
/// the left (0) and the right (1) nozzle.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptOff {
    /// The filaments the plate prints in.
    pub filaments: Vec<usize>,
    /// Those to keep off each nozzle. One that would be kept off both is in
    /// neither.
    pub off: [BTreeSet<usize>; 2],
    /// What the slice answers where a filament is put on that nozzle.
    pub refused: [BTreeMap<usize, String>; 2],
    /// What it answers of the prime tower where anything is put on that
    /// nozzle, `%1%` standing for the filaments' numbers.
    pub tower: [Option<String>; 2],
    /// What it answers of a support where every filament is on that nozzle
    /// ([`kept_off_with_supports`]).
    pub support: [Option<String>; 2],
    /// The filaments (from 1) of the objects whose supports may stick out of
    /// what each nozzle reaches, by how far supports come at most.
    pub(crate) in_doubt: [BTreeSet<usize>; 2],
}

/// A body's filament (from 0), outline points, top and object (from 0).
pub(crate) type Outline = (u32, Vec<[f64; 2]>, f64, usize);

/// The body as a map given by hand is checked against (`Reach::on_map`).
pub(crate) fn outline(body: &edge_3mf::Body, bed: f32) -> Option<Outline> {
    let (_, high) = body.solid.bounds()?;
    let points = (body.solid.vertices.iter())
        .map(|v| [f64::from(v[0]), f64::from(v[1])])
        .collect();
    Some((
        body.filament.checked_sub(1)? as u32,
        points,
        f64::from(high[2] - bed),
        body.object.unwrap_or(0),
    ))
}

/// How far, in mm, the supports of an object `top` mm high may come out of
/// its outline at most; none where it has none. `value` reads a setting as
/// the object has it.
pub(crate) fn supports_come<'a>(
    top: f64,
    value: &dyn Fn(&str) -> Option<&'a str>,
    beside: bool,
) -> Option<f64> {
    let number = |key: &str| -> f64 {
        (value(key).and_then(|text| text.trim().trim_end_matches('%').parse().ok())).unwrap_or(0.0)
    };
    let any = ["enable_support", "enforce_support_layers", "raft_layers"]
        .iter()
        .any(|key| number(key) > 0.0);
    if !any && !beside {
        return None;
    }
    let grown: f64 = [
        "support_expansion",
        "raft_expansion",
        "raft_first_layer_expansion",
    ]
    .iter()
    .map(|key| number(key).max(0.0))
    .sum();
    // The branches of a tree lean.
    let leaning = match value("support_type").is_some_and(|kind| kind.starts_with("normal")) {
        true => 0.0,
        false => [
            "tree_support_branch_angle",
            "tree_support_branch_angle_organic",
        ]
        .iter()
        .map(|key| number(key).clamp(0.0, 80.0).to_radians().tan() * top)
        .fold(0.0, f64::max),
    };
    // Lines, a base's brim and what rounding does.
    Some(10.0 + grown + leaning)
}

/// What a plate's filaments are kept off by, as `pipeline::run` has it before
/// anything is cut.
pub(crate) struct Printing<'a> {
    pub settings: &'a Settings,
    /// The plate's filaments, from 1.
    pub filaments: Vec<usize>,
    /// Each body as the slice checks it.
    pub bodies: Vec<Outline>,
    /// The same outlines for the other filaments their lines are laid in.
    pub also: Vec<Outline>,
    /// Those of `bodies` that have supports, and how far these may come out.
    pub supported: Vec<(Outline, f64)>,
    /// The prime tower's box.
    pub tower: Option<[f64; 4]>,
}

impl Printing<'_> {
    pub(crate) fn kept_off(self) -> Result<KeptOff, Failure> {
        let mut found = KeptOff {
            filaments: self.filaments.clone(),
            ..KeptOff::default()
        };
        // Rules P and P2 are for an automatic map, which the arrangement
        // takes the place of.
        let mut settings = self.settings.clone();
        settings.insert(MODE, Value::One("Auto For Flush".into()));
        let used: Vec<u32> = (self.filaments.iter())
            .filter_map(|filament| u32::try_from(filament.checked_sub(1)?).ok())
            .collect();
        let count = crate::grouping::filament_count(&settings);
        let reach = Reach::of(&settings)?.filter(|reach| reach.nozzles() == 2);
        if let Some(reach) = &reach {
            for side in 0..2 {
                let map = vec![side as i32 + 1; count.max(1)];
                for body in &self.bodies {
                    let filament = body.0 as usize + 1;
                    if found.refused[side].contains_key(&filament) {
                        continue;
                    }
                    if let Err(refusal) = reach.on_map(&map, std::slice::from_ref(body)) {
                        found.refused[side].insert(filament, said(&refusal));
                        found.off[side].insert(filament);
                    }
                }
                for body in &self.also {
                    if reach.on_map(&map, std::slice::from_ref(body)).is_err() {
                        found.off[side].insert(body.0 as usize + 1);
                    }
                }
            }
        }
        // Everything on one nozzle is refused already where any of it is.
        for side in (0..2).filter(|side| found.refused[*side].is_empty()) {
            let Some(reach) = &reach else { break };
            let map = vec![side as i32 + 1; count.max(1)];
            for ((filament, points, top, object), out) in &self.supported {
                let [mut low, mut high] = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
                for at in points {
                    low = [low[0].min(at[0] - out), low[1].min(at[1] - out)];
                    high = [high[0].max(at[0] + out), high[1].max(at[1] + out)];
                }
                let grown = vec![low, [high[0], low[1]], high, [low[0], high[1]]];
                // A raft lifts what stands on it.
                let grown = (*filament, grown, top + 10.0, *object);
                if reach.on_map(&map, &[grown]).is_err() {
                    found.in_doubt[side].insert(*filament as usize + 1);
                }
            }
        }
        // Out of reach of both: neither is better.
        let [left, right] = &mut found.off;
        let both: Vec<usize> = left.intersection(right).copied().collect();
        for filament in &both {
            left.remove(filament);
            right.remove(filament);
        }
        if let (Some(reach), Some(tower)) = (&reach, self.tower) {
            for side in 0..2 {
                found.tower[side] = reach.tower_refusal(side, tower);
            }
            // Not where that leaves one no nozzle, nor where neither
            // reaches it.
            if let [Some(_), None] | [None, Some(_)] = &found.tower {
                let away = usize::from(found.tower[1].is_some());
                let free = (self.filaments.iter()).filter(|own| !found.off[1 - away].contains(own));
                let free: Vec<usize> = free.copied().collect();
                found.off[away].extend(free);
            }
        }
        let limits: Vec<BTreeSet<i32>> = (found.off.iter())
            .map(|own| own.iter().map(|filament| *filament as i32 - 1).collect())
            .collect();
        // A pin (`filament_rack_nozzle_slot`, `..._diameter`) the nozzle a
        // filament is put on does not have.
        for side in 0..2 {
            let mut on = self.settings.clone();
            on.insert(MODE, Value::One("Manual".into()));
            on.insert(
                "filament_map",
                Value::Many(vec![(side + 1).to_string(); count.max(1)]),
            );
            for own in &used {
                if let Err(refusal) = crate::rack::validate(&on, &[*own]) {
                    (found.refused[side].entry(*own as usize + 1))
                        .or_insert_with(|| said(&refusal));
                }
            }
        }
        // A pin no nozzle can take is the slice's to refuse.
        if let Ok(bars) = crate::rack::pin_bars(&settings, &used, 2, &limits) {
            for (side, bar) in bars.iter().enumerate().take(2) {
                found.off[side].extend(bar.iter().map(|filament| *filament as usize + 1));
            }
        }
        Ok(found)
    }
}

/// A refusal without what it says of the file, which none was asked for.
fn said(refusal: &Failure) -> String {
    let text = refusal.to_string();
    (text.strip_suffix("; no G-code was written"))
        .unwrap_or(&text)
        .to_owned()
}

/// Which of the filaments the plate of `job` prints belong off which nozzle,
/// before it is sliced.
pub fn kept_off(job: Job) -> Result<KeptOff, Failure> {
    crate::pipeline::kept_off_before_slicing(job)
}

/// [`kept_off`], with the supports that name no filament of their own: where
/// some may stick out of what a nozzle reaches, `on` makes the job with every
/// filament on that side (0 left, 1 right), which is sliced to see.
pub fn kept_off_with_supports(
    job: Job,
    on: impl Fn(usize) -> Result<Job, Failure>,
) -> Result<KeptOff, Failure> {
    let mut found = kept_off(job)?;
    for side in 0..2 {
        if !found.in_doubt[side].is_empty() && found.tower[side].is_none() {
            found.support[side] = out_of_reach(on(side)?);
        }
    }
    // Not where neither nozzle reaches them all.
    if let [Some(_), None] | [None, Some(_)] = &found.support {
        let away = usize::from(found.support[1].is_some());
        let own = std::mem::take(&mut found.in_doubt[away]);
        let free = own.difference(&found.off[1 - away]).copied();
        let free: Vec<usize> = free.collect();
        found.off[away].extend(free);
    }
    Ok(found)
}

/// What a slice of `job` is refused with for something out of its nozzle's
/// reach. Whatever else it is refused for does not go by the arrangement.
fn out_of_reach(job: Job) -> Option<String> {
    let refusal = match crate::slice(job, &crate::Unwatched) {
        Ok(sliced) => sliced.gcode("").err()?,
        Err(refusal) => refusal,
    };
    (refusal.is::<crate::reach::OutOfReach>()).then(|| said(&refusal))
}

impl crate::ModelPlate {
    /// The side of each filament, 1 left and 2 right, where the plate has a
    /// map of its own set by hand.
    pub fn arranged(&self) -> Option<Vec<usize>> {
        let kept = self.kept.as_deref()?;
        if kept.value(MODE) != Some("Manual") {
            return None;
        }
        let side = |text: &str| text.parse::<usize>().unwrap_or(1).max(1);
        Some(
            (kept.value(MAPS).unwrap_or_default().split([' ', ',']))
                .filter(|text| !text.is_empty())
                .map(side)
                .collect(),
        )
    }

    /// What the plate was arranged for, as the project keeps it.
    pub fn confirmation(&self) -> Option<&str> {
        self.kept.as_deref()?.value(CONFIRMED)
    }
}

impl Model {
    /// Arranges the filaments of a plate: the side of each, 1 left and 2
    /// right, and what that was confirmed for. None hands the plate back to
    /// the project's own way of grouping.
    pub fn arrange_filaments(
        &mut self,
        plate: u32,
        arranged: Option<(&[usize], &str)>,
    ) -> Result<(), Failure> {
        let at = self.plate_at(plate)?;
        let maps = match arranged {
            Some((map, _)) if map.is_empty() || map.iter().any(|on| !(1..=2).contains(on)) => {
                return Err("a filament's side is 1, left, or 2, right".into());
            }
            Some((map, _)) => {
                let map: Vec<String> = map.iter().map(usize::to_string).collect();
                Some(map.join(" "))
            }
            None => None,
        };
        let held = &mut self.plates[at];
        held.set(MODE, arranged.map(|_| "Manual"));
        held.set(MAPS, maps.as_deref());
        held.set(CONFIRMED, arranged.map(|(_, confirmed)| confirmed));
        Ok(())
    }

    /// Every plate back to the automatic grouping; whether any was not.
    pub(crate) fn clear_arrangements(&mut self) -> bool {
        let mut any = false;
        for plate in &mut self.plates {
            if plate.arranged().is_some() || plate.confirmation().is_some() {
                for key in [MODE, MAPS, CONFIRMED] {
                    plate.set(key, None);
                }
                any = true;
            }
        }
        any
    }

    /// Gives filament `filament` (from 1) a side on the plates arranged by
    /// their own window (Plater.cpp `set_filament_side`: the plate's map
    /// follows a filament put on a side; with `none_left`, no filament on
    /// one by hand any more, it is made automatically again).
    pub(crate) fn arrange_again(&mut self, filament: usize, side: usize, none_left: bool) {
        for plate in &mut self.plates {
            let (Some(kept), Some(mut map)) = (plate.kept.clone(), plate.arranged()) else {
                continue;
            };
            if kept.value(CONFIRMED).is_none() {
                continue;
            }
            let freed = if side == 0 {
                if !none_left {
                    continue;
                }
                (kept.with(MODE, None).with(MAPS, None)).with(CONFIRMED, None)
            } else {
                if map.len() < filament {
                    map.resize(filament, 1);
                }
                if map[filament - 1] == side {
                    continue;
                }
                map[filament - 1] = side;
                let map: Vec<String> = map.iter().map(usize::to_string).collect();
                kept.with(MAPS, Some(&map.join(" ")))
            };
            plate.kept = Some(Arc::new(freed));
        }
    }
}

/// What a plate was confirmed for with one of its filaments gone: the slots
/// go by the filaments' numbers, which are others now.
pub(crate) fn confirmed_without_slots(kept: &edge_3mf::PlateKept) -> Option<edge_3mf::PlateKept> {
    let mut confirmed: serde_json::Value = serde_json::from_str(kept.value(CONFIRMED)?).ok()?;
    let slots = confirmed.get_mut("trays")?;
    if slots.as_object().is_none_or(serde_json::Map::is_empty) {
        return None;
    }
    *slots = serde_json::json!({});
    Some(kept.with(CONFIRMED, Some(&confirmed.to_string())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NozzleChoice;

    const FOR: &str = r#"{"v":1,"map":[1,2],"trays":{"0":[0,1],"1":[128,0]}}"#;

    /// Two filaments, on a plate arranged by its window.
    fn arranged() -> (Model, u32) {
        let mut model = Model::new();
        (model.add_filament(None, "#202020", &crate::FlushBasis::default())).unwrap();
        let plate = model.add_plate(None).unwrap();
        model
            .arrange_filaments(plate, Some((&[1, 2], FOR)))
            .unwrap();
        (model, plate)
    }

    fn plate(model: &Model, id: u32) -> &crate::ModelPlate {
        model
            .plates()
            .iter()
            .find(|plate| plate.id() == id)
            .unwrap()
    }

    #[test]
    fn an_arrangement_is_the_plates_own_and_goes_again() {
        let (mut model, id) = arranged();
        assert_eq!(plate(&model, id).arranged(), Some(vec![1, 2]));
        assert_eq!(plate(&model, id).confirmation(), Some(FOR));
        assert!(
            model
                .plates()
                .iter()
                .filter(|one| one.arranged().is_some())
                .count()
                == 1
        );
        // The map makes a slice stale, what it was confirmed for does not.
        let before = model.stamp(Some(id));
        model.arrange_filaments(id, Some((&[1, 2], "{}"))).unwrap();
        assert!(model.stamp(Some(id)) == before);
        model.arrange_filaments(id, Some((&[2, 2], "{}"))).unwrap();
        assert!(model.stamp(Some(id)) != before);
        assert!(model.arrange_filaments(id, Some((&[1, 3], "{}"))).is_err());
        model.arrange_filaments(id, None).unwrap();
        assert_eq!(
            (
                plate(&model, id).arranged(),
                plate(&model, id).confirmation()
            ),
            (None, None)
        );
    }

    #[test]
    fn a_side_set_by_hand_and_a_deleted_filament_reach_it() {
        let (mut model, id) = arranged();
        let sides = NozzleChoice::Sides;
        model.set_filament_nozzle(None, 1, 2, sides).unwrap();
        assert_eq!(plate(&model, id).arranged(), Some(vec![2, 2]));
        // Still what it was confirmed for: that is how it is asked about.
        assert_eq!(plate(&model, id).confirmation(), Some(FOR));
        model.set_filament_nozzle(None, 1, 0, sides).unwrap();
        assert_eq!(plate(&model, id).arranged(), None);

        let (mut model, id) = arranged();
        model.remove_filament(None, 1, None).unwrap();
        assert_eq!(plate(&model, id).arranged(), Some(vec![2]));
        let left: serde_json::Value =
            serde_json::from_str(plate(&model, id).confirmation().unwrap()).unwrap();
        assert_eq!(left["trays"], serde_json::json!({}));

        let (mut model, id) = arranged();
        assert!(model.clear_filament_nozzles());
        assert_eq!(plate(&model, id).arranged(), None);
        assert!(!model.clear_filament_nozzles());
    }
}
