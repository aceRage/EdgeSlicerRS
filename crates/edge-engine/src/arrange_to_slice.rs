//! Opening a model to slice it as the reference's command line does: a
//! model that is not a project of the reference's own kind (an STL or
//! OBJ, or a 3MF another program wrote, or one without printer settings)
//! has no plates the reference trusts, so before slicing it arranges
//! everything on the bed (Snapmaker_Orca.cpp l.2386 and l.2512 set
//! `need_arrange`; l.5394 arranges). A project of its own kind is sliced
//! where it stands, unless arranging is asked for: then the plate that is
//! sliced is arranged and the others are left.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use edge_gcode::PrintSettings;

use crate::{
    Bed, Chosen, Failure, Loaded, Model, Opened, Overrides,
    load::{self, Held},
};

/// Whether to arrange before slicing, as the reference's `--arrange`
/// takes it ("0-disable, 1-enable, others-auto", PrintConfig.cpp).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Arrange {
    /// What the reference does by itself: arrange a model that is not a
    /// project of its own kind, and the plate of a project printed by
    /// object that is sliced for a printer whose head needs other room
    /// than the one it was made for (l.5327).
    #[default]
    Auto,
    /// Never: everything stands where the file has it.
    Off,
    /// Always: a project of its own kind the plate that is sliced alone
    /// (the reference's "only arrange current plate", l.5784), any other
    /// model as [`Self::Auto`] does.
    On,
}

impl Arrange {
    /// From the number the reference's `--arrange` takes.
    pub fn from_option(value: i64) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::On,
            _ => Self::Auto,
        }
    }
}

/// A model opened to be sliced.
pub struct ToSlice {
    /// What to slice.
    pub loaded: Loaded,
    /// The number of the plate taken and how many there are; none for a
    /// model sliced whole.
    pub plate: Option<(u32, usize)>,
    /// What arranging did, when it was done.
    pub arranged: Option<ArrangedToSlice>,
    /// The model as arranged, when it was: what a sliced file of the
    /// plate holds.
    pub model: Option<Model>,
    /// What of the file does not fit together ([`Opened::notes`]).
    pub notes: Vec<String>,
}

/// What arranging a model before slicing it did.
#[derive(Clone, Debug)]
pub struct ArrangedToSlice {
    /// How long arranging took, settling the settings it uses included.
    pub took: Duration,
    /// How many plates the objects are on now.
    pub plates: usize,
    /// Whether only the plate that is sliced was arranged, a project's.
    pub plate_alone: bool,
    /// The objects no plate could hold, put beside the plates: not sliced.
    pub unplaced: Vec<String>,
    /// The objects with no size, left where they were.
    pub zero_size: Vec<String>,
}

/// Opens a model to slice plate `plate` of it (the first when left out),
/// arranging it first as the reference's command line would, with the
/// settings it will be sliced with: the presets `chosen` and `overrides`
/// over its own. A model that is arranged has plates afterwards, as the
/// reference's has, and `plate` picks among them.
pub fn open_to_slice(
    path: &Path,
    plate: Option<u32>,
    arrange: Arrange,
    chosen: &Chosen,
    overrides: &Overrides,
) -> Result<ToSlice, Failure> {
    let opened = crate::open(path, None)?;
    let notes = opened.notes.clone();
    let own_kind = match &opened.held {
        Held::Model(_) => false,
        Held::Project { project, .. } => project.is_reference_project(),
    };
    let arranging = match arrange {
        Arrange::Off => false,
        Arrange::Auto => !own_kind || for_another_head(&opened, plate, chosen, overrides)?,
        Arrange::On => true,
    };
    let started = Instant::now();
    // The settings it will be sliced with, and the bed they give.
    let settled = if arranging {
        let filaments = opened.filaments().into_iter().max().unwrap_or(1);
        let block = crate::followed::block(opened.settings(), filaments);
        let settings = crate::prepare(block, chosen, overrides)?.settings;
        PrintSettings::from_settings(&settings)?
            .bed
            .map(|bed| (settings, Bed::of(bed)))
    } else {
        None
    };
    let Some((settings, bed)) = settled else {
        // Not arranged (or with no bed to arrange on): as the file has it.
        let opened = take_plate(opened, plate)?;
        let taken = opened.plate();
        return Ok(ToSlice {
            loaded: opened.place_for(chosen, overrides)?,
            plate: taken,
            arranged: None,
            model: None,
            notes,
        });
    };
    // A project's plate, when it has any; else everything on new plates.
    let (opened, one) = match own_kind {
        true => {
            let opened = take_plate(opened, plate)?;
            let one = opened.plate().map(|(id, _)| id);
            (opened, one)
        }
        false => (opened, None),
    };
    let mut model = Model::from(opened);
    let arranged = match one {
        Some(id) => model.arrange_plate_as_command_line(&bed, &settings, id)?,
        None => model.arrange_as_command_line(&bed, &settings)?,
    };
    let took = started.elapsed();
    let id = one.or(plate).unwrap_or(1);
    let loaded = model
        .place_for(Some(id), chosen, overrides)
        .map_err(|err| -> Failure {
            match arranged.unplaced.as_slice() {
                [] => err,
                names => format!("{err}; it fits no plate: {}", names.join(", ")).into(),
            }
        })?;
    Ok(ToSlice {
        loaded,
        plate: Some((id, model.plates().len())),
        arranged: Some(ArrangedToSlice {
            took,
            plates: model.plates().len(),
            plate_alone: one.is_some(),
            unplaced: arranged.unplaced,
            zero_size: arranged.zero_size,
        }),
        model: Some(model),
        notes,
    })
}

/// Whether the plate prints by object and the printer it is sliced for
/// keeps other clearances than the project's own
/// ([`crate::model::arrange::clearances_changed`]).
fn for_another_head(
    opened: &Opened,
    plate: Option<u32>,
    chosen: &Chosen,
    overrides: &Overrides,
) -> Result<bool, Failure> {
    let (Some(own), Held::Project { project, .. }) = (opened.settings(), &opened.held) else {
        return Ok(false);
    };
    let Some(at) = load::plate_of(&opened.path, project, plate)? else {
        return Ok(false);
    };
    let filaments = opened.filaments().into_iter().max().unwrap_or(1);
    let block = crate::followed::block(Some(own), filaments);
    let sliced = crate::prepare(block, chosen, overrides)?.settings;
    let of_plate = load::plate_settings(project.plates[at].kept.as_deref());
    let by_object = match of_plate.text("print_sequence") {
        Some(sequence) => sequence == "by object",
        None => crate::sequential::by_object(&sliced),
    };
    Ok(by_object && crate::model::arrange::clearances_changed(own, &sliced))
}

/// The file opened for plate `plate`, as [`crate::open`] takes it.
fn take_plate(opened: Opened, plate: Option<u32>) -> Result<Opened, Failure> {
    match opened.held {
        Held::Project { project, .. } => {
            let index = load::plate_of(&opened.path, &project, plate)?;
            Ok(Opened {
                path: opened.path,
                held: Held::Project {
                    project,
                    plate: index,
                },
                notes: opened.notes,
                raised: opened.raised,
                look: None,
            })
        }
        Held::Model(_) if plate.is_some() => Err("--plate only applies to 3MF files".into()),
        Held::Model(_) => Ok(opened),
    }
}
