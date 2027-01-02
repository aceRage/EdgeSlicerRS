//! What a project file holds beyond what [`crate::Project`] reads into its
//! objects, parts and plates, kept as the file has it so that a project
//! can be written back without losing it ([`crate::write`]): the settings
//! of each object and part, what each triangle carries (every kind of
//! paint), each plate's own settings and pictures, the files that go by
//! an object's place in the list or a plate's number, and every other
//! entry of the package.
//!
//! The reference writes all of this in `bbs_3mf.cpp`
//! (`_BBS_3MF_Exporter`); its reader is `_BBS_3MF_Importer`.

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::Arc,
};

use quick_xml::{Reader, events::Event};

use edge_config::{Settings, Value};
use edge_mesh::airbrush::Field;

use crate::ImageRecipe;
use crate::height_pattern::HeightPattern;
use crate::model_settings::ByComponent;
use crate::print_history::PRINT_HISTORY;
use crate::{
    Error, Object,
    xml::{attributes, malformed},
};

/// What a mesh's triangles carry besides their corners, by the
/// triangle's place in the mesh: the attributes as written
/// (` paint_color="4" paint_seam="8"`).
pub type Extras = Vec<(u32, Box<str>)>;

/// The errors repaired in a part's mesh (TriangleMesh.hpp `RepairedMeshErrors`),
/// as a project file's `mesh_stat` carries them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshStat {
    /// Edges joined by bringing their ends together.
    pub edges_fixed: u32,
    /// Triangles of no area taken out.
    pub degenerate_facets: u32,
    /// Triangles taken out, those of no area among them.
    pub facets_removed: u32,
    /// Triangles turned round.
    pub facets_reversed: u32,
    /// Edges shared by two triangles the wrong way round.
    pub backwards_edges: u32,
}

impl MeshStat {
    /// `RepairedMeshErrors::repaired`.
    pub fn repaired(&self) -> bool {
        self.count() > 0
    }

    /// The errors repaired, in all (`get_repaired_errors_count`).
    pub fn count(&self) -> u64 {
        [
            self.edges_fixed,
            self.degenerate_facets,
            self.facets_removed,
            self.facets_reversed,
            self.backwards_edges,
        ]
        .iter()
        .map(|&n| u64::from(n))
        .sum()
    }

    /// `RepairedMeshErrors::merge`.
    pub fn merge(&mut self, other: &MeshStat) {
        self.edges_fixed += other.edges_fixed;
        self.degenerate_facets += other.degenerate_facets;
        self.facets_removed += other.facets_removed;
        self.facets_reversed += other.facets_reversed;
        self.backwards_edges += other.backwards_edges;
    }

    /// From `<mesh_stat edges_fixed=".." .../>` (bbs_3mf.cpp
    /// `_handle_start_config_mesh_stat`: a figure missing is 0).
    fn parse(raw: &str) -> MeshStat {
        let figure = |name: &str| {
            let key = format!(" {name}=\"");
            raw.find(&key)
                .and_then(|at| {
                    let rest = &raw[at + key.len()..];
                    rest[..rest.find('"')?].trim().parse::<i64>().ok()
                })
                .map_or(0, |n| u32::try_from(n.max(0)).unwrap_or(u32::MAX))
        };
        MeshStat {
            edges_fixed: figure("edges_fixed"),
            degenerate_facets: figure("degenerate_facets"),
            facets_removed: figure("facets_removed"),
            facets_reversed: figure("facets_reversed"),
            backwards_edges: figure("backwards_edges"),
        }
    }

    /// As bbs_3mf.cpp writes it.
    fn written(&self) -> String {
        format!(
            r#"<mesh_stat edges_fixed="{}" degenerate_facets="{}" facets_removed="{}" facets_reversed="{}" backwards_edges="{}"/>"#,
            self.edges_fixed,
            self.degenerate_facets,
            self.facets_removed,
            self.facets_reversed,
            self.backwards_edges
        )
    }
}

/// One child of an object, a part or a plate in
/// `Metadata/model_settings.config`.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// `<metadata key=".." value=".."/>`, its key and value unescaped.
    Meta { key: String, value: String },
    /// Anything else (`mesh_stat`, an embossed text's description), as
    /// written.
    Raw(String),
}

impl Entry {
    pub(crate) fn key(&self) -> Option<&str> {
        match self {
            Entry::Meta { key, .. } => Some(key),
            Entry::Raw(_) => None,
        }
    }

    pub(crate) fn value_of<'a>(entries: &'a [Entry], wanted: &str) -> Option<&'a str> {
        entries.iter().find_map(|entry| match entry {
            Entry::Meta { key, value } if key == wanted => Some(value.as_str()),
            _ => None,
        })
    }
}

/// What an object of a file holds that [`crate::Object`] does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectKept {
    /// Its place in the file's list of objects, from 1: what the files
    /// below were written under.
    pub(crate) index: usize,
    /// How many copies it had.
    pub(crate) copies: usize,
    /// Whether it keeps its height over the bed, or under it, rather than
    /// being stood on it (`ModelObject::auto_drop` off).
    pub keeps_height: bool,
    /// Its metadata and settings (`name`, `extruder`, the settings set for
    /// it alone), in the file's order.
    pub(crate) entries: Vec<Entry>,
    /// Its line of `Metadata/layer_heights_profile.txt`, after the `|`.
    pub(crate) layer_heights: Option<String>,
    /// Inside its `<object>` of `Metadata/layer_config_ranges.xml`.
    pub(crate) layer_ranges: Option<String>,
    /// Its records of `Metadata/edgeslicer_height_patterns.json`.
    pub(crate) height_patterns: Vec<HeightPattern>,
    /// What "Image to object..." made it from
    /// (`Metadata/edgeslicer_image_objects.json`).
    pub(crate) image_recipe: Option<Arc<ImageRecipe>>,
    /// Its line of `Metadata/brim_ear_points.txt`, after the `|`.
    pub(crate) brim_points: Option<String>,
    /// Inside its `<object>` of `Metadata/cut_information.xml`.
    pub(crate) cut: Option<String>,
    /// Each copy's place in the assembly view (`<assemble_item>`'s
    /// `transform` and `offset`, as written), by the copy's place.
    pub(crate) assembly: Vec<Option<(String, String)>>,
    /// Each copy's `identify_id`, by the copy's place: the number the
    /// reference labels it with in G-code (`; model label id`).
    pub(crate) identify: Vec<Option<u32>>,
    /// The cut that made it, when it was kept editable
    /// (`Metadata/cut_recipe.xml`); the halves of one cut share it.
    pub(crate) recipe: Option<Arc<crate::CutRecipe>>,
    /// Its own `<recipe>` element as read, written back while `recipe` is
    /// the one read with it.
    pub(crate) recipe_element: Option<String>,
    /// The cut it is a result of, for one made here (one read keeps its
    /// cut information as written, `cut`).
    pub(crate) cut_id: Option<CutId>,
}

/// What ties the results of one cut together (ObjectID.hpp
/// `CutObjectBase`): the cut's number, how many objects it made less one
/// plus one (`check_sum`), and how many connectors it placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CutId {
    pub id: u64,
    pub check_sum: u64,
    pub connectors: u64,
}

/// A part a cut's connector made (Model.hpp `ModelVolume::CutInfo`): the
/// connector's kind (0 plug, 1 dowel, 2 snap, as the reference numbers
/// `CutConnectorType`) and its tolerances.
#[derive(Clone, Debug, PartialEq)]
pub struct CutConnectorInfo {
    pub kind: u32,
    pub radius_tolerance: f64,
    pub height_tolerance: f64,
    /// What else the reference writes on it (a pin's `processed` and
    /// `pushfit_*`), by name.
    pub extra: Vec<(String, f64)>,
}

/// What a part of a file holds that [`crate::Part`] does not. This is the
/// one keeper of a part's metadata: its settings ([`PartKept::settings`])
/// are read from here, and edits that move them (a part split, the last
/// part left of an object) go through here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartKept {
    /// Its `subtype` as written (`normal_part`, `modifier_part`, …).
    pub(crate) subtype: Option<String>,
    /// Its metadata and settings, and its other children, in order.
    pub(crate) entries: Vec<Entry>,
    /// What its mesh's triangles carry; shared by every part that uses
    /// the same mesh of the file. Only for the mesh it was read with.
    pub(crate) extras: Option<Arc<Extras>>,
    /// What the part was read as, to tell what has been edited since:
    /// none for a part the file did not hold as it is (a piece of a part
    /// split).
    pub(crate) read: Option<PartRead>,
    /// The mesh `extras` is of, where it was painted here rather than read
    /// with the part ([`crate::Part::with_paint`]).
    pub(crate) painted_on: Option<MeshOf>,
    /// The connector of a cut it is, when it is one.
    pub(crate) connector: Option<CutConnectorInfo>,
    /// What is sprayed on it with the Airbrush, and the mesh that is on.
    pub(crate) airbrush: Option<(MeshOf, Arc<Field>)>,
    /// Its layers of texture.
    pub(crate) textures: Option<Arc<crate::Textures>>,
    /// What it asks of seams as a Precise Seam part, where that was chosen
    /// here ([`crate::Part::with_precise_seam`]).
    pub(crate) seam: Option<crate::PreciseSeam>,
    /// The colours its mesh came in, of a file read with some: for the
    /// person to be asked about, and not written.
    pub(crate) look: Option<Arc<edge_mesh::obj::Look>>,
}

