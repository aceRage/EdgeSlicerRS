//! The process settings a project takes along to another printer
//! (PresetBundle.cpp `capture_print_settings_carry`,
//! `select_print_carry_target`, `apply_print_settings_carry`; which of them
//! go along is `edge_config::carry`). They are set over the process the
//! project is put on, so each is given back by its own reset and all of them
//! by the one in the title bar.

use std::collections::BTreeMap;

use edge_config::{Settings, Value as Setting, carry};
use serde_json::Value;

use super::super::settings::{
    flows::{is_switch, switches_of},
    kept::set_over,
    overrides,
};
use super::super::{Choices, File, Session, i18n, presets::Offered};
use super::alias;

/// What the last change of printer took along in a project
/// (`m_print_carry_*`).
#[derive(Clone, Debug, Default)]
pub(in crate::api) struct Taken {
    /// The process the values first came from, which the project goes back
    /// to on a printer it fits.
    origin: Option<String>,
    /// The process they were set over. On another since, picked by hand, the
    /// project starts afresh from that one.
    onto: Option<String>,
    /// Those that did not go with the rest there, and what stands in their
    /// place: they are tried again on the next printer while that stands.
    put_off: BTreeMap<String, (Setting, Option<Setting>)>,
    /// The process the project was last on with each printer.
    last: BTreeMap<String, String>,
    /// How many were set, from which process, and whether the nozzles are of
    /// another size.
    said: Option<(usize, String, bool)>,
    /// What was set over the project's own settings when it left them for a
    /// printer of the list: set again when it goes back to them.
    own: Option<BTreeMap<String, String>>,
    /// The filaments a printer has nothing of the name of: for each slot
    /// what it had and what it was put on instead, and the printer.
    replaced: Vec<Option<(String, String)>>,
    replaced_on: String,
}

impl Taken {
    /// The filaments a project has as it goes to another printer: one put
    /// in the place of another by the last change of printer, and not
    /// changed since, is that other again, so that going back to a printer
    /// that has it brings it back.
    pub(super) fn first_of(&self, filaments: &[String]) -> Vec<String> {
        (filaments.iter().enumerate())
            .map(|(slot, now)| match self.replaced.get(slot) {
                Some(Some((first, instead))) if instead == now => first.clone(),
                _ => now.clone(),
            })
            .collect()
    }

    /// Keeps which filaments were put in the place of others.
    pub(super) fn put_instead(&mut self, printer: &str, had: &[String], now: &[String]) {
        let instead = |(slot, now): (usize, &String)| {
            let had = had.get(slot)?;
            (alias(had) != alias(now)).then(|| (had.clone(), now.clone()))
        };
        self.replaced = now.iter().enumerate().map(instead).collect();
        self.replaced_on = printer.to_owned();
    }

    /// A filament taken away: the slots are others now.
    pub(in crate::api) fn forget_filaments(&mut self) {
        self.replaced.clear();
    }

    /// A sentence for each filament another stands in for, while it does.
    /// The reference says so where that is one of the generic library's
    /// (`filament_generic_fallbacks`), and changes the others unsaid.
    fn filaments_said(&self, choices: &Choices) -> Vec<String> {
        if choices.machine.as_deref() != Some(self.replaced_on.as_str()) {
            return Vec::new();
        }
        (self.replaced.iter().zip(&choices.filaments).enumerate())
            .filter_map(|(slot, (replaced, now))| {
                let (had, instead) = replaced.as_ref().filter(|(_, instead)| instead == now)?;
                Some(i18n::fill(
                    "Filament %1% now uses \"%2%\": there is no \"%3%\" for %4%.",
                    &[
                        &(slot + 1).to_string(),
                        instead,
                        &alias(had),
                        &self.replaced_on,
                    ],
                ))
            })
            .collect()
    }

    pub(in crate::api) fn own(&self) -> Option<&BTreeMap<String, String>> {
        self.own.as_ref()
    }

    /// The sentence the reference shows in the status line (Tab.cpp
    /// `Tab::select_preset`), while the project is on the process they were
    /// set over.
    pub(in crate::api) fn json(&self, choices: &Choices) -> Value {
        let mut said = Vec::from_iter(self.process_said(choices));
        said.extend(self.filaments_said(choices));
        match said.is_empty() {
            true => Value::Null,
            false => said.join("\n").into(),
        }
    }

    fn process_said(&self, choices: &Choices) -> Option<String> {
        let on = self.onto.is_some() && self.onto == choices.process;
        let (count, from, other_size) = self.said.as_ref().filter(|_| on)?;
        let mut said = match count {
            1 => i18n::fill(
                &i18n::tr("Kept 1 process setting from \"%1%\" (revertable)."),
                &[from],
            ),
            _ => i18n::fill(
                &i18n::tr("Kept %1% process settings from \"%2%\" (revertable)."),
                &[&count.to_string(), from],
            ),
        };
        if *other_size {
            said.push(' ');
            said += &i18n::tr("Line widths and layer heights follow the new nozzle size.");
        }
        Some(said)
    }
}

