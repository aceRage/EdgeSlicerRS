//! "Costs" (CostsDialog.cpp): your prices of every filament and rates of
//! every printer in one window, a project's fees and markup, and "Set my
//! price" and "Set my rate" beside a preset's own. What is kept and what
//! applies is `own.rs`' and `pricing.rs`'.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use edge_config::{Kind, Settings, Value as Setting, Vendor};
use edge_engine::Shelf;
use serde_json::{Value, json};

use super::{
    Named,
    own::{self, Identity, Of, Own, Resolved, Source},
};
use crate::api::{
    Choices, File, Session,
    i18n::{fill, tr},
    lock, prefs,
    presets::inside_of,
    settings::{self, Basis},
};

/// The calls answered here.
pub(in crate::api) const JSON: [&str; 4] = ["costs", "costs_save", "cost_of", "cost_set"];

/// The setting that says what a preset's costs, and the kind of preset.
fn setting(of: Of) -> (Kind, &'static str) {
    match of {
        Of::Filaments => (Kind::Filament, "filament_cost"),
        Of::Machines => (Kind::Machine, "time_cost"),
    }
}

/// The first of a setting's texts, or its one.
fn first(settings: &Settings, key: &str) -> String {
    (settings.texts(key).and_then(|list| list.first().cloned()))
        .or_else(|| settings.text(key).map(str::to_owned))
        .unwrap_or_default()
}

fn amount_in(settings: &Settings, of: Of) -> f64 {
    first(settings, setting(of).1).trim().parse().unwrap_or(0.0)
}

/// The reference's `filament_vendor` and `filament_type` of a preset that
/// has none, by which it is looked up.
const NO_MAKER: &str = "(Undefined)";
const USUAL_TYPE: &str = "PLA";

/// "Bambulab", as the vendor's profiles call it, is "Bambu Lab" as its
/// printers do (`display_vendor`); nothing for no maker.
fn maker(vendor: &str) -> &str {
    match vendor {
        NO_MAKER => "",
        vendor if vendor.eq_ignore_ascii_case("bambulab") => "Bambu Lab",
        vendor => vendor,
    }
}

/// A filament as it is named to the person: "Bambu PLA Basic (Bambu Lab,
/// PLA)" (`family_label`).
fn label(id: &Identity) -> String {
    let of: Vec<&str> = ([maker(&id.vendor), &id.kind].into_iter())
        .filter(|text| !text.is_empty())
        .collect();
    match of.is_empty() {
        true => id.name.clone(),
        false => format!("{} ({})", id.name, of.join(", ")),
    }
}

/// What a preset's place in a project says of it, over the preset itself.
#[derive(Default)]
struct Said {
    vendor: String,
    kind: String,
    model: String,
    /// The preset it is made from, where the preset is not here.
    parent: String,
}

/// One row of the window.
struct Row {
    id: Identity,
    preset_only: bool,
    presets: usize,
    visible: bool,
    /// The least and the most its presets say.
    range: Option<(f64, f64)>,
}

impl Row {
    fn with(&mut self, amount: f64) {
        self.presets += 1;
        self.range = Some(match self.range {
            Some((least, most)) => (least.min(amount), most.max(amount)),
            None => (amount, amount),
        });
    }

    fn json(&self, of: Of, own: &Own) -> Value {
        let yours = match self.preset_only {
            true => own.for_preset(of, &self.id.preset),
            false => own.for_all(of, &self.id),
        };
        json!({
            "vendor": self.id.vendor,
            "maker": maker(&self.id.vendor),
            "type": self.id.kind,
            "name": self.id.name,
            "preset": self.preset_only.then_some(&self.id.preset),
            "presets": self.presets,
            "visible": self.visible,
            "least": self.range.map(|range| range.0),
            "most": self.range.map(|range| range.1),
            "yours": yours,
        })
    }
}

/// The amount an argument gives: a number, or null for none.
fn amount_given(value: Option<&Value>) -> Result<Option<f64>, String> {
    match value {
        None => Err("amount was not given".into()),
        Some(Value::Null) => Ok(None),
        Some(value) => (value.as_f64().filter(|amount| own::fits(*amount)).map(Some))
            .ok_or_else(|| tr("Enter an amount of 0 or more, for example 23.50.")),
    }
}