/// Where a part's mesh was read from (`ModelVolume::Source`): what "Reload
/// from disk" goes by.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// The file; its name alone where a project says no more (`source_file`).
    pub file: PathBuf,
    /// The object of the file and the part of that object, from 0; none for
    /// a part that is all there is in the file.
    pub of: Option<(usize, usize)>,
    /// How far the mesh was moved from where the file has it, which the
    /// reference does to have its middle at its origin (`mesh_offset`).
    pub offset: [f64; 3],
}

/// The metadata a [`Source`] is told in.
const SOURCE_FILE: &str = "source_file";
const SOURCE_OF: [&str; 2] = ["source_object_id", "source_volume_id"];
const SOURCE_OFFSET: [&str; 3] = ["source_offset_x", "source_offset_y", "source_offset_z"];

/// Takes the folder off the file a part was read from, for a file that is
/// not the person's own project.
pub(crate) fn without_folder(entries: &mut Vec<Entry>) {
    for entry in entries {
        if let Entry::Meta { key, value } = entry
            && key == SOURCE_FILE
            && let Some(at) = value.rfind(['/', '\\'])
        {
            value.drain(..=at);
        }
    }
}

/// A mesh, two being alike when they are the same mesh in memory.
#[derive(Clone, Debug)]
pub(crate) struct MeshOf(pub Arc<edge_mesh::Mesh>);

impl PartialEq for MeshOf {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A unit a mesh was written in and made millimetres from
/// (`ModelVolume::Source`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceUnit {
    Inches,
    Metres,
}

impl SourceUnit {
    pub const ALL: [SourceUnit; 2] = [SourceUnit::Inches, SourceUnit::Metres];

    /// How many millimetres one of it is.
    pub fn mm(self) -> f64 {
        match self {
            SourceUnit::Inches => 25.4,
            SourceUnit::Metres => 1000.0,
        }
    }

    fn key(self) -> &'static str {
        match self {
            SourceUnit::Inches => "source_in_inches",
            SourceUnit::Metres => "source_in_meters",
        }
    }
}

/// What was made millimetres of a part, which says how its file's mesh is
/// to be taken when it is read again. The reference knows the first alone;
/// it takes a part of the others for one that was not converted, which its
/// mesh is not, or is not any more to look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Converted {
    /// Its mesh, which is larger than the file's.
    Mesh,
    /// Its place in its object; the mesh is as large as the file's.
    Place,
    /// Its mesh, and its place then made as much smaller: it is as large as
    /// the file has it again.
    MeshPutBack,
}

impl Converted {
    const ALL: [Converted; 3] = [Converted::Mesh, Converted::Place, Converted::MeshPutBack];

    fn says(self) -> &'static str {
        match self {
            Converted::Mesh => "1",
            Converted::Place => "place",
            Converted::MeshPutBack => "mesh",
        }
    }
}

/// What a part was read as.
#[derive(Clone, Debug)]
pub(crate) struct PartRead {
    /// Its place among its object's parts in the file: what the cut
    /// connectors of `Metadata/cut_information.xml` go by.
    pub index: usize,
    pub name: Option<String>,
    pub kind: crate::PartKind,
    pub own_filament: Option<usize>,
    pub transform: edge_mesh::Transform,
    /// The mesh it was read with, which what its triangles carry is of.
    pub mesh: Arc<edge_mesh::Mesh>,
    /// The text it was read as, which its entries describe while the part
    /// still has it.
    pub text: Option<Arc<crate::TextVolume>>,
    /// The drawing it was read as, likewise.
    pub svg: Option<Arc<crate::SvgVolume>>,
}

impl PartialEq for PartRead {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
            && self.name == other.name
            && self.kind == other.kind
            && self.own_filament == other.own_filament
            && self.transform == other.transform
            && Arc::ptr_eq(&self.mesh, &other.mesh)
    }
}

/// What a part's metadata says that is not one of its settings: read into
/// [`crate::Part`], or about where it came from (bbs_3mf.cpp
/// `_generate_volumes_new`, the keys it takes before handing the rest to the
/// part's config).
const NOT_SETTINGS: [&str; 18] = [
    "name",
    "extruder",
    "matrix",
    "mesh_shared",
    "volume_type",
    "part_type",
    "precise_seam_type",
    "source_file",
    "source_object_id",
    "source_volume_id",
    "source_offset_x",
    "source_offset_y",
    "source_offset_z",
    "source_in_inches",
    "source_in_meters",
    "cad_body_file",
    "airbrush_field_file",
    "texture_displacement",
];

/// Where a Precise Seam part's settings are kept, dormant, in its metadata
/// (bbs_3mf.cpp `PRECISE_SEAM_CONFIG_PREFIX`).
pub(crate) const PRECISE_SEAM_PREFIX: &str = "precise_seam_config:";

/// Whether a part's metadata key is one of its settings.
pub(crate) fn is_setting(key: &str) -> bool {
    !key.is_empty() && !NOT_SETTINGS.contains(&key) && edge_config::unread(key).is_none()
}

/// What Bambu Studio's settings among `entries` say that is not read here,
/// each under the name it is kept by ([`edge_config::unread`]).
fn unread_in(entries: &[Entry]) -> Vec<(String, String)> {
    (entries.iter())
        .filter_map(|entry| match entry {
            Entry::Meta { key, value } if edge_config::unread(key).is_some() => {
                Some((key.clone(), value.clone()))
            }
            _ => None,
        })
        .collect()
}

/// What `entries` set, to look a value up in: a list as one.
fn set_in(entries: &[Entry]) -> Settings {
    let mut settings = Settings::default();
    for entry in entries {
        if let Entry::Meta { key, value } = entry
            && is_setting(key)
        {
            let items = value.split(',').map(|item| item.trim().to_owned());
            settings.insert(key.as_str(), Value::Many(items.collect()));
        }
    }
    settings
}

/// Fills in the "nil"s among an object's or a part's settings
/// ([`edge_config::settle_nil`]).
fn settle_nil(entries: &mut Vec<Entry>, parents: &[&Settings]) {
    entries.retain_mut(|entry| {
        let Entry::Meta { key, value } = entry else {
            return true;
        };
        if !is_setting(key) || !value.contains("nil") {
            return true;
        }
        let mut pair = vec![(key.clone(), std::mem::take(value))];
        edge_config::settle_nil(&mut pair, parents);
        match pair.pop() {
            Some((_, settled)) => {
                *value = settled;
                true
            }
            None => false,
        }
    });
}

/// Fills in the "nil"s in what the parts of an object and its height ranges
/// set, and then in what it sets itself, from the object and the
/// project's settings (BambuConfigCompat.cpp `OverrideScope`): a setting
/// that does not apply to a nozzle is there what it would be without it.
pub(crate) fn settle_object(object: &mut Object, project: Option<&Settings>) {
    let nothing = Settings::default();
    let project = project.unwrap_or(&nothing);
    let own = (object.kept.as_deref()).map_or_else(Settings::default, |kept| set_in(&kept.entries));
    let has_nil = |entries: &[Entry]| {
        (entries.iter())
            .any(|entry| matches!(entry, Entry::Meta { value, .. } if value.contains("nil")))
    };
    for part in &mut object.parts {
        if let Some(kept) = &mut part.kept
            && has_nil(&kept.entries)
        {
            settle_nil(&mut Arc::make_mut(kept).entries, &[&own, project]);
        }
    }
    if let Some(kept) = &mut object.kept {
        if kept
            .layer_ranges
            .as_deref()
            .is_some_and(|text| text.contains("nil"))
        {
            let mut ranges = kept.ranges_with_unread();
            let mut any = false;
            for range in &mut ranges {
                any |= edge_config::settle_nil(&mut range.settings, &[&own, project]);
            }
            if any {
                *kept = Arc::new(kept.with_height_ranges(&ranges));
            }
        }
        if has_nil(&kept.entries) {
            settle_nil(&mut Arc::make_mut(kept).entries, &[project]);
        }
    }
}

/// An object's or a part's entries with its settings under today's names
/// and values ([`edge_config::renamed`]: Bambu Studio's, and those of
/// older versions), together where the first of them stands. What is not
/// read stays, under a name of its own.
fn read_as_ours(entries: &mut Vec<Entry>) {
    // A part kept as a Precise Seam part has them under a prefix.
    let bare = |key: &str| key.strip_prefix(PRECISE_SEAM_PREFIX).map(str::to_owned);
    let found: Vec<(String, String)> = (entries.iter())
        .filter_map(|entry| match entry {
            Entry::Meta { key, value } if is_setting(key) => {
                Some((bare(key).unwrap_or_else(|| key.clone()), value.clone()))
            }
            _ => None,
        })
        .collect();
    let (ours, unread) = edge_config::renamed(found.clone());
    if unread.is_empty() && ours == found {
        return;
    }
    let seam = (entries.iter()).any(|entry| entry.key().is_some_and(|key| bare(key).is_some()));
    let at = (entries.iter())
        .position(|entry| entry.key().is_some_and(is_setting))
        .unwrap_or(0);
    entries.retain(|entry| !entry.key().is_some_and(is_setting));
    let prefix = if seam { PRECISE_SEAM_PREFIX } else { "" };
    let ours = ours.into_iter().map(|(key, value)| Entry::Meta {
        key: format!("{prefix}{key}"),
        value,
    });
    let unread = (unread.into_iter()).map(|(key, value)| Entry::Meta { key, value });
    entries.splice(at..at, ours.chain(unread));
}

impl PartKept {
    /// What its settings of Bambu Studio's say that is not read here.
    pub fn unread(&self) -> Vec<(String, String)> {
        unread_in(&self.entries)
    }

