//! A filament kept on one nozzle of a printer with two
//! (`filament_side_pin`, "Print on": 0 automatic, 1 left, 2 right), while
//! the others are shared out as costs least.
//!
//! The reference's window makes a manual map of the plate from the pins,
//! and every filament without one keeps the side the last grouping gave it
//! (Plater.cpp `set_filament_side`): its slicing does not read the pins.
//! Here the grouping does, so a filament without a pin still goes where it
//! is best with the others where they are. On a manual map the map decides
//! alone, as there.

use std::collections::BTreeSet;

use edge_config::Settings;

use crate::Failure;

/// The side a filament (from 0) is pinned to, 1 or 2.
fn pin(settings: &Settings, filament: u32) -> Option<usize> {
    (settings
        .texts("filament_side_pin")?
        .get(filament as usize)?
        .trim()
        .parse()
        .ok())
    .filter(|side| (1..=2).contains(side))
}

/// Adds to `sets`, the filaments (from 0) each extruder cannot print, those
/// of `used` that are pinned to another; refused where that leaves one no
/// extruder.
pub(crate) fn bar(
    settings: &Settings,
    used: &[u32],
    sets: &mut [BTreeSet<i32>],
) -> Result<(), Failure> {
    if sets.len() != 2 {
        return Ok(());
    }
    for &filament in used {
        let Some(pin) = pin(settings, filament) else {
            continue;
        };
        if sets[pin - 1].contains(&(filament as i32)) {
            return Err(refused(filament, pin));
        }
        sets[2 - pin].insert(filament as i32);
    }
    Ok(())
}

fn refused(filament: u32, side: usize) -> Failure {
    format!(
        "filament_side_pin: filament {} is set to print on the {} nozzle, which cannot print it \
         here",
        filament + 1,
        ["left", "right"][side - 1]
    )
    .into()
}

/// Refuses a `map` of filaments to extruders (from 1) that has one of
/// `used` on another side than it is pinned to.
pub(crate) fn check(settings: &Settings, used: &[u32], map: &[i32]) -> Result<(), Failure> {
    for &filament in used {
        if let Some(side) = pin(settings, filament)
            && map
                .get(filament as usize)
                .is_some_and(|own| *own != side as i32)
        {
            return Err(refused(filament, side));
        }
    }
    Ok(())
}

/// Puts the pins over a plate's `map` of filaments to extruders (from 1),
/// which a plate printed object by object goes by without grouping.
pub(crate) fn over_map(settings: &Settings, used: &[u32], map: &mut Vec<i32>) {
    for &filament in used {
        if let Some(pin) = pin(settings, filament) {
            let at = filament as usize;
            if map.len() <= at {
                map.resize(at + 1, 1);
            }
            map[at] = pin as i32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pinned_filament_is_kept_off_the_other_nozzle() {
        let settings = Settings::from_json(r#"{"filament_side_pin": ["2", "0", "1"]}"#).unwrap();
        let mut sets = vec![BTreeSet::new(); 2];
        bar(&settings, &[0, 1, 2], &mut sets).unwrap();
        assert_eq!(sets, [BTreeSet::from([0]), BTreeSet::from([2])]);
        let mut map = vec![1];
        over_map(&settings, &[0, 1, 2], &mut map);
        assert_eq!(map, [2, 1, 1]);
        // One the plate does not use says nothing.
        let mut sets = vec![BTreeSet::new(); 2];
        bar(&settings, &[1], &mut sets).unwrap();
        assert!(sets.iter().all(BTreeSet::is_empty));
        // One its nozzle cannot print is refused, not moved.
        let mut sets = vec![BTreeSet::new(), BTreeSet::from([0])];
        let refused = bar(&settings, &[0], &mut sets).unwrap_err().to_string();
        assert!(refused.contains("filament 1 is set to print on the right nozzle"));
    }
}
