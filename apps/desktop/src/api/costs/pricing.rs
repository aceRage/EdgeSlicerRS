//! What a print is sold for (CostPricing.cpp): fees and a markup on top of
//! what its filament and the printer's time cost. For showing only: none
//! of it is a print setting, so a change slices nothing anew, and none of
//! it is ever in G-code.
//!
//! For each plate, a print job of its own: assembly (hours by a rate), a
//! fee for every printable copy on it, one for every part of those that is
//! of the model (no modifier, nothing cut out, no support blocker), and one
//! each for setting up and packaging. The markup is on the cost, so 100 %
//! doubles it: a percentage of the material or of the total cost, or an
//! amount for each plate. Every line is rounded to the cent and a total is
//! the sum of its rounded lines, so that the figures shown add up; of
//! several plates it is the sum of theirs.
//!
//! Your usual ones are kept with your prices (`own.rs`); a project may have
//! its own for any of them, kept in its file as the model's metadata
//! `edgeslicer_pricing`. The reference leaves that out of "Export Bambu
//! 3MF" and of a sliced file, and so does this.

use serde_json::{Map, Value, json};

use super::{cents, own};

/// The fields, as the file names them: the markup's type, basis and value
/// are one, as a value means nothing without its type.
pub(super) const KEYS: [&str; 7] = [
    "markup",
    "assembly_hours",
    "assembly_rate_per_h",
    "fee_per_object",
    "fee_per_part",
    "fee_per_plate",
    "packaging_per_plate",
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Markup {
    /// An amount for each plate, not a percentage.
    pub flat: bool,
    /// A percentage of the material alone, not of the total cost.
    pub of_material: bool,
    pub value: f64,
}

/// A value for every field.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Pricing {
    pub markup: Markup,
    /// Those of [`KEYS`] after the markup.
    amounts: [f64; 6],
}

/// One field's value.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Field {
    Markup(Markup),
    Amount(f64),
}

fn read_field(at: usize, value: &Value) -> Option<Field> {
    let amount = |value: &Value| value.as_f64().filter(|value| own::fits(*value));
    if at > 0 {
        return amount(value).map(Field::Amount);
    }
    let fields = value.as_object()?;
    let word = |key: &str, usual: &'static str| {
        (fields.get(key).and_then(Value::as_str))
            .unwrap_or(usual)
            .to_owned()
    };
    Some(Field::Markup(Markup {
        flat: match word("type", "percent").as_str() {
            "percent" => false,
            "flat" => true,
            _ => return None,
        },
        of_material: match word("basis", "overall").as_str() {
            "overall" => false,
            "material" => true,
            _ => return None,
        },
        value: amount(fields.get("value")?)?,
    }))
}

impl Field {
    fn json(self) -> Value {
        match self {
            Self::Amount(amount) => json!(amount),
            Self::Markup(markup) => json!({
                "type": if markup.flat { "flat" } else { "percent" },
                "basis": if markup.of_material { "material" } else { "overall" },
                "value": markup.value,
            }),
        }
    }
}

impl Pricing {
    fn field(&self, at: usize) -> Field {
        match at {
            0 => Field::Markup(self.markup),
            _ => Field::Amount(self.amounts[at - 1]),
        }
    }

    fn put(&mut self, at: usize, field: Field) {
        match field {
            Field::Markup(markup) => self.markup = markup,
            Field::Amount(amount) => self.amounts[at - 1] = amount,
        }
    }

    /// Those of an object; a field that is not there or no amount is 0.
    pub(super) fn read(from: &Map<String, Value>) -> Self {
        Self::default().with(&Project::read(from))
    }

    /// These with a project's own over them.
    pub(super) fn with(mut self, project: &Project) -> Self {
        for (at, field) in project.fields.iter().enumerate() {
            if let Some(field) = field {
                self.put(at, *field);
            }
        }
        self
    }

    pub(super) fn json(&self) -> Map<String, Value> {
        (KEYS.iter().enumerate())
            .map(|(at, key)| ((*key).to_owned(), self.field(at).json()))
            .collect()
    }
}

/// What a project has of its own.
#[derive(Clone, Debug, Default)]
pub(in crate::api) struct Project {
    fields: [Option<Field>; 7],
    /// What a later version put with them, written back.
    extra: Map<String, Value>,
}

/// Two are alike when their fields are: the reference's `operator==`.
impl PartialEq for Project {
    fn eq(&self, other: &Self) -> bool {
        self.fields == other.fields
    }
}

impl Project {
    fn read(from: &Map<String, Value>) -> Self {
        Self {
            fields: std::array::from_fn(|at| {
                (from.get(KEYS[at])).and_then(|value| read_field(at, value))
            }),
            extra: own::beside(from, &KEYS.iter().copied().chain(["v"]).collect::<Vec<_>>()),
        }
    }