    /// What its mesh's triangles carry, as the file has it.
    pub fn extras(&self) -> Option<&Arc<Extras>> {
        self.extras.as_ref()
    }

    /// The part's own settings as the file carries them: every key and
    /// value of its metadata but those read into the part (its name, type,
    /// filament, matrix) and those about where it came from, in the file's
    /// order. Nothing here slices by them; they are written back with the
    /// part.
    pub fn settings(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Meta { key, value } if is_setting(key) => {
                    // A Precise Seam part's, kept dormant under a prefix.
                    let key = key.strip_prefix(PRECISE_SEAM_PREFIX).unwrap_or(key);
                    Some((key.to_owned(), value.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// What one piece of the part keeps when it is split (Model.cpp
    /// `ModelVolume::split`): its kind and settings, as each piece is a copy
    /// of the part; not where it came from (`source` is reset), its text
    /// (`text_configuration` is reset), what its triangles carry (the
    /// facets are reset) or its matrix and mesh statistics, which are of
    /// the piece.
    pub fn piece(&self) -> PartKept {
        let entries = self
            .entries
            .iter()
            .filter(|entry| match entry {
                Entry::Meta { key, .. } => {
                    !(key.starts_with("source_") || key == "matrix" || key == "name")
                }
                // Its text and its shape (`text_configuration` and
                // `emboss_shape` are reset).
                Entry::Raw(raw) => {
                    !(raw.starts_with("<mesh_stat")
                        || is_text(raw)
                        || raw.starts_with("<slic3rpe:shape"))
                }
            })
            .cloned()
            .collect();
        PartKept {
            subtype: self.subtype.clone(),
            entries,
            extras: None,
            read: None,
            painted_on: None,
            connector: None,
            airbrush: None,
            textures: self.textures.clone(),
            seam: self.seam,
            look: None,
        }
    }

    /// What the part's `mesh_stat` says was repaired in its mesh (bbs_3mf.cpp
    /// `MESH_STAT_TAG`, read into `TriangleMeshStats::repaired_errors`); all
    /// none when it has none or a figure is not a number.
    pub fn mesh_stat(&self) -> MeshStat {
        self.entries
            .iter()
            .find_map(|entry| match entry {
                Entry::Raw(raw) if raw.starts_with("<mesh_stat") => Some(MeshStat::parse(raw)),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The part with another mesh in place of its own (`ModelVolume::set_mesh`
    /// after `Plater::clear_before_change_mesh`): what its triangles carried
    /// is let go, as it was of the old triangles, and its `mesh_stat` is
    /// `stat`, the new mesh's (the reference's `TriangleMesh(its, errors)`).
    /// Its settings, kind and where it came from stay.
    pub fn with_new_mesh(&self, stat: MeshStat) -> PartKept {
        let mut entries: Vec<Entry> = self
            .entries
            .iter()
            .filter(|entry| !matches!(entry, Entry::Raw(raw) if raw.starts_with("<mesh_stat")))
            .cloned()
            .collect();
        entries.push(Entry::Raw(stat.written()));
        PartKept {
            subtype: self.subtype.clone(),
            entries,
            extras: None,
            read: self.read.clone(),
            painted_on: None,
            connector: self.connector.clone(),
            airbrush: None,
            textures: self.textures.clone(),
            seam: self.seam,
            look: None,
        }
    }

    /// The unit its mesh was written in, and what was made millimetres of
    /// it here or in the reference (`source_in_inches`,
    /// `source_in_meters`).
    pub fn converted(&self) -> Option<(SourceUnit, Converted)> {
        SourceUnit::ALL.into_iter().find_map(|unit| {
            let says = Entry::value_of(&self.entries, unit.key())?;
            let how = (Converted::ALL.into_iter()).find(|how| how.says() == says)?;
            Some((unit, how))
        })
    }

    /// The unit it is shown as converted from.
    pub fn source_unit(&self) -> Option<SourceUnit> {
        (self.converted())
            .filter(|(_, how)| *how != Converted::MeshPutBack)
            .map(|(unit, _)| unit)
    }

    /// The part as converted from a unit, or from none any more.
    pub fn written_in(mut self, unit: Option<(SourceUnit, Converted)>) -> PartKept {
        (self.entries).retain(|entry| {
            !SourceUnit::ALL
                .iter()
                .any(|unit| entry.key() == Some(unit.key()))
        });
        self.entries.extend(unit.map(|(unit, how)| Entry::Meta {
            key: unit.key().to_owned(),
            value: how.says().to_owned(),
        }));
        self
    }

    /// The colours its mesh came in, until they were asked about.
    pub fn look(&self) -> Option<&Arc<edge_mesh::obj::Look>> {
        self.look.as_ref()
    }

    /// The part with a look of its file's, or with none any more.
    pub fn with_look(mut self, look: Option<Arc<edge_mesh::obj::Look>>) -> PartKept {
        self.look = look;
        self
    }

    /// Where its mesh was read from, when that was a file.
    pub fn source(&self) -> Option<Source> {
        let of = |key| Entry::value_of(&self.entries, key);
        let file = of(SOURCE_FILE).filter(|name| !name.is_empty())?;
        let [object, part] = SOURCE_OF.map(|key| of(key)?.trim().parse::<usize>().ok());
        Some(Source {
            file: file.into(),
            of: object.zip(part),
            offset: SOURCE_OFFSET.map(|key| {
                (of(key).and_then(|at| at.trim().parse::<f64>().ok()))
                    .filter(|at| at.is_finite())
                    .unwrap_or(0.0)
            }),
        })
    }

    /// The part as read from a file, or from none.
    pub fn with_source(mut self, source: Option<&Source>) -> PartKept {
        self.entries.retain(|entry| {
            entry.key().is_none_or(|key| {
                key != SOURCE_FILE && !SOURCE_OF.contains(&key) && !SOURCE_OFFSET.contains(&key)
            })
        });
        let Some(source) = source else {
            return self;
        };
        let meta = |key: &str, value: String| Entry::Meta {
            key: key.to_owned(),
            value,
        };
        let of = match source.of {
            Some((object, part)) => [object.to_string(), part.to_string()],
            None => ["-1".to_owned(), "-1".to_owned()],
        };
        let entries = std::iter::once(meta(
            SOURCE_FILE,
            source.file.to_string_lossy().into_owned(),
        ))
        .chain((SOURCE_OF.iter().zip(of)).map(|(key, value)| meta(key, value)))
        .chain(
            (SOURCE_OFFSET.iter().zip(source.offset))
                .map(|(key, value)| meta(key, value.to_string())),
        );
        // Before what the reference writes after them, the mesh's
        // statistics.
        let at = (self.entries.iter())
            .position(|entry| matches!(entry, Entry::Raw(_)))
            .unwrap_or(self.entries.len());
        self.entries.splice(at..at, entries);
        self
    }

    /// A part made as a cut's connector.
    pub fn of_connector(info: CutConnectorInfo) -> PartKept {
        PartKept {
            connector: Some(info),
            ..PartKept::default()
        }
    }

    /// The connector of a cut the part is, when it is one.
    pub fn connector(&self) -> Option<&CutConnectorInfo> {
        self.connector.as_ref()
    }

    /// The part without one of its settings.
    pub fn without_setting(&self, key: &str) -> PartKept {
        let mut part = self.clone();
        part.entries.retain(|entry| entry.key() != Some(key));
        part
    }

    /// The part as one that is no cut's connector.
    pub fn without_connector(&self) -> PartKept {
        PartKept {
            connector: None,
            ..self.clone()
        }
    }

    /// The part without its settings: what is left of it once they are
    /// given to its object.
    pub fn without_settings(&self) -> PartKept {
        PartKept {
            entries: self
                .entries
                .iter()
                .filter(|entry| !matches!(entry, Entry::Meta { key, .. } if is_setting(key)))
                .cloned()
                .collect(),
            ..self.clone()
        }
    }
}

/// The settings of an object, a part or a height range that name a
/// filament, 0 being "default" (MixedFilamentConfigRemap.hpp
/// `remap_model_config_filament_ids`): `extruder` and the feature filaments,
/// and, which is not in the reference's list there, the filament an object's
/// own filament values are for.
const FILAMENT_KEYS: [&str; 12] = [
    "extruder",
    "wall_filament",
    "outer_wall_filament",
    "sparse_infill_filament",
    "solid_infill_filament",
    "top_surface_filament",
    "bottom_surface_filament",
    "ironing_filament",
    "support_filament",
    "support_interface_filament",
    "brim_filament_id",
    "obj_override_filament",
];

/// Entries with the filaments they name renumbered by `map` (old number
/// from 1 to new, 0 for none): a feature filament that is gone is taken
/// out, so the project's own takes effect, and an `extruder` that is gone
/// becomes 0, "default", as MixedFilamentConfigRemap.hpp does it.
fn renumbered(entries: &[Entry], map: &dyn Fn(usize) -> usize) -> Vec<Entry> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Meta { key, value } if FILAMENT_KEYS.contains(&key.as_str()) => {
                match value.trim().parse::<usize>() {
                    Ok(0) | Err(_) => Some(entry.clone()),
                    Ok(old) => match map(old) {
                        0 if key != "extruder" => None,
                        new => Some(Entry::Meta {
                            key: key.clone(),
                            value: new.to_string(),
                        }),
                    },
                }
            }
            _ => Some(entry.clone()),
        })
        .collect()
}

/// A height range's settings (`<option opt_key="extruder">2</option>`)
/// with the filaments they name renumbered as [`renumbered`] does.
fn renumbered_ranges(text: &str, map: &dyn Fn(usize) -> usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<option opt_key=\"") {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let Some(close) = tail.find("</option>") else {
            out.push_str(tail);
            return out;
        };
        let element = &tail[..close + "</option>".len()];
        rest = &tail[element.len()..];
        let key = element["<option opt_key=\"".len()..]
            .split('"')
            .next()
            .unwrap_or_default();
        let value_at = element.find('>').map_or(0, |at| at + 1);
        let value = &element[value_at..close];
        match (FILAMENT_KEYS.contains(&key), value.trim().parse::<usize>()) {
            (true, Ok(old)) if old > 0 => match map(old) {
                0 if key != "extruder" => {}
                new => {
                    out.push_str(&element[..value_at]);
                    out.push_str(&new.to_string());
                    out.push_str("</option>");
                }
            },
            _ => out.push_str(element),
        }
    }
    out.push_str(rest);
    out
}

impl PartKept {
    /// The part with the filaments it names renumbered by `map` (old
    /// number from 1 to new, 0 for none): the feature filaments of its
    /// settings, and what its triangles are painted with, a colour that
    /// is gone left unpainted (Plater.cpp `on_filaments_delete`).
    pub fn with_filaments(&self, map: &dyn Fn(usize) -> usize) -> PartKept {
        PartKept {
            entries: renumbered(&self.entries, map),
            ..self.repainted(map)
        }
    }

    /// The part with what it is painted and sprayed with renumbered by
    /// `map`, as [`PartKept::with_filaments`] does, and its settings as
    /// they are.
    pub fn repainted(&self, map: &dyn Fn(usize) -> usize) -> PartKept {
        let paint = |filament: u8| -> u8 {
            match filament {
                0 => 0,
                old => u8::try_from(map(usize::from(old))).unwrap_or(0),
            }
        };
        let extras = self.extras.as_ref().map(|extras| {
            Arc::new(
                extras
                    .iter()
                    .filter_map(|(triangle, attributes)| {
                        let rewritten = rewrite_paint(attributes, &paint)?;
                        Some((*triangle, rewritten))
                    })
                    .collect::<Extras>(),
            )
        });
        // What is sprayed goes by the same numbers; the reference leaves it
        // as it is (Model.cpp `remap_extruder_ids`), and its next bake
        // brings the old ones back.
        let airbrush = self.airbrush.as_ref().map(|(mesh, field)| {
            let codes = |extras: &Option<Arc<Extras>>| {
                (extras.as_ref()).map_or_else(Vec::new, |extras| {
                    crate::paint::codes_in(extras, crate::PaintKind::Color)
                })
            };
            let mut field = (**field).clone();
            field.renumber(&paint, &codes(&self.extras), &codes(&extras));
            (mesh.clone(), Arc::new(field))
        });
        PartKept {
            extras,
            airbrush,
            ..self.clone()
        }
    }
}

/// A triangle's attributes with its `paint_color` renumbered; none when
/// nothing is left on it.
fn rewrite_paint(attributes: &str, map: &dyn Fn(u8) -> u8) -> Option<Box<str>> {
    const KEY: &str = " paint_color=\"";
    let Some(start) = attributes.find(KEY) else {
        return Some(attributes.into());
    };
    let value_at = start + KEY.len();
    let Some(length) = attributes[value_at..].find('"') else {
        return Some(attributes.into());
    };
    let code = &attributes[value_at..value_at + length];
    let rest = &attributes[value_at + length + 1..];
    let out = match crate::paint::remap(code, map) {
        None => return Some(attributes.into()),
        Some(None) => format!("{}{rest}", &attributes[..start]),
        Some(Some(code)) => format!("{}{KEY}{code}\"{rest}", &attributes[..start]),
    };
    (!out.trim().is_empty()).then(|| out.into())
}

impl ObjectKept {
    /// The object with the filaments its settings and its height ranges
    /// name renumbered by `map`, as [`PartKept::with_filaments`] does.
    pub fn with_filaments(&self, map: &dyn Fn(usize) -> usize) -> ObjectKept {
        ObjectKept {
            entries: renumbered(&self.entries, map),
            layer_ranges: self
                .layer_ranges
                .as_deref()
                .map(|ranges| renumbered_ranges(ranges, map)),
            height_patterns: (self.height_patterns.iter())
                .map(|pattern| pattern.with_filaments(map))
                .collect(),
            ..self.clone()
        }
    }
}

impl ObjectKept {
    /// The object's own settings as the file carries them: every key and
    /// value of its metadata but its name and filament, in the file's
    /// order, as [`PartKept::settings`] has a part's.
    pub fn settings(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter_map(|entry| match entry {
                Entry::Meta { key, value } if is_setting(key) => Some((key.clone(), value.clone())),
                _ => None,
            })
            .collect()
    }

    /// The object's height ranges (`Metadata/layer_config_ranges.xml`,
    /// read as bbs_3mf.cpp `_extract_layer_config_ranges_from_archive`
    /// reads them): each range's bottom and top in the object's own
    /// heights, and what it sets, in the file's order. A range whose
    /// heights cannot be read is left out, as the reference leaves it.
    pub fn layer_ranges(&self) -> Vec<LayerRange> {
        let mut ranges = self.ranges_with_unread();
        for range in &mut ranges {
            (range.settings).retain(|(key, _)| edge_config::unread(key).is_none());
        }
        ranges
    }

    /// Its height ranges, and among what each sets what is not read here
    /// ([`edge_config::unread`]).
    pub fn ranges_with_unread(&self) -> Vec<LayerRange> {
        (self.layer_ranges.as_deref())
            .map(parse_ranges)
            .unwrap_or_default()
    }

    /// What its settings of Bambu Studio's say that is not read here.
    pub fn unread(&self) -> Vec<(String, String)> {
        unread_in(&self.entries)
    }
}

impl ObjectKept {
    /// The object without its settings and its height ranges, those of a
    /// "Color Pattern..." among them: its name and filament stay.
    pub fn without_settings(&self) -> ObjectKept {
        ObjectKept {
            layer_ranges: None,
            height_patterns: Vec::new(),
            ..self.without(&|_, _| true).0
        }
    }

    /// The object without the settings, its height ranges' among them, for
    /// which `out` says so, and how many went.
    pub fn without(&self, out: &dyn Fn(&str, &str) -> bool) -> (ObjectKept, usize) {
        let (entries, mut gone) = sifted(&self.entries, out);
        let layer_ranges = (self.layer_ranges.as_deref()).map(|ranges| {
            let (left, more) = sifted_ranges(ranges, out);
            gone += more;
            left
        });
        let object = ObjectKept {
            entries,
            layer_ranges,
            ..self.clone()
        };
        (object, gone)
    }
}

impl PartKept {
    /// The part without the settings for which `out` says so, and how many
    /// went.
    pub fn without(&self, out: &dyn Fn(&str, &str) -> bool) -> (PartKept, usize) {
        let (entries, gone) = sifted(&self.entries, out);
        let part = PartKept {
            entries,
            ..self.clone()
        };
        (part, gone)
    }
}

/// The entries but the settings `out` names, and how many those were.
fn sifted(entries: &[Entry], out: &dyn Fn(&str, &str) -> bool) -> (Vec<Entry>, usize) {
    let left: Vec<Entry> = (entries.iter())
        .filter(|entry| {
            !matches!(entry, Entry::Meta { key, value } if is_setting(key) && out(key, value))
        })
        .cloned()
        .collect();
    let gone = entries.len() - left.len();
    (left, gone)
}

/// Height ranges without the settings `out` names, and how many those were.
fn sifted_ranges(text: &str, out: &dyn Fn(&str, &str) -> bool) -> (String, usize) {
    const START: &str = "<option opt_key=\"";
    const END: &str = "</option>";
    let (mut left, mut gone) = (String::with_capacity(text.len()), 0);
    let mut rest = text;
    while let Some(start) = rest.find(START) {
        let Some(length) = rest[start..].find(END) else {
            break;
        };
        let element = &rest[start..start + length + END.len()];
        let key = element[START.len()..].split('"').next().unwrap_or_default();
        let value_at = element.find('>').map_or(0, |at| at + 1);
        if out(key, &element[value_at..length.max(value_at)]) {
            left.push_str(&rest[..start]);
            gone += 1;
        } else {
            left.push_str(&rest[..start + element.len()]);
        }
        rest = &rest[start + element.len()..];
    }
    left.push_str(rest);
    (left, gone)
}

/// One height range of an object: a band of its height with settings of
/// its own (the reference's `t_layer_config_ranges`, "height range" in
/// its object list).
#[derive(Clone, Debug, PartialEq)]
pub struct LayerRange {
    /// Bottom and top, in mm, measured in the object's own heights.
    pub min_z: f64,
    pub max_z: f64,
    /// What it sets, key and value as written.
    pub settings: Vec<(String, String)>,
}

/// The ranges inside one `<object>` of `Metadata/layer_config_ranges.xml`.
fn parse_ranges(text: &str) -> Vec<LayerRange> {
    let attribute = |tag: &str, name: &str| -> Option<String> {
        let at = tag.find(&format!("{name}=\""))? + name.len() + 2;
        let rest = &tag[at..];
        Some(rest[..rest.find('"')?].to_owned())
    };
    let unescape = |value: &str| -> String {
        quick_xml::escape::unescape(value)
            .map(|text| text.into_owned())
            .unwrap_or_else(|_| value.to_owned())
    };
    let mut ranges = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<range") {
        let tail = &rest[start..];
        let Some(head_end) = tail.find('>') else {
            break;
        };
        let head = &tail[..head_end];
        let (body, next) = if head.ends_with('/') {
            ("", &tail[head_end + 1..])
        } else {
            match tail.find("</range>") {
                Some(close) => (
                    &tail[head_end + 1..close],
                    &tail[close + "</range>".len()..],
                ),
                None => (&tail[head_end + 1..], ""),
            }
        };
        rest = next;
        let height =
            |name| attribute(head, name).and_then(|value| value.trim().parse::<f64>().ok());
        let (Some(min_z), Some(max_z)) = (height("min_z"), height("max_z")) else {
            continue;
        };
        let mut settings = Vec::new();
        let mut options = body;
        while let Some(at) = options.find("<option") {
            let element = &options[at..];
            let Some(open_end) = element.find('>') else {
                break;
            };
            let key = attribute(&element[..open_end], "opt_key").unwrap_or_default();
            let after = &element[open_end + 1..];
            let close = after.find("</option>").unwrap_or(after.len());
            if !key.is_empty() {
                settings.push((unescape(&key), unescape(after[..close].trim())));
            }
            options = &after[close..];
        }
        let (mut settings, unread) = edge_config::renamed(settings);
        settings.extend(unread);
        ranges.push(LayerRange {
            min_z,
            max_z,
            settings,
        });
    }
    ranges
}

/// Whether an entry of a part is its text's description (bbs_3mf.cpp
/// `TEXT_TAG`).
fn is_text(raw: &str) -> bool {
    raw.starts_with("<slic3rpe:text")
}

/// Whether an entry of a part describes its text or its shape.
pub(crate) fn is_text_or_shape(entry: &Entry) -> bool {
    matches!(entry, Entry::Raw(raw) if crate::text::is_text_entry(raw))
}

impl ObjectKept {
    /// What each object a cut makes of this one keeps of it: its settings,
    /// height ranges, variable layer heights and brim ears, as the
    /// reference's halves are copies of the object (Model.cpp
    /// `ModelObject::clone_for_cut`, `assign_copy`). Not its place in the
    /// file (it is a new object, so what goes by place is not its), its cut
    /// information (a plain cut's halves are not cut objects to the
    /// reference: GLGizmoCut.cpp sets `InvalidateCutInfo` for them), nor
    /// where its copies stood in the assembly view or their labels. Nor the
    /// picture it was made from, which the reference leaves on a half: made
    /// again, the half would be the whole.
    pub fn cut_half(&self) -> ObjectKept {
        ObjectKept {
            index: 0,
            cut: None,
            assembly: Vec::new(),
            identify: Vec::new(),
            recipe: None,
            recipe_element: None,
            cut_id: None,
            image_recipe: None,
            ..self.clone()
        }
    }

    /// The cut it is a result of, when it is a cut object: made here, or
    /// read from its `<cut_id>`.
    pub fn cut_id(&self) -> Option<CutId> {
        if self.cut_id.is_some() {
            return self.cut_id;
        }
        let text = self.cut.as_deref()?;
        let at = text.find("<cut_id")?;
        let end = text[at..].find('>')? + at;
        let tag = &text[at..end];
        let value = |name: &str| -> Option<u64> {
            let key = format!("{name}=\"");
            let from = tag.find(&key)? + key.len();
            let to = tag[from..].find('"')? + from;
            tag[from..to].trim().parse().ok()
        };
        Some(CutId {
            id: value("id")?,
            check_sum: value("check_sum").unwrap_or(1),
            connectors: value("connectors_cnt").unwrap_or(0),
        })
    }

    /// The object as a result of the cut `cut_id`.
    pub fn with_cut_id(&self, cut_id: Option<CutId>) -> ObjectKept {
        ObjectKept {
            cut: None,
            cut_id,
            ..self.clone()
        }
    }

    /// Each connector its cut information names: the part's place in the
    /// file and what it is.
    pub(crate) fn read_connectors(&self) -> Vec<(usize, CutConnectorInfo)> {
        let Some(text) = self.cut.as_deref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(at) = rest.find("<connector ") {
            let end = rest[at..].find('>').map_or(rest.len(), |end| end + at);
            let tag = &rest[at..end];
            let value = |name: &str| -> Option<f64> {
                let key = format!(" {name}=\"");
                let from = tag.find(&key)? + key.len();
                let to = tag[from..].find('"')? + from;
                tag[from..to].trim().parse().ok()
            };
            // Every other attribute, as a number.
            let mut extra = Vec::new();
            for piece in tag.split('"').collect::<Vec<_>>().chunks(2) {
                if let [name, number] = piece
                    && let Some(name) = name.trim().strip_suffix('=')
                    && !["volume_id", "type", "r_tolerance", "h_tolerance"].contains(&name)
                    && let Ok(number) = number.trim().parse::<f64>()
                {
                    extra.push((name.trim().to_owned(), number));
                }
            }
            if let (Some(volume), Some(kind)) = (value("volume_id"), value("type")) {
                out.push((
                    volume as usize,
                    CutConnectorInfo {
                        kind: kind as u32,
                        radius_tolerance: value("r_tolerance").unwrap_or(0.0),
                        height_tolerance: value("h_tolerance").unwrap_or(0.0),
                        extra,
                    },
                ));
            }
            rest = &rest[end..];
        }
        out
    }

    /// The cut that made the object, when it was kept editable.
    pub fn recipe(&self) -> Option<&Arc<crate::CutRecipe>> {
        self.recipe.as_ref()
    }

    /// The object as made by the cut `recipe` describes.
    pub fn with_recipe(&self, recipe: Option<Arc<crate::CutRecipe>>) -> ObjectKept {
        ObjectKept {
            recipe,
            recipe_element: None,
            ..self.clone()
        }
    }

    /// What one object made of several has of them (GUI_ObjectList.cpp
    /// `merge`): the settings of each that those before it do not set, and
    /// their height ranges the same way. What goes by a triangle, a layer
    /// or a place in the file is left behind.
    pub fn assembled(sources: &[&ObjectKept]) -> ObjectKept {
        let mut made = ObjectKept::default();
        let mut ranges: Vec<LayerRange> = Vec::new();
        for source in sources {
            for entry in &source.entries {
                if let Entry::Meta { key, .. } = entry
                    && is_setting(key)
                    && !made.entries.iter().any(|held| held.key() == Some(key))
                {
                    made.entries.push(entry.clone());
                }
            }
            for range in source.ranges_with_unread() {
                let same =
                    |held: &LayerRange| (held.min_z, held.max_z) == (range.min_z, range.max_z);
                if !ranges.iter().any(same) {
                    ranges.push(range);
                }
            }
        }
        if !ranges.is_empty() {
            ranges.sort_by(|a, b| (a.min_z.total_cmp(&b.min_z)).then(a.max_z.total_cmp(&b.max_z)));
            made = made.with_height_ranges(&ranges);
        }
        made
    }

    /// The object with a part's settings given to it, each set over what
    /// the object had: what the reference does when one part is left of an
    /// object (GUI_ObjectList.cpp `del_subobject_from_object`,
    /// `object->config.apply(last_volume->config)`).
    pub fn with_settings_of(&self, part: &PartKept) -> ObjectKept {
        let mut object = self.clone();
        for (key, value) in part.settings() {
            object = object.with_setting(&key, &value);
        }
        object
    }

    /// The object with one setting of its own, in place of the one it has.
    pub fn with_setting(&self, key: &str, value: &str) -> ObjectKept {
        let mut object = self.clone();
        let own = Entry::Meta {
            key: key.to_owned(),
            value: value.to_owned(),
        };
        match (object.entries.iter_mut()).find(|entry| entry.key() == Some(key)) {
            Some(entry) => *entry = own,
            None => object.entries.push(own),
        }
        object
    }
}

/// The pictures of a plate: what each is and its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Picture {
    /// `plate_N.png`, `thumbnail_file`.
    Plate,
    /// `plate_N_small.png`.
    Small,
    /// `plate_no_light_N.png`, `thumbnail_no_light_file`.
    NoLight,
    /// `top_N.png`, `top_file`.
    Top,
    /// `pick_N.png`, `pick_file`.
    Pick,
}

impl Picture {
    pub(crate) const ALL: [Picture; 5] = [
        Picture::Plate,
        Picture::Small,
        Picture::NoLight,
        Picture::Top,
        Picture::Pick,
    ];

    pub(crate) fn file(self, plate: u32) -> String {
        match self {
            Picture::Plate => format!("Metadata/plate_{plate}.png"),
            Picture::Small => format!("Metadata/plate_{plate}_small.png"),
            Picture::NoLight => format!("Metadata/plate_no_light_{plate}.png"),
            Picture::Top => format!("Metadata/top_{plate}.png"),
            Picture::Pick => format!("Metadata/pick_{plate}.png"),
        }
    }

    /// The plate's metadata that names it, for those that have one.
    pub(crate) fn key(self) -> Option<&'static str> {
        match self {
            Picture::Plate => Some("thumbnail_file"),
            Picture::Small => None,
            Picture::NoLight => Some("thumbnail_no_light_file"),
            Picture::Top => Some("top_file"),
            Picture::Pick => Some("pick_file"),
        }
    }

    /// Which picture of which plate an entry's name is.
    pub(crate) fn of(name: &str) -> Option<(Picture, u32)> {
        let rest = name.strip_prefix("Metadata/")?.strip_suffix(".png")?;
        let number = |text: &str| text.parse::<u32>().ok();
        if let Some(n) = rest.strip_prefix("plate_no_light_") {
            return Some((Picture::NoLight, number(n)?));
        }
        if let Some(n) = rest.strip_prefix("top_") {
            return Some((Picture::Top, number(n)?));
        }
        if let Some(n) = rest.strip_prefix("pick_") {
            return Some((Picture::Pick, number(n)?));
        }
        let n = rest.strip_prefix("plate_")?;
        match n.strip_suffix("_small") {
            Some(n) => Some((Picture::Small, number(n)?)),
            None => Some((Picture::Plate, number(n)?)),
        }
    }
}

/// A plate's pictures, by what each is.
pub(crate) type Pictures = Vec<(Picture, Arc<Vec<u8>>)>;

/// What a plate of a file holds that [`crate::Plate`] does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlateKept {
    /// The plate's number in the file.
    pub(crate) id: u32,
    /// Its own settings and metadata (`locked`, `bed_type`,
    /// `print_sequence`, …), in order, without those written afresh: its
    /// number and name, its pictures, its G-code, its copies.
    pub(crate) entries: Vec<Entry>,
    /// Its pictures, when they still show it.
    pub(crate) pictures: Pictures,
}

