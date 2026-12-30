//! The project's list of filaments, as the sidebar's "Filament
//! Management" edits it (Plater.cpp `Sidebar`): "Add one filament",
//! "Remove last filament", a row's "Delete" and "Merge with", its colour
//! ("Click to select filament color"), and "Apply All".
//!
//! What each filament is lives in two places: the model's own settings
//! (how many there are, their colours, what is flushed between them, and
//! for a project on its own settings every filament's values), which go
//! with the model through the undo history and into a save
//! (`edge_engine::Model::add_filament` and the rest); and the project's
//! choices (the preset each has, what is set over it), which a step of
//! the history here carries with it.
//!
//! The reference takes no snapshot for any of these (Plater.cpp
//! `on_filaments_change`, `on_filaments_delete`, `Sidebar::delete_filament`):
//! its filament list is not in the undo stack, while the renumbering of
//! the model a deletion makes is in the model that the stack holds, so an
//! undo after a deletion gives the objects back their old numbers against
//! the shorter list. Here each edit is one step, list and model together.

use std::collections::BTreeMap;
use std::sync::Arc;

use edge_config::Settings;
use edge_config::filaments::FILAMENT_NUMBERS;
use edge_engine::{FlushBasis, Model, NEXT_COLOURS};
use serde_json::{Value, json};

use super::flushing::{self, Multiplier};
use super::i18n::tr;
use super::printers::machine_of;
use super::{Choices, File, Project, Session, lock, needed, settings, whole};
use super::{ams_sync, filament_sync, file_colours, matching, mixed, multiace_sync};

/// The calls answered here.
pub(super) const JSON: [&str; 12] = [
    "filament_edit",
    "file_colours",
    "file_picture",
    "file_picture_seen",
    "filament_uses",
    "flush_volumes",
    "flush_calc",
    "mix_preview",
    "filament_match",
    "filament_sync",
    "multiace_sync",
    "ams_sync",
];

/// The choices a step of the history carries for the filaments: the
/// preset each has and what is set over it, as they were.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FilamentChoices {
    pub(super) presets: Vec<String>,
    pub(super) over: Vec<BTreeMap<String, String>>,
    /// For a step that set the flushing multiplier, the printer it was set
    /// on and where the multiplier came from: put back only on that
    /// printer, as another has its own.
    pub(super) flushing: Option<(Option<String>, Multiplier)>,
    /// For a step that renumbered the filaments, the process settings set
    /// over the preset that name one, as they were (none: not set). The
    /// others are not in the history and stay as they are. The first are of
    /// the process the project was on, another's of the one that stood
    /// aside for it ([`super::nozzles::Replaced`]).
    pub(super) named: Vec<Named>,
}

/// Settings set over a process, as they were (none: not set).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Named {
    process: Option<String>,
    values: BTreeMap<String, Option<String>>,
}

impl Named {
    /// Puts these in `over` and keeps what was there.
    fn swap_into(&mut self, over: &mut BTreeMap<String, String>) {
        for (key, value) in &mut self.values {
            let held = match value.take() {
                Some(value) => over.insert(key.clone(), value),
                None => over.remove(key),
            };
            *value = held;
        }
    }
}

impl FilamentChoices {
    pub(super) fn of(project: &Project) -> Self {
        Self {
            presets: project.choices.filaments.clone(),
            over: project.choices.filament_over.clone(),
            flushing: None,
            named: Vec::new(),
        }
    }

    /// Puts these in the project's choices and answers what was there.
    pub(super) fn swap_into(self, project: &mut Project) -> Self {
        let mut was = Self::of(project);
        if let Some((machine, multiplier)) = self.flushing {
            if machine == machine_of(project) {
                was.flushing = Some((machine, project.choices.flushing));
                project.choices.flushing = multiplier;
            } else {
                was.flushing = Some((machine, multiplier));
            }
        }
        // A process may have been put in another's place since, or be back
        // in it: each has its own again, wherever it stands now. What is of
        // one that is gone altogether waits for it.
        let now = project.choices.process.clone();
        let there = self.named.iter().any(|named| named.process == now);
        was.named = self.named;
        for (index, named) in was.named.iter_mut().enumerate() {
            let aside = (project.replaced.as_mut())
                .filter(|_| project.choices.from_presets && named.process != now)
                .and_then(|replaced| replaced.set_aside(named.process.as_deref()));
            match aside {
                Some(over) => named.swap_into(over),
                None if named.process == now || (index == 0 && !there) => {
                    named.swap_into(&mut project.choices.over);
                }
                None => {}
            }
        }
        if project.choices.filaments != self.presets {
            project.taken.forget_filaments();
        }
        project.choices.filaments = self.presets;
        project.choices.filament_over = self.over;
        was
    }
}

/// Each filament's preset made one entry for each of `count` filaments:
/// a filament past the last named has the last, as a slice reads it.
fn spread(presets: &[String], count: usize) -> Vec<String> {
    match presets.last() {
        None => Vec::new(),
        Some(last) => (0..count)
            .map(|at| presets.get(at).unwrap_or(last).clone())
            .collect(),
    }
}

/// What is set over each filament's preset with empty ones at the end
/// left out, as the session keeps it.
fn tidied(mut over: Vec<BTreeMap<String, String>>) -> Vec<BTreeMap<String, String>> {
    while over.last().is_some_and(BTreeMap::is_empty) {
        over.pop();
    }
    over
}

/// The flushing multiplier of the settings a slice reads.
fn multiplier_of(settled: &Settings) -> Option<f64> {
    let values = settled.floats("flush_multiplier").ok().flatten()?;
    values.first().copied().flatten()
}

