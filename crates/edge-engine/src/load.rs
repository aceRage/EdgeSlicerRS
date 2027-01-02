use std::path::{Path, PathBuf};

use edge_3mf::{Body, InstanceParts, InstanceRef, Painted, PartKind, PlateKept, Project};
use edge_config::{Settings, Value};
use edge_gcode::PrintSettings;
use edge_mesh::Mesh;

use crate::{Bed, Chosen, Failure, Overrides};

/// A model file read, before anything is placed on a bed.
#[derive(Clone)]
pub struct Opened {
    pub(crate) path: PathBuf,
    pub(crate) held: Held,
    /// What of the file does not fit together, in words for a person.
    pub(crate) notes: Vec<String>,
    /// How far each object of a file that is no project was raised to stand
    /// on the bed ([`stand_on_bed`]), for whoever asks how they lie in the
    /// file ([`crate::Model::as_read`]); empty where none was.
    pub(crate) raised: Vec<f64>,
    /// The colours a mesh came in.
    pub(crate) look: Option<edge_mesh::obj::Look>,
}

impl Opened {
    /// A mesh made here, as if read from a file of that name.
    pub(crate) fn mesh(name: &str, mesh: Mesh) -> Self {
        Self {
            path: PathBuf::from(name),
            held: Held::Model(mesh),
            notes: Vec::new(),
            raised: Vec::new(),
            look: None,
        }
    }

    /// Whether it is a project of the reference's or of its kin, which is
    /// opened with its settings as it was saved, and not a model alone.
    pub fn is_project(&self) -> bool {
        matches!(&self.held, Held::Project { project, .. } if project.is_reference_project())
    }
}

#[derive(Clone)]
pub(crate) enum Held {
    Model(Mesh),
    Project {
        project: Box<Project>,
        plate: Option<usize>,
    },
}

/// What a model file holds, placed where it prints.
#[derive(Clone)]
pub struct Loaded {
    /// What to slice.
    pub bodies: Vec<Body>,
    /// The objects with colours painted on them, each by itself.
    pub painted: Vec<Painted>,
    /// The objects with fuzzy skin painted on them, each by itself: a facet
    /// is of filament 1 where it is painted.
    pub fuzzy_painted: Vec<Painted>,
    /// For a project, the settings it was saved with.
    pub settings: Option<Settings>,
    /// For a project, what there is to say of its objects, a sentence each:
    /// their own settings of Bambu Studio's that are not read here, and
    /// those left out of the print for where they stand.
    pub unread: Vec<String>,
    /// For a project, each object on the plate by itself, for what depends
    /// on which object is which. Empty for a bare model, which is one object.
    pub objects: Vec<Mesh>,
    /// Where the middle of each of those objects stands, in coordinate
    /// units from the plate's origin: the reference's instance shift
    /// (`edge_3mf::Project::instance_middles`), which sparse fill, ironing,
    /// seams and supports are laid about. Empty for a bare model, and may
    /// be where an object is not placed from a project.
    pub middles: Vec<[i64; 2]>,
    /// How far each of those objects reaches across the bed, in coordinate
    /// units (`edge_3mf::Project::instance_sizes`), which the tips of tree
    /// supports are laid over. Empty as the middles are.
    pub sizes: Vec<[i64; 2]>,
    /// How far each of those objects is turned from how it is modelled, in
    /// radians (`edge_3mf::Project::instance_turns`), which fill goes with
    /// where `align_infill_direction_to_model` asks.
    pub turns: Vec<f64>,
    /// Who each of those objects is, for labelling it in the G-code so a
    /// printer can cancel it: its object and copy, its name and its
    /// number in a sliced file. Empty for a bare model.
    pub labels: Vec<InstanceLabel>,
    /// The brim ears put on each of those objects by hand
    /// (`edge_3mf::Project::instance_brim_ears`): a place on the bed and
    /// a radius, in mm. Empty for a bare model.
    pub brim_ears: Vec<Vec<edge_adhesion::Ear>>,
    /// The printed parts of each of those objects, each by itself, for
    /// where they meet; empty for a bare model, which is one part.
    pub parts: Vec<InstanceParts>,
    /// Which of the project's plates this is, counting from 0.
    pub plate: usize,
    /// What that plate is called; empty for one with no name.
    pub plate_name: String,
    /// The order the plate sets for filaments on the first layer, as
    /// filament numbers from 1; empty when it sets none.
    pub first_layer_sequence: Vec<u32>,
    /// What the plate sets for itself over the project's settings ("Customize
    /// current plate"): its bed type, print sequence, vase mode and later
    /// layers' filament order, under the settings' own names. Empty for a
    /// plate that sets none of them.
    pub plate_settings: Settings,
    /// The least and greatest corners of everything to slice, in mm.
    pub bounds: ([f32; 3], [f32; 3]),
    /// Whether everything stands where it is to print because it was put
    /// there by hand ([`crate::Model`]): a model without settings of its
    /// own is then not moved to the middle of the bed.
    pub placed: bool,
    /// Whether it is a bare model, which slicing puts in the middle of the
    /// bed whatever is held of its filaments ([`crate::Model::bare`]).
    pub lone: bool,
    /// Whether heights are measured from the bed, at 0: what lies under it
    /// is cut away and what stands over it is in the air, as in the
    /// reference. A bare model stands on its lowest point instead.
    pub on_bed: bool,
    /// The G-code set at the plate's layers, when it has an entry.
    pub custom_gcode: Option<edge_3mf::CustomGcode>,
    /// The objects on the plate that set something for themselves: their
    /// own settings, a part's, a modifier, a height range, a support
    /// blocker or enforcer. Their printed parts are among `bodies`, one
    /// body a part, each tagged with its place here.
    pub own: Vec<OwnObject>,
    /// The project's pictures, by the SHA-256 of their files
    /// (`crate::picture`).
    pub pictures: std::collections::BTreeMap<String, std::sync::Arc<Vec<u8>>>,
}

/// Who one copy on the plate is, as the reference names and numbers it
/// in the G-code that labels it for cancelling.
#[derive(Clone, Debug, PartialEq)]
pub struct InstanceLabel {
    /// Its object's place in the project and its copy's in the object.
    pub object: usize,
    pub copy: usize,
    /// Its object's name.
    pub name: String,
    /// Its number in a sliced file (`identify_id`), which a Bambu Lab
    /// printer knows it by.
    pub identify: u32,
}

/// An object on the plate that sets something for itself.
#[derive(Clone, Debug)]
pub struct OwnObject {
    /// Its place among [`Loaded::objects`].
    pub object: usize,
    /// Its name, for what is said of it.
    pub name: String,
    /// The filament it was given itself, from 1, when it was.
    pub filament: Option<usize>,
    /// What it sets, as its file has it.
    pub settings: Vec<(String, String)>,
    /// Its printed parts, modifiers, support blockers and enforcers, in
    /// its own order, in world coordinates.
    pub volumes: Vec<OwnVolume>,
    /// Its height ranges, with their heights measured from the bed.
    pub ranges: Vec<edge_3mf::LayerRange>,
    /// Its variable layer height profile, in its own heights (from its
    /// bottom), when its file has one.
    pub layer_height_profile: Option<Vec<f64>>,
    /// Its printed parts as one mesh, in world coordinates: what its
    /// height is measured by.
    pub solid: Mesh,
    /// The pieces of its printed parts' triangles painted to have
    /// supports or to keep them off, in world coordinates, each facing
    /// out of the part.
    pub support_paint: Vec<(edge_mesh::Triangle, edge_3mf::SeamPaint)>,
    /// The same as the reference cuts it with the layers, by kind.
    pub support_paint_cut: Vec<(edge_3mf::SupportPaint, edge_mesh::SlicingMesh)>,
    /// The pieces painted to have something stand beside the part there, as
    /// `support_paint`, each with which of the printed parts it is of.
    pub support_marks: Vec<(edge_mesh::Triangle, edge_3mf::SupportMark, usize)>,
}