impl PlateKept {
    /// The same plate's own settings, without its pictures: for a plate
    /// that no longer looks as they show it.
    pub fn without_pictures(&self) -> Self {
        Self {
            pictures: Vec::new(),
            ..self.clone()
        }
    }

    /// The same plate's own settings with the pictures `drawn` of it in
    /// place of those it had; those that are empty are left out.
    pub fn with_drawn(&self, drawn: &crate::Pictures) -> Self {
        let pictures = [
            (Picture::Plate, &drawn.plate),
            (Picture::Small, &drawn.small),
            (Picture::NoLight, &drawn.no_light),
            (Picture::Top, &drawn.top),
            (Picture::Pick, &drawn.pick),
        ];
        Self {
            pictures: (pictures.into_iter())
                .filter(|(_, bytes)| !bytes.is_empty())
                .map(|(picture, bytes)| (picture, Arc::new(bytes.clone())))
                .collect(),
            ..self.clone()
        }
    }

    /// Whether it has the picture its plate is shown by (`plate_N.png`).
    pub fn has_cover(&self) -> bool {
        (self.pictures.iter()).any(|(picture, _)| *picture == Picture::Plate)
    }

    /// Whether it has pictures of itself.
    pub fn has_pictures(&self) -> bool {
        !self.pictures.is_empty()
    }

