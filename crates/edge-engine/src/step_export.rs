//! "Export as STEP..." and the command line's `export-step`: a model's
//! objects as one STEP file of solids (Plater.cpp `Plater::export_step`,
//! Format/STEPExport.cpp `store_step`).
//!
//! As the reference has it: each printed part is a solid by its name in the
//! colour of its filament, each copy of an object is an object of the file,
//! "name #2" where there are several, and what is not printed stays out.
//! Negative parts are not cut out either, which is said.
//!
//! A part that came from a STEP file is written with the exact surfaces of
//! that file, as long as the file is where the part has it from, its mesh is
//! still that of a solid in there and it was only turned and moved since.
//! Every other one is the flat faces of its mesh, and of one from a STEP
//! file it is said why.
//!
//! **Differs**: the reference writes a part exact that was mirrored or made
//! larger too; here it is flat faces.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use edge_3mf::{Part, PartKind};
use edge_mesh::Transform;
use edge_step::{Found, Object, Shape, Source, WriteError, Written};
use rustc_hash::FxHashMap;

use crate::step::is_step;
use crate::{Failure, Model, ModelObject};

/// What of a model is written.
#[derive(Clone, Copy, Debug)]
pub enum StepOf<'a> {
    /// Every copy of every object, where it stands in the project.
    All,
    /// What is on a plate, by its place in [`Model::plates`], measured from
    /// the plate's corner.
    Plate(usize),
    /// These copies, where they stand in the project.
    Copies(&'a [u64]),
    /// One part, of any kind, as it stands in one copy.
    Part { copy: u64, part: u64 },
}

/// Writes a STEP file, whole or not at all: beside its place first, then
/// put there. `colours` are the filaments', "#RRGGBB"; a part printed in one
/// without a colour there has none. Given up when `stop` is set.
pub fn export_step(
    model: &Model,
    of: StepOf,
    colours: &[String],
    path: &Path,
    stop: &AtomicBool,
) -> Result<Written, Failure> {
    let failed = |error: WriteError| -> Failure {
        match error {
            WriteError::Io(error) => format!("{}: {error}", path.display()).into(),
            error => error.into(),
        }
    };
    let leaf = (path.file_name()).map(|leaf| leaf.to_string_lossy().into_owned());
    let leaf = leaf.ok_or_else(|| format!("{}: this is not the name of a file", path.display()))?;
    let ToWrite {
        mut objects,
        parts,
        left_out,
    } = objects(model, of, colours);
    if objects.is_empty() {
        return Err(failed(WriteError::Empty));
    }
    let sources = Sources::of(&parts);
    let flat = sources.give(&mut objects, &parts, stop);
    let beside = path.with_file_name(format!(".{leaf}.{}.part", std::process::id()));
    let made = (|| {
        let mut file = BufWriter::with_capacity(1 << 20, std::fs::File::create(&beside)?);
        let written = edge_step::write(&mut file, &leaf, &objects, stop)?;
        file.flush()?;
        drop(file);
        std::fs::rename(&beside, path)?;
        Ok(written)
    })();
    match made {
        Ok(mut written) => {
            written.warnings.splice(0..0, flat);
            written.warnings.extend(left_out);
            Ok(written)
        }
        Err(error) => {
            let _ = std::fs::remove_file(&beside);
            Err(failed(error))
        }
    }
}

/// The STEP files that parts came from, each read once, or why it is not.
struct Sources(FxHashMap<PathBuf, Result<Source, String>>);

impl Sources {
    fn of(parts: &[(&Part, String)]) -> Self {
        let mut read = FxHashMap::default();
        for file in parts
            .iter()
            .filter_map(|(part, _)| Some(source_of(part)?.file))
        {
            read.entry(file).or_insert_with_key(|file| open(file));
        }
        Self(read)
    }

