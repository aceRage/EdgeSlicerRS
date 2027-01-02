//! What a sliced plate costs (CostEstimate.cpp `compute_cost`): each
//! filament's grams, by what they went into, at the price of its preset,
//! and the machine's time at the printer's rate. The page adds plates up
//! and writes it out (`ui/costs.js`).
//!
//! The prices and the rate are yours where you set some (`own.rs`), else
//! the presets'; fees and a markup come on top (`pricing.rs`). "Costs..."
//! sets them (`window.rs`).

use edge_config::Settings;
use edge_gcode::{FilamentUse, Summary};
use serde_json::{Value, json};

mod own;
mod pricing;
mod window;

pub(super) use own::Own;
pub(super) use pricing::{Counts, Kept, Project as OwnPricing};
pub(super) use window::{Held, JSON};

use own::{Identity, Of, Resolved};

/// What a plate's filaments and its printer are looked up by among your
/// costs, each with what its preset said when the plate was sliced.
#[derive(Clone, Debug, Default)]
pub(super) struct Named {
    /// The project's, filament 1 first.
    filaments: Vec<(Identity, f64)>,
    machine: (Identity, f64),
}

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
    grams_each(summary, settings).iter().sum()
}

/// The same of each slot.
pub(super) fn grams_each(summary: &Summary, settings: &Settings) -> Vec<f64> {
    (summary.filaments.iter().enumerate())
        .map(|(slot, used)| {
            used.total * 0.001 * of(settings, "filament_density", slot).unwrap_or(0.0)
        })
        .collect()
}

/// What `summary` comes to. `number` is a slot's filament in the project,
/// both from 1. With `yours` it is by your costs as they are now, whenever
/// the plate was sliced; without, by what `settings` say, as of a file that
/// was sliced somewhere else: what they leave out is not known.
pub(super) fn of_plate(
    summary: &Summary,
    settings: &Settings,
    number: impl Fn(usize) -> usize,
    yours: Option<(&Named, &Own)>,
) -> Value {
    let resolved = |of: Of, named: &(Identity, f64)| -> Option<Resolved> {
        Some(yours?.1.resolve(of, &named.0, named.1))
    };
    let applied = |slot: usize| {
        let named = yours?.0.filaments.get(number(slot + 1).checked_sub(1)?)?;
        resolved(Of::Filaments, named)
    };
    let filaments: Vec<Value> = (summary.filaments.iter().enumerate())
        .filter(|(_, used)| used.total > 0.0)
        .map(|(slot, used)| {
            let density = of(settings, "filament_density", slot).unwrap_or(0.0);
            let own = applied(slot);
            let price = (own.map(|own| own.amount))
                .or_else(|| of(settings, "filament_cost", slot))
                .unwrap_or(0.0)
                .max(0.0);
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
                "yours": own.is_some_and(|own| own.yours()),
                "model": come_to((total - support - tower - flushed).max(0.0)),
                "support": come_to(support),
                "flushed": come_to(flushed),
                "tower": come_to(tower),
                "total": come_to(total),
            })
        })
        .collect();
    let own = yours.and_then(|(named, _)| resolved(Of::Machines, &named.machine));
    let rate = (own.map(|own| own.amount))
        .or_else(|| settings.float("time_cost").ok().flatten())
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
        "your_rate": own.is_some_and(|own| own.yours()),
        "prices_known": yours.is_some() || settings.get("filament_cost").is_some(),
        "rate_known": yours.is_some() || settings.get("time_cost").is_some(),
        "material": material,
        "machine": machine,
        "total": material + machine,
    })
}

/// Puts the fees and the markup of a project to what one of its plates
/// costs, `gcode` as [`super::summary`] has it.
pub(super) fn price(gcode: &mut Value, counts: Counts, own: &Own, project: &OwnPricing) {
    let Some(costs) = gcode.get_mut("costs") else {
        return;
    };
    let part = |key: &str| costs[key].as_f64().unwrap_or(0.0);
    let by = own.pricing.with(project);
    let priced = pricing::priced(part("material"), part("machine"), counts, &by);
    costs["priced"] = priced;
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
        let costs = of_plate(&summary, &settings, |slot| slot + 10, None);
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