    /// As a project's file has it; nothing for what is no object.
    pub(in crate::api) fn of(text: Option<&str>) -> Self {
        text.and_then(|text| serde_json::from_str::<Value>(text).ok())
            .and_then(|value| value.as_object().map(Self::read))
            .unwrap_or_default()
    }

    /// As a project's file has it; empty when it has none of its own.
    pub(in crate::api) fn text(&self) -> String {
        if self.fields.iter().all(Option::is_none) {
            return String::new();
        }
        let mut all = self.extra.clone();
        all.insert("v".into(), json!(1));
        all.extend(self.json());
        Value::Object(all).to_string()
    }

    /// Its own alone.
    pub(super) fn json(&self) -> Map<String, Value> {
        (KEYS.iter().zip(&self.fields))
            .filter_map(|(key, field)| Some(((*key).to_owned(), (*field)?.json())))
            .collect()
    }

    /// This with the fields `args` gives: each a value, or null to go by
    /// the usual one. One that is no such value is refused.
    pub(super) fn changed(&self, args: &Map<String, Value>) -> Result<Self, String> {
        let mut changed = self.clone();
        for (key, value) in args {
            let at = (KEYS.iter().position(|known| known == key))
                .ok_or_else(|| format!("there is no fee named {key}"))?;
            changed.fields[at] = match value {
                Value::Null => None,
                value => {
                    Some(read_field(at, value).ok_or_else(|| format!("{key} cannot be {value}"))?)
                }
            };
        }
        Ok(changed)
    }
}

/// What a project has of its own now, and as its file has it. No part of
/// undo, as in the reference.
#[derive(Clone, Debug, Default)]
pub(in crate::api) struct Kept {
    pub(super) now: Project,
    saved: Project,
}

impl Kept {
    pub(in crate::api) fn of(text: Option<&str>) -> Self {
        let now = Project::of(text);
        Self {
            saved: now.clone(),
            now,
        }
    }

    pub(in crate::api) fn unsaved(&self) -> bool {
        self.now != self.saved
    }

    pub(in crate::api) fn now(&self) -> Project {
        self.now.clone()
    }

    pub(in crate::api) fn wrote(&mut self, written: Project) {
        self.saved = written;
    }
}

/// What the fees of a plate count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::api) struct Counts {
    pub objects: usize,
    pub parts: usize,
}

impl Counts {
    /// Of a model's plate: every copy on it that prints, and the parts of
    /// the model each has (`count_plate_items`). `plate` none for a file
    /// without plates, all of which is one.
    pub(in crate::api) fn of(model: &edge_engine::Model, plate: Option<u32>) -> Self {
        let on = plate.and_then(|plate| model.plates().iter().find(|on| on.id() == plate));
        let mut counts = Self::default();
        for object in model.objects() {
            let parts = (object.shape().parts().iter())
                .filter(|part| part.kind == edge_engine::PartKind::Normal)
                .count();
            if parts == 0 {
                continue;
            }
            let copies = (object.copies().iter())
                .filter(|copy| copy.printable())
                .filter(|copy| on.is_none_or(|plate| plate.copies().contains(&copy.id())))
                .count();
            counts.objects += copies;
            counts.parts += copies * parts;
        }
        counts
    }
}

/// A plate's `material` and `machine` cost, each to the cent, with the fees
/// and the markup (`price_plate`).
pub(super) fn priced(material: f64, machine: f64, counts: Counts, by: &Pricing) -> Value {
    let [hours, rate, object, part, setup, packaging] = by.amounts;
    let assembly = cents(hours * rate);
    let objects = cents(counts.objects as f64 * object);
    let parts = cents(counts.parts as f64 * part);
    let (setup, packaging) = (cents(setup), cents(packaging));
    let fees = assembly + objects + parts + setup + packaging;
    let total = material + machine + fees;
    let markup = match by.markup {
        Markup {
            flat: true, value, ..
        } => cents(value),
        Markup {
            of_material, value, ..
        } => cents(if of_material { material } else { total } * value / 100.0),
    };
    json!({
        "objects": counts.objects,
        "parts": counts.parts,
        "assembly_hours": hours,
        "assembly": assembly,
        "object_fees": objects,
        "part_fees": parts,
        "setup_fees": setup,
        "packaging": packaging,
        "fees": fees,
        "total_cost": total,
        "markup": markup,
        "selling_price": total + markup,
        "by": by.json(),
    })
}

#[cfg(test)]
#[path = "pricing_tests.rs"]
mod tests;