    /// Gives the shapes of `objects`, which are those of `parts` in their
    /// order, the solids of their sources. Answers what is to be said of
    /// those from STEP files that have none.
    fn give<'a>(
        &'a self,
        objects: &mut [Object<'a>],
        parts: &[(&'a Part, String)],
        stop: &AtomicBool,
    ) -> Vec<String> {
        // A part is looked for once, however many copies there are of it.
        let mut looked: FxHashMap<*const Part, Result<Found<'a>, &'a str>> = FxHashMap::default();
        let mut flat: Vec<String> = Vec::new();
        let shapes = objects.iter_mut().flat_map(|object| &mut object.parts);
        for (shape, &(part, ref name)) in shapes.zip(parts) {
            let Some(from) = source_of(part).filter(|_| !part.mesh.triangles.is_empty()) else {
                continue;
            };
            let found = looked.entry(part).or_insert_with(|| {
                let source = self.0[&from.file].as_ref().map_err(String::as_str)?;
                let own = part.name.as_deref().unwrap_or_default();
                source.find(own, &part.mesh, from.offset, stop)
            });
            let why = match found {
                Ok(found) => {
                    shape.exact = found.at(&shape.place);
                    "it was mirrored, scaled or skewed"
                }
                Err(why) => why,
            };
            let said = format!("{name}: exported from its mesh ({why})");
            if shape.exact.is_none() && !flat.contains(&said) {
                flat.push(said);
            }
        }
        flat
    }
}

/// What a part was read from, if that was a STEP file.
fn source_of(part: &Part) -> Option<edge_3mf::Source> {
    let source = part.kept.as_deref()?.source()?;
    is_step(&source.file).then_some(source)
}

fn open(file: &Path) -> Result<Source, String> {
    // What a project made for others says; the file of that name in the
    // folder at hand would be any.
    if !file.is_absolute() {
        return Err("the project does not say the folder of its source STEP file".into());
    }
    if !file.is_file() {
        return Err(format!("its source STEP file is gone: {}", file.display()));
    }
    Source::open(file).map_err(|error| {
        let file = file.display();
        format!("its source STEP file cannot be read: {file}: {error}")
    })
}

/// The objects to write.
struct ToWrite<'a> {
    objects: Vec<Object<'a>>,
    /// The parts of all objects, one after the other, and how to call them.
    parts: Vec<(&'a Part, String)>,
    /// What is to be said of the parts left out.
    left_out: Vec<String>,
}

fn objects<'a>(model: &'a Model, of: StepOf, colours: &[String]) -> ToWrite<'a> {
    let colours: Vec<Option<[u8; 3]>> = (colours.iter()).map(|text| colour(text)).collect();
    let shape = |object: &ModelObject, part: &'a Part, at: usize, place: &Transform| Shape {
        name: match part.name.as_deref() {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ if object.parts() == 1 && !object.name().is_empty() => object.name().to_owned(),
            _ => format!("part {}", at + 1),
        },
        mesh: &part.mesh,
        place: part.transform.then(place),
        colour: (model.part_filament(object, part).checked_sub(1))
            .and_then(|at| *colours.get(at)?),
        exact: None,
    };
    // The app's list shows an object of one part by the object's name alone.
    let called = |object: &ModelObject, shape: &Shape| match object.name() {
        name if object.parts() == 1 && !name.is_empty() => name.to_owned(),
        _ => shape.name.clone(),
    };
    let mut written = Vec::new();
    if let StepOf::Part { copy, part } = of {
        let found = model.objects().iter().find_map(|object| {
            let copy = object.copies().iter().find(|held| held.id() == copy)?;
            let at = (object.shape().part_ids().iter()).position(|id| *id == part)?;
            let part = object.shape().parts().get(at)?;
            let made = shape(object, part, at, &copy.world());
            written.push((part, called(object, &made)));
            Some(Object {
                name: made.name.clone(),
                parts: vec![made],
            })
        });
        return ToWrite {
            objects: found.into_iter().collect(),
            parts: written,
            left_out: Vec::new(),
        };
    }
    let (mut negative, mut others) = (0, 0);
    let mut objects = Vec::new();
    for object in model.objects() {
        let name = match object.name() {
            "" => "object",
            name => name,
        };
        let parts = object.shape().parts();
        let before = objects.len();
        for (k, copy) in object.copies().iter().enumerate() {
            let place = match of {
                StepOf::Copies(copies) if !copies.contains(&copy.id()) => continue,
                StepOf::Plate(plate) if model.plate_of(copy.id()) != Some(plate) => continue,
                StepOf::Plate(_) => copy.transform(),
                _ => copy.world(),
            };
            objects.push(Object {
                name: if object.copies().len() > 1 {
                    format!("{name} #{}", k + 1)
                } else {
                    name.to_owned()
                },
                parts: (parts.iter().enumerate())
                    .filter(|(_, part)| part.kind == PartKind::Normal)
                    .map(|(at, part)| {
                        let made = shape(object, part, at, &place);
                        written.push((part, called(object, &made)));
                        made
                    })
                    .collect(),
            });
        }
        if objects.len() > before {
            for part in parts {
                negative += usize::from(part.kind == PartKind::Negative);
                others += usize::from(!matches!(part.kind, PartKind::Normal | PartKind::Negative));
            }
        }
    }
    let mut left_out = Vec::new();
    if negative > 0 {
        left_out.push(format!(
            "{negative} negative parts were not exported (they are not subtracted either)"
        ));
    }
    if others > 0 {
        left_out.push(format!(
            "{others} modifiers, support blockers or enforcers and seam parts were not exported"
        ));
    }
    ToWrite {
        objects,
        parts: written,
        left_out,
    }
}

