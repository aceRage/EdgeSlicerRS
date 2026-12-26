//! One nozzle's process on the process pages (the reference's tool
//! selector, Tab.cpp `create_tool_selector`; PresetBundle.cpp
//! `begin_nozzle_tool_view`, `store_tool_view_edits`): the pages show the
//! process it prints with, and a setting it can have of its own is changed
//! for it alone (`nozzle_process_edits`, `edge_engine::NozzleEdits`). The
//! settings the nozzles share (layer height, supports, prime tower...) are
//! the plate's there too, and changing one changes the plate's.
//!
//! What a nozzle's changes are changes to is the process chosen for it or
//! picked for its size, else the plate's as it stands.
//!
//! **Differs** from the reference: its Speed page writes a change for the
//! right nozzle of an H2D where the slice does not read it; see
//! `nozzle_process.rs` in edge-engine.

use std::collections::{BTreeMap, BTreeSet};

use edge_config::Settings;
use edge_engine::{NozzleProcess, is_nozzles_own, nozzle_id};
use serde_json::{Value, json};

use super::{
    Basis, Book, Choices, Session, View, checked, described, flows,
    flows::{Layout, Place},
    give, held, lock, needs, overrides, pages, process_edit, shown, shown_text, text, tidy,
    values_in,
};

/// A nozzle's process, and what is changed of it.
pub(super) struct Page {
    pub(super) process: NozzleProcess,
    /// It with the nozzle's changes, one value for each flow.
    pub(super) settled: Settings,
    pub(super) layout: Layout,
}

impl Page {
    /// Nozzle `nozzle`'s, from 0. `plate` are the plate's settings as a
    /// slice has them.
    pub(super) fn of(
        choices: &Choices,
        basis: &Basis,
        plate: &Settings,
        nozzle: usize,
    ) -> Result<Self, String> {
        let mut complete = edge_config::reference_defaults().clone();
        complete.overlay(plate);
        let process = NozzleProcess::of(
            &complete,
            basis.profiles.as_deref(),
            &basis.own_processes,
            nozzle,
        )
        .map_err(|failed| failed.to_string())?;
        let edits = choices.nozzles.edits_in(basis);
        let settled = match edits.get(&nozzle_id(nozzle)) {
            Some(own) => process.with(own),
            None => process.base().clone(),
        };
        let layout = Layout::of(process.base());
        Ok(Self {
            process,
            settled,
            layout,
        })
    }

    /// What is changed for the nozzle, by the names the pages set it under.
    pub(super) fn own(&self) -> BTreeMap<String, String> {
        let base = self.process.base();
        let mut own = BTreeMap::new();
        for (key, value) in self.settled.iter() {
            let Some(option) = pages(Book::Process).options.get(key) else {
                continue;
            };
            if !is_nozzles_own(key) {
                continue;
            }
            let was = base.get(key);
            if self.layout.holds(key) {
                for place in self.layout.places(Some(value)) {
                    let now = flows::shown_place(&self.layout, option, Some(value), place);
                    if let Some(now) = now
                        && Some(&now)
                            != flows::shown_place(&self.layout, option, was, place).as_ref()
                    {
                        own.insert(place.name(key), now);
                    }
                }
            } else {
                let now = shown(option, value);
                if was.is_none_or(|was| shown(option, was) != now) {
                    own.insert(key.to_owned(), now);
                }
            }
        }
        own
    }

    /// The process with `own` changed.
    fn edited(&self, own: &BTreeMap<String, String>) -> Settings {
        let mut edited = self.process.base().clone();
        for (name, value) in own {
            let (key, place) = flows::split(name);
            let Some(option) = pages(Book::Process).options.get(key) else {
                continue;
            };
            let was = edited.get(key).cloned();
            let set = match place {
                Some(place) => {
                    (self.layout).with(was.as_ref(), place, super::stored(option, value))
                }
                None => Some(held(option, value, was.as_ref())),
            };
            if let Some(set) = set {
                edited.insert(key.to_owned(), set);
            }
        }
        edited
    }

    /// What the page is told of whose process it shows: its `name`, none for
    /// the `plate`'s; and the settings on the pages that are the plate's.
    pub(super) fn json(&self, nozzle: usize, shared_out: bool) -> Value {
        json!({
            "nozzle": nozzle + 1,
            "name": self.process.name,
            // Nothing of its own is printed while a slice shares the
            // filaments out over a rack (edge-engine `nozzle_process`).
            "shared_out": shared_out,
            "shared": pages(Book::Process)
                .options
                .keys()
                .filter(|key| !is_nozzles_own(key))
                .collect::<Vec<_>>(),
        })
    }
}

impl Page {
    /// The selector of the flows: the filaments on the nozzle read the
    /// values for the flow it has.
    pub(super) fn flows(
        &self,
        view: View,
        changed: &BTreeSet<Place>,
        readers: Option<(String, Option<Vec<usize>>)>,
    ) -> Value {
        let mut answer = self.layout.json(&self.settled, view, 0, changed);
        let Some((flow, filaments)) = readers else {
            return answer;
        };
        let known = filaments.is_some();
        for of in (answer.get_mut("flows").and_then(Value::as_array_mut))
            .into_iter()
            .flatten()
        {
            if of["flow"] == flow.as_str() {
                of["filaments"] = json!(filaments.as_deref().unwrap_or_default());
            }
        }
        if let Some(answer) = answer.as_object_mut() {
            answer.insert("known".into(), known.into());
        }
        answer
    }
}