/// What a process setting that names a filament says once that filament is
/// `0`, gone: the first for the walls and fills, else "Default".
fn without(key: &str) -> usize {
    match key {
        "wall_filament" | "sparse_infill_filament" | "solid_infill_filament" => 1,
        _ => 0,
    }
}

/// A filament's number as a setting gives it, 0 for none.
fn number(text: &str) -> usize {
    text.trim().parse().unwrap_or(0)
}

/// What is set over the process preset, and what the preset itself names,
/// after the filaments are renumbered by `map` (old number from 1 to new,
/// 0 for gone): each setting that has to change, and its value then (none:
/// no longer set). One set to a filament that is gone goes back to the
/// preset's (Plater.cpp `on_filaments_delete` erases the key).
///
/// **Differs** from the reference in what the preset itself names, which
/// there keeps its number and so prints in another filament than before.
fn renamed(
    over: &BTreeMap<String, String>,
    preset: Option<&Settings>,
    map: &dyn Fn(usize) -> usize,
) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    for key in FILAMENT_NUMBERS {
        let held = over.get(key).map(|value| number(value));
        let under = (preset.and_then(|preset| preset.text(key)))
            .map(number)
            .filter(|own| *own > 0);
        // The preset's own where that has changed, else nothing: it shows
        // through.
        let through = under.and_then(|own| {
            let new = match map(own) {
                0 => without(key),
                new => new,
            };
            (new != own).then_some(new)
        });
        let new = match held {
            Some(0) => Some(0),
            Some(own) => match map(own) {
                0 => through,
                new => Some(new),
            },
            None => through,
        };
        if new != held {
            out.insert(key.to_owned(), new.map(|new| new.to_string()));
        }
    }
    out
}

/// What a setting that names a filament is called (PrintConfig.cpp).
fn feature(key: &str) -> &'static str {
    match key {
        "wall_filament" => "Walls",
        "outer_wall_filament" => "Outer wall",
        "sparse_infill_filament" => "Infill",
        "solid_infill_filament" => "Solid infill",
        "top_surface_filament" => "Top surface",
        "bottom_surface_filament" => "Bottom surface",
        "ironing_filament" => "Ironing",
        "support_filament" => "Support/raft base",
        "support_interface_filament" => "Support/raft interface",
        "brim_filament_id" => "Brim",
        "obj_override_filament" => "Overrides apply to",
        _ => "Wipe tower",
    }
}

/// Where a filament is used, one list for each thing that comes of it when
/// it goes: what it is (`kind`), the names, and the filament they print in
/// then, by its number now and after (`to`, `new`), where it is one.
#[derive(Default)]
struct Uses {
    list: Vec<Value>,
}

impl Uses {
    fn add(&mut self, kind: &str, names: Vec<String>, to: Option<(usize, usize)>) {
        if names.is_empty() {
            return;
        }
        // Several of one name are one line, with how many.
        let mut counted: Vec<(String, usize)> = Vec::new();
        for name in names {
            match counted.iter_mut().find(|(held, _)| *held == name) {
                Some((_, count)) => *count += 1,
                None => counted.push((name, 1)),
            }
        }
        let names: Vec<String> = (counted.into_iter())
            .map(|(name, count)| match count {
                1 => name,
                _ => format!("{name} × {count}"),
            })
            .collect();
        self.list.push(json!({
            "kind": kind,
            "names": names,
            "to": to.map(|(to, _)| to),
            "new": to.map(|(_, new)| new),
        }));
    }
}

