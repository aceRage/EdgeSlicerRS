//! Reads 3MF projects: core 3MF geometry, plus the Bambu/Orca additions the
//! reference slicer writes (parts split across model files, part roles,
//! plates, and the project's settings).
//!
//! Colours painted onto triangles are read ([`Project::painted`]).
//!
//! Not read yet: painted supports and seams, per-object setting overrides,
//! and everything about a plate except which instances are on it.

mod airbrush;
mod amf;
mod bambu;
mod custom_gcode;
mod glance;
mod height_pattern;
mod inline;
mod inside;
mod kept;
mod model;
mod model_settings;
mod own;
mod package;
mod paint;
mod placement;
mod print_history;
pub use print_history::{PRINT_HISTORY, PrintAction, PrintEntry, PrintHistory, fingerprint};
mod resin;
pub use placement::{Placement, Surface, lone_cut, placement};
mod recipe;
mod sent;
mod sliced;
mod svg;
mod text;
mod texture;
mod tower_flush;
pub use tower_flush::{FLUSH_VOLUMES, zero_flush_volumes};
mod write;
mod xml;

use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read, Seek},
    path::Path,
    sync::Arc,
};

use edge_config::Settings;
use edge_mesh::{Mesh, SlicingMesh, Transform};
use rayon::prelude::*;

pub use amf::{Amf, AmfError, load as load_amf};
pub use bambu::write_bambu;
pub use custom_gcode::{CustomGcode, CustomItem, CustomKind, CustomMode};
pub use edge_outline::recipe::Recipe as ImageRecipe;
pub use glance::{Glance, Label, cover_of, glance, glance_of, label, label_of};
pub use height_pattern::{Band, Gap, GapUse, HeightPattern};
pub use inline::{
    INLINE_CODES, InlineAnchor, InlineShape, InlineSource, MAX_INLINE_SHAPES, MAX_INLINE_USES,
    add_inline, inline_entry_name, inline_from_json, inline_text_name, inline_to_json,
    is_inline_code,
};
pub use inside::{InsidePreset, InsideUnread, inside_entries};
pub use kept::{
    Converted, CutConnectorInfo, CutId, Entry, Extras, Kept, LayerRange, Left, MeshStat,
    ObjectKept, PartKept, PlateKept, Source, SourceUnit,
};
use model::{ModelFile, RawObject, Shape};
use model_settings::{ByComponent, ModelSettings, ObjectSettings};
use package::Package;
pub use paint::{Facet, PaintKind, SeamFacet, SeamPaint, SupportMark, SupportPaint};
pub use recipe::{
    CutRecipe, RECIPE_VERSION, RecipeConnector, RecipeDrawn, RecipeGroove, RecipeKind, RecipeSheet,
    mesh_blob, mesh_of_blob, sha256,
};
pub use sent::{SentFile, SentObject, SentPlate, sent_file};
pub use sliced::{
    ObjectBox, Pictures, PlateBoxes, SliceFilament, SliceInfo, SliceNozzle, SlicedFile,
    SlicedPlate, gcode_md5, plate_gcodes,
};
pub use svg::SvgVolume;
pub use text::{
    DescriptorType, EmbossBend, EmbossShape, HorizontalAlign, TextConfiguration, TextVolume,
    VerticalAlign, g17,
};
pub use texture::{TextureLayer, Textures};
pub use write::{
    Layout, PRICING, REFERENCE_VERSION, SECRETS, Save, Written, identify_numbers, losses,
    own_settings_text, settings_text, write, write_as, write_sliced, write_sliced_to, write_to,
    write_to_as,
};
use xml::malformed;

const DEFAULT_MODEL_PART: &str = "3D/3dmodel.model";
const MODEL_SETTINGS_PART: &str = "Metadata/model_settings.config";
const PROJECT_SETTINGS_PART: &str = "Metadata/project_settings.config";
/// Components may nest; this bounds the recursion and catches cycles.
const MAX_COMPONENT_DEPTH: usize = 16;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot read 3MF: {0}")]
    Io(#[from] io::Error),
    #[error("not a 3MF package: {0}")]
    Archive(String),
    #[error("3MF has no {0}")]
    Missing(String),
    #[error("3MF part {part} is malformed: {reason}")]
    Malformed { part: String, reason: String },
}

#[derive(Clone, Debug)]
pub struct Project {
    pub objects: Vec<Object>,
    /// Empty for 3MF files written by tools that have no notion of plates.
    pub plates: Vec<Plate>,
    /// The full settings the project was saved with, when it carries them.
    pub settings: Option<Settings>,
    /// The G-code set at layers (pauses, custom G-code, filament
    /// changes), by plate number, as the reference keeps them
    /// (`Model::plates_custom_gcodes`): a plate may have an entry with no
    /// items, which is written as one. A project without plates has its
    /// items under plate 1, as the reference reads them.
    pub custom_gcode: std::collections::BTreeMap<u32, CustomGcode>,
    /// What the file holds beyond all this, kept to be written back; none
    /// for a project that was not read from a file.
    pub kept: Option<Arc<Kept>>,
}

#[derive(Clone, Debug)]
pub struct Object {
    /// The object's id in the 3MF, which plates and settings refer to.
    pub id: u32,
    pub name: Option<String>,
    /// The filament the object itself was given (its `extruder`), counting
    /// from 1, when it was: its parts without one of their own print in
    /// it, and in filament 1 when it has none.
    pub filament: Option<usize>,
    pub parts: Vec<Part>,
    pub instances: Vec<Instance>,
    /// What the file holds of it beyond this, kept to be written back.
    pub kept: Option<Arc<ObjectKept>>,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub name: Option<String>,
    pub kind: PartKind,
    /// Which filament the part is printed in, counting from 1: its own
    /// choice, or else its object's, or else the first.
    pub filament: usize,
    /// The filament the part was given itself (its own `extruder`), when
    /// it was; without one it follows its object (the reference's
    /// "default"), and `filament` is the object's.
    pub own_filament: Option<usize>,
    /// Shared between parts and objects that reuse the same geometry.
    pub mesh: Arc<Mesh>,
    /// The mesh's triangles as painted for filaments, cut up where the
    /// paint cuts them, when any of them is painted.
    pub paint: Option<Arc<Vec<Facet>>>,
    /// The pieces of the mesh's triangles painted to have seams or to
    /// keep them off, when any are.
    pub seam: Option<Arc<Vec<SeamFacet>>>,
    /// Places the mesh in its object's coordinates.
    pub transform: Transform,
    /// Whether the part is embossed text or an embossed picture, which
    /// decorates a surface rather than being a piece of the object.
    pub decoration: bool,
    /// What text the part is and how it was made, when it is text
    /// (`ModelVolume::text_configuration` with its `emboss_shape`).
    pub text: Option<Arc<TextVolume>>,
    /// The drawing the part is made of, when it is one that is not text
    /// (`ModelVolume::is_svg`).
    pub svg: Option<Arc<SvgVolume>>,
    /// What the file holds of it beyond this (its settings, what its
    /// triangles carry, what it was read as), kept to be written back:
    /// see [`Part::settings`].
    pub kept: Option<Arc<PartKept>>,
}

impl Object {
    /// The object's own settings as its file carries them
    /// ([`ObjectKept::settings`]); none for an object no file held.
    pub fn settings(&self) -> Vec<(String, String)> {
        self.kept
            .as_deref()
            .map(ObjectKept::settings)
            .unwrap_or_default()
    }