    /// What a plate the file did not have holds: what the writer writes
    /// for one (`locked`, its first layer's order when it sets one, the
    /// filament map), so that keeping it changes nothing in the file. `id`
    /// is the plate's number.
    pub fn fresh(id: u32, first_layer_sequence: &[u32]) -> Self {
        let meta = |key: &str, value: String| Entry::Meta {
            key: key.to_owned(),
            value,
        };
        let mut entries = vec![meta("locked", "false".into())];
        if !first_layer_sequence.is_empty() {
            let order: Vec<String> = first_layer_sequence.iter().map(u32::to_string).collect();
            entries.push(meta("first_layer_print_sequence", order.join(" ")));
        }
        entries.push(meta("filament_map_mode", "Auto For Flush".into()));
        entries.push(meta("filament_maps", "1".into()));
        Self {
            id,
            entries,
            ..Self::default()
        }
    }

    /// One of the plate's own settings or metadata as the file has it
    /// (`locked`, `bed_type`, `print_sequence`, `spiral_mode`, …).
    pub fn value(&self, key: &str) -> Option<&str> {
        Entry::value_of(&self.entries, key)
    }

    /// The same plate with `key` set to `value`, or taken out for none. An
    /// entry it has already is changed where it stands; a new one goes
    /// where the reference writes it among the others
    /// (bbs_3mf.cpp `_add_model_config_file_to_archive`), so that the file
    /// reads as the reference's own.
    pub fn with(&self, key: &str, value: Option<&str>) -> Self {
        let mut entries = self.entries.clone();
        let at = entries.iter().position(|entry| entry.key() == Some(key));
        match (at, value) {
            (Some(at), Some(value)) => {
                entries[at] = Entry::Meta {
                    key: key.to_owned(),
                    value: value.to_owned(),
                }
            }
            (Some(at), None) => {
                entries.remove(at);
            }
            (None, Some(value)) => {
                let rank = |key: &str| PLATE_ORDER.iter().position(|known| *known == key);
                let mine = rank(key).unwrap_or(PLATE_ORDER.len());
                // After the last entry the reference writes before it.
                let place = entries
                    .iter()
                    .rposition(|entry| {
                        entry
                            .key()
                            .and_then(rank)
                            .is_some_and(|theirs| theirs < mine)
                    })
                    .map_or(0, |at| at + 1);
                entries.insert(
                    place,
                    Entry::Meta {
                        key: key.to_owned(),
                        value: value.to_owned(),
                    },
                );
            }
            (None, None) => {}
        }
        Self {
            entries,
            ..self.clone()
        }
    }
}