/// A project's process as it leaves a printer (`PrintSettingsCarry`).
pub(super) struct Leaving {
    settings: Settings,
    process: String,
    printer: Option<String>,
    taken: Taken,
}

fn sizes(printer: &Settings) -> Vec<f64> {
    let sizes = printer.floats("nozzle_diameter").ok().flatten();
    sizes.unwrap_or_default().into_iter().flatten().collect()
}

impl Leaving {
    /// The process to put the project on: the one the values came from, else
    /// the one it was last on with this printer, where they fit it.
    pub(super) fn process_on(&self, machine: &str, offered: &Offered) -> Option<String> {
        let all = offered.all_processes();
        let wanted = [self.taken.origin.as_ref(), self.taken.last.get(machine)];
        let mut wanted = wanted.into_iter().flatten();
        wanted.find(|name| all.contains(&name.as_str())).cloned()
    }
}

impl Session {
    /// The process of a project that goes to another printer, with all that
    /// is set over it; none where nothing says what it is.
    pub(super) fn leaving(
        &self,
        choices: &Choices,
        file: Option<&File>,
        process: Option<&str>,
        printer: Option<String>,
        taken: &Taken,
    ) -> Option<Leaving> {
        let basis = self.basis(choices, file).ok()?;
        let over = overrides(choices, &basis);
        let settled = edge_engine::settled(&basis.chosen, &over, basis.project.as_deref());
        let mut settings = settled.ok()?;
        let process = process?.to_owned();
        let mut taken = taken.clone();
        if taken.onto.as_ref() == Some(&process) {
            for (key, (wanted, placed)) in &taken.put_off {
                let same = match (settings.get(key), placed) {
                    (Some(now), Some(placed)) => edge_config::user::same(now, placed),
                    (None, None) => true,
                    _ => false,
                };
                if same {
                    settings.insert(key.clone(), wanted.clone());
                }
            }
        } else {
            taken.origin = Some(process.clone());
        }
        if !choices.from_presets {
            taken.own = Some(choices.over.clone());
        }
        Some(Leaving {
            settings,
            process,
            printer,
            taken,
        })
    }

    /// What is set over the process the project is put on, `to` being the
    /// choices with nothing set over it yet.
    pub(super) fn arriving(
        &self,
        leaving: Leaving,
        to: &Choices,
        file: Option<&File>,
    ) -> Result<(BTreeMap<String, String>, Taken), String> {
        // Nozzles edited separately stay so on another printer with several,
        // each value going to the nozzle of its number. The reference takes
        // the flag along without the places, so that on a U1 every nozzle
        // is left with the first one's values. Values by nozzle size stay
        // too, also where the printer has one of the sizes alone.
        let mut to = to.clone();
        let switches = switches_of(&leaving.settings);
        to.over.extend(switches.iter().cloned());
        let mut basis = self.basis(&to, file)?;
        if basis.relaid.is_empty() && !switches.is_empty() {
            to.over.retain(|name, _| !is_switch(name));
            basis = self.basis(&to, file)?;
        }
        let over = overrides(&to, &basis);
        let there = edge_engine::settled(&basis.chosen, &over, basis.project.as_deref())
            .map_err(|failure| failure.to_string())?;
        let model = |settings: &Settings| settings.text("printer_model").map(str::to_owned);
        let (old, new) = (model(&leaving.settings), model(&there));
        let same_size = carry::same_nozzle_size(&sizes(&leaving.settings), &sizes(&there));
        let carried = carry::carry(
            &leaving.settings,
            &there,
            &there,
            same_size,
            old.is_none() || old == new,
        );
        let mut over = set_over(&there, &carried.set);
        let mut keys: Vec<&str> = over
            .keys()
            .map(|name| name.split('#').next().unwrap_or(name))
            .collect();
        keys.dedup();
        let mut taken = leaving.taken;
        if let Some(printer) = leaving.printer {
            taken.last.insert(printer, leaving.process.clone());
        }
        taken.said = (!keys.is_empty()).then_some((keys.len(), leaving.process, !same_size));
        taken.onto.clone_from(&to.process);
        over.extend((to.over.into_iter()).filter(|(name, _)| is_switch(name)));
        taken.put_off = (carried.put_off.into_iter())
            .map(|(key, wanted)| {
                let placed = there.get(&key).cloned();
                (key, (wanted, placed))
            })
            .collect();
        Ok((over, taken))
    }
}

#[cfg(test)]
#[path = "taken/tests.rs"]
mod tests;