/// Where filament `gone` is used in a model and in the `process` settings
/// a slice reads, as what is left of it says once it is deleted
/// (`edge_engine::Model::remove_filament`, [`renamed`]). `after` is what
/// each process setting says then.
fn uses(
    model: &Model,
    process: &dyn Fn(&str) -> usize,
    after: &dyn Fn(&str) -> usize,
    gone: usize,
    goes: &dyn Fn(usize) -> bool,
) -> Vec<Value> {
    const EVERYWHERE: [&str; 3] = [
        "wall_filament",
        "sparse_infill_filament",
        "solid_infill_filament",
    ];
    let named = |name: &str| match name.trim() {
        "" => tr("Object"),
        name => name.to_owned(),
    };
    let mm = |z: f64| (z * 1000.0).round() / 1000.0;
    let set = |pairs: &[(String, String)]| -> Vec<String> {
        (FILAMENT_NUMBERS.iter())
            .filter(|key| {
                (pairs.iter()).any(|(name, value)| {
                    name == *key && goes(model.filament_named(key, number(value)))
                })
            })
            .map(|key| tr(feature(key)))
            .collect()
    };
    let of = |filament: usize| (filament + usize::from(filament >= gone), filament);
    // What is set to no filament, or to one there is none of, prints in
    // those the process names.
    let own = |filament: Option<usize>| model.filament_it_has(filament);
    let plain = EVERYWHERE.iter().any(|key| goes(process(key).max(1)));
    let [walls, sparse, solid] = EVERYWHERE.map(|key| after(key).max(1));
    let one = (walls == sparse && walls == solid).then_some(of(walls));
    let (mut objects, mut parts, mut modifiers) = (Vec::new(), Vec::new(), Vec::new());
    let (mut ranges, mut painted, mut settings) = (Vec::new(), Vec::new(), Vec::new());
    for object in model.objects() {
        let name = named(object.name());
        let shape = object.shape();
        let printed =
            (shape.parts().iter()).filter(|part| part.kind == edge_engine::PartKind::Normal);
        if own(object.filament()).is_some_and(goes)
            || (own(object.filament()).is_none()
                && plain
                && (printed.clone()).any(|part| own(part.own_filament).is_none()))
        {
            objects.push(name.clone());
        }
        let sets = set(&object.settings());
        if !sets.is_empty() {
            settings.push(format!("{name}: {}", sets.join(", ")));
        }
        for part in shape.parts() {
            let full = match part.name.as_deref().map(str::trim) {
                None | Some("") => name.clone(),
                Some(own) if own == name => name.clone(),
                Some(own) => format!("{name}, {own}"),
            };
            if part.own_filament.is_some_and(goes) {
                match part.kind {
                    edge_engine::PartKind::Normal => parts.push(full.clone()),
                    edge_engine::PartKind::Modifier => modifiers.push(full.clone()),
                    _ => {}
                }
            }
            let sets = set(&part.settings());
            if !sets.is_empty() {
                settings.push(format!("{full}: {}", sets.join(", ")));
            }
        }
        if printed
            .filter_map(|part| part.paint.as_ref())
            .any(|paint| paint.iter().any(|facet| goes(usize::from(facet.filament))))
        {
            painted.push(name.clone());
        }
        for range in object.layer_ranges() {
            let full = format!("{name}, {}-{} mm", mm(range.min_z), mm(range.max_z));
            if (range.settings.iter()).any(|(key, value)| {
                key == "extruder" && goes(model.filament_named(key, number(value)))
            }) {
                ranges.push(full.clone());
            }
            let sets = set(&range.settings);
            if !sets.is_empty() {
                settings.push(format!("{full}: {}", sets.join(", ")));
            }
        }
    }
    let mut out = Uses::default();
    // The mixed filaments made of it, which go with it, by number and what
    // they are made of.
    let mixed = model.mixed();
    let mixes = (mixed.numbered())
        .filter(|(number, _)| *number != gone && goes(*number))
        .map(|(number, _)| {
            let made: Vec<String> = mixed.made_of(number).iter().map(usize::to_string).collect();
            format!("{number}  ({})", made.join(" + "))
        });
    out.add("mix", mixes.collect(), None);
    out.add("object", objects, one);
    out.add("part", parts, None);
    out.add("modifier", modifiers, None);
    out.add("range", ranges, None);
    out.add("paint", painted, None);
    // The process's: those that go to a filament, and those that go back
    // to "Default". The first filament's walls and fills are the objects'.
    let mut to: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for key in FILAMENT_NUMBERS {
        if goes(process(key)) && !(gone == 1 && EVERYWHERE.contains(&key)) {
            to.entry(after(key)).or_default().push(tr(feature(key)));
        }
    }
    for (filament, names) in to {
        out.add("process", names, (filament > 0).then(|| of(filament)));
    }
    out.add("setting", settings, None);
    let plates: Vec<Option<u32>> = match model.plates() {
        [] => vec![None],
        plates => plates.iter().map(|plate| Some(plate.id())).collect(),
    };
    let mut changes = Vec::new();
    for plate in &plates {
        for item in (model.custom_gcode(*plate).into_iter()).flat_map(|info| &info.items) {
            if item.kind == edge_engine::CustomKind::ToolChange
                && usize::try_from(item.extruder)
                    .is_ok_and(|to| model.filament_named("extruder", to) == gone)
            {
                let at = format!("{} mm", mm(item.print_z));
                changes.push(match plate {
                    Some(plate) if plates.len() > 1 => {
                        format!("{} {plate}, {at}", tr("Plate"))
                    }
                    _ => at,
                });
            }
        }
    }
    out.add("change", changes, None);
    out.list
}

impl Session {
    pub(super) fn filaments_json(&self, name: &str, args: &Value) -> Result<Value, String> {
        match name {
            "filament_edit" => self.filament_edit(args),
            "file_colours" => self.file_colours(args),
            "file_picture" => self.file_picture(args),
            "file_picture_seen" => self.file_picture_seen(args),
            "filament_uses" => self.filament_uses(args),
            "flush_volumes" => self.flush_volumes(args),
            "flush_calc" => self.flush_calc(args),
            "mix_preview" => self.mix_preview(args),
            "filament_match" => self.filament_match(args),
            "filament_sync" => self.filament_sync(args),
            "ams_sync" => self.ams_sync(args),
            "multiace_sync" => self.multiace_sync(args),
            other => Err(format!("there is no call named {other}")),
        }
    }

    /// Where a filament is used (`filament`, from 1; without it the last),
    /// for what is asked before it is deleted: `{ filament, uses }`, each
    /// use a kind, the names, and what they print in after the deletion.
    /// Not used anywhere: no uses, and nothing is asked. The reference
    /// asks only where a mixed filament is made of it (Plater.cpp
    /// `Sidebar::delete_filament`).
    fn filament_uses(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let Some(file) = stage.file.as_deref() else {
            return Ok(json!({ "filament": null, "uses": [] }));
        };
        let count = file.model.filament_count();
        let gone = match args.get("filament") {
            None | Some(Value::Null) => count,
            Some(_) => whole(args, "filament")? as usize,
        };
        let mixed = file.model.mixed();
        if gone == 0 || gone > count && mixed.row(gone).is_none() {
            return Err(format!("there is no filament {gone}"));
        }
        let settled = self.sliced_with(&choices, Some(file));
        let process = |key: &str| {
            // What can be told where a preset is missing: set by hand, or
            // the project's own.
            let value = (settled.as_ref().and_then(|settled| settled.text(key)))
                .or_else(|| choices.over.get(key).map(String::as_str))
                .or_else(|| file.settings.as_ref()?.text(key));
            file.model.filament_named(key, value.map_or(0, number))
        };
        let table = match mixed.row(gone) {
            Some(row) => {
                let left = mixed.rows().iter().filter(|other| other.id != row.id);
                (file.model).renumbered_by_mixing(&left.cloned().collect::<Vec<_>>())
            }
            None => file.model.renumbered_by_removing(gone, None),
        };
        let goes = |old: usize| old > 0 && table.get(old - 1) == Some(&0);
        let less = |old: usize| match old.checked_sub(1) {
            Some(at) => table.get(at).copied().unwrap_or(0),
            None => 0,
        };
        let preset = self.process_preset(&choices, Some(file));
        let changed = renamed(&choices.over, preset.as_ref(), &less);
        let after = |key: &str| match changed.get(key) {
            Some(Some(value)) => number(value),
            // Not set any more: the preset's own, else what says nothing.
            Some(None) => (preset.as_ref())
                .and_then(|preset| preset.text(key))
                .map(number)
                .filter(|own| *own > 0)
                .unwrap_or_else(|| without(key)),
            None => match process(key) {
                0 => 0,
                own => match less(own) {
                    0 => without(key),
                    new => new,
                },
            },
        };
        Ok(json!({ "filament": gone, "uses": uses(&file.model, &process, &after, gone, &goes) }))
    }