/// The corners of a part's mesh by itself, and what takes it to the plate: the
/// rows of a turn, a scale and a move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedMesh {
    pub low: [f64; 3],
    pub high: [f64; 3],
    pub to_plate: [[f64; 4]; 3],
}

/// One part of an [`OwnObject`].
#[derive(Clone, Debug)]
pub struct OwnVolume {
    /// A printed part, a modifier, a support blocker or enforcer.
    pub kind: PartKind,
    /// Its name, for what is said of it.
    pub name: String,
    /// The filament it was given itself, from 1, when it was: without
    /// one a part prints in its object's, a modifier in what it meets'.
    pub filament: Option<usize>,
    /// What it sets, as its file has it.
    pub settings: Vec<(String, String)>,
    /// Its mesh, in world coordinates. Empty for a printed part, which is
    /// among the bodies.
    pub mesh: Mesh,
    /// The same as the reference cuts it, in its object's frame
    /// ([`edge_mesh::slicing`]); none for a printed part.
    pub cut: Option<edge_mesh::SlicingMesh>,
    /// Where a printed part's own mesh stands on the plate, for a picture that
    /// is laid on it (`crate::picture`).
    pub placed: Option<PlacedMesh>,
}

impl PlacedMesh {
    /// Makes it larger, across the bed about `middle` and upwards about the
    /// bed.
    fn stretch(&mut self, across: f64, up: f64, middle: [f64; 2]) {
        for (row, about) in self.to_plate.iter_mut().zip([middle[0], middle[1], 0.0]) {
            row[3] -= about;
        }
        for (row, by) in self.to_plate.iter_mut().zip([across, across, up]) {
            for part in row {
                *part *= by;
            }
        }
        for (row, about) in self.to_plate.iter_mut().zip([middle[0], middle[1], 0.0]) {
            row[3] += about;
        }
    }
}