/// A filament's colour: "#RRGGBB", or with how solid it is after that.
fn colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(&digits[..6], 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::NewPart;
    use edge_mesh::{Mesh, primitives::cuboid};
    use edge_step::{Fineness, StepFile};

    static GO: AtomicBool = AtomicBool::new(false);

    /// An object of a 20 x 20 x 10 block, a 4 x 4 x 4 lid, a negative part
    /// and a modifier.
    fn model(dir: &Path) -> Model {
        let path = dir.join("Dose 'é'.stl");
        let mesh = Mesh::from_triangle_soup(cuboid([0.0; 3], [20.0, 20.0, 10.0]));
        std::fs::write(&path, crate::export::stl_binary(&mesh)).unwrap();
        let mut model = Model::open(&path).unwrap();
        let object = model.objects()[0].id();
        for (name, kind, high) in [
            ("lid", PartKind::Normal, 4.0),
            ("hole", PartKind::Negative, 5.0),
            ("denser", PartKind::Modifier, 6.0),
        ] {
            let part = NewPart {
                name: name.into(),
                kind,
                mesh: Mesh::from_triangle_soup(cuboid([0.0; 3], [high; 3])),
                transform: Transform::translation([0.0, 0.0, 30.0]),
            };
            model.add_part(None, object, part).unwrap();
        }
        model
    }

    /// Each part's name, volume and lowest corner.
    fn read(path: &Path) -> Vec<(String, f64, [f32; 3])> {
        let parts = StepFile::open(path).unwrap();
        let parts = parts.parts(Fineness::default(), false).unwrap();
        (parts.into_iter())
            .map(|part| {
                let (low, _) = part.mesh.bounds().unwrap();
                (part.name, part.mesh.signed_volume().round(), low)
            })
            .collect()
    }

    #[test]
    fn printed_parts_are_solids_and_the_rest_is_named() {
        let dir = tempfile::tempdir().unwrap();
        let model = model(dir.path());
        let out = dir.path().join("out.step");
        let colours = ["#FF8000".to_owned()];
        let written = export_step(&model, StepOf::All, &colours, &out, &GO).unwrap();
        assert_eq!(
            (
                written.objects,
                written.parts,
                written.solids,
                written.faces
            ),
            (1, 2, 2, 12)
        );
        assert_eq!(
            written.warnings,
            [
                "1 negative parts were not exported (they are not subtracted either)",
                "1 modifiers, support blockers or enforcers and seam parts were not exported"
            ]
        );
        let volumes: Vec<f64> = read(&out).iter().map(|part| part.1).collect();
        assert_eq!(volumes, [4000.0, 64.0]);
        let text = std::fs::read_to_string(&out).unwrap();
        assert_eq!(
            text.matches("COLOUR_RGB('',1.,0.501960784314,0.)").count(),
            1
        );
        assert_eq!(text.matches("=STYLED_ITEM(").count(), 2);
        // Nothing of where it was made.
        let folder = dir.path().file_name().unwrap().to_string_lossy();
        assert!(!text.contains(&*folder));
        let again = dir.path().join("again").join("out.step");
        std::fs::create_dir(again.parent().unwrap()).unwrap();
        export_step(&model, StepOf::All, &colours, &again, &GO).unwrap();
        assert_eq!(text, std::fs::read_to_string(&again).unwrap());
    }

    #[test]
    fn copies_a_plate_and_a_part_are_where_they_stand() {
        let dir = tempfile::tempdir().unwrap();
        let model = model(dir.path());
        let out = dir.path().join("out.step");
        let object = &model.objects()[0];
        let copy = &object.copies()[0];
        let lid = object.shape().part_ids()[1];
        let at = |place: Transform, part: usize| {
            let part = &object.shape().parts()[part];
            let (low, _) = part.mesh.bounds().unwrap();
            let low = part.transform.then(&place).apply(low.map(f64::from));
            low.map(|v| v as f32)
        };
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);

        export_step(&model, StepOf::Plate(0), &[], &out, &GO).unwrap();
        let found = read(&out);
        assert!(near(found[0].2, at(copy.transform(), 0)), "{found:?}");
        assert!(!std::fs::read_to_string(&out).unwrap().contains("COLOUR"));

        let id = copy.id();
        export_step(&model, StepOf::Copies(&[id]), &[], &out, &GO).unwrap();
        assert!(near(read(&out)[1].2, at(copy.world(), 1)));

        let part = StepOf::Part {
            copy: id,
            part: lid,
        };
        export_step(&model, part, &[], &out, &GO).unwrap();
        let found = read(&out);
        assert_eq!((found.len(), &*found[0].0, found[0].1), (1, "lid", 64.0));

        for none in [StepOf::Copies(&[id + 1000]), StepOf::Plate(7)] {
            let failed = export_step(&model, none, &[], &out, &GO).unwrap_err();
            assert_eq!(failed.to_string(), "nothing to export");
        }
    }

    #[test]
    fn a_file_is_whole_or_not_there() {
        let dir = tempfile::tempdir().unwrap();
        let model = model(dir.path());
        let held = || std::fs::read_dir(dir.path()).unwrap().count();
        let out = dir.path().join("out.step");
        std::fs::write(&out, "kept").unwrap();
        let before = held();
        let stop = AtomicBool::new(true);
        let failed = export_step(&model, StepOf::All, &[], &out, &stop).unwrap_err();
        assert_eq!(failed.to_string(), "stopped");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "kept");
        assert_eq!(held(), before);
        let nowhere = dir.path().join("none").join("out.step");
        assert!(export_step(&model, StepOf::All, &[], &nowhere, &GO).is_err());
        assert_eq!(held(), before);
    }

    #[test]
    fn a_colour_is_six_digits_and_may_have_two_more() {
        assert_eq!(colour("#FF8000"), Some([255, 128, 0]));
        assert_eq!(colour("#0102037F"), Some([1, 2, 3]));
        for none in ["", "#", "FF8000", "#FF80", "#GG0000", "#é8000"] {
            assert_eq!(colour(none), None, "{none}");
        }
    }
}
