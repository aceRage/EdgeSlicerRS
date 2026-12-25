//! Generic shapes added to an object as a part, or to a plate as an
//! object of their own (GUI_ObjectList.cpp `primitive_size_fields`,
//! `create_mesh`, `load_generic_subobject`, `load_shape_object`).

use std::path::PathBuf;

use edge_3mf::PartKind;
use edge_mesh::{Mesh, primitives};

use super::{Model, NewPart, Shape, refused};
use crate::load::{Held, Opened};
use crate::{Bed, Failure};

/// The shapes there are, by the reference's names.
pub const PRIMITIVES: [&str; 6] = ["Cube", "Cylinder", "Sphere", "Cone", "Disc", "Torus"];

/// The dimensions of a shape, each by the reference's name for it with the
/// size in mm the shape has when none is asked for, which goes by the bed;
/// none for a shape there is not. "Tube diameter" is how thick a torus's
/// ring is, "Inner diameter" how wide its hole.
pub fn primitive_size(shape: &str, bed: &Bed) -> Option<Vec<(&'static str, f64)>> {
    let side = 0.1 * (bed.max[0] - bed.min[0]).max(bed.max[1] - bed.min[1]);
    Some(match shape {
        "Cube" => vec![("X", side), ("Y", side), ("Z", side)],
        "Cylinder" | "Cone" => vec![("Diameter", side), ("Height", side)],
        "Sphere" => vec![("Diameter", side)],
        "Disc" => vec![("Diameter", side), ("Height", 0.2)],
        "Torus" => vec![
            ("Inner diameter", 0.75 * side),
            ("Tube diameter", 0.25 * side),
        ],
        _ => return None,
    })
}

/// A shape of this size about its own middle, and its box.
fn made(shape: &str, bed: &Bed, size: Option<&[f64]>) -> Result<(Mesh, [f64; 3]), Failure> {
    let own = primitive_size(shape, bed)
        .ok_or_else(|| refused(format!("there is no shape named {shape}")))?;
    let own: Vec<f64> = own.into_iter().map(|(_, size)| size).collect();
    let size = size.unwrap_or(&own);
    if size.len() != own.len() || size.iter().any(|one| !one.is_finite()) {
        return Err(refused("Invalid numeric input."));
    }
    if size.iter().any(|one| *one <= 0.0) {
        return Err(refused("The size must be greater than zero"));
    }
    Ok(match (shape, size) {
        ("Cube", &[x, y, z]) => {
            let half = [x, y, z].map(|side| (side / 2.0) as f32);
            let low = half.map(|side| -side);
            let mesh = Mesh::from_triangle_soup(primitives::cuboid(low, half));
            (mesh, [x, y, z])
        }
        ("Sphere", &[across]) => (primitives::sphere(across / 2.0), [across; 3]),
        ("Cone", &[across, height]) => (
            primitives::cone(across / 2.0, height),
            [across, across, height],
        ),
        ("Torus", &[hole, tube]) => {
            let across = hole + 2.0 * tube;
            let mesh = primitives::torus((hole + tube) / 2.0, tube / 2.0);
            (mesh, [across, across, tube])
        }
        (_, &[across, height]) => (
            primitives::cylinder(across / 2.0, height),
            [across, across, height],
        ),
        _ => return Err(refused(format!("there is no shape named {shape}"))),
    })
}

fn bed_of(bed: Option<&Bed>) -> Result<&Bed, Failure> {
    bed.ok_or_else(|| refused("no printer is chosen: there is no bed to size the shape by"))
}

impl Model {
    /// Adds a generic shape ([`PRIMITIVES`]) of `size`, or of its own
    /// ([`primitive_size`]), to an object as a part of the kind given,
    /// beside the copy named (the object's first when none is), named after
    /// it ("Generic-Cube"). Answers the new part's number.
    pub fn add_generic(
        &mut self,
        bed: Option<&Bed>,
        object: u64,
        copy: Option<u64>,
        kind: PartKind,
        shape: &str,
        size: Option<&[f64]>,
    ) -> Result<u64, Failure> {
        let at = self.object_at(object)?;
        let bed = bed_of(bed)?;
        let (mesh, across) = made(shape, bed, size)?;
        let copy = match copy {
            Some(copy) => {
                if self.copy_at(copy)?.0 != at {
                    return Err(refused(format!("copy {copy} is not of object {object}")));
                }
                copy
            }
            None => self.objects[at]
                .copies
                .first()
                .map(|copy| copy.id)
                .ok_or_else(|| refused("the object has no copy"))?,
        };
        // Given its place first, so that the shape goes beside it where
        // it then stands.
        self.settle(Some(bed));
        let transform = self.beside(Some(bed), copy, across)?;
        self.add_part(
            Some(bed),
            object,
            NewPart {
                name: format!("Generic-{shape}"),
                kind,
                mesh,
                transform,
            },
        )
    }

    /// Adds a generic shape as an object of its own, named after it, at
    /// the free place of a plate (the first when none is named) nearest its
    /// middle. Answers its copy.
    pub fn add_primitive(
        &mut self,
        bed: Option<&Bed>,
        plate: Option<u32>,
        shape: &str,
        size: Option<&[f64]>,
    ) -> Result<Vec<u64>, Failure> {
        let (mesh, _) = made(shape, bed_of(bed)?, size)?;
        // An object is named after its file, and this has none.
        let mut alone = Model::from(Opened {
            path: PathBuf::from(shape),
            held: Held::Model(mesh),
            notes: Vec::new(),
            raised: Vec::new(),
            look: None,
        });
        let mut parts = alone.objects[0].shape.parts.clone();
        parts[0].name = Some(shape.to_owned());
        alone.objects[0].shape = Shape::new(parts);
        self.import(bed, &alone, plate)
    }
}
