//! The mixed filaments of a Bambu Studio project, which has each of them among
//! the loaded ones, as a slot of its own (`filament_is_mixed`,
//! `filament_mixed_*`): each becomes a row of `mixed_filament_definitions`, the
//! slots left are the filaments that are loaded, and whatever names a filament
//! goes by the new numbers (MixedSublayer.cpp `convert_bambu_mixed_slots`,
//! bbs_3mf.cpp). Read as they are, they would print from whatever spool is in
//! the slot.

use std::sync::Arc;

use edge_3mf::Project;
use edge_config::mixed::{Curve, Mixed, Row};
use edge_config::{Settings, Value, filaments as lists};

/// What each slot is made of, where it is a mixed one.
const KEYS: [&str; 7] = [
    "filament_is_mixed",
    "filament_mixed_components",
    "filament_mixed_sublayer_ratios",
    "filament_mixed_gradient",
    "filament_mixed_gradient_range",
    "filament_mixed_gradient_curve",
    "filament_mixed_gradient_per_part",
];

/// Turns the mixed slots of a project into rows; a project without any stays
/// as it is.
///
/// The reference leaves a slot out that it cannot read, and prints what is in
/// it in another filament without a word, and takes a curve it cannot read for
/// a straight line; here the project is refused.
pub(crate) fn take_in(project: &mut Project) -> Result<(), String> {
    let Some(settings) = &project.settings else {
        return Ok(());
    };
    let is_mixed: Vec<bool> = (settings.texts(KEYS[0]).unwrap_or_default().iter())
        .map(|text| yes(text))
        .collect();
    if !is_mixed.contains(&true) {
        return Ok(());
    }
    let count = lists::count(settings);
    if is_mixed.len() != count {
        return Err(format!(
            "the project says of {} filaments whether Bambu Studio mixes them, and has {count}: \
             save it again there",
            is_mixed.len()
        ));
    }
    let loaded: Vec<usize> = (0..count).filter(|slot| !is_mixed[*slot]).collect();
    // The number a loaded filament has from now on.
    let number = |old: usize| {
        let place = loaded.iter().position(|slot| slot + 1 == old)?;
        Some(place + 1)
    };
    let own = settings
        .text("mixed_filament_definitions")
        .unwrap_or_default();
    let mut rows = Mixed::parse(own, loaded.len()).rows().to_vec();
    let before = rows.len();
    let slots: Vec<usize> = (0..count).filter(|slot| is_mixed[*slot]).collect();
    for slot in &slots {
        rows.push(row(settings, *slot, number)?);
    }
    let mut mixed = Mixed::parse("", loaded.len()).with_rows(rows);
    mixed.settle_ids();
    // Rows that are off have no number; those made here are all on.
    let first = loaded.len()
        + 1
        + mixed.rows()[..before]
            .iter()
            .filter(|row| row.is_on())
            .count();
    let map = |old: usize| {
        let mix = slots.iter().position(|slot| slot + 1 == old);
        (mix.map(|place| first + place).or(number(old))).unwrap_or(0)
    };

    let mut own = lists::reslot(settings, &loaded, map);
    flush(&mut own, settings, count, &loaded);
    for key in KEYS {
        own.remove(key);
    }
    mixed.write(&mut own);
    project.settings = Some(own);
    renumber(project, &loaded, &map);
    Ok(())
}

/// A yes as Bambu Studio writes it in a list.
fn yes(text: &str) -> bool {
    matches!(text.trim(), "1" | "true" | "True" | "TRUE")
}

/// The row that mixed slot `slot` (from 0) is.
fn row(
    settings: &Settings,
    slot: usize,
    number: impl Fn(usize) -> Option<usize>,
) -> Result<Row, String> {
    let of = |key: &str| -> &str {
        (settings.texts(key))
            .and_then(|items| items.get(slot))
            .map_or("", |item| item.trim())
    };
    let numbers = |text: &str| -> Option<Vec<f64>> {
        (text.split(','))
            .map(|item| {
                item.trim()
                    .parse()
                    .ok()
                    .filter(|item: &f64| item.is_finite())
            })
            .collect()
    };
    let refused = |what: &str, text: &str| {
        format!(
            "filament {} is one that Bambu Studio mixes, and {what} \"{text}\" cannot be read: \
             set it again there and save the project",
            slot + 1
        )
    };

    let text = of("filament_mixed_components");
    let mut made: Vec<usize> = Vec::new();
    for item in text.split(',') {
        let new = (item.trim().parse().ok())
            .and_then(&number)
            .ok_or_else(|| refused("what it is made of", text))?;
        if !made.contains(&new) {
            made.push(new);
        }
    }
    let [a, b, ..] = made[..] else {
        return Err(refused("what it is made of", text));
    };
    // Shares that do not go with the filaments are all the same.
    let shares = numbers(of("filament_mixed_sublayer_ratios"))
        .filter(|shares| shares.len() == made.len() && shares.iter().all(|share| *share >= 0.0))
        .filter(|shares| shares.iter().sum::<f64>() > 1e-6)
        .unwrap_or_else(|| vec![1.0; made.len()]);
    let whole: f64 = shares.iter().sum();
    let percent = |share: f64| (100.0 * share / whole).round() as i32;

    let mut row = Row::pair(a, b, 50);
    if made.len() > 2 {
        row.weights = shares.iter().map(|share| percent(*share)).collect();
        row.ids = made;
        return Ok(row);
    }
    row.mix_b = percent(shares[1]);
    if !yes(of("filament_mixed_gradient")) {
        return Ok(row);
    }
    let (mut start, mut end) = match numbers(of("filament_mixed_gradient_range")).as_deref() {
        Some([start, end]) => (*start as f32, *end as f32),
        _ => (row.start, row.end),
    };
    let text = of("filament_mixed_gradient_curve");
    if !text.is_empty() {
        let points: Option<Vec<(f32, f32)>> = (text.split('|'))
            .map(|point| match numbers(point)?[..] {
                [up, share] => Some((up as f32, share as f32)),
                _ => None,
            })
            .collect();
        let curve = Curve::through(&points.unwrap_or_default());
        let [(_, low), .., (_, high)] = *curve.points() else {
            return Err(refused("the curve of its gradient", text));
        };
        (start, end) = (low, high);
        // A straight one is only its two ends.
        let straight = |(up, share): &(f32, f32)| (share - (low + (high - low) * up)).abs() <= 1e-3;
        if !curve.points().iter().all(straight) {
            row.gradient = true;
            row.curve = curve;
        }
    }
    (row.start, row.end) = (start.clamp(0.01, 0.99), end.clamp(0.01, 0.99));
    row.gradient |= (row.start - row.end).abs() >= 0.05;
    row.each_part = row.gradient && yes(of("filament_mixed_gradient_per_part"));
    Ok(row)
}