/// Where a part's mesh stands. It is told from the middle of the mesh, where
/// the reference has each part's origin once it has loaded it (Model.cpp
/// `center_geometry_after_creation`): a picture's own box is in that frame.
fn placed_mesh(mesh: &Mesh, to_plate: &edge_mesh::Transform) -> Option<PlacedMesh> {
    let (low, high) = mesh.bounds()?;
    let middle: [f64; 3] = std::array::from_fn(|c| (f64::from(low[c]) + f64::from(high[c])) * 0.5);
    let [origin, x, y, z] = [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
        .map(|from| to_plate.apply(std::array::from_fn(|c| middle[c] + from[c])));
    Some(PlacedMesh {
        low: std::array::from_fn(|c| f64::from(low[c]) - middle[c]),
        high: std::array::from_fn(|c| f64::from(high[c]) - middle[c]),
        to_plate: std::array::from_fn(|row| {
            let along = |to: [f64; 3]| to[row] - origin[row];
            [along(x), along(y), along(z), origin[row]]
        }),
    })
}

/// Whether any mixed filament of the project is laid by a picture: then every
/// object is sliced part by part, since each part has the picture its own way.
fn has_picture_row(project: &Project) -> bool {
    let rows = (project.settings.as_ref())
        .and_then(|settings| settings.text("mixed_filament_definitions"));
    rows.is_some_and(|rows| rows.contains(",m3") && rows.contains(",ir"))
}

/// Whether an object sets anything for itself that slicing has to keep
/// apart: settings of its own or of a part, a modifier, a height range, a
/// support blocker or enforcer.
fn sets_own(object: &edge_3mf::Object) -> bool {
    !object.settings().is_empty()
        || (object.parts.iter()).any(|part| match part.kind {
            PartKind::Normal => {
                !part.settings().is_empty()
                    || !part.support_paint().is_empty()
                    || !part.support_marks().is_empty()
            }
            PartKind::Modifier | PartKind::SupportBlocker | PartKind::SupportEnforcer => true,
            PartKind::Negative | PartKind::PreciseSeam => false,
        })
        || !object.layer_ranges().is_empty()
        || object.layer_height_profile().is_some()
}

/// What the objects on a plate, their parts and height ranges set in Bambu
/// Studio's own way that has no counterpart here, each said once.
fn unread_on_objects(project: &Project, plate: Option<usize>) -> Vec<String> {
    let mut on: Vec<((String, String), Vec<String>)> = Vec::new();
    for (object, _) in project.printed(plate) {
        let name = object.name.as_deref().unwrap_or_default();
        let kept = object.kept.as_deref();
        let mut set = |unread: Vec<(String, String)>, place: String| {
            for (key, value) in unread {
                let key = edge_config::unread(&key).unwrap_or(&key).to_owned();
                let said = (key, value);
                match on.iter_mut().find(|(other, _)| *other == said) {
                    Some((_, places)) if places.contains(&place) => {}
                    Some((_, places)) => places.push(place.clone()),
                    None => on.push((said, vec![place.clone()])),
                }
            }
        };
        if let Some(kept) = kept {
            set(kept.unread(), format!("object \"{name}\""));
            for mut range in kept.ranges_with_unread() {
                (range.settings).retain(|(key, _)| edge_config::unread(key).is_some());
                set(
                    range.settings,
                    format!("a height range of object \"{name}\""),
                );
            }
        }
        for part in &object.parts {
            if let Some(kept) = part.kept.as_deref() {
                let part = part.name.as_deref().unwrap_or_default();
                set(
                    kept.unread(),
                    format!("part \"{part}\" of object \"{name}\""),
                );
            }
        }
    }
    (on.into_iter())
        .map(|((key, value), places)| {
            edge_config::bambu::not_read(&key, &value, Some(&places.join(", ")))
        })
        .collect()
}

/// What is painted on the objects of a plate that nothing here prints by,
/// each object and paint said once.
fn unprinted_paint(project: &Project, plate: Option<usize>) -> Vec<String> {
    let mut notes = Vec::new();
    for (object, _) in project.printed(plate) {
        let name = object.name.as_deref().unwrap_or_default();
        for what in (object.parts.iter()).flat_map(edge_3mf::Part::unprinted_paint) {
            let note = format!(
                "object \"{name}\" has {what}: not followed; it is printed as if they were not painted"
            );
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    notes
}

/// The objects on a plate that set something for themselves, and a body
/// for each of their printed parts.
fn own_objects(project: &Project, plate: Option<usize>) -> (Vec<OwnObject>, Vec<Body>) {
    let pictured = has_picture_row(project);
    let (mut own, mut bodies) = (Vec::new(), Vec::new());
    let mut place = 0;
    for (object, instance) in project.printed(plate) {
        let printed = (object.parts.iter())
            .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty());
        if !printed {
            continue;
        }
        place += 1;
        if !pictured && !sets_own(object) {
            continue;
        }
        let mut negative = Mesh::default();
        for part in object
            .parts
            .iter()
            .filter(|part| part.kind == PartKind::Negative)
        {
            negative.append(&part.mesh, &part.transform.then(&instance.transform));
        }
        let at = own.len();
        let placement = edge_3mf::placement(object, instance);
        let negative_cut = placement.cut_all(object, PartKind::Negative);
        let mut volumes = Vec::new();
        let mut support_paint = Vec::new();
        let mut support_marks = Vec::new();
        for (of, part) in object
            .parts
            .iter()
            .filter(|part| part.kind == PartKind::Normal)
            .enumerate()
        {
            let placed = part.transform.then(&instance.transform);
            let mirrored = placed.is_mirrored();
            let on_plate = |corners: edge_mesh::Triangle| {
                let [a, b, c] =
                    corners.map(|corner| placed.apply(corner.map(f64::from)).map(|c| c as f32));
                // Mirrored, a triangle faces the other way round.
                if mirrored { [a, c, b] } else { [a, b, c] }
            };
            for facet in part.support_paint() {
                support_paint.push((on_plate(facet.corners), facet.kind));
            }
            for (corners, mark) in part.support_marks() {
                support_marks.push((on_plate(corners), mark, of));
            }
        }
        for (index, part) in object.parts.iter().enumerate() {
            let (filament, mesh, cut) = match part.kind {
                PartKind::Normal => {
                    if part.mesh.triangles.is_empty() {
                        continue;
                    }
                    bodies.push(Body {
                        solid: part.placed(instance),
                        negative: (!negative.triangles.is_empty()).then(|| negative.clone()),
                        filament: part.filament,
                        given: part.own_filament.or(object.filament).is_some(),
                        of_object: object.filament,
                        part: Some((at, volumes.len())),
                        object: Some(place - 1),
                        cut: Some(placement.cut(index)),
                        negative_cut: negative_cut.clone(),
                    });
                    (part.own_filament, Mesh::default(), None)
                }
                PartKind::Modifier | PartKind::SupportBlocker | PartKind::SupportEnforcer => (
                    part.own_filament,
                    part.placed(instance),
                    Some(placement.cut(index)),
                ),
                PartKind::Negative | PartKind::PreciseSeam => continue,
            };
            let placed = matches!(part.kind, PartKind::Normal | PartKind::Modifier)
                .then(|| placed_mesh(&part.mesh, &part.transform.then(&instance.transform)))
                .flatten();
            volumes.push(OwnVolume {
                placed,
                kind: part.kind,
                name: part.name.clone().unwrap_or_default(),
                filament,
                settings: part.settings(),
                mesh,
                cut,
            });
        }
        let mut solid = Mesh::default();
        for part in object
            .parts
            .iter()
            .filter(|part| part.kind == PartKind::Normal)
        {
            solid.append(&part.mesh, &part.transform.then(&instance.transform));
        }
        own.push(OwnObject {
            object: place - 1,
            name: object.name.clone().unwrap_or_default(),
            filament: object.filament,
            settings: object.settings(),
            volumes,
            support_paint,
            support_paint_cut: [
                edge_3mf::SupportPaint::Enforcer,
                edge_3mf::SupportPaint::Blocker,
                edge_3mf::SupportPaint::Mark(edge_3mf::SupportMark::Anchor),
            ]
            .into_iter()
            .filter_map(|kind| Some((kind, placement.cut_support_paint(object, kind)?)))
            .collect(),
            support_marks,
            layer_height_profile: object.layer_height_profile(),
            solid,
            // From the bed, wherever the object's own bottom is.
            ranges: object.layer_ranges(),
        });
    }
    (own, bodies)
}

/// One plate of a project, as it is listed before anything is placed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlateInfo {
    /// The plate's number, from 1.
    pub id: u32,
    /// The name the project gives it; empty when it has none.
    pub name: String,
    /// The filaments what is on it prints in, by number from 1, in order;
    /// empty when nothing printable is on it.
    pub filaments: Vec<usize>,
    /// The name of each printable object on it, in the plate's own order;
    /// one for each copy, empty where the object has no name.
    pub objects: Vec<String>,
}

/// The filaments what is on a plate (or in the whole project for `None`)
/// prints in, by number from 1, in order: those its parts are given, those
/// painted on them, those their objects, parts and height ranges name for a
/// feature, and the project's for what is given none (PartPlate.cpp `get_extruders`).
fn filaments_on(project: &Project, plate: Option<usize>) -> Vec<usize> {
    let bodies = project.bodies(plate);
    let count = (project.settings.as_ref()).map_or(1, crate::mixed::numbers);
    let feature = |(key, value): (String, String)| -> Option<usize> {
        let named = key == "extruder" || crate::features::KEYS.contains(&key.as_str());
        let filament = named.then(|| crate::features::number(&value))?;
        (1..=count).contains(&filament).then_some(filament)
    };
    let of_objects = (project.printed(plate).into_iter())
        .flat_map(|(object, _)| {
            let ranges = object.layer_ranges().into_iter();
            let parts = (object.parts.iter())
                .filter(|part| matches!(part.kind, PartKind::Normal | PartKind::Modifier));
            (object.settings().into_iter())
                .chain(parts.flat_map(edge_3mf::Part::settings))
                .filter(|(key, _)| key != "extruder")
                .chain(ranges.flat_map(|range| range.settings))
                .collect::<Vec<_>>()
        })
        .filter_map(feature);
    // What is given no filament prints in the project's features.
    let of_project = match &project.settings {
        Some(settings) => (crate::features::Features::of_plate(settings))
            .within(count)
            .used(),
        None => vec![1],
    };
    // What is given one the project does not have prints as if it were not,
    // and so does what is painted in one (`crate::missing_filaments`).
    let has = (project.settings.as_ref())
        .and_then(crate::missing_filaments::project_has)
        .unwrap_or(usize::MAX);
    let of_bodies = bodies.iter().flat_map(|body| {
        let own = body.given.then_some(body.filament);
        match crate::missing_filaments::given(own, body.of_object, Some(has)) {
            Some(filament) => vec![filament],
            None => of_project.clone(),
        }
    });
    let mut used: Vec<usize> = of_bodies
        .chain(of_objects)
        .chain(
            (project.painted(plate).iter())
                .flat_map(|object| &object.facets)
                .map(|facet| usize::from(facet.filament))
                .filter(|filament| (1..=has).contains(filament)),
        )
        .collect();
    if let Some(settings) = &project.settings {
        // A mixed filament prints in those it is made of.
        used = crate::mixed::loaded_of(settings, used);
    }
    used.sort_unstable();
    used.dedup();
    used
}

/// Reads an STL (binary or ASCII), an OBJ, an AMF, a glTF file, a STEP file (cut at
/// the deflections the reference's command line takes, Snapmaker_Orca.cpp
/// l.2407) or a 3MF project. `plate` is the number of the plate to take from
/// a project; left out, it is plate 1 when the project has plates.
pub fn open(path: &Path, plate: Option<u32>) -> Result<Opened, Failure> {
    let named = |e: &dyn std::error::Error| format!("{}: {e}", path.display());
    let is_3mf = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("3mf"));
    if !is_3mf {
        if plate.is_some() {
            return Err("--plate only applies to 3MF files".into());
        }
        if crate::is_step(path) {
            return crate::open_step(path, crate::Fineness::default(), false);
        }
        if crate::is_gltf(path) {
            return crate::gltf::open_gltf(path);
        }
        if crate::is_amf(path) {
            return crate::amf::open_amf(path);
        }
        let is_obj = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("obj"));
        let (solid, look) = if is_obj {
            let read = edge_mesh::obj::load_coloured(path).map_err(|e| named(&e))?;
            (read.mesh, read.look)
        } else {
            (edge_mesh::stl::load(path).map_err(|e| named(&e))?, None)
        };
        return Ok(Opened {
            path: path.to_owned(),
            held: Held::Model(solid),
            notes: Vec::new(),
            raised: Vec::new(),
            look,
        });
    }

    let mut project = Project::open(path).map_err(|e| named(&e))?;
    crate::bambu_mixes::take_in(&mut project)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    crate::sole_part::read(&mut project);
    let raised = match project.is_reference_project() {
        true => Vec::new(),
        false => stand_on_bed(&mut project),
    };
    // One saved here before each filament was given its colour.
    if let Some(settings) = &mut project.settings
        && settings.get("filament_colour").is_some()
    {
        edge_config::filaments::fill_colours(settings);
    }
    let plate = plate_of(path, &project, plate)?;
    let notes = not_printed(&project);
    Ok(Opened {
        path: path.to_owned(),
        held: Held::Project {
            project: Box::new(project),
            plate,
        },
        notes,
        raised,
        look: None,
    })
}