/// Which printer a plate's nozzles were confirmed for.
pub(crate) const DUAL_NOZZLE_CONFIRM: &str = "edgeslicer_dual_nozzle_confirm";

/// The order the reference writes a plate's own metadata in, after its
/// number and name (bbs_3mf.cpp `_add_model_config_file_to_archive`).
const PLATE_ORDER: [&str; 11] = [
    "locked",
    "bed_type",
    "print_sequence",
    "first_layer_print_sequence",
    "other_layers_print_sequence",
    "other_layers_print_sequence_nums",
    "spiral_mode",
    "filament_map_mode",
    "filament_maps",
    DUAL_NOZZLE_CONFIRM,
    PRINT_HISTORY,
];

/// What kind of entry of the package a file is, for writing it back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carry {
    /// Written as it was read.
    AsIs,
    /// A preset the project carries (`Metadata/process_settings_1.config`
    /// and the like): written with the project's own settings only.
    Preset,
    /// A file that goes by the objects' places in the list and that is
    /// not read here (the reference's re-editable cuts, height patterns,
    /// Showcase scenes): written as it was while every object of the file
    /// is where it was.
    ByObjectPlace,
}

/// A file of the package written back as it was read.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct KeptFile {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
    pub carry: Carry,
}

/// What a project file holds as a whole that [`crate::Project`] does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    /// The model's header (`<metadata name="..">`), unescaped.
    pub(crate) header: Vec<(String, String)>,
    /// How many objects the file had.
    pub(crate) objects: usize,
    /// `Metadata/project_settings.config` as it was.
    pub(crate) settings: Option<String>,
    /// The first line of `Metadata/brim_ear_points.txt`.
    pub(crate) brim_version: Option<String>,
    /// `Metadata/custom_gcode_per_layer.xml` when it is not laid out as
    /// the reference lays it (which it then does not read), as it was.
    pub(crate) custom_gcode: Option<String>,
    /// Children of `model_settings.config`'s `<config>` that are not an
    /// object, a plate or the assembly, as written.
    pub(crate) settings_extra: Vec<String>,
    /// Entries written back as they were.
    pub(crate) files: Vec<KeptFile>,
    /// Entries that are not written back, and why: the slice that was
    /// saved with the project, and names that would reach outside it.
    pub(crate) left: Vec<(String, Left)>,
    /// What of the file's shapes is not read, in words for a person.
    pub(crate) unread: Vec<String>,
}

/// The name of an entry among a project's pictures, in small letters; none
/// for one that is elsewhere.
fn in_pictures(name: &str) -> Option<String> {
    let name = name.trim_start_matches('/').to_ascii_lowercase();
    (name.strip_prefix("metadata/image_fill/")).map(str::to_owned)
}

/// Why an entry of a file is not written back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Part of a slice saved with the project (its G-code, the boxes of
    /// what it printed, its filament order): a saved project is not
    /// sliced, as the reference's "Save Project" writes it.
    Slice,
    /// A name that reaches outside the package (`../`, a drive, a
    /// leading slash), which no reader should follow.
    Unsafe,
}

impl Kept {
    /// The project's own fees and markup, as the header has them.
    pub fn pricing(&self) -> Option<&str> {
        (self.header.iter())
            .find(|(name, _)| name == crate::write::PRICING)
            .map(|(_, value)| value.as_str())
    }

    /// Whether the file's brim ears are written as the reference reads
    /// them: in version 0 of their form, the only one there is.
    pub fn brim_ears_known(&self) -> bool {
        (self.brim_version.as_deref())
            .and_then(|line| line.split_once('='))
            .is_none_or(|(_, version)| version.trim() == "0")
    }

    /// The settings the file was saved with, as they were written.
    pub fn settings_text(&self) -> Option<&str> {
        self.settings.as_deref()
    }

    /// What of the file's shapes is not read, in words for a person: a
    /// lattice's beams, an extension it requires.
    pub fn unread(&self) -> &[String] {
        &self.unread
    }

    /// The pictures laid on parts and by mixed filaments, each by the SHA-256
    /// of what it holds ([`crate::Project::pictures`]).
    pub fn pictures(&self) -> std::collections::BTreeMap<String, Arc<Vec<u8>>> {
        const LARGEST: usize = 64 << 20;
        (self.files.iter())
            .filter(|file| {
                (in_pictures(&file.name)).is_some_and(|name| name != "manifest.json")
                    && (1..=LARGEST).contains(&file.bytes.len())
            })
            .map(|file| (crate::sha256(&file.bytes), Arc::clone(&file.bytes)))
            .collect()
    }