impl Session {
    pub(in crate::api) fn costs_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "costs" => self.costs(args),
            "costs_save" => self.costs_save(args),
            "cost_of" => self.cost_of(args),
            _ => self.cost_set(args),
        }
    }

    /// The vendors whose presets are here: the project's, those of the
    /// printers added, and the shared filament library.
    fn cost_shelves(&self, vendor: Option<&str>) -> Vec<Arc<Shelf>> {
        let added: Vec<String> = {
            let state = lock(&self.state);
            state.store.data.models.keys().cloned().collect()
        };
        let library = Vendor::FILAMENT_LIBRARY.to_owned();
        let mut names: Vec<String> = vendor.map(str::to_owned).into_iter().collect();
        for name in added.into_iter().chain([library]) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        (names.iter())
            .filter_map(|name| self.shelf(name).ok())
            .collect()
    }

    /// What a preset that says `amount` is looked up by (`identify`,
    /// `identify_machine`): one of the person's goes by the one it is made
    /// from.
    fn cost_identity(
        &self,
        of: Of,
        name: &str,
        said: Said,
        shelves: &[Arc<Shelf>],
        inside: &[edge_engine::InsidePreset],
    ) -> Identity {
        let kind = setting(of).0;
        let shelf_of = |name: &str| shelves.iter().find(|shelf| shelf.knows(kind, name));
        let mut id = Identity {
            preset: name.to_owned(),
            kind: said.kind,
            ..Identity::default()
        };
        // The preset it is made from, and whether that is known here.
        let mut base = name.to_owned();
        if shelf_of(name).is_none() {
            let parent = match (self.users().get(kind, name)).map(|own| own.inherits.clone()) {
                Some(parent) => parent,
                None => (inside_of(inside, kind, name))
                    .map(|own| own.inherits.clone())
                    .unwrap_or(Some(said.parent)),
            };
            if let Some(parent) = parent.filter(|parent| !parent.is_empty()) {
                let shelf = shelf_of(&parent).or(shelves.first());
                id.parent = shelf
                    .and_then(|shelf| self.resolve_in(shelf, kind, &parent, inside).ok())
                    .filter(|_| {
                        self.users().get(kind, name).is_some()
                            || inside_of(inside, kind, name).is_some()
                    })
                    .map(|parent| amount_in(&parent, of));
                base = parent;
            }
        }
        match of {
            Of::Filaments => {
                let or = |text: String, usual: &str| match text.is_empty() {
                    true => usual.to_owned(),
                    false => text,
                };
                id.vendor = or(said.vendor, NO_MAKER);
                id.kind = or(id.kind, USUAL_TYPE);
                id.name = own::filament_name(&base);
            }
            Of::Machines => {
                // A preset of a preset of the person's: the system's.
                let system = self.system_printer(&base);
                id.vendor = (shelf_of(&base).or_else(|| shelf_of(&system)))
                    .map(|shelf| shelf.vendor_title().to_owned())
                    .unwrap_or_default();
                id.name = match own::collapse(&said.model) {
                    model if model.is_empty() => own::printer_name(&base),
                    model => model,
                };
            }
        }
        id
    }

    /// What each filament of a project and its printer are looked up by,
    /// and what they say themselves (`resolve_slots`, `resolve_machine`).
    pub(in crate::api) fn costs_named(
        &self,
        choices: &Choices,
        basis: &Basis,
        overrides: &edge_engine::Overrides,
    ) -> Result<Named, String> {
        let settled = edge_engine::settled(&basis.chosen, overrides, basis.project.as_deref())
            .map_err(|e| e.to_string())?;
        let shelves = self.cost_shelves(choices.vendor.as_deref());
        let texts = |key: &str| settled.texts(key).unwrap_or_default();
        let at = |list: &[String], slot: usize| list.get(slot).cloned().unwrap_or_default();
        let (names, prices) = (texts("filament_settings_id"), texts("filament_cost"));
        let (vendors, types) = (texts("filament_vendor"), texts("filament_type"));
        // [process, filament 1 to n, printer]
        let parents = texts("inherits_group");
        let filaments = (names.iter().zip(prices).enumerate())
            .map(|(slot, (name, price))| {
                let said = Said {
                    vendor: at(vendors, slot),
                    kind: at(types, slot),
                    parent: at(parents, slot + 1),
                    ..Said::default()
                };
                let id = self.cost_identity(Of::Filaments, name, said, &shelves, &choices.inside);
                (id, price.trim().parse().unwrap_or(0.0))
            })
            .collect();
        let said = Said {
            model: first(&settled, "printer_model"),
            parent: parents.last().cloned().unwrap_or_default(),
            ..Said::default()
        };
        let printer = first(&settled, "printer_settings_id");
        let machine = self.cost_identity(Of::Machines, &printer, said, &shelves, &choices.inside);
        Ok(Named {
            filaments,
            machine: (machine, amount_in(&settled, Of::Machines)),
        })
    }

    /// The rows of the window (`build_filament_rows`, `build_machine_rows`):
    /// one for each filament or printer model a preset here is for, and one
    /// for everything of yours that is for something else, so that nothing
    /// set is hidden.
    fn cost_rows(&self, of: Of, own: &Own, shelves: &[Arc<Shelf>]) -> Vec<Row> {
        let (kind, _) = setting(of);
        let library = Vendor::FILAMENT_LIBRARY;
        let shown = self.shown_filaments();
        let added = self.printers_added();
        let users = self.users();
        // Every preset once: its name, whether it is among those picked, and
        // its settings.
        let mut presets: HashMap<String, (bool, Settings)> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for shelf in shelves {
            for name in shelf.all_of(kind) {
                if presets.contains_key(&name) {
                    continue;
                }
                let Ok(settings) = shelf.resolve(kind, &name) else {
                    continue;
                };
                let picked = match of {
                    Of::Filaments => (shown.as_ref())
                        .map_or(shelf.vendor() != library, |shown| shown.contains(&name)),
                    Of::Machines => added.contains(&name),
                };
                order.push(name.clone());
                presets.insert(name, (picked, settings));
            }
        }
        for preset in users.of(kind) {
            let name = &preset.name;
            let Some(shelf) = shelves.first().filter(|_| !presets.contains_key(name)) else {
                continue;
            };
            let shelf = (preset.inherits.as_deref())
                .and_then(|parent| shelves.iter().find(|shelf| shelf.knows(kind, parent)))
                .unwrap_or(shelf);
            let Ok(settings) = self.resolve_named(shelf, kind, name) else {
                continue;
            };
            order.push(name.clone());
            presets.insert(name.clone(), (preset.visible, settings));
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        let key = |id: &Identity| own::key(of, &id.vendor, &id.kind, &id.name);
        for name in &order {
            let (picked, settings) = &presets[name];
            let said = Said {
                vendor: first(settings, "filament_vendor"),
                kind: match of {
                    Of::Filaments => first(settings, "filament_type"),
                    Of::Machines => String::new(),
                },
                model: first(settings, "printer_model"),
                parent: String::new(),
            };
            let id = self.cost_identity(of, name, said, shelves, &[]);
            if id.name.is_empty() {
                continue;
            }
            let at = *places.entry(key(&id)).or_insert_with(|| {
                rows.push(Row {
                    id,
                    preset_only: false,
                    presets: 0,
                    visible: false,
                    range: None,
                });
                rows.len() - 1
            });
            rows[at].visible |= picked;
            rows[at].with(amount_in(settings, of));
        }
        for entry in &own.table(of).entries {
            let id = Identity {
                preset: entry.preset.clone().unwrap_or_default(),
                vendor: entry.vendor.clone(),
                kind: entry.kind.clone(),
                name: entry.name.clone(),
                parent: None,
            };
            if entry.preset.is_none() && places.contains_key(&key(&id)) {
                continue;
            }
            let known = presets.get(&id.preset).filter(|_| entry.preset.is_some());
            let mut row = Row {
                id,
                preset_only: entry.preset.is_some(),
                presets: 0,
                visible: known.is_some(),
                range: None,
            };
            if let Some((_, settings)) = known {
                row.with(amount_in(settings, of));
            }
            rows.push(row);
        }
        rows.sort_by_cached_key(|row| {
            (
                maker(&row.id.vendor).to_lowercase(),
                row.id.name.to_lowercase(),
                row.id.kind.clone(),
                row.preset_only,
                row.id.preset.clone(),
            )
        });
        rows
    }

    /// `costs { project? }`: `filaments` and `machines` (a [`Row`] each),
    /// your `default_rate`, the `pricing` you usually go by and the
    /// project's `own`, and why your file could not be read (`trouble`).
    fn costs(&self, args: &Value) -> Result<Value, String> {
        let (own, trouble, pricing, vendor) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                state.costs.own.clone(),
                state.costs.trouble.clone(),
                project.pricing.now(),
                project.choices.vendor.clone(),
            )
        };
        let shelves = self.cost_shelves(vendor.as_deref());
        let rows = |of: Of| -> Vec<Value> {
            (self.cost_rows(of, &own, &shelves).iter())
                .map(|row| row.json(of, &own))
                .collect()
        };
        Ok(json!({
            "filaments": rows(Of::Filaments),
            "machines": rows(Of::Machines),
            "default_rate": own.default_rate,
            "pricing": own.pricing.json(),
            "own": pricing.json(),
            "trouble": trouble,
        }))
    }

    /// Keeps `now` in place of the costs of yours, and lets go of every
    /// slice whose G-code says what it cost by the old ones. What went
    /// wrong when they could not be written: they apply all the same while
    /// the app runs, as in the reference.
    fn keep_costs(&self, now: Own) -> Option<String> {
        let mut state = lock(&self.state);
        let slices = !now.slices_like(&state.costs.own);
        state.costs.own = Arc::new(now);
        let failed = match &state.costs.file {
            Some(file) => state.costs.own.save(file).err().map(|_| {
                fill(
                    &tr("Could not save your costs to %1%. They apply until EdgeSlicer is closed."),
                    &[&file.display()],
                )
            }),
            None => None,
        };
        if failed.is_none() {
            state.costs.trouble = None;
        }
        let priced = prefs::on(&state.store.data.prefs, prefs::PRICES);
        for project in state.projects.iter_mut().filter(|_| slices) {
            // One on its way is of the old ones too (an edit calls it off
            // the same way).
            if let Some(work) = project.work.as_ref().filter(|_| priced) {
                work.cancel
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let had = project.results.len();
            project.results.retain(|_, done| !done.prices);
            if project.results.len() < had {
                project.changed += 1;
            }
        }
        failed
    }

    /// `costs_save { project?, filaments?, machines?, default_rate?,
    /// pricing?, own? }`: what was changed in the window, all of it or
    /// none. A row is `{ vendor, type, name, preset?, amount }`, `amount`
    /// null to take yours away. `pricing` is every usual fee, `own` those of
    /// the project that changed (null: the usual one). Answers the strip,
    /// and in `failed` why it could not be written.
    fn costs_save(&self, args: &Value) -> Result<Value, String> {
        let (mut own, was) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            ((*state.costs.own).clone(), project.pricing.now())
        };
        let before = own.clone();
        for (of, rows) in [(Of::Filaments, "filaments"), (Of::Machines, "machines")] {
            for row in args
                .get(rows)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let text = |key: &str| {
                    (row.get(key).and_then(Value::as_str))
                        .unwrap_or_default()
                        .to_owned()
                };
                let id = Identity {
                    preset: text("preset"),
                    vendor: text("vendor"),
                    kind: text("type"),
                    name: text("name"),
                    parent: None,
                };
                let alone = !id.preset.is_empty();
                own.set(of, &id, alone, amount_given(row.get("amount"))?)?;
            }
        }
        if let Some(rate) = args.get("default_rate") {
            own.set_default_rate(amount_given(Some(rate))?)?;
        }
        if let Some(pricing) = args.get("pricing").and_then(Value::as_object) {
            let all = super::pricing::Project::default().changed(pricing)?;
            own.pricing = own.pricing.with(&all);
        }
        let now = match args.get("own").and_then(Value::as_object) {
            Some(changed) => was.changed(changed)?,
            None => was,
        };
        let failed = (own != before).then(|| self.keep_costs(own)).flatten();
        let mut state = lock(&self.state);
        let at = state.target(args)?;
        state.projects[at].pricing.now = now;
        Ok(state.listing_with(json!({ "failed": failed })))
    }

    /// The preset a "Set my price" is beside: that of a project's filament,
    /// or its printer's.
    fn cost_asked(&self, args: &Value) -> Result<(Of, Identity, Resolved, Arc<Own>), String> {
        let of = Of::named(
            args.get("kind")
                .and_then(Value::as_str)
                .unwrap_or("filament"),
        )
        .ok_or("kind is neither filament nor printer")?;
        let (choices, file, own): (Choices, Option<Arc<File>>, Arc<Own>) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.choices.clone(),
                project.file.clone(),
                state.costs.own.clone(),
            )
        };
        let basis = self.basis(&choices, file.as_deref())?;
        let named = self.costs_named(&choices, &basis, &settings::overrides(&choices, &basis))?;
        let (id, amount) = match of {
            Of::Machines => named.machine,
            Of::Filaments => {
                let number = args.get("filament").and_then(Value::as_u64).unwrap_or(1);
                (usize::try_from(number).ok().and_then(|n| n.checked_sub(1)))
                    .and_then(|slot| named.filaments.into_iter().nth(slot))
                    .ok_or_else(|| format!("there is no filament {number}"))?
            }
        };
        let resolved = own.resolve(of, &id, amount);
        Ok((of, id, resolved, own))
    }

    /// `cost_of { project?, kind, filament? }`: what applies to the preset
    /// (`note`), and what "Set my price" or "Set my rate" shows.
    fn cost_of(&self, args: &Value) -> Result<Value, String> {
        let (of, id, resolved, own) = self.cost_asked(args)?;
        let symbol = prefs::text(&lock(&self.state).store.data.prefs, prefs::CURRENCY);
        let (all, only) = match of {
            Of::Filaments => (
                fill(&tr("Every %1%, all printers and nozzles"), &[&label(&id)]),
                fill(&tr("This preset only: %1%"), &[&id.preset]),
            ),
            Of::Machines => (
                fill(&tr("Every %1%, all nozzle variants"), &[&id.name]),
                fill(&tr("This printer preset only: %1%"), &[&id.preset]),
            ),
        };
        Ok(json!({
            "note": note(of, &id, &resolved, &symbol),
            "applied": resolved.amount,
            "preset": resolved.preset,
            "all_label": all,
            "all": own.for_all(of, &id),
            "all_possible": !id.name.is_empty(),
            "preset_label": only,
            "preset_only": own.for_preset(of, &id.preset),
        }))
    }

    /// `cost_set { project?, kind, filament?, preset_only?, amount }`: sets
    /// yours for the filament or the model, or for the preset alone; null
    /// takes it away. Answers as [`Session::costs_save`].
    fn cost_set(&self, args: &Value) -> Result<Value, String> {
        let (of, id, _, own) = self.cost_asked(args)?;
        let alone = (args.get("preset_only").and_then(Value::as_bool)).unwrap_or(false);
        let mut now = (*own).clone();
        let changed = now.set(of, &id, alone, amount_given(args.get("amount"))?)?;
        let failed = changed.then(|| self.keep_costs(now)).flatten();
        Ok(lock(&self.state).listing_with(json!({ "failed": failed })))
    }
}