/// What a project holds and nothing is printed of, in words for a person:
/// what of the file is not read ([`edge_3mf::Kept::unread`]), and objects
/// without triangles or without a thickness, such as a flat drawing or one
/// scaled to nothing. The reference leaves them out without a word, or, one
/// scaled to nothing, prints it at its full size (3mf.cpp
/// `_apply_transform`, "invalid scale value").
fn not_printed(project: &Project) -> Vec<String> {
    let mut notes = (project.kept.as_deref()).map_or(Vec::new(), |kept| kept.unread().to_vec());
    for object in &project.objects {
        let name = object.name.as_deref().unwrap_or("An object");
        if notes
            .iter()
            .any(|note| note.starts_with(&format!("{name}: ")))
        {
            continue;
        }
        let Some(copy) = object.instances.iter().find(|copy| copy.printable) else {
            continue;
        };
        let solids = || {
            (object.parts.iter())
                .filter(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
        };
        if solids().next().is_none() {
            notes.push(format!(
                "{name}: it has no triangles, so nothing is printed of it."
            ));
            continue;
        }
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for part in solids() {
            let to_plate = part.transform.then(&copy.transform);
            for corner in &part.mesh.vertices {
                let at = to_plate.apply(corner.map(f64::from));
                for axis in 0..3 {
                    low[axis] = low[axis].min(at[axis]);
                    high[axis] = high[axis].max(at[axis]);
                }
            }
        }
        if (0..3).any(|axis| high[axis] - low[axis] < 1e-4) {
            notes.push(format!(
                "{name}: it is flat, without any thickness, so nothing is printed of it."
            ));
        }
    }
    notes
}

/// A file whose parts are one object, standing on the bed.
pub(crate) fn one_object(
    path: &Path,
    name: Option<String>,
    parts: Vec<edge_3mf::Part>,
    notes: Vec<String>,
) -> Opened {
    let object = edge_3mf::Object {
        id: 1,
        name,
        filament: None,
        parts,
        instances: vec![edge_3mf::Instance {
            transform: edge_mesh::Transform::IDENTITY,
            printable: true,
        }],
        kept: None,
    };
    several_objects(path, vec![object], notes)
}

/// A file of several objects, each standing on the bed.
pub(crate) fn several_objects(
    path: &Path,
    objects: Vec<edge_3mf::Object>,
    notes: Vec<String>,
) -> Opened {
    let mut project = Project {
        objects,
        plates: Vec::new(),
        settings: None,
        custom_gcode: Default::default(),
        kept: None,
    };
    let raised = stand_on_bed(&mut project);
    Opened {
        path: path.to_owned(),
        held: Held::Project {
            project: Box::new(project),
            plate: None,
        },
        notes,
        raised,
        look: None,
    }
}

/// Stands every object of a file that is no project of the reference's on
/// the bed by itself, as the reference does with a plain model
/// (Snapmaker_Orca.cpp l.2621, Model.cpp `ensure_on_bed`): all its copies
/// go up or down by what the first one needs. Answers how far each went.
pub(crate) fn stand_on_bed(project: &mut Project) -> Vec<f64> {
    (project.objects.iter_mut())
        .map(|object| {
            let stays = (object.kept.as_ref()).is_some_and(|kept| kept.keeps_height);
            match object.reach_up() {
                Some([low, _]) if low != 0.0 && !stays => {
                    raise(object, -low);
                    -low
                }
                _ => 0.0,
            }
        })
        .collect()
}

impl Opened {
    /// The file as the reference's window opens it (Plater.cpp l.16642,
    /// Model.cpp `ensure_on_bed`, `allow_negative_z`): an object of a project
    /// is stood on the bed when it hangs over it or lies wholly under it,
    /// and left where it is when it is sunk into it; one of several parts
    /// is only lifted out from under it, and one set to keep its height is
    /// left alone.
    pub fn as_window_opens_it(mut self) -> Self {
        if let Held::Project { project, .. } = &mut self.held {
            for object in &mut project.objects {
                let Some([low, high]) = object.reach_up() else {
                    continue;
                };
                let parts = (object.parts.iter())
                    .filter(|part| part.kind == PartKind::Normal)
                    .count();
                let up = match parts {
                    1 if low >= SINKING || high < 0.0 => -low,
                    1 => 0.0,
                    _ => (LEAST_OVER - high).max(0.0),
                };
                let stays = (object.kept.as_ref()).is_some_and(|kept| kept.keeps_height);
                if up != 0.0 && !stays {
                    raise(object, up);
                }
            }
        }
        self
    }

    /// The file as the reference adds its objects to a plate: each stood on
    /// the bed, but for one set to keep its height.
    pub fn as_added(mut self) -> Self {
        if let Held::Project { project, .. } = &mut self.held {
            stand_on_bed(project);
        }
        self
    }
}

/// How far under the bed an object still stands on it, in mm (Model.hpp
/// `SINKING_Z_THRESHOLD`).
pub(crate) const SINKING: f64 = -0.001;
/// How much of an object is left over the bed at the least when it is sunk,
/// in mm (`SINKING_MIN_Z_THRESHOLD`).
pub(crate) const LEAST_OVER: f64 = 0.05;

/// Moves all of an object's copies up by `up` mm.
pub(crate) fn raise(object: &mut edge_3mf::Object, up: f64) {
    for copy in &mut object.instances {
        copy.transform.rows[3][2] += up;
    }
}

/// The project without the copies of a plate that stand wholly off its bed,
/// beside it or under it, and what is said of them. The reference takes
/// them for outside what the printer reaches and prints the rest, without a
/// word (Model.cpp `ModelInstance::calc_print_volume_state`, BuildVolume.cpp
/// `object_state`). One that is partly on the bed stays, for the slice to
/// refuse. None when there are none.
fn without_strays(
    project: &Project,
    plate: Option<usize>,
    origin: Option<(f64, f64)>,
    bed: Option<Bed>,
) -> Option<(Project, Vec<String>)> {
    let copies: Vec<InstanceRef> = match plate {
        Some(plate) => project.plates[plate].instances.clone(),
        None => (project.objects.iter().enumerate())
            .flat_map(|(object, of)| {
                (0..of.instances.len()).map(move |instance| InstanceRef { object, instance })
            })
            .collect(),
    };
    let (x, y) = origin.unwrap_or((0.0, 0.0));
    let mut rest = None;
    // Of each object, how many of its copies on the plate are beside the
    // bed, under it, and there at all.
    let mut strays: std::collections::BTreeMap<usize, [usize; 3]> = Default::default();
    for InstanceRef { object, instance } in copies {
        let of = &project.objects[object];
        if !of.instances[instance].printable {
            continue;
        }
        let Some([mut low, mut high]) = of.reach_of(instance) else {
            continue;
        };
        for corner in [&mut low, &mut high] {
            corner[0] -= x;
            corner[1] -= y;
        }
        let count = strays.entry(object).or_default();
        count[2] += 1;
        let off = if high[2] <= 0.0 {
            1
        } else if bed.is_some_and(|bed| bed.clear_of(&[low, high])) {
            0
        } else {
            continue;
        };
        count[off] += 1;
        let rest = rest.get_or_insert_with(|| project.clone());
        rest.objects[object].instances[instance].printable = false;
    }
    let mut notes = Vec::new();
    for (object, [beside, under, all]) in strays {
        let name = project.objects[object].name.as_deref().unwrap_or_default();
        for (count, place) in [(beside, "off the bed"), (under, "under the bed")] {
            match (count, all) {
                (0, _) => {}
                (_, 1) => notes.push(format!(
                    "object \"{name}\" stands wholly {place}, so it is left out of the print"
                )),
                _ => notes.push(format!(
                    "object \"{name}\": {count} of its {all} copies {} wholly {place}, so nothing is printed there",
                    if count == 1 { "stands" } else { "stand" }
                )),
            }
        }
    }
    rest.map(|rest| (rest, notes))
}

/// The position of plate `plate` in a project, the first plate when left
/// out; none for a project without plates.
pub(crate) fn plate_of(
    path: &Path,
    project: &Project,
    plate: Option<u32>,
) -> Result<Option<usize>, Failure> {
    Ok(match plate {
        Some(id) => Some(project.plate_index(id).ok_or_else(|| {
            let ids: Vec<String> = project
                .plates
                .iter()
                .map(|plate| plate.id.to_string())
                .collect();
            match ids.as_slice() {
                [] => format!(
                    "{}: no plate {id}; the file defines no plates",
                    path.display()
                ),
                _ => format!(
                    "{}: no plate {id}; it has plates {}",
                    path.display(),
                    ids.join(", ")
                ),
            }
        })?),
        None => project.plate_index(1),
    })
}

impl Opened {
    /// The file it was read from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The number of the plate taken and how many the project has; none
    /// for a bare model or a project without plates.
    pub fn plate(&self) -> Option<(u32, usize)> {
        match &self.held {
            Held::Project {
                project,
                plate: Some(index),
            } => Some((project.plates[*index].id, project.plates.len())),
            _ => None,
        }
    }

    /// The numbers of the project's plates, in order; empty for a bare model.
    pub fn plates(&self) -> Vec<u32> {
        match &self.held {
            Held::Project { project, .. } => project.plates.iter().map(|plate| plate.id).collect(),
            Held::Model(_) => Vec::new(),
        }
    }

    /// The filaments what is to be sliced prints in, by number from 1, in
    /// order.
    pub fn filaments(&self) -> Vec<usize> {
        match &self.held {
            Held::Model(_) => vec![1],
            Held::Project { project, plate } => filaments_on(project, *plate),
        }
    }

    /// Every plate of a project, in order, with what is on it: for
    /// listing the plates before one is taken. Empty for a bare model and
    /// for a project that defines no plates.
    pub fn plate_list(&self) -> Vec<PlateInfo> {
        let Held::Project { project, .. } = &self.held else {
            return Vec::new();
        };
        project
            .plates
            .iter()
            .enumerate()
            .map(|(index, plate)| PlateInfo {
                id: plate.id,
                name: plate.name.clone(),
                filaments: filaments_on(project, Some(index)),
                objects: plate
                    .instances
                    .iter()
                    .map(|at| (&project.objects[at.object], at.instance))
                    .filter(|(object, instance)| object.instances[*instance].printable)
                    .map(|(object, _)| object.name.clone().unwrap_or_default())
                    .collect(),
            })
            .collect()
    }

    /// What of the file does not fit together, in words for a person.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// The settings a project was saved with.
    pub fn settings(&self) -> Option<&Settings> {
        match &self.held {
            Held::Project { project, .. } => project.settings.as_ref(),
            Held::Model(_) => None,
        }
    }

    /// Everything on the plate, moved to where it sits on the bed. What
    /// stands wholly off the bed the project has is left out; for another
    /// printer's, see [`Opened::place_for`].
    pub fn place(self) -> Result<Loaded, Failure> {
        self.place_for(&Chosen::default(), &Overrides::default())
    }

    /// [`Opened::place`] on the bed of the printer it is sliced for.
    pub fn place_for(self, chosen: &Chosen, overrides: &Overrides) -> Result<Loaded, Failure> {
        let path = self.path;
        match self.held {
            Held::Model(solid) => lone(&path, solid),
            Held::Project { project, plate } => {
                let origin = plate
                    .map(|index| {
                        plate_origin(index, project.plates.len(), project.settings.as_ref())
                            .ok_or_else(|| unplaced(&path, project.plates[index].id))
                    })
                    .transpose()?;
                let settings = project.settings.clone();
                let bed = chosen.bed(overrides, settings.as_ref());
                placed(&path, &project, plate, origin, settings, bed)
            }
        }
    }
}

/// What is said of a plate whose place among the others cannot be found.
pub(crate) fn unplaced(path: &Path, id: u32) -> Failure {
    format!(
        "{}: plate {id} cannot be placed: the project does not give the bed's size",
        path.display(),
    )
    .into()
}

/// A bare model as what to slice: one body, in the first filament, where
/// the file has it. Slicing puts it in the middle of the bed.
pub(crate) fn lone(path: &Path, solid: Mesh) -> Result<Loaded, Failure> {
    let bodies = vec![Body {
        solid,
        negative: None,
        filament: 1,
        given: false,
        of_object: None,
        part: None,
        object: None,
        cut: None,
        negative_cut: None,
    }];
    let bounds = bounds_of(path, &bodies)?;
    Ok(Loaded {
        bodies,
        painted: Vec::new(),
        fuzzy_painted: Vec::new(),
        settings: None,
        unread: Vec::new(),
        objects: Vec::new(),
        middles: Vec::new(),
        sizes: Vec::new(),
        turns: Vec::new(),
        // One copy, named as the file is.
        labels: vec![InstanceLabel {
            object: 0,
            copy: 0,
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            identify: 1,
        }],
        brim_ears: Vec::new(),
        parts: Vec::new(),
        plate: 0,
        first_layer_sequence: Vec::new(),
        plate_name: String::new(),
        plate_settings: Settings::default(),
        bounds,
        placed: false,
        lone: true,
        on_bed: false,
        custom_gcode: None,
        own: Vec::new(),
        pictures: Default::default(),
    })
}

/// What stands on a project's plate (or all of the project for no plate)
/// as what to slice, measured from `origin`, which is where the plate
/// stands in the project's own coordinates. `bed` is the one it is sliced
/// for, when that is known.
pub(crate) fn placed(
    path: &Path,
    project: &Project,
    plate: Option<usize>,
    origin: Option<(f64, f64)>,
    settings: Option<Settings>,
    bed: Option<Bed>,
) -> Result<Loaded, Failure> {
    let rest = without_strays(project, plate, origin, bed);
    let (project, strays) = match &rest {
        Some((rest, notes)) => (rest, notes.as_slice()),
        None => (project, &[][..]),
    };
    let first_layer_sequence = plate
        .map(|index| project.plates[index].first_layer_sequence.clone())
        .unwrap_or_default();
    // The objects that set something for themselves are sliced part by
    // part; the rest as they always were.
    let pictured = has_picture_row(project);
    let mut bodies = project.bodies_where(plate, |object| !pictured && !sets_own(object));
    let (mut own, own_bodies) = own_objects(project, plate);
    bodies.extend(own_bodies);
    let mut painted = project.painted(plate);
    let mut fuzzy_painted = project.fuzzy_painted(plate);
    let mut objects = project.instance_meshes(plate);
    let mut middles = project.instance_middles(plate);
    let mut parts = project.instance_parts(plate);
    // One off the bed is none: its object was turned or lifted after it
    // was put there (Brim.cpp `make_brim_ears`, which has it exactly on
    // the bed or below; what arithmetic leaves over is let pass here).
    let (left, front) = origin.unwrap_or((0.0, 0.0));
    let brim_ears = (project.instance_brim_ears(plate).into_iter())
        .map(|ears| {
            (ears.into_iter())
                .filter(|([_, _, z], _)| *z <= 0.01)
                .map(|([x, y, _], radius)| edge_adhesion::Ear {
                    at: edge_geom::Point2::from_mm(x - left, y - front),
                    radius,
                })
                .collect()
        })
        .collect();
    let identify = edge_3mf::identify_numbers(project);
    let labels = (project.instance_places(plate).into_iter())
        .map(|at| InstanceLabel {
            object: at.object,
            copy: at.instance,
            name: (project.objects[at.object].name.clone()).unwrap_or_default(),
            identify: identify
                .get(&(at.object, at.instance))
                .copied()
                .unwrap_or(0),
        })
        .collect();
    if let Some((x, y)) = origin {
        // The ears are measured from it already.
        Standing {
            bodies: &mut bodies,
            painted: &mut painted,
            fuzzy_painted: &mut fuzzy_painted,
            objects: &mut objects,
            middles: &mut middles,
            brim_ears: &mut [],
            parts: &mut parts,
            own: &mut own,
        }
        .shift(-x, -y);
    }
    let bounds = bounds_of(path, &bodies).map_err(|error| -> Failure {
        match strays {
            [] => error,
            _ => format!("{error}: {}", strays.join("; ")).into(),
        }
    })?;
    let mut unread = unread_on_objects(project, plate);
    unread.extend(unprinted_paint(project, plate));
    unread.extend_from_slice(strays);
    Ok(Loaded {
        bodies,
        painted,
        fuzzy_painted,
        settings,
        unread,
        objects,
        middles,
        sizes: project.instance_sizes(plate),
        turns: project.instance_turns(plate),
        labels,
        brim_ears,
        parts,
        plate: plate.unwrap_or(0),
        first_layer_sequence,
        plate_name: plate.map_or(String::new(), |index| project.plates[index].name.clone()),
        plate_settings: plate
            .map(|index| plate_settings(project.plates[index].kept.as_deref()))
            .unwrap_or_default(),
        bounds,
        placed: false,
        lone: false,
        on_bed: true,
        // Plate 1's for a project without plates, as the reference reads it.
        custom_gcode: project
            .custom_gcode
            .get(&plate.map_or(1, |index| project.plates[index].id))
            .cloned(),
        own,
        pictures: project.pictures(),
    })
}

/// The bed types a plate may name, as the reference keys them (PrintConfig.cpp
/// `s_keys_map_BedType`), but "Default Plate", which is the project's.
pub(crate) const BED_TYPES: [&str; 7] = [
    "Cool Plate",
    "Engineering Plate",
    "High Temp Plate",
    "Textured PEI Plate",
    "Textured Cool Plate",
    "Graphic Effect Plate",
    "Supertack Plate",
];

/// What a plate sets for itself over the project's settings, as its file
/// keeps it (`Metadata/model_settings.config`, read as bbs_3mf.cpp
/// `_BBS_3MF_Importer` reads a plate's metadata into its config), under the
/// settings' own names: `curr_bed_type`, `print_sequence`, `spiral_mode`,
/// `other_layers_print_sequence` with `other_layers_print_sequence_nums`.
/// The first layer's order is apart ([`Loaded::first_layer_sequence`]). A
/// value the reference would not read is left out.
pub(crate) fn plate_config(kept: Option<&PlateKept>) -> Vec<(&'static str, String)> {
    let Some(kept) = kept else {
        return Vec::new();
    };
    let mut config = Vec::new();
    if let Some(bed) = kept.value("bed_type").filter(|bed| BED_TYPES.contains(bed)) {
        config.push(("curr_bed_type", bed.to_owned()));
    }
    if let Some(sequence) = kept
        .value("print_sequence")
        .filter(|sequence| matches!(*sequence, "by layer" | "by object"))
    {
        config.push(("print_sequence", sequence.to_owned()));
    }
    match kept.value("spiral_mode") {
        Some("true" | "1") => config.push(("spiral_mode", "1".into())),
        Some("false" | "0") => config.push(("spiral_mode", "0".into())),
        _ => {}
    }
    // Where the plate's skirt starts, taken where it is an angle: the number
    // the value starts with (bbs_3mf.cpp, `string_to_double_decimal_point`).
    if let Some(angle) = kept
        .value("skirt_start_angle")
        .and_then(leading_number)
        .filter(|angle| (-180.0..=180.0).contains(angle))
    {
        config.push(("skirt_start_angle", angle.to_string()));
    }
    // A plate grouped by hand keeps its own map of filaments to nozzles;
    // the automatic modes are worked out again (bbs_3mf.cpp: only
    // "Manual" is read, and `filament_maps` only after it, in filament
    // order, a value below 1 or not a number read as 1).
    if kept.value("filament_map_mode") == Some("Manual") {
        config.push(("filament_map_mode", "Manual".to_owned()));
        if let Some(maps) = kept.value("filament_maps") {
            let maps: Vec<String> = (maps.split([' ', ',']))
                .filter(|token| !token.is_empty())
                .map(|token| token.parse::<i64>().unwrap_or(1).max(1).to_string())
                .collect();
            config.push(("filament_map", maps.join(" ")));
        }
    }
    // Both or neither, as the reference writes them.
    if let (Some(sequence), Some(count)) = (
        kept.value("other_layers_print_sequence"),
        kept.value("other_layers_print_sequence_nums"),
    ) {
        config.push(("other_layers_print_sequence", sequence.trim().to_owned()));
        config.push(("other_layers_print_sequence_nums", count.trim().to_owned()));
    }
    config
}

/// The number a text starts with, if it starts with one.
fn leading_number(text: &str) -> Option<f64> {
    let text = text.trim_start();
    (1..=text.len())
        .rev()
        .filter_map(|end| text.get(..end))
        .find_map(|start| start.parse::<f64>().ok())
        .filter(|number| number.is_finite())
}

/// [`plate_config`] as settings to lay over a slice's.
pub(crate) fn plate_settings(kept: Option<&PlateKept>) -> Settings {
    let mut settings = Settings::default();
    for (key, value) in plate_config(kept) {
        let value = if key == "other_layers_print_sequence" || key == "filament_map" {
            Value::Many(value.split_whitespace().map(str::to_owned).collect())
        } else {
            Value::One(value)
        };
        settings.insert(key, value);
    }
    settings
}

/// The least and greatest corners of everything to slice.
fn bounds_of(path: &Path, bodies: &[Body]) -> Result<([f32; 3], [f32; 3]), Failure> {
    bodies
        .iter()
        .filter_map(|body| body.solid.bounds())
        .reduce(|(lo, hi), (min, max)| {
            (
                std::array::from_fn(|i| lo[i].min(min[i])),
                std::array::from_fn(|i| hi[i].max(max[i])),
            )
        })
        .ok_or_else(|| format!("{}: nothing printable to slice", path.display()).into())
}

/// Moves bodies across the bed by `(x, y)` mm; what of them is given as
/// the reference cuts it by as many whole units, cut off toward zero, as
/// the reference moves a copy's shift (`scaled`).
pub(crate) fn shift(bodies: &mut [Body], x: f64, y: f64) {
    let by = [edge_3mf::new_scale(x), edge_3mf::new_scale(y)];
    for cut in
        (bodies.iter_mut()).flat_map(|body| body.cut.iter_mut().chain(body.negative_cut.as_mut()))
    {
        cut.shift[0] += by[0];
        cut.shift[1] += by[1];
    }
    let meshes = bodies
        .iter_mut()
        .flat_map(|body| std::iter::once(&mut body.solid).chain(body.negative.as_mut()));
    shift_meshes(meshes, x, y);
}

/// All of a plate that has a place on the bed.
pub(crate) struct Standing<'a> {
    pub bodies: &'a mut [Body],
    pub painted: &'a mut [Painted],
    pub fuzzy_painted: &'a mut [Painted],
    pub objects: &'a mut [Mesh],
    pub middles: &'a mut [[i64; 2]],
    pub brim_ears: &'a mut [Vec<edge_adhesion::Ear>],
    pub parts: &'a mut [InstanceParts],
    pub own: &'a mut [OwnObject],
}