/// Leaves only the volumes between filaments that are loaded, a table for each
/// extruder.
fn flush(own: &mut Settings, settings: &Settings, count: usize, loaded: &[usize]) {
    let table = settings.texts("flush_volumes_matrix").unwrap_or_default();
    if !table.is_empty() && table.len().is_multiple_of(count * count) {
        let left = (table.chunks(count * count)).flat_map(|table| {
            let row = move |from: &usize| (table.iter().skip(from * count)).take(count);
            (loaded.iter())
                .flat_map(move |from| loaded.iter().filter_map(move |to| row(from).nth(*to)))
        });
        own.insert("flush_volumes_matrix", Value::Many(left.cloned().collect()));
    }
    let each = settings.texts("flush_volumes_vector").unwrap_or_default();
    if each.len() == 2 * count {
        let left = loaded.iter().flat_map(|slot| &each[2 * slot..2 * slot + 2]);
        own.insert("flush_volumes_vector", Value::Many(left.cloned().collect()));
    }
}

/// Everything of the project that names a filament, by its new number.
fn renumber(project: &mut Project, loaded: &[usize], map: &dyn Fn(usize) -> usize) {
    for object in &mut project.objects {
        object.filament = object.filament.map(map).filter(|filament| *filament > 0);
        let default = object.filament.unwrap_or(1);
        if let Some(kept) = &object.kept {
            object.kept = Some(Arc::new(kept.with_filaments(map)));
        }
        for part in &mut object.parts {
            *part = crate::model::filaments::renumbered_part(part, default, map);
        }
    }
    // An order of filaments is one of loaded ones.
    let order = |order: &[u32]| -> Vec<u32> {
        (order.iter().map(|old| map(*old as usize)))
            .filter(|new| (1..=loaded.len()).contains(new))
            .map(|new| new as u32)
            .collect()
    };
    for plate in &mut project.plates {
        plate.first_layer_sequence = order(&plate.first_layer_sequence);
        let Some(kept) = &plate.kept else { continue };
        let mut now = (**kept).clone();
        let words = |text: &str| -> Option<Vec<u32>> {
            text.split_whitespace()
                .map(|word| word.parse().ok())
                .collect()
        };
        let text = |numbers: &[u32]| {
            let words: Vec<String> = numbers.iter().map(u32::to_string).collect();
            words.join(" ")
        };
        for key in [
            "filament_maps",
            "limit_filament_maps",
            "filament_volume_maps",
        ] {
            // One for each filament.
            if let Some(entries) = kept.value(key).and_then(words)
                && loaded.iter().all(|slot| *slot < entries.len())
            {
                let left: Vec<u32> = loaded.iter().map(|slot| entries[*slot]).collect();
                now = now.with(key, Some(&text(&left)));
            }
        }
        if kept.value("first_layer_print_sequence").is_some() {
            let own = text(&plate.first_layer_sequence);
            now = now.with("first_layer_print_sequence", Some(&own));
        }
        // Groups of the first layer, the last one and their order.
        if let Some(entries) = kept.value("other_layers_print_sequence").and_then(words)
            && let Some(groups) = (kept.value("other_layers_print_sequence_nums"))
                .and_then(|groups| groups.trim().parse::<usize>().ok())
                .filter(|groups| *groups > 0 && entries.len().is_multiple_of(*groups))
            && entries.len() / groups > 2
        {
            let left: Vec<u32> = (entries.chunks(entries.len() / groups))
                .flat_map(|group| {
                    let mut left = group[..2].to_vec();
                    left.extend(order(&group[2..]));
                    left
                })
                .collect();
            now = now.with("other_layers_print_sequence", Some(&text(&left)));
        }
        plate.kept = Some(Arc::new(now));
    }
    for info in project.custom_gcode.values_mut() {
        crate::model::filaments::renumber_changes(info, map);
    }
}
