//! What a sliced plate costs (CostEstimate.cpp `compute_cost`): each
//! filament's grams, by what they went into, at the price of its preset,
//! and the machine's time at the printer's rate. The page adds plates up
//! and writes it out (`ui/costs.js`).
//!
//! The prices are the profile's; the reference's own prices and rates, fees
//! and markup ("Costs...") are not kept here.

use edge_config::Settings;
use edge_gcode::{FilamentUse, Summary};
use serde_json::{Value, json};

/// Rounds money to the cent, half away from nothing (`round_money`): the
/// nudge keeps 0.125, held as a little less, from rounding down.
fn cents(value: f64) -> f64 {
    (value * 100.0 + 1e-9_f64.copysign(value)).round() / 100.0
}

/// What a filament of `settings` has in the list `key`, by its slot from 0.
pub(super) fn of(settings: &Settings, key: &str, slot: usize) -> Option<f64> {
    settings.floats(key).ok()??.get(slot).copied().flatten()
}

/// The filament a print uses, in grams, by each filament's own density.
pub(super) fn grams(summary: &Summary, settings: &Settings) -> f64 {
    (summary.filaments.iter().enumerate())
        .map(|(slot, used)| {
            used.total * 0.001 * of(settings, "filament_density", slot).unwrap_or(0.0)
        })
        .sum()
}

/// What `summary` comes to. `number` is a slot's filament in the project,
/// both from 1.
pub(super) fn of_plate(
    summary: &Summary,
    settings: &Settings,
    number: impl Fn(usize) -> usize,
) -> Value {
    let filaments: Vec<Value> = (summary.filaments.iter().enumerate())
        .filter(|(_, used)| used.total > 0.0)
        .map(|(slot, used)| {
            let density = of(settings, "filament_density", slot).unwrap_or(0.0);
            let price = of(settings, "filament_cost", slot).unwrap_or(0.0).max(0.0);
            let radius = of(settings, "filament_diameter", slot).unwrap_or(1.75) / 2.0;
            let area = std::f64::consts::PI * radius * radius;
            // Metres, grams and money, each unrounded.
            let come_to = |mm3: f64| {
                let grams = mm3 * 0.001 * density;
                json!({ "m": mm3 / area / 1e3, "g": grams, "cost": grams * price * 0.001 })
            };
            let FilamentUse {
                total,
                support,
                tower,
                flushed,
            } = *used;
            json!({
                "filament": number(slot + 1),
                "slot": slot + 1,
                "price": price,
                "model": come_to((total - support - tower - flushed).max(0.0)),
                "support": come_to(support),
                "flushed": come_to(flushed),
                "tower": come_to(tower),
                "total": come_to(total),
            })
        })
        .collect();
    let rate = (settings.float("time_cost").ok().flatten())
        .unwrap_or(0.0)
        .max(0.0);
    let hours = summary.seconds / 3600.0;
    // What is shown: each part rounded to the cent and the total their sum,
    // so that the figures add up (`finish_display`).
    let shown = |line: &Value| cents(line["total"]["cost"].as_f64().unwrap_or(0.0));
    let material: f64 = filaments.iter().map(shown).sum();
    let machine = cents(rate * hours);
    json!({
        "filaments": filaments,
        "hours": hours,
        "rate": rate,
        "material": material,
        "machine": machine,
        "total": material + machine,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_is_rounded_half_away_from_nothing() {
        assert_eq!(cents(0.125), 0.13);
        assert_eq!(cents(1.005), 1.01);
        assert_eq!(cents(-0.125), -0.13);
        assert_eq!(cents(0.0), 0.0);
        assert_eq!(cents(2.344), 2.34);
    }

    #[test]
    fn a_plate_costs_its_filaments_and_the_machines_time() {
        let settings = Settings::from_json(
            r#"{"filament_density": ["1.25", "1.0", "1.0"], "filament_cost": ["20", "30", "0"],
                "filament_diameter": ["1.75", "1.75", "1.75"], "time_cost": "1.5"}"#,
        )
        .unwrap();
        // 10 cm³ of the first, a tenth of it support and a fifth the
        // tower's; 4 cm³ of the third, 1 of it flushed; none of the second.
        let summary = Summary {
            seconds: 5400.0,
            filaments: vec![
                FilamentUse {
                    total: 10_000.0,
                    support: 1_000.0,
                    tower: 2_000.0,
                    flushed: 0.0,
                },
                FilamentUse::default(),
                FilamentUse {
                    total: 4_000.0,
                    flushed: 1_000.0,
                    ..FilamentUse::default()
                },
            ],
            ..Summary::default()
        };
        let costs = of_plate(&summary, &settings, |slot| slot + 10);
        let near = |value: &Value, expected: f64| {
            let found = value.as_f64().unwrap();
            assert!((found - expected).abs() < 1e-9, "{found} for {expected}");
        };
        let [first, third] = costs["filaments"].as_array().unwrap().as_slice() else {
            panic!("{costs}");
        };
        assert_eq!(
            (&first["filament"], &third["filament"]),
            (&json!(11), &json!(13))
        );
        // 12.5 g at 20 a kilogram.
        near(&first["total"]["g"], 12.5);
        near(&first["total"]["cost"], 0.25);
        near(&first["model"]["g"], 8.75);
        near(&first["support"]["cost"], 0.025);
        near(&first["tower"]["cost"], 0.05);
        near(
            &first["total"]["m"],
            10.0 / (std::f64::consts::PI * 0.875 * 0.875),
        );
        near(&third["model"]["g"], 3.0);
        near(&third["flushed"]["g"], 1.0);
        near(&third["total"]["cost"], 0.0);
        // An hour and a half at 1.5.
        near(&costs["machine"], 2.25);
        near(&costs["material"], 0.25);
        near(&costs["total"], 2.5);
    }
}