    /// The colour a mix would have, for "Add Mix" and "Edit Mix": `{ colour,
    /// ends, error }`, the ends those of a gradient, the error why it cannot
    /// be made.
    fn mix_preview(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let Some(file) = stage.file.as_deref() else {
            return Err("there is nothing to mix".into());
        };
        let settled = self.sliced_with(&choices, Some(file));
        Ok(mixed::preview(&file.model, args, settled.as_ref()))
    }

    /// What has to be set over the process for the bias of mixes to be used, or
    /// not: None where that is so already, and in it None where the process's
    /// own value says it.
    fn bias_switched(
        &self,
        choices: &Choices,
        file: Option<&File>,
        asked: bool,
    ) -> Option<Option<String>> {
        let used = |choices: &Choices| {
            let settled = self.sliced_with(choices, file);
            (settled
                .as_ref()
                .and_then(|settled| settled.text(mixed::BIAS)))
            .is_some_and(|text| text.trim() == "1")
        };
        if used(choices) == asked {
            return None;
        }
        let mut without = choices.clone();
        without.over.remove(mixed::BIAS);
        let said = if asked { "1" } else { "0" };
        Some((used(&without) != asked).then(|| said.to_owned()))
    }

    /// The process preset the project is sliced with, where one is chosen.
    fn process_preset(&self, choices: &Choices, file: Option<&File>) -> Option<Settings> {
        if !choices.from_presets {
            return None;
        }
        let basis = self.basis(choices, file).ok()?;
        basis.chosen.process.map(|(_, preset)| preset)
    }

    /// The settings a slice would read now; none while they cannot be put
    /// together (a preset is missing).
    pub(super) fn sliced_with(&self, choices: &Choices, file: Option<&File>) -> Option<Settings> {
        let basis = self.basis(choices, file).ok()?;
        let overrides = settings::overrides(choices, &basis);
        edge_engine::settled(&basis.chosen, &overrides, basis.project.as_deref()).ok()
    }

    /// What working out flushing volumes needs of each filament, from the
    /// settings a slice would read now; a filament past their end reads
    /// the last, as one added does.
    pub(super) fn flush_basis(
        &self,
        choices: &Choices,
        file: Option<&File>,
        count: usize,
    ) -> FlushBasis {
        let Some(settled) = self.sliced_with(choices, file) else {
            return FlushBasis {
                minimums: vec![0; count],
                support: vec![false; count],
            };
        };
        let minimums = edge_engine::flush::min_flush_volumes(&settled);
        let support: Vec<bool> = settled
            .texts("filament_is_support")
            .map(|items| items.iter().map(|item| item.trim() == "1").collect())
            .unwrap_or_default();
        fn stretch<T: Copy>(list: Vec<T>, count: usize, otherwise: T) -> Vec<T> {
            let last = list.last().copied().unwrap_or(otherwise);
            (0..count)
                .map(|at| list.get(at).copied().unwrap_or(last))
                .collect()
        }
        FlushBasis {
            minimums: stretch(minimums, count, 0),
            support: stretch(support, count, false),
        }
    }

    /// Whether a preference that is on or off is on.
    fn preferred(&self, key: &str) -> bool {
        super::prefs::on(&lock(&self.state).store.data.prefs, key)
    }

    /// The project's list made as long as the `nozzles` of the printer it
    /// has just come to, each with its filament (Tab.cpp
    /// `on_value_change("extruders_count")`); it is never made shorter.
    /// `first`: the printer a project starts with, which is no step of its
    /// history and no change to it.
    ///
    /// **Differs** from the reference, which leaves what is flushed to and
    /// from the new ones at 280 mm³ whatever their colours: they are worked
    /// out here as for "Add one filament".
    pub(super) fn filament_for_each_nozzle(
        &self,
        id: u32,
        nozzles: usize,
        first: bool,
    ) -> Result<(), String> {
        let (choices, file, next) = {
            let state = lock(&self.state);
            let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
            let project = &state.projects[at];
            (
                project.choices.clone(),
                project.file.clone(),
                state.next_colour,
            )
        };
        let model = file
            .as_ref()
            .map_or_else(Model::new, |file| file.model.clone());
        let count = model.filament_count();
        if count >= nozzles {
            return Ok(());
        }
        if !first {
            return self
                .filament_edit(&json!({ "project": id, "op": "add", "upto": nozzles }))
                .map(|_| ());
        }
        let basis = self.flush_basis(&choices, file.as_deref(), nozzles);
        let mut colours = model.filament_colours();
        colours.extend(
            (next..next + nozzles - count).map(|at| NEXT_COLOURS[at % NEXT_COLOURS.len()].into()),
        );
        let (matrix, vector) = model.flush_volumes();
        let (mut matrix, vector) = edge_engine::flush::resized(&matrix, &vector, nozzles);
        for at in count..nozzles {
            edge_engine::flush::auto_calc(
                &mut matrix,
                &colours,
                &basis.minimums,
                &basis.support,
                at,
            );
        }
        let lists = super::printers::Lists {
            multi: colours.clone(),
            modes: vec!["0".into(); nozzles],
            colours,
            matrix,
            vector,
        };
        let mut state = lock(&self.state);
        let at = (state.index_of(id)).ok_or_else(|| format!("there is no project {id}"))?;
        state.next_colour += nozzles - count;
        let project = &mut state.projects[at];
        let settled = project.choices == project.baseline;
        project.choices.filaments = spread(&project.choices.filaments, nozzles);
        if settled {
            project.baseline = project.choices.clone();
        }
        super::printers::give(&mut state, at, lists);
        super::printers::remember(
            &mut state,
            at,
            &json!({ "filaments": true, "colours": true }),
        );
        Ok(())
    }