    /// With these pictures in place of those it has, and the list of them
    /// that goes with them (bbs_3mf.cpp `_add_image_fill_to_archive`).
    pub fn with_pictures(
        &self,
        pictures: &std::collections::BTreeMap<String, Arc<Vec<u8>>>,
    ) -> Self {
        let mut kept = self.clone();
        kept.files.retain(|file| in_pictures(&file.name).is_none());
        if pictures.is_empty() {
            return kept;
        }
        let mut named = Vec::new();
        for (sha, bytes) in pictures {
            let path = format!("Metadata/image_fill/{sha}.png");
            named.push(format!(
                "    {{ \"sha256\": \"{sha}\", \"path\": \"{path}\", \"bytes\": {} }}",
                bytes.len()
            ));
            kept.files.push(KeptFile {
                name: path,
                bytes: Arc::clone(bytes),
                carry: Carry::AsIs,
            });
        }
        let list = format!(
            "{{\n  \"version\": 1,\n  \"assets\": [\n{}\n  ]\n}}\n",
            named.join(",\n")
        );
        kept.files.push(KeptFile {
            name: "Metadata/image_fill/manifest.json".to_owned(),
            bytes: Arc::new(list.into_bytes()),
            carry: Carry::AsIs,
        });
        kept
    }

    /// Whether the file carries presets of its own.
    pub fn has_presets(&self) -> bool {
        self.files.iter().any(|file| file.carry == Carry::Preset)
    }
}

/// The parts of `model_settings.config` read whole.
#[derive(Default)]
pub(crate) struct KeptSettings {
    pub objects: HashMap<u32, (Vec<Entry>, ByComponent<PartKept>)>,
    /// Each `<plate>`, in order.
    pub plates: Vec<PlateKept>,
    /// `<assemble_item>`s: object id, copy, transform, offset.
    pub assembly: Vec<(u32, usize, String, String)>,
    /// The objects that say whether they keep their height (`auto_drop`,
    /// which is written only when they do).
    pub keeps_height: HashMap<u32, bool>,
    /// Each plate's copies' `identify_id`: object id, copy, number.
    pub identify: Vec<(u32, usize, u32)>,
    pub extra: Vec<String>,
}

/// The raw text of the element whose start tag began at `start`, once the
/// reader has passed that tag.
fn element_text<'t>(
    text: &'t str,
    reader: &mut Reader<&[u8]>,
    start: usize,
    empty: bool,
    name: &str,
    part: &str,
) -> Result<&'t str, Error> {
    if !empty {
        reader
            .read_to_end(quick_xml::name::QName(name))
            .map_err(|e| malformed(part, e.to_string()))?;
    }
    let end = reader.buffer_position() as usize;
    Ok(text[start..end].trim_start())
}

/// `<metadata key value/>` as an entry; anything else as written.
fn entry(
    text: &str,
    reader: &mut Reader<&[u8]>,
    element: &quick_xml::events::BytesStart<'_>,
    start: usize,
    empty: bool,
    part: &str,
) -> Result<Entry, Error> {
    let name = element.name().as_ref().to_owned();
    if element.local_name().as_ref() == "metadata" {
        let (mut key, mut value) = (None, String::new());
        attributes(element, part, |name, text| {
            match name {
                "key" => key = Some(text.to_owned()),
                "value" => value = text.to_owned(),
                _ => {}
            }
            Ok(())
        })?;
        if !empty {
            element_text(text, reader, start, empty, &name, part)?;
        }
        if let Some(key) = key {
            return Ok(Entry::Meta { key, value });
        }
    }
    let raw = element_text(text, reader, start, empty, &name, part)?;
    Ok(Entry::Raw(raw.to_owned()))
}

/// Plate metadata written afresh, not kept.
const PLATE_WRITTEN: [&str; 10] = [
    "plater_id",
    "plater_name",
    "thumbnail_file",
    "thumbnail_no_light_file",
    "top_file",
    "pick_file",
    "pattern_file",
    "pattern_bbox_file",
    "gcode_file",
    "index",
];

pub(crate) fn read_settings(text: &str, part: &str) -> Result<KeptSettings, Error> {
    let mut reader = Reader::from_str(text);
    let mut kept = KeptSettings::default();
    // Where the reader is: in `<config>`, in an object, in a part of it,
    // in a plate.
    let mut object: Option<u32> = None;
    let mut part_of: Option<u32> = None;
    let mut in_plate = false;
    let mut in_assembly = false;
    let mut depth = 0usize;
    loop {
        let before = reader.buffer_position() as usize;
        let event = reader
            .read_event()
            .map_err(|e| malformed(part, e.to_string()))?;
        let (element, empty) = match event {
            Event::Start(element) => (element, false),
            Event::Empty(element) => (element, true),
            Event::End(_) => {
                match depth {
                    3 => part_of = None,
                    2 => {
                        object = None;
                        in_plate = false;
                        in_assembly = false;
                    }
                    _ => {}
                }
                depth = depth.saturating_sub(1);
                continue;
            }
            Event::Eof => break,
            _ => continue,
        };
        let start = before + text[before..].find('<').unwrap_or(0);
        let local = element.local_name().as_ref().to_owned();
        let (mut id, mut auto_drop) = (None, None);
        attributes(&element, part, |name, value| {
            match name {
                "id" => id = value.trim().parse::<u32>().ok(),
                "auto_drop" => auto_drop = Some(!matches!(value.trim(), "0" | "false")),
                _ => {}
            }
            Ok(())
        })?;
        match (depth, local.as_str()) {
            (0, _) => {
                // `<config>` itself.
                if !empty {
                    depth = 1;
                }
            }
            (1, "object") if id.is_some() && !empty => {
                object = id;
                kept.objects.entry(id.unwrap_or(0)).or_default();
                if let (Some(id), Some(drops)) = (id, auto_drop) {
                    kept.keeps_height.insert(id, !drops);
                }
                depth = 2;
            }
            (1, "plate") if !empty => {
                kept.plates.push(PlateKept::default());
                in_plate = true;
                depth = 2;
            }
            (1, "assemble") if !empty => {
                in_assembly = true;
                depth = 2;
            }
            (1, _) => {
                let name = element.name().as_ref().to_owned();
                let raw = element_text(text, &mut reader, start, empty, &name, part)?;
                kept.extra.push(raw.to_owned());
            }
            // One with nothing in it is a part as well.
            (2, "part") if object.is_some() && id.is_some() => {
                let mut subtype = None;
                attributes(&element, part, |name, value| {
                    if name == "subtype" {
                        subtype = Some(value.to_owned());
                    }
                    Ok(())
                })?;
                let (_, parts) = kept.objects.entry(object.unwrap_or(0)).or_default();
                parts.push(
                    id.unwrap_or(0),
                    PartKept {
                        subtype,
                        ..PartKept::default()
                    },
                );
                if !empty {
                    part_of = id;
                    depth = 3;
                }
            }
            (2, _) if object.is_some() => {
                let entry = entry(text, &mut reader, &element, start, empty, part)?;
                kept.objects
                    .entry(object.unwrap_or(0))
                    .or_default()
                    .0
                    .push(entry);
            }
            (2, "model_instance") if in_plate => {
                // Written afresh from the plate's copies; its number is
                // kept.
                let name = element.name().as_ref().to_owned();
                let raw = element_text(text, &mut reader, start, empty, &name, part)?;
                let (mut object, mut copy, mut number) = (None, None, None);
                let mut inner = Reader::from_str(raw);
                loop {
                    match inner
                        .read_event()
                        .map_err(|e| malformed(part, e.to_string()))?
                    {
                        Event::Start(element) | Event::Empty(element)
                            if element.local_name().as_ref() == "metadata" =>
                        {
                            let (mut key, mut value) = (String::new(), String::new());
                            attributes(&element, part, |name, text| {
                                match name {
                                    "key" => key = text.to_owned(),
                                    "value" => value = text.to_owned(),
                                    _ => {}
                                }
                                Ok(())
                            })?;
                            let value = value.trim();
                            match key.as_str() {
                                "object_id" => object = value.parse::<u32>().ok(),
                                "instance_id" => copy = value.parse::<usize>().ok(),
                                "identify_id" => number = value.parse::<u32>().ok(),
                                _ => {}
                            }
                        }
                        Event::Eof => break,
                        _ => {}
                    }
                }
                if let (Some(object), Some(copy), Some(number)) = (object, copy, number) {
                    kept.identify.push((object, copy, number));
                }
            }
            (2, _) if in_plate => {
                let entry = entry(text, &mut reader, &element, start, empty, part)?;
                let plate = kept.plates.last_mut().expect("in a plate");
                match &entry {
                    Entry::Meta { key, value } if key == "plater_id" => {
                        plate.id = value.trim().parse().unwrap_or(0);
                    }
                    Entry::Meta { key, .. } if PLATE_WRITTEN.contains(&key.as_str()) => {}
                    _ => plate.entries.push(entry),
                }
            }
            (2, "assemble_item") if in_assembly => {
                let (mut object, mut copy, mut transform, mut offset) =
                    (None, None, String::new(), String::new());
                for attribute in element.attributes().with_checks(false) {
                    let attribute = attribute.map_err(|e| malformed(part, e.to_string()))?;
                    let value = attribute.value.to_string();
                    match attribute.key.as_ref() {
                        "object_id" => object = value.trim().parse::<u32>().ok(),
                        "instance_id" => copy = value.trim().parse::<usize>().ok(),
                        "transform" => transform = value,
                        "offset" => offset = value,
                        _ => {}
                    }
                }
                let name = element.name().as_ref().to_owned();
                element_text(text, &mut reader, start, empty, &name, part)?;
                if let (Some(object), Some(copy)) = (object, copy) {
                    kept.assembly.push((object, copy, transform, offset));
                }
            }
            (3, _) if object.is_some() && part_of.is_some() => {
                let entry = entry(text, &mut reader, &element, start, empty, part)?;
                let (_, parts) = kept.objects.entry(object.unwrap_or(0)).or_default();
                parts.current(part_of.unwrap_or(0)).entries.push(entry);
            }
            _ => {
                let name = element.name().as_ref().to_owned();
                element_text(text, &mut reader, start, empty, &name, part)?;
            }
        }
    }
    for (object, parts) in kept.objects.values_mut() {
        read_as_ours(object);
        parts
            .all_mut()
            .for_each(|part| read_as_ours(&mut part.entries));
    }
    Ok(kept)
}