impl Standing<'_> {
    /// Moves all of it across the bed by `(x, y)` mm: the models with what
    /// is painted on them and cut out of them. The shifts of what is given
    /// as the reference cuts it, and the middles, move by whole units, as
    /// it takes a plate's origin off a shift (Print.cpp
    /// `PrintInstance::shift_without_plate_offset`).
    pub(crate) fn shift(self, x: f64, y: f64) {
        shift(self.bodies, x, y);
        let by = [edge_3mf::new_scale(x), edge_3mf::new_scale(y)];
        let volumes = (self.own.iter_mut()).flat_map(|object| {
            (object
                .volumes
                .iter_mut()
                .filter_map(|volume| volume.cut.as_mut()))
            .chain(object.support_paint_cut.iter_mut().map(|(_, cut)| cut))
        });
        let coloured = (self.painted.iter_mut().chain(self.fuzzy_painted.iter_mut()))
            .flat_map(|object| object.part_cuts.iter_mut().chain(&mut object.negative_cut));
        for at in (volumes.chain(coloured).map(|cut| &mut cut.shift)).chain(self.middles) {
            at[0] += by[0];
            at[1] += by[1];
        }
        for ear in self.brim_ears.iter_mut().flatten() {
            ear.at.x += by[0];
            ear.at.y += by[1];
        }
        shift_meshes(self.objects.iter_mut(), x, y);
        for object in self.parts {
            let helpers = object.helpers.iter_mut().map(|(_, mesh)| mesh);
            shift_meshes(object.parts.iter_mut().chain(helpers), x, y);
            shift_triangles(
                object.enforcers.iter_mut().chain(&mut object.blockers),
                x,
                y,
            );
        }
        for object in self.own {
            for at in (object.volumes.iter_mut()).filter_map(|volume| volume.placed.as_mut()) {
                at.to_plate[0][3] += x;
                at.to_plate[1][3] += y;
            }
            let volumes = object.volumes.iter_mut().map(|volume| &mut volume.mesh);
            shift_meshes(volumes.chain([&mut object.solid]), x, y);
            shift_triangles(object.support_paint.iter_mut().map(|(at, _)| at), x, y);
            shift_triangles(object.support_marks.iter_mut().map(|(at, ..)| at), x, y);
        }
        for object in self.painted.iter_mut().chain(self.fuzzy_painted) {
            shift_meshes(object.parts.iter_mut().chain(&mut object.negative), x, y);
            let facets = object.facets.iter_mut().map(|facet| &mut facet.corners);
            shift_triangles(facets, x, y);
        }
    }
}