    /// After other presets were chosen for the filaments of a project that
    /// was on `before`: what is flushed to and from each one changed,
    /// worked out again (Plater.cpp `on_select_preset`): with the
    /// preference for it, else only for one that is a support filament now
    /// and was none, or the other way round. Not for another printer.
    pub(super) fn flush_after_filaments(&self, id: u32, before: &Choices) {
        let (choices, file) = {
            let state = lock(&self.state);
            let Some(at) = state.index_of(id) else { return };
            let project = &state.projects[at];
            (project.choices.clone(), project.file.clone())
        };
        let (Some(file), true) = (file, choices.machine == before.machine) else {
            return;
        };
        let mut model = file.model.clone();
        let count = model.filament_count();
        // Volumes a slice works out from the colours are new with each.
        if count < 2 || choices.filaments == before.filaments || model.flushing_from_colours() {
            return;
        }
        let now = self.flush_basis(&choices, Some(&file), count);
        let was = self.flush_basis(before, Some(&file), count);
        let every = self.preferred("auto_calculate_when_filament_change");
        let (held, chosen) = (
            spread(&before.filaments, count),
            spread(&choices.filaments, count),
        );
        let anew: Vec<usize> = (0..count)
            .filter(|at| held.get(*at) != chosen.get(*at))
            .filter(|at| every || now.support[*at] != was.support[*at])
            .map(|at| at + 1)
            .collect();
        if anew.is_empty() || !model.flush_anew(&anew, &now) {
            return;
        }
        let mut state = lock(&self.state);
        let Some(at) = state.index_of(id) else { return };
        let project = &mut state.projects[at];
        if !(project.file.as_ref()).is_some_and(|held| Arc::ptr_eq(held, &file)) {
            return;
        }
        project.file = Some(Arc::new(File {
            path: file.path.clone(),
            ..File::of(model)
        }));
        project.forget();
        super::printers::remember(&mut state, at, &json!({ "colours": true }));
    }

    /// The flushing volumes (n × n) and multiplier a slice works out from
    /// the colours for a project that names its filaments' colours but
    /// holds no volumes (`edge_engine::prepare`, as the reference's command
    /// line does): the settled settings' own, so that the dialog shows and
    /// an edit starts from what is sliced. None for any other project.
    ///
    /// **Differs** from the reference's window, which gives such a project
    /// the default 280 mm³ from each to each when it
    /// opens it (PresetBundle.cpp `load_config_file_config`, `project_config`
    /// from the defaults) and works volumes out only when a colour changes,
    /// a filament is added or "Re-calculate" is pressed: it shows, slices
    /// and saves those. The app slices what the command line
    /// slices (PR 110) and shows and saves the same.
    fn worked_out_flushing(
        &self,
        choices: &Choices,
        file: Option<&File>,
        model: &Model,
    ) -> Option<(Vec<f64>, f64)> {
        if !model.flushing_from_colours() {
            return None;
        }
        let settled = self.sliced_with(choices, file)?;
        let matrix: Vec<f64> = settled
            .floats("flush_volumes_matrix")
            .ok()
            .flatten()?
            .into_iter()
            .map(|volume| volume.unwrap_or(0.0))
            .collect();
        let multiplier = multiplier_of(&settled)?;
        // A filament past the colours named (one an object prints in) as
        // the list is laid out for it.
        let (_, vector) = model.flush_volumes();
        let (matrix, _) = edge_engine::flush::resized(&matrix, &vector, model.filament_count());
        Some((matrix, multiplier))
    }