    /// The object's height ranges ([`ObjectKept::layer_ranges`]).
    pub fn layer_ranges(&self) -> Vec<LayerRange> {
        self.kept
            .as_deref()
            .map(ObjectKept::layer_ranges)
            .unwrap_or_default()
    }

    /// The object's variable layer height profile
    /// ([`ObjectKept::layer_height_profile`]).
    pub fn layer_height_profile(&self) -> Option<Vec<f64>> {
        self.kept.as_deref()?.layer_height_profile()
    }

    /// Gives the object a layer height profile, or takes it away
    /// ([`ObjectKept::with_layer_height_profile`]).
    pub fn set_layer_height_profile(&mut self, profile: Option<&[f64]>) {
        if profile.is_none() && self.kept.is_none() {
            return;
        }
        let kept = self.kept.as_deref().cloned().unwrap_or_default();
        self.kept = Some(Arc::new(kept.with_layer_height_profile(profile)));
    }
}

impl Part {
    /// The part placed where `instance` puts its object, in world
    /// coordinates.
    pub fn placed(&self, instance: &Instance) -> Mesh {
        let mut mesh = Mesh::default();
        mesh.append(&self.mesh, &self.transform.then(&instance.transform));
        mesh
    }

    /// What a Precise Seam part asks for; none for any other part. One
    /// that was made such a part here asks for the middle until something
    /// else is chosen ([`Part::with_precise_seam`]).
    pub fn precise_seam(&self) -> Option<PreciseSeam> {
        if self.kind != PartKind::PreciseSeam {
            return None;
        }
        if let Some(chosen) = self.kept.as_deref().and_then(|kept| kept.seam) {
            return Some(chosen);
        }
        let read = (self.kept.as_deref()).filter(|kept| {
            (kept.read.as_ref()).is_none_or(|read| read.kind == PartKind::PreciseSeam)
        });
        let named = read.and_then(|kept| {
            kept::Entry::value_of(&kept.entries, "precise_seam_type")
                .and_then(PreciseSeam::from_name)
                .or_else(|| PreciseSeam::from_name(kept.subtype.as_deref()?))
        });
        Some(named.unwrap_or_default())
    }

    /// The part as a Precise Seam part that asks for `seam`.
    pub fn with_precise_seam(mut self, seam: PreciseSeam) -> Self {
        let mut kept = self.kept.as_deref().cloned().unwrap_or_default();
        kept.seam = Some(seam);
        self.kept = Some(Arc::new(kept));
        self.kind = PartKind::PreciseSeam;
        self
    }

    /// The pieces of the part's triangles painted to have supports (an
    /// enforcer) or to keep them off (a blocker), in the part's own
    /// coordinates: its triangles' `paint_supports`, as the reference
    /// keeps them in `supported_facets`, coded as seams are.
    pub fn support_paint(&self) -> Vec<SeamFacet> {
        // Read as every kind of paint is ([`Part::paint_codes`]): what the
        // mesh the part has now carries, read with it or painted on it
        // here; never what a mesh that took its place was painted with.
        let mut facets = Vec::new();
        for (triangle, code) in self.paint_codes(PaintKind::Supports) {
            if (triangle as usize) < self.mesh.triangles.len() {
                paint::decode_seam(&code, self.mesh.triangle(triangle as usize), &mut facets);
            }
        }
        facets
    }

    /// The pieces of the part's triangles painted for supports as `as_what`,
    /// numbered 0, in the part's own coordinates.
    pub(crate) fn support_painted(&self, as_what: SupportPaint) -> Vec<Facet> {
        let mut facets = Vec::new();
        for (triangle, code) in self.paint_codes(PaintKind::Supports) {
            if (triangle as usize) < self.mesh.triangles.len() {
                paint::decode(&code, self.mesh.triangle(triangle as usize), &mut facets);
            }
        }
        facets.retain(|facet| facet.filament == as_what.state());
        for facet in &mut facets {
            facet.filament = 0;
        }
        facets
    }

    /// The pieces of the part's triangles painted to have something stand
    /// beside the part there, in the part's own coordinates, from the same
    /// `paint_supports` as [`Self::support_paint`].
    pub fn support_marks(&self) -> Vec<(edge_mesh::Triangle, SupportMark)> {
        let mut facets = Vec::new();
        for (triangle, code) in self.paint_codes(PaintKind::Supports) {
            if (triangle as usize) < self.mesh.triangles.len() {
                paint::decode(&code, self.mesh.triangle(triangle as usize), &mut facets);
            }
        }
        // Pieces side by side share both ends of the edge between them, so
        // that a patch stays one (`get_facets_strict`).
        facets.retain(|facet| SupportMark::of(facet.filament as u32).is_some());
        (paint::split_at_neighbours(facets).into_iter())
            .filter_map(|facet| Some((facet.corners, SupportMark::of(facet.filament as u32)?)))
            .collect()
    }

    /// The part's own settings as its file carries them, in the file's
    /// order ([`PartKept::settings`]); none for a part no file held.
    pub fn settings(&self) -> Vec<(String, String)> {
        self.kept
            .as_deref()
            .map(PartKept::settings)
            .unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PartKind {
    /// Printed material.
    #[default]
    Normal,
    /// Volume subtracted from the object's normal parts.
    Negative,
    /// Region where different settings apply.
    Modifier,
    SupportBlocker,
    SupportEnforcer,
    /// Where the reference's Precise Seam puts a seam, or keeps one in or
    /// out (GCode/PreciseSeam.cpp; Model.cpp `type_from_string`,
    /// `precise_seam_center` to `precise_seam_neutral`): helper geometry,
    /// not printed. What it asks for is [`Part::precise_seam`].
    PreciseSeam,
}

/// What a Precise Seam part asks of the seams in it (Model.hpp
/// `ModelVolumeType`, `PRECISE_SEAM_CENTER` to `PRECISE_SEAM_NEUTRAL`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreciseSeam {
    /// Pinned to the middle of the stretch of wall in it, to where that
    /// begins or to where it ends. The first is what a part is that is
    /// made one here (GUI_ObjectList.cpp `change_part_type`).
    #[default]
    Center,
    Left,
    Right,
    /// Wanted in it, kept out of it, or neither.
    Enforced,
    Blocked,
    Neutral,
}

impl PreciseSeam {
    /// All of them, in the reference's order.
    pub const ALL: [Self; 6] = [
        Self::Center,
        Self::Left,
        Self::Right,
        Self::Enforced,
        Self::Blocked,
        Self::Neutral,
    ];

    /// The name the reference writes it by (Model.cpp `type_to_string`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Center => "precise_seam_center",
            Self::Left => "precise_seam_left",
            Self::Right => "precise_seam_right",
            Self::Enforced => "precise_seam_enforced",
            Self::Blocked => "precise_seam_blocked",
            Self::Neutral => "precise_seam_neutral",
        }
    }

    /// The one of that name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|seam| seam.name() == name)
    }

    /// Whether it pins the seam to a place (`is_precise_seam_strong`).
    pub fn is_strong(self) -> bool {
        matches!(self, Self::Center | Self::Left | Self::Right)
    }
}

impl PartKind {
    /// Unknown subtypes read as normal parts, as the reference does.
    fn from_subtype(subtype: &str) -> Self {
        match subtype {
            "negative_part" => Self::Negative,
            "modifier_part" => Self::Modifier,
            "support_blocker" => Self::SupportBlocker,
            "support_enforcer" => Self::SupportEnforcer,
            _ if is_precise_seam(subtype) => Self::PreciseSeam,
            _ => Self::Normal,
        }
    }
}