/// Which amount applies and why, for the line under a preset's own
/// (`filament_price_note`, `machine_rate_note`).
fn note(of: Of, id: &Identity, by: &Resolved, symbol: &str) -> String {
    let unit = match of {
        Of::Filaments => "kg",
        Of::Machines => "h",
    };
    let money = |amount: f64| format!("{symbol}{:.2}/{unit}", super::cents(amount));
    let (applied, preset) = (money(by.amount), money(by.preset));
    let parent = money(id.parent.unwrap_or(0.0));
    let shadowed = by.shadowed.map(money);
    match (of, by.source, shadowed) {
        (Of::Filaments, Source::PresetOnly, _) => fill(
            &tr("Your price for this preset applies: %1% (preset value %2%)."),
            &[&applied, &preset],
        ),
        (Of::Filaments, Source::All | Source::Default, _) => fill(
            &tr("Your price applies: %1% for every %2% (preset value %3%)."),
            &[&applied, &label(id), &preset],
        ),
        (Of::Filaments, Source::OwnPreset, Some(yours)) => fill(
            &tr(
                "This preset's own price applies (%1%): you set it different from its parent's %2%, so your price for %3% (%4%) is not used here.",
            ),
            &[&preset, &parent, &label(id), &yours],
        ),
        (Of::Filaments, Source::OwnPreset, None) => tr("This preset's own price applies."),
        (Of::Filaments, Source::Preset, _) => fill(
            &tr("No price of your own for %1%: slicing uses this preset's price."),
            &[&label(id)],
        ),
        (Of::Machines, Source::PresetOnly, _) => fill(
            &tr("Your rate for this printer preset applies: %1% (preset value %2%)."),
            &[&applied, &preset],
        ),
        (Of::Machines, Source::All, _) => fill(
            &tr("Your rate applies: %1% for every %2% (preset value %3%)."),
            &[&applied, &id.name, &preset],
        ),
        (Of::Machines, Source::Default, _) => fill(
            &tr("Your default rate applies: %1% (preset value %2%)."),
            &[&applied, &preset],
        ),
        (Of::Machines, Source::OwnPreset, Some(yours)) => fill(
            &tr(
                "This preset's own time cost applies (%1%): you set it different from its parent's %2%, so your rate (%3%) is not used here.",
            ),
            &[&preset, &parent, &yours],
        ),
        (Of::Machines, Source::OwnPreset, None) => tr("This preset's own time cost applies."),
        (Of::Machines, Source::Preset, _) => fill(
            &tr("No rate of your own for %1%: slicing uses this preset's time cost."),
            &[&id.name],
        ),
    }
}