/// The lines of a file of `object_id=N|…` lines (layer heights, brim ear
/// points), by N; other lines are left.
fn lines_by_object(text: &str) -> BTreeMap<usize, String> {
    text.lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("object_id=")?;
            let (number, values) = rest.split_once('|')?;
            Some((number.trim().parse().ok()?, values.to_owned()))
        })
        .collect()
}

/// The inside of each `<object id="N">` directly under the root of an XML
/// file, by N.
fn objects_by_id(text: &str, part: &str) -> Result<BTreeMap<usize, String>, Error> {
    let mut reader = Reader::from_str(text);
    let mut found = BTreeMap::new();
    let mut depth = 0usize;
    loop {
        let event = reader
            .read_event()
            .map_err(|e| malformed(part, e.to_string()))?;
        match event {
            Event::Start(element) if depth == 1 && element.local_name().as_ref() == "object" => {
                let mut id = None;
                attributes(&element, part, |name, value| {
                    if name == "id" {
                        id = value.trim().parse::<usize>().ok();
                    }
                    Ok(())
                })?;
                let name = element.name().as_ref().to_owned();
                let span = reader
                    .read_to_end(quick_xml::name::QName(name.as_str()))
                    .map_err(|e| malformed(part, e.to_string()))?;
                if let Some(id) = id {
                    found.insert(id, text[span.start as usize..span.end as usize].to_owned());
                }
            }
            Event::Empty(element) if depth == 1 && element.local_name().as_ref() == "object" => {
                let mut id = None;
                attributes(&element, part, |name, value| {
                    if name == "id" {
                        id = value.trim().parse::<usize>().ok();
                    }
                    Ok(())
                })?;
                if let Some(id) = id {
                    found.insert(id, String::new());
                }
            }
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(found)
}

/// The files that go by an object's place in the list, read by place.
#[derive(Default)]
pub(crate) struct ByPlace {
    pub layer_heights: BTreeMap<usize, String>,
    pub layer_ranges: BTreeMap<usize, String>,
    pub height_patterns: BTreeMap<usize, Vec<HeightPattern>>,
    pub image_recipes: BTreeMap<usize, ImageRecipe>,
    pub brim_points: BTreeMap<usize, String>,
    pub brim_version: Option<String>,
    pub cut: BTreeMap<usize, String>,
}

pub(crate) const LAYER_HEIGHTS: &str = "Metadata/layer_heights_profile.txt";
pub(crate) const LAYER_RANGES: &str = "Metadata/layer_config_ranges.xml";
pub(crate) const HEIGHT_PATTERNS: &str = "Metadata/edgeslicer_height_patterns.json";
pub(crate) const IMAGE_OBJECTS: &str = "Metadata/edgeslicer_image_objects.json";
/// The most of it that is read (bbs_3mf.cpp
/// `_extract_image_objects_from_archive`).
pub(crate) const MAX_IMAGE_OBJECTS: u64 = 256 << 20;
pub(crate) const BRIM_POINTS: &str = "Metadata/brim_ear_points.txt";
pub(crate) const CUT_INFORMATION: &str = "Metadata/cut_information.xml";
pub(crate) const CUSTOM_GCODE: &str = "Metadata/custom_gcode_per_layer.xml";
pub(crate) const SLICE_INFO: &str = "Metadata/slice_info.config";

impl ByPlace {
    pub fn read(file: &str, text: &str, into: &mut ByPlace) -> Result<(), Error> {
        match file {
            LAYER_HEIGHTS => into.layer_heights = lines_by_object(text),
            BRIM_POINTS => {
                into.brim_version = text
                    .lines()
                    .next()
                    .filter(|line| line.starts_with("brim_points_format_version="))
                    .map(str::to_owned);
                into.brim_points = lines_by_object(text);
            }
            LAYER_RANGES => into.layer_ranges = objects_by_id(text, file)?,
            HEIGHT_PATTERNS => into.height_patterns = crate::height_pattern::read(text),
            CUT_INFORMATION => into.cut = objects_by_id(text, file)?,
            _ => {}
        }
        Ok(())
    }
}

/// What becomes of an entry of a package that is not one of the parts
/// [`crate::write`] writes afresh.
pub(crate) enum Role {
    /// Read here and written afresh.
    Written,
    Picture(Picture, u32),
    Carried(Carry),
    Left(Left),
}

pub(crate) fn role(name: &str, models: &[String]) -> Role {
    let lower = name.to_ascii_lowercase();
    // A name that would reach outside the package where it is unpacked.
    let parts: Vec<&str> = name.split(['/', '\\']).collect();
    if name.starts_with('/')
        || name.contains('\\')
        || name.contains(':')
        || parts.iter().any(|part| *part == ".." || *part == ".")
    {
        return Role::Left(Left::Unsafe);
    }
    // Every model part and its relationships are written afresh, the
    // files of objects that are no longer there with them.
    if models.iter().any(|model| model.eq_ignore_ascii_case(name))
        || (lower.starts_with("3d/") && (lower.ends_with(".model") || lower.ends_with(".rels")))
    {
        return Role::Written;
    }
    const WRITTEN: [&str; 13] = [
        "[content_types].xml",
        "_rels/.rels",
        "3d/3dmodel.model",
        "3d/_rels/3dmodel.model.rels",
        "metadata/model_settings.config",
        "metadata/project_settings.config",
        "metadata/slice_info.config",
        "metadata/layer_heights_profile.txt",
        "metadata/layer_config_ranges.xml",
        "metadata/edgeslicer_height_patterns.json",
        "metadata/edgeslicer_image_objects.json",
        "metadata/brim_ear_points.txt",
        "metadata/cut_information.xml",
    ];
    if WRITTEN.contains(&lower.as_str()) || lower == "metadata/custom_gcode_per_layer.xml" {
        return Role::Written;
    }
    if let Some((picture, plate)) = Picture::of(name) {
        return Role::Picture(picture, plate);
    }
    // The slice saved with a project (bbs_3mf.cpp `_add_gcode_file_to_archive`,
    // `_add_bbox_file_to_archive`, `_add_filament_sequence_file_to_archive`).
    let slice = (lower.starts_with("metadata/plate_")
        && (lower.ends_with(".gcode")
            || lower.ends_with(".gcode.md5")
            || lower.ends_with(".json")))
        || lower == "metadata/filament_sequence.json"
        || lower == "metadata/_rels/model_settings.config.rels";
    if slice {
        return Role::Left(Left::Slice);
    }
    for preset in [
        "metadata/print_setting_",
        "metadata/process_settings_",
        "metadata/filament_settings_",
        "metadata/machine_settings_",
    ] {
        if lower.starts_with(preset) && lower.ends_with(".config") {
            return Role::Carried(Carry::Preset);
        }
    }
    // The cut recipes and their meshes are read with the objects.
    if lower == "metadata/cut_recipe.xml" || lower.starts_with("metadata/cut_recipe/") {
        return Role::Written;
    }
    if lower.starts_with("metadata/showcase/") {
        return Role::Carried(Carry::ByObjectPlace);
    }
    Role::Carried(Carry::AsIs)
}

/// The model's header: each `<metadata name="..">value</metadata>` before
/// its resources, unescaped.
pub(crate) fn read_header(text: &str, part: &str) -> Result<Vec<(String, String)>, Error> {
    let mut header = Vec::new();
    header_into(text, part, &mut header)?;
    Ok(header)
}

/// The header of a text that may be only the model's beginning: what stands
/// before a fault in it, or before its end, is in `header` all the same.
pub(crate) fn header_into(
    text: &str,
    part: &str,
    header: &mut Vec<(String, String)>,
) -> Result<(), Error> {
    let mut reader = Reader::from_str(text);
    loop {
        match reader
            .read_event()
            .map_err(|e| malformed(part, e.to_string()))?
        {
            Event::Start(element) if element.local_name().as_ref() == "metadata" => {
                let mut name = None;
                attributes(&element, part, |key, value| {
                    if key == "name" {
                        name = Some(value.to_owned());
                    }
                    Ok(())
                })?;
                let tag = element.name().as_ref().to_owned();
                let span = reader
                    .read_to_end(quick_xml::name::QName(tag.as_str()))
                    .map_err(|e| malformed(part, e.to_string()))?;
                let raw = &text[span.start as usize..span.end as usize];
                let value = quick_xml::escape::unescape(raw)
                    .map_err(|e| malformed(part, e.to_string()))?
                    .into_owned();
                if let Some(name) = name {
                    header.push((name, value));
                }
            }
            Event::Empty(element) if element.local_name().as_ref() == "metadata" => {
                let mut name = None;
                attributes(&element, part, |key, value| {
                    if key == "name" {
                        name = Some(value.to_owned());
                    }
                    Ok(())
                })?;
                if let Some(name) = name {
                    header.push((name, String::new()));
                }
            }
            Event::Start(element) | Event::Empty(element)
                if matches!(element.local_name().as_ref(), "resources" | "build") =>
            {
                break;
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(())
}