/// Whether a part type, as the reference writes it, is one of Precise
/// Seam's.
pub(crate) fn is_precise_seam(kind: &str) -> bool {
    PreciseSeam::from_name(kind).is_some()
}

#[derive(Clone, Copy, Debug)]
pub struct Instance {
    /// Places the object in the project's world coordinates.
    pub transform: Transform,
    pub printable: bool,
}

#[derive(Clone, Debug)]
pub struct Plate {
    /// The plate's number as the reference shows it, starting at 1.
    pub id: u32,
    pub name: String,
    /// The order the plate sets for filaments on the first layer, as
    /// filament numbers from 1 (`first_layer_print_sequence`); empty when
    /// it sets none.
    pub first_layer_sequence: Vec<u32>,
    pub instances: Vec<InstanceRef>,
    /// What the file holds of it beyond this, kept to be written back.
    pub kept: Option<Arc<PlateKept>>,
}

/// Indices into `Project::objects` and that object's `instances`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstanceRef {
    pub object: usize,
    pub instance: usize,
}

impl Object {
    /// How low and how high its printed parts reach, in mm, where its first
    /// copy stands (Model.cpp `update_min_max_z`); none for one without.
    pub fn reach_up(&self) -> Option<[f64; 2]> {
        self.reach_of(0).map(|[low, high]| [low[2], high[2]])
    }

    /// The least and greatest corners of the printed parts of the copy
    /// `copy` where it stands, in mm; none for one without.
    pub fn reach_of(&self, copy: usize) -> Option<[[f64; 3]; 2]> {
        let copy = self.instances.get(copy)?;
        (self.parts.iter())
            .filter(|part| part.kind == PartKind::Normal)
            .flat_map(|part| {
                let placed = part.transform.then(&copy.transform);
                (part.mesh.vertices.iter()).map(move |v| placed.apply(v.map(f64::from)))
            })
            .fold(None, |reach, at| match reach {
                None => Some([at, at]),
                Some([low, high]) => Some([
                    std::array::from_fn(|axis| f64::min(low[axis], at[axis])),
                    std::array::from_fn(|axis| f64::max(high[axis], at[axis])),
                ]),
            })
    }
}

impl Project {
    /// The pictures laid on parts and by mixed filaments, each by the SHA-256
    /// of what it holds: a project names them so, and what a file calls itself
    /// is not gone by (bbs_3mf.cpp `_extract_image_fill_asset_from_archive`,
    /// which leaves out empty files and those over 64 MB as well).
    pub fn pictures(&self) -> std::collections::BTreeMap<String, Arc<Vec<u8>>> {
        (self.kept.as_deref())
            .map(Kept::pictures)
            .unwrap_or_default()
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::read(BufReader::new(File::open(path)?))
    }