/// The middle of the copy `at` across the bed, in mm: as the plate has it
/// in `middles`, else that of its model.
pub(crate) fn middle_of(middles: &[[i64; 2]], at: usize, mesh: &Mesh) -> Option<[f64; 2]> {
    if let Some(middle) = middles.get(at) {
        return Some(middle.map(|units| units as f64 / 1e6));
    }
    let (lo, hi) = mesh.bounds()?;
    Some([0, 1].map(|c| (f64::from(lo[c]) + f64::from(hi[c])) / 2.0))
}

impl Standing<'_> {
    /// Makes every copy larger, across the bed about its own middle, which
    /// stays where it is, and upwards about the bed (Geometry.cpp
    /// `get_matrix_with_applied_shrinkage_compensation`): the models with
    /// what is painted on them, cut out of them and set for heights of
    /// them. `bare` is the middle of a model that is no object's.
    pub(crate) fn stretch(self, by: &crate::shrinkage::Stretch, bare: [f64; 2]) {
        let crate::shrinkage::Stretch { across, up } = *by;
        let middles: Vec<[f64; 2]> = (self.objects.iter().enumerate())
            .map(|(at, mesh)| middle_of(self.middles, at, mesh).unwrap_or(bare))
            .collect();
        let of = |object: Option<usize>| {
            (object.and_then(|at| middles.get(at)).copied()).unwrap_or(bare)
        };
        let corner = |corner: &mut [f32; 3], middle: [f64; 2]| {
            for c in 0..2 {
                corner[c] = (middle[c] + (f64::from(corner[c]) - middle[c]) * across) as f32;
            }
            corner[2] = (f64::from(corner[2]) * up) as f32;
        };
        let meshes = |meshes: &mut dyn Iterator<Item = &mut Mesh>, middle: [f64; 2]| {
            for vertex in meshes.flat_map(|mesh| &mut mesh.vertices) {
                corner(vertex, middle);
            }
        };
        let triangles = |triangles: &mut dyn Iterator<Item = &mut edge_mesh::Triangle>,
                         middle: [f64; 2]| {
            for vertex in triangles.flatten() {
                corner(vertex, middle);
            }
        };
        for body in self.bodies {
            let middle = of(body.object);
            let solids = std::iter::once(&mut body.solid).chain(body.negative.as_mut());
            meshes(&mut { solids }, middle);
            for cut in body.cut.iter_mut().chain(&mut body.negative_cut) {
                cut.stretch(across, up);
            }
        }
        for (at, mesh) in self.objects.iter_mut().enumerate() {
            meshes(&mut std::iter::once(mesh), of(Some(at)));
        }
        for (at, ears) in self.brim_ears.iter_mut().enumerate() {
            let middle = of(Some(at)).map(|mm| mm * 1e6);
            for ear in ears {
                let moved =
                    |at: i64, middle: f64| (middle + (at as f64 - middle) * across).round() as i64;
                ear.at.x = moved(ear.at.x, middle[0]);
                ear.at.y = moved(ear.at.y, middle[1]);
            }
        }
        for (at, object) in self.parts.iter_mut().enumerate() {
            let middle = of(Some(at));
            object.surface.stretch(across, up);
            let helpers = object.helpers.iter_mut().map(|(_, mesh)| mesh);
            meshes(&mut object.parts.iter_mut().chain(helpers), middle);
            let seams = object.enforcers.iter_mut().chain(&mut object.blockers);
            triangles(&mut { seams }, middle);
        }
        for object in self.own {
            let middle = of(Some(object.object));
            for at in (object.volumes.iter_mut()).filter_map(|volume| volume.placed.as_mut()) {
                at.stretch(across, up, middle);
            }
            let volumes = object.volumes.iter_mut().map(|volume| &mut volume.mesh);
            meshes(&mut volumes.chain([&mut object.solid]), middle);
            let volumes = object.volumes.iter_mut().filter_map(|own| own.cut.as_mut());
            let painted = object.support_paint_cut.iter_mut().map(|(_, cut)| cut);
            for cut in volumes.chain(painted) {
                cut.stretch(across, up);
            }
            triangles(
                &mut object.support_paint.iter_mut().map(|(at, _)| at),
                middle,
            );
            triangles(
                &mut object.support_marks.iter_mut().map(|(at, ..)| at),
                middle,
            );
            // Heights are the model's (Slicing.cpp `generate_object_layers`,
            // PrintApply.cpp `LayerRanges::assign`); how thick the layers
            // are is not.
            for range in &mut object.ranges {
                range.min_z *= up;
                range.max_z *= up;
            }
            for height in object
                .layer_height_profile
                .iter_mut()
                .flat_map(|own| own.iter_mut().step_by(2))
            {
                *height *= up;
            }
        }
        for object in self.painted.iter_mut().chain(self.fuzzy_painted) {
            let middle = of(object.object);
            meshes(
                &mut object.parts.iter_mut().chain(&mut object.negative),
                middle,
            );
            triangles(
                &mut object.facets.iter_mut().map(|facet| &mut facet.corners),
                middle,
            );
            for cut in object.part_cuts.iter_mut().chain(&mut object.negative_cut) {
                cut.stretch(across, up);
            }
        }
    }
}