    /// What the "Flushing volumes" dialog shows (Plater.cpp, the button in
    /// the head of the filaments; WipeTowerDialog.cpp `WipingDialog`): the
    /// filaments' colours, the volumes from each to each before the
    /// multiplier (n × n, from i to j at `i * n + j`), the multiplier a
    /// slice would use now, the least each filament flushes, and the
    /// bounds the dialog keeps to.
    fn flush_volumes(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let (model, choices) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            let model = project
                .file
                .as_ref()
                .map_or_else(Model::new, |file| file.model.clone());
            (model, project.choices.clone())
        };
        let count = model.filament_count();
        let basis = self.flush_basis(&choices, stage.file.as_deref(), count);
        let worked_out = self.worked_out_flushing(&choices, stage.file.as_deref(), &model);
        let (matrix, held) = match worked_out {
            Some((matrix, multiplier)) => (matrix, Some(multiplier)),
            None => (model.flush_volumes().0, model.flush_multiplier()),
        };
        let multiplier = self
            .sliced_with(&choices, stage.file.as_deref())
            .and_then(|settled| multiplier_of(&settled))
            .or(held);
        Ok(json!({
            "count": count,
            // Whether they change by themselves, which the dialog says.
            "automatic": self.preferred("auto_calculate")
                || self.preferred("auto_calculate_when_filament_change"),
            "colours": model.filament_colours(),
            "matrix": matrix,
            "multiplier": multiplier.unwrap_or(1.0),
            "minimums": basis.minimums,
            "max_volume": edge_engine::flush::MAX_FLUSH,
            "typical_max": edge_engine::flush::TYPICAL_MAX_FLUSH,
            "max_multiplier": edge_engine::flush::MAX_MULTIPLIER,
        }))
    }

    /// "Re-calculate": every pair's volume worked out again from the
    /// colours (`colours`, the filaments' as shown), before the
    /// multiplier. Nothing is changed until the dialog's OK.
    fn flush_calc(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let choices = {
            let state = lock(&self.state);
            state.projects[state.target(args)?].choices.clone()
        };
        let colours: Vec<String> = args
            .get("colours")
            .and_then(Value::as_array)
            .ok_or("colours: a list is needed")?
            .iter()
            .map(|colour| colour.as_str().unwrap_or_default().to_owned())
            .collect();
        let basis = self.flush_basis(&choices, stage.file.as_deref(), colours.len());
        Ok(json!({
            "matrix": edge_engine::flush::calculated(&colours, &basis.minimums, &basis.support),
        }))
    }

    /// One edit of the filament list: `op` and what it takes.
    ///
    /// - `add` (`colour?`): "Add one filament": after the last, its preset
    ///   and settings the last one's, in the next colour of the
    ///   reference's palette.
    /// - `remove_last`: "Remove last filament".
    /// - `delete` (`filament`): the row menu's "Delete".
    /// - `merge` (`filament`, `into`): "Merge with": the filament goes and
    ///   what printed in it prints in `into`.
    /// - `colour` (`filament`, `colour` "#RRGGBB").
    /// - `apply_all` (`preset`): "Apply All", that preset for every one.
    /// - `file_colours` (`object`, `count`, `filaments`): an object
    ///   printed in the colours of its file, in filaments of the project's
    ///   and new ones ([`file_colours`]).
    /// - `sync` (`filaments`, `override`): what the printer's toolheads hold
    ///   ([`filament_sync`]); with `ams` (`{ dev_id, slots }`), what a Bambu
    ///   Lab printer's slots hold ([`super::ams_sync`]); with `multiace`
    ///   (`[{ tool, preset, colour }]`) in place of `filaments`, the spools of
    ///   a U1's multiACE ([`super::multiace_sync`]).
    /// - `flush` (`matrix`, `multiplier`): the "Flushing volumes" dialog's
    ///   OK: the volumes before the multiplier, n × n, and the multiplier.
    ///
    /// Answers `{ project, scene, done }`, as `scene_edit` does.
    fn filament_edit(&self, args: &Value) -> Result<Value, String> {
        let stage = self.stage_of(args)?;
        let bed = stage.bed();
        let op = needed(args, "op")?;
        let filament = || -> Result<usize, String> { Ok(whole(args, "filament")? as usize) };
        let (mut model, count, mut wanted, choices, aside, next) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            if project.id != stage.id {
                return Err("the project changed meanwhile; nothing was done".into());
            }
            let model = project
                .file
                .as_ref()
                .map_or_else(Model::new, |file| file.model.clone());
            let count = model.filament_count();
            (
                model,
                count,
                FilamentChoices::of(project),
                project.choices.clone(),
                (project.replaced.as_ref())
                    .filter(|_| project.choices.from_presets)
                    .map(super::nozzles::Replaced::aside),
                state.next_colour,
            )
        };
        // Worked out with the session free: it may read presets.
        let worked_out = match op {
            "apply_all" => None,
            _ => self.worked_out_flushing(&choices, stage.file.as_deref(), &model),
        };
        // How many there are once "add" is done: one more, or `upto`.
        let asked = (op == "file_colours")
            .then(|| file_colours::Asked::of(args, count))
            .transpose()?;
        let new = (asked.as_ref()).map_or_else(Vec::new, file_colours::Asked::new_ones);
        let upto = match args.get("upto") {
            _ if asked.is_some() => count + new.len(),
            Some(_) => (whole(args, "upto")? as usize).max(count + 1),
            None => count + 1,
        };
        let basis = match op {
            "add" | "file_colours" => Some(self.flush_basis(&choices, stage.file.as_deref(), upto)),
            "colour" if self.preferred("auto_calculate") => {
                Some(self.flush_basis(&choices, stage.file.as_deref(), count))
            }
            _ => None,
        };
        // The presets each filament has, one entry for each, when they are
        // chosen here.
        let named = !wanted.presets.is_empty();
        wanted.presets = spread(&wanted.presets, count);
        // A project whose volumes a slice works out from the colours is
        // given them first, so the edit starts from what was sliced (and a
        // colour changed recalculates its own row and column, the others
        // kept).
        if let Some((matrix, multiplier)) = &worked_out
            && op != "flush"
        {
            model
                .set_flush_volumes(bed.as_ref(), matrix, *multiplier)
                .map_err(|e| e.to_string())?;
        }
        // What each filament's number is after this, where that changes: what
        // the process names goes with it.
        let mut moved: Option<Vec<usize>> = None;
        let mut used_colours = 0;
        // What the dialog sets the multiplier to is kept with the printer.
        let mut bias_on = None;
        let mut set_multiplier = None;
        let done = match op {
            "add" | "file_colours" => {
                // Only the mixed filaments have another number for it.
                let more = upto - count;
                let numbers = model.renumbered_by_adding().len();
                moved = (numbers > count).then(|| {
                    (1..=numbers)
                        .map(|old| if old > count { old + more } else { old })
                        .collect()
                });
                for at in 0..more {
                    let asked = new.get(at).map(String::as_str);
                    let colour = match asked.or(args.get("colour").and_then(Value::as_str)) {
                        Some(colour) => colour.to_owned(),
                        None => {
                            used_colours += 1;
                            NEXT_COLOURS[(next + used_colours - 1) % NEXT_COLOURS.len()].to_owned()
                        }
                    };
                    model
                        .add_filament(bed.as_ref(), &colour, basis.as_ref().expect("worked out"))
                        .map_err(|e| e.to_string())?;
                }
                if let Some(last) = wanted.presets.last().cloned() {
                    wanted.presets.resize(upto, last);
                }
                if let Some(last) = wanted.over.get(count - 1).cloned() {
                    wanted.over.resize_with(count, BTreeMap::new);
                    wanted.over.resize(upto, last);
                }
                match &asked {
                    None => "Add one filament",
                    Some(asked) => {
                        let looks = self.looks_seen((stage.id, asked.object), &model);
                        model
                            .print_in_colours(
                                bed.as_ref(),
                                asked.object,
                                &looks,
                                asked.count,
                                &asked.numbers(count),
                            )
                            .map_err(|e| e.to_string())?;
                        self.forget_seen();
                        "Obj file Import color"
                    }
                }
            }
            "remove_last" | "delete" | "merge" => {
                let gone = if op == "remove_last" {
                    count
                } else {
                    filament()?
                };
                let into = match op {
                    "merge" => Some(whole(args, "into")? as usize),
                    _ => None,
                };
                let table = model.renumbered_by_removing(gone, into);
                model
                    .remove_filament(bed.as_ref(), gone, into)
                    .map_err(|e| e.to_string())?;
                if gone <= wanted.presets.len() {
                    wanted.presets.remove(gone - 1);
                }
                if gone <= wanted.over.len() {
                    wanted.over.remove(gone - 1);
                }
                moved = Some(table);
                match op {
                    "remove_last" => "Remove last filament",
                    "delete" => "Delete this filament",
                    _ => "Merge with",
                }
            }
            "colour" => {
                let colour = needed(args, "colour")?;
                model
                    .set_filament_colour(bed.as_ref(), filament()?, colour, basis.as_ref())
                    .map_err(|e| e.to_string())?;
                "Change Filament Color"
            }
            // "Print on nozzle", "Print on": 0 for its own, or automatic.
            "nozzle" => {
                let basis = self.basis(&choices, stage.file.as_deref())?;
                let choice =
                    super::nozzles::choice(&choices, &basis).ok_or("the printer has one nozzle")?;
                let nozzle = whole(args, "nozzle")? as usize;
                // One extruder: only the place in its rack is to choose.
                if choice != edge_engine::NozzleChoice::Tools(1) {
                    model
                        .set_filament_nozzle(bed.as_ref(), filament()?, nozzle, choice)
                        .map_err(|e| e.to_string())?;
                }
                // Of a nozzle with a rack: a size in it, a kind, or a slot.
                let size = args.get("size").and_then(Value::as_f64).unwrap_or(0.0);
                let slot = args.get("slot").and_then(Value::as_u64).unwrap_or(0);
                let kind = args.get("kind").and_then(Value::as_str);
                super::nozzles::in_rack(&choices, &basis, nozzle, size, slot as usize, kind)?;
                model
                    .set_filament_rack_pin(filament()?, size, slot as usize, kind)
                    .map_err(|e| e.to_string())?;
                match choice {
                    edge_engine::NozzleChoice::Tools(_) => "Print on nozzle",
                    edge_engine::NozzleChoice::Sides => "Print on",
                }
            }
            "flush" => {
                let matrix: Vec<f64> = args
                    .get("matrix")
                    .and_then(Value::as_array)
                    .ok_or("matrix: a list is needed")?
                    .iter()
                    .map(|volume| volume.as_f64().ok_or("matrix: a list of numbers is needed"))
                    .collect::<Result<_, _>>()?;
                let multiplier = args
                    .get("multiplier")
                    .and_then(Value::as_f64)
                    .ok_or("multiplier: a number is needed")?;
                let settled = self.sliced_with(&choices, stage.file.as_deref());
                let held = settled.as_ref().and_then(multiplier_of);
                let now = match &worked_out {
                    Some((matrix, _)) => matrix.clone(),
                    None => model.flush_volumes().0,
                };
                if now == matrix && held.or(model.flush_multiplier()) == Some(multiplier) {
                    return self.edited(stage.id, json!({ "done": null }));
                }
                // Sliced with presets, the multiplier is the printer's: the
                // project's own stays for its own settings.
                let own = model.flush_multiplier().filter(|_| choices.from_presets);
                for multiplier in [Some(multiplier), own].into_iter().flatten() {
                    model
                        .set_flush_volumes(bed.as_ref(), &matrix, multiplier)
                        .map_err(|e| e.to_string())?;
                }
                let now = if choices.from_presets {
                    Multiplier::Kept(multiplier)
                } else {
                    Multiplier::Own
                };
                set_multiplier = Some((now, flushing::kept(multiplier, settled.as_ref())));
                "Flushing volumes"
            }
            "match" => {
                let with = matching::With::asked(args)?;
                let file = stage.file.as_deref();
                let presets = self.presets_with(&choices, file, &with);
                let basis = |count| self.flush_basis(&choices, file, count);
                let table = matching::apply(
                    &mut model,
                    &mut wanted,
                    &with,
                    &presets,
                    bed.as_ref(),
                    &basis,
                )?;
                moved = Some(table);
                "Color Mixing Match"
            }
            "sync" => {
                if !choices.from_presets {
                    return Err(filament_sync::OWN_SETTINGS.into());
                }
                let file = stage.file.as_deref();
                let from_multiace = args["multiace"].is_array();
                let asked = match from_multiace {
                    true => multiace_sync::asked(args, count, file)?,
                    false => filament_sync::Asked::of(args, count)?,
                };
                let basis = self.flush_basis(&asked.chosen(&choices), file, asked.count());
                let volumes = self.preferred("auto_calculate");
                let new_colour = || {
                    used_colours += 1;
                    NEXT_COLOURS[(next + used_colours - 1) % NEXT_COLOURS.len()].to_owned()
                };
                let table = asked.apply(
                    &mut model,
                    &mut wanted,
                    bed.as_ref(),
                    &basis,
                    volumes,
                    new_colour,
                )?;
                moved = Some(table);
                match args["ams"].is_object() {
                    _ if from_multiace => multiace_sync::TITLE,
                    true => ams_sync::TITLE,
                    false => "Sync Filament Information",
                }
            }
            "mix_add" | "mix_change" | "mix_delete" => {
                let settled = self.sliced_with(&choices, stage.file.as_deref());
                let (rows, done) = mixed::edited(&model, op, args, settled.as_ref())?;
                if let Some(asked) = args.get("bias_on").and_then(Value::as_bool)
                    && op != "mix_delete"
                {
                    bias_on = self.bias_switched(&choices, stage.file.as_deref(), asked);
                }
                moved = Some(model.renumbered_by_mixing(&rows));
                model
                    .set_mixed(bed.as_ref(), rows)
                    .map_err(|e| e.to_string())?;
                done
            }
            "apply_all" => {
                let preset = needed(args, "preset")?;
                if !named {
                    return Err(
                        "the project is sliced with its own settings: choose presets for it first"
                            .into(),
                    );
                }
                if wanted.presets.iter().all(|held| held == preset) {
                    return self.edited(stage.id, json!({ "done": null }));
                }
                wanted.presets = vec![preset.to_owned(); count];
                "Apply All"
            }
            other => return Err(format!("there is no filament edit named {other}")),
        };
        if let Some(table) = &moved {
            // One there was none of is still named by its number where a
            // filament was added.
            let map = |old: usize| match old.checked_sub(1).and_then(|at| table.get(at)) {
                Some(new) => *new,
                None if matches!(op, "add" | "file_colours" | "sync") => old,
                None => 0,
            };
            let process = self.process_preset(&choices, stage.file.as_deref());
            wanted.named = vec![Named {
                process: choices.process.clone(),
                values: renamed(&choices.over, process.as_ref(), &map),
            }];
            // And what comes back with the process that stands aside.
            if let Some((from, over)) = &aside {
                let own = Choices {
                    process: Some(from.clone()),
                    over: over.clone(),
                    ..choices.clone()
                };
                let preset = self.process_preset(&own, stage.file.as_deref());
                wanted.named.push(Named {
                    process: own.process,
                    values: renamed(over, preset.as_ref(), &map),
                });
            }
        }
        // Whether the bias of mixes is used is the process's to say.
        if let (Some(value), Some(own)) = (bias_on, wanted.named.first_mut()) {
            own.values.insert(mixed::BIAS.to_owned(), value);
        }
        wanted.over = tidied(wanted.over);
        if !named {
            wanted.presets.clear();
        }
        // A changed model is a new state of it; Apply All leaves the
        // model as it is.
        let model_changed = op != "apply_all";
        {
            let mut state = lock(&self.state);
            let at = state
                .index_of(stage.id)
                .ok_or_else(|| format!("there is no project {}", stage.id))?;
            state.next_colour += used_colours;
            let project = &mut state.projects[at];
            let machine = machine_of(project);
            if let Some((now, _)) = &set_multiplier {
                wanted.flushing = Some((machine.clone(), *now));
            }
            let still = match (&project.file, &stage.file) {
                (Some(now), Some(then)) => Arc::ptr_eq(now, then),
                (None, None) => true,
                _ => false,
            };
            if !still {
                return Err("the project changed meanwhile; nothing was done".into());
            }
            let before_choices = wanted.clone().swap_into(project);
            let before = if model_changed {
                let next = Arc::new(File::of(model));
                project.file.replace(next)
            } else {
                project.file.clone()
            };
            super::edit::push_step(project, done, before, Some(before_choices));
            // What every plate is sliced with has changed: the filaments
            // listed with each print, and their colours.
            project.forget();
            // The presets are what was last used with the printer
            // (PresetBundle.cpp `export_selections`, after each of these).
            // With the filaments' colours and flushing volumes, whatever
            // the project is sliced with.
            let presets = if named {
                json!({ "filaments": project.choices.filaments, "colours": true })
            } else {
                json!({ "colours": true })
            };
            super::printers::remember(&mut state, at, &presets);
            if let (Some((_, multiplier)), Some(machine)) = (set_multiplier, machine) {
                super::printers::keep(&mut state, |data| {
                    data.printers.entry(machine).or_default().flush_multiplier = multiplier;
                });
            }
        }
        if op == "sync" && args["ams"].is_object() {
            self.ams_taken(&args["ams"]);
        }
        self.edited(stage.id, json!({ "done": done }))
    }
}

#[cfg(test)]
mod tests;