    pub fn read(reader: impl Read + Seek) -> Result<Self, Error> {
        let mut package = Package::open(reader)?;
        let root = root_model_part(&mut package)?;
        let files = load_models(&mut package, &root)?;
        let settings_text = package.read(MODEL_SETTINGS_PART)?;
        let (model_settings, mut kept_settings) = match &settings_text {
            Some(text) => (
                model_settings::parse(text, MODEL_SETTINGS_PART)?,
                kept::read_settings(text, MODEL_SETTINGS_PART)?,
            ),
            None => (ModelSettings::default(), kept::KeptSettings::default()),
        };
        let mut project_text = package.read(PROJECT_SETTINGS_PART)?;
        let mut settings = project_text
            .as_deref()
            .map(|text| {
                Settings::from_json(text).map_err(|reason| malformed(PROJECT_SETTINGS_PART, reason))
            })
            .transpose()?;
        // A sliced file's flushing volumes, where it has them as zeros for
        // the printer and as they were for us.
        if let Some(real) = settings.as_ref().and_then(tower_flush::real_flush_volumes) {
            project_text = Some(write::settings_text(&real));
            settings = Some(real);
        }
        // A resin rim from before resin wells had a mode.
        if let Some(own) = &mut settings
            && resin::keep(own, &mut kept_settings.objects)
        {
            project_text = Some(write::settings_text(own));
        }
        let header = match package.read(&root)? {
            Some(text) => kept::read_header(&text, &root)?,
            None => Vec::new(),
        };

        // Build items that place the same object are that object's instances.
        let mut objects: Vec<Object> = Vec::new();
        let mut slots: HashMap<(&str, u32), usize> = HashMap::new();
        for item in &files[&root].items {
            let file = item.path.as_deref().map_or(root.as_str(), part_key);
            let slot = match slots.get(&(file, item.object)) {
                Some(&slot) => slot,
                None => {
                    let raw = find(&files, file, item.object)?;
                    let object_settings = model_settings.objects.get(&item.object);
                    let (entries, kept_parts) = kept_settings
                        .objects
                        .remove(&item.object)
                        .unwrap_or_default();
                    objects.push(Object {
                        id: item.object,
                        // A file with nothing on the object in
                        // `model_settings.config` names it by its
                        // `name`, or else "Object_" and its place
                        // (bbs_3mf.cpp `_load_model_from_file`, "config
                        // data not found"), which is what slicing it
                        // writes in `; printing object`.
                        name: object_settings
                            .and_then(|s| s.name.clone())
                            .or_else(|| raw.name.clone())
                            .or_else(|| {
                                object_settings
                                    .is_none()
                                    .then(|| format!("Object_{}", objects.len() + 1))
                            }),
                        filament: object_settings
                            .and_then(|s| s.extruder)
                            .filter(|extruder| *extruder > 0)
                            .map(|extruder| extruder as usize),
                        parts: parts(&files, file, raw, object_settings, &kept_parts)?,
                        instances: Vec::new(),
                        kept: Some(Arc::new(ObjectKept {
                            index: objects.len() + 1,
                            // What the object says, else any of its build
                            // items.
                            keeps_height: (kept_settings.keeps_height.get(&item.object).copied())
                                .unwrap_or_else(|| {
                                    (files[&root].items.iter())
                                        .any(|of| of.object == item.object && of.keeps_height)
                                }),
                            entries,
                            ..ObjectKept::default()
                        })),
                    });
                    slots.insert((file, item.object), objects.len() - 1);
                    objects.len() - 1
                }
            };
            objects[slot].instances.push(Instance {
                transform: item.transform,
                printable: item.printable,
            });
        }

        // The rest of the package: what goes by an object's place or a
        // plate's number, the pictures, and every other entry.
        let models: Vec<String> = files.keys().cloned().collect();
        let mut by_place = kept::ByPlace::default();
        let mut pictures: HashMap<u32, kept::Pictures> = HashMap::new();
        let mut kept_files = Vec::new();
        let mut left = Vec::new();
        let mut custom_gcode = None;
        let mut recipes_text = None;
        let mut recipe_blobs: HashMap<String, Arc<Vec<u8>>> = HashMap::new();
        for name in package.names() {
            if name.ends_with('/') {
                continue;
            }
            match kept::role(&name, &models) {
                kept::Role::Written => {
                    let lower = name.to_ascii_lowercase();
                    if lower == recipe::RECIPES.to_ascii_lowercase() {
                        recipes_text = package.read(&name)?;
                        continue;
                    }
                    if let Some(file) = lower.strip_prefix(&recipe::MESHES.to_ascii_lowercase())
                        && let Some(hash) = file.strip_suffix(".bin")
                    {
                        // Named by what it holds: one that is not is left
                        // out (`_extract_cut_recipe_mesh_from_archive`).
                        if let Some(bytes) = package.bytes(&name)?
                            && recipe::sha256(&bytes) == hash
                        {
                            recipe_blobs.insert(hash.to_owned(), Arc::new(bytes));
                        }
                        continue;
                    }
                    if lower == kept::IMAGE_OBJECTS.to_ascii_lowercase() {
                        // What cannot be read leaves plain meshes.
                        if let Some(text) = package.optional(&name, kept::MAX_IMAGE_OBJECTS) {
                            by_place.image_recipes = edge_outline::recipe::read(&text);
                        }
                        continue;
                    }
                    let canonical = [
                        kept::LAYER_HEIGHTS,
                        kept::LAYER_RANGES,
                        kept::HEIGHT_PATTERNS,
                        kept::BRIM_POINTS,
                        kept::CUT_INFORMATION,
                        kept::CUSTOM_GCODE,
                    ]
                    .into_iter()
                    .find(|known| known.eq_ignore_ascii_case(&lower));
                    if let Some(known) = canonical
                        && let Some(text) = package.read(&name)?
                    {
                        if known == kept::CUSTOM_GCODE {
                            custom_gcode = Some(text);
                        } else {
                            kept::ByPlace::read(known, &text, &mut by_place)?;
                        }
                    }
                }
                kept::Role::Picture(picture, plate) => {
                    if let Some(bytes) = package.bytes(&name)? {
                        pictures
                            .entry(plate)
                            .or_default()
                            .push((picture, Arc::new(bytes)));
                    }
                }
                kept::Role::Carried(carry) => {
                    if let Some(bytes) = package.bytes(&name)? {
                        kept_files.push(kept::KeptFile {
                            name,
                            bytes: Arc::new(bytes),
                            carry,
                        });
                    }
                }
                kept::Role::Left(why) => left.push((name, why)),
            }
        }
        let gcode_by_plate = match &custom_gcode {
            Some(text) => custom_gcode::read(text, kept::CUSTOM_GCODE)?,
            None => None,
        };
        let mut recipes = match &recipes_text {
            // A recipe file that is not one is left out, as the reference
            // leaves it: the halves still read.
            Some(text) => recipe::read(text, &recipe_blobs).unwrap_or_default(),
            None => HashMap::new(),
        };
        for (at, object) in objects.iter_mut().enumerate() {
            let index = at + 1;
            let mut assembly = vec![None; object.instances.len()];
            for (id, copy, transform, offset) in &kept_settings.assembly {
                if *id == object.id && *copy < assembly.len() {
                    assembly[*copy] = Some((transform.clone(), offset.clone()));
                }
            }
            let mut identify = vec![None; object.instances.len()];
            for (id, copy, number) in &kept_settings.identify {
                if *id == object.id && *copy < identify.len() {
                    identify[*copy] = Some(*number);
                }
            }
            if let Some(kept) = &mut object.kept {
                let kept = Arc::make_mut(kept);
                kept.copies = object.instances.len();
                kept.assembly = assembly;
                kept.identify = identify;
                kept.layer_heights = by_place.layer_heights.remove(&index);
                kept.layer_ranges = by_place.layer_ranges.remove(&index);
                kept.height_patterns = by_place.height_patterns.remove(&index).unwrap_or_default();
                kept.image_recipe = by_place.image_recipes.remove(&index).map(Arc::new);
                kept.brim_points = by_place.brim_points.remove(&index);
                kept.cut = by_place.cut.remove(&index);
                if let Some(read) = recipes.remove(&index) {
                    kept.recipe = Some(read.recipe);
                    kept.recipe_element = Some(read.element);
                }
                // The parts that are a cut's connectors.
                for (volume, info) in kept.read_connectors() {
                    for part in &mut object.parts {
                        let read = part.kept.as_ref().and_then(|own| own.read.as_ref());
                        if read.is_some_and(|read| read.index == volume) {
                            let own = Arc::make_mut(part.kept.get_or_insert_with(Default::default));
                            own.connector = Some(info.clone());
                        }
                    }
                }
            }
            kept::settle_object(object, settings.as_ref());
        }
        airbrush::attach(&mut objects, &mut kept_files);
        svg::attach(&mut objects, &mut kept_files);
        texture::attach(&mut objects, &mut kept_files);
        let mut kept_plates = std::mem::take(&mut kept_settings.plates).into_iter();

        let plates = model_settings
            .plates
            .into_iter()
            .map(|plate| Plate {
                kept: kept_plates.next().map(|mut kept| {
                    kept.id = plate.id;
                    let mut own = pictures.remove(&plate.id).unwrap_or_default();
                    own.sort_by_key(|(picture, _)| *picture);
                    kept.pictures = own;
                    Arc::new(kept)
                }),
                id: plate.id,
                name: plate.name,
                first_layer_sequence: plate.first_layer_sequence,
                // Entries naming objects or instances the file does not
                // contain are dropped, as the reference drops them.
                instances: plate
                    .instances
                    .into_iter()
                    .filter_map(|(id, instance)| {
                        let object = objects.iter().position(|object| object.id == id)?;
                        (instance < objects[object].instances.len())
                            .then_some(InstanceRef { object, instance })
                    })
                    .collect(),
            })
            .collect();

        let kept = Kept {
            header,
            objects: objects.len(),
            settings: project_text,
            brim_version: by_place.brim_version,
            // A file of custom G-code not laid out as the reference lays
            // it is kept whole.
            custom_gcode: custom_gcode.filter(|_| gcode_by_plate.is_none()),
            settings_extra: kept_settings.extra,
            files: kept_files,
            left,
            unread: unread(&files, &root),
        };
        Ok(Self {
            objects,
            plates,
            settings,
            custom_gcode: gcode_by_plate.unwrap_or_default(),
            kept: Some(Arc::new(kept)),
        })
    }

    /// The application the file says wrote it (the model's `Application`
    /// metadata), when it says.
    pub fn application(&self) -> Option<&str> {
        let kept = self.kept.as_deref()?;
        (kept.header.iter())
            .find(|(name, _)| name == "Application")
            .map(|(_, value)| value.as_str())
    }

    /// Whether the reference reads the file as a whole project of its own
    /// kind, with its plates and where everything stands on them, rather
    /// than as a plain model: it was written by Bambu Studio, EdgeSlicer
    /// or Snapmaker Orca (bbs_3mf.cpp `_handle_end_metadata`, by the
    /// `Application` metadata) and carries printer settings (the command
    /// line, Snapmaker_Orca.cpp l.2373, and the application's
    /// `Plater::load_files`, ask for `printer_settings_id`).
    pub fn is_reference_project(&self) -> bool {
        let written_by_kin = self.application().is_some_and(|application| {
            ["BambuStudio-", "EdgeSlicer-", "Snapmaker_Orca-"]
                .iter()
                .any(|prefix| application.starts_with(prefix))
        });
        written_by_kin
            && (self.settings.as_ref())
                .is_some_and(|settings| settings.get("printer_settings_id").is_some())
    }

    /// Position in `plates` of the plate numbered `id`.
    pub fn plate_index(&self, id: u32) -> Option<usize> {
        self.plates.iter().position(|plate| plate.id == id)
    }

    /// The printable normal parts of one plate, or of the whole project for
    /// `None`, merged into one mesh in world coordinates. Parts stay separate
    /// shells; overlapping ones are not united.
    pub fn mesh(&self, plate: Option<usize>) -> Mesh {
        let mut mesh = Mesh::default();
        for (object, instance) in self.printable(plate) {
            append_parts(&mut mesh, object, instance, PartKind::Normal, None);
        }
        mesh
    }

