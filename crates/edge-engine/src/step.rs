//! Opening STEP files (`Format/STEP.cpp` `load_step`): everything in the
//! file is one object named after it, with a part for each body.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use edge_3mf::{Instance, Object, Part, PartKind, Project};
use edge_mesh::Transform;
pub use edge_step::{Fineness, StepError, StepFile};

use crate::Failure;
use crate::load::{Held, Opened};

/// Whether a file is a STEP file by its name (GUI_App.cpp l.1094).
pub fn is_step(path: &Path) -> bool {
    (path.extension())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"))
}

/// A STEP file cut into triangles as asked. `split` makes each solid of a
/// product a part of its own ("Split compound and compsolid into multiple
/// objects").
pub fn open_step(path: &Path, fine: Fineness, split: bool) -> Result<Opened, Failure> {
    let file = StepFile::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    step_opened(path, &file, fine, split, &AtomicBool::new(false))
}

/// The same from a file that has been read, as after a dialog that showed
/// what the deflections come to; given up when `stop` is set.
pub fn step_opened(
    path: &Path,
    file: &StepFile,
    fine: Fineness,
    split: bool,
    stop: &AtomicBool,
) -> Result<Opened, Failure> {
    let bodies = (file.parts_until(fine, split, stop))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let mut notes = Vec::new();
    let parts = (bodies.into_iter())
        .map(|body| {
            notes.extend((body.notes.iter()).map(|note| format!("{}: {note}", body.name)));
            Part {
                name: Some(body.name),
                kind: PartKind::Normal,
                filament: 1,
                own_filament: None,
                mesh: Arc::new(body.mesh),
                paint: None,
                seam: None,
                transform: Transform::IDENTITY,
                decoration: false,
                text: None,
                kept: None,
                svg: None,
            }
        })
        .collect();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let mut project = Project {
        objects: vec![Object {
            id: 1,
            name,
            filament: None,
            parts,
            instances: vec![Instance {
                transform: Transform::IDENTITY,
                printable: true,
            }],
            kept: None,
        }],
        plates: Vec::new(),
        settings: None,
        custom_gcode: Default::default(),
        kept: None,
    };
    let raised = crate::load::stand_on_bed(&mut project);
    Ok(Opened {
        path: path.to_owned(),
        held: Held::Project {
            project: Box::new(project),
            plate: None,
        },
        notes,
        raised,
        look: None,
    })
}