impl Named {
    /// Puts yours into what a plate is sliced with, for G-code that says
    /// what it costs (CostOverrides.cpp `apply`). The presets, the project
    /// and every other file keep theirs.
    pub(in crate::api) fn lay_over(&self, own: &Own, overrides: &mut edge_engine::Overrides) {
        for (slot, (id, price)) in self.filaments.iter().enumerate() {
            let by = own.resolve(Of::Filaments, id, *price);
            if !by.yours() {
                continue;
            }
            if overrides.filaments.len() <= slot {
                (overrides.filaments).resize_with(slot + 1, Settings::default);
            }
            overrides.filaments[slot].insert("filament_cost", Setting::One(by.amount.to_string()));
        }
        let by = own.resolve(Of::Machines, &self.machine.0, self.machine.1);
        if by.yours() {
            (overrides.settings).insert("time_cost", Setting::One(by.amount.to_string()));
        }
    }
}

/// The costs of yours a session goes by, and where they are kept.
#[derive(Default)]
pub(in crate::api) struct Held {
    pub(in crate::api) own: Arc<Own>,
    file: Option<PathBuf>,
    /// Why the file could not be read; it is set aside at the next save.
    trouble: Option<String>,
}

impl Held {
    pub(in crate::api) fn open(folder: Option<PathBuf>) -> Self {
        let file = folder.map(|folder| folder.join("cost").join("filament_overrides.json"));
        let (own, trouble) = match file.as_deref().map(Own::open) {
            Some(Err(why)) => (Own::default(), Some(why)),
            Some(Ok(own)) => (own, None),
            None => (Own::default(), None),
        };
        Self {
            own: Arc::new(own),
            file,
            trouble,
        }
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