    /// What to slice for one plate (or the whole project for `None`), in
    /// world coordinates: one body for each printed part of each instance,
    /// in the order of the instances and, within one, of the object's
    /// parts, as the reference slices each volume by itself; tagged with
    /// the instance's place among [`Project::instance_meshes`], so each
    /// object is put together by itself. An instance's negative parts,
    /// together, are every one of its bodies' negative volume, and carve
    /// nothing else.
    pub fn bodies(&self, plate: Option<usize>) -> Vec<Body> {
        self.bodies_where(plate, |_| true)
    }

    /// [`Project::bodies`] of the objects `keep` keeps alone.
    pub fn bodies_where(&self, plate: Option<usize>, keep: impl Fn(&Object) -> bool) -> Vec<Body> {
        let mut bodies = Vec::new();
        let placed = self.printable(plate).filter(|(object, _)| {
            (object.parts.iter())
                .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
        });
        for (place, (object, instance)) in
            placed.enumerate().filter(|(_, (object, _))| keep(object))
        {
            let mut negative = Mesh::default();
            append_parts(&mut negative, object, instance, PartKind::Negative, None);
            let negative = (!negative.triangles.is_empty()).then_some(negative);
            let placement = placement::placement(object, instance);
            let negative_cut = placement.cut_all(object, PartKind::Negative);
            for (at, part) in (object.parts.iter().enumerate()).filter(|(_, part)| {
                part.kind == PartKind::Normal && !part.mesh.triangles.is_empty()
            }) {
                bodies.push(Body {
                    solid: part.placed(instance),
                    negative: negative.clone(),
                    filament: part.filament,
                    given: part.own_filament.or(object.filament).is_some(),
                    of_object: object.filament,
                    part: None,
                    object: Some(place),
                    cut: Some(placement.cut(at)),
                    negative_cut: negative_cut.clone(),
                });
            }
        }
        bodies
    }

    /// The printable instances on a plate (or in the whole project for
    /// `None`) that have colours painted on them.
    pub fn painted(&self, plate: Option<usize>) -> Vec<Painted> {
        self.painted_with(
            plate,
            |part| part.paint.is_some(),
            |part| part.paint.as_ref().map(|paint| paint.to_vec()),
        )
    }

    /// The printable instances that have fuzzy skin painted on them, as
    /// [`Self::painted`] gives those with colours: a facet is of filament 1
    /// where it is painted (`EnforcerBlockerType::FUZZY_SKIN`) and 0
    /// elsewhere.
    pub fn fuzzy_painted(&self, plate: Option<usize>) -> Vec<Painted> {
        self.painted_with(
            plate,
            |part| part.has_paint(PaintKind::FuzzySkin),
            |part| {
                let codes = part.paint_codes(PaintKind::FuzzySkin);
                let mut codes = codes.iter().peekable();
                (!codes.peek().is_none()).then(|| {
                    let mut facets = Vec::new();
                    for index in 0..part.mesh.triangles.len() {
                        let corners = part.mesh.triangle(index);
                        let code = codes.next_if(|(at, _)| *at as usize == index);
                        let from = facets.len();
                        if !code.is_some_and(|(_, code)| paint::decode(code, corners, &mut facets))
                        {
                            facets.push(Facet {
                                corners,
                                filament: 0,
                            });
                        }
                        for facet in &mut facets[from..] {
                            facet.filament = u8::from(facet.filament == 1);
                        }
                    }
                    facets
                })
            },
        )
    }

    /// The printable instances with a printed part that `is_painted`, their
    /// parts' triangles as `facets_of` has each part painted, or none where
    /// it is not.
    fn painted_with(
        &self,
        plate: Option<usize>,
        is_painted: impl Fn(&Part) -> bool,
        facets_of: impl Fn(&Part) -> Option<Vec<Facet>>,
    ) -> Vec<Painted> {
        self.printable(plate)
            .filter(|(object, _)| {
                (object.parts.iter())
                    .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
            })
            .enumerate()
            .filter(|(_, (object, _))| {
                object
                    .parts
                    .iter()
                    .any(|part| part.kind == PartKind::Normal && is_painted(part))
            })
            .map(|(place, (object, instance))| {
                let mut negative = Mesh::default();
                append_parts(&mut negative, object, instance, PartKind::Negative, None);
                let mut facets = Vec::new();
                let mut parts = Vec::new();
                let placement = placement::placement(object, instance);
                let mut part_cuts = Vec::new();
                for (at, part) in (object.parts.iter().enumerate())
                    .filter(|(_, part)| part.kind == PartKind::Normal)
                {
                    let placed = part.transform.then(&instance.transform);
                    let mut own = Mesh::default();
                    own.append(&part.mesh, &placed);
                    parts.push(own);
                    part_cuts.push(placement.cut(at));
                    let mirrored = placed.is_mirrored();
                    let mut place = |corners: edge_mesh::Triangle, filament: u8| {
                        let [a, b, c] = corners
                            .map(|corner| placed.apply(corner.map(f64::from)).map(|c| c as f32));
                        facets.push(Facet {
                            // Mirrored, a triangle faces the other way round.
                            corners: if mirrored { [a, c, b] } else { [a, b, c] },
                            filament,
                        });
                    };
                    match facets_of(part) {
                        Some(paint) => {
                            for facet in &paint::split_at_neighbours(paint) {
                                place(facet.corners, facet.filament);
                            }
                        }
                        None => {
                            for index in 0..part.mesh.triangles.len() {
                                place(part.mesh.triangle(index), 0);
                            }
                        }
                    }
                }
                Painted {
                    name: object.name.clone().unwrap_or_default(),
                    object: Some(place),
                    negative: (!negative.triangles.is_empty()).then_some(negative),
                    facets,
                    parts,
                    painted_parts: (object.parts.iter())
                        .filter(|part| {
                            part.kind == PartKind::Normal && !part.mesh.triangles.is_empty()
                        })
                        .map(&is_painted)
                        .collect(),
                    negative_cut: placement.cut_all(object, PartKind::Negative),
                    part_cuts,
                }
            })
            .collect()
    }

    /// Which object and copy each of [`Project::instance_meshes`] is, in
    /// the same order: for naming and numbering the copies in G-code that
    /// labels them for cancelling.
    pub fn instance_places(&self, plate: Option<usize>) -> Vec<InstanceRef> {
        let selected: Vec<InstanceRef> = match plate {
            Some(index) => self.plates[index].instances.clone(),
            None => (self.objects.iter().enumerate())
                .flat_map(|(object, o)| {
                    (0..o.instances.len()).map(move |instance| InstanceRef { object, instance })
                })
                .collect(),
        };
        selected
            .into_iter()
            .filter(|at| {
                let object = &self.objects[at.object];
                object.instances[at.instance].printable
                    && (object.parts.iter()).any(|part| {
                        part.kind == PartKind::Normal && !part.mesh.triangles.is_empty()
                    })
            })
            .collect()
    }

    /// The brim ears put on each of [`Project::instance_meshes`], in the
    /// same order: each one's place in world coordinates and its radius,
    /// in mm. Written in a version of the format the reference does not
    /// know (its is 0), none are read, as there.
    pub fn instance_brim_ears(&self, plate: Option<usize>) -> Vec<Vec<([f64; 3], f64)>> {
        let known = (self.kept.as_deref()).is_none_or(kept::Kept::brim_ears_known);
        (self.instance_places(plate).into_iter())
            .map(|at| {
                let object = &self.objects[at.object];
                let placed = &object.instances[at.instance].transform;
                (object.kept.iter())
                    .filter(|_| known)
                    .flat_map(|kept| kept.brim_ears())
                    .map(|[x, y, z, radius]| (placed.apply([x, y, z]), radius))
                    .collect()
            })
            .collect()
    }