fn shift_triangles<'a>(
    triangles: impl Iterator<Item = &'a mut edge_mesh::Triangle>,
    x: f64,
    y: f64,
) {
    for corner in triangles.flatten() {
        corner[0] = (f64::from(corner[0]) + x) as f32;
        corner[1] = (f64::from(corner[1]) + y) as f32;
    }
}

fn shift_meshes<'a>(meshes: impl Iterator<Item = &'a mut Mesh>, x: f64, y: f64) {
    for mesh in meshes {
        for vertex in &mut mesh.vertices {
            vertex[0] = (f64::from(vertex[0]) + x) as f32;
            vertex[1] = (f64::from(vertex[1]) + y) as f32;
        }
    }
}

/// Where plate `index` of `count` sits in a project's own coordinates. The
/// plates are laid out in a grid a fifth of a bed apart, rows running
/// towards -Y (PartPlate.cpp `compute_origin`); a part's position on its
/// plate, which is what the printer needs, is measured from here. The bed
/// size is the project's own `printable_area`, whole millimetres as the
/// reference takes it.
pub(crate) fn plate_origin(
    index: usize,
    count: usize,
    settings: Option<&Settings>,
) -> Option<(f64, f64)> {
    if index == 0 {
        return Some((0.0, 0.0));
    }
    let [min_x, min_y, max_x, max_y] = PrintSettings::from_settings(settings?).ok()?.bed?;
    let (width, depth) = ((max_x - min_x).trunc(), (max_y - min_y).trunc());
    Some(crate::scene::plate_position(index, count, width, depth))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers as the reference reads them: 45 and "90abc" start the
    /// skirt elsewhere, 200 and a word leave it where it was.
    #[test]
    fn a_plate_has_a_skirt_start_of_its_own() {
        let angle = |text: &str| {
            let kept = PlateKept::fresh(1, &[]).with("skirt_start_angle", Some(text));
            let settings = plate_settings(Some(&kept));
            settings.text("skirt_start_angle").map(str::to_owned)
        };
        for (text, read) in [
            ("45", "45"),
            ("-180", "-180"),
            ("12.5", "12.5"),
            ("90abc", "90"),
        ] {
            assert_eq!(angle(text).as_deref(), Some(read), "{text}");
        }
        for text in ["200", "-180.5", "corner", "", "nan"] {
            assert_eq!(angle(text), None, "{text}");
        }
    }

    #[test]
    fn plates_are_laid_out_in_a_grid_running_back_along_y() {
        let settings = Settings::from_json(
            r#"{"printable_area": ["0.5x1", "270.5x1", "270.5x271", "0.5x271"]}"#,
        )
        .unwrap();
        let origin = |index, count| plate_origin(index, count, Some(&settings));
        // A 270 x 270 mm bed, plates a fifth of a bed apart.
        assert_eq!(origin(0, 3), Some((0.0, 0.0)));
        assert_eq!(origin(1, 3), Some((324.0, 0.0)));
        // Three plates make two columns, so the third starts a new row.
        assert_eq!(origin(2, 3), Some((0.0, -324.0)));
        assert_eq!(origin(4, 9), Some((324.0, -324.0)));
        // The first plate needs no bed size; any other does.
        assert_eq!(plate_origin(0, 2, None), Some((0.0, 0.0)));
        assert_eq!(plate_origin(1, 2, None), None);
        assert_eq!(plate_origin(1, 2, Some(&Settings::default())), None);
    }

    #[test]
    fn what_is_cut_out_of_each_object_stands_where_the_object_does() {
        use edge_3mf::{Instance, InstanceRef, Object, Part, PartKind, Plate};
        use edge_mesh::Transform;
        use std::sync::Arc;
        let cube = |min: [f32; 3], max: [f32; 3]| {
            Arc::new(Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
                min, max,
            )))
        };
        let part = |kind, mesh| Part {
            kept: None,
            name: None,
            kind,
            filament: 1,
            own_filament: None,
            mesh,
            paint: None,
            seam: None,
            transform: Transform::IDENTITY,
            decoration: false,
            text: None,
            svg: None,
        };
        let at = |x, y| Instance {
            transform: Transform::translation([x, y, 0.0]),
            printable: true,
        };
        // A box with a hole cut in it, and a plain one.
        let project = Project {
            kept: None,
            custom_gcode: Default::default(),
            objects: vec![
                Object {
                    kept: None,
                    id: 1,
                    name: None,
                    filament: None,
                    parts: vec![
                        part(PartKind::Normal, cube([0.0; 3], [10.0; 3])),
                        part(PartKind::Negative, cube([2.0; 3], [4.0; 3])),
                    ],
                    instances: vec![at(100.0, 50.0)],
                },
                Object {
                    kept: None,
                    id: 2,
                    name: None,
                    filament: None,
                    parts: vec![part(PartKind::Normal, cube([0.0; 3], [5.0; 3]))],
                    instances: vec![at(130.0, 50.0)],
                },
            ],
            plates: vec![Plate {
                kept: None,
                id: 1,
                name: String::new(),
                first_layer_sequence: Vec::new(),
                instances: vec![
                    InstanceRef {
                        object: 0,
                        instance: 0,
                    },
                    InstanceRef {
                        object: 1,
                        instance: 0,
                    },
                ],
            }],
            settings: None,
        };
        let loaded = placed(
            Path::new("cut.3mf"),
            &project,
            Some(0),
            Some((80.0, 40.0)),
            None,
            None,
        )
        .unwrap();
        assert_eq!(loaded.objects.len(), 2);
        assert_eq!(loaded.parts.len(), 2);
        assert_eq!(
            loaded.objects[0].bounds(),
            Some(([20.0, 10.0, 0.0], [30.0, 20.0, 10.0]))
        );
        // What is cut out of an object is with its surface, in the
        // object's own frame.
        let cut = &loaded.parts[0].surface.cut;
        assert_eq!(cut.bounds(), Some(([2.0; 3], [4.0; 3])));
        assert!(loaded.parts[1].surface.cut.triangles.is_empty());
    }

    #[test]
    fn shifting_moves_solid_and_negative_parts_together() {
        let cube = edge_mesh::Mesh::from_triangle_soup(edge_mesh::primitives::cuboid(
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
        ));
        let mut bodies = [Body {
            solid: cube.clone(),
            negative: Some(cube),
            filament: 1,
            given: true,
            of_object: None,
            part: None,
            object: None,
            cut: None,
            negative_cut: None,
        }];
        shift(&mut bodies, 10.0, -5.0);
        for mesh in [&bodies[0].solid, bodies[0].negative.as_ref().unwrap()] {
            let (min, max) = mesh.bounds().unwrap();
            assert_eq!((min, max), ([10.0, -5.0, 0.0], [11.0, -4.0, 1.0]));
        }
    }
}
