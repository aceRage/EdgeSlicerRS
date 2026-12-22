//! What a project flushes between its filaments, beside the dialog that
//! sets it (`filaments`):
//!
//! - The multiplier goes with the printer (PresetBundle.cpp
//!   `resolve_flush_multiplier`, Tab.cpp l.10636): the one last set in the
//!   "Flushing volumes" dialog on that printer, else the printer preset's
//!   `printer_flush_multiplier`, else 1. A project file keeps the one it
//!   was saved with until another printer is chosen.
//! - A project's volumes are read as the dialog edits them, one table for
//!   all nozzles (PrintConfig.cpp `normalize_loaded_flush_matrix`): Bambu
//!   Studio's table for each nozzle is made one with the larger volume of
//!   each pair, and a table damaged by an earlier version (volumes from a
//!   filament to itself) is worked out again from the colours.

use edge_config::{Settings, Value as Setting};
use edge_engine::flush::{self, MAX_MULTIPLIER};
use serde_json::{Value, json};

use super::{Choices, File, Session, State, i18n};

/// A volume from a filament to itself above this (mm³) is one; under it
/// is noise, which Bambu Studio's files carry
/// (`FLUSH_MATRIX_DIAGONAL_EPSILON`).
const NOISE: f64 = 0.5;

/// Where the multiplier of a project sliced with presets comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Multiplier {
    /// The project holds it, as its file did. One that holds none has its
    /// printer preset's.
    #[default]
    Own,
    /// The printer preset's: nothing else was set on that printer.
    Printer,
    /// The one kept with the printer, or just set on it.
    Kept(f64),
}

impl Multiplier {
    /// What a project that comes to a printer takes.
    pub(super) fn of_printer(state: &State, machine: &str) -> Self {
        state
            .store
            .data
            .printers
            .get(machine)
            .and_then(|kept| usable(kept.flush_multiplier.as_deref()?))
            .map_or(Self::Printer, Self::Kept)
    }

    /// What it puts over the settings; none where the project's own is in
    /// force.
    pub(super) fn over(
        self,
        choices: &Choices,
        printer: Option<&Settings>,
        project: Option<&Settings>,
    ) -> Option<Setting> {
        if !choices.from_presets {
            return None;
        }
        let multiplier = match self {
            Self::Own if project.is_some_and(|own| own.get("flush_multiplier").is_some()) => {
                return None;
            }
            Self::Kept(multiplier) => multiplier,
            Self::Own | Self::Printer => printers(printer),
        };
        Some(Setting::One(format!("{multiplier}")))
    }
}

/// The printer preset's own multiplier.
const PRINTERS: &str = "printer_flush_multiplier";

fn printers(settings: Option<&Settings>) -> f64 {
    settings
        .and_then(|settings| usable(settings.texts(PRINTERS)?.first()?))
        .unwrap_or(1.0)
}

/// A multiplier the dialog could have set; any other is passed over.
fn usable(text: &str) -> Option<f64> {
    let number: f64 = text.trim().parse().ok()?;
    (0.0..=MAX_MULTIPLIER).contains(&number).then_some(number)
}

/// How a multiplier set in the dialog is kept with the printer: not at all
/// where it is the printer preset's, so that a later change of the preset
/// still reaches it (`store_printer_flush_multiplier`). `settled` is what
/// the project is sliced with.
pub(super) fn kept(multiplier: f64, settled: Option<&Settings>) -> Option<String> {
    ((multiplier - printers(settled)).abs() >= 1e-6).then(|| format!("{multiplier}"))
}

/// What a table of volumes read from a file is.
#[derive(Debug, PartialEq)]
enum Read {
    /// As it should be.
    Clean,
    /// One for each nozzle: this one stands for them.
    PerNozzle(Vec<f64>),
    /// With volumes from a filament to itself, which nothing writes: they
    /// are not on the pairs they were worked out for.
    Damaged,
}

/// `normalize_loaded_flush_matrix`.
fn read(matrix: &[f64], nozzles: usize, filaments: usize) -> Read {
    let root = |count: usize| {
        let root = count.isqrt();
        (root > 0 && root * root == count).then_some(root)
    };
    // One filament never flushes: its one number means nothing.
    let damaged = |side: usize, tables: &[f64]| {
        side > 1
            && tables
                .chunks(side * side)
                .any(|table| (0..side).any(|at| table[at * side + at].abs() > NOISE))
    };
    // Tables for each nozzle only when the length says so: a square is one
    // table, whatever the nozzles.
    if nozzles > 1
        && root(matrix.len()).is_none()
        && matrix.len().is_multiple_of(nozzles)
        && let Some(side) = root(matrix.len() / nozzles)
    {
        if damaged(side, matrix) {
            return Read::Damaged;
        }
        let one = (0..side * side)
            .map(|at| {
                if at / side == at % side {
                    return 0.0;
                }
                matrix
                    .chunks(side * side)
                    .map(|table| table[at])
                    .fold(0.0, f64::max)
            })
            .collect();
        return Read::PerNozzle(one);
    }
    if matrix.len() == filaments * filaments && damaged(filaments, matrix) {
        return Read::Damaged;
    }
    Read::Clean
}

/// Whether volumes kept with a printer are damaged ones, which no project
/// takes (`normalize_stored_flush_matrix`).
pub(super) fn is_damaged(matrix: &[f64]) -> bool {
    read(matrix, 1, matrix.len().isqrt()) == Read::Damaged
}

impl Session {
    /// A file read, its flushing volumes one table as the dialog edits
    /// them; whether they were damaged and had to be worked out again.
    pub(super) fn with_flushing_read(&self, file: File) -> Result<(File, bool), String> {
        let Some(own) = file.settings.clone() else {
            return Ok((file, false));
        };
        let numbers = |key: &str| -> Vec<f64> {
            own.floats(key)
                .ok()
                .flatten()
                .unwrap_or_default()
                .into_iter()
                .map(|number| number.unwrap_or(0.0))
                .collect()
        };
        let matrix = numbers("flush_volumes_matrix");
        let nozzles = own.texts("nozzle_diameter").map_or(1, <[String]>::len);
        let count = file.model.filament_count();
        let mut damaged = false;
        let matrix = match read(&matrix, nozzles, count) {
            Read::Clean => return Ok((file, false)),
            Read::PerNozzle(one) => flush::resized(&one, &numbers("flush_volumes_vector"), count).0,
            Read::Damaged => {
                damaged = true;
                let basis = self.flush_basis(&Choices::default(), Some(&file), count);
                flush::calculated(
                    &file.model.filament_colours(),
                    &basis.minimums,
                    &basis.support,
                )
            }
        };
        let mut model = file.model.clone();
        let multiplier = model.flush_multiplier().unwrap_or(1.0);
        model
            .set_flush_volumes(None, &matrix, multiplier)
            .map_err(|e| e.to_string())?;
        let path = file.path;
        Ok((
            File {
                path,
                ..File::of(model)
            },
            damaged,
        ))
    }
}

/// What the person is told of volumes worked out again (Plater.cpp
/// `repair_loaded_flush_matrix`).
pub(super) fn notice() -> Value {
    json!({
        "title": i18n::tr("Flushing volumes"),
        "text": i18n::tr("The flushing volumes saved in this project were damaged (a Bambu Studio project read by an earlier version) and have been recalculated from the filament colours. Check them under Flushing volumes and save the project to keep them."),
    })
}

#[cfg(test)]
mod tests;