    /// Each printable instance on a plate (or in the whole project for
    /// `None`) as a mesh of its own, in world coordinates and in the order
    /// the plate lists them. Negative parts are left out. For what depends
    /// on which object is which, such as how wide a brim each one needs.
    pub fn instance_meshes(&self, plate: Option<usize>) -> Vec<Mesh> {
        self.printable(plate)
            .map(|(object, instance)| {
                let mut mesh = Mesh::default();
                append_parts(&mut mesh, object, instance, PartKind::Normal, None);
                mesh
            })
            .filter(|mesh| !mesh.triangles.is_empty())
            .collect()
    }

    /// Where the middle of each of those instances stands, in the same
    /// order and in world coordinate units (nanometres, truncated as the
    /// reference truncates them): the reference's instance shift
    /// (PrintApply.cpp `print_instances_from_model_object`, PrintObject.cpp
    /// `PrintObject::PrintObject` and `set_instances`), which its sparse
    /// fill, ironing, seams and supports are laid about. The middle is that
    /// of the box of the object's printed parts under its first instance
    /// without that instance's offset (Model.cpp `raw_bounding_box`, in
    /// double), turned about Z by how far this instance is turned from the
    /// first; its modifiers and negative parts do not move it. The shift is
    /// the instance's offset and that middle, each cut off toward zero; the
    /// offset of an object of one part is where the part stands
    /// ([`placement::placement`]).
    pub fn instance_middles(&self, plate: Option<usize>) -> Vec<[i64; 2]> {
        self.printable(plate)
            .filter(|(object, _)| {
                (object.parts.iter())
                    .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
            })
            .map(|(object, instance)| placement::placement(object, instance).shift)
            .collect()
    }

    /// How far each of those instances reaches across the bed, in coordinate
    /// units, cut off as the middles are (`PrintObject::size`).
    pub fn instance_sizes(&self, plate: Option<usize>) -> Vec<[i64; 2]> {
        self.printable(plate)
            .filter(|(object, _)| {
                (object.parts.iter())
                    .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
            })
            .map(|(object, instance)| placement(object, instance).size)
            .collect()
    }

    /// How far each of those instances is turned about the vertical from
    /// how its object is modelled, in radians and in the same order: what
    /// the reference turns fill by to go with the model (Fill.cpp
    /// `group_fills`, "Align infill angle to model").
    pub fn instance_turns(&self, plate: Option<usize>) -> Vec<f64> {
        self.printable(plate)
            .filter(|(object, _)| {
                (object.parts.iter())
                    .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
            })
            .map(|(_, instance)| {
                let rows = &instance.transform.rows;
                rows[0][1].atan2(rows[0][0])
            })
            .collect()
    }

    /// The printed parts of each of those instances, each part a mesh of
    /// its own, in the same order and coordinates: for where parts meet,
    /// which seams are moved to. With each, whether its seams may also be
    /// moved to where other objects stand against it.
    pub fn instance_parts(&self, plate: Option<usize>) -> Vec<InstanceParts> {
        // As `instance_meshes` leaves them out: those with nothing printed.
        let printable: Vec<(&Object, &Instance)> = (self.printable(plate))
            .filter(|(object, _)| {
                (object.parts.iter())
                    .any(|part| part.kind == PartKind::Normal && !part.mesh.triangles.is_empty())
            })
            .collect();
        let mut firsts: Vec<usize> = Vec::new();
        (printable.iter().enumerate())
            .map(|(place, &(object, instance))| {
                let first = (firsts.iter().copied()).find(|first| {
                    let (other, copy) = printable[*first];
                    same(other, copy, object, instance)
                        && (std::ptr::eq(other, object) || set_alike(other, object))
                });
                let first = first.unwrap_or_else(|| {
                    firsts.push(place);
                    place
                });
                let parts = (object.parts.iter())
                    .filter(|part| part.kind == PartKind::Normal && !part.decoration)
                    .filter(|part| !part.mesh.triangles.is_empty())
                    .map(|part| {
                        let mut mesh = Mesh::default();
                        mesh.append(&part.mesh, &part.transform.then(&instance.transform));
                        mesh
                    })
                    .collect();
                // The reference's seams are an object's, shared by all
                // its copies, so other objects count only for an object
                // with one copy on the plate; and only for one whose
                // layers are its own, not those of an object the same in
                // every respect, which the reference slices once and
                // lays twice (Print.cpp `is_print_object_the_same`,
                // SeamPlacer.cpp `gather_part_joints`).
                let copies = (printable.iter())
                    .filter(|(other, _)| std::ptr::eq(*other, object))
                    .count();
                let twin = (printable.iter()).any(|(other, copy)| {
                    !std::ptr::eq(*other, object) && same(object, instance, other, copy)
                });
                // Seams painted on any part, whatever it is
                // (`gather_enforcers_blockers`).
                let (mut enforcers, mut blockers) = (Vec::new(), Vec::new());
                for part in &object.parts {
                    let Some(seam) = &part.seam else { continue };
                    let placed = part.transform.then(&instance.transform);
                    for facet in seam.iter() {
                        let corners = facet
                            .corners
                            .map(|corner| placed.apply(corner.map(f64::from)).map(|c| c as f32));
                        match facet.kind {
                            SeamPaint::Enforcer => enforcers.push(corners),
                            SeamPaint::Blocker => blockers.push(corners),
                        }
                    }
                }
                InstanceParts {
                    surface: Surface::of(object, instance),
                    parts,
                    alone: copies == 1 && !twin,
                    first,
                    enforcers,
                    blockers,
                    helpers: (object.parts.iter())
                        .filter_map(|part| Some((part.precise_seam()?, part)))
                        .map(|(asked, part)| (asked, part.placed(instance)))
                        .collect(),
                }
            })
            .collect()
    }

    /// Whether anything printable on a plate (or in the whole project for
    /// `None`) has a part of this kind.
    pub fn has_parts_of(&self, plate: Option<usize>, kind: PartKind) -> bool {
        self.printable(plate)
            .any(|(object, _)| (object.parts.iter()).any(|part| part.kind == kind))
    }

    /// The printable instances on a plate (or in the whole project for
    /// `None`), each with its object, in the plate's order.
    pub fn printed(&self, plate: Option<usize>) -> Vec<(&Object, &Instance)> {
        self.printable(plate).collect()
    }

    /// The printable instances on a plate, each with its object.
    fn printable(&self, plate: Option<usize>) -> impl Iterator<Item = (&Object, &Instance)> {
        let selected: Vec<InstanceRef> = match plate {
            Some(index) => self.plates[index].instances.clone(),
            None => self
                .objects
                .iter()
                .enumerate()
                .flat_map(|(object, o)| {
                    (0..o.instances.len()).map(move |instance| InstanceRef { object, instance })
                })
                .collect(),
        };
        selected
            .into_iter()
            .map(|InstanceRef { object, instance }| {
                (
                    &self.objects[object],
                    &self.objects[object].instances[instance],
                )
            })
            .filter(|(_, instance)| instance.printable)
    }
}