impl Session {
    /// `process_set` for one nozzle (`tool`, from 1): sets a setting of its
    /// process, gives it back, all of them (`reset`), or copies one flow's
    /// values to the other. One the whole plate shares is set for the plate.
    pub(super) fn nozzle_process_set(&self, args: &Value, nozzle: usize) -> Result<Value, String> {
        let plate_args = {
            let mut plain = args.clone();
            if let Some(plain) = plain.as_object_mut() {
                plain.remove("tool");
            }
            plain
        };
        let named = text(args, "key").map(|name| flows::split(name).0);
        if let Some(key) = named
            && pages(Book::Process).options.contains_key(key)
            && !is_nozzles_own(key)
        {
            let answer = self.settings_set(&plate_args, Book::Process)?;
            if answer.get("question").is_some() {
                return Ok(answer);
            }
            return self.settings(args, Book::Process);
        }
        let (id, mut choices, file, filaments, declined) = {
            let state = lock(&self.state);
            let project = &state.projects[state.target(args)?];
            (
                project.id,
                project.choices.clone(),
                project.file.clone(),
                project.filament_count(),
                project.kept_gaps.clone(),
            )
        };
        let mut declines = None;
        let mut asked = Self::asked(args, Book::Process, filaments)?;
        let basis = self.basis(&choices, file.as_deref())?;
        let settle = |choices: &Choices| {
            edge_engine::settled(
                &basis.chosen,
                &overrides(choices, &basis),
                basis.project.as_deref(),
            )
            .map_err(|failed| failed.to_string())
        };
        let page = Page::of(&choices, &basis, &settle(&choices)?, nozzle)?;
        let was = choices.clone();
        let mut own = page.own();
        let preset = values_in(asked, Some(page.process.base()));
        let mut label = None;
        if args.get("reset").and_then(Value::as_bool) == Some(true) {
            own.clear();
        } else if let Some(from) = flows::copy_from(args)? {
            for (key, place, value) in flows::copied(&page.layout, &page.settled, asked.view, from)
            {
                if let Some(option) = pages(Book::Process).options.get(key) {
                    give(
                        &mut own,
                        &preset,
                        place.name(key),
                        shown_text(option, &value),
                    );
                }
            }
        } else {
            let name = text(args, "key").ok_or("key was not given")?;
            let (key, place) = flows::split(name);
            if let Some(place) = place {
                asked.view = View::at(place);
            }
            let option = (pages(Book::Process).options.get(key))
                .ok_or_else(|| format!("there is no process setting named {key}"))?;
            label = Some(option.label.clone());
            if let Some(why) = option.fixed {
                return Err(format!("{} cannot be changed here. {why}", option.label));
            }
            let held_in: Vec<String> = if page.layout.holds(key) {
                (page
                    .layout
                    .seen(page.process.base().get(key), asked.view)
                    .iter())
                .map(|place| place.name(key))
                .collect()
            } else {
                vec![key.to_owned()]
            };
            match args.get("value") {
                None => return Err("value was not given".into()),
                Some(Value::Null) => {
                    for name in &held_in {
                        own.remove(name);
                    }
                }
                Some(value) => {
                    let value = checked(option, value)?;
                    let answers = needs::answers(args)?;
                    let mut brought = BTreeMap::new();
                    let seen = page.layout.as_seen(&page.settled, asked.view);
                    if let Some((settled, preset_style)) =
                        process_edit(key, option, &value, seen, &choices, &basis)
                    {
                        let edit = needs::Edit {
                            key,
                            settled,
                            scope: needs::Scope::Global,
                            filaments,
                            preset_style,
                            declined: &declined,
                            adaptive: needs::adaptive(file.as_deref()),
                            prints: Vec::new(),
                        };
                        match needs::settle(edit, &answers) {
                            Ok(outcome) => {
                                brought = outcome.changes;
                                declines = outcome.declined;
                            }
                            Err(question) => {
                                return Ok(json!({ "question": question.json(key) }));
                            }
                        }
                    }
                    for name in held_in {
                        give(&mut own, &preset, name, value.clone());
                    }
                    // What the change needs of the plate's is the plate's.
                    let plate = super::preset_values(asked, &choices, &basis);
                    for (key, value) in brought {
                        if !pages(Book::Process).options.contains_key(&key) {
                            continue;
                        }
                        if is_nozzles_own(&key) {
                            give(&mut own, &preset, key, value);
                        } else {
                            give(&mut choices.over, &plate, key, value);
                        }
                    }
                }
            }
        }
        let changes = page.process.changes(&page.edited(&own));
        let mut edits = choices.nozzles.edits_in(&basis);
        edits.put(&nozzle_id(nozzle), changes);
        choices.nozzles.set_edits(&edits);
        tidy(&mut choices);
        if choices != was {
            let refused = |choices: &Choices| {
                edge_engine::followed_in(
                    &basis.chosen,
                    &overrides(choices, &basis),
                    basis.project.as_deref(),
                    1,
                )
                .refused
            };
            if let Some(why) = refused(&choices)
                && refused(&was).is_none()
            {
                return Err(match label {
                    Some(label) => format!("{label}: {why}"),
                    None => why,
                });
            }
            let mut state = lock(&self.state);
            let at = state
                .index_of(id)
                .ok_or_else(|| format!("there is no project {id}"))?;
            let project = &mut state.projects[at];
            // Only what this call changed is written.
            project.choices.over.clone_from(&choices.over);
            project.choices.nozzles.set_edits(&edits);
            project.kept_gaps.extend(declines);
            project.forget();
        }
        Ok(described(id, asked, &choices, &basis, filaments))
    }
}