/// One instance of an object with paint on it, in world coordinates.
#[derive(Clone, Debug)]
pub struct Painted {
    /// The object's name, for what is said of it.
    pub name: String,
    /// Its place among [`Project::instance_meshes`], as [`Body::object`]
    /// has it.
    pub object: Option<usize>,
    /// What its negative parts take away, when it has any.
    pub negative: Option<Mesh>,
    /// Every triangle of its printed parts with the filament it is
    /// painted for, 0 where it is not painted.
    pub facets: Vec<Facet>,
    /// Its printed material, each part by itself, whatever the
    /// filament: the parts are cut one by one, as the reference cuts
    /// them, for the outline colour is shared out over.
    pub parts: Vec<Mesh>,
    /// Whether each of its printed parts that has a mesh is painted, in the
    /// order of the instance's bodies ([`Project::bodies`]); empty where
    /// that is not known.
    pub painted_parts: Vec<bool>,
    /// The same parts and negative volume as the reference cuts them, in
    /// the object's frame ([`edge_mesh::slicing`]); cut instead when
    /// given, one for each of `parts`.
    pub part_cuts: Vec<SlicingMesh>,
    pub negative_cut: Option<SlicingMesh>,
}

/// One instance's printed parts, each by itself.
#[derive(Clone, Debug)]
pub struct InstanceParts {
    /// The whole of its surface, for how visible each place on it is.
    pub surface: Surface,
    /// Each normal part but embossed text and pictures, in world
    /// coordinates.
    pub parts: Vec<Mesh>,
    /// Whether the instance is the only copy of its object on the plate
    /// and no other object is the same as it.
    pub alone: bool,
    /// The first of these instances, by its place among them, that is sliced
    /// as this one is but for where it stands: itself where none before it
    /// is. All the reference asks before it slices two once (Print.cpp
    /// `is_print_object_the_same`), and the layer height profile, which it
    /// leaves out.
    pub first: usize,
    /// The pieces of any of its parts painted to have seams, and to keep
    /// them off, in world coordinates.
    pub enforcers: Vec<edge_mesh::Triangle>,
    pub blockers: Vec<edge_mesh::Triangle>,
    /// Its Precise Seam parts, in its own order, in world coordinates.
    pub helpers: Vec<(PreciseSeam, Mesh)>,
}

/// Whether two objects are the same in all the reference asks before it
/// slices one for both (Print.cpp `is_print_object_the_same`): placed
/// alike but for where they stand across the bed, the same parts, each
/// the same mesh, placed alike, in the same filament and painted alike.
/// The settings of each, which it also asks, are not read here.
fn same(a: &Object, a_copy: &Instance, b: &Object, b_copy: &Instance) -> bool {
    let (ma, mb) = (&a_copy.transform.rows, &b_copy.transform.rows);
    // All but the move across the bed.
    let alike = ma[..3] == mb[..3] && ma[3][2] == mb[3][2];
    alike
        && a.parts.len() == b.parts.len()
        && a.parts.iter().zip(&b.parts).all(|(a, b)| {
            a.kind == b.kind
                && Arc::ptr_eq(&a.mesh, &b.mesh)
                && a.transform == b.transform
                && a.filament == b.filament
                // By what they hold (`FacetsAnnotation::equals`): an edit
                // gives each object paint of its own.
                && a.paint == b.paint
                && a.seam == b.seam
        })
}

/// Whether two objects that are the [`same`] are asked to be printed alike:
/// what they and their parts set, and all that is painted on them.
fn set_alike(a: &Object, b: &Object) -> bool {
    a.filament == b.filament
        && a.settings() == b.settings()
        && a.layer_ranges() == b.layer_ranges()
        && a.layer_height_profile() == b.layer_height_profile()
        && a.parts.iter().zip(&b.parts).all(|(a, b)| {
            let sprayed = |part: &Part| {
                (part.kept.as_deref()).map(|kept| (kept.airbrush.clone(), kept.textures.clone()))
            };
            a.own_filament == b.own_filament
                && a.settings() == b.settings()
                && a.painted_as(b)
                && sprayed(a).unwrap_or_default() == sprayed(b).unwrap_or_default()
        })
}

/// Printed material and, for objects that have negative parts, the volume
/// to remove from it.
#[derive(Clone, Debug)]
pub struct Body {
    pub solid: Mesh,
    pub negative: Option<Mesh>,
    /// Which filament the solid is printed in, counting from 1.
    pub filament: usize,
    /// Whether its part or its object names that filament. One that
    /// neither gives a filament stands in the first, but prints in those
    /// the plate names for its features.
    pub given: bool,
    /// The filament its object was given, which the part prints in where
    /// it has none itself; none for one that was given none.
    pub of_object: Option<usize>,
    /// A tag of whoever made the body from one part by itself, to find
    /// the part again by; none for every body [`Project::bodies`] makes.
    pub part: Option<(usize, usize)>,
    /// Which of the plate's objects (copies) the body belongs to, by its
    /// place among [`Project::instance_meshes`]: an object's layers are
    /// closed by themselves, not together with another's. None for a body
    /// that is not one object's, such as a bare model.
    pub object: Option<usize>,
    /// The solid and the negative volume as the reference cuts them, in
    /// its object's frame ([`edge_mesh::slicing`]); cut instead of
    /// `solid` and `negative` when given. None for a body that was not
    /// placed from an object's part, such as a bare model.
    pub cut: Option<SlicingMesh>,
    pub negative_cut: Option<SlicingMesh>,
}

impl Body {
    /// What to cut, when it is given in its object's frame.
    pub fn cuts(&self) -> Option<(&SlicingMesh, Option<&SlicingMesh>)> {
        self.cut
            .as_ref()
            .map(|cut| (cut, self.negative_cut.as_ref()))
    }
}

/// Millimetres in coordinate units, cut off toward zero (Point.hpp
/// `Point::new_scale`, libslic3r.h `scale_`: divided by `SCALING_FACTOR`).
pub fn new_scale(mm: f64) -> i64 {
    (mm / 0.000_001) as i64
}

/// Adds an object's parts of one kind to a mesh; with `filament`, only
/// those printed in it.
fn append_parts(
    mesh: &mut Mesh,
    object: &Object,
    instance: &Instance,
    kind: PartKind,
    filament: Option<usize>,
) {
    let wanted = object
        .parts
        .iter()
        .filter(|part| part.kind == kind && filament.is_none_or(|wanted| part.filament == wanted));
    for part in wanted {
        mesh.append(&part.mesh, &part.transform.then(&instance.transform));
    }
}

/// Part names are stored without the leading slash references carry.
fn part_key(path: &str) -> &str {
    path.trim_start_matches('/')
}

/// The root model part named by the package relationships, or the
/// conventional one when the relationships part is absent or silent.
fn root_model_part<R: Read + Seek>(package: &mut Package<R>) -> Result<String, Error> {
    const RELATIONSHIPS: &str = "_rels/.rels";
    let mut root = None;
    if let Some(text) = package.read(RELATIONSHIPS)? {
        let mut reader = quick_xml::Reader::from_str(&text);
        loop {
            use quick_xml::events::Event;
            match reader
                .read_event()
                .map_err(|e| malformed(RELATIONSHIPS, e.to_string()))?
            {
                Event::Start(element) | Event::Empty(element)
                    if element.local_name().as_ref() == "Relationship" && root.is_none() =>
                {
                    let (mut target, mut is_model) = (None, false);
                    xml::attributes(&element, RELATIONSHIPS, |key, value| {
                        match key {
                            "Target" => target = Some(part_key(value).to_owned()),
                            "Type" => is_model = value.ends_with("/3dmodel"),
                            _ => {}
                        }
                        Ok(())
                    })?;
                    if is_model {
                        root = target;
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    Ok(root.unwrap_or_else(|| DEFAULT_MODEL_PART.to_owned()))
}

/// What of the shapes in these models is not read: the beams of a lattice,
/// by object, and what an extension the file requires would add. The 3MF
/// core specification has a reader refuse such a file; the reference opens
/// it without a word, and so does what it knows of it; here it is said.
fn unread(files: &HashMap<String, ModelFile>, root: &str) -> Vec<String> {
    let mut names: Vec<&String> = files.keys().collect();
    names.sort_by_key(|name| (name.as_str() != root, name.as_str()));
    let models: Vec<&ModelFile> = names.into_iter().map(|name| &files[name]).collect();
    let mut said = Vec::new();
    for (place, object) in models.iter().flat_map(|model| &model.objects).enumerate() {
        if object.beams > 0 {
            // Named as one without a name is (`Project::read`).
            let name = (object.name.clone()).unwrap_or_else(|| format!("Object_{}", place + 1));
            said.push(format!(
                "{name}: the beams of its lattice ({}) are not read and not printed. Have the \
                 program that wrote the file save them as triangles.",
                object.beams
            ));
        }
    }
    let mut unknown: Vec<&String> = models.iter().flat_map(|model| &model.unknown).collect();
    unknown.sort_unstable();
    unknown.dedup();
    let beams = !said.is_empty();
    for name in unknown {
        if beams && name.contains("/beamlattice/") {
            continue;
        }
        said.push(format!(
            "The file asks for an extension of 3MF that is not read here ({name}). What it \
             describes with it may be missing.",
        ));
    }
    said
}

/// Parses the root model and every model part reachable from it.
fn load_models<R: Read + Seek>(
    package: &mut Package<R>,
    root: &str,
) -> Result<HashMap<String, ModelFile>, Error> {
    let mut files: HashMap<String, ModelFile> = HashMap::new();
    let mut wanted = vec![root.to_owned()];
    while !wanted.is_empty() {
        // The archive is read one part at a time; parsing, which is where
        // the time goes, then runs across cores.
        let texts = wanted
            .drain(..)
            .map(|part| match package.read(&part)? {
                Some(text) => Ok((part, text)),
                None => Err(Error::Missing(part)),
            })
            .collect::<Result<Vec<_>, Error>>()?;
        let parsed = texts
            .par_iter()
            .map(|(part, text)| model::parse(text, part))
            .collect::<Result<Vec<_>, Error>>()?;
        for ((part, _), file) in texts.into_iter().zip(parsed) {
            files.insert(part, file);
        }
        for file in files.values() {
            for reference in file.referenced_parts().map(part_key) {
                if !files.contains_key(reference) && !wanted.iter().any(|w| w == reference) {
                    wanted.push(reference.to_owned());
                }
            }
        }
    }
    Ok(files)
}

fn find<'a>(
    files: &'a HashMap<String, ModelFile>,
    file: &str,
    id: u32,
) -> Result<&'a RawObject, Error> {
    files
        .get(file)
        .and_then(|model| model.objects.iter().find(|object| object.id == id))
        .ok_or_else(|| malformed(file, format!("object {id} is used but not defined")))
}

/// An object's parts: itself when it is a mesh, otherwise one per mesh found
/// under each of its components; each part keeps what it was read as, to
/// tell an edit of it when it is written back.
fn parts(
    files: &HashMap<String, ModelFile>,
    file: &str,
    object: &RawObject,
    settings: Option<&ObjectSettings>,
    kept: &ByComponent<PartKept>,
) -> Result<Vec<Part>, Error> {
    let mut parts = read_parts(files, file, object, settings, kept)?;
    for (index, part) in parts.iter_mut().enumerate() {
        let read = kept::PartRead {
            index,
            name: part.name.clone(),
            kind: part.kind,
            own_filament: part.own_filament,
            transform: part.transform,
            mesh: part.mesh.clone(),
            text: part.text.clone(),
            svg: None,
        };
        let own = part.kept.get_or_insert_with(Default::default);
        Arc::make_mut(own).read = Some(read);
    }
    Ok(parts)
}

fn read_parts(
    files: &HashMap<String, ModelFile>,
    file: &str,
    object: &RawObject,
    settings: Option<&ObjectSettings>,
    kept: &ByComponent<PartKept>,
) -> Result<Vec<Part>, Error> {
    // Zero stands for "not chosen" at either level.
    let chosen = |extruder: Option<u32>| extruder.filter(|extruder| *extruder > 0);
    let object_filament =
        chosen(settings.and_then(|settings| settings.extruder)).unwrap_or(1) as usize;
    let components = match &object.body {
        Shape::Mesh(mesh, paint, seam, extras) => {
            return Ok(vec![Part {
                name: object.name.clone(),
                kind: PartKind::Normal,
                filament: object_filament,
                own_filament: None,
                mesh: mesh.clone(),
                paint: paint.clone(),
                seam: seam.clone(),
                transform: Transform::IDENTITY,
                decoration: false,
                text: None,
                svg: None,
                kept: Some(Arc::new(PartKept {
                    extras: extras.clone(),
                    ..PartKept::default()
                })),
            }]);
        }
        Shape::Components(components) => components,
    };

    let mut parts = Vec::new();
    for (index, component) in components.iter().enumerate() {
        let part_settings =
            settings.and_then(|settings| settings.parts.at(index, component.object));
        let mut leaves = Vec::new();
        let child_file = component.path.as_deref().map_or(file, part_key);
        flatten(
            files,
            child_file,
            component.object,
            component.transform,
            1,
            &mut leaves,
        )?;
        for (name, mesh, paint, seam, extras, transform) in leaves {
            let own =
                chosen(part_settings.and_then(|s| s.extruder)).map(|extruder| extruder as usize);
            let mut part_kept = kept
                .at(index, component.object)
                .cloned()
                .unwrap_or_default();
            part_kept.extras = extras;
            let text = TextVolume::from_entries(&part_kept.entries).map(Arc::new);
            parts.push(Part {
                text,
                svg: None,
                kept: Some(Arc::new(part_kept)),
                name: part_settings.and_then(|s| s.name.clone()).or(name),
                kind: part_settings.map_or(PartKind::Normal, |s| s.kind()),
                filament: own.unwrap_or(object_filament),
                own_filament: own,
                mesh,
                paint,
                seam,
                transform,
                decoration: part_settings.is_some_and(|s| s.decoration),
            });
        }
    }
    Ok(parts)
}

/// A mesh found under a component: its name, itself, its paint and where
/// it is placed.
type Leaf = (
    Option<String>,
    Arc<Mesh>,
    Option<Arc<Vec<Facet>>>,
    Option<Arc<Vec<SeamFacet>>>,
    Option<Arc<Extras>>,
    Transform,
);

fn flatten(
    files: &HashMap<String, ModelFile>,
    file: &str,
    id: u32,
    transform: Transform,
    depth: usize,
    leaves: &mut Vec<Leaf>,
) -> Result<(), Error> {
    if depth > MAX_COMPONENT_DEPTH {
        return Err(malformed(
            file,
            format!("components under object {id} nest more than {MAX_COMPONENT_DEPTH} deep"),
        ));
    }
    let object = find(files, file, id)?;
    match &object.body {
        Shape::Mesh(mesh, paint, seam, extras) => {
            leaves.push((
                object.name.clone(),
                mesh.clone(),
                paint.clone(),
                seam.clone(),
                extras.clone(),
                transform,
            ));
        }
        Shape::Components(components) => {
            for component in components {
                let child_file = component.path.as_deref().map_or(file, part_key);
                // The component is placed inside its parent, then the parent is placed.
                let placed = component.transform.then(&transform);
                flatten(
                    files,
                    child_file,
                    component.object,
                    placed,
                    depth + 1,
                    leaves,
                )?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
